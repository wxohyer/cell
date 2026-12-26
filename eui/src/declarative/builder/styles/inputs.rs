use super::super::*;
use super::font_weight;
use crate::TextInputStyle;

/// 解析受支持的按钮类型及兼容 default 别名，未知名称返回错误。
pub(in crate::declarative::builder) fn button_kind(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<crate::widgets::ButtonKind, DeclarativeError> {
    match property(element, style, "type").unwrap_or("secondary") {
        "primary" => Ok(crate::widgets::ButtonKind::Primary),
        "secondary" | "default" => Ok(crate::widgets::ButtonKind::Secondary),
        "dashed" => Ok(crate::widgets::ButtonKind::Dashed),
        "link" => Ok(crate::widgets::ButtonKind::Link),
        "text" => Ok(crate::widgets::ButtonKind::Text),
        _ => Err(build_error(
            element,
            "Button type supports primary, default/secondary, dashed, text or link",
        )),
    }
}

/// 在候选按钮样式上解析类型、字重与公共外观，供作者纯校验复用。
pub(in crate::declarative::builder) fn apply_author_button_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut ButtonStyle,
) -> Result<(), DeclarativeError> {
    target.kind = button_kind(element, style)?;
    if let Some(weight) = font_weight(element, style)? {
        target.font_weight = weight;
    }
    apply_button_style(element, style, target)
}

/// 解析文本输入的尺寸预设；未知尺寸拒绝，不用任意像素值代替预设。
pub(in crate::declarative::builder) fn text_input_size(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<crate::TextInputSize, DeclarativeError> {
    match property(element, style, "size").unwrap_or("medium") {
        "small" => Ok(crate::TextInputSize::Small),
        "medium" | "middle" => Ok(crate::TextInputSize::Medium),
        "large" => Ok(crate::TextInputSize::Large),
        _ => Err(build_error(
            element,
            format!(
                "{} size must be small, medium, middle, or large",
                element.tag
            ),
        )),
    }
}

/// 解析输入框外观形态，与功能状态和文字值分开处理。
pub(in crate::declarative::builder) fn text_input_variant(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<crate::TextInputVariant, DeclarativeError> {
    match property(element, style, "variant").unwrap_or("outlined") {
        "outlined" => Ok(crate::TextInputVariant::Outlined),
        "filled" => Ok(crate::TextInputVariant::Filled),
        "borderless" => Ok(crate::TextInputVariant::Borderless),
        "underlined" => Ok(crate::TextInputVariant::Underlined),
        _ => Err(build_error(
            element,
            format!(
                "{} variant must be outlined, filled, borderless, or underlined",
                element.tag
            ),
        )),
    }
}

/// 中立 UI 作者适配器复用同一解析器，不创建控件或字体。
pub(in crate::declarative::builder) fn validate_text_input_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    let mut prepared = TextInputStyle::from_theme_with(
        &Theme::default(),
        text_input_size(element, style)?,
        text_input_variant(element, style)?,
    );
    apply_text_input_style(element, style, &mut prepared)
}

/// 把字体、边框、装饰和各交互状态颜色写入候选样式，不操作编辑器文字或选择。
pub(in crate::declarative::builder) fn apply_text_input_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut TextInputStyle,
) -> Result<(), DeclarativeError> {
    if let Some(weight) = font_weight(element, style)? {
        target.font_weight = weight;
    }
    if let Some(value) = number(element, style, "width")? {
        target.min_size.x = value;
    }
    if let Some(value) = number(element, style, "height")? {
        target.min_size.y = value;
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
        target.background_hover = value;
        target.background_focus = value;
        target.background_filled = value;
        target.background_filled_hover = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
        target.border_focus = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
        target.placeholder_color = value;
    }
    if let Some(value) = color(element, style, "selection-color")?.flatten() {
        target.selection_color = value;
    }
    if let Some(value) = color(element, style, "caret-color")?.flatten() {
        target.caret_color = value;
    }
    if let Some(value) = color(element, style, "error-color")?.flatten() {
        target.error_color = value;
        target.border_error = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    for (name, destination) in [
        ("background-disabled", &mut target.background_disabled),
        ("background-read-only", &mut target.background_read_only),
        ("background-hover", &mut target.background_hover),
        ("background-focus", &mut target.background_focus),
        ("border-disabled", &mut target.border_disabled),
        ("hover-border-color", &mut target.border_hover),
        ("warning-color", &mut target.border_warning),
        ("background-filled", &mut target.background_filled),
        (
            "background-filled-hover",
            &mut target.background_filled_hover,
        ),
        ("focus-ring-color", &mut target.focus_ring_color),
        ("focus-ring-error", &mut target.focus_ring_error),
        ("focus-ring-warning", &mut target.focus_ring_warning),
        ("text-disabled", &mut target.text_disabled),
        ("text-read-only", &mut target.text_read_only),
    ] {
        if let Some(value) = color(element, style, name)?.flatten() {
            *destination = value;
        }
    }
    Ok(())
}

/// 解析选择器触发区、搜索区和弹层选项的外观，不重写候选 value。
pub(in crate::declarative::builder) fn apply_select_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::SelectStyle,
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
    if let Some(value) = property(element, style, "placeholder") {
        target.placeholder = value.to_string();
    }
    if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
        target.placeholder_color = value;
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
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_background = value;
    }
    if let Some(value) = color(element, style, "selected-background")?.flatten() {
        target.selected_background = value;
    }
    if let Some(value) = color(element, style, "accent-color")?.flatten() {
        target.accent_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = number(element, style, "popup-width")? {
        target.popup_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "option-height")? {
        target.option_height = value.max(1.0);
    }
    Ok(())
}

/// 解析数字框文字、前后缀及步进区域外观；不修改数值或编辑草稿。
pub(in crate::declarative::builder) fn apply_input_number_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::InputNumberStyle,
) -> Result<(), DeclarativeError> {
    if let Some(size) = size(element, style)? {
        target.size = size;
    }
    if let Some(value) = number(element, style, "spinner-width")? {
        target.spinner_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "focus-ring-width")? {
        target.focus_ring_width = value.max(0.0);
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background_color = value;
        target.background_hover = value;
        target.background_focus = value;
    }
    if let Some(value) = color(element, style, "background-hover")?.flatten() {
        target.background_hover = value;
    }
    if let Some(value) = color(element, style, "background-focus")?.flatten() {
        target.background_focus = value;
    }
    if let Some(value) = color(element, style, "background-read-only")?.flatten() {
        target.background_read_only = value;
    }
    if let Some(value) = color(element, style, "background-disabled")?.flatten() {
        target.background_disabled = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "text-read-only")?.flatten() {
        target.text_read_only = value;
    }
    if let Some(value) = color(element, style, "text-disabled")?.flatten() {
        target.text_disabled = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "error-border")?.flatten() {
        target.border_error = value;
    }
    if let Some(value) = color(element, style, "border-disabled")?.flatten() {
        target.border_disabled = value;
    }
    if let Some(value) = color(element, style, "focus-ring-color")?.flatten() {
        target.focus_ring_color = value;
    }
    if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
        target.focused_border_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    Ok(())
}

/// 解析勾选框图形、标签和交互状态外观；checked 与半选状态单独管理。
pub(in crate::declarative::builder) fn apply_checkbox_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::CheckboxStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = size(element, style)? {
        target.min_size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "spacing")? {
        target.spacing = value.max(0.0);
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.normal.label_color = value;
        target.hover.label_color = value;
        target.focus.label_color = value;
        target.pressed.label_color = value;
        target.selected.label_color = value;
        target.selected_hover.label_color = value;
    }
    if let Some(value) = number(element, style, "box-size")? {
        if value <= 0. {
            return Err(build_error(element, "box-size must be positive"));
        }
        target.box_size = Vec2::splat(value);
    }
    for (name, destination) in [
        ("border-width", &mut target.border_width),
        ("focus-ring-width", &mut target.focus_ring_width),
        ("focus-ring-offset", &mut target.focus_ring_offset),
        ("check-stroke-width", &mut target.check_stroke_width),
    ] {
        if let Some(value) = number(element, style, name)? {
            if value < 0. {
                return Err(build_error(element, format!("{name} must be nonnegative")));
            }
            *destination = value;
        }
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.));
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.normal.background = value;
        target.hover.background = value;
        target.focus.background = value;
        target.pressed.background = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.normal.border_color = value;
    }
    if let Some(value) = color(element, style, "checked-background")?.flatten() {
        target.selected.background = value;
        target.selected.border_color = value;
    }
    if let Some(value) = color(element, style, "checked-hover-background")?.flatten() {
        target.selected_hover.background = value;
        target.selected_hover.border_color = value;
    }
    if let Some(value) = color(element, style, "check-color")?.flatten() {
        target.selected.check_color = value;
        target.selected_hover.check_color = value;
    }
    if let Some(value) = color(element, style, "indeterminate-color")?.flatten() {
        target.normal.check_color = value;
        target.hover.check_color = value;
        target.focus.check_color = value;
        target.pressed.check_color = value;
    }
    if let Some(value) = color(element, style, "disabled-background")?.flatten() {
        target.disabled.background = value;
    }
    if let Some(value) = color(element, style, "disabled-border-color")?.flatten() {
        target.disabled.border_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled.check_color = value;
        target.disabled.label_color = value;
    }
    if let Some(value) = color(element, style, "focus-ring-color")?.flatten() {
        target.focus_ring_color = value;
    }
    Ok(())
}

/// 解析单选项尺寸与标签颜色，不改变选中值或组内互斥关系。
pub(in crate::declarative::builder) fn apply_radio_button_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::RadioButtonStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = size(element, style)? {
        target.min_size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "spacing")? {
        target.spacing = value.max(0.0);
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.normal.label_color = value;
        target.hover.label_color = value;
        target.focus.label_color = value;
        target.pressed.label_color = value;
        target.selected.label_color = value;
        target.selected_hover.label_color = value;
    }
    for (name, field) in [
        ("checked-background", &mut target.selected.background),
        (
            "checked-hover-background",
            &mut target.selected_hover.background,
        ),
        ("dot-color", &mut target.selected.dot_color),
        ("focus-ring-color", &mut target.focus_ring_color),
    ] {
        if let Some(value) = color(element, style, name)?.flatten() {
            *field = value;
        }
    }
    if let Some(value) = color(element, style, "dot-color")?.flatten() {
        target.selected_hover.dot_color = value;
    }
    for (name, field) in [
        ("focus-ring-width", &mut target.focus_ring_width),
        ("focus-ring-offset", &mut target.focus_ring_offset),
    ] {
        if let Some(value) = number(element, style, name)? {
            *field = value.max(0.0);
        }
    }
    Ok(())
}

/// 按尺寸预设建立临时候选并解析分段样式，不创建条目或修改选择。
pub(in crate::declarative::builder) fn validate_segmented_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    let parameters = builtins::segmented_parameters(element, style)?;
    let mut target = crate::SegmentedStyle::from_theme_size(&Theme::default(), parameters.size);
    apply_segmented_style(element, style, &mut target)
}

/// 解析分段尺寸、内边距和各状态颜色，拒绝不支持的负尺寸。
pub(in crate::declarative::builder) fn apply_segmented_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::SegmentedStyle,
) -> Result<(), DeclarativeError> {
    for (name, target) in [
        ("width", &mut target.min_size.x),
        ("height", &mut target.min_size.y),
    ] {
        if let Some(value) = number(element, style, name)? {
            if value < 0. {
                return Err(build_error(element, format!("{name} must not be negative")));
            }
            *target = value;
        }
    }
    for (name, target) in [
        ("segment-size", &mut target.min_segment_size),
        ("control-padding", &mut target.control_padding),
        ("segment-padding", &mut target.segment_padding),
    ] {
        if let Some(value) = vector(element, style, name)? {
            if value.x < 0. || value.y < 0. {
                return Err(build_error(element, format!("{name} must not be negative")));
            }
            *target = value;
        }
    }
    for (name, target) in [
        ("border-width", &mut target.border_width),
        ("segment-spacing", &mut target.segment_spacing),
        ("segment-border-width", &mut target.segment_border_width),
        ("icon-size", &mut target.icon_size),
        ("icon-gap", &mut target.icon_gap),
        ("focus-ring-width", &mut target.focus_ring_width),
        ("focus-ring-gap", &mut target.focus_ring_gap),
        ("divider-width", &mut target.divider_width),
        ("divider-inset", &mut target.divider_inset),
    ] {
        if let Some(value) = number(element, style, name)? {
            if value < 0. {
                return Err(build_error(element, format!("{name} must not be negative")));
            }
            *target = value;
        }
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.rounding = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "selection-radius")? {
        if value < 0. {
            return Err(build_error(
                element,
                "selection-radius must not be negative",
            ));
        }
        target.selection_rounding = CornerRadii::same(value);
    }
    for (name, target) in [
        ("background", &mut target.background),
        ("color", &mut target.visuals.normal.text),
        ("selected-background", &mut target.visuals.selected.fill),
        ("selected-color", &mut target.visuals.selected.text),
        ("hover-background", &mut target.visuals.hovered.fill),
        ("hover-color", &mut target.visuals.hovered.text),
        ("pressed-background", &mut target.visuals.pressed.fill),
        ("pressed-color", &mut target.visuals.pressed.text),
        ("disabled-background", &mut target.visuals.disabled.fill),
        ("disabled-color", &mut target.visuals.disabled.text),
        ("focus-ring-color", &mut target.focus_ring_color),
        ("divider-color", &mut target.divider_color),
    ] {
        if let Some(value) = color(element, style, name)?.flatten() {
            *target = value;
        }
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "selected-border-color")? {
        target.visuals.selected.border = value;
    }
    // selected-font-weight 与通用 font-weight 同语法，只作用于选中段文字。
    if let Some(raw) = property(element, style, "selected-font-weight") {
        target.selected_font_weight = match raw {
            "regular" | "normal" | "400" => crate::FontWeight::REGULAR,
            "medium" | "500" | "semibold" | "600" | "bold" | "700" => {
                crate::FontWeight::SEMIBOLD
            }
            _ => {
                return Err(build_error(
                    element,
                    "selected-font-weight supports regular/400, medium/500, semibold/600, or bold/700",
                ));
            }
        };
    }
    Ok(())
}

/// 解析轨道、手柄、刻度与提示外观；候选范围和选择值由 Slider 独立管理。
pub(in crate::declarative::builder) fn apply_slider_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::SliderStyle,
) -> Result<(), DeclarativeError> {
    // width/height 是物理轴；只覆盖一轴时，另一轴保持与当前方向匹配的默认值，换肤后亦然。
    if let Some(value) = number(element, style, "width")? {
        if value < 0.0 {
            return Err(build_error(element, "Slider width must not be negative"));
        }
        target.preferred_size.x = value;
    }
    if let Some(value) = number(element, style, "height")? {
        if value < 0.0 {
            return Err(build_error(element, "Slider height must not be negative"));
        }
        target.preferred_size.y = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = color(element, style, "track-color")?.flatten() {
        target.track_color = value;
    }
    if let Some(value) = color(element, style, "fill-color")?.flatten() {
        target.fill_color = value;
    }
    if let Some(value) = color(element, style, "handle-color")?.flatten() {
        target.handle_color = value;
    }
    if let Some(value) = color(element, style, "rail-hover-color")?.flatten() {
        target.rail_hover_color = value;
    }
    if let Some(value) = color(element, style, "fill-hover-color")?.flatten() {
        target.fill_hover_color = value;
    }
    if let Some(value) = color(element, style, "disabled-track-color")?.flatten() {
        target.disabled_track_color = value;
    }
    if let Some(value) = color(element, style, "disabled-fill-color")?.flatten() {
        target.disabled_fill_color = value;
    }
    if let Some(value) = color(element, style, "disabled-handle-border-color")?.flatten() {
        target.disabled_handle_border_color = value;
    }
    if let Some(value) = color(element, style, "handle-active-border-color")?.flatten() {
        target.handle_active_border_color = value;
    }
    if let Some(value) = color(element, style, "handle-hover-color")?.flatten() {
        target.handle_hover_color = value;
    }
    if let Some(value) = color(element, style, "handle-drag-color")?.flatten() {
        target.handle_drag_color = value;
    }
    if let Some(value) = color(element, style, "focus-ring-color")?.flatten() {
        target.focus_ring_color = value;
    }
    if let Some(value) = color(element, style, "tooltip-background")?.flatten() {
        target.tooltip_background = value;
    }
    if let Some(value) = color(element, style, "tooltip-color")?.flatten() {
        target.tooltip_text_color = value;
    }
    if let Some(value) = color(element, style, "mark-color")?.flatten() {
        target.mark_color = value;
    }
    if let Some(value) = color(element, style, "mark-active-color")?.flatten() {
        target.mark_active_color = value;
    }
    if let Some(value) = number(element, style, "track-height")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider track-height must not be negative",
            ));
        }
        target.track_height = value;
    }
    if let Some(value) = number(element, style, "handle-border-width")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider handle-border-width must not be negative",
            ));
        }
        target.handle_border_width = value;
    }
    if let Some(value) = number(element, style, "handle-hover-scale")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider handle-hover-scale must not be negative",
            ));
        }
        target.handle_hover_scale = value;
    }
    if let Some(value) = number(element, style, "handle-hover-border-width")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider handle-hover-border-width must not be negative",
            ));
        }
        target.handle_hover_border_width = value;
    }
    if let Some(value) = number(element, style, "handle-hit-size")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider handle-hit-size must not be negative",
            ));
        }
        target.handle_hit_size = value;
    }
    if let Some(value) = number(element, style, "focus-ring-width")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider focus-ring-width must not be negative",
            ));
        }
        target.focus_ring_width = value;
    }
    if let Some(value) = number(element, style, "focus-ring-gap")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider focus-ring-gap must not be negative",
            ));
        }
        target.focus_ring_gap = value;
    }
    if let Some(value) = number(element, style, "tooltip-font-size")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "Slider tooltip-font-size must not be negative",
            ));
        }
        target.tooltip_font_size = value;
    }
    if let Some(value) = number(element, style, "mark-font-size")? {
        if value <= 0.0 {
            return Err(build_error(
                element,
                "Slider mark-font-size must be positive",
            ));
        }
        target.mark_font_size = value;
    }
    if let Some(value) = number(element, style, "dot-size")? {
        if value < 0.0 {
            return Err(build_error(element, "Slider dot-size must not be negative"));
        }
        target.dot_size = value;
    }
    if let Some(value) = color(element, style, "handle-border-color")? {
        target.handle_border_color = value;
    }
    if let Some(value) = number(element, style, "handle-radius")? {
        if value <= 0.0 {
            return Err(build_error(
                element,
                "Slider handle-radius must be positive",
            ));
        }
        target.handle_shape = crate::SliderHandleShape::Circle { radius: value };
    }
    Ok(())
}

/// 用已解析尺寸建立临时开关样式并执行正式字段校验，不创建 Widget。
pub(in crate::declarative::builder) fn validate_switch_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    let parameters = builtins::switch_parameters(element, style)?;
    let mut target = crate::SwitchStyle::from_theme_size(&Theme::default(), parameters.size);
    apply_switch_style(element, style, &mut target)
}

/// 解析两态轨道、手柄和状态颜色；Checked 绑定与功能参数不由样式解析写入。
pub(in crate::declarative::builder) fn apply_switch_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::SwitchStyle,
) -> Result<(), DeclarativeError> {
    for (name, component) in [
        ("width", &mut target.size.x),
        ("height", &mut target.size.y),
    ] {
        if let Some(value) = number(element, style, name)? {
            if value < 0.0 {
                return Err(build_error(element, format!("{name} must not be negative")));
            }
            *component = value;
        }
    }
    if let Some(value) = color(element, style, "on-color")?.flatten() {
        target.background_on = value;
        target.background_on_hover = value;
    }
    if let Some(value) = color(element, style, "off-color")?.flatten() {
        target.background_off = value;
        target.background_off_hover = value;
    }
    if let Some(value) = color(element, style, "knob-color")?.flatten() {
        target.knob_color = value;
    }
    if let Some(value) = color(element, style, "knob-on-color")?.flatten() {
        target.knob_color_on = value;
    }
    if let Some(value) = number(element, style, "knob-size")? {
        if value < 0.0 {
            return Err(build_error(element, "knob-size must not be negative"));
        }
        target.knob_size = value;
    }
    if let Some(value) = number(element, style, "knob-margin")? {
        if value < 0.0 {
            return Err(build_error(element, "knob-margin must not be negative"));
        }
        target.knob_margin = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.content_font_size = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.content_color = value;
    }
    if let Some(value) = color(element, style, "focus-ring-color")?.flatten() {
        target.focus_ring_color = value;
    }
    for (name, target) in [
        ("content-margin", &mut target.content_margin),
        ("icon-size", &mut target.icon_size),
        ("content-gap", &mut target.content_gap),
        ("focus-ring-width", &mut target.focus_ring_width),
        ("focus-ring-gap", &mut target.focus_ring_gap),
    ] {
        if let Some(value) = number(element, style, name)? {
            if value < 0.0 {
                return Err(build_error(element, format!("{name} must not be negative")));
            }
            *target = value;
        }
    }
    if let Some(value) = number(element, style, "disabled-opacity")? {
        if !(0.0..=1.0).contains(&value) {
            return Err(build_error(
                element,
                "disabled-opacity must be between 0 and 1",
            ));
        }
        target.disabled_opacity = value;
    }
    Ok(())
}

/// 解析补全面板与输入外观，候选数据及当前自由文本保持独立。
pub(in crate::declarative::builder) fn apply_auto_complete_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::AutoCompleteStyle,
) -> Result<(), DeclarativeError> {
    if let Some(size) = size(element, style)? {
        target.input.min_size = size;
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.input.background = value;
        target.input.background_hover = value;
        target.input.background_focus = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.input.text_color = value;
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
        target.input.placeholder_color = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.input.border_color = value;
    }
    if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
        target.input.border_focus = value;
    }
    if let Some(value) = color(element, style, "caret-color")?.flatten() {
        target.input.caret_color = value;
    }
    if let Some(value) = color(element, style, "selection-color")?.flatten() {
        target.input.selection_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.input.font_size = value.max(1.0);
        target.font_size = value.max(1.0);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.input.padding = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.input.corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = color(element, style, "popup-background")?.flatten() {
        target.popup_background = value;
    }
    if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
        target.popup_border = value;
    }
    if let Some(value) = number(element, style, "option-height")? {
        target.option_height = value.max(20.0);
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_background = value;
    }
    if let Some(value) = u64_property(element, style, "max-visible-options")? {
        target.max_visible_options = value.clamp(1, 32) as usize;
    }
    Ok(())
}
