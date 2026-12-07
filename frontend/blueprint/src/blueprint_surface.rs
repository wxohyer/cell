//! 蓝图文档视图输出版本绑定的编辑意图；作者修改由 ProjectSession 管理。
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
    InspectorEditability, operation_for_edit, operation_for_inspector_field,
};
use crate::blueprint_debug::DebugProjection;
pub use crate::blueprint_debug::{
    BlueprintBreakpointMarker, BlueprintDebugAction, BlueprintDebugContext, BlueprintDebugRequest,
};
use crate::blueprint_paint::{BlueprintGrid, BlueprintPaint};
use crate::input_intent as editor_input;
use blueprint_editor::inspector_schema::{
    Field, FieldEditorKind, field_editor_kind, fields, parse_field,
};
use blueprint_editor::{
    BlueprintEditor, BlueprintNode, BlueprintPinId, GraphTarget, NodeId, PinDirection,
};
use cell_graphics::UiMesh;
use eui::{
    DeclarativeError, EventContext, Renderer, StrokeStyle, UiAction, UiActionKind, UiActionValue,
    UiEvent, UiEventKind, UiEventPhase, UiSelectionKey, Widget, WidgetDescriptor,
    WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    sync::Arc,
};
use web_time::Instant;

#[path = "node_inspector_domain.rs"]
pub(crate) mod node_inspector_domain;

#[path = "blueprint_field_feedback.rs"]
mod field_feedback;
use field_feedback::PendingField;
#[path = "blueprint_wire_feedback.rs"]
pub(crate) mod wire_feedback;
use wire_feedback::{PendingWire, WirePreview, presented_edges};
#[path = "blueprint_pointer_intents.rs"]
mod pointer_intents;
#[path = "blueprint_wire_hit_cache.rs"]
mod wire_hit_cache;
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

const WIRE_SNAP_RADIUS: f32 = crate::blueprint_paint::WireFusion::RANGE;
const MIN_CANVAS_ZOOM: f32 = crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.min_canvas_zoom;
const MAX_CANVAS_ZOOM: f32 = crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.max_canvas_zoom;

/// 绑定当前画布几何的待处理绝对缩放请求，不修改作者状态。
#[derive(Clone, Copy)]
struct CanvasZoomRequest {
    geometry: CanvasGeometry,
    factor: f32,
}

fn disconnect_icon_rect(point: Vec2) -> Rect {
    let half = crate::blueprint_theme::BlueprintCanvasTheme::DEFAULT.disconnect_icon_half_size;
    Rect::from_min_max(point - Vec2::splat(half), point + Vec2::splat(half))
}

/// 蓝图各视图共用的展示协调状态，包含只读图投影、选择、草稿和意图队列；作品权威仍归 ProjectSession。
#[derive(Default)]
struct State {
    debug: DebugProjection,
    debug_menu: Option<DebugMenuLease>,
    debug_canvas: Option<WidgetId>,
    organization_properties: Option<OrganizationPropertiesDraft>,
    organization_properties_generation: u64,
    organization_properties_lease: Option<OrganizationPropertiesLease>,
    organization_layout: Option<OrganizationLayoutDraft>,
    organization_layout_generation: u64,
    organization_region_active: bool,
    organization_point_draft: bool,
    group_scope: Option<blueprint_editor::PresentationId>,
    selected_presentation: Option<blueprint_editor::PresentationId>,
    organization_title: String,
    organization_controls: Option<OrganizationControlLease>,
    organization_menu: Option<OrganizationMenuLease>,
    document: Option<Arc<BlueprintEditor>>,
    author_source: Option<std::sync::Weak<BlueprintEditor>>,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    author_root: Option<cell_project::ProjectDocumentRootId>,
    selected: Option<NodeId>,
    selected_nodes: Vec<NodeId>,
    selected_wire: Option<(NodeId, BlueprintPinId)>,
    actions: Vec<Option<NodeId>>,
    selection_actions: Vec<(Vec<NodeId>, Option<NodeId>)>,
    status: String,
    availability: Option<crate::blueprint_availability::BlueprintAvailability>,
    inspector_draft_grants: Option<(BlueprintEditContext, InspectorEditability)>,
    operation_feedback: Option<(Option<BlueprintEditContext>, String)>,
    ui_feedback: Vec<String>,
    node_search_open: bool,
    epoch: u64,
    context: Option<BlueprintEditContext>,
    graph_owner: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    author_context: Option<BlueprintEditContext>,
    inspector_metadata: Option<crate::inspector_metadata::BlueprintInspectorMetadata>,
    inspector_validation: Option<InspectorValidation>,
    inspector_metadata_epoch: u64,
    inspector_values_receipt: Option<BlueprintAppliedReceipt>,
    node_inspector: node_inspector_domain::NodeInspectorProjection,
    applied_receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    rejected_generation: u64,
    cleared_edits_generation: u64,
    pointer_submission_ack: Option<(BlueprintEditAction, bool)>,
    read_only: bool,
    busy: bool,
    presentation_suspended: bool,
    presentation_invalid: bool,
    edits: Vec<BlueprintEditAction>,
    geometry: Option<CanvasGeometry>,
    requested_zoom: Option<CanvasZoomRequest>,
    painted_canvas: Option<PaintedCanvas>,
    geometry_lease: u64,
    view_ids: Vec<WidgetId>,
    canvas_ids: BTreeSet<WidgetId>,
    document_lifetime: bool,
    grid: BlueprintGrid,
    suppress_wheel: bool,
    pan_inertia_active: bool,
    input_actions: BlueprintInputActions,
    disconnect_cursor: Option<Vec2>,
    pending_move: Option<PendingMove>,
    pending_field: Option<PendingField>,
    field_view_generation: u64,
    field_draft_generation: u64,
    field_ack: Option<(BlueprintAppliedReceipt, u64, u64)>,
    pending_wire: Option<PendingWire>,
    field_select: Option<(WidgetId, FieldLease)>,
    field_checkbox: Option<(WidgetId, FieldLease)>,
    inspector_title_widget: Option<WidgetId>,
    event_once_menu: Option<EventOnceMenuLease>,
    event_once_requests: Vec<EventOnceRequest>,
    widget_reference_context: Option<BlueprintEditContext>,
    widget_reference_capabilities: std::collections::BTreeMap<NodeId, (bool, bool)>,
    widget_reference_labels: std::collections::BTreeMap<NodeId, (String, bool)>,
    widget_reference_label_context: Option<BlueprintEditContext>,
    widget_getter_requests: Vec<WidgetGetterRequest>,
}

/// 已完成校验的弱引用备忘，不是活动作者/来源租约；最后一个文档关闭时仍释放不可变来源。
struct InspectorValidation {
    context: BlueprintEditContext,
    definition: std::sync::Weak<blueprint_editor::BlueprintDefinition>,
    host_specs: Vec<blueprint::HostOperationSpec>,
    bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
}

/// 只读执行意图，不进入作者编辑队列。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventOnceRequest {
    pub context: BlueprintEditContext,
    pub node: NodeId,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetGetterOperation {
    Value,
    Text,
}
/// UI 控件引用节点的获取值/文本请求，携带原作者上下文及画布租约。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetGetterRequest {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub operation: WidgetGetterOperation,
    pub geometry: CanvasGeometry,
}

/// 一次事件菜单打开时的请求、几何和菜单项身份，防止迟到选择复用新上下文。
#[derive(Clone, Copy)]
struct EventOnceMenuLease {
    request: EventOnceRequest,
    geometry: CanvasGeometry,
    menu: WidgetId,
    item: eui::MenuItemId,
    get_value: Option<eui::MenuItemId>,
    get_text: Option<eui::MenuItemId>,
}

/// 只读节点调试菜单的来源、标记代际与屏幕几何租约。
#[derive(Clone, Copy)]
struct DebugMenuLease {
    context: BlueprintDebugContext,
    node: NodeId,
    epoch: u64,
    menu: WidgetId,
    toggle_or_remove: eui::MenuItemId,
    enabled: Option<(eui::MenuItemId, bool)>,
    remove: bool,
    bounds: Rect,
    origin: Vec2,
    scale: f32,
}

impl DebugMenuLease {
    fn valid(self, state: &State) -> bool {
        self.epoch == state.debug.epoch
            && state.debug.accepts(self.context, self.node)
            && state.document.as_ref().is_some_and(|document| {
                crate::organization_view::node_visible(document, state.group_scope, self.node)
            })
    }
}
impl EventOnceMenuLease {
    fn valid(self, state: &State) -> bool {
        state.context == Some(self.request.context)
            && !state.busy
            && state.geometry == Some(self.geometry)
            && state.document.as_ref().is_some_and(|document| {
                document.node(self.request.node).is_some_and(|node| {
                    node.template == blueprint_editor::NodeTemplate::BeginPlay
                        || (node.template == blueprint_editor::NodeTemplate::GetBinding
                            && state.widget_reference_context == Some(self.request.context)
                            && state.widget_reference_capabilities.contains_key(&node.id))
                })
            })
    }
}

/// 属性面板只读投影，包含目标节点、字段、待处理反馈、可编辑能力与选项。
#[derive(Clone)]
pub struct BlueprintInspectorSnapshot {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub fields: Vec<blueprint_editor::inspector_schema::FieldSpec>,
    pub pending: Option<(Field, String)>,
    /// 普通属性的确认能力，包括节点宽高。
    pub editable: bool,
    /// X/Y 的确认能力。
    pub position_editable: bool,
    /// 绑定版本、图和节点的不透明选择键；值保持类型化直到 Command 规划。
    pub choices: Vec<(Field, Vec<BlueprintInspectorChoice>)>,
}
/// 将不透明选择键与标签关联到真实类型化语义值的属性选项。
#[derive(Clone, Debug)]
pub struct BlueprintInspectorChoice {
    pub key: String,
    pub label: String,
    pub value: cell_semantics::SemanticValue,
}

fn library_field_has_override(node: &BlueprintNode, field: Field) -> bool {
    let blueprint_editor::NodeProperty::LibraryCall(call) = &node.property else {
        return false;
    };
    match field {
        Field::LibraryContext => call.context_target.is_some(),
        Field::LibraryInput(port) => call.input_overrides.contains_key(&port),
        Field::LibraryParameter(parameter) => call.parameter_overrides.contains_key(&parameter),
        _ => false,
    }
}

/// 仅冻结展示；手势捕获与作者图相互独立。
#[derive(Clone)]
struct PendingMove {
    context: BlueprintEditContext,
    node: NodeId,
    position: Vec2,
    others: std::collections::BTreeMap<NodeId, Vec2>,
    accepted: bool,
}

impl PendingMove {
    fn from_kind(context: BlueprintEditContext, kind: &BlueprintEditKind) -> Option<Self> {
        let (node, position, others) = match kind {
            BlueprintEditKind::Move { node, position } => (*node, *position, Default::default()),
            BlueprintEditKind::MoveMany { positions } => {
                let &(node, position) = positions.first()?;
                (node, position, positions.iter().skip(1).copied().collect())
            }
            _ => return None,
        };
        Some(Self {
            context,
            node,
            position,
            others,
            accepted: false,
        })
    }
    fn matches(&self, action: &BlueprintEditAction) -> bool {
        self.context == action.context
            && match &action.kind {
                BlueprintEditKind::Move { node, position } => {
                    self.others.is_empty() && self.node == *node && self.position == *position
                }
                BlueprintEditKind::MoveMany { positions } => {
                    positions.len() == self.others.len() + 1
                        && positions.first() == Some(&(self.node, self.position))
                        && positions
                            .iter()
                            .skip(1)
                            .all(|(id, p)| self.others.get(id) == Some(p))
                }
                _ => false,
            }
    }
    fn position_for(&self, id: NodeId) -> Option<Vec2> {
        if id == self.node {
            Some(self.position)
        } else {
            self.others.get(&id).copied()
        }
    }
}

fn node_move_kind(
    node: NodeId,
    position: Vec2,
    others: std::collections::BTreeMap<NodeId, Vec2>,
) -> BlueprintEditKind {
    if others.is_empty() {
        BlueprintEditKind::Move { node, position }
    } else {
        BlueprintEditKind::MoveMany {
            positions: std::iter::once((node, position)).chain(others).collect(),
        }
    }
}

/// 某节点由草稿表示时捕获的静态画布切片，不含作者数据；展示基线变化即丢弃。
#[derive(Clone, Copy, PartialEq)]
struct CanvasPaintCacheKey {
    document: usize,
    epoch: u64,
    bounds: Rect,
    origin: Vec2,
    scale: f32,
    selected: Option<NodeId>,
    moving: NodeId,
}

/// 移动节点前后静态节点和连线 Mesh 的可丢弃缓存及命中计数。
#[derive(Default)]
struct CanvasPaintCache {
    key: Option<CanvasPaintCacheKey>,
    static_wires: UiMesh,
    nodes_before_moving: UiMesh,
    nodes_after_moving: UiMesh,
    #[cfg(test)]
    rebuilds: u64,
    #[cfg(test)]
    hits: u64,
}

/// 当前指针附近的连线目标及其距离、位置和兼容性展示结果。
#[derive(Clone, Copy, Debug, PartialEq)]
struct WireCandidate {
    node: NodeId,
    pin: usize,
    position: Vec2,
    distance: f32,
    compatible: bool,
}

type PinEndpoint = (NodeId, BlueprintPinId);

#[derive(Default)]
struct PinHover {
    target: Option<PinEndpoint>,
    sampled_target: Option<PinEndpoint>,
    tracks: Vec<(PinEndpoint, eui::InteractionMotion)>,
}

impl PinHover {
    fn needs_frame(&self) -> bool {
        self.target != self.sampled_target
            || self.tracks.iter().any(|(_, motion)| motion.is_active())
    }

    fn update(&mut self, delta: f32, theme: eui::MotionTheme) -> bool {
        let theme = eui::MotionTheme {
            hover_out: theme.hover_in,
            ..theme
        };
        self.sampled_target = self.target;
        if let Some(target) = self.target
            && !self.tracks.iter().any(|(pin, _)| *pin == target)
        {
            self.tracks
                .push((target, eui::InteractionMotion::default()));
        }
        let mut changed = false;
        self.tracks.retain_mut(|(pin, motion)| {
            let active = Some(*pin) == self.target;
            if theme.enabled && !theme.reduced_motion {
                changed |= motion.update(active, false, false, delta, theme);
            } else {
                let before = motion.hover();
                motion.snap_to(active, false, false);
                changed |= before != motion.hover();
            }
            active || motion.hover() > 0.
        });
        changed
    }

    fn strength(&self, node: &BlueprintNode, pin: usize) -> f32 {
        node.pin_id(pin)
            .and_then(|id| self.tracks.iter().find(|(pin, _)| *pin == (node.id, id)))
            .map_or(0., |(_, motion)| motion.hover())
    }

    fn is_visible(&self) -> bool {
        self.tracks.iter().any(|(_, motion)| motion.hover() > 0.)
    }

    fn has_connected_wire(&self, document: &BlueprintEditor, preview: Option<WirePreview>) -> bool {
        self.tracks.iter().any(|((node, pin), motion)| {
            motion.hover() > 0.
                && document
                    .node(*node)
                    .and_then(|node| node.pin_index(*pin))
                    .is_some_and(|index| {
                        presented_edges(document, preview)
                            .any(|edge| edge_touches_pin(&edge, (*node, index)))
                    })
        })
    }
}

fn edge_touches_pin(edge: &blueprint_editor::BlueprintConnection, pin: (NodeId, usize)) -> bool {
    (edge.from_node, edge.from_pin) == pin || (edge.to_node, edge.to_pin) == pin
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WirePaint {
    Base,
    PinHover,
}

impl State {
    /// 选择拥有未提交手势，不拥有已接受命令；已接受展示保留到作者交付或终态拒绝。
    fn cancel_unsubmitted_move(&mut self) {
        let Some(pending) = self
            .pending_move
            .as_ref()
            .filter(|pending| !pending.accepted)
        else {
            return;
        };
        // 取消预览时不得留下稍后分派的动作；此处不取消其它动作种类或身份。
        self.edits.retain(|action| !pending.matches(action));
        self.pending_move = None;
    }

    fn select_target(&mut self, target: Option<NodeId>, intent: editor_input::SelectionIntent) {
        self.selected_wire = None;
        let mut nodes = self.selected_nodes.clone();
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
        if self.selected != primary || self.selected_nodes != nodes {
            self.field_view_generation = self.field_view_generation.wrapping_add(1);
            self.pending_field = None;
            self.cancel_unsubmitted_move();
            self.field_select = None;
            self.selected = primary;
            self.selected_nodes = nodes.clone();
            self.epoch = self.epoch.wrapping_add(1);
        }
        if intent == editor_input::SelectionIntent::Replace {
            // 本批输入中，后续替换选择覆盖较早的修饰键点击。
            self.selection_actions.clear();
            // 只有最终替换选择属于本帧展示；重放较早选择会使更新且已捕获的拖动失效。
            self.actions.clear();
            self.actions.push(primary);
        } else {
            self.selection_actions.push((nodes, primary));
        }
    }
    fn inspector_fields(
        &self,
        node: &BlueprintNode,
    ) -> Vec<blueprint_editor::inspector_schema::FieldSpec> {
        if let Some(metadata) = self.inspector_metadata.as_ref().filter(|metadata| {
            Some(metadata.context) == self.context && Some(metadata.context) == self.author_context
        }) {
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
        if let Some(metadata) = self.inspector_metadata.as_ref().filter(|metadata| {
            Some(metadata.context) == self.context && Some(metadata.context) == self.author_context
        }) {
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
        let editable = !self.presentation_suspended
            && self.author_context == Some(context)
            && self.selected_nodes.as_slice() == [node]
            && !self.read_only
            && !self.busy
            && self.pending_field.is_none()
            && self.pending_wire.is_none()
            && self.pending_move.is_none();
        InspectorEditability::for_operations(|op| editable && self.operation_reason(op).is_none())
    }

    fn inspector_choices(
        &self,
        node: &BlueprintNode,
        field: Field,
    ) -> Vec<BlueprintInspectorChoice> {
        let Some(metadata) = self.inspector_metadata.as_ref().filter(|metadata| {
            Some(metadata.context) == self.context && Some(metadata.context) == self.author_context
        }) else {
            return Vec::new();
        };
        blueprint_editor::inspector_schema::choices(node, field, &metadata.declaration_context())
            .into_iter()
            .enumerate()
            .map(|(index, choice)| BlueprintInspectorChoice {
                key: format!(
                    "declaration/{}/{}/{}/{}",
                    self.inspector_metadata_epoch,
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
            self.cleared_edits_generation = self.cleared_edits_generation.wrapping_add(1);
        }
        self.edits.clear();
        if self.pending_wire.as_ref().is_some_and(|p| !p.accepted) {
            self.pending_wire = None;
            self.epoch = self.epoch.wrapping_add(1);
        }
        if self.pending_field.as_ref().is_some_and(|p| !p.accepted) {
            self.pending_field = None;
            self.epoch = self.epoch.wrapping_add(1);
        }
        if self
            .pending_move
            .as_ref()
            .is_some_and(|pending| !pending.accepted)
        {
            self.pending_move = None;
            self.epoch = self.epoch.wrapping_add(1);
        }
    }
}
/// Host 输入路由提供的画布动作状态，用于接入通用作者快捷操作。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlueprintInputActions {
    /// 作者快捷键归应用管理，独立视图夹具保留本地路由。
    pub author_shortcuts_managed: bool,
    pub disconnect: bool,
    /// Input 提供的无歧义修饰键配置；在窄适配器按当前指针事件求值。
    pub disconnect_modifiers: Option<eui::UiModifiers>,
    pub confirm: bool,
    pub cancel: bool,
    pub delete: bool,
    pub navigate_up: bool,
    pub navigate_down: bool,
    pub navigate_home: bool,
    pub navigate_end: bool,
}
#[derive(Clone, Copy)]
enum BlueprintKeyAction {
    Confirm,
    Cancel,
    Delete,
    NavigateUp,
    NavigateDown,
    NavigateHome,
    NavigateEnd,
}
fn key_action(s: &State, event: &UiEvent, action: BlueprintKeyAction) -> bool {
    let Some(key) = editor_input::key(event) else {
        return false;
    };
    let configured = match action {
        BlueprintKeyAction::Confirm => s.input_actions.confirm,
        BlueprintKeyAction::Cancel => s.input_actions.cancel,
        BlueprintKeyAction::Delete => s.input_actions.delete,
        BlueprintKeyAction::NavigateUp => s.input_actions.navigate_up,
        BlueprintKeyAction::NavigateDown => s.input_actions.navigate_down,
        BlueprintKeyAction::NavigateHome => s.input_actions.navigate_home,
        BlueprintKeyAction::NavigateEnd => s.input_actions.navigate_end,
    };
    if configured {
        return true;
    }
    #[cfg(test)]
    return matches!(
        (action, key),
        (
            BlueprintKeyAction::Confirm,
            editor_input::KeyIntent::Confirm
        ) | (BlueprintKeyAction::Cancel, editor_input::KeyIntent::Cancel)
            | (BlueprintKeyAction::Delete, editor_input::KeyIntent::Delete)
            | (
                BlueprintKeyAction::NavigateUp,
                editor_input::KeyIntent::NavigateUp
            )
            | (
                BlueprintKeyAction::NavigateDown,
                editor_input::KeyIntent::NavigateDown
            )
            | (
                BlueprintKeyAction::NavigateHome,
                editor_input::KeyIntent::NavigateHome
            )
            | (
                BlueprintKeyAction::NavigateEnd,
                editor_input::KeyIntent::NavigateEnd
            )
    );
    #[cfg(not(test))]
    let _ = key;
    #[cfg(not(test))]
    false
}
/// 共享蓝图展示状态的协调句柄，连接作者投影、画布、侧栏和意图队列，不直接写作品。
impl State {
    fn operation_reason(&self, operation: &str) -> Option<String> {
        if let Some(availability) = &self.availability {
            availability.reason(self.context, operation)
        } else {
            // 独立宿主保留原合同；正式 Host 构造时显式投影 Default(未知/拒绝)，不借输入标志推断权限。
            None
        }
    }
    fn current_operation_error(&self) -> Option<&str> {
        self.operation_feedback
            .as_ref()
            .filter(|(context, _)| {
                context.is_none() || *context == self.context.or(self.author_context)
            })
            .map(|(_, message)| message.as_str())
    }
    fn deny_operation(&mut self, operation: &str) -> bool {
        if let Some(reason) = self.operation_reason(operation) {
            self.ui_feedback.push(reason.clone());
            self.operation_feedback = Some((self.context, reason));
            self.epoch = self.epoch.wrapping_add(1);
            true
        } else {
            false
        }
    }
}
#[derive(Clone, Default)]
pub struct BlueprintViews {
    state: Rc<RefCell<State>>,
}
impl BlueprintViews {
    pub fn set_operation_availability(
        &self,
        value: crate::blueprint_availability::BlueprintAvailability,
    ) {
        let mut state = self.state.borrow_mut();
        if state.availability.as_ref() != Some(&value) {
            if !value.pending {
                state.inspector_draft_grants = value.context.map(|context| {
                    let grants = InspectorEditability::for_operations(|op| {
                        value.reason(Some(context), op).is_none()
                    });
                    (context, grants)
                });
            }
            state.availability = Some(value);
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn set_operation_feedback(
        &self,
        context: Option<BlueprintEditContext>,
        message: Option<String>,
    ) {
        let mut state = self.state.borrow_mut();
        let value = message.map(|message| (context, message));
        if state.operation_feedback != value {
            state.operation_feedback = value;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn operation_feedback(&self) -> Option<String> {
        let s = self.state.borrow();
        s.current_operation_error().map(str::to_owned)
    }
    pub fn take_ui_feedback(&self) -> Vec<String> {
        std::mem::take(&mut self.state.borrow_mut().ui_feedback)
    }
    pub fn operation_owner_context(&self) -> Option<BlueprintEditContext> {
        let s = self.state.borrow();
        (!s.presentation_suspended)
            .then_some(s.context.or(s.author_context))
            .flatten()
    }
    pub fn operation_reason(&self, operation: &str) -> Option<String> {
        self.state.borrow().operation_reason(operation)
    }
    pub fn handle_node_search_action(&self, action: &UiAction, scene: &mut eui::UiScene) -> bool {
        let ids = self
            .state
            .borrow()
            .canvas_ids
            .iter()
            .copied()
            .collect::<Vec<_>>();
        for id in ids {
            if scene
                .with_widget_mut(id, |w| {
                    let Some(view) = w.as_any_mut().downcast_mut::<View>() else {
                        return false;
                    };
                    view.cancel_stale();
                    view.node_search.handle_action(action)
                })
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }
    pub fn node_search_open(&self) -> bool {
        self.state.borrow().node_search_open
    }

    // 只有保留式 BlueprintDocument 将投影生命周期交给实际画布；普通纯侧栏消费者仍显式持有来源。
    pub(crate) fn bind_document_lifetime(&self) {
        self.state.borrow_mut().document_lifetime = true;
    }

    /// 绑定 Host 授权的调试来源，独立于作者权限。
    pub fn set_debug_context(&self, context: Option<BlueprintDebugContext>) {
        self.state.borrow_mut().debug.set_context(context);
    }

    pub fn debug_context(&self) -> Option<BlueprintDebugContext> {
        self.state.borrow().debug.context
    }

    /// 真实保留画布 ID；只读固定视图也可取得。
    pub fn debug_canvas_widget(&self) -> Option<WidgetId> {
        self.state.borrow().debug_canvas
    }

    /// 仅返回正式作者 ID；折叠组边界视觉不进入集合。
    pub fn debug_node_ids(&self) -> Vec<NodeId> {
        self.state.borrow().debug.nodes.iter().copied().collect()
    }

    pub fn set_debug_markers(&self, markers: Vec<BlueprintBreakpointMarker>) {
        self.state.borrow_mut().debug.set_markers(markers);
    }

    pub fn take_debug_request(&self) -> Option<BlueprintDebugRequest> {
        self.state.borrow_mut().debug.take_request()
    }

    /// Host 统一 Input 路由须先建立画布焦点；此处仅排队意图，不改变作者或断点权威。
    pub fn request_toggle_selected_breakpoint(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let (Some(context), Some(node)) = (state.debug.context, state.selected) else {
            return false;
        };
        if !state.document.as_ref().is_some_and(|document| {
            crate::organization_view::node_visible(document, state.group_scope, node)
        }) {
            return false;
        }
        state.debug.enqueue(BlueprintDebugRequest {
            context,
            node,
            action: BlueprintDebugAction::Toggle,
        })
    }

    /// 前端 QA 的只读计数器；作者修订不能来自这些值。
    pub fn canvas_cache_stats(&self, scene: &eui::UiScene) -> Option<(u64, u64, usize, usize)> {
        self.state.borrow().view_ids.iter().find_map(|id| {
            scene
                .with_widget(*id, |widget| {
                    let view = widget.as_any().downcast_ref::<View>()?;
                    if !matches!(view.kind, Kind::Canvas) {
                        return None;
                    }
                    let paint = view.pan_cache.borrow();
                    let hit = view.wire_hit_cache.borrow();
                    Some((
                        paint.node_rebuilds,
                        paint.wire_rebuilds,
                        hit.builds,
                        hit.curves_rebuilt,
                    ))
                })
                .flatten()
        })
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(View::new(Kind::Canvas, self.state.clone()))
    }
    /// 返回这些视图所属的保留画布，不创建第二个画布。
    pub fn canvas_widget_id(&self, scene: &eui::UiScene) -> Option<WidgetId> {
        self.state.borrow().view_ids.iter().find_map(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<View>()
                        .is_some_and(|view| matches!(view.kind, Kind::Canvas))
                })
                .filter(|found| *found)
                .map(|_| *id)
        })
    }
    /// Host 切换编辑表面时退役未确认指针/行内缓冲；已释放动作和待处理提交仍归原分派持有。
    pub fn cancel_input_drafts(&self, scene: &mut eui::UiScene) -> bool {
        let ids = self.state.borrow().view_ids.clone();
        let mut changed = false;
        for id in ids {
            changed |= scene
                .with_widget_mut(id, |widget| {
                    let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                        return false;
                    };
                    let changed = view.gesture.is_some()
                        || view
                            .organization_region_draft
                            .as_ref()
                            .is_some_and(|draft| !draft.submitted)
                        || view.state.borrow().organization_layout.is_some()
                        || view.state.borrow().organization_properties.is_some()
                        || view.organization_point_draft.is_some()
                        || view.drag.is_some()
                        || view.marquee.is_some()
                        || view.event_once_menu.is_visible()
                        || view.field.is_some();
                    view.close_event_once_menu();
                    view.cancel_organization_point();
                    view.cancel_organization_region(false);
                    view.state.borrow_mut().organization_layout = None;
                    view.state.borrow_mut().cancel_organization_properties();
                    view.cancel_pointer_intents(false);
                    view.gesture = None;
                    view.drag = None;
                    view.field_input.retire_edit_session(true);
                    view.cancel_field();
                    if changed {
                        view.dirty = true;
                    }
                    changed
                })
                .unwrap_or(false);
        }
        changed
    }
    pub fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    let Some(view) = widget.as_any().downcast_ref::<View>() else {
                        return false;
                    };
                    let pointer = match &view.gesture {
                        Some(Gesture::Node { dragging, .. }) => *dragging,
                        Some(
                            Gesture::Wire { .. }
                            | Gesture::Disconnect { .. }
                            | Gesture::DisconnectWire { .. },
                        ) => true,
                        None => false,
                    };
                    let deferred = view.deferred_drag.as_ref().is_some_and(|draft| {
                        !draft.released && draft.position() != draft.expected.position
                    });
                    let text = view.field.is_some_and(|field| {
                        let state = view.state.borrow();
                        state
                            .document
                            .as_ref()
                            .and_then(|document| document.node(field.node))
                            .and_then(|node| {
                                state
                                    .inspector_fields(node)
                                    .into_iter()
                                    .find(|spec| spec.field == field.field)
                            })
                            .is_some_and(|spec| {
                                !view.field_input.preedit().is_empty()
                                    || view.field_input.text() != spec.value
                            })
                    });
                    pointer
                        || deferred
                        || text
                        || view.organization_point_draft.is_some()
                        || view
                            .organization_region_draft
                            .as_ref()
                            .is_some_and(|draft| !draft.submitted)
                        || view.state.borrow().organization_layout.is_some()
                        || view.state.borrow().organization_properties.is_some()
                })
                .unwrap_or(false)
        })
    }
    pub fn rebind_sidebars(&self, scene: &mut eui::UiScene, ids: &[WidgetId]) {
        for &id in ids {
            let needs_rebind = scene.with_widget(id, |widget| {
                widget.as_any().downcast_ref::<View>().is_some_and(|view| {
                    !matches!(view.kind, Kind::Canvas) && !Rc::ptr_eq(&view.state, &self.state)
                })
            });
            if needs_rebind == Some(true) {
                scene.with_widget_mut(id, |widget| {
                    if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                        view.rebind(self.state.clone());
                    }
                });
            }
        }
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("BlueprintCanvas", Kind::Canvas),
            ("BlueprintHierarchy", Kind::Hierarchy),
        ] {
            let state = self.state.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(View::new(kind, state.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn sync(
        &self,
        document: Option<Arc<BlueprintEditor>>,
        selected: Option<NodeId>,
        status: String,
    ) {
        let mut s = self.state.borrow_mut();
        let same = match (&s.document, &document) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same_geometry = same
            || match (&s.document, &document) {
                (Some(a), Some(b)) => crate::organization_view::same_geometry(a, b),
                (None, None) => true,
                _ => false,
            };
        if same && selected == s.selected && status == s.status {
            return;
        }
        if document.is_none() {
            s.pending_wire = None;
            s.pending_move = None;
        }
        if document.is_none() || selected != s.selected {
            s.field_view_generation = s.field_view_generation.wrapping_add(1);
            s.pending_field = None;
            s.cancel_unsubmitted_move();
            s.field_select = None;
            s.inspector_title_widget = None;
        }
        if !same && !same_geometry {
            s.author_context = None;
            s.actions.clear();
            s.selection_actions.clear();
            s.clear_queued_edits();
            s.field_select = None;
            s.geometry = None;
            s.selected_wire = None;
        }
        let mut scope = s.group_scope;
        for _ in 0..64 {
            let Some(id) = scope else {
                break;
            };
            if document
                .as_ref()
                .is_some_and(|d| d.presentation.groups.contains_key(&id))
            {
                break;
            }
            scope = s
                .document
                .as_ref()
                .and_then(|d| d.presentation.groups.get(&id))
                .and_then(|g| g.parent);
        }
        s.group_scope = scope;
        if s.selected_presentation.is_some_and(|id| {
            !document.as_ref().is_some_and(|d| {
                d.presentation.groups.contains_key(&id) || d.presentation.comments.contains_key(&id)
            })
        }) {
            s.selected_presentation = None;
        }
        if !same {
            s.debug
                .sync_nodes(document.iter().flat_map(|d| d.nodes.iter().map(|n| n.id)));
        }
        if !same {
            s.note_inspector_document_change(document.as_deref(), selected);
        }
        s.document = document;
        let previous = std::mem::take(&mut s.selected_nodes);
        s.selected_nodes = previous
            .into_iter()
            .filter(|id| s.document.as_ref().is_some_and(|d| d.node(*id).is_some()))
            .collect();
        if selected != s.selected || selected.is_some_and(|id| !s.selected_nodes.contains(&id)) {
            s.selected_nodes = selected.into_iter().collect();
            s.selected_wire = None;
        }
        s.selected = selected;
        s.status = status;
        s.epoch = s.epoch.wrapping_add(1);
    }
    /// 绑定当前作者快照后同步临时选择。
    pub fn set_selections(&self, nodes: &[NodeId], primary: Option<NodeId>) {
        let mut s = self.state.borrow_mut();
        let mut nodes = nodes
            .iter()
            .copied()
            .filter(|id| s.document.as_ref().is_some_and(|d| d.node(*id).is_some()))
            .collect::<Vec<_>>();
        nodes.sort_unstable();
        nodes.dedup();
        let primary = primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        if s.selected_nodes != nodes || s.selected != primary {
            s.field_view_generation = s.field_view_generation.wrapping_add(1);
            s.pending_field = None;
            s.selected_wire = None;
            s.selected_nodes = nodes;
            s.selected = primary;
            s.cancel_unsubmitted_move();
            s.field_select = None;
            s.inspector_title_widget = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn has_selected_wire(&self) -> bool {
        self.state.borrow().selected_wire.is_some()
    }

    /// 仅按身份检查属性输入接入，不构造字段值或选项载荷；不能用主节点冒充多选集合。
    pub fn inspector_identity(&self) -> Option<(BlueprintEditContext, NodeId)> {
        let s = self.state.borrow();
        let context = s.context?;
        let node = s.selected?;
        if s.author_context != Some(context) || s.selected_nodes.as_slice() != [node] {
            return None;
        }
        s.document.as_ref()?.node(node)?;
        Some((context, node))
    }

    /// 推进本地输入代次，作者状态和原命令身份仍归项目会话。
    pub(crate) fn advance_inspector_draft(&self) {
        let mut s = self.state.borrow_mut();
        s.field_draft_generation = s.field_draft_generation.wrapping_add(1);
    }

    /// 分派后将控制器已生成的请求 ID 关联到原字段提交。
    pub fn bind_field_submission(
        &self,
        action: &BlueprintEditAction,
        request: cell_semantics::SemanticRequestId,
        binding_generation: u64,
        author_generation: u64,
    ) {
        let mut s = self.state.borrow_mut();
        if let Some(pending) = &mut s.pending_field
            && pending.lease.context == action.context
            && field_feedback::same_field_edit(&pending.kind, &action.kind)
        {
            pending.submission = Some((request, binding_generation, author_generation));
        }
    }

    /// 由原会话消费完整终态后调用，按原请求和代次返还字段反馈。
    pub fn field_submission_result(
        &self,
        request: cell_semantics::SemanticRequestId,
        binding_generation: u64,
        author_generation: u64,
        accepted: bool,
    ) {
        let mut s = self.state.borrow_mut();
        let Some(pending) = s.pending_field.as_ref() else {
            return;
        };
        if pending.view_generation != s.field_view_generation
            || !pending.submission.is_some_and(|(id, binding, view)| {
                id == request && binding == binding_generation && view == author_generation
            })
        {
            return;
        }
        if accepted {
            let pending = s.pending_field.as_mut().unwrap();
            pending.accepted = true;
            pending.terminal_accepted = true;
        } else {
            s.pending_field = None;
        }
        s.epoch = s.epoch.wrapping_add(1);
    }

    pub(crate) fn inspector_draft_generation(&self) -> u64 {
        self.state.borrow().field_draft_generation
    }

    pub(crate) fn inspector_acknowledged_successor(
        &self,
        before: BlueprintEditContext,
    ) -> Option<BlueprintEditContext> {
        let s = self.state.borrow();
        if s.presentation_suspended {
            return None;
        }
        let (receipt, view, generation) = s.field_ack?;
        (receipt.before == before
            && Some(receipt.after) == s.author_context
            && view == s.field_view_generation
            && generation < s.field_draft_generation)
            .then_some(receipt.after)
    }

    /// 暂态展示按完整来源保留文字和输入法草稿，确认仍核对原基线。
    pub(crate) fn inspector_retained_target(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> bool {
        let state = self.state.borrow();
        !state.read_only
            && state
                .context
                .is_some_and(|current| current.same_graph(context))
            && state.selected == Some(node)
            && state.selected_nodes.as_slice() == [node]
    }
    pub(crate) fn inspector_draft_editability(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
    ) -> InspectorEditability {
        let s = self.state.borrow();
        let editable = !s.read_only
            && s.context.is_some_and(|current| current.same_graph(context))
            && s.selected == Some(node)
            && s.selected_nodes.as_slice() == [node];
        if !editable {
            return InspectorEditability::default();
        }
        if s.availability
            .as_ref()
            .is_some_and(|availability| availability.pending)
        {
            // 保留同一图最近确认的草稿能力；提交仍核对当前能力及版本。
            return s
                .inspector_draft_grants
                .filter(|(previous, _)| previous.same_graph(context))
                .map(|(_, grants)| grants)
                .unwrap_or_default();
        }
        InspectorEditability::for_operations(|op| s.operation_reason(op).is_none())
    }

    /// 构造完整字段和选项投影，供结构挂载及显式查询使用。值刷新经选中节点游标读取可见字段。
    pub fn inspector_snapshot(&self) -> Option<BlueprintInspectorSnapshot> {
        let s = self.state.borrow();
        if s.presentation_suspended {
            return None;
        }
        let context = s.context?;
        let node = s.selected?;
        let author = s.document.as_ref()?.node(node)?;
        let fields = s.inspector_fields(author);
        let choices = fields
            .iter()
            .filter(|field| {
                matches!(
                    field.editor,
                    FieldEditorKind::Choice | FieldEditorKind::Reference
                )
            })
            .map(|field| (field.field, s.inspector_choices(author, field.field)))
            .collect();
        let editability = s.inspector_editability(context, node);
        Some(BlueprintInspectorSnapshot {
            context,
            node,
            fields,
            choices,
            pending: s
                .pending_field
                .as_ref()
                .filter(|pending| pending.lease.node == node)
                .map(|pending| (pending.lease.field, pending.value.clone())),
            editable: editability.property,
            position_editable: editability.position,
        })
    }

    /// 由已授权所属来源读取提供的不可变声明；其它版本/图的迟到元数据不能成为当前选项。
    pub fn set_author_metadata_source(
        &self,
        context: BlueprintEditContext,
        definition: Option<Arc<blueprint_editor::BlueprintDefinition>>,
        host_specs: Vec<blueprint::HostOperationSpec>,
        library_bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
    ) -> Result<bool, String> {
        self.set_author_metadata(definition.map(|definition| {
            crate::inspector_metadata::BlueprintInspectorMetadata {
                context,
                definition,
                host_specs,
                library_bindings,
            }
        }))
    }

    pub fn set_author_metadata(
        &self,
        metadata: Option<crate::inspector_metadata::BlueprintInspectorMetadata>,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if metadata
            .as_ref()
            .is_some_and(|metadata| Some(metadata.context) != state.context)
        {
            return Ok(false);
        }
        // 只有不可变声明分配及所属来源/操作目录/绑定作用域完全相同，才复用已完成校验；
        // Host 仍须为当前根提供新授权上下文。
        if let (Some(proof), Some(new)) = (&state.inspector_validation, &metadata) {
            let GraphTarget::Definition { definition, graph } = new.context.graph;
            if proof.context.project == new.context.project
                && proof.context.asset == new.context.asset
                && std::sync::Weak::ptr_eq(&proof.definition, &Arc::downgrade(&new.definition))
                && proof.host_specs == new.host_specs
                && proof.bindings == new.library_bindings
                && new.definition.id == definition
                && new
                    .definition
                    .graphs
                    .iter()
                    .any(|candidate| candidate.id == graph)
            {
                let changed_graph = state
                    .inspector_metadata
                    .as_ref()
                    .is_none_or(|old| old.context.graph != new.context.graph);
                state.inspector_metadata = metadata;
                if changed_graph {
                    state.inspector_metadata_epoch =
                        state.inspector_metadata_epoch.saturating_add(1);
                    state.epoch = state.epoch.wrapping_add(1);
                }
                return Ok(true);
            }
        }
        if state.inspector_metadata.is_none() && metadata.is_none() {
            return Ok(true);
        }
        let preserve_choice_keys = state
            .inspector_metadata
            .as_ref()
            .zip(metadata.as_ref())
            .is_some_and(|(before, after)| {
                state.inspector_values_receipt
                    == Some(BlueprintAppliedReceipt {
                        before: before.context,
                        after: after.context,
                    })
                    && before.host_specs == after.host_specs
                    && before.library_bindings == after.library_bindings
            });
        let metadata = metadata
            .map(|metadata| {
                crate::inspector_metadata::BlueprintInspectorMetadata::new(
                    metadata.context,
                    metadata.definition,
                    metadata.host_specs,
                )?
                .with_library_bindings(metadata.library_bindings)
            })
            .transpose()?;
        if let Some(metadata) = &metadata {
            state.inspector_validation = Some(InspectorValidation {
                context: metadata.context,
                definition: Arc::downgrade(&metadata.definition),
                host_specs: metadata.host_specs.clone(),
                bindings: metadata.library_bindings.clone(),
            });
        }
        let next_epoch = if preserve_choice_keys {
            state.inspector_metadata_epoch
        } else {
            state
                .inspector_metadata_epoch
                .checked_add(1)
                .ok_or_else(|| "属性选项租约已耗尽".to_owned())?
        };
        state.inspector_metadata = metadata;
        state.inspector_metadata_epoch = next_epoch;
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    /// 选择器将不透明键映射为当前授权声明中的类型化值。
    pub fn submit_inspector_choice(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        key: String,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(false);
        }
        if state.deny_operation("blueprint.property_set") {
            return Err(state.operation_reason("blueprint.property_set").unwrap());
        }
        let author = state
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        let choices = state.inspector_choices(author, field);
        let Some(choice) = choices.into_iter().find(|choice| choice.key == key) else {
            return Ok(false);
        };
        let context_metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|metadata| metadata.context == context)
            .ok_or_else(|| "需要当前授权的作者声明上下文".to_owned())?
            .declaration_context();
        if blueprint_editor::inspector_schema::field_value(author, field, &context_metadata)
            .as_ref()
            == Some(&choice.value)
        {
            return Ok(true);
        }
        let kind = blueprint_editor::inspector_schema::parse_typed_field(
            author,
            field,
            &choice.value,
            &context_metadata,
        )?;
        state.queue_field(
            FieldLease {
                context,
                node,
                field,
            },
            key,
            kind,
        );
        Ok(true)
    }

    pub fn set_inspector_title_widget(&self, id: Option<WidgetId>) {
        self.state.borrow_mut().inspector_title_widget = id;
    }

    pub(crate) fn inspector_confirmation_pending(&self) -> bool {
        let s = self.state.borrow();
        s.busy || s.pending_field.is_some() || s.pending_wire.is_some() || s.pending_move.is_some()
    }

    pub fn submit_inspector_field(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        value: String,
    ) -> Result<bool, String> {
        let mut s = self.state.borrow_mut();
        if s.context != Some(context)
            || s.author_context != Some(context)
            || s.selected != Some(node)
            || s.selected_nodes.as_slice() != [node]
            || s.read_only
            || s.busy
            || s.pending_field.is_some()
            || s.pending_wire.is_some()
            || s.pending_move.is_some()
        {
            return Ok(false);
        }
        let author = s
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        let Some(specification) = s.inspector_field(author, field) else {
            return Ok(false);
        };
        // 缺少声明目录时引用字段只读，不把类型化身份变成可编辑 UUID 文字；
        // 在展示门禁前先拒绝这种不支持的输入形状。
        if field_editor_kind(author, field) == FieldEditorKind::Reference {
            return Err("引用字段必须选择当前声明，不能使用 UUID 文本代替".into());
        }
        if specification.editor == FieldEditorKind::ReadOnly {
            return Ok(false);
        }
        let declaration_context = s
            .inspector_metadata
            .as_ref()
            .filter(|metadata| metadata.context == context)
            .map(|metadata| metadata.declaration_context());
        let parse = |text: &str| match declaration_context.as_ref() {
            Some(declarations) => blueprint_editor::inspector_schema::parse_field_with_context(
                author,
                field,
                text,
                declarations,
            ),
            None => parse_field(author, field, text),
        };
        let kind = parse(&value)?;
        let unchanged = parse(&specification.value)
            .ok()
            .is_some_and(|current| field_feedback::same_field_edit(&current, &kind));
        let operation = operation_for_edit(&kind);
        if s.deny_operation(operation) {
            return Err(s.operation_reason(operation).unwrap());
        }
        if !unchanged {
            s.queue_field(
                FieldLease {
                    context,
                    node,
                    field,
                },
                value,
                kind,
            );
        }
        Ok(true)
    }

    /// 本地结构化草稿使用的只读有界候选及真实声明资格；不改变作者图，也不授予 Source。
    pub fn inspector_library_value_editor(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
    ) -> Result<
        (
            blueprint_editor::PinType,
            Option<blueprint_editor::AuthorValue>,
            Arc<blueprint_editor::BlueprintDefinition>,
        ),
        String,
    > {
        let state = self.state.borrow();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
        {
            return Err("字段来源已变化，原草稿仍可取消".into());
        }
        let author = state
            .document
            .as_ref()
            .and_then(|d| d.node(node))
            .ok_or("节点已失效")?;
        let metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|m| m.context == context)
            .ok_or("完整库声明尚未载入")?;
        let candidate = blueprint_editor::inspector_schema::library_author_field_with_context(
            author,
            field,
            &metadata.declaration_context(),
        )?;
        Ok((candidate.ty, candidate.value, metadata.definition.clone()))
    }
    /// 既有版本绑定字段队列同时承载结构化值；Some 返回归一化预期值，None 表示未接纳写入。
    pub fn submit_inspector_author_value(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
        value: blueprint_editor::AuthorValue,
    ) -> Result<Option<blueprint_editor::AuthorValue>, String> {
        let mut state = self.state.borrow_mut();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(None);
        }
        if state.deny_operation("blueprint.property_set") {
            return Err(state.operation_reason("blueprint.property_set").unwrap());
        }
        let author = state
            .document
            .as_ref()
            .and_then(|d| d.node(node))
            .ok_or("节点已失效")?;
        if !state
            .inspector_field(author, field)
            .is_some_and(|spec| spec.editor == FieldEditorKind::AuthorValue)
        {
            return Ok(None);
        }
        let metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|m| m.context == context)
            .ok_or("完整库声明尚未载入")?;
        let declarations = metadata.declaration_context();
        let (kind, value) = blueprint_editor::inspector_schema::author_field_edit_with_context(
            author,
            field,
            &value,
            &declarations,
        )?;
        let current = blueprint_editor::inspector_schema::library_author_field_with_context(
            author,
            field,
            &declarations,
        )?;
        if current.value.as_ref() != Some(&value) {
            let summary = match &value {
                blueprint_editor::AuthorValue::Array { items, .. } => {
                    format!("列表 · {} 项", items.len())
                }
                blueprint_editor::AuthorValue::Struct { fields, .. } => {
                    format!("记录 · {} 个字段", fields.len())
                }
                blueprint_editor::AuthorValue::Enum { .. } => "枚举值".into(),
                blueprint_editor::AuthorValue::Color(_) => "颜色 · RGBA".into(),
                blueprint_editor::AuthorValue::Vector(_) => "向量 · XYZ".into(),
                _ => return Err("此字段请使用原文本或选项编辑器".into()),
            };
            state.queue_field(
                FieldLease {
                    context,
                    node,
                    field,
                },
                summary,
                kind,
            );
        }
        Ok(Some(value))
    }

    /// 用于启用库字段重置控件的只读作者投影。
    pub fn inspector_field_has_override(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
    ) -> bool {
        let state = self.state.borrow();
        if state.context != Some(context) || state.author_context != Some(context) {
            return false;
        }
        state
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .is_some_and(|node| library_field_has_override(node, field))
    }

    /// 重置与确认文字编辑进入同一语义 SetProperty 队列；属性按钮不直接修改文档或本地历史。
    pub fn reset_inspector_library_field(
        &self,
        context: BlueprintEditContext,
        node: NodeId,
        field: Field,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if state.context != Some(context)
            || state.author_context != Some(context)
            || state.selected != Some(node)
            || state.selected_nodes.as_slice() != [node]
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(false);
        }
        let author = state
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .ok_or_else(|| "节点已失效".to_owned())?;
        if !library_field_has_override(author, field) {
            return Ok(false);
        }
        let Some(spec) = state
            .inspector_field(author, field)
            .filter(|spec| spec.editor != FieldEditorKind::ReadOnly)
        else {
            return Ok(false);
        };
        let metadata = state
            .inspector_metadata
            .as_ref()
            .filter(|metadata| metadata.context == context)
            .ok_or_else(|| "函数库声明已失效".to_owned())?;
        let kind = blueprint_editor::inspector_schema::reset_field_with_context(
            author,
            field,
            &metadata.declaration_context(),
        )?;
        let pending = spec.value.clone();
        state.queue_field(
            FieldLease {
                context,
                node,
                field,
            },
            pending,
            kind,
        );
        Ok(true)
    }

    pub fn clear_wire_selection(&self) {
        let mut state = self.state.borrow_mut();
        if state.selected_wire.take().is_some() {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn selected_wire_delete_action(&self) -> Option<BlueprintEditAction> {
        let state = self.state.borrow();
        let context = state
            .context
            .filter(|_| !state.read_only && !state.busy && state.pending_wire.is_none())?;
        let (node, pin) = state.selected_wire?;
        state.document.as_ref()?.node(node)?.pin_index(pin)?;
        Some(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Disconnect { node, pin },
        })
    }
    pub fn take_selection_actions(&self) -> Vec<(Vec<NodeId>, Option<NodeId>)> {
        std::mem::take(&mut self.state.borrow_mut().selection_actions)
    }
    pub fn set_applied_receipt(
        &self,
        receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    ) {
        let receipt = receipt.filter(|receipt| receipt.before.same_graph(receipt.after));
        let mut state = self.state.borrow_mut();
        let receipt = receipt.filter(|receipt| {
            state
                .graph_owner
                .is_none_or(|owner| owner == receipt.after.view_key())
        });
        if state.applied_receipt != receipt {
            state.applied_receipt = receipt;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn node_drag_cursor(&self, scene: &eui::UiScene) -> Option<eui::CursorIcon> {
        let ids = self.state.borrow().view_ids.clone();
        ids.into_iter().find_map(|id| {
            scene
                .with_widget(id, |widget| {
                    let view = widget.as_any().downcast_ref::<View>()?;
                    if !matches!(view.kind, Kind::Canvas) {
                        return None;
                    }
                    if view.marquee.is_some() {
                        return Some(eui::CursorIcon::Crosshair);
                    }
                    ((matches!(view.gesture, Some(Gesture::Node { .. }))
                        && view.gesture_at_presented_bounds())
                        || view.deferred_drag.as_ref().is_some_and(|d| !d.released))
                    .then_some(eui::CursorIcon::Grabbing)
                })
                .flatten()
        })
    }
    /// 对当前已绘制画布执行有界只读接入检查；缺少几何、祖先不支持或索引已退役时拒绝自动化，不回退全场景搜索。
    pub fn semantics_interaction_blocked(
        &self,
        scene: &eui::UiScene,
        limits: eui::SemanticsLimits,
    ) -> bool {
        let (geometry, context) = {
            let state = self.state.borrow();
            (state.geometry, state.context)
        };
        let Some(geometry) = geometry.filter(|geometry| Some(geometry.context) == context) else {
            return true;
        };
        scene
            .with_widget_bounded(geometry.widget, limits, |widget| {
                let Some(view) = widget.as_any().downcast_ref::<View>() else {
                    return true;
                };
                if !Rc::ptr_eq(&view.state, &self.state) || !matches!(view.kind, Kind::Canvas) {
                    return true;
                }
                let state = self.state.borrow();
                view.gesture.is_some()
                    || view.organization_point_draft.is_some()
                    || view
                        .organization_region_draft
                        .as_ref()
                        .is_some_and(|draft| !draft.submitted)
                    || state.organization_layout.is_some()
                    || state.organization_properties.is_some()
                    || state.pending_move.is_some()
                    || state.pending_field.is_some()
                    || state.pending_wire.is_some()
                    || !state.edits.is_empty()
                    || !state.actions.is_empty()
                    || !state.selection_actions.is_empty()
                    || view.drag.is_some()
                    || view.field.is_some()
                    || view.marquee.is_some()
                    || !view.queued_drags.is_empty()
                    || view
                        .deferred_drag
                        .as_ref()
                        .is_some_and(|draft| !draft.released)
            })
            .unwrap_or(true)
    }

    pub fn has_active_interaction(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget.as_any().downcast_ref::<View>().is_some_and(|view| {
                        view.gesture.is_some()
                            || view.organization_point_draft.is_some()
                            || view
                                .organization_region_draft
                                .as_ref()
                                .is_some_and(|draft| !draft.submitted)
                            || view.state.borrow().organization_layout.is_some()
                            || view.state.borrow().organization_properties.is_some()
                            || view.drag.is_some()
                            || view.field.is_some()
                            || view.marquee.is_some()
                            || !view.queued_drags.is_empty()
                            || view.deferred_drag.as_ref().is_some_and(|d| !d.released)
                    })
                })
                .unwrap_or(false)
        })
    }
    /// 激活属性面板使用的同一标题字段，不合成按键事件。
    pub fn begin_rename(&self, scene: &mut eui::UiScene) -> bool {
        let (ids, lease, title, declared_title) = {
            let s = self.state.borrow();
            if s.read_only
                || s.busy
                || (s.pending_move.is_some()
                    || s.pending_field.is_some()
                    || s.pending_wire.is_some())
            {
                return false;
            }
            let (Some(context), Some(node)) = (s.context, s.selected) else {
                return false;
            };
            let Some(node) = s.document.as_ref().and_then(|document| document.node(node)) else {
                return false;
            };
            (
                s.view_ids.clone(),
                FieldLease {
                    context,
                    node: node.id,
                    field: Field::Title,
                },
                node.title.clone(),
                s.inspector_title_widget,
            )
        };
        if let Some(id) = declared_title
            && scene
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget.as_any_mut().downcast_mut::<eui::TextInput>()?;
                    if input.bounds().width() <= 0. || input.bounds().height() <= 0. {
                        return None;
                    }
                    input.select_all();
                    Some(())
                })
                .flatten()
                .is_some()
        {
            scene.request_focus(id);
            return true;
        }
        for id in &ids {
            let focus = scene
                .with_widget_mut_preserving_structure(*id, |widget| {
                    let view = widget.as_any_mut().downcast_mut::<View>()?;
                    if view.bounds.width() <= 0.
                        || view.bounds.height() <= 0.
                        || !matches!(view.kind, Kind::Canvas)
                    {
                        return None;
                    }
                    let inline = {
                        let s = view.state.borrow();
                        let document = s.document.as_ref()?;
                        let node = document.node(lease.node)?;
                        let (origin, scale) = view.transform(document);
                        let rect = view.node_rect(node, origin, scale);
                        let rect = Rect::from_min_max(
                            rect.min + Vec2::new(30., 4.) * scale,
                            Vec2::new(rect.max.x - 8. * scale, rect.min.y + 29. * scale),
                        );
                        contains(view.bounds, (rect.min + rect.max) * 0.5).then_some(rect)?
                    };
                    view.release_pointer_pending |= view.gesture.is_some() || view.drag.is_some();
                    view.gesture = None;
                    view.drag = None;
                    Some(view.activate_field(lease, title.clone(), inline))
                })
                .flatten();
            if let Some(focus) = focus {
                scene.request_focus(focus);
                return true;
            }
        }
        false
    }
    /// 绑定此图携带的修订，而不是更新的命令上下文；文档 Host 须用此入口安装权威蓝图快照。
    pub fn sync_author_snapshot(
        &self,
        document: Arc<BlueprintEditor>,
        context: BlueprintEditContext,
        selected: Option<NodeId>,
        status: String,
    ) {
        // 作者缓存只有一个可变展示所有者；Project 来源保持不可变，此处只用弱引用备忘标识。
        // 冷安装/切图显式复制展示图；已接受几何改用下方 apply_author_geometry_receipt。
        let retained = {
            let state = self.state.borrow();
            state
                .author_context
                .is_some_and(|old| old.same_graph(context))
                && state.author_source.as_ref().is_some_and(|source| {
                    std::sync::Weak::ptr_eq(source, &Arc::downgrade(&document))
                })
        };
        let display = if retained {
            self.state.borrow().document.clone()
        } else {
            Some(Arc::new(document.as_ref().clone()))
        };
        self.sync(display, selected, status);
        let mut s = self.state.borrow_mut();
        s.author_source = Some(Arc::downgrade(&document));
        s.refresh_layout_basis(context, &document);
        s.refresh_organization_properties(context, &document);
        s.author_context = Some(context);
        // 新权威图原子替换预览；仅 Busy/上下文变化不能退役预览，只有图交付或关联拒绝才可以。
        if s.pending_wire
            .as_ref()
            .is_some_and(|p| p.context != context)
        {
            s.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if let Some(pending) = s.pending_field.as_ref()
            && pending.terminal_accepted
            && pending.view_generation == s.field_view_generation
            && s.applied_receipt
                == Some(BlueprintAppliedReceipt {
                    before: pending.lease.context,
                    after: context,
                })
        {
            s.field_ack = Some((
                s.applied_receipt.unwrap(),
                pending.view_generation,
                pending.draft_generation,
            ));
        }
        if s.pending_field
            .as_ref()
            .is_some_and(|p| p.lease.context != context)
        {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_move
            .as_ref()
            .is_some_and(|pending| pending.context != context)
        {
            s.pending_move = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn bind_author_root_source(
        &self,
        source: Option<(
            cell_project::ProjectEditCursor,
            cell_project::ProjectDocumentRootId,
        )>,
    ) {
        let mut state = self.state.borrow_mut();
        state.author_cursor = source.map(|value| value.0);
        state.author_root = source.map(|value| value.1);
    }

    /// 只修补此视图的可丢弃缓存；旧不可变展示租约会阻止修改并要求单独冷投影，不能克隆整图伪装热补丁成功。
    pub fn apply_author_geometry_receipt(
        &self,
        receipt: &crate::geometry_receipt::BlueprintGeometryReceipt,
        source: &Arc<BlueprintEditor>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        if state.context != Some(receipt.after) {
            return false;
        }
        // Undo 可复用作者修订；记录身份前，将完整 k 项后像与真实当前来源比较。
        if !receipt.nodes.iter().all(|patch| {
            source.node(patch.id).is_some_and(|node| {
                node.position == patch.after_position && node.size == patch.after_size
            }) && source.presentation.nodes.get(&patch.id) == patch.after_presentation.as_ref()
        }) || !receipt
            .groups
            .iter()
            .all(|patch| source.presentation.groups.get(&patch.id) == Some(&patch.after))
        {
            return false;
        }
        if state.author_context == Some(receipt.after) {
            return state
                .author_source
                .as_ref()
                .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(source)))
                && state.author_cursor == Some(receipt.to)
                && state.author_root == Some(receipt.root);
        }
        if !state
            .author_source
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &receipt.before_source))
            || state
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.from)
        {
            return false;
        }
        if state.author_context != Some(receipt.before) || !receipt.before.same_graph(receipt.after)
        {
            return false;
        }
        let Some(mut display) = state.document.take() else {
            return false;
        };
        let mut node_ids = BTreeSet::new();
        let mut group_ids = BTreeSet::new();
        let valid = receipt.nodes.iter().all(|patch| {
            display.node(patch.id).is_some_and(|node| {
                node.position == patch.before_position && node.size == patch.before_size
            }) && display.presentation.nodes.get(&patch.id) == patch.before_presentation.as_ref()
                && node_ids.insert(patch.id)
        }) && receipt.groups.iter().all(|patch| {
            display.presentation.groups.get(&patch.id) == Some(&patch.before)
                && group_ids.insert(patch.id)
        });
        if !valid
            || ((!receipt.nodes.is_empty() || !receipt.groups.is_empty())
                && Arc::strong_count(&display) != 1)
        {
            state.document = Some(display);
            return false;
        }
        if !receipt.nodes.is_empty() || !receipt.groups.is_empty() {
            let display = Arc::make_mut(&mut display);
            for patch in &receipt.nodes {
                let node = display.node_mut(patch.id).expect("checked node");
                node.position = patch.after_position;
                node.size = patch.after_size;
                if let Some(presentation) = &patch.after_presentation {
                    display
                        .presentation
                        .nodes
                        .insert(patch.id, presentation.clone());
                } else {
                    display.presentation.nodes.remove(&patch.id);
                }
            }
            for patch in &receipt.groups {
                display
                    .presentation
                    .groups
                    .insert(patch.id, patch.after.clone());
            }
        }
        let selected = state.selected;
        state.node_inspector.accept_geometry(selected, receipt);
        state.document = Some(display);
        state.inspector_values_receipt = Some(BlueprintAppliedReceipt {
            before: receipt.before,
            after: receipt.after,
        });
        state.author_context = Some(receipt.after);
        state.author_source = Some(Arc::downgrade(source));
        state.author_cursor = Some(receipt.to);
        state.author_root = Some(receipt.root);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    pub fn apply_author_content_receipt(
        &self,
        receipt: &crate::content_receipt::BlueprintContentReceipt,
        source: &Arc<BlueprintEditor>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        let mut ids = BTreeSet::new();
        if state.context != Some(receipt.after)
            || !receipt.before.same_graph(receipt.after)
            || receipt.nodes.is_empty()
            || !receipt.nodes.iter().all(|patch| {
                ids.insert(patch.id)
                    && source
                        .node(patch.id)
                        .is_some_and(|node| patch.matches_after(node))
            })
        {
            return false;
        }
        if state.author_context == Some(receipt.after) {
            return state
                .author_source
                .as_ref()
                .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(source)))
                && state.author_cursor == Some(receipt.to)
                && state.author_root == Some(receipt.root);
        }
        if !state
            .author_source
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &receipt.before_source))
            || state
                .author_cursor
                .is_some_and(|cursor| cursor != receipt.from)
        {
            return false;
        }
        if state.author_context != Some(receipt.before) {
            return false;
        }
        let Some(mut display) = state.document.take() else {
            return false;
        };
        if Arc::strong_count(&display) != 1
            || !receipt.nodes.iter().all(|patch| {
                display
                    .node(patch.id)
                    .is_some_and(|node| patch.matches_before(node))
            })
        {
            state.document = Some(display);
            return false;
        }
        let selected = state.selected;
        state
            .node_inspector
            .accept_content(selected, &display, source);
        let graph = Arc::make_mut(&mut display);
        for patch in &receipt.nodes {
            patch.apply(graph.node_mut(patch.id).expect("checked node"));
        }
        state.document = Some(display);
        state.author_source = Some(Arc::downgrade(source));
        state.author_cursor = Some(receipt.to);
        state.author_root = Some(receipt.root);
        state.inspector_values_receipt = Some(BlueprintAppliedReceipt {
            before: receipt.before,
            after: receipt.after,
        });
        state.author_context = Some(receipt.after);
        state.geometry = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    /// 终态拒绝/失败时调用，即使作者修订未变；成功情况在图到达后由 sync_author_snapshot 退役。
    pub fn reject_submitted_move(&self) {
        self.reject_submitted_edits(false);
    }

    /// 连线、移动和组织保留原拒绝处理，属性反馈由匹配的请求回执退役。
    pub fn reject_submitted_pointer_edits(&self) {
        self.reject_submitted_edits(true);
    }

    fn reject_submitted_edits(&self, preserve_field: bool) {
        let mut s = self.state.borrow_mut();
        s.rejected_generation = s.rejected_generation.wrapping_add(1);
        s.epoch = s.epoch.wrapping_add(1);
        if s.pending_wire.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if !preserve_field && s.pending_field.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_move.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn submitted_move_for_test(&self) -> Option<(NodeId, Vec2)> {
        self.state
            .borrow()
            .pending_move
            .as_ref()
            .map(|pending| (pending.node, pending.position))
    }
    /// 分派确认独立于 Busy 状态及图交付。
    pub fn move_submission_result(&self, action: &BlueprintEditAction, accepted: bool) {
        let mut s = self.state.borrow_mut();
        if s.context
            .or(s.author_context)
            .is_some_and(|current| !current.same_graph(action.context))
        {
            return;
        }
        s.pointer_submission_ack = Some((action.clone(), accepted));
        s.epoch = s.epoch.wrapping_add(1);
        s.wire_submission_result(action, accepted);
        if s.pending_field.as_ref().is_some_and(|p| {
            p.lease.context == action.context
                && field_feedback::same_field_edit(&p.kind, &action.kind)
        }) {
            if accepted {
                s.pending_field.as_mut().unwrap().accepted = true;
            } else {
                s.pending_field = None;
                s.epoch = s.epoch.wrapping_add(1);
            }
        }
        if s.pending_move
            .as_ref()
            .is_some_and(|pending| pending.matches(action))
        {
            if accepted {
                s.pending_move.as_mut().unwrap().accepted = true;
            } else {
                s.pending_move = None;
                s.epoch = s.epoch.wrapping_add(1);
            }
        }
    }
    /// 暂挂时保留已显示的控件与草稿，待恢复后由 Host 提供有效上下文。
    pub fn set_presentation_state(
        &self,
        presentation: crate::blueprint_actions::BlueprintPresentationState,
        read_only: bool,
        busy: bool,
    ) {
        use crate::blueprint_actions::BlueprintPresentationState as P;
        let retain_existing = !read_only && self.state.borrow().context.is_some();
        match presentation {
            P::Qualified(context) => self.set_edit_context(Some(context), read_only, busy),
            P::Invalid => {
                self.set_edit_context(None, read_only, busy);
                let mut state = self.state.borrow_mut();
                state.author_context = None;
                state.presentation_invalid = true;
            }
            P::BusySuspended if retain_existing => {
                let mut state = self.state.borrow_mut();
                state.presentation_invalid = false;
                if !state.presentation_suspended || !state.busy {
                    state.presentation_suspended = true;
                    state.busy = true;
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            P::BusySuspended => {
                self.set_edit_context(None, read_only, true);
                let mut state = self.state.borrow_mut();
                state.author_context = None;
                state.presentation_invalid = true;
            }
        }
    }
    pub fn presentation_suspended(&self) -> bool {
        self.state.borrow().presentation_suspended
    }
    pub(crate) fn presentation_invalid(&self) -> bool {
        self.state.borrow().presentation_invalid
    }

    pub fn set_edit_context(
        &self,
        context: Option<BlueprintEditContext>,
        read_only: bool,
        busy: bool,
    ) {
        let mut s = self.state.borrow_mut();
        s.presentation_invalid = false;
        if s.presentation_suspended {
            s.presentation_suspended = false;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if context.is_some_and(|next| s.graph_owner.is_some_and(|old| next.view_key() != old)) {
            s.field_view_generation = s.field_view_generation.wrapping_add(1);
            s.cancel_organization_properties();
            s.group_scope = None;
            s.selected_presentation = None;
            s.organization_controls = None;
            s.organization_menu = None;
            if s.author_context
                .is_some_and(|author| context.is_none_or(|next| !author.same_graph(next)))
            {
                s.author_context = None;
            }
            s.painted_canvas = None;
            s.requested_zoom = None;
            s.applied_receipt = None;
            s.pointer_submission_ack = None;
            s.field_select = None;
            s.field_checkbox = None;
            s.selected_wire = None;
        }
        if let Some(context) = context {
            s.graph_owner = Some(context.view_key());
        }
        // Busy 和暂时缺失的命令上下文使输入租约失效，不清除已提交编辑的展示。
        // 非活动文档 Host 显式传入 read_only；不同身份始终退役覆盖。
        if (read_only
            || s.pending_move.as_ref().is_some_and(|pending| {
                context.is_some_and(|current| !current.same_graph(pending.context))
            }))
            && s.pending_move.take().is_some()
        {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_field.as_ref().is_some_and(|p| {
            read_only
                || s.selected != Some(p.lease.node)
                || context.is_some_and(|c| !c.same_graph(p.lease.context))
        }) {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_wire
            .as_ref()
            .is_some_and(|p| read_only || context.is_some_and(|c| !c.same_graph(p.context)))
        {
            s.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.context != context || s.read_only != read_only || s.busy != busy {
            if read_only
                || s.context
                    .zip(context)
                    .is_some_and(|(old, next)| !old.same_graph(next))
            {
                s.clear_queued_edits();
            }
            s.suppress_wheel = false;
            if s.context != context {
                s.selection_actions.clear();
                s.geometry = None;
            }
            s.context = context;
            if s.inspector_metadata.as_ref().is_some_and(|metadata| {
                context.is_none_or(|next| !metadata.context.same_graph(next))
            }) {
                s.inspector_metadata = None;
                s.inspector_metadata_epoch = s.inspector_metadata_epoch.saturating_add(1);
            }
            if context.is_none() || read_only || busy {
                s.disconnect_cursor = None;
            }
            s.read_only = read_only;
            s.busy = busy;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn begin_navigation_frame(&self) {
        self.state.borrow_mut().suppress_wheel = false;
    }

    pub fn tick_pan_inertia(&self, scene: &mut eui::UiScene, delta_seconds: f32) {
        let ids = self.state.borrow().view_ids.clone();
        let mut active = false;
        for id in ids {
            let has_inertia = scene
                .with_widget(id, |widget| {
                    widget.as_any().downcast_ref::<View>().is_some_and(|view| {
                        matches!(view.kind, Kind::Canvas) && view.pan_inertia.is_active()
                    })
                })
                .unwrap_or(false);
            if !has_inertia {
                continue;
            }
            if !delta_seconds.is_finite() || delta_seconds <= 0. {
                active = true;
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let delta = view.pan_inertia.advance(delta_seconds);
                if delta != Vec2::ZERO {
                    view.pan += delta;
                    view.clear_hover();
                    view.dirty = true;
                }
                active |= view.pan_inertia.is_active();
            });
        }
        self.state.borrow_mut().pan_inertia_active = active;
    }

    pub fn pan_inertia_active(&self) -> bool {
        self.state.borrow().pan_inertia_active
    }
    pub fn pan_counters_for_test(&self, scene: &eui::UiScene) -> (u64, u64, u64) {
        let Some(geometry) = self.state.borrow().painted_canvas else {
            return (0, 0, 0);
        };
        scene
            .with_widget(geometry.widget, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let cache = view.pan_cache.borrow();
                (cache.rebuilds, cache.hits, view.pan_gpu.borrow().uploads)
            })
            .unwrap_or_default()
    }
    pub fn reset_pan_gpu_for_test(&self, scene: &mut eui::UiScene) {
        let Some(geometry) = self.state.borrow().painted_canvas else {
            return;
        };
        scene.with_widget_mut_preserving_structure(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            *view.pan_gpu.get_mut() = Default::default();
            view.dirty = true;
        });
    }
    pub fn pan_gpu_stats_for_test(&self, scene: &eui::UiScene) -> Option<render::UiRenderStats> {
        let geometry = self.state.borrow().painted_canvas?;
        scene
            .with_widget(geometry.widget, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let gpu = view.pan_gpu.borrow();
                gpu.ready()
                    .then(|| gpu.renderer().current_frame_stats(false))
            })
            .flatten()
    }
    /// 提供指针前，由 Host 先解析可见性与浮层路由。
    pub fn update_disconnect_cursor(&self, point: Option<Vec2>) -> Option<eui::CursorIcon> {
        let mut s = self.state.borrow_mut();
        let before = s.disconnect_cursor;
        s.disconnect_cursor = point.filter(|_| {
            s.input_actions.disconnect
                && (!s.input_actions.author_shortcuts_managed
                    || s.input_actions.disconnect_modifiers.is_some())
                && s.context.is_some()
                && !s.read_only
                && !s.busy
        });
        if before != s.disconnect_cursor {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.disconnect_cursor.is_some() {
            Some(eui::CursorIcon::Hidden)
        } else if before.is_some() {
            Some(eui::CursorIcon::Default)
        } else {
            None
        }
    }

    pub fn set_input_actions(&self, actions: BlueprintInputActions) {
        let mut state = self.state.borrow_mut();
        if state.input_actions != actions {
            state.input_actions = actions;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 最近已呈现画布的实际逻辑像素缩放，1 表示 100%（1:1）。
    /// 大图适配可低于 10%；排队请求尚未呈现，观察交接时使用 `requested_zoom_factor`。
    pub fn zoom_factor(&self) -> f32 {
        self.state
            .borrow()
            .painted_canvas
            .map_or(1., |geometry| geometry.scale)
    }

    /// 待处理视图意图，由 Host 失效通知或下一输入/帧投影。
    pub fn requested_zoom_factor(&self) -> Option<f32> {
        self.state
            .borrow()
            .requested_zoom
            .map(|request| request.factor)
    }

    /// 以画布中心排队绝对 10%–800% 视图缩放；无效输入、画布不可用或无实际变化返回 false。
    /// Host 接受请求后调用 `invalidate_changed_views` 让保留场景观察到变化；不使用作者数据、历史或写权限。
    pub fn set_zoom_factor(&self, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0. {
            return false;
        }
        let mut state = self.state.borrow_mut();
        let Some(geometry) = state.geometry else {
            return false;
        };
        if geometry.bounds.width() <= 0. || geometry.bounds.height() <= 0. {
            return false;
        }
        let factor = factor.clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
        let current = state
            .requested_zoom
            .map_or(geometry.scale, |request| request.factor);
        if (current - factor).abs() <= f32::EPSILON {
            return false;
        }
        state.requested_zoom = Some(CanvasZoomRequest { geometry, factor });
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 相对缩放与已排队请求组合，遵循相同绝对范围。
    pub fn zoom_by(&self, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0. || (factor - 1.).abs() <= f32::EPSILON {
            return false;
        }
        let current = self
            .requested_zoom_factor()
            .unwrap_or_else(|| self.zoom_factor());
        self.set_zoom_factor((current * factor).clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM))
    }
    pub fn navigate_canvas(
        &self,
        scene: &mut eui::UiScene,
        point: Vec2,
        pan: Vec2,
        zoom_factor: f32,
        suppress_wheel: bool,
    ) -> bool {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !pan.x.is_finite()
            || !pan.y.is_finite()
            || !zoom_factor.is_finite()
            || zoom_factor <= 0.
        {
            return false;
        }
        let Some(geometry) = self.canvas_hit(point) else {
            return false;
        };
        fn visible(widget: &dyn Widget, target: WidgetId) -> bool {
            if widget.id() == target {
                return widget.bounds().width() > 0. && widget.bounds().height() > 0.;
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = visible(child, target);
                }
            });
            found
        }
        if !visible(scene.root(), geometry.widget) {
            return false;
        }
        let moved = scene
            .with_widget_mut_preserving_structure(geometry.widget, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return false;
                };
                if !matches!(view.kind, Kind::Canvas) || view.bounds != geometry.bounds {
                    return false;
                }
                let Some(document) = view.state.borrow().document.clone() else {
                    return false;
                };
                view.apply_requested_zoom();
                view.cancel_pointer_intents(false);
                view.release_pointer_pending |= view.gesture.is_some() || view.drag.is_some();
                view.gesture = None;
                view.drag = None;
                view.clear_hover();
                view.zoom_by(point, zoom_factor, &document);
                view.pan += pan;
                if pan != Vec2::ZERO {
                    view.pan_inertia.push(pan, 1. / 60.);
                }
                view.dirty = true;
                if suppress_wheel {
                    view.state.borrow_mut().suppress_wheel = true;
                }
                true
            })
            .unwrap_or(false);
        if moved && pan != Vec2::ZERO {
            self.state.borrow_mut().pan_inertia_active = true;
        }
        moved
    }
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            if scene
                .with_widget(id, |widget| widget.is_dirty())
                .unwrap_or(false)
            {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(view) = widget.as_any_mut().downcast_mut::<View>() {
                        // Host 可在处理动作后、下一输入/更新前立即绘制；现在投影排队视图意图，避免绘制在尚未应用时清理其代际。
                        view.apply_requested_zoom();
                        view.cancel_stale();
                    }
                });
            }
        }
    }
    pub fn fit_canvas(&self, scene: &mut eui::UiScene) {
        self.state.borrow_mut().requested_zoom = None;
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>()
                    && matches!(view.kind, Kind::Canvas)
                {
                    view.cancel_pointer_intents(false);
                    view.pan = Vec2::ZERO;
                    view.zoom = 1.;
                    view.fitted.set(None);
                    view.gesture = None;
                    view.drag = None;
                    view.clear_hover();
                    view.pan_inertia.cancel();
                    view.dirty = true;
                    view.state.borrow_mut().geometry = None;
                }
            });
        }
    }
    /// 仅移动本文档临时相机，使已有节点可见。
    pub fn focus_node(&self, scene: &mut eui::UiScene, node: NodeId) -> bool {
        let (document, ids) = {
            let s = self.state.borrow();
            (s.document.clone(), s.view_ids.clone())
        };
        let Some(document) = document else {
            return false;
        };
        let Some(target) = document.node(node) else {
            return false;
        };
        let center = target.position + target.size * 0.5;
        let mut focused = false;
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<View>() else {
                    return;
                };
                if !matches!(view.kind, Kind::Canvas)
                    || view.bounds.width() <= 0.
                    || view.bounds.height() <= 0.
                {
                    return;
                }
                view.cancel_pointer_intents(false);
                view.release_pointer_pending |= view.gesture.is_some() || view.drag.is_some();
                view.gesture = None;
                view.drag = None;
                view.clear_hover();
                let mut scope = None;
                for _ in 0..64 {
                    let Some(group) =
                        crate::organization_view::group_for_node(&document, scope, node)
                    else {
                        break;
                    };
                    scope = Some(group.id);
                }
                view.state.borrow_mut().group_scope = scope;
                view.sync_organization_controls();
                let (origin, scale) = view.transform(&document);
                let visible_center =
                    (view.bounds.min + view.canvas_toolbar_offset() + view.bounds.max) * 0.5;
                view.pan += visible_center - (origin + center * scale);
                view.dirty = true;
                focused = true;
            });
        }
        if focused {
            let mut s = self.state.borrow_mut();
            if s.selected != Some(node) || s.selected_nodes.as_slice() != [node] {
                s.cancel_unsubmitted_move();
            }
            s.selected = Some(node);
            s.selected_nodes = vec![node];
            s.selection_actions.clear();
            s.actions.push(Some(node));
            s.geometry = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        focused
    }
    pub fn encode_grid(
        &self,
        scene: &eui::UiScene,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        let Some(geometry) = self.state.borrow().painted_canvas else {
            return Ok(false);
        };
        fn visible(widget: &dyn Widget, id: WidgetId) -> bool {
            if widget.id() == id {
                return widget.bounds().width() > 0. && widget.bounds().height() > 0.;
            }
            let mut found = false;
            widget.visit_children(&mut |child| {
                if !found {
                    found = visible(child, id);
                }
            });
            found
        }
        if !visible(scene.root(), geometry.widget)
            || !scene
                .with_widget(geometry.widget, |widget| widget.bounds() == geometry.bounds)
                .unwrap_or(false)
        {
            return Ok(false);
        }
        let font = scene.font_atlas();
        let images = scene.image_atlas();
        scene
            .with_widget(geometry.widget, |widget| -> Result<(), String> {
                let view = widget
                    .as_any()
                    .downcast_ref::<View>()
                    .ok_or("蓝图视图已变化")?;
                let mut gpu = view.pan_gpu.borrow_mut();
                let result = (|| {
                    if view.cache_presented.get() {
                        let outcome = gpu.prepare(
                            frame,
                            &font,
                            &images,
                            view.pan_cache.borrow().mesh(),
                            geometry.bounds.size(),
                            geometry.origin - geometry.bounds.min,
                        )?;
                        frame.resources.report_renderer_preparation(outcome);
                        if matches!(
                            outcome,
                            render::core::frame_resources::RendererPreparationOutcome::Deferred(_)
                        ) {
                            gpu.invalidate();
                            view.gpu_presented.set(false);
                            let mut state = self.state.borrow_mut();
                            frame.images.unregister(state.grid.image);
                            state.epoch = state.epoch.wrapping_add(1);
                            return Ok(());
                        }
                        if view.gpu_presented.get() {
                            gpu.renderer()
                                .pin_frame(frame.pins)
                                .map_err(|error| error.to_string())?;
                        }
                    }
                    self.state.borrow_mut().grid.encode_with_mesh(
                        frame,
                        geometry.bounds,
                        geometry.origin,
                        geometry.scale,
                        view.gpu_presented.get().then(|| gpu.renderer()),
                    )
                })();
                if result.is_err() {
                    // 目标或图集失败时，不能把旧节点留在网格目标内，影响下一帧 CPU 回退。
                    gpu.invalidate();
                    view.gpu_presented.set(false);
                    let mut state = self.state.borrow_mut();
                    frame.images.unregister(state.grid.image);
                    state.epoch = state.epoch.wrapping_add(1);
                }
                result
            })
            .unwrap_or(Ok(()))?;
        Ok(true)
    }
    pub fn take_edit_actions(&self) -> Vec<BlueprintEditAction> {
        let mut state = self.state.borrow_mut();
        let edits = std::mem::take(&mut state.edits);
        edits
            .into_iter()
            .filter(|edit| {
                let op = operation_for_edit(&edit.kind);
                if state.deny_operation(op) {
                    // 尚未交给 Host 的本地候选才退役；已提交回执不在此队列中。
                    if state
                        .pending_move
                        .as_ref()
                        .is_some_and(|p| !p.accepted && p.matches(edit))
                    {
                        state.pending_move = None;
                    }
                    if state.pending_wire.as_ref().is_some_and(|p| {
                        !p.accepted && p.context == edit.context && p.kind == edit.kind
                    }) {
                        state.pending_wire = None;
                    }
                    if state.pending_field.as_ref().is_some_and(|p| {
                        !p.accepted
                            && p.lease.context == edit.context
                            && field_feedback::same_field_edit(&p.kind, &edit.kind)
                    }) {
                        state.pending_field = None;
                    }
                    false
                } else {
                    true
                }
            })
            .collect()
    }
    pub fn take_event_once_requests(&self) -> Vec<EventOnceRequest> {
        std::mem::take(&mut self.state.borrow_mut().event_once_requests)
    }
    pub fn take_widget_getter_requests(&self) -> Vec<WidgetGetterRequest> {
        std::mem::take(&mut self.state.borrow_mut().widget_getter_requests)
    }
    pub fn has_pending_widget_getter_requests(&self) -> bool {
        !self.state.borrow().widget_getter_requests.is_empty()
    }
    pub fn set_widget_reference_capabilities(
        &self,
        context: Option<BlueprintEditContext>,
        capabilities: std::collections::BTreeMap<NodeId, (bool, bool)>,
    ) {
        let mut state = self.state.borrow_mut();
        if state.widget_reference_context != context
            || state.widget_reference_capabilities != capabilities
        {
            state.event_once_menu = None;
            state.widget_getter_requests.clear();
            state.widget_reference_context = context;
            state.widget_reference_capabilities = capabilities;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 实时名称和就绪状态只是投影，作者标题与绑定身份保持不变。
    pub fn set_widget_reference_labels(
        &self,
        context: Option<BlueprintEditContext>,
        labels: std::collections::BTreeMap<NodeId, (String, bool)>,
    ) {
        let mut state = self.state.borrow_mut();
        let labels = if context.is_some() && state.context.or(state.author_context) == context {
            labels
        } else {
            Default::default()
        };
        if state.widget_reference_labels != labels
            || state.widget_reference_label_context != context
        {
            state.widget_reference_labels = labels;
            state.widget_reference_label_context = context;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// Host 隐藏逻辑表面时调用，不改变作者状态。
    pub fn retire_event_once_menu(&self) {
        let mut state = self.state.borrow_mut();
        let debug_menu = state.debug_menu.take().is_some();
        if state.event_once_menu.take().is_some() || debug_menu {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// 选择控件表达设备无关选择，经与文字字段相同的版本绑定编辑意图转换。
    pub fn handle_action(&self, action: &UiAction) -> bool {
        if self.handle_organization_action(action) {
            return true;
        }
        let mut s = self.state.borrow_mut();
        if let Some(lease) = s.debug_menu.filter(|lease| lease.menu == action.source) {
            let selected = match &action.value {
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(id)),
                    ..
                } if action.kind == UiActionKind::SelectionChanged => Some(*id),
                _ => None,
            };
            let debug_action = selected.and_then(|id| {
                if id == lease.toggle_or_remove {
                    Some(if lease.remove {
                        BlueprintDebugAction::Remove
                    } else {
                        BlueprintDebugAction::Toggle
                    })
                } else {
                    lease
                        .enabled
                        .filter(|(item, _)| *item == id)
                        .map(|(_, enabled)| BlueprintDebugAction::SetEnabled(enabled))
                }
            });
            if let Some(debug_action) = debug_action {
                if lease.valid(&s) {
                    s.debug.enqueue(BlueprintDebugRequest {
                        context: lease.context,
                        node: lease.node,
                        action: debug_action,
                    });
                }
                s.debug_menu = None;
                s.event_once_menu = None;
                s.debug.epoch = s.debug.epoch.wrapping_add(1);
                return true;
            }
            if action.kind == UiActionKind::Dismissed || selected.is_some() {
                s.debug_menu = None;
                s.debug.epoch = s.debug.epoch.wrapping_add(1);
                if s.event_once_menu.is_none() {
                    return true;
                }
            }
        }
        if let Some(lease) = s
            .event_once_menu
            .filter(|lease| lease.menu == action.source)
        {
            if action.kind == UiActionKind::Dismissed {
                s.event_once_menu = None;
                s.epoch = s.epoch.wrapping_add(1);
                return true;
            }
            if action.kind == UiActionKind::SelectionChanged {
                let selected = matches!(&action.value,
                    UiActionValue::Selection { key: Some(UiSelectionKey::StableId(id)), .. }
                        if *id == lease.item);
                if selected
                    && lease.valid(&s)
                    && s.document.as_ref().is_some_and(|document| {
                        document.node(lease.request.node).is_some_and(|node| {
                            node.template == blueprint_editor::NodeTemplate::BeginPlay
                        })
                    })
                {
                    s.event_once_requests.push(lease.request);
                }
                if lease.valid(&s) {
                    let operation = match &action.value {
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::StableId(id)),
                            ..
                        } if Some(*id) == lease.get_value => Some(WidgetGetterOperation::Value),
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::StableId(id)),
                            ..
                        } if Some(*id) == lease.get_text => Some(WidgetGetterOperation::Text),
                        _ => None,
                    };
                    if let Some(operation) = operation {
                        s.widget_getter_requests.push(WidgetGetterRequest {
                            context: lease.request.context,
                            node: lease.request.node,
                            operation,
                            geometry: lease.geometry,
                        });
                    }
                }
                s.event_once_menu = None;
                s.epoch = s.epoch.wrapping_add(1);
                return true;
            }
        }
        let (source, lease, value) = match (&action.kind, &action.value) {
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) => {
                let Some((source, lease)) = s.field_select else {
                    return false;
                };
                (source, lease, value.clone())
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value)) => {
                let Some((source, lease)) = s.field_checkbox else {
                    return false;
                };
                (source, lease, value.to_string())
            }
            _ => return false,
        };
        if source != action.source
            || s.context != Some(lease.context)
            || s.read_only
            || s.busy
            || s.pending_field.is_some()
            || s.pending_wire.is_some()
        {
            return false;
        }
        let Some(node) = s
            .document
            .as_ref()
            .and_then(|document| document.node(lease.node))
        else {
            if action.kind == UiActionKind::SelectionChanged {
                s.field_select = None;
            } else {
                s.field_checkbox = None;
            }
            return true;
        };
        match parse_field(node, lease.field, &value) {
            Ok(kind) => {
                if !field_feedback::unchanged(node, lease.field, &kind) {
                    s.queue_field(lease, value, kind);
                }
                if action.kind == UiActionKind::SelectionChanged {
                    s.field_select = None;
                } else {
                    s.field_checkbox = None;
                }
            }
            Err(_) => return false,
        }
        true
    }
    pub fn canvas_hit(&self, point: Vec2) -> Option<CanvasGeometry> {
        self.state
            .borrow()
            .geometry
            .filter(|g| g.screen_to_document(point).is_some())
    }
    pub fn canvas_geometry(&self) -> Option<CanvasGeometry> {
        self.state.borrow().geometry
    }
    pub fn take_actions(&self) -> Vec<Option<NodeId>> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
}
/// 最近实际绘制的画布来源和相机，作为新手势捕获的屏幕基线。
#[derive(Clone, Copy, Debug, PartialEq)]
struct PaintedCanvas {
    context: Option<BlueprintEditContext>,
    widget: WidgetId,
    bounds: Rect,
    origin: Vec2,
    scale: f32,
}

/// 绑定作者上下文与展示租约的画布边界、原点和缩放快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasGeometry {
    pub widget: WidgetId,
    pub bounds: Rect,
    pub origin: Vec2,
    pub scale: f32,
    pub context: BlueprintEditContext,
    pub lease: u64,
}
impl CanvasGeometry {
    pub fn screen_to_document(self, point: Vec2) -> Option<Vec2> {
        (self.bounds.width() > 0.
            && self.bounds.height() > 0.
            && contains(self.bounds, point)
            && self.scale.is_finite()
            && self.scale > 0.)
            .then(|| (point - self.origin) / self.scale)
            .filter(|p| p.x.is_finite() && p.y.is_finite())
    }
}
/// 释放反馈仅用于展示，不拥有或重复执行 Command。
#[derive(Clone, Copy)]
struct ReleasedFusion {
    context: BlueprintEditContext,
    node: NodeId,
    pin: blueprint_editor::BlueprintPinId,
    pointer: Vec2,
    endpoint: Vec2,
    origin: Vec2,
    scale: f32,
    bounds: Rect,
    elapsed: f32,
    data_type: blueprint_editor::PinType,
    edge: (
        NodeId,
        blueprint_editor::BlueprintPinId,
        NodeId,
        blueprint_editor::BlueprintPinId,
    ),
    fixed: Vec2,
    output_drag: bool,
}
impl ReleasedFusion {
    const MERGE: f32 = 0.22;
    const HOLD: f32 = 0.06;
    const FADE: f32 = 0.08;
    fn matches_edge(
        self,
        document: &BlueprintEditor,
        connection: &blueprint_editor::BlueprintConnection,
    ) -> bool {
        connection.from_node == self.edge.0
            && connection.to_node == self.edge.2
            && document
                .node(connection.from_node)
                .and_then(|n| n.pin_id(connection.from_pin))
                == Some(self.edge.1)
            && document
                .node(connection.to_node)
                .and_then(|n| n.pin_id(connection.to_pin))
                == Some(self.edge.3)
    }
    fn wire_ends(self) -> (Vec2, Vec2) {
        if self.output_drag {
            (self.fixed, self.position())
        } else {
            (self.position(), self.fixed)
        }
    }
    fn position(self) -> Vec2 {
        let t = (self.elapsed / Self::MERGE).clamp(0., 1.);
        self.pointer.lerp(self.endpoint, 1. - (1. - t).powi(3))
    }
    fn opacity(self) -> f32 {
        1. - ((self.elapsed - Self::MERGE - Self::HOLD) / Self::FADE).clamp(0., 1.)
    }
}

/// 值点击在释放时判定，使快速第二次按下仍可转为拖动。
#[derive(Clone, Copy, Debug)]
struct NodeValueClick {
    anchor: Rect,
    double_click: bool,
}

#[derive(Clone, Debug)]
enum Gesture {
    Node {
        context: BlueprintEditContext,
        node: NodeId,
        start: Vec2,
        position: Vec2,
        others: std::collections::BTreeMap<NodeId, Vec2>,
        pointer: Vec2,
        origin: Vec2,
        scale: f32,
        dragging: bool,
        value_click: Option<NodeValueClick>,
    },
    Wire {
        context: BlueprintEditContext,
        node: NodeId,
        pin: usize,
        pointer: Vec2,
        origin: Vec2,
        scale: f32,
    },
    Disconnect {
        context: BlueprintEditContext,
        node: NodeId,
        pin: usize,
    },
    DisconnectWire {
        context: BlueprintEditContext,
        node: NodeId,
        pin: usize,
    },
}
impl Gesture {
    fn context(&self) -> BlueprintEditContext {
        match self {
            Self::Node { context, .. }
            | Self::Wire { context, .. }
            | Self::Disconnect { context, .. }
            | Self::DisconnectWire { context, .. } => *context,
        }
    }
}
/// 单个行内属性编辑冻结的图、节点和字段身份。
#[derive(Clone, Copy)]
struct FieldLease {
    context: BlueprintEditContext,
    node: NodeId,
    field: Field,
}

fn field_editor_label(kind: FieldEditorKind) -> &'static str {
    match kind {
        FieldEditorKind::Text => "文本",
        FieldEditorKind::Integer => "整数",
        FieldEditorKind::Decimal => "浮点数",
        FieldEditorKind::NumericList => "数值列表",
        FieldEditorKind::Color => "颜色 RGBA",
        FieldEditorKind::Choice => "选择",
        FieldEditorKind::Boolean => "布尔值",
        FieldEditorKind::Reference => "声明引用",
        FieldEditorKind::ReadOnly => "只读",
        FieldEditorKind::AuthorValue => "结构化值",
    }
}

fn sanitize_field_text(kind: FieldEditorKind, source: &str) -> String {
    match kind {
        FieldEditorKind::ReadOnly | FieldEditorKind::Reference | FieldEditorKind::AuthorValue => {
            String::new()
        }
        FieldEditorKind::Text | FieldEditorKind::Choice | FieldEditorKind::Boolean => {
            source.to_owned()
        }
        FieldEditorKind::Integer => source
            .chars()
            .enumerate()
            .filter(|(index, character)| {
                character.is_ascii_digit() || *index == 0 && *character == '-'
            })
            .map(|(_, character)| character)
            .collect(),
        FieldEditorKind::Decimal => {
            let mut decimal = false;
            source
                .chars()
                .enumerate()
                .filter(|(index, character)| {
                    if *character == '.' && !decimal {
                        decimal = true;
                        true
                    } else {
                        character.is_ascii_digit() || *index == 0 && *character == '-'
                    }
                })
                .map(|(_, character)| character)
                .collect()
        }
        FieldEditorKind::NumericList | FieldEditorKind::Color => source
            .chars()
            .filter(|character| {
                character.is_ascii_digit()
                    || matches!(character, '-' | '+' | '.' | ',' | ' ' | '\t')
            })
            .collect(),
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Canvas,
    Hierarchy,
}
/// 真实蓝图画布 Widget，持有局部输入草稿、组织控件、相机与绘制缓存，投影共享 State。
struct View {
    organization_properties_controls: Option<OrganizationPropertiesControls>,
    organization_controls: OrganizationControls,
    organization_menu: eui::ContextMenu,
    node_search: NodeSearch,
    blocked_search_secondary: Option<Vec2>,
    presented_group_scope: Option<blueprint_editor::PresentationId>,
    last_organization_click: Option<(OrganizationHit, Instant, Vec2)>,
    organization_secondary_start: Option<(Vec2, BlueprintEditContext)>,
    organization_point_draft: Option<OrganizationPointDraft>,
    organization_region_draft: Option<OrganizationRegionDraft>,
    presented_layout_generation: u64,
    id: WidgetId,
    bounds: Rect,
    kind: Kind,
    state: Rc<RefCell<State>>,
    painted: Cell<u64>,
    painted_debug: Cell<u64>,
    dirty: bool,
    scroll: f32,
    pan: Vec2,
    pan_inertia: math::PanInertia,
    zoom: f32,
    graph_view_key: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    graph_navigation:
        std::collections::BTreeMap<crate::blueprint_actions::BlueprintGraphViewKey, (Vec2, f32)>,
    fitted: std::cell::Cell<Option<(Vec2, f32, Vec2)>>,
    drag: Option<Vec2>,
    gesture: Option<Gesture>,
    deferred_drag: Option<DeferredNodeDrag>,
    queued_drags: std::collections::VecDeque<DeferredNodeDrag>,
    marquee: Option<Marquee>,
    released_fusion: Option<ReleasedFusion>,
    gesture_geometry: Option<CanvasGeometry>,
    gesture_selection: Option<(Option<NodeId>, Vec<NodeId>)>,
    release_pointer_pending: bool,
    field_input: eui::TextInput,
    field_select: eui::Select,
    field_checkbox: eui::Checkbox,
    event_once_menu: eui::ContextMenu,
    event_once_theme: eui::Theme,
    field: Option<FieldLease>,
    field_inline: Option<Rect>,
    field_selection: Vec<NodeId>,
    field_error: Option<String>,
    last_value_click: Option<(NodeId, Instant, Vec2)>,
    hovered_node: Option<NodeId>,
    hovered_value: Option<NodeId>,
    hovered_pin: Option<(NodeId, usize)>,
    hovered_wire: Option<(NodeId, usize)>,
    pin_hover: PinHover,
    canvas_cache: RefCell<CanvasPaintCache>,
    pan_cache: RefCell<crate::blueprint_pan_cache::PanCache>,
    wire_hit_cache: RefCell<wire_hit_cache::WireHitCache>,
    pan_gpu: RefCell<crate::blueprint_pan_gpu::PanGpu>,
    cache_presented: Cell<bool>,
    gpu_presented: Cell<bool>,
}
// 侧栏观察者可能比作者标签页存活更久；仅真实画布持有保留图投影，多个分屏画布共享此所有权。
impl Drop for View {
    fn drop(&mut self) {
        let mut state = self.state.borrow_mut();
        state.view_ids.retain(|id| *id != self.id);
        if !state.canvas_ids.remove(&self.id) {
            return;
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
        } else if state.debug_canvas == Some(self.id) {
            state.debug_canvas = state.canvas_ids.iter().next().copied();
        }
    }
}

impl View {
    fn new(kind: Kind, state: Rc<RefCell<State>>) -> Self {
        let mut field_input = eui::TextInput::new();
        field_input.set_enabled(false);
        field_input.style_mut().font_size = 13.;
        field_input.style_mut().padding = Vec2::new(4., 2.);
        field_input.style_mut().min_size = Vec2::new(20., 24.);
        let mut field_select = eui::Select::from_options(Vec::new());
        field_select.set_enabled(false);
        let mut field_checkbox = eui::Checkbox::new("");
        field_checkbox.set_enabled(false);
        let mut event_once_menu = eui::ContextMenu::themed();
        event_once_menu.add_item(eui::MenuItem::new("触发此事件一次"));
        let id = WidgetId::new_v4();
        state.borrow_mut().view_ids.push(id);
        if matches!(kind, Kind::Canvas) {
            let mut shared = state.borrow_mut();
            shared.debug_canvas = Some(id);
            shared.canvas_ids.insert(id);
        }
        let graph_view_key = state.borrow().context.map(BlueprintEditContext::view_key);
        let organization_context = state.borrow().context;
        Self {
            organization_properties_controls: None,
            organization_controls: OrganizationControls::new(
                organization_context,
                &eui::Theme::default(),
            ),
            organization_menu: eui::ContextMenu::themed(),
            node_search: NodeSearch::new(state.clone()),
            blocked_search_secondary: None,
            presented_group_scope: None,
            last_organization_click: None,
            organization_secondary_start: None,
            organization_point_draft: None,
            organization_region_draft: None,
            presented_layout_generation: 0,
            id,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            state,
            painted: Cell::new(0),
            painted_debug: Cell::new(0),
            dirty: true,
            scroll: 0.,
            pan: Vec2::ZERO,
            pan_inertia: math::PanInertia::default(),
            zoom: 1.,
            graph_view_key,
            graph_navigation: Default::default(),
            fitted: std::cell::Cell::new(None),
            drag: None,
            gesture: None,
            deferred_drag: None,
            queued_drags: Default::default(),
            marquee: None,
            released_fusion: None,
            gesture_geometry: None,
            gesture_selection: None,
            release_pointer_pending: false,
            field_input,
            field_select,
            field_checkbox,
            event_once_menu,
            event_once_theme: eui::Theme::default(),
            field: None,
            field_inline: None,
            field_selection: Vec::new(),
            field_error: None,
            last_value_click: None,
            hovered_node: None,
            hovered_value: None,
            hovered_pin: None,
            hovered_wire: None,
            pin_hover: PinHover::default(),
            canvas_cache: RefCell::new(CanvasPaintCache::default()),
            pan_cache: Default::default(),
            wire_hit_cache: Default::default(),
            pan_gpu: Default::default(),
            cache_presented: Cell::new(false),
            gpu_presented: Cell::new(false),
        }
    }
    fn rebind(&mut self, state: Rc<RefCell<State>>) {
        if Rc::ptr_eq(&self.state, &state) {
            return;
        }
        self.close_event_once_menu();
        {
            let mut old = self.state.borrow_mut();
            old.actions.clear();
            old.selection_actions.clear();
            old.clear_queued_edits();
            old.view_ids.retain(|id| *id != self.id);
        }
        {
            let mut new = state.borrow_mut();
            new.actions.clear();
            new.selection_actions.clear();
            new.clear_queued_edits();
            if !new.view_ids.contains(&self.id) {
                new.view_ids.push(self.id);
            }
        }
        self.released_fusion = None;
        *self.pan_cache.get_mut() = Default::default();
        *self.wire_hit_cache.get_mut() = Default::default();
        *self.pan_gpu.get_mut() = Default::default();
        self.cache_presented.set(false);
        self.gpu_presented.set(false);
        self.cancel_pointer_intents(true);
        self.state = state;
        self.graph_view_key = None;
        self.graph_navigation.clear();
        self.scroll = 0.;
        self.drag = None;
        self.gesture = None;
        self.clear_hover();
        self.pin_hover = PinHover::default();
        self.cancel_field();
        self.dirty = true;
    }
    fn released_fusion_valid(&self, effect: ReleasedFusion) -> bool {
        let s = self.state.borrow();
        let same_document = s
            .context
            .or(s.author_context)
            .map(|c| c.same_graph(effect.context))
            .unwrap_or(s.graph_owner == Some(effect.context.view_key()) && s.busy && !s.read_only);
        let backed = s.pending_wire.as_ref().is_some_and(|pending| {
            pending.context == effect.context
                && matches!(&pending.kind, BlueprintEditKind::Connect { from_node, from_pin, to_node, to_pin }
                    if (*from_node, *from_pin, *to_node, *to_pin) == effect.edge)
        }) || s.document.as_ref().is_some_and(|d| {
            d.connections.iter().any(|edge| effect.matches_edge(d, edge))
        });
        same_document
            && !s.read_only
            && backed
            && self.bounds == effect.bounds
            && s.document.as_ref().is_some_and(|d| {
                d.node(effect.node).is_some_and(|n| {
                    n.pin_index(effect.pin).is_some_and(|pin| {
                        self.pin_position(n, pin, effect.origin, effect.scale) == effect.endpoint
                    })
                }) && {
                    let (node, pin) = if effect.output_drag {
                        (effect.edge.0, effect.edge.1)
                    } else {
                        (effect.edge.2, effect.edge.3)
                    };
                    d.node(node).is_some_and(|n| {
                        n.pin_index(pin).is_some_and(|index| {
                            self.pin_position(n, index, effect.origin, effect.scale) == effect.fixed
                        })
                    })
                } && self.transform(d) == (effect.origin, effect.scale)
                    && (s
                        .context
                        .is_none_or(|c| c.document_revision == effect.context.document_revision)
                        || d.connections
                            .iter()
                            .any(|edge| effect.matches_edge(d, edge)))
            })
    }
    fn blank_canvas_point(&self, document: &Arc<BlueprintEditor>, point: Vec2) -> bool {
        let (origin, scale) = self.transform(document);
        !document
            .nodes
            .iter()
            .any(|node| contains(self.node_rect(node, origin, scale), point))
            && self.hit_pin(document, point, origin, scale).is_none()
            && self.hit_wire(document, point, origin, scale).is_none()
            && !document.presentation.groups.values().any(|g| {
                contains(
                    crate::organization_view::group_rect(g, origin, scale),
                    point,
                )
            })
            && !document.presentation.comments.values().any(|c| {
                contains(
                    Rect::from_min_max(
                        origin + Vec2::new(c.position[0], c.position[1]) * scale,
                        origin
                            + (Vec2::new(c.position[0], c.position[1])
                                + Vec2::new(c.size[0], c.size[1]))
                                * scale,
                    ),
                    point,
                )
            })
    }
    fn open_node_search(&mut self, point: Vec2, ctx: &mut EventContext<'_>) -> bool {
        if self
            .state
            .borrow_mut()
            .deny_operation("blueprint.node_create")
        {
            ctx.request_paint();
            ctx.stop_propagation();
            return true;
        }
        let context = self.state.borrow().context;
        let Some(geometry) = context.and_then(|c| self.capture_gesture_geometry(c)) else {
            return false;
        };
        self.close_event_once_menu();
        self.organization_menu.set_visible(false);
        self.cancel_field();
        self.node_search.open(geometry, point);
        ctx.request_layout();
        ctx.request_focus_for(self.node_search.input_id());
        ctx.stop_propagation();
        true
    }
    fn editable(&self, context: BlueprintEditContext) -> bool {
        let s = self.state.borrow();
        s.context == Some(context)
            && s.availability
                .as_ref()
                .is_none_or(|a| a.context == Some(context) && a.blocked_reason.is_none())
            && !s.read_only
            && !s.busy
            && s.pending_move.is_none()
            && s.pending_field.is_none()
            && s.pending_wire.is_none()
    }
    fn cancel_field(&mut self) {
        if self
            .state
            .borrow()
            .field_select
            .is_some_and(|(source, _)| source == self.field_select.id())
        {
            self.state.borrow_mut().field_select = None;
        }
        if self
            .state
            .borrow()
            .field_checkbox
            .is_some_and(|(source, _)| source == self.field_checkbox.id())
        {
            self.state.borrow_mut().field_checkbox = None;
        }
        self.field = None;
        self.field_inline = None;
        self.field_input
            .update_interaction(eui::EventState::default());
        self.field_input.set_enabled(false);
        self.field_input.set_text("");
        self.field_input.clear_error();
        self.field_input.style_mut().min_size = Vec2::new(20., 24.);
        self.field_input.layout(self.bounds.min, Vec2::ZERO);
        self.field_select.set_enabled(false);
        self.field_select.set_open(false);
        self.field_select.layout(self.bounds.min, Vec2::ZERO);
        self.field_checkbox.set_enabled(false);
        self.field_checkbox.layout(self.bounds.min, Vec2::ZERO);
        self.dirty = true;
    }
    fn field_kind(&self, field: FieldLease) -> Option<FieldEditorKind> {
        let s = self.state.borrow();
        let node = s
            .document
            .as_ref()
            .and_then(|document| document.node(field.node))?;
        Some(field_editor_kind(node, field.field))
    }

    fn field_uses_select(&self, field: FieldLease) -> bool {
        self.field_kind(field) == Some(FieldEditorKind::Choice)
    }
    fn field_uses_checkbox(&self, field: FieldLease) -> bool {
        self.field_kind(field) == Some(FieldEditorKind::Boolean)
    }
    fn gesture_valid(&self) -> bool {
        let Some(gesture) = &self.gesture else {
            return false;
        };
        if !self.editable(gesture.context()) {
            return false;
        }
        let state = self.state.borrow();
        if self
            .gesture_selection
            .as_ref()
            .is_some_and(|(primary, nodes)| {
                state.selected != *primary || state.selected_nodes != *nodes
            })
        {
            return false;
        }
        // 发布使作者几何租约在下一绘制前退役，但屏幕相机仍有效；
        // 不能把租约交接当成真实平移/缩放，上方已校验原作者上下文。
        self.gesture_geometry.is_some_and(|frozen| {
            state.painted_canvas.is_some_and(|painted| {
                painted.widget == frozen.widget
                    && painted.bounds == frozen.bounds
                    && painted.origin == frozen.origin
                    && painted.scale == frozen.scale
                    && painted
                        .context
                        .is_some_and(|context| context.same_graph(frozen.context))
            })
        })
    }
    /// 新手势绑定已交付作者及屏幕实际相机；同文档回执可能在 Down 前到达，中间没有绘制。
    /// 不能从临时布局或未呈现所属来源虚构相机。
    fn capture_gesture_geometry(&self, context: BlueprintEditContext) -> Option<CanvasGeometry> {
        if !self.editable(context) {
            return None;
        }
        let state = self.state.borrow();
        let painted = state.painted_canvas?;
        let owner = painted.context?;
        if painted.widget != self.id
            || painted.bounds != self.bounds
            || !owner.same_graph(context)
            || !painted.scale.is_finite()
            || painted.scale <= 0.
        {
            return None;
        }
        // 单独的命令上下文不能证明作者图已经到达。
        let delivered = match state.author_context {
            Some(author) => author == context,
            None => state
                .geometry
                .is_some_and(|geometry| geometry.context == context),
        };
        if !delivered {
            return None;
        }
        let document = state.document.as_ref()?;
        if self.transform(document) != (painted.origin, painted.scale) {
            return None;
        }
        Some(CanvasGeometry {
            widget: self.id,
            bounds: painted.bounds,
            origin: painted.origin,
            scale: painted.scale,
            context,
            lease: state.geometry_lease,
        })
    }
    fn gesture_at_presented_bounds(&self) -> bool {
        self.gesture_valid()
            && self
                .gesture_geometry
                .is_some_and(|geometry| geometry.bounds == self.bounds)
    }
    fn cancel_stale(&mut self) {
        if let Some(geometry) = self.node_search.geometry {
            let current = self.capture_gesture_geometry(geometry.context);
            if self
                .state
                .borrow()
                .operation_reason("blueprint.node_create")
                .is_some()
                || current.is_none_or(|now| {
                    now.widget != geometry.widget
                        || now.bounds != geometry.bounds
                        || now.origin != geometry.origin
                        || now.scale != geometry.scale
                        || now.context != geometry.context
                        || now.lease != geometry.lease
                })
            {
                self.node_search.close();
            }
        }
        self.retire_stale_organization_point();
        self.retire_stale_organization_region();
        self.sync_organization_controls();
        if self.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.reconcile_pointer_intents();
        if self.gesture.is_some() && !self.gesture_valid() {
            let state = self.state.borrow();
            log::debug!(target: "cell_editor::blueprint_drag",
                "cancel captured gesture: author_context={:?} busy={} readonly={} selection={:?} frozen_camera={:?} painted_camera={:?}",
                state.context, state.busy, state.read_only, state.selected,
                self.gesture_geometry, state.painted_canvas);
            drop(state);
            self.gesture = None;
            self.dirty = true;
        }
        if self.field.is_some_and(|f| {
            !self.editable(f.context)
                || self.state.borrow().selected != Some(f.node)
                || self.state.borrow().selected_nodes != self.field_selection
                || (self.field_uses_select(f)
                    && !self
                        .state
                        .borrow()
                        .field_select
                        .is_some_and(|(source, _)| source == self.field_select.id()))
                || (self.field_uses_checkbox(f)
                    && !self
                        .state
                        .borrow()
                        .field_checkbox
                        .is_some_and(|(source, _)| source == self.field_checkbox.id()))
        }) {
            self.cancel_field();
        }
    }
    fn event_once_menu_valid(&self) -> bool {
        let state = self.state.borrow();
        if let Some(lease) = state.debug_menu {
            // 组合菜单作为一份租约整体失效，包括其中的作者项。
            return lease.menu == self.event_once_menu.id()
                && lease.valid(&state)
                && lease.bounds == self.bounds
                && state.document.as_ref().is_some_and(|document| {
                    self.transform(document) == (lease.origin, lease.scale)
                });
        }
        state.event_once_menu.is_some_and(|lease| {
            lease.menu == self.event_once_menu.id()
                && lease.geometry.bounds == self.bounds
                && lease.valid(&state)
                && state.document.as_ref().is_some_and(|document| {
                    self.transform(document) == (lease.geometry.origin, lease.geometry.scale)
                })
        })
    }
    fn close_event_once_menu(&mut self) {
        self.event_once_menu.set_visible(false);
        let mut state = self.state.borrow_mut();
        if state
            .debug_menu
            .is_some_and(|lease| lease.menu == self.event_once_menu.id())
        {
            state.debug_menu = None;
            state.debug.epoch = state.debug.epoch.wrapping_add(1);
        }
        if state
            .event_once_menu
            .is_some_and(|lease| lease.menu == self.event_once_menu.id())
        {
            state.event_once_menu = None;
            state.epoch = state.epoch.wrapping_add(1);
        }
        self.dirty = true;
    }
    fn open_event_once_menu(&mut self, node: NodeId, position: Vec2) -> bool {
        let (geometry, debug_context, origin, scale) = {
            let state = self.state.borrow();
            let Some(document) = state.document.as_ref() else {
                return false;
            };
            let Some(real_node) = document.node(node) else {
                return false;
            };
            if !crate::organization_view::node_visible(document, state.group_scope, node) {
                return false;
            }
            let (origin, scale) = self.transform(document);
            let geometry = state.geometry.filter(|geometry| {
                !state.busy
                    && state.context == Some(geometry.context)
                    && geometry.widget == self.id
                    && geometry.bounds == self.bounds
                    && (geometry.origin, geometry.scale) == (origin, scale)
                    && (real_node.template == blueprint_editor::NodeTemplate::BeginPlay
                        || (real_node.template == blueprint_editor::NodeTemplate::GetBinding
                            && state.widget_reference_context == state.context
                            && state.widget_reference_capabilities.contains_key(&node)))
            });
            (geometry, state.debug.context, origin, scale)
        };
        if (geometry.is_none() && debug_context.is_none())
            || self.field.is_some()
            || self.gesture.is_some()
            || self.drag.is_some()
            || self.marquee.is_some()
        {
            return false;
        }
        self.pan_inertia.cancel();
        // 每次打开使用新 ID，使先前打开的迟到动作失效，即使节点相同。
        self.event_once_menu = eui::ContextMenu::themed();
        self.event_once_menu.apply_theme(&self.event_once_theme);
        let (item, get_value, get_text) = if geometry.is_none() {
            (eui::MenuItemId::new_v4(), None, None)
        } else if self
            .state
            .borrow()
            .document
            .as_ref()
            .and_then(|document| document.node(node))
            .is_some_and(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
        {
            (
                self.event_once_menu
                    .add_item(eui::MenuItem::new("触发此事件一次")),
                None,
                None,
            )
        } else {
            let (value, text) = self
                .state
                .borrow()
                .widget_reference_capabilities
                .get(&node)
                .copied()
                .unwrap_or_default();
            let mut value_item = eui::MenuItem::new("获取值");
            value_item.enabled = value;
            let mut text_item = eui::MenuItem::new("获取文本");
            text_item.enabled = text;
            if self
                .state
                .borrow()
                .widget_reference_labels
                .get(&node)
                .is_some_and(|(_, missing)| *missing)
            {
                value_item.label = "获取值（控件未绑定，撤销删除可恢复）".into();
                text_item.label = "获取文本（控件未绑定，撤销删除可恢复）".into();
            }
            (
                eui::MenuItemId::new_v4(),
                value.then_some(self.event_once_menu.add_item(value_item)),
                text.then_some(self.event_once_menu.add_item(text_item)),
            )
        };
        let debug_menu = debug_context.map(|context| {
            let state = self.state.borrow();
            let marker = state
                .debug
                .markers
                .get(&node)
                .filter(|marker| marker.configured);
            let toggle_or_remove =
                self.event_once_menu
                    .add_item(eui::MenuItem::new(if marker.is_some() {
                        "移除断点"
                    } else {
                        "添加断点"
                    }));
            let enabled = marker.map(|marker| {
                (
                    self.event_once_menu
                        .add_item(eui::MenuItem::new(if marker.enabled {
                            "禁用断点"
                        } else {
                            "启用断点"
                        })),
                    !marker.enabled,
                )
            });
            DebugMenuLease {
                context,
                node,
                epoch: state.debug.epoch,
                menu: self.event_once_menu.id(),
                toggle_or_remove,
                enabled,
                remove: marker.is_some(),
                bounds: self.bounds,
                origin,
                scale,
            }
        });
        if !self.event_once_menu.open_at(position, self.bounds) {
            let mut state = self.state.borrow_mut();
            state.debug_menu = None;
            state.event_once_menu = None;
            state.epoch = state.epoch.wrapping_add(1);
            self.dirty = true;
            return false;
        }
        let mut state = self.state.borrow_mut();
        state.debug_menu = debug_menu;
        state.event_once_menu = geometry.map(|geometry| EventOnceMenuLease {
            request: EventOnceRequest {
                context: geometry.context,
                node,
            },
            geometry,
            menu: self.event_once_menu.id(),
            item,
            get_value,
            get_text,
        });
        state.epoch = state.epoch.wrapping_add(1);
        self.dirty = true;
        true
    }
    fn arrange_field(&mut self) {
        if let (Some(anchor), Some(field)) = (self.field_inline, self.field) {
            // 打印文本在原行编辑。其它节点继续使用固定屏幕尺寸的浮层。
            let in_place = field.field == Field::PrintText;
            let width = if in_place {
                anchor.width().max(120.)
            } else {
                match self.field_kind(field).unwrap_or(FieldEditorKind::Text) {
                    FieldEditorKind::Text => 260.,
                    FieldEditorKind::NumericList | FieldEditorKind::Color => 240.,
                    FieldEditorKind::Integer
                    | FieldEditorKind::Decimal
                    | FieldEditorKind::Choice
                    | FieldEditorKind::Boolean
                    | FieldEditorKind::Reference
                    | FieldEditorKind::ReadOnly
                    | FieldEditorKind::AuthorValue => 184.,
                }
            }
            .min((self.bounds.width() - 32.).max(80.));
            let height = if in_place {
                anchor.height().clamp(24., 32.)
            } else {
                32.
            };
            let mut min = if in_place {
                anchor.min
            } else {
                (anchor.min + anchor.max - Vec2::new(width, height)) * 0.5
            };
            let min_x = self.bounds.min.x + 16.;
            let min_y = self.bounds.min.y + 34.;
            let max_x = (self.bounds.max.x - width - 16.).max(min_x);
            let bottom_inset = if in_place { 4. } else { 34. };
            let max_y = (self.bounds.max.y - height - bottom_inset).max(min_y);
            min.x = min.x.clamp(min_x, max_x);
            min.y = min.y.clamp(min_y, max_y);
            let rect = Rect::from_min_max(min, min + Vec2::new(width, height));
            self.field_input.style_mut().min_size = rect.size();
            self.field_input.layout(rect.min, rect.size());
            self.field_select.set_available_bounds(self.bounds);
            self.field_select.layout(rect.min, rect.size());
            self.field_checkbox.layout(rect.min, rect.size());
            return;
        }
        self.field_input.layout(self.bounds.min, Vec2::ZERO);
        self.field_select.layout(self.bounds.min, Vec2::ZERO);
        self.field_checkbox.layout(self.bounds.min, Vec2::ZERO);
    }
    fn begin_field_at(
        &mut self,
        lease: FieldLease,
        value: String,
        anchor: Rect,
        ctx: &mut EventContext<'_>,
    ) {
        if self
            .state
            .borrow_mut()
            .deny_operation(operation_for_inspector_field(lease.field))
        {
            ctx.request_paint();
            return;
        }
        let focus = self.activate_field(lease, value, anchor);
        ctx.request_layout();
        ctx.request_focus_for(focus);
    }
    fn activate_field(&mut self, lease: FieldLease, value: String, anchor: Rect) -> WidgetId {
        self.cancel_field();
        self.clear_hover();
        self.field = Some(lease);
        self.field_selection = self.state.borrow().selected_nodes.clone();
        self.field_inline = Some(anchor);
        self.field_error = None;
        self.field_input.clear_error();
        let label = self
            .field_kind(lease)
            .map(field_editor_label)
            .unwrap_or("值");
        self.field_input.set_placeholder(format!("输入{label}"));
        if self.field_uses_select(lease) {
            let state = self.state.borrow();
            let options = state
                .document
                .as_ref()
                .and_then(|document| document.node(lease.node))
                .map(|node| state.inspector_choices(node, lease.field))
                .unwrap_or_default();
            self.field_select.set_option_items(
                options
                    .into_iter()
                    .map(|c| eui::SelectOption::new(c.key, c.label))
                    .collect(),
            );
            self.field_select.set_value(Some(&value));
            drop(state);
            self.field_select.set_enabled(true);
            self.state.borrow_mut().field_select = Some((self.field_select.id(), lease));
        } else if self.field_uses_checkbox(lease) {
            let checked = matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "是"
            );
            self.field_checkbox.set_checked(checked);
            self.field_checkbox.set_enabled(true);
            self.state.borrow_mut().field_checkbox = Some((self.field_checkbox.id(), lease));
        } else {
            self.field_input.set_text(value);
            self.field_input.select_all();
            self.field_input.set_enabled(true);
        }
        self.arrange_field();
        if self.field_uses_select(lease) {
            self.field_select.id()
        } else if self.field_uses_checkbox(lease) {
            self.field_checkbox.id()
        } else {
            self.field_input.id()
        }
    }
    fn commit_field(&mut self) -> bool {
        let Some(field) = self.field else {
            return true;
        };
        if !self.editable(field.context) {
            self.cancel_field();
            return false;
        }
        let result = {
            let s = self.state.borrow();
            s.document
                .as_ref()
                .and_then(|d| d.node(field.node))
                .ok_or_else(|| "节点已变化".to_owned())
                .and_then(|node| {
                    parse_field(node, field.field, self.field_input.text()).map(|kind| {
                        let unchanged = field_feedback::unchanged(node, field.field, &kind);
                        (kind, unchanged)
                    })
                })
        };
        let result = result.and_then(|(kind, unchanged)| {
            let mut state = self.state.borrow_mut();
            let operation = operation_for_edit(&kind);
            if state.deny_operation(operation) {
                Err(state.operation_reason(operation).unwrap())
            } else {
                Ok((kind, unchanged))
            }
        });
        match result {
            Ok((kind, unchanged)) => {
                if !unchanged {
                    self.state.borrow_mut().queue_field(
                        field,
                        self.field_input.text().to_owned(),
                        kind,
                    );
                }
                // 关闭画布浮层，已提交反馈继续由共享状态持有。
                self.cancel_field();
                self.field_error = None;
                self.field_input.clear_error();
                self.dirty = true;
                true
            }
            Err(error) => {
                self.field_error = Some(error);
                self.field_input
                    .set_error(self.field_error.clone().unwrap_or_default());
                self.dirty = true;
                false
            }
        }
    }

    fn validate_field_draft(&mut self) {
        let Some(field) = self.field else {
            return;
        };
        let Some(kind) = self.field_kind(field) else {
            return;
        };
        if matches!(kind, FieldEditorKind::Text | FieldEditorKind::Choice) {
            self.field_error = None;
            self.field_input.clear_error();
            return;
        }
        let source = self.field_input.text().to_owned();
        let filtered = sanitize_field_text(kind, &source);
        if filtered != source {
            self.field_input.set_text(filtered.clone());
            self.field_error = Some(match kind {
                FieldEditorKind::Integer => "数字及开头负号".into(),
                FieldEditorKind::Decimal => "数字、负号及一个小数点".into(),
                FieldEditorKind::NumericList => "用逗号分隔数值".into(),
                FieldEditorKind::Color => "RGBA 0–1".into(),
                _ => String::new(),
            });
            self.field_input
                .set_error(self.field_error.clone().unwrap_or_default());
            self.dirty = true;
            return;
        }
        let valid = {
            let state = self.state.borrow();
            state
                .document
                .as_ref()
                .and_then(|document| document.node(field.node))
                .is_some_and(|node| parse_field(node, field.field, &filtered).is_ok())
        };
        self.field_error = (!valid).then(|| match kind {
            FieldEditorKind::Integer => "请输入有效整数".into(),
            FieldEditorKind::Decimal => "请输入有效浮点数".into(),
            FieldEditorKind::NumericList => "数值数量或范围无效".into(),
            FieldEditorKind::Color => "请输入 RGBA 0–1 的有限颜色值".into(),
            _ => "输入无效".into(),
        });
        if let Some(error) = &self.field_error {
            self.field_input.set_error(error.clone());
        } else {
            self.field_input.clear_error();
        }
        self.dirty = true;
    }

    fn render_inline_field(&self, renderer: &mut Renderer) {
        let Some(field) = self.field.filter(|_| self.field_inline.is_some()) else {
            return;
        };
        if field.field == Field::PrintText {
            renderer.render_widget(&self.field_input);
            return;
        }
        let uses_select = self.field_uses_select(field);
        let uses_checkbox = self.field_uses_checkbox(field);
        let input = if uses_select {
            self.field_select.bounds()
        } else if uses_checkbox {
            self.field_checkbox.bounds()
        } else {
            self.field_input.bounds()
        };
        let popup = Rect::from_min_max(
            input.min - Vec2::new(8., 25.),
            input.max + Vec2::new(8., 24.),
        );
        renderer.draw_rounded_rect_with_shadow(
            popup,
            7.,
            Some(Color32::from_rgb(25, 29, 36)),
            Some(stroke(Color32::from_rgb(74, 151, 211), 1.)),
            Some(eui::Shadow {
                offset: Vec2::new(0., 7.),
                spread: 1.,
                blur: 18.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
            }),
        );
        let label = self
            .field_kind(field)
            .map(field_editor_label)
            .unwrap_or("输入");
        text(renderer, popup.min + Vec2::new(8., 6.), label, 11.);
        if self.field_error.is_none() {
            renderer.draw_text(
                popup.min + Vec2::new(8., popup.height() - 18.),
                "Enter 确认 · 失焦保存 · Esc 取消",
                Color32::from_rgb(145, 156, 172),
                10.5,
                Some((popup.width() - 16.).max(0.)),
            );
        }
        if uses_select {
            renderer.render_widget(&self.field_select);
        } else if uses_checkbox {
            renderer.render_widget(&self.field_checkbox);
        } else {
            renderer.render_widget(&self.field_input);
        }
    }
    fn publish_geometry(&self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let (context, document) = {
            let s = self.state.borrow();
            (s.context, s.document.clone())
        };
        let Some(document) = document else {
            let mut s = self.state.borrow_mut();
            s.painted_canvas = None;
            s.geometry = None;
            return;
        };
        // 只有最终绘制提交自动适配基线；临时测量矩形不能替代已呈现相机或几何租约。
        if self
            .fitted
            .get()
            .is_none_or(|(_, _, size)| size != self.bounds.size())
        {
            let (origin, scale) = self.transform(&document);
            let toolbar = self.canvas_toolbar_offset();
            self.fitted.set(Some((
                toolbar + (origin - self.bounds.min - toolbar - self.pan) / self.zoom,
                scale / self.zoom,
                self.bounds.size(),
            )));
        }
        let (origin, scale) = self.transform(&document);
        // 不能在每个节点拖动帧重建全部命中曲线；活动手势持有原目标，仅为静止作者投影预热。
        if self.gesture.is_none()
            && self.state.borrow().pending_move.is_none()
            && self.deferred_drag.is_none()
            && self.queued_drags.is_empty()
        {
            self.wire_hit_cache.borrow_mut().prepare_scope(
                &document,
                scale,
                None,
                self.state.borrow().group_scope,
            );
        }
        let mut s = self.state.borrow_mut();
        let painted_context = s
            .author_context
            .or(context)
            .or_else(|| s.painted_canvas.and_then(|painted| painted.context));
        s.painted_canvas = Some(PaintedCanvas {
            context: painted_context,
            widget: self.id,
            bounds: self.bounds,
            origin,
            scale,
        });
        let Some(context) = context else {
            s.geometry = None;
            return;
        };
        let same = s.geometry.is_some_and(|g| {
            g.widget == self.id
                && g.bounds == self.bounds
                && g.origin == origin
                && g.scale == scale
                && g.context == context
        });
        if !same {
            s.geometry_lease = s.geometry_lease.wrapping_add(1);
            s.geometry = Some(CanvasGeometry {
                widget: self.id,
                bounds: self.bounds,
                origin,
                scale,
                context,
                lease: s.geometry_lease,
            });
        }
    }
    fn node_position(&self, node: &BlueprintNode) -> Vec2 {
        if let Some(position) = self.organization_node_position(node.id) {
            return position;
        }
        if let Some(p) = self
            .deferred_drag
            .as_ref()
            .and_then(|d| d.position_for(node.id))
        {
            return p;
        }
        if let Some(p) = self
            .queued_drags
            .iter()
            .rev()
            .find_map(|d| d.position_for(node.id))
        {
            return p;
        }
        if let Some(Gesture::Node {
            context,
            node: id,
            start,
            position,
            others,
            ..
        }) = &self.gesture
            && self.editable(*context)
            && self.gesture_at_presented_bounds()
        {
            if *id == node.id {
                return *position;
            }
            if let Some(original) = others.get(&node.id) {
                return *original + (*position - *start);
            }
        }
        self.state
            .borrow()
            .pending_move
            .as_ref()
            .and_then(|p| p.position_for(node.id))
            .unwrap_or(node.position)
    }

    /// 只冻结当前选择；移动节点时不能读取后来的选择。
    fn drag_others(
        &self,
        node: NodeId,
        document: &BlueprintEditor,
    ) -> std::collections::BTreeMap<NodeId, BlueprintNode> {
        let s = self.state.borrow();
        if !s.selected_nodes.contains(&node) {
            return Default::default();
        }
        let ids: BTreeSet<_> = s
            .selected_nodes
            .iter()
            .copied()
            .filter(|id| *id != node)
            .collect();
        document
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .map(|n| {
                let mut n = n.clone();
                n.position = self.node_position(&n);
                (n.id, n)
            })
            .collect()
    }

    fn pin_position(&self, node: &BlueprintNode, pin: usize, origin: Vec2, scale: f32) -> Vec2 {
        let state = self.state.borrow();
        if let Some(document) = state.document.as_ref()
            && let Some(point) = crate::organization_view::projected_pin(
                document,
                state.group_scope,
                node.id,
                pin,
                origin,
                scale,
            )
        {
            return point;
        }
        BlueprintPaint::pin_screen_position(node, self.node_position(node), pin, origin, scale)
            .unwrap_or(origin)
    }

    fn clear_hover(&mut self) -> bool {
        self.pin_hover.target = None;
        let changed = self.hovered_node.take().is_some()
            | self.hovered_value.take().is_some()
            | self.hovered_pin.take().is_some()
            | self.hovered_wire.take().is_some();
        self.dirty |= changed;
        changed
    }

    fn update_hover(
        &mut self,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> bool {
        let pin = self
            .hit_pin(document, point, origin, scale)
            .filter(|&(id, pin)| {
                let scope = self.state.borrow().group_scope;
                !crate::organization_view::node_visible(document, scope, id)
                    || document.nodes.iter().enumerate().any(|(order, node)| {
                        node.id == id
                            && !self.pin_is_covered_by_later_node(
                                document,
                                order,
                                node,
                                self.node_position(node),
                                pin,
                                (origin, scale),
                            )
                    })
            });
        self.pin_hover.target =
            pin.and_then(|(node, index)| Some((node, document.node(node)?.pin_id(index)?)));
        let wire = pin
            .is_none()
            .then(|| self.hit_wire(document, point, origin, scale))
            .flatten();
        let node = document
            .nodes
            .iter()
            .rev()
            .find(|node| contains(self.node_rect(node, origin, scale), point))
            .map(|node| node.id);
        let value = node.and_then(|id| {
            let node = document.node(id)?;
            BlueprintPaint::value_rect(node, self.node_position(node), origin, scale)
                .filter(|rect| contains(*rect, point))
                .map(|_| id)
        });
        let changed = (
            self.hovered_node,
            self.hovered_value,
            self.hovered_pin,
            self.hovered_wire,
        ) != (node, value, pin, wire);
        if changed {
            self.hovered_node = node;
            self.hovered_value = value;
            self.hovered_pin = pin;
            self.hovered_wire = wire;
            self.dirty = true;
        }
        changed
    }

    fn draw_interaction_feedback(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        state: &State,
        origin: Vec2,
        scale: f32,
    ) {
        if let Some((node, pin)) = state.selected_wire
            && let Some(pin_index) = document.node(node).and_then(|node| node.pin_index(pin))
            && let Some(edge) = document.connections.iter().find(|edge| {
                edge.to_node == node
                    && edge.to_pin == pin_index
                    && !self.wire_preview(document).is_some_and(|p| p.hides(edge))
            })
            && let (Some(from), Some(to)) =
                (document.node(edge.from_node), document.node(edge.to_node))
        {
            let _ = (from, to);
            self.draw_organized_wire_hover(renderer, document, edge, origin, scale);
        }
        if let Some((node, pin)) = self.hovered_wire
            && let Some(edge) = document.connections.iter().find(|edge| {
                edge.to_node == node
                    && edge.to_pin == pin
                    && !self.wire_preview(document).is_some_and(|p| p.hides(edge))
            })
            && let (Some(from), Some(to)) =
                (document.node(edge.from_node), document.node(edge.to_node))
        {
            let _ = (from, to);
            self.draw_organized_wire_hover(renderer, document, edge, origin, scale);
        }
        if let Some(node) = self.hovered_node.and_then(|node| document.node(node))
            && !state.selected_nodes.contains(&node.id)
        {
            let rect = self.node_rect(node, origin, scale);
            renderer.draw_rounded_rect(
                rect,
                7. * scale,
                None,
                Some(stroke(
                    Color32::from_rgba_unmultiplied(135, 200, 246, 220),
                    (1.55 * scale).max(1.),
                )),
            );
        }
        if let Some(node) = self.hovered_value.and_then(|node| document.node(node))
            && let Some(rect) =
                BlueprintPaint::value_rect(node, self.node_position(node), origin, scale)
        {
            renderer.draw_rounded_rect(
                rect,
                (4. * scale).max(3.),
                Some(Color32::from_rgba_unmultiplied(87, 166, 221, 24)),
                Some(stroke(
                    Color32::from_rgba_unmultiplied(142, 211, 250, 230),
                    (1.4 * scale).max(1.),
                )),
            );
        }
        // 所选节点在自己的节点绘制阶段、Pin 之前绘制亮边和外发光；
        // 此处不能再加全局边框，否则会破坏文档节点层次顺序。
    }

    fn draw_pin_overlay(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        let connected: BTreeSet<_> = presented_edges(document, self.wire_preview(document))
            .flat_map(|edge| [(edge.from_node, edge.from_pin), (edge.to_node, edge.to_pin)])
            .collect();
        for (index, node) in document.nodes.iter().enumerate() {
            if !crate::organization_view::node_visible(
                document,
                self.state.borrow().group_scope,
                node.id,
            ) {
                continue;
            }
            let position = self.node_position(node);
            for pin_index in 0..node.pin_count() {
                if self.pin_is_covered_by_later_node(
                    document,
                    index,
                    node,
                    position,
                    pin_index,
                    (origin, scale),
                ) {
                    continue;
                }
                BlueprintPaint::draw_pin_with_pin_state(
                    renderer,
                    &connected,
                    self.bounds,
                    node,
                    position,
                    (origin, scale),
                    pin_index,
                );
            }
        }
    }

    fn pin_is_covered_by_later_node(
        &self,
        document: &BlueprintEditor,
        index: usize,
        node: &BlueprintNode,
        position: Vec2,
        pin_index: usize,
        transform: (Vec2, f32),
    ) -> bool {
        let (origin, scale) = transform;
        let Some(pin_bounds) =
            BlueprintPaint::pin_screen_bounds(node, position, pin_index, origin, scale)
        else {
            return false;
        };
        let scope = self.state.borrow().group_scope;
        document.nodes[index + 1..].iter().any(|front| {
            crate::organization_view::node_visible(document, scope, front.id)
                && rects_overlap(pin_bounds, self.node_rect(front, origin, scale))
        })
    }

    fn draw_hovered_pins(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        for &(pin, motion) in &self.pin_hover.tracks {
            if motion.hover() > 0. {
                self.draw_pin_hover(renderer, document, pin, (origin, scale), motion.hover());
            }
        }
    }

    fn draw_pin_hover(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        (id, pin_id): PinEndpoint,
        (origin, scale): (Vec2, f32),
        strength: f32,
    ) {
        let Some((order, node)) = document
            .nodes
            .iter()
            .enumerate()
            .find(|(_, node)| node.id == id)
        else {
            return;
        };
        let Some(index) = node.pin_index(pin_id) else {
            return;
        };
        let Some(pin) = node.pin(index) else { return };
        let scope = self.state.borrow().group_scope;
        if crate::organization_view::node_visible(document, scope, id) {
            if self.pin_is_covered_by_later_node(
                document,
                order,
                node,
                self.node_position(node),
                index,
                (origin, scale),
            ) {
                return;
            }
            let connected = presented_edges(document, self.wire_preview(document))
                .any(|edge| edge_touches_pin(&edge, (id, index)));
            let Some(center) = BlueprintPaint::pin_screen_position(
                node,
                self.node_position(node),
                index,
                origin,
                scale,
            ) else {
                return;
            };
            BlueprintPaint::draw_pin_marker(
                renderer,
                center,
                pin.data_type,
                connected,
                scale,
                2.3,
                strength,
            );
        } else if let Some(center) =
            crate::organization_view::projected_pin(document, scope, id, index, origin, scale)
        {
            if crate::organization_view::group_for_node(document, scope, id).is_some() {
                let radius = (4. * scale).max(2.);
                let rect =
                    Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius));
                let color = crate::blueprint_paint::pin_color(pin.data_type);
                BlueprintPaint::draw_pin_glow(renderer, rect, radius, color, scale, strength);
                renderer.draw_circle(center, radius, Some(color), None);
            } else {
                BlueprintPaint::draw_pin_marker(
                    renderer,
                    center,
                    pin.data_type,
                    true,
                    scale,
                    2.0,
                    strength,
                );
            }
        }
    }

    fn hit_pin(
        &self,
        document: &BlueprintEditor,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<(NodeId, usize)> {
        if !contains(self.bounds, point) {
            return None;
        }
        let scope = self.state.borrow().group_scope;
        document.nodes.iter().rev().find_map(|node| {
            let node_visible = crate::organization_view::node_visible(document, scope, node.id);
            (0..node.pin_count())
                .filter_map(|pin| {
                    if !node_visible
                        && crate::organization_view::projected_pin(
                            document, scope, node.id, pin, origin, scale,
                        )
                        .is_none()
                    {
                        return None;
                    }
                    let distance =
                        (self.pin_position(node, pin, origin, scale) - point).length_squared();
                    (distance <= 12_f32.powi(2)).then_some((pin, distance))
                })
                .min_by(|(_, left), (_, right)| left.total_cmp(right))
                .map(|(pin, _)| (node.id, pin))
        })
    }
    fn hit_wire(
        &self,
        document: &Arc<BlueprintEditor>,
        point: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<(NodeId, usize)> {
        if !contains(self.bounds, point) {
            return None;
        }
        let moving = {
            let state = self.state.borrow();
            let ids = self.transient_nodes(&state);
            ids.into_iter()
                .filter_map(|id| document.node(id).map(|node| (id, self.node_position(node))))
                .collect::<Vec<_>>()
        };
        let mut cache = self.wire_hit_cache.borrow_mut();
        if !cache.prepare_many_scope(document, scale, &moving, self.state.borrow().group_scope) {
            return None;
        }
        // 捕获的断开操作仍需原目标校验释放；已提交删除不同于按下草稿，不应继续可点击。
        let preview = self.state.borrow().pending_wire.as_ref().and_then(|p| {
            WirePreview::resolve(
                document,
                &p.kind,
                self.state
                    .borrow()
                    .inspector_metadata
                    .as_ref()
                    .map(|metadata| metadata.definition.as_ref()),
            )
        });
        cache.hit(point - origin, preview)
    }

    fn wire_candidate(
        &self,
        document: &BlueprintEditor,
        source_node: NodeId,
        source_pin: usize,
        pointer: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<WireCandidate> {
        if !contains(self.bounds, pointer) {
            return None;
        }
        let source = document.node(source_node)?.pin(source_pin)?;
        document
            .nodes
            .iter()
            .flat_map(|node| {
                (0..node.pin_count()).filter_map(move |pin| {
                    if node.id == source_node {
                        return None;
                    }
                    let scope = self.state.borrow().group_scope;
                    if !crate::organization_view::node_visible(document, scope, node.id)
                        && crate::organization_view::projected_pin(
                            document, scope, node.id, pin, origin, scale,
                        )
                        .is_none()
                    {
                        return None;
                    }
                    let target = node.pin(pin)?;
                    let position = self.pin_position(node, pin, origin, scale);
                    let distance = position.distance(pointer);
                    (distance <= WIRE_SNAP_RADIUS).then_some(WireCandidate {
                        node: node.id,
                        pin,
                        position,
                        distance,
                        compatible: match (source.direction, target.direction) {
                            (PinDirection::Output, PinDirection::Input) => {
                                wire_feedback::pin_types_compatible(
                                    self.state
                                        .borrow()
                                        .inspector_metadata
                                        .as_ref()
                                        .map(|metadata| metadata.definition.as_ref()),
                                    target.data_type,
                                    source.data_type,
                                )
                            }
                            (PinDirection::Input, PinDirection::Output) => {
                                wire_feedback::pin_types_compatible(
                                    self.state
                                        .borrow()
                                        .inspector_metadata
                                        .as_ref()
                                        .map(|metadata| metadata.definition.as_ref()),
                                    source.data_type,
                                    target.data_type,
                                )
                            }
                            _ => false,
                        },
                    })
                })
            })
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }
    fn zoom_at(&mut self, point: Vec2, delta: f32, d: &BlueprintEditor) {
        self.zoom_by(point, (delta * 0.002).exp(), d);
    }
    fn zoom_by(&mut self, point: Vec2, factor: f32, d: &BlueprintEditor) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        self.pan_inertia.cancel();
        if (factor - 1.).abs() <= f32::EPSILON {
            return;
        }
        let (old_origin, old_scale) = self.transform(d);
        let next_scale = (old_scale * factor).clamp(MIN_CANVAS_ZOOM, MAX_CANVAS_ZOOM);
        // `zoom` 相对缓存自动适配基线；限制实际比例，使较小适配基线下的 100% 仍是 1:1。
        self.zoom *= next_scale / old_scale;
        let (new_origin, new_scale) = self.transform(d);
        self.pan += point - new_origin - (point - old_origin) * (new_scale / old_scale);
        self.dirty = true;
    }

    fn sync_graph_navigation(&mut self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let key = self
            .state
            .borrow()
            .context
            .or(self.state.borrow().author_context)
            .map(BlueprintEditContext::view_key);
        // 作者上下文临时不可用不能重置正在交互的相机。
        let Some(key) = key else {
            return;
        };
        if self.graph_view_key == Some(key) {
            return;
        }
        if let Some(previous) = self.graph_view_key {
            if self.graph_navigation.len() >= 128
                && !self.graph_navigation.contains_key(&previous)
                && let Some(oldest) = self.graph_navigation.keys().next().copied()
            {
                self.graph_navigation.remove(&oldest);
            }
            self.graph_navigation
                .insert(previous, (self.pan, self.zoom));
        }
        (self.pan, self.zoom) = self
            .graph_navigation
            .get(&key)
            .copied()
            .unwrap_or((Vec2::ZERO, 1.));
        self.graph_view_key = Some(key);
        self.fitted.set(None);
        self.pan_inertia.cancel();
        self.state.borrow_mut().pan_inertia_active = false;
        self.cancel_pointer_intents(true);
        self.release_pointer_pending |= self.gesture.is_some() || self.drag.is_some();
        self.gesture = None;
        self.drag = None;
        self.released_fusion = None;
        self.last_value_click = None;
        self.cancel_field();
        self.clear_hover();
        self.pin_hover = PinHover::default();
        self.dirty = true;
    }

    fn apply_requested_zoom(&mut self) {
        self.sync_graph_navigation();
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let (request, context, document) = {
            let mut state = self.state.borrow_mut();
            (
                state.requested_zoom.take(),
                state.context,
                state.document.clone(),
            )
        };
        let Some(request) = request else {
            return;
        };
        if request.geometry.widget != self.id
            || request.geometry.bounds != self.bounds
            || context != Some(request.geometry.context)
            || self.bounds.width() <= 0.
            || self.bounds.height() <= 0.
        {
            return;
        }
        let Some(document) = document else {
            return;
        };
        self.cancel_pointer_intents(false);
        self.release_pointer_pending |= self.gesture.is_some() || self.drag.is_some();
        self.gesture = None;
        self.drag = None;
        self.clear_hover();
        let current = self.transform(&document).1;
        let center = (self.bounds.min + self.bounds.max) * 0.5;
        self.zoom_by(center, request.factor / current, &document);
        self.state.borrow_mut().pan_inertia_active = false;
    }

    fn transient_nodes(&self, state: &State) -> BTreeSet<NodeId> {
        let mut ids = BTreeSet::new();
        for drag in self.deferred_drag.iter().chain(self.queued_drags.iter()) {
            ids.insert(drag.expected.id);
            ids.extend(drag.others.keys().copied());
        }
        if let Some(Gesture::Node {
            context,
            node,
            others,
            ..
        }) = self.gesture.as_ref()
            && self.editable(*context)
            && self.gesture_at_presented_bounds()
        {
            ids.insert(*node);
            ids.extend(others.keys().copied());
        }
        if let Some(pending) = &state.pending_move {
            ids.insert(pending.node);
            ids.extend(pending.others.keys().copied());
        }
        ids
    }
    fn transient_node(&self, state: &State) -> Option<NodeId> {
        let ids = self.transient_nodes(state);
        (ids.len() == 1).then(|| *ids.first().unwrap())
    }

    fn wire_visible(&self, start: Vec2, end: Vec2) -> bool {
        let handle = (end.x - start.x).abs().max(90.) * 0.52;
        let min = Vec2::new(
            start.x.min(end.x).min(start.x + handle).min(end.x - handle),
            start.y.min(end.y),
        );
        let max = Vec2::new(
            start.x.max(end.x).max(start.x + handle).max(end.x - handle),
            start.y.max(end.y),
        );
        // 连线宽度和羽化边缘可能先于中心线进入视口。
        !(max.x + 3. < self.bounds.min.x
            || max.y + 3. < self.bounds.min.y
            || min.x - 3. > self.bounds.max.x
            || min.y - 3. > self.bounds.max.y)
    }

    fn draw_connections(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        transform: (Vec2, f32),
        moving: Option<(NodeId, bool)>,
        skip: Option<ReleasedFusion>,
        paint: WirePaint,
    ) {
        if paint == WirePaint::PinHover && !self.pin_hover.is_visible() {
            return;
        }
        let (origin, scale) = transform;
        let nodes: std::collections::BTreeMap<_, _> =
            document.nodes.iter().map(|n| (n.id, n)).collect();
        let group_positions = self.organization_group_positions(document);
        let group_sizes = self.organization_group_size_preview();
        for connection in presented_edges(document, self.wire_preview(document)) {
            if skip.is_some_and(|effect| effect.matches_edge(document, &connection)) {
                continue;
            }
            if moving.is_some_and(|(node, include)| {
                (connection.from_node == node || connection.to_node == node) != include
            }) {
                continue;
            }
            let (Some(from), Some(to)) = (
                nodes.get(&connection.from_node).copied(),
                nodes.get(&connection.to_node).copied(),
            ) else {
                continue;
            };
            let hover = if paint == WirePaint::PinHover {
                self.pin_hover
                    .strength(from, connection.from_pin)
                    .max(self.pin_hover.strength(to, connection.to_pin))
            } else {
                0.
            };
            if paint == WirePaint::PinHover && hover == 0. {
                continue;
            }
            let start = self.pin_position(from, connection.from_pin, origin, scale);
            let end = self.pin_position(to, connection.to_pin, origin, scale);
            let Some((start, end)) = crate::organization_view::wire_endpoints_with_geometry(
                document,
                self.state.borrow().group_scope,
                &connection,
                (start, end),
                (origin, scale),
                &group_positions,
                &group_sizes,
            ) else {
                continue;
            };
            let route = self
                .organization_point_draft
                .as_ref()
                .map(|draft| &draft.route)
                .filter(|route| {
                    crate::organization_view::connection_data(document, &connection).as_ref()
                        == Some(&route.connection)
                })
                .or_else(|| crate::organization_view::route_for_edge(document, &connection));
            let route = route.filter(|_| {
                crate::organization_view::edge_inside_scope(
                    document,
                    self.state.borrow().group_scope,
                    &connection,
                )
            });
            if route.is_some() || self.wire_visible(start, end) {
                match paint {
                    WirePaint::Base => BlueprintPaint::draw_routed_wire(
                        renderer,
                        start,
                        end,
                        connection.data_type,
                        route,
                        (origin, scale),
                        false,
                    ),
                    WirePaint::PinHover => BlueprintPaint::draw_pin_wire_highlight(
                        renderer,
                        (start, end),
                        connection.data_type,
                        route,
                        (origin, scale),
                        hover,
                    ),
                }
            }
        }
    }

    fn draw_nodes(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        selected: &[NodeId],
        origin: Vec2,
        scale: f32,
        range: std::ops::Range<usize>,
    ) {
        // 此动态阶段只计算一次连接关联，不按节点重复计算。
        let connected: BTreeSet<_> = presented_edges(document, self.wire_preview(document))
            .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
            .collect();
        for node in &document.nodes[range] {
            if !crate::organization_view::node_visible(
                document,
                self.state.borrow().group_scope,
                node.id,
            ) {
                continue;
            }
            if !rects_overlap(self.node_rect(node, origin, scale), self.bounds) {
                continue;
            }
            let position = self.node_position(node);
            let state = self.state.borrow();
            let pending = state
                .pending_field
                .as_ref()
                .filter(|p| p.lease.node == node.id);
            let painted = pending.and_then(|p| field_feedback::painted_node(node, p));
            BlueprintPaint::draw_node_with_pin_state(
                renderer,
                &connected,
                self.bounds,
                painted.as_ref().unwrap_or(node),
                selected.contains(&node.id),
                position,
                (origin, scale),
            );
            if let Some(pending) =
                pending.filter(|p| matches!(p.lease.field, Field::Value | Field::PrintText))
            {
                BlueprintPaint::draw_value_label(
                    renderer,
                    node,
                    position,
                    origin,
                    scale,
                    &pending.value,
                );
            }
        }
    }

    fn draw_cached_node_move(
        &self,
        renderer: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        state: &State,
        origin: Vec2,
        scale: f32,
        moving: NodeId,
    ) {
        let key = CanvasPaintCacheKey {
            document: Arc::as_ptr(document) as usize,
            epoch: state.epoch,
            bounds: self.bounds,
            origin,
            scale,
            selected: state.selected,
            moving,
        };
        let moving_index = document
            .nodes
            .iter()
            .position(|node| node.id == moving)
            .expect("moving Draft must reference a visible Blueprint node");
        let mut cache = self.canvas_cache.borrow_mut();
        let reusable = cache.key == Some(key)
            && renderer.mesh_is_reusable(&cache.static_wires)
            && renderer.mesh_is_reusable(&cache.nodes_before_moving)
            && renderer.mesh_is_reusable(&cache.nodes_after_moving);
        if !reusable {
            let capture = renderer.begin_capture();
            self.draw_connections(
                renderer,
                document,
                (origin, scale),
                Some((moving, false)),
                None,
                WirePaint::Base,
            );
            cache.static_wires = renderer.end_capture(capture);

            let capture = renderer.begin_capture();
            self.draw_nodes(
                renderer,
                document,
                &state.selected_nodes,
                origin,
                scale,
                0..moving_index,
            );
            cache.nodes_before_moving = renderer.end_capture(capture);

            let capture = renderer.begin_capture();
            self.draw_nodes(
                renderer,
                document,
                &state.selected_nodes,
                origin,
                scale,
                (moving_index + 1)..document.nodes.len(),
            );
            cache.nodes_after_moving = renderer.end_capture(capture);
            cache.key = Some(key);
            #[cfg(test)]
            {
                cache.rebuilds = cache.rebuilds.saturating_add(1);
            }
        } else {
            #[cfg(test)]
            {
                cache.hits = cache.hits.saturating_add(1);
            }
        }
        renderer
            .draw_mesh(&cache.static_wires)
            .expect("validated static Blueprint wire mesh");
        self.draw_connections(
            renderer,
            document,
            (origin, scale),
            Some((moving, true)),
            None,
            WirePaint::Base,
        );
        self.draw_connections(
            renderer,
            document,
            (origin, scale),
            None,
            None,
            WirePaint::PinHover,
        );
        renderer
            .draw_mesh(&cache.nodes_before_moving)
            .expect("validated static Blueprint node mesh");
        let node = document
            .node(moving)
            .expect("moving Draft must reference a Blueprint node");
        BlueprintPaint::draw_node(
            renderer,
            document,
            self.bounds,
            node,
            state.selected_nodes.contains(&node.id),
            self.node_position(node),
            (origin, scale),
        );
        renderer
            .draw_mesh(&cache.nodes_after_moving)
            .expect("validated static Blueprint node mesh");
    }

    fn icons(&self, s: &State) -> Vec<(eui::IconRef, Rect, Color32)> {
        let mut icons = Vec::new();
        let p = self.bounds.min;
        if let Some(d) = &s.document {
            let (origin, scale) = self.transform(d);
            for (i, n) in d.nodes.iter().enumerate() {
                if matches!(self.kind, Kind::Canvas)
                    && !crate::organization_view::node_visible(d, s.group_scope, n.id)
                {
                    continue;
                }
                if matches!(self.kind, Kind::Canvas)
                    && n.template != blueprint_editor::NodeTemplate::BeginPlay
                {
                    continue;
                }
                let (min, size) = match self.kind {
                    Kind::Canvas => (
                        self.node_rect(n, origin, scale).min + Vec2::new(11., 10.) * scale,
                        16. * scale,
                    ),
                    Kind::Hierarchy => {
                        let y = 42. + i as f32 * 28. - self.scroll;
                        if y < 39. || p.y + y > self.bounds.max.y {
                            continue;
                        }
                        (p + Vec2::new(14., y), 16.)
                    }
                };
                icons.push((
                    if matches!(self.kind, Kind::Canvas) {
                        cell_icons::builtin::editor::NODE
                    } else {
                        node_icon(n.template)
                    },
                    Rect::from_min_max(min, min + Vec2::new(size, size)),
                    if matches!(self.kind, Kind::Canvas) {
                        if n.enabled {
                            Color32::white()
                        } else {
                            Color32::from_rgb(156, 160, 168)
                        }
                    } else {
                        Color32::from_rgb(220, 229, 244)
                    },
                ));
            }
        }
        icons
    }
    /// 固定屏幕尺寸的界面装饰不属于可缩放图相机。
    fn canvas_toolbar_offset(&self) -> Vec2 {
        if matches!(self.kind, Kind::Canvas) {
            Vec2::new(0., self.organization_controls.height())
        } else {
            Vec2::ZERO
        }
    }
    fn transform(&self, d: &BlueprintEditor) -> (Vec2, f32) {
        if let Some(
            Gesture::Node {
                context,
                origin,
                scale,
                ..
            }
            | Gesture::Wire {
                context,
                origin,
                scale,
                ..
            },
        ) = &self.gesture
            && self.editable(*context)
            && self.gesture_at_presented_bounds()
        {
            return (*origin, *scale);
        }
        let size = self.bounds.size();
        let toolbar = self.canvas_toolbar_offset();
        if let Some((origin, scale, fitted_size)) = self.fitted.get()
            && size == fitted_size
        {
            return (
                self.bounds.min + toolbar + (origin - toolbar) * self.zoom + self.pan,
                scale * self.zoom,
            );
        }
        let (origin, scale) = if d.nodes.is_empty() {
            (Vec2::ZERO, 1.)
        } else {
            let mut min = Vec2::new(f32::INFINITY, f32::INFINITY);
            let mut max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
            for n in &d.nodes {
                if !crate::organization_view::node_visible(d, self.state.borrow().group_scope, n.id)
                {
                    continue;
                }
                let position = self.node_position(n);
                min.x = min.x.min(position.x);
                min.y = min.y.min(position.y);
                max.x = max.x.max(position.x + n.size.x);
                max.y = max.y.max(position.y + n.size.y);
            }
            for group in d
                .presentation
                .groups
                .values()
                .filter(|g| g.parent == self.state.borrow().group_scope)
            {
                min.x = min.x.min(group.position[0]);
                min.y = min.y.min(group.position[1]);
                max.x = max.x.max(group.position[0] + group.size[0]);
                max.y = max.y.max(group.position[1] + group.size[1]);
            }
            for comment in d.presentation.comments.values().filter(|c| {
                c.members.is_empty()
                    || c.members.iter().any(|id| {
                        crate::organization_view::node_visible(
                            d,
                            self.state.borrow().group_scope,
                            *id,
                        )
                    })
            }) {
                min.x = min.x.min(comment.position[0]);
                min.y = min.y.min(comment.position[1]);
                max.x = max.x.max(comment.position[0] + comment.size[0]);
                max.y = max.y.max(comment.position[1] + comment.size[1]);
            }
            if !min.x.is_finite() {
                min = Vec2::ZERO;
                max = Vec2::new(240., 110.);
            }
            if let Some(group) = self
                .state
                .borrow()
                .group_scope
                .and_then(|id| d.presentation.groups.get(&id))
            {
                for output in [false, true] {
                    let rect =
                        crate::organization_view::interface_rect(d, group, output, Vec2::ZERO, 1.);
                    min.x = min.x.min(rect.min.x);
                    min.y = min.y.min(rect.min.y);
                    max.x = max.x.max(rect.max.x);
                    max.y = max.y.max(rect.max.y);
                }
            }
            // 在首节点上方预留足够图空间开始框选，两种测试缩放下都不能命中真实工具栏子控件。
            let top = toolbar.y + 32.;
            let scale = ((size.x - 64.) / (max.x - min.x).max(1.))
                .min((size.y - top - 40.).max(1.) / (max.y - min.y).max(1.))
                .clamp(0.05, 1.);
            (Vec2::new(32., top) - min * scale, scale)
        };
        (
            self.bounds.min + toolbar + (origin - toolbar) * self.zoom + self.pan,
            scale * self.zoom,
        )
    }
    fn node_rect(&self, n: &BlueprintNode, origin: Vec2, scale: f32) -> Rect {
        if matches!(self.kind, Kind::Canvas)
            && self.state.borrow().document.as_ref().is_some_and(|d| {
                !crate::organization_view::node_visible(d, self.state.borrow().group_scope, n.id)
            })
        {
            return Rect::from_min_max(Vec2::splat(1e20), Vec2::splat(1e20));
        }
        Rect::from_min_max(
            origin + self.node_position(n) * scale,
            origin + (self.node_position(n) + n.size) * scale,
        )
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
        _ => icons::FUNCTION,
    }
}
fn color() -> Color32 {
    Color32::from_rgb(204, 211, 224)
}
fn stroke(c: Color32, width: f32) -> StrokeStyle {
    StrokeStyle { color: c, width }
}
fn text(r: &mut Renderer, p: Vec2, s: &str, size: f32) {
    r.draw_text(p, s, color(), size, None);
}
impl Widget for View {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.event_once_theme = *theme;
        self.event_once_menu.apply_theme(theme);
        self.node_search.apply_theme(theme);
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(280., 400.)
    }
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.organization_controls.arrange(rect);
        self.sync_graph_navigation();
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.arrange_field();
        if self.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty
            || self.painted.get() != self.state.borrow().epoch
            || (matches!(self.kind, Kind::Canvas)
                && self.painted_debug.get() != self.state.borrow().debug.epoch)
            || (self.event_once_menu.is_visible() && !self.event_once_menu_valid())
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if !self.is_dirty() {
            return eui::WidgetInvalidation::Clean;
        }
        if matches!(self.kind, Kind::Canvas) && self.field.is_none() {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Layout
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        // 只有 render 确认实际绘制的代际；清理较早 Web 帧不能丢失迟到作者回执。
    }
    fn needs_frame(&self) -> bool {
        self.node_search.visible()
            || self.released_fusion.is_some()
            || self.pin_hover.needs_frame()
            || (matches!(self.kind, Kind::Canvas)
                && self
                    .state
                    .borrow()
                    .requested_zoom
                    .is_some_and(|request| request.geometry.widget == self.id))
    }
    fn update_frame(&mut self, delta: f32, theme: eui::MotionTheme) -> eui::WidgetUpdate {
        let popup_was_open = self.node_search.visible();
        self.cancel_stale();
        if self.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.apply_requested_zoom();
        self.dirty |= self.pin_hover.update(delta, theme);
        if let Some(mut effect) = self.released_fusion {
            if !self.released_fusion_valid(effect) || !theme.enabled || theme.reduced_motion {
                self.released_fusion = None;
            } else if delta.is_finite() && delta > 0. {
                effect.elapsed += delta;
                self.released_fusion = (effect.elapsed
                    < ReleasedFusion::MERGE + ReleasedFusion::HOLD + ReleasedFusion::FADE)
                    .then_some(effect);
            }
            self.dirty = true;
        }
        eui::WidgetUpdate {
            layout_requested: popup_was_open && !self.node_search.visible(),
            ..Default::default()
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: match self.kind {
                Kind::Hierarchy => eui::SemanticsRole::Tree,
                _ => eui::SemanticsRole::Group,
            },
            label: Some(
                match self.kind {
                    Kind::Canvas => "Blueprint 画布",
                    Kind::Hierarchy => "Blueprint Hierarchy",
                }
                .into(),
            ),
            description: self
                .state
                .borrow()
                .current_operation_error()
                .map(str::to_owned),
            read_only: {
                let s = self.state.borrow();
                s.read_only || s.busy || s.context.is_none()
            },
            ..Default::default()
        }
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        if matches!(self.kind, Kind::Canvas)
            && let Some(d) = &self.state.borrow().document
            && d.nodes
                .iter()
                .any(|n| n.template == blueprint_editor::NodeTemplate::BeginPlay)
        {
            let (_, scale) = self.transform(d);
            let size = Vec2::splat(16. * scale);
            let min = self.bounds.min;
            collector.request(
                &cell_icons::builtin::editor::NODE,
                Rect::from_min_max(min, min + size),
            );
        }
        if let Some(point) = self.state.borrow().disconnect_cursor {
            collector.request(
                &cell_icons::builtin::editor::PIN_DISCONNECT,
                disconnect_icon_rect(point),
            );
        }
        for (icon, rect, _) in self.icons(&self.state.borrow()) {
            collector.request(&icon, rect);
        }
    }
    fn render(&self, r: &mut Renderer) {
        self.publish_geometry();
        self.publish_organization_controls();
        self.publish_organization_properties_controls();
        self.cache_presented.set(false);
        self.gpu_presented.set(false);
        let s = self.state.borrow();
        self.painted.set(s.epoch);
        self.painted_debug.set(s.debug.epoch);
        r.push_clip(self.bounds);
        if matches!(self.kind, Kind::Canvas) {
            r.draw_rect(
                self.bounds,
                Some(crate::blueprint_paint::grid_style().background),
                None,
            );
            r.draw_external_image(s.grid.image, self.bounds, Color32::white());
        } else {
            r.draw_rect(self.bounds, Some(Color32::from_rgb(24, 27, 33)), None);
        }
        let p = self.bounds.min;
        if !matches!(self.kind, Kind::Canvas) {
            text(r, p + Vec2::new(14., 12.), &s.status, 12.);
        }
        if let Some(d) = &s.document {
            match self.kind {
                Kind::Hierarchy => {
                    for (i, n) in d.nodes.iter().enumerate() {
                        let y = 42. + i as f32 * 28. - self.scroll;
                        if y < 39. {
                            continue;
                        }
                        if p.y + y > self.bounds.max.y {
                            break;
                        }
                        if s.selected_nodes.contains(&n.id) {
                            r.draw_rect(
                                Rect::from_min_max(
                                    p + Vec2::new(4., y - 3.),
                                    Vec2::new(self.bounds.max.x - 4., p.y + y + 23.),
                                ),
                                Some(Color32::from_rgb(43, 62, 89)),
                                None,
                            );
                        }
                        text(r, p + Vec2::new(38., y), &n.title, 13.);
                    }
                }
                Kind::Canvas => {
                    let (origin, scale) = self.transform(d);
                    self.draw_organization_comments(r, d, origin, scale);
                    let marquee_selection = self.marquee.as_ref().map(|m| m.selection(self, d));
                    let selection = marquee_selection.as_deref().unwrap_or(&s.selected_nodes);
                    let mut wire_overlay = None;
                    let release = self
                        .released_fusion
                        .filter(|effect| self.released_fusion_valid(*effect));
                    let cacheable_move = (release.is_none()
                        && self.marquee.is_none()
                        && s.organization_layout.is_none()
                        && self.organization_region_draft.is_none()
                        && !crate::organization_view::organization_active(d))
                    .then(|| self.transient_node(&s))
                    .flatten();
                    if let Some(moving) = cacheable_move {
                        self.draw_cached_node_move(r, d, &s, origin, scale, moving);
                    } else if !crate::organization_view::organization_active(d)
                        && s.organization_layout.is_none()
                        && self.organization_region_draft.is_none()
                        && self.organization_point_draft.is_none()
                        && (self.gesture.is_none()
                            || matches!(
                                self.gesture,
                                Some(Gesture::Disconnect { .. } | Gesture::DisconnectWire { .. })
                            ))
                        && s.pending_field.is_none()
                        && s.pending_move.is_none()
                        && self.deferred_drag.is_none()
                        && self.queued_drags.is_empty()
                        && release.is_none()
                        && self.field.is_none()
                        && self.pan_cache.borrow_mut().prepare_selection_with_wires(
                            r,
                            d,
                            // 代际用于请求重绘；不可变几何只依赖作者 Arc、选择、缩放、图集和连线投影。
                            0,
                            selection,
                            scale,
                            self.wire_preview(d),
                        )
                    {
                        self.cache_presented.set(true);
                        if self.pin_hover.has_connected_wire(d, self.wire_preview(d)) {
                            if !self.pan_cache.borrow().paint_with_wire_overlay(
                                r,
                                d,
                                self.bounds,
                                origin,
                                |r| {
                                    self.draw_connections(
                                        r,
                                        d,
                                        (origin, scale),
                                        None,
                                        None,
                                        WirePaint::PinHover,
                                    )
                                },
                            ) {
                                self.cache_presented.set(false);
                                self.draw_connections(
                                    r,
                                    d,
                                    (origin, scale),
                                    None,
                                    None,
                                    WirePaint::Base,
                                );
                                self.draw_connections(
                                    r,
                                    d,
                                    (origin, scale),
                                    None,
                                    None,
                                    WirePaint::PinHover,
                                );
                                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                            }
                        } else if self
                            .pan_gpu
                            .borrow()
                            .ready_for(self.pan_cache.borrow().mesh())
                        {
                            // Host 先将此不可变 Mesh 绘入已有网格目标，再组合 Workbench；不移动顶点。
                            self.gpu_presented.set(true);
                        } else {
                            // 无窗口绘制和首个 GPU 帧保留 CPU 路径。
                            if r.draw_mesh_translated_clipped(
                                self.pan_cache.borrow().mesh(),
                                self.bounds,
                                origin,
                            )
                            .is_err()
                            {
                                self.cache_presented.set(false);
                                self.draw_connections(
                                    r,
                                    d,
                                    (origin, scale),
                                    None,
                                    None,
                                    WirePaint::Base,
                                );
                                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                            }
                        }
                    } else {
                        self.draw_connections(
                            r,
                            d,
                            (origin, scale),
                            None,
                            release,
                            WirePaint::Base,
                        );
                        self.draw_connections(
                            r,
                            d,
                            (origin, scale),
                            None,
                            release,
                            WirePaint::PinHover,
                        );
                        if let Some(effect) = release {
                            let (from, to) = effect.wire_ends();
                            BlueprintPaint::draw_wire_at_scale(
                                r,
                                from,
                                to,
                                effect.data_type,
                                1.,
                                scale,
                            );
                        }
                        self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                    }
                    self.draw_organization_groups(r, d, origin, scale);
                    // 动态调试绘制不进入 NodeSlice 或平移/移动 Mesh。
                    for marker in s.debug.markers.values() {
                        let Some(node) = d.node(marker.node) else {
                            continue;
                        };
                        if !crate::organization_view::node_visible(d, s.group_scope, node.id) {
                            continue;
                        }
                        let rect = self.node_rect(node, origin, scale);
                        if !rects_overlap(rect, self.bounds) {
                            continue;
                        }
                        if marker.current {
                            r.draw_rect(
                                rect,
                                None,
                                Some(stroke(Color32::from_rgb(255, 205, 82), 3.)),
                            );
                        }
                        if !marker.configured {
                            continue;
                        }
                        let tint = if !marker.enabled {
                            Color32::from_rgb(139, 148, 162)
                        } else if !marker.bound {
                            Color32::from_rgb(235, 166, 64)
                        } else {
                            Color32::from_rgb(235, 74, 87)
                        };
                        let radius = (6. * scale).clamp(4., 8.);
                        let center = Vec2::new(rect.max.x - radius - 5., rect.min.y + radius + 5.);
                        let badge = Rect::from_min_max(
                            center - Vec2::splat(radius),
                            center + Vec2::splat(radius),
                        );
                        r.draw_rect(
                            badge,
                            (marker.enabled && marker.bound).then_some(tint),
                            Some(stroke(tint, 2.)),
                        );
                        if !marker.enabled {
                            r.draw_rect(
                                Rect::from_min_max(
                                    center - Vec2::new(radius, 1.),
                                    center + Vec2::new(radius, 1.),
                                ),
                                Some(tint),
                                None,
                            );
                        }
                    }
                    if s.widget_reference_label_context.is_some()
                        && s.widget_reference_label_context == s.context.or(s.author_context)
                    {
                        for node in &d.nodes {
                            if !crate::organization_view::node_visible(d, s.group_scope, node.id) {
                                continue;
                            }
                            if let Some((label, missing)) = s.widget_reference_labels.get(&node.id)
                            {
                                let rect = self.node_rect(node, origin, scale);
                                if !rects_overlap(rect, self.bounds) {
                                    continue;
                                }
                                let display: String = label.chars().take(48).collect();
                                let label_origin =
                                    rect.min + Vec2::new(10., node.size.y - 20.) * scale;
                                let label_width = (node.size.x - 20.).max(0.) * scale;
                                r.push_clip(Rect::from_min_max(
                                    label_origin,
                                    label_origin + Vec2::new(label_width, 16. * scale),
                                ));
                                r.draw_text(
                                    label_origin,
                                    &display,
                                    if *missing {
                                        Color32::from_rgb(235, 145, 125)
                                    } else {
                                        Color32::from_rgb(165, 184, 201)
                                    },
                                    11. * scale,
                                    Some(label_width),
                                );
                                r.pop_clip();
                            }
                        }
                    }
                    if let Some(Gesture::Wire {
                        node, pin, pointer, ..
                    }) = &self.gesture
                        && self.gesture_at_presented_bounds()
                        && let Some(source) = d.node(*node)
                        && let Some(definition) = source.pin(*pin)
                    {
                        let fixed = self.pin_position(source, *pin, origin, scale);
                        let candidate =
                            self.wire_candidate(d, source.id, *pin, *pointer, origin, scale);
                        let endpoint = candidate
                            .map(|candidate| candidate.position)
                            .unwrap_or(*pointer);
                        // 即使融合期间，预览也始终终止于指针。
                        BlueprintPaint::draw_wire_drag(r, fixed, *pointer, definition.data_type);
                        wire_overlay = Some((
                            *pointer,
                            endpoint,
                            candidate.map(|candidate| candidate.compatible),
                            definition.data_type,
                        ));
                    }
                    let pin_overlay_needed = release.is_some()
                        || s.selected_wire.is_some()
                        || self.hovered_wire.is_some()
                        || wire_overlay.is_some()
                        || self.hovered_node.is_some()
                        || !s.selected_nodes.is_empty();
                    self.draw_interaction_feedback(r, d, &s, origin, scale);
                    if let Some(field) = self.field
                        && self.field_inline.is_some()
                        && s.context == Some(field.context)
                    {
                        self.render_inline_field(r);
                    }
                    if let Some((pointer, endpoint, compatible, data_type)) = wire_overlay {
                        BlueprintPaint::draw_wire_fusion_overlay(
                            r, pointer, endpoint, compatible, scale, data_type,
                        );
                    }
                    if let Some(effect) = release {
                        BlueprintPaint::draw_wire_fusion_fade(
                            r,
                            effect.position(),
                            effect.endpoint,
                            Some(true),
                            effect.scale,
                            effect.data_type,
                            effect.opacity(),
                        );
                    }
                    if pin_overlay_needed {
                        self.draw_pin_overlay(r, d, origin, scale);
                    }
                    self.draw_hovered_pins(r, d, origin, scale);
                    if let Some(marquee) = &self.marquee {
                        r.draw_rect(
                            marquee.rect(),
                            Some(Color32::from_rgba_unmultiplied(65, 142, 220, 36)),
                            Some(stroke(Color32::from_rgb(80, 167, 240), 1.)),
                        );
                    }
                }
            }
        }
        if matches!(self.kind, Kind::Canvas)
            && let Some(point) = s.disconnect_cursor
        {
            r.draw_icon(
                &cell_icons::builtin::editor::PIN_DISCONNECT,
                disconnect_icon_rect(point),
                Color32::white(),
            );
        }
        if !matches!(self.kind, Kind::Canvas) {
            for (icon, rect, tint) in self.icons(&s) {
                r.draw_icon(&icon, rect, tint);
            }
        } else {
            r.draw_rect(
                Rect::from_min_max(
                    self.bounds.min,
                    self.bounds.min
                        + Vec2::new(self.bounds.width(), self.organization_controls.height()),
                ),
                Some(Color32::from_rgba_unmultiplied(24, 30, 37, 235)),
                None,
            );
            self.organization_controls.render(r);
            self.draw_organization_properties_controls(r);
        }
        if matches!(self.kind, Kind::Canvas)
            && let Some(error) = s.current_operation_error()
        {
            let box_rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 8., self.bounds.max.y - 42.),
                self.bounds.max - Vec2::new(8., 8.),
            );
            r.draw_rounded_rect(box_rect, 4., Some(Color32::from_rgb(65, 40, 40)), None);
            r.draw_text(
                box_rect.min + Vec2::new(9., 7.),
                error,
                Color32::from_rgb(255, 214, 198),
                12.,
                Some((box_rect.width() - 18.).max(0.)),
            );
        }
        r.pop_clip();
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.node_search.visible() {
            visitor(&self.node_search);
        }
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties(visitor);
            self.organization_controls.visit(visitor);
            if self.organization_menu.is_visible() && self.organization_menu_valid() {
                visitor(&self.organization_menu);
            }
        }
        if self.event_once_menu.is_visible() && self.event_once_menu_valid() {
            visitor(&self.event_once_menu);
        }
        if self.field.is_some() {
            if self
                .field
                .is_some_and(|field| self.field_uses_select(field))
            {
                visitor(&self.field_select);
            } else if self
                .field
                .is_some_and(|field| self.field_uses_checkbox(field))
            {
                visitor(&self.field_checkbox);
            } else {
                visitor(&self.field_input);
            }
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.node_search.visible() {
            visitor(&mut self.node_search);
        }
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties_mut(visitor);
            self.organization_controls.visit_mut(visitor);
            if self.organization_menu.is_visible() && self.organization_menu_valid() {
                visitor(&mut self.organization_menu);
            }
        }
        if self.event_once_menu.is_visible() && self.event_once_menu_valid() {
            visitor(&mut self.event_once_menu);
        }
        if self.field.is_some() {
            if self
                .field
                .is_some_and(|field| self.field_uses_select(field))
            {
                visitor(&mut self.field_select);
            } else if self
                .field
                .is_some_and(|field| self.field_uses_checkbox(field))
            {
                visitor(&mut self.field_checkbox);
            } else {
                visitor(&mut self.field_input);
            }
        }
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.node_search);
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties(visitor);
            self.organization_controls.visit(visitor);
            visitor(&self.organization_menu);
            visitor(&self.field_input);
            visitor(&self.field_select);
            visitor(&self.field_checkbox);
            visitor(&self.event_once_menu);
        }
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.node_search);
        if matches!(self.kind, Kind::Canvas) {
            self.visit_organization_properties_mut(visitor);
            self.organization_controls.visit_mut(visitor);
            visitor(&mut self.organization_menu);
            visitor(&mut self.field_input);
            visitor(&mut self.field_select);
            visitor(&mut self.field_checkbox);
            visitor(&mut self.event_once_menu);
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        self.apply_requested_zoom();
        if self.release_pointer_pending {
            self.release_pointer_pending = false;
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
        }
        let was_gesture = self.gesture.is_some();
        self.cancel_stale();
        if self.node_search.visible() && ctx.target() != self.id {
            return;
        }
        // 属性只形成本地草稿；子控件保持原事件路径，背景手势不能提交无关作者命令。
        if self.state.borrow().organization_properties.is_some() {
            if editor_input::is_key_event(event)
                && key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel)
            {
                self.state.borrow_mut().cancel_organization_properties();
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if ctx.target() == self.id {
                return;
            }
        }
        if ctx.target() == self.event_once_menu.id() || ctx.target() == self.organization_menu.id()
        {
            return;
        }
        if self.gesture.is_some() && !self.gesture_at_presented_bounds() {
            self.gesture = None;
            self.dirty = true;
        }
        if was_gesture && self.gesture.is_none() {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
            ctx.request_paint();
        }
        if ctx.target() == self.field_input.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                if !self.commit_field() {
                    ctx.request_focus_for(self.field_input.id());
                } else {
                    self.cancel_field();
                }
                ctx.request_layout();
                return;
            }
            if ctx.phase() == UiEventPhase::Bubble {
                self.validate_field_draft();
                ctx.request_paint();
                return;
            }
            if ctx.phase() != UiEventPhase::Capture {
                return;
            }
            if self.field.is_none() {
                ctx.stop_propagation();
                return;
            }
            if editor_input::is_key_event(event) {
                if key_action(&self.state.borrow(), event, BlueprintKeyAction::Confirm) {
                    self.commit_field();
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return;
                }
                if key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel) {
                    self.cancel_field();
                    ctx.request_layout();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
            }
            return;
        }
        if ctx.target() == self.field_select.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                self.cancel_field();
                ctx.request_layout();
            }
            return;
        }
        if ctx.target() == self.field_checkbox.id() {
            if ctx.phase() == UiEventPhase::Bubble
                && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
            {
                self.cancel_field();
                ctx.request_layout();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out) {
            // 字段是活动子节点；焦点从画布移到字段也会向此组合控件发送 Out，
            // 后续焦点离开字段时，取消由字段自己的处理器负责。
            if self.field.is_some()
                || self.event_once_menu.is_visible()
                || self.organization_menu.is_visible()
                || self.node_search.visible()
            {
                return;
            }
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            self.cancel_organization_point();
            self.cancel_pointer_intents(false);
            self.gesture = None;
            self.drag = None;
            self.cancel_field();
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }
        let document = self.state.borrow().document.clone();
        let Some(document) = document else {
            return;
        };
        if editor_input::is_key_event(event) {
            if key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel) {
                ctx.set_cursor_icon(eui::CursorIcon::Default);
                self.cancel_pointer_intents(true);
                self.cancel_organization_point();
                self.cancel_organization_region(false);
                self.state.borrow_mut().organization_layout = None;
                self.gesture = None;
                self.drag = None;
                self.cancel_field();
                ctx.release_pointer();
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if matches!(self.kind, Kind::Canvas | Kind::Hierarchy)
                && !self.state.borrow().input_actions.author_shortcuts_managed
                && key_action(&self.state.borrow(), event, BlueprintKeyAction::Delete)
            {
                let mut s = self.state.borrow_mut();
                if !s.read_only
                    && !s.busy
                    && s.pending_move.is_none()
                    && s.pending_field.is_none()
                    && s.pending_wire.is_none()
                    && let (Some(context), Some(_)) = (s.context, s.selected)
                {
                    let nodes = s.selected_nodes.clone();
                    s.edits.push(BlueprintEditAction {
                        context,
                        kind: if nodes.len() == 1 {
                            BlueprintEditKind::Delete { node: nodes[0] }
                        } else {
                            BlueprintEditKind::DeleteMany { nodes }
                        },
                    });
                }
                ctx.stop_propagation();
                return;
            }
            if matches!(self.kind, Kind::Hierarchy) {
                let mut s = self.state.borrow_mut();
                let count = document.nodes.len();
                if count == 0 {
                    return;
                }
                let current = document
                    .nodes
                    .iter()
                    .position(|n| Some(n.id) == s.selected)
                    .unwrap_or(0);
                let index = if key_action(&s, event, BlueprintKeyAction::NavigateUp) {
                    current.saturating_sub(1)
                } else if key_action(&s, event, BlueprintKeyAction::NavigateDown) {
                    (current + 1).min(count - 1)
                } else if key_action(&s, event, BlueprintKeyAction::NavigateHome) {
                    0
                } else if key_action(&s, event, BlueprintKeyAction::NavigateEnd) {
                    count - 1
                } else {
                    return;
                };
                if s.selected != Some(document.nodes[index].id)
                    || s.selected_nodes.as_slice() != [document.nodes[index].id]
                {
                    s.cancel_unsubmitted_move();
                }
                s.selected = Some(document.nodes[index].id);
                s.selected_nodes = vec![document.nodes[index].id];
                s.selection_actions.clear();
                let selected = s.selected;
                s.actions.push(selected);
                s.epoch = s.epoch.wrapping_add(1);
                self.scroll = (index as f32 * 28. - (self.bounds.height() - 72.).max(0.)).max(0.);
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        if let Some(wheel) = editor_input::wheel(event) {
            self.cancel_organization_point();
            self.organization_menu.set_visible(false);
            self.state.borrow_mut().organization_menu = None;
            self.close_event_once_menu();
            if matches!(self.kind, Kind::Canvas) && self.state.borrow().suppress_wheel {
                ctx.stop_propagation();
                return;
            }
            if matches!(self.kind, Kind::Canvas) {
                self.gesture = None;
                self.drag = None;
                ctx.release_pointer();
                self.zoom_at(wheel.position, wheel.delta.y, &document);
            } else {
                self.scroll = (self.scroll - wheel.delta.y).clamp(
                    0.,
                    (document.nodes.len() as f32 * 28. - self.bounds.height() + 110.).max(0.),
                );
            }
            self.dirty = true;
            ctx.request_layout();
            ctx.stop_propagation();
            return;
        }
        let Some(pointer) = editor_input::pointer(event) else {
            return;
        };
        if matches!(self.kind, Kind::Canvas)
            && self
                .organization_region_draft
                .as_ref()
                .is_none_or(|draft| draft.submitted)
            && let Some(position) = editor_input::context_request_position(&pointer)
        {
            let (origin, scale) = self.transform(&document);
            let node = document
                .nodes
                .iter()
                .rev()
                .find(|node| {
                    crate::organization_view::node_visible(
                        &document,
                        self.state.borrow().group_scope,
                        node.id,
                    ) && contains(self.node_rect(node, origin, scale), position)
                })
                .filter(|node| {
                    self.state.borrow().debug.context.is_some()
                        || node.template == blueprint_editor::NodeTemplate::BeginPlay
                        || (node.template == blueprint_editor::NodeTemplate::GetBinding
                            && self.state.borrow().widget_reference_context
                                == self.state.borrow().context
                            && self
                                .state
                                .borrow()
                                .widget_reference_capabilities
                                .contains_key(&node.id))
                })
                .map(|node| node.id);
            if let Some(node) = node
                && self.open_event_once_menu(node, position)
            {
                ctx.request_layout();
                ctx.request_focus_for(self.event_once_menu.id());
                ctx.stop_propagation();
                return;
            }
            if self.blank_canvas_point(&document, position)
                && self
                    .state
                    .borrow()
                    .operation_reason("blueprint.node_create")
                    .is_some()
            {
                self.blocked_search_secondary = Some(position);
                self.organization_secondary_start = None;
            } else {
                self.blocked_search_secondary = None;
                self.organization_secondary_start = self
                    .state
                    .borrow()
                    .context
                    .map(|context| (position, context));
            }
        }
        if matches!(self.kind, Kind::Canvas) {
            if let Some(start) = self.blocked_search_secondary {
                if matches!(
                    pointer.phase,
                    editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave
                ) || pointer.position.distance(start) > 4.
                {
                    self.blocked_search_secondary = None;
                } else if pointer.phase == editor_input::PointerPhase::End
                    && pointer.button == eui::PointerButton::Secondary
                {
                    self.blocked_search_secondary = None;
                    self.drag = None;
                    ctx.release_pointer();
                    self.state
                        .borrow_mut()
                        .deny_operation("blueprint.node_create");
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
            }
            if self.handle_organization_region(ctx, &pointer, &document) {
                return;
            }
            if self.handle_organization_point(ctx, &pointer, &document) {
                return;
            }
            if self.organization_context_release(ctx, &pointer, &document) {
                return;
            }
            if self.handle_pointer_intents(ctx, &pointer) {
                return;
            }
            match pointer.phase {
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave => {
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    self.gesture = None;
                    self.drag = None;
                    self.clear_hover();
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
                editor_input::PointerPhase::Update => {
                    if let Some(previous) = self.drag {
                        self.drag = Some(pointer.position);
                        self.pan += pointer.position - previous;
                        self.clear_hover();
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }
                    self.drag = None;
                    if matches!(self.gesture, Some(Gesture::Node { .. })) {
                        ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
                    }
                    if let Some(gesture) = &mut self.gesture {
                        match gesture {
                            Gesture::Node {
                                start,
                                position,
                                pointer: down,
                                scale,
                                dragging,
                                value_click,
                                ..
                            } => {
                                *dragging |= (pointer.position - *down).length_squared() >= 16.;
                                if *dragging {
                                    // 移动优先于点击/编辑，即使指针回到原处。
                                    *value_click = None;
                                    self.last_value_click = None;
                                    *position = *start + (pointer.position - *down) / *scale;
                                }
                            }
                            Gesture::Wire { pointer: end, .. } => *end = pointer.position,
                            Gesture::Disconnect { .. } | Gesture::DisconnectWire { .. } => {}
                        }
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    } else if self.field.is_none() {
                        let (origin, scale) = self.transform(&document);
                        if self.gesture.is_none() {
                            self.update_organization_cursor(
                                ctx,
                                &document,
                                pointer.position,
                                origin,
                                scale,
                            );
                        }
                        if self.update_hover(&document, pointer.position, origin, scale) {
                            ctx.request_paint();
                        }
                    }
                    return;
                }
                editor_input::PointerPhase::End => {
                    if self.drag.take().is_some() {
                        ctx.release_pointer();
                        ctx.stop_propagation();
                        return;
                    }
                    if let Some(gesture) = self.gesture.take() {
                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                        self.gesture_geometry = None;
                        let context = gesture.context();
                        if self.editable(context) {
                            if let Gesture::Wire {
                                node,
                                pin,
                                origin,
                                scale,
                                ..
                            } = &gesture
                            {
                                if let Some(candidate) = self.wire_candidate(
                                    &document,
                                    *node,
                                    *pin,
                                    pointer.position,
                                    *origin,
                                    *scale,
                                ) {
                                    if !candidate.compatible
                                        && (candidate.node != *node || candidate.pin != *pin)
                                    {
                                        let mut state = self.state.borrow_mut();
                                        let text =
                                            "无法连接：请选择方向相反且类型兼容的引脚".to_string();
                                        state.operation_feedback =
                                            Some((Some(context), text.clone()));
                                        state.ui_feedback.push(text);
                                        state.epoch = state.epoch.wrapping_add(1);
                                    }
                                }
                            }
                            let kind = match gesture {
                                Gesture::Node {
                                    node,
                                    start,
                                    others,
                                    pointer: down,
                                    scale,
                                    dragging,
                                    value_click,
                                    ..
                                } => {
                                    let delta = pointer.position - down;
                                    let position = start + delta / scale;
                                    if dragging || delta.length_squared() >= 16. {
                                        self.last_value_click = None;
                                        (position != start
                                            && position.x.is_finite()
                                            && position.y.is_finite())
                                        .then(|| {
                                            node_move_kind(
                                                node,
                                                position,
                                                others
                                                    .into_iter()
                                                    .map(|(id, p)| (id, p + delta / scale))
                                                    .collect(),
                                            )
                                        })
                                    } else {
                                        if let Some(click) = value_click {
                                            if click.double_click {
                                                if let Some(target) = document.node(node)
                                                    && let Some(spec) =
                                                        BlueprintPaint::inline_value_field(target)
                                                {
                                                    self.begin_field_at(
                                                        FieldLease {
                                                            context,
                                                            node,
                                                            field: spec.field,
                                                        },
                                                        spec.value,
                                                        click.anchor,
                                                        ctx,
                                                    );
                                                }
                                            } else {
                                                self.last_value_click =
                                                    Some((node, Instant::now(), down));
                                            }
                                        }
                                        None
                                    }
                                }
                                Gesture::Wire {
                                    node,
                                    pin,
                                    origin,
                                    scale,
                                    ..
                                } => self
                                    .wire_candidate(
                                        &document,
                                        node,
                                        pin,
                                        pointer.position,
                                        origin,
                                        scale,
                                    )
                                    .filter(|candidate| candidate.compatible)
                                    .and_then(|candidate| {
                                        let other = candidate.node;
                                        let other_pin = candidate.pin;
                                        let first = document.node(node)?;
                                        let second = document.node(other)?;
                                        let a = first.pin(pin)?;
                                        let b = second.pin(other_pin)?;
                                        if node == other || a.direction == b.direction {
                                            return None;
                                        }
                                        let (from, fp, to, tp) =
                                            if a.direction == PinDirection::Output {
                                                (first, pin, second, other_pin)
                                            } else {
                                                (second, other_pin, first, pin)
                                            };
                                        if !wire_feedback::pin_types_compatible(
                                            self.state
                                                .borrow()
                                                .inspector_metadata
                                                .as_ref()
                                                .map(|metadata| metadata.definition.as_ref()),
                                            to.pin(tp)?.data_type,
                                            from.pin(fp)?.data_type,
                                        ) {
                                            return None;
                                        }
                                        self.released_fusion = Some(ReleasedFusion {
                                            context,
                                            node: other,
                                            pin: second.pin_id(other_pin)?,
                                            pointer: pointer.position,
                                            endpoint: candidate.position,
                                            origin,
                                            scale,
                                            bounds: self.bounds,
                                            elapsed: 0.,
                                            data_type: from.pin(fp)?.data_type,
                                            edge: (
                                                from.id,
                                                from.pin_id(fp)?,
                                                to.id,
                                                to.pin_id(tp)?,
                                            ),
                                            fixed: self.pin_position(first, pin, origin, scale),
                                            output_drag: a.direction == PinDirection::Output,
                                        });
                                        Some(BlueprintEditKind::Connect {
                                            from_node: from.id,
                                            from_pin: from.pin_id(fp)?,
                                            to_node: to.id,
                                            to_pin: to.pin_id(tp)?,
                                        })
                                    }),
                                Gesture::DisconnectWire { node, pin, .. } => {
                                    let (origin, scale) = self.transform(&document);
                                    (self.hit_wire(&document, pointer.position, origin, scale)
                                        == Some((node, pin)))
                                    .then(|| {
                                        document
                                            .node(node)?
                                            .pin_id(pin)
                                            .map(|pin| BlueprintEditKind::Disconnect { node, pin })
                                    })
                                    .flatten()
                                }
                                Gesture::Disconnect { node, pin, .. } => {
                                    let (origin, scale) = self.transform(&document);
                                    (self.hit_pin(&document, pointer.position, origin, scale)
                                        == Some((node, pin)))
                                    .then(|| {
                                        document
                                            .node(node)?
                                            .pin_id(pin)
                                            .map(|pin| BlueprintEditKind::Disconnect { node, pin })
                                    })
                                    .flatten()
                                }
                            };
                            if let Some(kind) = kind {
                                let mut s = self.state.borrow_mut();
                                if s.deny_operation(
                                    crate::blueprint_availability::operation_for_edit(&kind),
                                ) {
                                    ctx.release_pointer();
                                    ctx.request_paint();
                                    ctx.stop_propagation();
                                    return;
                                }
                                if let Some(pending) = PendingMove::from_kind(context, &kind) {
                                    // 没有 Update 时，End 也可以携带全部位移。
                                    self.last_value_click = None;
                                    s.pending_move = Some(pending);
                                }
                                s.stage_wire(context, &kind);
                                s.edits.push(BlueprintEditAction { context, kind });
                            }
                        }
                        self.dirty = true;
                        ctx.release_pointer();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    if self.gesture.is_none() && self.field.is_none() {
                        let (origin, scale) = self.transform(&document);
                        self.update_hover(&document, pointer.position, origin, scale);
                    }
                    return;
                }
                _ => {}
            }
        }
        if pointer.phase != editor_input::PointerPhase::Begin {
            return;
        }
        if self.organization_pointer_begin(ctx, &pointer, &document) {
            return;
        }
        self.released_fusion = None;
        self.pan_inertia.cancel();
        if matches!(self.kind, Kind::Canvas)
            && self
                .state
                .borrow()
                .operation_reason("blueprint.pin_disconnect")
                .is_none()
            && editor_input::disconnect_requested(
                self.state.borrow().input_actions.disconnect,
                self.state.borrow().input_actions.disconnect_modifiers,
                &pointer,
                self.state.borrow().input_actions.author_shortcuts_managed,
            )
        {
            let (origin, scale) = self.transform(&document);
            let context = self.state.borrow().context.filter(|c| self.editable(*c));
            if let Some(context) = context
                && let Some(geometry) = self.capture_gesture_geometry(context)
            {
                self.gesture = self
                    .hit_pin(&document, pointer.position, origin, scale)
                    .map(|(node, pin)| Gesture::Disconnect { context, node, pin })
                    .or_else(|| {
                        self.hit_wire(&document, pointer.position, origin, scale)
                            .map(|(node, pin)| Gesture::DisconnectWire { context, node, pin })
                    });
                if self.gesture.is_some() {
                    self.clear_hover();
                    self.gesture_geometry = Some(geometry);
                    let s = self.state.borrow();
                    self.gesture_selection = Some((s.selected, s.selected_nodes.clone()));
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.stop_propagation();
                    return;
                }
            }
        }
        if matches!(self.kind, Kind::Canvas) && pointer.button != eui::PointerButton::Primary {
            self.drag = Some(pointer.position);
            self.gesture = None;
            ctx.capture_pointer();
            ctx.request_focus();
            ctx.stop_propagation();
            return;
        }
        if pointer.button != eui::PointerButton::Primary {
            return;
        }
        let selection_intent = editor_input::selection_intent(&pointer);
        if matches!(self.kind, Kind::Canvas) {
            let (origin, scale) = self.transform(&document);
            let on_node = document
                .nodes
                .iter()
                .any(|node| contains(self.node_rect(node, origin, scale), pointer.position));
            if !on_node
                && self
                    .hit_pin(&document, pointer.position, origin, scale)
                    .is_none()
                && self
                    .hit_wire(&document, pointer.position, origin, scale)
                    .is_none()
            {
                self.begin_marquee(ctx, pointer.position, selection_intent, origin, scale);
                return;
            }
        }
        if matches!(self.kind, Kind::Canvas)
            && selection_intent != editor_input::SelectionIntent::Replace
        {
            let (origin, scale) = self.transform(&document);
            let target = document
                .nodes
                .iter()
                .rev()
                .find(|node| contains(self.node_rect(node, origin, scale), pointer.position))
                .map(|node| node.id);
            self.state
                .borrow_mut()
                .select_target(target, selection_intent);
            self.gesture = None;
            self.drag = None;
            ctx.request_focus();
            ctx.request_paint();
            ctx.stop_propagation();
            return;
        }
        let mut value_target = None;
        let mut value_click = None;
        let previous_value_click = self.last_value_click.take();
        if matches!(self.kind, Kind::Canvas) {
            let (origin, scale) = self.transform(&document);
            if let Some((node, value_rect)) = document
                .nodes
                .iter()
                .rev()
                .find(|node| contains(self.node_rect(node, origin, scale), pointer.position))
                .and_then(|node| {
                    BlueprintPaint::value_rect(node, self.node_position(node), origin, scale)
                        .filter(|rect| contains(*rect, pointer.position))
                        .map(|rect| (node.id, rect))
                })
            {
                value_target = Some(node);
                value_click = Some(NodeValueClick {
                    anchor: value_rect,
                    double_click: self.state.borrow().selected == Some(node)
                        && previous_value_click.is_some_and(|(last, at, point)| {
                            last == node
                                && Instant::now().duration_since(at).as_millis() <= 450
                                && point.distance(pointer.position) <= 8.
                        }),
                });
                // 选择后不能立即返回：共享节点路径须立刻捕获本次按下；只有未拖动的双次释放才激活输入。
            }
            if value_target.is_none()
                && let Some((node, pin_index)) =
                    self.hit_wire(&document, pointer.position, origin, scale)
                && let Some(pin) = document.node(node).and_then(|node| node.pin_id(pin_index))
            {
                let mut state = self.state.borrow_mut();
                state.selected_wire = Some((node, pin));
                state.selected = None;
                state.selected_nodes.clear();
                state.actions.clear();
                state.actions.push(None);
                state.selection_actions.clear();
                state.epoch = state.epoch.wrapping_add(1);
                drop(state);
                self.dirty = true;
                ctx.request_focus();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
        }
        let selected = match self.kind {
            Kind::Canvas => {
                let (origin, scale) = self.transform(&document);
                // 值区域按下属于节点按下，即使缩放后 Pin 命中半径与其重叠；不能把值拖动变成连线手势。
                let hit_pin = value_target
                    .is_none()
                    .then(|| self.hit_pin(&document, pointer.position, origin, scale))
                    .flatten();
                let selected = value_target
                    .or_else(|| hit_pin.map(|(node, _)| node))
                    .or_else(|| {
                        document
                            .nodes
                            .iter()
                            .rev()
                            .find(|node| {
                                contains(self.node_rect(node, origin, scale), pointer.position)
                            })
                            .map(|node| node.id)
                    });
                let context = {
                    let s = self.state.borrow();
                    s.context.filter(|_| {
                        !s.read_only
                            && !s.busy
                            && s.pending_move.is_none()
                            && s.pending_field.is_none()
                            && s.pending_wire.is_none()
                    })
                };
                if let Some(context) = context
                    && self.queued_drags.is_empty()
                    && let Some(geometry) = self.capture_gesture_geometry(context)
                {
                    self.gesture_geometry = Some(geometry);
                    if let Some((node, pin)) = hit_pin.filter(|_| {
                        self.state
                            .borrow()
                            .operation_reason("blueprint.pin_connect")
                            .is_none()
                    }) {
                        self.gesture = Some(Gesture::Wire {
                            context,
                            node,
                            pin,
                            pointer: pointer.position,
                            origin,
                            scale,
                        });
                    } else if let Some(node) =
                        selected.and_then(|id| document.node(id)).filter(|_| {
                            self.state
                                .borrow()
                                .operation_reason("blueprint.nodes_move")
                                .is_none()
                        })
                    {
                        self.gesture = Some(Gesture::Node {
                            context,
                            node: node.id,
                            start: node.position,
                            position: node.position,
                            others: self
                                .drag_others(node.id, &document)
                                .into_iter()
                                .map(|(id, n)| (id, n.position))
                                .collect(),
                            pointer: pointer.position,
                            origin,
                            scale,
                            dragging: false,
                            value_click,
                        });
                    }
                }
                if self.gesture.is_none()
                    && hit_pin.is_none()
                    && let Some(node) = selected.and_then(|id| document.node(id))
                {
                    self.begin_deferred_drag(node, pointer.position, origin, scale);
                }
                if self.gesture.is_some()
                    || self.deferred_drag.as_ref().is_some_and(|d| !d.released)
                {
                    self.clear_hover();
                    ctx.capture_pointer();
                    log::debug!(target: "cell_editor::blueprint_drag", "begin captured gesture: node={:?} context={:?}", selected, context);
                } else if selected.is_some() {
                    let state = self.state.borrow();
                    log::debug!(target: "cell_editor::blueprint_drag",
                        "press not armed: node={:?} busy={} readonly={} pending_move={} pending_field={} pending_wire={} command_context={:?} author_context={:?} painted_camera={:?}",
                        selected, state.busy, state.read_only, state.pending_move.is_some(),
                        state.pending_field.is_some(), state.pending_wire.is_some(), state.context,
                        state.author_context, state.painted_canvas);
                }
                selected
            }
            Kind::Hierarchy => {
                let y = pointer.position.y - self.bounds.min.y - 39. + self.scroll;
                if y < 0. {
                    return;
                }
                document.nodes.get((y / 28.) as usize).map(|n| n.id)
            }
        };
        {
            let mut s = self.state.borrow_mut();
            if matches!(self.kind, Kind::Canvas)
                && selected
                    .is_some_and(|id| s.selected_nodes.len() > 1 && s.selected_nodes.contains(&id))
            {
                s.actions.clear();
                s.selection_actions.clear();
                s.select_target(selected, editor_input::SelectionIntent::Add);
            } else {
                s.select_target(selected, editor_input::SelectionIntent::Replace);
            }
        }
        if self.gesture.is_some() {
            let s = self.state.borrow();
            self.gesture_selection = Some((s.selected, s.selected_nodes.clone()));
        }
        if matches!(self.gesture, Some(Gesture::Node { .. }))
            || self.deferred_drag.as_ref().is_some_and(|d| !d.released)
        {
            ctx.set_cursor_icon(eui::CursorIcon::Grabbing);
        }
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
    }
}

#[cfg(test)]
#[path = "blueprint_surface_tests.rs"]
mod blueprint_surface_tests;
