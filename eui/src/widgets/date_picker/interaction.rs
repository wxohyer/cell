//! 日期导航与编辑共享一个已确认值和一份临时草稿。
use super::*;

impl std::fmt::Debug for DatePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatePicker")
            .field("value", &self.value)
            .field("open", &self.open)
            .field("panel_mode", &self.panel_mode)
            .finish_non_exhaustive()
    }
}

impl DatePicker {
    /// 切换显式确认模式；变化时将草稿恢复至已确认值并更新确认区域布局。
    pub fn set_need_confirm(&mut self, value: bool) {
        if self.need_confirm != value {
            self.need_confirm = value;
            self.draft = self.value;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }
    /// 返回日期选择是否需要显式确认。
    pub fn need_confirm(&self) -> bool {
        self.need_confirm
    }
    /// 设置标准日期输入框只读状态，并恢复已确认日期的显示文本。
    pub fn set_input_read_only(&mut self, value: bool) {
        self.input_read_only = value;
        self.input.set_read_only(value);
        self.sync_input();
        self.dirty = true;
    }
    /// 返回日期文本输入的只读配置。
    pub fn input_read_only(&self) -> bool {
        self.input_read_only
    }
    /// 返回当前日历的日期、月份或年份浏览模式。
    pub fn panel_mode(&self) -> DatePanelMode {
        self.panel_mode
    }
    /// 按当前格式解析去除首尾空白的文本；解析失败返回 None，不修改日期。
    pub fn parse_text(&self, text: &str) -> Option<DateValue> {
        parse_date(text.trim(), &self.format)
    }

    /// 将已确认日期静默同步到标准输入，并清除输入已编辑标记。
    pub(super) fn sync_input(&mut self) {
        self.input
            .set_text_silent(self.value.map(|v| self.format_value(v)).unwrap_or_default());
        self.input_dirty = false;
    }
    pub(super) fn clamp_date(&self, value: DateValue) -> DateValue {
        let value = self.min_date.map_or(value, |min| value.max(min));
        self.max_date.map_or(value, |max| value.min(max))
    }
    pub(super) fn clamp_panel(&mut self) {
        if let Some(first) = DateValue::from_ymd(self.panel_year, self.panel_month, 1) {
            let date = self.clamp_date(first);
            self.panel_year = date.year;
            self.panel_month = date.month;
        }
        self.cursor = self.clamp_date(self.cursor);
    }
    pub(super) fn panel_event(&self) -> DatePickerEvent {
        DatePickerEvent::PanelChanged {
            year: self.panel_year,
            month: self.panel_month,
        }
    }
    pub(super) fn navigate_panel(&mut self, delta: i32) {
        let months = match self.panel_mode {
            DatePanelMode::Date => delta,
            DatePanelMode::Month => delta.signum() * 12,
            DatePanelMode::Year => delta.signum() * 120,
        };
        self.navigate_months(months);
        self.align_cursor();
    }
    pub(super) fn panel_cell_bounds(&self, index: usize) -> Rect {
        let grid = self.grid_bounds();
        let size = Vec2::new(grid.width() / 3., grid.height() / 4.);
        let min = grid.min + Vec2::new((index % 3) as f32 * size.x, (index / 3) as f32 * size.y);
        Rect::from_min_max(min, min + size)
    }
    pub(super) fn cell_at(&self, point: Vec2) -> Option<usize> {
        let grid = self.grid_bounds();
        if point.x < grid.min.x
            || point.x >= grid.max.x
            || point.y < grid.min.y
            || point.y >= grid.max.y
        {
            return None;
        }
        match self.panel_mode {
            DatePanelMode::Date => {
                let index = ((point.y - grid.min.y) / self.style.cell_height) as usize * 7
                    + ((point.x - grid.min.x) / self.cell_width()) as usize;
                self.date_for_cell(index)
                    .filter(|v| self.date_is_enabled(*v))
                    .map(|_| index)
            }
            _ => (0..12).find(|i| {
                rect_contains(self.panel_cell_bounds(*i), point) && self.panel_cell_enabled(*i)
            }),
        }
    }
    pub(super) fn cell_year(&self, index: usize) -> Option<u16> {
        let year = self.panel_year as i32 / 10 * 10 - 1 + index as i32;
        (1..=u16::MAX as i32).contains(&year).then_some(year as u16)
    }
    pub(super) fn panel_cell_enabled(&self, index: usize) -> bool {
        let (year, month) = match self.panel_mode {
            DatePanelMode::Month => (self.panel_year, index as u8 + 1),
            DatePanelMode::Year => match self.cell_year(index) {
                Some(y) => (y, 1),
                None => return false,
            },
            DatePanelMode::Date => return false,
        };
        let Some(first) = DateValue::from_ymd(year, month, 1) else {
            return false;
        };
        let last_month = if self.panel_mode == DatePanelMode::Year {
            12
        } else {
            month
        };
        let Some(last) = DateValue::from_ymd(year, last_month, days_in_month(year, last_month))
        else {
            return false;
        };
        self.min_date.is_none_or(|min| last >= min) && self.max_date.is_none_or(|max| first <= max)
    }
    pub(super) fn choose_cell(&mut self, index: usize) -> DatePickerEvent {
        match self.panel_mode {
            DatePanelMode::Date => self
                .date_for_cell(index)
                .map_or(DatePickerEvent::None, |date| self.choose_date(date)),
            DatePanelMode::Month if self.panel_cell_enabled(index) => {
                self.panel_month = index as u8 + 1;
                self.panel_mode = DatePanelMode::Date;
                self.align_cursor();
                self.dirty = true;
                self.panel_event()
            }
            DatePanelMode::Year if self.panel_cell_enabled(index) => {
                let Some(year) = self.cell_year(index) else {
                    return DatePickerEvent::None;
                };
                self.panel_year = year;
                self.panel_mode = DatePanelMode::Month;
                self.clamp_panel();
                self.align_cursor();
                self.dirty = true;
                self.panel_event()
            }
            _ => DatePickerEvent::None,
        }
    }
    fn align_cursor(&mut self) {
        if let Some(date) = DateValue::from_ymd(
            self.panel_year,
            self.panel_month,
            self.cursor
                .day
                .min(days_in_month(self.panel_year, self.panel_month)),
        ) {
            self.cursor = self.clamp_date(date);
        }
    }
    /// 只接受范围内日期；更新浏览位置和草稿，未启用确认模式时立即沿 confirm 确认。
    pub(super) fn choose_date(&mut self, date: DateValue) -> DatePickerEvent {
        if !self.date_is_enabled(date) {
            return DatePickerEvent::None;
        }
        self.cursor = date;
        self.panel_year = date.year;
        self.panel_month = date.month;
        self.draft = Some(date);
        self.input.set_text_silent(self.format_value(date));
        self.input_dirty = false;
        self.dirty = true;
        if self.need_confirm {
            DatePickerEvent::None
        } else {
            self.confirm()
        }
    }
    /// 拒绝未结束的 IME 与非法日期；合法候选确认后关闭弹层，区分值改变、清空与单纯关闭。
    pub(super) fn confirm(&mut self) -> DatePickerEvent {
        if !self.input.preedit().is_empty() {
            return DatePickerEvent::None;
        }
        if self.input_dirty && self.input.text().is_empty() && self.allow_clear {
            let had_value = self.value.is_some();
            self.set_value(None);
            self.set_open(false);
            self.sync_input();
            return if had_value {
                DatePickerEvent::Cleared
            } else {
                DatePickerEvent::Closed
            };
        }
        let candidate = if self.input_dirty {
            self.parse_text(self.input.text())
        } else {
            self.draft
        };
        let Some(date) = candidate.filter(|d| self.date_is_enabled(*d)) else {
            return DatePickerEvent::None;
        };
        let changed = self.value != Some(date);
        self.set_value(Some(date));
        self.set_open(false);
        self.sync_input();
        if changed {
            DatePickerEvent::Changed(date)
        } else {
            DatePickerEvent::Closed
        }
    }
    /// 将日期控件回执转换为统一 Action，保留日期与面板导航的类型化数据。
    pub(super) fn action(&self, event: DatePickerEvent) -> Option<UiAction> {
        Some(match event {
            DatePickerEvent::None => return None,
            DatePickerEvent::Opened => UiAction::new(self.id, UiActionKind::Opened),
            DatePickerEvent::Closed => UiAction::new(self.id, UiActionKind::Closed),
            DatePickerEvent::Cleared => UiAction::new(self.id, UiActionKind::Cleared),
            DatePickerEvent::Changed(value) => UiAction::new(self.id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Date {
                    year: value.year,
                    month: value.month,
                    day: value.day,
                }),
            DatePickerEvent::PanelChanged { year, month } => {
                UiAction::new(self.id, UiActionKind::ViewChanged)
                    .with_value(UiActionValue::CalendarPanel { year, month })
            }
        })
    }
    pub(super) fn key(&mut self, key: crate::UiKey, shift: bool) -> DatePickerEvent {
        use crate::UiKey::*;
        if key == Escape {
            self.set_open(false);
            self.sync_input();
            return DatePickerEvent::Closed;
        }
        if !self.open {
            if matches!(key, Enter | ArrowDown | Space) {
                if key == Enter && self.input_dirty {
                    return self.confirm();
                }
                self.set_open(true);
                return DatePickerEvent::Opened;
            }
            return DatePickerEvent::None;
        }
        if key == Enter {
            if self.input_dirty {
                return self.confirm();
            }
            if self.panel_mode != DatePanelMode::Date {
                let index = if self.panel_mode == DatePanelMode::Month {
                    self.cursor.month as usize - 1
                } else {
                    (self.cursor.year as i32 - (self.panel_year as i32 / 10 * 10 - 1)).clamp(0, 11)
                        as usize
                };
                return self.choose_cell(index);
            }
            // 再次按 Enter 确认已显式选择的草稿。
            if self.need_confirm && self.draft == Some(self.cursor) {
                return self.confirm();
            }
            return self.choose_date(self.cursor);
        }
        let delta = match key {
            ArrowLeft => -1,
            ArrowRight => 1,
            ArrowUp => -7,
            ArrowDown => 7,
            _ => 0,
        };
        if self.panel_mode != DatePanelMode::Date {
            let step = match key {
                ArrowLeft => -1,
                ArrowRight => 1,
                ArrowUp => -3,
                ArrowDown => 3,
                PageUp => -12,
                PageDown => 12,
                _ => 0,
            };
            if step != 0 {
                let months = if self.panel_mode == DatePanelMode::Month {
                    step
                } else {
                    step * 12
                };
                self.cursor = shift_months(self.cursor, months);
                self.cursor = self.clamp_date(self.cursor);
                self.panel_year = self.cursor.year;
                if self.panel_mode == DatePanelMode::Month {
                    self.panel_month = self.cursor.month;
                }
            }
        } else if delta != 0 {
            self.cursor = self.clamp_date(add_days(self.cursor, delta).unwrap_or(self.cursor));
            self.panel_year = self.cursor.year;
            self.panel_month = self.cursor.month;
        } else if matches!(key, PageUp | PageDown) {
            let delta = if key == PageUp { -1 } else { 1 } * if shift { 12 } else { 1 };
            self.cursor = self.clamp_date(shift_months(self.cursor, delta));
            self.panel_year = self.cursor.year;
            self.panel_month = self.cursor.month;
        } else if matches!(key, Home | End) {
            let offset = weekday_monday_zero(self.cursor) as i32;
            self.cursor = self.clamp_date(
                add_days(self.cursor, if key == Home { -offset } else { 6 - offset })
                    .unwrap_or(self.cursor),
            );
            self.panel_year = self.cursor.year;
            self.panel_month = self.cursor.month;
        }
        self.dirty = true;
        self.panel_event()
    }
    /// 同步由日期字段拥有的输入样式，保留编辑器对象并将几何安排留给父布局。
    pub(super) fn update_input_style(&mut self) {
        let s = &self.style;
        let mut input_style = TextInputStyle::from_theme(&Theme::default());
        input_style.min_size = Vec2::new(
            (self.field_bounds.width() - 58.).max(0.),
            self.field_bounds.height(),
        );
        input_style.padding = Vec2::new(s.padding.x, 0.);
        input_style.font_size = s.font_size;
        input_style.background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        input_style.background_hover = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        input_style.background_focus = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        input_style.background_read_only = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        input_style.background_disabled = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        input_style.border_width = 0.;
        input_style.focus_ring_width = 0.;
        input_style.text_color = s.text_color;
        input_style.text_read_only = s.text_color;
        input_style.text_disabled = s.disabled_text_color;
        input_style.placeholder_color = s.placeholder_color;
        input_style.caret_color = s.accent_color;
        input_style.selection_color = super::super::visual::multiply_alpha(s.accent_color, 0.28);
        self.input.apply_resolved_style(input_style);
        self.input.set_placeholder(self.placeholder.clone());
    }
    pub(super) fn input_update(&mut self, state: EventState, motion: MotionTheme) -> WidgetUpdate {
        let mut update = self.input.apply_event_state(state, 0., motion);
        if update
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::ValueChanged)
        {
            self.input_dirty = true;
            self.dirty = true;
            if let Some(date) = self
                .parse_text(self.input.text())
                .filter(|d| self.date_is_enabled(*d))
            {
                self.cursor = date;
                self.panel_year = date.year;
                self.panel_month = date.month;
            }
        }
        update.actions.clear();
        for intent in &mut update.clipboard_intents {
            intent.source = self.id;
        }
        update
    }
}

fn shift_months(value: DateValue, delta: i32) -> DateValue {
    let total = ((value.year as i32 - 1) * 12 + value.month as i32 - 1 + delta)
        .clamp(0, u16::MAX as i32 * 12 - 1);
    let year = (total / 12 + 1) as u16;
    let month = (total % 12 + 1) as u8;
    DateValue::from_ymd(year, month, value.day.min(days_in_month(year, month))).unwrap_or(value)
}

/// 匹配与 format_date 相同的令牌语法；分隔符按字面匹配。
pub(super) fn parse_date(text: &str, format: &str) -> Option<DateValue> {
    let mut rest = text;
    let mut pattern = format;
    let (mut year, mut month, mut day) = (None, None, None);
    while !pattern.is_empty() {
        let token = ["YYYY", "MM", "DD", "M", "D"]
            .into_iter()
            .find(|token| pattern.starts_with(token));
        if let Some(token) = token {
            let length = rest.bytes().take_while(u8::is_ascii_digit).count();
            let max = if token == "YYYY" { 5 } else { 2 };
            let min = if matches!(token, "MM" | "DD") { 2 } else { 1 };
            if length < min || length > max {
                return None;
            }
            let value = rest[..length].parse::<u16>().ok()?;
            let slot = match token {
                "YYYY" => &mut year,
                "M" | "MM" => &mut month,
                _ => &mut day,
            };
            if slot.replace(value).is_some() {
                return None;
            }
            rest = &rest[length..];
            pattern = &pattern[token.len()..];
        } else {
            let literal = pattern.chars().next()?;
            rest = rest.strip_prefix(literal)?;
            pattern = &pattern[literal.len_utf8()..];
        }
    }
    if !rest.is_empty() {
        return None;
    }
    DateValue::from_ymd(year?, month?.try_into().ok()?, day?.try_into().ok()?)
}
