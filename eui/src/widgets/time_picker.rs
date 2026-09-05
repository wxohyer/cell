//! 时间选择框：输入框与时分秒浮层面板。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;
use web_time::{SystemTime, UNIX_EPOCH};

use super::{
    UiAction, UiActionKind, UiActionValue,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 无日期的时分秒值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TimeValue {
    hour: u8,
    minute: u8,
    second: u8,
}

impl TimeValue {
    pub const MIDNIGHT: Self = Self {
        hour: 0,
        minute: 0,
        second: 0,
    };

    pub fn from_hms(hour: u8, minute: u8, second: u8) -> Option<Self> {
        (hour < 24 && minute < 60 && second < 60).then_some(Self {
            hour,
            minute,
            second,
        })
    }

    pub const fn hour(self) -> u8 {
        self.hour
    }

    pub const fn minute(self) -> u8 {
        self.minute
    }

    pub const fn second(self) -> u8 {
        self.second
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.is_empty() {
            return None;
        }
        let mut suffix = None;
        let mut numbers = Vec::new();
        let mut current = String::new();
        for character in value.chars() {
            if character.is_ascii_digit() {
                current.push(character);
            } else if !current.is_empty() {
                numbers.push(current.parse::<u8>().ok()?);
                current.clear();
            }
            if character.is_ascii_alphabetic() {
                suffix.get_or_insert(String::new()).push(character);
            }
        }
        if !current.is_empty() {
            numbers.push(current.parse::<u8>().ok()?);
        }
        let mut hour = *numbers.first()?;
        let minute = *numbers.get(1).unwrap_or(&0);
        let second = *numbers.get(2).unwrap_or(&0);
        if let Some(suffix) = suffix {
            let suffix = suffix.to_ascii_lowercase();
            if suffix == "pm" {
                if hour < 12 {
                    hour = hour.saturating_add(12);
                }
            } else if suffix == "am" {
                if hour == 12 {
                    hour = 0;
                }
            } else {
                return None;
            }
        }
        Self::from_hms(hour, minute, second)
    }

    fn now_utc() -> Self {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            % 86_400;
        Self::from_hms(
            (seconds / 3_600) as u8,
            ((seconds % 3_600) / 60) as u8,
            (seconds % 60) as u8,
        )
        .unwrap_or(Self::MIDNIGHT)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TimePickerEvent {
    #[default]
    None,
    Opened,
    Closed,
    Changed(TimeValue),
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimeColumn {
    Hour,
    Minute,
    Second,
    Meridiem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TimeItem {
    column: TimeColumn,
    value: u8,
}

#[derive(Clone, Debug)]
pub struct TimePicker {
    id: WidgetId,
    bounds: Rect,
    popup_bounds: Rect,
    available_bounds: Option<Rect>,
    field_bounds: Rect,
    clear_bounds: Rect,
    confirm_bounds: Rect,
    style: TimePickerStyle,
    value: Option<TimeValue>,
    draft: TimeValue,
    format: String,
    placeholder: String,
    hour_step: u8,
    minute_step: u8,
    second_step: u8,
    use12_hours: bool,
    allow_clear: bool,
    show_now: bool,
    need_confirm: bool,
    enabled: bool,
    open: bool,
    hovered: Option<TimeItem>,
    pointer_down: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for TimePicker {
    fn default() -> Self {
        Self::new()
    }
}

impl TimePicker {
    pub fn new() -> Self {
        Self::themed(TimePickerStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(style: TimePickerStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: TimePickerStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            popup_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            available_bounds: None,
            field_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            clear_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            confirm_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            value: None,
            draft: TimeValue::MIDNIGHT,
            format: "HH:mm:ss".to_string(),
            placeholder: "请选择时间".to_string(),
            hour_step: 1,
            minute_step: 1,
            second_step: 1,
            use12_hours: false,
            allow_clear: true,
            show_now: false,
            need_confirm: false,
            enabled: true,
            open: false,
            hovered: None,
            pointer_down: false,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn value(&self) -> Option<TimeValue> {
        self.value
    }

    pub fn set_value(&mut self, value: Option<TimeValue>) {
        if self.value != value {
            self.value = value;
            self.draft = value.unwrap_or(TimeValue::MIDNIGHT);
            self.dirty = true;
        }
    }

    pub fn set_format(&mut self, format: impl Into<String>) {
        let format = format.into();
        if !format.trim().is_empty() && self.format != format {
            self.format = format;
            self.dirty = true;
            self.update_popup_bounds();
        }
    }

    pub fn format(&self) -> &str {
        &self.format
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            self.dirty = true;
        }
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    pub fn set_hour_step(&mut self, step: u8) {
        if (1..=24).contains(&step) && self.hour_step != step {
            self.hour_step = step;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn set_minute_step(&mut self, step: u8) {
        if (1..=60).contains(&step) && self.minute_step != step {
            self.minute_step = step;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn set_second_step(&mut self, step: u8) {
        if (1..=60).contains(&step) && self.second_step != step {
            self.second_step = step;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn hour_step(&self) -> u8 {
        self.hour_step
    }

    pub fn minute_step(&self) -> u8 {
        self.minute_step
    }

    pub fn second_step(&self) -> u8 {
        self.second_step
    }

    pub fn set_use12_hours(&mut self, value: bool) {
        if self.use12_hours != value {
            self.use12_hours = value;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn use12_hours(&self) -> bool {
        self.use12_hours
    }

    pub fn set_allow_clear(&mut self, value: bool) {
        if self.allow_clear != value {
            self.allow_clear = value;
            self.dirty = true;
        }
    }

    pub fn allow_clear(&self) -> bool {
        self.allow_clear
    }

    pub fn set_show_now(&mut self, value: bool) {
        if self.show_now != value {
            self.show_now = value;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn show_now(&self) -> bool {
        self.show_now
    }

    pub fn set_need_confirm(&mut self, value: bool) {
        if self.need_confirm != value {
            self.need_confirm = value;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn need_confirm(&self) -> bool {
        self.need_confirm
    }

    pub fn set_enabled(&mut self, value: bool) {
        if self.enabled != value {
            self.enabled = value;
            if !value {
                self.open = false;
                self.hovered = None;
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            if open {
                self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
            }
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &TimePickerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TimePickerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn popup_bounds(&self) -> Option<Rect> {
        self.open.then_some(self.popup_bounds)
    }

    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
        }
    }

    fn visible_columns(&self) -> Vec<TimeColumn> {
        let mut columns = vec![TimeColumn::Hour, TimeColumn::Minute];
        if self.format.contains('s') {
            columns.push(TimeColumn::Second);
        }
        if self.is_12_hour_format() {
            columns.push(TimeColumn::Meridiem);
        }
        columns
    }

    fn is_12_hour_format(&self) -> bool {
        self.use12_hours
            || self.format.contains('h')
            || self.format.contains('A')
            || self.format.contains('a')
    }

    fn values_for(&self, column: TimeColumn) -> Vec<u8> {
        match column {
            TimeColumn::Hour if self.is_12_hour_format() => (1..=12)
                .step_by(self.hour_step as usize)
                .map(|value| value as u8)
                .collect(),
            TimeColumn::Hour => (0..24)
                .step_by(self.hour_step as usize)
                .map(|value| value as u8)
                .collect(),
            TimeColumn::Minute => (0..60)
                .step_by(self.minute_step as usize)
                .map(|value| value as u8)
                .collect(),
            TimeColumn::Second => (0..60)
                .step_by(self.second_step as usize)
                .map(|value| value as u8)
                .collect(),
            TimeColumn::Meridiem => vec![0, 1],
        }
    }

    fn selected_item_value(&self, column: TimeColumn) -> u8 {
        match column {
            TimeColumn::Hour if self.is_12_hour_format() => {
                let hour = self.draft.hour % 12;
                if hour == 0 { 12 } else { hour }
            }
            TimeColumn::Hour => self.draft.hour,
            TimeColumn::Minute => self.draft.minute,
            TimeColumn::Second => self.draft.second,
            TimeColumn::Meridiem => u8::from(self.draft.hour >= 12),
        }
    }

    fn update_popup_bounds(&mut self) {
        if !self.open {
            self.popup_bounds = Rect::from_min_max(self.bounds.max, self.bounds.max);
            self.confirm_bounds = self.popup_bounds;
            return;
        }
        let columns = self.visible_columns().len() as f32;
        let footer = if self.show_now || self.need_confirm {
            self.style.footer_height
        } else {
            0.0
        };
        let width = self.style.popup_padding.x * 2.0 + columns * self.style.column_width;
        let height = self.style.popup_padding.y * 2.0
            + self.style.row_height * self.style.visible_rows as f32
            + footer;
        let width = width.max(self.bounds.width());
        let mut min = Vec2::new(self.bounds.min.x, self.bounds.max.y + self.style.popup_gap);
        if let Some(viewport) = self.available_bounds {
            if min.y + height > viewport.max.y
                && self.bounds.min.y - self.style.popup_gap - height >= viewport.min.y
            {
                min.y = self.bounds.min.y - self.style.popup_gap - height;
            }
            min.x = min
                .x
                .clamp(viewport.min.x, (viewport.max.x - width).max(viewport.min.x));
        }
        self.popup_bounds = Rect::from_min_max(min, min + Vec2::new(width, height));
        self.confirm_bounds = Rect::from_min_max(
            Vec2::new(
                self.popup_bounds.max.x - self.style.confirm_width - self.style.popup_padding.x,
                self.popup_bounds.max.y - self.style.footer_height + 4.0,
            ),
            Vec2::new(
                self.popup_bounds.max.x - self.style.popup_padding.x,
                self.popup_bounds.max.y - 4.0,
            ),
        );
    }

    fn column_rect(&self, index: usize) -> Rect {
        let x = self.popup_bounds.min.x
            + self.style.popup_padding.x
            + index as f32 * self.style.column_width;
        Rect::from_min_max(
            Vec2::new(x, self.popup_bounds.min.y + self.style.popup_padding.y),
            Vec2::new(
                x + self.style.column_width,
                self.popup_bounds.max.y
                    - self.style.popup_padding.y
                    - if self.show_now || self.need_confirm {
                        self.style.footer_height
                    } else {
                        0.0
                    },
            ),
        )
    }

    fn visible_item(&self, column: TimeColumn, index: usize) -> Option<u8> {
        let values = self.values_for(column);
        let selected = self.selected_item_value(column);
        let selected_index = values
            .iter()
            .position(|value| *value == selected)
            .unwrap_or(0);
        let half = self.style.visible_rows / 2;
        let start = selected_index
            .saturating_sub(half)
            .min(values.len().saturating_sub(self.style.visible_rows));
        values.get(start + index).copied()
    }

    fn hit_test_item(&self, position: Vec2) -> Option<TimeItem> {
        if !rect_contains(self.popup_bounds, position) {
            return None;
        }
        let columns = self.visible_columns();
        for (index, column) in columns.iter().copied().enumerate() {
            let rect = self.column_rect(index);
            if !rect_contains(rect, position) {
                continue;
            }
            let row = ((position.y - rect.min.y) / self.style.row_height).floor() as usize;
            if row < self.style.visible_rows {
                return self
                    .visible_item(column, row)
                    .map(|value| TimeItem { column, value });
            }
        }
        None
    }

    fn set_draft_item(&mut self, item: TimeItem) {
        let mut value = self.draft;
        match item.column {
            TimeColumn::Hour if self.is_12_hour_format() => {
                let pm = value.hour >= 12;
                value.hour = if item.value == 12 { 0 } else { item.value };
                if pm {
                    value.hour = value.hour.saturating_add(12);
                }
            }
            TimeColumn::Hour => value.hour = item.value,
            TimeColumn::Minute => value.minute = item.value,
            TimeColumn::Second => value.second = item.value,
            TimeColumn::Meridiem => {
                let hour = value.hour % 12;
                value.hour = if item.value == 1 {
                    hour.saturating_add(12)
                } else {
                    hour
                };
            }
        }
        if self.draft != value {
            self.draft = value;
            self.dirty = true;
        }
    }

    fn commit_draft(&mut self) -> Option<TimePickerEvent> {
        let value = Some(self.draft);
        if self.value != value {
            self.value = value;
            self.dirty = true;
            Some(TimePickerEvent::Changed(self.draft))
        } else {
            None
        }
    }

    fn format_value(&self, value: TimeValue) -> String {
        let mut result = String::new();
        let chars: Vec<char> = self.format.chars().collect();
        let mut index = 0;
        while index < chars.len() {
            let remaining = &chars[index..];
            if remaining.starts_with(&['H', 'H']) {
                result.push_str(&format!("{:02}", value.hour));
                index += 2;
            } else if remaining.starts_with(&['h', 'h']) {
                let hour = match value.hour % 12 {
                    0 => 12,
                    hour => hour,
                };
                result.push_str(&format!("{hour:02}"));
                index += 2;
            } else if remaining[0] == 'H' || remaining[0] == 'h' {
                let hour = if remaining[0] == 'h' {
                    match value.hour % 12 {
                        0 => 12,
                        hour => hour,
                    }
                } else {
                    value.hour
                };
                result.push_str(&hour.to_string());
                index += 1;
            } else if remaining.starts_with(&['m', 'm']) {
                result.push_str(&format!("{:02}", value.minute));
                index += 2;
            } else if remaining[0] == 'm' {
                result.push_str(&value.minute.to_string());
                index += 1;
            } else if remaining.starts_with(&['s', 's']) {
                result.push_str(&format!("{:02}", value.second));
                index += 2;
            } else if remaining[0] == 's' {
                result.push_str(&value.second.to_string());
                index += 1;
            } else if remaining[0] == 'A' {
                result.push_str(if value.hour >= 12 { "PM" } else { "AM" });
                index += 1;
            } else if remaining[0] == 'a' {
                result.push_str(if value.hour >= 12 { "pm" } else { "am" });
                index += 1;
            } else {
                result.push(remaining[0]);
                index += 1;
            }
        }
        result
    }

    pub(crate) fn format_value_for_binding(&self, value: TimeValue) -> String {
        self.format_value(value)
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> TimePickerEvent {
        if !self.enabled {
            return TimePickerEvent::None;
        }
        if interaction.activate && interaction.focus && !self.open {
            self.open = true;
            self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
            self.update_popup_bounds();
            self.dirty = true;
            return TimePickerEvent::Opened;
        }

        let Some(pointer) = interaction.pointer else {
            self.pointer_down = false;
            self.hovered = None;
            return TimePickerEvent::None;
        };
        let just_pressed = pointer.pressed && !self.pointer_down;
        let just_released = pointer.released;
        self.pointer_down = pointer.pressed;
        let in_field = rect_contains(self.field_bounds, pointer.position);
        let in_clear = self.allow_clear
            && self.value.is_some()
            && rect_contains(self.clear_bounds, pointer.position);

        if just_pressed {
            if in_field {
                if in_clear {
                    self.value = None;
                    self.draft = TimeValue::MIDNIGHT;
                    self.open = false;
                    self.update_popup_bounds();
                    self.dirty = true;
                    return TimePickerEvent::Cleared;
                }
                self.open = !self.open;
                if self.open {
                    self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
                }
                self.update_popup_bounds();
                self.hovered = None;
                self.dirty = true;
                return if self.open {
                    TimePickerEvent::Opened
                } else {
                    TimePickerEvent::Closed
                };
            }
            if self.open && self.show_now && rect_contains(self.now_bounds(), pointer.position) {
                self.draft = TimeValue::now_utc();
                self.dirty = true;
                if !self.need_confirm {
                    let event = self.commit_draft();
                    self.open = false;
                    self.update_popup_bounds();
                    return event.unwrap_or(TimePickerEvent::Closed);
                }
            } else if self.open
                && self.need_confirm
                && rect_contains(self.confirm_bounds, pointer.position)
            {
                let event = self.commit_draft();
                self.open = false;
                self.update_popup_bounds();
                self.dirty = true;
                return event.unwrap_or(TimePickerEvent::Closed);
            } else if self.open && !rect_contains(self.popup_bounds, pointer.position) {
                self.open = false;
                self.update_popup_bounds();
                self.hovered = None;
                self.dirty = true;
                return TimePickerEvent::Closed;
            }
        }

        if self.open {
            self.hovered = self.hit_test_item(pointer.position);
            if just_released && let Some(item) = self.hovered {
                self.set_draft_item(item);
                if !self.need_confirm {
                    let event = self.commit_draft();
                    self.open = false;
                    self.update_popup_bounds();
                    self.hovered = None;
                    self.dirty = true;
                    return event.unwrap_or(TimePickerEvent::Closed);
                }
                return TimePickerEvent::None;
            }
        }
        TimePickerEvent::None
    }

    fn now_bounds(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(
                self.popup_bounds.min.x + self.style.popup_padding.x,
                self.popup_bounds.max.y - self.style.footer_height + 4.0,
            ),
            Vec2::new(
                self.popup_bounds.min.x + self.style.popup_padding.x + self.style.confirm_width,
                self.popup_bounds.max.y - 4.0,
            ),
        )
    }
}

impl Widget for TimePicker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = TimePicker::update_interaction(self, interaction);
        let action = match event {
            TimePickerEvent::None => return WidgetUpdate::default(),
            TimePickerEvent::Opened => UiAction::new(self.id, UiActionKind::Opened),
            TimePickerEvent::Closed => UiAction::new(self.id, UiActionKind::Closed),
            TimePickerEvent::Cleared => UiAction::new(self.id, UiActionKind::Cleared),
            TimePickerEvent::Changed(value) => UiAction::new(self.id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Time {
                    hour: value.hour(),
                    minute: value.minute(),
                    second: value.second(),
                }),
        };
        WidgetUpdate::default().with_action(action)
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: Some(self.placeholder.clone()),
            value: self.value.map(|value| self.format_value(value)),
            expanded: Some(self.open),
            ..WidgetSemantics::default()
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        self.field_bounds = Rect::from_min_max(origin, origin + size);
        self.bounds = self.field_bounds;
        let clear_width = if self.allow_clear { 26.0 } else { 0.0 };
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.max.x - clear_width,
                self.field_bounds.min.y,
            ),
            self.field_bounds.max,
        );
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let text = self
            .value
            .map(|value| self.format_value(value))
            .unwrap_or_else(|| self.placeholder.clone());
        let text_color = if self.value.is_some() {
            self.style.text_color
        } else {
            self.style.placeholder_color
        };
        renderer.draw_rounded_rect(
            self.field_bounds,
            self.style.corner_radii,
            Some(if self.enabled {
                self.style.background
            } else {
                self.style.disabled_background
            }),
            Some(StrokeStyle::new(
                if self.open {
                    self.style.focus_border_color
                } else {
                    self.style.border_color
                },
                self.style.border_width,
            )),
        );
        let text_size = estimate_text_size(&text, self.style.font_size);
        renderer.draw_text(
            Vec2::new(
                self.field_bounds.min.x + self.style.padding.x,
                self.field_bounds.min.y + (self.field_bounds.height() - text_size.y) * 0.5,
            ),
            &text,
            text_color,
            self.style.font_size,
            None,
        );
        if self.allow_clear && self.value.is_some() {
            let clear = "×";
            let size = estimate_text_size(clear, self.style.font_size);
            renderer.draw_text(
                Vec2::new(
                    self.clear_bounds.min.x + (self.clear_bounds.width() - size.x) * 0.5,
                    self.clear_bounds.min.y + (self.clear_bounds.height() - size.y) * 0.5,
                ),
                clear,
                self.style.clear_color,
                self.style.font_size,
                None,
            );
        }
        let arrow = if self.open { "⌃" } else { "⌄" };
        let arrow_size = estimate_text_size(arrow, self.style.font_size);
        renderer.draw_text(
            Vec2::new(
                self.field_bounds.max.x - self.style.padding.x - arrow_size.x,
                self.field_bounds.min.y + (self.field_bounds.height() - arrow_size.y) * 0.5,
            ),
            arrow,
            self.style.icon_color,
            self.style.font_size,
            None,
        );
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::TimePicker,
                bounds,
            )
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        self.set_open(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed)))
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        render_time_picker_popup(self, renderer);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn invalidation(&self) -> super::widget::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            super::widget::WidgetInvalidation::Paint
        } else {
            super::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(TimePickerStyle::from_theme(theme));
        }
    }
}

pub(crate) fn render_time_picker_popup(picker: &TimePicker, renderer: &mut Renderer) {
    if !picker.open {
        return;
    }
    renderer.draw_rounded_rect(
        picker.popup_bounds,
        picker.style.popup_corner_radii,
        Some(picker.style.popup_background),
        Some(StrokeStyle::new(
            picker.style.popup_border_color,
            picker.style.border_width,
        )),
    );
    for (index, column) in picker.visible_columns().iter().copied().enumerate() {
        let rect = picker.column_rect(index);
        for row in 0..picker.style.visible_rows {
            let Some(value) = picker.visible_item(column, row) else {
                continue;
            };
            let row_rect = Rect::from_min_max(
                Vec2::new(
                    rect.min.x,
                    rect.min.y + row as f32 * picker.style.row_height,
                ),
                Vec2::new(
                    rect.max.x,
                    rect.min.y + (row + 1) as f32 * picker.style.row_height,
                ),
            );
            let item = TimeItem { column, value };
            let selected = value == picker.selected_item_value(column);
            let fill = if picker.hovered == Some(item) {
                picker.style.item_hover_background
            } else if selected {
                picker.style.item_selected_background
            } else {
                picker.style.popup_background
            };
            renderer.draw_rect(row_rect, Some(fill), None);
            let label = match column {
                TimeColumn::Hour | TimeColumn::Minute | TimeColumn::Second => {
                    format!("{value:02}")
                }
                TimeColumn::Meridiem => {
                    if value == 1 {
                        "PM".to_string()
                    } else {
                        "AM".to_string()
                    }
                }
            };
            let size = estimate_text_size(&label, picker.style.font_size);
            renderer.draw_text(
                Vec2::new(
                    row_rect.min.x + (row_rect.width() - size.x) * 0.5,
                    row_rect.min.y + (row_rect.height() - size.y) * 0.5,
                ),
                &label,
                picker.style.text_color,
                picker.style.font_size,
                None,
            );
        }
    }
    if picker.show_now || picker.need_confirm {
        if picker.show_now {
            let size = estimate_text_size("此刻", picker.style.footer_font_size);
            let rect = picker.now_bounds();
            renderer.draw_text(
                Vec2::new(rect.min.x, rect.min.y + (rect.height() - size.y) * 0.5),
                "此刻",
                picker.style.accent_color,
                picker.style.footer_font_size,
                None,
            );
        }
        if picker.need_confirm {
            let size = estimate_text_size("确定", picker.style.footer_font_size);
            renderer.draw_rounded_rect(
                picker.confirm_bounds,
                CornerRadii::same(4.0),
                Some(picker.style.accent_color),
                None,
            );
            renderer.draw_text(
                Vec2::new(
                    picker.confirm_bounds.min.x + (picker.confirm_bounds.width() - size.x) * 0.5,
                    picker.confirm_bounds.min.y + (picker.confirm_bounds.height() - size.y) * 0.5,
                ),
                "确定",
                picker.style.confirm_text_color,
                picker.style.footer_font_size,
                None,
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimePickerStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub background: Color32,
    pub disabled_background: Color32,
    pub border_color: Color32,
    pub focus_border_color: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub icon_color: Color32,
    pub clear_color: Color32,
    pub popup_background: Color32,
    pub popup_border_color: Color32,
    pub popup_corner_radii: CornerRadii,
    pub popup_padding: Vec2,
    pub popup_gap: f32,
    pub column_width: f32,
    pub row_height: f32,
    pub visible_rows: usize,
    pub item_hover_background: Color32,
    pub item_selected_background: Color32,
    pub footer_height: f32,
    pub confirm_width: f32,
    pub footer_font_size: f32,
    pub accent_color: Color32,
    pub confirm_text_color: Color32,
}

impl TimePickerStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            size: Vec2::new(190.0, metrics.control_height),
            padding: Vec2::new(12.0, 0.0),
            font_size: theme.typography.text.font_size,
            text_color: palette.text,
            placeholder_color: palette.muted,
            background: palette.field,
            disabled_background: palette.surface,
            border_color: palette.border,
            focus_border_color: palette.accent,
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            icon_color: palette.muted,
            clear_color: palette.muted,
            popup_background: palette.elevated,
            popup_border_color: palette.border,
            popup_corner_radii: CornerRadii::same(metrics.overlay_corner_radius),
            popup_padding: Vec2::new(8.0, 8.0),
            popup_gap: 6.0,
            column_width: 52.0,
            row_height: 28.0,
            visible_rows: 7,
            item_hover_background: palette.surface,
            item_selected_background: palette.accent,
            footer_height: 36.0,
            confirm_width: 48.0,
            footer_font_size: 13.0,
            accent_color: palette.accent,
            confirm_text_color: palette.surface,
        }
    }
}

impl Default for TimePickerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl TimePicker {
    fn apply_resolved_style(&mut self, style: TimePickerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: TimePickerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TimePickerStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.popup_corner_radii == other.popup_corner_radii
            && self.popup_padding == other.popup_padding
            && self.popup_gap == other.popup_gap
            && self.column_width == other.column_width
            && self.row_height == other.row_height
            && self.visible_rows == other.visible_rows
            && self.footer_height == other.footer_height
            && self.confirm_width == other.confirm_width
            && self.footer_font_size == other.footer_font_size
    }
}

impl TimePicker {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{EventState, PointerState};
    use crate::widgets::{Panel, UiInput, UiScene};

    #[test]
    fn parses_and_formats_24_hour_values() {
        let mut picker = TimePicker::new();
        picker.set_value(Some(TimeValue::from_hms(13, 30, 56).unwrap()));
        assert_eq!(picker.format_value(picker.value().unwrap()), "13:30:56");
        assert_eq!(TimeValue::parse("13:30:56"), picker.value());
    }

    #[test]
    fn parses_12_hour_suffix() {
        assert_eq!(TimeValue::parse("12:05 AM"), TimeValue::from_hms(0, 5, 0));
        assert_eq!(
            TimeValue::parse("1:05:09 pm"),
            TimeValue::from_hms(13, 5, 9)
        );
    }

    #[test]
    fn selecting_a_minute_emits_changed_and_closes() {
        let mut picker = TimePicker::new();
        picker.layout(Vec2::ZERO, Vec2::new(220.0, 40.0));
        let press = EventState {
            pointer: Some(PointerState {
                position: Vec2::new(10.0, 10.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        };
        assert_eq!(picker.update_interaction(press), TimePickerEvent::Opened);
        let popup_minute_x = picker.popup_bounds.min.x + picker.style.popup_padding.x + 52.0 + 12.0;
        let popup_minute_y =
            picker.popup_bounds.min.y + picker.style.popup_padding.y + 3.0 * 28.0 + 12.0;
        let release = EventState {
            pointer: Some(PointerState {
                position: Vec2::new(popup_minute_x, popup_minute_y),
                pressed: false,
                released: true,
            }),
            ..Default::default()
        };
        assert!(matches!(
            picker.update_interaction(release),
            TimePickerEvent::Changed(_)
        ));
        assert!(!picker.is_open());
    }

    #[test]
    fn popup_stays_inside_available_bounds_near_right_edge() {
        let mut picker = TimePicker::new();
        picker.layout(Vec2::new(760.0, 40.0), Vec2::new(190.0, 36.0));
        picker.set_open(true);
        picker.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(900.0, 600.0)));

        let popup = picker.popup_bounds().unwrap();
        assert!(popup.max.x <= 900.0);
        assert!(popup.min.x < picker.field_bounds.min.x);
    }

    #[test]
    fn scene_dispatches_pointer_to_time_picker() {
        let picker = TimePicker::new();
        let picker_id = picker.id();
        let mut root = Panel::new();
        root.push(picker);
        let mut scene = UiScene::new(root);
        let frame = scene.update(
            Vec2::new(300.0, 200.0),
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(20.0, 20.0),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(
            frame.actions,
            vec![UiAction::new(picker_id, UiActionKind::Opened)]
        );
    }

    #[test]
    fn managed_time_picker_follows_runtime_theme_and_keeps_popup_out_of_flow_bounds() {
        let mut picker = TimePicker::new();
        picker.layout(Vec2::ZERO, Vec2::new(220.0, 40.0));
        picker.set_open(true);
        assert_eq!(picker.bounds().height(), picker.style().size.y);

        picker.apply_theme(&Theme::light());
        assert_eq!(picker.style().background, Theme::light().palette.field);
        assert_eq!(picker.invalidation(), crate::WidgetInvalidation::Paint);
    }
}
