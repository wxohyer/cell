use super::super::*;
use super::display::*;
use super::inputs::*;
use super::layout_overlays::*;
#[cfg(any(
    feature = "time-picker",
    feature = "date-picker",
    feature = "color-picker"
))]
use super::pickers::*;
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
pub(in crate::declarative::builder) fn adapter(tag: &str) -> Option<WidgetStyleAdapter> {
    match tag {
        #[cfg(feature = "border-beam")]
        "BorderBeam" => Some(super::super::border_beam::adapter()),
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
        "Frame" => Some(super::super::frame_style::adapter()),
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
                let text_align = match property(&element("Button"), style, "text-align")
                    .unwrap_or("center")
                {
                    "left" => crate::widgets::HorizontalAlignment::Left,
                    "center" => crate::widgets::HorizontalAlignment::Center,
                    "right" => crate::widgets::HorizontalAlignment::Right,
                    _ => {
                        return Err(build_error(
                            &element("Button"),
                            "invalid Button text-align",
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
                    button.set_text_align(text_align);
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
