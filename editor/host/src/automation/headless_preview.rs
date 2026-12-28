//! Headless CPU UI preview renderer and closed-loop interaction verifier for local/session MCP.
//!
//! Capabilities:
//! - Renders any `{"custom": "ui"}` document offscreen via EUI's CPU software rasterizer (no GUI/GPU)
//! - Evaluates initial Blueprint handlers (`eval_initial: true` default) and Plot curves with
//!   builtin math libraries (`crate::builtin_function_libraries::catalog()`)
//! - Reports explicit `compile_error` and 5-point checkpoint residual self-checks (`max_residual`)
//!   on every `PlotCurveBinding` (never silent failures)
//! - Supports node-level `node_ref` cropping with 1x-capped default `scale` + blank-frame detection
//! - Supports end-to-end headless interaction (`preview.interact`: `pointer_drag`, `pointer_wheel`,
//!   `activate`, `set_value`, `set_text`, `toggle`, `submit`) returning `affected` widget states,
//!   updated Plot curves, and unified 4+1 diagnostics in a single round-trip.

use super::diagnostics::{
    PlotCurveDiagnosticInput, collect_ui_diagnostics_for_theme, summarize_diagnostic_counts,
};
use super::protocol::BridgeError;
use super::screenshot_protocol::{ScreenshotRegion, ScreenshotRequest, encode_screenshot_png};
use cell_id::IdGeneratorExt;
use cell_player::ui::prepared_scene::{PreparedUiDocument, PreparedUiNode, PreparedUiScene};
use cell_player::ui::runtime_instance::{
    RuntimeInputGate, RuntimeUiAutomationAction, RuntimeUiAutomationTarget, RuntimeUiEvent,
    RuntimeUiEventKind, RuntimeUiInstance,
};
use cell_ui::{LayoutBudget, UiNodeId};
use cell_ui_eui::lowering::UiTree;
use db::AssetId;
use eui::{Panel, Theme, UiInput, UiValue, Widget};
use math::Vec2;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use ui_editor::UiProjectAdapter;
use ui_editor::layout_document::LayoutDocument;

pub const DEFAULT_PREVIEW_WIDTH: u32 = 1280;
pub const DEFAULT_PREVIEW_HEIGHT: u32 = 720;
pub const MIN_PREVIEW_DIMENSION: u32 = 64;
pub const MAX_PREVIEW_DIMENSION: u32 = 2560;
pub const DEFAULT_PREVIEW_SCALE: f32 = 1.0;
pub const MIN_PREVIEW_SCALE: f32 = 0.25;
pub const MAX_PREVIEW_SCALE: f32 = 2.0;

const DEFAULT_DARK_BACKGROUND: [u8; 4] = [18, 22, 30, 255];
const DEFAULT_LIGHT_BACKGROUND: [u8; 4] = [248, 250, 252, 255];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadlessUiPreviewRequest {
    pub asset: AssetId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_base64: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_widgets: Option<bool>,
    /// Optional target widget selector (`author_name`, `uinode:<uuid>`, or full SemanticRef id) for node-level cropping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_ref: Option<String>,
    /// Output pixel scale factor (default 1.0; capped at 2.0 to prevent Retina bloat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    /// Optional pixel padding around `node_ref` crop rectangle (default 0.0, max 64.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<f32>,
    /// Execute inline Blueprint startup/initial handlers before sampling curves & rendering (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_initial: Option<bool>,
    /// Include 4+1 layout/label/plot diagnostics in the response (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_diagnostics: Option<bool>,
}

impl HeadlessUiPreviewRequest {
    pub fn validate(&self) -> Result<(), BridgeError> {
        let width = self.effective_width();
        let height = self.effective_height();
        if !(MIN_PREVIEW_DIMENSION..=MAX_PREVIEW_DIMENSION).contains(&width) {
            return Err(BridgeError::new(
                "invalid_request",
                format!("width must be in {MIN_PREVIEW_DIMENSION}..={MAX_PREVIEW_DIMENSION}"),
            ));
        }
        if !(MIN_PREVIEW_DIMENSION..=MAX_PREVIEW_DIMENSION).contains(&height) {
            return Err(BridgeError::new(
                "invalid_request",
                format!("height must be in {MIN_PREVIEW_DIMENSION}..={MAX_PREVIEW_DIMENSION}"),
            ));
        }
        if let Some(theme) = self.theme.as_deref()
            && !matches!(theme, "dark" | "light")
        {
            return Err(BridgeError::new(
                "invalid_request",
                "theme must be \"dark\" or \"light\"",
            ));
        }
        let scale = self.effective_scale();
        if !scale.is_finite() || !(MIN_PREVIEW_SCALE..=MAX_PREVIEW_SCALE).contains(&scale) {
            return Err(BridgeError::new(
                "invalid_request",
                format!("scale must be finite and in {MIN_PREVIEW_SCALE}..={MAX_PREVIEW_SCALE}"),
            ));
        }
        let padding = self.effective_padding();
        if !padding.is_finite() || !(0.0..=64.0).contains(&padding) {
            return Err(BridgeError::new(
                "invalid_request",
                "padding must be finite and in 0..=64",
            ));
        }
        self.screenshot_request(None).validate()?;
        Ok(())
    }

    pub fn effective_width(&self) -> u32 {
        self.width.unwrap_or(DEFAULT_PREVIEW_WIDTH)
    }

    pub fn effective_height(&self) -> u32 {
        self.height.unwrap_or(DEFAULT_PREVIEW_HEIGHT)
    }

    pub fn effective_theme_name(&self) -> &'static str {
        match self.theme.as_deref() {
            Some("light") => "light",
            _ => "dark",
        }
    }

    pub fn effective_background(&self) -> [u8; 4] {
        self.background.unwrap_or_else(|| match self.effective_theme_name() {
            "light" => DEFAULT_LIGHT_BACKGROUND,
            _ => DEFAULT_DARK_BACKGROUND,
        })
    }

    pub fn effective_include_widgets(&self) -> bool {
        self.include_widgets.unwrap_or(true)
    }

    pub fn effective_scale(&self) -> f32 {
        self.scale.unwrap_or(DEFAULT_PREVIEW_SCALE)
    }

    pub fn effective_padding(&self) -> f32 {
        self.padding.unwrap_or(0.0)
    }

    pub fn effective_eval_initial(&self) -> bool {
        self.eval_initial.unwrap_or(true)
    }

    pub fn effective_include_diagnostics(&self) -> bool {
        self.include_diagnostics.unwrap_or(true)
    }

    fn screenshot_request(&self, region: Option<ScreenshotRegion>) -> ScreenshotRequest {
        ScreenshotRequest {
            region,
            max_width: self.max_width,
            max_height: self.max_height,
            output_path: self.output_path.clone(),
            include_base64: self.include_base64,
        }
    }
}

/// Action specification for `preview.interact`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HeadlessUiActionKind {
    Focus,
    Activate,
    Toggle,
    Submit,
    ScrollIntoView,
    SetText {
        value: String,
    },
    SetValue {
        value: Value,
    },
    PointerDrag {
        #[serde(default)]
        from: Option<[f32; 2]>,
        #[serde(default)]
        to: Option<[f32; 2]>,
        #[serde(default)]
        from_norm: Option<[f32; 2]>,
        #[serde(default)]
        to_norm: Option<[f32; 2]>,
        #[serde(default)]
        button: Option<String>,
        #[serde(default)]
        steps: Option<u8>,
    },
    PointerWheel {
        #[serde(default)]
        position: Option<[f32; 2]>,
        #[serde(default)]
        position_norm: Option<[f32; 2]>,
        delta: [f32; 2],
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HeadlessUiActionStep {
    pub target: String,
    #[serde(flatten)]
    pub action: HeadlessUiActionKind,
}

impl<'de> Deserialize<'de> for HeadlessUiActionStep {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        let mut obj = match value {
            Value::Object(map) => map,
            _ => {
                return Err(serde::de::Error::custom(
                    "interaction step must be an object with `target` and `action`, e.g. {\"target\":\"slider_a\",\"action\":\"set_value\",\"value\":1.5} or {\"target\":\"slider_a\",\"action\":{\"action\":\"set_value\",\"value\":1.5}}",
                ));
            }
        };
        let target = obj
            .remove("target")
            .and_then(|v| match v {
                Value::String(s) if !s.trim().is_empty() => Some(s),
                _ => None,
            })
            .ok_or_else(|| serde::de::Error::custom("interaction step requires non-empty string `target`"))?;

        // Accept both:
        // - flat form:   {"target": "slider_a", "action": "set_value", "value": 1.5}
        // - nested form: {"target": "slider_a", "action": {"action": "set_value", "value": 1.5}}
        let action_val = match obj.get("action") {
            Some(Value::Object(inner)) => {
                let mut inner_map = inner.clone();
                if !inner_map.contains_key("action") {
                    return Err(serde::de::Error::custom(
                        "nested `action` object must contain an `action` kind string, e.g. {\"target\":\"slider_a\",\"action\":{\"action\":\"set_value\",\"value\":1.5}}",
                    ));
                }
                for (k, v) in obj {
                    if k != "action" {
                        inner_map.entry(k).or_insert(v);
                    }
                }
                Value::Object(inner_map)
            }
            Some(Value::String(_)) => Value::Object(obj),
            _ => {
                return Err(serde::de::Error::custom(
                    "interaction step requires `action` as a string (e.g. {\"target\":\"slider_a\",\"action\":\"set_value\",\"value\":1.5}) or object (e.g. {\"target\":\"slider_a\",\"action\":{\"action\":\"set_value\",\"value\":1.5}})",
                ));
            }
        };

        let action: HeadlessUiActionKind = serde_json::from_value(action_val).map_err(|err| {
            serde::de::Error::custom(format!(
                "invalid interaction `action`: {err}. Examples: {{\"target\":\"slider_a\",\"action\":\"set_value\",\"value\":1.5}} or {{\"target\":\"curve_plot\",\"action\":\"pointer_wheel\",\"delta\":[0,-120]}}"
            ))
        })?;
        Ok(Self { target, action })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadlessUiInteractRequest {
    pub asset: AssetId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<HeadlessUiActionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<HeadlessUiActionStep>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_initial: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_diagnostics: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_screenshot: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot_node_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    /// When `include_screenshot` is true, controls whether `png_base64` is embedded in JSON.
    /// Defaults to `false` when `output_path` is provided, and `true` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_base64: Option<bool>,
    /// Optional session identifier to persist widget, Blueprint variable, and Plot viewport state across calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// If true, drops any existing session matching `session_id` before running this interaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_session: Option<bool>,
}

impl HeadlessUiInteractRequest {
    pub fn steps(&self) -> Result<Vec<HeadlessUiActionStep>, BridgeError> {
        let mut steps = Vec::new();
        if let Some(list) = &self.actions {
            if list.is_empty() || list.len() > 32 {
                return Err(BridgeError::new(
                    "invalid_request",
                    "`actions` must contain 1..=32 interaction steps",
                ));
            }
            steps.extend(list.iter().cloned());
        } else if let (Some(target), Some(action)) = (&self.target, &self.action) {
            steps.push(HeadlessUiActionStep {
                target: target.clone(),
                action: action.clone(),
            });
        } else {
            return Err(BridgeError::new(
                "invalid_request",
                "provide either (`target` + `action`) or non-empty `actions` array",
            ));
        }
        Ok(steps)
    }

    pub fn validate(&self) -> Result<(), BridgeError> {
        let _ = self.steps()?;
        let width = self.width.unwrap_or(DEFAULT_PREVIEW_WIDTH);
        let height = self.height.unwrap_or(DEFAULT_PREVIEW_HEIGHT);
        if !(MIN_PREVIEW_DIMENSION..=MAX_PREVIEW_DIMENSION).contains(&width)
            || !(MIN_PREVIEW_DIMENSION..=MAX_PREVIEW_DIMENSION).contains(&height)
        {
            return Err(BridgeError::new(
                "invalid_request",
                format!(
                    "width and height must be in {MIN_PREVIEW_DIMENSION}..={MAX_PREVIEW_DIMENSION}"
                ),
            ));
        }
        Ok(())
    }
}

/// JSON Schema for the `preview.screenshot` MCP tool.
pub fn tool_input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "asset": {
                "type": "string",
                "description": "Target UI asset ID (kind {\"custom\": \"ui\"}, e.g. \"asset:<uuid>\")."
            },
            "width": {
                "type": ["integer", "null"],
                "minimum": MIN_PREVIEW_DIMENSION,
                "maximum": MAX_PREVIEW_DIMENSION,
                "description": "Logical viewport width in pixels (default 1280)."
            },
            "height": {
                "type": ["integer", "null"],
                "minimum": MIN_PREVIEW_DIMENSION,
                "maximum": MAX_PREVIEW_DIMENSION,
                "description": "Logical viewport height in pixels (default 720)."
            },
            "theme": {
                "type": ["string", "null"],
                "enum": ["dark", "light", null],
                "description": "EUI theme preset used for offscreen rendering (default \"dark\")."
            },
            "background": {
                "type": ["array", "null"],
                "items": {"type": "integer", "minimum": 0, "maximum": 255},
                "minItems": 4,
                "maxItems": 4,
                "description": "Optional RGBA8 background color [r, g, b, a] (defaults to theme dark/light backdrop)."
            },
            "max_width": {
                "type": ["integer", "null"],
                "minimum": MIN_PREVIEW_DIMENSION,
                "maximum": 4096,
                "description": "Maximum output PNG width in pixels (default 1440; preserves aspect ratio)."
            },
            "max_height": {
                "type": ["integer", "null"],
                "minimum": MIN_PREVIEW_DIMENSION,
                "maximum": 4096,
                "description": "Maximum output PNG height in pixels (default 900; preserves aspect ratio)."
            },
            "output_path": {
                "type": ["string", "null"],
                "minLength": 1,
                "maxLength": 1024,
                "description": "Optional local filesystem path where the rendered PNG will also be saved."
            },
            "include_base64": {
                "type": ["boolean", "null"],
                "description": "Whether to return base64 PNG data as an MCP image block (default true)."
            },
            "include_widgets": {
                "type": ["boolean", "null"],
                "description": "Whether to include per-widget layout bounds (x, y, width, height) in the response (default true)."
            },
            "node_ref": {
                "type": ["string", "null"],
                "description": "Optional widget selector (author_name, uinode:<uuid>, or full SemanticRef id) to crop screenshot to that node's arranged bounds."
            },
            "scale": {
                "type": ["number", "null"],
                "minimum": MIN_PREVIEW_SCALE,
                "maximum": MAX_PREVIEW_SCALE,
                "default": DEFAULT_PREVIEW_SCALE,
                "description": "Output pixel scale factor (default 1.0, max 2.0)."
            },
            "padding": {
                "type": ["number", "null"],
                "minimum": 0,
                "maximum": 64,
                "default": 0,
                "description": "Optional padding in logical pixels around node_ref crop bounds."
            },
            "eval_initial": {
                "type": ["boolean", "null"],
                "default": true,
                "description": "Run inline Blueprint initialization handlers and initial variables before sampling Plot curves and rendering (default true)."
            },
            "include_diagnostics": {
                "type": ["boolean", "null"],
                "default": true,
                "description": "Include unified 4+1 layout/label/plot diagnostics in the response (default true)."
            }
        },
        "required": ["asset"],
        "additionalProperties": false
    })
}

/// JSON Schema for the `preview.interact` MCP tool.
pub fn interact_tool_input_schema() -> Value {
    let action_schema = json!({
        "type": "object",
        "required": ["action"],
        "properties": {
            "action": {
                "type": "string",
                "enum": [
                    "focus",
                    "activate",
                    "toggle",
                    "submit",
                    "scroll_into_view",
                    "set_text",
                    "set_value",
                    "pointer_drag",
                    "pointer_wheel"
                ]
            },
            "value": {},
            "from": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "to": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "from_norm": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "to_norm": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "position": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "position_norm": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "delta": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
            "button": {"type": ["string", "null"], "enum": ["primary", "secondary", "middle", null]},
            "steps": {"type": ["integer", "null"], "minimum": 1, "maximum": 32}
        }
    });
    json!({
        "type": "object",
        "required": ["asset"],
        "additionalProperties": false,
        "properties": {
            "asset": {
                "type": "string",
                "description": "Target UI asset ID (kind {\"custom\": \"ui\"})."
            },
            "target": {
                "type": ["string", "null"],
                "description": "Widget selector (author_name, uinode:<uuid>, or full SemanticRef id)."
            },
            "action": action_schema,
            "actions": {
                "type": ["array", "null"],
                "minItems": 1,
                "maxItems": 32,
                "items": {
                    "type": "object",
                    "required": ["target", "action"],
                    "properties": {
                        "target": {"type": "string"},
                        "action": {
                            "oneOf": [
                                {
                                    "type": "string",
                                    "enum": [
                                        "focus",
                                        "activate",
                                        "toggle",
                                        "submit",
                                        "scroll_into_view",
                                        "set_text",
                                        "set_value",
                                        "pointer_drag",
                                        "pointer_wheel"
                                    ]
                                },
                                action_schema
                            ]
                        },
                        "value": {},
                        "from": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "to": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "from_norm": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "to_norm": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "position": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "position_norm": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "delta": {"type": ["array", "null"], "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                        "button": {"type": ["string", "null"], "enum": ["primary", "secondary", "middle", null]},
                        "steps": {"type": ["integer", "null"], "minimum": 1, "maximum": 32}
                    }
                },
                "description": "Optional batch of sequential interactions evaluated in one headless session. Each item accepts either flat form {\"target\":\"slider_a\",\"action\":\"set_value\",\"value\":1.5} or nested form {\"target\":\"slider_a\",\"action\":{\"action\":\"set_value\",\"value\":1.5}}."
            },
            "width": {"type": ["integer", "null"], "minimum": MIN_PREVIEW_DIMENSION, "maximum": MAX_PREVIEW_DIMENSION},
            "height": {"type": ["integer", "null"], "minimum": MIN_PREVIEW_DIMENSION, "maximum": MAX_PREVIEW_DIMENSION},
            "theme": {"type": ["string", "null"], "enum": ["dark", "light", null]},
            "eval_initial": {"type": ["boolean", "null"], "default": true},
            "include_diagnostics": {"type": ["boolean", "null"], "default": true},
            "include_screenshot": {"type": ["boolean", "null"], "default": false},
            "screenshot_node_ref": {"type": ["string", "null"]},
            "output_path": {"type": ["string", "null"], "minLength": 1, "maxLength": 1024},
            "include_base64": {"type": ["boolean", "null"], "description": "When include_screenshot is true, whether to embed png_base64 in the JSON reply (defaults to false when output_path is set, true otherwise)."},
            "session_id": {"type": ["string", "null"], "minLength": 1, "maxLength": 128, "description": "Optional persistent session ID to preserve widget, Blueprint variable, and Plot viewport state across preview.interact calls. Invalidated automatically when document_revision changes."},
            "reset_session": {"type": ["boolean", "null"], "default": false, "description": "When true with session_id, discards any prior session state before executing this call."}
        }
    })
}

async fn read_ui_document_bytes(
    session: &dyn cell_project::ProjectDocumentSessionPort,
    source: cell_project::ProjectDocumentSource,
    asset: AssetId,
    tool_name: &str,
) -> Result<(u64, Vec<u8>), BridgeError> {
    let meta = session
        .read_project_document_metadata(source, asset)
        .await?;
    if !matches!(&meta.kind, db::AssetKind::Custom(custom) if custom == "ui") {
        return Err(BridgeError::new(
            "invalid_request",
            format!(
                "{tool_name} currently supports {{\"custom\": \"ui\"}} assets, got {:?}",
                meta.kind
            ),
        ));
    }
    let state = session.state()?;
    let expected_project_revision = cell_project::ProjectRevision::new(match source {
        cell_project::ProjectDocumentSource::Author => state.author,
        cell_project::ProjectDocumentSource::Saved => state.saved_through,
    });
    let pin = match source {
        cell_project::ProjectDocumentSource::Author => None,
        cell_project::ProjectDocumentSource::Saved => meta.current_revision,
    };
    let author_doc = session
        .read_execution_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision,
                max_bytes: 16 * 1024 * 1024,
            },
            pin,
            cell_storage::OperationContext::default(),
        )
        .await?;
    Ok((author_doc.document.revision, author_doc.document.bytes.to_vec()))
}

/// Read a `{"custom": "ui"}` asset from a `ProjectDocumentSessionPort` and render it offscreen.
pub async fn render_session_ui_preview(
    session: &dyn cell_project::ProjectDocumentSessionPort,
    source: cell_project::ProjectDocumentSource,
    request: &HeadlessUiPreviewRequest,
) -> Result<Value, BridgeError> {
    request.validate()?;
    let (rev, bytes) =
        read_ui_document_bytes(session, source, request.asset, "preview.screenshot").await?;
    render_ui_document_preview(request.asset, rev, &bytes, request)
}

/// Read a `{"custom": "ui"}` asset from a `ProjectDocumentSessionPort` and execute headless
/// interaction(s) (`pointer_drag`, `pointer_wheel`, `activate`, `set_value`, etc.) returning
/// `affected` widget states, updated Plot curves, and diagnostics in one round-trip.
pub async fn interact_session_ui_preview(
    session: &dyn cell_project::ProjectDocumentSessionPort,
    source: cell_project::ProjectDocumentSource,
    request: &HeadlessUiInteractRequest,
) -> Result<Value, BridgeError> {
    request.validate()?;
    let (rev, bytes) =
        read_ui_document_bytes(session, source, request.asset, "preview.interact").await?;
    interact_ui_document_preview(request.asset, rev, &bytes, request)
}

fn resolve_widget_selector(
    document: &LayoutDocument,
    selector: &str,
) -> Result<UiNodeId, BridgeError> {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return Err(BridgeError::new(
            "invalid_request",
            "widget selector must be non-empty",
        ));
    }
    // 1. Exact UiNodeId string (e.g. "uinode:...") or trailing segment after "ui/widget/"
    let tail = trimmed
        .rsplit_once("ui/widget/")
        .map(|(_, t)| t)
        .unwrap_or(trimmed);
    for &node_id in document.nodes.keys() {
        if node_id.to_string() == tail {
            return Ok(node_id);
        }
    }
    // 2. Author name match
    for (&node_id, node) in &document.nodes {
        if !node.name.is_empty() && node.name == trimmed {
            return Ok(node_id);
        }
    }
    Err(BridgeError::new(
        "not_found",
        format!("target widget `{selector}` not found in UI document"),
    ))
}

fn author_value_to_bp(val: &blueprint_definition::AuthorValue) -> blueprint::Value {
    use blueprint::Value as Bp;
    use blueprint_definition::AuthorValue as Av;
    match val {
        Av::Boolean(b) => Bp::Bool(*b),
        Av::Integer(i) => Bp::Int(*i),
        Av::Number(n) => Bp::Float(*n),
        Av::String(s) => Bp::Str(s.clone()),
        Av::Text(s) => Bp::Text(s.clone()),
        Av::Name(s) => Bp::Name(s.clone()),
        Av::Color(c) => Bp::Color(*c),
        Av::Vector(v) => Bp::Vector(*v),
        Av::None => Bp::None,
        _ => Bp::None,
    }
}

fn ui_value_to_bp(val: &UiValue) -> blueprint::Value {
    match val {
        UiValue::Bool(b) => blueprint::Value::Bool(*b),
        UiValue::Number(n) => blueprint::Value::Float(*n),
        UiValue::Text(s) => blueprint::Value::Str(s.clone()),
        UiValue::Range { start, .. } => blueprint::Value::Float(*start),
    }
}

fn bp_value_to_ui(val: &blueprint::Value) -> Result<UiValue, String> {
    match val {
        blueprint::Value::Bool(b) => Ok(UiValue::Bool(*b)),
        blueprint::Value::Int(i) => Ok(UiValue::Number(*i as f64)),
        blueprint::Value::Float(f) if f.is_finite() => Ok(UiValue::Number(*f)),
        blueprint::Value::Str(s) | blueprint::Value::Text(s) => Ok(UiValue::Text(s.clone())),
        other => Err(format!("unsupported UI value {other:?}")),
    }
}

fn json_to_ui_value(val: &Value) -> Result<UiValue, BridgeError> {
    if let Some(b) = val.as_bool() {
        return Ok(UiValue::Bool(b));
    }
    if let Some(n) = val.as_f64() {
        if !n.is_finite() {
            return Err(BridgeError::new("invalid_request", "numeric value must be finite"));
        }
        return Ok(UiValue::Number(n));
    }
    if let Some(s) = val.as_str() {
        return Ok(UiValue::Text(s.to_owned()));
    }
    Err(BridgeError::new(
        "invalid_request",
        "set_value expects boolean, finite number, or string",
    ))
}

/// Lightweight synchronous Blueprint VM host driving a `RuntimeUiInstance` during
/// `eval_initial` and `preview.interact` (without needing a full GUI/Window).
struct HeadlessUiBlueprintHost<'a> {
    driver: &'a mut RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
    variables: &'a mut BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
    binding_to_node: &'a BTreeMap<blueprint_definition::BindingId, UiNodeId>,
    object_to_node: &'a BTreeMap<blueprint::RuntimeObjectHandle, UiNodeId>,
    node_to_object: &'a BTreeMap<UiNodeId, blueprint::RuntimeObjectHandle>,
    specs: Vec<blueprint::HostOperationSpec>,
    dynamically_numeric_labels: &'a mut BTreeSet<UiNodeId>,
    plot_named_annotations:
        &'a mut BTreeMap<UiNodeId, BTreeMap<String, cell_ui_eui::plot::Annotation>>,
    logs: Vec<String>,
}

impl<'a> HeadlessUiBlueprintHost<'a> {
    fn resolve_target(&self, value: &blueprint::Value) -> Result<UiNodeId, String> {
        let blueprint::Value::Handle(blueprint::RuntimeHandle::Object(handle)) = value else {
            return Err("expected UI widget object handle".into());
        };
        self.object_to_node
            .get(handle)
            .copied()
            .ok_or_else(|| "unknown UI widget handle".into())
    }
}

impl blueprint::Host for HeadlessUiBlueprintHost<'_> {
    fn variable_get(
        &mut self,
        _: &blueprint::InvocationScope,
        variable: blueprint_definition::VariableId,
    ) -> Result<blueprint::Value, String> {
        self.variables
            .get(&variable)
            .cloned()
            .ok_or_else(|| format!("unknown variable {variable}"))
    }

    fn variable_set(
        &mut self,
        _: &blueprint::InvocationScope,
        variable: blueprint_definition::VariableId,
        value: blueprint::Value,
    ) -> Result<(), String> {
        self.variables.insert(variable, value);
        Ok(())
    }

    fn self_value(
        &mut self,
        scope: &blueprint::InvocationScope,
    ) -> Result<blueprint::Value, String> {
        Ok(blueprint::Value::Handle(blueprint::RuntimeHandle::Instance(
            scope.instance,
        )))
    }

    fn binding_get(
        &mut self,
        _: &blueprint::InvocationScope,
        binding: blueprint_definition::BindingId,
    ) -> Result<blueprint::Value, String> {
        let node = self
            .binding_to_node
            .get(&binding)
            .copied()
            .ok_or_else(|| format!("unbound UI widget binding {binding}"))?;
        let obj = self
            .node_to_object
            .get(&node)
            .copied()
            .ok_or_else(|| format!("missing runtime handle for UI widget {node}"))?;
        Ok(blueprint::Value::Handle(blueprint::RuntimeHandle::Object(
            obj,
        )))
    }

    fn operation_spec(&self, op: blueprint::HostOperation) -> Option<blueprint::HostOperationSpec> {
        self.specs.iter().find(|s| s.operation == op).cloned()
    }

    fn state_epoch(&self, _: &blueprint::InvocationScope) -> u64 {
        self.driver.paint_revision()
    }

    fn query(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        operation: blueprint::HostOperation,
        arguments: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        use blueprint::{HostOperation, HostValues, Value as Bp};
        let mut out = HostValues::new();
        match operation {
            HostOperation::UiGetText => {
                let node = self.resolve_target(&arguments["target"])?;
                let text = self.driver.get_text(node).map_err(|e| e.to_string())?;
                out.insert("value".into(), Bp::Str(text));
            }
            HostOperation::UiGetValue => {
                let node = self.resolve_target(&arguments["target"])?;
                let val = self.driver.get_value(node).map_err(|e| e.to_string())?;
                out.insert("value".into(), ui_value_to_bp(&val));
            }
            other => {
                return Err(format!("unsupported headless UI query {other:?}"));
            }
        }
        Ok(out)
    }

    fn command(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        operation: blueprint::HostOperation,
        arguments: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        use blueprint::{HostOperation, HostValues, Value as Bp};
        match operation {
            HostOperation::RuntimeLog => {
                if let Some(val) = arguments.get("value") {
                    self.logs.push(val.to_string_lossy());
                }
            }
            HostOperation::UiSetText => {
                let node = self.resolve_target(&arguments["target"])?;
                let (Bp::Str(text) | Bp::Text(text)) = &arguments["value"] else {
                    return Err("ui.set_text requires text".into());
                };
                if text.trim().parse::<f64>().is_ok() {
                    self.dynamically_numeric_labels.insert(node);
                }
                self.driver
                    .set_text(node, text)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::UiSetValue => {
                let node = self.resolve_target(&arguments["target"])?;
                if matches!(&arguments["value"], Bp::Float(_) | Bp::Int(_)) {
                    self.dynamically_numeric_labels.insert(node);
                }
                let ui_val = bp_value_to_ui(&arguments["value"])?;
                let _ = self
                    .driver
                    .set_value(node, ui_val)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::UiSetVisible => {
                let node = self.resolve_target(&arguments["target"])?;
                let Bp::Bool(vis) = arguments["value"] else {
                    return Err("ui.set_visible requires boolean".into());
                };
                self.driver
                    .set_visible(node, vis)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::UiSetEnabled => {
                let node = self.resolve_target(&arguments["target"])?;
                let Bp::Bool(en) = arguments["value"] else {
                    return Err("ui.set_enabled requires boolean".into());
                };
                self.driver
                    .set_enabled(node, en)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::UiSetClass => {
                let node = self.resolve_target(&arguments["target"])?;
                let (Bp::Str(class) | Bp::Text(class)) = &arguments["class"] else {
                    return Err("ui.set_class requires text `class`".into());
                };
                self.driver
                    .set_class(node, class)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::UiToggleClass => {
                let node = self.resolve_target(&arguments["target"])?;
                let (Bp::Str(class) | Bp::Text(class), Bp::Bool(active)) =
                    (&arguments["class"], &arguments["active"])
                else {
                    return Err("ui.toggle_class requires text `class` and boolean `active`".into());
                };
                self.driver
                    .toggle_class(node, class, *active)
                    .map_err(|e| e.to_string())?;
            }
            HostOperation::UiFocus => {
                let node = self.resolve_target(&arguments["target"])?;
                self.driver.focus(node).map_err(|e| e.to_string())?;
            }
            HostOperation::UiPlotUpsertPoint => {
                let node = self.resolve_target(&arguments["target"])?;
                let (Bp::Str(id) | Bp::Text(id)) = &arguments["id"] else {
                    return Err("plot.upsert_point requires text `id`".into());
                };
                let (Bp::Str(label) | Bp::Text(label)) = &arguments["label"] else {
                    return Err("plot.upsert_point requires text `label`".into());
                };
                let Some(x) = arguments["x"].as_f64().filter(|v| v.is_finite()) else {
                    return Err("plot.upsert_point requires finite `x`".into());
                };
                let Some(y) = arguments["y"].as_f64().filter(|v| v.is_finite()) else {
                    return Err("plot.upsert_point requires finite `y`".into());
                };
                let Bp::Color(c) = arguments["color"] else {
                    return Err("plot.upsert_point requires color `color`".into());
                };
                if id.is_empty() || id.len() > 128 || label.len() > 256 {
                    return Err("plot.upsert_point id/label out of bounds".into());
                }
                let color = math::Color32::from_rgba_unmultiplied(
                    (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                );
                let map = self.plot_named_annotations.entry(node).or_default();
                if !map.contains_key(id) && map.len() >= 64 {
                    return Err("plot.upsert_point exceeds 64 annotations limit".into());
                }
                map.insert(
                    id.clone(),
                    cell_ui_eui::plot::Annotation::Point {
                        position: math::plot::PlotPoint::new(x, y),
                        label: label.clone(),
                        color,
                    },
                );
                let all: Vec<_> = map.values().cloned().collect();
                let _ = self
                    .driver
                    .project_plot(node, |w| cell_ui_eui::plot::set_annotations(w, all));
                return Ok(HostValues::from([("accepted".into(), Bp::Bool(true))]));
            }
            HostOperation::UiPlotUpsertLine => {
                let node = self.resolve_target(&arguments["target"])?;
                let (Bp::Str(id) | Bp::Text(id)) = &arguments["id"] else {
                    return Err("plot.upsert_line requires text `id`".into());
                };
                let (Bp::Str(label) | Bp::Text(label)) = &arguments["label"] else {
                    return Err("plot.upsert_line requires text `label`".into());
                };
                let Bp::Bool(vertical) = arguments["vertical"] else {
                    return Err("plot.upsert_line requires boolean `vertical`".into());
                };
                let Some(v) = arguments["value"].as_f64().filter(|x| x.is_finite()) else {
                    return Err("plot.upsert_line requires finite `value`".into());
                };
                let Bp::Color(c) = arguments["color"] else {
                    return Err("plot.upsert_line requires color `color`".into());
                };
                if id.is_empty() || id.len() > 128 || label.len() > 256 {
                    return Err("plot.upsert_line id/label out of bounds".into());
                }
                let color = math::Color32::from_rgba_unmultiplied(
                    (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                );
                let ann = if vertical {
                    cell_ui_eui::plot::Annotation::Vertical {
                        x: v,
                        label: label.clone(),
                        color,
                    }
                } else {
                    cell_ui_eui::plot::Annotation::Horizontal {
                        y: v,
                        label: label.clone(),
                        color,
                    }
                };
                let map = self.plot_named_annotations.entry(node).or_default();
                if !map.contains_key(id) && map.len() >= 64 {
                    return Err("plot.upsert_line exceeds 64 annotations limit".into());
                }
                map.insert(id.clone(), ann);
                let all: Vec<_> = map.values().cloned().collect();
                let _ = self
                    .driver
                    .project_plot(node, |w| cell_ui_eui::plot::set_annotations(w, all));
                return Ok(HostValues::from([("accepted".into(), Bp::Bool(true))]));
            }
            HostOperation::UiPlotRemoveAnnotation => {
                let node = self.resolve_target(&arguments["target"])?;
                let (Bp::Str(id) | Bp::Text(id)) = &arguments["id"] else {
                    return Err("plot.remove_annotation requires text `id`".into());
                };
                let removed = self
                    .plot_named_annotations
                    .get_mut(&node)
                    .and_then(|map| map.remove(id))
                    .is_some();
                let all: Vec<_> = self
                    .plot_named_annotations
                    .get(&node)
                    .map(|map| map.values().cloned().collect())
                    .unwrap_or_default();
                let _ = self
                    .driver
                    .project_plot(node, |w| cell_ui_eui::plot::set_annotations(w, all));
                return Ok(HostValues::from([("removed".into(), Bp::Bool(removed))]));
            }
            HostOperation::UiPlotClearAnnotations => {
                let node = self.resolve_target(&arguments["target"])?;
                self.plot_named_annotations.remove(&node);
                let _ = self.driver.project_plot(node, |w| {
                    cell_ui_eui::plot::set_annotations(w, Vec::new())
                });
                return Ok(HostValues::from([("cleared".into(), Bp::Bool(true))]));
            }
            other => {
                return Err(format!("unsupported headless UI command {other:?}"));
            }
        }
        Ok(HostValues::new())
    }

    fn begin_task(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostTaskHandle, String> {
        Err("headless preview does not run async tasks".into())
    }

    fn library_function(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        binding: &blueprint::CompiledLibraryCall,
        arguments: blueprint::NamedValues,
    ) -> Result<blueprint::NamedValues, blueprint::LibraryCallError> {
        crate::builtin_function_libraries::invoke(
            crate::builtin_function_libraries::catalog(),
            binding,
            arguments,
        )
    }
}

struct CompiledInlineBehavior {
    program: std::sync::Arc<blueprint::PreparedProgram>,
    definition: blueprint_definition::BlueprintDefinition,
    variables: BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
    binding_to_node: BTreeMap<blueprint_definition::BindingId, UiNodeId>,
    object_to_node: BTreeMap<blueprint::RuntimeObjectHandle, UiNodeId>,
    node_to_object: BTreeMap<UiNodeId, blueprint::RuntimeObjectHandle>,
    plot_named_annotations: BTreeMap<UiNodeId, BTreeMap<String, cell_ui_eui::plot::Annotation>>,
    owner: blueprint::OwnerHandle,
    instance: blueprint::InstanceHandle,
    next_seq: u128,
}

impl CompiledInlineBehavior {
    fn try_compile(
        asset: AssetId,
        document_revision: u64,
        document: &LayoutDocument,
    ) -> Result<Option<Self>, String> {
        use cell_id::SequenceIdGenerator;
        let Some(att) = document.attachment.as_ref() else {
            return Ok(None);
        };
        let Some(def) = att.inline_definition() else {
            return Ok(None);
        };
        let owner_src = blueprint::SourceOwner {
            project: asset.into_raw(),
            resource: asset.into_raw(),
            definition: def.id,
        };
        let source = blueprint::DefinitionSourceKey {
            resource: blueprint::FrozenResourceRef {
                project: asset.into_raw(),
                resource: asset.into_raw(),
                kind: blueprint::ResourceKind::Ui,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision,
                    fingerprint: [0; 32],
                },
            },
            definition: def.id,
        };
        let mut required_bindings = BTreeMap::new();
        for b in &def.bindings {
            if b.kind == blueprint_definition::BindingKind::LocalTarget {
                required_bindings.insert(
                    b.id,
                    blueprint::CompiledBindingRequirement::Local {
                        object_kind: blueprint::ObjectKind::UiWidget,
                    },
                );
            }
        }
        let specs = blueprint::builtin_operation_specs();
        let compiled =
            blueprint_editor::compile_definition(blueprint_editor::CompileDefinitionInput {
                owner: owner_src,
                source,
                definition: def,
                imports: &BTreeMap::new(),
                required_bindings: &required_bindings,
                host_specs: &specs,
                library_catalog: crate::builtin_function_libraries::catalog(),
                module: blueprint_editor::CompileModuleKind::Ui,
            })
            .map_err(|e| format!("{e:?}"))?;
        let program = blueprint::PreparedProgram::prepare(std::sync::Arc::new(compiled))
            .map_err(|e| format!("{e:?}"))?;

        let mut variables = BTreeMap::new();
        for var in &def.variables {
            let av = att.slot.initial_values.get(&var.id).unwrap_or(&var.default);
            variables.insert(var.id, author_value_to_bp(av));
        }

        let mut binding_to_node = BTreeMap::new();
        for (&binding_id, target) in &att.slot.targets {
            let cell_ui::UiBehaviorTarget::Widget { node: node_id } = target;
            binding_to_node.insert(binding_id, *node_id);
        }

        let mut ids = SequenceIdGenerator::new(700_000);
        let run = ids.generate();
        let owner = blueprint::OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 1,
        };
        let instance = blueprint::InstanceHandle {
            owner,
            instance: ids.generate(),
            generation: 1,
        };
        let mut object_to_node = BTreeMap::new();
        let mut node_to_object = BTreeMap::new();
        for &node_id in document.nodes.keys() {
            let obj = blueprint::RuntimeObjectHandle {
                owner,
                object: node_id.into_raw(),
                kind: blueprint::ObjectKind::UiWidget,
                generation: 1,
            };
            object_to_node.insert(obj, node_id);
            node_to_object.insert(node_id, obj);
        }

        Ok(Some(Self {
            program,
            definition: def.clone(),
            variables,
            binding_to_node,
            object_to_node,
            node_to_object,
            plot_named_annotations: BTreeMap::new(),
            owner,
            instance,
            next_seq: 800_000,
        }))
    }

    fn run_entry(
        &mut self,
        driver: &mut RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
        entry: blueprint::EntryKey,
        args: blueprint::NamedValues,
        dynamically_numeric_labels: &mut BTreeSet<UiNodeId>,
    ) -> Result<(), String> {
        use blueprint::{ExecutionLimits, InvocationScope, InvocationState, ProgramInvocation};
        use cell_id::SequenceIdGenerator;
        let mut ids = SequenceIdGenerator::new(self.next_seq);
        self.next_seq += 16;
        let scope = InvocationScope {
            run: self.owner.run,
            owner: self.owner,
            instance: self.instance,
            invocation: ids.generate(),
            task: ids.generate(),
        };
        let mut host = HeadlessUiBlueprintHost {
            driver,
            variables: &mut self.variables,
            binding_to_node: &self.binding_to_node,
            object_to_node: &self.object_to_node,
            node_to_object: &self.node_to_object,
            specs: blueprint::builtin_operation_specs(),
            dynamically_numeric_labels,
            plot_named_annotations: &mut self.plot_named_annotations,
            logs: Vec::new(),
        };
        let mut vm = ProgramInvocation::new_synchronous_prepared(
            self.program.clone(),
            entry,
            scope,
            args,
            ExecutionLimits {
                steps: 50_000,
                ..Default::default()
            },
        )
        .map_err(|e| format!("{e:?}"))?;
        match vm.step(&mut host, 50_000).state {
            InvocationState::Completed(_) => Ok(()),
            InvocationState::Faulted(f) => Err(format!("handler faulted: {f:?}")),
            other => Err(format!("handler did not complete synchronously: {other:?}")),
        }
    }

    fn run_handler(
        &mut self,
        driver: &mut RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
        handler: &blueprint_definition::EventHandlerDeclaration,
        args: blueprint::NamedValues,
        dynamically_numeric_labels: &mut BTreeSet<UiNodeId>,
    ) -> Result<(), String> {
        self.run_entry(
            driver,
            blueprint::EntryKey::Handler(handler.id),
            args,
            dynamically_numeric_labels,
        )
    }

    fn run_initial_handlers(
        &mut self,
        driver: &mut RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
        dynamically_numeric_labels: &mut BTreeSet<UiNodeId>,
    ) -> (usize, Vec<String>) {
        let mut entries: Vec<blueprint::EntryKey> = Vec::new();
        let mut seen: BTreeSet<blueprint::EntryKey> = BTreeSet::new();
        for &entry in &self.program.program().startup {
            if seen.insert(entry) {
                entries.push(entry);
            }
        }
        for h in &self.definition.handlers {
            if matches!(
                h.host_event.as_str(),
                "lifecycle.start" | "BeginPlay" | "ui.ready" | "ui.mount"
            ) {
                let key = blueprint::EntryKey::Handler(h.id);
                if seen.insert(key) {
                    entries.push(key);
                }
            }
        }
        let mut ran = 0usize;
        let mut errors = Vec::new();
        for entry in entries {
            match self.run_entry(
                driver,
                entry,
                blueprint::NamedValues::new(),
                dynamically_numeric_labels,
            ) {
                Ok(()) => ran += 1,
                Err(err) => errors.push(err),
            }
        }
        (ran, errors)
    }

    fn dispatch_ui_event(
        &mut self,
        driver: &mut RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
        event: &RuntimeUiEvent,
        dynamically_numeric_labels: &mut BTreeSet<UiNodeId>,
    ) -> (usize, Vec<String>) {
        let event_name = match event.kind {
            RuntimeUiEventKind::Activated => "ui.activate",
            RuntimeUiEventKind::ValueChanged => "ui.value_changed",
            RuntimeUiEventKind::EditConfirmed => "ui.edit_confirmed",
            RuntimeUiEventKind::Submitted => "ui.submitted",
            RuntimeUiEventKind::PlotPointDragged => "plot.point_dragged",
            RuntimeUiEventKind::PlotViewRequested => return (0, Vec::new()),
        };
        let matching_bindings: BTreeSet<_> = self
            .binding_to_node
            .iter()
            .filter_map(|(&bid, &nid)| (nid == event.source).then_some(bid))
            .collect();
        let handlers: Vec<_> = self
            .definition
            .handlers
            .iter()
            .filter(|h| {
                h.host_event == event_name
                    && h.target
                        .is_none_or(|b| matching_bindings.contains(&b))
            })
            .cloned()
            .collect();
        let mut ran = 0usize;
        let mut errors = Vec::new();
        for handler in handlers {
            let mut args = blueprint::NamedValues::new();
            if let Some(ev_decl) = self
                .definition
                .events
                .iter()
                .find(|e| e.id == handler.event)
            {
                for param in &ev_decl.parameters {
                    if param.name == "value"
                        && let Some(val) = event.value.as_ref()
                    {
                        let bp_val = ui_value_to_bp(val);
                        let cast = match (&param.data_type, &bp_val) {
                            (blueprint_definition::PinType::Number, blueprint::Value::Int(i)) => {
                                blueprint::Value::Float(*i as f64)
                            }
                            (
                                blueprint_definition::PinType::Integer,
                                blueprint::Value::Float(f),
                            ) => blueprint::Value::Int(f.round() as i64),
                            (blueprint_definition::PinType::String, _) => {
                                blueprint::Value::Str(bp_val.to_string_lossy())
                            }
                            (blueprint_definition::PinType::Text, _) => {
                                blueprint::Value::Text(bp_val.to_string_lossy())
                            }
                            _ => bp_val,
                        };
                        args.insert(param.id, cast);
                    }
                }
            }
            match self.run_handler(driver, &handler, args, dynamically_numeric_labels) {
                Ok(()) => ran += 1,
                Err(err) => errors.push(err),
            }
        }
        (ran, errors)
    }

    fn apply_property_bindings(
        &self,
        bindings: &[cell_ui::binding::UiPropertyBinding],
        driver: &mut RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
        dynamically_numeric_labels: &mut BTreeSet<UiNodeId>,
    ) {
        use cell_ui::binding::{UiBindableProperty, UiBindingSource, format_bound_number};
        for binding in bindings {
            let value = match &binding.source {
                UiBindingSource::Variable { variable } => self.variables.get(variable).cloned(),
                UiBindingSource::PureFunction { function, output } => {
                    let mut ids = cell_id::SystemIdGenerator;
                    let scope = blueprint::InvocationScope {
                        run: self.owner.run,
                        owner: self.owner,
                        instance: self.instance,
                        invocation: ids.generate(),
                        task: ids.generate(),
                    };
                    let mut vars = self.variables.clone();
                    let mut dummy_annotations = BTreeMap::new();
                    let mut host = HeadlessUiBlueprintHost {
                        driver,
                        variables: &mut vars,
                        binding_to_node: &self.binding_to_node,
                        object_to_node: &self.object_to_node,
                        node_to_object: &self.node_to_object,
                        specs: blueprint::builtin_operation_specs(),
                        dynamically_numeric_labels,
                        plot_named_annotations: &mut dummy_annotations,
                        logs: Vec::new(),
                    };
                    blueprint::ProgramInvocation::new_synchronous_prepared(
                        self.program.clone(),
                        blueprint::EntryKey::Function(*function),
                        scope,
                        blueprint::NamedValues::new(),
                        blueprint::ExecutionLimits {
                            steps: 10_000,
                            ..Default::default()
                        },
                    )
                    .ok()
                    .and_then(|mut vm| match vm.step(&mut host, 10_000).state {
                        blueprint::InvocationState::Completed(outputs) => {
                            outputs.get(output).cloned()
                        }
                        _ => None,
                    })
                }
            };
            let Some(val) = value else {
                continue;
            };
            match binding.property {
                UiBindableProperty::Text => {
                    let text = match &val {
                        blueprint::Value::Float(f) => {
                            if binding.format.is_none() {
                                dynamically_numeric_labels.insert(binding.target);
                            }
                            format_bound_number(*f, binding.format.as_deref())
                        }
                        blueprint::Value::Int(i) => {
                            if binding.format.is_none() {
                                dynamically_numeric_labels.insert(binding.target);
                            }
                            format_bound_number(*i as f64, binding.format.as_deref())
                        }
                        blueprint::Value::Text(s) | blueprint::Value::Str(s) => s.clone(),
                        other => other.to_string_lossy(),
                    };
                    let _ = driver.set_text(binding.target, &text);
                }
                UiBindableProperty::Value => {
                    if let Ok(ui_val) = bp_value_to_ui(&val) {
                        let _ = driver.set_value(binding.target, ui_val);
                    }
                }
                UiBindableProperty::Visible => {
                    if let Some(blueprint::Value::Bool(vis)) =
                        val.cast_to(&blueprint::ValueType::Bool)
                    {
                        let _ = driver.set_visible(binding.target, vis);
                    }
                }
                UiBindableProperty::Enabled => {
                    if let Some(blueprint::Value::Bool(en)) =
                        val.cast_to(&blueprint::ValueType::Bool)
                    {
                        let _ = driver.set_enabled(binding.target, en);
                    }
                }
                UiBindableProperty::Class => {
                    let cls = match &val {
                        blueprint::Value::Text(s) | blueprint::Value::Str(s) => s.clone(),
                        other => other.to_string_lossy(),
                    };
                    let _ = driver.set_class(binding.target, &cls);
                }
            }
        }
    }
}

/// Evaluate representative checkpoints and compute residual against sampled curve segments.
fn interpolate_sampled_y(sampled: &math::plot::SampledCurve, x: f64) -> Option<f64> {
    let mut best_dist = f64::INFINITY;
    let mut best_y = None;
    for seg in &sampled.segments {
        for win in seg.windows(2) {
            let (p0, p1) = (win[0], win[1]);
            let min_x = p0.x.min(p1.x);
            let max_x = p0.x.max(p1.x);
            if x >= min_x - 1e-9 && x <= max_x + 1e-9 {
                let dx = p1.x - p0.x;
                let y = if dx.abs() < 1e-12 {
                    0.5 * (p0.y + p1.y)
                } else {
                    let t = ((x - p0.x) / dx).clamp(0.0, 1.0);
                    p0.y + (p1.y - p0.y) * t
                };
                if y.is_finite() {
                    return Some(y);
                }
            }
        }
        for p in seg {
            let d = (p.x - x).abs();
            if d < best_dist && p.y.is_finite() {
                best_dist = d;
                best_y = Some(p.y);
            }
        }
    }
    best_y
}

struct PurePreviewHost {
    variables: BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
}

impl blueprint::Host for PurePreviewHost {
    fn variable_get(
        &mut self,
        _: &blueprint::InvocationScope,
        variable: blueprint_definition::VariableId,
    ) -> Result<blueprint::Value, String> {
        self.variables
            .get(&variable)
            .cloned()
            .ok_or_else(|| format!("pure plot preview variable `{variable}` not found"))
    }
    fn variable_set(
        &mut self,
        _: &blueprint::InvocationScope,
        _: blueprint_definition::VariableId,
        _: blueprint::Value,
    ) -> Result<(), String> {
        Err("pure plot preview cannot write variables".into())
    }
    fn self_value(
        &mut self,
        scope: &blueprint::InvocationScope,
    ) -> Result<blueprint::Value, String> {
        Ok(blueprint::Value::Handle(blueprint::RuntimeHandle::Instance(
            scope.instance,
        )))
    }
    fn operation_spec(&self, _: blueprint::HostOperation) -> Option<blueprint::HostOperationSpec> {
        None
    }
    fn state_epoch(&self, _: &blueprint::InvocationScope) -> u64 {
        0
    }
    fn query(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("pure plot preview cannot run host queries".into())
    }
    fn command(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("pure plot preview cannot run host commands".into())
    }
    fn begin_task(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostTaskHandle, String> {
        Err("pure plot preview cannot start host tasks".into())
    }
    fn library_function(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        binding: &blueprint::CompiledLibraryCall,
        arguments: blueprint::NamedValues,
    ) -> Result<blueprint::NamedValues, blueprint::LibraryCallError> {
        crate::builtin_function_libraries::invoke(
            crate::builtin_function_libraries::catalog(),
            binding,
            arguments,
        )
    }
}

fn preview_plot_view(
    node: Option<&cell_ui::UiLayoutNode<cell_project::ProjectDomainAssetReference>>,
) -> ([f64; 2], [f64; 2]) {
    let mut x = [-10.0_f64, 10.0];
    let mut y = [-6.0_f64, 6.0];
    if let Some(node) = node {
        let parse = |key: &str| -> Option<f64> {
            node.attributes
                .get(key)
                .and_then(|raw| raw.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        if let Some(v) = parse("x-min") {
            x[0] = v;
        }
        if let Some(v) = parse("x-max") {
            x[1] = v;
        }
        if let Some(v) = parse("y-min") {
            y[0] = v;
        }
        if let Some(v) = parse("y-max") {
            y[1] = v;
        }
    }
    if x[0] >= x[1] {
        x = [-10.0, 10.0];
    }
    if y[0] >= y[1] {
        y = [-6.0, 6.0];
    }
    (x, y)
}

fn compile_pure_preview_program(
    asset: AssetId,
    document_revision: u64,
    definition: &blueprint_definition::BlueprintDefinition,
) -> Result<std::sync::Arc<blueprint::PreparedProgram>, String> {
    use blueprint_definition::{FunctionPurity, InterfaceKind};
    let mut pure_def = blueprint_definition::BlueprintDefinition::new(definition.id);
    pure_def.types = definition.types.clone();
    pure_def.variables = definition.variables.clone();
    pure_def.library_imports = definition.library_imports.clone();
    let mut keep_graphs = BTreeSet::new();
    for iface in &definition.interfaces {
        if iface.kind == InterfaceKind::Function && iface.purity == FunctionPurity::Pure {
            if let Some(graph_id) = iface.graph {
                keep_graphs.insert(graph_id);
            }
            pure_def.interfaces.push(iface.clone());
        }
    }
    if pure_def.interfaces.is_empty() {
        return Err("no pure scalar functions declared in inline blueprint".into());
    }
    for graph in &definition.graphs {
        if keep_graphs.contains(&graph.id) {
            pure_def.graphs.push(graph.clone());
        }
    }
    let owner = blueprint::SourceOwner {
        project: asset.into_raw(),
        resource: asset.into_raw(),
        definition: pure_def.id,
    };
    let source = blueprint::DefinitionSourceKey {
        resource: blueprint::FrozenResourceRef {
            project: asset.into_raw(),
            resource: asset.into_raw(),
            kind: blueprint::ResourceKind::Ui,
            version: blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision,
                fingerprint: [0; 32],
            },
        },
        definition: pure_def.id,
    };
    let compiled = blueprint_editor::compile_definition(blueprint_editor::CompileDefinitionInput {
        owner,
        source,
        definition: &pure_def,
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: crate::builtin_function_libraries::catalog(),
        module: blueprint_editor::CompileModuleKind::Utility,
    })
    .map_err(|err| format!("plot curve pure function compile error: {err:?}"))?;
    blueprint::PreparedProgram::prepare(std::sync::Arc::new(compiled))
        .map_err(|err| format!("plot curve program prepare error: {err:?}"))
}

struct EvaluatedCurveOutcome {
    sampled: math::plot::SampledCurve,
    x_range: [f64; 2],
    y_range: Option<[f64; 2]>,
    point_count: usize,
    max_residual: f64,
    check_points: Vec<Value>,
}

fn evaluate_pure_point(
    prepared_program: &std::sync::Arc<blueprint::PreparedProgram>,
    curve: &cell_ui::plot::PlotCurveBinding,
    param_values: &blueprint::NamedValues,
    x: f64,
    ids: &mut cell_id::SequenceIdGenerator,
    run: blueprint::RunId,
    owner: blueprint::OwnerHandle,
    instance: blueprint::InstanceHandle,
    host: &mut PurePreviewHost,
) -> Result<Option<f64>, String> {
    use blueprint::{
        EntryKey, ExecutionLimits, InvocationScope, InvocationState, ProgramInvocation,
        Value as BpValue,
    };
    let mut args = param_values.clone();
    args.insert(curve.x, BpValue::Float(x));
    let scope = InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let mut vm = ProgramInvocation::new_synchronous_prepared(
        prepared_program.clone(),
        EntryKey::Function(curve.function),
        scope,
        args,
        ExecutionLimits {
            steps: 10_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("failed to start curve function VM: {e:?}"))?;
    match vm.step(host, 10_000).state {
        InvocationState::Completed(outputs) => {
            let valid = curve
                .valid
                .map(|valid_port| matches!(outputs.get(&valid_port), Some(BpValue::Bool(true))))
                .unwrap_or(true);
            if !valid {
                Ok(None)
            } else if let Some(BpValue::Float(y)) = outputs.get(&curve.y) {
                Ok(y.is_finite().then_some(*y))
            } else {
                Ok(None)
            }
        }
        InvocationState::Faulted(f) => Err(format!("curve function faulted at x={x}: {f:?}")),
        other => Err(format!("curve function did not complete at x={x}: {other:?}")),
    }
}

fn evaluate_single_curve(
    prepared_program: &std::sync::Arc<blueprint::PreparedProgram>,
    definition: &blueprint_definition::BlueprintDefinition,
    slot: &blueprint_definition::BehaviorSlot<
        cell_project::ProjectDomainAssetReference,
        cell_ui::UiBehaviorTarget,
    >,
    live_variables: Option<&BTreeMap<blueprint_definition::VariableId, blueprint::Value>>,
    curve: &cell_ui::plot::PlotCurveBinding,
    x_view: [f64; 2],
    y_view: [f64; 2],
    pixels: Vec2,
) -> Result<EvaluatedCurveOutcome, String> {
    use blueprint::{NamedValues, NumericFunctionSelector, Value as BpValue, checked_numeric_function};
    use blueprint_definition::AuthorValue;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use math::plot::{FunctionSampler, Sample, SamplingConfig};

    let checked = checked_numeric_function(
        prepared_program.clone(),
        NumericFunctionSelector {
            function: curve.function,
            x: curve.x,
            y: curve.y,
            valid: curve.valid,
        },
    )
    .map_err(|e| format!("plot curve signature check failed: {e:?}"))?;

    let mut param_values = NamedValues::new();
    for (&port_id, &var_id) in &curve.parameters {
        let num = if let Some(BpValue::Float(f)) = live_variables.and_then(|m| m.get(&var_id)) {
            *f
        } else if let Some(BpValue::Int(i)) = live_variables.and_then(|m| m.get(&var_id)) {
            *i as f64
        } else {
            let author_val = slot
                .initial_values
                .get(&var_id)
                .or_else(|| {
                    definition
                        .variables
                        .iter()
                        .find(|v| v.id == var_id)
                        .map(|v| &v.default)
                })
                .ok_or_else(|| format!("curve parameter variable `{var_id}` not found"))?;
            let AuthorValue::Number(num) = *author_val else {
                return Err(format!(
                    "curve parameter variable `{var_id}` must be Number, got {author_val:?}"
                ));
            };
            num
        };
        if !num.is_finite() {
            return Err(format!("curve parameter variable `{var_id}` is non-finite"));
        }
        param_values.insert(port_id, BpValue::Float(num));
    }
    checked
        .validate_parameters(&param_values)
        .map_err(|e| format!("curve parameter validation failed: {e:?}"))?;

    let x_range = if let Some(domain) = curve.domain {
        [x_view[0].max(domain[0]), x_view[1].min(domain[1])]
    } else {
        x_view
    };
    if x_range[0] >= x_range[1] {
        return Ok(EvaluatedCurveOutcome {
            sampled: math::plot::SampledCurve::default(),
            x_range,
            y_range: None,
            point_count: 0,
            max_residual: 0.0,
            check_points: Vec::new(),
        });
    }

    let config = SamplingConfig {
        x: x_range,
        y: y_view,
        pixels: [pixels.x.max(120.0) as f64, pixels.y.max(80.0) as f64],
        max_evaluations: 256,
        tolerance: 0.35,
        ..Default::default()
    };
    let mut sampler = FunctionSampler::new(config)
        .map_err(|e| format!("failed to initialize curve sampler: {e:?}"))?;
    let mut ids = SequenceIdGenerator::new(900_000);
    let run = ids.generate();
    let owner = blueprint::OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = blueprint::InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    let mut preview_variables = BTreeMap::new();
    for var in &definition.variables {
        let av = slot.initial_values.get(&var.id).unwrap_or(&var.default);
        preview_variables.insert(var.id, author_value_to_bp(av));
    }
    if let Some(live) = live_variables {
        for (&var_id, val) in live {
            preview_variables.insert(var_id, val.clone());
        }
    }
    let mut host = PurePreviewHost {
        variables: preview_variables,
    };

    while let Some(x) = sampler.next_x() {
        let eval_y = evaluate_pure_point(
            prepared_program,
            curve,
            &param_values,
            x,
            &mut ids,
            run,
            owner,
            instance,
            &mut host,
        )?;
        let sample = match eval_y {
            Some(y) => Sample::from_finite(y),
            None => Sample::gap(),
        };
        sampler
            .submit(sample)
            .map_err(|e| format!("sampler submit failed: {e:?}"))?;
    }

    let sampled = sampler
        .finish()
        .map_err(|e| format!("sampler finish failed: {e:?}"))?;

    let mut point_count = 0usize;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for seg in &sampled.segments {
        point_count += seg.len();
        for pt in seg {
            if pt.y.is_finite() {
                y_min = y_min.min(pt.y);
                y_max = y_max.max(pt.y);
            }
        }
    }
    let y_range = (y_min.is_finite() && y_max.is_finite()).then_some([y_min, y_max]);

    // 5-point representative checkpoint residual self-check (D8).
    let mut max_residual = 0.0_f64;
    let mut check_points = Vec::with_capacity(5);
    for frac in [0.1_f64, 0.3, 0.5, 0.7, 0.9] {
        let x = x_range[0] + (x_range[1] - x_range[0]) * frac;
        let expected_y = evaluate_pure_point(
            prepared_program,
            curve,
            &param_values,
            x,
            &mut ids,
            run,
            owner,
            instance,
            &mut host,
        )?;
        let sampled_y = interpolate_sampled_y(&sampled, x);
        let residual = match (sampled_y, expected_y) {
            (Some(sy), Some(ey)) => {
                let r = (sy - ey).abs();
                max_residual = max_residual.max(r);
                Some(r)
            }
            _ => None,
        };
        check_points.push(json!({
            "x": x,
            "y": sampled_y,
            "expected_y": expected_y,
            "residual": residual,
        }));
    }

    Ok(EvaluatedCurveOutcome {
        sampled,
        x_range,
        y_range,
        point_count,
        max_residual,
        check_points,
    })
}

fn evaluate_inline_plot_curves(
    asset: AssetId,
    document_revision: u64,
    attachment: Option<
        &blueprint_definition::BehaviorAttachment<
            cell_project::ProjectDomainAssetReference,
            cell_ui::UiBehaviorTarget,
        >,
    >,
    live_variables: Option<&BTreeMap<blueprint_definition::VariableId, blueprint::Value>>,
    plot_view_overrides: Option<&BTreeMap<UiNodeId, cell_ui_eui::plot::View>>,
    nodes: &BTreeMap<UiNodeId, cell_ui::UiLayoutNode<cell_project::ProjectDomainAssetReference>>,
    prepared: &PreparedUiDocument<cell_project::ProjectDomainAssetReference>,
    scene: &mut eui::UiScene,
    widget_map: &BTreeMap<UiNodeId, eui::WidgetId>,
) -> (usize, Vec<Value>, Vec<PlotCurveDiagnosticInput>) {
    if prepared.plot_curves.is_empty() {
        return (0, Vec::new(), Vec::new());
    }
    let inline = attachment.and_then(|att| {
        att.inline_definition()
            .map(|def| (att.slot_id, def, &att.slot))
    });
    let compiled_result = match inline.as_ref() {
        Some((_, def, _)) => compile_pure_preview_program(asset, document_revision, def),
        None => Err("UI document has no inline behavior attachment for plot curves".into()),
    };

    let mut evaluated = 0usize;
    let mut reports = Vec::with_capacity(prepared.plot_curves.len());
    let mut diag_errors = Vec::new();

    for curve in &prepared.plot_curves {
        let target_name = nodes
            .get(&curve.target)
            .and_then(|n| (!n.name.is_empty()).then(|| n.name.clone()));
        let Some(&widget_id) = widget_map.get(&curve.target) else {
            let err = format!("target Plot widget `{}` not materialized in scene", curve.target);
            diag_errors.push(PlotCurveDiagnosticInput {
                curve_id: curve.id.to_string(),
                target: curve.target,
                target_name: target_name.clone(),
                label: curve.label.clone(),
                error: err.clone(),
            });
            reports.push(json!({
                "id": curve.id.to_string(),
                "target": curve.target.to_string(),
                "target_name": target_name,
                "label": curve.label,
                "status": "compile_error",
                "point_count": 0,
                "max_residual": Value::Null,
                "check_points": [],
                "compile_error": err,
            }));
            continue;
        };
        let pixels = scene
            .with_widget(widget_id, cell_ui_eui::plot::pixels)
            .flatten()
            .unwrap_or(Vec2::new(600.0, 320.0));
        let (x_view, y_view) = plot_view_overrides
            .and_then(|m| m.get(&curve.target))
            .map(|v| (v.x, v.y))
            .unwrap_or_else(|| preview_plot_view(nodes.get(&curve.target)));

        let eval_res: Result<EvaluatedCurveOutcome, String> = match (&inline, &compiled_result) {
            (Some((slot_id, def, slot)), Ok(program)) => {
                if curve.behavior_slot != *slot_id || curve.definition != def.id {
                    Err(format!(
                        "plot curve references behavior_slot `{}` / definition `{}` which does not match inline attachment `{slot_id}` / `{}`",
                        curve.behavior_slot, curve.definition, def.id
                    ))
                } else {
                    evaluate_single_curve(
                        program,
                        def,
                        slot,
                        live_variables,
                        curve,
                        x_view,
                        y_view,
                        pixels,
                    )
                }
            }
            (_, Err(compile_err)) => Err(compile_err.clone()),
            (None, _) => Err("no inline behavior attachment found for plot curve".into()),
        };

        match eval_res {
            Ok(outcome) => {
                let [r, g, b, a] = curve.color.map(|c| (c * 255.0).round() as u8);
                let color = math::Color32::from_rgba_unmultiplied(r, g, b, a);
                let is_limited = outcome.sampled.limited;
                let status_enum = if is_limited {
                    cell_ui_eui::plot::Status::Limited
                } else {
                    cell_ui_eui::plot::Status::Ready
                };
                let applied = scene
                    .with_widget_mut(widget_id, |widget| {
                        let key = curve.id.to_string();
                        cell_ui_eui::plot::set_curve(
                            widget,
                            &key,
                            &curve.label,
                            color,
                            std::sync::Arc::new(outcome.sampled),
                            true,
                            status_enum,
                        )
                        .and_then(|()| {
                            let line_style = match curve.line_style {
                                cell_ui::plot::PlotLineStyle::Solid => {
                                    cell_ui_eui::plot::LineStyle::Solid
                                }
                                cell_ui::plot::PlotLineStyle::Dashed => {
                                    cell_ui_eui::plot::LineStyle::Dashed
                                }
                                cell_ui::plot::PlotLineStyle::Dotted => {
                                    cell_ui_eui::plot::LineStyle::Dotted
                                }
                            };
                            cell_ui_eui::plot::set_curve_style(
                                widget,
                                &key,
                                curve.stroke_width,
                                line_style,
                            )
                        })
                        .is_ok()
                    })
                    .unwrap_or(false);
                if applied {
                    evaluated += 1;
                }
                reports.push(json!({
                    "id": curve.id.to_string(),
                    "target": curve.target.to_string(),
                    "target_name": target_name,
                    "label": curve.label,
                    "status": if is_limited { "limited" } else { "ok" },
                    "point_count": outcome.point_count,
                    "x_range": outcome.x_range,
                    "y_range": outcome.y_range,
                    "max_residual": outcome.max_residual,
                    "check_points": outcome.check_points,
                    "compile_error": Value::Null,
                }));
            }
            Err(err) => {
                let _ = scene.with_widget_mut(widget_id, |widget| {
                    let _ = cell_ui_eui::plot::set_saved_curve_legend(
                        widget,
                        &curve.id.to_string(),
                        &curve.label,
                        curve.color,
                    );
                });
                diag_errors.push(PlotCurveDiagnosticInput {
                    curve_id: curve.id.to_string(),
                    target: curve.target,
                    target_name: target_name.clone(),
                    label: curve.label.clone(),
                    error: err.clone(),
                });
                reports.push(json!({
                    "id": curve.id.to_string(),
                    "target": curve.target.to_string(),
                    "target_name": target_name,
                    "label": curve.label,
                    "status": "compile_error",
                    "point_count": 0,
                    "x_range": x_view,
                    "y_range": Value::Null,
                    "max_residual": Value::Null,
                    "check_points": [],
                    "compile_error": err,
                }));
            }
        }
    }

    (evaluated, reports, diag_errors)
}

fn apply_plot_annotations(
    document: &LayoutDocument,
    dynamic_annotations: Option<
        &BTreeMap<UiNodeId, BTreeMap<String, cell_ui_eui::plot::Annotation>>,
    >,
    scene: &mut eui::UiScene,
    widget_map: &BTreeMap<UiNodeId, eui::WidgetId>,
) -> bool {
    let mut applied = false;
    for (node_id, node) in &document.nodes {
        if node.tag != "Plot" {
            continue;
        }
        let Some(&widget_id) = widget_map.get(node_id) else {
            continue;
        };
        let mut merged: Vec<cell_ui_eui::plot::Annotation> = Vec::new();
        if let Some(raw) = node.attributes.get("annotations")
            && let Ok(items) = cell_ui_eui::plot::parse_annotations_attr(raw)
        {
            merged.extend(items);
        }
        if let Some(dyn_map) = dynamic_annotations.and_then(|m| m.get(node_id)) {
            merged.extend(dyn_map.values().cloned());
        }
        if !merged.is_empty() {
            applied |= scene
                .with_widget_mut(widget_id, |widget| {
                    cell_ui_eui::plot::set_annotations(widget, merged).is_ok()
                })
                .unwrap_or(false);
        }
    }
    applied
}

fn count_non_bg_pixels(
    rgba: &[u8],
    width: u32,
    height: u32,
    bg: [u8; 4],
    region: Option<ScreenshotRegion>,
) -> (usize, usize) {
    let (x0, y0, x1, y1) = if let Some(r) = region {
        let x0 = (r.x.floor().max(0.0) as u32).min(width);
        let y0 = (r.y.floor().max(0.0) as u32).min(height);
        let x1 = ((r.x + r.width).ceil().max(0.0) as u32).min(width);
        let y1 = ((r.y + r.height).ceil().max(0.0) as u32).min(height);
        (x0, y0, x1, y1)
    } else {
        (0, 0, width, height)
    };
    let mut non_bg = 0usize;
    let mut total = 0usize;
    for y in y0..y1 {
        let row = (y as usize) * (width as usize) * 4;
        for x in x0..x1 {
            let i = row + (x as usize) * 4;
            if i + 3 < rgba.len() {
                total += 1;
                if rgba[i].abs_diff(bg[0]) > 2
                    || rgba[i + 1].abs_diff(bg[1]) > 2
                    || rgba[i + 2].abs_diff(bg[2]) > 2
                {
                    non_bg += 1;
                }
            }
        }
    }
    (non_bg, total)
}

fn encode_with_optional_scale(
    rgba: Vec<u8>,
    raster_w: u32,
    raster_h: u32,
    region: Option<ScreenshotRegion>,
    scale: f32,
    req: &HeadlessUiPreviewRequest,
) -> Result<super::screenshot_protocol::EncodedScreenshot, BridgeError> {
    let mut sr = req.screenshot_request(region);
    // Apply 1x-capped output scaling when caller explicitly sets `scale != 1.0`.
    if (scale - 1.0).abs() > 1e-3 {
        let base_w = region.map_or(raster_w as f32, |r| r.width);
        let base_h = region.map_or(raster_h as f32, |r| r.height);
        let target_w = ((base_w * scale).round() as u32).clamp(1, 4096);
        let target_h = ((base_h * scale).round() as u32).clamp(1, 4096);
        if scale < 1.0 {
            sr.max_width = Some(sr.max_width.map_or(target_w, |m| m.min(target_w)).max(64));
            sr.max_height = Some(sr.max_height.map_or(target_h, |m| m.min(target_h)).max(64));
        }
    }
    encode_screenshot_png(rgba, raster_w, raster_h, 1.0, &sr)
}

/// Render a validated UI layout document offscreen to PNG + widget layout bounds +
/// Plot curve residual self-check + unified 4+1 diagnostics.
pub fn render_ui_document_preview(
    asset: AssetId,
    document_revision: u64,
    bytes: &[u8],
    request: &HeadlessUiPreviewRequest,
) -> Result<Value, BridgeError> {
    request.validate()?;
    let adapter = UiProjectAdapter::new();
    let document = adapter.decode_layout(bytes).map_err(|error| {
        BridgeError::new(
            "invalid_request",
            format!("failed to decode UI document: {error}"),
        )
    })?;

    let registry = cell_ui_eui::author_registry();
    let lowered_parts = UiTree {
        root: document.root,
        nodes: &document.nodes,
        title: &document.title,
        stylesheet: &document.stylesheet,
    }
    .parts(&registry, LayoutBudget::default())
    .map_err(|error| BridgeError::new("internal", format!("failed to lower UI document: {error}")))?;

    let prepared = PreparedUiDocument::from_lowered_parts_with_bindings(
        document.root,
        &document.nodes,
        &document.stylesheet,
        &document.public_slots,
        &document.plot_curves,
        &document.property_bindings,
        document_revision,
        document.attachment.as_ref().map(|a| a.slot_id.into_raw()),
        lowered_parts,
    )
    .map_err(|error| {
        BridgeError::new("internal", format!("failed to prepare UI document: {error}"))
    })?;

    let theme_name = request.effective_theme_name();
    let theme = match theme_name {
        "light" => Theme::light(),
        _ => Theme::dark(),
    };
    let width = request.effective_width();
    let height = request.effective_height();
    let viewport = Vec2::new(width as f32, height as f32);
    let mut dynamically_numeric_labels: BTreeSet<UiNodeId> = BTreeSet::new();
    let mut initial_eval_handlers = 0usize;
    let mut initial_eval_errors: Vec<String> = Vec::new();
    let mut live_variables_snapshot: Option<
        BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
    > = None;

    // If `eval_initial` is enabled and there is an inline behavior attachment with startup handlers,
    // execute them in a `RuntimeUiInstance` so labels/values/variables reflect true initial runtime state.
    let mut runtime_overrides_text: BTreeMap<UiNodeId, String> = BTreeMap::new();
    let mut runtime_overrides_value: BTreeMap<UiNodeId, UiValue> = BTreeMap::new();
    let mut runtime_overrides_class: BTreeMap<UiNodeId, String> = BTreeMap::new();
    let mut live_plot_annotations: Option<
        BTreeMap<UiNodeId, BTreeMap<String, cell_ui_eui::plot::Annotation>>,
    > = None;
    if request.effective_eval_initial() && document.attachment.is_some() {
        match CompiledInlineBehavior::try_compile(asset, document_revision, &document) {
            Ok(Some(mut behavior)) => {
                if let Ok(mut driver) = RuntimeUiInstance::build(
                    &prepared,
                    &registry,
                    eui::FontAtlas::default_shared(),
                    eui::UiTextureAtlas::default_shared(),
                    theme,
                ) {
                    let _ = driver.set_input_gate(RuntimeInputGate::Running);
                    let _ = driver.set_host_focus(true);
                    let _ = driver.arrange(viewport);
                    let (ran, errs) =
                        behavior.run_initial_handlers(&mut driver, &mut dynamically_numeric_labels);
                    behavior.apply_property_bindings(
                        &document.property_bindings,
                        &mut driver,
                        &mut dynamically_numeric_labels,
                    );
                    initial_eval_handlers = ran;
                    initial_eval_errors = errs;
                    live_variables_snapshot = Some(behavior.variables.clone());
                    if !behavior.plot_named_annotations.is_empty() {
                        live_plot_annotations = Some(behavior.plot_named_annotations.clone());
                    }
                    if ran > 0 || !document.property_bindings.is_empty() {
                        for &nid in document.nodes.keys() {
                            if let Ok(t) = driver.get_text(nid) {
                                runtime_overrides_text.insert(nid, t);
                            }
                            if let Ok(v) = driver.get_value(nid) {
                                runtime_overrides_value.insert(nid, v);
                            }
                            if let Ok(c) = driver.get_class(nid) {
                                runtime_overrides_class.insert(nid, c);
                            }
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(err) => {
                initial_eval_errors.push(err);
            }
        }
    }

    let placeholder =
        |_node: &PreparedUiNode, _res: &cell_project::ProjectDomainAssetReference| -> eui::WidgetRef {
            Box::new(Panel::new())
        };
    let mut built = PreparedUiScene::build_with_author_visibility(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        theme,
        false,
        true,
        Some(&placeholder),
    )
    .map_err(|error| BridgeError::new("internal", format!("failed to build UI scene: {error}")))?;

    // Mirror any initial-eval Blueprint text/value updates into the preview scene.
    for (nid, text) in &runtime_overrides_text {
        if let Some(&wid) = built.widgets.get(nid) {
            let _ = built.scene.with_widget_mut(wid, |w| {
                if let Some(lbl) = w.as_any_mut().downcast_mut::<eui::Label>() {
                    lbl.set_text(text);
                } else if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                    btn.set_label(text);
                } else if let Some(inp) = w.as_any_mut().downcast_mut::<eui::TextInput>() {
                    inp.set_text_silent(text);
                }
            });
        }
    }
    for (nid, val) in &runtime_overrides_value {
        if let Some(&wid) = built.widgets.get(nid)
            && let UiValue::Number(n) = val
        {
            let _ = built.scene.with_widget_mut(wid, |w| {
                if let Some(slider) = w.as_any_mut().downcast_mut::<eui::Slider>() {
                    slider.set_value(*n as f32);
                }
            });
        }
    }

    for (nid, cls) in &runtime_overrides_class {
        if let Some(&wid) = built.widgets.get(nid) {
            let _ = built.output.restyle_widget_classes(
                &mut built.scene,
                wid,
                &built.stylesheet,
                &theme,
                cls,
            );
        }
    }

    built.scene.update(viewport, UiInput::default());

    let applied_annotations = apply_plot_annotations(
        &document,
        live_plot_annotations.as_ref(),
        &mut built.scene,
        &built.widgets,
    );

    let (plot_curves_evaluated, plot_curves, plot_curve_errors) = evaluate_inline_plot_curves(
        asset,
        document_revision,
        document.attachment.as_ref(),
        live_variables_snapshot.as_ref(),
        None,
        &document.nodes,
        &prepared,
        &mut built.scene,
        &built.widgets,
    );
    if !prepared.plot_curves.is_empty() || applied_annotations || initial_eval_handlers > 0 {
        built.scene.update(viewport, UiInput::default());
    }

    // Resolve optional node-level crop (`node_ref`).
    let mut crop_region: Option<ScreenshotRegion> = None;
    let mut crop_target_id: Option<String> = None;
    if let Some(node_ref) = request.node_ref.as_deref() {
        let target_node = resolve_widget_selector(&document, node_ref)?;
        let rect = built
            .widgets
            .get(&target_node)
            .and_then(|&wid| built.scene.with_widget(wid, Widget::bounds))
            .ok_or_else(|| {
                BridgeError::new(
                    "not_found",
                    format!("target widget `{node_ref}` has no arranged geometry"),
                )
            })?;
        if rect.width() <= 0.5 || rect.height() <= 0.5 {
            return Err(BridgeError::new(
                "zero_size_target",
                format!(
                    "target widget `{node_ref}` arranged to zero size ({:.1}x{:.1}); cannot crop",
                    rect.width(),
                    rect.height()
                ),
            ));
        }
        let pad = request.effective_padding();
        let x0 = (rect.min.x - pad).max(0.0).min(viewport.x - 1.0);
        let y0 = (rect.min.y - pad).max(0.0).min(viewport.y - 1.0);
        let x1 = (rect.max.x + pad).min(viewport.x).max(x0 + 1.0);
        let y1 = (rect.max.y + pad).min(viewport.y).max(y0 + 1.0);
        crop_region = Some(ScreenshotRegion {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        });
        crop_target_id = Some(target_node.to_string());
    }

    let bg = request.effective_background();
    let snapshot = built.scene.mesh_snapshot(viewport);
    let (raster_w, raster_h, rgba) = snapshot.rasterize_rgba(bg);
    let (non_bg_pixels, total_pixels) =
        count_non_bg_pixels(&rgba, raster_w, raster_h, bg, crop_region);
    let non_bg_ratio = if total_pixels > 0 {
        non_bg_pixels as f64 / total_pixels as f64
    } else {
        0.0
    };
    let blank_suspected = non_bg_pixels == 0;
    let scale = request.effective_scale();
    let encoded = encode_with_optional_scale(rgba, raster_w, raster_h, crop_region, scale, request)?;
    let pixel_w = encoded.width;
    let pixel_h = encoded.height;

    let mut payload = encoded.into_json();
    payload["asset"] = json!(asset);
    payload["document_revision"] = json!(document_revision);
    payload["viewport"] = json!({"width": width, "height": height});
    payload["theme"] = json!(theme_name);
    payload["scale"] = json!(scale);
    payload["pixel_width"] = json!(pixel_w);
    payload["pixel_height"] = json!(pixel_h);
    payload["widget_count"] = json!(prepared.nodes.len());
    payload["non_bg_pixels"] = json!(non_bg_pixels);
    payload["total_pixels"] = json!(total_pixels);
    payload["non_bg_ratio"] = json!(non_bg_ratio);
    payload["blank_suspected"] = json!(blank_suspected);
    if blank_suspected {
        payload["blank_reason"] = json!("all_pixels_match_background");
    }
    if let Some(region) = crop_region {
        payload["crop_bounds"] = json!({
            "x": region.x,
            "y": region.y,
            "width": region.width,
            "height": region.height,
        });
        payload["crop_target"] = json!(crop_target_id);
    }
    payload["plot_curves_evaluated"] = json!(plot_curves_evaluated);
    payload["plot_curves"] = json!(plot_curves);
    payload["eval_initial"] = json!(request.effective_eval_initial());
    payload["initial_eval_handlers"] = json!(initial_eval_handlers);
    if !initial_eval_errors.is_empty() {
        payload["initial_eval_errors"] = json!(initial_eval_errors);
    }

    if request.effective_include_diagnostics() {
        let mut diagnostics = collect_ui_diagnostics_for_theme(
            &document,
            &prepared,
            &built,
            viewport,
            &dynamically_numeric_labels,
            &plot_curve_errors,
            theme_name == "light",
        );
        for err_msg in &initial_eval_errors {
            diagnostics.push(super::diagnostics::AutomationDiagnostic {
                severity: super::diagnostics::DiagnosticSeverity::Error,
                code: "blueprint_handler_fault".into(),
                target_ref: document.root.to_string(),
                author_name: document
                    .nodes
                    .get(&document.root)
                    .and_then(|n| (!n.name.is_empty()).then(|| n.name.clone())),
                metrics: json!({
                    "phase": "initial_eval",
                    "error": err_msg,
                }),
                fix_hint: "Inspect the faulted Blueprint handler/pure node (e.g. guard division by zero with Select + NearlyEqual or check unbound references).".into(),
            });
        }
        payload["diagnostic_counts"] = summarize_diagnostic_counts(&diagnostics);
        payload["diagnostics"] = json!(diagnostics);
    }

    if request.effective_include_widgets() {
        let widgets: Vec<Value> = prepared
            .nodes
            .values()
            .map(|node| {
                let bounds = built
                    .widgets
                    .get(&node.node)
                    .and_then(|&widget_id| built.scene.with_widget(widget_id, Widget::bounds))
                    .map(|rect| {
                        json!({
                            "x": rect.min.x,
                            "y": rect.min.y,
                            "width": rect.width(),
                            "height": rect.height(),
                        })
                    });
                let text = built
                    .widgets
                    .get(&node.node)
                    .and_then(|&wid| {
                        built.scene.with_widget(wid, |w| {
                            w.as_any()
                                .downcast_ref::<eui::Label>()
                                .map(|l| l.text().to_owned())
                        })
                    })
                    .flatten();
                json!({
                    "id": node.node.to_string(),
                    "author_name": (!node.name.is_empty()).then(|| node.name.clone()),
                    "tag": node.tag,
                    "widget_kind": node.tag,
                    "name": node.name,
                    "visible": node.visible,
                    "text": text,
                    "bounds": bounds,
                })
            })
            .collect();
        payload["widgets"] = json!(widgets);
    }

    Ok(payload)
}

#[derive(Clone, Debug, PartialEq)]
struct WidgetSnapshot {
    text: Option<String>,
    value: Option<Value>,
    class: Option<String>,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    annotations_count: Option<usize>,
    annotation_ids: Option<Vec<String>>,
    visible: bool,
    enabled: bool,
    bounds: [f32; 4],
}

fn ui_value_to_json(v: &UiValue) -> Value {
    match v {
        UiValue::Bool(b) => json!(b),
        UiValue::Number(n) => json!(n),
        UiValue::Text(s) => json!(s),
        UiValue::Range { start, end } => json!({"start": start, "end": end}),
    }
}

fn capture_runtime_snapshots(
    driver: &RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
    behavior: Option<&CompiledInlineBehavior>,
) -> BTreeMap<UiNodeId, WidgetSnapshot> {
    let mut map = BTreeMap::new();
    let Ok(obs) = driver.observe_automation() else {
        return map;
    };
    for node in obs.nodes {
        let text = driver.get_text(node.source).ok().or(node.label.clone());
        let value = node.value.as_ref().map(ui_value_to_json);
        let class = driver
            .get_class(node.source)
            .ok()
            .filter(|c| !c.is_empty());
        let plot_view = driver.plot_view(node.source);
        let (annotations_count, annotation_ids) = if plot_view.is_some() {
            let ids: Vec<String> = behavior
                .and_then(|b| b.plot_named_annotations.get(&node.source))
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            (Some(ids.len()), Some(ids))
        } else {
            (None, None)
        };
        map.insert(
            node.source,
            WidgetSnapshot {
                text,
                value,
                class,
                x_range: plot_view.map(|v| v.x),
                y_range: plot_view.map(|v| v.y),
                annotations_count,
                annotation_ids,
                visible: node.visible,
                enabled: node.enabled,
                bounds: [
                    node.bounds.min.x,
                    node.bounds.min.y,
                    node.bounds.width(),
                    node.bounds.height(),
                ],
            },
        );
    }
    map
}

fn snapshot_to_json(snap: &WidgetSnapshot) -> Value {
    let mut obj = Map::new();
    if let Some(t) = &snap.text {
        obj.insert("text".into(), json!(t));
    }
    if let Some(v) = &snap.value {
        obj.insert("value".into(), v.clone());
    }
    if let Some(c) = &snap.class {
        obj.insert("class".into(), json!(c));
    }
    if let Some(xr) = &snap.x_range {
        obj.insert("x_range".into(), json!(xr));
    }
    if let Some(yr) = &snap.y_range {
        obj.insert("y_range".into(), json!(yr));
    }
    if let Some(cnt) = snap.annotations_count {
        obj.insert("annotations_count".into(), json!(cnt));
    }
    if let Some(ids) = &snap.annotation_ids {
        obj.insert("annotation_ids".into(), json!(ids));
    }
    obj.insert("visible".into(), json!(snap.visible));
    obj.insert("enabled".into(), json!(snap.enabled));
    obj.insert(
        "bounds".into(),
        json!({
            "x": snap.bounds[0],
            "y": snap.bounds[1],
            "width": snap.bounds[2],
            "height": snap.bounds[3],
        }),
    );
    Value::Object(obj)
}

struct CachedInteractSession {
    key: (String, AssetId, u64, String, u32, u32),
    driver: RuntimeUiInstance<cell_project::ProjectDomainAssetReference>,
    behavior: Option<CompiledInlineBehavior>,
    behavior_compile_error: Option<String>,
    dynamically_numeric_labels: BTreeSet<UiNodeId>,
}

const MAX_CACHED_INTERACT_SESSIONS: usize = 8;

thread_local! {
    static INTERACT_SESSION_CACHE: std::cell::RefCell<Vec<CachedInteractSession>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn take_cached_interact_session(
    key: &(String, AssetId, u64, String, u32, u32),
    reset: bool,
) -> Option<CachedInteractSession> {
    INTERACT_SESSION_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if reset {
            cache.retain(|s| s.key.0 != key.0);
            return None;
        }
        if let Some(pos) = cache.iter().position(|s| &s.key == key) {
            Some(cache.remove(pos))
        } else {
            // Invalidate any stale entry with same session_id but different asset/rev/viewport.
            cache.retain(|s| s.key.0 != key.0);
            None
        }
    })
}

fn store_cached_interact_session(entry: CachedInteractSession) {
    INTERACT_SESSION_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        cache.retain(|s| s.key.0 != entry.key.0);
        if cache.len() >= MAX_CACHED_INTERACT_SESSIONS {
            cache.remove(0);
        }
        cache.push(entry);
    });
}

/// Execute headless UI interaction(s) (`pointer_drag`, `pointer_wheel`, `activate`, `set_value`,
/// `set_text`, `toggle`, `submit`) against a decoded UI document, step synchronous inline Blueprint
/// handlers, re-sample Plot curves, and return `affected` widget states + diagnostics in one call.
pub fn interact_ui_document_preview(
    asset: AssetId,
    document_revision: u64,
    bytes: &[u8],
    request: &HeadlessUiInteractRequest,
) -> Result<Value, BridgeError> {
    request.validate()?;
    let steps = request.steps()?;
    let adapter = UiProjectAdapter::new();
    let document = adapter.decode_layout(bytes).map_err(|error| {
        BridgeError::new(
            "invalid_request",
            format!("failed to decode UI document: {error}"),
        )
    })?;

    let registry = cell_ui_eui::author_registry();
    let lowered_parts = UiTree {
        root: document.root,
        nodes: &document.nodes,
        title: &document.title,
        stylesheet: &document.stylesheet,
    }
    .parts(&registry, LayoutBudget::default())
    .map_err(|error| BridgeError::new("internal", format!("failed to lower UI document: {error}")))?;

    let prepared = PreparedUiDocument::from_lowered_parts_with_bindings(
        document.root,
        &document.nodes,
        &document.stylesheet,
        &document.public_slots,
        &document.plot_curves,
        &document.property_bindings,
        document_revision,
        document.attachment.as_ref().map(|a| a.slot_id.into_raw()),
        lowered_parts,
    )
    .map_err(|error| {
        BridgeError::new("internal", format!("failed to prepare UI document: {error}"))
    })?;

    let theme_name = match request.theme.as_deref() {
        Some("light") => "light",
        _ => "dark",
    };
    let theme = match theme_name {
        "light" => Theme::light(),
        _ => Theme::dark(),
    };
    let width = request.width.unwrap_or(DEFAULT_PREVIEW_WIDTH);
    let height = request.height.unwrap_or(DEFAULT_PREVIEW_HEIGHT);
    let viewport = Vec2::new(width as f32, height as f32);

    let session_id = request
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let session_key = session_id
        .as_ref()
        .map(|sid| (sid.clone(), asset, document_revision, theme_name.to_owned(), width, height));
    let cached = session_key
        .as_ref()
        .and_then(|k| take_cached_interact_session(k, request.reset_session.unwrap_or(false)));
    let session_reused = cached.is_some();

    let (
        mut driver,
        mut behavior,
        behavior_compile_error,
        mut dynamically_numeric_labels,
        initial_eval_handlers,
    ) = if let Some(prev) = cached {
        let _ = prev.driver.scene();
        (
            prev.driver,
            prev.behavior,
            prev.behavior_compile_error,
            prev.dynamically_numeric_labels,
            0usize,
        )
    } else {
        let mut driver = RuntimeUiInstance::build(
            &prepared,
            &registry,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            theme,
        )
        .map_err(|e| BridgeError::new("internal", format!("failed to build runtime UI: {e}")))?;
        driver
            .set_input_gate(RuntimeInputGate::Running)
            .map_err(|e| BridgeError::new("internal", e.to_string()))?;
        driver
            .set_host_focus(true)
            .map_err(|e| BridgeError::new("internal", e.to_string()))?;
        driver
            .arrange(viewport)
            .map_err(|e| BridgeError::new("internal", e.to_string()))?;

        let mut dynamically_numeric_labels: BTreeSet<UiNodeId> = BTreeSet::new();
        let (mut behavior, behavior_compile_error) =
            match CompiledInlineBehavior::try_compile(asset, document_revision, &document) {
                Ok(b) => (b, None),
                Err(err) => (None, Some(err)),
            };
        let mut initial_eval_handlers = 0usize;
        if request.eval_initial.unwrap_or(true)
            && let Some(beh) = behavior.as_mut()
        {
            let (ran, _errs) =
                beh.run_initial_handlers(&mut driver, &mut dynamically_numeric_labels);
            initial_eval_handlers = ran;
            beh.apply_property_bindings(
                &document.property_bindings,
                &mut driver,
                &mut dynamically_numeric_labels,
            );
            let _ = driver.arrange(viewport);
        }
        (
            driver,
            behavior,
            behavior_compile_error,
            dynamically_numeric_labels,
            initial_eval_handlers,
        )
    };

    let before_snapshots = capture_runtime_snapshots(&driver, behavior.as_ref());
    let mut executed_steps = Vec::with_capacity(steps.len());
    let mut dispatched_handlers = 0usize;
    let mut handler_errors: Vec<String> = Vec::new();
    let mut emitted_events_count = 0usize;

    for (idx, step) in steps.iter().enumerate() {
        let target_node = resolve_widget_selector(&document, &step.target)?;
        let obs = driver
            .observe_automation()
            .map_err(|e| BridgeError::new("internal", e.to_string()))?;
        let obs_node = obs
            .nodes
            .iter()
            .find(|n| n.source == target_node)
            .ok_or_else(|| {
                BridgeError::new(
                    "not_found",
                    format!("widget `{}` not in runtime observation", step.target),
                )
            })?;
        let b = obs_node.bounds;
        let rt_action = match &step.action {
            HeadlessUiActionKind::Focus => RuntimeUiAutomationAction::Focus,
            HeadlessUiActionKind::Activate => RuntimeUiAutomationAction::Activate,
            HeadlessUiActionKind::Toggle => RuntimeUiAutomationAction::Toggle,
            HeadlessUiActionKind::Submit => RuntimeUiAutomationAction::Submit,
            HeadlessUiActionKind::ScrollIntoView => RuntimeUiAutomationAction::ScrollIntoView,
            HeadlessUiActionKind::SetText { value } => {
                RuntimeUiAutomationAction::SetText(value.clone())
            }
            HeadlessUiActionKind::SetValue { value } => {
                RuntimeUiAutomationAction::SetValue(json_to_ui_value(value)?)
            }
            HeadlessUiActionKind::PointerDrag {
                from,
                to,
                from_norm,
                to_norm,
                button,
                steps: drag_steps,
            } => {
                let resolved_from = match (from, from_norm) {
                    (Some(f), _) => *f,
                    (None, Some([u, v])) => [u * b.width(), v * b.height()],
                    (None, None) => [b.width() * 0.5, b.height() * 0.5],
                };
                let resolved_to = match (to, to_norm) {
                    (Some(t), _) => *t,
                    (None, Some([u, v])) => [u * b.width(), v * b.height()],
                    (None, None) => {
                        return Err(BridgeError::new(
                            "invalid_request",
                            "pointer_drag requires `to` or `to_norm`",
                        ));
                    }
                };
                let btn = match button.as_deref().unwrap_or("primary") {
                    "primary" => eui::PointerButton::Primary,
                    "secondary" => eui::PointerButton::Secondary,
                    "middle" => eui::PointerButton::Middle,
                    other => {
                        return Err(BridgeError::new(
                            "invalid_request",
                            format!("invalid pointer button `{other}`"),
                        ));
                    }
                };
                RuntimeUiAutomationAction::PointerDrag {
                    from: resolved_from,
                    to: resolved_to,
                    button: btn,
                    steps: drag_steps.unwrap_or(8).clamp(1, 32),
                }
            }
            HeadlessUiActionKind::PointerWheel {
                position,
                position_norm,
                delta,
            } => {
                let resolved_pos = match (position, position_norm) {
                    (Some(p), _) => *p,
                    (None, Some([u, v])) => [u * b.width(), v * b.height()],
                    (None, None) => [b.width() * 0.5, b.height() * 0.5],
                };
                RuntimeUiAutomationAction::PointerWheel {
                    position: Some(resolved_pos),
                    delta: *delta,
                }
            }
        };

        let target = RuntimeUiAutomationTarget {
            source: target_node,
            generation: obs.generation.clone(),
        };
        let frame = driver
            .perform_automation(&target, rt_action)
            .map_err(|e| BridgeError::new("interaction_failed", e.to_string()))?;
        emitted_events_count += frame.events.len();

        if let Some(beh) = behavior.as_mut() {
            for ev in &frame.events {
                let (ran, errs) =
                    beh.dispatch_ui_event(&mut driver, ev, &mut dynamically_numeric_labels);
                dispatched_handlers += ran;
                handler_errors.extend(errs);
            }
            beh.apply_property_bindings(
                &document.property_bindings,
                &mut driver,
                &mut dynamically_numeric_labels,
            );
        }
        // Settle frame(s) so pointer capture releases and autonomous view springs (e.g. Plot wheel zoom) converge.
        let settle_frames = if matches!(step.action, HeadlessUiActionKind::PointerWheel { .. })
            || document.nodes.get(&target_node).is_some_and(|n| n.tag == "Plot")
        {
            24usize
        } else {
            1usize
        };
        for _ in 0..settle_frames {
            let _ = driver.update(
                viewport,
                UiInput {
                    window_focused: Some(true),
                    delta_seconds: 0.05,
                    ..Default::default()
                },
            );
        }
        executed_steps.push(json!({
            "step_index": idx,
            "target": target_node.to_string(),
            "author_name": document.nodes.get(&target_node).and_then(|n| (!n.name.is_empty()).then(|| n.name.clone())),
            "events_emitted": frame.events.len(),
        }));
    }

    // Verify pointer capture is cleanly released after drag/release settle.
    let pointer_capture_released = !driver.scene().has_active_pointer_capture();

    let after_snapshots = capture_runtime_snapshots(&driver, behavior.as_ref());
    let mut affected = Vec::new();
    for (&node_id, after) in &after_snapshots {
        let changed = before_snapshots
            .get(&node_id)
            .is_none_or(|before| before != after);
        if changed {
            let layout_node = document.nodes.get(&node_id);
            affected.push(json!({
                "id": node_id.to_string(),
                "author_name": layout_node.and_then(|n| (!n.name.is_empty()).then(|| n.name.clone())),
                "widget_kind": layout_node.map(|n| n.tag.as_str()),
                "before": before_snapshots.get(&node_id).map(snapshot_to_json).unwrap_or(Value::Null),
                "after": snapshot_to_json(after),
            }));
        }
    }

    // Evaluate Plot curves with post-interaction live variables & run 4+1 diagnostics on a fresh arranged scene.
    let live_vars = behavior.as_ref().map(|b| &b.variables);
    let placeholder =
        |_node: &PreparedUiNode, _res: &cell_project::ProjectDomainAssetReference| -> eui::WidgetRef {
            Box::new(Panel::new())
        };
    let mut eval_scene = PreparedUiScene::build_with_author_visibility(
        &prepared,
        &registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        theme,
        false,
        true,
        Some(&placeholder),
    )
    .map_err(|e| BridgeError::new("internal", e.to_string()))?;
    // Mirror post-interaction texts, slider values, and live Plot viewports into eval_scene for diagnostics/screenshot.
    let mut live_plot_views: BTreeMap<UiNodeId, cell_ui_eui::plot::View> = BTreeMap::new();
    for (&nid, snap) in &after_snapshots {
        if let (Some(xr), Some(yr)) = (snap.x_range, snap.y_range) {
            live_plot_views.insert(nid, cell_ui_eui::plot::View { x: xr, y: yr });
        }
        if let Some(&wid) = eval_scene.widgets.get(&nid) {
            let _ = eval_scene.scene.with_widget_mut(wid, |w| {
                if let Some(t) = &snap.text {
                    if let Some(lbl) = w.as_any_mut().downcast_mut::<eui::Label>() {
                        lbl.set_text(t);
                    } else if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                        btn.set_label(t);
                    }
                }
                if let Some(n) = snap.value.as_ref().and_then(Value::as_f64)
                    && let Some(slider) = w.as_any_mut().downcast_mut::<eui::Slider>()
                {
                    slider.set_value(n as f32);
                }
                if let (Some(xr), Some(yr)) = (snap.x_range, snap.y_range) {
                    let _ = cell_ui_eui::plot::set_view(w, cell_ui_eui::plot::View { x: xr, y: yr });
                }
            });
            let _ = eval_scene.output.restyle_widget_classes(
                &mut eval_scene.scene,
                wid,
                &eval_scene.stylesheet,
                &theme,
                snap.class.as_deref().unwrap_or(""),
            );
        }
    }
    eval_scene.scene.update(viewport, UiInput::default());
    let applied_annotations = apply_plot_annotations(
        &document,
        behavior.as_ref().map(|b| &b.plot_named_annotations),
        &mut eval_scene.scene,
        &eval_scene.widgets,
    );
    let (plot_curves_evaluated, plot_curves, plot_curve_errors) = evaluate_inline_plot_curves(
        asset,
        document_revision,
        document.attachment.as_ref(),
        live_vars,
        (!live_plot_views.is_empty()).then_some(&live_plot_views),
        &document.nodes,
        &prepared,
        &mut eval_scene.scene,
        &eval_scene.widgets,
    );
    if !prepared.plot_curves.is_empty() || applied_annotations {
        eval_scene.scene.update(viewport, UiInput::default());
    }

    let mut response = json!({
        "accepted": true,
        "asset": asset,
        "document_revision": document_revision,
        "pointer_capture_released": pointer_capture_released,
        "initial_eval_handlers": initial_eval_handlers,
        "emitted_events": emitted_events_count,
        "dispatched_handlers": dispatched_handlers,
        "steps": executed_steps,
        "affected": affected,
        "plot_curves_evaluated": plot_curves_evaluated,
        "plot_curves": plot_curves,
    });
    if !handler_errors.is_empty() {
        response["handler_errors"] = json!(handler_errors);
    }
    if let Some(ref err) = behavior_compile_error {
        response["behavior_compile_error"] = json!(err);
    }
    if let Some(ref sid) = session_id {
        response["session_id"] = json!(sid);
        response["session_reused"] = json!(session_reused);
    }

    if request.include_diagnostics.unwrap_or(true) {
        let mut diagnostics = collect_ui_diagnostics_for_theme(
            &document,
            &prepared,
            &eval_scene,
            viewport,
            &dynamically_numeric_labels,
            &plot_curve_errors,
            theme_name == "light",
        );
        if let Some(ref compile_err) = behavior_compile_error {
            diagnostics.push(super::diagnostics::AutomationDiagnostic {
                severity: super::diagnostics::DiagnosticSeverity::Error,
                code: "blueprint_compile_error".into(),
                target_ref: document.root.to_string(),
                author_name: document
                    .nodes
                    .get(&document.root)
                    .and_then(|n| (!n.name.is_empty()).then(|| n.name.clone())),
                metrics: json!({
                    "error": compile_err,
                }),
                fix_hint: "Fix the Blueprint compilation error reported in metrics.error before running UI interactions.".into(),
            });
        }
        for err_msg in &handler_errors {
            diagnostics.push(super::diagnostics::AutomationDiagnostic {
                severity: super::diagnostics::DiagnosticSeverity::Error,
                code: "blueprint_handler_fault".into(),
                target_ref: document.root.to_string(),
                author_name: document
                    .nodes
                    .get(&document.root)
                    .and_then(|n| (!n.name.is_empty()).then(|| n.name.clone())),
                metrics: json!({
                    "phase": "interact",
                    "error": err_msg,
                }),
                fix_hint: "Inspect the faulted Blueprint handler/pure node reported in metrics.error (e.g. guard division by zero with Select + NearlyEqual or check unbound variables).".into(),
            });
        }
        response["diagnostic_counts"] = summarize_diagnostic_counts(&diagnostics);
        response["diagnostics"] = json!(diagnostics);
    }

    if request.include_screenshot.unwrap_or(false) {
        let bg = match theme_name {
            "light" => DEFAULT_LIGHT_BACKGROUND,
            _ => DEFAULT_DARK_BACKGROUND,
        };
        let mut crop_region = None;
        if let Some(node_ref) = request.screenshot_node_ref.as_deref() {
            let target_node = resolve_widget_selector(&document, node_ref)?;
            if let Some(rect) = eval_scene
                .widgets
                .get(&target_node)
                .and_then(|&wid| eval_scene.scene.with_widget(wid, Widget::bounds))
                && rect.width() > 0.5
                && rect.height() > 0.5
            {
                crop_region = Some(ScreenshotRegion {
                    x: rect.min.x.max(0.0),
                    y: rect.min.y.max(0.0),
                    width: rect.width().min(viewport.x),
                    height: rect.height().min(viewport.y),
                });
            }
        }
        let mesh = eval_scene.scene.mesh_snapshot(viewport);
        let (rw, rh, rgba) = mesh.rasterize_rgba(bg);
        let (non_bg, total) = count_non_bg_pixels(&rgba, rw, rh, bg, crop_region);
        let encoded = encode_screenshot_png(
            rgba,
            rw,
            rh,
            1.0,
            &ScreenshotRequest {
                region: crop_region,
                max_width: None,
                max_height: None,
                output_path: request.output_path.clone(),
                include_base64: Some(
                    request
                        .include_base64
                        .unwrap_or_else(|| request.output_path.is_none()),
                ),
            },
        )?;
        let mut shot = encoded.into_json();
        shot["non_bg_pixels"] = json!(non_bg);
        shot["total_pixels"] = json!(total);
        shot["blank_suspected"] = json!(non_bg == 0);
        response["screenshot"] = shot;
    }

    if let Some(key) = session_key {
        store_cached_interact_session(CachedInteractSession {
            key,
            driver,
            behavior,
            behavior_compile_error,
            dynamically_numeric_labels,
        });
    }

    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_ui::{ChildLink, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode};

    #[test]
    fn headless_ui_preview_renders_png_and_widget_bounds() {
        let mut ids = SequenceIdGenerator::new(42_000);
        let asset: AssetId = ids.generate();
        let adapter = UiProjectAdapter::new();
        let initial_bytes = adapter.create_layout_document(asset).unwrap();
        let mut doc = adapter.decode_layout(&initial_bytes).unwrap();

        let mut label = UiLayoutNode::new("Label");
        label.name = "title_label".into();
        label.text = "Quadratic Explorer".into();
        let label_id = label.id;
        doc.nodes.insert(label_id, label);
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: label_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                },
                public_slot: None,
            });
        let encoded_bytes = adapter.encode_layout(&doc).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let out_path = dir.path().join("preview.png");
        let req = HeadlessUiPreviewRequest {
            asset,
            width: Some(640),
            height: Some(360),
            theme: Some("dark".into()),
            background: None,
            max_width: None,
            max_height: None,
            output_path: Some(out_path.to_string_lossy().into_owned()),
            include_base64: Some(true),
            include_widgets: Some(true),
            node_ref: None,
            scale: None,
            padding: None,
            eval_initial: None,
            include_diagnostics: None,
        };
        let result = render_ui_document_preview(asset, 2, &encoded_bytes, &req).unwrap();
        assert_eq!(result["mime_type"], "image/png");
        assert_eq!(result["width"], 640);
        assert_eq!(result["height"], 360);
        assert_eq!(result["theme"], "dark");
        assert_eq!(result["widget_count"], 2);
        assert_eq!(result["blank_suspected"], false);
        assert!(result["non_bg_pixels"].as_u64().unwrap() > 0);
        assert!(
            result["data_base64"]
                .as_str()
                .unwrap()
                .starts_with("iVBOR")
        );
        assert!(out_path.exists());
        let widgets = result["widgets"].as_array().unwrap();
        let label_entry = widgets
            .iter()
            .find(|w| w["name"] == "title_label")
            .expect("label widget in bounds");
        assert_eq!(label_entry["tag"], "Label");
        assert!(label_entry["bounds"]["width"].as_f64().unwrap() > 0.0);
        assert!(label_entry["bounds"]["height"].as_f64().unwrap() > 0.0);
    }

    #[test]
    fn headless_ui_preview_evaluates_pure_plot_curve_pixels() {
        use blueprint_definition::{
            AuthorValue, BehaviorAttachment, BlueprintDefinition, ConnectionData, EmbeddedBehavior,
            FunctionPurity, GraphData, GraphDefinition, InterfaceDeclaration, InterfaceKind,
            InterfaceVisibility, PinType, PortDeclaration, VariableDeclaration,
        };
        use cell_ui::plot::{PLOT_BINDING_VERSION, PlotCurveBinding};

        let mut ids = SequenceIdGenerator::new(52_000);
        let asset: AssetId = ids.generate();
        let adapter = UiProjectAdapter::new();
        let initial_bytes = adapter.create_layout_document(asset).unwrap();
        let mut doc = adapter.decode_layout(&initial_bytes).unwrap();

        let mut plot = UiLayoutNode::new("Plot");
        plot.name = "main_plot".into();
        plot.attributes.insert("x-min".into(), "-5".into());
        plot.attributes.insert("x-max".into(), "5".into());
        plot.attributes.insert("y-min".into(), "-5".into());
        plot.attributes.insert("y-max".into(), "5".into());
        let plot_id = plot.id;
        doc.nodes.insert(plot_id, plot);
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: plot_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Stretch,
                    vertical: StoredAlign::Stretch,
                },
                public_slot: None,
            });

        // Build inline Blueprint with pure scalar function y = x and parameter k = 1.0
        let mut def = BlueprintDefinition::new(ids.generate());
        let graph_id = ids.generate();
        let fn_id = ids.generate();
        let x_port = ids.generate();
        let k_port = ids.generate();
        let y_port = ids.generate();
        let k_var = ids.generate();
        def.variables.push(VariableDeclaration {
            id: k_var,
            name: "k".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(1.0),
        });
        def.interfaces.push(InterfaceDeclaration {
            id: fn_id,
            name: "Line".into(),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Pure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![
                PortDeclaration {
                    id: x_port,
                    name: "x".into(),
                    data_type: PinType::Number,
                },
                PortDeclaration {
                    id: k_port,
                    name: "k".into(),
                    data_type: PinType::Number,
                },
            ],
            outputs: vec![PortDeclaration {
                id: y_port,
                name: "y".into(),
                data_type: PinType::Number,
            }],
            graph: Some(graph_id),
            variable: None,
            event: None,
        });
        use blueprint_definition::{NodeData, NodeProperty, NodeTemplate, node_signature};
        def.graphs.push(GraphDefinition {
            id: graph_id,
            name: "Line".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let mut entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
        entry.property = NodeProperty::Export(Some(fn_id));
        entry.dynamic_pins = node_signature(&def, graph_id, &entry, &[]).unwrap();
        entry.pins = entry.dynamic_pins.iter().map(|_| ids.generate()).collect();
        let mut ret = NodeData::new(ids.generate(), NodeTemplate::Return);
        ret.property = NodeProperty::Export(Some(fn_id));
        ret.dynamic_pins = node_signature(&def, graph_id, &ret, &[]).unwrap();
        ret.pins = ret.dynamic_pins.iter().map(|_| ids.generate()).collect();
        let flow_edge = ConnectionData {
            from_node: entry.id,
            from_pin: entry.pins[0],
            to_node: ret.id,
            to_pin: ret.pins[0],
        };
        let data_edge = ConnectionData {
            from_node: entry.id,
            from_pin: entry.pins[1],
            to_node: ret.id,
            to_pin: ret.pins[1],
        };
        def.graphs[0].data.nodes.push(entry);
        def.graphs[0].data.nodes.push(ret);
        def.graphs[0].data.connections.push(flow_edge);
        def.graphs[0].data.connections.push(data_edge);

        let slot_id = ids.generate();
        let def_id = def.id;
        doc.attachment = Some(BehaviorAttachment::from_inline(
            slot_id,
            EmbeddedBehavior {
                definition: def,
                slot: Default::default(),
            },
        ));
        doc.plot_curves.push(PlotCurveBinding {
            version: PLOT_BINDING_VERSION,
            id: ids.generate(),
            target: plot_id,
            behavior_slot: slot_id,
            definition: def_id,
            function: fn_id,
            x: x_port,
            y: y_port,
            valid: None,
            parameters: BTreeMap::from([(k_port, k_var)]),
            label: "y = x".into(),
            color: [1.0, 0.2, 0.2, 1.0],
            domain: None,
            stroke_width: None,
            line_style: Default::default(),
        });

        let encoded_bytes = adapter.encode_layout(&doc).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out_path = dir.path().join("plot_curve.png");
        let req = HeadlessUiPreviewRequest {
            asset,
            width: Some(480),
            height: Some(320),
            theme: Some("dark".into()),
            background: None,
            max_width: None,
            max_height: None,
            output_path: Some(out_path.to_string_lossy().into_owned()),
            include_base64: Some(false),
            include_widgets: Some(true),
            node_ref: None,
            scale: None,
            padding: None,
            eval_initial: None,
            include_diagnostics: Some(true),
        };
        let result = render_ui_document_preview(asset, 3, &encoded_bytes, &req).unwrap();
        assert_eq!(result["plot_curves_evaluated"], 1);
        let curve = &result["plot_curves"][0];
        assert_eq!(curve["status"], "ok");
        assert!(curve["point_count"].as_u64().unwrap() >= 2);
        assert!(curve["max_residual"].as_f64().unwrap() < 1e-3);
        let img = image::open(&out_path).unwrap().to_rgba8();
        let red_curve_pixels = img
            .enumerate_pixels()
            .filter(|&(_x, y, p)| y > 60 && p[0] > 180 && p[1] < 100 && p[2] < 100)
            .count();
        assert!(
            red_curve_pixels > 50,
            "expected >50 rendered red curve pixels inside plot area, got {red_curve_pixels}"
        );
    }

    #[test]
    fn wave4_d5_d6_d8_slider_drag_updates_blueprint_label_and_curve_plus_compile_error_exposure() {
        use blueprint_definition::{
            AuthorValue, BehaviorAttachment, BindingDeclaration, BindingKind, BlueprintDefinition,
            ConnectionData, EmbeddedBehavior, EventDeclaration, EventHandlerDeclaration,
            FunctionPurity, GraphData, GraphDefinition, HostCallProperty, InterfaceDeclaration,
            InterfaceKind, InterfaceVisibility, NodeData, NodeProperty, NodeTemplate, PinType,
            PortDeclaration, VariableDeclaration, node_signature,
        };
        use cell_ui::UiBehaviorTarget;
        use cell_ui::plot::{PLOT_BINDING_VERSION, PlotCurveBinding};

        let mut ids = SequenceIdGenerator::new(64_000);
        let asset: AssetId = ids.generate();
        let adapter = UiProjectAdapter::new();
        let initial_bytes = adapter.create_layout_document(asset).unwrap();
        let mut doc = adapter.decode_layout(&initial_bytes).unwrap();

        let mut vbox = UiLayoutNode::new("VBox");
        vbox.name = "root_box".into();
        vbox.attributes.insert("spacing".into(), "8px".into());
        vbox.attributes.insert("padding".into(), "12px".into());
        let vbox_id = vbox.id;

        let mut slider = UiLayoutNode::new("Slider");
        slider.name = "gain_slider".into();
        slider.attributes.insert("min".into(), "0".into());
        slider.attributes.insert("max".into(), "10".into());
        slider.attributes.insert("value".into(), "1".into());
        let slider_id = slider.id;

        let mut label = UiLayoutNode::new("Label");
        label.name = "readout_label".into();
        label.text = "init".into();
        label.attributes.insert("format".into(), "{:.2}".into());
        let label_id = label.id;

        let mut plot = UiLayoutNode::new("Plot");
        plot.name = "curve_plot".into();
        plot.attributes.insert("x-min".into(), "-4".into());
        plot.attributes.insert("x-max".into(), "4".into());
        plot.attributes.insert("y-min".into(), "-10".into());
        plot.attributes.insert("y-max".into(), "10".into());
        let plot_id = plot.id;

        for (child, grow) in [(slider_id, 0.0), (label_id, 0.0), (plot_id, 1.0)] {
            vbox.children.push(ChildLink {
                child,
                slot: StoredSlot::Linear {
                    item: StoredItemLayout::default(),
                    grow,
                    cross_align: StoredAlign::Stretch,
                },
                public_slot: None,
            });
        }
        doc.nodes.insert(slider_id, slider);
        doc.nodes.insert(label_id, label);
        doc.nodes.insert(plot_id, plot);
        doc.nodes.insert(vbox_id, vbox);
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: vbox_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Stretch,
                    vertical: StoredAlign::Stretch,
                },
                public_slot: None,
            });

        let mut def = BlueprintDefinition::new(ids.generate());
        let k_var = ids.generate();
        def.variables.push(VariableDeclaration {
            id: k_var,
            name: "k".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(1.0),
        });
        let slider_binding_id = ids.generate();
        let label_binding_id = ids.generate();
        def.bindings.push(BindingDeclaration {
            id: slider_binding_id,
            name: "gain_slider".into(),
            kind: BindingKind::LocalTarget,
        });
        def.bindings.push(BindingDeclaration {
            id: label_binding_id,
            name: "readout_label".into(),
            kind: BindingKind::LocalTarget,
        });

        let curve_graph_id = ids.generate();
        let fn_id = ids.generate();
        let x_port = ids.generate();
        let k_port = ids.generate();
        let y_port = ids.generate();
        def.interfaces.push(InterfaceDeclaration {
            id: fn_id,
            name: "ScaledLine".into(),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Pure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![
                PortDeclaration {
                    id: x_port,
                    name: "x".into(),
                    data_type: PinType::Number,
                },
                PortDeclaration {
                    id: k_port,
                    name: "k".into(),
                    data_type: PinType::Number,
                },
            ],
            outputs: vec![PortDeclaration {
                id: y_port,
                name: "y".into(),
                data_type: PinType::Number,
            }],
            graph: Some(curve_graph_id),
            variable: None,
            event: None,
        });
        def.graphs.push(GraphDefinition {
            id: curve_graph_id,
            name: "ScaledLine".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let mut fn_entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
        fn_entry.property = NodeProperty::Export(Some(fn_id));
        fn_entry.dynamic_pins = node_signature(&def, curve_graph_id, &fn_entry, &[]).unwrap();
        fn_entry.pins = fn_entry.dynamic_pins.iter().map(|_| ids.generate()).collect();

        let mut mul = NodeData::new(ids.generate(), NodeTemplate::Multiply);
        mul.pins = mul.template.pins().iter().map(|_| ids.generate()).collect();

        let mut fn_ret = NodeData::new(ids.generate(), NodeTemplate::Return);
        fn_ret.property = NodeProperty::Export(Some(fn_id));
        fn_ret.dynamic_pins = node_signature(&def, curve_graph_id, &fn_ret, &[]).unwrap();
        fn_ret.pins = fn_ret.dynamic_pins.iter().map(|_| ids.generate()).collect();

        def.graphs[0].data.connections.extend([
            ConnectionData {
                from_node: fn_entry.id,
                from_pin: fn_entry.pins[0],
                to_node: fn_ret.id,
                to_pin: fn_ret.pins[0],
            },
            ConnectionData {
                from_node: fn_entry.id,
                from_pin: fn_entry.pins[1],
                to_node: mul.id,
                to_pin: mul.pins[0],
            },
            ConnectionData {
                from_node: fn_entry.id,
                from_pin: fn_entry.pins[2],
                to_node: mul.id,
                to_pin: mul.pins[1],
            },
            ConnectionData {
                from_node: mul.id,
                from_pin: mul.pins[2],
                to_node: fn_ret.id,
                to_pin: fn_ret.pins[1],
            },
        ]);
        def.graphs[0].data.nodes.extend([fn_entry, mul, fn_ret]);

        let ev_id = ids.generate();
        let val_param_id = ids.generate();
        def.events.push(EventDeclaration {
            host_event: Some("ui.value_changed".into()),
            entry: None,
            id: ev_id,
            name: "OnSliderChanged".into(),
            parameters: vec![PortDeclaration {
                id: val_param_id,
                name: "value".into(),
                data_type: PinType::Number,
            }],
        });
        let handler_graph_id = ids.generate();
        let handler_id = ids.generate();
        def.main_event_graph = Some(handler_graph_id);
        def.graphs.push(GraphDefinition {
            id: handler_graph_id,
            name: "OnSliderChanged".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let mut ev_entry = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
        ev_entry.property = NodeProperty::None;
        let ev_entry_id = ev_entry.id;

        def.handlers.push(EventHandlerDeclaration {
            id: handler_id,
            event: ev_id,
            graph: handler_graph_id,
            entry: ev_entry_id,
            target: Some(slider_binding_id),
            host_event: "ui.value_changed".into(),
        });

        ev_entry.dynamic_pins = node_signature(&def, handler_graph_id, &ev_entry, &[]).unwrap();
        ev_entry.pins = ev_entry
            .dynamic_pins
            .iter()
            .map(|_| ids.generate())
            .collect();

        let mut set_k = NodeData::new(ids.generate(), NodeTemplate::SetVariable);
        set_k.property = NodeProperty::Variable(Some(k_var));
        set_k.dynamic_pins = node_signature(&def, handler_graph_id, &set_k, &[]).unwrap();
        set_k.pins = set_k.dynamic_pins.iter().map(|_| ids.generate()).collect();

        let mut get_lbl = NodeData::new(ids.generate(), NodeTemplate::GetBinding);
        get_lbl.property = NodeProperty::Binding(Some(label_binding_id));
        get_lbl.dynamic_pins = node_signature(&def, handler_graph_id, &get_lbl, &[]).unwrap();
        get_lbl.pins = get_lbl.dynamic_pins.iter().map(|_| ids.generate()).collect();

        let mut const_txt = NodeData::new(ids.generate(), NodeTemplate::Text);
        const_txt.property = NodeProperty::Text("dragged_ok".into());
        const_txt.pins = const_txt
            .template
            .pins()
            .iter()
            .map(|_| ids.generate())
            .collect();

        let set_text_sig = blueprint_definition::HostSignature {
            operation: blueprint::HostOperation::UiSetText,
            version: 1,
            inputs: vec![
                blueprint_definition::PinDefinition::new(
                    "target",
                    "target",
                    get_lbl.dynamic_pins[0].data_type,
                    blueprint_definition::PinDirection::Input,
                ),
                blueprint_definition::PinDefinition::new(
                    "value",
                    "value",
                    PinType::Text,
                    blueprint_definition::PinDirection::Input,
                ),
            ],
            outputs: vec![],
        };
        let mut set_text = NodeData::new(ids.generate(), NodeTemplate::HostCommand);
        set_text.property = NodeProperty::HostCall(HostCallProperty {
            operation: Some(blueprint::HostOperation::UiSetText),
            version: 1,
        });
        set_text.dynamic_pins = node_signature(
            &def,
            handler_graph_id,
            &set_text,
            std::slice::from_ref(&set_text_sig),
        )
        .unwrap();
        set_text.pins = set_text.dynamic_pins.iter().map(|_| ids.generate()).collect();

        let set_k_val_idx = set_k
            .dynamic_pins
            .iter()
            .position(|p| p.direction == blueprint_definition::PinDirection::Input && p.data_type != PinType::Flow)
            .unwrap();
        let set_k_then_idx = set_k
            .dynamic_pins
            .iter()
            .position(|p| p.direction == blueprint_definition::PinDirection::Output && p.data_type == PinType::Flow)
            .unwrap();
        let target_pin_idx = set_text
            .dynamic_pins
            .iter()
            .position(|p| p.id == "target")
            .unwrap();
        let value_pin_idx = set_text
            .dynamic_pins
            .iter()
            .position(|p| p.id == "value")
            .unwrap();
        def.graphs[1].data.connections.extend([
            ConnectionData {
                from_node: ev_entry.id,
                from_pin: ev_entry.pins[0],
                to_node: set_k.id,
                to_pin: set_k.pins[0],
            },
            ConnectionData {
                from_node: ev_entry.id,
                from_pin: ev_entry.pins[1],
                to_node: set_k.id,
                to_pin: set_k.pins[set_k_val_idx],
            },
            ConnectionData {
                from_node: set_k.id,
                from_pin: set_k.pins[set_k_then_idx],
                to_node: set_text.id,
                to_pin: set_text.pins[0],
            },
            ConnectionData {
                from_node: get_lbl.id,
                from_pin: get_lbl.pins[0],
                to_node: set_text.id,
                to_pin: set_text.pins[target_pin_idx],
            },
            ConnectionData {
                from_node: const_txt.id,
                from_pin: const_txt.pins[0],
                to_node: set_text.id,
                to_pin: set_text.pins[value_pin_idx],
            },
        ]);
        def.graphs[1]
            .data
            .nodes
            .extend([ev_entry, set_k, get_lbl, const_txt, set_text]);

        let slot_id = ids.generate();
        let def_id = def.id;
        let mut slot = blueprint_definition::BehaviorSlot::default();
        slot.targets.insert(
            slider_binding_id,
            UiBehaviorTarget::Widget { node: slider_id },
        );
        slot.targets.insert(
            label_binding_id,
            UiBehaviorTarget::Widget { node: label_id },
        );
        doc.attachment = Some(BehaviorAttachment::from_inline(
            slot_id,
            EmbeddedBehavior {
                definition: def,
                slot,
            },
        ));
        doc.plot_curves.push(PlotCurveBinding {
            version: PLOT_BINDING_VERSION,
            id: ids.generate(),
            target: plot_id,
            behavior_slot: slot_id,
            definition: def_id,
            function: fn_id,
            x: x_port,
            y: y_port,
            valid: None,
            parameters: BTreeMap::from([(k_port, k_var)]),
            label: "y = k * x".into(),
            color: [0.2, 0.8, 1.0, 1.0],
            domain: None,
            stroke_width: None,
            line_style: Default::default(),
        });

        let bytes = adapter.encode_layout(&doc).unwrap();
        let interact_req = HeadlessUiInteractRequest {
            asset,
            target: Some("gain_slider".into()),
            action: Some(HeadlessUiActionKind::PointerDrag {
                from: None,
                to: None,
                from_norm: Some([0.1, 0.5]),
                to_norm: Some([0.85, 0.5]),
                button: Some("primary".into()),
                steps: Some(8),
            }),
            actions: None,
            width: Some(640),
            height: Some(480),
            theme: Some("dark".into()),
            eval_initial: Some(true),
            include_diagnostics: Some(true),
            include_screenshot: Some(false),
            screenshot_node_ref: None,
            output_path: None,
            include_base64: None,
            session_id: None,
            reset_session: None,
        };
        let res = interact_ui_document_preview(asset, 1, &bytes, &interact_req).unwrap();
        assert_eq!(res["accepted"], true);
        assert_eq!(res["pointer_capture_released"], true);
        assert!(res["dispatched_handlers"].as_u64().unwrap() >= 1);

        let affected = res["affected"].as_array().unwrap();
        let slider_aff = affected
            .iter()
            .find(|a| a["author_name"] == "gain_slider")
            .expect("slider missing in affected");
        let new_k = slider_aff["after"]["value"].as_f64().unwrap();
        assert!(new_k > 6.0, "expected dragged slider k > 6.0, got {new_k}");

        let label_aff = affected
            .iter()
            .find(|a| a["author_name"] == "readout_label")
            .expect("Blueprint-updated readout_label missing in affected");
        assert_eq!(label_aff["after"]["text"], "dragged_ok");

        let curve = &res["plot_curves"][0];
        assert_eq!(curve["status"], "ok");
        assert!(curve["max_residual"].as_f64().unwrap() < 1e-3);
        assert_eq!(curve["check_points"].as_array().unwrap().len(), 5);
        let y_max = curve["y_range"][1].as_f64().unwrap();
        assert!(
            y_max > 20.0,
            "expected curve y_range max > 20.0 after dragging k={new_k}, got {y_max}"
        );

        // Broken PlotCurveBinding: declare a pure function whose graph has a GetVariable node
        // (valid author schema, but illegal in pure plot curve sampling!) -> MUST expose explicit
        // `compile_error` + `plot_curve_compile_error` diagnostic (NEVER silent!).
        let bad_graph_id = ids.generate();
        let bad_fn_id = ids.generate();
        let bad_x_port = ids.generate();
        let bad_y_port = ids.generate();
        let att_def = doc
            .attachment
            .as_mut()
            .unwrap()
            .inline_definition_mut()
            .unwrap();
        att_def.interfaces.push(InterfaceDeclaration {
            id: bad_fn_id,
            name: "BrokenCurve".into(),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Pure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![PortDeclaration {
                id: bad_x_port,
                name: "x".into(),
                data_type: PinType::Number,
            }],
            outputs: vec![PortDeclaration {
                id: bad_y_port,
                name: "y".into(),
                data_type: PinType::Number,
            }],
            graph: Some(bad_graph_id),
            variable: None,
            event: None,
        });
        att_def.graphs.push(GraphDefinition {
            id: bad_graph_id,
            name: "BrokenCurve".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let mut bad_entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
        bad_entry.property = NodeProperty::Export(Some(bad_fn_id));
        bad_entry.dynamic_pins = node_signature(att_def, bad_graph_id, &bad_entry, &[]).unwrap();
        bad_entry.pins = bad_entry.dynamic_pins.iter().map(|_| ids.generate()).collect();
        let mut bad_get_var = NodeData::new(ids.generate(), NodeTemplate::GetVariable);
        bad_get_var.property = NodeProperty::Variable(Some(k_var));
        bad_get_var.dynamic_pins =
            node_signature(att_def, bad_graph_id, &bad_get_var, &[]).unwrap();
        bad_get_var.pins = bad_get_var
            .dynamic_pins
            .iter()
            .map(|_| ids.generate())
            .collect();
        let mut bad_ret = NodeData::new(ids.generate(), NodeTemplate::Return);
        bad_ret.property = NodeProperty::Export(Some(bad_fn_id));
        bad_ret.dynamic_pins = node_signature(att_def, bad_graph_id, &bad_ret, &[]).unwrap();
        bad_ret.pins = bad_ret.dynamic_pins.iter().map(|_| ids.generate()).collect();
        let bad_graph = att_def.graphs.last_mut().unwrap();
        bad_graph.data.connections.extend([
            ConnectionData {
                from_node: bad_entry.id,
                from_pin: bad_entry.pins[0],
                to_node: bad_ret.id,
                to_pin: bad_ret.pins[0],
            },
            ConnectionData {
                from_node: bad_get_var.id,
                from_pin: bad_get_var.pins[0],
                to_node: bad_ret.id,
                to_pin: bad_ret.pins[1],
            },
        ]);
        bad_graph
            .data
            .nodes
            .extend([bad_entry, bad_get_var, bad_ret]);

        doc.plot_curves.push(PlotCurveBinding {
            version: PLOT_BINDING_VERSION,
            id: ids.generate(),
            target: plot_id,
            behavior_slot: slot_id,
            definition: def_id,
            function: bad_fn_id,
            x: bad_x_port,
            y: bad_y_port,
            valid: None,
            parameters: BTreeMap::new(),
            label: "broken_curve".into(),
            color: [1.0, 0.0, 0.0, 1.0],
            domain: None,
            stroke_width: None,
            line_style: Default::default(),
        });
        let broken_bytes = adapter.encode_layout(&doc).unwrap();
        let shot = render_ui_document_preview(
            asset,
            2,
            &broken_bytes,
            &HeadlessUiPreviewRequest {
                asset,
                width: Some(640),
                height: Some(480),
                theme: Some("dark".into()),
                background: None,
                max_width: None,
                max_height: None,
                output_path: None,
                include_base64: Some(false),
                include_widgets: Some(false),
                node_ref: None,
                scale: None,
                padding: None,
                eval_initial: Some(true),
                include_diagnostics: Some(true),
            },
        )
        .unwrap();
        let broken_curve = shot["plot_curves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["label"] == "broken_curve")
            .expect("broken_curve missing from plot_curves");
        assert_eq!(broken_curve["status"], "compile_error");
        assert!(
            broken_curve["compile_error"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "compile_error must be non-empty: {broken_curve}"
        );
        let diags = shot["diagnostics"].as_array().unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d["code"] == "plot_curve_compile_error" && d["severity"] == "error"),
            "expected plot_curve_compile_error diagnostic: {diags:?}"
        );
    }

    #[test]
    fn preview_interact_accepts_flat_and_nested_action_steps() {
        let flat: HeadlessUiActionStep = serde_json::from_value(json!({
            "target": "slider_a",
            "action": "set_value",
            "value": 1.5
        }))
        .expect("flat action step parses");
        assert_eq!(flat.target, "slider_a");
        assert!(matches!(flat.action, HeadlessUiActionKind::SetValue { .. }));

        let nested: HeadlessUiActionStep = serde_json::from_value(json!({
            "target": "curve_plot",
            "action": {
                "action": "pointer_wheel",
                "delta": [0.0, -120.0]
            }
        }))
        .expect("nested action step parses");
        assert_eq!(nested.target, "curve_plot");
        assert!(matches!(nested.action, HeadlessUiActionKind::PointerWheel { .. }));

        let schema = interact_tool_input_schema();
        let item_props = schema["properties"]["actions"]["items"]["properties"]
            .as_object()
            .expect("actions items properties");
        for key in ["target", "action", "value", "from_norm", "to_norm", "delta"] {
            assert!(
                item_props.contains_key(key),
                "actions.items.properties missing `{key}`"
            );
        }
    }

    #[test]
    fn preview_interact_plot_drag_and_wheel_sync_view_and_pixels() {
        let mut ids = SequenceIdGenerator::new(72_000);
        let asset: AssetId = ids.generate();
        let adapter = UiProjectAdapter::new();
        let initial_bytes = adapter.create_layout_document(asset).unwrap();
        let mut doc = adapter.decode_layout(&initial_bytes).unwrap();

        let mut plot = UiLayoutNode::new("Plot");
        plot.name = "curve_plot".into();
        plot.attributes.insert("x-min".into(), "-10".into());
        plot.attributes.insert("x-max".into(), "10".into());
        plot.attributes.insert("y-min".into(), "-5".into());
        plot.attributes.insert("y-max".into(), "5".into());
        let plot_id = plot.id;
        doc.nodes.insert(plot_id, plot);
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: plot_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Stretch,
                    vertical: StoredAlign::Stretch,
                },
                public_slot: None,
            });
        let encoded = adapter.encode_layout(&doc).unwrap();

        let base_shot = render_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiPreviewRequest {
                asset,
                width: Some(640),
                height: Some(360),
                theme: Some("dark".into()),
                background: None,
                max_width: None,
                max_height: None,
                output_path: None,
                include_base64: Some(true),
                include_widgets: Some(false),
                node_ref: None,
                scale: None,
                padding: None,
                eval_initial: Some(false),
                include_diagnostics: Some(false),
            },
        )
        .unwrap();

        // 1. Pan via pointer_drag.
        let drag_res = interact_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiInteractRequest {
                asset,
                target: Some("curve_plot".into()),
                action: Some(HeadlessUiActionKind::PointerDrag {
                    from: None,
                    to: None,
                    from_norm: Some([0.3, 0.5]),
                    to_norm: Some([0.7, 0.5]),
                    button: Some("primary".into()),
                    steps: Some(6),
                }),
                actions: None,
                width: Some(640),
                height: Some(360),
                theme: Some("dark".into()),
                eval_initial: Some(false),
                include_diagnostics: Some(false),
                include_screenshot: Some(true),
                screenshot_node_ref: None,
                output_path: None,
                include_base64: None,
                session_id: None,
                reset_session: None,
            },
        )
        .unwrap();
        let drag_affected = drag_res["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["author_name"] == "curve_plot")
            .expect("Plot pan must appear in affected[]");
        let before_x = drag_affected["before"]["x_range"].as_array().unwrap();
        let after_x = drag_affected["after"]["x_range"].as_array().unwrap();
        assert!(
            (after_x[0].as_f64().unwrap() - before_x[0].as_f64().unwrap()).abs() > 0.5,
            "expected Plot x_range to shift after drag: before={before_x:?}, after={after_x:?}"
        );
        assert_ne!(
            drag_res["screenshot"]["data_base64"],
            base_shot["data_base64"],
            "expected screenshot pixels to change after Plot pan"
        );

        // 2. Zoom via pointer_wheel.
        let wheel_res = interact_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiInteractRequest {
                asset,
                target: Some("curve_plot".into()),
                action: Some(HeadlessUiActionKind::PointerWheel {
                    position: None,
                    position_norm: Some([0.5, 0.5]),
                    delta: [0.0, -240.0],
                }),
                actions: None,
                width: Some(640),
                height: Some(360),
                theme: Some("dark".into()),
                eval_initial: Some(false),
                include_diagnostics: Some(false),
                include_screenshot: Some(true),
                screenshot_node_ref: None,
                output_path: None,
                include_base64: None,
                session_id: None,
                reset_session: None,
            },
        )
        .unwrap();
        let wheel_affected = wheel_res["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["author_name"] == "curve_plot")
            .expect("Plot wheel zoom must appear in affected[]");
        let bw = wheel_affected["before"]["x_range"][1].as_f64().unwrap()
            - wheel_affected["before"]["x_range"][0].as_f64().unwrap();
        let aw = wheel_affected["after"]["x_range"][1].as_f64().unwrap()
            - wheel_affected["after"]["x_range"][0].as_f64().unwrap();
        assert!(
            (aw - bw).abs() > 0.5 && aw > 5.0 && aw < bw,
            "expected Plot x_range span to zoom in smoothly without blowup: before_span={bw}, after_span={aw}"
        );
        assert_ne!(
            wheel_res["screenshot"]["data_base64"],
            base_shot["data_base64"],
            "expected screenshot pixels to change after Plot wheel zoom"
        );

        // 3. Persistent session_id carries zoomed/panned viewport across calls and resets cleanly.
        let sid = format!("plot-session-{}", ids.generate::<AssetId>());
        let step1 = interact_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiInteractRequest {
                asset,
                target: Some("curve_plot".into()),
                action: Some(HeadlessUiActionKind::PointerDrag {
                    from: None,
                    to: None,
                    from_norm: Some([0.3, 0.5]),
                    to_norm: Some([0.7, 0.5]),
                    button: Some("primary".into()),
                    steps: Some(4),
                }),
                actions: None,
                width: Some(640),
                height: Some(360),
                theme: Some("dark".into()),
                eval_initial: Some(false),
                include_diagnostics: Some(false),
                include_screenshot: Some(false),
                screenshot_node_ref: None,
                output_path: None,
                include_base64: None,
                session_id: Some(sid.clone()),
                reset_session: Some(true),
            },
        )
        .unwrap();
        assert_eq!(step1["session_reused"], false);
        let x1_after = step1["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["author_name"] == "curve_plot")
            .unwrap()["after"]["x_range"][0]
            .as_f64()
            .unwrap();

        let step2 = interact_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiInteractRequest {
                asset,
                target: Some("curve_plot".into()),
                action: Some(HeadlessUiActionKind::PointerWheel {
                    position: None,
                    position_norm: Some([0.5, 0.5]),
                    delta: [0.0, -120.0],
                }),
                actions: None,
                width: Some(640),
                height: Some(360),
                theme: Some("dark".into()),
                eval_initial: Some(false),
                include_diagnostics: Some(false),
                include_screenshot: Some(false),
                screenshot_node_ref: None,
                output_path: None,
                include_base64: None,
                session_id: Some(sid),
                reset_session: Some(false),
            },
        )
        .unwrap();
        assert_eq!(step2["session_reused"], true);
        let x2_before = step2["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["author_name"] == "curve_plot")
            .unwrap()["before"]["x_range"][0]
            .as_f64()
            .unwrap();
        assert!(
            (x2_before - x1_after).abs() < 1e-4,
            "persistent session must carry Plot viewport into next call: x1_after={x1_after}, x2_before={x2_before}"
        );
    }

    #[test]
    fn diagnostics_text_overflow_ignores_padding_leading_but_catches_real_glyph_clip() {
        let mut ids = SequenceIdGenerator::new(82_000);
        let asset: AssetId = ids.generate();
        let adapter = UiProjectAdapter::new();
        let initial_bytes = adapter.create_layout_document(asset).unwrap();
        let mut doc = adapter.decode_layout(&initial_bytes).unwrap();

        let mut compact = UiLayoutNode::new("Label");
        compact.name = "compact_label".into();
        compact.text = "1.00".into();
        let compact_id = compact.id;

        let mut clipped = UiLayoutNode::new("Label");
        clipped.name = "clipped_label".into();
        clipped.text = "1.00".into();
        let clipped_id = clipped.id;

        let mut vbox = UiLayoutNode::new("VBox");
        vbox.name = "box".into();
        let vbox_id = vbox.id;
        vbox.children.push(ChildLink {
            child: compact_id,
            slot: StoredSlot::Linear {
                item: StoredItemLayout {
                    width: cell_ui::StoredLength::Pixels(80.0),
                    height: cell_ui::StoredLength::Pixels(20.0),
                    ..StoredItemLayout::default()
                },
                grow: 0.0,
                cross_align: StoredAlign::Start,
            },
            public_slot: None,
        });
        vbox.children.push(ChildLink {
            child: clipped_id,
            slot: StoredSlot::Linear {
                item: StoredItemLayout {
                    width: cell_ui::StoredLength::Pixels(80.0),
                    height: cell_ui::StoredLength::Pixels(10.0),
                    ..StoredItemLayout::default()
                },
                grow: 0.0,
                cross_align: StoredAlign::Start,
            },
            public_slot: None,
        });
        doc.nodes.insert(compact_id, compact);
        doc.nodes.insert(clipped_id, clipped);
        doc.nodes.insert(vbox_id, vbox);
        doc.nodes
            .get_mut(&doc.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: vbox_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                },
                public_slot: None,
            });
        let encoded = adapter.encode_layout(&doc).unwrap();
        let shot = render_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiPreviewRequest {
                asset,
                width: Some(320),
                height: Some(240),
                theme: Some("dark".into()),
                background: None,
                max_width: None,
                max_height: None,
                output_path: None,
                include_base64: Some(false),
                include_widgets: Some(false),
                node_ref: None,
                scale: None,
                padding: None,
                eval_initial: Some(false),
                include_diagnostics: Some(true),
            },
        )
        .unwrap();
        let diags = shot["diagnostics"].as_array().unwrap();
        assert!(
            !diags
                .iter()
                .any(|d| d["code"] == "text_overflow" && d["author_name"] == "compact_label"),
            "compact 20px Label (font 14px) must not falsely warn text_overflow: {diags:?}"
        );
        assert!(
            diags
                .iter()
                .any(|d| d["code"] == "text_overflow" && d["author_name"] == "clipped_label"),
            "10px Label (font 14px) must warn text_overflow: {diags:?}"
        );
    }

    #[test]
    fn headless_interact_persists_renders_and_removes_dynamic_plot_annotations() {
        use blueprint_definition::{
            BehaviorAttachment, BehaviorSlot, BindingDeclaration, BindingKind,
            BlueprintDefinition, ConnectionData, EventDeclaration, EventHandlerDeclaration,
            GraphData, GraphDefinition, HostCallProperty, NodeData, NodeProperty, NodeTemplate,
            PinDefinition, PinDirection, PinType,
        };
        use blueprint_editor::node_signature;
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        use cell_ui::{ChildLink, StoredAlign, StoredItemLayout, StoredSlot, UiBehaviorTarget};
        use ui_editor::layout_document::UiLayoutNode;

        let mut ids = SequenceIdGenerator::new(980_000);
        let asset: AssetId = ids.generate();
        let adapter = UiProjectAdapter::new();
        let mut root_node = UiLayoutNode::new("OverlayPanel");
        root_node.name = "root".into();
        let mut doc = LayoutDocument::new("PlotAnnTest", root_node);

        let mut plot_node = UiLayoutNode::new("Plot");
        plot_node.name = "main_plot".into();
        plot_node.attributes.insert("x-min".into(), "-5".into());
        plot_node.attributes.insert("x-max".into(), "5".into());
        plot_node.attributes.insert("y-min".into(), "-5".into());
        plot_node.attributes.insert("y-max".into(), "5".into());
        let plot_id = plot_node.id;

        let mut add_btn = UiLayoutNode::new("Button");
        add_btn.name = "add_btn".into();
        add_btn.text = "Add".into();
        let add_btn_id = add_btn.id;

        let mut rm_btn = UiLayoutNode::new("Button");
        rm_btn.name = "rm_btn".into();
        rm_btn.text = "Remove".into();
        let rm_btn_id = rm_btn.id;

        let mut vbox = UiLayoutNode::new("VBox");
        vbox.name = "root_vbox".into();
        let vbox_id = vbox.id;
        vbox.children.push(ChildLink {
            child: plot_id,
            slot: StoredSlot::Linear {
                item: StoredItemLayout {
                    width: cell_ui::StoredLength::Pixels(360.0),
                    height: cell_ui::StoredLength::Pixels(220.0),
                    ..StoredItemLayout::default()
                },
                grow: 0.0,
                cross_align: StoredAlign::Start,
            },
            public_slot: None,
        });
        for cid in [add_btn_id, rm_btn_id] {
            vbox.children.push(ChildLink {
                child: cid,
                slot: StoredSlot::Linear {
                    item: StoredItemLayout {
                        width: cell_ui::StoredLength::Pixels(120.0),
                        height: cell_ui::StoredLength::Pixels(32.0),
                        ..StoredItemLayout::default()
                    },
                    grow: 0.0,
                    cross_align: StoredAlign::Start,
                },
                public_slot: None,
            });
        }
        doc.nodes.insert(plot_id, plot_node);
        doc.nodes.insert(add_btn_id, add_btn);
        doc.nodes.insert(rm_btn_id, rm_btn);
        doc.nodes.insert(vbox_id, vbox);
        doc.nodes.get_mut(&doc.root).unwrap().children.push(ChildLink {
            child: vbox_id,
            slot: StoredSlot::Overlay {
                item: StoredItemLayout::default(),
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
            public_slot: None,
        });

        let mut def = BlueprintDefinition::new(ids.generate());
        let plot_bind = ids.generate();
        let add_bind = ids.generate();
        let rm_bind = ids.generate();
        def.bindings.extend([
            BindingDeclaration {
                id: plot_bind,
                name: "plot".into(),
                kind: BindingKind::LocalTarget,
            },
            BindingDeclaration {
                id: add_bind,
                name: "add_btn".into(),
                kind: BindingKind::LocalTarget,
            },
            BindingDeclaration {
                id: rm_bind,
                name: "rm_btn".into(),
                kind: BindingKind::LocalTarget,
            },
        ]);
        let ev_add = ids.generate();
        let ev_rm = ids.generate();
        def.events.extend([
            EventDeclaration {
                id: ev_add,
                name: "on_add".into(),
                host_event: Some("ui.activate".into()),
                entry: None,
                parameters: vec![],
            },
            EventDeclaration {
                id: ev_rm,
                name: "on_rm".into(),
                host_event: Some("ui.activate".into()),
                entry: None,
                parameters: vec![],
            },
        ]);
        let graph_id = ids.generate();
        def.main_event_graph = Some(graph_id);
        let entry_add_id = ids.generate();
        let entry_rm_id = ids.generate();
        def.handlers.extend([
            EventHandlerDeclaration {
                id: ids.generate(),
                host_event: "ui.activate".into(),
                event: ev_add,
                target: Some(add_bind),
                graph: graph_id,
                entry: entry_add_id,
            },
            EventHandlerDeclaration {
                id: ids.generate(),
                host_event: "ui.activate".into(),
                event: ev_rm,
                target: Some(rm_bind),
                graph: graph_id,
                entry: entry_rm_id,
            },
        ]);
        def.graphs.push(GraphDefinition {
            id: graph_id,
            name: "main".into(),
            locals: vec![],
            data: GraphData::default(),
        });

        let mut get_plot = NodeData::new(ids.generate(), NodeTemplate::GetBinding);
        get_plot.property = NodeProperty::Binding(Some(plot_bind));
        get_plot.dynamic_pins = node_signature(&def, graph_id, &get_plot, &[]).unwrap();
        get_plot.pins = get_plot.dynamic_pins.iter().map(|_| ids.generate()).collect();
        let target_pin_ty = get_plot.dynamic_pins[0].data_type;

        let host_sigs: Vec<blueprint_definition::HostSignature> = vec![
            blueprint_definition::HostSignature {
                operation: blueprint::HostOperation::UiPlotUpsertPoint,
                version: 1,
                inputs: vec![
                    PinDefinition::new("target", "target", target_pin_ty, PinDirection::Input),
                    PinDefinition::new("id", "id", PinType::Text, PinDirection::Input),
                    PinDefinition::new("x", "x", PinType::Number, PinDirection::Input),
                    PinDefinition::new("y", "y", PinType::Number, PinDirection::Input),
                    PinDefinition::new("label", "label", PinType::Text, PinDirection::Input),
                    PinDefinition::new("color", "color", PinType::Color, PinDirection::Input),
                ],
                outputs: vec![PinDefinition::new(
                    "accepted",
                    "accepted",
                    PinType::Boolean,
                    PinDirection::Output,
                )],
            },
            blueprint_definition::HostSignature {
                operation: blueprint::HostOperation::UiPlotUpsertLine,
                version: 1,
                inputs: vec![
                    PinDefinition::new("target", "target", target_pin_ty, PinDirection::Input),
                    PinDefinition::new("id", "id", PinType::Text, PinDirection::Input),
                    PinDefinition::new(
                        "vertical",
                        "vertical",
                        PinType::Boolean,
                        PinDirection::Input,
                    ),
                    PinDefinition::new("value", "value", PinType::Number, PinDirection::Input),
                    PinDefinition::new("label", "label", PinType::Text, PinDirection::Input),
                    PinDefinition::new("color", "color", PinType::Color, PinDirection::Input),
                ],
                outputs: vec![PinDefinition::new(
                    "accepted",
                    "accepted",
                    PinType::Boolean,
                    PinDirection::Output,
                )],
            },
            blueprint_definition::HostSignature {
                operation: blueprint::HostOperation::UiPlotRemoveAnnotation,
                version: 1,
                inputs: vec![
                    PinDefinition::new("target", "target", target_pin_ty, PinDirection::Input),
                    PinDefinition::new("id", "id", PinType::Text, PinDirection::Input),
                ],
                outputs: vec![PinDefinition::new(
                    "removed",
                    "removed",
                    PinType::Boolean,
                    PinDirection::Output,
                )],
            },
        ];

        let mk_dyn = |ids: &mut SequenceIdGenerator,
                      def: &BlueprintDefinition,
                      tpl: NodeTemplate,
                      prop: NodeProperty| {
            let mut n = NodeData::new(ids.generate(), tpl);
            n.property = prop;
            n.dynamic_pins = node_signature(def, graph_id, &n, &host_sigs).unwrap();
            n.pins = n.dynamic_pins.iter().map(|_| ids.generate()).collect();
            n
        };
        let mk_static = |ids: &mut SequenceIdGenerator, tpl: NodeTemplate, prop: NodeProperty| {
            let mut n = NodeData::new(ids.generate(), tpl);
            n.property = prop;
            n.pins = n.template.pins().iter().map(|_| ids.generate()).collect();
            n
        };

        let mut entry_add = NodeData::new(entry_add_id, NodeTemplate::BeginPlay);
        entry_add.dynamic_pins = node_signature(&def, graph_id, &entry_add, &host_sigs).unwrap();
        entry_add.pins = entry_add.dynamic_pins.iter().map(|_| ids.generate()).collect();

        let mut entry_rm = NodeData::new(entry_rm_id, NodeTemplate::BeginPlay);
        entry_rm.dynamic_pins = node_signature(&def, graph_id, &entry_rm, &host_sigs).unwrap();
        entry_rm.pins = entry_rm.dynamic_pins.iter().map(|_| ids.generate()).collect();

        let c_pt_id = mk_static(&mut ids, NodeTemplate::Text, NodeProperty::Text("vertex".into()));
        let c_pt_lbl = mk_static(&mut ids, NodeTemplate::Text, NodeProperty::Text("V(1,2)".into()));
        let c_x = mk_static(&mut ids, NodeTemplate::Float, NodeProperty::Float(1.0));
        let c_y = mk_static(&mut ids, NodeTemplate::Float, NodeProperty::Float(2.0));
        let c_col = mk_static(
            &mut ids,
            NodeTemplate::Color,
            NodeProperty::Color([0.1, 0.9, 0.4, 1.0]),
        );
        let c_ln_id = mk_static(&mut ids, NodeTemplate::Text, NodeProperty::Text("axis".into()));
        let c_ln_lbl = mk_static(&mut ids, NodeTemplate::Text, NodeProperty::Text("x=1".into()));
        let c_vert = mk_static(&mut ids, NodeTemplate::Boolean, NodeProperty::Boolean(true));

        let upsert_pt = mk_dyn(
            &mut ids,
            &def,
            NodeTemplate::HostCommand,
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(blueprint::HostOperation::UiPlotUpsertPoint),
                version: 1,
            }),
        );
        let upsert_ln = mk_dyn(
            &mut ids,
            &def,
            NodeTemplate::HostCommand,
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(blueprint::HostOperation::UiPlotUpsertLine),
                version: 1,
            }),
        );
        let rm_ann = mk_dyn(
            &mut ids,
            &def,
            NodeTemplate::HostCommand,
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(blueprint::HostOperation::UiPlotRemoveAnnotation),
                version: 1,
            }),
        );
        let pin_id = |n: &NodeData, name: &str| {
            let defs = if !n.dynamic_pins.is_empty() {
                n.dynamic_pins.as_slice()
            } else {
                n.template.pins()
            };
            let i = defs
                .iter()
                .position(|p| p.id == name || (name == "out" && p.direction == PinDirection::Output))
                .unwrap_or_else(|| panic!("pin `{name}` missing on {:?}", n.template));
            n.pins[i]
        };
        let wire = |a: &NodeData, pa: &str, b: &NodeData, pb: &str| ConnectionData {
            from_node: a.id,
            from_pin: pin_id(a, pa),
            to_node: b.id,
            to_pin: pin_id(b, pb),
        };
        let conns = vec![
            wire(&entry_add, "then", &upsert_pt, "exec"),
            wire(&get_plot, "out", &upsert_pt, "target"),
            wire(&c_pt_id, "out", &upsert_pt, "id"),
            wire(&c_pt_lbl, "out", &upsert_pt, "label"),
            wire(&c_x, "out", &upsert_pt, "x"),
            wire(&c_y, "out", &upsert_pt, "y"),
            wire(&c_col, "out", &upsert_pt, "color"),
            wire(&upsert_pt, "then", &upsert_ln, "exec"),
            wire(&get_plot, "out", &upsert_ln, "target"),
            wire(&c_ln_id, "out", &upsert_ln, "id"),
            wire(&c_ln_lbl, "out", &upsert_ln, "label"),
            wire(&c_vert, "out", &upsert_ln, "vertical"),
            wire(&c_x, "out", &upsert_ln, "value"),
            wire(&c_col, "out", &upsert_ln, "color"),
            wire(&entry_rm, "then", &rm_ann, "exec"),
            wire(&get_plot, "out", &rm_ann, "target"),
            wire(&c_pt_id, "out", &rm_ann, "id"),
        ];
        def.graphs[0].data.nodes.extend([
            entry_add, entry_rm, get_plot, c_pt_id, c_pt_lbl, c_x, c_y, c_col, c_ln_id, c_ln_lbl,
            c_vert, upsert_pt, upsert_ln, rm_ann,
        ]);
        def.graphs[0].data.connections.extend(conns);

        let mut slot = BehaviorSlot::default();
        slot.targets.insert(plot_bind, UiBehaviorTarget::Widget { node: plot_id });
        slot.targets.insert(add_bind, UiBehaviorTarget::Widget { node: add_btn_id });
        slot.targets.insert(rm_bind, UiBehaviorTarget::Widget { node: rm_btn_id });
        doc.attachment = Some(BehaviorAttachment {
            slot_id: ids.generate(),
            source: blueprint_definition::BehaviorSource::Inline {
                definition: Box::new(def),
            },
            slot,
        });

        let encoded = adapter.encode_layout(&doc).unwrap();
        let res1 = interact_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiInteractRequest {
                asset,
                width: Some(420),
                height: Some(340),
                theme: Some("dark".into()),
                target: None,
                action: None,
                actions: Some(vec![HeadlessUiActionStep {
                    target: "add_btn".into(),
                    action: HeadlessUiActionKind::Activate,
                }]),
                include_screenshot: Some(true),
                include_base64: Some(true),
                screenshot_node_ref: Some("main_plot".into()),
                output_path: None,
                include_diagnostics: Some(true),
                eval_initial: Some(false),
                session_id: Some("plot-ann-sess".into()),
                reset_session: Some(true),
            },
        )
        .unwrap();
        assert_eq!(res1["diagnostic_counts"]["error"], 0, "{res1}");
        let plot_aff1 = res1["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["author_name"] == "main_plot")
            .expect("main_plot missing in affected");
        assert_eq!(plot_aff1["after"]["annotations_count"], 2);
        assert_eq!(plot_aff1["after"]["annotation_ids"], json!(["axis", "vertex"]));
        let png_two_anns = res1["screenshot"]["data_base64"]
            .as_str()
            .unwrap()
            .to_owned();

        let res2 = interact_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiInteractRequest {
                asset,
                width: Some(420),
                height: Some(340),
                theme: Some("dark".into()),
                target: None,
                action: None,
                actions: Some(vec![HeadlessUiActionStep {
                    target: "rm_btn".into(),
                    action: HeadlessUiActionKind::Activate,
                }]),
                include_screenshot: Some(true),
                include_base64: Some(true),
                screenshot_node_ref: Some("main_plot".into()),
                output_path: None,
                include_diagnostics: Some(true),
                eval_initial: Some(false),
                session_id: Some("plot-ann-sess".into()),
                reset_session: Some(false),
            },
        )
        .unwrap();
        assert_eq!(res2["session_reused"], true);
        let plot_aff2 = res2["affected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["author_name"] == "main_plot")
            .expect("main_plot missing after remove_annotation");
        assert_eq!(plot_aff2["before"]["annotations_count"], 2);
        assert_eq!(plot_aff2["after"]["annotations_count"], 1);
        assert_eq!(plot_aff2["after"]["annotation_ids"], json!(["axis"]));
        let png_one_ann = res2["screenshot"]["data_base64"].as_str().unwrap();
        assert_ne!(
            png_two_anns, png_one_ann,
            "removing point annotation must visually change the rendered Plot PNG"
        );
    }

    #[test]
    fn pure_preview_compiles_variable_reading_pure_fn_and_cold_start_runs_begin_play() {
        use blueprint_definition::{
            AuthorValue, BehaviorAttachment, BehaviorSlot, BlueprintDefinition, ConnectionData,
            EventDeclaration, EventHandlerDeclaration, ExportId, FunctionPurity, GraphData,
            GraphDefinition, GraphId, InterfaceDeclaration, InterfaceKind, InterfaceVisibility,
            NodeData, NodeProperty, NodeTemplate, PinDirection, PinType, PortDeclaration, PortId,
            VariableDeclaration, VariableId, node_signature,
        };
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        use cell_ui::binding::{
            UI_PROPERTY_BINDING_VERSION, UiBindableProperty, UiBindingSource, UiPropertyBinding,
        };
        use cell_ui::{ChildLink, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode, UiNodeId};

        let mut ids = SequenceIdGenerator::new(620_000);
        let asset: AssetId = ids.generate();
        let def_id = ids.generate();
        let main_graph_id: GraphId = ids.generate();
        let fn_graph_id: GraphId = ids.generate();
        let var_a: VariableId = ids.generate();
        let pure_fn_id: ExportId = ids.generate();
        let pure_out_port: PortId = ids.generate();

        let mut def = BlueprintDefinition::new(def_id);
        def.main_event_graph = Some(main_graph_id);
        def.variables.push(VariableDeclaration {
            id: var_a,
            name: "a".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(1.0),
        });
        def.interfaces.push(InterfaceDeclaration {
            id: pure_fn_id,
            name: "read_a_pure".into(),
            kind: InterfaceKind::Function,
            visibility: InterfaceVisibility::Public,
            purity: FunctionPurity::Pure,
            inputs: vec![],
            outputs: vec![PortDeclaration {
                id: pure_out_port,
                name: "out".into(),
                data_type: PinType::Number,
            }],
            graph: Some(fn_graph_id),
            event: None,
            variable: None,
        });

        let mk_dyn = |ids: &mut SequenceIdGenerator,
                      def: &BlueprintDefinition,
                      gid: GraphId,
                      tpl: NodeTemplate,
                      prop: NodeProperty| {
            let mut n = NodeData::new(ids.generate(), tpl);
            n.property = prop;
            n.dynamic_pins = node_signature(def, gid, &n, &[]).unwrap();
            n.pins = n.dynamic_pins.iter().map(|_| ids.generate()).collect();
            n
        };
        let mk_static = |ids: &mut SequenceIdGenerator, tpl: NodeTemplate, prop: NodeProperty| {
            let mut n = NodeData::new(ids.generate(), tpl);
            n.property = prop;
            n.pins = n.template.pins().iter().map(|_| ids.generate()).collect();
            n
        };
        let pin_id = |n: &NodeData, name: &str| {
            let defs = if !n.dynamic_pins.is_empty() {
                n.dynamic_pins.as_slice()
            } else {
                n.template.pins()
            };
            let idx = defs
                .iter()
                .position(|p| p.id == name || (name == "out" && p.direction == PinDirection::Output))
                .unwrap_or_else(|| panic!("pin `{name}` missing on {:?}", n.template));
            n.pins[idx]
        };
        let wire = |a: &NodeData, pa: &str, b: &NodeData, pb: &str| ConnectionData {
            from_node: a.id,
            from_pin: pin_id(a, pa),
            to_node: b.id,
            to_pin: pin_id(b, pb),
        };

        // 1. Main graph with ui.mount startup handler (BeginPlay) -> SetVariable(a = 2.5)
        let mut main_graph = GraphDefinition {
            id: main_graph_id,
            name: "main".into(),
            locals: vec![],
            data: GraphData::default(),
        };
        let begin = mk_static(&mut ids, NodeTemplate::BeginPlay, NodeProperty::None);
        let begin_id = begin.id;
        let mount_ev = ids.generate();
        def.events.push(EventDeclaration {
            id: mount_ev,
            name: "on_mount".into(),
            host_event: Some("ui.mount".into()),
            entry: None,
            parameters: vec![],
        });
        def.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            host_event: "ui.mount".into(),
            event: mount_ev,
            target: None,
            graph: main_graph_id,
            entry: begin_id,
        });
        let lit = mk_static(&mut ids, NodeTemplate::Float, NodeProperty::Float(2.5));
        let set_a = mk_dyn(
            &mut ids,
            &def,
            main_graph_id,
            NodeTemplate::SetVariable,
            NodeProperty::Variable(Some(var_a)),
        );
        let main_conns = vec![
            wire(&begin, "then", &set_a, "exec"),
            wire(&lit, "out", &set_a, "value"),
        ];
        main_graph.data.nodes.extend([begin, lit, set_a]);
        main_graph.data.connections.extend(main_conns);
        def.graphs.push(main_graph);

        // 2. Zero-arg pure function reading variable `a` (used to break compile_pure_preview_program)
        def.graphs.push(GraphDefinition {
            id: fn_graph_id,
            name: "read_a_pure".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let fn_entry = mk_dyn(
            &mut ids,
            &def,
            fn_graph_id,
            NodeTemplate::FunctionEntry,
            NodeProperty::Export(Some(pure_fn_id)),
        );
        let get_a = mk_dyn(
            &mut ids,
            &def,
            fn_graph_id,
            NodeTemplate::GetVariable,
            NodeProperty::Variable(Some(var_a)),
        );
        let ret = mk_dyn(
            &mut ids,
            &def,
            fn_graph_id,
            NodeTemplate::Return,
            NodeProperty::Export(Some(pure_fn_id)),
        );
        let fn_conns = vec![
            wire(&fn_entry, "then", &ret, "exec"),
            ConnectionData {
                from_node: get_a.id,
                from_pin: pin_id(&get_a, "out"),
                to_node: ret.id,
                to_pin: *ret.pins.last().unwrap(),
            },
        ];
        let fn_graph = def.graphs.last_mut().unwrap();
        fn_graph.data.nodes.extend([fn_entry, get_a, ret]);
        fn_graph.data.connections.extend(fn_conns);

        // P0-2 check: compile_pure_preview_program must succeed with variable-reading pure fn
        compile_pure_preview_program(asset, 1, &def)
            .expect("compile_pure_preview_program must include definition variables");

        // P1-1 + P1-3 check: cold-start screenshot runs BeginPlay (a = 2.5) and applies binding format "a=%.2f"
        let adapter = ui_editor::UiProjectAdapter::new();
        let mut doc = LayoutDocument::new("test", UiLayoutNode::new("VBox"));
        let label_id: UiNodeId = ids.generate();
        let mut label = UiLayoutNode::new("Label");
        label.id = label_id;
        label.name = "lbl_a".into();
        label.text = "uninitialized".into();
        doc.nodes.insert(label_id, label);
        doc.nodes.get_mut(&doc.root).unwrap().children.push(ChildLink {
            child: label_id,
            slot: StoredSlot::Linear {
                item: StoredItemLayout::default(),
                grow: 0.0,
                cross_align: StoredAlign::Start,
            },
            public_slot: None,
        });
        let slot_id = ids.generate();
        doc.property_bindings.push(UiPropertyBinding {
            version: UI_PROPERTY_BINDING_VERSION,
            id: ids.generate(),
            target: label_id,
            property: UiBindableProperty::Text,
            behavior_slot: slot_id,
            definition: def_id,
            source: UiBindingSource::PureFunction {
                function: pure_fn_id,
                output: pure_out_port,
            },
            format: Some("a=%.2f".into()),
        });
        doc.attachment = Some(BehaviorAttachment {
            slot_id,
            source: blueprint_definition::BehaviorSource::Inline {
                definition: Box::new(def),
            },
            slot: BehaviorSlot::default(),
        });
        let encoded = adapter.encode_layout(&doc).unwrap();
        let res = render_ui_document_preview(
            asset,
            1,
            &encoded,
            &HeadlessUiPreviewRequest {
                asset,
                width: Some(320),
                height: Some(180),
                theme: Some("dark".into()),
                background: None,
                max_width: None,
                max_height: None,
                output_path: None,
                include_base64: Some(false),
                include_widgets: Some(true),
                node_ref: None,
                scale: None,
                padding: None,
                eval_initial: Some(true),
                include_diagnostics: Some(true),
            },
        )
        .unwrap();
        assert_eq!(
            res["initial_eval_handlers"], 1,
            "ui.mount startup handler must run on cold start: {res}"
        );
        assert_eq!(res["diagnostic_counts"]["error"], 0, "{res}");
        assert_eq!(res["diagnostic_counts"]["warning"], 0, "{res}");
        let lbl = res["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["author_name"] == "lbl_a")
            .expect("lbl_a widget missing");
        assert_eq!(
            lbl["text"], "a=2.50",
            "cold-start ui.mount + pure_function binding + prefix format must render a=2.50"
        );
    }
}
