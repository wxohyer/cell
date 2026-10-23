//! Routed, device independent events. Popup dismissal remains owned by UiScene.
use super::*;
use crate::{EventContext, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, UiKey};

impl DatePicker {
    pub(super) fn routed_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        let focused = ctx.is_focused();
        if self.focused != focused || self.focus_visible != ctx.is_focus_visible() {
            self.focused = focused;
            self.focus_visible = ctx.is_focus_visible();
            self.dirty = true;
        }
        if let UiEventKind::Key(key) = &event.kind {
            if !self.input.preedit().is_empty() && key.key != UiKey::Escape {
                return;
            }
            let calendar_key = matches!(
                key.key,
                UiKey::Enter | UiKey::Escape | UiKey::PageUp | UiKey::PageDown
            ) || (self.open
                && !self.input_dirty
                && matches!(
                    key.key,
                    UiKey::ArrowLeft
                        | UiKey::ArrowRight
                        | UiKey::ArrowUp
                        | UiKey::ArrowDown
                        | UiKey::Home
                        | UiKey::End
                ))
                || (!self.open && key.key == UiKey::ArrowDown);
            if calendar_key {
                let result = self.key(key.key, key.modifiers.shift);
                if let Some(action) = self.action(result) {
                    ctx.apply_widget_update(WidgetUpdate::default().with_action(action));
                }
                ctx.stop_propagation();
                return;
            }
        }
        if let UiEventKind::Focus(focus) = &event.kind {
            if focus.kind == crate::UiFocusEventKind::Out {
                if self.input_dirty && !self.need_confirm && ctx.is_window_focused() {
                    let result = self.confirm();
                    if let Some(action) = self.action(result) {
                        ctx.apply_widget_update(WidgetUpdate::default().with_action(action));
                    }
                }
                self.sync_input();
                if self.open {
                    self.set_open(false);
                    ctx.emit_action(UiActionKind::Closed);
                }
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.kind == PointerEventKind::Cancel {
                self.pointer_down = false;
                self.pressed_cell = None;
                self.hovered = None;
                self.dirty = true;
                self.input_pointer_capture = false;
                self.input.handle_event(ctx, event);
                ctx.release_pointer();
                return;
            }
            if pointer.kind == PointerEventKind::Leave {
                self.hovered = None;
                self.dirty = true;
            }
            if pointer.kind == PointerEventKind::Down {
                ctx.capture_pointer();
                ctx.request_focus();
            }
            if pointer.kind == PointerEventKind::Up {
                ctx.release_pointer();
            }
        }
        if let Some(state) = EventState::from_event(event, focused, ctx.is_focus_visible()) {
            let input_pointer = match &event.kind {
                UiEventKind::Pointer(p) => {
                    if p.kind == PointerEventKind::Down {
                        self.input_pointer_capture = rect_contains(self.input.bounds(), p.position);
                    }
                    self.input_pointer_capture || rect_contains(self.input.bounds(), p.position)
                }
                _ => true,
            };
            if input_pointer {
                let output = self.input_update(state.clone(), ctx.motion_theme());
                ctx.apply_widget_update(output);
            }
            if matches!(&event.kind, UiEventKind::Pointer(p) if p.kind == PointerEventKind::Up) {
                self.input_pointer_capture = false;
            }
            let output = self.apply_event_state(state, 0., ctx.motion_theme());
            ctx.apply_widget_update(output);
        }
    }
}
