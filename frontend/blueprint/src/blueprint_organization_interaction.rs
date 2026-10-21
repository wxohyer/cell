//! Bounded view Drafts for arrangement and real-member container dragging.
use super::*;
use std::collections::BTreeMap;

pub(crate) struct OrganizationLayoutDraft {
    pub(super) context: BlueprintEditContext,
    pub(super) scope: Option<PresentationId>,
    pub(super) operation: OrganizationOperation,
    basis: Arc<BlueprintEditor>,
    positions: BTreeMap<NodeId, Vec2>,
    groups: BTreeMap<PresentationId, [f32; 2]>,
}
#[derive(Clone, Copy)]
enum RegionTarget {
    Group(PresentationId),
    Comment(PresentationId),
}
pub(crate) struct OrganizationRegionDraft {
    target: RegionTarget,
    context: BlueprintEditContext,
    geometry: CanvasGeometry,
    down: Vec2,
    delta: Vec2,
    members: BTreeMap<NodeId, Vec2>,
    target_origin: [f32; 2],
    groups: BTreeMap<PresentationId, [f32; 2]>,
    final_target: Option<[f32; 2]>,
    final_groups: Option<BTreeMap<PresentationId, [f32; 2]>>,
    action: Option<BlueprintEditAction>,
    accepted: bool,
    cleared_edits_generation: u64,
    pub(crate) submitted: bool,
    rejected_generation: u64,
}

impl State {
    pub(crate) fn preview_organization(
        &mut self,
        context: BlueprintEditContext,
        mut operation: OrganizationOperation,
    ) -> bool {
        if self.context != Some(context)
            || self.busy
            || self.organization_region_active
            || self.organization_point_draft
            || self.organization_properties.is_some()
        {
            return false;
        }
        let Some(document) = &self.document else {
            return false;
        };
        if let OrganizationOperation::AutoArrange { nodes, .. } = &mut operation
            && let Some(scope) = self.group_scope
        {
            let Some(members) = projection::group_members(document, scope) else {
                return false;
            };
            if nodes.is_empty() {
                *nodes = members;
            } else if nodes.iter().any(|node| !members.contains(node)) {
                return false;
            }
        }
        let result = document
            .to_graph_data()
            .map_err(|error| format!("{error:?}"))
            .and_then(|graph| {
                blueprint_editor::organization::reduce_organization(&graph, &operation)
                    .map_err(|error| error.to_string())
            });
        match result {
            Ok(presentation) => {
                self.organization_layout = Some(OrganizationLayoutDraft {
                    context,
                    scope: self.group_scope,
                    operation,
                    basis: document.clone(),
                    positions: presentation
                        .nodes
                        .into_iter()
                        .map(|(id, p)| (id, Vec2::new(p.position[0], p.position[1])))
                        .collect(),
                    groups: presentation
                        .groups
                        .into_iter()
                        .map(|(id, g)| (id, g.position))
                        .collect(),
                });
                self.organization_layout_generation =
                    self.organization_layout_generation.wrapping_add(1);
                self.epoch = self.epoch.wrapping_add(1);
                true
            }
            Err(error) => {
                self.status = error;
                false
            }
        }
    }
    pub(crate) fn cancel_layout_preview(&mut self) {
        self.organization_layout = None;
        self.organization_layout_generation = self.organization_layout_generation.wrapping_add(1);
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub(crate) fn refresh_layout_basis(
        &mut self,
        context: BlueprintEditContext,
        document: &Arc<BlueprintEditor>,
    ) {
        let keep = self.organization_layout.as_ref().is_some_and(|draft| {
            draft.context == context
                && draft.scope == self.group_scope
                && crate::organization_view::same_geometry(&draft.basis, document)
        });
        if keep {
            let draft = self.organization_layout.as_mut().unwrap();
            draft.context = context;
            draft.basis = document.clone();
        } else if self.organization_layout.is_some() {
            self.cancel_layout_preview();
        }
    }
}
impl BlueprintViews {
    pub fn preview_auto_arrange(
        &self,
        context: BlueprintEditContext,
        nodes: Vec<NodeId>,
        axis: OrganizationAxis,
    ) -> bool {
        self.state.borrow_mut().preview_organization(
            context,
            OrganizationOperation::AutoArrange {
                nodes,
                axis,
                spacing: [100., 60.],
            },
        )
    }
    pub fn cancel_organization_preview(&self) {
        self.state.borrow_mut().cancel_layout_preview();
    }
    pub fn confirm_organization_preview(&self) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(preview) = state.organization_layout.take() else {
            return false;
        };
        if !state.queue_organization(preview.context, preview.operation.clone()) {
            state.organization_layout = Some(preview);
            return false;
        }
        state.organization_layout_generation = state.organization_layout_generation.wrapping_add(1);
        true
    }
}
impl View {
    #[cfg(test)]
    pub(crate) fn organization_region_geometry_for_test(&self) -> Option<CanvasGeometry> {
        self.organization_region_draft
            .as_ref()
            .map(|draft| draft.geometry)
    }
    pub(crate) fn organization_node_position(&self, node: NodeId) -> Option<Vec2> {
        if let Some(draft) = &self.organization_region_draft
            && let Some(position) = draft.members.get(&node)
        {
            return Some(*position + draft.delta);
        }
        let state = self.state.borrow();
        state
            .organization_layout
            .as_ref()
            .filter(|draft| state.context == Some(draft.context))
            .and_then(|draft| draft.positions.get(&node))
            .copied()
    }
    pub(crate) fn organization_group_positions(
        &self,
        _document: &BlueprintEditor,
    ) -> BTreeMap<PresentationId, [f32; 2]> {
        if let Some(draft) = &self.organization_region_draft {
            if let Some(groups) = &draft.final_groups {
                return groups.clone();
            }
            return draft
                .groups
                .iter()
                .map(|(id, position)| {
                    (
                        *id,
                        [position[0] + draft.delta.x, position[1] + draft.delta.y],
                    )
                })
                .collect();
        }
        self.state
            .borrow()
            .organization_layout
            .as_ref()
            .map_or_else(Default::default, |draft| draft.groups.clone())
    }
    pub(crate) fn presented_comment(&self, comment: &CommentBox) -> [f32; 2] {
        if let Some(draft) = &self.organization_region_draft
            && matches!(draft.target, RegionTarget::Comment(id) if id == comment.id)
        {
            return draft.final_target.unwrap_or([
                draft.target_origin[0] + draft.delta.x,
                draft.target_origin[1] + draft.delta.y,
            ]);
        }
        comment.position
    }
    pub(crate) fn cancel_organization_region(&mut self, including_submitted: bool) {
        if self
            .organization_region_draft
            .as_ref()
            .is_some_and(|draft| including_submitted || !draft.submitted)
        {
            self.organization_region_draft = None;
            self.state.borrow_mut().organization_region_active = false;
            self.release_pointer_pending = true;
            self.dirty = true;
        }
    }
    pub(crate) fn retire_stale_organization_region(&mut self) {
        let stale = self
            .organization_region_draft
            .as_mut()
            .is_some_and(|draft| {
                let state = self.state.borrow();
                if !draft.submitted {
                    return state.context != Some(draft.context)
                        || state.geometry != Some(draft.geometry)
                        || state.busy
                        || state.read_only;
                }
                if state.read_only
                    || state.rejected_generation != draft.rejected_generation
                    || state
                        .context
                        .is_some_and(|ctx| !ctx.same_graph(draft.context))
                {
                    return true;
                }
                if let Some((action, accepted)) = &state.pointer_submission_ack
                    && draft.action.as_ref().is_some_and(|queued| {
                        queued.context == action.context && queued.kind == action.kind
                    })
                {
                    if !accepted {
                        return true;
                    }
                    draft.accepted = true;
                }
                // Queueing is not Session acceptance. A cancelled queue cannot deliver.
                if !draft.accepted
                    && state.cleared_edits_generation != draft.cleared_edits_generation
                {
                    return true;
                }
                let Some(document) = state.document.as_ref() else {
                    return true;
                };
                let target = match draft.target {
                    RegionTarget::Group(id) => {
                        document.presentation.groups.get(&id).map(|g| g.position)
                    }
                    RegionTarget::Comment(id) => {
                        document.presentation.comments.get(&id).map(|c| c.position)
                    }
                };
                let Some(target) = target else {
                    return true;
                };
                // Unrelated revisions must not retire a pending position preview.
                state
                    .author_context
                    .is_some_and(|ctx| ctx != draft.context && ctx.same_graph(draft.context))
                    && Some(target) == draft.final_target
                    && draft.members.iter().all(|(id, p)| {
                        document
                            .node(*id)
                            .is_some_and(|node| node.position == *p + draft.delta)
                    })
                    && draft.final_groups.as_ref().is_some_and(|groups| {
                        groups.iter().all(|(id, position)| {
                            document
                                .presentation
                                .groups
                                .get(id)
                                .is_some_and(|group| group.position == *position)
                        })
                    })
            });
        if stale {
            self.cancel_organization_region(true);
        }
    }
    fn begin_region(
        &mut self,
        target: RegionTarget,
        members: &[NodeId],
        point: Vec2,
        document: &BlueprintEditor,
    ) {
        let context = self
            .state
            .borrow()
            .context
            .filter(|context| self.editable(*context));
        let Some(context) = context else {
            return;
        };
        let Some(geometry) = self.capture_gesture_geometry(context) else {
            return;
        };
        let target_origin = match target {
            RegionTarget::Group(id) => document.presentation.groups.get(&id).map(|g| g.position),
            RegionTarget::Comment(id) => {
                document.presentation.comments.get(&id).map(|c| c.position)
            }
        };
        let Some(target_origin) = target_origin else {
            return;
        };
        let groups = document
            .presentation
            .groups
            .values()
            .filter(|group| {
                !group.members.is_empty() && group.members.iter().all(|id| members.contains(id))
            })
            .map(|group| (group.id, group.position))
            .collect();
        let originals = members
            .iter()
            .filter_map(|id| document.node(*id).map(|node| (*id, node.position)))
            .collect();
        let state = self.state.borrow();
        let rejected_generation = state.rejected_generation;
        let cleared_edits_generation = state.cleared_edits_generation;
        drop(state);
        self.organization_region_draft = Some(OrganizationRegionDraft {
            target,
            context,
            geometry,
            down: point,
            delta: Vec2::ZERO,
            members: originals,
            target_origin,
            groups,
            final_target: None,
            final_groups: None,
            action: None,
            accepted: false,
            cleared_edits_generation,
            submitted: false,
            rejected_generation,
        });
        self.state.borrow_mut().organization_region_active = true;
        self.clear_hover();
    }
    pub(crate) fn begin_group_region(
        &mut self,
        id: PresentationId,
        point: Vec2,
        document: &BlueprintEditor,
    ) {
        if let Some(group) = document.presentation.groups.get(&id) {
            self.begin_region(RegionTarget::Group(id), &group.members, point, document);
        }
    }
    pub(crate) fn begin_comment_region(
        &mut self,
        comment: &CommentBox,
        point: Vec2,
        document: &BlueprintEditor,
    ) {
        self.begin_region(
            RegionTarget::Comment(comment.id),
            &comment.members,
            point,
            document,
        );
    }
    pub(crate) fn handle_organization_region(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if self
            .organization_region_draft
            .as_ref()
            .is_some_and(|draft| !draft.submitted)
        {
            match pointer.phase {
                editor_input::PointerPhase::Update => {
                    let draft = self.organization_region_draft.as_mut().unwrap();
                    if pointer.position.x.is_finite() && pointer.position.y.is_finite() {
                        draft.delta = (pointer.position - draft.down) / draft.geometry.scale;
                        self.dirty = true;
                    }
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::End => {
                    let mut draft = self.organization_region_draft.take().unwrap();
                    draft.delta = (pointer.position - draft.down) / draft.geometry.scale;
                    let mut state = self.state.borrow_mut();
                    state.organization_region_active = false;
                    if pointer.position.distance(draft.down) >= 4.
                        && state.context == Some(draft.context)
                        && !state.read_only
                        && !state.busy
                        && draft.delta.x.is_finite()
                        && draft.delta.y.is_finite()
                    {
                        let kind = match draft.target {
                            RegionTarget::Group(_) => BlueprintEditKind::MoveMany {
                                positions: draft
                                    .members
                                    .iter()
                                    .map(|(id, p)| (*id, *p + draft.delta))
                                    .collect(),
                            },
                            RegionTarget::Comment(id) => BlueprintEditKind::Organize {
                                operation: OrganizationOperation::TranslateComment {
                                    id,
                                    delta: [draft.delta.x, draft.delta.y],
                                    move_members: true,
                                },
                            },
                        };
                        let action = BlueprintEditAction {
                            context: draft.context,
                            kind,
                        };
                        // Use the owner's reducer for the expected group geometry.
                        // MoveMany derives its group delta from member subtraction,
                        // whose f32 rounding can differ from adding the pointer delta.
                        // This disposable projection is never installed as author state.
                        let mut projected = (**document).clone();
                        let valid = match &action.kind {
                            BlueprintEditKind::MoveMany { positions } => {
                                blueprint_editor::organization::apply_member_move(
                                    &mut projected,
                                    positions,
                                )
                            }
                            BlueprintEditKind::Organize { operation } => {
                                blueprint_editor::organization::apply_organization(
                                    &mut projected,
                                    operation,
                                )
                            }
                            _ => unreachable!(),
                        }
                        .is_ok();
                        draft.final_target = match draft.target {
                            RegionTarget::Group(id) => {
                                projected.presentation.groups.get(&id).map(|g| g.position)
                            }
                            RegionTarget::Comment(id) => {
                                projected.presentation.comments.get(&id).map(|c| c.position)
                            }
                        };
                        draft.final_groups = Some(
                            draft
                                .groups
                                .keys()
                                .filter_map(|id| {
                                    projected
                                        .presentation
                                        .groups
                                        .get(id)
                                        .map(|g| (*id, g.position))
                                })
                                .collect(),
                        );
                        let queued = valid
                            && match &action.kind {
                                BlueprintEditKind::Organize { operation } => {
                                    state.queue_organization(draft.context, operation.clone())
                                }
                                _ => {
                                    state.edits.push(action.clone());
                                    true
                                }
                            };
                        if queued {
                            // A retry can have identical context and arguments; an
                            // old acknowledgement must not decide this new gesture.
                            state.pointer_submission_ack = None;
                            draft.submitted = true;
                            draft.action = Some(action);
                        }
                        state.epoch = state.epoch.wrapping_add(1);
                    }
                    drop(state);
                    if draft.submitted {
                        self.organization_region_draft = Some(draft);
                    }
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave => {
                    self.cancel_organization_region(false);
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                _ => return true,
            }
        }
        if self.state.borrow().organization_layout.is_some()
            && pointer.phase == editor_input::PointerPhase::Begin
        {
            ctx.stop_propagation();
            return true;
        }
        false
    }
}
