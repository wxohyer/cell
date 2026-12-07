#[cfg(any(
    feature = "time-picker",
    feature = "date-picker",
    feature = "color-picker"
))]
use super::super::*;
#[cfg(feature = "time-picker")]
use super::inputs::text_input_bool;

/// 运行与作者校验共用解析器；禁用列表采用有界的逗号分隔整数。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn time_picker_disabled_values(
    element: &UiElement,
    name: &str,
    limit: u8,
) -> Result<Vec<u8>, DeclarativeError> {
    let Some(value) = element.attribute(name) else {
        return Ok(Vec::new());
    };
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.len() > 256 {
        return Err(build_error(element, format!("{name} exceeds 256 bytes")));
    }
    let values = value
        .split(',')
        .map(|part| {
            let part = part.trim();
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(build_error(
                    element,
                    format!("{name} must be comma-separated unsigned integers"),
                ));
            }
            part.parse::<u8>()
                .map_err(|_| build_error(element, format!("invalid {name} entry")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    TimePicker::validate_disabled_values(&values, limit)
        .map_err(|error| build_error(element, error))?;
    Ok(values)
}
/// 将声明状态解析为有限状态枚举；未知文本报错而不回退默认状态。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn time_picker_status(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<crate::TextInputStatus, DeclarativeError> {
    match property(element, style, "status").unwrap_or("none") {
        "none" => Ok(crate::TextInputStatus::None),
        "error" => Ok(crate::TextInputStatus::Error),
        "warning" => Ok(crate::TextInputStatus::Warning),
        _ => Err(build_error(
            element,
            "TimePicker status must be none, error, or warning",
        )),
    }
}
/// 解析时间弹层放置方向，非法名称返回带源元素信息的错误。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn time_picker_placement(
    element: &UiElement,
) -> Result<crate::TimePickerPlacement, DeclarativeError> {
    use crate::TimePickerPlacement::*;
    match element.attribute("placement").unwrap_or("bottom-left") {
        "bottom-left" => Ok(BottomLeft),
        "bottom-right" => Ok(BottomRight),
        "top-left" => Ok(TopLeft),
        "top-right" => Ok(TopRight),
        _ => Err(build_error(
            element,
            "TimePicker placement must be bottom-left, bottom-right, top-left, or top-right",
        )),
    }
}
/// 解析候选列步长并检查支持范围，避免生成非法或无进展的时间列。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn time_picker_step(
    element: &UiElement,
    name: &str,
    max: u8,
) -> Result<Option<u8>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(build_error(
                    element,
                    format!("{name} must be an unsigned integer"),
                ));
            }
            value
                .parse::<u8>()
                .ok()
                .filter(|v| (1..=max).contains(v))
                .ok_or_else(|| build_error(element, format!("{name} must be between 1 and {max}")))
        })
        .transpose()
}
/// 在声明格式下解析初始时间；空值保留 None，非法文本拒绝构建。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn time_picker_value(
    element: &UiElement,
) -> Result<Option<TimeValue>, DeclarativeError> {
    let Some(value) = element.attribute("value") else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    let default_format = if text_input_bool(element, "use-12-hours")?.unwrap_or(false) {
        "h:mm:ss a"
    } else {
        "HH:mm:ss"
    };
    let format = element.attribute("format").unwrap_or(default_format);
    TimePicker::parse_value_with_format(value, format, TimeValue::MIDNIGHT)
        .map(Some)
        .ok_or_else(|| build_error(element, format!("invalid TimePicker value '{value}'")))
}
/// 纯校验时间格式、步长、禁用规则及功能参数，不创建内部 TextInput 或运行字体。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn validate_time_picker_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
    for name in ["min", "max"] {
        if element.attribute(name).is_some() {
            return Err(build_error(
                element,
                format!("TimePicker {name} was never enforced; use disabled-hours/minutes/seconds"),
            ));
        }
    }
    time_picker_value(element)?;
    if let Some(format) = element.attribute("format") {
        TimePicker::validate_format(format).map_err(|error| build_error(element, error))?;
    }
    for name in [
        "use-12-hours",
        "allow-clear",
        "show-now",
        "need-confirm",
        "open",
        "disabled",
        "input-read-only",
        "change-on-scroll",
        "hide-disabled-options",
    ] {
        text_input_bool(element, name)?;
    }
    for (name, max) in [("hour-step", 24), ("minute-step", 60), ("second-step", 60)] {
        time_picker_step(element, name, max)?;
    }
    for (name, limit) in [
        ("disabled-hours", 24),
        ("disabled-minutes", 60),
        ("disabled-seconds", 60),
    ] {
        time_picker_disabled_values(element, name, limit)?;
    }
    for name in ["prefix-icon", "suffix-icon"] {
        if let Some(value) = element.attribute(name) {
            parse_icon_reference(value, element, name)?;
        }
    }
    time_picker_placement(element)?;
    Ok(())
}

/// 分组预设只保存数据，不嵌入可执行 UI。
#[cfg(feature = "color-picker")]
fn color_picker_preset_color(
    element: &UiElement,
    value: &str,
) -> Result<Color32, DeclarativeError> {
    parse_color(value, element, "presets")?
        .ok_or_else(|| build_error(element, "ColorPicker presets must be concrete hex colors"))
}

/// 将有界 JSON 预设组解析为纯数据，校验分组与颜色预算，不创建色板控件。
#[cfg(feature = "color-picker")]
fn parse_color_picker_preset_groups(
    element: &UiElement,
    value: &str,
) -> Result<Vec<ColorPresetGroup>, DeclarativeError> {
    if value.len() > 16384 {
        return Err(build_error(
            element,
            "ColorPicker preset-groups exceed 16 KiB",
        ));
    }
    let entries: serde_json::Value = serde_json::from_str(value)
        .map_err(|_| build_error(element, "ColorPicker preset-groups must be a JSON array"))?;
    let entries = entries
        .as_array()
        .filter(|v| v.len() <= 16)
        .ok_or_else(|| {
            build_error(
                element,
                "ColorPicker preset-groups must contain at most 16 groups",
            )
        })?;
    let mut total_colors = 0usize;
    entries
        .iter()
        .map(|entry| {
            let group = entry.as_object().ok_or_else(|| {
                build_error(element, "ColorPicker preset group must be an object")
            })?;
            if group
                .keys()
                .any(|key| !matches!(key.as_str(), "label" | "colors" | "default-open"))
            {
                return Err(build_error(
                    element,
                    "ColorPicker preset group contains an unknown field",
                ));
            }
            let label = group
                .get("label")
                .and_then(serde_json::Value::as_str)
                .filter(|label| label.chars().count() <= 128)
                .ok_or_else(|| {
                    build_error(
                        element,
                        "ColorPicker preset group label must be a string of at most 128 characters",
                    )
                })?;
            let colors = group
                .get("colors")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| {
                    build_error(element, "ColorPicker preset group colors must be an array")
                })?;
            total_colors += colors.len();
            if total_colors > 256 {
                return Err(build_error(
                    element,
                    "ColorPicker preset groups exceed 256 total colors",
                ));
            }
            let colors = colors
                .iter()
                .map(|color| {
                    let text = color.as_str().ok_or_else(|| {
                        build_error(element, "ColorPicker preset colors must be strings")
                    })?;
                    color_picker_preset_color(element, text)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let default_open = match group.get("default-open") {
                None => true,
                Some(value) => value.as_bool().ok_or_else(|| {
                    build_error(element, "ColorPicker preset default-open must be boolean")
                })?,
            };
            let mut group = ColorPresetGroup::new(label, colors);
            group.default_open = default_open;
            Ok(group)
        })
        .collect()
}

#[cfg(any(
    feature = "time-picker",
    feature = "date-picker",
    feature = "color-picker"
))]
impl Builder<'_> {
    /// 复用已验证的时间参数构建输入与候选面板；初始 value 不等于用户确认。
    #[cfg(feature = "time-picker")]
    pub(in crate::declarative::builder) fn build_time_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TimePicker, DeclarativeError> {
        validate_time_picker_properties(element)?;
        styles::validate_time_picker_style(element, style)?;
        let mut picker = TimePicker::new();
        if element.attribute("value").is_some() {
            picker.set_value(time_picker_value(element)?);
        }
        picker.set_use12_hours(text_input_bool(element, "use-12-hours")?.unwrap_or(false));
        if let Some(value) = element.attribute("format") {
            picker
                .try_set_format(value)
                .map_err(|error| build_error(element, error))?;
        }
        if let Some(value) = element.attribute("placeholder") {
            picker.set_placeholder(value);
        }
        if let Some(value) = time_picker_step(element, "hour-step", 24)? {
            picker.set_hour_step(value);
        }
        if let Some(value) = time_picker_step(element, "minute-step", 60)? {
            picker.set_minute_step(value);
        }
        if let Some(value) = time_picker_step(element, "second-step", 60)? {
            picker.set_second_step(value);
        }
        picker.set_allow_clear(text_input_bool(element, "allow-clear")?.unwrap_or(true));
        picker.set_show_now(text_input_bool(element, "show-now")?.unwrap_or(true));
        picker.set_need_confirm(text_input_bool(element, "need-confirm")?.unwrap_or(true));
        picker.set_input_read_only(text_input_bool(element, "input-read-only")?.unwrap_or(false));
        picker.set_change_on_scroll(text_input_bool(element, "change-on-scroll")?.unwrap_or(false));
        picker.set_hide_disabled_options(
            text_input_bool(element, "hide-disabled-options")?.unwrap_or(false),
        );
        picker.set_placement(time_picker_placement(element)?);
        picker
            .set_disabled_hours(time_picker_disabled_values(element, "disabled-hours", 24)?)
            .map_err(|error| build_error(element, error))?;
        picker
            .set_disabled_minutes(time_picker_disabled_values(
                element,
                "disabled-minutes",
                60,
            )?)
            .map_err(|error| build_error(element, error))?;
        picker
            .set_disabled_seconds(time_picker_disabled_values(
                element,
                "disabled-seconds",
                60,
            )?)
            .map_err(|error| build_error(element, error))?;
        if let Some(value) = element.attribute("prefix") {
            picker.set_prefix(value);
        }
        if let Some(value) = element.attribute("prefix-icon") {
            picker.set_prefix_icon(parse_icon_reference(value, element, "prefix-icon")?);
        }
        if let Some(value) = element.attribute("suffix-icon") {
            picker.set_suffix_icon(parse_icon_reference(value, element, "suffix-icon")?);
        }
        picker.set_enabled(!text_input_bool(element, "disabled")?.unwrap_or(false));
        picker.set_open(text_input_bool(element, "open")?.unwrap_or(false));
        // 最终样式元数据由注册适配器一次安装。
        Ok(picker)
    }

    /// 解析日期值、显示格式、范围与确认配置，构建单日期控件。
    #[cfg(feature = "date-picker")]
    pub(in crate::declarative::builder) fn build_date_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<DatePicker, DeclarativeError> {
        let mut picker = DatePicker::new();
        if let Some(value) = property(element, style, "format") {
            picker.set_format(value);
        }
        if let Some(value) = element.attribute("value") {
            picker.set_value(Some(
                picker
                    .parse_text(value)
                    .or_else(|| DateValue::parse(value))
                    .ok_or_else(|| {
                        build_error(element, format!("invalid DatePicker value '{value}'"))
                    })?,
            ));
        }
        if let Some(value) = property(element, style, "placeholder") {
            picker.set_placeholder(value);
        }
        picker.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(true));
        picker.set_show_today(bool_property(element, style, "show-today")?.unwrap_or(true));
        picker.set_need_confirm(bool_property(element, style, "need-confirm")?.unwrap_or(false));
        picker.set_input_read_only(
            bool_property(element, style, "input-read-only")?.unwrap_or(false),
        );
        if let Some(value) = property(element, style, "min-date") {
            picker.set_min_date(Some(DateValue::parse(value).ok_or_else(|| {
                build_error(element, format!("invalid DatePicker min-date '{value}'"))
            })?));
        }
        if let Some(value) = property(element, style, "max-date") {
            picker.set_max_date(Some(DateValue::parse(value).ok_or_else(|| {
                build_error(element, format!("invalid DatePicker max-date '{value}'"))
            })?));
        }
        if picker
            .min_date()
            .zip(picker.max_date())
            .is_some_and(|(min, max)| min > max)
        {
            return Err(build_error(element, "min-date must not be after max-date"));
        }
        picker.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        if bool_attribute(element, "disabled")?.unwrap_or(false) {
            picker.set_enabled(false);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "disabled-background",
                "color",
                "placeholder-color",
                "muted-color",
                "disabled-color",
                "border-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
                "popup-background",
                "popup-border-color",
                "popup-width",
                "selected-background",
                "hover-background",
                "accent-color",
                "cell-height",
            ],
        ) {
            styles::apply_date_picker_style(element, style, picker.style_mut())?;
        }
        Ok(picker)
    }

    /// 解析颜色／渐变及色板配置，按预算校验预设；无效初值拒绝构建。
    #[cfg(feature = "color-picker")]
    pub(in crate::declarative::builder) fn build_color_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ColorPicker, DeclarativeError> {
        if !element.children.is_empty() {
            return Err(build_error(
                element,
                "ColorPicker does not accept child elements",
            ));
        }
        let mut picker = ColorPicker::new();
        if let Some(value) = property(element, style, "mode") {
            picker.set_mode(match value.trim().to_ascii_lowercase().as_str() {
                "single" => ColorPickerMode::Single,
                "gradient" => ColorPickerMode::Gradient,
                "both" => ColorPickerMode::Both,
                _ => {
                    return Err(build_error(
                        element,
                        "ColorPicker mode must be single, gradient, or both",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "value") {
            picker
                .set_css_value(value)
                .map_err(|problem| build_error(element, problem))?;
        }
        if let Some(value) = property(element, style, "size") {
            picker.set_size(match value.trim().to_ascii_lowercase().as_str() {
                "small" => ColorPickerSize::Small,
                "middle" => ColorPickerSize::Middle,
                "large" => ColorPickerSize::Large,
                _ => {
                    return Err(build_error(
                        element,
                        "ColorPicker size must be small, middle, or large",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "trigger") {
            picker.set_trigger(match value.trim().to_ascii_lowercase().as_str() {
                "click" => ColorPickerTrigger::Click,
                "hover" => ColorPickerTrigger::Hover,
                _ => {
                    return Err(build_error(
                        element,
                        "ColorPicker trigger must be click or hover",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "placement") {
            picker.set_placement(match value.trim().to_ascii_lowercase().as_str() {
                "bottom-left" | "bottomleft" => ColorPickerPlacement::BottomLeft,
                "bottom-right" | "bottomright" => ColorPickerPlacement::BottomRight,
                "top-left" | "topleft" => ColorPickerPlacement::TopLeft,
                "top-right" | "topright" => ColorPickerPlacement::TopRight,
                _ => return Err(build_error(element, "ColorPicker placement must be bottom-left, bottom-right, top-left, or top-right")),
            });
        }
        picker.set_arrow(bool_property(element, style, "arrow")?.unwrap_or(true));
        picker.set_disabled_format(
            bool_property(element, style, "disabled-format")?.unwrap_or(false),
        );
        picker
            .set_inline_palette(bool_property(element, style, "inline-palette")?.unwrap_or(false));
        if let Some(value) = property(element, style, "format") {
            picker.set_format(match value.to_ascii_lowercase().as_str() {
                "hex" => ColorFormat::Hex,
                "rgb" => ColorFormat::Rgb,
                "hsb" => ColorFormat::Hsb,
                _ => {
                    return Err(build_error(
                        element,
                        format!("ColorPicker format must be hex, rgb, or hsb, got '{value}'"),
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "presets") {
            if value.len() > 16384 {
                return Err(build_error(element, "ColorPicker presets exceed 16 KiB"));
            }
            let entries = value
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>();
            if entries.len() > 256 {
                return Err(build_error(
                    element,
                    "ColorPicker presets exceed 256 colors",
                ));
            }
            let presets = entries
                .into_iter()
                .map(|value| color_picker_preset_color(element, value))
                .collect::<Result<Vec<_>, _>>()?;
            picker.set_presets(presets);
        }
        if let Some(value) = property(element, style, "preset-groups") {
            if property(element, style, "presets").is_some() {
                return Err(build_error(
                    element,
                    "ColorPicker presets and preset-groups are mutually exclusive",
                ));
            }
            picker.set_preset_groups(parse_color_picker_preset_groups(element, value)?);
        }
        picker.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(false));
        picker.set_show_alpha(!bool_property(element, style, "disabled-alpha")?.unwrap_or(false));
        picker.set_show_text(bool_property(element, style, "show-text")?.unwrap_or(true));
        picker.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        if bool_property(element, style, "disabled")?.unwrap_or(false) {
            picker.set_enabled(false);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "disabled-background",
                "color",
                "disabled-color",
                "border-color",
                "focus-border-color",
                "font-size",
                "corner-radius",
                "popup-width",
                "popup-background",
                "popup-border-color",
                "accent-color",
                "palette-height",
            ],
        ) {
            styles::apply_color_picker_style(element, style, picker.style_mut())?;
        }
        Ok(picker)
    }
}
