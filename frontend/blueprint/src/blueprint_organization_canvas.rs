//! Organization controls hold presentation leases and queue the shared author contract.
use super::*;
use crate::organization_view as projection;
use blueprint_editor::organization::{
    Alignment, OrganizationAxis, OrganizationOperation, new_presentation_id,
};
use blueprint_editor::{CollapsedGroup, CommentBox, PresentationId, WireRoute};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
#[path = "blueprint_organization_interaction.rs"]
mod interaction;
pub(super) use interaction::{OrganizationLayoutDraft, OrganizationRegionDraft};
#[path = "blueprint_organization_properties.rs"]
mod properties;
pub(super) use properties::{
    OrganizationPropertiesControls, OrganizationPropertiesDraft, OrganizationPropertiesLease,
};

thread_local! {
    static CONTROLS: ParsedTemplate = ParsedTemplate::parse("blueprint", "organization", 1,
        include_str!("../ui/organization.eui.xml"), "").expect("organization controls");
}
pub(super) struct OrganizationControls {
    root: eui::WidgetRef,
    template: TemplateInstance,
    context: Option<BlueprintEditContext>,
    view_key: Option<crate::blueprint_actions::BlueprintGraphViewKey>,
}
impl OrganizationControls {
    pub(super) fn new(context: Option<BlueprintEditContext>, theme: &eui::Theme) -> Self {
        let mut template = CONTROLS.with(|t| {
            t.instantiate(&WidgetFactoryRegistry::new(), theme)
                .expect("organization controls")
        });
        let root = template.take_root();
        Self {
            root,
            template,
            context,
            view_key: context.map(BlueprintEditContext::view_key),
        }
    }
    pub(super) fn visit(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&*self.root);
    }
    pub(super) fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&*self.root);
    }
    pub(super) fn height(&self) -> f32 {
        self.root.bounds().height() + 2.
    }
    pub(super) fn visit_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut *self.root);
    }
    pub(super) fn arrange(&mut self, bounds: Rect) {
        self.root.layout(
            bounds.min + Vec2::new(4., 2.),
            Vec2::new(
                (bounds.width() - 8.).max(0.),
                self.root.preferred_size().y.max(72.),
            ),
        );
    }
    pub(super) fn sync(&mut self, state: &State) {
        fn update(widget: &mut dyn Widget, state: &State, template: &TemplateInstance) {
            let id = widget.id();
            if let Some(button) = widget.as_any_mut().downcast_mut::<eui::Button>() {
                let enabled = state.organization_properties.is_none()
                    && !state.busy
                    && state.context.is_some()
                    && match id {
                        id if Some(id) == template.id("org-layout") => {
                            state.document.as_ref().is_some_and(|d| {
                                state.group_scope.map_or(!d.nodes.is_empty(), |scope| {
                                    projection::group_members(d, scope).is_some()
                                })
                            })
                        }
                        id if Some(id) == template.id("org-layout-confirm") => {
                            !state.read_only && state.organization_layout.is_some()
                        }
                        id if Some(id) == template.id("org-layout-cancel") => {
                            state.organization_layout.is_some()
                        }
                        id if Some(id) == template.id("org-back") => state.group_scope.is_some(),
                        id if Some(id) == template.id("org-align") => {
                            !state.read_only && state.selected_nodes.len() >= 2
                        }
                        id if Some(id) == template.id("org-distribute") => {
                            !state.read_only && state.selected_nodes.len() >= 3
                        }
                        id if Some(id) == template.id("org-comment")
                            || Some(id) == template.id("org-collapse") =>
                        {
                            !state.read_only && !state.selected_nodes.is_empty()
                        }
                        id if Some(id) == template.id("org-tunnel") => {
                            !state.read_only && state.selected_wire.is_some()
                        }
                        id if Some(id) == template.id("org-extract") => {
                            !state.read_only
                                && state.document.as_ref().is_some_and(|document| {
                                    projection::extraction_nodes(
                                        document,
                                        state.group_scope,
                                        &state.selected_nodes,
                                        state.selected_presentation,
                                    )
                                    .is_some()
                                })
                        }
                        id if Some(id) == template.id("org-expand") => {
                            !state.read_only
                                && state
                                    .selected_presentation
                                    .or(state.group_scope)
                                    .is_some_and(|id| {
                                        state.document.as_ref().is_some_and(|d| {
                                            d.presentation.groups.contains_key(&id)
                                        })
                                    })
                        }
                        id if Some(id) == template.id("org-properties") => {
                            !state.read_only
                                && state
                                    .selected_presentation
                                    .or(state.group_scope)
                                    .is_some_and(|id| {
                                        state.document.as_ref().is_some_and(|document| {
                                            document.presentation.comments.contains_key(&id)
                                                || document.presentation.groups.contains_key(&id)
                                        })
                                    })
                        }
                        id if Some(id) == template.id("org-rename")
                            || Some(id) == template.id("org-remove") =>
                        {
                            !state.read_only
                                && (state.selected_presentation.is_some()
                                    || state.selected_wire.is_some())
                        }
                        _ => false,
                    };
                button.set_enabled(enabled);
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
            }
            widget.visit_children_mut(&mut |child| update(child, state, template));
        }
        update(&mut *self.root, state, &self.template);
    }
}

#[derive(Clone)]
pub(super) enum OrganizationIntent {
    Preview(OrganizationOperation),
    Edit(OrganizationOperation),
    Enter(PresentationId),
    Leave,
    Extract {
        nodes: Vec<NodeId>,
        name: String,
        task: bool,
        pure: bool,
    },
}
#[derive(Clone)]
pub(super) struct OrganizationMenuLease {
    context: BlueprintEditContext,
    scope: Option<PresentationId>,
    geometry: CanvasGeometry,
    menu: WidgetId,
    items: Vec<(eui::MenuItemId, OrganizationIntent)>,
}
#[derive(Clone)]
pub(super) struct OrganizationControlLease {
    context: BlueprintEditContext,
    scope: Option<PresentationId>,
    extraction: Option<Vec<NodeId>>,
    geometry: CanvasGeometry,
    nodes: Vec<NodeId>,
    selected: Option<PresentationId>,
    wire: Option<(NodeId, BlueprintPinId)>,
    ids: std::collections::BTreeMap<&'static str, WidgetId>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OrganizationHit {
    Group(PresentationId),
    Wire(NodeId, usize),
}
pub(super) struct OrganizationPointDraft {
    context: BlueprintEditContext,
    geometry: CanvasGeometry,
    pub(super) route: WireRoute,
    index: usize,
    original: [f32; 2],
}

impl State {
    pub(super) fn queue_organization(
        &mut self,
        context: BlueprintEditContext,
        operation: OrganizationOperation,
    ) -> bool {
        if self.context != Some(context)
            || self.read_only
            || self.busy
            || self.pending_move.is_some()
            || self.pending_field.is_some()
            || self.pending_wire.is_some()
            || self.organization_point_draft
            || self.organization_region_active
            || self.organization_properties.is_some()
            || !self.edits.is_empty()
            || self.document.is_none()
        {
            return false;
        }
        self.edits.push(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Organize { operation },
        });
        self.epoch = self.epoch.wrapping_add(1);
        true
    }
    fn apply_organization_intent(
        &mut self,
        context: BlueprintEditContext,
        intent: OrganizationIntent,
    ) -> bool {
        if self.context != Some(context) || self.busy {
            return false;
        }
        match intent {
            OrganizationIntent::Preview(operation) => self.preview_organization(context, operation),
            OrganizationIntent::Edit(operation) => self.queue_organization(context, operation),
            OrganizationIntent::Extract {
                nodes,
                name,
                task,
                pure,
            } => {
                if self.read_only
                    || self.pending_move.is_some()
                    || self.pending_field.is_some()
                    || self.pending_wire.is_some()
                    || !self.edits.is_empty()
                    || nodes.is_empty()
                    || name.trim().is_empty()
                    || name.len() > blueprint_editor::organization::MAX_ORGANIZATION_TEXT
                {
                    return false;
                }
                self.edits.push(BlueprintEditAction {
                    context,
                    kind: BlueprintEditKind::ExtractFunction {
                        nodes,
                        name,
                        task,
                        pure,
                    },
                });
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
            OrganizationIntent::Enter(id) => {
                if !self.document.as_ref().is_some_and(|d| {
                    d.presentation
                        .groups
                        .get(&id)
                        .is_some_and(|g| g.parent == self.group_scope)
                }) {
                    return false;
                }
                self.cancel_layout_preview();
                self.group_scope = Some(id);
                self.selected_presentation = None;
                self.select_target(None, editor_input::SelectionIntent::Replace);
                self.geometry = None;
                self.organization_controls = None;
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
            OrganizationIntent::Leave => {
                let Some(group) = self
                    .group_scope
                    .and_then(|id| self.document.as_ref()?.presentation.groups.get(&id))
                else {
                    return false;
                };
                let parent = group.parent;
                self.cancel_layout_preview();
                self.group_scope = parent;
                self.selected_presentation = None;
                self.select_target(None, editor_input::SelectionIntent::Replace);
                self.geometry = None;
                self.organization_controls = None;
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
        }
    }
}

impl BlueprintViews {
    pub fn submit_function_extraction(
        &self,
        context: BlueprintEditContext,
        nodes: Vec<NodeId>,
        name: String,
        task: bool,
        pure: bool,
    ) -> bool {
        self.state.borrow_mut().apply_organization_intent(
            context,
            OrganizationIntent::Extract {
                nodes,
                name,
                task,
                pure,
            },
        )
    }
    /// Composition root can expose the same tools in its own menu/toolbar.
    pub fn submit_organization(
        &self,
        context: BlueprintEditContext,
        operation: OrganizationOperation,
    ) -> bool {
        self.state
            .borrow_mut()
            .queue_organization(context, operation)
    }
    pub fn organization_scope(&self) -> Option<PresentationId> {
        self.state.borrow().group_scope
    }
    pub fn enter_organization_group(
        &self,
        context: BlueprintEditContext,
        id: PresentationId,
    ) -> bool {
        self.state
            .borrow_mut()
            .apply_organization_intent(context, OrganizationIntent::Enter(id))
    }
    pub fn leave_organization_group(&self, context: BlueprintEditContext) -> bool {
        self.state
            .borrow_mut()
            .apply_organization_intent(context, OrganizationIntent::Leave)
    }
    pub fn organization_breadcrumbs(&self) -> Vec<(PresentationId, String)> {
        let state = self.state.borrow();
        let Some(document) = &state.document else {
            return vec![];
        };
        let mut result = vec![];
        let mut scope = state.group_scope;
        while let Some(id) = scope {
            if result.len() >= 64 {
                break;
            }
            let Some(group) = document.presentation.groups.get(&id) else {
                break;
            };
            result.push((id, group.title.clone()));
            scope = group.parent;
        }
        result.reverse();
        result
    }
    pub(super) fn handle_organization_action(&self, action: &UiAction) -> bool {
        if self.handle_organization_properties_action(action) {
            return true;
        }
        let mut state = self.state.borrow_mut();
        if state.organization_properties.is_some() {
            return state
                .organization_controls
                .as_ref()
                .is_some_and(|lease| lease.ids.values().any(|id| *id == action.source))
                || state
                    .organization_menu
                    .as_ref()
                    .is_some_and(|lease| lease.menu == action.source);
        }
        if let Some(lease) = state
            .organization_menu
            .clone()
            .filter(|l| l.menu == action.source)
        {
            if action.kind == UiActionKind::Dismissed {
                state.organization_menu = None;
                return true;
            }
            if action.kind != UiActionKind::SelectionChanged {
                return false;
            }
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::StableId(id)),
                ..
            } = &action.value
            else {
                return false;
            };
            if state.geometry == Some(lease.geometry)
                && state.context == Some(lease.context)
                && state.group_scope == lease.scope
                && let Some((_, intent)) = lease.items.iter().find(|(item, _)| item == id)
            {
                state.apply_organization_intent(lease.context, intent.clone());
            }
            state.organization_menu = None;
            state.epoch = state.epoch.wrapping_add(1);
            return true;
        }
        let Some(lease) = state.organization_controls.clone() else {
            return false;
        };
        let Some((&key, _)) = lease.ids.iter().find(|(_, id)| **id == action.source) else {
            return false;
        };
        if state.context != Some(lease.context)
            || state.geometry != Some(lease.geometry)
            || state.group_scope != lease.scope
        {
            return false;
        }
        if key == "org-title" && action.kind == UiActionKind::ValueChanged {
            if let UiActionValue::Text(title) = &action.value {
                if title.len() <= blueprint_editor::organization::MAX_ORGANIZATION_TEXT {
                    state.organization_title = title.clone();
                }
                return true;
            }
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        let Some(document) = state.document.clone() else {
            return false;
        };
        let title = state.organization_title.trim();
        let title = if title.is_empty() { "区块" } else { title }.to_owned();
        let operation = match key {
            "org-properties" => {
                if let Some(id) = lease.selected.or(state.group_scope) {
                    state.begin_organization_properties(lease.context, id);
                }
                None
            }
            "org-layout" => {
                state.preview_organization(
                    lease.context,
                    OrganizationOperation::AutoArrange {
                        nodes: lease.nodes.clone(),
                        axis: OrganizationAxis::Horizontal,
                        spacing: [100., 60.],
                    },
                );
                None
            }
            "org-layout-confirm" => {
                if let Some(preview) = state.organization_layout.take() {
                    if !state.queue_organization(preview.context, preview.operation.clone()) {
                        state.organization_layout = Some(preview);
                    } else {
                        state.organization_layout_generation =
                            state.organization_layout_generation.wrapping_add(1);
                    }
                }
                None
            }
            "org-layout-cancel" => {
                state.cancel_layout_preview();
                None
            }
            "org-extract" => {
                let nodes = projection::extraction_nodes(
                    &document,
                    state.group_scope,
                    &state.selected_nodes,
                    state.selected_presentation,
                );
                if nodes != lease.extraction {
                    return true;
                }
                let Some(nodes) = nodes else {
                    return true;
                };
                state.apply_organization_intent(
                    lease.context,
                    OrganizationIntent::Extract {
                        nodes,
                        name: title,
                        task: false,
                        pure: false,
                    },
                );
                None
            }
            "org-align" => Some(OrganizationOperation::Align {
                nodes: lease.nodes.clone(),
                alignment: Alignment::Left,
            }),
            "org-distribute" => Some(OrganizationOperation::Distribute {
                nodes: lease.nodes.clone(),
                axis: OrganizationAxis::Horizontal,
            }),
            "org-comment" | "org-collapse" => {
                let Some((position, size)) = selection_bounds(&document, &lease.nodes) else {
                    return true;
                };
                if key == "org-comment" {
                    Some(OrganizationOperation::PutComment {
                        comment: CommentBox {
                            id: new_presentation_id(),
                            title,
                            position,
                            size,
                            color: [0.22, 0.43, 0.58, 0.18],
                            members: lease.nodes.clone(),
                        },
                    })
                } else {
                    Some(OrganizationOperation::Collapse {
                        group: CollapsedGroup {
                            id: new_presentation_id(),
                            title,
                            position,
                            size: [240., 110.],
                            members: lease.nodes.clone(),
                            parent: state.group_scope,
                        },
                    })
                }
            }
            "org-expand" => lease
                .selected
                .or(state.group_scope)
                .filter(|id| document.presentation.groups.contains_key(id))
                .map(|id| OrganizationOperation::Expand { id }),
            "org-tunnel" => selected_edge(&document, lease.wire).and_then(|edge| {
                let mut route = projection::route_for_edge(&document, edge)
                    .cloned()
                    .unwrap_or(WireRoute {
                        id: new_presentation_id(),
                        connection: projection::connection_data(&document, edge)?,
                        points: vec![],
                        name: None,
                    });
                route.name = Some(title);
                Some(OrganizationOperation::PutRoute { route })
            }),
            "org-rename" => lease
                .selected
                .and_then(|id| {
                    if let Some(comment) = document.presentation.comments.get(&id) {
                        let mut comment = comment.clone();
                        comment.title = title.clone();
                        Some(OrganizationOperation::PutComment { comment })
                    } else if let Some(group) = document.presentation.groups.get(&id) {
                        let mut group = group.clone();
                        group.title = title.clone();
                        Some(OrganizationOperation::Collapse { group })
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    selected_edge(&document, lease.wire)
                        .and_then(|edge| projection::route_for_edge(&document, edge))
                        .map(|route| {
                            let mut route = route.clone();
                            route.name = Some(title);
                            OrganizationOperation::PutRoute { route }
                        })
                }),
            "org-remove" => lease
                .selected
                .and_then(|id| {
                    if document.presentation.comments.contains_key(&id) {
                        Some(OrganizationOperation::RemoveComment { id })
                    } else if document.presentation.groups.contains_key(&id) {
                        Some(OrganizationOperation::Expand { id })
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    selected_edge(&document, lease.wire)
                        .and_then(|edge| projection::route_for_edge(&document, edge))
                        .map(|route| OrganizationOperation::RemoveRoute { id: route.id })
                }),
            "org-back" => {
                state.apply_organization_intent(lease.context, OrganizationIntent::Leave);
                None
            }
            _ => None,
        };
        if let Some(operation) = operation {
            state.queue_organization(lease.context, operation);
        }
        true
    }
}

fn selected_edge(
    document: &BlueprintEditor,
    wire: Option<(NodeId, BlueprintPinId)>,
) -> Option<&blueprint_editor::BlueprintConnection> {
    let (node, pin) = wire?;
    let index = document.node(node)?.pin_index(pin)?;
    document
        .connections
        .iter()
        .find(|edge| edge.to_node == node && edge.to_pin == index)
}
fn selection_bounds(document: &BlueprintEditor, nodes: &[NodeId]) -> Option<([f32; 2], [f32; 2])> {
    if nodes.is_empty() {
        return None;
    }
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for id in nodes {
        let node = document.node(*id)?;
        min.x = min.x.min(node.position.x);
        min.y = min.y.min(node.position.y);
        max.x = max.x.max(node.position.x + node.size.x);
        max.y = max.y.max(node.position.y + node.size.y);
    }
    min -= Vec2::new(24., 44.);
    max += Vec2::splat(24.);
    Some(([min.x, min.y], [max.x - min.x, max.y - min.y]))
}

impl View {
    pub(super) fn cancel_organization_point(&mut self) {
        if self.organization_point_draft.take().is_some() {
            self.state.borrow_mut().organization_point_draft = false;
            self.release_pointer_pending = true;
            self.dirty = true;
        }
    }
    pub(super) fn retire_stale_organization_point(&mut self) {
        let stale = self.organization_point_draft.as_ref().is_some_and(|draft| {
            let state = self.state.borrow();
            state.context != Some(draft.context)
                || state.geometry != Some(draft.geometry)
                || state.read_only
                || state.busy
        });
        if stale {
            self.cancel_organization_point();
        }
    }
    pub(super) fn handle_organization_point(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if self.organization_point_draft.is_some() {
            match pointer.phase {
                editor_input::PointerPhase::Update => {
                    let draft = self.organization_point_draft.as_mut().unwrap();
                    if let Some(point) = draft.geometry.screen_to_document(pointer.position)
                        && point.x.abs() <= 10_000_000.
                        && point.y.abs() <= 10_000_000.
                    {
                        draft.route.points[draft.index] = [point.x, point.y];
                        self.dirty = true;
                    }
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::End => {
                    let draft = self.organization_point_draft.take().unwrap();
                    let mut state = self.state.borrow_mut();
                    state.organization_point_draft = false;
                    if draft.route.points[draft.index] != draft.original {
                        state.queue_organization(
                            draft.context,
                            OrganizationOperation::PutRoute { route: draft.route },
                        );
                    }
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave => {
                    self.cancel_organization_point();
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                _ => return true,
            }
        }
        if pointer.phase != editor_input::PointerPhase::Begin
            || pointer.button != eui::PointerButton::Primary
            || self.gesture.is_some()
            || self.field.is_some()
        {
            return false;
        }
        let context = self
            .state
            .borrow()
            .context
            .filter(|context| self.editable(*context));
        let Some(context) = context else {
            return false;
        };
        let Some(geometry) = self.capture_gesture_geometry(context) else {
            return false;
        };
        let scope = self.state.borrow().group_scope;
        let target = document
            .presentation
            .routes
            .values()
            .rev()
            .filter(|route| route.name.is_none())
            .filter(|route| {
                document.connections.iter().any(|edge| {
                    projection::connection_data(document, edge).as_ref() == Some(&route.connection)
                        && projection::wire_endpoints(
                            document,
                            scope,
                            edge,
                            Vec2::ZERO,
                            Vec2::ZERO,
                            Vec2::ZERO,
                            1.,
                        )
                        .is_some()
                })
            })
            .find_map(|route| {
                route
                    .points
                    .iter()
                    .enumerate()
                    .find(|(_, p)| {
                        let point = geometry.origin + Vec2::new(p[0], p[1]) * geometry.scale;
                        point.distance(pointer.position) <= (6. * geometry.scale).max(6.)
                    })
                    .map(|(index, p)| (route.clone(), index, *p))
            });
        let Some((route, index, original)) = target else {
            return false;
        };
        self.organization_point_draft = Some(OrganizationPointDraft {
            context,
            geometry,
            route,
            index,
            original,
        });
        self.state.borrow_mut().organization_point_draft = true;
        ctx.capture_pointer();
        ctx.request_focus();
        ctx.request_paint();
        ctx.stop_propagation();
        true
    }
    pub(super) fn draw_organized_wire_hover(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        edge: &blueprint_editor::BlueprintConnection,
        origin: Vec2,
        scale: f32,
    ) {
        let (Some(from), Some(to)) = (document.node(edge.from_node), document.node(edge.to_node))
        else {
            return;
        };
        let start = self.pin_position(from, edge.from_pin, origin, scale);
        let end = self.pin_position(to, edge.to_pin, origin, scale);
        if let Some((start, end)) = projection::wire_endpoints(
            document,
            self.state.borrow().group_scope,
            edge,
            start,
            end,
            origin,
            scale,
        ) {
            BlueprintPaint::draw_routed_wire(
                renderer,
                start,
                end,
                edge.data_type,
                projection::route_for_edge(document, edge),
                origin,
                scale,
                true,
            );
        }
    }
    pub(super) fn organization_context_release(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        let Some((start, context)) = self.organization_secondary_start else {
            return false;
        };
        if pointer.phase == editor_input::PointerPhase::Update
            && pointer.position.distance(start) > 4.
            || matches!(
                pointer.phase,
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave
            )
            || self.state.borrow().context != Some(context)
        {
            self.organization_secondary_start = None;
            return false;
        }
        if pointer.phase != editor_input::PointerPhase::End
            || pointer.button != eui::PointerButton::Secondary
        {
            return false;
        }
        self.organization_secondary_start = None;
        if pointer.position.distance(start) > 4. {
            return false;
        }
        self.drag = None;
        self.gesture = None;
        ctx.release_pointer();
        let (origin, scale) = self.transform(document);
        let target = document
            .presentation
            .groups
            .values()
            .find(|g| {
                g.parent == self.state.borrow().group_scope
                    && contains(projection::group_rect(g, origin, scale), start)
            })
            .map(|g| g.id)
            .or_else(|| {
                document
                    .presentation
                    .comments
                    .values()
                    .rev()
                    .find(|c| {
                        let p = origin + Vec2::new(c.position[0], c.position[1]) * scale;
                        contains(
                            Rect::from_min_max(p, p + Vec2::new(c.size[0], 30.) * scale),
                            start,
                        )
                    })
                    .map(|c| c.id)
            });
        if let Some(id) = target {
            self.state.borrow_mut().selected_presentation = Some(id);
        }
        let wire = self
            .hit_wire(document, start, origin, scale)
            .and_then(|(node, pin)| {
                document
                    .node(node)
                    .and_then(|n| n.pin_id(pin))
                    .map(|pin| (node, pin))
            });
        if let Some(wire) = wire {
            self.state.borrow_mut().selected_wire = Some(wire);
        }
        if self.open_organization_menu(start) {
            ctx.request_layout();
            ctx.request_focus_for(self.organization_menu.id());
            ctx.stop_propagation();
            return true;
        }
        false
    }
    pub(super) fn sync_organization_controls(&mut self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let state = self.state.borrow();
        if self.presented_group_scope != state.group_scope {
            self.presented_group_scope = state.group_scope;
            self.fitted.set(None);
            self.pan = Vec2::ZERO;
            self.zoom = 1.;
            self.hovered_node = None;
            self.hovered_value = None;
            self.hovered_pin = None;
            self.hovered_wire = None;
            self.gesture = None;
            self.deferred_drag = None;
            self.queued_drags.clear();
            self.marquee = None;
            *self.wire_hit_cache.get_mut() = Default::default();
            self.last_organization_click = None;
        }
        let view_key = state
            .context
            .map(BlueprintEditContext::view_key)
            .or(state.graph_owner);
        if self.organization_controls.view_key != view_key {
            self.organization_controls =
                OrganizationControls::new(state.context, &self.event_once_theme);
        }
        self.organization_controls.context = state.context;
        self.organization_controls.view_key = view_key;
        if self.presented_layout_generation != state.organization_layout_generation {
            self.presented_layout_generation = state.organization_layout_generation;
            self.fitted.set(None);
        }
        self.organization_controls.sync(&state);
        self.organization_controls.arrange(self.bounds);
        drop(state);
        self.sync_organization_properties_controls();
    }
    pub(super) fn publish_organization_controls(&self) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        let mut state = self.state.borrow_mut();
        state.organization_controls = state
            .geometry
            .filter(|g| Some(g.context) == self.organization_controls.context)
            .map(|geometry| OrganizationControlLease {
                context: geometry.context,
                scope: state.group_scope,
                extraction: state.document.as_ref().and_then(|document| {
                    projection::extraction_nodes(
                        document,
                        state.group_scope,
                        &state.selected_nodes,
                        state.selected_presentation,
                    )
                }),
                geometry,
                nodes: state.selected_nodes.clone(),
                selected: state.selected_presentation,
                wire: state.selected_wire,
                ids: [
                    "org-layout",
                    "org-layout-confirm",
                    "org-layout-cancel",
                    "org-comment-members",
                    "org-title",
                    "org-align",
                    "org-distribute",
                    "org-comment",
                    "org-collapse",
                    "org-expand",
                    "org-tunnel",
                    "org-back",
                    "org-rename",
                    "org-remove",
                    "org-extract",
                    "org-properties",
                ]
                .into_iter()
                .filter_map(|key| {
                    self.organization_controls
                        .template
                        .id(key)
                        .map(|id| (key, id))
                })
                .collect(),
            });
    }
    pub(super) fn organization_menu_valid(&self) -> bool {
        let state = self.state.borrow();
        state.organization_menu.as_ref().is_some_and(|lease| {
            state.context == Some(lease.context)
                && state.group_scope == lease.scope
                && state.geometry == Some(lease.geometry)
                && !state.busy
        })
    }
    pub(super) fn open_organization_menu(&mut self, position: Vec2) -> bool {
        let state = self.state.borrow();
        let Some(geometry) = state.geometry.filter(|g| g.widget == self.id) else {
            return false;
        };
        if state.busy
            || self.gesture.is_some()
            || self.drag.is_some()
            || self.marquee.is_some()
            || self.field.is_some()
        {
            return false;
        }
        let Some(document) = state.document.as_ref() else {
            return false;
        };
        let mut items = vec![];
        self.organization_menu = eui::ContextMenu::themed();
        self.organization_menu.apply_theme(&self.event_once_theme);
        let mut add = |label: &str, enabled: bool, intent: OrganizationIntent| {
            use cell_icons::builtin::editor as icons;
            let icon = match label {
                "左对齐" => icons::ALIGN_LEFT,
                "水平居中" => icons::ALIGN_CENTER_X,
                "右对齐" => icons::ALIGN_RIGHT,
                "顶部对齐" => icons::ALIGN_TOP,
                "垂直居中" => icons::ALIGN_CENTER_Y,
                "底部对齐" => icons::ALIGN_BOTTOM,
                "水平等距" => icons::DISTRIBUTE_HORIZONTAL,
                "垂直等距" => icons::DISTRIBUTE_VERTICAL,
                "为选区添加注释" | "删除注释" => icons::COMMENT,
                "折叠为命名区块" => icons::COLLAPSE_NODES,
                "进入区块" | "展开区块" => icons::EXPAND_NODES,
                "抽取纯函数" => icons::FUNCTION_PURE,
                "抽取函数" | "抽取异步任务" => icons::EXTRACT_FUNCTION,
                "恢复普通连线" => icons::REROUTE,
                _ => icons::FUNCTION,
            };
            let mut item = eui::MenuItem::new(label).with_icon_ref(icon);
            item.enabled = enabled;
            let id = self.organization_menu.add_item(item);
            items.push((id, intent));
        };
        let writable = !state.read_only;
        if let Some(id) = state.group_scope
            && let Some(group) = document.presentation.groups.get(&id)
        {
            for node in document.nodes.iter().filter(|node| {
                group.members.contains(&node.id) && state.selected_nodes.contains(&node.id)
            }) {
                for index in 0..node.pin_count() {
                    let (Some(pin), Some(identity)) = (node.pin(index), node.pin_id(index)) else {
                        continue;
                    };
                    let reference = blueprint_editor::GroupPin {
                        node: node.id,
                        pin: identity,
                    };
                    let exposed = document
                        .presentation
                        .group_pins
                        .get(&id)
                        .is_some_and(|pins| pins.contains(&reference));
                    let side = if pin.direction == PinDirection::Output {
                        "输出"
                    } else {
                        "输入"
                    };
                    let action = if exposed {
                        "取消主动暴露"
                    } else {
                        "添加"
                    };
                    add(
                        &format!("{action}{side}引脚：{} / {}", node.title, pin.label),
                        writable,
                        OrganizationIntent::Edit(OrganizationOperation::SetGroupPin {
                            group: id,
                            pin: reference,
                            exposed: !exposed,
                        }),
                    );
                }
            }
        }
        for (label, nodes) in [
            ("预览整理选区", state.selected_nodes.clone()),
            ("预览整理整个图", vec![]),
        ] {
            add(
                label,
                !document.nodes.is_empty(),
                OrganizationIntent::Preview(OrganizationOperation::AutoArrange {
                    nodes,
                    axis: OrganizationAxis::Horizontal,
                    spacing: [100., 60.],
                }),
            );
        }
        for (label, alignment) in [
            ("左对齐", Alignment::Left),
            ("水平居中", Alignment::Center),
            ("右对齐", Alignment::Right),
            ("顶部对齐", Alignment::Top),
            ("垂直居中", Alignment::Middle),
            ("底部对齐", Alignment::Bottom),
        ] {
            add(
                label,
                writable && state.selected_nodes.len() >= 2,
                OrganizationIntent::Edit(OrganizationOperation::Align {
                    nodes: state.selected_nodes.clone(),
                    alignment,
                }),
            );
        }
        for (label, axis) in [
            ("水平等距", OrganizationAxis::Horizontal),
            ("垂直等距", OrganizationAxis::Vertical),
        ] {
            add(
                label,
                writable && state.selected_nodes.len() >= 3,
                OrganizationIntent::Edit(OrganizationOperation::Distribute {
                    nodes: state.selected_nodes.clone(),
                    axis,
                }),
            );
        }
        let extraction = projection::extraction_nodes(
            document,
            state.group_scope,
            &state.selected_nodes,
            state.selected_presentation,
        );
        for (label, task, pure) in [
            ("抽取纯函数", false, true),
            ("抽取函数", false, false),
            ("抽取异步任务", true, false),
        ] {
            let name = if state.organization_title.trim().is_empty() {
                "新函数".to_string()
            } else {
                state.organization_title.clone()
            };
            add(
                label,
                writable && extraction.is_some(),
                OrganizationIntent::Extract {
                    nodes: extraction.clone().unwrap_or_default(),
                    name,
                    task,
                    pure,
                },
            );
        }
        if let Some((position, size)) = selection_bounds(document, &state.selected_nodes) {
            let title = state.organization_title.trim();
            let title = if title.is_empty() { "区块" } else { title };
            add(
                "为选区添加注释",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::PutComment {
                    comment: CommentBox {
                        id: new_presentation_id(),
                        title: title.into(),
                        position,
                        size,
                        color: [0.22, 0.43, 0.58, 0.18],
                        members: state.selected_nodes.clone(),
                    },
                }),
            );
            add(
                "折叠为命名区块",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::Collapse {
                    group: CollapsedGroup {
                        id: new_presentation_id(),
                        title: title.into(),
                        members: state.selected_nodes.clone(),
                        parent: state.group_scope,
                        position,
                        size: [240., 110.],
                    },
                }),
            );
        }
        if let Some(id) = state
            .selected_presentation
            .filter(|id| document.presentation.groups.contains_key(id))
        {
            add("进入区块", true, OrganizationIntent::Enter(id));
            add(
                "展开区块",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::Expand { id }),
            );
        }
        if let Some(id) = state
            .selected_presentation
            .filter(|id| document.presentation.comments.contains_key(id))
        {
            add(
                "删除注释",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::RemoveComment { id }),
            );
        }
        if let Some(route) = selected_edge(document, state.selected_wire)
            .and_then(|e| projection::route_for_edge(document, e))
        {
            add(
                "恢复普通连线",
                writable,
                OrganizationIntent::Edit(OrganizationOperation::RemoveRoute { id: route.id }),
            );
        }
        if state.group_scope.is_some() {
            add("返回上层", true, OrganizationIntent::Leave);
        }
        drop(add);
        let size = self.organization_menu.preferred_size();
        let origin = Vec2::new(
            position
                .x
                .min(self.bounds.max.x - size.x)
                .max(self.bounds.min.x),
            position
                .y
                .min(self.bounds.max.y - size.y)
                .max(self.bounds.min.y),
        );
        self.organization_menu.layout(origin, size);
        self.organization_menu.set_visible(true);
        let scope = state.group_scope;
        drop(state);
        self.state.borrow_mut().organization_menu = Some(OrganizationMenuLease {
            context: geometry.context,
            scope,
            geometry,
            menu: self.organization_menu.id(),
            items,
        });
        self.dirty = true;
        true
    }
    pub(super) fn organization_pointer_begin(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if pointer.phase != editor_input::PointerPhase::Begin
            || pointer.button != eui::PointerButton::Primary
            || !matches!(self.kind, Kind::Canvas)
        {
            return false;
        }
        let (origin, scale) = self.transform(document);
        let scope = self.state.borrow().group_scope;
        // Sockets are real-Pin aliases; let the ordinary wire intent handle them.
        if self
            .hit_pin(document, pointer.position, origin, scale)
            .is_some()
        {
            return false;
        }
        if let Some(group) = scope.and_then(|id| document.presentation.groups.get(&id))
            && [false, true].into_iter().any(|output| {
                contains(
                    projection::interface_rect(document, group, output, origin, scale),
                    pointer.position,
                )
            })
        {
            // Boundary cards have no logical NodeId and cannot be deleted or moved
            // by ordinary node gestures. Their parameters bind through the menu.
            ctx.request_focus();
            ctx.stop_propagation();
            return true;
        }
        let group = document
            .presentation
            .groups
            .values()
            .rev()
            .filter(|g| g.parent == scope)
            .find(|g| contains(projection::group_rect(g, origin, scale), pointer.position))
            .map(|g| g.id);
        if let Some(id) = group {
            let hit = OrganizationHit::Group(id);
            let double = self
                .last_organization_click
                .is_some_and(|(last, at, point)| {
                    last == hit
                        && at.elapsed().as_millis() <= 450
                        && point.distance(pointer.position) <= 8.
                });
            self.last_organization_click = Some((hit, Instant::now(), pointer.position));
            let mut state = self.state.borrow_mut();
            if let Some(context) = state.context {
                if double {
                    state.apply_organization_intent(context, OrganizationIntent::Enter(id));
                } else {
                    state.selected_presentation = Some(id);
                    state.select_target(None, editor_input::SelectionIntent::Replace);
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            drop(state);
            if !double {
                self.begin_group_region(id, pointer.position, document);
            }
            if self
                .organization_region_draft
                .as_ref()
                .is_some_and(|draft| !draft.submitted)
            {
                ctx.capture_pointer();
            }
            self.sync_organization_controls();
            ctx.request_focus();
            ctx.request_layout();
            ctx.stop_propagation();
            return true;
        }
        let on_node = document
            .nodes
            .iter()
            .any(|n| contains(self.node_rect(n, origin, scale), pointer.position));
        if !on_node
            && let Some((node, pin)) = self.hit_wire(document, pointer.position, origin, scale)
        {
            let hit = OrganizationHit::Wire(node, pin);
            let double = self
                .last_organization_click
                .is_some_and(|(last, at, point)| {
                    last == hit
                        && at.elapsed().as_millis() <= 450
                        && point.distance(pointer.position) <= 8.
                });
            self.last_organization_click = Some((hit, Instant::now(), pointer.position));
            if double {
                let context = self.state.borrow().context;
                if let Some(context) = context
                    && let Some(edge) = document
                        .connections
                        .iter()
                        .find(|e| e.to_node == node && e.to_pin == pin)
                    && let Some(connection) = projection::connection_data(document, edge)
                {
                    let mut route = projection::route_for_edge(document, edge)
                        .cloned()
                        .unwrap_or(WireRoute {
                            id: new_presentation_id(),
                            connection,
                            points: vec![],
                            name: None,
                        });
                    if route.points.len() < blueprint_editor::organization::MAX_ROUTE_POINTS {
                        let from = document.node(edge.from_node).unwrap();
                        let to = document.node(edge.to_node).unwrap();
                        let start = self.pin_position(from, edge.from_pin, origin, scale);
                        let end = self.pin_position(to, edge.to_pin, origin, scale);
                        let Some((start, end)) = projection::wire_endpoints(
                            document, scope, edge, start, end, origin, scale,
                        ) else {
                            return false;
                        };
                        let start = (start - origin) / scale;
                        let end = (end - origin) / scale;
                        let point = (pointer.position - origin) / scale;
                        route.points = projection::insert_route_point(&route, start, end, point);
                        self.state
                            .borrow_mut()
                            .queue_organization(context, OrganizationOperation::PutRoute { route });
                    }
                }
                ctx.request_focus();
                ctx.request_paint();
                ctx.stop_propagation();
                return true;
            }
        } else {
            self.last_organization_click = None;
            let comment = document
                .presentation
                .comments
                .values()
                .rev()
                .find(|comment| {
                    let p = origin + Vec2::new(comment.position[0], comment.position[1]) * scale;
                    contains(
                        Rect::from_min_max(p, p + Vec2::new(comment.size[0], 30.) * scale),
                        pointer.position,
                    )
                });
            if !on_node && let Some(comment) = comment {
                let mut state = self.state.borrow_mut();
                state.selected_presentation = Some(comment.id);
                state.select_target(None, editor_input::SelectionIntent::Replace);
                state.epoch = state.epoch.wrapping_add(1);
                drop(state);
                self.begin_comment_region(comment, pointer.position, document);
                if self
                    .organization_region_draft
                    .as_ref()
                    .is_some_and(|draft| !draft.submitted)
                {
                    ctx.capture_pointer();
                }
                self.sync_organization_controls();
                ctx.request_focus();
                ctx.request_paint();
                ctx.stop_propagation();
                return true;
            }
            self.state.borrow_mut().selected_presentation = None;
        }
        false
    }
    pub(super) fn draw_organization_comments(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        let state = self.state.borrow();
        for comment in document.presentation.comments.values() {
            let preview = self.organization_comment_preview(comment);
            let comment = &preview;
            if !comment.members.is_empty()
                && !comment
                    .members
                    .iter()
                    .any(|id| projection::node_visible(document, state.group_scope, *id))
            {
                continue;
            }
            if state.group_scope.is_some_and(|id| {
                !document
                    .presentation
                    .groups
                    .get(&id)
                    .is_some_and(|g| comment.members.iter().any(|n| g.members.contains(n)))
            }) {
                continue;
            }
            let position = self.presented_comment(comment);
            let p = origin + Vec2::new(position[0], position[1]) * scale;
            let rect =
                Rect::from_min_max(p, p + Vec2::new(comment.size[0], comment.size[1]) * scale);
            if !rects_overlap(rect, self.bounds) {
                continue;
            }
            let c = comment
                .color
                .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            renderer.draw_rounded_rect(
                rect,
                6. * scale,
                Some(Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])),
                Some(stroke(
                    if state.selected_presentation == Some(comment.id) {
                        Color32::white()
                    } else {
                        Color32::from_rgba_unmultiplied(c[0], c[1], c[2], 180)
                    },
                    1.,
                )),
            );
            renderer.push_clip(rect);
            text(
                renderer,
                p + Vec2::new(10., 8.) * scale,
                &comment.title,
                13. * scale,
            );
            renderer.pop_clip();
        }
    }
    pub(super) fn draw_organization_groups(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        origin: Vec2,
        scale: f32,
    ) {
        let state = self.state.borrow();
        let positions = self.organization_group_positions(document);
        let sizes = self.organization_group_size_preview();
        for group in document
            .presentation
            .groups
            .values()
            .filter(|g| g.parent == state.group_scope)
        {
            let preview = self.organization_group_preview(group);
            let group = &preview;
            let position = positions.get(&group.id).copied().unwrap_or(group.position);
            let min = origin + Vec2::new(position[0], position[1]) * scale;
            let rect =
                Rect::from_min_max(min, min + Vec2::new(group.size[0], group.size[1]) * scale);
            renderer.draw_rounded_rect(
                rect,
                7. * scale,
                Some(Color32::from_rgb(37, 52, 64)),
                Some(stroke(
                    if state.selected_presentation == Some(group.id) {
                        Color32::white()
                    } else {
                        Color32::from_rgb(102, 164, 184)
                    },
                    1.5,
                )),
            );
            renderer.push_clip(rect);
            text(
                renderer,
                rect.min + Vec2::new(12., 12.) * scale,
                &group.title,
                14. * scale,
            );
            text(
                renderer,
                rect.min + Vec2::new(12., 40.) * scale,
                &format!("{} 个节点 · 双击进入", group.members.len()),
                11. * scale,
            );
            renderer.pop_clip();
            for output in [false, true] {
                for (id, index) in projection::group_pins(document, group, output) {
                    let Some(node) = document.node(id) else {
                        continue;
                    };
                    let Some(pin) = node.pin(index) else {
                        continue;
                    };
                    let Some(point) = projection::group_socket(
                        document,
                        group,
                        output,
                        id,
                        index,
                        position,
                        sizes.get(&group.id).copied().unwrap_or(group.size),
                        origin,
                        scale,
                    ) else {
                        continue;
                    };
                    renderer.draw_circle(
                        point,
                        (4. * scale).max(2.),
                        Some(crate::blueprint_paint::pin_color(pin.data_type)),
                        None,
                    );
                    let p = if output {
                        point - Vec2::new(110., 15.) * scale
                    } else {
                        point + Vec2::new(8., -15.) * scale
                    };
                    renderer.push_clip(rect);
                    text(
                        renderer,
                        p,
                        &format!("{} / {}", node.title, pin.label),
                        10. * scale,
                    );
                    renderer.pop_clip();
                }
            }
        }
        if let Some(id) = state.group_scope {
            if let Some(group) = document.presentation.groups.get(&id) {
                for output in [false, true] {
                    let rect = projection::interface_rect(document, group, output, origin, scale);
                    let pins = projection::group_pins(document, group, output);
                    renderer.draw_rounded_rect(
                        rect,
                        7. * scale,
                        Some(Color32::from_rgb(37, 52, 64)),
                        Some(stroke(Color32::from_rgb(102, 164, 184), 1.5)),
                    );
                    renderer.push_clip(rect);
                    text(
                        renderer,
                        rect.min + Vec2::new(12., 12.) * scale,
                        if output { "输出" } else { "输入" },
                        14. * scale,
                    );
                    text(
                        renderer,
                        rect.min + Vec2::new(12., 36.) * scale,
                        &format!("{} 个引脚", pins.len()),
                        11. * scale,
                    );
                    renderer.pop_clip();
                    for (node_id, index) in pins {
                        let Some(node) = document.node(node_id) else {
                            continue;
                        };
                        let Some(pin) = node.pin(index) else {
                            continue;
                        };
                        let Some(point) = projection::interface_socket(
                            document, group, output, node_id, index, origin, scale,
                        ) else {
                            continue;
                        };
                        let crosses = document.connections.iter().any(|edge| {
                            if output {
                                edge.from_node == node_id
                                    && edge.from_pin == index
                                    && !group.members.contains(&edge.to_node)
                            } else {
                                edge.to_node == node_id
                                    && edge.to_pin == index
                                    && !group.members.contains(&edge.from_node)
                            }
                        });
                        // Unconnected exposures get a view-only binding stub.
                        // Connected crossings are already drawn from their real edge.
                        if !crosses {
                            let inner = self.pin_position(node, index, origin, scale);
                            let (from, to) = if output {
                                (inner, point)
                            } else {
                                (point, inner)
                            };
                            BlueprintPaint::draw_routed_wire(
                                renderer,
                                from,
                                to,
                                pin.data_type,
                                None,
                                origin,
                                scale,
                                false,
                            );
                        }
                        renderer.draw_circle(
                            point,
                            (4. * scale).max(2.),
                            Some(crate::blueprint_paint::pin_color(pin.data_type)),
                            None,
                        );
                        renderer.push_clip(rect);
                        text(
                            renderer,
                            Vec2::new(rect.min.x + 12. * scale, point.y - 7. * scale),
                            &format!("{} / {}", node.title, pin.label),
                            11. * scale,
                        );
                        renderer.pop_clip();
                    }
                }
            }
            let mut titles = vec![];
            let mut cursor = Some(id);
            while let Some(id) = cursor {
                if titles.len() >= 64 {
                    break;
                }
                let Some(group) = document.presentation.groups.get(&id) else {
                    break;
                };
                titles.push(group.title.as_str());
                cursor = group.parent;
            }
            titles.reverse();
            let label = format!("主画布 / {}", titles.join(" / "));
            text(
                renderer,
                self.bounds.min + Vec2::new(12., self.organization_controls.height() + 2.),
                &label,
                12.,
            );
        }
    }
}

#[cfg(test)]
#[path = "blueprint_organization_tests.rs"]
mod tests;
