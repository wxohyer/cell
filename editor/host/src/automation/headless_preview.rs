//! Headless CPU UI preview renderer for local/session MCP verification.
//!
//! Renders any `{"custom": "ui"}` document completely offscreen via EUI's built-in
//! CPU software rasterizer (no GUI window, no GPU required), returning an MCP-ready
//! PNG image payload (`mime_type: "image/png"`, `data_base64`, optional `saved_path`)
//! together with per-widget layout bounds.

use super::protocol::BridgeError;
use super::screenshot_protocol::{ScreenshotRequest, encode_screenshot_png};
use cell_player::ui::prepared_scene::{PreparedUiDocument, PreparedUiNode, PreparedUiScene};
use cell_ui::LayoutBudget;
use cell_ui_eui::lowering::UiTree;
use db::AssetId;
use eui::{Panel, Theme, UiInput, Widget};
use math::Vec2;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ui_editor::UiProjectAdapter;

pub const DEFAULT_PREVIEW_WIDTH: u32 = 1280;
pub const DEFAULT_PREVIEW_HEIGHT: u32 = 720;
pub const MIN_PREVIEW_DIMENSION: u32 = 64;
pub const MAX_PREVIEW_DIMENSION: u32 = 2560;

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
        self.screenshot_request().validate()?;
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

    fn screenshot_request(&self) -> ScreenshotRequest {
        ScreenshotRequest {
            region: None,
            max_width: self.max_width,
            max_height: self.max_height,
            output_path: self.output_path.clone(),
            include_base64: self.include_base64,
        }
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
            }
        },
        "required": ["asset"],
        "additionalProperties": false
    })
}

/// Read a `{"custom": "ui"}` asset from a `ProjectDocumentSessionPort` and render it offscreen.
pub async fn render_session_ui_preview(
    session: &dyn cell_project::ProjectDocumentSessionPort,
    source: cell_project::ProjectDocumentSource,
    request: &HeadlessUiPreviewRequest,
) -> Result<Value, BridgeError> {
    request.validate()?;
    let meta = session
        .read_project_document_metadata(source, request.asset)
        .await?;
    if !matches!(&meta.kind, db::AssetKind::Custom(custom) if custom == "ui") {
        return Err(BridgeError::new(
            "invalid_request",
            format!(
                "preview.screenshot currently supports {{\"custom\": \"ui\"}} assets, got {:?}",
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
                asset: request.asset,
                expected_project_revision,
                max_bytes: 16 * 1024 * 1024,
            },
            pin,
            cell_storage::OperationContext::default(),
        )
        .await?;
    render_ui_document_preview(
        request.asset,
        author_doc.document.revision,
        &author_doc.document.bytes,
        request,
    )
}

/// Render a validated UI layout document offscreen to PNG + widget layout bounds.
pub fn render_ui_document_preview(
    asset: AssetId,
    document_revision: u64,
    bytes: &[u8],
    request: &HeadlessUiPreviewRequest,
) -> Result<Value, BridgeError> {
    request.validate()?;
    let adapter = UiProjectAdapter::new();
    let document = adapter
        .decode_layout(bytes)
        .map_err(|error| BridgeError::new("invalid_request", format!("failed to decode UI document: {error}")))?;

    let registry = cell_ui_eui::author_registry();
    let lowered_parts = UiTree {
        root: document.root,
        nodes: &document.nodes,
        title: &document.title,
        stylesheet: &document.stylesheet,
    }
    .parts(&registry, LayoutBudget::default())
    .map_err(|error| BridgeError::new("internal", format!("failed to lower UI document: {error}")))?;

    let prepared = PreparedUiDocument::from_lowered_parts(
        document.root,
        &document.nodes,
        &document.stylesheet,
        &document.public_slots,
        &document.plot_curves,
        document_revision,
        document.attachment.as_ref().map(|a| a.slot_id.into_raw()),
        lowered_parts,
    )
    .map_err(|error| BridgeError::new("internal", format!("failed to prepare UI document: {error}")))?;

    let theme_name = request.effective_theme_name();
    let theme = match theme_name {
        "light" => Theme::light(),
        _ => Theme::dark(),
    };
    let placeholder = |_node: &PreparedUiNode, _res: &cell_project::ProjectDomainAssetReference| -> eui::WidgetRef {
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

    for curve in &prepared.plot_curves {
        if let Some(&widget_id) = built.widgets.get(&curve.target) {
            let _ = built.scene.with_widget_mut(widget_id, |widget| {
                let _ = cell_ui_eui::plot::set_saved_curve_legend(
                    widget,
                    &curve.id.to_string(),
                    &curve.label,
                    curve.color,
                );
            });
        }
    }

    let width = request.effective_width();
    let height = request.effective_height();
    let viewport = Vec2::new(width as f32, height as f32);
    built.scene.update(viewport, UiInput::default());

    let snapshot = built.scene.mesh_snapshot(viewport);
    let (raster_w, raster_h, rgba) = snapshot.rasterize_rgba(request.effective_background());
    let encoded = encode_screenshot_png(
        rgba,
        raster_w,
        raster_h,
        1.0,
        &request.screenshot_request(),
    )?;

    let mut payload = encoded.into_json();
    payload["asset"] = json!(asset);
    payload["document_revision"] = json!(document_revision);
    payload["viewport"] = json!({"width": width, "height": height});
    payload["theme"] = json!(theme_name);
    payload["widget_count"] = json!(prepared.nodes.len());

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
                json!({
                    "id": node.node.to_string(),
                    "tag": node.tag,
                    "name": node.name,
                    "visible": node.visible,
                    "bounds": bounds,
                })
            })
            .collect();
        payload["widgets"] = json!(widgets);
    }

    Ok(payload)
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
        };
        let result = render_ui_document_preview(asset, 2, &encoded_bytes, &req).unwrap();
        assert_eq!(result["mime_type"], "image/png");
        assert_eq!(result["width"], 640);
        assert_eq!(result["height"], 360);
        assert_eq!(result["theme"], "dark");
        assert_eq!(result["widget_count"], 2);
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
}
