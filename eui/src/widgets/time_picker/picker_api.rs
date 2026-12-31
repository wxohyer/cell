//! TimePicker 构造器、属性配置与外部控制 API 实现。

use super::*;

impl TimePicker {
    /// 创建默认主题管理的空时间字段，默认需要确认且使用 HH:mm:ss 格式。
    pub fn new() -> Self {
        Self::themed(TimePickerStyle::default(), true)
    }
    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(style: TimePickerStyle) -> Self {
        Self::themed(style, false)
    }
    pub(super) fn themed(style: TimePickerStyle, theme_managed: bool) -> Self {
        let mut input = TextInput::with_style(style.input);
        input.set_submit_on_blur(false);
        input.set_max_length(Some(256));
        input.set_allow_clear(true);
        let placeholder = crate::locale::current_text(crate::UiTextKey::TimePlaceholder);
        input.set_placeholder(placeholder.clone());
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
            placeholder,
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
}
