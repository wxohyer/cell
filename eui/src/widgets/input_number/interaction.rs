use super::*;

impl InputNumber {
    pub(super) fn hit_test(&self, position: Vec2) -> Option<InputRegion> {
        let (upper, lower) = self.spinner_rects();
        if rect_contains(upper, position) {
            Some(InputRegion::Increment)
        } else if rect_contains(lower, position) {
            Some(InputRegion::Decrement)
        } else if rect_contains(self.field_bounds, position) {
            Some(InputRegion::Field)
        } else {
            None
        }
    }

    pub(super) fn adjust_by_step(&mut self, direction: f64) -> Option<InputNumberEvent> {
        if !self.enabled || self.read_only {
            return None;
        }
        let next = self.clamp_value(decimal_step(self.value, self.effective_step(), direction));
        if !next.is_finite() {
            return None;
        }
        if next != self.value {
            self.value = next;
            self.sync_buffer_with_value();
            self.dirty = true;
            if direction > 0.0 {
                Some(InputNumberEvent::Incremented(self.value))
            } else {
                Some(InputNumberEvent::Decremented(self.value))
            }
        } else {
            None
        }
    }

    /// 设置数字文本区是否支持横向拖动调值，默认关闭。
    pub fn set_drag_to_adjust(&mut self, enabled: bool) {
        self.drag_to_adjust = enabled;
        self.field_text_mode = false;
    }

    /// 返回文本区横向拖动调值的配置。
    pub fn drag_to_adjust(&self) -> bool {
        self.drag_to_adjust
    }

    pub(super) fn drag_steps(&self, position: Vec2) -> f64 {
        let sensitivity =
            if self.style.drag_sensitivity.is_finite() && self.style.drag_sensitivity > 0.0 {
                self.style.drag_sensitivity
            } else {
                8.0
            };
        f64::from((self.drag_origin.y - position.y) / sensitivity).trunc()
    }

    pub(super) fn field_drag_enabled(&self) -> bool {
        self.drag_to_adjust && !self.field_text_mode && self.enabled && !self.read_only
    }

    pub(super) fn starts_field_drag(&self, position: Vec2) -> bool {
        self.field_drag_enabled()
            && self.active == Some(InputRegion::Field)
            && !self.dragging
            && (position.x - self.drag_origin.x).abs() >= 3.0
    }

    pub(super) fn update_drag_value(&mut self, position: Vec2) -> Option<InputNumberEvent> {
        if !self.dragging || self.read_only || !self.enabled {
            return None;
        }
        let target = if self.active == Some(InputRegion::Field) {
            self.scrub_target(position.x)
        } else {
            let increments = self.drag_steps(position);
            self.drag_moved |= increments != 0.0;
            self.clamp_value(decimal_step(
                self.drag_start_value,
                self.effective_step(),
                increments,
            ))
        };
        if target.is_finite() && target != self.value {
            self.value = target;
            self.sync_buffer_with_value();
            Some(InputNumberEvent::Changed(self.value))
        } else {
            None
        }
    }

    pub(super) fn scrub_target(&mut self, x: f32) -> f64 {
        let delta = f64::from(x - self.drag_origin.x);
        if delta == 0.0 || !delta.is_finite() {
            return self.value;
        }
        let integer = self.effective_step() >= 1.0;
        let precision = self.effective_step().min(1.0);
        let magnitude = self.scrub_value.abs();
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
        self.scrub_value = self.clamp_value(self.scrub_value + delta * step);
        self.drag_origin.x = x;
        let scale = 10.0_f64.powf((-precision.log10().floor()).clamp(0.0, 100.0));
        self.clamp_value((self.scrub_value * scale).round() / scale)
    }

    pub(super) fn text_origin(&self) -> Vec2 {
        let prefix = if self.prefix.is_empty() {
            0.0
        } else {
            let Ok(layout) = crate::widgets::widget::editing_text_layout_with_request(
                &self.prefix,
                self.style.font_size,
                None,
                &crate::font::FontRequest::default(),
            ) else {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return Vec2::ZERO;
            };
            self.prefix_column_width(layout.bounds.width())
        };
        Vec2::new(
            self.field_bounds.min.x + self.style.padding.x + prefix - self.text_scroll.get(),
            self.field_bounds.min.y + self.style.padding.y,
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
        *self.text_geometry.borrow_mut() = (placement_reusable && layout.is_reusable())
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
            field: self.field_bounds,
            font_size: self.style.font_size,
            padding: self.style.padding,
            prefix: self.prefix.clone(),
            geometry: Arc::clone(&layout.geometry),
            stamp: layout.stamp,
            origin,
        }
    }

    pub(super) fn geometry_matches(&self, cache: &NumberGeometry) -> bool {
        cache.text == self.edit_buffer
            && cache.field == self.field_bounds
            && cache.font_size == self.style.font_size
            && cache.padding == self.style.padding
            && cache.prefix == self.prefix
            && cache.stamp == crate::widgets::widget::font_measurement_stamp()
    }

    pub(super) fn cursor_from_pointer(&self, position: Vec2) -> usize {
        if let Some(cache) = self.painted_geometry.borrow().as_ref()
            && self.geometry_matches(cache)
        {
            return cache
                .geometry
                .hit_test(position - cache.origin)
                .min(self.edit_buffer.len());
        }
        let cache = self.text_geometry.borrow();
        if let Some(cache) = cache.as_ref()
            && self.geometry_matches(cache)
        {
            return cache
                .geometry
                .hit_test(position - cache.origin)
                .min(self.edit_buffer.len());
        }
        drop(cache);
        let Ok(layout) = crate::widgets::widget::editing_text_layout_with_request(
            &self.edit_buffer,
            self.style.font_size,
            None,
            &crate::font::FontRequest::default(),
        ) else {
            self.text_geometry.borrow_mut().take();
            self.caret_rect.set(None);
            return 0;
        };
        layout
            .geometry
            .hit_test(position - self.text_origin())
            .min(self.edit_buffer.len())
    }

    pub(super) fn edited_buffer_changes_value(&self) -> bool {
        self.buffer_modified
            && self
                .edit_buffer
                .trim()
                .parse::<f64>()
                .ok()
                .is_some_and(|value| value.is_finite() && value != self.value)
    }

    /// 解析并接纳有效文本候选，无效或非有限输入恢复运行值文本，不冒充有效提交。
    pub(super) fn commit_edit_buffer(&mut self) -> Option<InputNumberEvent> {
        if !self.buffer_modified {
            return None;
        }
        let trimmed = self.edit_buffer.trim();
        if trimmed.is_empty() || trimmed == "-" || trimmed == "." || trimmed == "-." {
            self.sync_buffer_with_value();
            return None;
        }
        if let Ok(parsed) = trimmed.parse::<f64>()
            && parsed.is_finite()
        {
            let clamped = self.clamp_value(parsed);
            if clamped != self.value {
                self.value = clamped;
                self.sync_buffer_with_value();
                self.dirty = true;
                return Some(InputNumberEvent::Changed(self.value));
            }
        }
        self.sync_buffer_with_value();
        None
    }

    /// ASCII 数字编辑缓冲区内已选择的字节范围。
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let anchor = self.selection_anchor?;
        (anchor != self.cursor).then(|| anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    pub(super) fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            // Shift 导航可使光标回到锚点；普通删除在移动光标或缩短缓冲区前，
            // 必须清除该已折叠的选择锚点。
            self.selection_anchor = None;
            return false;
        };
        self.cursor = range.start;
        self.edit_buffer.drain(range);
        self.selection_anchor = None;
        true
    }

    pub(super) fn collapse_selection(&mut self, to_end: bool) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.cursor = if to_end { range.end } else { range.start };
        self.selection_anchor = None;
        true
    }

    pub(super) fn apply_text_edit(&mut self, edit: &TextEditState) -> bool {
        if !self.read_only {
            if let Some(preedit) = &edit.preedit {
                self.composition_pending = !preedit.is_empty();
            }
            if edit.insert.is_some() {
                self.composition_pending = false;
            }
        }
        self.edit_revision = self.edit_revision.wrapping_add(1);
        let before = (self.cursor, self.selection_anchor);
        let mut changed = false;
        if edit.select_all {
            self.selection_anchor = Some(0);
            self.cursor = self.edit_buffer.len();
        }
        if !self.read_only {
            if let Some(insert) = &edit.insert {
                // 按替换后实际保留的文本验证；被选中的小数点与符号
                // 不得抑制新数值中的小数点与符号。
                let range = self.selection_range().unwrap_or(self.cursor..self.cursor);
                let mut remaining = self.edit_buffer.clone();
                remaining.drain(range.clone());
                let sanitized = sanitize_insert(&remaining, range.start, insert);
                if !sanitized.is_empty() {
                    self.edit_buffer.replace_range(range.clone(), &sanitized);
                    self.cursor = range.start + sanitized.len();
                    self.selection_anchor = None;
                    changed = true;
                }
            }
            let mut backspace = edit.backspace;
            if backspace > 0 && self.delete_selection() {
                backspace -= 1;
                changed = true;
            }
            for _ in 0..backspace {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.edit_buffer.remove(self.cursor);
                    changed = true;
                }
            }
            let mut delete = edit.delete;
            if delete > 0 && self.delete_selection() {
                delete -= 1;
                changed = true;
            }
            for _ in 0..delete {
                if self.cursor < self.edit_buffer.len() {
                    self.edit_buffer.remove(self.cursor);
                    changed = true;
                }
            }
        }
        let navigating =
            edit.move_left > 0 || edit.move_right > 0 || edit.move_to_start || edit.move_to_end;
        if navigating {
            if edit.extend_selection {
                self.selection_anchor.get_or_insert(self.cursor);
            }
            for _ in 0..edit.move_left {
                if edit.extend_selection || !self.collapse_selection(false) {
                    self.cursor = self.cursor.saturating_sub(1);
                }
            }
            for _ in 0..edit.move_right {
                if edit.extend_selection || !self.collapse_selection(true) {
                    self.cursor = (self.cursor + 1).min(self.edit_buffer.len());
                }
            }
            if edit.move_to_start {
                self.cursor = 0;
            }
            if edit.move_to_end {
                self.cursor = self.edit_buffer.len();
            }
            if !edit.extend_selection {
                self.selection_anchor = None;
            }
        }
        self.buffer_modified |= changed;
        changed || before != (self.cursor, self.selection_anchor)
    }

    /// 处理数字文本与步进按钮输入，返回本次数字变化；编辑生命周期由统一路由回执承载。
    pub fn update_interaction(&mut self, interaction: EventState) -> InputNumberEvent {
        self.submitted_value = None;
        let mut result = InputNumberEvent::None;

        if !self.enabled {
            if self.hovered.is_some()
                || self.focused
                || self.focus_visible
                || self.dragging
                || self.active.is_some()
            {
                self.hovered = None;
                self.active = None;
                self.dragging = false;
                self.focused = false;
                self.focus_visible = false;
                self.dirty = true;
            }
            return InputNumberEvent::None;
        }

        // 先聚焦再做指针命中测试，防止格式化清除新选择。
        if !self.focused && interaction.focus {
            self.focused = true;
            if !self.field_text_mode {
                self.sync_buffer_with_value();
            }
        }
        if let Some(pointer) = interaction.pointer {
            let region = self.hit_test(pointer.position);
            if self.hovered != region {
                self.hovered = region;
                self.dirty = true;
            }
            if pointer.pressed && self.active.is_none() {
                self.active = region;
                self.edit_revision = self.edit_revision.wrapping_add(1);
                if region == Some(InputRegion::Field) {
                    if self.field_drag_enabled() {
                        self.drag_origin = pointer.position;
                    } else {
                        self.cursor = self.cursor_from_pointer(pointer.position);
                        self.selection_anchor = Some(self.cursor);
                        self.pointer_selecting = true;
                    }
                } else if region.is_some() && !self.read_only {
                    // 应用步进前，先按已输入值延续文本草稿。
                    result = self.commit_edit_buffer().unwrap_or(result);
                    self.dragging = true;
                    self.drag_moved = false;
                    self.drag_origin = pointer.position;
                    self.drag_start_value = self.value;
                    self.selection_anchor = None;
                }
                self.dirty = true;
            }
            if self.pointer_selecting {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.cursor != cursor {
                    self.cursor = cursor;
                    self.edit_revision = self.edit_revision.wrapping_add(1);
                    self.dirty = true;
                }
            }
            // 单击仍定位文本光标，横移达到一个完整步长才开始调值。
            if self.starts_field_drag(pointer.position) {
                result = self.commit_edit_buffer().unwrap_or(result);
                self.dragging = true;
                self.drag_start_value = self.value;
                self.scrub_value = self.value;
                self.selection_anchor = None;
            }
            if self.dragging {
                result = self.update_drag_value(pointer.position).unwrap_or(result);
            }
            if pointer.released {
                if self.field_drag_enabled()
                    && self.active == region
                    && region == Some(InputRegion::Field)
                    && !self.dragging
                {
                    self.field_text_mode = true;
                    self.cursor = self.edit_buffer.len();
                    self.selection_anchor = Some(0);
                }
                if !self.drag_moved && self.active == region {
                    if self.active == Some(InputRegion::Increment) {
                        result = self.adjust_by_step(1.0).unwrap_or(result);
                    } else if self.active == Some(InputRegion::Decrement) {
                        result = self.adjust_by_step(-1.0).unwrap_or(result);
                    }
                }
                self.active = None;
                self.dragging = false;
                self.pointer_selecting = false;
                self.drag_moved = false;
                self.dirty = true;
            }
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
            if self.focused {
                self.sync_buffer_with_value();
            } else {
                self.field_text_mode = false;
                self.active = None;
                self.dragging = false;
                self.pointer_selecting = false;
                if !self.read_only {
                    if let Some(event) = self.commit_edit_buffer() {
                        result = event;
                    }
                }
                self.sync_buffer_with_value();
            }
        }

        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if self.focused
            && !self.dragging
            && let Some(edit) = interaction.text_edit
        {
            if edit.move_up > 0 || edit.move_down > 0 {
                if !self.read_only {
                    result = self.commit_edit_buffer().unwrap_or(result);
                    result = self
                        .adjust_by_step(edit.move_up as f64 - edit.move_down as f64)
                        .unwrap_or(result);
                }
            } else if self.apply_text_edit(&edit) {
                self.dirty = true;
            }
            if edit.submit && !self.read_only && !self.composition_pending {
                self.field_text_mode = false;
                self.submitted_value = if self.buffer_modified {
                    self.edit_buffer
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(|v| self.clamp_value(v))
                } else {
                    Some(self.value)
                };
            }
            if edit.submit
                && !self.read_only
                && !self.composition_pending
                && let Some(event) = self.commit_edit_buffer()
            {
                result = event;
            }
        }

        result
    }
}
