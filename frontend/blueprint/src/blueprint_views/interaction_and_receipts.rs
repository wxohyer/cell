//! BlueprintViews 交互状态、作者几何/内容回执应用、提交回滚与编辑上下文切换方法。

use super::*;

impl BlueprintViews {
    pub fn clear_wire_selection(&self) {
        let mut state = self.state.borrow_mut();
        if state.selection.selected_wire.take().is_some() {
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn selected_wire_delete_action(&self) -> Option<BlueprintEditAction> {
        let state = self.state.borrow();
        let context = state
            .author.context
            .filter(|_| !state.read_only && !state.busy && state.pending.pending_wire.is_none())?;
        let (node, pin) = state.selection.selected_wire?;
        state.author.document.as_ref()?.node(node)?.pin_index(pin)?;
        Some(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Disconnect { node, pin },
        })
    }
    pub fn take_selection_actions(&self) -> Vec<(Vec<NodeId>, Option<NodeId>)> {
        std::mem::take(&mut self.state.borrow_mut().selection.selection_actions)
    }
    pub fn set_applied_receipt(
        &self,
        receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    ) {
        let receipt = receipt.filter(|receipt| receipt.before.same_graph(receipt.after));
        let mut state = self.state.borrow_mut();
        let receipt = receipt.filter(|receipt| {
            state
                .author.graph_owner
                .is_none_or(|owner| owner == receipt.after.view_key())
        });
        if state.author.applied_receipt != receipt {
            state.author.applied_receipt = receipt;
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
                    if view.interaction.marquee.is_some() {
                        return Some(eui::CursorIcon::Crosshair);
                    }
                    if matches!(view.interaction.gesture, Some(Gesture::Wire { .. }))
                        && view.gesture_at_presented_bounds()
                    {
                        return Some(eui::CursorIcon::Hidden);
                    }
                    ((matches!(view.interaction.gesture, Some(Gesture::Node { .. }))
                        && view.gesture_at_presented_bounds())
                        || view.interaction.deferred_drag.as_ref().is_some_and(|d| !d.released))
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
            (state.viewport.geometry, state.author.context)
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
                view.interaction.gesture.is_some()
                    || view.org.organization_point_draft.is_some()
                    || view
                        .org.organization_region_draft
                        .as_ref()
                        .is_some_and(|draft| !draft.submitted)
                    || state.org.organization_layout.is_some()
                    || state.org.organization_properties.is_some()
                    || state.pending.pending_move.is_some()
                    || state.pending.pending_field.is_some()
                    || state.pending.pending_wire.is_some()
                    || !state.edits.is_empty()
                    || !state.selection.actions.is_empty()
                    || !state.selection.selection_actions.is_empty()
                    || view.interaction.drag.is_some()
                    || view.inline_editor.field.is_some()
                    || view.interaction.marquee.is_some()
                    || !view.interaction.queued_drags.is_empty()
                    || view
                        .interaction.deferred_drag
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
                        view.interaction.gesture.is_some()
                            || view.org.organization_point_draft.is_some()
                            || view
                                .org.organization_region_draft
                                .as_ref()
                                .is_some_and(|draft| !draft.submitted)
                            || view.state.borrow().org.organization_layout.is_some()
                            || view.state.borrow().org.organization_properties.is_some()
                            || view.interaction.drag.is_some()
                            || view.inline_editor.field.is_some()
                            || view.interaction.marquee.is_some()
                            || !view.interaction.queued_drags.is_empty()
                            || view.interaction.deferred_drag.as_ref().is_some_and(|d| !d.released)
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
                || (s.pending.pending_move.is_some()
                    || s.pending.pending_field.is_some()
                    || s.pending.pending_wire.is_some())
            {
                return false;
            }
            let (Some(context), Some(node)) = (s.author.context, s.selection.selected) else {
                return false;
            };
            let Some(node) = s.author.document.as_ref().and_then(|document| document.node(node)) else {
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
                s.inspector.inspector_title_widget,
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
                        let document = s.author.document.as_ref()?;
                        let node = document.node(lease.node)?;
                        let (origin, scale) = view.transform(document);
                        let rect = view.node_rect(node, origin, scale);
                        let rect = Rect::from_min_max(
                            rect.min + Vec2::new(30., 4.) * scale,
                            Vec2::new(rect.max.x - 8. * scale, rect.min.y + 29. * scale),
                        );
                        contains(view.bounds, (rect.min + rect.max) * 0.5).then_some(rect)?
                    };
                    view.interaction.release_pointer_pending |= view.interaction.gesture.is_some() || view.interaction.drag.is_some();
                    view.interaction.gesture = None;
                    view.interaction.drag = None;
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
                .author.author_context
                .is_some_and(|old| old.same_graph(context))
                && state.author.author_source.as_ref().is_some_and(|source| {
                    std::sync::Weak::ptr_eq(source, &Arc::downgrade(&document))
                })
        };
        let display = if retained {
            self.state.borrow().author.document.clone()
        } else {
            Some(Arc::new(document.as_ref().clone()))
        };
        if !retained {
            self.state.borrow_mut().observe_removed_nodes(&document, context);
        }
        self.sync(display, selected, status);
        let mut s = self.state.borrow_mut();
        s.author.author_source = Some(Arc::downgrade(&document));
        s.refresh_layout_basis(context, &document);
        s.refresh_organization_properties(context, &document);
        s.author.author_context = Some(context);
        // 新权威图原子替换预览；仅 Busy/上下文变化不能退役预览，只有图交付或关联拒绝才可以。
        if s.pending.pending_wire
            .as_ref()
            .is_some_and(|p| p.context != context)
        {
            s.pending.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if let Some(pending) = s.pending.pending_field.as_ref()
            && pending.terminal_accepted
            && pending.view_generation == s.pending.field_view_generation
            && s.author.applied_receipt
                == Some(BlueprintAppliedReceipt {
                    before: pending.lease.context,
                    after: context,
                })
        {
            s.pending.field_ack = Some((
                s.author.applied_receipt.unwrap(),
                pending.view_generation,
                pending.draft_generation,
            ));
        }
        if s.pending.pending_field
            .as_ref()
            .is_some_and(|p| p.lease.context != context)
        {
            s.pending.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending.pending_move
            .as_ref()
            .is_some_and(|pending| pending.context != context)
        {
            s.pending.pending_move = None;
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
        state.author.author_cursor = source.map(|value| value.0);
        state.author.author_root = source.map(|value| value.1);
    }

    /// 只修补此视图的可丢弃缓存；旧不可变展示租约会阻止修改并要求单独冷投影，不能克隆整图伪装热补丁成功。
    pub fn apply_author_geometry_receipt(
        &self,
        receipt: &crate::geometry_receipt::BlueprintGeometryReceipt,
        source: &Arc<BlueprintEditor>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        if state.author.context != Some(receipt.after) {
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
        if state.author.author_context == Some(receipt.after) {
            return state
                .author.author_source
                .as_ref()
                .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(source)))
                && state.author.author_cursor == Some(receipt.to)
                && state.author.author_root == Some(receipt.root);
        }
        if !state
            .author.author_source
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &receipt.before_source))
            || state
                .author.author_cursor
                .is_some_and(|cursor| cursor != receipt.from)
        {
            return false;
        }
        if state.author.author_context != Some(receipt.before) || !receipt.before.same_graph(receipt.after)
        {
            return false;
        }
        let Some(mut display) = state.author.document.take() else {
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
            state.author.document = Some(display);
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
        let selected = state.selection.selected;
        state.inspector.node_inspector.accept_geometry(selected, receipt);
        state.author.document = Some(display);
        state.inspector.inspector_values_receipt = Some(BlueprintAppliedReceipt {
            before: receipt.before,
            after: receipt.after,
        });
        state.author.author_context = Some(receipt.after);
        state.author.author_source = Some(Arc::downgrade(source));
        state.author.author_cursor = Some(receipt.to);
        state.author.author_root = Some(receipt.root);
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
        if state.author.context != Some(receipt.after)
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
        if state.author.author_context == Some(receipt.after) {
            return state
                .author.author_source
                .as_ref()
                .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(source)))
                && state.author.author_cursor == Some(receipt.to)
                && state.author.author_root == Some(receipt.root);
        }
        if !state
            .author.author_source
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &receipt.before_source))
            || state
                .author.author_cursor
                .is_some_and(|cursor| cursor != receipt.from)
        {
            return false;
        }
        if state.author.author_context != Some(receipt.before) {
            return false;
        }
        let Some(mut display) = state.author.document.take() else {
            return false;
        };
        if Arc::strong_count(&display) != 1
            || !receipt.nodes.iter().all(|patch| {
                display
                    .node(patch.id)
                    .is_some_and(|node| patch.matches_before(node))
            })
        {
            state.author.document = Some(display);
            return false;
        }
        let selected = state.selection.selected;
        state
            .inspector.node_inspector
            .accept_content(selected, &display, source);
        let graph = Arc::make_mut(&mut display);
        for patch in &receipt.nodes {
            patch.apply(graph.node_mut(patch.id).expect("checked node"));
        }
        state.author.document = Some(display);
        state.author.author_source = Some(Arc::downgrade(source));
        state.author.author_cursor = Some(receipt.to);
        state.author.author_root = Some(receipt.root);
        state.inspector.inspector_values_receipt = Some(BlueprintAppliedReceipt {
            before: receipt.before,
            after: receipt.after,
        });
        state.author.author_context = Some(receipt.after);
        state.viewport.geometry = None;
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

    pub(super) fn reject_submitted_edits(&self, preserve_field: bool) {
        let mut s = self.state.borrow_mut();
        s.author.rejected_generation = s.author.rejected_generation.wrapping_add(1);
        s.epoch = s.epoch.wrapping_add(1);
        if s.pending.pending_wire.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if !preserve_field && s.pending.pending_field.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending.pending_move.take().is_some() {
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
    pub fn submitted_move_for_test(&self) -> Option<(NodeId, Vec2)> {
        self.state
            .borrow()
            .pending.pending_move
            .as_ref()
            .map(|pending| (pending.node, pending.position))
    }
    /// 分派确认独立于 Busy 状态及图交付。
    pub fn move_submission_result(&self, action: &BlueprintEditAction, accepted: bool) {
        let mut s = self.state.borrow_mut();
        if s.author.context
            .or(s.author.author_context)
            .is_some_and(|current| !current.same_graph(action.context))
        {
            return;
        }
        s.author.pointer_submission_ack = Some((action.clone(), accepted));
        s.epoch = s.epoch.wrapping_add(1);
        s.wire_submission_result(action, accepted);
        if s.pending.pending_field.as_ref().is_some_and(|p| {
            p.lease.context == action.context
                && field_feedback::same_field_edit(&p.kind, &action.kind)
        }) {
            if accepted {
                s.pending.pending_field.as_mut().unwrap().accepted = true;
            } else {
                s.pending.pending_field = None;
                s.epoch = s.epoch.wrapping_add(1);
            }
        }
        if s.pending.pending_move
            .as_ref()
            .is_some_and(|pending| pending.matches(action))
        {
            if accepted {
                s.pending.pending_move.as_mut().unwrap().accepted = true;
            } else {
                s.pending.pending_move = None;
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
        let retain_existing = !read_only && self.state.borrow().author.context.is_some();
        match presentation {
            P::Qualified(context) => self.set_edit_context(Some(context), read_only, busy),
            P::Invalid => {
                self.set_edit_context(None, read_only, busy);
                let mut state = self.state.borrow_mut();
                state.author.author_context = None;
                state.author.presentation_invalid = true;
            }
            P::BusySuspended if retain_existing => {
                let mut state = self.state.borrow_mut();
                state.author.presentation_invalid = false;
                if !state.author.presentation_suspended || !state.busy {
                    state.cancel_queued_canvas_move();
                    state.author.presentation_suspended = true;
                    state.busy = true;
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            P::BusySuspended => {
                self.set_edit_context(None, read_only, true);
                let mut state = self.state.borrow_mut();
                state.author.author_context = None;
                state.author.presentation_invalid = true;
            }
        }
    }
    pub fn presentation_suspended(&self) -> bool {
        self.state.borrow().author.presentation_suspended
    }
    pub(crate) fn presentation_invalid(&self) -> bool {
        self.state.borrow().author.presentation_invalid
    }

    pub fn set_edit_context(
        &self,
        context: Option<BlueprintEditContext>,
        read_only: bool,
        busy: bool,
    ) {
        let mut s = self.state.borrow_mut();
        // Only moves still in the view's queue lose their admission with the old lease.
        // Once handed off, the Host still owns the result.
        if busy || read_only || s.author.context != context {
            s.cancel_queued_canvas_move();
        }
        s.author.presentation_invalid = false;
        if s.author.presentation_suspended {
            s.author.presentation_suspended = false;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if context.is_some_and(|next| s.author.graph_owner.is_some_and(|old| next.view_key() != old)) {
            s.pending.field_view_generation = s.pending.field_view_generation.wrapping_add(1);
            s.cancel_organization_properties();
            s.org.group_scope = None;
            s.org.selected_presentation = None;
            s.org.organization_controls = None;
            s.org.organization_menu = None;
            if s.author.author_context
                .is_some_and(|author| context.is_none_or(|next| !author.same_graph(next)))
            {
                s.author.author_context = None;
            }
            s.viewport.painted_canvas = None;
            s.viewport.requested_zoom = None;
            s.author.applied_receipt = None;
            s.author.pointer_submission_ack = None;
            s.pending.field_select = None;
            s.selection.selected_wire = None;
        }
        if let Some(context) = context {
            s.author.graph_owner = Some(context.view_key());
        }
        // Busy 和暂时缺失的命令上下文使输入租约失效，不清除已提交编辑的展示。
        // 非活动文档 Host 显式传入 read_only；不同身份始终退役覆盖。
        if read_only || s.viewport.pending_reveal.as_ref().is_some_and(|pending| {
            context.is_some_and(|next| !next.same_graph(pending.geometry.context))
        }) {
            s.viewport.pending_reveal = None;
        }
        if (read_only
            || s.pending.pending_move.as_ref().is_some_and(|pending| {
                context.is_some_and(|current| !current.same_graph(pending.context))
            }))
            && s.pending.pending_move.take().is_some()
        {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending.pending_field.as_ref().is_some_and(|p| {
            read_only
                || s.selection.selected != Some(p.lease.node)
                || context.is_some_and(|c| !c.same_graph(p.lease.context))
        }) {
            s.pending.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending.pending_wire
            .as_ref()
            .is_some_and(|p| read_only || context.is_some_and(|c| !c.same_graph(p.context)))
        {
            s.pending.pending_wire = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.author.context != context || s.read_only != read_only || s.busy != busy {
            s.retire_variable_access();
            if read_only
                || s.author.context
                    .zip(context)
                    .is_some_and(|(old, next)| !old.same_graph(next))
            {
                s.clear_queued_edits();
            }
            s.viewport.suppress_wheel = false;
            if s.author.context != context {
                s.selection.selection_actions.clear();
                s.viewport.geometry = None;
            }
            s.author.context = context;
            if s.inspector.inspector_metadata.as_ref().is_some_and(|metadata| {
                context.is_none_or(|next| !metadata.context.same_graph(next))
            }) {
                s.inspector.inspector_metadata = None;
                s.inspector.input_event_icons.clear();
                s.inspector.inspector_metadata_epoch = s.inspector.inspector_metadata_epoch.saturating_add(1);
            }
            if context.is_none() || read_only || busy {
                s.viewport.disconnect_cursor = None;
            }
            s.read_only = read_only;
            s.busy = busy;
            s.epoch = s.epoch.wrapping_add(1);
        }
    }
}
