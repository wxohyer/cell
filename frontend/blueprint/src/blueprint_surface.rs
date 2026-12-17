//! 蓝图画布视图（`blueprint_surface`）门面：整合状态管理、交互命中、内联编辑与画布渲染子模块。

//! 蓝图文档视图输出版本绑定的编辑意图；作者修改由 ProjectSession 管理。
use eui::WidgetSurface;
#[cfg(test)]
#[path = "p1_content_qa_tests.rs"]
mod p1_content_independent_qa;
#[cfg(test)]
#[path = "p1_geometry_qa_tests.rs"]
mod p1_independent_qa;
use crate::blueprint_actions::{
    BlueprintAppliedReceipt, BlueprintEditAction, BlueprintEditContext, BlueprintEditKind,
};
use crate::blueprint_availability::{
    InspectorEditability, NODE_CREATE, operation_for_edit, operation_for_inspector_field,
};
use crate::blueprint_debug::DebugProjection;
pub use crate::blueprint_debug::{
    BlueprintBreakpointMarker, BlueprintDebugAction, BlueprintDebugContext, BlueprintDebugRequest,
};
use crate::blueprint_paint::{BlueprintGrid, BlueprintPaint};
use crate::input_intent as editor_input;
use crate::inspector_metadata::BlueprintInspectorMetadata;
use crate::pin_effects::{PinEffectsPreview, PinEffectsTuning};
use blueprint_editor::inspector_schema::{
    Field, FieldEditorKind, field_editor_kind, fields, parse_field,
};
use blueprint_editor::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, BlueprintPinId, GraphTarget, NodeId,
    PinDirection,
};
use eui::{
    DeclarativeError, EventContext, Renderer, StrokeStyle, UiAction, UiActionKind, UiActionValue,
    UiEvent, UiEventKind, UiEventPhase, UiSelectionKey, Widget, WidgetDescriptor,
    WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::{Arc, Weak},
};
use web_time::Instant;

#[path = "node_inspector_domain.rs"]
pub(crate) mod node_inspector_domain;

#[path = "blueprint_sequence_advisory.rs"]
mod sequence_advisory;
#[path = "blueprint_field_feedback.rs"]
mod field_feedback;
use field_feedback::PendingField;
#[path = "blueprint_wire_feedback.rs"]
pub(crate) mod wire_feedback;
use wire_feedback::{PendingWire, WirePreview, presented_edges};
mod formula;
#[path = "blueprint_pointer_intents.rs"]
mod pointer_intents;
#[path = "blueprint_wire_hit_cache.rs"]
mod wire_hit_cache;
mod vfx_overlay;
use pointer_intents::{DeferredNodeDrag, Marquee};
#[path = "blueprint_organization_canvas.rs"]
mod organization_canvas;
use organization_canvas::{
    OrganizationControlLease, OrganizationControls, OrganizationHit, OrganizationLayoutDraft,
    OrganizationMenuLease, OrganizationPointDraft, OrganizationPropertiesControls,
    OrganizationPropertiesDraft, OrganizationPropertiesLease, OrganizationRegionDraft,
};

#[path = "blueprint_node_search.rs"]
mod node_search;
use node_search::NodeSearch;
pub(crate) use node_search::host_operation_label;

#[path = "blueprint_surface_input.rs"]
mod surface_input;
pub use surface_input::BlueprintInputActions;
use surface_input::{BlueprintKeyAction, key_action};

#[path = "blueprint_surface_geometry.rs"]
mod surface_geometry;
pub use surface_geometry::CanvasGeometry;
use surface_geometry::{
    FieldLease, Gesture, NodeValueClick, PaintedCanvas, ReleasedFusion, RetractingWire,
    field_editor_label, sanitize_field_text,
};

#[path = "blueprint_surface_models.rs"]
mod surface_models;
pub use surface_models::{
    BlueprintInspectorChoice, BlueprintInspectorSnapshot, EventOnceRequest, WidgetGetterOperation,
    WidgetGetterRequest,
};
use surface_models::{
    CanvasPaintCache, CanvasPaintCacheKey, NodeSpatialCache, NodeSpatialKey, DebugMenuLease, EventOnceMenuLease, InspectorValidation,
    PendingMove, PinEndpoint, PinHover, WireCandidate, WirePaint, edge_touches_pin,
    library_field_has_override, node_move_kind,
};

#[path = "blueprint_surface/camera_motion.rs"]
mod camera_motion;
#[path = "blueprint_surface/pin_effects_preview.rs"]
mod pin_effects_preview;
mod dissolve;
mod drag_navigation;
mod navigation;
mod placement;
mod wire_gestures;
use pin_effects_preview::{WireVisualPointer, WireVisualTarget};

const MIN_CANVAS_ZOOM: f32 = crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.min_canvas_zoom;
const MAX_CANVAS_ZOOM: f32 = crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.max_canvas_zoom;

/// 绑定当前画布几何的待处理绝对缩放请求，不修改作者状态。
#[derive(Clone, Copy)]
struct CanvasZoomRequest {
    geometry: CanvasGeometry,
    factor: f32,
}

/// 打开底部面板时间轴编辑器的请求，仅携带目标上下文与节点 ID。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineEditRequest {
    pub context: BlueprintEditContext,
    pub node: NodeId,
}

fn disconnect_icon_rect(point: Vec2) -> Rect {
    let half = crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.disconnect_icon_half_size;
    Rect::from_min_max(point - Vec2::splat(half), point + Vec2::splat(half))
}

/// 蓝图调试投影、断点菜单租约与试运行标志。
#[derive(Default)]
struct DebugSurfaceState {
    debug: DebugProjection,
    debug_menu: Option<DebugMenuLease>,
    debug_canvas: Option<WidgetId>,
    graph_trial: bool,
}

/// 蓝图组织（分组/注释）属性草稿、布局草稿与作用域状态。
#[derive(Default)]
struct OrganizationSurfaceState {
    organization_properties: Option<OrganizationPropertiesDraft>,
    organization_properties_generation: u64,
    organization_properties_lease: Option<OrganizationPropertiesLease>,
    organization_layout: Option<OrganizationLayoutDraft>,
    organization_layout_generation: u64,
    organization_layout_cancelled: bool,
    organization_region_active: bool,
    organization_point_draft: bool,
    group_scope: Option<blueprint_editor::PresentationId>,
    selected_presentation: Option<blueprint_editor::PresentationId>,
    organization_controls: Option<OrganizationControlLease>,
    organization_menu: Option<OrganizationMenuLease>,
}

/// 蓝图节点与连线选择状态及待上报的选择动作队列。
#[derive(Default)]
struct SelectionSurfaceState {
    selected: Option<NodeId>,
    selected_nodes: Vec<NodeId>,
    selected_wire: Option<(NodeId, BlueprintPinId)>,
    actions: Vec<Option<NodeId>>,
    selection_actions: Vec<(Vec<NodeId>, Option<NodeId>)>,
}

/// 蓝图作者文档投影、上下文、回执与修订同步状态。
#[derive(Default)]
struct AuthorProjectionState {
    document: Option<Arc<BlueprintEditor>>,
    author_source: Option<std::sync::Weak<BlueprintEditor>>,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    author_root: Option<cell_project::ProjectDocumentRootId>,
    context: Option<BlueprintEditContext>,
    graph_owner: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    author_context: Option<BlueprintEditContext>,
    applied_receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    rejected_generation: u64,
    cleared_edits_generation: u64,
    pointer_submission_ack: Option<(BlueprintEditAction, bool)>,
    presentation_suspended: bool,
    presentation_invalid: bool,
}

/// 蓝图 Inspector InputNumber 拖动期间的暂态画布预览，不写入作者文档或命令队列。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct InspectorNumberPreview {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub field: Field,
    pub value: f64,
    pub text: String,
}

/// 蓝图检查器元数据、校验、图标与节点检查器投影状态。
#[derive(Default)]
struct InspectorSurfaceState {
    inspector_draft_grants: Option<(BlueprintEditContext, InspectorEditability)>,
    inspector_metadata: Option<BlueprintInspectorMetadata>,
    input_event_icons: BTreeMap<NodeId, eui::IconRef>,
    variable_access_titles: Option<Arc<variable_access::VariableAccessTitles>>,
    inspector_validation: Option<InspectorValidation>,
    inspector_metadata_epoch: u64,
    inspector_values_receipt: Option<BlueprintAppliedReceipt>,
    node_inspector: node_inspector_domain::NodeInspectorProjection,
    inspector_title_widget: Option<WidgetId>,
    inspector_number_preview: Option<InspectorNumberPreview>,
}

/// 蓝图画布视口几何、网格背景、缩放请求与滚轮/断线光标状态。
#[derive(Default)]
struct ViewportSurfaceState {
    geometry: Option<CanvasGeometry>,
    requested_zoom: Option<CanvasZoomRequest>,
    painted_canvas: Option<PaintedCanvas>,
    geometry_lease: u64,
    grid: BlueprintGrid,
    suppress_wheel: bool,
    pan_inertia_active: bool,
    pending_focus_node: Option<NodeId>,
    pending_reveal: Option<placement::PendingReveal>,
    disconnect_cursor: Option<Vec2>,
}

/// 蓝图待确认的乐观编辑反馈（节点移动、字段编辑、连线草稿）。
#[derive(Default)]
struct PendingEditState {
    pending_move: Option<PendingMove>,
    pending_field: Option<PendingField>,
    field_view_generation: u64,
    field_draft_generation: u64,
    field_ack: Option<(BlueprintAppliedReceipt, u64, u64)>,
    pending_wire: Option<PendingWire>,
    field_select: Option<(WidgetId, FieldLease)>,
}

/// 蓝图控件引用节点的能力、标签与 Getter 请求状态。
#[derive(Default)]
struct WidgetReferenceState {
    widget_reference_context: Option<BlueprintEditContext>,
    widget_reference_capabilities: std::collections::BTreeMap<NodeId, (bool, bool)>,
    widget_reference_labels: std::collections::BTreeMap<NodeId, (String, bool)>,
    widget_reference_label_context: Option<BlueprintEditContext>,
    widget_getter_requests: Vec<WidgetGetterRequest>,
    binding_object_kinds_context: Option<BlueprintEditContext>,
    binding_object_kinds: std::collections::BTreeMap<blueprint_editor::BindingId, blueprint::ObjectKind>,
}

/// 蓝图各视图共用的展示协调状态，包含只读图投影、选择、草稿和意图队列；作品权威仍归 ProjectSession。
#[derive(Default)]
struct State {
    node_alignment: drag_navigation::NodeAlignment,
    variable_declaration: Option<(BlueprintEditContext, NodeId)>,
    sequence_advisory: RefCell<sequence_advisory::CachedAdvisory>,
    debug_surface: DebugSurfaceState,
    pin_effects: PinEffectsSurfaceState,
    org: OrganizationSurfaceState,
    author: AuthorProjectionState,
    selection: SelectionSurfaceState,
    inspector: InspectorSurfaceState,
    viewport: ViewportSurfaceState,
    pending: PendingEditState,
    widget_refs: WidgetReferenceState,
    status: String,
    availability: Option<crate::blueprint_availability::BlueprintAvailability>,
    operation_feedback: Option<(Option<BlueprintEditContext>, String)>,
    ui_feedback: Vec<String>,
    node_search_open: bool,
    variable_access_menu: Option<variable_access::VariableAccessMenuLease>,
    epoch: u64,
    read_only: bool,
    busy: bool,
    edits: Vec<BlueprintEditAction>,
    view_ids: Vec<WidgetId>,
    canvas_ids: BTreeSet<WidgetId>,
    document_lifetime: bool,
    input_actions: BlueprintInputActions,
    event_once_menu: Option<EventOnceMenuLease>,
    event_once_requests: Vec<EventOnceRequest>,
    /// 右键菜单命中的可移除动态流程输出引脚（节点 ID、分支键、显示标签）。
    context_flow_pin: Option<(NodeId, u32, String)>,
    timeline_edit_requests: Vec<TimelineEditRequest>,
}

#[derive(Default)]
struct PinEffectsSurfaceState {
    tuning: PinEffectsTuning,
    dissolve: dissolve::Dissolves,
    displayed_graph: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    preview: Option<(Weak<BlueprintEditor>, PinEffectsPreview)>,
    position: Option<Vec2>,
    preview_generation: u64,
    manual: bool,
    show_repulsion_guide: bool,
    epoch: u64,
}

impl PinEffectsSurfaceState {
    fn reset_position(&mut self) {
        self.position = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.epoch = self.epoch.wrapping_add(1);
    }
}

impl State {
    /// 选择拥有未提交手势，不拥有已接受命令；已接受展示保留到作者交付或终态拒绝。
    fn cancel_unsubmitted_move(&mut self) {
        let Some(pending) = self
            .pending.pending_move
            .as_ref()
            .filter(|pending| !pending.accepted)
        else {
            return;
        };
        // 取消预览时不得留下稍后分派的动作；此处不取消其它动作种类或身份。
        self.edits.retain(|action| !pending.matches(action));
        self.pending.pending_move = None;
    }

    fn cancel_queued_canvas_move(&mut self) {
        let Some(pending) = self
            .pending.pending_move
            .as_ref()
            .filter(|pending| !pending.accepted)
        else {
            return;
        };
        let queued = self.edits.iter().any(|action| {
            pending.matches(action)
                && !self.pending.pending_field.as_ref().is_some_and(|field| {
                    field.lease.context == action.context
                        && field_feedback::same_field_edit(&field.kind, &action.kind)
                })
        });
        if queued {
            self.cancel_unsubmitted_move();
        }
    }

    fn select_target(&mut self, target: Option<NodeId>, intent: editor_input::SelectionIntent) {
        self.selection.selected_wire = None;
        let mut nodes = self.selection.selected_nodes.clone();
        match (target, intent) {
            (Some(node), editor_input::SelectionIntent::Toggle) => {
                if nodes.contains(&node) {
                    nodes.retain(|id| *id != node);
                } else {
                    nodes.push(node);
                }
            }
            (Some(node), editor_input::SelectionIntent::Add) => {
                if !nodes.contains(&node) {
                    nodes.push(node);
                }
            }
            (_, editor_input::SelectionIntent::Replace) => nodes = target.into_iter().collect(),
            (None, _) => return,
        }
        nodes.sort_unstable();
        let primary = target
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        if self.selection.selected != primary || self.selection.selected_nodes != nodes {
            self.pending.field_view_generation = self.pending.field_view_generation.wrapping_add(1);
            self.pending.pending_field = None;
            self.cancel_unsubmitted_move();
            self.pending.field_select = None;
            self.selection.selected = primary;
            self.selection.selected_nodes = nodes.clone();
            self.epoch = self.epoch.wrapping_add(1);
        }
        if intent == editor_input::SelectionIntent::Replace {
            // 本批输入中，后续替换选择覆盖较早的修饰键点击。
            self.selection.selection_actions.clear();
            // 只有最终替换选择属于本帧展示；重放较早选择会使更新且已捕获的拖动失效。
            self.selection.actions.clear();
            self.selection.actions.push(primary);
        } else {
            self.selection.selection_actions.push((nodes, primary));
        }
    }
    fn qualified_inspector_metadata(&self) -> Option<&BlueprintInspectorMetadata> {
        self.inspector.inspector_metadata.as_ref().filter(|metadata| {
            Some(metadata.context) == self.author.context && Some(metadata.context) == self.author.author_context
        })
    }
    fn input_event_icons(&self) -> Option<&BTreeMap<NodeId, eui::IconRef>> {
        // Author icons follow the inspector lease. A frozen canvas supplies
        // its icons directly from the already authorized definition.
        if self.inspector.inspector_metadata.is_some() {
            self.qualified_inspector_metadata()?;
        }
        (!self.inspector.input_event_icons.is_empty()).then_some(&self.inspector.input_event_icons)
    }

    fn input_event_icon(&self, node: NodeId) -> Option<&eui::IconRef> {
        self.input_event_icons()?.get(&node)
    }

    fn inspector_fields(
        &self,
        node: &BlueprintNode,
    ) -> Vec<blueprint_editor::inspector_schema::FieldSpec> {
        if let Some(metadata) = self.qualified_inspector_metadata() {
            let context = metadata.declaration_context();
            return blueprint_editor::inspector_schema::fields_with_context(node, &context)
                .into_iter()
                .map(|mut field| {
                    if let Some(current) =
                        blueprint_editor::inspector_schema::field_value(node, field.field, &context)
                        && let Some(choice) = self
                            .inspector_choices(node, field.field)
                            .into_iter()
                            .find(|choice| choice.value == current)
                    {
                        field.value = choice.key;
                    }
                    field
                })
                .collect();
        }
        fields(node)
            .into_iter()
            .map(|mut field| {
                if field.editor == FieldEditorKind::Reference
                    || node.template.requires_definition_context()
                        && !field.field.is_geometry()
                        && !matches!(field.field, Field::Title | Field::Enabled)
                {
                    field.editor = FieldEditorKind::ReadOnly;
                }
                field
            })
            .collect()
    }
    fn inspector_field(
        &self,
        node: &BlueprintNode,
        requested: Field,
    ) -> Option<blueprint_editor::inspector_schema::FieldSpec> {
        if let Some(metadata) = self.qualified_inspector_metadata() {
            let context = metadata.declaration_context();
            let mut field =
                blueprint_editor::inspector_schema::field_with_context(node, requested, &context)?;
            if let Some(current) =
                blueprint_editor::inspector_schema::field_value(node, requested, &context)
                && let Some(choice) = self
                    .inspector_choices(node, requested)
                    .into_iter()
                    .find(|choice| choice.value == current)
            {
                field.value = choice.key;
            }
            return Some(field);
        }
        let mut field = blueprint_editor::inspector_schema::field(node, requested)?;
        if field_editor_kind(node, requested) == FieldEditorKind::Reference
            || node.template.requires_definition_context()
                && !requested.is_geometry()
                && !matches!(requested, Field::Title | Field::Enabled)
        {
            field.editor = FieldEditorKind::ReadOnly;
        }
        Some(field)
    }

    fn inspector_editability(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> InspectorEditability {
        let editable = !self.author.presentation_suspended
            && self.author.author_context == Some(context)
            && self.selection.selected_nodes.as_slice() == [node]
            && !self.read_only
            && !self.busy
            && self.pending.pending_field.is_none()
            && self.pending.pending_wire.is_none()
            && self.pending.pending_move.is_none();
        InspectorEditability::for_operations(|op| editable && self.operation_reason(op).is_none())
    }

    fn inspector_choices(
        &self,
        node: &BlueprintNode,
        field: Field,
    ) -> Vec<BlueprintInspectorChoice> {
        let Some(metadata) = self.qualified_inspector_metadata() else {
            return Vec::new();
        };
        blueprint_editor::inspector_schema::choices(node, field, &metadata.declaration_context())
            .into_iter()
            .enumerate()
            .map(|(index, choice)| BlueprintInspectorChoice {
                key: format!(
                    "declaration/{}/{}/{}/{}",
                    self.inspector.inspector_metadata_epoch,
                    node.id,
                    field.key(),
                    index
                ),
                label: choice.label,
                value: choice.value,
            })
            .collect()
    }

    fn clear_queued_edits(&mut self) {
        if !self.edits.is_empty() {
            self.author.cleared_edits_generation = self.author.cleared_edits_generation.wrapping_add(1);
        }
        self.edits.clear();
        if self.pending.pending_wire.as_ref().is_some_and(|p| !p.accepted) {
            self.pending.pending_wire = None;
            self.epoch = self.epoch.wrapping_add(1);
        }
        if self.pending.pending_field.as_ref().is_some_and(|p| !p.accepted) {
            self.pending.pending_field = None;
            self.epoch = self.epoch.wrapping_add(1);
        }
        if self
            .pending.pending_move
            .as_ref()
            .is_some_and(|pending| !pending.accepted)
        {
            self.pending.pending_move = None;
            self.epoch = self.epoch.wrapping_add(1);
        }
    }
}
/// 共享蓝图展示状态的协调句柄，连接作者投影、画布、侧栏和意图队列，不直接写作品。
impl State {
    fn operation_reason(&self, operation: &str) -> Option<String> {
        if let Some(availability) = &self.availability {
            availability.reason(self.author.context, operation)
        } else {
            // 独立宿主保留原合同；正式 Host 构造时显式投影 Default(未知/拒绝)，不借输入标志推断权限。
            None
        }
    }
    fn current_operation_error(&self) -> Option<&str> {
        self.operation_feedback
            .as_ref()
            .filter(|(context, _)| {
                context.is_none() || *context == self.author.context.or(self.author.author_context)
            })
            .map(|(_, message)| message.as_str())
    }
    fn deny_operation(&mut self, operation: &str) -> bool {
        if let Some(reason) = self.operation_reason(operation) {
            self.ui_feedback.push(reason.clone());
            self.operation_feedback = Some((self.author.context, reason));
            self.epoch = self.epoch.wrapping_add(1);
            true
        } else {
            false
        }
    }
}
#[path = "blueprint_views.rs"]
mod blueprint_views;
pub use blueprint_views::BlueprintViews;
#[derive(Clone, Copy)]
enum Kind {
    Canvas,
    Hierarchy,
}
/// 画布视图局部的组织控件、右键菜单与草稿状态。
struct ViewOrganizationState {
    organization_properties_controls: Option<OrganizationPropertiesControls>,
    organization_controls: OrganizationControls,
    organization_menu: eui::ContextMenu,
    presented_group_scope: Option<blueprint_editor::PresentationId>,
    last_organization_click: Option<(OrganizationHit, Instant, Vec2)>,
    organization_secondary_start: Option<(Vec2, BlueprintEditContext)>,
    organization_point_draft: Option<OrganizationPointDraft>,
    organization_region_draft: Option<OrganizationRegionDraft>,
    presented_layout_generation: u64,
}

/// 画布视图的相机平移、惯性、缩放与分图导航记忆。
#[derive(Default)]
struct ViewCameraState {
    navigation: navigation::ViewHistory,
    scroll: f32,
    pan: Vec2,
    pan_inertia: math::PanInertia,
    pan_bouncing: bool,
    pan_anchor: Option<Vec2>,
    pan_bounce_velocity: Vec2,
    pan_target: Option<Vec2>,
    zoom: f32,
    zoom_target: Option<f32>,
    zoom_velocity: f32,
    focus_pulse: Option<(NodeId, f32)>,
    drag_velocity_sample: Option<(Instant, Vec2)>,
    hovered_return_pill: bool,
    dismissed_start_hint: bool,
    graph_view_key: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    graph_navigation:
        std::collections::BTreeMap<crate::blueprint_actions::BlueprintGraphViewKey, (Vec2, f32)>,
    fitted: std::cell::Cell<Option<(Vec2, f32, Vec2)>>,
    layout_return: Option<LayoutCamera>,
}

struct LayoutCamera {
    pan: Vec2,
    zoom: f32,
    fitted: Option<(Vec2, f32, Vec2)>,
}

impl ViewCameraState {
    fn cancel_animations(&mut self) {
        self.pan_inertia.cancel();
        self.pan_bouncing = false;
        self.pan_anchor = None;
        self.pan_bounce_velocity = Vec2::ZERO;
        self.pan_target = None;
        self.zoom_target = None;
        self.zoom_velocity = 0.0;
        self.drag_velocity_sample = None;
    }
}

/// 调试执行从一个节点流向下一个节点时，沿连线路径走动 1s 的流光脉冲。
#[derive(Clone, Copy)]
struct DebugWirePulse {
    sequence: u64,
    edge: BlueprintConnection,
    elapsed: f32,
}

impl DebugWirePulse {
    const DURATION: f32 = 1.0;

    fn progress(self) -> f32 {
        (self.elapsed / Self::DURATION).clamp(0.0, 1.0)
    }
}

/// 画布视图的指针手势、拖拽排队、框选与连线释放融合状态。
#[derive(Default)]
struct ViewInteractionState {
    edge_pointer: Option<Vec2>,
    previous_edge_origin: Cell<Option<Vec2>>,
    drag: Option<Vec2>,
    gesture: Option<Gesture>,
    pin_effects_drag: Option<PinEffectsDrag>,
    deferred_drag: Option<DeferredNodeDrag>,
    queued_drags: std::collections::VecDeque<DeferredNodeDrag>,
    marquee: Option<Marquee>,
    released_fusion: Option<ReleasedFusion>,
    retracting_wires: Vec<RetractingWire>,
    debug_wire_pulses: Vec<DebugWirePulse>,
    gesture_geometry: Option<CanvasGeometry>,
    gesture_selection: Option<(Option<NodeId>, Vec<NodeId>)>,
    release_pointer_pending: bool,
}

/// 写入无关的只读 Pin 拖拽，始终绑定开始时的稳定画布投影和相机。
struct PinEffectsDrag {
    /// 手动拖线不设置代次。移动固定预览仅在所选样本仍然有效时提交端点。
    preview_generation: Option<u64>,
    document: Weak<BlueprintEditor>,
    node: NodeId,
    pin: usize,
    pointer: Vec2,
    bounds: Rect,
    origin: Vec2,
    scale: f32,
    scope: Option<blueprint_editor::PresentationId>,
}

/// 画布视图的内联字段编辑控件与节点右键事件菜单状态。
struct ViewInlineEditorState {
    formula: Option<formula::FormulaDraft>,
    field_input: eui::TextInput,
    field_select: eui::Select,
    event_once_menu: eui::ContextMenu,
    field: Option<FieldLease>,
    field_inline: Option<Rect>,
    literal_pin: Option<BlueprintPinId>,
    field_selection: Vec<NodeId>,
    field_error: Option<String>,
    last_value_click: Option<(NodeId, Instant, Vec2)>,
}

/// 画布视图的悬停命中状态。
#[derive(Default)]
struct ViewHoverState {
    hovered_node: Option<NodeId>,
    hovered_value: Option<NodeId>,
    hovered_flow_add: Option<NodeId>,
    hovered_pin: Option<(NodeId, usize)>,
    hovered_wire: Option<BlueprintConnection>,
    pin_hover: PinHover,
}

/// 画布视图的绘制与命中缓存集合（保持各 RefCell 独立可借用，避免 GPU 编码阶段与平移网格缓存借用冲突）。
#[derive(Default)]
struct ViewRenderCaches {
    formulas: crate::blueprint_paint::FormulaCache,
    canvas_cache: RefCell<CanvasPaintCache>,
    pan_cache: RefCell<crate::blueprint_pan_cache::PanCache>,
    wire_hit_cache: RefCell<wire_hit_cache::WireHitCache>,
    node_spatial: RefCell<NodeSpatialCache>,
    pan_gpu: RefCell<crate::blueprint_pan_gpu::PanGpu>,
    drag_wire_sides: RefCell<std::collections::HashMap<NodeId, bool>>,
    cache_presented: Cell<bool>,
    gpu_presented: Cell<bool>,
}

impl ViewRenderCaches {
    fn reset_on_rebind(&mut self) {
        self.formulas = Default::default();
        *self.pan_cache.get_mut() = Default::default();
        *self.wire_hit_cache.get_mut() = Default::default();
        *self.node_spatial.get_mut() = Default::default();
        *self.pan_gpu.get_mut() = Default::default();
        self.drag_wire_sides.get_mut().clear();
        self.cache_presented.set(false);
        self.gpu_presented.set(false);
    }
}

/// 真实蓝图画布 Widget，持有局部输入草稿、组织控件、相机与绘制缓存，投影共享 State。
struct View {
    theme: eui::Theme,
    id: WidgetId,
    bounds: Rect,
    kind: Kind,
    state: Rc<RefCell<State>>,
    painted: Cell<u64>,
    painted_debug: Cell<u64>,
    painted_pin_effects: Cell<u64>,
    dirty: bool,
    node_search: NodeSearch,
    variable_access_menu: eui::ContextMenu,
    blocked_search_secondary: Option<Vec2>,
    org: ViewOrganizationState,
    camera: ViewCameraState,
    interaction: ViewInteractionState,
    inline_editor: ViewInlineEditorState,
    hover: ViewHoverState,
    render_caches: ViewRenderCaches,
    vfx: vfx_overlay::CanvasVfxLayer,
    debug_flow_phase: f32,
    seen_debug_transition_seq: u64,
}
// 侧栏观察者可能比作者标签页存活更久；仅真实画布持有保留图投影，多个分屏画布共享此所有权。
impl Drop for View {
    fn drop(&mut self) {
        let mut state = self.state.borrow_mut();
        state.view_ids.retain(|id| *id != self.id);
        if !state.canvas_ids.remove(&self.id) {
            return;
        }
        if state
            .variable_access_menu
            .as_ref()
            .is_some_and(|lease| lease.geometry.widget == self.id)
        {
            state.variable_access_menu = None;
        }
        if state.canvas_ids.is_empty() && state.document_lifetime {
            // 此状态仅包含展示数据和未发送 UI 意图；每个已分派作者回执仍由 ProjectSession 保留并消费。
            let view_ids = std::mem::take(&mut state.view_ids);
            let epoch = state.epoch.wrapping_add(1);
            *state = State {
                view_ids,
                epoch,
                read_only: true,
                document_lifetime: true,
                ..State::default()
            };
        } else if state.debug_surface.debug_canvas == Some(self.id) {
            state.debug_surface.debug_canvas = state.canvas_ids.iter().next().copied();
        }
    }
}

fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}
fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && a.max.x > b.min.x && a.min.y < b.max.y && a.max.y > b.min.y
}
fn node_icon(template: blueprint_editor::NodeTemplate) -> eui::IconRef {
    use cell_icons::builtin::editor as icons;
    match template {
        blueprint_editor::NodeTemplate::BeginPlay
        | blueprint_editor::NodeTemplate::EventParameter
        | blueprint_editor::NodeTemplate::EmitEvent => icons::EVENT,
        blueprint_editor::NodeTemplate::InputEvent => icons::INPUT_KEYBOARD,
        blueprint_editor::NodeTemplate::Branch
        | blueprint_editor::NodeTemplate::Compare
        | blueprint_editor::NodeTemplate::Not => icons::BRANCH,
        blueprint_editor::NodeTemplate::HostTask | blueprint_editor::NodeTemplate::CallTask => {
            icons::FUNCTION_ASYNC
        }
        blueprint_editor::NodeTemplate::Delay | blueprint_editor::NodeTemplate::WaitEvent => {
            icons::DELAY
        }
        blueprint_editor::NodeTemplate::GetVariable
        | blueprint_editor::NodeTemplate::SetVariable => icons::INSTANCE_VARIABLE,
        blueprint_editor::NodeTemplate::GetLocal | blueprint_editor::NodeTemplate::SetLocal => {
            icons::VARIABLE
        }
        blueprint_editor::NodeTemplate::Boolean => icons::BOOLEAN,
        blueprint_editor::NodeTemplate::MathExpression => icons::MATH_EXPRESSION,
        _ => crate::blueprint_paint::flow_control_icon(template).unwrap_or(icons::FUNCTION),
    }
}
fn stroke(c: Color32, width: f32) -> StrokeStyle {
    StrokeStyle { color: c, width }
}
impl View {
    fn colors(&self) -> crate::blueprint_theme::CanvasColors {
        crate::blueprint_theme::CanvasColors::from_theme(&self.theme)
    }
    fn text(&self, r: &mut Renderer, p: Vec2, s: &str, size: f32) {
        r.draw_text(p, s, self.colors().palette.text, size, None);
    }
}

mod surface_impl;
pub(crate) mod variable_access;
mod numeric_inputs;
mod view_canvas_paint;
mod view_hover_and_hit;
mod view_lifecycle_and_fields;
mod widget_impl;

#[cfg(test)]
#[path = "blueprint_surface_tests.rs"]
mod blueprint_surface_tests;

/// GPU 等价测试直接走无缓存的画布路径，包含折叠布局、类型标记和相机缩放。
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn paint_uncached_graph_for_test(
    renderer: &mut Renderer,
    document: &Arc<BlueprintEditor>,
    viewport: Rect,
    selected: Option<NodeId>,
    (origin, scale): (Vec2, f32),
    theme: &eui::Theme,
) {
    let views = BlueprintViews::new();
    views.sync(Some(document.clone()), selected, String::new());
    let mut view = View::new(Kind::Canvas, views.state.clone());
    view.apply_theme(theme);
    view.layout(viewport.min, viewport.max - viewport.min);
    renderer.push_clip(viewport);
    view.draw_connections(
        renderer,
        document,
        (origin, scale),
        None,
        None,
        WirePaint::Base,
    );
    view.draw_nodes(
        renderer,
        document,
        selected.as_slice(),
        origin,
        scale,
        0..document.nodes.len(),
    );
    renderer.pop_clip();
}
