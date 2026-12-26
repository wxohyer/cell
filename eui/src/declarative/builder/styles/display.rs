use super::super::*;
use super::font_weight;
use crate::ImageStyle;

/// 解析标签的字体、对齐、填充和边框字段；未声明字段沿用传入样式。
pub(in crate::declarative::builder) fn apply_label_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut LabelStyle,
) -> Result<(), DeclarativeError> {
    if let Some(weight) = font_weight(element, style)? {
        target.font_weight = weight;
    }
    if let Some(value) = property(element, style, "text-align") {
        target.text_align = match value {
            "left" => crate::widgets::HorizontalAlignment::Left,
            "center" => crate::widgets::HorizontalAlignment::Center,
            "right" => crate::widgets::HorizontalAlignment::Right,
            _ => {
                return Err(build_error(
                    element,
                    "text-align supports left, center or right",
                ));
            }
        };
    }
    if let Some(Some(value)) = color(element, style, "color")? {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "background")? {
        target.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = property(element, style, "font-family") {
        target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
            build_error(element, format!("invalid font-family '{value}': {error}"))
        })?);
    }
    let min_width = number(element, style, "min-width")?;
    let min_height = number(element, style, "min-height")?;
    if min_width.is_some() || min_height.is_some() {
        target.min_size = Some(Vec2::new(
            min_width.unwrap_or(0.0),
            min_height.unwrap_or(0.0),
        ));
    }
    Ok(())
}

/// 解析图标显示尺寸和颜色等外观，资源引用的解析仍走图标资源入口。
pub(in crate::declarative::builder) fn apply_icon_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::IconStyle,
) -> Result<(), DeclarativeError> {
    if property(element, style, "icon-size").is_some() && property(element, style, "size").is_some()
    {
        return Err(build_error(
            element,
            "use only one of icon-size and numeric size",
        ));
    }
    if let Some(value) = property(element, style, "icon-size") {
        target.size = f32::from(parse_icon_size(value, element)?.pixels());
    }
    if let Some(value) = number(element, style, "size")? {
        if !value.is_finite() || !(1.0..=512.0).contains(&value) {
            return Err(build_error(
                element,
                "Icon size must be finite and between 1 and 512 logical pixels",
            ));
        }
        target.size = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.color = value;
    }
    if let Some(value) = color(element, style, "background")? {
        target.background_color = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    Ok(())
}

/// 解析基础文字字体与颜色，未指定字段保留调用方的候选基线。
pub(in crate::declarative::builder) fn apply_text_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::TextStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "line-height")? {
        target.line_height = value.max(0.1);
    }
    if let Some(value) = property(element, style, "font-family") {
        target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
            build_error(element, format!("invalid font-family '{value}': {error}"))
        })?);
    }
    Ok(())
}

/// 解析受限公式字号、字体、颜色与对齐，使用公式样式校验拒绝非法度量。
#[cfg(feature = "math-formula")]
pub(in crate::declarative::builder) fn apply_math_formula_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::MathFormulaStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        if !(crate::MATH_FORMULA_MIN_FONT_SIZE..=crate::MATH_FORMULA_MAX_FONT_SIZE).contains(&value)
        {
            return Err(build_error(
                element,
                format!(
                    "font-size must be within {}..{}",
                    crate::MATH_FORMULA_MIN_FONT_SIZE,
                    crate::MATH_FORMULA_MAX_FONT_SIZE
                ),
            ));
        }
        target.font_size = value;
    }
    if let Some(value) = property(element, style, "font-family") {
        target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
            build_error(element, format!("invalid font-family '{value}': {error}"))
        })?);
    }
    if let Some(value) = property(element, style, "formula-align") {
        target.align = match value {
            "start" => crate::MathFormulaAlign::Start,
            "center" => crate::MathFormulaAlign::Center,
            "end" => crate::MathFormulaAlign::End,
            value => {
                return Err(build_error(
                    element,
                    format!("formula-align must be start, center, or end, got '{value}'"),
                ));
            }
        };
    }
    Ok(())
}

/// 解析语义排版的字形、行高和装饰颜色，不把样式更新当成文本编辑。
pub(in crate::declarative::builder) fn apply_typography_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::TypographyStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "line-height")? {
        target.line_height = value.max(0.1);
    }
    if let Some(value) = property(element, style, "font-family") {
        target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
            build_error(element, format!("invalid font-family '{value}': {error}"))
        })?);
    }
    if let Some(value) = number(element, style, "margin-top")? {
        target.margin_top = value.max(0.0);
    }
    if let Some(value) = number(element, style, "margin-bottom")? {
        target.margin_bottom = value.max(0.0);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.inline_padding = value;
    }
    if let Some(value) = color(element, style, "mark-background")?.flatten() {
        target.mark_background = value;
    }
    if let Some(value) = color(element, style, "code-background")?.flatten() {
        target.code_background = value;
    }
    if let Some(value) = color(element, style, "code-border-color")?.flatten() {
        target.code_border = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    Ok(())
}

/// 解析进度条几何及前景／背景，不更新进度数值。
pub(in crate::declarative::builder) fn apply_progress_bar_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::ProgressBarStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "width")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "ProgressBar width must not be negative",
            ));
        }
        target.preferred_size.x = value;
    }
    if let Some(value) = number(element, style, "height")? {
        if value < 0.0 {
            return Err(build_error(
                element,
                "ProgressBar height must not be negative",
            ));
        }
        target.preferred_size.y = value;
    }
    if let Some(value) = progress::color_property(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = progress::color_property(element, style, "color")?.flatten() {
        target.fill_color = value;
    }
    if let Some(value) = progress::color_property(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    if let Some(value) = progress::color_property(element, style, "text-color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = bool_property(element, style, "show-value")? {
        target.show_value = value;
    }
    Ok(())
}

/// 解析分隔线颜色、厚度和间距，不改变父布局的内容身份。
pub(in crate::declarative::builder) fn apply_divider_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::DividerStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.color = Some(value);
    }
    if let Some(value) = number(element, style, "width")? {
        target.length = value.max(0.0);
    }
    if let Some(value) = number(element, style, "height")? {
        target.thickness = value.max(0.0);
    }
    Ok(())
}

/// 解析树行、缩进、展开指示器与选择色，不改节点展开集合或选中身份。
pub(in crate::declarative::builder) fn apply_tree_view_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut TreeViewStyle,
) -> Result<(), DeclarativeError> {
    if bool_property(element, style, "compact")? == Some(true) {
        *target = target.with_compact_layout();
    }
    if let Some(value) = color(element, style, "background")? {
        target.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "row-height")? {
        target.row_height = value;
    }
    if let Some(value) = number(element, style, "row-spacing")? {
        target.row_spacing = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "indent")? {
        target.indent = value.max(0.0);
    }
    if let Some(Some(value)) = color(element, style, "indent-guide-color")? {
        target.indent_guide_color = value;
    }
    if let Some(value) = number(element, style, "indent-guide-width")? {
        target.indent_guide_stroke_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "toggle-size")? {
        target.toggle_size = value.max(1.0);
    }
    if let Some(Some(value)) = color(element, style, "toggle-color")? {
        target.toggle_icon_color = value;
    }
    if let Some(value) = number(element, style, "toggle-stroke-width")? {
        target.toggle_stroke_width = value.max(0.1);
    }
    if let Some(value) = number(element, style, "secondary-font-size")? {
        target.secondary_font_size = value;
    }
    if let Some(value) = number(element, style, "icon-size")? {
        target.icon_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "icon-gap")? {
        target.icon_gap = value.max(0.0);
    }
    if let Some(value) = number(element, style, "trailing-gap")? {
        target.trailing_gap = value.max(0.0);
    }
    if let Some(Some(value)) = color(element, style, "color")? {
        target.text_color = value;
    }
    if let Some(Some(value)) = color(element, style, "secondary-color")? {
        target.secondary_text_color = value;
    }
    if let Some(Some(value)) = color(element, style, "badge-background")? {
        target.badge_background = value;
    }
    if let Some(Some(value)) = color(element, style, "badge-color")? {
        target.badge_text_color = value;
    }
    if let Some(value) = number(element, style, "badge-font-size")? {
        target.badge_font_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "badge-padding")? {
        target.badge_padding = value.max(0.0);
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_color = value;
    }
    if let Some(value) = color(element, style, "selected-background")?.flatten() {
        target.selected_color = value;
    }
    if let Some(value) = color(element, style, "pressed-background")?.flatten() {
        target.pressed_color = value;
    }
    Ok(())
}

/// 解析列表行、辅助文字和选中指示器外观，不重排列表模型。
pub(in crate::declarative::builder) fn apply_list_view_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut ListViewStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "background")? {
        target.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "row-height")? {
        target.row_height = value;
    }
    if let Some(value) = number(element, style, "row-spacing")? {
        target.row_spacing = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "secondary-font-size")? {
        target.secondary_font_size = value;
    }
    if let Some(Some(value)) = color(element, style, "color")? {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "secondary-color")?.flatten() {
        target.secondary_text_color = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_color = value;
    }
    if let Some(value) = color(element, style, "selected-background")?.flatten() {
        target.selected_color = value;
    }
    if let Some(value) = color(element, style, "pressed-background")?.flatten() {
        target.pressed_color = value;
    }
    if let Some(value) = color(element, style, "selection-indicator-color")?.flatten() {
        target.selection_indicator_color = value;
    }

    Ok(())
}

/// 解析属性面板标题、分类、行与动作区样式，不写领域属性值。
#[cfg(feature = "inspector")]
pub(in crate::declarative::builder) fn apply_inspector_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut InspectorStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = vector(element, style, "min-size")? {
        target.min_size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "header-height")? {
        target.header_height = value;
    }
    if let Some(value) = number(element, style, "category-height")? {
        target.category_height = value;
    }
    if let Some(value) = number(element, style, "row-height")? {
        target.row_height = value;
    }
    if let Some(value) = number(element, style, "row-spacing")? {
        target.row_spacing = value;
    }
    if let Some(value) = number(element, style, "label-width")? {
        target.label_width = value;
    }
    if let Some(value) = number(element, style, "description-height")? {
        target.description_height = value;
    }
    if let Some(value) = vector(element, style, "action-button-size")? {
        target.action_button_size = value;
    }
    for (name, slot) in [
        ("background", &mut target.background),
        ("header-background", &mut target.header_background),
        ("category-background", &mut target.category_background),
        ("row-background", &mut target.row_background),
        ("border-color", &mut target.border_color),
        ("title-color", &mut target.title_color),
        ("label-color", &mut target.label_color),
        ("value-color", &mut target.value_color),
        ("muted-color", &mut target.muted_color),
        ("accent-color", &mut target.accent_color),
    ] {
        if let Some(Some(value)) = color(element, style, name)? {
            *slot = value;
        }
    }
    Ok(())
}

/// 解析图片 tint 和背景等外观，图像来源及绘制模式由控件参数管理。
pub(in crate::declarative::builder) fn apply_image_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut ImageStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = size(element, style)? {
        target.desired_size = Some(value);
    }
    let min_width = number(element, style, "min-width")?;
    let min_height = number(element, style, "min-height")?;
    if min_width.is_some() || min_height.is_some() {
        target.min_size = Some(Vec2::new(
            min_width.unwrap_or(0.0),
            min_height.unwrap_or(0.0),
        ));
    }
    if let Some(value) = color(element, style, "background")? {
        target.background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.tint = value;
    }
    Ok(())
}

/// 解析数字／圆点／状态徽标的几何与配色，计数内容不由此函数更新。
pub(in crate::declarative::builder) fn apply_badge_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut BadgeStyle,
) -> Result<(), DeclarativeError> {
    if let Some(Some(value)) = color(element, style, "text-color")? {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(Some(value)) = color(element, style, "success-color")? {
        target.success_color = value;
    }
    if let Some(Some(value)) = color(element, style, "processing-color")? {
        target.processing_color = value;
    }
    if let Some(Some(value)) = color(element, style, "default-color")? {
        target.default_color = value;
    }
    if let Some(Some(value)) = color(element, style, "error-color")? {
        target.error_color = value;
    }
    if let Some(Some(value)) = color(element, style, "warning-color")? {
        target.warning_color = value;
    }
    if let Some(Some(value)) = color(element, style, "status-text-color")? {
        target.status_text_color = value;
    }
    if let Some(value) = number(element, style, "indicator-height")? {
        target.indicator_height = value.max(0.0);
    }
    if let Some(value) = number(element, style, "small-indicator-height")? {
        target.small_indicator_height = value.max(0.0);
    }
    if let Some(value) = number(element, style, "horizontal-padding")? {
        target.horizontal_padding = value.max(0.0);
    }
    if let Some(value) = number(element, style, "dot-size")? {
        target.dot_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "status-size")? {
        target.status_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "status-text-gap")? {
        target.status_text_gap = value.max(0.0);
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "small-font-size")? {
        target.small_font_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "status-font-size")? {
        target.status_font_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "processing-ring-width")? {
        target.processing_ring_width = value.max(0.0);
    }

    Ok(())
}

/// 解析缎带高度、折角、溢出和颜色，保留被包裹内容的布局身份。
pub(in crate::declarative::builder) fn apply_badge_ribbon_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut BadgeRibbonStyle,
) -> Result<(), DeclarativeError> {
    if let Some(Some(value)) = color(element, style, "text-color")? {
        target.text_color = value;
    }
    if let Some(value) = number(element, style, "height")? {
        target.height = value.max(0.0);
    }
    if let Some(value) = number(element, style, "min-width")? {
        target.min_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "horizontal-padding")? {
        target.horizontal_padding = value.max(0.0);
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "inset")? {
        target.inset = value;
    }
    if let Some(value) = number(element, style, "overhang")? {
        target.overhang = value.max(0.0);
    }
    if let Some(value) = number(element, style, "fold-size")? {
        target.fold_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "fold-darkening")? {
        target.fold_darkening = value.clamp(0.0, 1.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radius = value.max(0.0);
    }

    Ok(())
}

/// 解析提示的绘制样式；尺寸参数必须有限且非负，正文/触发配置由工厂负责。
pub(in crate::declarative::builder) fn apply_tooltip_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::TooltipStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    for (name, field) in [
        ("border-width", &mut target.border_width),
        ("font-size", &mut target.font_size),
        ("max-width", &mut target.max_width),
        ("corner-radius", &mut target.corner_radius),
        ("gap", &mut target.gap),
        ("arrow-size", &mut target.arrow_size),
    ] {
        if let Some(value) = number(element, style, name)? {
            if !value.is_finite()
                || value < 0.
                || ((name == "font-size" || name == "max-width") && value == 0.)
            {
                return Err(build_error(
                    element,
                    "Tooltip visual dimensions must be finite and valid",
                ));
            }
            *field = value;
        }
    }
    if let Some(value) = vector(element, style, "padding")? {
        if !value.x.is_finite() || !value.y.is_finite() || value.x < 0. || value.y < 0. {
            return Err(build_error(
                element,
                "Tooltip padding must be finite and nonnegative",
            ));
        }
        target.padding = value;
    }
    Ok(())
}

/// 解析详情网格绘制与测量参数；不重建真实内容，也不更改字段值。
#[cfg(feature = "descriptions")]
pub(in crate::declarative::builder) fn apply_descriptions_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut DescriptionsStyle,
) -> Result<(), DeclarativeError> {
    for (name, field) in [
        ("background", &mut target.background),
        ("label-background", &mut target.label_background),
        ("border-color", &mut target.border_color),
        ("label-color", &mut target.label_color),
        ("title-color", &mut target.title_color),
    ] {
        if let Some(value) = color(element, style, name)?.flatten() {
            *field = value;
        }
    }
    for (name, field) in [
        ("font-size", &mut target.font_size),
        ("title-font-size", &mut target.title_font_size),
        ("item-gap", &mut target.item_gap),
        ("title-gap", &mut target.title_gap),
        ("label-gap", &mut target.label_gap),
        ("label-ratio", &mut target.label_ratio),
        ("border-width", &mut target.border_width),
    ] {
        if let Some(value) = number(element, style, name)? {
            if !value.is_finite()
                || value < 0.
                || ((name == "font-size" || name == "title-font-size") && value == 0.)
                || (name == "label-ratio" && !(0.05..=0.95).contains(&value))
            {
                return Err(build_error(element, format!("invalid Descriptions {name}")));
            }
            *field = value;
        }
    }
    if let Some(value) = vector(element, style, "padding")? {
        if !value.x.is_finite() || !value.y.is_finite() || value.x < 0. || value.y < 0. {
            return Err(build_error(element, "invalid Descriptions padding"));
        }
        target.padding = value;
    }
    Ok(())
}
