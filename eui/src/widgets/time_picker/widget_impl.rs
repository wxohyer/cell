//! TimePicker 对 Widget、OverlayWidget、ClipboardWidget 与语义表面接口的实现。

use super::*;

impl Widget for TimePicker {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.sync_input_style();
        self.input.layout(origin, max_size);
        self.update_popup_bounds();
        self.layout_dirty = false;
    }
    fn bounds(&self) -> Rect {
        self.input.bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.input);
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.input);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.input);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty || self.input.invalidation().needs_layout() {
            WidgetInvalidation::Layout
        } else if self.dirty || self.input.invalidation().needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.input.mark_clean();
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.apply_resolved_style(TimePickerStyle::from_theme_with(
                theme,
                self.size,
                self.variant,
            ));
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.is_enabled() {
            return;
        }
        let capture = ctx.phase() == UiEventPhase::Capture;
        let target = ctx.phase() == UiEventPhase::Target;
        let bubble = ctx.phase() == UiEventPhase::Bubble;
        // 只拦截显式面板导航与确认；普通光标移动、编辑、IME 和剪贴板
        // 继续沿真实 TextInput 路径处理。
        if capture {
            match &event.kind {
                UiEventKind::KeyState {
                    key: input::UiInputKey::Enter,
                    pressed: false,
                    ..
                } => {
                    self.enter_pressed = false;
                }
                UiEventKind::FocusNavigation(_) => {
                    ctx.apply_widget_update(self.close_with(!self.need_confirm));
                    ctx.request_paint();
                }
                UiEventKind::Key(key) => {
                    if key.key == UiKey::Escape
                        && (self.open || self.text_dirty || self.input.has_pending_composition())
                    {
                        ctx.apply_widget_update(self.close_with(false));
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }
                    if self.input.has_pending_composition() {
                        return;
                    }
                    match key.key {
                        UiKey::ArrowDown if !key.modifiers.command && !key.modifiers.control => {
                            let opened = !self.open;
                            if opened {
                                self.set_open(true);
                                ctx.emit_action(UiActionKind::Opened);
                            }
                            self.panel_navigation = true;
                            if !opened && !key.modifiers.alt {
                                ctx.apply_widget_update(self.navigate(1));
                            }
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::ArrowUp if self.open && self.panel_navigation => {
                            ctx.apply_widget_update(self.navigate(-1));
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::ArrowLeft | UiKey::ArrowRight
                            if self.open && self.panel_navigation =>
                        {
                            let count = self.visible_columns().len();
                            if count > 0 {
                                self.active_column = if key.key == UiKey::ArrowRight {
                                    (self.active_column + 1) % count
                                } else {
                                    (self.active_column + count - 1) % count
                                };
                            }
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::Enter => {
                            if !self.enter_pressed {
                                self.enter_pressed = true;
                                if let Some(mut out) = self.commit_current() {
                                    out.actions.extend(self.close_with(false).actions);
                                    ctx.apply_widget_update(out);
                                }
                                ctx.request_paint();
                            }
                            ctx.stop_propagation();
                        }
                        _ => {}
                    }
                }
                UiEventKind::Focus(focus) if focus.kind == super::super::widget::UiFocusEventKind::Out => {
                    self.blur_had_composition = self.input.has_pending_composition();
                }
                UiEventKind::Pointer(pointer)
                    if event.target == self.input.id()
                        && pointer.button == super::super::PointerButton::Primary
                        && pointer.kind == PointerEventKind::Down =>
                {
                    self.panel_navigation = false;
                    let clear_down = self
                        .input
                        .composite_clear_bounds()
                        .is_some_and(|rect| rect_contains(rect, pointer.position));
                    if !self.open && !clear_down {
                        self.set_open(true);
                        ctx.emit_action(UiActionKind::Opened);
                    }
                    self.child_clear_down = clear_down;
                }
                _ => {}
            }
            return;
        }
        if !target && !bubble {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) if target => {
                self.hovered = self.hit_item(pointer.position);
                self.dirty = true;
                match pointer.kind {
                    PointerEventKind::Down
                        if pointer.button == super::super::PointerButton::Primary =>
                    {
                        if rect_contains(self.input.bounds(), pointer.position) {
                            if self.open {
                                ctx.apply_widget_update(self.close_with(!self.need_confirm));
                            } else {
                                self.set_open(true);
                                ctx.emit_action(UiActionKind::Opened);
                            }
                            ctx.request_focus_for(self.input.id());
                        } else {
                            self.pressed = self.hit_press(pointer.position);
                            if self.pressed.is_some() {
                                ctx.capture_pointer();
                            }
                        }
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Up => {
                        let pressed = self.pressed.take();
                        ctx.release_pointer();
                        if let Some(pressed) =
                            pressed.filter(|v| Some(*v) == self.hit_press(pointer.position))
                        {
                            ctx.apply_widget_update(self.activate_press(pressed));
                        }
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Cancel => {
                        self.pressed = None;
                        self.child_clear_down = false;
                        self.hovered = None;
                        ctx.release_pointer();
                        ctx.request_paint();
                    }
                    _ => {
                        ctx.request_paint();
                    }
                }
            }
            UiEventKind::Pointer(pointer) if bubble => match pointer.kind {
                PointerEventKind::Down
                    if event.target == self.input.id()
                        && pointer.button == super::super::PointerButton::Primary =>
                {
                    if !self.open && !self.child_clear_down {
                        self.set_open(true);
                        ctx.emit_action(UiActionKind::Opened);
                    }
                    ctx.request_paint();
                }
                PointerEventKind::Up => {
                    if self.child_clear_down && self.input.text().is_empty() && self.allow_clear {
                        ctx.apply_widget_update(self.clear_value());
                        ctx.request_focus_for(self.input.id());
                        ctx.request_paint();
                    }
                    self.child_clear_down = false;
                }
                PointerEventKind::Cancel => {
                    self.child_clear_down = false;
                    self.pressed = None;
                }
                _ => {}
            },
            UiEventKind::Text(_) if bubble => {
                self.sync_edited_text();
                ctx.request_paint();
            }
            UiEventKind::Command(command)
                if bubble
                    && matches!(
                        command.command,
                        super::super::widget::UiCommand::Cut | super::super::widget::UiCommand::Paste
                    ) =>
            {
                self.sync_edited_text();
                ctx.request_paint();
            }
            UiEventKind::Key(key)
                if bubble && matches!(key.key, UiKey::Backspace | UiKey::Delete) =>
            {
                self.sync_edited_text();
                ctx.request_paint();
            }
            UiEventKind::Ime(_) if bubble => {
                self.panel_navigation = false;
            }
            UiEventKind::Focus(focus)
                if bubble && focus.kind == super::super::widget::UiFocusEventKind::Out =>
            {
                let commit = !self.need_confirm && !self.blur_had_composition;
                self.blur_had_composition = false;
                self.enter_pressed = false;
                let out = self.close_with(commit);
                ctx.apply_widget_update(out);
                ctx.request_paint();
            }
            UiEventKind::Wheel(wheel) if (target || bubble) && self.open => {
                if let Some(out) = self.scroll_at(wheel.position, wheel.delta) {
                    ctx.apply_widget_update(out);
                    ctx.request_paint();
                }
                ctx.stop_propagation();
            }
            _ => {}
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            enabled: self.input.is_enabled(),
            needs_frame: self.input.needs_frame(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for TimePicker {
    fn overlay_descriptor(&self) -> Option<super::super::overlay::OverlayDescriptor> {
        self.open.then(|| {
            super::super::overlay::OverlayDescriptor::popup(
                super::super::overlay::OverlayKind::TimePicker,
                self.popup_bounds,
            )
        })
    }
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        Some(self.input.bounds())
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }
    fn dismiss_overlay(
        &mut self,
        reason: super::super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        Some(self.close_with(
            !self.need_confirm && reason == super::super::overlay::OverlayDismissReason::OutsidePointer,
        ))
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        render_time_picker_popup(self, renderer);
    }
}

impl crate::widgets::widget::ClipboardWidget for TimePicker {
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        if source == self.input.id() {
            self.sync_edited_text();
        }
        WidgetUpdate::default()
    }
    fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
        if source == self.input.id() {
            self.clear_value()
        } else {
            WidgetUpdate::default()
        }
    }
    fn retire_text_edit_session(&mut self, suppress: bool) {
        self.open = false;
        self.cancel_session();
        self.input.retire_edit_session(suppress);
        self.update_popup_bounds();
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for TimePicker {
    fn semantics(&self) -> WidgetSemantics {
        let mut actions = Vec::new();
        if self.is_enabled() {
            actions.push(crate::SemanticsActionKind::Activate);
            actions.push(crate::SemanticsActionKind::SetValue);
            actions.push(if self.open {
                crate::SemanticsActionKind::Collapse
            } else {
                crate::SemanticsActionKind::Expand
            });
            if self.open {
                actions.push(crate::SemanticsActionKind::Dismiss);
            }
        }
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: Some(self.placeholder.clone()),
            value: Some(self.formatted_value()),
            expanded: Some(self.open),
            actions,
            ..Default::default()
        }
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !self.is_enabled() {
            return None;
        }
        match action {
            crate::SemanticsAction::Activate => {
                if self.open {
                    Some(self.close_with(false))
                } else {
                    self.open = true;
                    self.sync_status();
                    self.update_popup_bounds();
                    self.dirty = true;
                    let mut out = WidgetUpdate::default();
                    out.actions.push(UiAction::new(self.id, UiActionKind::Opened));
                    Some(out)
                }
            }
            crate::SemanticsAction::Expand => {
                let mut out = WidgetUpdate::default();
                if !self.open {
                    self.open = true;
                    self.sync_status();
                    self.update_popup_bounds();
                    self.dirty = true;
                    out.actions.push(UiAction::new(self.id, UiActionKind::Opened));
                }
                Some(out)
            }
            crate::SemanticsAction::Collapse | crate::SemanticsAction::Dismiss => {
                Some(self.close_with(false))
            }
            crate::SemanticsAction::SetValue(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    if !self.allow_clear {
                        return None;
                    }
                    return Some(self.clear_value());
                }
                let parsed = TimeValue::parse(trimmed)?;
                if !self.is_user_value_allowed(parsed) {
                    return None;
                }
                let mut out = WidgetUpdate::default();
                if self.value != Some(parsed) {
                    self.value = Some(parsed);
                    out.actions.push(self.changed_action(parsed));
                }
                self.draft = parsed;
                self.text_dirty = false;
                self.text_error = false;
                self.input.set_text(self.format_value(parsed));
                self.sync_status();
                self.dirty = true;
                Some(out)
            }
            _ => None,
        }
    }
}

impl crate::widgets::widget::WidgetSurface for TimePicker {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.sync_input_style();
        self.input.arrange_in_slot(rect);
        self.update_popup_bounds();
        self.layout_dirty = false;
    }
    fn accepts_wheel_input_at(&self, p: Vec2) -> bool {
        self.open
            && self.is_enabled()
            && self
                .visible_columns()
                .iter()
                .enumerate()
                .any(|(i, _)| rect_contains(self.column_rect(i), p))
    }
}

