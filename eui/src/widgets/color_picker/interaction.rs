use super::*;

impl ColorPicker {
    pub(super) fn hit_part(&self, position: Vec2) -> Option<ColorPickerPart> {
        if !self.palette_visible() {
            return None;
        }
        if self.model.mode == ColorPickerMode::Both
            && rect_contains(self.geometry.mode_bounds, position)
        {
            return Some(ColorPickerPart::Mode);
        }
        if self.is_gradient() {
            if rect_contains(self.geometry.remove_stop_bounds, position) {
                return Some(ColorPickerPart::RemoveStop);
            }
            if rect_contains(
                Rect::from_min_max(
                    self.geometry.gradient_bounds.min - Vec2::new(0., 5.),
                    self.geometry.gradient_bounds.max + Vec2::new(0., 8.),
                ),
                position,
            ) {
                if let Some(ColorPickerValue::Gradient { stops, .. }) = &self.model.picker_value
                    && let Some((i, _)) = stops
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            ((self.geometry.gradient_bounds.min.x
                                + s.position * self.geometry.gradient_bounds.width())
                                - position.x)
                                .abs()
                                <= 8.
                        })
                        .min_by(|(_, a), (_, b)| {
                            ((self.geometry.gradient_bounds.min.x
                                + a.position * self.geometry.gradient_bounds.width())
                                - position.x)
                                .abs()
                                .total_cmp(
                                    &((self.geometry.gradient_bounds.min.x
                                        + b.position * self.geometry.gradient_bounds.width())
                                        - position.x)
                                        .abs(),
                                )
                        })
                {
                    return Some(ColorPickerPart::Stop(i));
                }
                return Some(ColorPickerPart::Gradient);
            }
        }
        for (i, bounds) in self.geometry.group_bounds.iter().enumerate() {
            if rect_contains(*bounds, position) {
                return Some(ColorPickerPart::PresetGroup(i));
            }
        }
        if rect_contains(self.geometry.palette_bounds, position) {
            return Some(ColorPickerPart::Palette);
        }
        if rect_contains(self.geometry.hue_bounds, position) {
            return Some(ColorPickerPart::Hue);
        }
        if self
            .geometry
            .alpha_bounds
            .is_some_and(|bounds| rect_contains(bounds, position))
        {
            return Some(ColorPickerPart::Alpha);
        }
        if !self.model.disabled_format && rect_contains(self.geometry.format_bounds, position) {
            return Some(ColorPickerPart::Format);
        }
        if self.model.allow_clear && rect_contains(self.geometry.clear_bounds, position) {
            return Some(ColorPickerPart::Clear);
        }
        self.geometry
            .preset_bounds
            .iter()
            .enumerate()
            .find_map(|(index, bounds)| {
                rect_contains(*bounds, position).then_some(ColorPickerPart::Preset(index))
            })
    }

    pub(super) fn sync_value_from_hsva(&mut self) -> Color32 {
        let color = hsva_to_color32(
            self.model.hue,
            self.model.saturation,
            self.model.brightness,
            if self.model.show_alpha {
                self.model.alpha
            } else {
                1.0
            },
        );
        let changed = self.model.value != Some(color);
        self.model.value = Some(color);
        self.store_active_color();
        if changed {
            self.model.dirty = true;
        }
        self.sync_fields(self.gesture.editing_field());
        color
    }

    pub(super) fn apply_pointer(&mut self, part: ColorPickerPart, position: Vec2) -> Option<Color32> {
        match part {
            ColorPickerPart::Palette => {
                self.model.saturation = normalized_x(self.geometry.palette_bounds, position.x);
                self.model.brightness =
                    1.0 - normalized_y(self.geometry.palette_bounds, position.y);
            }
            ColorPickerPart::Hue => {
                self.model.hue = normalized_x(self.geometry.hue_bounds, position.x);
            }
            ColorPickerPart::Alpha => {
                let bounds = self.geometry.alpha_bounds?;
                self.model.alpha = normalized_x(bounds, position.x);
            }
            ColorPickerPart::Stop(_) => {
                self.move_stop(normalized_x(self.geometry.gradient_bounds, position.x));
                return Some(self.color());
            }
            _ => return None,
        }
        Some(self.sync_value_from_hsva())
    }

    /// 推进触发器、色板和预设的输入状态，返回候选颜色及编辑段事件。
    pub fn update_interaction(&mut self, interaction: EventState) -> ColorPickerEvent {
        if self.focused != interaction.focus || self.focus_visible != interaction.focus_visible {
            self.focused = interaction.focus;
            self.focus_visible = interaction.focus_visible;
            self.model.dirty = true;
        }
        if !self.model.enabled {
            self.gesture = if interaction.pointer.is_some_and(|pointer| pointer.pressed) {
                GestureState::PointerDown
            } else {
                GestureState::Idle
            };
            return ColorPickerEvent::None;
        }
        if interaction.activate && self.focused && !self.model.inline_palette {
            let open = !self.model.open;
            self.set_open(open);
            return if open {
                ColorPickerEvent::Opened
            } else {
                ColorPickerEvent::Closed
            };
        }
        let Some(pointer) = interaction.pointer else {
            return ColorPickerEvent::None;
        };
        let just_pressed = pointer.pressed && !self.gesture.is_pointer_down();
        let just_released = pointer.released;
        if pointer.pressed {
            if matches!(self.gesture, GestureState::Idle) {
                self.gesture = GestureState::PointerDown;
            }
        } else if matches!(self.gesture, GestureState::PointerDown) {
            self.gesture = GestureState::Idle;
        }
        let in_trigger = !self.model.inline_palette
            && rect_contains(self.geometry.trigger_bounds, pointer.position);
        let in_popup = self.palette_visible()
            && rect_contains(self.geometry.popup_bounds, pointer.position);
        let part = self.hit_part(pointer.position);
        if self.hovered != part {
            self.hovered = part;
            self.model.dirty = true;
        }

        if just_pressed {
            if self.model.allow_clear
                && !self.model.inline_palette
                && self.model.value.is_some()
                && rect_contains(self.geometry.trigger_clear_bounds, pointer.position)
            {
                self.begin_edit();
                self.model.value = None;
                self.model.picker_value = None;
                self.model.dirty = true;
                return ColorPickerEvent::Cleared;
            }
            if in_trigger {
                let open = !self.model.open;
                self.set_open(open);
                return if open {
                    ColorPickerEvent::Opened
                } else {
                    ColorPickerEvent::Closed
                };
            }
            if self.palette_visible() {
                match part {
                    Some(
                        ColorPickerPart::Palette | ColorPickerPart::Hue | ColorPickerPart::Alpha,
                    ) => {
                        let part = part.expect("matched interactive color part");
                        self.begin_edit();
                        self.active_part = part;
                        self.gesture = GestureState::Dragging(part, pointer.position);
                        if let Some(color) = self.apply_pointer(part, pointer.position) {
                            return ColorPickerEvent::Changed { color, part };
                        }
                    }
                    Some(ColorPickerPart::Mode) => {
                        self.begin_edit();
                        self.select_gradient(
                            pointer.position.x
                                > self.geometry.mode_bounds.min.x
                                    + self.geometry.mode_bounds.width() * 0.5,
                        );
                        return ColorPickerEvent::Changed {
                            color: self.color(),
                            part: ColorPickerPart::Mode,
                        };
                    }
                    Some(ColorPickerPart::Gradient) => {
                        self.begin_edit();
                        if self.add_stop(normalized_x(
                            self.geometry.gradient_bounds,
                            pointer.position.x,
                        )) {
                            let part = ColorPickerPart::Stop(self.model.active_stop);
                            self.gesture = GestureState::Dragging(part, pointer.position);
                            self.active_part = part;
                            return ColorPickerEvent::Changed {
                                color: self.color(),
                                part,
                            };
                        }
                    }
                    Some(ColorPickerPart::Stop(index)) => {
                        self.begin_edit();
                        self.set_active_stop(index);
                        let part = ColorPickerPart::Stop(index);
                        self.gesture = GestureState::Dragging(part, pointer.position);
                        self.active_part = part;
                        return ColorPickerEvent::Changed {
                            color: self.color(),
                            part,
                        };
                    }
                    Some(ColorPickerPart::RemoveStop) => {
                        self.begin_edit();
                        if self.remove_active_stop() {
                            return ColorPickerEvent::Changed {
                                color: self.color(),
                                part: ColorPickerPart::RemoveStop,
                            };
                        }
                    }
                    Some(ColorPickerPart::PresetGroup(index)) => {
                        self.model.group_open[index] = !self.model.group_open[index];
                        self.update_popup_bounds();
                        self.model.layout_dirty |= self.model.inline_palette;
                        self.model.dirty = true;
                    }
                    Some(ColorPickerPart::Format) => {}
                    Some(ColorPickerPart::Preset(index)) => {
                        if let Some(color) = self.model.presets.get(index).copied() {
                            self.begin_edit();
                            let (h, s, v, a) = color32_to_hsva(color);
                            self.model.hue = h;
                            self.model.saturation = s;
                            self.model.brightness = v;
                            self.model.alpha = if self.model.show_alpha { a } else { 1. };
                            self.sync_value_from_hsva();
                            return ColorPickerEvent::Changed {
                                color,
                                part: ColorPickerPart::Preset(index),
                            };
                        }
                    }
                    Some(ColorPickerPart::Clear) => {
                        self.begin_edit();
                        self.model.value = None;
                        self.model.picker_value = None;
                        self.model.dirty = true;
                        return ColorPickerEvent::Cleared;
                    }
                    None if !in_popup && !self.model.inline_palette => {
                        self.set_open(false);
                        return ColorPickerEvent::Closed;
                    }
                    _ => {}
                }
            }
        }
        // Up 可能携带最后一段位移；未移动时不要将色标吸到手柄的按下位置。
        if (pointer.pressed || just_released)
            && let GestureState::Dragging(part, last) = self.gesture
            && (last.x != pointer.position.x
                || (part == ColorPickerPart::Palette && last.y != pointer.position.y))
        {
            self.gesture = GestureState::Dragging(part, pointer.position);
            let before_drag = self.model.picker_value.clone();
            if let Some(color) = self.apply_pointer(part, pointer.position)
                && !just_released
                && before_drag != self.model.picker_value
            {
                return ColorPickerEvent::Changed { color, part };
            }
        }
        if just_released && self.gesture.dragging_part().is_some() {
            self.gesture = GestureState::Idle;
            self.model.dirty = true;
            return ColorPickerEvent::Completed(self.color());
        }
        if just_released {
            self.gesture = GestureState::Idle;
        }
        ColorPickerEvent::None
    }

    pub(super) fn route_event(
        &mut self,
        ctx: &mut crate::EventContext<'_>,
        event: &crate::UiEvent,
    ) {
        use crate::{PointerEventKind as P, UiEventKind as E, UiEventPhase as Phase};
        if let E::Frame { delta_seconds } = &event.kind {
            if ctx.phase() == Phase::Target {
                let update = self.update_frame_impl(*delta_seconds, ctx.motion_theme());
                ctx.apply_widget_update(update);
            }
            return;
        }
        if let E::Pointer(pointer) = &event.kind {
            let hovered = self.model.enabled
                && !self.model.inline_palette
                && pointer.kind != P::Leave
                && pointer.kind != P::Cancel
                && rect_contains(self.geometry.trigger_bounds, pointer.position);
            if self.trigger_hovered != hovered {
                self.trigger_hovered = hovered;
                self.model.dirty = true;
            }
        }
        if ctx.cancels_edit(event) && ctx.phase() != Phase::Bubble {
            let update = self.cancel_edit();
            ctx.apply_widget_update(update);
            ctx.release_pointer();
            if matches!(&event.kind, E::Key(_)) {
                if self.model.open {
                    self.set_open(false);
                    ctx.emit_action(UiActionKind::Closed);
                }
                ctx.stop_propagation();
            }
            return;
        }
        // 后代间的指针移动仍属于同一浮层；触发器将命中目标交给
        // 自身文本输入框时，不关闭悬停弹层。
        if self.model.enabled
            && self.model.trigger == ColorPickerTrigger::Hover
            && let E::Pointer(p) = &event.kind
            && matches!(p.kind, P::Enter | P::Move | P::Leave)
        {
            let inside = rect_contains(self.geometry.trigger_bounds, p.position)
                || (self.model.open && rect_contains(self.geometry.popup_bounds, p.position));
            if inside {
                self.hover_delay = 0.;
            } else if self.model.open && self.gesture.dragging_part().is_none() {
                self.hover_delay = 0.12;
                ctx.request_paint();
            }
            if inside && p.kind == P::Enter && !self.model.inline_palette && !self.model.open {
                self.set_open(true);
                ctx.emit_action(UiActionKind::Opened);
                ctx.request_layout();
            }
        }
        if ctx.phase() == Phase::Bubble && ctx.target() != self.id {
            if ctx.target() == self.children.format_select.id() {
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
        if ctx.phase() != Phase::Target || !self.model.enabled {
            return;
        }
        if let E::Key(key) = &event.kind {
            if (key.key == crate::UiKey::Enter || key.key == crate::UiKey::Space)
                && !self.model.inline_palette
                && !self.model.open
            {
                self.set_open(true);
                ctx.emit_action(UiActionKind::Opened);
                ctx.request_layout();
                ctx.stop_propagation();
                return;
            }
            if self.palette_visible()
                && ctx.is_focused()
                && self.gesture.dragging_part().is_none()
            {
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
                                self.model.hue = (self.model.hue + direction * delta).clamp(0., 1.)
                            }
                            ColorPickerPart::Alpha if self.model.show_alpha => {
                                self.model.alpha =
                                    (self.model.alpha + direction * delta).clamp(0., 1.)
                            }
                            ColorPickerPart::Stop(_) => {
                                if let Some(ColorPickerValue::Gradient { stops, .. }) =
                                    &self.model.picker_value
                                {
                                    self.move_stop(
                                        stops[self.model.active_stop].position + direction * delta,
                                    );
                                }
                            }
                            _ => {
                                if matches!(
                                    key.key,
                                    crate::UiKey::ArrowLeft | crate::UiKey::ArrowRight
                                ) {
                                    self.model.saturation =
                                        (self.model.saturation + direction * delta).clamp(0., 1.);
                                } else {
                                    self.model.brightness =
                                        (self.model.brightness + direction * delta).clamp(0., 1.);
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
                    self.model.dirty = true;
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
                P::Move if self.gesture.dragging_part().is_none() => {
                    let part = self.hit_part(p.position);
                    if self.hovered != part {
                        self.hovered = part;
                        self.model.dirty = true;
                    }
                    return;
                }
                _ => {}
            }
        }
        if let Some(state) = EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state_impl(state, 0., ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }

    pub(super) fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let previous_drag = self.gesture.dragging_part();
        let before = self.model.picker_value.clone();
        let event = ColorPicker::update_interaction(self, interaction);
        let current_drag = self.gesture.dragging_part();
        let started = previous_drag.is_none() && current_drag.is_some();
        let completed = matches!(event, ColorPickerEvent::Completed(_));
        let changed = before != self.model.picker_value;
        let immediate = current_drag.is_none() && previous_drag.is_none() && changed;
        let mut update = WidgetUpdate::default();
        if started || immediate {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::EditStarted)
                    .with_value(self.baseline_action()),
            );
        }
        match event {
            ColorPickerEvent::Opened => update
                .actions
                .push(UiAction::new(self.id, UiActionKind::Opened)),
            ColorPickerEvent::Closed => update
                .actions
                .push(UiAction::new(self.id, UiActionKind::Closed)),
            ColorPickerEvent::Cleared => update.actions.push(
                UiAction::new(self.id, UiActionKind::Cleared)
                    .with_value(self.action_value(Some(UiColorSource::Clear))),
            ),
            ColorPickerEvent::Completed(_) if changed => update.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(self.action_value(previous_drag.map(color_action_source))),
            ),
            ColorPickerEvent::Changed { part, .. } if changed => update.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(self.action_value(Some(color_action_source(part)))),
            ),
            ColorPickerEvent::Cancelled => update.actions.push(
                UiAction::new(self.id, UiActionKind::EditCancelled)
                    .with_value(self.action_value(None)),
            ),
            _ => {}
        }
        if completed || immediate {
            update.actions.extend(self.complete_update().actions);
        }
        update
    }

    pub(super) fn perform_semantics_action_impl(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !self.model.enabled || self.gesture.dragging_part().is_some() {
            return None;
        }
        match action {
            crate::SemanticsAction::Activate if !self.model.inline_palette => {
                let next = !self.model.open;
                self.set_open(next);
                let mut update = WidgetUpdate::default();
                update.actions.push(UiAction::new(
                    self.id,
                    if next {
                        UiActionKind::Opened
                    } else {
                        UiActionKind::Closed
                    },
                ));
                Some(update)
            }
            crate::SemanticsAction::Expand if !self.model.inline_palette => {
                let mut update = WidgetUpdate::default();
                if !self.model.open {
                    self.set_open(true);
                    update.actions.push(UiAction::new(self.id, UiActionKind::Opened));
                }
                Some(update)
            }
            crate::SemanticsAction::Collapse | crate::SemanticsAction::Dismiss
                if !self.model.inline_palette =>
            {
                let mut update = WidgetUpdate::default();
                if self.model.open {
                    self.set_open(false);
                    update.actions.push(UiAction::new(self.id, UiActionKind::Closed));
                }
                Some(update)
            }
            crate::SemanticsAction::SetValue(text) => {
                let before = self.css_value();
                let old = self.model.picker_value.clone();
                self.set_css_value(text).ok()?;
                let mut update = WidgetUpdate::default();
                if before != self.css_value() {
                    self.model.baseline = old;
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::EditStarted)
                            .with_value(self.baseline_action()),
                    );
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::ValueChanged)
                            .with_value(self.action_value(None)),
                    );
                    update.actions.extend(self.complete_update().actions);
                }
                Some(update)
            }
            _ => None,
        }
    }

    pub(super) fn update_frame_impl(&mut self, dt: f32, _motion: MotionTheme) -> WidgetUpdate {
        if self.hover_delay <= 0. {
            return WidgetUpdate::default();
        }
        if self.gesture.is_editing() {
            self.hover_delay = 0.;
            return WidgetUpdate::default();
        }
        self.hover_delay = (self.hover_delay - dt.max(0.)).max(0.);
        if self.hover_delay == 0. && self.model.open {
            self.set_open(false);
            return WidgetUpdate::default()
                .with_action(UiAction::new(self.id, UiActionKind::Closed));
        }
        WidgetUpdate::default()
    }
}
