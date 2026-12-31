use super::*;

impl TextInput {
    /// 清空当前组合文本和其光标范围，不修改已提交编辑缓冲。
    pub(super) fn cancel_composition(&mut self) {
        self.edit.preedit.clear();
        self.edit.preedit_cursor = None;
        self.geometry.caret_rect.set(None);
    }

    pub(super) fn normalize_insert(&self, text: &str) -> String {
        if self.model.multiline {
            text.to_owned()
        } else {
            text.chars()
                .filter(|ch| !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
                .collect()
        }
    }

    pub(super) fn composition_range(&self) -> Range<usize> {
        self.selection_range()
            .unwrap_or(self.edit.cursor..self.edit.cursor)
    }

    /// 用户变更共用一个准入入口；宿主投影有意不走此入口。
    pub(super) fn replace_selection(&mut self, insert: &str) -> bool {
        let insert = self.normalize_insert(insert);
        // 插入不是删除；显式清空由删除命令（含 SetValue 的 backspace）处理。
        if insert.is_empty() {
            return false;
        }
        let range = self.composition_range();
        // UTF-16 长度可相加，而字素边界取决于完整拼接结果；
        // 区域指示符与 ZWJ 可能与任一侧邻接文本合并。
        let mut next = self.model.text.clone();
        next.replace_range(range.clone(), &insert);
        let mut desired = range.start + insert.len();
        if let Some(max) = self.model.max_length {
            let retained = self.model.text[..range.start].encode_utf16().count()
                + self.model.text[range.end..].encode_utf16().count();
            if retained + insert.encode_utf16().count() > max {
                let budget = max.saturating_sub(retained);
                let mut units = 0usize;
                let mut byte_cap = 0usize;
                if retained <= max {
                    for (start, ch) in insert.char_indices() {
                        let cost = ch.len_utf16();
                        if units + cost > budget {
                            break;
                        }
                        units += cost;
                        byte_cap = start + ch.len_utf8();
                    }
                }
                let candidate_cap = range.start + byte_cap;
                let end = next
                    .grapheme_indices(true)
                    .map(|(index, _)| index)
                    .chain(std::iter::once(next.len()))
                    .take_while(|index| *index <= candidate_cap)
                    .filter(|index| *index >= range.start)
                    .last()
                    .unwrap_or(range.start);
                if end == range.start && !insert.is_empty() {
                    return false;
                }
                next.drain(end..range.start + insert.len());
                desired = end;
            }
        }
        if next == self.model.text {
            return false;
        }
        let kind = if range.start != range.end
            || insert.contains('\n')
            || insert.graphemes(true).count() > 1
        {
            state::TextUndoCoalesce::Boundary
        } else {
            state::TextUndoCoalesce::Insert
        };
        self.record_undo_before(kind);
        self.model.text = next;
        self.edit.cursor = clamp_grapheme_index(&self.model.text, desired);
        if self.edit.cursor < desired {
            self.edit.cursor = next_grapheme(&self.model.text, self.edit.cursor);
        }
        self.edit.selection_anchor = None;
        self.geometry.preferred_column = None;
        self.model.dirty = true;
        self.model.layout_dirty |= self.model.multiline;
        true
    }

    pub(super) fn decoration_at(&self, p: Vec2) -> Option<DecorationAction> {
        [DecorationAction::Clear].into_iter().find(|action| {
            self.decoration_rect(*action)
                .is_some_and(|rect| rect_contains(rect, p))
        })
    }

    fn decoration_id(&self, action: DecorationAction) -> WidgetId {
        crate::virtual_semantics_id(
            self.id,
            match action {
                DecorationAction::Clear => "text-input-clear",
                DecorationAction::Reveal => "text-input-reveal",
            },
        )
    }

    pub(super) fn decoration_for_id(&self, id: WidgetId) -> Option<DecorationAction> {
        [DecorationAction::Clear].into_iter().find(|action| {
            self.decoration_id(*action) == id && self.decoration_rect(*action).is_some()
        })
    }

    pub(super) fn activate_decoration(
        &mut self,
        action: DecorationAction,
        event: &mut TextInputEvent,
    ) {
        if !self.model.enabled {
            return;
        }
        match action {
            DecorationAction::Clear if self.clear_available() => {
                if !self.model.text.is_empty() {
                    self.record_undo_before(state::TextUndoCoalesce::Boundary);
                }
                self.model.text.clear();
                self.edit.cursor = 0;
                self.retire_edit_session(false);
                event.changed = true;
                event.cleared = true;
            }
            DecorationAction::Reveal if self.reveal_available() => {
                self.set_password_visible(!self.model.password_visible.get());
            }
            _ => {}
        }
    }

    pub(super) fn decoration_update(&self, event: TextInputEvent) -> WidgetUpdate {
        let mut update = WidgetUpdate::default();
        if event.changed {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text(self.model.text.clone()))
                    .with_sensitive(self.model.password),
            );
        }
        if event.cleared {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::Cleared).with_sensitive(self.model.password),
            );
        }
        update
    }

    pub(super) fn decoration_semantics(&self) -> Vec<crate::SemanticsNode> {
        [DecorationAction::Clear]
            .into_iter()
            .filter_map(|action| {
                let bounds = self.decoration_rect(action)?;
                Some(crate::SemanticsNode {
                    id: self.decoration_id(action),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled: self.model.enabled,
                    focused: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Button,
                        label: Some(
                            match action {
                                DecorationAction::Clear => "清除文本",
                                DecorationAction::Reveal if self.model.password_visible.get() => {
                                    "隐藏密码"
                                }
                                DecorationAction::Reveal => "显示密码",
                            }
                            .to_owned(),
                        ),
                        actions: if self.model.enabled {
                            vec![crate::SemanticsActionKind::Activate]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                })
            })
            .collect()
    }

    /// 应用单事件归一状态并汇集编辑结果；变化推进修订，所有剪贴板意图绑定最终修订，多行正文变化请求 Layout。
    pub fn update_interaction(&mut self, interaction: EventState) -> TextInputEvent {
        let before = (
            self.edit.cursor,
            self.edit.selection_anchor,
            self.edit.preedit.clone(),
            self.edit.preedit_cursor,
            self.edit.focused,
        );
        if interaction.focus
            && (interaction.text_edit.is_some()
                || interaction.pointer.is_some_and(|pointer| pointer.pressed))
        {
            self.edit.suppress_blur_once = false;
        }
        let mut event = self.update_interaction_inner(interaction);
        if event.changed {
            self.edit.cursor = clamp_grapheme_index(&self.model.text, self.edit.cursor);
            self.geometry.caret_rect.set(None);
        }
        self.model.layout_dirty |= event.changed && self.model.multiline;
        if event.changed
            || before
                != (
                    self.edit.cursor,
                    self.edit.selection_anchor,
                    self.edit.preedit.clone(),
                    self.edit.preedit_cursor,
                    self.edit.focused,
                )
        {
            self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
        }
        for intent in &mut event.clipboard_intents {
            intent.edit_revision = self.edit.edit_revision;
        }
        event
    }

    fn update_interaction_inner(&mut self, interaction: EventState) -> TextInputEvent {
        let mut event = TextInputEvent::default();

        if !self.model.enabled {
            if self.edit.hovered
                || self.edit.focused
                || self.edit.focus_visible
                || self.gesture.is_selecting()
            {
                self.edit.hovered = false;
                self.edit.focused = false;
                self.edit.focus_visible = false;
                self.gesture = GestureState::Idle;
                self.model.dirty = true;
            }
            return event;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.geometry.field_bounds, pointer.position);
            if self.edit.hovered != inside {
                self.edit.hovered = inside;
                self.model.dirty = true;
            }
            let decoration = self.decoration_at(pointer.position);
            if pointer.pressed
                && self.gesture == GestureState::Idle
                && let Some(action) = decoration
            {
                self.gesture = GestureState::PressingDecoration(action);
                event.focus_requested = true;
                self.model.dirty = true;
            }
            if pointer.released
                && let Some(pressed) = self.gesture.pressed_decoration()
            {
                self.gesture = GestureState::Idle;
                if Some(pressed) == decoration {
                    self.activate_decoration(pressed, &mut event);
                }
                self.model.dirty = true;
            }
            if inside
                && pointer.pressed
                && decoration.is_none()
                && self.gesture == GestureState::Idle
            {
                let now = web_time::Instant::now();
                let is_multi_click = self.edit.last_click_at.is_some_and(|prev| {
                    now.saturating_duration_since(prev).as_secs_f32() <= 0.45
                        && (pointer.position - self.edit.last_click_pos).length() <= 6.0
                });
                let click_count = if is_multi_click {
                    (self.edit.click_count % 3) + 1
                } else {
                    1
                };
                self.edit.last_click_at = Some(now);
                self.edit.last_click_pos = pointer.position;
                self.edit.click_count = click_count;

                let cursor = self.cursor_from_pointer(pointer.position);
                self.break_undo_coalesce();
                self.geometry.preferred_column = None;
                match click_count {
                    2 => {
                        let range = word_bounds_at(&self.model.text, cursor);
                        self.edit.selection_anchor = Some(range.start);
                        self.set_cursor_internal(range.end);
                        self.gesture = GestureState::Idle;
                        self.model.dirty = true;
                    }
                    3 => {
                        let range = line_bounds_at(&self.model.text, cursor);
                        self.edit.selection_anchor = Some(range.start);
                        self.set_cursor_internal(range.end);
                        self.gesture = GestureState::Idle;
                        self.model.dirty = true;
                    }
                    _ => {
                        self.edit.selection_anchor = Some(cursor);
                        self.gesture = GestureState::SelectingText;
                        if self.set_cursor_internal(cursor) {
                            self.model.dirty = true;
                        }
                    }
                }
                event.focus_requested = true;
            }
            // 场景会捕获按下路径，所以拖出输入框后仍能继续扩展选区。
            if self.gesture.is_selecting() && pointer.pressed {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.set_cursor_internal(cursor) {
                    self.model.dirty = true;
                }
            }
            if self.gesture.is_selecting() && pointer.released {
                self.gesture = GestureState::Idle;
                if self.selection_range().is_none() {
                    self.edit.selection_anchor = None;
                }
                self.model.dirty = true;
            }
        } else if self.edit.hovered {
            self.edit.hovered = false;
            self.model.dirty = true;
        }

        if self.edit.focused != interaction.focus {
            self.edit.focused = interaction.focus;
            if !self.edit.focused {
                self.cancel_composition();
                self.break_undo_coalesce();
                self.gesture = GestureState::Idle;
            }
            self.model.dirty = true;
        }
        if self.edit.focus_visible != interaction.focus_visible {
            self.edit.focus_visible = interaction.focus_visible;
            self.model.dirty = true;
        }

        if self.edit.focused
            && let Some(mut edit) = interaction.text_edit
        {
            let composing = !self.edit.preedit.is_empty()
                || edit.preedit.as_ref().is_some_and(|text| !text.is_empty());
            if !self.model.read_only
                && let Some(preedit) = edit.preedit.as_ref()
                && self.edit.preedit != self.normalize_insert(preedit)
            {
                self.edit.preedit = self.normalize_insert(preedit);
                self.model.dirty = true;
            }
            if !self.model.read_only
                && edit.preedit.is_some()
                && self.edit.preedit_cursor != edit.preedit_cursor
            {
                self.edit.preedit_cursor = edit.preedit_cursor;
                self.model.dirty = true;
            }
            if edit.select_all {
                self.select_all();
            }
            if (edit.copy || edit.cut) && !self.model.password {
                event.clipboard_text = self
                    .selection_range()
                    .map(|selection| self.model.text[selection].to_owned());
            }
            if let Some(text) = event.clipboard_text.clone() {
                event.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit.edit_revision,
                    operation: if edit.cut && !self.model.read_only {
                        crate::ClipboardOperation::Cut
                    } else {
                        crate::ClipboardOperation::Copy
                    },
                    text: Some(text),
                });
            }
            if self.model.read_only {
                self.apply_navigation(&edit);
                return event;
            }
            if edit.undo {
                event.changed |= self.undo();
                self.apply_navigation(&edit);
                return event;
            }
            if edit.redo {
                event.changed |= self.redo();
                self.apply_navigation(&edit);
                return event;
            }
            if edit.paste_requested || edit.paste.is_some() {
                event.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit.edit_revision,
                    operation: crate::ClipboardOperation::Paste,
                    text: edit.paste.take(),
                });
                edit.insert = None;
            }
            if let Some(insert) = edit.insert.take() {
                self.cancel_composition();
                event.changed |= self.replace_selection(&insert);
            }

            let mut backspace = edit.backspace;
            if backspace > 0 && self.delete_selection() {
                backspace -= 1;
                event.changed = true;
                self.model.dirty = true;
            }
            for _ in 0..backspace {
                let changed = if edit.word_motion {
                    self.delete_prev_word()
                } else {
                    self.delete_prev_char()
                };
                if changed {
                    event.changed = true;
                    self.model.dirty = true;
                }
            }

            let mut delete = edit.delete;
            if delete > 0 && self.delete_selection() {
                delete -= 1;
                event.changed = true;
                self.model.dirty = true;
            }
            for _ in 0..delete {
                let changed = if edit.word_motion {
                    self.delete_next_word()
                } else {
                    self.delete_next_char()
                };
                if changed {
                    event.changed = true;
                    self.model.dirty = true;
                }
            }

            self.apply_navigation(&edit);

            if edit.submit && !composing {
                if self.model.multiline {
                    event.changed |= self.replace_selection("\n");
                } else {
                    event.submitted = true;
                }
            }
        }

        event
    }

    fn apply_navigation(&mut self, edit: &TextEditState) {
        let navigating = edit.move_left + edit.move_right + edit.move_up + edit.move_down > 0
            || edit.move_to_start
            || edit.move_to_end;
        if !navigating {
            return;
        }
        self.break_undo_coalesce();
        let before = (self.edit.cursor, self.edit.selection_anchor);
        if edit.extend_selection {
            self.edit.selection_anchor.get_or_insert(self.edit.cursor);
        }
        for _ in 0..edit.move_left {
            if edit.extend_selection || !self.collapse_selection(false) {
                if edit.word_motion {
                    self.move_cursor_word_left();
                } else {
                    self.move_cursor_left();
                }
            }
        }
        for _ in 0..edit.move_right {
            if edit.extend_selection || !self.collapse_selection(true) {
                if edit.word_motion {
                    self.move_cursor_word_right();
                } else {
                    self.move_cursor_right();
                }
            }
        }
        if edit.move_left + edit.move_right > 0 {
            self.geometry.preferred_column = None;
        }
        if edit.move_up + edit.move_down > 0 && self.model.multiline {
            let (geometry, _) = self.geometry();
            let caret_x = geometry
                .caret(self.geometry_display_byte(self.edit.cursor))
                .min
                .x;
            let x = *self.geometry.preferred_column.get_or_insert(caret_x);
            self.edit.cursor = self.geometry_source_byte(geometry.vertical(
                self.geometry_display_byte(self.edit.cursor),
                edit.move_down as isize - edit.move_up as isize,
                x,
            ));
        }
        if edit.move_to_start || edit.move_to_end {
            self.edit.cursor = if self.model.multiline {
                self.geometry_source_byte(
                    self.geometry().0.line_edge(
                        self.geometry_display_byte(self.edit.cursor),
                        edit.move_to_end,
                    ),
                )
            } else if edit.move_to_end {
                self.model.text.len()
            } else {
                0
            };
            self.geometry.preferred_column = None;
        }
        if !edit.extend_selection {
            self.edit.selection_anchor = None;
        }
        self.model.dirty |= before != (self.edit.cursor, self.edit.selection_anchor);
    }

    pub(super) fn geometry_matches_base(&self, cache: &EditingGeometry) -> bool {
        cache.source == self.model.text
            && cache.font_size == self.style.font_size
            && cache.font_weight == self.style.font_weight
            && cache.field == self.content_rect()
            && cache.padding == self.style.padding
            && cache.multiline == self.model.multiline
            && cache.stamp == super::super::widget::font_measurement_stamp()
    }

    pub(super) fn geometry_matches(&self, cache: &EditingGeometry) -> bool {
        self.geometry_matches_base(cache) && cache.text == self.display_text(&self.model.text)
    }

    fn painted_mask(&self) -> Option<bool> {
        self.geometry
            .painted_geometry
            .borrow()
            .as_ref()
            .filter(|painted| {
                self.geometry_matches_base(&painted.editing)
                    && painted.source_preedit == self.edit.preedit
            })
            .map(|painted| painted.editing.masked)
    }

    fn geometry_display_byte(&self, byte: usize) -> usize {
        if self
            .painted_mask()
            .unwrap_or(self.model.password && !self.model.password_visible.get())
        {
            self.model.text[..clamp_grapheme_index(&self.model.text, byte)]
                .graphemes(true)
                .count()
                * '•'.len_utf8()
        } else {
            byte
        }
    }

    fn geometry_source_byte(&self, byte: usize) -> usize {
        if self
            .painted_mask()
            .unwrap_or(self.model.password && !self.model.password_visible.get())
        {
            self.model
                .text
                .grapheme_indices(true)
                .nth(byte / '•'.len_utf8())
                .map_or(self.model.text.len(), |(index, _)| index)
        } else {
            byte
        }
    }

    /// 优先使用当前显示候选对应的编辑几何；准备失败由字体服务记录，不能让新输入偏离缓存画面。
    pub(super) fn geometry(&self) -> (Arc<crate::font::TextGeometry>, Vec2) {
        // 字体来源恢复后，干净的 Scene／Retainer 仍可能显示后备结果；
        // 重绘前输入必须遵循当前显示的候选几何。
        if let Some(painted) = self.geometry.painted_geometry.borrow().as_ref()
            && self.geometry_matches_base(&painted.editing)
            && painted.source_preedit == self.edit.preedit
        {
            return (
                Arc::clone(&painted.editing.geometry),
                painted.editing.origin,
            );
        }
        if let Some(cache) = self.geometry.editing_geometry.borrow().as_ref()
            && self.geometry_matches(cache)
        {
            return (
                Arc::clone(&cache.geometry),
                cache.origin - self.geometry.text_scroll.get(),
            );
        }
        let width = self.content_rect().width().max(1.0);
        let Ok(layout) = super::super::widget::editing_text_layout_with_request(
            &self.display_text(&self.model.text),
            self.style.font_size,
            self.model.multiline.then_some(width),
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        ) else {
            // 上下文已为 Host 记录准备错误；字体失败后不能继续使用陈旧命中表面。
            self.geometry.editing_geometry.borrow_mut().take();
            self.geometry.caret_rect.set(None);
            return (Arc::new(crate::font::TextGeometry::default()), Vec2::ZERO);
        };
        let origin = self.text_origin(&layout);
        self.cache_geometry(&layout, origin);
        (
            Arc::clone(&layout.geometry),
            origin - self.geometry.text_scroll.get(),
        )
    }

    /// 导出与渲染一致的逐行字符位置和宽度，供原生无障碍计算精确的文本范围包围盒。
    pub(super) fn semantics_text_runs(&self) -> Vec<crate::SemanticsTextRun> {
        let text = self.model.text.as_str();
        if text.is_empty()
            || !self.edit.preedit.is_empty()
            || self.geometry.bounds.width() <= 0.0
            || self.geometry.bounds.height() <= 0.0
        {
            return Vec::new();
        }
        let (geometry, origin) = self.geometry();
        if geometry.lines.is_empty() {
            return Vec::new();
        }
        let local_origin = origin - self.geometry.bounds.min;
        let mut runs = Vec::with_capacity(geometry.lines.len());
        for (line_idx, line) in geometry.lines.iter().enumerate() {
            let (Some(first), Some(last)) = (line.boundaries.first(), line.boundaries.last())
            else {
                continue;
            };
            let start = first.byte.min(text.len());
            let line_end = last.byte.min(text.len());
            if start > line_end || !text.is_char_boundary(start) || !text.is_char_boundary(line_end)
            {
                continue;
            }
            let next_line_start = geometry
                .lines
                .get(line_idx + 1)
                .and_then(|next| next.boundaries.first())
                .map(|b| b.byte)
                .unwrap_or(text.len());
            let mut end = line_end;
            if end < text.len() && text.as_bytes()[end] == b'\n' && next_line_start >= end + 1 {
                end += 1;
            }
            let slice = &text[start..end];
            let cap = slice.len();
            let mut character_positions = Vec::with_capacity(cap);
            let mut character_widths = Vec::with_capacity(cap);
            let boundaries = line.boundaries.as_slice();
            let mut b_cursor = 0usize;
            let mut boundary_x = |byte: usize| -> f32 {
                while b_cursor + 1 < boundaries.len() && boundaries[b_cursor + 1].byte <= byte {
                    b_cursor += 1;
                }
                if boundaries.first().is_some_and(|b| b.byte <= byte) {
                    boundaries[b_cursor].x
                } else {
                    first.x
                }
            };
            let advance_end = (line.advance_width - first.x).max(0.0);
            for (rel_byte, ch) in slice.char_indices() {
                let abs_byte = start + rel_byte;
                if abs_byte >= line_end {
                    character_positions.push(advance_end);
                    character_widths.push(0.0);
                } else {
                    let x0 = boundary_x(abs_byte);
                    let next_byte = (abs_byte + ch.len_utf8()).min(line_end);
                    let x1 = if next_byte >= line_end {
                        first.x + advance_end
                    } else {
                        boundary_x(next_byte)
                    };
                    character_positions.push((x0 - first.x).max(0.0));
                    character_widths.push((x1 - x0).max(0.0));
                }
            }
            let min = Vec2::new(local_origin.x + first.x, local_origin.y + line.top);
            let max = Vec2::new(
                min.x + advance_end,
                min.y + line.height.max(self.style.font_size),
            );
            runs.push(crate::SemanticsTextRun {
                byte_range: (start, end),
                bounds: Rect::from_min_max(min, max),
                character_positions,
                character_widths,
            });
        }
        runs
    }

    pub(super) fn cache_geometry(&self, layout: &crate::font::MeasuredText, origin: Vec2) {
        // 临时字体来源失败可能在目录戳不变时恢复；
        // 重试派生几何，不能一直沿用后备结果。
        if !layout.is_reusable() {
            self.geometry.editing_geometry.borrow_mut().take();
            return;
        }
        *self.geometry.editing_geometry.borrow_mut() = Some(self.make_geometry(layout, origin));
    }

    pub(super) fn make_geometry(
        &self,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
    ) -> EditingGeometry {
        EditingGeometry {
            text: self.display_text(&self.model.text).into_owned(),
            source: self.model.text.clone(),
            masked: self.model.password && !self.model.password_visible.get(),
            font_size: self.style.font_size,
            font_weight: self.style.font_weight,
            field: self.content_rect(),
            padding: self.style.padding,
            multiline: self.model.multiline,
            geometry: Arc::clone(&layout.geometry),
            stamp: layout.stamp,
            origin,
        }
    }

    pub(super) fn cache_painted_geometry(
        &self,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
        composed_source: &str,
    ) {
        let mut editing = self.make_geometry(layout, origin);
        if !self.edit.preedit.is_empty() {
            // 绘制保留组合文本几何；编辑将其可选择字节投影回已提交的显示缓冲，
            // IME 内部位置不能成为已提交正文的光标／删除边界。
            let replacement = self.composition_range();
            let insertion = replacement.start;
            let preedit_end = insertion + self.edit.preedit.len();
            let mut projected = (*layout.geometry).clone();
            for boundary in projected
                .lines
                .iter_mut()
                .flat_map(|line| &mut line.boundaries)
            {
                let source_byte = self.source_byte(composed_source, boundary.byte);
                let committed = if source_byte <= insertion {
                    source_byte
                } else if source_byte <= preedit_end {
                    insertion
                } else {
                    source_byte - self.edit.preedit.len() + replacement.len()
                };
                boundary.byte = self.display_byte(
                    &self.model.text,
                    clamp_grapheme_index(&self.model.text, committed),
                );
            }
            editing.geometry = Arc::new(projected);
        }
        *self.geometry.painted_geometry.borrow_mut() = Some(PaintedEditingGeometry {
            editing,
            source_preedit: self.edit.preedit.clone(),
        });
    }

    /// 使用当前编辑几何将指针位置转换为真实文本字节光标，不按固定字宽猜测。
    pub(super) fn cursor_from_pointer(&self, position: Vec2) -> usize {
        let (geometry, origin) = self.geometry();
        self.geometry_source_byte(geometry.hit_test(position - origin))
    }

    pub(super) fn text_origin(&self, base: &crate::font::MeasuredText) -> Vec2 {
        let content = self.content_rect();
        let height = base.bounds.height().max(self.style.font_size * 1.15);
        Vec2::new(
            content.min.x,
            content.min.y
                + if self.model.multiline {
                    0.0
                } else {
                    (content.height() - height).max(0.0) * 0.5
                },
        )
    }

    pub(super) fn layout_text_at_field(
        &self,
        renderer: &mut Renderer,
        text: &str,
        max_width: f32,
    ) -> Result<(Arc<crate::font::MeasuredText>, Vec2), crate::font::FontLoadError> {
        let measured = renderer.measure_text_with_request(
            text,
            self.style.font_size,
            crate::font::TextLayoutOptions {
                max_width: self.model.multiline.then_some(max_width),
                ..Default::default()
            },
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        )?;
        let origin = self.text_origin(&measured);
        Ok((measured, origin))
    }

    fn delete_prev_char(&mut self) -> bool {
        if self.edit.cursor == 0 {
            return false;
        }
        let index = previous_grapheme(&self.model.text, self.edit.cursor);
        self.record_undo_before(state::TextUndoCoalesce::Delete);
        self.model.text.drain(index..self.edit.cursor);
        self.edit.cursor = clamp_grapheme_index(&self.model.text, index);
        self.geometry.preferred_column = None;
        self.model.dirty = true;
        true
    }

    /// 删除有效选区并将光标移到起点；无选区返回 false，不触发独立提交。
    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        let start = range.start;
        self.record_undo_before(state::TextUndoCoalesce::Boundary);
        self.model.text.drain(range);
        self.edit.cursor = clamp_grapheme_index(&self.model.text, start);
        self.edit.selection_anchor = None;
        self.model.dirty = true;
        true
    }

    fn collapse_selection(&mut self, to_end: bool) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.edit.cursor = if to_end { range.end } else { range.start };
        self.edit.selection_anchor = None;
        true
    }

    fn delete_next_char(&mut self) -> bool {
        if self.edit.cursor >= self.model.text.len() {
            return false;
        }
        let next = next_grapheme(&self.model.text, self.edit.cursor);
        self.record_undo_before(state::TextUndoCoalesce::Delete);
        self.model.text.drain(self.edit.cursor..next);
        self.edit.cursor = clamp_grapheme_index(&self.model.text, self.edit.cursor);
        self.geometry.preferred_column = None;
        self.model.dirty = true;
        true
    }

    fn move_cursor_left(&mut self) -> bool {
        self.set_cursor_internal(previous_grapheme(&self.model.text, self.edit.cursor))
    }

    fn move_cursor_right(&mut self) -> bool {
        self.set_cursor_internal(next_grapheme(&self.model.text, self.edit.cursor))
    }

    fn move_cursor_word_left(&mut self) -> bool {
        self.set_cursor_internal(previous_word_boundary(&self.model.text, self.edit.cursor))
    }

    fn move_cursor_word_right(&mut self) -> bool {
        self.set_cursor_internal(next_word_boundary(&self.model.text, self.edit.cursor))
    }

    fn delete_prev_word(&mut self) -> bool {
        if self.edit.cursor == 0 {
            return false;
        }
        let index = previous_word_boundary(&self.model.text, self.edit.cursor);
        if index >= self.edit.cursor {
            return false;
        }
        self.record_undo_before(state::TextUndoCoalesce::Boundary);
        self.model.text.drain(index..self.edit.cursor);
        self.edit.cursor = clamp_grapheme_index(&self.model.text, index);
        self.geometry.preferred_column = None;
        self.model.dirty = true;
        true
    }

    fn delete_next_word(&mut self) -> bool {
        if self.edit.cursor >= self.model.text.len() {
            return false;
        }
        let next = next_word_boundary(&self.model.text, self.edit.cursor);
        if next <= self.edit.cursor {
            return false;
        }
        self.record_undo_before(state::TextUndoCoalesce::Boundary);
        self.model.text.drain(self.edit.cursor..next);
        self.edit.cursor = clamp_grapheme_index(&self.model.text, self.edit.cursor);
        self.geometry.preferred_column = None;
        self.model.dirty = true;
        true
    }

    /// 仅将光标钳到有效字素边界并报告是否变化；修订和失效由上层编辑流程负责。
    pub(super) fn set_cursor_internal(&mut self, cursor: usize) -> bool {
        let clamped = clamp_grapheme_index(&self.model.text, cursor);
        if self.edit.cursor != clamped {
            self.edit.cursor = clamped;
            true
        } else {
            false
        }
    }

    pub(super) fn perform_semantics_action_impl(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.model.enabled {
            return None;
        }
        if let Some(decoration) = self.decoration_for_id(target) {
            if matches!(action, crate::SemanticsAction::Activate) {
                let mut event = TextInputEvent::default();
                self.activate_decoration(decoration, &mut event);
                return Some(self.decoration_update(event));
            }
            return None;
        }
        if target != self.id {
            return None;
        }
        match action {
            crate::SemanticsAction::SetValue(text) if !self.model.read_only => {
                if self.model.text == *text {
                    return Some(WidgetUpdate::default());
                }
                Some(self.apply_event_state_impl(
                    EventState {
                        focus: true,
                        text_edit: Some(TextEditState {
                            select_all: true,
                            insert: Some(text.clone()),
                            backspace: usize::from(text.is_empty()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    0.0,
                    MotionTheme::default(),
                ))
            }
            crate::SemanticsAction::SetTextSelection { anchor, focus } => {
                self.edit.selection_anchor = Some(clamp_grapheme_index(&self.model.text, *anchor));
                self.set_cursor_internal(*focus);
                self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
                self.model.dirty = true;
                Some(WidgetUpdate::default())
            }
            _ => None,
        }
    }

    pub(super) fn clipboard_snapshot_impl(&self) -> Option<crate::ClipboardSnapshot> {
        Some(crate::ClipboardSnapshot {
            edit_revision: self.edit.edit_revision,
            selected_text: (!self.model.password)
                .then(|| {
                    self.selection_range()
                        .map(|range| self.model.text[range].to_owned())
                })
                .flatten(),
            can_cut: self.model.enabled
                && !self.model.read_only
                && !self.model.password
                && self.selection_range().is_some(),
            can_paste: self.model.enabled && !self.model.read_only,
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
        {
            return None;
        }
        let changed = match edit.operation {
            crate::ClipboardOperation::Cut if self.model.password => return None,
            crate::ClipboardOperation::Cut => {
                self.edit.preedit.clear();
                self.delete_selection()
            }
            crate::ClipboardOperation::Paste => {
                // 过滤后没有可粘贴内容时，不进入编辑流程，也不打断组合输入。
                let text = self.normalize_insert(edit.text.as_deref()?);
                if text.is_empty() {
                    return Some(WidgetUpdate::default());
                }
                self.update_interaction(EventState {
                    focus: true,
                    text_edit: Some(TextEditState {
                        insert: Some(text),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .changed
            }
            crate::ClipboardOperation::Copy => return None,
        };
        if changed {
            self.edit.edit_revision = self.edit.edit_revision.wrapping_add(1);
            self.model.layout_dirty |= self.model.multiline;
            self.model.dirty = true;
            Some(
                WidgetUpdate::default().with_action(
                    UiAction::new(self.id, UiActionKind::ValueChanged)
                        .with_value(UiActionValue::Text(self.model.text.clone()))
                        .with_sensitive(self.model.password),
                ),
            )
        } else {
            Some(WidgetUpdate::default())
        }
    }

    pub(super) fn close_context_menu(&mut self) {
        if self.context_menu.close() {
            self.model.dirty = true;
        }
    }

    fn open_context_menu(&mut self, scene_position: Vec2) {
        let has_selection = self.selection_range().is_some();
        let capabilities = crate::widgets::edit_context_menu::EditMenuCapabilities::full(
            !self.model.read_only && !self.model.password && has_selection,
            !self.model.password && has_selection,
            !self.model.read_only,
            !self.model.text.is_empty(),
        );
        self.context_menu.open(
            self.id,
            "text-input-context-menu",
            &self.model.theme,
            scene_position,
            capabilities,
        );
        self.model.dirty = true;
    }

    pub(super) fn handle_event_impl(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Bubble {
            if let Some(command) = self.context_menu.take_command() {
                self.model.dirty = true;
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
                let output = self.apply_event_state_impl(
                    EventState {
                        focus: true,
                        focus_visible: ctx.is_focus_visible(),
                        text_edit: Some(command.into_text_edit()),
                        ..Default::default()
                    },
                    0.0,
                    ctx.motion_theme(),
                );
                ctx.apply_widget_update(output);
            } else if let UiEventKind::Pointer(pointer) = &event.kind
                && pointer.button == super::super::PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
                && self.model.enabled
                && rect_contains(self.geometry.field_bounds, pointer.position)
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
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            self.advance_motion(*delta_seconds, ctx.motion_theme());
            return;
        }
        if let UiEventKind::KeyState {
            key: input::UiInputKey::Enter,
            pressed: false,
            ..
        } = event.kind
        {
            self.edit.enter_pressed = false;
        }
        if let UiEventKind::Key(key) = &event.kind
            && key.key == crate::UiKey::Enter
        {
            if self.edit.enter_pressed {
                ctx.stop_propagation();
                return;
            }
            self.edit.enter_pressed = true;
        }
        if matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == crate::UiFocusEventKind::Out)
        {
            self.edit.suppress_blur_once |= ctx.focus_invalidated;
            self.edit.enter_pressed = false;
            self.close_context_menu();
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let inside = rect_contains(self.geometry.field_bounds, pointer.position);
            let active_hover = inside
                && !matches!(
                    pointer.kind,
                    PointerEventKind::Leave | PointerEventKind::Cancel
                );
            if !self.model.enabled {
                if active_hover {
                    ctx.set_cursor_icon(crate::CursorIcon::NotAllowed);
                } else {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                }
            } else if active_hover && self.decoration_at(pointer.position).is_none() {
                ctx.set_cursor_icon(crate::CursorIcon::Text);
            } else if active_hover {
                ctx.set_cursor_icon(crate::CursorIcon::Pointer);
            } else {
                ctx.set_cursor_icon(crate::CursorIcon::Default);
            }
            if pointer.button == super::super::PointerButton::Secondary {
                if pointer.kind == PointerEventKind::Down
                    && self.model.enabled
                    && rect_contains(self.geometry.field_bounds, pointer.position)
                {
                    self.open_context_menu(ctx.scene_position(pointer.position));
                    ctx.request_focus();
                    ctx.request_layout();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            if pointer.button == super::super::PointerButton::Primary {
                match pointer.kind {
                    PointerEventKind::Down => ctx.capture_pointer(),
                    PointerEventKind::Up => ctx.release_pointer(),
                    PointerEventKind::Cancel => {
                        self.gesture = GestureState::Idle;
                        self.edit.hovered = false;
                        self.model.dirty = true;
                        ctx.release_pointer();
                    }
                    _ => {}
                }
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let output = self.apply_event_state_impl(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(output);
            if self.model.enabled
                && ctx.is_focused()
                && matches!(
                    &event.kind,
                    UiEventKind::Command(command)
                        if matches!(
                            command.command,
                            crate::UiCommand::SelectAll
                                | crate::UiCommand::Copy
                                | crate::UiCommand::Cut
                                | crate::UiCommand::Paste
                                | crate::UiCommand::Undo
                                | crate::UiCommand::Redo
                        )
                )
            {
                ctx.stop_propagation();
            }
        }
    }

    pub(super) fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let was_focused = self.edit.focused;
        let had_preedit = !self.edit.preedit.is_empty();
        let event = TextInput::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        let mut output = WidgetUpdate {
            focus_requested: event.focus_requested,
            clipboard_text: event.clipboard_text,
            clipboard_intents: event.clipboard_intents,
            ..WidgetUpdate::default()
        };
        if event.changed {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text(self.model.text.clone()))
                    .with_sensitive(self.model.password),
            );
        }
        if event.cleared {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Cleared).with_sensitive(self.model.password),
            );
        }
        let lost_focus = was_focused && !self.edit.focused;
        let suppress_blur = lost_focus && std::mem::take(&mut self.edit.suppress_blur_once);
        if !was_focused && self.edit.focused {
            self.edit.suppress_blur_once = false;
        }
        if event.submitted
            || (self.model.submit_on_blur
                && !suppress_blur
                && was_focused
                && !self.edit.focused
                && !had_preedit
                && self.model.enabled
                && !self.model.read_only)
        {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text(self.model.text.clone()))
                    .with_sensitive(self.model.password),
            );
        }
        output
    }
}
