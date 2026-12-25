use super::*;

/// 仅从匹配字段及动作的负载提取模型值；清除文本映射为空串，非值动作返回 None。
pub(super) fn standard_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    use crate::widgets::{UiActionKind, UiActionValue, UiSelectionKey};

    if action.kind == UiActionKind::Cleared && property == BindingProperty::Text {
        return Some(UiValue::Text(String::new()));
    }
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Value,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented,
            UiActionValue::Number(value),
        ) => Some(UiValue::Number(*value)),
        (
            BindingProperty::Value,
            UiActionKind::ValueChanged,
            UiActionValue::Range { start, end },
        ) => Some(UiValue::Range {
            start: *start,
            end: *end,
        }),
        (BindingProperty::Checked, UiActionKind::ValueChanged, UiActionValue::Bool(value)) => {
            Some(UiValue::Bool(*value))
        }
        (
            BindingProperty::Selected,
            UiActionKind::SelectionChanged,
            UiActionValue::Index(index) | UiActionValue::Selection { index, .. },
        ) => Some(UiValue::Number(*index as f64)),
        (
            BindingProperty::Text,
            UiActionKind::ValueChanged | UiActionKind::Submitted,
            UiActionValue::Text(text),
        ) => Some(UiValue::Text(text.clone())),
        (
            BindingProperty::Text,
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            },
        ) => Some(UiValue::Text(value.clone())),
        (BindingProperty::Text, UiActionKind::ValueChanged, UiActionValue::Color { rgba, .. }) => {
            Some(UiValue::Text(format_bound_color(
                Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
            )))
        }
        _ => None,
    }
}

/// 仅将时间确认／清除动作回收为完整 HH:mm:ss 或空串；忽略内部 TextInput 的局部提交。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    use crate::widgets::{UiActionKind, UiActionValue};
    if property != BindingProperty::Text {
        return None;
    }
    let picker = widget.as_any().downcast_ref::<TimePicker>()?;
    match (action.kind, &action.value) {
        (
            UiActionKind::ValueChanged,
            UiActionValue::Time {
                hour,
                minute,
                second,
            },
        ) => {
            let value = TimeValue::from_hms(*hour, *minute, *second)?;
            Some(UiValue::Text(picker.format_value_for_binding(value)))
        }
        (UiActionKind::ValueChanged, UiActionValue::None) | (UiActionKind::Cleared, _) => {
            Some(UiValue::Text(String::new()))
        }
        // TextInput 的局部编辑与提交动作不等于 TimePicker 确认。
        _ => None,
    }
}

/// 把合法日期动作转为控件绑定格式；其他动作沿标准回收规则处理。
#[cfg(feature = "date-picker")]
pub(super) fn date_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    if let (
        BindingProperty::Text,
        crate::widgets::UiActionKind::ValueChanged,
        crate::widgets::UiActionValue::Date { year, month, day },
    ) = (property, action.kind, &action.value)
    {
        let value = DateValue::from_ymd(*year, *month, *day)?;
        let picker = widget.as_any().downcast_ref::<DatePicker>()?;
        return Some(UiValue::Text(picker.format_value_for_binding(value)));
    }
    standard_binding_value_from_action(widget, property, action)
}

/// 将 Text 投影为标签文案；目标类型不符或文字未变时不更新。
pub(super) fn apply_label_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Label>() else {
        return false;
    };
    if let UiValue::Number(number) = value {
        let before = widget.text().to_owned();
        widget.set_numeric_value(*number);
        return widget.text() != before;
    }
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

/// 仅投影 IconRef 文本；空串清空引用，解析失败或引用未变时保留现值。
pub(super) fn apply_icon_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if !icon_binding_needs_apply(widget, property, value) {
        return false;
    }
    let (Some(widget), UiValue::Text(value)) = (widget.as_any_mut().downcast_mut::<Icon>(), value)
    else {
        return false;
    };
    let next = if value.is_empty() {
        None
    } else {
        let Ok(reference) = IconRef::parse(value) else {
            return false;
        };
        Some(reference)
    };
    // 清空时也删除 icon_ref 为 None 的旧字符、图片或 SVG 来源。
    widget.set_ref(next);
    true
}

/// 只读比较已解析的图标引用，避免相同值再次使场景失效。
fn icon_binding_needs_apply(
    widget: &dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::IconRef {
        return false;
    }
    let (Some(widget), UiValue::Text(value)) = (widget.as_any().downcast_ref::<Icon>(), value)
    else {
        return false;
    };
    if value.is_empty() {
        return widget.icon_ref().is_some()
            || !widget.symbol().is_empty()
            || widget.image().is_some()
            || widget.svg_icon().is_some();
    }
    widget.icon_ref().map(IconRef::as_str) != Some(value.as_str()) && IconRef::parse(value).is_ok()
}

/// 在修改图标前检查字段类型及 key 语法；空串是合法清空请求。
fn validate_icon_binding(property: BindingProperty, value: &UiValue) -> Result<(), String> {
    if property != BindingProperty::IconRef {
        return Err("unsupported icon binding property".into());
    }
    let UiValue::Text(value) = value else {
        return Err("icon-ref requires a text key; use an empty string to clear it".into());
    };
    if value.is_empty() {
        return Ok(());
    }
    IconRef::parse(value).map(|_| ()).map_err(|_| {
        "icon-ref requires a valid namespaced key of at most 160 ASCII characters".into()
    })
}

/// 静默更新 Text 文字，同值回显不请求重复变化。
pub(super) fn apply_text_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Text>() else {
        return false;
    };
    let value = value.display_text();
    if widget.content() == value {
        return false;
    }
    widget.set_content(value);
    true
}

/// 比较公式当前源码与候选文本，供保结构绑定跳过同值回显。
#[cfg(feature = "math-formula")]
fn math_formula_binding_needs_apply(
    widget: &dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(formula) = widget.as_any().downcast_ref::<crate::MathFormula>() else {
        return false;
    };
    match value {
        UiValue::Text(source) => !formula.text_matches(source),
        _ => !formula.invalid_text_type(),
    }
}

/// 更新已有公式源码；解析或准备状态由 MathFormula 自身管理，不改作者项目。
#[cfg(feature = "math-formula")]
fn apply_math_formula_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if !math_formula_binding_needs_apply(widget, property, value) {
        return false;
    }
    let Some(formula) = widget.as_any_mut().downcast_mut::<crate::MathFormula>() else {
        return false;
    };
    match value {
        UiValue::Text(source) => formula.set_text(source),
        _ => formula.set_invalid_text_type(),
    }
    true
}

/// 将模型文字投影到已有 Typography；不产生用户编辑或提交动作。
pub(super) fn apply_typography_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Typography>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text_content() == value {
        return false;
    }
    widget.set_text(value);
    true
}

/// 更新按钮显示文案；绑定不触发 Activated，也不执行按钮命令。
pub(super) fn apply_button_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Button>() else {
        return false;
    };
    let value = value.display_text();
    if widget.label() == value {
        return false;
    }
    widget.set_label(value);
    true
}

/// 仅在文字变化时静默更新编辑器，避免模型回显重置已有选择和剪贴板租约。
pub(super) fn apply_text_input_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<TextInput>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

/// 投影当前自由文本；不把文本当作必须存在的候选 key。
pub(super) fn apply_auto_complete_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<AutoComplete>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

/// 接受规范时间或兼容显示文本，空串清空；非法文本与相同时间均不改当前值。
#[cfg(feature = "time-picker")]
pub(super) fn apply_time_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<TimePicker>() else {
        return false;
    };
    let text = value.display_text();
    let value = if text.is_empty() {
        None
    } else {
        let Some(value) = widget.parse_value_for_binding(&text) else {
            return false;
        };
        Some(value)
    };
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

/// 解析日期绑定文本并静默设置；空串清空，非法文本不覆盖当前日期。
#[cfg(feature = "date-picker")]
pub(super) fn apply_date_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<DatePicker>() else {
        return false;
    };
    let text = value.display_text();
    let value = if text.trim().is_empty() {
        None
    } else if let Some(value) = widget.parse_text(&text) {
        Some(value)
    } else {
        return false;
    };
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

/// 按 option value 投影选择；只更新选择值，不按候选显示文字或下标猜测。
pub(super) fn apply_select_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Select>() else {
        return false;
    };
    let text = value.display_text();
    let value = (!text.is_empty()).then_some(text.as_str());
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

/// 把模型文本作为 CSS 颜色／渐变值设置；解析失败保留现值，按设置前后比较返回变化。
#[cfg(feature = "color-picker")]
pub(super) fn apply_color_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<ColorPicker>() else {
        return false;
    };
    let text = value.display_text();
    if widget.css_value() == text {
        return false;
    }
    // 无效外部输入保留最近的合法颜色，不清空当前值。
    let before = widget.css_value();
    widget.set_css_value(&text).is_ok() && widget.css_value() != before
}

/// 将可转换数字静默投影到 InputNumber；不产生 Submitted 或完成作者事务。
pub(super) fn apply_input_number_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<InputNumber>() else {
        return false;
    };
    if (widget.value() - value).abs() <= f64::EPSILON {
        return false;
    }
    widget.set_value(value);
    true
}

/// 按控件模式接受有限标量或有序 Range；模式不匹配或范围非法时不写入。
pub(super) fn apply_slider_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Slider>() else {
        return false;
    };
    if let UiValue::Range { start, end } = value {
        if !start.is_finite() || !end.is_finite() || start > end {
            return false;
        }
        let values = [*start as f32, *end as f32];
        if widget.range_values().is_none() || !values.iter().all(|v| v.is_finite()) {
            return false;
        }
        let before = widget.range_values();
        widget.set_range_values(values);
        return widget.range_values() != before;
    }
    let Some(value) = value
        .as_number()
        .map(|value| value as f32)
        .filter(|v| v.is_finite())
    else {
        return false;
    };
    if widget.range_values().is_some() || widget.value() == widget.normalize_value(value) {
        return false;
    }
    widget.set_value(value);
    true
}

/// 将数字归一为非负整数计数，只有计数变化时更新徽标。
pub(super) fn apply_badge_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Badge>() else {
        return false;
    };
    let value = value.max(0.0).round() as u64;
    if widget.count() == Some(value) {
        return false;
    }
    widget.set_count(value);
    true
}

/// 把有限且可表示为 f32 的数值静默投影到进度控件；先归一化比较，避免重复钳制导致失效。
pub(super) fn apply_progress_bar_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = progress_bar_binding_number(value) else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<ProgressBar>() else {
        return false;
    };
    if widget.value() == widget.normalize_value(value) {
        return false;
    }
    widget.set_value(value);
    true
}

fn progress_bar_binding_number(value: &UiValue) -> Option<f32> {
    value
        .as_number()
        .filter(|value| value.is_finite())
        .map(|value| value as f32)
        .filter(|value| value.is_finite())
}

fn progress_bar_binding_needs_apply(
    widget: &dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    property == BindingProperty::Value
        && widget
            .as_any()
            .downcast_ref::<ProgressBar>()
            .zip(progress_bar_binding_number(value))
            .is_some_and(|(widget, value)| widget.value() != widget.normalize_value(value))
}

fn validate_progress_bar_binding(property: BindingProperty, value: &UiValue) -> Result<(), String> {
    if property == BindingProperty::Value && progress_bar_binding_number(value).is_some() {
        Ok(())
    } else {
        Err("ProgressBar value requires a finite number representable as f32".into())
    }
}

/// 将 Checked 模型值静默投影到开关；同值不重放点击或 ValueChanged。
pub(super) fn apply_switch_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Switch>() else {
        return false;
    };
    if widget.checked() == value {
        return false;
    }
    widget.set_checked(value);
    true
}

/// 更新 Checked 布尔值；不把独立半选视觉解释成第三种模型值。
pub(super) fn apply_checkbox_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Checkbox>() else {
        return false;
    };
    if widget.is_checked() == value {
        return false;
    }
    widget.set_checked(value);
    true
}

/// 静默更新当前单选项，组内互斥规则继续由调用方管理。
pub(super) fn apply_radio_button_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<RadioButton>() else {
        return false;
    };
    if widget.is_selected() == value {
        return false;
    }
    widget.set_selected(value);
    true
}

/// 把有限、非负、范围内的整数索引解析为已有 SegmentId；非法索引保留选择。
pub(super) fn apply_segmented_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Selected {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<SegmentedControl>() else {
        return false;
    };
    if !value.is_finite()
        || value < 0.0
        || value.fract() != 0.0
        || value >= widget.segments().len() as f64
    {
        return false;
    }
    let index = value as usize;
    let Some(segment) = widget.segments().get(index) else {
        return false;
    };
    let id = segment.id;
    if widget.selected() == Some(id) {
        return false;
    }
    widget.set_selected(id);
    true
}

/// 组合标签文案投影与标准回收规则，供工厂注册 Text 合同。
pub(super) fn label_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_label_binding, standard_binding_value_from_action)
}

/// 登记保结构图标投影、只读变化检测与 key 校验；图标没有用户值回收动作。
pub(super) fn icon_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new_in_place(apply_icon_binding, |_, _, _| None, icon_binding_needs_apply)
        .with_validator(validate_icon_binding)
}

/// 登记 Text 文案投影；无需为静态文字另建同步路径。
pub(super) fn text_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_text_binding, standard_binding_value_from_action)
}

/// 登记保结构公式文本投影；同值检测避免重复准备公式。
#[cfg(feature = "math-formula")]
pub(super) fn math_formula_binding() -> WidgetBindingAdapter {
    // 无效运行值也须消费新输入并清除旧公式，避免把旧画面误作新值。
    // 控件自行管理错误与恢复状态，不能用拒绝输入的校验器保留旧绘制。
    WidgetBindingAdapter::new_in_place(
        apply_math_formula_binding,
        |_, _, _| None,
        math_formula_binding_needs_apply,
    )
}

/// 组合排版文字投影与文本编辑动作回收，不替代作品提交。
pub(super) fn typography_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_typography_binding,
        typography_binding_value_from_action,
    )
}

fn typography_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Text && action.kind == crate::UiActionKind::Cancelled {
        return match &action.value {
            crate::UiActionValue::Text(value) => Some(UiValue::Text(value.clone())),
            _ => None,
        };
    }
    standard_binding_value_from_action(widget, property, action)
}

/// 登记按钮文案绑定；激活动作不作为文案模型值。
pub(super) fn button_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_button_binding, standard_binding_value_from_action)
}

/// 组合静默文字投影与用户文字动作回收，避免同值回显破坏编辑状态。
pub(super) fn text_input_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_text_input_binding, standard_binding_value_from_action)
}

/// 绑定自由文本并沿标准规则回收输入／选中值；候选列表仍由宿主控制。
pub(super) fn auto_complete_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_auto_complete_binding,
        standard_binding_value_from_action,
    )
}

/// 登记时间文本投影及专用回收，确认输出完整规范时间。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_time_picker_binding,
        time_picker_binding_value_from_action,
    )
}

/// 登记日期文本投影及日期动作回收，复用控件格式解析。
#[cfg(feature = "date-picker")]
pub(super) fn date_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_date_picker_binding,
        date_picker_binding_value_from_action,
    )
}

/// 以稳定 option value 连接模型投影与选项选择动作。
pub(super) fn select_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_select_binding, standard_binding_value_from_action)
}

/// 组合 CSS 值投影与取消后值回收；非法 CSS 在控件 setter 中拒绝。
#[cfg(feature = "color-picker")]
pub(super) fn color_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_color_picker_binding,
        color_picker_binding_value_from_action,
    )
}

/// 从取消动作携带的恢复值回收规范模型文本，其余动作沿标准值规则处理。
#[cfg(feature = "color-picker")]
fn color_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Text && action.kind == UiActionKind::EditCancelled {
        let text = match &action.value {
            crate::UiActionValue::Color { rgba, .. } => format_bound_color(
                Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
            ),
            crate::UiActionValue::Text(value) => value.clone(),
            crate::UiActionValue::None => String::new(),
            _ => return None,
        };
        return Some(UiValue::Text(text));
    }
    standard_binding_value_from_action(widget, property, action)
}

/// 登记数值投影与取消后的恢复值回收，不把程序赋值或取消当作用户 Enter。
pub(super) fn input_number_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_input_number_binding,
        input_number_binding_value_from_action,
    )
}

fn input_number_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Value && action.kind == crate::UiActionKind::EditCancelled {
        return match action.value {
            crate::UiActionValue::Number(value) if value.is_finite() => {
                Some(UiValue::Number(value))
            }
            _ => None,
        };
    }
    standard_binding_value_from_action(widget, property, action)
}

/// 组合标量／Range 投影与取消后值回收，维持模型和恢复后的控件一致。
pub(super) fn slider_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_slider_binding, slider_binding_value_from_action)
}

/// 取消时回收恢复后的标量或范围，避免 ViewModel 留存已丢弃的拖动值。
fn slider_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Value && action.kind == crate::UiActionKind::EditCancelled {
        return match action.value {
            crate::UiActionValue::Number(value) => Some(UiValue::Number(value)),
            crate::UiActionValue::Range { start, end } => Some(UiValue::Range { start, end }),
            _ => None,
        };
    }
    standard_binding_value_from_action(widget, property, action)
}

/// 登记数字计数投影；徽标不产生用户数值编辑。
pub(super) fn badge_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_badge_binding, standard_binding_value_from_action)
}

/// 登记进度数值投影，沿统一适配器入口更新显示。
pub(super) fn progress_bar_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new_in_place(
        apply_progress_bar_binding,
        |_, _, _| None,
        progress_bar_binding_needs_apply,
    )
    .with_validator(validate_progress_bar_binding)
}

/// 组合 Checked 投影与布尔值变化回收。
pub(super) fn switch_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_switch_binding, standard_binding_value_from_action)
}

/// 登记 Checked 模型同步；半选视觉继续保持独立配置。
pub(super) fn checkbox_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_checkbox_binding, standard_binding_value_from_action)
}

/// 仅把单选项 SelectionChanged 的布尔状态转成 Checked 模型，其他动作不回写。
pub(super) fn radio_button_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Checked,
            UiActionKind::SelectionChanged,
            crate::widgets::UiActionValue::Bool(value),
        ) => Some(UiValue::Bool(*value)),
        _ => None,
    }
}

/// 组合单选状态投影与专用布尔回收，不引入组模型。
pub(super) fn radio_button_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_radio_button_binding,
        radio_button_binding_value_from_action,
    )
}

/// RadioGroup 使用文本业务键双向同步；未知宿主键不覆盖当前合法值。
pub(super) fn radio_group_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        |widget, property, value| {
            if property != BindingProperty::Text {
                return false;
            }
            let UiValue::Text(value) = value else {
                return false;
            };
            let Some(group) = widget.as_any_mut().downcast_mut::<RadioGroup>() else {
                return false;
            };
            // 空串是绑定协议的“未选择”，不会与合法的非空业务键冲突。
            if value.is_empty() {
                return group.value().is_some() && group.set_value(None);
            }
            let key = crate::UiSelectionKey::Text(value.to_owned());
            if group.value() == Some(&key) {
                return false;
            }
            group.set_value(Some(key))
        },
        standard_binding_value_from_action,
    )
}

/// 以数字索引投影已有段身份，并从选择动作回收索引。
pub(super) fn segmented_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_segmented_binding, standard_binding_value_from_action)
}

/// 将 Open 布尔模型值静默投影到 Modal；不触发 Dismissed。
pub(super) fn apply_modal_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Open {
        return false;
    }
    let Some(open) = value.as_bool() else {
        return false;
    };
    let Some(modal) = widget.as_any_mut().downcast_mut::<Modal>() else {
        return false;
    };
    if modal.is_open() == open {
        return false;
    }
    modal.set_open(open);
    true
}

/// 当用户通过遮罩点击或 Escape 关闭 Modal 时，将 false 回收写回 ViewModel。
pub(super) fn modal_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Open && action.kind == UiActionKind::Dismissed {
        Some(UiValue::Bool(false))
    } else {
        None
    }
}

/// 组合 Modal 打开状态投影与 Dismissed 回收，实现浮层双向绑定。
pub(super) fn modal_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_modal_binding, modal_binding_value_from_action)
}

#[cfg(test)]
mod label_tests {
    use super::*;

    #[test]
    fn numeric_binding_keeps_author_decimal_places() {
        // 课件场景：作者写 `1.00`，蓝图以数字刷新，不得改写成 `1`。
        let mut label = Label::new("1.00");
        assert!(!apply_label_binding(
            &mut label,
            BindingProperty::Text,
            &UiValue::Number(1.0)
        ));
        assert_eq!(label.text(), "1.00");
        assert!(apply_label_binding(
            &mut label,
            BindingProperty::Text,
            &UiValue::Number(2.5)
        ));
        assert_eq!(label.text(), "2.50");
        // 无格式线索的标签不截断精度。
        let mut plain = Label::new("value");
        assert!(apply_label_binding(
            &mut plain,
            BindingProperty::Text,
            &UiValue::Number(12.345)
        ));
        assert_eq!(plain.text(), "12.345");
    }
}

#[cfg(test)]
mod text_input_tests {
    use crate::widgets::widget::{BoundedSemanticsWidget, ClipboardWidget};
    use super::*;

    #[test]
    fn controlled_echo_preserves_selection_and_clipboard_revision() {
        let mut input = TextInput::new();
        input.set_text("A🔥中");
        input.set_max_length(Some(1));
        input
            .perform_semantics_action(
                input.id(),
                &crate::SemanticsAction::SetTextSelection {
                    anchor: 1,
                    focus: 5,
                },
            )
            .unwrap();
        let before = input.clipboard_snapshot().unwrap();
        assert!(!apply_text_input_binding(
            &mut input,
            BindingProperty::Text,
            &UiValue::Text("A🔥中".into())
        ));
        assert_eq!(input.selection_range(), Some(1..5));
        assert_eq!(
            input.clipboard_snapshot().unwrap().edit_revision,
            before.edit_revision
        );
        assert!(apply_text_input_binding(
            &mut input,
            BindingProperty::Text,
            &UiValue::Text("宿主完整值超过上限🔥".into())
        ));
        assert_eq!(input.text(), "宿主完整值超过上限🔥");
        assert!(input.selection_range().is_none());
        assert_ne!(
            input.clipboard_snapshot().unwrap().edit_revision,
            before.edit_revision
        );
    }
}
