//! Blueprint document views emit revision-bound edit intents; ProjectSession owns edits.
#[cfg(test)]
#[path = "p1_content_qa_tests.rs"]
mod p1_content_independent_qa;
#[cfg(test)]
#[path = "p1_geometry_qa_tests.rs"]
mod p1_independent_qa;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditContext, BlueprintEditKind};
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

const WIRE_SNAP_RADIUS: f32 = crate::blueprint_paint::WireFusion::RANGE;
const MIN_CANVAS_ZOOM: f32 = 0.1;
const MAX_CANVAS_ZOOM: f32 = 8.;

#[derive(Clone, Copy)]
struct CanvasZoomRequest {
    geometry: CanvasGeometry,
    factor: f32,
}

fn disconnect_icon_rect(point: Vec2) -> Rect {
    Rect::from_min_max(point - Vec2::splat(9.), point + Vec2::splat(9.))
}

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
    epoch: u64,
    context: Option<BlueprintEditContext>,
    graph_owner: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
    author_context: Option<BlueprintEditContext>,
    inspector_metadata: Option<crate::inspector_metadata::BlueprintInspectorMetadata>,
    inspector_validation: Option<InspectorValidation>,
    inspector_metadata_epoch: u64,
    applied_receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    rejected_generation: u64,
    cleared_edits_generation: u64,
    pointer_submission_ack: Option<(BlueprintEditAction, bool)>,
    read_only: bool,
    busy: bool,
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

/// A weak memo of a completed validation, not an active author/source lease.
/// Closing the last document still releases the immutable source itself.
struct InspectorValidation {
    context: BlueprintEditContext,
    definition: std::sync::Weak<blueprint_editor::BlueprintDefinition>,
    host_specs: Vec<blueprint::HostOperationSpec>,
    bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
}

/// Read-only execution intent; it never enters the author edit queue.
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetGetterRequest {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub operation: WidgetGetterOperation,
    pub geometry: CanvasGeometry,
}

#[derive(Clone, Copy)]
struct EventOnceMenuLease {
    request: EventOnceRequest,
    geometry: CanvasGeometry,
    menu: WidgetId,
    item: eui::MenuItemId,
    get_value: Option<eui::MenuItemId>,
    get_text: Option<eui::MenuItemId>,
}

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

#[derive(Clone)]
pub struct BlueprintInspectorSnapshot {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub fields: Vec<blueprint_editor::inspector_schema::FieldSpec>,
    pub pending: Option<(Field, String)>,
    pub editable: bool,
    /// Opaque, revision/graph/node-bound selector keys. Values stay typed until Command planning.
    pub choices: Vec<(Field, Vec<BlueprintInspectorChoice>)>,
}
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

/// Frozen presentation only. The gesture/capture and author graph are independent.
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

/// A static canvas slice captured while one node is represented by a Draft.
/// It contains no author data and is discarded whenever its presentation basis changes.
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct WireCandidate {
    node: NodeId,
    pin: usize,
    position: Vec2,
    distance: f32,
    compatible: bool,
}
impl State {
    /// Selection owns an unsubmitted gesture, not an already accepted command.
    /// Keep accepted presentation until author delivery or terminal rejection.
    fn cancel_unsubmitted_move(&mut self) {
        let Some(pending) = self
            .pending_move
            .as_ref()
            .filter(|pending| !pending.accepted)
        else {
            return;
        };
        // A cancelled preview must not leave its action queued for later dispatch.
        // Other action kinds and other identities are not cancelled here.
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
            self.pending_field = None;
            self.cancel_unsubmitted_move();
            self.field_select = None;
            self.selected = primary;
            self.selected_nodes = nodes.clone();
            self.epoch = self.epoch.wrapping_add(1);
        }
        if intent == editor_input::SelectionIntent::Replace {
            // A later replacement supersedes earlier modifier clicks in this input batch.
            self.selection_actions.clear();
            // Only the final replacement belongs to this frame's presentation. Replaying
            // an earlier selection would invalidate a newer, already captured drag.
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
                        && !matches!(
                            field.field,
                            Field::Title | Field::Enabled | Field::X | Field::Y
                        )
                {
                    field.editor = FieldEditorKind::ReadOnly;
                }
                field
            })
            .collect()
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlueprintInputActions {
    /// The application owns author shortcuts; standalone view fixtures retain their local route.
    pub author_shortcuts_managed: bool,
    pub disconnect: bool,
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
#[derive(Clone, Default)]
pub struct BlueprintViews {
    state: Rc<RefCell<State>>,
}
impl BlueprintViews {
    // Only a retained BlueprintDocument delegates its projection lifetime to
    // its actual canvases. General sidebar-only consumers keep explicit ownership.
    pub(crate) fn bind_document_lifetime(&self) {
        self.state.borrow_mut().document_lifetime = true;
    }

    /// Bind a host-authorized debug source independently of author permissions.
    pub fn set_debug_context(&self, context: Option<BlueprintDebugContext>) {
        self.state.borrow_mut().debug.set_context(context);
    }

    pub fn debug_context(&self) -> Option<BlueprintDebugContext> {
        self.state.borrow().debug.context
    }

    /// Actual retained canvas ID, also available on a read-only pinned view.
    pub fn debug_canvas_widget(&self) -> Option<WidgetId> {
        self.state.borrow().debug_canvas
    }

    /// Canonical author IDs only; collapsed-group boundary visuals have no entry.
    pub fn debug_node_ids(&self) -> Vec<NodeId> {
        self.state.borrow().debug.nodes.iter().copied().collect()
    }

    pub fn set_debug_markers(&self, markers: Vec<BlueprintBreakpointMarker>) {
        self.state.borrow_mut().debug.set_markers(markers);
    }

    pub fn take_debug_request(&self) -> Option<BlueprintDebugRequest> {
        self.state.borrow_mut().debug.take_request()
    }

    /// The Host's unified Input router must first establish canvas focus.
    /// This queues an intent and never changes author or breakpoint authority.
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

    /// Read-only counters for frontend QA; author revisions never come from these values.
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
    /// The retained canvas belonging to these views; never creates a second canvas.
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
    /// Retire unconfirmed pointer/inline buffers when the Host switches the editing face.
    /// Released actions and pending submissions remain owned by their original dispatch.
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
                        || (view.field.is_some() && !view.field_submitted);
                    view.close_event_once_menu();
                    view.cancel_organization_point();
                    view.cancel_organization_region(false);
                    view.state.borrow_mut().organization_layout = None;
                    view.state.borrow_mut().cancel_organization_properties();
                    view.cancel_pointer_intents(false);
                    view.gesture = None;
                    view.drag = None;
                    if !view.field_submitted {
                        view.field_input.retire_edit_session(true);
                        view.cancel_field();
                    }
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
                    let text = view
                        .field
                        .filter(|_| !view.field_submitted)
                        .is_some_and(|field| {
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
            scene.with_widget_mut(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<View>()
                    && !matches!(view.kind, Kind::Canvas)
                {
                    view.rebind(self.state.clone());
                }
            });
        }
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("BlueprintCanvas", Kind::Canvas),
            ("BlueprintHierarchy", Kind::Hierarchy),
            ("BlueprintInspector", Kind::Inspector),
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
    /// Synchronize transient selection after binding the current author snapshot.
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

    /// Identity-only Inspector admission; no field values or choice payloads
    /// are constructed. Multi-selection is not represented as its primary node.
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

    pub fn inspector_snapshot(&self) -> Option<BlueprintInspectorSnapshot> {
        let s = self.state.borrow();
        let context = s.context?;
        let node = s.selected?;
        let author = s.document.as_ref()?.node(node)?;
        Some(BlueprintInspectorSnapshot {
            context,
            node,
            fields: s.inspector_fields(author),
            choices: s
                .inspector_fields(author)
                .iter()
                .map(|field| (field.field, s.inspector_choices(author, field.field)))
                .collect(),
            pending: s
                .pending_field
                .as_ref()
                .filter(|pending| pending.lease.node == node)
                .map(|pending| (pending.lease.field, pending.value.clone())),
            editable: s.author_context == Some(context)
                && !s.read_only
                && !s.busy
                && s.pending_field.is_none()
                && s.pending_wire.is_none()
                && s.pending_move.is_none(),
        })
    }

    /// Immutable declarations supplied by an authorized owner read. Delayed
    /// metadata for a different revision/graph cannot become current choices.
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
        // Reuse a completed validation only for the identical immutable
        // declaration allocation and exact owner/spec/binding scope. The Host
        // still supplies a newly authorized context for the current root.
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
        let next_epoch = state
            .inspector_metadata_epoch
            .checked_add(1)
            .ok_or_else(|| "属性选项租约已耗尽".to_owned())?;
        state.inspector_metadata = metadata;
        state.inspector_metadata_epoch = next_epoch;
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    /// Selectors map an opaque key to a typed value from the current authorized declarations.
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
        let specifications = s.inspector_fields(author);
        let Some(specification) = specifications.iter().find(|spec| spec.field == field) else {
            return Ok(false);
        };
        // A missing declaration catalog projects a reference field as read-only,
        // but does not turn its typed identity into an editable UUID string.
        // Reject that unsupported input shape before the presentation gate.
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
            .is_some_and(|current| current == kind);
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

    /// Read-only bounded candidate and actual declaration authority for a local
    /// structured Draft. This never changes the author graph or grants a Source.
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
    /// The one existing revision-bound field queue also carries structured values.
    /// Some returns the normalized expected value; None means no write was admitted.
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
            || state.read_only
            || state.busy
            || state.pending_field.is_some()
            || state.pending_wire.is_some()
            || state.pending_move.is_some()
        {
            return Ok(None);
        }
        let author = state
            .document
            .as_ref()
            .and_then(|d| d.node(node))
            .ok_or("节点已失效")?;
        if !state
            .inspector_fields(author)
            .iter()
            .any(|spec| spec.field == field && spec.editor == FieldEditorKind::AuthorValue)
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

    /// Read-only author projection used to enable a library field's reset control.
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

    /// Reset enters the same semantic SetProperty queue as a confirmed text edit.
    /// No document or local history is mutated by the Inspector button.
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
        let fields = state.inspector_fields(author);
        let Some(spec) = fields
            .iter()
            .find(|spec| spec.field == field && spec.editor != FieldEditorKind::ReadOnly)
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
    /// A bounded, read-only admission check for the current painted canvas.
    /// Missing geometry, an unsupported ancestry or a retired index blocks
    /// automation rather than falling back to a whole-scene search.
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
    /// Activate the same title field used by the Inspector, without a synthetic key event.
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
                    Some(view.activate_field(lease, title.clone(), Some(inline)))
                })
                .flatten();
            if let Some(focus) = focus {
                scene.request_focus(focus);
                return true;
            }
        }
        false
    }
    /// Bind the revision carried by this graph, not a newer command context.
    /// The document host must use this for authoritative Blueprint snapshots.
    pub fn sync_author_snapshot(
        &self,
        document: Arc<BlueprintEditor>,
        context: BlueprintEditContext,
        selected: Option<NodeId>,
        status: String,
    ) {
        // Author caches have a sole mutable display owner. The Project source
        // remains immutable and is identified only by a weak source memo here.
        // Cold install/graph switching explicitly copies the projected graph;
        // accepted geometry uses apply_author_geometry_receipt below instead.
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
        // A new authoritative graph replaces the preview atomically. Busy/context-only
        // changes cannot retire it; only graph delivery or a correlated rejection can.
        if s.pending_wire
            .as_ref()
            .is_some_and(|p| p.context != context)
        {
            s.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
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

    /// Patch only this view's disposable cache. An old immutable display lease
    /// prevents mutation and requests a separate cold projection; no whole graph
    /// is cloned to make a hot patch appear successful.
    pub fn apply_author_geometry_receipt(
        &self,
        receipt: &crate::geometry_receipt::BlueprintGeometryReceipt,
        source: &Arc<BlueprintEditor>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        if state.context != Some(receipt.after) {
            return false;
        }
        // Undo can reuse an author revision. Check the complete k-sized after
        // image against the actual current source before memoizing its identity.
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
        state.document = Some(display);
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
        let graph = Arc::make_mut(&mut display);
        for patch in &receipt.nodes {
            patch.apply(graph.node_mut(patch.id).expect("checked node"));
        }
        state.document = Some(display);
        state.author_source = Some(Arc::downgrade(source));
        state.author_cursor = Some(receipt.to);
        state.author_root = Some(receipt.root);
        state.author_context = Some(receipt.after);
        state.geometry = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    /// Call on terminal rejection/failure, including an unchanged author revision.
    /// Successful completion is retired by sync_author_snapshot when its graph arrives.
    pub fn reject_submitted_move(&self) {
        let mut s = self.state.borrow_mut();
        s.rejected_generation = s.rejected_generation.wrapping_add(1);
        s.epoch = s.epoch.wrapping_add(1);
        if s.pending_wire.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_field.take().is_some() {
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
    /// Submission acknowledgement is separate from both busy state and graph delivery.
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
        if s.pending_field
            .as_ref()
            .is_some_and(|p| p.lease.context == action.context && p.kind == action.kind)
        {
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
    pub fn set_edit_context(
        &self,
        context: Option<BlueprintEditContext>,
        read_only: bool,
        busy: bool,
    ) {
        let mut s = self.state.borrow_mut();
        if context.is_some_and(|next| s.graph_owner.is_some_and(|old| next.view_key() != old)) {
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
        // Busy and a temporarily unavailable command context invalidate input leases,
        // not the presentation of our already submitted edit. Inactive document hosts
        // explicitly pass read_only; a different identity always retires the overlay.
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
            s.clear_queued_edits();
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
    /// Host resolves visibility and overlay routing before supplying the pointer.
    pub fn update_disconnect_cursor(&self, point: Option<Vec2>) -> Option<eui::CursorIcon> {
        let mut s = self.state.borrow_mut();
        let before = s.disconnect_cursor;
        s.disconnect_cursor = point.filter(|_| {
            s.input_actions.disconnect && s.context.is_some() && !s.read_only && !s.busy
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
    /// Actual logical-pixel scale of the last presented canvas: 1 is 100% (1:1).
    /// Fit may publish less than 10% for a large graph. A queued request is not yet
    /// presented; use `requested_zoom_factor` when observing that handoff.
    pub fn zoom_factor(&self) -> f32 {
        self.state
            .borrow()
            .painted_canvas
            .map_or(1., |geometry| geometry.scale)
    }

    /// Pending view intent, projected by Host invalidation or the next input/frame.
    pub fn requested_zoom_factor(&self) -> Option<f32> {
        self.state
            .borrow()
            .requested_zoom
            .map(|request| request.factor)
    }

    /// Queue an absolute 10%..800% view scale around this canvas's center.
    /// Returns false for invalid input, an unavailable canvas or no effective change.
    /// The Host follows an accepted request with `invalidate_changed_views` so the
    /// retained scene observes it. No author data, history or write permission is used.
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

    /// Relative zoom composes with a queued request and shares the absolute limits.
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
                        // The Host may render immediately after handling an action,
                        // before another input/update pass. Project the queued view
                        // intent now so that paint cannot clean its epoch unapplied.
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
    /// Reveal an existing node by moving only this document's transient camera.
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
                    // A failed target/atlas must not leave old nodes inside the grid
                    // beneath the next frame's CPU fallback.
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
        std::mem::take(&mut self.state.borrow_mut().edits)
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
    /// Live names/readiness are a projection; authored titles and binding identities stay intact.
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
    /// The Host calls this when hiding the logic surface, without altering author state.
    pub fn retire_event_once_menu(&self) {
        let mut state = self.state.borrow_mut();
        let debug_menu = state.debug_menu.take().is_some();
        if state.event_once_menu.take().is_some() || debug_menu {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    /// Selection widgets express a device-independent choice; translate it through
    /// the same revision-bound edit intent used by text fields.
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
#[derive(Clone, Copy, Debug, PartialEq)]
struct PaintedCanvas {
    context: Option<BlueprintEditContext>,
    widget: WidgetId,
    bounds: Rect,
    origin: Vec2,
    scale: f32,
}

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
/// Released feedback is presentation only; it never owns or repeats a Command.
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

/// A value click is decided on release so a quick second press can still become a drag.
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
#[derive(Clone, Copy)]
struct FieldLease {
    context: BlueprintEditContext,
    node: NodeId,
    field: Field,
}

pub(crate) fn field_choice_options(field: Field) -> Vec<eui::SelectOption> {
    match field {
        Field::PrintColor => vec![
            eui::SelectOption::new("cyan", "青色"),
            eui::SelectOption::new("yellow", "黄色"),
            eui::SelectOption::new("red", "红色"),
            eui::SelectOption::new("white", "白色"),
        ],
        _ => Vec::new(),
    }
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
    Inspector,
}
struct View {
    organization_properties_controls: Option<OrganizationPropertiesControls>,
    organization_controls: OrganizationControls,
    organization_menu: eui::ContextMenu,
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
    field_submitted: bool,
    field_inline: Option<Rect>,
    field_selection: Vec<NodeId>,
    field_error: Option<String>,
    last_value_click: Option<(NodeId, Instant, Vec2)>,
    hovered_node: Option<NodeId>,
    hovered_value: Option<NodeId>,
    hovered_pin: Option<(NodeId, usize)>,
    hovered_wire: Option<(NodeId, usize)>,
    canvas_cache: RefCell<CanvasPaintCache>,
    pan_cache: RefCell<crate::blueprint_pan_cache::PanCache>,
    wire_hit_cache: RefCell<wire_hit_cache::WireHitCache>,
    pan_gpu: RefCell<crate::blueprint_pan_gpu::PanGpu>,
    cache_presented: Cell<bool>,
    gpu_presented: Cell<bool>,
}
// Sidebar observers may outlive their author tab. Only actual canvases own a
// retained graph projection; multiple split canvases share that ownership.
impl Drop for View {
    fn drop(&mut self) {
        let mut state = self.state.borrow_mut();
        state.view_ids.retain(|id| *id != self.id);
        if !state.canvas_ids.remove(&self.id) {
            return;
        }
        if state.canvas_ids.is_empty() && state.document_lifetime {
            // This state contains presentation data and unsent UI intents only.
            // ProjectSession retains and consumes every dispatched author receipt.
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
            field_submitted: false,
            field_inline: None,
            field_selection: Vec::new(),
            field_error: None,
            last_value_click: None,
            hovered_node: None,
            hovered_value: None,
            hovered_pin: None,
            hovered_wire: None,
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
    fn editable(&self, context: BlueprintEditContext) -> bool {
        let s = self.state.borrow();
        s.context == Some(context)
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
        self.field_submitted = false;
        self.field_input.set_read_only(false);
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
        // A publication retires the author's geometry lease before the next paint.
        // The screen-space camera is still valid: do not confuse that lease handoff
        // with an actual pan/resize. The original author context is checked above.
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
    /// Bind a new gesture to the delivered author and the camera actually on screen.
    /// A same-document receipt can arrive immediately before Down, with no paint in
    /// between. Never fabricate a camera from provisional layout or an unseen owner.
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
        // A command context alone is not evidence that its author graph arrived.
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
        self.retire_stale_organization_point();
        self.retire_stale_organization_region();
        self.sync_organization_controls();
        if self.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.reconcile_pointer_intents();
        let keep_submitted_field = self.reconcile_submitted_field();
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
        if !keep_submitted_field
            && self.field.is_some_and(|f| {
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
            })
        {
            self.cancel_field();
        }
    }
    fn event_once_menu_valid(&self) -> bool {
        let state = self.state.borrow();
        if let Some(lease) = state.debug_menu {
            // A combined menu expires as one lease, including its author items.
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
        // Fresh IDs retire delayed actions from a previous opening, even on the same node.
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
        let size = self.event_once_menu.preferred_size();
        let menu_origin = Vec2::new(
            position
                .x
                .min(self.bounds.max.x - size.x)
                .max(self.bounds.min.x),
            position
                .y
                .min(self.bounds.max.y - size.y)
                .max(self.bounds.min.y),
        );
        self.event_once_menu.layout(menu_origin, size);
        self.event_once_menu.set_visible(true);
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
            // Canvas values can be only a few pixels wide after zooming out. Keep the
            // editor at a stable screen-space size and anchor it over the displayed value.
            let kind = self.field_kind(field).unwrap_or(FieldEditorKind::Text);
            let width = match kind {
                FieldEditorKind::Text => 260_f32,
                FieldEditorKind::NumericList | FieldEditorKind::Color => 240_f32,
                FieldEditorKind::Integer
                | FieldEditorKind::Decimal
                | FieldEditorKind::Choice
                | FieldEditorKind::Boolean
                | FieldEditorKind::Reference
                | FieldEditorKind::ReadOnly
                | FieldEditorKind::AuthorValue => 184_f32,
            }
            .min((self.bounds.width() - 32.).max(80.));
            let height = 32.;
            let center = (anchor.min + anchor.max) * 0.5;
            let mut min = Vec2::new(center.x - width * 0.5, center.y - height * 0.5);
            let min_x = self.bounds.min.x + 16.;
            let min_y = self.bounds.min.y + 34.;
            let max_x = (self.bounds.max.x - width - 16.).max(min_x);
            let max_y = (self.bounds.max.y - height - 34.).max(min_y);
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
        let field = self.field;
        let row = field.and_then(|field| {
            let s = self.state.borrow();
            fields(s.document.as_ref()?.node(field.node)?)
                .iter()
                .position(|spec| spec.field == field.field)
        });
        if let Some(row) = row {
            let size = Vec2::new((self.bounds.width() - 104.).max(0.), 26.);
            self.field_input.style_mut().min_size = size;
            self.field_input.layout(
                self.bounds.min + Vec2::new(92., 76. + row as f32 * 32. - self.scroll),
                size,
            );
            self.field_select.set_available_bounds(self.bounds);
            self.field_select.layout(
                self.bounds.min + Vec2::new(92., 76. + row as f32 * 32. - self.scroll),
                Vec2::new((self.bounds.width() - 104.).max(0.), 26.),
            );
            self.field_checkbox.layout(
                self.bounds.min + Vec2::new(92., 76. + row as f32 * 32. - self.scroll),
                Vec2::new((self.bounds.width() - 104.).max(0.), 26.),
            );
        } else {
            self.field_input.layout(self.bounds.min, Vec2::ZERO);
            self.field_select.layout(self.bounds.min, Vec2::ZERO);
            self.field_checkbox.layout(self.bounds.min, Vec2::ZERO);
        }
    }
    fn begin_field_at(
        &mut self,
        lease: FieldLease,
        value: String,
        inline: Option<Rect>,
        ctx: &mut EventContext<'_>,
    ) {
        let focus = self.activate_field(lease, value, inline);
        ctx.request_layout();
        ctx.request_focus_for(focus);
    }
    fn activate_field(
        &mut self,
        lease: FieldLease,
        value: String,
        inline: Option<Rect>,
    ) -> WidgetId {
        self.cancel_field();
        self.clear_hover();
        self.field = Some(lease);
        self.field_selection = self.state.borrow().selected_nodes.clone();
        self.field_inline = inline;
        self.field_error = None;
        self.field_input.clear_error();
        let label = self
            .field_kind(lease)
            .map(field_editor_label)
            .unwrap_or("值");
        self.field_input.set_placeholder(format!("输入{label}"));
        if self.field_uses_select(lease) {
            self.field_select
                .set_option_items(field_choice_options(lease.field));
            let normalized = (lease.field == Field::PrintColor).then(|| value.to_ascii_lowercase());
            self.field_select
                .set_value(Some(normalized.as_deref().unwrap_or(&value)));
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
        // Enter repeats and blur cannot resubmit an in-flight command.
        if self.field_submitted {
            return true;
        }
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
        match result {
            Ok((kind, unchanged)) => {
                if !unchanged {
                    self.state.borrow_mut().queue_field(
                        field,
                        self.field_input.text().to_owned(),
                        kind,
                    );
                }
                if matches!(self.kind, Kind::Inspector) {
                    self.field_submitted = !unchanged;
                    self.field_input.set_read_only(!unchanged);
                } else {
                    // Canvas editors remain popovers; the shared feedback survives closing them.
                    self.cancel_field();
                }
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
        // Only the final paint commits an auto-fit basis. Provisional measurement
        // rectangles never replace the previously presented camera or geometry lease.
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
        // Do not rebuild all hit curves on every node-drag frame. Active gestures
        // retain their own target; warm the stationary author projection only.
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

    /// Freeze only the current selection; never consult a later selection to move nodes.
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
        let pin = self.hit_pin(document, point, origin, scale);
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
        // Selected nodes paint their bright perimeter and external glow in the
        // node pass, before their own Pins. Do not add a second global border
        // here: it would break the document's node z-order.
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
        document.nodes[index + 1..]
            .iter()
            .any(|front| rects_overlap(pin_bounds, self.node_rect(front, origin, scale)))
    }

    fn draw_hovered_pin(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        if let Some((node, pin)) = self.hovered_pin
            && let Some(node) = document.node(node)
        {
            let center = self.pin_position(node, pin, origin, scale);
            renderer.draw_circle(
                center,
                (9. * scale).max(7.),
                Some(Color32::from_rgba_unmultiplied(117, 198, 246, 28)),
                Some(stroke(
                    Color32::from_rgba_unmultiplied(190, 228, 252, 230),
                    1.4,
                )),
            );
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
        document.nodes.iter().rev().find_map(|node| {
            (0..node.pin_count())
                .find(|pin| {
                    let scope = self.state.borrow().group_scope;
                    let visible = crate::organization_view::node_visible(document, scope, node.id)
                        || crate::organization_view::projected_pin(
                            document, scope, node.id, *pin, origin, scale,
                        )
                        .is_some();
                    visible
                        && (self.pin_position(node, *pin, origin, scale) - point).length_squared()
                            <= 12_f32.powi(2)
                })
                .map(|pin| (node.id, pin))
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
        // The captured disconnect still needs its original target for release validation.
        // Submitted deletions, unlike press drafts, must no longer be clickable.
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
        // `zoom` is relative to the cached auto-fit basis. Limit actual scale so
        // 100% remains 1:1 even when auto-fit used a much smaller base scale.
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
        // A temporary unavailable author context must not reset a busy camera.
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
        // Wire width and feathering can enter the viewport before its center line.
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
        moving: Option<NodeId>,
        include_moving: bool,
        skip: Option<ReleasedFusion>,
    ) {
        let (origin, scale) = transform;
        let nodes: std::collections::BTreeMap<_, _> =
            document.nodes.iter().map(|n| (n.id, n)).collect();
        let group_positions = self.organization_group_positions(document);
        let group_sizes = self.organization_group_size_preview();
        for connection in presented_edges(document, self.wire_preview(document)) {
            if skip.is_some_and(|effect| effect.matches_edge(document, &connection)) {
                continue;
            }
            let incident = moving
                .is_some_and(|node| connection.from_node == node || connection.to_node == node);
            if moving.is_some() && incident != include_moving {
                continue;
            }
            let (Some(from), Some(to)) = (
                nodes.get(&connection.from_node).copied(),
                nodes.get(&connection.to_node).copied(),
            ) else {
                continue;
            };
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
                BlueprintPaint::draw_routed_wire(
                    renderer,
                    start,
                    end,
                    connection.data_type,
                    route,
                    (origin, scale),
                    false,
                );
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
        // Compute incidence once, not once per node in this dynamic pass.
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
                Some(moving),
                false,
                None,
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
            Some(moving),
            true,
            None,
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
                    Kind::Inspector => {
                        if s.selected != Some(n.id) {
                            continue;
                        }
                        (p + Vec2::new(14., 48.), 16.)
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
    /// Fixed screen-space chrome is not part of the zoomable graph camera.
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
            // Leave enough graph-space room to start a marquee above the first
            // node, without entering a real toolbar child at either tested zoom.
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
        // Only render acknowledges the epoch it actually painted. A delayed
        // author receipt must survive cleanup of an earlier Web frame.
    }
    fn needs_frame(&self) -> bool {
        self.released_fusion.is_some()
            || (matches!(self.kind, Kind::Canvas)
                && self
                    .state
                    .borrow()
                    .requested_zoom
                    .is_some_and(|request| request.geometry.widget == self.id))
    }
    fn update_frame(&mut self, delta: f32, theme: eui::MotionTheme) -> eui::WidgetUpdate {
        self.sync_organization_controls();
        if self.event_once_menu.is_visible() && !self.event_once_menu_valid() {
            self.close_event_once_menu();
        }
        self.apply_requested_zoom();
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
        eui::WidgetUpdate::default()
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
                    Kind::Inspector => "Blueprint 属性",
                }
                .into(),
            ),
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
                Kind::Inspector => {
                    if let Some(n) = s.selected.and_then(|id| d.node(id)) {
                        text(r, p + Vec2::new(38., 48.), &n.title, 13.);
                    } else {
                        text(r, p + Vec2::new(16., 50.), "选择节点查看属性", 13.);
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
                            // Epoch requests repaint; immutable geometry depends on the
                            // author Arc, selection, zoom, atlas and wire projection only.
                            0,
                            selection,
                            scale,
                            self.wire_preview(d),
                        )
                    {
                        self.cache_presented.set(true);
                        if self
                            .pan_gpu
                            .borrow()
                            .ready_for(self.pan_cache.borrow().mesh())
                        {
                            // The host paints this immutable mesh into the existing grid
                            // target before composing the Workbench. No moving vertices.
                            self.gpu_presented.set(true);
                        } else {
                            // Headless paint and the first GPU frame retain the CPU path.
                            if r.draw_mesh_translated_clipped(
                                self.pan_cache.borrow().mesh(),
                                self.bounds,
                                origin,
                            )
                            .is_err()
                            {
                                self.cache_presented.set(false);
                                self.draw_connections(r, d, (origin, scale), None, true, None);
                                self.draw_nodes(r, d, selection, origin, scale, 0..d.nodes.len());
                            }
                        }
                    } else {
                        self.draw_connections(r, d, (origin, scale), None, true, release);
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
                    // Dynamic debug paint never enters NodeSlice or the pan/move mesh.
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
                        // The preview always ends at the pointer, even during fusion.
                        let (from, to) = if definition.direction == PinDirection::Output {
                            (fixed, *pointer)
                        } else {
                            (*pointer, fixed)
                        };
                        BlueprintPaint::draw_wire_at_scale(
                            r,
                            from,
                            to,
                            definition.data_type,
                            0.9,
                            scale,
                        );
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
                    self.draw_hovered_pin(r, d, origin, scale);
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
        r.pop_clip();
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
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
            ctx.release_pointer();
        }
        let was_gesture = self.gesture.is_some();
        self.cancel_stale();
        // Properties are a local Draft. Child controls keep their event path;
        // backdrop gestures cannot submit unrelated author commands.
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
                if !self.field_submitted {
                    self.validate_field_draft();
                }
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
            // A field is an active child. Moving focus from the canvas to that
            // child also sends an Out event to this composite; the child's own
            // handler owns cancellation when focus later leaves the field.
            if self.field.is_some()
                || self.event_once_menu.is_visible()
                || self.organization_menu.is_visible()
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
            if matches!(self.kind, Kind::Inspector)
                && key_action(&self.state.borrow(), event, BlueprintKeyAction::Confirm)
            {
                if let Some(title) = self.state.borrow().inspector_title_widget {
                    ctx.request_focus_for(title);
                }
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
                let count = if matches!(self.kind, Kind::Inspector) {
                    self.state
                        .borrow()
                        .selected
                        .and_then(|id| document.node(id))
                        .map_or(0, |n| fields(n).len())
                } else {
                    document.nodes.len()
                };
                let row = if matches!(self.kind, Kind::Inspector) {
                    32.
                } else {
                    28.
                };
                self.scroll = (self.scroll - wheel.delta.y).clamp(
                    0.,
                    (count as f32 * row - self.bounds.height() + 110.).max(0.),
                );
                self.arrange_field();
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
            self.organization_secondary_start = self
                .state
                .borrow()
                .context
                .map(|context| (position, context));
        }
        if matches!(self.kind, Kind::Inspector) {
            return;
        }
        if matches!(self.kind, Kind::Canvas) {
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
                                    // Movement wins over click/edit, even if the pointer returns.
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
                                                let field = document.node(node).and_then(|node| {
                                                    fields(node)
                                                        .into_iter()
                                                        .find(|spec| spec.field == Field::Value)
                                                });
                                                if let Some(spec) = field {
                                                    self.begin_field_at(
                                                        FieldLease {
                                                            context,
                                                            node,
                                                            field: spec.field,
                                                        },
                                                        spec.value,
                                                        Some(click.anchor),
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
                                if let Some(pending) = PendingMove::from_kind(context, &kind) {
                                    // End can carry the whole displacement without an Update.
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
            && editor_input::disconnect_requested(
                self.state.borrow().input_actions.disconnect,
                &pointer,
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
                // Do not return after selection: the shared node path captures this
                // press immediately. Only a non-dragging double release activates input.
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
                // A value press is a node press, even when zoom makes the Pin hit
                // radius overlap it. Do not turn a value drag into a wire gesture.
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
                    if let Some((node, pin)) = hit_pin {
                        self.gesture = Some(Gesture::Wire {
                            context,
                            node,
                            pin,
                            pointer: pointer.position,
                            origin,
                            scale,
                        });
                    } else if let Some(node) = selected.and_then(|id| document.node(id)) {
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
            Kind::Inspector => return,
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
mod debug_projection_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    fn fixture() -> (BlueprintViews, View, NodeId, BlueprintDebugContext) {
        let mut document = BlueprintEditor::new();
        let node = document.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(80., 100.));
        let views = BlueprintViews::new();
        views.sync(Some(Arc::new(document)), Some(node), String::new());
        views.set_edit_context(None, true, false);
        let context = BlueprintDebugContext {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
            source: None,
            session_generation: 4,
            config_generation: 7,
        };
        views.set_debug_context(Some(context));
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.layout(Vec2::ZERO, Vec2::new(800., 600.));
        (views, view, node, context)
    }

    fn choose(views: &BlueprintViews, lease: DebugMenuLease, item: eui::MenuItemId) {
        let mut action = UiAction::new(lease.menu, UiActionKind::SelectionChanged);
        action.value = UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(item)),
        };
        views.handle_action(&action);
    }

    #[test]
    fn readonly_canvas_enqueues_without_author_context_or_geometry() {
        let (views, mut view, node, context) = fixture();
        assert_eq!(views.debug_canvas_widget(), Some(view.id));
        assert!(views.canvas_geometry().is_none());
        assert!(views.request_toggle_selected_breakpoint());
        assert_eq!(
            views.take_debug_request(),
            Some(BlueprintDebugRequest {
                context,
                node,
                action: BlueprintDebugAction::Toggle,
            })
        );
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_menu.unwrap();
        assert!(lease.valid(&views.state.borrow()));
        choose(&views, lease, lease.toggle_or_remove);
        assert_eq!(
            views.take_debug_request().unwrap().action,
            BlueprintDebugAction::Toggle
        );
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn stale_menu_and_missing_nodes_cannot_enqueue() {
        let (views, mut view, node, context) = fixture();
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_menu.unwrap();
        views.set_debug_context(Some(BlueprintDebugContext {
            config_generation: context.config_generation + 1,
            ..context
        }));
        choose(&views, lease, lease.toggle_or_remove);
        assert!(views.take_debug_request().is_none());
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_menu.unwrap();
        views.sync(
            Some(Arc::new(BlueprintEditor::new())),
            Some(node),
            String::new(),
        );
        choose(&views, lease, lease.toggle_or_remove);
        assert!(views.take_debug_request().is_none());
        assert!(!views.request_toggle_selected_breakpoint());
        assert!(!view.open_event_once_menu(SystemIdGenerator.generate(), Vec2::ZERO));
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn cursor_only_marker_is_not_a_disabled_breakpoint_and_preserves_author_epoch() {
        let (views, mut view, node, _) = fixture();
        let epoch = views.state.borrow().epoch;
        let marker = BlueprintBreakpointMarker {
            node,
            configured: false,
            enabled: false,
            bound: false,
            current: true,
        };
        views.set_debug_markers(vec![marker]);
        let debug_epoch = views.state.borrow().debug.epoch;
        views.set_debug_markers(vec![marker]);
        assert_eq!(views.state.borrow().debug.epoch, debug_epoch);
        assert_eq!(views.state.borrow().epoch, epoch);
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_menu.unwrap();
        assert!(!lease.remove);
        assert!(lease.enabled.is_none());
        views.set_debug_markers(vec![BlueprintBreakpointMarker {
            configured: true,
            ..marker
        }]);
        assert!(!view.event_once_menu_valid());
        assert!(view.open_event_once_menu(node, Vec2::new(200., 200.)));
        let lease = views.state.borrow().debug_menu.unwrap();
        assert!(lease.remove);
        let (item, enabled) = lease.enabled.unwrap();
        assert!(enabled);
        choose(&views, lease, item);
        assert_eq!(
            views.take_debug_request().unwrap().action,
            BlueprintDebugAction::SetEnabled(true)
        );
    }

    #[test]
    fn focus_node_centers_below_fixed_canvas_toolbar() {
        let (views, view, node, _) = fixture();
        let id = view.id;
        let mut scene = eui::UiScene::new(view);
        scene.update(Vec2::new(800., 600.), Default::default());
        assert!(views.focus_node(&mut scene, node));
        scene
            .with_widget(id, |widget| {
                let view = widget.as_any().downcast_ref::<View>().unwrap();
                let state = view.state.borrow();
                let document = state.document.as_ref().unwrap();
                let (origin, scale) = view.transform(document);
                let rect = view.node_rect(document.node(node).unwrap(), origin, scale);
                let top = view.bounds.min.y + view.canvas_toolbar_offset().y;
                let expected = (top + view.bounds.max.y) * 0.5;
                assert!(((rect.min.y + rect.max.y) * 0.5 - expected).abs() < 0.01);
                assert!(
                    rect.min.y >= top,
                    "focused node header must not hide behind the toolbar"
                );
            })
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::PointerEventKind;
    #[test]
    fn late_author_epoch_after_paint_survives_mark_clean_without_layout() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        // A Web delivery can land after CPU painting but before its completion
        // is consumed. Cleaning that older frame must not acknowledge new work.
        views.state.borrow_mut().epoch += 1;
        scene.root_mut().mark_clean();
        assert_eq!(scene.root().invalidation(), eui::WidgetInvalidation::Paint);
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        scene.root_mut().mark_clean();
        assert_eq!(scene.root().invalidation(), eui::WidgetInvalidation::Clean);
    }

    #[test]
    fn run_gate_observes_inline_text_and_ime_without_treating_focus_or_pending_as_drafts() {
        let (views, mut scene, graph, node, _) = editable_fixture(Kind::Canvas);
        let context = views.state.borrow().context.unwrap();
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.field = Some(FieldLease {
                context,
                node,
                field: Field::Title,
            });
            view.field_input
                .set_text(graph.node(node).unwrap().title.clone());
            view.field_input.set_enabled(true);
            view.field_submitted = false;
        }
        assert!(!views.has_unconfirmed_draft(&scene));
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.field_input.update_interaction(eui::EventState {
                focus: true,
                text_edit: Some(eui::TextEditState {
                    preedit: Some("拼音".into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        assert!(views.has_unconfirmed_draft(&scene));
        assert!(views.cancel_input_drafts(&mut scene));
        assert!(!views.has_unconfirmed_draft(&scene));
        assert!(views.take_edit_actions().is_empty());
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.field = Some(FieldLease {
                context,
                node,
                field: Field::Title,
            });
            view.field_input.set_text("Changed");
            view.field_submitted = false;
        }
        assert!(views.has_unconfirmed_draft(&scene));
        {
            let view = scene
                .root_mut()
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap();
            view.field_submitted = true;
        }
        assert!(!views.has_unconfirmed_draft(&scene));
        views.cancel_input_drafts(&mut scene);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .field_submitted,
            "submitted/unknown presentation is preserved for its receipt"
        );
    }
    fn graph_target(byte: u8) -> blueprint_editor::GraphTarget {
        blueprint_editor::GraphTarget::Definition {
            definition: blueprint_editor::DefinitionId::from_bytes([77; 16]).unwrap(),
            graph: blueprint_editor::GraphId::from_bytes([byte; 16]).unwrap(),
        }
    }
    #[test]
    fn graph_identity_switch_retires_submitted_overlays_zoom_and_old_receipts() {
        let (views, mut scene, graph, node, second) = editable_fixture(Kind::Canvas);
        let mut a = views.state.borrow().context.unwrap();
        a.graph = graph_target(11);
        views.set_edit_context(Some(a), false, false);
        views.sync_author_snapshot(graph.clone(), a, Some(node), "a".into());
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let old_geometry = views.canvas_geometry().unwrap();
        assert!(views.set_zoom_factor(2.));
        let move_kind = BlueprintEditKind::Move {
            node,
            position: Vec2::new(50., 50.),
        };
        let field_kind = parse_field(graph.node(node).unwrap(), Field::Title, "draft").unwrap();
        {
            let mut state = views.state.borrow_mut();
            state.pending_move = PendingMove::from_kind(a, &move_kind);
            state.pending_move.as_mut().unwrap().accepted = true;
            state.pending_field = Some(PendingField {
                lease: FieldLease {
                    context: a,
                    node,
                    field: Field::Title,
                },
                kind: field_kind,
                value: "draft".into(),
                accepted: true,
            });
            let output = graph.node(node).unwrap().pin_id(0).unwrap();
            let input = graph.node(second).unwrap().pin_id(0).unwrap();
            state.pending_wire = Some(PendingWire {
                context: a,
                kind: BlueprintEditKind::Connect {
                    from_node: node,
                    from_pin: output,
                    to_node: second,
                    to_pin: input,
                },
                accepted: true,
            });
        }
        let b = BlueprintEditContext {
            graph: graph_target(12),
            ..a
        };
        // Busy may temporarily hide the command context, and delivery can precede it.
        views.set_edit_context(None, false, true);
        views.sync_author_snapshot(graph.clone(), b, Some(node), "b".into());
        views.set_edit_context(Some(b), false, false);
        views.move_submission_result(
            &BlueprintEditAction {
                context: a,
                kind: move_kind,
            },
            true,
        );
        views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
            before: a,
            after: BlueprintEditContext {
                document_revision: a.document_revision + 1,
                ..a
            },
        }));
        assert!(views.state.borrow().applied_receipt.is_none());
        assert!(views.state.borrow().pending_move.is_none());
        assert!(views.state.borrow().pending_field.is_none());
        assert!(views.state.borrow().pending_wire.is_none());
        assert!(views.state.borrow().pointer_submission_ack.is_none());
        assert!(views.state.borrow().requested_zoom.is_none());
        assert!(views.state.borrow().painted_canvas.is_none());
        assert_eq!(views.state.borrow().author_context, Some(b));
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        assert_ne!(
            views.canvas_geometry().unwrap().context,
            old_geometry.context
        );
        assert_eq!(graph.node(node).unwrap().position, Vec2::new(40., 40.));
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn graph_identity_switch_cancels_pointer_and_restores_independent_navigation() {
        let (views, mut scene, graph, node, _) = editable_fixture(Kind::Canvas);
        let mut a = views.state.borrow().context.unwrap();
        a.graph = graph_target(13);
        views.set_edit_context(Some(a), false, false);
        views.sync_author_snapshot(graph.clone(), a, Some(node), "a".into());
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.pan = Vec2::new(25., 18.);
            view.zoom = 1.7;
            view.publish_geometry();
        });
        let geometry = views.canvas_geometry().unwrap();
        let down = geometry.origin
            + (graph.node(node).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, down, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            down + Vec2::splat(20.),
            PointerEventKind::Move,
            false,
        );
        let b = BlueprintEditContext {
            graph: graph_target(14),
            ..a
        };
        views.set_edit_context(Some(b), false, false);
        views.sync_author_snapshot(graph.clone(), b, Some(node), "b".into());
        pointer_event(
            &mut scene,
            down + Vec2::splat(30.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!((view.pan, view.zoom), (Vec2::ZERO, 1.));
        assert!(view.gesture.is_none());
        views.set_edit_context(Some(a), false, false);
        views.sync_author_snapshot(graph, a, Some(node), "a".into());
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!((view.pan, view.zoom), (Vec2::new(25., 18.), 1.7));
    }
    #[test]
    fn wire_culling_includes_the_visible_feather_at_viewport_edges() {
        let mut view = View::new(Kind::Canvas, Default::default());
        view.bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        assert!(view.wire_visible(Vec2::new(20., -2.), Vec2::new(80., -2.)));
        assert!(!view.wire_visible(Vec2::new(20., -4.), Vec2::new(80., -4.)));
    }

    #[test]
    fn later_node_body_occludes_lower_pin_in_dynamic_overlay() {
        let mut graph = BlueprintEditor::new();
        let lower = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let lower_node = graph.node(lower).unwrap().clone();
        let pin_bounds =
            BlueprintPaint::pin_screen_bounds(&lower_node, lower_node.position, 0, Vec2::ZERO, 1.0)
                .unwrap();
        let upper = graph.add_node(
            blueprint_editor::NodeTemplate::Float,
            pin_bounds.min - Vec2::splat(4.0),
        );
        let view = View::new(Kind::Canvas, Rc::new(RefCell::new(State::default())));
        assert!(view.pin_is_covered_by_later_node(
            &graph,
            0,
            &lower_node,
            lower_node.position,
            0,
            (Vec2::ZERO, 1.0)
        ));

        graph.node_mut(upper).unwrap().position = pin_bounds.max + Vec2::splat(40.0);
        assert!(!view.pin_is_covered_by_later_node(
            &graph,
            0,
            &lower_node,
            lower_node.position,
            0,
            (Vec2::ZERO, 1.0)
        ));
    }
    fn edit_context() -> BlueprintEditContext {
        use cell_id::IdGeneratorExt;
        BlueprintEditContext {
            graph: crate::test_support::current_graph(&BlueprintEditor::new()),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        }
    }
    fn editable_fixture(
        kind: Kind,
    ) -> (
        BlueprintViews,
        eui::UiScene,
        Arc<BlueprintEditor>,
        NodeId,
        NodeId,
    ) {
        let mut graph = BlueprintEditor::new();
        let first = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
        let second = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(first), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(kind, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        (views, scene, graph, first, second)
    }
    fn pointer_event(scene: &mut eui::UiScene, position: Vec2, kind: PointerEventKind, alt: bool) {
        scene.update_with_event(
            Vec2::new(800., 600.),
            eui::UiInput::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind,
                button: eui::PointerButton::Primary,
                position,
                pressed: !matches!(kind, PointerEventKind::Up | PointerEventKind::Cancel),
                modifiers: input::UiModifiers {
                    alt,
                    ..Default::default()
                },
            }),
        );
    }
    fn key_event(scene: &mut eui::UiScene, key: eui::UiKey) {
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
    }
    #[test]
    fn canvas_modifier_selection_is_transient_and_managed_delete_does_not_double_dispatch() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let click = |scene: &mut eui::UiScene, node: NodeId, modifiers: input::UiModifiers| {
            let point = geometry.origin
                + (graph.node(node).unwrap().position + Vec2::new(60., 14.)) * geometry.scale;
            for kind in [PointerEventKind::Down, PointerEventKind::Up] {
                scene.update_with_event(
                    Vec2::new(800., 600.),
                    Default::default(),
                    UiEventKind::Pointer(eui::PointerEvent {
                        kind,
                        button: eui::PointerButton::Primary,
                        position: point,
                        pressed: kind == PointerEventKind::Down,
                        modifiers,
                    }),
                );
            }
        };
        click(
            &mut scene,
            second,
            input::UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        let selected = views.take_selection_actions();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].0.len(), 2);
        assert!(selected[0].0.contains(&first) && selected[0].0.contains(&second));
        assert_eq!(selected[0].1, Some(second));
        assert!(views.take_actions().is_empty());
        assert!(views.take_edit_actions().is_empty());
        // Control remains a disconnect gesture on a Pin/wire; a node body toggles selection.
        click(
            &mut scene,
            second,
            input::UiModifiers {
                control: true,
                ..Default::default()
            },
        );
        assert_eq!(
            views.take_selection_actions(),
            vec![(vec![first], Some(first))]
        );
        click(
            &mut scene,
            second,
            input::UiModifiers {
                command: true,
                ..Default::default()
            },
        );
        assert_eq!(views.take_selection_actions()[0].0.len(), 2);
        views.set_input_actions(BlueprintInputActions {
            author_shortcuts_managed: true,
            delete: true,
            ..Default::default()
        });
        key_event(&mut scene, eui::UiKey::Delete);
        assert!(views.take_edit_actions().is_empty());
        views.set_input_actions(BlueprintInputActions {
            delete: true,
            ..Default::default()
        });
        key_event(&mut scene, eui::UiKey::Delete);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(&actions[0].kind, BlueprintEditKind::DeleteMany { nodes } if nodes.len() == 2)
        );
        assert_eq!(graph.nodes.len(), 2);
    }

    #[test]
    fn canvas_rename_uses_inline_field_and_selection_change_cancels_draft() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        assert!(views.begin_rename(&mut scene));
        scene.update(Vec2::new(800., 600.), Default::default());
        assert!(views.has_active_interaction(&scene));
        scene.with_widget_mut(scene.root().id(), |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            assert_eq!(view.field.unwrap().field, Field::Title);
            view.field_input.set_text("Renamed node");
        });
        key_event(&mut scene, eui::UiKey::Enter);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        assert!(
            matches!(&edits[0].kind, BlueprintEditKind::SetProperty { node, name, value: cell_semantics::SemanticValue::Text(value) }
            if *node == first && name == "blueprint.title" && value == "Renamed node")
        );
        assert_eq!(graph.node(first).unwrap().title, "浮点常量");
        // A dispatched field is not a fresh author baseline. Acknowledge the first
        // rename before starting a second, just as the real document host does.
        assert!(!views.begin_rename(&mut scene));
        views.move_submission_result(&edits[0], true);
        let mut context = edits[0].context;
        context.project_revision =
            cell_project::ProjectRevision::new(context.project_revision.value() + 1);
        context.document_revision += 1;
        let mut confirmed = (*graph).clone();
        confirmed.node_mut(first).unwrap().title = "Renamed node".into();
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(
            Arc::new(confirmed),
            context,
            Some(first),
            "confirmed".into(),
        );
        views.invalidate_changed_views(&mut scene);
        assert!(views.begin_rename(&mut scene));
        scene.update(Vec2::new(800., 600.), Default::default());
        views.set_selections(&[first, second], Some(first));
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(views.take_edit_actions().is_empty());
        assert!(!views.has_active_interaction(&scene));
    }

    #[test]
    fn secondary_selection_change_cancels_a_node_draft_without_a_command() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(60., 14.)) * geometry.scale;
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            start + Vec2::new(30., 20.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.has_active_interaction(&scene));
        views.set_selections(&[first, second], Some(first));
        pointer_event(
            &mut scene,
            start + Vec2::new(30., 20.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(!views.has_active_interaction(&scene));
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
    }
    #[test]
    fn released_wire_and_ball_share_one_endpoint_before_and_after_author_snapshot() {
        for reverse in [false, true] {
            let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
            let g = views.canvas_geometry().unwrap();
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let from = view.pin_position(graph.node(first).unwrap(), 0, g.origin, g.scale);
            let to = view.pin_position(graph.node(second).unwrap(), 0, g.origin, g.scale);
            let (fixed, destination) = if reverse { (to, from) } else { (from, to) };
            let pointer = destination + Vec2::new(20., 0.);
            pointer_event(&mut scene, fixed, PointerEventKind::Down, false);
            pointer_event(&mut scene, pointer, PointerEventKind::Move, false);
            pointer_event(&mut scene, pointer, PointerEventKind::Up, false);
            assert_eq!(views.take_edit_actions().len(), 1);
            let mut font = eui::FontAtlas::default();
            for published in [false, true] {
                if published {
                    let mut connected = (*graph).clone();
                    connected.connect(first, 0, second, 0).unwrap();
                    let mut context = g.context;
                    context.document_revision += 1;
                    views.set_edit_context(Some(context), false, false);
                    views.sync_author_snapshot(
                        Arc::new(connected),
                        context,
                        Some(first),
                        "connected".into(),
                    );
                }
                for elapsed in [0., 0.11, ReleasedFusion::MERGE] {
                    scene.with_widget_mut(g.widget, |w| {
                        w.as_any_mut()
                            .downcast_mut::<View>()
                            .unwrap()
                            .released_fusion
                            .as_mut()
                            .unwrap()
                            .elapsed = elapsed;
                    });
                    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
                    let effect = view.released_fusion.unwrap();
                    assert!(view.released_fusion_valid(effect));
                    let (start, end) = effect.wire_ends();
                    assert_eq!(if reverse { start } else { end }, effect.position());
                    if elapsed == 0. {
                        assert_eq!(effect.position(), pointer);
                    }
                    if elapsed == ReleasedFusion::MERGE {
                        assert_eq!(effect.position(), destination);
                    }
                    let mut r = Renderer::new(&mut font, None);
                    view.render(&mut r);
                    let actual = r.into_mesh();
                    let expected = |font: &mut eui::FontAtlas, a, b| {
                        let mut r = Renderer::new(font, None);
                        r.push_clip(g.bounds);
                        BlueprintPaint::draw_wire(&mut r, a, b, effect.data_type, 1.);
                        r.into_mesh()
                    };
                    let animated = expected(&mut font, start, end);
                    let count = actual
                        .vertices
                        .windows(animated.vertices.len())
                        .filter(|v| *v == animated.vertices.as_slice())
                        .count();
                    assert_eq!(count, 1, "exactly one animated wire even after publishing");
                    if elapsed < ReleasedFusion::MERGE {
                        let final_wire = expected(&mut font, from, to);
                        assert!(
                            !actual
                                .vertices
                                .windows(final_wire.vertices.len())
                                .any(|v| v == final_wire.vertices.as_slice()),
                            "no prematurely landed wire may be painted"
                        );
                    }
                }
            }
            assert!(views.take_edit_actions().is_empty());
        }
    }

    #[test]
    fn disconnect_wire_preserves_sibling_and_modifier_cursor_resets() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let mut connected = (*graph).clone();
        connected.connect(first, 0, second, 0).unwrap();
        connected.connect(first, 0, second, 1).unwrap();
        let graph = Arc::new(connected);
        views.sync(Some(graph.clone()), Some(first), "branches".into());
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let g = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(graph.node(first).unwrap(), 0, g.origin, g.scale);
        let end = view.pin_position(graph.node(second).unwrap(), 0, g.origin, g.scale);
        let curve = BlueprintPaint::wire_points(start, end);
        let point = curve[curve.len() / 2];
        assert_eq!(
            view.hit_wire(&graph, point, g.origin, g.scale),
            Some((second, 0))
        );
        views.set_input_actions(BlueprintInputActions {
            disconnect: true,
            ..Default::default()
        });
        assert_eq!(
            views.update_disconnect_cursor(Some(point)),
            Some(eui::CursorIcon::Hidden)
        );
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Disconnect {node,pin}
            if node==second && pin==graph.node(second).unwrap().pin_id(0).unwrap())
        );
        let mut result = (*graph).clone();
        result.disconnect_pin(second, 0).unwrap();
        assert_eq!(result.connections.len(), 1);
        assert_eq!(result.connections[0].to_pin, 1);
        // Complete the first command before beginning another captured edit. Its
        // submitted tombstone now deliberately blocks a second unconfirmed command.
        views.move_submission_result(&actions[0], true);
        let confirmed = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(
                actions[0].context.project_revision.value() + 1,
            ),
            document_revision: actions[0].context.document_revision + 1,
            ..actions[0].context
        };
        views.set_edit_context(Some(confirmed), false, false);
        views.sync_author_snapshot(
            Arc::new(result),
            confirmed,
            Some(first),
            "confirmed cut".into(),
        );
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        // An output Pin click still means break all connections attached to that Pin.
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(&mut scene, start, PointerEventKind::Up, false);
        assert!(
            matches!(views.take_edit_actions()[0].kind,BlueprintEditKind::Disconnect {node,..} if node==first)
        );
        views.set_input_actions(Default::default());
        assert_eq!(
            views.update_disconnect_cursor(Some(point)),
            Some(eui::CursorIcon::Default)
        );
        assert_eq!(views.update_disconnect_cursor(Some(point)), None);
    }

    #[test]
    fn released_move_survives_old_snapshots_busy_and_context_gap_until_new_graph() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        views.move_submission_result(&action, true);
        for context in [Some(action.context), None, Some(action.context)] {
            views.set_edit_context(context, false, true);
            for _ in 0..3 {
                views.sync_author_snapshot(
                    Arc::new(graph.as_ref().clone()),
                    action.context,
                    Some(first),
                    "busy".into(),
                );
                views.invalidate_changed_views(&mut scene);
                assert_presented_position(&scene, &graph, first, position);
                assert!(views.take_edit_actions().is_empty());
            }
        }
        // Busy ending does not prove that the asynchronous author query has arrived.
        views.set_edit_context(Some(action.context), false, false);
        assert_presented_position(&scene, &graph, first, position);
        let mut next = action.context;
        next.document_revision += 1;
        next.project_revision = cell_project::ProjectRevision::new(2);
        views.set_edit_context(Some(next), false, false);
        views.sync_author_snapshot(graph.clone(), action.context, Some(first), "old".into());
        assert_presented_position(&scene, &graph, first, position);
        let mut committed = graph.as_ref().clone();
        assert!(committed.move_node(first, position));
        let committed = Arc::new(committed);
        views.sync_author_snapshot(committed.clone(), next, Some(first), "applied".into());
        assert!(views.state.borrow().pending_move.is_none());
        assert_presented_position(&scene, &committed, first, position);
        // Undo publishes a new revision containing the original coordinates.
        next.document_revision += 1;
        next.project_revision = cell_project::ProjectRevision::new(3);
        views.set_edit_context(Some(next), false, false);
        views.sync_author_snapshot(graph.clone(), next, Some(first), "undo".into());
        assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        assert!(views.take_edit_actions().is_empty());
    }

    fn release_move(
        views: &BlueprintViews,
        scene: &mut eui::UiScene,
        graph: &BlueprintEditor,
        node: NodeId,
    ) -> BlueprintEditAction {
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(node).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        let original = graph.node(node).unwrap().position;
        pointer_event(scene, start, PointerEventKind::Down, false);
        pointer_event(
            scene,
            start + Vec2::new(20., 10.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        let end = start + Vec2::new(60., 30.);
        pointer_event(scene, end, PointerEventKind::Up, false);
        let mut actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        let action = actions.remove(0);
        let final_position = original + (end - start) / geometry.scale;
        assert!(
            matches!(action.kind, BlueprintEditKind::Move { node: id, position }
            if id == node && position == final_position)
        );
        assert_presented_position(scene, graph, node, final_position);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(view.gesture.is_none());
        assert!(view.gesture_geometry.is_none());
        assert!(view.drag.is_none());
        assert_eq!(graph.node(node).unwrap().position, original);
        pointer_event(scene, end, PointerEventKind::Up, false);
        assert!(views.take_edit_actions().is_empty());
        action
    }

    fn assert_presented_position(
        scene: &eui::UiScene,
        graph: &BlueprintEditor,
        node: NodeId,
        expected: Vec2,
    ) {
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!(view.node_position(graph.node(node).unwrap()), expected);
    }

    #[test]
    fn terminal_failure_with_unchanged_revision_retires_without_resurrection() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        views.move_submission_result(&action, true);
        views.set_edit_context(None, false, true);
        views.reject_submitted_move();
        views.set_edit_context(Some(action.context), false, false);
        for _ in 0..3 {
            views.sync_author_snapshot(graph.clone(), action.context, Some(first), "failed".into());
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        }
        assert!(views.state.borrow().pending_move.is_none());
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn immediate_rejection_is_matched_to_the_submitted_move() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        let other = BlueprintEditAction {
            context: action.context,
            kind: BlueprintEditKind::Move {
                node: second,
                position: Vec2::ZERO,
            },
        };
        views.move_submission_result(&other, false);
        assert!(views.state.borrow().pending_move.is_some());
        views.move_submission_result(&action, false);
        assert!(views.state.borrow().pending_move.is_none());
        assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
    }

    #[test]
    fn pending_move_retires_on_selection_identity_and_readonly_changes() {
        for change in 0..4 {
            let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
            let action = release_move(&views, &mut scene, &graph, first);
            let mut context = action.context;
            match change {
                0 => views.sync(Some(graph.clone()), Some(second), "selection".into()),
                1 => {
                    context.asset = edit_context().asset;
                    views.set_edit_context(Some(context), false, true);
                }
                2 => {
                    context.project = edit_context().project;
                    views.set_edit_context(Some(context), false, true);
                }
                _ => views.set_edit_context(Some(context), true, true),
            }
            assert!(views.state.borrow().pending_move.is_none());
            views.set_edit_context(Some(action.context), false, false);
            views.sync_author_snapshot(graph.clone(), action.context, Some(first), "return".into());
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
            assert!(views.take_edit_actions().is_empty());
        }
    }

    #[test]
    fn connected_wire_endpoint_and_node_rect_follow_frozen_release_position() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let context = views.state.borrow().context.unwrap();
        let mut connected = graph.as_ref().clone();
        connected.connect(first, 0, second, 0).unwrap();
        let graph = Arc::new(connected);
        views.sync_author_snapshot(graph.clone(), context, Some(first), "connected".into());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let action = release_move(&views, &mut scene, &graph, first);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        views.move_submission_result(&action, true);
        views.set_edit_context(None, false, true);
        views.invalidate_changed_views(&mut scene);
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let connection = &graph.connections[0];
        let (origin, scale) = view.transform(&graph);
        let from = graph.node(connection.from_node).unwrap();
        let to = graph.node(connection.to_node).unwrap();
        assert_eq!(
            view.node_rect(from, origin, scale).min,
            origin + position * scale
        );
        assert_eq!(
            view.pin_position(from, connection.from_pin, origin, scale),
            BlueprintPaint::pin_screen_position(from, position, connection.from_pin, origin, scale)
                .unwrap(),
        );
        assert_eq!(
            view.pin_position(to, connection.to_pin, origin, scale),
            BlueprintPaint::pin_screen_position(to, to.position, connection.to_pin, origin, scale)
                .unwrap(),
        );
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
    }

    #[test]
    fn queued_move_invalidation_and_accepted_move_author_input_gate() {
        for change in 0..4 {
            let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
            let geometry = views.canvas_geometry().unwrap();
            let start = geometry.origin
                + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
            pointer_event(&mut scene, start, PointerEventKind::Down, false);
            pointer_event(
                &mut scene,
                start + Vec2::new(60., 30.),
                PointerEventKind::Up,
                false,
            );
            let action = {
                let s = views.state.borrow();
                assert_eq!(s.edits.len(), 1);
                assert!(!s.pending_move.as_ref().unwrap().accepted);
                s.edits[0].clone()
            };
            let mut next = action.context;
            next.document_revision += 1;
            match change {
                0 => views.set_edit_context(None, false, true),
                1 => views.set_edit_context(Some(action.context), false, true),
                2 => views.set_edit_context(Some(next), false, false),
                _ => views.set_edit_context(Some(action.context), true, false),
            }
            assert!(views.take_edit_actions().is_empty());
            assert!(views.state.borrow().pending_move.is_none());
            // An acknowledgement arriving after queue invalidation cannot resurrect it.
            views.move_submission_result(&action, true);
            views.set_edit_context(Some(action.context), false, false);
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        }

        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let action = release_move(&views, &mut scene, &graph, first);
        views.move_submission_result(&action, true);
        views.set_edit_context(None, false, true);
        views.set_edit_context(Some(action.context), false, false);
        assert!(views.state.borrow().pending_move.as_ref().unwrap().accepted);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        view.publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.origin + (position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .gesture
                .is_none()
        );
        pointer_event(
            &mut scene,
            point + Vec2::new(40., 20.),
            PointerEventKind::Up,
            false,
        );
        key_event(&mut scene, eui::UiKey::Delete);
        assert!(views.take_edit_actions().is_empty());
        // The next pointer preview is allowed; its author write still waits for the receipt.
        assert_presented_position(
            &scene,
            &graph,
            first,
            position + Vec2::new(40., 20.) / geometry.scale,
        );
        assert_eq!(
            views.state.borrow().pending_move.as_ref().unwrap().position,
            position
        );
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));

        let mut inspector = eui::UiScene::new(View::new(Kind::Inspector, views.state.clone()));
        inspector.update(Vec2::new(800., 600.), Default::default());
        pointer_event(
            &mut inspector,
            Vec2::new(120., 86.),
            PointerEventKind::Down,
            false,
        );
        assert!(
            inspector
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .field
                .is_none()
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(views.state.borrow().pending_move.as_ref().unwrap().accepted);
    }

    #[test]
    fn cancelled_drag_and_click_never_create_pending_presentation_or_command() {
        for cancel in [true, false] {
            let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
            let geometry = views.canvas_geometry().unwrap();
            let start = geometry.origin
                + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
            pointer_event(&mut scene, start, PointerEventKind::Down, false);
            if cancel {
                pointer_event(
                    &mut scene,
                    start + Vec2::new(50., 30.),
                    PointerEventKind::Move,
                    false,
                );
                pointer_event(&mut scene, start, PointerEventKind::Cancel, false);
            }
            pointer_event(&mut scene, start, PointerEventKind::Up, false);
            assert!(views.state.borrow().pending_move.is_none());
            assert!(views.take_edit_actions().is_empty());
            assert_presented_position(&scene, &graph, first, graph.node(first).unwrap().position);
        }
    }

    #[test]
    fn node_drag_emits_only_at_release_and_cancel_restores_snapshot() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            start + Vec2::new(42., 16.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_ne!(
            view.node_position(graph.node(first).unwrap()),
            graph.node(first).unwrap().position
        );
        assert_eq!(
            view.canvas_cache.borrow().rebuilds,
            1,
            "the ordinary UI drag path must capture the static canvas once"
        );
        pointer_event(
            &mut scene,
            start + Vec2::new(42., 16.),
            PointerEventKind::Up,
            false,
        );
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Move { node, position } if node == first && (position - (Vec2::new(40.,40.) + Vec2::new(42.,16.) / geometry.scale)).length() < 0.01)
        );
        views.move_submission_result(&actions[0], false);
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            start + Vec2::new(90., 0.),
            PointerEventKind::Move,
            false,
        );
        key_event(&mut scene, eui::UiKey::Escape);
        pointer_event(
            &mut scene,
            start + Vec2::new(90., 0.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_position(graph.node(first).unwrap()),
            Vec2::new(40., 40.)
        );
    }

    #[test]
    fn dense_node_drag_reuses_static_wires_and_node_meshes() {
        let mut graph = BlueprintEditor::new();
        let mut first = None;
        for index in 0..96 {
            let row = index / 12;
            let column = index % 12;
            let source = graph.add_node(
                blueprint_editor::NodeTemplate::Float,
                Vec2::new(column as f32 * 280., row as f32 * 180.),
            );
            let target = graph.add_node(
                blueprint_editor::NodeTemplate::Add,
                Vec2::new(column as f32 * 280. + 150., row as f32 * 180. + 42.),
            );
            graph.connect(source, 0, target, 0).unwrap();
            first.get_or_insert(source);
        }
        let first = first.unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(first), "dense".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(1280., 860.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let start = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        scene.with_widget_mut(geometry.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.gesture = Some(Gesture::Node {
                context: geometry.context,
                node: first,
                start: graph.node(first).unwrap().position,
                position: graph.node(first).unwrap().position + Vec2::new(24., 12.),
                others: Default::default(),
                pointer: start,
                origin: geometry.origin,
                scale: geometry.scale,
                dragging: false,
                value_click: None,
            });
            view.gesture_geometry = Some(geometry);
            view.dirty = true;
        });
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        scene.root().render(&mut renderer);
        let first_cache = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .canvas_cache
            .borrow();
        assert_eq!(first_cache.rebuilds, 1);
        assert!(!first_cache.static_wires.is_empty());
        assert!(!first_cache.nodes_after_moving.is_empty());
        drop(first_cache);
        for delta in [
            Vec2::new(42., 20.),
            Vec2::new(60., 28.),
            Vec2::new(78., 36.),
        ] {
            scene.with_widget_mut(geometry.widget, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let Some(Gesture::Node { position, .. }) = &mut view.gesture else {
                    panic!("node Draft must remain active");
                };
                *position = graph.node(first).unwrap().position + delta / geometry.scale;
                view.dirty = true;
            });
            let mut renderer = Renderer::new(&mut font, None);
            scene.root().render(&mut renderer);
        }
        let cache = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .canvas_cache
            .borrow();
        assert_eq!(
            cache.rebuilds, 1,
            "static graph must not repaint per drag update"
        );
        assert!(
            cache.hits >= 3,
            "later drag frames must replay cached mesh slices"
        );
        assert!(
            views.take_edit_actions().is_empty(),
            "Draft moves do not write author data"
        );
    }
    #[test]
    fn committed_positions_keep_the_drop_transform_and_zero_bounds_are_not_targets() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let before = views.canvas_geometry().unwrap();
        let mut committed = graph.as_ref().clone();
        committed.move_node(first, Vec2::new(-900., 1200.));
        views.sync(Some(Arc::new(committed)), Some(first), "committed".into());
        let mut context = before.context;
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        views.invalidate_changed_views(&mut scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        eui::UiRuntime::new(scene).render(Vec2::new(800., 600.));
        let after = views.canvas_geometry().unwrap();
        assert_eq!((after.origin, after.scale), (before.origin, before.scale));
        assert_ne!(after.context, before.context);
        let point = after.origin + Vec2::new(100., 100.) * after.scale;
        assert_eq!(
            views.canvas_hit(point).unwrap().screen_to_document(point),
            Some(Vec2::new(100., 100.))
        );
        let zero = CanvasGeometry {
            bounds: Rect::from_min_max(point, point),
            ..after
        };
        assert!(zero.screen_to_document(point).is_none());
    }
    #[test]
    fn deletion_is_an_intent_and_inspector_old_revision_cannot_submit() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let p = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, p, PointerEventKind::Down, false);
        pointer_event(&mut scene, p, PointerEventKind::Up, false);
        key_event(&mut scene, eui::UiKey::Delete);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        assert!(matches!(edits[0].kind,BlueprintEditKind::Delete { node } if node==first));
        assert!(graph.node(first).is_some());
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Inspector);
        pointer_event(
            &mut scene,
            Vec2::new(120., 86.),
            PointerEventKind::Down,
            false,
        );
        let mut context = views.state.borrow().context.unwrap();
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn provisional_layout_preserves_lease_and_drag_but_presented_resize_cancels() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let original = views.canvas_geometry().unwrap();
        let point = original.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * original.scale;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        scene.with_widget_mut(original.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
            let _measurement_transform = view.transform(&graph);
            assert_eq!(views.canvas_geometry(), Some(original));
            assert!(view.gesture.is_some());
            view.arrange_in_slot(original.bounds);
            view.publish_geometry(); // Same call used at the start of the final paint.
        });
        assert_eq!(views.canvas_geometry(), Some(original));
        pointer_event(
            &mut scene,
            point + Vec2::new(30., 20.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        pointer_event(
            &mut scene,
            point + Vec2::new(30., 20.),
            PointerEventKind::Up,
            false,
        );
        assert!(
            matches!(views.take_edit_actions().as_slice(), [BlueprintEditAction { kind: BlueprintEditKind::Move { node, .. }, .. }] if *node==first)
        );
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        scene.with_widget_mut(original.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.arrange_in_slot(Rect::from_min_max(
                original.bounds.min,
                original.bounds.max - Vec2::new(90., 0.),
            ));
            view.publish_geometry();
        });
        assert_ne!(views.canvas_geometry().unwrap().lease, original.lease);
        pointer_event(
            &mut scene,
            point + Vec2::new(30., 20.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .gesture
                .is_none()
        );
    }
    #[test]
    fn semantic_navigation_anchors_zoom_preserves_document_and_suppresses_duplicate_wheel() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        let anchor = geometry.screen_to_document(point).unwrap();
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert!(views.navigate_canvas(&mut scene, point, Vec2::ZERO, 1.25, true));
        let transform = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .transform(&graph)
        };
        let (origin, scale) = transform(&scene);
        assert!((origin + anchor * scale - point).length() < 0.001);
        assert!((scale / geometry.scale - 1.25).abs() < 0.001);
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., 120.),
            }),
        );
        assert_eq!(transform(&scene), (origin, scale));
        pointer_event(
            &mut scene,
            point + Vec2::new(80., 0.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        views.begin_navigation_frame();
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., 120.),
            }),
        );
        assert!(
            transform(&scene).1 > scale,
            "standalone EUI wheel fallback remains available next frame"
        );
    }
    fn present_zoom(views: &BlueprintViews, scene: &mut eui::UiScene) {
        views.invalidate_changed_views(scene);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
    }

    #[test]
    fn titlebar_zoom_absolute_scale_reaches_one_to_one_after_large_graph_fit() {
        let (views, mut scene, original, first, second) = editable_fixture(Kind::Canvas);
        let mut large = (*original).clone();
        assert!(large.move_node(second, Vec2::new(20000., 10000.)));
        let large = Arc::new(large);
        let context = views.state.borrow().context.unwrap();
        views.sync_author_snapshot(large.clone(), context, Some(first), String::new());
        let display = views.state.borrow().document.clone().unwrap();
        assert!(!Arc::ptr_eq(&display, &large));
        views.fit_canvas(&mut scene);
        present_zoom(&views, &mut scene);
        let fitted = views.canvas_geometry().unwrap();
        assert!(fitted.scale < MIN_CANVAS_ZOOM, "fit may show less than 10%");
        assert!(!views.zoom_by(1.));
        let center = (fitted.bounds.min + fitted.bounds.max) * 0.5;
        assert!(views.navigate_canvas(&mut scene, center, Vec2::new(18., -6.), 1., true));
        present_zoom(&views, &mut scene);
        let before = views.canvas_geometry().unwrap();
        assert_eq!(
            before.scale, fitted.scale,
            "pan does not clamp a fitted view's scale"
        );
        assert_eq!(views.zoom_factor(), before.scale);
        let center = (before.bounds.min + before.bounds.max) * 0.5;
        let anchor = before.screen_to_document(center).unwrap();
        assert!(views.set_zoom_factor(1.));
        assert_eq!(views.requested_zoom_factor(), Some(1.));
        assert_eq!(
            views.zoom_factor(),
            before.scale,
            "pending intent is not yet painted"
        );
        present_zoom(&views, &mut scene);
        let after = views.canvas_geometry().unwrap();
        assert!((views.zoom_factor() - 1.).abs() < 0.0001);
        assert!((after.origin + anchor * after.scale - center).length() < 0.01);
        assert_eq!(views.requested_zoom_factor(), None);
        assert!(Arc::ptr_eq(
            views.state.borrow().document.as_ref().unwrap(),
            &display
        ));
        assert_eq!(views.state.borrow().context, Some(context));
        assert_eq!(
            large.node(first).unwrap().position,
            original.node(first).unwrap().position
        );
        assert_eq!(
            large.node(second).unwrap().position,
            Vec2::new(20000., 10000.)
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(views.take_selection_actions().is_empty());
        views.fit_canvas(&mut scene);
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - before.scale).abs() < 0.0001);
    }

    #[test]
    fn titlebar_zoom_limits_invalid_values_and_composes_requests_without_author_edits() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        assert!(views.set_zoom_factor(8.));
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 8.).abs() < 0.0001);
        assert!(!views.set_zoom_factor(99.));
        assert!(!views.zoom_by(2.));
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0., -1.] {
            assert!(!views.set_zoom_factor(invalid));
            assert!(!views.zoom_by(invalid));
        }
        assert!(views.set_zoom_factor(0.01));
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 0.1).abs() < 0.0001);
        assert!(!views.zoom_by(0.5));
        assert!(views.set_zoom_factor(1.));
        assert!(views.zoom_by(1.5));
        assert!(views.zoom_by(0.5));
        assert_eq!(views.requested_zoom_factor(), Some(0.75));
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 0.75).abs() < 0.0001);
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn titlebar_zoom_cancels_pointer_draft_and_matches_device_navigation() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let down = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, down, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            down + Vec2::new(30., 20.),
            PointerEventKind::Move,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(views.set_zoom_factor(1.5));
        pointer_event(
            &mut scene,
            down + Vec2::new(50., 30.),
            PointerEventKind::Up,
            false,
        );
        present_zoom(&views, &mut scene);
        assert!(views.take_edit_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .gesture
                .is_none()
        );
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        let after = views.canvas_geometry().unwrap();
        let (device_views, mut device_scene, _, _, _) = editable_fixture(Kind::Canvas);
        let device_before = device_views.canvas_geometry().unwrap();
        let center = (device_before.bounds.min + device_before.bounds.max) * 0.5;
        assert!(device_views.navigate_canvas(
            &mut device_scene,
            center,
            Vec2::ZERO,
            1.5 / device_before.scale,
            true
        ));
        present_zoom(&device_views, &mut device_scene);
        let device_after = device_views.canvas_geometry().unwrap();
        assert!((after.scale - device_after.scale).abs() < 0.0001);
        assert!((after.origin - device_after.origin).length() < 0.001);
    }

    #[test]
    fn titlebar_zoom_noop_is_constant_time_and_stale_requests_do_not_retarget() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        assert!(views.set_zoom_factor(2.));
        present_zoom(&views, &mut scene);
        scene.root_mut().mark_clean();
        let epoch = views.state.borrow().epoch;
        for _ in 0..10000 {
            assert!(!views.set_zoom_factor(2.));
            assert!(!views.zoom_by(1.));
        }
        assert_eq!(views.state.borrow().epoch, epoch);
        assert!(!scene.root().is_dirty());
        assert!(views.set_zoom_factor(3.));
        let mut context = views.state.borrow().context.unwrap();
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        present_zoom(&views, &mut scene);
        assert!((views.zoom_factor() - 2.).abs() < 0.0001);
        assert_eq!(views.requested_zoom_factor(), None);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn titlebar_zoom_projects_before_immediate_host_render_and_pending_work_needs_a_frame() {
        let (views, mut scene, graph, _, _) = editable_fixture(Kind::Canvas);
        let size = Vec2::new(800., 600.);
        scene.render(size);
        let before = views.zoom_factor();
        let context = views.state.borrow().context;
        assert!(views.set_zoom_factor(1.75));
        assert_eq!(views.requested_zoom_factor(), Some(1.75));
        assert!(scene.root().needs_frame());
        // Match CellEditor's action handler: invalidate, then render immediately.
        // There is deliberately no scene.update between the request and this paint.
        views.invalidate_changed_views(&mut scene);
        scene.render(size);
        assert!((views.zoom_factor() - 1.75).abs() < 0.0001);
        assert_ne!(views.zoom_factor(), before);
        assert_eq!(views.requested_zoom_factor(), None);
        assert!(!scene.root().needs_frame());

        assert!(views.set_zoom_factor(2.));
        // Cleaning paint state alone must not erase outstanding navigation work.
        scene.root_mut().mark_clean();
        assert!(scene.root().needs_frame());
        scene.update(size, Default::default());
        scene.render(size);
        assert!((views.zoom_factor() - 2.).abs() < 0.0001);
        assert_eq!(views.requested_zoom_factor(), None);
        assert_eq!(views.state.borrow().context, context);
        assert!(Arc::ptr_eq(
            views.state.borrow().document.as_ref().unwrap(),
            &graph
        ));
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn semantic_pan_is_transient_and_navigation_rejects_nonvisible_canvas() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.bounds.min + Vec2::new(200., 200.);
        let pan = Vec2::new(18., -24.);
        assert!(views.navigate_canvas(&mut scene, point, pan, 1., true));
        let (origin, scale) = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .transform(&graph);
        assert_eq!(origin, geometry.origin + pan);
        assert_eq!(scale, geometry.scale);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
        assert!(views.state.borrow().suppress_wheel);
        let mut context = geometry.context;
        context.project_revision = cell_project::ProjectRevision::new(2);
        views.set_edit_context(Some(context), false, false);
        assert!(!views.state.borrow().suppress_wheel);
        scene.with_widget_mut(geometry.widget, |widget| {
            widget.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO))
        });
        assert!(!views.navigate_canvas(&mut scene, point, pan, 1.2, true));
        assert!(!views.navigate_canvas(&mut scene, point, pan, f32::NAN, true));
    }

    #[test]
    fn stationary_and_noncanvas_pan_ticks_preserve_idle_mesh() {
        let size = Vec2::new(800., 600.);
        for kind in [Kind::Canvas, Kind::Hierarchy, Kind::Inspector] {
            let (views, mut scene, _, _, _) = editable_fixture(kind);
            if !matches!(kind, Kind::Canvas) {
                // A registered non-canvas view must never be driven as a camera.
                scene.with_widget_mut_preserving_structure(scene.root().id(), |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<View>()
                        .unwrap()
                        .pan_inertia
                        .push(Vec2::new(10., 5.), 1. / 60.);
                });
            }
            for _ in 0..3 {
                scene.update(size, Default::default());
            }
            for _ in 0..8 {
                views.tick_pan_inertia(&mut scene, 1. / 60.);
                let frame = scene.update(size, Default::default());
                assert!(!frame.mesh_changed);
                assert!(frame.timings.base_mesh_reused);
                assert_eq!(frame.timings.layout_passes, 0);
                assert!(!views.pan_inertia_active());
            }
        }
    }

    #[test]
    fn active_pan_ticks_advance_then_return_to_clean_idle() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        let size = Vec2::new(800., 600.);
        assert!(views.navigate_canvas(
            &mut scene,
            Vec2::new(200., 200.),
            Vec2::new(18., -24.),
            1.,
            true
        ));
        scene.update(size, Default::default());
        let before = scene.root().as_any().downcast_ref::<View>().unwrap().pan;
        views.tick_pan_inertia(&mut scene, 0.);
        assert!(views.pan_inertia_active());
        assert!(!scene.update(size, Default::default()).mesh_changed);
        views.tick_pan_inertia(&mut scene, 1. / 60.);
        let frame = scene.update(size, Default::default());
        let after = scene.root().as_any().downcast_ref::<View>().unwrap().pan;
        assert!(after.x > before.x && after.y < before.y);
        assert!(frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(views.pan_inertia_active());
        for _ in 0..30 {
            views.tick_pan_inertia(&mut scene, 0.1);
        }
        assert!(!views.pan_inertia_active());
        scene.update(size, Default::default());
        views.tick_pan_inertia(&mut scene, 1. / 60.);
        let frame = scene.update(size, Default::default());
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn semantic_pan_keeps_gliding_after_navigation_input_stops() {
        let (views, mut scene, _, _, _) = editable_fixture(Kind::Canvas);
        let point = Vec2::new(200., 200.);
        let pan = Vec2::new(18., -24.);
        assert!(views.navigate_canvas(&mut scene, point, pan, 1., true));
        let direct = scene.root().as_any().downcast_ref::<View>().unwrap().pan;
        views.tick_pan_inertia(&mut scene, 1. / 60.);
        let after_release = scene.root().as_any().downcast_ref::<View>().unwrap().pan;
        assert!(after_release.x > direct.x && after_release.y < direct.y);
    }
    #[test]
    fn execution_pin_paint_and_hit_use_separate_directional_rows_at_every_zoom() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(blueprint_editor::NodeTemplate::Branch, Vec2::new(30., 40.));
        let node = graph.node(id).unwrap();
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(2000., 1600.)));
        let origin = Vec2::new(80., 120.);
        for scale in [0.5, 1., 2.] {
            let expected = [
                Vec2::new(0., 58.),
                Vec2::new(0., 86.),
                Vec2::new(node.size.x, 58.),
                Vec2::new(node.size.x, 86.),
            ];
            for (index, offset) in expected.into_iter().enumerate() {
                let point = origin + (node.position + offset) * scale;
                assert_eq!(view.pin_position(node, index, origin, scale), point);
                assert_eq!(
                    view.hit_pin(&graph, point, origin, scale),
                    Some((id, index))
                );
            }
        }
    }

    #[test]
    fn wire_candidate_reports_type_fit_and_allows_release_snap() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let text = graph.add_node(blueprint_editor::NodeTemplate::String, Vec2::new(30., 40.));
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(360., 40.),
        );
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(1000., 800.)));
        let origin = Vec2::new(80., 80.);
        let scale = 1.;
        let string_pin = view.pin_position(graph.node(print).unwrap(), 1, origin, scale);
        let candidate = view
            .wire_candidate(
                &graph,
                text,
                0,
                string_pin + Vec2::new(20., 0.),
                origin,
                scale,
            )
            .expect("nearby String input should be a candidate");
        assert_eq!(candidate.node, print);
        assert_eq!(candidate.pin, 1);
        assert!(candidate.compatible);

        let bool_pin = view.pin_position(graph.node(print).unwrap(), 2, origin, scale);
        let candidate = view
            .wire_candidate(
                &graph,
                text,
                0,
                bool_pin + Vec2::new(20., 0.),
                origin,
                scale,
            )
            .expect("nearby Boolean input should be visible as an invalid candidate");
        assert_eq!(candidate.node, print);
        assert_eq!(candidate.pin, 2);
        assert!(!candidate.compatible);
    }

    #[test]
    fn wire_release_inside_snap_radius_commits_the_compatible_connection() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(
            graph.node(first).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        let target = view.pin_position(
            graph.node(second).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        let near_target = target + Vec2::new(20., 0.);
        pointer_event(&mut scene, near_target, PointerEventKind::Move, false);
        assert!(
            views.take_edit_actions().is_empty(),
            "drag updates never submit"
        );
        assert!(graph.connections.is_empty());
        // Inspect the actual painter output: the preview Bezier terminates at the cursor.
        let mut font = eui::FontAtlas::default();
        let mut painter = eui::Renderer::new(&mut font, None);
        scene.root().render(&mut painter);
        let actual = painter.into_mesh();
        let mut expected = eui::Renderer::new(&mut font, None);
        expected.push_clip(geometry.bounds);
        BlueprintPaint::draw_wire(
            &mut expected,
            start,
            near_target,
            graph.node(first).unwrap().pin(0).unwrap().data_type,
            0.9,
        );
        let wire = expected.into_mesh();
        assert!(
            actual
                .vertices
                .windows(wire.vertices.len())
                .any(|vertices| vertices == wire.vertices.as_slice()),
            "preview must follow the pointer through fusion"
        );
        assert!(actual.vertices.iter().any(|v| v.mode < -3.5));
        pointer_event(&mut scene, near_target, PointerEventKind::Up, false);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::Connect { from_node, to_node, .. },
                ..
            }] if *from_node == first && *to_node == second
        ));
    }

    #[test]
    fn wire_sensed_release_keeps_feedback_until_fully_merged() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let g = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(graph.node(first).unwrap(), 0, g.origin, g.scale);
        let destination = view.pin_position(graph.node(second).unwrap(), 0, g.origin, g.scale);
        let end = destination - Vec2::new(40., 0.);
        let candidate = view
            .wire_candidate(&graph, first, 0, end, g.origin, g.scale)
            .unwrap();
        assert!(candidate.compatible);
        assert!(!crate::blueprint_paint::WireFusion::at(candidate.distance, g.scale).connected);
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(&mut scene, end, PointerEventKind::Move, false);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, end, PointerEventKind::Up, false);
        assert_eq!(views.take_edit_actions().len(), 1);
        assert!(graph.connections.is_empty());
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let effect = view
            .released_fusion
            .expect("release feedback must survive pointer Up");
        assert_eq!(effect.position(), end);
        assert!(view.needs_frame());
        scene.with_widget_mut(g.widget, |w| {
            let view = w.as_any_mut().downcast_mut::<View>().unwrap();
            view.update_frame(0.11, eui::MotionTheme::default());
            let effect = view.released_fusion.unwrap();
            assert!(effect.position().distance(destination) < end.distance(destination));
            assert_eq!(effect.opacity(), 1.);
            view.update_frame(0.11, eui::MotionTheme::default());
            let effect = view.released_fusion.unwrap();
            assert_eq!(effect.position(), destination);
            assert_eq!(effect.opacity(), 1., "must finish merging before fading");
            view.update_frame(0.15, eui::MotionTheme::default());
            assert!(view.released_fusion.is_none());
            assert!(!view.needs_frame());
            view.released_fusion = Some(effect);
            view.update_frame(0., eui::MotionTheme::disabled());
            assert!(view.released_fusion.is_none());
            view.released_fusion = Some(effect);
            view.state.borrow_mut().context = None;
            view.update_frame(0., eui::MotionTheme::default());
            assert!(
                view.released_fusion.is_none(),
                "old document feedback must not return"
            );
        });
        assert!(
            views.take_edit_actions().is_empty(),
            "animation must never reissue a Command"
        );
    }

    #[test]
    fn wire_release_without_a_candidate_cancels_without_a_command() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let start = view.pin_position(
            graph.node(first).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        pointer_event(&mut scene, start, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            geometry.bounds.max - Vec2::new(24., 24.),
            PointerEventKind::Move,
            false,
        );
        pointer_event(
            &mut scene,
            geometry.bounds.max - Vec2::new(24., 24.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .gesture
                .is_none()
        );
    }
    #[test]
    fn inactive_canvas_keeps_painted_grid_geometry_without_an_edit_lease() {
        let (views, scene, _, _, _) = editable_fixture(Kind::Canvas);
        let painted = views.state.borrow().painted_canvas.unwrap();
        views.set_edit_context(None, true, false);
        assert!(views.canvas_geometry().is_none());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        assert_eq!(views.state.borrow().painted_canvas, Some(painted));
        assert!(
            views
                .canvas_hit((painted.bounds.min + painted.bounds.max) * 0.5)
                .is_none()
        );
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn hierarchy_focus_centers_and_selects_existing_node_without_editing_it() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let first_position = graph.node(first).unwrap().position;
        let second_position = graph.node(second).unwrap().position;
        assert!(views.focus_node(&mut scene, second));
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        let (origin, scale) = view.transform(&graph);
        let node = graph.node(second).unwrap();
        let projected = origin + (node.position + node.size * 0.5) * scale;
        let visible_center =
            (view.bounds.min + view.canvas_toolbar_offset() + view.bounds.max) * 0.5;
        assert!((projected - visible_center).length() < 0.001);
        assert_eq!(views.take_actions(), vec![Some(second)]);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(first).unwrap().position, first_position);
        assert_eq!(graph.node(second).unwrap().position, second_position);
    }

    #[test]
    fn inline_value_editor_keeps_screen_size_filters_types_and_commits_on_focus_loss() {
        assert_eq!(
            sanitize_field_text(FieldEditorKind::Integer, "-12.3abc"),
            "-123"
        );
        assert_eq!(
            sanitize_field_text(FieldEditorKind::Decimal, "-12.3.4abc"),
            "-12.34"
        );
        assert_eq!(
            sanitize_field_text(FieldEditorKind::NumericList, "1, x-2.5, 3"),
            "1, -2.5, 3"
        );

        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let anchor = BlueprintPaint::value_rect(
            graph.node(first).unwrap(),
            graph.node(first).unwrap().position,
            geometry.origin,
            0.12,
        )
        .unwrap();
        let context = views.state.borrow().context.unwrap();
        let field_id = scene
            .with_widget_mut(geometry.widget, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let id = view.activate_field(
                    FieldLease {
                        context,
                        node: first,
                        field: Field::Value,
                    },
                    "1".into(),
                    Some(anchor),
                );
                assert_eq!(view.field_input.bounds().width(), 184.);
                assert_eq!(view.field_input.bounds().height(), 32.);
                view.field_input.set_text("2.5.7x");
                view.validate_field_draft();
                assert_eq!(view.field_input.text(), "2.57");
                assert!(view.field_error.is_some());
                id
            })
            .unwrap();
        scene.request_focus(field_id);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.with_widget_mut(field_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("2.5");
        });
        scene.request_focus(geometry.widget);
        scene.update(Vec2::new(800., 600.), Default::default());
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::SetProperty {
                    node,
                    name,
                    value: cell_semantics::SemanticValue::Number(value),
                },
                ..
            }] if *node == first && name == "blueprint.value" && *value == 2.5
        ));
    }

    #[test]
    fn continuous_zoom_then_inline_edit_stays_bounded_and_commits() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let point = Vec2::new(420., 260.);
        for _ in 0..240 {
            assert!(views.navigate_canvas(&mut scene, point, Vec2::ZERO, 1.02, false));
            scene.update(Vec2::new(800., 600.), Default::default());
        }
        let geometry = views.canvas_geometry().unwrap();
        let anchor = BlueprintPaint::value_rect(
            graph.node(first).unwrap(),
            graph.node(first).unwrap().position,
            geometry.origin,
            geometry.scale,
        )
        .unwrap();
        let context = views.state.borrow().context.unwrap();
        let field_id = scene
            .with_widget_mut(geometry.widget, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                let id = view.activate_field(
                    FieldLease {
                        context,
                        node: first,
                        field: Field::Value,
                    },
                    "1".into(),
                    Some(anchor),
                );
                assert_eq!(view.field_input.bounds().size(), Vec2::new(184., 32.));
                id
            })
            .unwrap();
        scene.request_focus(field_id);
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.with_widget_mut(field_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .set_text("4.25");
        });
        scene.request_focus(geometry.widget);
        scene.update(Vec2::new(800., 600.), Default::default());
        let (_, atlas_height) = scene.font_atlas().borrow().texture_dimensions();
        assert!(atlas_height <= 8192, "glyph atlas grew to {atlas_height}px");
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::SetProperty {
                    node,
                    name,
                    value: cell_semantics::SemanticValue::Number(value),
                },
                ..
            }] if *node == first && name == "blueprint.value" && *value == 4.25
        ));
    }

    #[test]
    fn finite_choice_fields_use_select_options_instead_of_free_text() {
        let mut graph = BlueprintEditor::new();
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(40., 40.),
        );
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph), Some(print), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut view = View::new(Kind::Canvas, views.state.clone());
        view.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)));
        let context = views.state.borrow().context.unwrap();
        let focus = view.activate_field(
            FieldLease {
                context,
                node: print,
                field: Field::PrintColor,
            },
            "Cyan".into(),
            Some(Rect::from_min_max(
                Vec2::new(80., 80.),
                Vec2::new(100., 84.),
            )),
        );
        assert_eq!(focus, view.field_select.id());
        assert_eq!(view.field_select.options().len(), 4);
        assert_eq!(view.field_select.value(), Some("cyan"));
        assert_eq!(view.field_select.bounds().width(), 184.);
    }

    #[test]
    fn boolean_fields_use_a_checkbox_while_enum_fields_keep_select() {
        let mut graph = BlueprintEditor::new();
        let boolean = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let print = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(40., 40.),
        );
        let print_node = graph.node(print).unwrap();
        assert_eq!(
            field_editor_kind(graph.node(boolean).unwrap(), Field::Value),
            FieldEditorKind::Boolean
        );
        assert_eq!(
            field_editor_kind(print_node, Field::PrintScreen),
            FieldEditorKind::Boolean
        );
        assert_eq!(
            field_editor_kind(print_node, Field::PrintColor),
            FieldEditorKind::Choice
        );
        assert!(field_choice_options(Field::Value).is_empty());
        assert_eq!(field_choice_options(Field::PrintColor).len(), 4);
    }

    #[test]
    fn idle_node_pin_and_wire_hover_are_distinct_and_leave_clears_feedback() {
        let mut graph = BlueprintEditor::new();
        let value = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 60.));
        let add = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(420., 60.));
        graph.connect(value, 0, add, 0).unwrap();
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(value), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        let geometry = views.canvas_geometry().unwrap();
        let body = geometry.origin
            + (graph.node(value).unwrap().position + Vec2::new(70., 18.)) * geometry.scale;
        pointer_event(&mut scene, body, PointerEventKind::Move, false);
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .hovered_node,
            Some(value)
        );
        let pin = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .pin_position(
                graph.node(value).unwrap(),
                0,
                geometry.origin,
                geometry.scale,
            );
        pointer_event(&mut scene, pin, PointerEventKind::Move, false);
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .hovered_pin,
            Some((value, 0))
        );
        let destination = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .pin_position(graph.node(add).unwrap(), 0, geometry.origin, geometry.scale);
        let points = BlueprintPaint::wire_points(pin, destination);
        pointer_event(
            &mut scene,
            points[points.len() / 2],
            PointerEventKind::Move,
            false,
        );
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .hovered_wire,
            Some((add, 0))
        );
        let wire_point = points[points.len() / 2];
        pointer_event(&mut scene, wire_point, PointerEventKind::Down, false);
        pointer_event(&mut scene, wire_point, PointerEventKind::Up, false);
        assert!(views.has_selected_wire());
        assert!(matches!(
            views.selected_wire_delete_action(),
            Some(BlueprintEditAction {
                kind: BlueprintEditKind::Disconnect { node, .. },
                ..
            }) if node == add
        ));
        pointer_event(
            &mut scene,
            geometry.bounds.max + Vec2::splat(10.),
            PointerEventKind::Leave,
            false,
        );
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert_eq!(
            (
                view.hovered_node,
                view.hovered_value,
                view.hovered_pin,
                view.hovered_wire,
            ),
            (None, None, None, None)
        );
        assert!(
            views.has_selected_wire(),
            "leaving clears hover, not selection"
        );
    }
    #[test]
    fn stale_revision_and_readonly_cannot_commit_node_gestures() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let point = geometry.origin
            + (graph.node(first).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        let mut context = geometry.context;
        context.document_revision += 1;
        views.set_edit_context(Some(context), false, false);
        pointer_event(
            &mut scene,
            point + Vec2::new(40., 0.),
            PointerEventKind::Up,
            false,
        );
        assert!(views.take_edit_actions().is_empty());
        views.set_edit_context(Some(context), true, false);
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(
            &mut scene,
            point + Vec2::new(40., 0.),
            PointerEventKind::Up,
            false,
        );
        key_event(&mut scene, eui::UiKey::Delete);
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn pin_drag_and_alt_disconnect_emit_stable_pin_identities_on_release() {
        let (views, mut scene, graph, first, second) = editable_fixture(Kind::Canvas);
        let (a, b) = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (origin, scale) = view.transform(&graph);
            (
                view.pin_position(graph.node(first).unwrap(), 0, origin, scale),
                view.pin_position(graph.node(second).unwrap(), 0, origin, scale),
            )
        };
        pointer_event(&mut scene, a, PointerEventKind::Down, false);
        pointer_event(&mut scene, b, PointerEventKind::Move, false);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, b, PointerEventKind::Up, false);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Connect { from_node,from_pin,to_node,to_pin } if from_node==first && to_node==second && from_pin==graph.node(first).unwrap().pin_id(0).unwrap() && to_pin==graph.node(second).unwrap().pin_id(0).unwrap())
        );
        assert!(graph.connections.is_empty());
        // A second write cannot overtake the connection that is not yet acknowledged.
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        assert!(views.take_edit_actions().is_empty());
        views.move_submission_result(&actions[0], true);
        let mut connected = (*graph).clone();
        connected.connect(first, 0, second, 0).unwrap();
        let confirmed = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(
                actions[0].context.project_revision.value() + 1,
            ),
            document_revision: actions[0].context.document_revision + 1,
            ..actions[0].context
        };
        views.set_edit_context(Some(confirmed), false, false);
        views.sync_author_snapshot(
            Arc::new(connected),
            confirmed,
            Some(first),
            "confirmed connection".into(),
        );
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Disconnect { node,pin } if node==first && pin==graph.node(first).unwrap().pin_id(0).unwrap())
        );
    }
    #[test]
    fn canvas_value_double_click_edits_a_float_through_the_shared_field_contract() {
        let (views, mut scene, graph, first, _) = editable_fixture(Kind::Canvas);
        let geometry = views.canvas_geometry().unwrap();
        let value_rect = BlueprintPaint::value_rect(
            graph.node(first).unwrap(),
            graph.node(first).unwrap().position,
            geometry.origin,
            geometry.scale,
        )
        .unwrap();
        let point = (value_rect.min + value_rect.max) * 0.5;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        assert_eq!(views.state.borrow().selected, Some(first));
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        // The scene's deterministic test pass can exceed the real double-click
        // interval while rebuilding text resources; preserve the gesture's first
        // click and simulate the second click within the configured interval.
        scene.with_widget_mut(geometry.widget, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<View>()
                .unwrap()
                .last_value_click = Some((first, Instant::now(), point));
        });
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .field
                .is_some()
        );
        scene.update(Vec2::new(800., 600.), Default::default());
        let input = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .field_input
            .id();
        assert_eq!(scene.focused_widget(), Some(input));
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Text(eui::UiTextEvent { text: "2.5".into() }),
        );
        key_event(&mut scene, eui::UiKey::Enter);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::SetProperty { node, name, value: cell_semantics::SemanticValue::Number(value) }, .. }]
                if *node == first && name == "blueprint.value" && *value == 2.5
        ));
        assert!(matches!(
            graph.node(first).unwrap().property,
            blueprint_editor::NodeProperty::Float(1.0)
        ));
    }
    #[test]
    fn canvas_boolean_value_uses_checkbox_and_emits_the_same_property_edit() {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::new(40., 40.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        views.sync(Some(graph.clone()), Some(node), "test".into());
        views.set_edit_context(Some(edit_context()), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let geometry = views.canvas_geometry().unwrap();
        let value_rect = BlueprintPaint::value_rect(
            graph.node(node).unwrap(),
            graph.node(node).unwrap().position,
            geometry.origin,
            geometry.scale,
        )
        .unwrap();
        let point = (value_rect.min + value_rect.max) * 0.5;
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        pointer_event(&mut scene, point, PointerEventKind::Down, false);
        pointer_event(&mut scene, point, PointerEventKind::Up, false);
        scene.update(Vec2::new(800., 600.), Default::default());
        let checkbox = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .field_checkbox
            .id();
        let (checkbox_enabled, select_enabled, checkbox_checked, checkbox_point) = {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            (
                view.field_checkbox.is_enabled(),
                view.field_select.is_enabled(),
                view.field_checkbox.is_checked(),
                view.field_checkbox.bounds().min + Vec2::splat(8.),
            )
        };
        assert!(checkbox_enabled);
        assert!(!select_enabled);
        assert!(checkbox_checked);
        assert_eq!(scene.focused_widget(), Some(checkbox));
        scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind: PointerEventKind::Down,
                button: eui::PointerButton::Primary,
                position: checkbox_point,
                pressed: true,
                modifiers: Default::default(),
            }),
        );
        let frame = scene.update_with_event(
            Vec2::new(800., 600.),
            Default::default(),
            UiEventKind::Pointer(eui::PointerEvent {
                kind: PointerEventKind::Up,
                button: eui::PointerButton::Primary,
                position: checkbox_point,
                pressed: false,
                modifiers: Default::default(),
            }),
        );
        let action = frame
            .actions
            .iter()
            .find(|action| {
                action.source == checkbox
                    && action.kind == eui::UiActionKind::ValueChanged
                    && action.value == eui::UiActionValue::Bool(false)
            })
            .expect("checkbox click must emit one semantic bool action");
        assert!(views.handle_action(action));
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction { kind: BlueprintEditKind::SetProperty { node: changed, name, value: cell_semantics::SemanticValue::Bool(false) }, .. }]
                if *changed == node && name == "blueprint.value"
        ));
    }
    #[test]
    fn field_validation_rejects_nonfinite_numbers_and_maps_advanced_fields() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        assert!(parse_field(graph.node(id).unwrap(), Field::Value, "NaN").is_err());
        assert!(parse_field(graph.node(id).unwrap(), Field::Value, "2.5").is_ok());
        let integer = graph.add_node(blueprint_editor::NodeTemplate::Integer, Vec2::ZERO);
        assert!(parse_field(graph.node(integer).unwrap(), Field::Value, "2.5").is_err());
        let string = graph.add_node(blueprint_editor::NodeTemplate::String, Vec2::ZERO);
        assert!(matches!(
            parse_field(graph.node(string).unwrap(), Field::Title, "玩家名称").unwrap(),
            BlueprintEditKind::SetProperty { name, value: cell_semantics::SemanticValue::Text(value), .. }
                if name == "blueprint.title" && value == "玩家名称"
        ));
        assert!(parse_field(graph.node(id).unwrap(), Field::X, "1e100").is_err());
        let print = graph.add_node(blueprint_editor::NodeTemplate::PrintString, Vec2::ZERO);
        assert!(
            matches!(parse_field(graph.node(print).unwrap(), Field::PrintColor, "Yellow").unwrap(), BlueprintEditKind::SetProperty { name, value:cell_semantics::SemanticValue::Text(value), .. } if name=="blueprint.text_color" && value=="yellow")
        );
        let format = graph.add_node(blueprint_editor::NodeTemplate::FormatText, Vec2::ZERO);
        assert!(parse_field(graph.node(format).unwrap(), Field::Arguments, "9").is_err());
        assert!(parse_field(graph.node(format).unwrap(), Field::Arguments, "2").is_ok());
    }
    #[test]
    fn replacing_document_discards_previous_document_selection_actions() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        views.sync(Some(Arc::new(graph)), Some(node), "loaded".into());
        views.state.borrow_mut().actions.push(Some(node));
        views.sync(Some(Arc::new(BlueprintEditor::new())), None, "empty".into());
        assert!(views.take_actions().is_empty());
        assert!(
            views
                .state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .is_empty()
        );
        assert_eq!(views.state.borrow().selected, None);
    }
    #[test]
    fn canvas_fits_off_origin_author_nodes_without_mutating_positions() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(
            blueprint_editor::NodeTemplate::Float,
            Vec2::new(-1400., 800.),
        );
        let mut view = View::new(Kind::Canvas, Rc::new(RefCell::new(State::default())));
        view.arrange_in_slot(Rect::from_min_max(
            Vec2::new(150., 70.),
            Vec2::new(950., 670.),
        ));
        let (origin, scale) = view.transform(&graph);
        let node = graph.node(id).unwrap();
        let rect = view.node_rect(node, origin, scale);
        assert!(contains(view.bounds, rect.min));
        assert!(contains(view.bounds, rect.max));
        assert_eq!(node.position, Vec2::new(-1400., 800.));
    }
    #[test]
    fn document_canvas_zoom_isolated_and_pointer_anchored() {
        let a = BlueprintViews::new();
        let b = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(300., 200.));
        let graph = Arc::new(graph);
        a.sync(Some(graph.clone()), None, String::new());
        b.sync(Some(graph.clone()), None, String::new());
        let mut wa = a.canvas_widget();
        let mut wb = b.canvas_widget();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        wa.arrange_in_slot(rect);
        wb.arrange_in_slot(rect);
        let va = wa.as_any_mut().downcast_mut::<View>().unwrap();
        let vb = wb.as_any_mut().downcast_mut::<View>().unwrap();
        let point = Vec2::new(200., 150.);
        let (origin, scale) = va.transform(&graph);
        let anchor = (point - origin) / scale;
        let b_before = vb.transform(&graph);
        va.zoom_at(point, 200., &graph);
        let (new_origin, new_scale) = va.transform(&graph);
        let projected = new_origin + anchor * new_scale;
        assert!((projected.x - point.x).abs() < 0.001 && (projected.y - point.y).abs() < 0.001);
        assert!(new_scale > scale);
        assert_eq!(vb.transform(&graph), b_before);
        assert_eq!(graph.nodes[0].position, Vec2::new(300., 200.));
    }
    #[test]
    fn sidebar_rebind_clears_stale_actions_but_preserves_document_and_selection() {
        let a = BlueprintViews::new();
        let b = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let graph = Arc::new(graph);
        b.sync(Some(graph.clone()), Some(node), String::new());
        a.state.borrow_mut().actions.push(None);
        b.state.borrow_mut().actions.push(Some(node));
        let mut sidebar = View::new(Kind::Hierarchy, a.state.clone());
        sidebar.scroll = 100.;
        sidebar.rebind(b.state.clone());
        assert!(Rc::ptr_eq(&sidebar.state, &b.state));
        assert_eq!(sidebar.scroll, 0.);
        assert!(a.take_actions().is_empty());
        assert!(b.take_actions().is_empty());
        assert!(Arc::ptr_eq(
            b.state.borrow().document.as_ref().unwrap(),
            &graph
        ));
        assert_eq!(b.state.borrow().selected, Some(node));
        sidebar.scroll = 28.;
        sidebar.rebind(b.state.clone());
        assert_eq!(sidebar.scroll, 28.);
    }
}

#[cfg(test)]
#[path = "blueprint_pending_move_selection_tests.rs"]
mod pending_move_selection_tests;

#[cfg(test)]
#[path = "blueprint_immediate_drag_tests.rs"]
mod immediate_drag_tests;

#[cfg(test)]
#[path = "blueprint_press_drag_tests.rs"]
mod press_drag_tests;

#[cfg(test)]
#[path = "blueprint_drag_admission_tests.rs"]
mod drag_admission_tests;

#[cfg(test)]
#[path = "blueprint_pointer_intent_tests.rs"]
mod pointer_intent_tests;

#[cfg(test)]
#[path = "blueprint_group_edit_tests.rs"]
mod group_edit_tests;

#[cfg(test)]
#[path = "blueprint_event_once_tests.rs"]
mod event_once_tests;

#[cfg(test)]
mod canvas_lifecycle_tests {
    use super::*;
    #[test]
    fn closing_last_canvas_releases_snapshot_while_sidebar_observers_remain() {
        let (canvas, document) = crate::document::BlueprintDocument::new();
        let views = document.views;
        let source = Arc::new(BlueprintEditor::new());
        let weak = Arc::downgrade(&source);
        views.sync(Some(source), None, "loaded".into());
        let sidebar = View::new(Kind::Hierarchy, views.state.clone());
        drop(canvas);
        assert!(
            weak.upgrade().is_none(),
            "a closed document retained its author snapshot through sidebar handles"
        );
        assert_eq!(views.state.borrow().view_ids, vec![sidebar.id]);
    }
    #[test]
    fn shared_and_embedded_canvases_retain_the_source_until_each_real_owner_closes() {
        let (first, document) = crate::document::BlueprintDocument::new();
        let shared = document.views;
        let (other, document) = crate::document::BlueprintDocument::new();
        let embedded = document.views;
        let source = Arc::new(BlueprintEditor::new());
        let weak = Arc::downgrade(&source);
        shared.sync(Some(source.clone()), None, "shared".into());
        embedded.sync(Some(source), None, "embedded".into());
        let second = View::new(Kind::Canvas, shared.state.clone());
        drop(first);
        assert!(shared.state.borrow().document.is_some());
        drop(second);
        assert!(
            embedded.state.borrow().document.is_some(),
            "closing standalone split views must not retire the embedded frontend"
        );
        assert!(weak.upgrade().is_some());
        drop(other);
        assert!(
            weak.upgrade().is_none(),
            "the last embedded document canvas must also release its snapshot"
        );
    }
    #[test]
    fn a_retired_document_canvas_can_be_recreated_with_a_fresh_authorized_source() {
        let (root, document) = crate::document::BlueprintDocument::new();
        let views = document.views;
        let source = Arc::new(BlueprintEditor::new());
        let old = Arc::downgrade(&source);
        views.sync(Some(source), None, "first".into());
        drop(root);
        assert!(old.upgrade().is_none());
        let canvas = View::new(Kind::Canvas, views.state.clone());
        assert!(
            views.state.borrow().document.is_none(),
            "recreation cannot restore retired authority"
        );
        let source = Arc::new(BlueprintEditor::new());
        let fresh = Arc::downgrade(&source);
        views.sync(Some(source), None, "fresh authorized source".into());
        assert!(fresh.upgrade().is_some());
        drop(canvas);
        assert!(fresh.upgrade().is_none());
    }
    #[test]
    fn generic_sidebar_only_views_keep_their_explicit_source_lifetime() {
        let views = BlueprintViews::new();
        let source = Arc::new(BlueprintEditor::new());
        let weak = Arc::downgrade(&source);
        views.sync(Some(source), None, "sidebar only".into());
        let sidebar = View::new(Kind::Hierarchy, views.state.clone());
        let canvas = View::new(Kind::Canvas, views.state.clone());
        drop(canvas);
        assert!(
            weak.upgrade().is_some(),
            "general Views must not inherit document close semantics"
        );
        assert_eq!(views.state.borrow().view_ids, vec![sidebar.id]);
        views.sync(None, None, String::new());
        assert!(weak.upgrade().is_none());
    }
}

#[cfg(test)]
mod inspector_identity_tests {
    use super::*;

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn identity_requires_the_single_current_author_selection() {
        let views = BlueprintViews::new();
        let mut graph = BlueprintEditor::new();
        let first = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let second = graph.add_node(blueprint_editor::NodeTemplate::Boolean, Vec2::ZERO);
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: db::ProjectId::from_bytes([1; 16]).unwrap(),
            asset: db::AssetId::from_bytes([2; 16]).unwrap(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(Arc::new(graph), context, Some(first), String::new());
        views.set_selections(&[first], Some(first));
        assert_eq!(views.inspector_identity(), Some((context, first)));
        views.set_selections(&[first, second], Some(first));
        assert!(views.inspector_identity().is_none());
        views.set_selections(&[], None);
        assert!(views.inspector_identity().is_none());
        views.set_selections(&[first], Some(first));
        assert_eq!(views.inspector_identity(), Some((context, first)));
        let mut next = context;
        next.document_revision += 1;
        views.set_edit_context(Some(next), false, false);
        assert!(views.inspector_identity().is_none());
    }
}
