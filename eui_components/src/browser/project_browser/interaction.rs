use super::state::BrowserGestureState;
use super::{ProjectBrowser, rect_contains};
use eui::{
    EventContext, EventState, PointerButton, PointerEventKind, UiActionKind, UiActionValue,
    UiEvent, UiEventKind, UiEventPhase, UiKey, UiSelectionKey, Widget, WidgetSurface, WidgetUpdate,
};

impl ProjectBrowser {
    pub(super) fn update_frame_browser(
        &mut self,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        if self.rename.target.is_some() {
            if self.rename.was_focused && !self.rename.input.is_focused() {
                self.cancel_rename();
                return WidgetUpdate {
                    layout_requested: true,
                    ..WidgetUpdate::default()
                };
            }
            self.rename.was_focused |= self.rename.input.is_focused();
            let bounds = self.rename.input.bounds();
            if self.inline_rename_geometry().map(|(rect, _)| rect) != Some(bounds) {
                self.layout_inline_rename();
                return WidgetUpdate {
                    layout_requested: true,
                    ..WidgetUpdate::default()
                };
            }
        }
        WidgetUpdate::default()
    }

    pub(super) fn apply_event_state_browser(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if let Some(pointer) = interaction.pointer {
            let toolbar = self
                .geometry
                .toolbar_bounds
                .iter()
                .position(|bounds| rect_contains(*bounds, pointer.position));
            if self.panes.hovered_toolbar != toolbar {
                self.panes.hovered_toolbar = toolbar;
                self.dirty = true;
            }
            if pointer.pressed {
                self.gesture = match toolbar {
                    Some(index) => BrowserGestureState::PressingToolbar(index),
                    None => BrowserGestureState::Idle,
                };
            }
            if pointer.released {
                let pressed_toolbar = self.gesture.take_pressed_toolbar();
                if pressed_toolbar == toolbar
                    && let Some(index) = toolbar
                    && let Some(action) = self.activate_toolbar(index)
                {
                    output.layout_requested = true;
                    output.actions.push(action);
                }
            }
        }
        output
    }

    pub(super) fn handle_browser_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Frame { delta_seconds } = &event.kind
        {
            let update = self.update_frame_browser(*delta_seconds, ctx.motion_theme());
            ctx.apply_widget_update(update);
            return;
        }
        if ctx.phase() == UiEventPhase::Capture
            && let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && pointer.kind == PointerEventKind::Down
            && self
                .panes
                .splitter
                .captures_pointer_before_children(pointer.position)
        {
            self.cancel_drag();
            self.cancel_rename();
            return;
        }
        if self.panes.splitter.is_dragging() {
            return;
        }
        if self.handle_drag_event(ctx, event) {
            return;
        }
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            && let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Secondary
            && pointer.kind == PointerEventKind::Down
            && self.model.state.asset_view_visible
            && rect_contains(self.panes.asset_scroll().viewport_rect(), pointer.position)
            && self
                .asset_view()
                .item_at(pointer.position + self.panes.asset_scroll().scroll_offset())
                .is_none()
            && let Some(location) = &self.model.state.current_location
        {
            self.context.pointer = Some(pointer.position);
            ctx.emit_action_value(
                UiActionKind::ContextRequested,
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(location.entry_key.clone())),
                },
            );
            ctx.request_layout();
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == UiEventPhase::Capture {
            if matches!(&event.kind, UiEventKind::Wheel(_)) && self.rename.target.is_some() {
                // ScrollView translates its child without relaying out this sibling editor.
                ctx.request_layout();
            }
            if let UiEventKind::Pointer(pointer) = &event.kind
                && pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
            {
                self.context.pointer = Some(pointer.position);
            }
            if matches!(&event.kind, UiEventKind::Key(key) if key.key == UiKey::Escape)
                && self.rename.target.is_some()
            {
                self.cancel_rename();
                ctx.request_layout();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state_browser(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }
}
