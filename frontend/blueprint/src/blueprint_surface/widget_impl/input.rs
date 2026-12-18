//! 焦点、控件事件和快捷键的路由。只向目标画布或层级视图传递剩余输入。

use super::*;

impl View {
    pub(super) fn route_input(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.apply_requested_zoom();
        self.cancel_stale_pin_effects_drag();
        if self.interaction.release_pointer_pending {
            self.interaction.release_pointer_pending = false;
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
        }
        let was_gesture = self.interaction.gesture.is_some();
        if self.organization_layout_pending() {
            ctx.request_layout();
        }
        self.cancel_stale();
        if self.node_search.visible() && ctx.target() != self.id {
            return;
        }
        // 属性只形成本地草稿；子控件保持原事件路径，背景手势不能提交无关作者命令。
        if self.state.borrow().org.organization_properties.is_some() {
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
        if ctx.target() == self.inline_editor.event_once_menu.id()
            || ctx.target() == self.org.organization_menu.id()
            || ctx.target() == self.variable_access_menu.id()
        {
            return;
        }
        if self.interaction.gesture.is_some() && !self.gesture_at_presented_bounds() {
            self.interaction.gesture = None;
            self.dirty = true;
        }
        if was_gesture && self.interaction.gesture.is_none() {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            ctx.release_pointer();
            ctx.request_paint();
        }
        if ctx.target() == self.inline_editor.field_input.id() {
            self.route_field_text(ctx, event);
            return;
        }
        if ctx.target() == self.inline_editor.field_select.id() {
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
            self.on_surface_blur(ctx);
            return;
        }
        let document = self.state.borrow().author.document.clone();
        let Some(document) = document else {
            return;
        };
        if matches!(self.kind, Kind::Canvas)
            && self.inline_editor.field.is_none()
            && self.route_canvas_camera_shortcut(ctx, event, &document)
        {
            return;
        }
        if matches!(self.kind, Kind::Canvas)
            && matches!(&event.kind, UiEventKind::KeyState { pressed: true, .. })
            && self.state.borrow().input_actions.create_comment
            && self.quick_create_comment(&document)
        {
            ctx.request_layout();
            ctx.stop_propagation();
            return;
        }
        if editor_input::is_key_event(event) && self.route_shortcut(ctx, event, &document) {
            return;
        }
        if let Some(wheel) = editor_input::wheel(event) {
            self.route_wheel(ctx, wheel, &document);
            return;
        }
        if let UiEventKind::Zoom { position, factor } = &event.kind
            && position.x.is_finite()
            && position.y.is_finite()
            && factor.is_finite()
            && *factor > 0.0
        {
            self.route_pinch_zoom(ctx, *position, *factor as f32, &document);
            return;
        }
        if let UiEventKind::TouchpadScroll { delta, .. } = &event.kind
            && delta.x.is_finite()
            && delta.y.is_finite()
            && *delta != Vec2::ZERO
        {
            self.route_touchpad_pan(ctx, *delta, &document);
            return;
        }
        // 只读 Pin 预览也要接收修饰键释放，不能先过滤掉非指针事件。
        let pointer = editor_input::pointer(event);
        if matches!(self.kind, Kind::Canvas)
            && self.handle_pin_effects_input(ctx, event, pointer.as_ref(), &document)
        {
            return;
        }
        if let Some(pointer) = pointer {
            self.route_pointer(ctx, &pointer, &document);
        }
    }

    fn route_field_text(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Bubble
            && matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out)
        {
            if self
                .inline_editor
                .field
                .is_some_and(|lease| lease.field == Field::MathExpression)
            {
                self.cancel_field();
            } else if !self.commit_field() {
                ctx.request_focus_for(self.inline_editor.field_input.id());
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
        if self.inline_editor.field.is_none() {
            ctx.stop_propagation();
            return;
        }
        if editor_input::is_key_event(event) {
            if self.inline_editor.field_input.has_pending_composition()
                && self
                    .inline_editor
                    .field
                    .is_some_and(|field| field.field == Field::MathExpression)
            {
                return;
            }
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
            }
        }
    }

    fn on_surface_blur(&mut self, ctx: &mut EventContext<'_>) {
        // 字段是活动子节点；焦点从画布移到字段也会向此组合控件发送 Out，
        // 后续焦点离开字段时，取消由字段自己的处理器负责。
        if self.inline_editor.field.is_some()
            || self.inline_editor.event_once_menu.is_visible()
            || self.org.organization_menu.is_visible()
            || self.node_search.visible()
        {
            return;
        }
        ctx.set_cursor_icon(eui::CursorIcon::Default);
        self.cancel_organization_point();
        self.cancel_pointer_intents(false);
        self.interaction.gesture = None;
        self.interaction.drag = None;
        self.camera.drag_velocity_sample = None;
        self.camera.hovered_return_pill = false;
        self.cancel_field();
        ctx.release_pointer();
        ctx.request_paint();
    }

    fn route_canvas_camera_shortcut(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        document: &BlueprintEditor,
    ) -> bool {
        if let Some(direction) = navigation::shortcut(event) {
            if self.restore_view(document, direction) {
                ctx.request_layout();
            }
            ctx.stop_propagation();
            return true;
        }
        if let Some(shortcut) = editor_input::zoom_shortcut(event) {
            let center = (self.bounds.min + self.bounds.max) * 0.5;
            match shortcut {
                editor_input::ZoomShortcut::FitCanvas => {
                    self.smooth_fit_canvas(document);
                }
                editor_input::ZoomShortcut::ResetZoom => {
                    let (_, scale) = self.transform(document);
                    if scale > 0.0 {
                        self.zoom_by(center, 1.0 / scale, document);
                        self.dirty = true;
                    }
                }
                editor_input::ZoomShortcut::ZoomIn => {
                    self.zoom_by(center, 1.15, document);
                    self.dirty = true;
                }
                editor_input::ZoomShortcut::ZoomOut => {
                    self.zoom_by(center, 1.0 / 1.15, document);
                    self.dirty = true;
                }
            }
            ctx.request_paint();
            ctx.stop_propagation();
            return true;
        }
        let actions = self.state.borrow().input_actions;
        // In the workbench bare F focuses on release; an F + click is ForEach instead.
        if (actions.focus_selection
            && matches!(&event.kind, UiEventKind::KeyState { pressed: false, .. }))
            || (!actions.author_shortcuts_managed && editor_input::focus_shortcut(event))
        {
            let selected = self.state.borrow().selection.selected_nodes.clone();
            let handled = if !selected.is_empty() && self.smooth_focus_nodes(document, &selected) {
                true
            } else {
                self.smooth_fit_canvas(document)
            };
            if handled {
                ctx.request_paint();
                ctx.stop_propagation();
                return true;
            }
        }
        false
    }

    fn route_shortcut(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        document: &BlueprintEditor,
    ) -> bool {
        if matches!(self.kind, Kind::Canvas)
            && self.state.borrow().org.organization_layout.is_some()
            && key_action(&self.state.borrow(), event, BlueprintKeyAction::Confirm)
        {
            {
                let mut state = self.state.borrow_mut();
                if state.operation_reason("blueprint.organize").is_none() {
                    state.confirm_layout_preview();
                }
            }
            ctx.request_layout();
            ctx.stop_propagation();
            return true;
        }
        if key_action(&self.state.borrow(), event, BlueprintKeyAction::Cancel) {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
            self.cancel_pointer_intents(true);
            self.cancel_organization_point();
            self.cancel_organization_region(false);
            self.state.borrow_mut().cancel_layout_preview();
            self.interaction.gesture = None;
            self.interaction.drag = None;
            self.cancel_field();
            ctx.release_pointer();
            ctx.request_layout();
            ctx.stop_propagation();
            return true;
        }
        if matches!(self.kind, Kind::Canvas | Kind::Hierarchy)
            && !self.state.borrow().input_actions.author_shortcuts_managed
            && key_action(&self.state.borrow(), event, BlueprintKeyAction::Delete)
        {
            self.state.borrow_mut().queue_selection_delete();
            ctx.stop_propagation();
            return true;
        }
        if matches!(self.kind, Kind::Hierarchy) {
            self.navigate_hierarchy(ctx, event, document);
            return true;
        }
        false
    }

    fn navigate_hierarchy(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        document: &BlueprintEditor,
    ) {
        let count = document.nodes.len();
        if count == 0 {
            return;
        }
        let index = {
            let s = self.state.borrow();
            let current = document
                .nodes
                .iter()
                .position(|n| Some(n.id) == s.selection.selected)
                .unwrap_or(0);
            if key_action(&s, event, BlueprintKeyAction::NavigateUp) {
                current.saturating_sub(1)
            } else if key_action(&s, event, BlueprintKeyAction::NavigateDown) {
                (current + 1).min(count - 1)
            } else if key_action(&s, event, BlueprintKeyAction::NavigateHome) {
                0
            } else if key_action(&s, event, BlueprintKeyAction::NavigateEnd) {
                count - 1
            } else {
                return;
            }
        };
        {
            let mut s = self.state.borrow_mut();
            if s.selection.selected != Some(document.nodes[index].id)
                || s.selection.selected_nodes.as_slice() != [document.nodes[index].id]
            {
                s.cancel_unsubmitted_move();
            }
            s.selection.selected = Some(document.nodes[index].id);
            s.selection.selected_nodes = vec![document.nodes[index].id];
            s.selection.selection_actions.clear();
            let selected = s.selection.selected;
            s.selection.actions.push(selected);
            s.viewport.pending_focus_node = selected;
            if selected.is_some() {
                s.viewport.pan_inertia_active = true;
            }
            s.epoch = s.epoch.wrapping_add(1);
        }
        self.camera.scroll = (index as f32 * 28. - (self.bounds.height() - 72.).max(0.)).max(0.);
        ctx.request_paint();
        ctx.stop_propagation();
    }

    fn route_wheel(
        &mut self,
        ctx: &mut EventContext<'_>,
        wheel: editor_input::WheelIntent,
        document: &BlueprintEditor,
    ) {
        self.cancel_organization_point();
        self.org.organization_menu.set_visible(false);
        {
            let mut state = self.state.borrow_mut();
            state.org.organization_menu = None;
            state.context_flow_pin = None;
        }
        self.close_event_once_menu();
        if matches!(self.kind, Kind::Canvas) && self.state.borrow().viewport.suppress_wheel {
            ctx.stop_propagation();
            return;
        }
        if matches!(self.kind, Kind::Canvas) {
            if self.interaction.gesture.is_some()
                || self.interaction.pin_effects_drag.take().is_some()
            {
                ctx.set_cursor_icon(eui::CursorIcon::Default);
            }
            self.interaction.gesture = None;
            self.interaction.drag = None;
            ctx.release_pointer();
            self.zoom_at(wheel.position, wheel.delta.y, document);
            if self.pan_overscroll(document).length_squared() > 0.01 {
                self.camera.pan_bouncing = true;
                self.state.borrow_mut().viewport.pan_inertia_active = true;
            }
        } else {
            self.camera.scroll = (self.camera.scroll - wheel.delta.y).clamp(
                0.,
                (document.nodes.len() as f32 * 28. - self.bounds.height() + 110.).max(0.),
            );
        }
        self.dirty = true;
        ctx.request_layout();
        ctx.stop_propagation();
    }

    fn route_pinch_zoom(
        &mut self,
        ctx: &mut EventContext<'_>,
        position: Vec2,
        factor: f32,
        document: &BlueprintEditor,
    ) {
        if !matches!(self.kind, Kind::Canvas) {
            return;
        }
        self.cancel_organization_point();
        self.org.organization_menu.set_visible(false);
        {
            let mut state = self.state.borrow_mut();
            state.org.organization_menu = None;
            state.context_flow_pin = None;
        }
        self.close_event_once_menu();
        if self.state.borrow().viewport.suppress_wheel {
            ctx.stop_propagation();
            return;
        }
        if self.interaction.gesture.is_some()
            || self.interaction.pin_effects_drag.take().is_some()
        {
            ctx.set_cursor_icon(eui::CursorIcon::Default);
        }
        self.interaction.gesture = None;
        self.interaction.drag = None;
        ctx.release_pointer();
        self.zoom_by(position, factor, document);
        if self.pan_overscroll(document).length_squared() > 0.01 {
            self.camera.pan_bouncing = true;
            self.state.borrow_mut().viewport.pan_inertia_active = true;
        }
        self.dirty = true;
        ctx.request_layout();
        ctx.stop_propagation();
    }

    fn route_touchpad_pan(
        &mut self,
        ctx: &mut EventContext<'_>,
        delta: Vec2,
        document: &BlueprintEditor,
    ) {
        self.cancel_organization_point();
        self.org.organization_menu.set_visible(false);
        {
            let mut state = self.state.borrow_mut();
            state.org.organization_menu = None;
            state.context_flow_pin = None;
        }
        self.close_event_once_menu();
        if matches!(self.kind, Kind::Canvas) {
            if self.state.borrow().viewport.suppress_wheel {
                ctx.stop_propagation();
                return;
            }
            if self.interaction.gesture.is_some()
                || self.interaction.pin_effects_drag.take().is_some()
            {
                ctx.set_cursor_icon(eui::CursorIcon::Default);
            }
            self.interaction.gesture = None;
            self.interaction.drag = None;
            ctx.release_pointer();
            self.camera.cancel_animations();
            self.apply_rubber_band_pan(-delta, document);
            if self.pan_overscroll(document).length_squared() > 0.01 {
                self.camera.pan_bouncing = true;
                self.state.borrow_mut().viewport.pan_inertia_active = true;
            }
        } else {
            self.camera.scroll = (self.camera.scroll + delta.y).clamp(
                0.,
                (document.nodes.len() as f32 * 28. - self.bounds.height() + 110.).max(0.),
            );
        }
        self.dirty = true;
        ctx.request_layout();
        ctx.stop_propagation();
    }
}

impl State {
    fn queue_selection_delete(&mut self) {
        if !self.read_only
            && !self.busy
            && self.pending.pending_move.is_none()
            && self.pending.pending_field.is_none()
            && self.pending.pending_wire.is_none()
            && let (Some(context), Some(_)) = (self.author.context, self.selection.selected)
        {
            let nodes = self.selection.selected_nodes.clone();
            self.edits.push(BlueprintEditAction {
                context,
                kind: if nodes.len() == 1 {
                    BlueprintEditKind::Delete { node: nodes[0] }
                } else {
                    BlueprintEditKind::DeleteMany { nodes }
                },
            });
        }
    }
}
