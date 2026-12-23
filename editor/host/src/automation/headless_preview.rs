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

    let width = request.effective_width();
    let height = request.effective_height();
    let viewport = Vec2::new(width as f32, height as f32);
    built.scene.update(viewport, UiInput::default());

    let mut applied_static_annotations = false;
    for (node_id, node) in &document.nodes {
        if node.tag != "Plot" {
            continue;
        }
        let Some(raw) = node.attributes.get("annotations") else {
            continue;
        };
        let Some(&widget_id) = built.widgets.get(node_id) else {
            continue;
        };
        if let Ok(items) = cell_ui_eui::plot::parse_annotations_attr(raw) {
            if !items.is_empty() {
                applied_static_annotations |= built
                    .scene
                    .with_widget_mut(widget_id, |widget| {
                        cell_ui_eui::plot::set_annotations(widget, items).is_ok()
                    })
                    .unwrap_or(false);
            }
        }
    }

    let plot_curves_evaluated = evaluate_inline_plot_curves(
        asset,
        document_revision,
        document.attachment.as_ref(),
        &document.nodes,
        &prepared,
        &mut built,
    );
    if !prepared.plot_curves.is_empty() || applied_static_annotations {
        built.scene.update(viewport, UiInput::default());
    }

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
    payload["plot_curves_evaluated"] = json!(plot_curves_evaluated);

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

struct PurePreviewHost;

impl blueprint::Host for PurePreviewHost {
    fn variable_get(
        &mut self,
        _: &blueprint::InvocationScope,
        _: blueprint_definition::VariableId,
    ) -> Result<blueprint::Value, String> {
        Err("pure plot preview cannot read variables".into())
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
) -> Option<std::sync::Arc<blueprint::PreparedProgram>> {
    use blueprint_definition::{FunctionPurity, InterfaceKind};
    let mut pure_def = blueprint_definition::BlueprintDefinition::new(definition.id);
    pure_def.types = definition.types.clone();
    pure_def.library_imports = definition.library_imports.clone();
    let mut keep_graphs = std::collections::BTreeSet::new();
    for iface in &definition.interfaces {
        if iface.kind == InterfaceKind::Function && iface.purity == FunctionPurity::Pure {
            if let Some(graph_id) = iface.graph {
                keep_graphs.insert(graph_id);
            }
            pure_def.interfaces.push(iface.clone());
        }
    }
    if pure_def.interfaces.is_empty() {
        return None;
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
        imports: &std::collections::BTreeMap::new(),
        required_bindings: &std::collections::BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[],
        module: blueprint_editor::CompileModuleKind::Utility,
    })
    .ok()?;
    blueprint::PreparedProgram::prepare(std::sync::Arc::new(compiled)).ok()
}

fn evaluate_single_curve(
    prepared_program: &std::sync::Arc<blueprint::PreparedProgram>,
    definition: &blueprint_definition::BlueprintDefinition,
    slot: &blueprint_definition::BehaviorSlot<
        cell_project::ProjectDomainAssetReference,
        cell_ui::UiBehaviorTarget,
    >,
    curve: &cell_ui::plot::PlotCurveBinding,
    x_view: [f64; 2],
    y_view: [f64; 2],
    pixels: Vec2,
) -> Option<math::plot::SampledCurve> {
    use blueprint::{
        EntryKey, ExecutionLimits, InvocationScope, InvocationState, NamedValues,
        NumericFunctionSelector, ProgramInvocation, Value as BpValue, checked_numeric_function,
    };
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
    .ok()?;

    let mut param_values = NamedValues::new();
    for (&port_id, &var_id) in &curve.parameters {
        let author_val = slot.initial_values.get(&var_id).or_else(|| {
            definition
                .variables
                .iter()
                .find(|v| v.id == var_id)
                .map(|v| &v.default)
        })?;
        let AuthorValue::Number(num) = *author_val else {
            return None;
        };
        if !num.is_finite() {
            return None;
        }
        param_values.insert(port_id, BpValue::Float(num));
    }
    checked.validate_parameters(&param_values).ok()?;

    let x_range = if let Some(domain) = curve.domain {
        [x_view[0].max(domain[0]), x_view[1].min(domain[1])]
    } else {
        x_view
    };
    if x_range[0] >= x_range[1] {
        return Some(math::plot::SampledCurve::default());
    }

    let config = SamplingConfig {
        x: x_range,
        y: y_view,
        pixels: [pixels.x.max(120.0) as f64, pixels.y.max(80.0) as f64],
        max_evaluations: 256,
        tolerance: 0.35,
        ..Default::default()
    };
    let mut sampler = FunctionSampler::new(config).ok()?;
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
    let limits = ExecutionLimits {
        steps: 10_000,
        ..Default::default()
    };
    let mut host = PurePreviewHost;

    while let Some(x) = sampler.next_x() {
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
            limits.clone(),
        )
        .ok()?;
        let sample = match vm.step(&mut host, 10_000).state {
            InvocationState::Completed(outputs) => {
                let valid = curve
                    .valid
                    .map(|valid_port| matches!(outputs.get(&valid_port), Some(BpValue::Bool(true))))
                    .unwrap_or(true);
                if !valid {
                    Sample::gap()
                } else if let Some(BpValue::Float(y)) = outputs.get(&curve.y) {
                    Sample::from_finite(*y)
                } else {
                    Sample::gap()
                }
            }
            _ => return None,
        };
        sampler.submit(sample).ok()?;
    }

    sampler.finish().ok()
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
    nodes: &std::collections::BTreeMap<
        cell_ui::UiNodeId,
        cell_ui::UiLayoutNode<cell_project::ProjectDomainAssetReference>,
    >,
    prepared: &PreparedUiDocument<cell_project::ProjectDomainAssetReference>,
    built: &mut PreparedUiScene,
) -> usize {
    if prepared.plot_curves.is_empty() {
        return 0;
    }
    let inline = attachment.and_then(|att| {
        att.inline_definition()
            .map(|def| (att.slot_id, def, &att.slot))
    });
    let compiled_program = inline
        .as_ref()
        .and_then(|(_, def, _)| compile_pure_preview_program(asset, document_revision, def));

    let mut evaluated = 0usize;
    for curve in &prepared.plot_curves {
        let Some(&widget_id) = built.widgets.get(&curve.target) else {
            continue;
        };
        let pixels = built
            .scene
            .with_widget(widget_id, cell_ui_eui::plot::pixels)
            .flatten()
            .unwrap_or(Vec2::new(600.0, 320.0));
        let (x_view, y_view) = preview_plot_view(nodes.get(&curve.target));
        let sampled = inline
            .as_ref()
            .zip(compiled_program.as_ref())
            .filter(|((slot_id, def, _), _)| {
                curve.behavior_slot == *slot_id && curve.definition == def.id
            })
            .and_then(|((_, def, slot), program)| {
                evaluate_single_curve(program, def, slot, curve, x_view, y_view, pixels)
            });
        if let Some(sampled) = sampled {
            let [r, g, b, a] = curve.color.map(|c| (c * 255.0).round() as u8);
            let color = math::Color32::from_rgba_unmultiplied(r, g, b, a);
            let status = if sampled.limited {
                cell_ui_eui::plot::Status::Limited
            } else {
                cell_ui_eui::plot::Status::Ready
            };
            let applied = built
                .scene
                .with_widget_mut(widget_id, |widget| {
                    let key = curve.id.to_string();
                    cell_ui_eui::plot::set_curve(
                        widget,
                        &key,
                        &curve.label,
                        color,
                        std::sync::Arc::new(sampled),
                        true,
                        status,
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
                continue;
            }
        }
        let _ = built.scene.with_widget_mut(widget_id, |widget| {
            let _ = cell_ui_eui::plot::set_saved_curve_legend(
                widget,
                &curve.id.to_string(),
                &curve.label,
                curve.color,
            );
        });
    }
    evaluated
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

    #[test]
    fn headless_ui_preview_evaluates_pure_plot_curve_pixels() {
        use blueprint_definition::{
            AuthorValue, BehaviorAttachment, BlueprintDefinition, ConnectionData, EmbeddedBehavior,
            FunctionPurity, GraphData, GraphDefinition, InterfaceDeclaration, InterfaceKind,
            InterfaceVisibility, PinType, PortDeclaration, VariableDeclaration,
        };
        use cell_ui::plot::{PLOT_BINDING_VERSION, PlotCurveBinding};
        use std::collections::BTreeMap;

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
        };
        let result = render_ui_document_preview(asset, 3, &encoded_bytes, &req).unwrap();
        assert_eq!(result["plot_curves_evaluated"], 1);
        let img = image::open(&out_path).unwrap().to_rgba8();
        // Verify bright red curve pixels (r > 180, g < 100, b < 100) are rasterized inside the plot area (y > 60).
        let red_curve_pixels = img
            .enumerate_pixels()
            .filter(|&(_x, y, p)| y > 60 && p[0] > 180 && p[1] < 100 && p[2] < 100)
            .count();
        assert!(
            red_curve_pixels > 50,
            "expected >50 rendered red curve pixels inside plot area, got {red_curve_pixels}"
        );
    }
}
