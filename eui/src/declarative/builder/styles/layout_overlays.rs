use super::super::*;
use crate::MenuStyle;

/// 解析路径项尺寸、间距和交互色，写入传入候选；不改条目 key 或导航目标。
pub(in crate::declarative::builder) fn apply_breadcrumb_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut BreadcrumbStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "height")? {
        target.height = value;
    }
    if let Some(value) = number(element, style, "spacing")? {
        target.spacing = value;
    }
    if let Some(value) = number(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "min-item-width")? {
        target.min_item_width = value;
    }
    if let Some(value) = number(element, style, "max-item-width")? {
        target.max_item_width = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radius = value;
    }
    if let Some(Some(value)) = color(element, style, "text-color")? {
        target.text = value;
    }
    if let Some(Some(value)) = color(element, style, "muted-color")? {
        target.muted = value;
    }
    if let Some(Some(value)) = color(element, style, "accent-color")? {
        target.accent = value;
    }
    if let Some(Some(value)) = color(element, style, "hover-color")? {
        target.hover = value;
    }
    if let Some(Some(value)) = color(element, style, "pressed-color")? {
        target.pressed = value;
    }
    if let Some(Some(value)) = color(element, style, "focus-color")? {
        target.focus = value;
    }
    Ok(())
}

/// 解析下拉触发器本身的样式；菜单浮层外观由独立解析函数负责。
pub(in crate::declarative::builder) fn apply_dropdown_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::DropdownStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = size(element, style)? {
        target.size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_text_color = value;
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_background = value;
    }
    if let Some(value) = color(element, style, "open-background")?.flatten() {
        target.open_background = value;
    }
    if let Some(value) = color(element, style, "disabled-background")?.flatten() {
        target.disabled_background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "popup-min-width")? {
        target.popup_min_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "popup-offset")? {
        target.popup_offset = value.max(0.0);
    }
    if let Some(value) = number(element, style, "arrow-size")? {
        target.arrow_size = value.max(0.0);
    }
    if let Some(value) = number(element, style, "chevron-size")? {
        target.chevron_size = value.max(0.0);
    }
    Ok(())
}

/// 只解析 popup 前缀字段到菜单候选，避免触发器颜色覆盖浮层的独立外观。
pub(in crate::declarative::builder) fn apply_dropdown_menu_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut MenuStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "popup-background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "popup-border-color")? {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "popup-color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "popup-hover-background")?.flatten() {
        target.hover_background = value;
    }
    if let Some(value) = color(element, style, "popup-hover-color")?.flatten() {
        target.hover_text_color = value;
    }
    if let Some(value) = color(element, style, "popup-danger-color")?.flatten() {
        target.danger_text_color = value;
        target.danger_hover_color = value;
    }
    if let Some(value) = vector(element, style, "popup-padding")? {
        target.padding = value;
    }
    if let Some(value) = vector(element, style, "popup-item-padding")? {
        target.item_padding = value;
    }
    if let Some(value) = number(element, style, "popup-item-height")? {
        target.item_height = value.max(1.0);
    }
    if let Some(value) = number(element, style, "popup-item-corner-radius")? {
        target.item_corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "popup-corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "popup-font-size")? {
        target.font_size = value.max(1.0);
    }
    Ok(())
}

/// 解析常驻菜单的行、图标、边框和状态样式，保持菜单条目身份不变。
pub(in crate::declarative::builder) fn apply_menu_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::MenuStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = color(element, style, "popup-background")?.flatten() {
        target.popup_background = value;
    }
    if let Some(value) = color(element, style, "popup-border-color")? {
        target.popup_border_color = value;
    }
    if let Some(value) = number(element, style, "popup-border-width")? {
        target.popup_border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "item-corner-radius")? {
        target.item_corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = vector(element, style, "item-padding")? {
        target.item_padding = value;
    }
    if let Some(value) = number(element, style, "item-height")? {
        target.item_height = value.max(1.0);
    }
    if let Some(value) = number(element, style, "item-spacing")? {
        target.item_spacing = value.max(0.0);
    }
    if let Some(value) = number(element, style, "inline-indent")? {
        target.inline_indent = value.max(0.0);
    }
    if let Some(value) = number(element, style, "min-width")? {
        target.min_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_text_color = value;
    }
    if let Some(value) = color(element, style, "group-color")?.flatten() {
        target.group_text_color = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover_background = value;
    }
    if let Some(value) = color(element, style, "hover-color")?.flatten() {
        target.hover_text_color = value;
    }
    if let Some(value) = color(element, style, "selected-background")?.flatten() {
        target.selected_background = value;
    }
    if let Some(value) = color(element, style, "selected-color")?.flatten() {
        target.selected_text_color = value;
    }
    if let Some(value) = color(element, style, "danger-color")?.flatten() {
        target.danger_text_color = value;
    }
    if let Some(value) = color(element, style, "danger-hover-color")?.flatten() {
        target.danger_hover_color = value;
    }
    if let Some(value) = color(element, style, "divider-color")?.flatten() {
        target.divider_color = value;
    }
    if let Some(value) = color(element, style, "active-bar-color")?.flatten() {
        target.active_bar_color = value;
    }
    if let Some(value) = number(element, style, "active-bar-size")? {
        target.active_bar_size = value.max(0.0);
    }
    Ok(())
}

/// 解析临时菜单面板与条目状态样式，不构建或激活菜单数据。
pub(in crate::declarative::builder) fn apply_context_menu_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::ContextMenuStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_text_color = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.highlight_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "item-height")? {
        target.item_height = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.outer_padding = value;
    }
    if let Some(value) = number(element, style, "min-width")? {
        target.min_width = value;
    }
    for (name, field) in [
        ("max-width", &mut target.max_width),
        ("corner-radius", &mut target.corner_radius),
        ("hover-delay", &mut target.hover_delay),
        ("submenu-grace", &mut target.submenu_grace),
        ("separator-height", &mut target.separator_height),
        ("group-height", &mut target.group_height),
        ("item-spacing", &mut target.item_spacing),
    ] {
        if let Some(value) = number(element, style, name)? {
            *field = value;
        }
    }
    if let Some(value) = vector(element, style, "item-padding")? {
        target.item_padding = value;
    }
    let mut shadow = target.shadow.unwrap_or(crate::Shadow::NONE);
    let mut has_shadow_fields = false;
    if let Some(value) = color(element, style, "shadow-color")? {
        shadow.color = value.unwrap_or(math::Color32::transparent());
        has_shadow_fields = true;
    }
    if let Some(value) = vector(element, style, "shadow-offset")? {
        shadow.offset = value;
        has_shadow_fields = true;
    }
    for (name, field) in [
        ("shadow-blur", &mut shadow.blur),
        ("shadow-spread", &mut shadow.spread),
    ] {
        if let Some(value) = number(element, style, name)? {
            *field = value;
            has_shadow_fields = true;
        }
    }
    // 即便最终关闭阴影，也校验作者提供的数值，避免错误值被开关掩盖。
    if has_shadow_fields {
        target.shadow = Some(shadow);
    }
    target
        .validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    if let Some(enabled) = bool_property(element, style, "shadow")? {
        target.shadow = enabled.then_some(shadow);
    }
    Ok(())
}

/// 解析折叠标题、内容、箭头和边框外观；展开集合由控件状态管理。
pub(in crate::declarative::builder) fn apply_collapse_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::CollapseStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "min-width")? {
        target.min_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "header-height")? {
        target.header_height = value.max(1.0);
    }
    if let Some(value) = vector(element, style, "header-padding")? {
        target.header_padding = value;
    }
    if let Some(value) = vector(element, style, "body-padding")? {
        target.body_padding = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "extra-font-size")? {
        target.extra_font_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "arrow-size")? {
        target.arrow_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "arrow-stroke-width")? {
        target.arrow_stroke_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "arrow-gap")? {
        target.arrow_gap = value.max(0.0);
    }
    if let Some(value) = number(element, style, "icon-size")? {
        target.icon_size = value.max(1.0);
    }
    if let Some(value) = number(element, style, "icon-gap")? {
        target.icon_gap = value.max(0.0);
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "header-background")?.flatten() {
        target.header_background = value;
    }
    if let Some(value) = color(element, style, "header-hover-background")?.flatten() {
        target.header_hover_background = value;
    }
    if let Some(value) = color(element, style, "body-background")?.flatten() {
        target.body_background = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = color(element, style, "disabled-color")?.flatten() {
        target.disabled_text_color = value;
    }
    if let Some(value) = color(element, style, "extra-color")?.flatten() {
        target.extra_text_color = value;
    }
    if let Some(value) = color(element, style, "arrow-color")?.flatten() {
        target.arrow_color = value;
    }
    if let Some(value) = color(element, style, "icon-color")?.flatten() {
        target.icon_color = value;
    }
    if let Some(value) = color(element, style, "focus-color")?.flatten() {
        target.focus_color = value;
    }
    Ok(())
}

/// 解析抽屉面板、标题、遮罩与关闭按钮外观，不切换打开状态。
pub(in crate::declarative::builder) fn apply_drawer_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::DrawerStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = property(element, style, "size") {
        let size = match value.to_ascii_lowercase().as_str() {
            "default" => Drawer::DEFAULT_SIZE,
            "large" => Drawer::LARGE_SIZE,
            _ => value
                .parse::<f32>()
                .map_err(|_| build_error(element, "invalid Drawer size"))?,
        };
        if !size.is_finite() || size <= 0.0 {
            return Err(build_error(
                element,
                "Drawer size must be positive and finite",
            ));
        }
        target.size = size.max(target.min_size.max(0.0));
    }

    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "mask-color")?.flatten() {
        target.mask_color = value;
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.title_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.title_font_size = value.max(1.0);
    }
    if let Some(value) = vector(element, style, "content-padding")? {
        target.content_padding = value;
    } else if let Some(value) = vector(element, style, "padding")? {
        target.content_padding = value;
    }
    if let Some(value) = number(element, style, "header-height")? {
        target.header_height = value.max(0.0);
    }
    if let Some(value) = color(element, style, "close-color")?.flatten() {
        target.close_color = value;
    }
    if let Some(value) = color(element, style, "close-hover-background")?.flatten() {
        target.close_hover_background = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    Ok(())
}

/// 解析页签栏与内容区样式，不重建页面或改变选中页。
pub(in crate::declarative::builder) fn apply_tab_view_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::TabStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = vector(element, style, "outer-padding")? {
        target.outer_padding = value;
    }
    if let Some(value) = vector(element, style, "tab-padding")? {
        target.tab_padding = value;
    }
    if let Some(value) = number(element, style, "tab-spacing")? {
        target.tab_spacing = value;
    }
    if let Some(value) = color(element, style, "bar-background")?.flatten() {
        target.bar_background = value;
    }
    if let Some(value) = number(element, style, "bar-content-gap")? {
        target.bar_content_gap = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "tab-min-width")? {
        target.tab_min_width = value;
    }
    if let Some(value) = number(element, style, "tab-bar-height")? {
        target.tab_bar_height = value;
    }
    if let Some(value) = number(element, style, "tab-vertical-inset")? {
        target.tab_vertical_inset = value.max(0.0);
    }
    if let Some(value) = color(element, style, "active-tab-color")?.flatten() {
        target.active_tab_color = value;
    }
    if let Some(value) = color(element, style, "inactive-tab-color")?.flatten() {
        target.inactive_tab_color = value;
    }
    if let Some(value) = color(element, style, "hover-tab-color")?.flatten() {
        target.hover_tab_color = value;
    }
    if let Some(value) = color(element, style, "active-text-color")?.flatten() {
        target.active_text_color = value;
    }
    if let Some(value) = color(element, style, "inactive-text-color")?.flatten() {
        target.inactive_text_color = value;
    }
    if let Some(value) = color(element, style, "hover-text-color")?.flatten() {
        target.hover_text_color = value;
    }
    if let Some(value) = vector(element, style, "content-padding")? {
        target.content_padding = value;
    }
    if let Some(value) = color(element, style, "background")? {
        target.container.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.container.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.container.border_width = value;
    }
    Ok(())
}

/// 先解析非值配置，再在临时候选上校验分隔样式，不修改运行布局。
pub(in crate::declarative::builder) fn validate_splitter_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    builtins::splitter_parameters(element, style)?;
    apply_splitter_style(
        element,
        style,
        &mut SplitterStyle::from_theme(&Theme::default()),
    )
}

/// 校验并写入分隔条、命中区、握柄与键盘步长；键盘步长必须为正。
pub(in crate::declarative::builder) fn apply_splitter_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut SplitterStyle,
) -> Result<(), DeclarativeError> {
    for (name, target) in [
        ("width", &mut target.preferred_size.x),
        ("height", &mut target.preferred_size.y),
        ("bar-size", &mut target.bar_size),
        ("trigger-size", &mut target.trigger_size),
        ("grip-size", &mut target.grip_size),
        ("keyboard-step", &mut target.keyboard_step),
    ] {
        if let Some(value) = number(element, style, name)? {
            if !value.is_finite() || value < 0. || (name == "keyboard-step" && value == 0.) {
                return Err(build_error(
                    element,
                    format!(
                        "{name} must be finite and {}",
                        if name == "keyboard-step" {
                            "positive"
                        } else {
                            "nonnegative"
                        }
                    ),
                ));
            }
            *target = value;
        }
    }
    for (name, target) in [
        ("bar-color", &mut target.bar_color),
        ("hover-color", &mut target.hover_color),
        ("active-color", &mut target.active_color),
        ("grip-color", &mut target.grip_color),
        ("focus-color", &mut target.focus_color),
    ] {
        if let Some(value) = color(element, style, name)? {
            *target = value.unwrap_or_else(Color32::transparent);
        }
    }
    Ok(())
}

/// 解析提示面板文字、边框及尺寸，不负责显示或关闭提示。
pub(in crate::declarative::builder) fn apply_popover_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::PopoverStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = size(element, style)? {
        target.size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background_color = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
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

/// 解析确认面板与动作按钮外观，不执行确认或取消动作。
pub(in crate::declarative::builder) fn apply_popconfirm_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::PopconfirmStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = size(element, style)? {
        target.size = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background_color = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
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

/// 解析消息面板的排版、颜色和布局，不写入消息队列或计时状态。
pub(in crate::declarative::builder) fn apply_message_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::MessageStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = number(element, style, "min-width")? {
        target.min_width = value.max(1.0);
    }
    if let Some(value) = number(element, style, "max-width")? {
        target.max_width = value.max(1.0);
    }
    if let Some(value) = number(element, style, "height")? {
        target.item_height = value.max(20.0);
    }
    if let Some(value) = number(element, style, "gap")? {
        target.gap = value.max(0.0);
    }
    if let Some(value) = number(element, style, "padding")? {
        target.horizontal_padding = value.max(0.0);
    }
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.text_color = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value.max(1.0);
    }
    if let Some(value) = color(element, style, "border-color")?.flatten() {
        target.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value.max(0.0);
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value.max(0.0));
    }
    if let Some(value) = color(element, style, "info-color")?.flatten() {
        target.info_color = value;
    }
    if let Some(value) = color(element, style, "success-color")?.flatten() {
        target.success_color = value;
    }
    if let Some(value) = color(element, style, "warning-color")?.flatten() {
        target.warning_color = value;
    }
    if let Some(value) = color(element, style, "error-color")?.flatten() {
        target.error_color = value;
    }
    Ok(())
}

/// 解析停靠分隔区域和交互色，不改变当前停靠内容及其身份。
pub(in crate::declarative::builder) fn apply_dock_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::DockPanelStyle,
) -> Result<(), DeclarativeError> {
    // 四边内边距由 DockPanel 已校验的 Insets 覆盖拥有；对称内边距仍保留原单值/双值路径。
    if !property(element, style, "padding").is_some_and(|raw| raw.split_whitespace().count() == 4)
        && let Some(value) = vector(element, style, "padding")?
    {
        target.padding = value;
    }
    if let Some(value) = color(element, style, "background")? {
        target.container.background = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.container.border_color = value;
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.container.border_width = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.container.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "splitter-size")? {
        target.splitter_size = value;
    }
    if let Some(value) = number(element, style, "splitter-highlight-size")? {
        target.splitter_highlight_size = value;
    }
    if let Some(value) = number(element, style, "splitter-hit-extend")? {
        target.splitter_hit_extend = value.max(0.0);
    }
    if let Some(Some(value)) = color(element, style, "splitter-color")? {
        target.splitter_color = value;
    }
    if let Some(Some(value)) = color(element, style, "splitter-hover-color")? {
        target.splitter_hover_color = value;
    }
    if let Some(Some(value)) = color(element, style, "splitter-active-color")? {
        target.splitter_active_color = value;
    }
    Ok(())
}

/// 解析 Panel 背景、边框和滚动表现；子树结构与滚动输入仍沿正式容器协议。
pub(in crate::declarative::builder) fn apply_panel_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut crate::widgets::PanelStyle,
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
    Ok(())
}
