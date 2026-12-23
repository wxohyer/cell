//! TimePicker 弹层布局、滚动对齐、命中测试与交互状态机实现。

use super::*;

impl TimePicker {
    pub(super) fn format_value(&self, value: TimeValue) -> String {
        self.parsed_format.format(value)
    }
    /// 清除面板按压、导航与文本错误，退役子文本会话并抑制一次随后的失焦提交；不改已提交时间。
    pub(super) fn retire_draft(&mut self) {
        self.pressed = None;
        self.hovered = None;
        self.pointer_down = false;
        self.legacy_input_pointer = false;
        self.child_clear_down = false;
        self.panel_navigation = false;
        self.text_dirty = false;
        self.text_error = false;
        self.input.retire_edit_session(true);
        self.sync_status();
    }
    pub(super) fn restore_text(&mut self) {
        let text = self.formatted_value();
        self.input.set_text_silent(text);
        self.text_dirty = false;
        self.text_error = false;
        self.sync_status();
    }
    /// 退役当前编辑草稿并从已提交值恢复时间和输入显示，不发出用户变更。
    pub(super) fn cancel_session(&mut self) {
        self.retire_draft();
        self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
        self.restore_text();
    }
    /// 候选配置变化后重验现有文本草稿、清除候选按压，并刷新列滚动与弹层几何。
    pub(super) fn options_changed(&mut self) {
        if self.text_dirty && !self.input.has_pending_composition() {
            self.text_error = !self.input.text().trim().is_empty()
                && self
                    .parse_input()
                    .is_none_or(|v| !self.is_user_value_allowed(v));
            self.sync_status();
        }
        self.pressed = None;
        self.hovered = None;
        self.align_scroll();
        self.update_popup_bounds();
        self.dirty = true;
    }
    pub(super) fn sync_status(&mut self) {
        self.input.set_status(if self.text_error {
            TimePickerStatus::Error
        } else {
            self.status
        });
    }
    pub(super) fn sync_input_style(&mut self) {
        let mut style = self.style.input;
        style.min_size = self.style.size;
        style.padding = self.style.padding;
        style.font_size = self.style.font_size;
        style.text_color = self.style.text_color;
        style.placeholder_color = self.style.placeholder_color;
        style.background = self.style.background;
        style.background_disabled = self.style.disabled_background;
        style.border_color = self.style.border_color;
        style.border_focus = self.style.focus_border_color;
        style.border_width = self.style.border_width;
        style.corner_radii = self.style.corner_radii;
        self.input
            .set_declarative_style_with(style, self.size, self.variant);
        self.input.set_composite_decorations(
            Some(self.style.icon_color),
            Some(self.style.clear_color),
            true,
        );
        self.sync_status();
    }
    pub(super) fn visible_columns(&self) -> Vec<TimeColumn> {
        let f = &self.parsed_format;
        let mut c = Vec::with_capacity(4);
        if f.has('H') || f.has('h') {
            c.push(TimeColumn::Hour);
        }
        if f.has('m') {
            c.push(TimeColumn::Minute);
        }
        if f.has('s') {
            c.push(TimeColumn::Second);
        }
        if f.twelve() {
            c.push(TimeColumn::Meridiem);
        }
        c
    }
    pub(super) fn item_value(&self, column: TimeColumn) -> u8 {
        match column {
            TimeColumn::Hour if self.parsed_format.twelve() => {
                if self.draft.hour.is_multiple_of(12) {
                    12
                } else {
                    self.draft.hour % 12
                }
            }
            TimeColumn::Hour => self.draft.hour,
            TimeColumn::Minute => self.draft.minute,
            TimeColumn::Second => self.draft.second,
            TimeColumn::Meridiem => u8::from(self.draft.hour >= 12),
        }
    }
    pub(super) fn candidate(&self, item: TimeItem) -> TimeValue {
        let mut v = self.draft;
        match item.column {
            TimeColumn::Hour if self.parsed_format.twelve() => {
                v.hour = item.value % 12 + if v.hour >= 12 { 12 } else { 0 }
            }
            TimeColumn::Hour => v.hour = item.value,
            TimeColumn::Minute => v.minute = item.value,
            TimeColumn::Second => v.second = item.value,
            TimeColumn::Meridiem => v.hour = v.hour % 12 + if item.value == 1 { 12 } else { 0 },
        }
        v
    }
    pub(super) fn item_enabled(&self, item: TimeItem) -> bool {
        let v = self.candidate(item);
        match item.column {
            TimeColumn::Hour | TimeColumn::Meridiem => !self.rules.hour_disabled(v.hour),
            TimeColumn::Minute => !self.rules.minute_disabled(v.hour, v.minute),
            TimeColumn::Second => !self.rules.second_disabled(v.hour, v.minute, v.second),
        }
    }
    pub(super) fn values_for(&self, column: TimeColumn) -> Vec<u8> {
        let values: Vec<u8> = match column {
            TimeColumn::Hour if self.parsed_format.twelve() => (0..12)
                .step_by(self.hour_step as usize)
                .map(|h| if h == 0 { 12 } else { h })
                .collect(),
            TimeColumn::Hour => (0..24).step_by(self.hour_step as usize).collect(),
            TimeColumn::Minute => (0..60).step_by(self.minute_step as usize).collect(),
            TimeColumn::Second => (0..60).step_by(self.second_step as usize).collect(),
            TimeColumn::Meridiem => vec![0, 1],
        };
        if self.hide_disabled_options {
            values
                .into_iter()
                .filter(|value| {
                    self.item_enabled(TimeItem {
                        column,
                        value: *value,
                    })
                })
                .collect()
        } else {
            values
        }
    }
    pub(super) fn footer_height(&self) -> f32 {
        if self.need_confirm || self.show_now {
            self.style.footer_height
        } else {
            0.
        }
    }
    pub(super) fn update_popup_bounds(&mut self) {
        if !self.open {
            self.popup_bounds = zero_rect();
            return;
        }
        let requested = Vec2::new(
            self.visible_columns().len() as f32 * self.style.column_width
                + self.style.popup_padding.x * 2.,
            self.style.row_height * self.style.visible_rows.max(1) as f32
                + self.style.popup_padding.y * 2.
                + self.footer_height(),
        );
        let mut size = requested;
        let field = self.input.bounds();
        let top = matches!(
            self.placement,
            TimePickerPlacement::TopLeft | TimePickerPlacement::TopRight
        );
        let right = matches!(
            self.placement,
            TimePickerPlacement::BottomRight | TimePickerPlacement::TopRight
        );
        let mut min = Vec2::new(
            if right {
                field.max.x - size.x
            } else {
                field.min.x
            },
            if top {
                field.min.y - self.style.popup_gap - size.y
            } else {
                field.max.y + self.style.popup_gap
            },
        );
        if let Some(v) = self.available_bounds {
            size = Vec2::new(
                size.x.min(v.width().max(0.)),
                size.y.min(v.height().max(0.)),
            );
            let below = v.max.y - field.max.y - self.style.popup_gap;
            let above = field.min.y - v.min.y - self.style.popup_gap;
            let place_top = if top {
                above >= size.y || above > below
            } else {
                below < size.y && above > below
            };
            min.y = if place_top {
                field.min.y - self.style.popup_gap - size.y
            } else {
                field.max.y + self.style.popup_gap
            };
            min.x = if right {
                field.max.x - size.x
            } else {
                field.min.x
            };
            min.x = min.x.clamp(v.min.x, (v.max.x - size.x).max(v.min.x));
            min.y = min.y.clamp(v.min.y, (v.max.y - size.y).max(v.min.y));
        }
        self.popup_bounds = Rect::from_min_max(min, min + size);
        self.clamp_scroll();
    }
    pub(super) fn column_rect(&self, index: usize) -> Rect {
        let p = self.popup_bounds;
        let count = self.visible_columns().len().max(1);
        let width = ((p.width() - self.style.popup_padding.x * 2.).max(0.) / count as f32)
            .min(self.style.column_width);
        let x = p.min.x + self.style.popup_padding.x.min(p.width() * 0.5) + index as f32 * width;
        let y = p.min.y + self.style.popup_padding.y.min(p.height() * 0.5);
        Rect::from_min_max(
            Vec2::new(x, y),
            Vec2::new(
                x + width,
                (p.max.y - self.style.popup_padding.y - self.footer_height()).max(y),
            ),
        )
    }
    pub(super) fn confirm_bounds(&self) -> Rect {
        let p = self.popup_bounds;
        let y = (p.max.y - self.footer_height() + 4.).max(p.min.y);
        Rect::from_min_max(
            Vec2::new(
                (p.max.x - self.style.confirm_width - self.style.popup_padding.x).max(p.min.x),
                y,
            ),
            Vec2::new(
                (p.max.x - self.style.popup_padding.x).max(p.min.x),
                (p.max.y - 4.).max(y),
            ),
        )
    }
    pub(super) fn now_bounds(&self) -> Rect {
        let p = self.popup_bounds;
        let y = (p.max.y - self.footer_height() + 4.).max(p.min.y);
        Rect::from_min_max(
            Vec2::new(p.min.x + self.style.popup_padding.x.min(p.width()), y),
            Vec2::new(
                (p.min.x + self.style.popup_padding.x + self.style.confirm_width).min(p.max.x),
                (p.max.y - 4.).max(y),
            ),
        )
    }
    pub(super) fn clamp_scroll(&mut self) {
        for (i, c) in self.visible_columns().into_iter().enumerate() {
            let max = (self.values_for(c).len() as f32 * self.style.row_height
                - self.column_rect(i).height())
            .max(0.);
            self.scroll[c.slot()] = self.scroll[c.slot()].clamp(0., max);
        }
    }
    pub(super) fn align_scroll(&mut self) {
        for c in self.visible_columns() {
            let values = self.values_for(c);
            let n = values
                .iter()
                .position(|v| *v == self.item_value(c))
                .unwrap_or(0);
            self.scroll[c.slot()] = n.saturating_sub(2) as f32 * self.style.row_height;
        }
        if self.open {
            self.clamp_scroll();
        }
    }
    pub(super) fn hit_item(&self, position: Vec2) -> Option<TimeItem> {
        for (i, c) in self.visible_columns().into_iter().enumerate() {
            let r = self.column_rect(i);
            if rect_contains(r, position) {
                let index = ((position.y - r.min.y + self.scroll[c.slot()]) / self.style.row_height)
                    .floor() as usize;
                return self.values_for(c).get(index).map(|v| TimeItem {
                    column: c,
                    value: *v,
                });
            }
        }
        None
    }
    pub(super) fn hit_press(&self, p: Vec2) -> Option<PressTarget> {
        if !self.open {
            return None;
        }
        if let Some(item) = self.hit_item(p) {
            return self.item_enabled(item).then_some(PressTarget::Item(item));
        }
        if self.show_now && rect_contains(self.now_bounds(), p) {
            return Some(PressTarget::Now);
        }
        if self.need_confirm && rect_contains(self.confirm_bounds(), p) {
            return Some(PressTarget::Confirm);
        }
        None
    }
    pub(super) fn sync_edited_text(&mut self) {
        self.panel_navigation = false;
        self.text_dirty = true;
        if self.input.has_pending_composition() {
            return;
        }
        if self.input.text().trim().is_empty() {
            self.text_error = false;
        } else if let Some(value) = self.parse_input() {
            self.draft = value;
            self.text_error = !self.is_user_value_allowed(value);
        } else {
            self.text_error = true;
        }
        self.sync_status();
        self.dirty = true;
    }
    pub(super) fn parse_input(&self) -> Option<TimeValue> {
        self.parsed_format
            .parse_value(self.input.text(), self.draft)
            .or_else(|| {
                TimeValue::parse(self.input.text()).map(|mut v| {
                    if !self.parsed_format.has('s') {
                        v.second = self.draft.second;
                    }
                    if !self.parsed_format.has('m') {
                        v.minute = self.draft.minute;
                    }
                    if !self.parsed_format.has('H') && !self.parsed_format.has('h') {
                        v.hour = self.draft.hour;
                    }
                    v
                })
            })
    }
    pub(super) fn changed_action(&self, value: TimeValue) -> UiAction {
        UiAction::new(self.id, UiActionKind::ValueChanged).with_value(UiActionValue::Time {
            hour: value.hour,
            minute: value.minute,
            second: value.second,
        })
    }
    pub(super) fn clear_value(&mut self) -> WidgetUpdate {
        let mut out = WidgetUpdate::default();
        if self.value.take().is_some() {
            out.actions
                .push(UiAction::new(self.id, UiActionKind::ValueChanged));
        }
        out.actions
            .push(UiAction::new(self.id, UiActionKind::Cleared));
        out.actions.extend(self.close_with(false).actions);
        self.align_scroll();
        out
    }
    /// 拒绝未完成 IME；解析并校验用户草稿，成功时更新已提交时间并报告实际值变更，失败保留草稿和错误展示。
    pub(super) fn commit_current(&mut self) -> Option<WidgetUpdate> {
        if self.input.has_pending_composition() {
            return None;
        }
        if self.text_dirty && self.input.text().trim().is_empty() {
            return Some(self.clear_value());
        }
        let value = if self.text_dirty {
            self.parse_input()
        } else {
            Some(self.draft)
        };
        let Some(value) = value.filter(|v| self.is_user_value_allowed(*v)) else {
            self.text_error = true;
            self.sync_status();
            self.dirty = true;
            return None;
        };
        let mut out = WidgetUpdate::default();
        if self.value != Some(value) {
            self.value = Some(value);
            out.actions.push(self.changed_action(value));
        }
        self.draft = value;
        self.text_dirty = false;
        self.text_error = false;
        self.input.set_text(self.format_value(value));
        self.sync_status();
        self.dirty = true;
        Some(out)
    }
    /// 按参数尝试提交脏文本后关闭弹层并取消剩余暂态；此前打开时报告 Closed，提交失败也会关闭。
    pub(super) fn close_with(&mut self, commit: bool) -> WidgetUpdate {
        let mut out = if commit && self.text_dirty {
            self.commit_current().unwrap_or_default()
        } else {
            WidgetUpdate::default()
        };
        let was_open = self.open;
        self.open = false;
        self.cancel_session();
        self.update_popup_bounds();
        if was_open {
            out.actions
                .push(UiAction::new(self.id, UiActionKind::Closed));
        }
        self.dirty = true;
        out
    }
    /// 激活对应释放命中的面板动作；确认先校验草稿，现在值只采样一次，候选按 need_confirm 决定是否即时提交。
    pub(super) fn activate_press(&mut self, target: PressTarget) -> WidgetUpdate {
        match target {
            PressTarget::Confirm => {
                if let Some(mut out) = self.commit_current() {
                    out.actions.extend(self.close_with(false).actions);
                    out
                } else {
                    WidgetUpdate::default()
                }
            }
            PressTarget::Now => {
                if self.select_now_value(TimeValue::now_local()) && !self.need_confirm {
                    self.commit_current().unwrap_or_default()
                } else {
                    WidgetUpdate::default()
                }
            }
            PressTarget::Item(item) => {
                if !self.item_enabled(item) {
                    return WidgetUpdate::default();
                }
                self.draft = self.candidate(item);
                self.text_dirty = false;
                self.text_error = false;
                self.input.set_text(self.format_value(self.draft));
                self.sync_status();
                self.panel_navigation = true;
                self.pressed = None;
                self.clamp_scroll();
                self.dirty = true;
                if self.need_confirm {
                    WidgetUpdate::default()
                } else {
                    self.commit_current().unwrap_or_default()
                }
            }
        }
    }
    pub(super) fn navigate(&mut self, delta: isize) -> WidgetUpdate {
        let cols = self.visible_columns();
        if cols.is_empty() {
            return WidgetUpdate::default();
        }
        self.active_column = self.active_column.min(cols.len() - 1);
        let c = cols[self.active_column];
        let values = self
            .values_for(c)
            .into_iter()
            .filter(|v| {
                self.item_enabled(TimeItem {
                    column: c,
                    value: *v,
                })
            })
            .collect::<Vec<_>>();
        if values.is_empty() {
            return WidgetUpdate::default();
        }
        let index = values.iter().position(|v| *v == self.item_value(c));
        let next = match index {
            Some(i) => (i as isize + delta).rem_euclid(values.len() as isize) as usize,
            None => {
                if delta < 0 {
                    values.len() - 1
                } else {
                    0
                }
            }
        };
        let out = self.activate_press(PressTarget::Item(TimeItem {
            column: c,
            value: values[next],
        }));
        self.align_scroll();
        out
    }
    pub(super) fn scroll_at(&mut self, p: Vec2, delta: Vec2) -> Option<WidgetUpdate> {
        if !self.open || !self.is_enabled() {
            return None;
        }
        let cols = self.visible_columns();
        for (i, c) in cols.into_iter().enumerate() {
            let rect = self.column_rect(i);
            if !rect_contains(rect, p) {
                continue;
            }
            let values = self.values_for(c);
            let max = (values.len() as f32 * self.style.row_height - rect.height()).max(0.);
            let old = self.scroll[c.slot()];
            let next = (old - delta.y).clamp(0., max);
            self.scroll[c.slot()] = next;
            self.hovered = None;
            self.pressed = None;
            self.dirty |= old != next;
            let mut out = WidgetUpdate::default();
            if self.change_on_scroll && old != next {
                let n = (next / self.style.row_height).round() as usize;
                if let Some(value) = values.get(n).copied() {
                    out = self.activate_press(PressTarget::Item(TimeItem { column: c, value }));
                }
            }
            return Some(out);
        }
        None
    }
    /// 旧聚合状态入口；复用相同草稿／值辅助函数，保留指针开关、对应释放清空、
    /// 外部取消和面板选择，不承担焦点、IME 或剪贴板路由。
    /// Scene 路由保留产生的全部 Action（如 Changed + Closed）。
    #[deprecated(note = "Use UiScene/UiRuntime routing for text, focus and complete action output")]
    pub fn update_interaction(&mut self, state: EventState) -> TimePickerEvent {
        let out = self.interaction_update(state);
        out.actions
            .iter()
            .find_map(|a| match (&a.kind, &a.value) {
                (
                    UiActionKind::ValueChanged,
                    UiActionValue::Time {
                        hour,
                        minute,
                        second,
                    },
                ) => TimeValue::from_hms(*hour, *minute, *second).map(TimePickerEvent::Changed),
                (UiActionKind::Cleared, _) => Some(TimePickerEvent::Cleared),
                _ => None,
            })
            .or_else(|| {
                out.actions.iter().find_map(|a| match a.kind {
                    UiActionKind::Opened => Some(TimePickerEvent::Opened),
                    UiActionKind::Closed => Some(TimePickerEvent::Closed),
                    _ => None,
                })
            })
            .unwrap_or_default()
    }
    pub(super) fn interaction_update(&mut self, state: EventState) -> WidgetUpdate {
        if !self.is_enabled() {
            return WidgetUpdate::default();
        }
        if state.activate && state.focus && !self.open {
            self.set_open(true);
            return WidgetUpdate::default()
                .with_action(UiAction::new(self.id, UiActionKind::Opened));
        }
        let Some(p) = state.pointer else {
            if self.legacy_input_pointer {
                self.input.retire_edit_session(false);
            }
            self.legacy_input_pointer = false;
            self.pressed = None;
            self.pointer_down = false;
            return WidgetUpdate::default();
        };
        let down = p.pressed && !self.pointer_down;
        self.pointer_down = p.pressed;
        if self.legacy_input_pointer {
            let event = self.input.update_interaction(state.clone());
            if p.released {
                self.legacy_input_pointer = false;
            }
            return if event.cleared {
                self.clear_value()
            } else {
                WidgetUpdate::default()
            };
        }
        if down {
            if self
                .input
                .composite_clear_bounds()
                .is_some_and(|rect| rect_contains(rect, p.position))
            {
                self.legacy_input_pointer = true;
                self.input.update_interaction(state.clone());
                return WidgetUpdate::default();
            }
            if rect_contains(self.input.bounds(), p.position) {
                let open = !self.open;
                self.set_open(open);
                return WidgetUpdate::default().with_action(UiAction::new(
                    self.id,
                    if open {
                        UiActionKind::Opened
                    } else {
                        UiActionKind::Closed
                    },
                ));
            }
            if self.open && !rect_contains(self.popup_bounds, p.position) {
                return self.close_with(!self.need_confirm);
            }
            self.pressed = self.hit_press(p.position);
        }
        self.hovered = self.hit_item(p.position);
        if p.released {
            let press = self.pressed.take();
            if let Some(target) = press.filter(|t| Some(*t) == self.hit_press(p.position)) {
                return self.activate_press(target);
            }
        }
        WidgetUpdate::default()
    }
}

