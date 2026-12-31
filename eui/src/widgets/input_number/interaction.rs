use super::*;

impl InputNumber {
    pub(super) fn hit_test(&self, position: Vec2) -> Option<InputRegion> {
        let (upper, lower) = self.spinner_rects();
        if rect_contains(upper, position) {
            Some(InputRegion::Increment)
        } else if rect_contains(lower, position) {
            Some(InputRegion::Decrement)
        } else if rect_contains(self.geometry.field_bounds, position) {
            Some(InputRegion::Field)
        } else {
            None
        }
    }

    pub(super) fn adjust_by_step(&mut self, direction: f64) -> Option<InputNumberEvent> {
        if !self.model.enabled || self.model.read_only {
            return None;
        }
        let next = self.clamp_value(decimal_step(
            self.model.value,
            self.effective_step(),
            direction,
        ));
        if !next.is_finite() {
            return None;
        }
        if next != self.model.value {
            self.model.value = next;
            self.sync_buffer_with_value();
            self.model.dirty = true;
            if direction > 0.0 {
                Some(InputNumberEvent::Incremented(self.model.value))
            } else {
                Some(InputNumberEvent::Decremented(self.model.value))
            }
        } else {
            None
        }
    }

    pub(super) fn field_drag_enabled(&self) -> bool {
        self.model.drag_to_adjust
            && !self.edit.field_text_mode
            && self.model.enabled
            && !self.model.read_only
    }

    pub(super) fn starts_field_drag(&self, position: Vec2) -> bool {
        self.field_drag_enabled()
            && matches!(
                self.gesture,
                GestureState::PressedField { origin }
                    if (position.x - origin.x).abs()
                        >= crate::widgets::gesture::current_gesture_config().drag_threshold
            )
    }

    pub(super) fn update_drag_value(&mut self, position: Vec2) -> Option<InputNumberEvent> {
        if self.model.read_only || !self.model.enabled {
            return None;
        }
        let target = match &mut self.gesture {
            GestureState::ScrubbingField {
                origin_x,
                scrub_value,
                ..
            } => {
                let delta = f64::from(position.x - *origin_x);
                if delta == 0.0 || !delta.is_finite() {
                    self.model.value
                } else {
                    let integer = self.model.step >= 1.0;
                    let precision = self.model.step.min(1.0);
                    let magnitude = scrub_value.abs();
                    // 每个逻辑像素推进当前数量级的一步，Shift 降至十分之一。
                    let mut step = if magnitude < 10.0 * precision {
                        precision
                    } else {
                        10.0_f64.powf(magnitude.log10().floor() - 1.0)
                    };
                    if self.scrub_fine {
                        step *= 0.1;
                    }
                    if integer {
                        step = step.max(1.0);
                    }
                    let mut next_scrub = *scrub_value + delta * step;
                    if let Some(min) = self.model.min
                        && next_scrub < min
                    {
                        next_scrub = min;
                    }
                    if let Some(max) = self.model.max
                        && next_scrub > max
                    {
                        next_scrub = max;
                    }
                    *scrub_value = next_scrub;
                    *origin_x = position.x;
                    let scale = 10.0_f64.powf((-precision.log10().floor()).clamp(0.0, 100.0));
                    (next_scrub * scale).round() / scale
                }
            }
            GestureState::ScrubbingSpinner {
                origin,
                start_value,
                moved,
                ..
            } => {
                let sensitivity = if self.style.drag_sensitivity.is_finite()
                    && self.style.drag_sensitivity > 0.0
                {
                    self.style.drag_sensitivity
                } else {
                    8.0
                };
                let increments = f64::from((origin.y - position.y) / sensitivity).trunc();
                *moved |= increments != 0.0;
                decimal_step(*start_value, self.model.step, increments)
            }
            _ => return None,
        };
        let target = self.clamp_value(target);
        if target.is_finite() && target != self.model.value {
            self.model.value = target;
            self.sync_buffer_with_value();
            Some(InputNumberEvent::Changed(self.model.value))
        } else {
            None
        }
    }

    pub(super) fn text_origin(&self) -> Vec2 {
        let prefix = if self.model.prefix.is_empty() {
            0.0
        } else {
            let Ok(layout) = crate::widgets::widget::editing_text_layout_with_request(
                &self.model.prefix,
                self.style.font_size,
                None,
                &crate::font::FontRequest::default(),
            ) else {
                self.geometry.text_geometry.borrow_mut().take();
                self.geometry.caret_rect.set(None);
                return Vec2::ZERO;
            };
            self.prefix_column_width(layout.bounds.width())
        };
        Vec2::new(
            self.geometry.field_bounds.min.x + self.style.padding.x + prefix
                - self.geometry.text_scroll.get(),
            self.geometry.field_bounds.min.y + self.style.padding.y,
        )
    }

    pub(super) fn cache_geometry(
        &self,
        text: &str,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
        placement_reusable: bool,
    ) {
        // 前缀度量也决定文本起点；任一测量发生临时失败时，
        // 即使目录标记未变化，也必须重试。
        *self.geometry.text_geometry.borrow_mut() = (placement_reusable && layout.is_reusable())
            .then(|| self.make_geometry(text, layout, origin));
    }

    pub(super) fn make_geometry(
        &self,
        text: &str,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
    ) -> NumberGeometry {
        NumberGeometry {
            text: text.to_owned(),
            field: self.geometry.field_bounds,
            font_size: self.style.font_size,
            padding: self.style.padding,
            prefix: self.model.prefix.clone(),
            geometry: Arc::clone(&layout.geometry),
            stamp: layout.stamp,
            origin,
        }
    }

    pub(super) fn geometry_matches(&self, cache: &NumberGeometry) -> bool {
        cache.text == self.edit.edit_buffer
            && cache.field == self.geometry.field_bounds
            && cache.font_size == self.style.font_size
            && cache.padding == self.style.padding
            && cache.prefix == self.model.prefix
            && cache.stamp == crate::widgets::widget::font_measurement_stamp()
    }

    pub(super) fn cursor_from_pointer(&self, position: Vec2) -> usize {
        if let Some(cache) = self.geometry.painted_geometry.borrow().as_ref()
            && self.geometry_matches(cache)
        {
            return cache
                .geometry
                .hit_test(position - cache.origin)
                .min(self.edit.edit_buffer.len());
        }
        let cache = self.geometry.text_geometry.borrow();
        if let Some(cache) = cache.as_ref()
            && self.geometry_matches(cache)
        {
            return cache
                .geometry
                .hit_test(position - cache.origin)
                .min(self.edit.edit_buffer.len());
        }
        drop(cache);
        let Ok(layout) = crate::widgets::widget::editing_text_layout_with_request(
            &self.edit.edit_buffer,
            self.style.font_size,
            None,
            &crate::font::FontRequest::default(),
        ) else {
            self.geometry.text_geometry.borrow_mut().take();
            self.geometry.caret_rect.set(None);
            return 0;
        };
        layout
            .geometry
            .hit_test(position - self.text_origin())
            .min(self.edit.edit_buffer.len())
    }

    pub(super) fn edited_buffer_changes_value(&self) -> bool {
        self.edit.buffer_modified
            && self
                .edit
                .edit_buffer
                .trim()
                .parse::<f64>()
                .ok()
                .is_some_and(|value| value.is_finite() && value != self.model.value)
    }

    /// 解析并接纳有效文本候选，无效或非有限输入恢复运行值文本，不冒充有效提交。
    pub(super) fn commit_edit_buffer(&mut self) -> Option<InputNumberEvent> {
        if !self.edit.buffer_modified {
            return None;
        }
        let trimmed = self.edit.edit_buffer.trim();
        if trimmed.is_empty() || trimmed == "-" || trimmed == "." || trimmed == "-." {
            self.sync_buffer_with_value();
            return None;
        }
        if let Ok(parsed) = trimmed.parse::<f64>()
            && parsed.is_finite()
        {
            let clamped = self.clamp_value(parsed);
            if clamped != self.model.value {
                self.model.value = clamped;
                self.sync_buffer_with_value();
                self.model.dirty = true;
                return Some(InputNumberEvent::Changed(self.model.value));
            }
        }
        self.sync_buffer_with_value();
        None
    }

    /// ASCII 数字编辑缓冲区内已选择的字节范围。
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let anchor = self.edit.selection_anchor?;
        (anchor != self.edit.cursor)
            .then(|| anchor.min(self.edit.cursor)..anchor.max(self.edit.cursor))
    }

    pub(super) fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            // Shift 导航可使光标回到锚点；普通删除在移动光标或缩短缓冲区前，
            // 必须清除该已折叠的选择锚点。
            self.edit.selection_anchor = None;
            return false;
        };
        self.edit.cursor = range.start;
        self.edit.edit_buffer.drain(range);
        self.edit.selection_anchor = None;
        true
    }

    pub(super) fn collapse_selection(&mut self, to_end: bool) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.edit.cursor = if to_end { range.end } else { range.start };
        self.edit.selection_anchor = None;
        true
    }

    pub(super) fn apply_text_edit(&mut self, edit: &TextEditState) -> bool {
        if !self.model.read_only {
            if let Some(preedit) = &edit.preedit {
                self.edit.composition_pending = !preedit.is_empty();
            }
            if edit.insert.is_some() {
                self.edit.composition_pending = false;
            }
        }
        self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        let before = (self.edit.cursor, self.edit.selection_anchor);
        let mut changed = false;
        if edit.select_all {
            self.edit.selection_anchor = Some(0);
            self.edit.cursor = self.edit.edit_buffer.len();
        }
        if !self.model.read_only {
            if let Some(insert) = &edit.insert {
                // 按替换后实际保留的文本验证；被选中的小数点与符号
                // 不得抑制新数值中的小数点与符号。
                let range = self
                    .selection_range()
                    .unwrap_or(self.edit.cursor..self.edit.cursor);
                let mut remaining = self.edit.edit_buffer.clone();
                remaining.drain(range.clone());
                let sanitized = sanitize_insert(&remaining, range.start, insert);
                if !sanitized.is_empty() {
                    self.edit.edit_buffer.replace_range(range.clone(), &sanitized);
                    self.edit.cursor = range.start + sanitized.len();
                    self.edit.selection_anchor = None;
                    changed = true;
                }
            }
            let mut backspace = edit.backspace;
            if backspace > 0 && self.delete_selection() {
                backspace -= 1;
                changed = true;
            }
            for _ in 0..backspace {
                if self.edit.cursor > 0 {
                    self.edit.cursor -= 1;
                    self.edit.edit_buffer.remove(self.edit.cursor);
                    changed = true;
                }
            }
            let mut delete = edit.delete;
            if delete > 0 && self.delete_selection() {
                delete -= 1;
                changed = true;
            }
            for _ in 0..delete {
                if self.edit.cursor < self.edit.edit_buffer.len() {
                    self.edit.edit_buffer.remove(self.edit.cursor);
                    changed = true;
                }
            }
        }
        let navigating =
            edit.move_left > 0 || edit.move_right > 0 || edit.move_to_start || edit.move_to_end;
        if navigating {
            if edit.extend_selection {
                self.edit.selection_anchor.get_or_insert(self.edit.cursor);
            }
            for _ in 0..edit.move_left {
                if edit.extend_selection || !self.collapse_selection(false) {
                    self.edit.cursor = self.edit.cursor.saturating_sub(1);
                }
            }
            for _ in 0..edit.move_right {
                if edit.extend_selection || !self.collapse_selection(true) {
                    self.edit.cursor = (self.edit.cursor + 1).min(self.edit.edit_buffer.len());
                }
            }
            if edit.move_to_start {
                self.edit.cursor = 0;
            }
            if edit.move_to_end {
                self.edit.cursor = self.edit.edit_buffer.len();
            }
            if !edit.extend_selection {
                self.edit.selection_anchor = None;
            }
        }
        self.edit.buffer_modified |= changed;
        changed || before != (self.edit.cursor, self.edit.selection_anchor)
    }

    /// 处理数字文本与步进按钮输入，返回本次数字变化；编辑生命周期由统一路由回执承载。
    pub fn update_interaction(&mut self, interaction: EventState) -> InputNumberEvent {
        self.edit.submitted_value = None;
        let mut result = InputNumberEvent::None;

        if !self.model.enabled {
            if self.hovered.is_some()
                || self.edit.focused
                || self.edit.focus_visible
                || self.gesture != GestureState::Idle
            {
                self.hovered = None;
                self.gesture = GestureState::Idle;
                self.edit.focused = false;
                self.edit.focus_visible = false;
                self.model.dirty = true;
            }
            return InputNumberEvent::None;
        }

        // 先聚焦再做指针命中测试，防止格式化清除新选择。
        if !self.edit.focused && interaction.focus {
            self.edit.focused = true;
            if !self.edit.field_text_mode {
                self.sync_buffer_with_value();
            }
        }
        if let Some(pointer) = interaction.pointer {
            let region = self.hit_test(pointer.position);
            if self.hovered != region {
                self.hovered = region;
                self.model.dirty = true;
            }
            if pointer.pressed && self.gesture == GestureState::Idle {
                self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
                if region == Some(InputRegion::Field) {
                    if self.field_drag_enabled() {
                        self.gesture = GestureState::PressedField {
                            origin: pointer.position,
                        };
                    } else {
                        self.edit.cursor = self.cursor_from_pointer(pointer.position);
                        self.edit.selection_anchor = Some(self.edit.cursor);
                        self.gesture = GestureState::SelectingText;
                    }
                } else if let Some(spinner_region) = region
                    && !self.model.read_only
                {
                    // 应用步进前，先按已输入值延续文本草稿。
                    result = self.commit_edit_buffer().unwrap_or(result);
                    self.gesture = GestureState::ScrubbingSpinner {
                        region: spinner_region,
                        origin: pointer.position,
                        start_value: self.model.value,
                        moved: false,
                    };
                    self.edit.selection_anchor = None;
                }
                self.model.dirty = true;
            }
            if self.gesture.is_selecting_text() {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.edit.cursor != cursor {
                    self.edit.cursor = cursor;
                    self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
                    self.model.dirty = true;
                }
            }
            // 单击仍定位文本光标，横移达到一个完整步长才开始调值。
            if let GestureState::PressedField { origin } = self.gesture
                && self.field_drag_enabled()
                && (pointer.position.x - origin.x).abs()
                    >= crate::widgets::gesture::current_gesture_config().drag_threshold
            {
                result = self.commit_edit_buffer().unwrap_or(result);
                self.gesture = GestureState::ScrubbingField {
                    origin_x: origin.x,
                    start_value: self.model.value,
                    scrub_value: self.model.value,
                };
                self.edit.selection_anchor = None;
            }
            if self.gesture.is_dragging() {
                result = self.update_drag_value(pointer.position).unwrap_or(result);
            }
            if pointer.released {
                if matches!(self.gesture, GestureState::PressedField { .. })
                    && self.field_drag_enabled()
                    && region == Some(InputRegion::Field)
                {
                    self.edit.field_text_mode = true;
                    self.edit.cursor = self.edit.edit_buffer.len();
                    self.edit.selection_anchor = Some(0);
                }
                if let GestureState::ScrubbingSpinner {
                    region: active_region,
                    moved: false,
                    ..
                } = self.gesture
                    && Some(active_region) == region
                {
                    if active_region == InputRegion::Increment {
                        result = self.adjust_by_step(1.0).unwrap_or(result);
                    } else if active_region == InputRegion::Decrement {
                        result = self.adjust_by_step(-1.0).unwrap_or(result);
                    }
                }
                self.gesture = GestureState::Idle;
                self.model.dirty = true;
            }
        }

        if self.edit.focused != interaction.focus {
            self.edit.focused = interaction.focus;
            self.model.dirty = true;
            if self.edit.focused {
                self.sync_buffer_with_value();
            } else {
                self.edit.field_text_mode = false;
                self.gesture = GestureState::Idle;
                if !self.model.read_only
                    && let Some(event) = self.commit_edit_buffer()
                {
                    result = event;
                }
                self.sync_buffer_with_value();
            }
        }

        if self.edit.focus_visible != interaction.focus_visible {
            self.edit.focus_visible = interaction.focus_visible;
            self.model.dirty = true;
        }

        if self.edit.focused
            && !self.gesture.is_dragging()
            && let Some(edit) = interaction.text_edit
        {
            if edit.move_up > 0 || edit.move_down > 0 {
                if !self.model.read_only {
                    result = self.commit_edit_buffer().unwrap_or(result);
                    result = self
                        .adjust_by_step(edit.move_up as f64 - edit.move_down as f64)
                        .unwrap_or(result);
                }
            } else if self.apply_text_edit(&edit) {
                self.model.dirty = true;
            }
            if edit.submit && !self.model.read_only && !self.edit.composition_pending {
                self.edit.field_text_mode = false;
                self.edit.submitted_value = if self.edit.buffer_modified {
                    self.edit
                        .edit_buffer
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(|v| self.clamp_value(v))
                } else {
                    Some(self.model.value)
                };
            }
            if edit.submit
                && !self.model.read_only
                && !self.edit.composition_pending
                && let Some(event) = self.commit_edit_buffer()
            {
                result = event;
            }
        }

        result
    }

    fn prepare_field_for_context_menu(&mut self) {
        if !self.edit.focused {
            self.edit.focused = true;
            self.sync_buffer_with_value();
            if self.model.drag_to_adjust && !self.model.read_only {
                self.edit.field_text_mode = true;
                self.edit.selection_anchor = Some(0);
                self.edit.cursor = self.edit.edit_buffer.len();
            }
        } else if self.model.drag_to_adjust && !self.edit.field_text_mode && !self.model.read_only {
            self.edit.field_text_mode = true;
            self.edit.selection_anchor = Some(0);
            self.edit.cursor = self.edit.edit_buffer.len();
        }
    }

    fn open_context_menu(&mut self, scene_position: Vec2) {
        let has_selection = self.selection_range().is_some();
        let capabilities = crate::widgets::edit_context_menu::EditMenuCapabilities::full(
            !self.model.read_only && !self.gesture.is_dragging() && has_selection,
            !self.gesture.is_dragging() && has_selection,
            !self.model.read_only && !self.gesture.is_dragging(),
            !self.edit.edit_buffer.is_empty(),
        );
        self.context_menu.open(
            self.id,
            "input-number-context-menu",
            &self.model.theme,
            scene_position,
            capabilities,
        );
        self.model.dirty = true;
    }

    pub(super) fn handle_event_impl(
        &mut self,
        ctx: &mut crate::EventContext<'_>,
        event: &crate::UiEvent,
    ) {
        if ctx.phase() == crate::UiEventPhase::Bubble {
            if let Some(command) = self.context_menu.take_command() {
                self.model.dirty = true;
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
                let update = self.apply_event_state_impl(
                    EventState {
                        focus: true,
                        focus_visible: ctx.is_focus_visible(),
                        text_edit: Some(command.into_text_edit()),
                        ..Default::default()
                    },
                    0.0,
                    ctx.motion_theme(),
                );
                ctx.apply_widget_update(update);
            } else if let crate::UiEventKind::Pointer(p) = &event.kind
                && p.button == crate::PointerButton::Secondary
                && p.kind == crate::PointerEventKind::Down
                && self.model.enabled
                && self.hit_test(p.position) == Some(InputRegion::Field)
            {
                self.prepare_field_for_context_menu();
                self.open_context_menu(ctx.scene_position(p.position));
                ctx.request_focus();
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        if let crate::UiEventKind::Frame { delta_seconds } = &event.kind {
            self.advance_motion(*delta_seconds, ctx.motion_theme());
            return;
        }
        if ctx.cancels_edit(event) {
            let had_edit = self.edit.edit_session;
            if matches!(event.kind, crate::UiEventKind::Focus(_)) {
                self.edit.focused = false;
                self.edit.focus_visible = false;
                self.model.dirty = true;
            }
            if had_edit {
                self.model.value = self.edit.edit_session_value;
            }
            self.edit.edit_session = false;
            self.cancel_edit();
            ctx.release_pointer();
            ctx.set_cursor_icon(crate::CursorIcon::Default);
            if had_edit || self.edit.focused {
                // 取消回执携带已恢复的规范值，绑定可按相同有序回执回收模型，
                // 避免下一次宿主投影重新安装已丢弃的拖动预览。
                ctx.emit_action_value(
                    crate::UiActionKind::EditCancelled,
                    crate::UiActionValue::Number(self.model.value),
                );
                ctx.stop_propagation();
            }
            return;
        }
        if matches!(&event.kind, crate::UiEventKind::Focus(f) if f.kind == crate::UiFocusEventKind::Out)
            && self.context_menu.close()
        {
            self.model.dirty = true;
        }
        if let crate::UiEventKind::Pointer(p) = &event.kind {
            self.scrub_fine = p.modifiers.shift;
            if p.button == crate::PointerButton::Secondary {
                if p.kind == crate::PointerEventKind::Down
                    && self.model.enabled
                    && self.hit_test(p.position) == Some(InputRegion::Field)
                {
                    self.prepare_field_for_context_menu();
                    self.open_context_menu(ctx.scene_position(p.position));
                    ctx.request_focus();
                    ctx.request_layout();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            if p.kind == crate::PointerEventKind::Leave {
                if !self.gesture.is_dragging() {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                }
                self.hovered = None;
                self.model.dirty = true;
            }
            if p.kind == crate::PointerEventKind::Enter
                && self.field_drag_enabled()
                && self.hit_test(p.position) == Some(InputRegion::Field)
            {
                ctx.set_cursor_icon(crate::CursorIcon::HorizontalScrub);
            }
            if p.button == crate::PointerButton::Primary {
                if p.kind == crate::PointerEventKind::Down {
                    ctx.capture_pointer();
                } else if p.kind == crate::PointerEventKind::Up {
                    ctx.release_pointer();
                }
            }
        }
        if let Some(mut interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            // 取消、失焦或所有者退役后，旧持键产生的 Move 不能开启新编辑；
            // 只有路由后的 Down 才能取得新指针租约。
            if matches!(&event.kind,crate::UiEventKind::Pointer(p) if p.kind==crate::PointerEventKind::Move)
                && self.gesture == GestureState::Idle
                && let Some(pointer) = &mut interaction.pointer
            {
                pointer.pressed = false;
            }
            let was_text_mode = self.edit.field_text_mode;
            let was_dragging = self.gesture.is_dragging();
            let update = self.apply_event_state_impl(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(update);
            if self.model.enabled
                && ctx.is_focused()
                && matches!(
                    &event.kind,
                    crate::UiEventKind::Command(command)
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
            if (!was_text_mode && self.edit.field_text_mode)
                || (!was_dragging && self.gesture.is_field_scrubbing())
            {
                ctx.request_focus();
            }
            if self.model.drag_to_adjust
                && self.model.enabled
                && (self.gesture.active_region() == Some(InputRegion::Field)
                    || (!self.gesture.is_dragging() && self.hovered == Some(InputRegion::Field)))
            {
                let adjust = self.field_drag_enabled();
                ctx.set_cursor_icon(if adjust {
                    crate::CursorIcon::HorizontalScrub
                } else {
                    crate::CursorIcon::Text
                });
            } else if self.gesture.is_dragging() {
                // Down 立即取得指针所有权，但仍按单击处理，
                // 直到纵向移动达到完整步进的既有阈值。
                ctx.set_cursor_icon(if self.gesture.drag_moved() {
                    crate::CursorIcon::NsResize
                } else {
                    crate::CursorIcon::Default
                });
            } else if matches!(&event.kind, crate::UiEventKind::Pointer(_)) {
                ctx.set_cursor_icon(crate::CursorIcon::Default);
            }
        }
    }

    pub(super) fn clipboard_snapshot_impl(&self) -> Option<crate::ClipboardSnapshot> {
        Some(crate::ClipboardSnapshot {
            edit_revision: self.edit.edit_revision,
            selected_text: self
                .selection_range()
                .map(|range| self.edit.edit_buffer[range].to_owned()),
            can_cut: self.model.enabled
                && !self.model.read_only
                && !self.gesture.is_dragging()
                && self.selection_range().is_some(),
            can_paste: self.model.enabled
                && !self.model.read_only
                && !self.gesture.is_dragging(),
        })
    }

    pub(super) fn apply_clipboard_edit_impl(
        &mut self,
        edit: &crate::ClipboardEdit,
    ) -> Option<WidgetUpdate> {
        if edit.target.widget != self.id
            || edit.target.edit_revision != self.edit.edit_revision
            || !self.model.enabled
            || self.model.read_only
            || self.gesture.is_dragging()
        {
            return None;
        }
        let baseline = self.model.value;
        let before = self.edit.edit_buffer.clone();
        let changed = match edit.operation {
            crate::ClipboardOperation::Paste => self.apply_text_edit(&TextEditState {
                insert: Some(edit.text.clone()?),
                ..Default::default()
            }),
            crate::ClipboardOperation::Cut => {
                self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
                self.delete_selection()
            }
            crate::ClipboardOperation::Copy => return None,
        };
        self.model.dirty |= changed;
        let mut update = WidgetUpdate::default();
        if before != self.edit.edit_buffer || (changed && self.edited_buffer_changes_value()) {
            self.edit.buffer_modified = true;
            if !self.edit.edit_session {
                self.edit.edit_session = true;
                self.edit.edit_session_value = baseline;
                update
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::EditStarted));
            }
        }
        Some(update)
    }

    pub(super) fn perform_semantics_action_impl(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id
            || !self.model.enabled
            || self.model.read_only
            || self.gesture.is_dragging()
        {
            return None;
        }
        let crate::SemanticsAction::SetValue(text) = action else {
            return None;
        };
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
        let mut update = self.apply_event_state_impl(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    select_all: true,
                    insert: Some(value.to_string()),
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        update.actions.retain(|a| a.kind != UiActionKind::Submitted);
        Some(update)
    }

    pub(super) fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let mut interaction = interaction;
        // 步进按钮与字段拖动独占当前编辑；按键不能提前确认指针草稿。
        if self.gesture.is_dragging() {
            interaction.text_edit = None;
        }
        let field_drag_begin = interaction
            .pointer
            .is_some_and(|p| self.starts_field_drag(p.position));
        let pointer_begin = field_drag_begin
            || interaction.pointer.is_some_and(|p| {
                p.pressed
                    && self.gesture == GestureState::Idle
                    && matches!(
                        self.hit_test(p.position),
                        Some(InputRegion::Increment | InputRegion::Decrement)
                    )
            });
        let text_begin = interaction.focus
            && interaction.text_edit.as_ref().is_some_and(|e| {
                (!e.paste_requested && e.paste.is_none() && e.insert.is_some())
                    || e.preedit.as_ref().is_some_and(|s| !s.is_empty())
                    || e.backspace > 0
                    || e.delete > 0
                    || e.move_up > 0
                    || e.move_down > 0
            });
        let buffer_before = self.edit.edit_buffer.clone();
        let composition_before = self.edit.composition_pending;
        let value_before = self.model.value;
        let mut begin = !self.edit.edit_session
            && self.model.enabled
            && !self.model.read_only
            && (pointer_begin || text_begin);
        if begin {
            self.edit.edit_session = true;
            self.edit.edit_session_value = self.model.value;
        }
        let confirm = self.edit.edit_session
            && (interaction.pointer.is_some_and(|p| p.released)
                && (self.gesture.is_dragging() || field_drag_begin)
                || interaction.text_edit.as_ref().is_some_and(|e| {
                    (e.submit && !self.edit.composition_pending)
                        || e.move_up > 0
                        || e.move_down > 0
                })
                || (self.edit.focused && !interaction.focus));
        let clipboard = interaction.text_edit.as_mut().map(|edit| {
            let request = (
                edit.copy,
                edit.cut,
                edit.paste_requested || edit.paste.is_some(),
                edit.paste.take(),
            );
            if request.2 {
                edit.insert = None;
            }
            edit.copy = false;
            edit.cut = false;
            edit.paste_requested = false;
            request
        });
        let event = InputNumber::update_interaction(self, interaction);
        if begin
            && !pointer_begin
            && !self.model.mixed
            && buffer_before == self.edit.edit_buffer
            && composition_before == self.edit.composition_pending
            && value_before == self.model.value
            && !self.edited_buffer_changes_value()
        {
            // 被拒绝的文本与导航不构成作者事务；接受已舍入显示值属于实际编辑，
            // 即使显示字符没有变化也是如此。
            begin = false;
            self.edit.edit_session = false;
        }
        let mut update = WidgetUpdate::default();
        if begin {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditStarted));
        }
        if self.model.enabled
            && self.edit.focused
            && !self.gesture.is_dragging()
            && let Some((copy, cut, paste, text)) = clipboard
        {
            if (copy || cut)
                && let Some(range) = self.selection_range()
            {
                update.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit.edit_revision,
                    operation: if cut && !self.model.read_only {
                        crate::ClipboardOperation::Cut
                    } else {
                        crate::ClipboardOperation::Copy
                    },
                    text: Some(self.edit.edit_buffer[range].to_owned()),
                });
            }
            if paste && !self.model.read_only {
                update.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit.edit_revision,
                    operation: crate::ClipboardOperation::Paste,
                    text,
                });
            }
        }
        self.advance_motion(delta_seconds, motion_theme);
        let scalar = match event {
            InputNumberEvent::None => None,
            InputNumberEvent::Changed(v) => Some((UiActionKind::ValueChanged, v)),
            InputNumberEvent::Incremented(v) => Some((UiActionKind::Incremented, v)),
            InputNumberEvent::Decremented(v) => Some((UiActionKind::Decremented, v)),
        };
        if let Some((kind, value)) = scalar {
            update
                .actions
                .push(UiAction::new(self.id, kind).with_value(UiActionValue::Number(value)));
        }
        // Submitted 是向运行行为公开的显式 Enter 事件，
        // 独立于通用编辑回执（后者还覆盖拖动 Up 和普通失焦）。
        if let Some(value) = self.edit.submitted_value.take() {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::Submitted)
                    .with_value(UiActionValue::Number(value)),
            );
        }
        if confirm && self.edit.edit_session {
            self.edit.edit_session = false;
            update.actions.push(
                UiAction::new(self.id, UiActionKind::EditConfirmed)
                    .with_value(UiActionValue::Number(self.model.value)),
            );
        }
        update
    }
}
