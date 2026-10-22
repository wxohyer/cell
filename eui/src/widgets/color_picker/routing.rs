use super::*;

impl ColorPicker {
    pub(super) fn route_event(
        &mut self,
        ctx: &mut crate::EventContext<'_>,
        event: &crate::UiEvent,
    ) {
        use crate::{PointerEventKind as P, UiEventKind as E, UiEventPhase as Phase};
        if let E::Pointer(pointer) = &event.kind {
            let hovered = self.enabled
                && !self.inline_palette
                && pointer.kind != P::Leave
                && pointer.kind != P::Cancel
                && rect_contains(self.trigger_bounds, pointer.position);
            if self.trigger_hovered != hovered {
                self.trigger_hovered = hovered;
                self.dirty = true;
            }
        }
        let cancel = matches!(&event.kind,E::Pointer(p)if p.kind==P::Cancel)
            || matches!(&event.kind,E::Key(k)if k.key==crate::UiKey::Escape)
            || matches!(&event.kind,E::Focus(f)if f.kind==crate::UiFocusEventKind::Out&&!ctx.is_window_focused());
        if cancel && ctx.phase() != Phase::Bubble {
            let update = self.cancel_edit();
            ctx.apply_widget_update(update);
            ctx.release_pointer();
            if matches!(&event.kind, E::Key(_)) {
                if self.open {
                    self.set_open(false);
                    ctx.emit_action(UiActionKind::Closed);
                }
                ctx.stop_propagation();
            }
            return;
        }
        // Descendant movement belongs to this same overlay. Do not close a hover
        // popup when its trigger yields the hit target to one of its text inputs.
        if self.enabled && self.trigger == ColorPickerTrigger::Hover {
            if let E::Pointer(p) = &event.kind {
                if matches!(p.kind, P::Enter | P::Move | P::Leave) {
                    let inside = rect_contains(self.trigger_bounds, p.position)
                        || (self.open && rect_contains(self.popup_bounds, p.position));
                    if inside {
                        self.hover_delay = 0.;
                    } else if self.open && self.dragging.is_none() {
                        self.hover_delay = 0.12;
                        ctx.request_paint();
                    }
                    if inside && p.kind == P::Enter && !self.inline_palette && !self.open {
                        self.set_open(true);
                        ctx.emit_action(UiActionKind::Opened);
                        ctx.request_layout();
                    }
                }
            }
        }
        if ctx.phase() == Phase::Bubble && ctx.target() != self.id {
            if ctx.target() == self.format_select.id() {
                let update = self.sync_format_selection();
                if !update.actions.is_empty() {
                    ctx.apply_widget_update(update);
                    ctx.request_layout();
                }
            } else {
                let update = self.child_edited(ctx.target());
                ctx.apply_widget_update(update);
            }
            return;
        }
        if ctx.phase() != Phase::Target || !self.enabled {
            return;
        }
        if let E::Key(key) = &event.kind {
            if key.key == crate::UiKey::Enter || key.key == crate::UiKey::Space {
                if !self.inline_palette && !self.open {
                    self.set_open(true);
                    ctx.emit_action(UiActionKind::Opened);
                    ctx.request_layout();
                    ctx.stop_propagation();
                    return;
                }
            }
            if self.palette_visible() && ctx.is_focused() && self.dragging.is_none() {
                let before = self.css_value();
                let delta =
                    if key.modifiers.shift { 0.1 } else { 0.01 } * key.repeat_count.max(1) as f32;
                let direction =
                    if matches!(key.key, crate::UiKey::ArrowRight | crate::UiKey::ArrowUp) {
                        1.
                    } else {
                        -1.
                    };
                self.begin_edit();
                let handled = match key.key {
                    crate::UiKey::ArrowLeft
                    | crate::UiKey::ArrowRight
                    | crate::UiKey::ArrowUp
                    | crate::UiKey::ArrowDown => {
                        match self.active_part {
                            ColorPickerPart::Hue => {
                                self.hue = (self.hue + direction * delta).clamp(0., 1.)
                            }
                            ColorPickerPart::Alpha if self.show_alpha => {
                                self.alpha = (self.alpha + direction * delta).clamp(0., 1.)
                            }
                            ColorPickerPart::Stop(_) => {
                                if let Some(ColorPickerValue::Gradient { stops, .. }) =
                                    &self.picker_value
                                {
                                    self.move_stop(
                                        stops[self.active_stop].position + direction * delta,
                                    );
                                }
                            }
                            _ => {
                                if matches!(
                                    key.key,
                                    crate::UiKey::ArrowLeft | crate::UiKey::ArrowRight
                                ) {
                                    self.saturation =
                                        (self.saturation + direction * delta).clamp(0., 1.);
                                } else {
                                    self.brightness =
                                        (self.brightness + direction * delta).clamp(0., 1.);
                                }
                            }
                        }
                        if !matches!(self.active_part, ColorPickerPart::Stop(_)) {
                            self.sync_value_from_hsva();
                        }
                        true
                    }
                    crate::UiKey::Delete | crate::UiKey::Backspace if self.is_gradient() => {
                        self.remove_active_stop()
                    }
                    crate::UiKey::Home | crate::UiKey::End
                        if matches!(self.active_part, ColorPickerPart::Stop(_)) =>
                    {
                        self.move_stop(if key.key == crate::UiKey::Home {
                            0.
                        } else {
                            1.
                        });
                        true
                    }
                    _ => false,
                };
                if handled {
                    if before != self.css_value() {
                        ctx.emit_action_value(UiActionKind::EditStarted, self.baseline_action());
                        ctx.emit_action_value(UiActionKind::ValueChanged, self.action_value(None));
                        ctx.apply_widget_update(self.complete_update());
                    }
                    ctx.stop_propagation();
                    ctx.request_paint();
                    return;
                }
            }
        }
        if let E::Pointer(p) = &event.kind {
            if p.kind == P::Leave {
                if self.hovered.take().is_some() {
                    self.dirty = true;
                }
                return;
            }
            if p.button != crate::PointerButton::Primary {
                return;
            }
            match p.kind {
                P::Down => {
                    ctx.capture_pointer();
                    ctx.request_focus();
                }
                P::Up => ctx.release_pointer(),
                P::Move if self.dragging.is_none() => {
                    let part = self.hit_part(p.position);
                    if self.hovered != part {
                        self.hovered = part;
                        self.dirty = true;
                    }
                    return;
                }
                _ => {}
            }
        }
        if let Some(state) = EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = <Self as Widget>::apply_event_state(self, state, 0., ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }
}
