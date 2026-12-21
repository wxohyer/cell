//! 接收路由后的设备无关事件；弹层关闭仍由 UiScene 管理。
use super::*;
use crate::{EventContext, PointerEventKind, UiEvent, UiEventKind, UiEventPhase, UiKey};

impl DatePicker {
    fn open_context_menu(&mut self, scene_position: Vec2) {
        let has_selection = self.input.selection_range().is_some();
        let capabilities = super::super::edit_context_menu::EditMenuCapabilities::full(
            !self.input_read_only && has_selection,
            has_selection,
            !self.input_read_only,
            !self.input.text().is_empty(),
        );
        self.context_menu.open(
            self.id,
            "date-picker-context-menu",
            &self.theme,
            scene_position,
            capabilities,
        );
        self.dirty = true;
    }

    pub(super) fn routed_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.enabled {
            return;
        }
        if ctx.phase() == UiEventPhase::Bubble {
            if let Some(command) = self.context_menu.take_command() {
                self.dirty = true;
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
                let output = self.input_update(
                    EventState {
                        focus: true,
                        focus_visible: ctx.is_focus_visible(),
                        text_edit: Some(command.into_text_edit()),
                        ..Default::default()
                    },
                    ctx.motion_theme(),
                );
                ctx.apply_widget_update(output);
            } else if let UiEventKind::Pointer(pointer) = &event.kind
                && pointer.button == crate::PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
                && rect_contains(self.field_bounds, pointer.position)
            {
                self.open_context_menu(ctx.scene_position(pointer.position));
                ctx.request_focus();
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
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
                if self.context_menu.close() {
                    self.dirty = true;
                }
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
            if pointer.button == crate::PointerButton::Secondary {
                if pointer.kind == PointerEventKind::Down
                    && rect_contains(self.field_bounds, pointer.position)
                {
                    self.open_context_menu(ctx.scene_position(pointer.position));
                    ctx.request_focus();
                    ctx.request_layout();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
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
            if pointer.button == crate::PointerButton::Primary {
                if pointer.kind == PointerEventKind::Down {
                    ctx.capture_pointer();
                    ctx.request_focus();
                }
                if pointer.kind == PointerEventKind::Up {
                    ctx.release_pointer();
                }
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
            let output = self.apply_event_state_impl(state, 0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            if focused
                && matches!(
                    &event.kind,
                    UiEventKind::Command(command)
                        if matches!(
                            command.command,
                            crate::UiCommand::SelectAll
                                | crate::UiCommand::Copy
                                | crate::UiCommand::Cut
                                | crate::UiCommand::Paste
                        )
                )
            {
                ctx.stop_propagation();
            }
        }
    }
}
