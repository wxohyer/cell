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
impl TimePicker {
    /// 创建默认主题管理的空时间字段，默认需要确认且使用 HH:mm:ss 格式。
    pub fn new() -> Self {
        Self::themed(TimePickerStyle::default(), true)
    }
    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(style: TimePickerStyle) -> Self {
        Self::themed(style, false)
    }
    fn themed(style: TimePickerStyle, theme_managed: bool) -> Self {
        let mut input = TextInput::with_style(style.input);
        input.set_submit_on_blur(false);
        input.set_max_length(Some(256));
        input.set_allow_clear(true);
        input.set_placeholder("请选择时间");
        input.set_suffix_icon(Some(crate::IconRef::from_static("cell/widgets/clock")));
        let mut result = Self {
            id: Uuid::new_v4(),
            input,
            style,
            theme: Theme::default(),
            value: None,
            draft: TimeValue::MIDNIGHT,
            format: "HH:mm:ss".into(),
            parsed_format: TimeFormat::parse("HH:mm:ss").expect("default format"),
            explicit_format: false,
            placeholder: "请选择时间".into(),
            hour_step: 1,
            minute_step: 1,
            second_step: 1,
            use12_hours: false,
            allow_clear: true,
            show_now: true,
            need_confirm: true,
            change_on_scroll: false,
            hide_disabled_options: false,
            rules: TimePickerDisabledRules::default(),
            placement: TimePickerPlacement::default(),
            size: TimePickerSize::default(),
            variant: TimePickerVariant::default(),
            status: TimePickerStatus::default(),
            open: false,
            popup_bounds: zero_rect(),
            available_bounds: None,
            hovered: None,
            pressed: None,
            scroll: [0.; 4],
            active_column: 0,
            panel_navigation: false,
            text_dirty: false,
            text_error: false,
            child_clear_down: false,
            blur_had_composition: false,
            enter_pressed: false,
            pointer_down: false,
            legacy_input_pointer: false,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        };
        result.sync_input_style();
        result
    }
    /// 返回实际文本输入子控件的稳定 Widget ID。
    pub fn input_id(&self) -> WidgetId {
        self.input.id()
    }
    /// 返回子输入框当前文本，可能包含尚未确认的用户草稿。
    pub fn text(&self) -> &str {
        self.input.text()
    }
    /// 返回已提交时间；未设置时为 None，不读取当前草稿。
    pub fn value(&self) -> Option<TimeValue> {
        self.value
    }
    /// 返回当前时间草稿，不表示已确认值。
    pub fn draft_value(&self) -> TimeValue {
        self.draft
    }
    /// 查询当前草稿解析或禁用规则是否产生错误展示。
    pub fn has_text_error(&self) -> bool {
        self.text_error
    }
    /// 按当前显示格式输出已提交时间；空值返回空字符串。
    pub fn formatted_value(&self) -> String {
        self.value.map(|v| self.format_value(v)).unwrap_or_default()
    }
    /// 输出已提交时间的规范 HH:mm:ss 文本；空值返回空字符串。
    pub fn canonical_value(&self) -> String {
        self.value
            .map(TimeValue::canonical_string)
            .unwrap_or_default()
    }
    /// 优先使用规范文本；旧显示字符串与编辑共用有界格式解析器。
    /// 宿主投影有意不受禁用规则限制。
    pub fn parse_value_with_format(text: &str, format: &str, base: TimeValue) -> Option<TimeValue> {
        TimeValue::parse(text).or_else(|| TimeFormat::parse(format).ok()?.parse_value(text, base))
    }
    /// 先按规范格式、再按当前显示格式解析绑定文本；缺失分量使用已提交值或午夜补齐，不应用用户禁用门禁。
    pub fn parse_value_for_binding(&self, text: &str) -> Option<TimeValue> {
        TimeValue::parse(text).or_else(|| {
            self.parsed_format
                .parse_value(text, self.value.unwrap_or(TimeValue::MIDNIGHT))
        })
    }
    pub(crate) fn format_value_for_binding(&self, value: TimeValue) -> String {
        value.canonical_string()
    }
    /// 静默投影宿主时间；实际变化退役文本及面板草稿、恢复显示并对齐列滚动，不产生 ValueChanged。
    pub fn set_value(&mut self, value: Option<TimeValue>) {
        if self.value == value {
            return;
        }
        self.value = value;
        self.draft = value.unwrap_or(TimeValue::MIDNIGHT);
        self.retire_draft();
        self.restore_text();
        self.align_scroll();
        self.dirty = true;
    }
    /// 只校验受支持的有界格式语法，不改控件状态；非法格式返回诊断。
    pub fn validate_format(value: &str) -> Result<(), String> {
        TimeFormat::parse(value).map(|_| ())
    }
    /// 先验证再应用格式，失败保留原配置；有效变更退役草稿、恢复已提交显示并重算弹层。
    pub fn try_set_format(&mut self, format: impl Into<String>) -> Result<(), String> {
        let format = format.into();
        let parsed = TimeFormat::parse(&format)?;
        self.explicit_format = true;
        if self.format != format {
            self.format = format;
            self.parsed_format = parsed;
            self.retire_draft();
            self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
            self.restore_text();
            self.align_scroll();
            self.update_popup_bounds();
            self.dirty = true;
        }
        Ok(())
    }
    /// 兼容的静默格式入口；无效格式被忽略，需要诊断时使用 try_set_format。
    pub fn set_format(&mut self, value: impl Into<String>) {
        let _ = self.try_set_format(value);
    }
    /// 返回当前时间显示格式。
    pub fn format(&self) -> &str {
        &self.format
    }
    /// 静默设置并同步真实 TextInput 的占位文案。
    pub fn set_placeholder(&mut self, value: impl Into<String>) {
        self.placeholder = value.into();
        self.input.set_placeholder(self.placeholder.clone());
    }
    /// 返回当前占位文案。
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }
    /// 仅接受 1..=24 的小时步长；有效变化刷新候选、列滚动和弹层，不改已提交值。
    pub fn set_hour_step(&mut self, step: u8) {
        if (1..=24).contains(&step) && step != self.hour_step {
            self.hour_step = step;
            self.options_changed();
        }
    }
    /// 仅接受 1..=60 的分钟步长；有效变化刷新候选、列滚动和弹层。
    pub fn set_minute_step(&mut self, step: u8) {
        if (1..=60).contains(&step) && step != self.minute_step {
            self.minute_step = step;
            self.options_changed();
        }
    }
    /// 仅接受 1..=60 的秒步长；有效变化刷新候选、列滚动和弹层。
    pub fn set_second_step(&mut self, step: u8) {
        if (1..=60).contains(&step) && step != self.second_step {
            self.second_step = step;
            self.options_changed();
        }
    }
    /// 返回小时候选步长。
    pub fn hour_step(&self) -> u8 {
        self.hour_step
    }
    /// 返回分钟候选步长。
    pub fn minute_step(&self) -> u8 {
        self.minute_step
    }
    /// 返回秒候选步长。
    pub fn second_step(&self) -> u8 {
        self.second_step
    }
    /// 切换十二小时候选；未显式指定格式时同时切换默认格式并退役草稿，已提交时间保持不变。
    pub fn set_use12_hours(&mut self, value: bool) {
        if self.use12_hours == value {
            return;
        }
        self.use12_hours = value;
        if !self.explicit_format {
            self.format = if value { "h:mm:ss a" } else { "HH:mm:ss" }.into();
            self.parsed_format = TimeFormat::parse(&self.format).expect("default format");
            self.retire_draft();
            self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
            self.restore_text();
        }
        self.options_changed();
    }
    /// 查询是否启用十二小时候选。
    pub fn use12_hours(&self) -> bool {
        self.use12_hours
    }
    /// 静默同步子输入框的清空入口，不立即清除时间。
    pub fn set_allow_clear(&mut self, value: bool) {
        self.allow_clear = value;
        self.input.set_allow_clear(value);
    }
    /// 查询是否提供清空入口。
    pub fn allow_clear(&self) -> bool {
        self.allow_clear
    }
    /// 切换现在按钮，变化重算弹层尺寸并请求 Paint。
    pub fn set_show_now(&mut self, value: bool) {
        if self.show_now != value {
            self.show_now = value;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }
    /// 查询是否显示现在按钮。
    pub fn show_now(&self) -> bool {
        self.show_now
    }
    /// 切换确认策略；变化取消当前草稿并重算弹层，不把草稿自动提交。
    pub fn set_need_confirm(&mut self, value: bool) {
        if self.need_confirm != value {
            self.need_confirm = value;
            self.cancel_session();
            self.update_popup_bounds();
            self.dirty = true;
        }
    }
    /// 查询候选变更是否需要显式确认。
    pub fn need_confirm(&self) -> bool {
        self.need_confirm
    }
    /// 配置滚动候选是否更新草稿，不直接改变已提交时间。
    pub fn set_change_on_scroll(&mut self, value: bool) {
        self.change_on_scroll = value;
    }
    /// 查询滚动候选的变更策略。
    pub fn change_on_scroll(&self) -> bool {
        self.change_on_scroll
    }
    /// 切换禁用候选是否隐藏，变化刷新候选与滚动位置。
    pub fn set_hide_disabled_options(&mut self, value: bool) {
        if self.hide_disabled_options != value {
            self.hide_disabled_options = value;
            self.options_changed();
        }
    }
    /// 查询是否隐藏禁用候选。
    pub fn hide_disabled_options(&self) -> bool {
        self.hide_disabled_options
    }
    /// 返回当前用户候选禁用规则。
    pub fn disabled_rules(&self) -> &TimePickerDisabledRules {
        &self.rules
    }
    /// 校验单列禁用值数量和上界，拒绝非法输入而不裁剪。
    pub fn validate_disabled_values(values: &[u8], limit: u8) -> Result<(), String> {
        TimePickerDisabledRules::validate_values(values, limit)
    }
    /// 先验证完整禁用规则，失败保留原规则；有效变化刷新候选，不清除宿主已提交值。
    pub fn try_set_disabled_rules(&mut self, rules: TimePickerDisabledRules) -> Result<(), String> {
        rules.validate()?;
        if rules != self.rules {
            self.rules = rules;
            self.options_changed();
        }
        Ok(())
    }
    /// 复制当前规则并替换禁用小时列表，经统一校验后应用；失败不改原规则。
    pub fn set_disabled_hours(&mut self, values: Vec<u8>) -> Result<(), String> {
        let mut rules = self.rules.clone();
        rules.hours = values;
        self.try_set_disabled_rules(rules)
    }
    /// 复制当前规则并替换禁用分钟列表，经统一校验后应用；失败不改原规则。
    pub fn set_disabled_minutes(&mut self, values: Vec<u8>) -> Result<(), String> {
        let mut rules = self.rules.clone();
        rules.minutes = values;
        self.try_set_disabled_rules(rules)
    }
    /// 复制当前规则并替换禁用秒列表，经统一校验后应用；失败不改原规则。
    pub fn set_disabled_seconds(&mut self, values: Vec<u8>) -> Result<(), String> {
        let mut rules = self.rules.clone();
        rules.seconds = values;
        self.try_set_disabled_rules(rules)
    }
    /// 静默设置弹层期望对齐方向，变化重算定位并请求 Paint。
    pub fn set_placement(&mut self, value: TimePickerPlacement) {
        if self.placement != value {
            self.placement = value;
            self.update_popup_bounds();
            self.dirty = true;
        }
    }
    /// 返回弹层期望对齐方向。
    pub fn placement(&self) -> TimePickerPlacement {
        self.placement
    }
    /// 仅切换真实 TextInput 的键入门禁；面板选择和组合控件清空能力沿原策略处理。
    pub fn set_input_read_only(&mut self, value: bool) {
        self.input.set_read_only(value);
    }
    /// 查询真实文本子输入框的只读门禁。
    pub fn input_read_only(&self) -> bool {
        self.input.is_read_only()
    }
    /// 静默设置子输入框前缀展示，不进入时间解析文本。
    pub fn set_prefix(&mut self, value: impl Into<String>) {
        self.input.set_prefix(value);
    }
    /// 返回可见前缀文本，不包含在编辑正文中。
    pub fn prefix(&self) -> Option<&str> {
        self.input.prefix()
    }
    /// 静默替换子输入框前缀图标，由子控件负责尺寸失效。
    pub fn set_prefix_icon(&mut self, value: Option<crate::IconRef>) {
        self.input.set_prefix_icon(value);
    }
    /// 返回前缀图标引用。
    pub fn prefix_icon(&self) -> Option<&crate::IconRef> {
        self.input.prefix_icon()
    }
    /// 静默替换子输入框后缀图标，由子控件负责尺寸失效。
    pub fn set_suffix_icon(&mut self, value: Option<crate::IconRef>) {
        self.input.set_suffix_icon(value);
    }
    /// 返回后缀图标引用。
    pub fn suffix_icon(&self) -> Option<&crate::IconRef> {
        self.input.suffix_icon()
    }
    pub fn size(&self) -> TimePickerSize {
        self.size
    }
    /// 返回当前展示形态。
    pub fn variant(&self) -> TimePickerVariant {
        self.variant
    }
    /// 返回宿主设置的校验展示状态。
    pub fn status(&self) -> TimePickerStatus {
        self.status
    }
    /// 应用尺寸预设的高度、字体、留边和圆角，并同步输入样式；变化请求 Layout。
    pub fn set_size(&mut self, value: TimePickerSize) {
        if self.size != value {
            self.size = value;
            let preset = TimePickerStyle::from_theme_with(&self.theme, self.size, self.variant);
            self.style.size.y = preset.size.y;
            self.style.font_size = preset.font_size;
            self.style.padding = preset.padding;
            self.style.corner_radii = preset.corner_radii;
            self.sync_input_style();
            self.layout_dirty = true;
        }
    }
    /// 静默切换输入框表面形态并同步子样式，变化请求 Paint。
    pub fn set_variant(&mut self, value: TimePickerVariant) {
        if self.variant != value {
            self.variant = value;
            self.sync_input_style();
            self.dirty = true;
        }
    }
    /// 静默设置宿主校验状态；当前时间草稿错误优先显示 Error。
    pub fn set_status(&mut self, value: TimePickerStatus) {
        self.status = value;
        self.sync_status();
    }
    /// 静默切换子输入框门禁；禁用时取消草稿并关闭弹层，已提交时间保持不变。
    pub fn set_enabled(&mut self, value: bool) {
        if self.input.is_enabled() != value {
            if !value {
                self.cancel_session();
                self.open = false;
            }
            self.input.set_enabled(value);
            self.dirty = true;
        }
    }
    /// 查询当前启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.input.is_enabled()
    }
    /// 查询当前打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// 静默开关弹层；禁用时不能打开，关闭时取消草稿并恢复已提交显示，不产生 Closed Action。
    pub fn set_open(&mut self, open: bool) {
        let open = open && self.is_enabled();
        if self.open == open {
            if !open {
                self.cancel_session();
                self.dirty = true;
            }
            return;
        }
        if open {
            if !self.text_dirty && !self.input.has_pending_composition() {
                self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
                self.retire_draft();
                self.restore_text();
            }
            self.pressed = None;
            self.hovered = None;
            self.panel_navigation = false;
            self.align_scroll();
            self.open = true;
        } else {
            self.open = false;
            self.cancel_session();
        }
        self.update_popup_bounds();
        self.dirty = true;
    }
    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &TimePickerStyle {
        &self.style
    }
    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut TimePickerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }
    /// 仅在弹层打开时返回已定位边界。
    pub fn popup_bounds(&self) -> Option<Rect> {
        self.open.then_some(self.popup_bounds)
    }
    /// 更新可用定位视口，变化重算弹层并请求 Paint。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
            self.dirty = true;
        }
    }
    /// 只按禁用规则检查用户候选，不改变时间或草稿。
    pub fn is_user_value_allowed(&self, value: TimeValue) -> bool {
        self.rules.allows(value)
    }
    /// 为采样的本地“现在”值提供可测试的准入入口。
    /// 确认时保留同一次采样，不在点击 OK 时重新读取时钟。
    pub fn select_now_value(&mut self, value: TimeValue) -> bool {
        if !self.is_enabled() || !self.is_user_value_allowed(value) {
            return false;
        }
        self.draft = value;
        self.text_dirty = false;
        self.text_error = false;
        self.input.set_text(self.format_value(value));
        self.sync_status();
        self.align_scroll();
        self.dirty = true;
        true
    }
    fn format_value(&self, value: TimeValue) -> String {
        self.parsed_format.format(value)
    }
    /// 清除面板按压、导航与文本错误，退役子文本会话并抑制一次随后的失焦提交；不改已提交时间。
    fn retire_draft(&mut self) {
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
    fn restore_text(&mut self) {
        let text = self.formatted_value();
        self.input.set_text_silent(text);
        self.text_dirty = false;
        self.text_error = false;
        self.sync_status();
    }
    /// 退役当前编辑草稿并从已提交值恢复时间和输入显示，不发出用户变更。
    fn cancel_session(&mut self) {
        self.retire_draft();
        self.draft = self.value.unwrap_or(TimeValue::MIDNIGHT);
        self.restore_text();
    }
    /// 候选配置变化后重验现有文本草稿、清除候选按压，并刷新列滚动与弹层几何。
    fn options_changed(&mut self) {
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
    fn sync_status(&mut self) {
        self.input.set_status(if self.text_error {
            TimePickerStatus::Error
        } else {
            self.status
        });
    }
    fn sync_input_style(&mut self) {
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
    fn visible_columns(&self) -> Vec<TimeColumn> {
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
    fn item_value(&self, column: TimeColumn) -> u8 {
        match column {
            TimeColumn::Hour if self.parsed_format.twelve() => {
                if self.draft.hour % 12 == 0 {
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
    fn candidate(&self, item: TimeItem) -> TimeValue {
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
    fn item_enabled(&self, item: TimeItem) -> bool {
        let v = self.candidate(item);
        match item.column {
            TimeColumn::Hour | TimeColumn::Meridiem => !self.rules.hour_disabled(v.hour),
            TimeColumn::Minute => !self.rules.minute_disabled(v.hour, v.minute),
            TimeColumn::Second => !self.rules.second_disabled(v.hour, v.minute, v.second),
        }
    }
    fn values_for(&self, column: TimeColumn) -> Vec<u8> {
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
    fn footer_height(&self) -> f32 {
        if self.need_confirm || self.show_now {
            self.style.footer_height
        } else {
            0.
        }
    }
    fn update_popup_bounds(&mut self) {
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
    fn column_rect(&self, index: usize) -> Rect {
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
    fn confirm_bounds(&self) -> Rect {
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
    fn now_bounds(&self) -> Rect {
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
    fn clamp_scroll(&mut self) {
        for (i, c) in self.visible_columns().into_iter().enumerate() {
            let max = (self.values_for(c).len() as f32 * self.style.row_height
                - self.column_rect(i).height())
            .max(0.);
            self.scroll[c.slot()] = self.scroll[c.slot()].clamp(0., max);
        }
    }
    fn align_scroll(&mut self) {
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
    fn hit_item(&self, position: Vec2) -> Option<TimeItem> {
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
    fn hit_press(&self, p: Vec2) -> Option<PressTarget> {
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
    fn sync_edited_text(&mut self) {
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
    fn parse_input(&self) -> Option<TimeValue> {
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
    fn changed_action(&self, value: TimeValue) -> UiAction {
        UiAction::new(self.id, UiActionKind::ValueChanged).with_value(UiActionValue::Time {
            hour: value.hour,
            minute: value.minute,
            second: value.second,
        })
    }
    fn clear_value(&mut self) -> WidgetUpdate {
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
    fn commit_current(&mut self) -> Option<WidgetUpdate> {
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
    fn close_with(&mut self, commit: bool) -> WidgetUpdate {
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
    fn activate_press(&mut self, target: PressTarget) -> WidgetUpdate {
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
    fn navigate(&mut self, delta: isize) -> WidgetUpdate {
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
    fn scroll_at(&mut self, p: Vec2, delta: Vec2) -> Option<WidgetUpdate> {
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
    fn interaction_update(&mut self, state: EventState) -> WidgetUpdate {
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

impl Widget for TimePicker {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.sync_input_style();
        self.input.layout(origin, max_size);
        self.update_popup_bounds();
        self.layout_dirty = false;
    }
    fn bounds(&self) -> Rect {
        self.input.bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.input);
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.input);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.input);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty || self.input.invalidation().needs_layout() {
            WidgetInvalidation::Layout
        } else if self.dirty || self.input.invalidation().needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.input.mark_clean();
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.apply_resolved_style(TimePickerStyle::from_theme_with(
                theme,
                self.size,
                self.variant,
            ));
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.is_enabled() {
            return;
        }
        let capture = ctx.phase() == UiEventPhase::Capture;
        let target = ctx.phase() == UiEventPhase::Target;
        let bubble = ctx.phase() == UiEventPhase::Bubble;
        // 只拦截显式面板导航与确认；普通光标移动、编辑、IME 和剪贴板
        // 继续沿真实 TextInput 路径处理。
        if capture {
            match &event.kind {
                UiEventKind::KeyState {
                    key: input::UiInputKey::Enter,
                    pressed: false,
                    ..
                } => {
                    self.enter_pressed = false;
                }
                UiEventKind::FocusNavigation(_) => {
                    ctx.apply_widget_update(self.close_with(!self.need_confirm));
                    ctx.request_paint();
                }
                UiEventKind::Key(key) => {
                    if key.key == UiKey::Escape
                        && (self.open || self.text_dirty || self.input.has_pending_composition())
                    {
                        ctx.apply_widget_update(self.close_with(false));
                        ctx.request_paint();
                        ctx.stop_propagation();
                        return;
                    }
                    if self.input.has_pending_composition() {
                        return;
                    }
                    match key.key {
                        UiKey::ArrowDown if !key.modifiers.command && !key.modifiers.control => {
                            let opened = !self.open;
                            if opened {
                                self.set_open(true);
                                ctx.emit_action(UiActionKind::Opened);
                            }
                            self.panel_navigation = true;
                            if !opened && !key.modifiers.alt {
                                ctx.apply_widget_update(self.navigate(1));
                            }
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::ArrowUp if self.open && self.panel_navigation => {
                            ctx.apply_widget_update(self.navigate(-1));
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::ArrowLeft | UiKey::ArrowRight
                            if self.open && self.panel_navigation =>
                        {
                            let count = self.visible_columns().len();
                            if count > 0 {
                                self.active_column = if key.key == UiKey::ArrowRight {
                                    (self.active_column + 1) % count
                                } else {
                                    (self.active_column + count - 1) % count
                                };
                            }
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::Enter => {
                            if !self.enter_pressed {
                                self.enter_pressed = true;
                                if let Some(mut out) = self.commit_current() {
                                    out.actions.extend(self.close_with(false).actions);
                                    ctx.apply_widget_update(out);
                                }
                                ctx.request_paint();
                            }
                            ctx.stop_propagation();
                        }
                        _ => {}
                    }
                }
                UiEventKind::Focus(focus) if focus.kind == super::widget::UiFocusEventKind::Out => {
                    self.blur_had_composition = self.input.has_pending_composition();
                }
                UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Down => {
                    self.panel_navigation = false;
                    let clear_down = self
                        .input
                        .composite_clear_bounds()
                        .is_some_and(|rect| rect_contains(rect, pointer.position));
                    if !self.open && !clear_down {
                        self.set_open(true);
                        ctx.emit_action(UiActionKind::Opened);
                    }
                    self.child_clear_down = clear_down;
                }
                _ => {}
            }
            return;
        }
        if !target && !bubble {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) if target => {
                self.hovered = self.hit_item(pointer.position);
                self.dirty = true;
                match pointer.kind {
                    PointerEventKind::Down => {
                        if rect_contains(self.input.bounds(), pointer.position) {
                            if self.open {
                                ctx.apply_widget_update(self.close_with(!self.need_confirm));
                            } else {
                                self.set_open(true);
                                ctx.emit_action(UiActionKind::Opened);
                            }
                            ctx.request_focus_for(self.input.id());
                        } else {
                            self.pressed = self.hit_press(pointer.position);
                            if self.pressed.is_some() {
                                ctx.capture_pointer();
                            }
                        }
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Up => {
                        let pressed = self.pressed.take();
                        ctx.release_pointer();
                        if let Some(pressed) =
                            pressed.filter(|v| Some(*v) == self.hit_press(pointer.position))
                        {
                            ctx.apply_widget_update(self.activate_press(pressed));
                        }
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Cancel => {
                        self.pressed = None;
                        self.child_clear_down = false;
                        self.hovered = None;
                        ctx.release_pointer();
                        ctx.request_paint();
                    }
                    _ => {
                        ctx.request_paint();
                    }
                }
            }
            UiEventKind::Pointer(pointer) if bubble => match pointer.kind {
                PointerEventKind::Down => {
                    if !self.open && !self.child_clear_down {
                        self.set_open(true);
                        ctx.emit_action(UiActionKind::Opened);
                    }
                    ctx.request_paint();
                }
                PointerEventKind::Up => {
                    if self.child_clear_down && self.input.text().is_empty() && self.allow_clear {
                        ctx.apply_widget_update(self.clear_value());
                        ctx.request_focus_for(self.input.id());
                        ctx.request_paint();
                    }
                    self.child_clear_down = false;
                }
                PointerEventKind::Cancel => {
                    self.child_clear_down = false;
                    self.pressed = None;
                }
                _ => {}
            },
            UiEventKind::Text(_) if bubble => {
                self.sync_edited_text();
                ctx.request_paint();
            }
            UiEventKind::Command(command)
                if bubble
                    && matches!(
                        command.command,
                        super::widget::UiCommand::Cut | super::widget::UiCommand::Paste
                    ) =>
            {
                self.sync_edited_text();
                ctx.request_paint();
            }
            UiEventKind::Key(key)
                if bubble && matches!(key.key, UiKey::Backspace | UiKey::Delete) =>
            {
                self.sync_edited_text();
                ctx.request_paint();
            }
            UiEventKind::Ime(_) if bubble => {
                self.panel_navigation = false;
            }
            UiEventKind::Focus(focus)
                if bubble && focus.kind == super::widget::UiFocusEventKind::Out =>
            {
                let commit = !self.need_confirm && !self.blur_had_composition;
                self.blur_had_composition = false;
                self.enter_pressed = false;
                let out = self.close_with(commit);
                ctx.apply_widget_update(out);
                ctx.request_paint();
            }
            UiEventKind::Wheel(wheel) if target || bubble => {
                if let Some(out) = self.scroll_at(wheel.position, wheel.delta) {
                    ctx.apply_widget_update(out);
                    ctx.stop_propagation();
                    ctx.request_paint();
                }
            }
            _ => {}
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            enabled: self.input.is_enabled(),
            needs_frame: self.input.needs_frame(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for TimePicker {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.open.then(|| {
            let descriptor = super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::TimePicker,
                self.popup_bounds,
            );
            descriptor
        })
    }
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        Some(self.input.bounds())
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }
    fn dismiss_overlay(
        &mut self,
        reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        Some(self.close_with(
            !self.need_confirm && reason == super::overlay::OverlayDismissReason::OutsidePointer,
        ))
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        render_time_picker_popup(self, renderer);
    }
}

impl crate::widgets::widget::ClipboardWidget for TimePicker {
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        if source == self.input.id() {
            self.sync_edited_text();
        }
        WidgetUpdate::default()
    }
    fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
        if source == self.input.id() {
            self.clear_value()
        } else {
            WidgetUpdate::default()
        }
    }
    fn retire_text_edit_session(&mut self, suppress: bool) {
        self.open = false;
        self.cancel_session();
        self.input.retire_edit_session(suppress);
        self.update_popup_bounds();
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for TimePicker {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: Some(self.placeholder.clone()),
            value: Some(self.formatted_value()),
            expanded: Some(self.open),
            ..Default::default()
        }
    }
}

impl crate::widgets::widget::WidgetSurface for TimePicker {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.sync_input_style();
        self.input.arrange_in_slot(rect);
        self.update_popup_bounds();
        self.layout_dirty = false;
    }
    fn accepts_wheel_input_at(&self, p: Vec2) -> bool {
        self.open
            && self.is_enabled()
            && self
                .visible_columns()
                .iter()
                .enumerate()
                .any(|(i, _)| rect_contains(self.column_rect(i), p))
    }
}

fn draw_centered(renderer: &mut Renderer, rect: Rect, text: &str, color: Color32, size: f32) {
    if rect.width() <= 0. || rect.height() <= 0. {
        return;
    }
    // 测量与绘制共用 Renderer 的字体所有权；失败时不绘制猜测文本，
    // 交由现有字体服务恢复。
    if let Ok(measured) = renderer.measure_text_with_request(
        text,
        size,
        Default::default(),
        &crate::FontRequest::default(),
    ) {
        let origin = Vec2::new(
            rect.min.x + (rect.width() - measured.bounds.width()) * 0.5,
            rect.min.y + (rect.height() - measured.bounds.height()) * 0.5,
        );
        let _ = renderer.draw_measured_text(&measured, origin, color);
    }
}
pub(crate) fn render_time_picker_popup(picker: &TimePicker, renderer: &mut Renderer) {
    if !picker.open {
        return;
    }
    let style = &picker.style;
    renderer.draw_rounded_rect_with_shadow(
        picker.popup_bounds,
        style.popup_corner_radii,
        Some(style.popup_background),
        Some(StrokeStyle::new(
            style.popup_border_color,
            style.border_width,
        )),
        Some(style.popup_shadow),
    );
    renderer.push_clip(picker.popup_bounds);
    for (index, column) in picker.visible_columns().into_iter().enumerate() {
        let rect = picker.column_rect(index);
        renderer.push_clip(rect);
        let values = picker.values_for(column);
        let offset = picker.scroll[column.slot()];
        let start = (offset / style.row_height).floor() as usize;
        for (row, value) in values.iter().copied().enumerate().skip(start) {
            let y = rect.min.y + row as f32 * style.row_height - offset;
            if y >= rect.max.y {
                break;
            }
            let row_rect = Rect::from_min_max(
                Vec2::new(rect.min.x + 3., y),
                Vec2::new((rect.max.x - 3.).max(rect.min.x + 3.), y + style.row_height),
            );
            let item = TimeItem { column, value };
            let enabled = picker.item_enabled(item);
            let selected = value == picker.item_value(column);
            let fill = if selected {
                Some(style.item_selected_background)
            } else if enabled && picker.hovered == Some(item) {
                Some(style.item_hover_background)
            } else {
                None
            };
            if let Some(fill) = fill {
                renderer.draw_rounded_rect(row_rect, CornerRadii::same(4.), Some(fill), None);
            }
            let label = match column {
                TimeColumn::Meridiem => {
                    if value == 0 {
                        "上午".to_owned()
                    } else {
                        "下午".to_owned()
                    }
                }
                _ => format!("{value:02}"),
            };
            draw_centered(
                renderer,
                row_rect,
                &label,
                if enabled {
                    style.text_color
                } else {
                    style.disabled_color
                },
                style.font_size,
            );
        }
        renderer.pop_clip();
        if index > 0 {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(rect.min.x, rect.min.y),
                    Vec2::new(rect.min.x + 1., rect.max.y),
                ),
                Some(style.popup_border_color),
                None,
            );
        }
    }
    if picker.show_now || picker.need_confirm {
        let y = (picker.popup_bounds.max.y - picker.footer_height()).max(picker.popup_bounds.min.y);
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(picker.popup_bounds.min.x, y),
                Vec2::new(picker.popup_bounds.max.x, y + 1.),
            ),
            Some(style.popup_border_color),
            None,
        );
        if picker.show_now {
            draw_centered(
                renderer,
                picker.now_bounds(),
                "此刻",
                if picker.is_user_value_allowed(TimeValue::now_local()) {
                    style.accent_color
                } else {
                    style.disabled_color
                },
                style.footer_font_size,
            );
        }
        if picker.need_confirm {
            let valid = !picker.text_error
                && !picker.input.has_pending_composition()
                && picker.is_user_value_allowed(picker.draft);
            renderer.draw_rounded_rect(
                picker.confirm_bounds(),
                CornerRadii::same(4.),
                Some(if valid {
                    style.accent_color
                } else {
                    style.item_hover_background
                }),
                None,
            );
            draw_centered(
                renderer,
                picker.confirm_bounds(),
                "确定",
                if valid {
                    style.confirm_text_color
                } else {
                    style.disabled_color
                },
                style.footer_font_size,
            );
        }
    }
    renderer.pop_clip();
}
/// 时间字段与候选面板的外观配置，不持有已提交时间或草稿。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimePickerStyle {
    pub input: TextInputStyle,
    pub popup_shadow: Shadow,
    pub disabled_color: Color32,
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
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            input: TextInputStyle::from_theme(theme),
            popup_shadow: Shadow {
                offset: Vec2::new(0., 4.),
                spread: 0.,
                blur: 12.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 48),
            },
            disabled_color: super::visual::multiply_alpha(palette.muted, 0.45),
            size: Vec2::new(190.0, 32.0),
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
            column_width: 56.0,
            row_height: 28.0,
            visible_rows: 8,
            item_hover_background: palette.surface,
            item_selected_background: super::visual::multiply_alpha(palette.accent, 0.14),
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
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: TimePickerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.sync_input_style();
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: TimePickerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TimePickerStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.input.same_layout(&other.input)
            && self.size == other.size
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
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl TimePickerStyle {
    pub fn from_theme_with(
        theme: &Theme,
        size: TimePickerSize,
        variant: TimePickerVariant,
    ) -> Self {
        let mut style = Self::from_theme(theme);
        let input = TextInputStyle::from_theme_with(theme, size, variant);
        style.size.y = input.min_size.y;
        style.padding = input.padding;
        style.font_size = input.font_size;
        style.corner_radii = input.corner_radii;
        style.input = input;
        style
    }
}
impl TimePicker {
    pub(crate) fn set_declarative_style_with(
        &mut self,
        style: TimePickerStyle,
        size: TimePickerSize,
        variant: TimePickerVariant,
        status: TimePickerStatus,
    ) {
        let metadata = self.size != size || self.variant != variant;
        self.size = size;
        self.variant = variant;
        self.status = status;
        self.set_declarative_style(style);
        self.sync_input_style();
        self.dirty |= metadata;
    }
}
fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
#[cfg(test)]
mod tests;
