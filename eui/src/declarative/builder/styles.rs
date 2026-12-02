//! 构建与原地主题更新共用的内置样式解析。
use super::*;
use crate::{ImageStyle, MenuStyle, TextInputStyle};

fn element(tag: &str) -> UiElement {
    UiElement {
        source_key: None,
        tag: tag.into(),
        attributes: BTreeMap::new(),
        children: Vec::new(),
        text: String::new(),
    }
}

/// 按内置标签选择只读样式准备器；未知标签返回 None，不按运行控件类型建立第二条分派链。
/// 下层 apply_* 解析函数可逐字段改写候选，错误不负责回滚；准备器必须先用独立候选解析成功再应用。
pub(super) fn adapter(tag: &str) -> Option<WidgetStyleAdapter> {
    match tag {
        #[cfg(feature = "border-beam")]
        "BorderBeam" => Some(super::border_beam::adapter()),
        "Breadcrumb" => Some(WidgetStyleAdapter::typed_with_setter(
            Breadcrumb::style,
            Breadcrumb::set_declarative_style,
            |_, theme| BreadcrumbStyle::from_theme(theme),
            |style, target| apply_breadcrumb_style(&element("Breadcrumb"), style, target),
            Breadcrumb::declarative_style_owned,
        )),
        "Image" => Some(WidgetStyleAdapter::typed_with_setter(
            Image::style,
            Image::set_declarative_style,
            |_, theme| ImageStyle::from_theme(theme),
            |style, target| apply_image_style(&element("Image"), style, target),
            Image::declarative_style_owned,
        )),
        "Badge" => Some(WidgetStyleAdapter::typed_with_setter(
            Badge::style,
            Badge::set_declarative_style,
            |_, theme| BadgeStyle::from_theme(theme),
            |style, target| apply_badge_style(&element("Badge"), style, target),
            Badge::declarative_style_owned,
        )),
        "BadgeRibbon" => Some(WidgetStyleAdapter::typed_with_setter(
            BadgeRibbon::style,
            BadgeRibbon::set_declarative_style,
            |_, theme| BadgeRibbonStyle::from_theme(theme),
            |style, target| apply_badge_ribbon_style(&element("BadgeRibbon"), style, target),
            BadgeRibbon::declarative_style_owned,
        )),
        "Modal" => Some(WidgetStyleAdapter::typed_with_setter(
            Modal::style,
            Modal::set_declarative_style,
            |_, theme| ModalStyle::from_theme(theme),
            |style, target| {
                let element = element("Modal");
                if let Some(value) = color(&element, style, "mask-color")?.flatten() {
                    target.overlay_color = value;
                }
                if let Some(value) = vector(&element, style, "padding")? {
                    target.content_padding = value;
                }
                Ok(())
            },
            Modal::declarative_style_owned,
        )),
        "Frame" => Some(super::frame_style::adapter()),
        "Label" => Some(WidgetStyleAdapter::typed_with_setter(
            Label::style,
            Label::set_declarative_style,
            |_, theme| LabelStyle::from_theme(theme),
            |style, target| apply_label_style(&element("Label"), style, target),
            Label::declarative_style_owned,
        )),
        "Button" => Some(WidgetStyleAdapter::stateful(
            |widget, style, theme, previous| {
                let button = widget
                    .as_any()
                    .downcast_ref::<Button>()
                    .ok_or_else(|| build_error(&element("Button"), "style target mismatch"))?;
                let previous =
                    previous.and_then(|value| value.downcast_ref::<(ButtonStyle, bool)>());
                let owned = previous.is_some_and(|(value, owned)| {
                    *owned || button.declarative_style_owned() || button.style() != value
                });
                let size = match property(&element("Button"), style, "size") {
                    None => None,
                    Some("small") => Some(crate::widgets::ButtonSize::Small),
                    Some("medium" | "middle") => Some(crate::widgets::ButtonSize::Medium),
                    Some("large") => Some(crate::widgets::ButtonSize::Large),
                    _ => return Err(build_error(&element("Button"), "invalid Button size")),
                };
                let mut prepared =
                    ButtonStyle::from_theme_kind(theme, button_kind(&element("Button"), style)?);
                if let Some(size) = size {
                    size.apply(&mut prepared);
                }
                apply_author_button_style(&element("Button"), style, &mut prepared)?;
                if owned {
                    prepared = *button.style();
                }
                let shape = match property(&element("Button"), style, "shape").unwrap_or("default")
                {
                    "default" => crate::widgets::ButtonShape::Default,
                    "circle" => crate::widgets::ButtonShape::Circle,
                    "round" => crate::widgets::ButtonShape::Round,
                    _ => return Err(build_error(&element("Button"), "invalid Button shape")),
                };
                let placement = match property(&element("Button"), style, "icon-placement")
                    .unwrap_or("start")
                {
                    "start" => crate::widgets::ButtonIconPlacement::Start,
                    "end" => crate::widgets::ButtonIconPlacement::End,
                    _ => {
                        return Err(build_error(
                            &element("Button"),
                            "invalid Button icon-placement",
                        ));
                    }
                };
                let danger = bool_property(&element("Button"), style, "danger")?.unwrap_or(false);
                let ghost = bool_property(&element("Button"), style, "ghost")?.unwrap_or(false);
                let block = bool_property(&element("Button"), style, "block")?.unwrap_or(false);
                Ok(PreparedWidgetStyle::new(move |widget| {
                    let button = widget
                        .as_any_mut()
                        .downcast_mut::<Button>()
                        .expect("validated Button");
                    button.set_declarative_style(
                        prepared,
                        size.unwrap_or(crate::widgets::ButtonSize::Medium),
                    );
                    button.set_shape(shape);
                    button.set_icon_placement(placement);
                    button.set_danger(danger);
                    button.set_ghost(ghost);
                    button.set_block(block);
                })
                .with_state((prepared, owned)))
            },
        )),
        "TextInput" => Some(WidgetStyleAdapter::stateful(
            |widget, style, theme, previous| {
                let input = widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .ok_or_else(|| build_error(&element("TextInput"), "style target mismatch"))?;
                let previous =
                    previous.and_then(|value| value.downcast_ref::<(TextInputStyle, bool)>());
                let owned = previous.is_some_and(|(value, owned)| {
                    *owned || input.declarative_style_owned() || input.style() != value
                });
                let element = element("TextInput");
                let size = text_input_size(&element, style)?;
                let variant = text_input_variant(&element, style)?;
                let mut prepared = TextInputStyle::from_theme_with(theme, size, variant);
                apply_text_input_style(&element, style, &mut prepared)?;
                if owned {
                    prepared = *input.style();
                }
                let theme = *theme;
                Ok(PreparedWidgetStyle::new(move |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<TextInput>()
                        .expect("validated TextInput");
                    input.set_declarative_style_with(prepared, size, variant);
                    input.apply_theme(&theme);
                })
                .with_state((prepared, owned)))
            },
        )),
        #[cfg(feature = "time-picker")]
        "TimePicker" => Some(WidgetStyleAdapter::stateful(
            |widget, style, theme, previous| {
                let picker = widget
                    .as_any()
                    .downcast_ref::<TimePicker>()
                    .ok_or_else(|| build_error(&element("TimePicker"), "style target mismatch"))?;
                let previous = previous
                    .and_then(|value| value.downcast_ref::<(crate::TimePickerStyle, bool)>());
                let owned = previous.is_some_and(|(value, owned)| {
                    *owned || picker.declarative_style_owned() || picker.style() != value
                });
                let element = element("TimePicker");
                let size = text_input_size(&element, style)?;
                let variant = text_input_variant(&element, style)?;
                let status = builtins::time_picker_status(&element, style)?;
                let mut prepared = crate::TimePickerStyle::from_theme_with(theme, size, variant);
                apply_time_picker_style(&element, style, &mut prepared)?;
                if owned {
                    prepared = *picker.style();
                }
                Ok(PreparedWidgetStyle::new(move |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<TimePicker>()
                        .expect("validated TimePicker")
                        .set_declarative_style_with(prepared, size, variant, status);
                })
                .with_state((prepared, owned)))
            },
        )),
        #[cfg(feature = "date-picker")]
        "DatePicker" => Some(WidgetStyleAdapter::typed_with_setter(
            DatePicker::style,
            DatePicker::set_declarative_style,
            |_, theme| crate::DatePickerStyle::from_theme(theme),
            |style, target| apply_date_picker_style(&element("DatePicker"), style, target),
            DatePicker::declarative_style_owned,
        )),
        "Select" => Some(WidgetStyleAdapter::typed_with_setter(
            Select::style,
            Select::set_declarative_style,
            |_, theme| crate::SelectStyle::from_theme(theme),
            |style, target| apply_select_style(&element("Select"), style, target),
            Select::declarative_style_owned,
        )),
        #[cfg(feature = "color-picker")]
        "ColorPicker" => Some(WidgetStyleAdapter::typed_with_setter(
            ColorPicker::style,
            ColorPicker::set_declarative_style,
            |picker, theme| {
                let mut style = crate::ColorPickerStyle::from_theme(theme);
                style.trigger_size.y = match picker.size() {
                    ColorPickerSize::Small => 24.0,
                    ColorPickerSize::Middle => 32.0,
                    ColorPickerSize::Large => 40.0,
                };
                style.swatch_size = style.trigger_size.y - 8.0;
                style.trigger_corner_radii = CornerRadii::same(match picker.size() {
                    ColorPickerSize::Small => 4.0,
                    ColorPickerSize::Middle => 6.0,
                    ColorPickerSize::Large => 8.0,
                });
                style.font_size = if picker.size() == ColorPickerSize::Large {
                    16.0
                } else {
                    14.0
                };
                style
            },
            |style, target| apply_color_picker_style(&element("ColorPicker"), style, target),
            ColorPicker::declarative_style_owned,
        )),
        "InputNumber" => Some(WidgetStyleAdapter::typed_with_setter(
            InputNumber::style,
            InputNumber::set_declarative_style,
            |_, theme| crate::InputNumberStyle::from_theme(theme),
            |style, target| apply_input_number_style(&element("InputNumber"), style, target),
            InputNumber::declarative_style_owned,
        )),
        "Dropdown" => Some(
            WidgetStyleAdapter::typed_with_setter(
                Dropdown::style,
                Dropdown::set_declarative_style,
                |_, theme| crate::DropdownStyle::from_theme(theme),
                |style, target| apply_dropdown_style(&element("Dropdown"), style, target),
                Dropdown::declarative_style_owned,
            )
            .and(WidgetStyleAdapter::typed_with_setter(
                |widget: &Dropdown| widget.menu().style(),
                |widget, style| widget.menu_mut().set_declarative_style(style),
                |_, theme| MenuStyle::from_theme(theme),
                |style, target| apply_dropdown_menu_style(&element("Dropdown"), style, target),
                |widget| widget.menu().declarative_style_owned(),
            )),
        ),
        "Menu" => Some(WidgetStyleAdapter::typed_with_setter(
            Menu::style,
            Menu::set_declarative_style,
            |_, theme| crate::MenuStyle::from_theme(theme),
            |style, target| apply_menu_style(&element("Menu"), style, target),
            Menu::declarative_style_owned,
        )),
        "ContextMenu" => Some(WidgetStyleAdapter::typed_with_setter(
            ContextMenu::style,
            ContextMenu::set_declarative_style,
            |_, theme| crate::ContextMenuStyle::from_theme(theme),
            |style, target| apply_context_menu_style(&element("ContextMenu"), style, target),
            ContextMenu::declarative_style_owned,
        )),
        "Collapse" => Some(WidgetStyleAdapter::typed_with_setter(
            Collapse::style,
            Collapse::set_declarative_style,
            |_, theme| crate::CollapseStyle::from_theme(theme),
            |style, target| apply_collapse_style(&element("Collapse"), style, target),
            Collapse::declarative_style_owned,
        )),
        "Drawer" => Some(WidgetStyleAdapter::typed_with_setter(
            Drawer::style,
            Drawer::set_declarative_style,
            |_, theme| crate::DrawerStyle::from_theme(theme),
            |style, target| apply_drawer_style(&element("Drawer"), style, target),
            Drawer::declarative_style_owned,
        )),
        "TabView" => Some(WidgetStyleAdapter::typed_with_setter(
            TabView::style,
            TabView::set_declarative_style,
            |_, theme| crate::TabStyle::from_theme(theme),
            |style, target| apply_tab_view_style(&element("TabView"), style, target),
            TabView::declarative_style_owned,
        )),
        "Icon" => Some(WidgetStyleAdapter::typed_with_setter(
            Icon::style,
            Icon::set_declarative_style,
            |icon, theme| icon.resolved_theme_style(theme),
            |style, target| apply_icon_style(&element("Icon"), style, target),
            Icon::declarative_style_owned,
        )),
        "Text" => Some(WidgetStyleAdapter::typed_with_setter(
            Text::style,
            Text::set_declarative_style,
            |_, theme| crate::TextStyle::from_theme(theme),
            |style, target| apply_text_style(&element("Text"), style, target),
            Text::declarative_style_owned,
        )),
        #[cfg(feature = "math-formula")]
        "MathFormula" => Some(WidgetStyleAdapter::typed_with_setter(
            crate::MathFormula::style,
            crate::MathFormula::set_declarative_style,
            |_, theme| crate::MathFormulaStyle::from_theme(theme),
            |style, target| apply_math_formula_style(&element("MathFormula"), style, target),
            crate::MathFormula::declarative_style_owned,
        )),
        "Typography" => Some(WidgetStyleAdapter::typed_with_setter(
            Typography::style,
            Typography::set_declarative_style,
            |widget, theme| {
                crate::TypographyStyle::from_theme(theme, widget.variant(), widget.tone())
            },
            |style, target| apply_typography_style(&element("Typography"), style, target),
            Typography::declarative_style_owned,
        )),
        "Checkbox" => Some(WidgetStyleAdapter::typed_with_setter(
            Checkbox::style,
            Checkbox::set_declarative_style,
            |_, theme| crate::CheckboxStyle::from_theme(theme),
            |style, target| apply_checkbox_style(&element("Checkbox"), style, target),
            Checkbox::declarative_style_owned,
        )),
        #[cfg(feature = "descriptions")]
        "Descriptions" => Some(WidgetStyleAdapter::typed_with_setter(
            Descriptions::style,
            Descriptions::set_declarative_style,
            |_, theme| DescriptionsStyle::from_theme(theme),
            |style, target| apply_descriptions_style(&element("Descriptions"), style, target),
            Descriptions::declarative_style_owned,
        )),
        "Tooltip" => Some(WidgetStyleAdapter::typed_with_setter(
            Tooltip::style,
            Tooltip::set_declarative_style,
            |_, theme| crate::TooltipStyle::from_theme(theme),
            |style, target| apply_tooltip_style(&element("Tooltip"), style, target),
            Tooltip::declarative_style_owned,
        )),
        "RadioButton" => Some(WidgetStyleAdapter::typed_with_setter(
            RadioButton::style,
            RadioButton::set_declarative_style,
            |_, theme| crate::RadioButtonStyle::from_theme(theme),
            |style, target| apply_radio_button_style(&element("RadioButton"), style, target),
            RadioButton::declarative_style_owned,
        )),
        "Splitter" => Some(WidgetStyleAdapter::stateful(
            |widget, style, theme, previous| {
                let splitter = widget
                    .as_any()
                    .downcast_ref::<Splitter>()
                    .ok_or_else(|| build_error(&element("Splitter"), "style target mismatch"))?;
                let previous =
                    previous.and_then(|value| value.downcast_ref::<(SplitterStyle, bool, u8)>());
                let owned = previous.is_some_and(|(_, owned, _)| *owned)
                    || splitter.declarative_style_owned();
                let element = element("Splitter");
                let mut parameters = builtins::splitter_parameters(&element, style)?;
                let declared = parameters.inherit_undeclared(
                    splitter,
                    style,
                    previous.map_or(0, |(_, _, declared)| *declared),
                );
                let mut prepared = SplitterStyle::from_theme(theme);
                apply_splitter_style(&element, style, &mut prepared)?;
                if owned {
                    prepared = *splitter.style();
                }
                Ok(PreparedWidgetStyle::new(move |widget| {
                    let splitter = widget
                        .as_any_mut()
                        .downcast_mut::<Splitter>()
                        .expect("validated Splitter");
                    parameters.apply(splitter);
                    splitter.set_declarative_style(prepared);
                })
                .with_state((prepared, owned, declared)))
            },
        )),
        "SegmentedControl" => Some(WidgetStyleAdapter::stateful(
            |widget, style, theme, previous| {
                let control = widget
                    .as_any()
                    .downcast_ref::<SegmentedControl>()
                    .ok_or_else(|| {
                        build_error(&element("SegmentedControl"), "style target mismatch")
                    })?;
                let previous = previous
                    .and_then(|value| value.downcast_ref::<(crate::SegmentedStyle, bool, u8)>());
                let owned = previous.is_some_and(|(_, owned, _)| *owned)
                    || control.declarative_style_owned();
                let element = element("SegmentedControl");
                let mut parameters = builtins::segmented_parameters(&element, style)?;
                let declared = parameters.inherit_undeclared(
                    control,
                    style,
                    previous.map_or(0, |(_, _, declared)| *declared),
                );
                let mut prepared = crate::SegmentedStyle::from_theme_size(theme, parameters.size);
                apply_segmented_style(&element, style, &mut prepared)?;
                if owned {
                    prepared = *control.style();
                }
                Ok(PreparedWidgetStyle::new(move |widget| {
                    let control = widget
                        .as_any_mut()
                        .downcast_mut::<SegmentedControl>()
                        .expect("validated SegmentedControl");
                    parameters.apply(control);
                    control.set_declarative_style(prepared);
                })
                .with_state((prepared, owned, declared)))
            },
        )),
        "Slider" => Some(WidgetStyleAdapter::typed_with_setter(
            Slider::style,
            Slider::set_declarative_style,
            |widget, theme| {
                let mut base = crate::SliderStyle::from_theme(theme);
                if widget.orientation() == crate::SliderOrientation::Vertical {
                    base.preferred_size = Vec2::new(base.preferred_size.y, base.preferred_size.x);
                }
                base
            },
            |style, target| apply_slider_style(&element("Slider"), style, target),
            Slider::declarative_style_owned,
        )),
        "Switch" => Some(WidgetStyleAdapter::stateful(
            |widget, style, theme, previous| {
                let control = widget
                    .as_any()
                    .downcast_ref::<Switch>()
                    .ok_or_else(|| build_error(&element("Switch"), "style target mismatch"))?;
                let previous = previous
                    .and_then(|value| value.downcast_ref::<(crate::SwitchStyle, bool, u16)>());
                // set_size 可改变主题管理的尺寸；只有 style_mut/with_style 等显式接管才冻结主题颜色。
                let owned = previous.is_some_and(|(_, owned, _)| *owned)
                    || control.declarative_style_owned();
                let element = element("Switch");
                let mut parameters = builtins::switch_parameters(&element, style)?;
                let declared = parameters.inherit_undeclared(
                    control,
                    style,
                    previous.map_or(0, |(_, _, declared)| *declared),
                );
                let mut prepared = crate::SwitchStyle::from_theme_size(theme, parameters.size);
                apply_switch_style(&element, style, &mut prepared)?;
                if owned {
                    prepared = *control.style();
                }
                Ok(PreparedWidgetStyle::new(move |widget| {
                    let control = widget
                        .as_any_mut()
                        .downcast_mut::<Switch>()
                        .expect("validated Switch");
                    parameters.apply(control);
                    control.set_declarative_style(prepared);
                })
                .with_state((prepared, owned, declared)))
            },
        )),
        "ProgressBar" => Some(
            WidgetStyleAdapter::typed_with_setter(
                ProgressBar::style,
                ProgressBar::set_declarative_style,
                |_, theme| crate::ProgressBarStyle::from_theme(theme),
                |style, target| apply_progress_bar_style(&element("ProgressBar"), style, target),
                ProgressBar::declarative_style_owned,
            )
            .and(progress::adapter()),
        ),
        "Divider" => Some(WidgetStyleAdapter::typed_with_setter(
            Divider::style,
            Divider::set_declarative_style,
            |_, theme| crate::DividerStyle::from_theme(theme),
            |style, target| apply_divider_style(&element("Divider"), style, target),
            Divider::declarative_style_owned,
        )),
        "Popover" => Some(WidgetStyleAdapter::typed_with_setter(
            Popover::style,
            Popover::set_declarative_style,
            |_, theme| crate::PopoverStyle::from_theme(theme),
            |style, target| apply_popover_style(&element("Popover"), style, target),
            Popover::declarative_style_owned,
        )),
        "Popconfirm" => Some(WidgetStyleAdapter::typed_with_setter(
            Popconfirm::style,
            Popconfirm::set_declarative_style,
            |_, theme| crate::PopconfirmStyle::from_theme(theme),
            |style, target| apply_popconfirm_style(&element("Popconfirm"), style, target),
            Popconfirm::declarative_style_owned,
        )),
        "Message" => Some(WidgetStyleAdapter::typed_with_setter(
            Message::style,
            Message::set_declarative_style,
            |_, theme| crate::MessageStyle::from_theme(theme),
            |style, target| apply_message_style(&element("Message"), style, target),
            Message::declarative_style_owned,
        )),
        "DockPanel" => Some(WidgetStyleAdapter::typed_with_setter(
            DockPanel::style,
            DockPanel::set_declarative_style,
            |_, theme| crate::DockPanelStyle::from_theme(theme),
            |style, target| apply_dock_style(&element("DockPanel"), style, target),
            DockPanel::declarative_style_owned,
        )),
        "Panel" => Some(WidgetStyleAdapter::typed_with_setter(
            Panel::style,
            Panel::set_declarative_style,
            |_, theme| crate::widgets::PanelStyle::from_theme(theme),
            |style, target| apply_panel_style(&element("Panel"), style, target),
            Panel::declarative_style_owned,
        )),
        "ScrollView" => Some(WidgetStyleAdapter::typed_with_setter(
            ScrollView::style,
            ScrollView::set_declarative_style,
            |_, theme| crate::widgets::PanelStyle {
                shadow: None,
                ..crate::widgets::PanelStyle::from_theme(theme)
            },
            |style, target| apply_panel_style(&element("ScrollView"), style, target),
            ScrollView::declarative_style_owned,
        )),
        "AutoComplete" => Some(WidgetStyleAdapter::typed_with_setter(
            AutoComplete::style,
            AutoComplete::set_declarative_style,
            |_, theme| crate::AutoCompleteStyle::from_theme(theme),
            |style, target| apply_auto_complete_style(&element("AutoComplete"), style, target),
            AutoComplete::declarative_style_owned,
        )),
        "TreeView" => Some(WidgetStyleAdapter::typed_with_setter(
            TreeView::style,
            TreeView::set_declarative_style,
            |_, theme| TreeViewStyle::from_theme(theme),
            |style, target| apply_tree_view_style(&element("TreeView"), style, target),
            TreeView::declarative_style_owned,
        )),
        "ListView" => Some(WidgetStyleAdapter::typed_with_setter(
            ListView::style,
            ListView::set_declarative_style,
            |_, theme| ListViewStyle::from_theme(theme),
            |style, target| apply_list_view_style(&element("ListView"), style, target),
            ListView::declarative_style_owned,
        )),
        #[cfg(feature = "inspector")]
        "Inspector" => Some(WidgetStyleAdapter::typed_with_setter(
            Inspector::style,
            Inspector::set_declarative_style,
            |_, theme| InspectorStyle::from_theme(theme),
            |style, target| apply_inspector_style(&element("Inspector"), style, target),
            Inspector::declarative_style_owned,
        )),
        _ => None,
    }
}

/// 解析路径项尺寸、间距和交互色，写入传入候选；不改条目 key 或导航目标。
pub(super) fn apply_breadcrumb_style(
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

/// 接受当前支持的 regular／semibold 字重及数值别名，未知字重返回明确错误。
fn font_weight(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<Option<crate::FontWeight>, DeclarativeError> {
    property(element, style, "font-weight")
        .map(|value| match value {
            "regular" | "normal" | "400" => Ok(crate::FontWeight::REGULAR),
            "semibold" | "600" => Ok(crate::FontWeight::SEMIBOLD),
            _ => Err(build_error(
                element,
                "font-weight supports regular/400 or semibold/600",
            )),
        })
        .transpose()
}

/// 解析受支持的按钮类型及兼容 default 别名，未知名称返回错误。
pub(super) fn button_kind(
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
pub(super) fn apply_author_button_style(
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

/// 解析标签的字体、对齐、填充和边框字段；未声明字段沿用传入样式。
pub(super) fn apply_label_style(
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

/// 解析文本输入的尺寸预设；未知尺寸拒绝，不用任意像素值代替预设。
pub(super) fn text_input_size(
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
pub(super) fn text_input_variant(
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
pub(super) fn validate_text_input_style(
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
pub(super) fn apply_text_input_style(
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

/// 组合时间状态及输入预设，复用正式样式解析器做纯校验；不创建控件。
#[cfg(feature = "time-picker")]
pub(super) fn validate_time_picker_style(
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
pub(super) fn apply_time_picker_style(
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
pub(super) fn apply_date_picker_style(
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

/// 解析选择器触发区、搜索区和弹层选项的外观，不重写候选 value。
pub(super) fn apply_select_style(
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

/// 把触发器、色板、通道和预设布局字段写入候选，不替代颜色值校验。
#[cfg(feature = "color-picker")]
pub(super) fn apply_color_picker_style(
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

/// 解析数字框文字、前后缀及步进区域外观；不修改数值或编辑草稿。
pub(super) fn apply_input_number_style(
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

/// 解析下拉触发器本身的样式；菜单浮层外观由独立解析函数负责。
pub(super) fn apply_dropdown_style(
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

/// 解析常驻菜单的行、图标、边框和状态样式，保持菜单条目身份不变。
pub(super) fn apply_menu_style(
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
pub(super) fn apply_context_menu_style(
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
pub(super) fn apply_collapse_style(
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
pub(super) fn apply_drawer_style(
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
pub(super) fn apply_tab_view_style(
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

/// 解析图标显示尺寸和颜色等外观，资源引用的解析仍走图标资源入口。
pub(super) fn apply_icon_style(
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
pub(super) fn apply_text_style(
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
pub(super) fn apply_math_formula_style(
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
pub(super) fn apply_typography_style(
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

/// 解析勾选框图形、标签和交互状态外观；checked 与半选状态单独管理。
pub(super) fn apply_checkbox_style(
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
pub(super) fn apply_radio_button_style(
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

/// 先解析非值配置，再在临时候选上校验分隔样式，不修改运行布局。
pub(super) fn validate_splitter_style(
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
pub(super) fn apply_splitter_style(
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

/// 按尺寸预设建立临时候选并解析分段样式，不创建条目或修改选择。
pub(super) fn validate_segmented_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    let parameters = builtins::segmented_parameters(element, style)?;
    let mut target = crate::SegmentedStyle::from_theme_size(&Theme::default(), parameters.size);
    apply_segmented_style(element, style, &mut target)
}

/// 解析分段尺寸、内边距和各状态颜色，拒绝不支持的负尺寸。
pub(super) fn apply_segmented_style(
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
    Ok(())
}

/// 解析轨道、手柄、刻度与提示外观；候选范围和选择值由 Slider 独立管理。
pub(super) fn apply_slider_style(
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
pub(super) fn validate_switch_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    let parameters = builtins::switch_parameters(element, style)?;
    let mut target = crate::SwitchStyle::from_theme_size(&Theme::default(), parameters.size);
    apply_switch_style(element, style, &mut target)
}

/// 解析两态轨道、手柄和状态颜色；Checked 绑定与功能参数不由样式解析写入。
pub(super) fn apply_switch_style(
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

/// 解析进度条几何及前景／背景，不更新进度数值。
pub(super) fn apply_progress_bar_style(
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
pub(super) fn apply_divider_style(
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

/// 解析提示面板文字、边框及尺寸，不负责显示或关闭提示。
pub(super) fn apply_popover_style(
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
pub(super) fn apply_popconfirm_style(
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
pub(super) fn apply_message_style(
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
pub(super) fn apply_dock_style(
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
pub(super) fn apply_panel_style(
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

/// 解析补全面板与输入外观，候选数据及当前自由文本保持独立。
pub(super) fn apply_auto_complete_style(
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

/// 已支持的样式字段；XML 属性与 CSS 使用相同解析路径。
pub(super) fn supported_fields(tag: &str) -> &'static [&'static str] {
    match tag {
        #[cfg(feature = "border-beam")]
        "BorderBeam" => super::border_beam::FIELDS,
        "Breadcrumb" => &[
            "font-size",
            "height",
            "spacing",
            "padding",
            "min-item-width",
            "max-item-width",
            "corner-radius",
            "text-color",
            "muted-color",
            "hover-color",
            "pressed-color",
            "focus-color",
        ],
        "Image" => &[
            "background",
            "color",
            "min-height",
            "min-width",
            "width",
            "height",
        ],
        "Badge" => &[
            "border-color",
            "border-width",
            "default-color",
            "dot-size",
            "error-color",
            "font-size",
            "horizontal-padding",
            "indicator-height",
            "processing-color",
            "processing-ring-width",
            "small-font-size",
            "small-indicator-height",
            "status-font-size",
            "status-size",
            "status-text-color",
            "status-text-gap",
            "success-color",
            "text-color",
            "warning-color",
        ],
        "BadgeRibbon" => &[
            "corner-radius",
            "fold-darkening",
            "fold-size",
            "font-size",
            "height",
            "horizontal-padding",
            "inset",
            "min-width",
            "overhang",
            "text-color",
        ],
        "Modal" => &["mask-color", "padding"],
        "Frame" => &[
            "padding",
            "outer-margin",
            "background",
            "border-color",
            "border-width",
            "corner-radius",
            "shadow-color",
            "shadow-offset",
            "shadow-blur",
            "shadow-spread",
            "image-tint",
            "sdf-fill",
            "sdf-stroke-color",
            "sdf-stroke-width",
            "sdf-glow-color",
            "sdf-glow-width",
        ],
        "Label" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "font-family",
            "font-weight",
            "text-align",
            "font-size",
            "min-height",
            "min-width",
            "padding",
        ],
        "Button" => &[
            "size",
            "shape",
            "icon-placement",
            "danger",
            "ghost",
            "block",
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "focus-background",
            "font-weight",
            "type",
            "font-size",
            "height",
            "hover-background",
            "hover-color",
            "padding",
            "pressed-background",
            "width",
        ],
        "TextInput" => &[
            "size",
            "variant",
            "hover-border-color",
            "warning-color",
            "background-filled",
            "background-filled-hover",
            "focus-ring-color",
            "focus-ring-error",
            "focus-ring-warning",
            "font-weight",
            "background-disabled",
            "background-read-only",
            "background-hover",
            "background-focus",
            "border-disabled",
            "text-disabled",
            "text-read-only",
            "background",
            "border-color",
            "border-width",
            "caret-color",
            "color",
            "corner-radius",
            "error-color",
            "focus-border-color",
            "font-size",
            "height",
            "padding",
            "placeholder-color",
            "selection-color",
            "width",
        ],
        #[cfg(feature = "time-picker")]
        "TimePicker" => &[
            "size",
            "variant",
            "status",
            "disabled-color",
            "accent-color",
            "muted-color",
            "background",
            "border-color",
            "color",
            "column-width",
            "corner-radius",
            "disabled-background",
            "focus-border-color",
            "font-size",
            "height",
            "hover-background",
            "padding",
            "placeholder-color",
            "popup-background",
            "popup-border-color",
            "row-height",
            "selected-background",
            "visible-rows",
            "width",
        ],
        #[cfg(feature = "date-picker")]
        "DatePicker" => &[
            "accent-color",
            "background",
            "border-color",
            "cell-height",
            "color",
            "corner-radius",
            "disabled-background",
            "disabled-color",
            "focus-border-color",
            "font-size",
            "height",
            "hover-background",
            "muted-color",
            "padding",
            "placeholder-color",
            "popup-background",
            "popup-border-color",
            "popup-width",
            "selected-background",
            "width",
        ],
        "Select" => &[
            "accent-color",
            "background",
            "border-color",
            "color",
            "corner-radius",
            "disabled-background",
            "disabled-color",
            "focus-border-color",
            "font-size",
            "height",
            "hover-background",
            "option-height",
            "padding",
            "placeholder",
            "placeholder-color",
            "popup-background",
            "popup-border-color",
            "popup-width",
            "selected-background",
            "width",
        ],
        #[cfg(feature = "color-picker")]
        "ColorPicker" => &[
            "accent-color",
            "background",
            "border-color",
            "color",
            "corner-radius",
            "disabled-background",
            "disabled-color",
            "focus-border-color",
            "font-size",
            "height",
            "palette-height",
            "popup-background",
            "popup-border-color",
            "popup-width",
            "width",
        ],
        "InputNumber" => &[
            "background",
            "background-disabled",
            "background-focus",
            "background-hover",
            "background-read-only",
            "border-color",
            "border-disabled",
            "color",
            "corner-radius",
            "error-border",
            "focus-border-color",
            "focus-ring-color",
            "font-size",
            "height",
            "padding",
            "border-width",
            "focus-ring-width",
            "spinner-width",
            "text-disabled",
            "text-read-only",
            "width",
        ],
        "Dropdown" => &[
            "chevron-size",
            "popup-background",
            "popup-border-color",
            "popup-color",
            "popup-corner-radius",
            "popup-danger-color",
            "popup-font-size",
            "popup-hover-background",
            "popup-hover-color",
            "popup-item-corner-radius",
            "popup-item-height",
            "popup-item-padding",
            "popup-padding",
            "arrow-size",
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "disabled-background",
            "disabled-color",
            "font-size",
            "height",
            "hover-background",
            "open-background",
            "padding",
            "popup-min-width",
            "popup-offset",
            "width",
        ],
        "Menu" => &[
            "active-bar-color",
            "active-bar-size",
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "danger-color",
            "danger-hover-color",
            "disabled-color",
            "divider-color",
            "font-size",
            "group-color",
            "hover-background",
            "hover-color",
            "inline-indent",
            "item-corner-radius",
            "item-height",
            "item-padding",
            "item-spacing",
            "min-width",
            "padding",
            "popup-background",
            "popup-border-color",
            "popup-border-width",
            "selected-background",
            "selected-color",
        ],
        "ContextMenu" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "disabled-color",
            "font-size",
            "hover-background",
            "item-height",
            "min-width",
            "max-width",
            "padding",
            "item-padding",
            "item-spacing",
            "corner-radius",
            "hover-delay",
            "submenu-grace",
            "separator-height",
            "group-height",
            "shadow",
            "shadow-color",
            "shadow-offset",
            "shadow-blur",
            "shadow-spread",
        ],
        "Collapse" => &[
            "arrow-color",
            "arrow-gap",
            "arrow-size",
            "arrow-stroke-width",
            "background",
            "body-background",
            "body-padding",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "disabled-color",
            "extra-color",
            "extra-font-size",
            "focus-color",
            "font-size",
            "header-background",
            "header-height",
            "header-hover-background",
            "header-padding",
            "icon-color",
            "icon-gap",
            "icon-size",
            "min-width",
        ],
        "Drawer" => &[
            "background",
            "border-color",
            "border-width",
            "close-color",
            "close-hover-background",
            "color",
            "content-padding",
            "corner-radius",
            "default",
            "font-size",
            "header-height",
            "large",
            "mask-color",
            "padding",
            "size",
        ],
        "TabView" => &[
            "active-tab-color",
            "active-text-color",
            "background",
            "bar-background",
            "bar-content-gap",
            "border-color",
            "border-width",
            "content-padding",
            "font-size",
            "hover-tab-color",
            "hover-text-color",
            "inactive-tab-color",
            "inactive-text-color",
            "outer-padding",
            "tab-bar-height",
            "tab-min-width",
            "tab-padding",
            "tab-spacing",
            "tab-vertical-inset",
        ],
        "Icon" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "font-size",
            "icon-size",
            "size",
        ],
        "Text" => &["color", "font-family", "font-size", "line-height"],
        #[cfg(feature = "math-formula")]
        "MathFormula" => &["color", "font-family", "font-size", "formula-align"],
        "Typography" => &[
            "code-background",
            "code-border-color",
            "color",
            "corner-radius",
            "font-family",
            "font-size",
            "line-height",
            "margin-bottom",
            "margin-top",
            "mark-background",
            "padding",
        ],
        "Checkbox" => &[
            "color",
            "font-size",
            "height",
            "padding",
            "spacing",
            "width",
            "box-size",
            "background",
            "border-color",
            "border-width",
            "corner-radius",
            "checked-background",
            "checked-hover-background",
            "check-color",
            "indeterminate-color",
            "disabled-background",
            "disabled-border-color",
            "disabled-color",
            "focus-ring-color",
            "focus-ring-width",
            "focus-ring-offset",
            "check-stroke-width",
        ],
        #[cfg(feature = "descriptions")]
        "Descriptions" => &[
            "background",
            "label-background",
            "border-color",
            "label-color",
            "title-color",
            "font-size",
            "title-font-size",
            "padding",
            "item-gap",
            "title-gap",
            "label-gap",
            "label-ratio",
            "border-width",
        ],
        "Tooltip" => &[
            "background",
            "color",
            "font-size",
            "padding",
            "max-width",
            "corner-radius",
            "gap",
            "arrow-size",
        ],
        "RadioButton" => &[
            "color",
            "font-size",
            "height",
            "padding",
            "spacing",
            "width",
            "checked-background",
            "checked-hover-background",
            "dot-color",
            "focus-ring-color",
            "focus-ring-width",
            "focus-ring-offset",
        ],
        "Splitter" => &[
            "orientation",
            "lazy",
            "disabled",
            "collapse-icons",
            "semantics-label",
            "width",
            "height",
            "bar-size",
            "trigger-size",
            "grip-size",
            "keyboard-step",
            "bar-color",
            "hover-color",
            "active-color",
            "grip-color",
            "focus-color",
        ],
        "SegmentedControl" => &[
            "size",
            "orientation",
            "shape",
            "block",
            "disabled",
            "semantics-label",
            "background",
            "border-color",
            "border-width",
            "corner-radius",
            "selection-radius",
            "color",
            "font-size",
            "height",
            "width",
            "segment-size",
            "control-padding",
            "segment-padding",
            "segment-spacing",
            "segment-border-width",
            "selected-background",
            "selected-color",
            "selected-border-color",
            "hover-background",
            "hover-color",
            "pressed-background",
            "pressed-color",
            "disabled-background",
            "disabled-color",
            "icon-size",
            "icon-gap",
            "focus-ring-color",
            "focus-ring-width",
            "focus-ring-gap",
            "divider-color",
            "divider-width",
            "divider-inset",
        ],
        "Slider" => &[
            "width",
            "height",
            "padding",
            "track-color",
            "fill-color",
            "handle-color",
            "rail-hover-color",
            "fill-hover-color",
            "disabled-track-color",
            "disabled-fill-color",
            "disabled-handle-border-color",
            "handle-active-border-color",
            "handle-hover-color",
            "handle-drag-color",
            "focus-ring-color",
            "tooltip-background",
            "tooltip-color",
            "mark-color",
            "mark-active-color",
            "track-height",
            "handle-border-width",
            "handle-hover-scale",
            "handle-hover-border-width",
            "handle-hit-size",
            "focus-ring-width",
            "focus-ring-gap",
            "tooltip-font-size",
            "mark-font-size",
            "dot-size",
            "handle-border-color",
            "handle-radius",
        ],
        "Switch" => &[
            "size",
            "loading",
            "read-only",
            "checked-text",
            "unchecked-text",
            "checked-icon",
            "unchecked-icon",
            "semantics-label",
            "border-color",
            "border-width",
            "corner-radius",
            "height",
            "knob-color",
            "knob-margin",
            "knob-on-color",
            "knob-size",
            "off-color",
            "on-color",
            "width",
            "font-size",
            "color",
            "content-margin",
            "icon-size",
            "content-gap",
            "disabled-opacity",
            "focus-ring-color",
            "focus-ring-width",
            "focus-ring-gap",
        ],
        "ProgressBar" => &[
            "background",
            "border-color",
            "color",
            "border-width",
            "text-color",
            "font-size",
            "height",
            "width",
            "show-value",
            "type",
            "status",
            "size",
            "show-info",
            "info-text",
            "success-percent",
            "success-color",
            "stroke-color",
            "stroke-colors",
            "stroke-gradient",
            "stroke-width",
            "stroke-linecap",
            "info-placement",
            "info-align",
            "steps",
            "step-gap",
            "gap-degree",
            "gap-placement",
            "gap-position",
            "animate",
        ],
        "Divider" => &["color", "height", "width"],
        "Popover" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "font-size",
            "height",
            "padding",
            "width",
        ],
        "Popconfirm" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "font-size",
            "height",
            "padding",
            "width",
        ],
        "Message" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "error-color",
            "font-size",
            "gap",
            "height",
            "info-color",
            "max-width",
            "min-width",
            "padding",
            "success-color",
            "warning-color",
        ],
        "DockPanel" => &[
            "background",
            "border-color",
            "border-width",
            "corner-radius",
            "padding",
            "splitter-active-color",
            "splitter-color",
            "splitter-highlight-size",
            "splitter-hit-extend",
            "splitter-hover-color",
            "splitter-size",
        ],
        "Panel" => &[
            "background",
            "border-color",
            "border-width",
            "corner-radius",
        ],
        "AutoComplete" => &[
            "caret-color",
            "selection-color",
            "background",
            "border-color",
            "color",
            "corner-radius",
            "focus-border-color",
            "font-size",
            "height",
            "hover-background",
            "max-visible-options",
            "option-height",
            "padding",
            "placeholder-color",
            "popup-background",
            "popup-border-color",
            "width",
        ],
        "TreeView" => &[
            "background",
            "badge-background",
            "badge-color",
            "badge-font-size",
            "badge-padding",
            "border-color",
            "border-width",
            "color",
            "compact",
            "corner-radius",
            "font-size",
            "hover-background",
            "icon-gap",
            "icon-size",
            "indent",
            "indent-guide-color",
            "indent-guide-width",
            "padding",
            "pressed-background",
            "row-height",
            "row-spacing",
            "secondary-color",
            "secondary-font-size",
            "selected-background",
            "toggle-color",
            "toggle-size",
            "toggle-stroke-width",
            "trailing-gap",
        ],
        "ListView" => &[
            "background",
            "border-color",
            "border-width",
            "color",
            "corner-radius",
            "font-size",
            "hover-background",
            "padding",
            "pressed-background",
            "row-height",
            "row-spacing",
            "secondary-color",
            "secondary-font-size",
            "selected",
            "selected-background",
            "selection-indicator-color",
        ],
        #[cfg(feature = "inspector")]
        "Inspector" => &[
            "accent-color",
            "action-button-size",
            "background",
            "border-color",
            "category-background",
            "category-height",
            "description-height",
            "header-background",
            "header-height",
            "label-color",
            "label-width",
            "min-size",
            "muted-color",
            "padding",
            "row-background",
            "row-height",
            "row-spacing",
            "title-color",
            "value-color",
        ],
        _ => &[],
    }
}

/// 解析树行、缩进、展开指示器与选择色，不改节点展开集合或选中身份。
pub(super) fn apply_tree_view_style(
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
pub(super) fn apply_list_view_style(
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
pub(super) fn apply_inspector_style(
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
pub(super) fn apply_image_style(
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
pub(super) fn apply_badge_style(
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
pub(super) fn apply_badge_ribbon_style(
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

/// 只解析 popup 前缀字段到菜单候选，避免触发器颜色覆盖浮层的独立外观。
pub(super) fn apply_dropdown_menu_style(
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

/// 解析提示的绘制样式；尺寸参数必须有限且非负，正文/触发配置由工厂负责。
pub(super) fn apply_tooltip_style(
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
    for (name, field) in [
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
pub(super) fn apply_descriptions_style(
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
