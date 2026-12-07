#[cfg(any(
    feature = "time-picker",
    feature = "date-picker",
    feature = "color-picker"
))]
use super::super::*;
#[cfg(feature = "time-picker")]
use super::inputs::{apply_text_input_style, text_input_size, text_input_variant};

/// 组合时间状态及输入预设，复用正式样式解析器做纯校验；不创建控件。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn validate_time_picker_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    let size = text_input_size(element, style)?;
    let variant = text_input_variant(element, style)?;
    builtins::time_picker_status(element, style)?;
    for name in [
        "width",
        "height",
        "font-size",
        "column-width",
        "row-height",
        "corner-radius",
    ] {
        if let Some(value) = number(element, style, name)? {
            if !value.is_finite()
                || value < 0.0
                || ((name == "column-width" || name == "row-height") && value == 0.0)
            {
                return Err(build_error(element, format!("invalid TimePicker {name}")));
            }
        }
    }
    if let Some(value) = u64_property(element, style, "visible-rows")? {
        if !(3..=15).contains(&value) {
            return Err(build_error(
                element,
                "visible-rows must be between 3 and 15",
            ));
        }
    }
    let mut prepared = crate::TimePickerStyle::from_theme_with(&Theme::default(), size, variant);
    apply_time_picker_style(element, style, &mut prepared)
}

/// 解析时间输入与候选列面板的样式，维持显示字段和选择值的边界。
#[cfg(feature = "time-picker")]
pub(in crate::declarative::builder) fn apply_time_picker_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::TimePickerStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "width")? {
        target.size.x = value;
    }
    if let Some(value) = number(element, style, "height")? {
        target.size.y = value;
    }
    apply_text_input_style(element, style, &mut target.input)?;
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "disabled-background")?.flatten() {
        target.disabled_background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
        target.placeholder_color = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
        target.focus_border_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(0.0);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = color(element, style, "popup-background")?.flatten() {
        target.popup_background = value;
    }
    if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
        target.popup_border_color = value;
    }
    if let Some(value) = color(element, style, "selected-background")?.flatten() {
        target.item_selected_background = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.item_hover_background = value;
    }
    if let Some(value) = number(element, style, "column-width")? {
        target.column_width = value.max(1.0);
    }
    if let Some(value) = number(element, style, "row-height")? {
        target.row_height = value.max(1.0);
    }
    if let Some(value) = u64_property(element, style, "visible-rows")? {
        target.visible_rows = value.clamp(3, 15) as usize;
    }
    if let Some(value) = color(element, style, "accent-color")?.flatten() {
        target.accent_color = value;
    }
    if let Some(value) = color(element, style, "muted-color")?.flatten() {
        target.icon_color = value;
        target.clear_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_color = value;
    }
    Ok(())
}

/// 解析日期输入和日历面板的几何及状态颜色，不更改当前日期。
#[cfg(feature = "date-picker")]
pub(in crate::declarative::builder) fn apply_date_picker_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::DatePickerStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "width")? {
        target.size.x = value.max(0.0);
    }
    if let Some(value) = number(element, style, "height")? {
        target.size.y = value.max(0.0);
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "disabled-background")?.flatten() {
        target.disabled_background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
        target.placeholder_color = value;
    }
    if let Some(value) = color(element, style, "muted-color")?.flatten() {
        target.muted_text_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_text_color = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
        target.focus_border_color = value;
    }
    if let Some(value) = color(element, style, "popup-background")?.flatten() {
        target.popup_background = value;
    }
    if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
        target.popup_border_color = value;
    }
    if let Some(value) = color(element, style, "selected-background")?.flatten() {
        target.selected_background = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_background = value;
    }
    if let Some(value) = color(element, style, "accent-color")?.flatten() {
        target.accent_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(0.0);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = number(element, style, "popup-width")? {
        target.popup_width = value.max(196.0);
    }
    if let Some(value) = number(element, style, "cell-height")? {
        target.cell_height = value.max(20.0);
    }
    Ok(())
}

/// 把触发器、色板、通道和预设布局字段写入候选，不替代颜色值校验。
#[cfg(feature = "color-picker")]
pub(in crate::declarative::builder) fn apply_color_picker_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::ColorPickerStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "width")? {
        target.trigger_size.x = value.max(0.0);
    }
    if let Some(value) = number(element, style, "height")? {
        target.trigger_size.y = value.max(0.0);
        target.swatch_size = (target.trigger_size.y - 8.0).max(0.0);
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.trigger_background = value;
    }
    if let Some(value) = color(element, style, "disabled-background")?.flatten() {
        target.disabled_background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_text_color = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border = value;
    }
    if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
        target.focus_border = value;
    }
    if let Some(value) = color(element, style, "popup-background")?.flatten() {
        target.popup_background = value;
    }
    if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
        target.popup_border = value;
    }
    if let Some(value) = color(element, style, "accent-color")?.flatten() {
        target.accent_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.trigger_corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = number(element, style, "popup-width")? {
        target.popup_width = value.max(120.0);
    }
    if let Some(value) = number(element, style, "palette-height")? {
        target.palette_height = value.max(60.0);
    }
    Ok(())
}
