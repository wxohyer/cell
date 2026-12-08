//! 时间选择器控件门面：定义 TimeValue、事件与 TimePicker 主结构，并拆分配置 API、布局交互、Widget 实现与弹层样式子模块。

//! 单时间字段。TextInput 拥有文本编辑／IME／剪贴板状态；
//! 此组合控件只拥有已提交时间、可取消草稿和现有 Scene 弹层。
use crate::widgets::widget::WidgetExt;
mod format;
mod rules;
pub use super::text_input::{
    TextInputSize as TimePickerSize, TextInputStatus as TimePickerStatus,
    TextInputVariant as TimePickerVariant,
};
use super::{
    TextInput, TextInputStyle, UiAction, UiActionKind, UiActionValue,
    widget::{
        EventContext, EventState, PointerEventKind, SemanticsRole, UiEvent, UiEventKind,
        UiEventPhase, UiKey, Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};
use chrono::Timelike;
use format::TimeFormat;
use math::{Color32, CornerRadii, Rect, Vec2};
pub use rules::TimePickerDisabledRules;
use uuid::Uuid;

/// 不包含日期的本地时钟值，与显示格式无关。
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
    /// 仅接受小时 0..24、分钟和秒 0..60；越界返回 None，不归一或进位。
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
    /// 严格解析 `H:mm[:ss]` 或 `h:mm[:ss] am|pm`，分量须为一至两位 ASCII 数字。
    /// 拒绝只有小时、符号、额外分段和尾随文本。
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > 64 {
            return None;
        }
        let text = text.trim();
        let (body, period) = if text.len() >= 2 {
            let tail = text.get(text.len() - 2..)?;
            if tail.eq_ignore_ascii_case("am") || tail.eq_ignore_ascii_case("pm") {
                (
                    text.get(..text.len() - 2)?.trim_end(),
                    Some(tail.eq_ignore_ascii_case("pm")),
                )
            } else {
                (text, None)
            }
        } else {
            (text, None)
        };
        let mut nums = body.split(':');
        fn number(s: &str) -> Option<u8> {
            if s.is_empty() || s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                s.parse().ok()
            }
        }
        let mut h = number(nums.next()?)?;
        let m = number(nums.next()?)?;
        let s = match nums.next() {
            Some(s) => number(s)?,
            None => 0,
        };
        if nums.next().is_some() {
            return None;
        }
        if let Some(pm) = period {
            if !(1..=12).contains(&h) {
                return None;
            }
            h = h % 12 + if pm { 12 } else { 0 };
        }
        Self::from_hms(h, m, s)
    }
    /// 将时间输出为固定完整 HH:mm:ss 文本。
    pub fn canonical_string(self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
    /// 读取一次本地时钟并保留时分秒，不带日期或时区身份。
    pub fn now_local() -> Self {
        let now = chrono::Local::now();
        Self {
            hour: now.hour() as u8,
            minute: now.minute() as u8,
            second: now.second() as u8,
        }
    }
}
/// 时间字段一次交互的开关、确认值或清空结果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimePickerEvent {
    #[default]
    None,
    Opened,
    Closed,
    Changed(TimeValue),
    Cleared,
}
/// 弹层相对字段的期望对齐方向，实际位置由可用视口约束。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimePickerPlacement {
    #[default]
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}
/// 时间面板的逻辑列身份，映射到独立的列滚动槽。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimeColumn {
    Hour,
    Minute,
    Second,
    Meridiem,
}
impl TimeColumn {
    fn slot(self) -> usize {
        match self {
            Self::Hour => 0,
            Self::Minute => 1,
            Self::Second => 2,
            Self::Meridiem => 3,
        }
    }
}
/// 时间面板中的候选单元，由逻辑列与该列数值共同标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TimeItem {
    column: TimeColumn,
    value: u8,
}
/// 本次指针按下锚定的时间候选或底部动作，用于对应释放确认。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PressTarget {
    Item(TimeItem),
    Now,
    Confirm,
}

/// 组合真实 TextInput 的时间选择器；拥有已提交时间、可取消草稿、候选列与弹层状态，文本编辑由子输入框负责。
#[derive(Clone, Debug)]
pub struct TimePicker {
    id: WidgetId,
    input: TextInput,
    style: TimePickerStyle,
    theme: Theme,
    value: Option<TimeValue>,
    draft: TimeValue,
    format: String,
    parsed_format: TimeFormat,
    explicit_format: bool,
    placeholder: String,
    hour_step: u8,
    minute_step: u8,
    second_step: u8,
    use12_hours: bool,
    allow_clear: bool,
    show_now: bool,
    need_confirm: bool,
    change_on_scroll: bool,
    hide_disabled_options: bool,
    rules: TimePickerDisabledRules,
    placement: TimePickerPlacement,
    size: TimePickerSize,
    variant: TimePickerVariant,
    status: TimePickerStatus,
    open: bool,
    popup_bounds: Rect,
    available_bounds: Option<Rect>,
    hovered: Option<TimeItem>,
    pressed: Option<PressTarget>,
    scroll: [f32; 4],
    active_column: usize,
    panel_navigation: bool,
    text_dirty: bool,
    text_error: bool,
    child_clear_down: bool,
    blur_had_composition: bool,
    enter_pressed: bool,
    pointer_down: bool,
    legacy_input_pointer: bool,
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

mod picker_api;
mod picker_layout;
mod style_and_popup;
mod widget_impl;

pub use style_and_popup::TimePickerStyle;
pub(crate) use style_and_popup::render_time_picker_popup;
use style_and_popup::{draw_centered, rect_contains, zero_rect};

#[cfg(test)]
mod tests;
