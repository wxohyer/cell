//! 布局整理及真实成员容器拖动使用的有界视图草稿。
use super::*;
use std::collections::BTreeMap;

/// 布局整理的有界预览，保留原图基线及节点/组预期坐标，确认后才生成作者动作。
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
/// 注释或组连同真实成员的拖动草稿，保留捕获基线、待提交动作与结果反馈。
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
    // 缩放保留完整原注释，尺寸修改不会移动成员或创建新身份。
    resize: Option<(projection::CommentResizeEdges, CommentBox)>,
    final_size: Option<[f32; 2]>,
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
        if self.author.context != Some(context)
            || self.organization_scope_reason(Some(&operation)).is_some()
            || self.busy
            || self.org.organization_region_active
            || self.org.organization_point_draft
            || self.org.organization_properties.is_some()
        {
            return false;
        }
        let Some(document) = &self.author.document else {
            return false;
        };
        if let OrganizationOperation::AutoArrange { nodes, .. } = &mut operation
            && let Some(scope) = self.org.group_scope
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
                self.org.organization_layout = Some(OrganizationLayoutDraft {
                    context,
                    scope: self.org.group_scope,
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
                self.org.organization_layout_generation =
                    self.org.organization_layout_generation.wrapping_add(1);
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
        if self.org.organization_layout.take().is_none() {
            return;
        }
        self.org.organization_layout_generation = self.org.organization_layout_generation.wrapping_add(1);
        self.org.organization_layout_cancelled = true;
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub(crate) fn confirm_layout_preview(&mut self) -> bool {
        let Some(preview) = self.org.organization_layout.take() else {
            return false;
        };
        if !self.queue_organization(preview.context, preview.operation.clone()) {
            self.org.organization_layout = Some(preview);
            return false;
        }
        self.org.organization_layout_generation = self.org.organization_layout_generation.wrapping_add(1);
        self.org.organization_layout_cancelled = false;
        true
    }
    pub(crate) fn refresh_layout_basis(
        &mut self,
        context: BlueprintEditContext,
        document: &Arc<BlueprintEditor>,
    ) {
        let keep = self.org.organization_layout.as_ref().is_some_and(|draft| {
            draft.context == context
                && draft.scope == self.org.group_scope
                && crate::organization_view::same_geometry(&draft.basis, document)
        });
        if keep {
            let draft = self.org.organization_layout.as_mut().unwrap();
            draft.context = context;
            draft.basis = document.clone();
        } else if self.org.organization_layout.is_some() {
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
        self.state.borrow_mut().confirm_layout_preview()
    }
}
impl View {
    /// Only the route's intermediate anchors use this transform. Endpoint
    /// positions already include the pending translation of their nodes.
    pub(crate) fn route_origin(
        &self,
        edge: &BlueprintConnection,
        origin: Vec2,
        scale: f32,
    ) -> Vec2 {
        if let Some(draft) = &self.org.organization_region_draft
            && matches!(draft.target, RegionTarget::Comment(_))
            && draft.resize.is_none()
            && draft.members.contains_key(&edge.from_node)
            && draft.members.contains_key(&edge.to_node)
        {
            return origin + draft.delta * scale;
        }
        origin
    }

    #[cfg(test)]
    pub(crate) fn organization_region_geometry_for_test(&self) -> Option<CanvasGeometry> {
        self.org.organization_region_draft
            .as_ref()
            .map(|draft| draft.geometry)
    }
    pub(crate) fn organization_node_position(&self, node: NodeId) -> Option<Vec2> {
        if let Some(draft) = &self.org.organization_region_draft
            && let Some(position) = draft.members.get(&node)
        {
            return Some(*position + draft.delta);
        }
        let state = self.state.borrow();
        state
            .org.organization_layout
            .as_ref()
            .filter(|draft| state.author.context == Some(draft.context))
            .and_then(|draft| draft.positions.get(&node))
            .copied()
    }
    pub(crate) fn organization_group_positions(
        &self,
        _document: &BlueprintEditor,
    ) -> BTreeMap<PresentationId, [f32; 2]> {
        if let Some(draft) = &self.org.organization_region_draft {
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
            .org.organization_layout
            .as_ref()
            .map_or_else(Default::default, |draft| draft.groups.clone())
    }
    pub(crate) fn presented_comment(&self, comment: &CommentBox) -> [f32; 2] {
        if let Some(draft) = &self.org.organization_region_draft
            && matches!(draft.target, RegionTarget::Comment(id) if id == comment.id)
        {
            return draft.final_target.unwrap_or_else(|| {
                if let Some((edges, original)) = &draft.resize {
                    edges
                        .resized(original.position, original.size, draft.delta)
                        .map_or(original.position, |(position, _)| position)
                } else {
                    [
                        draft.target_origin[0] + draft.delta.x,
                        draft.target_origin[1] + draft.delta.y,
                    ]
                }
            });
        }
        comment.position
    }
    pub(crate) fn presented_comment_size(&self, comment: &CommentBox) -> Option<[f32; 2]> {
        let draft = self.org.organization_region_draft.as_ref()?;
        if !matches!(draft.target, RegionTarget::Comment(id) if id == comment.id) {
            return None;
        }
        let (edges, original) = draft.resize.as_ref()?;
        draft.final_size.or_else(|| {
            edges
                .resized(original.position, original.size, draft.delta)
                .map(|(_, size)| size)
        })
    }
    pub(crate) fn cancel_organization_region(&mut self, including_submitted: bool) {
        if self
            .org.organization_region_draft
            .as_ref()
            .is_some_and(|draft| including_submitted || !draft.submitted)
        {
            self.org.organization_region_draft = None;
            self.state.borrow_mut().org.organization_region_active = false;
            self.interaction.release_pointer_pending = true;
            self.dirty = true;
        }
    }
    pub(crate) fn retire_stale_organization_region(&mut self) {
        let stale = self
            .org.organization_region_draft
            .as_mut()
            .is_some_and(|draft| {
                let state = self.state.borrow();
                if !draft.submitted {
                    return state.author.context != Some(draft.context)
                        || state.viewport.geometry != Some(draft.geometry)
                        || state.busy
                        || state.read_only;
                }
                if state.read_only
                    || state.author.rejected_generation != draft.rejected_generation
                    || state
                        .author.context
                        .is_some_and(|ctx| !ctx.same_graph(draft.context))
                {
                    return true;
                }
                if let Some((action, accepted)) = &state.author.pointer_submission_ack
                    && draft.action.as_ref().is_some_and(|queued| {
                        queued.context == action.context && queued.kind == action.kind
                    })
                {
                    if !accepted {
                        return true;
                    }
                    draft.accepted = true;
                }
                // 排队不等于 Session 已接受；取消的队列项不可能产生交付。
                if !draft.accepted
                    && state.author.cleared_edits_generation != draft.cleared_edits_generation
                {
                    return true;
                }
                let Some(document) = state.author.document.as_ref() else {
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
                // 无关修订不能退役仍在等待结果的位置预览。
                state
                    .author.author_context
                    .is_some_and(|ctx| ctx != draft.context && ctx.same_graph(draft.context))
                    && Some(target) == draft.final_target
                    && draft.final_size.is_none_or(|size| match draft.target {
                        RegionTarget::Comment(id) => document
                            .presentation
                            .comments
                            .get(&id)
                            .is_some_and(|comment| comment.size == size),
                        RegionTarget::Group(_) => true,
                    })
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
        if self
            .state
            .borrow()
            .organization_scope_reason(None)
            .is_some()
        {
            return;
        }
        let context = self
            .state
            .borrow()
            .author.context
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
        let rejected_generation = state.author.rejected_generation;
        let cleared_edits_generation = state.author.cleared_edits_generation;
        drop(state);
        self.org.organization_region_draft = Some(OrganizationRegionDraft {
            target,
            context,
            geometry,
            down: point,
            delta: Vec2::ZERO,
            members: originals,
            target_origin,
            groups,
            final_target: None,
            resize: None,
            final_size: None,
            final_groups: None,
            action: None,
            accepted: false,
            cleared_edits_generation,
            submitted: false,
            rejected_generation,
        });
        self.state.borrow_mut().org.organization_region_active = true;
        self.org.organization_secondary_start = None;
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
    pub(crate) fn begin_comment_resize(
        &mut self,
        comment: &CommentBox,
        edges: projection::CommentResizeEdges,
        point: Vec2,
        document: &BlueprintEditor,
    ) {
        self.begin_region(RegionTarget::Comment(comment.id), &[], point, document);
        if let Some(draft) = self.org.organization_region_draft.as_mut().filter(|draft| {
            !draft.submitted
                && matches!(draft.target, RegionTarget::Comment(id) if id == comment.id)
        }) {
            draft.resize = Some((edges, comment.clone()));
        }
    }
    pub(crate) fn handle_organization_region(
        &mut self,
        ctx: &mut EventContext<'_>,
        pointer: &editor_input::PointerIntent,
        document: &Arc<BlueprintEditor>,
    ) -> bool {
        if self
            .org.organization_region_draft
            .as_ref()
            .is_some_and(|draft| !draft.submitted)
        {
            // 只有开始拖动的主按钮松开才确认；混合按钮不提前提交或释放主指针捕获。
            if pointer.phase == editor_input::PointerPhase::End
                && pointer.button != eui::PointerButton::Primary
            {
                ctx.stop_propagation();
                return true;
            }
            match pointer.phase {
                editor_input::PointerPhase::Update => {
                    let draft = self.org.organization_region_draft.as_mut().unwrap();
                    if pointer.position.x.is_finite() && pointer.position.y.is_finite() {
                        draft.delta = (pointer.position - draft.down) / draft.geometry.scale;
                        self.dirty = true;
                    }
                    ctx.set_cursor_icon(
                        draft
                            .resize
                            .as_ref()
                            .map_or(eui::CursorIcon::Grabbing, |(edges, _)| edges.cursor()),
                    );
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::End => {
                    let mut draft = self.org.organization_region_draft.take().unwrap();
                    draft.delta = (pointer.position - draft.down) / draft.geometry.scale;
                    let mut state = self.state.borrow_mut();
                    state.org.organization_region_active = false;
                    if pointer.position.distance(draft.down) >= 4.
                        && state.author.context == Some(draft.context)
                        && !state.read_only
                        && !state.busy
                        && draft.delta.x.is_finite()
                        && draft.delta.y.is_finite()
                        && draft.resize.as_ref().is_none_or(|(edges, original)| {
                            edges
                                .resized(original.position, original.size, draft.delta)
                                .is_some_and(|(position, size)| {
                                    position != original.position || size != original.size
                                })
                        })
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
                                operation: if let Some((edges, original)) = &draft.resize {
                                    let Some((position, size)) = edges.resized(
                                        original.position,
                                        original.size,
                                        draft.delta,
                                    ) else {
                                        self.dirty = true;
                                        ctx.set_cursor_icon(eui::CursorIcon::Default);
                                        ctx.release_pointer();
                                        ctx.request_paint();
                                        ctx.stop_propagation();
                                        return true;
                                    };
                                    let mut comment = original.clone();
                                    comment.position = position;
                                    comment.size = size;
                                    OrganizationOperation::PutComment { comment }
                                } else {
                                    OrganizationOperation::TranslateComment {
                                        id,
                                        delta: [draft.delta.x, draft.delta.y],
                                        move_members: true,
                                    }
                                },
                            },
                        };
                        let action = BlueprintEditAction {
                            context: draft.context,
                            kind,
                        };
                        // 预期组几何使用所属领域 reducer：MoveMany 通过成员差值求组位移，f32 舍入可能不同于直接加指针位移。
                        // 此可丢弃投影不安装为作者状态。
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
                        draft.final_size = match draft.target {
                            RegionTarget::Comment(id) if draft.resize.is_some() => projected
                                .presentation
                                .comments
                                .get(&id)
                                .map(|comment| comment.size),
                            _ => None,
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
                            // 重试可能具有相同上下文和参数；旧确认回执不能决定本次新手势。
                            state.author.pointer_submission_ack = None;
                            draft.submitted = true;
                            draft.action = Some(action);
                        }
                        state.epoch = state.epoch.wrapping_add(1);
                    }
                    drop(state);
                    if draft.submitted {
                        self.org.organization_region_draft = Some(draft);
                    }
                    self.dirty = true;
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                editor_input::PointerPhase::Cancel | editor_input::PointerPhase::Leave => {
                    self.cancel_organization_region(false);
                    ctx.set_cursor_icon(eui::CursorIcon::Default);
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
                _ => return true,
            }
        }
        if self.state.borrow().org.organization_layout.is_some()
            && pointer.phase == editor_input::PointerPhase::Begin
        {
            ctx.stop_propagation();
            return true;
        }
        false
    }
}
