//! 声明式属性、图标、颜色、树节点、菜单项与徽章等纯解析辅助函数。

#[cfg(feature = "inspector")]
use std::collections::HashSet;
use std::sync::Arc;

use cell_graphics::SvgIcon;
use math::{Color32, CornerRadii, Vec2};

use crate::{
    FrameRole, IconRef, IconSize, Margin, NineSlice,
    layout::{DockItem, DockSize},
    widgets::{
        BadgeRibbonPlacement, BadgeSize, BadgeStatus, ButtonStyle, ButtonVisual,
        DropdownPlacement, ListItem, MenuEntry, NavigationMenuGroup, NavigationMenuItem,
        NavigationSubMenu, TreeNode, WidgetRef,
    },
};
#[cfg(feature = "inspector")]
use crate::widgets::{InspectorCategory, InspectorProperty, InspectorValue};

use super::super::{DeclarativeError, ResolvedStyle, UiElement};
use super::{BindingProperty, WidgetBindingAdapter, WidgetChildPolicy, WidgetDescriptor};
use crate::UiSurfacePolicy;

pub(super) type ParsedBinding<'a> = (&'a str, BindingProperty, WidgetBindingAdapter);
pub(super) type ParsedMetadata<'a> = (Option<ParsedBinding<'a>>, Option<&'a str>, UiSurfacePolicy);
pub(super) fn parse_metadata<'a>(
    element: &'a UiElement,
    descriptor: &WidgetDescriptor,
    binding_adapter: Option<WidgetBindingAdapter>,
) -> Result<ParsedMetadata<'a>, DeclarativeError> {
    let binding = if let Some(path) = element.attribute("bind") {
        let property = match element.attribute("bind-property") {
            Some("text") => BindingProperty::Text,
            Some("value") => BindingProperty::Value,
            Some("checked") => BindingProperty::Checked,
            Some("selected") => BindingProperty::Selected,
            Some("icon-ref") => BindingProperty::IconRef,
            Some("open") => BindingProperty::Open,
            Some(value) => {
                return Err(build_error(
                    element,
                    format!("unknown bind-property '{value}'"),
                ));
            }
            None => descriptor
                .default_binding
                .ok_or_else(|| build_error(element, "bind requires an explicit bind-property"))?,
        };
        if !descriptor.binding_properties.contains(&property) {
            return Err(build_error(
                element,
                format!(
                    "{} does not support the {:?} binding property",
                    descriptor.tag, property
                ),
            ));
        }
        let adapter = binding_adapter.ok_or_else(|| {
            build_error(
                element,
                format!(
                    "{} declares binding metadata without an adapter",
                    descriptor.tag
                ),
            )
        })?;
        Some((path, property, adapter))
    } else {
        None
    };
    if element.attribute("on-click").is_some() && element.attribute("on-activate").is_some() {
        return Err(build_error(
            element,
            "use only one of on-click or on-activate",
        ));
    }
    let command = element
        .attribute("on-click")
        .or_else(|| element.attribute("on-activate"));
    Ok((binding, command, descriptor.render_surface_policy(element)?))
}

pub(super) fn reject_surface_style(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(), DeclarativeError> {
    if style
        .sources()
        .contains_key(WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE)
    {
        return Err(build_error(element, "render-surface is a widget attribute"));
    }
    Ok(())
}
/// 在调用工厂前校验描述合同中的子节点数量；KeyedMultiple 的数据行由父工厂继续校验。
pub(super) fn validate_child_count(
    element: &UiElement,
    policy: WidgetChildPolicy,
) -> Result<(), DeclarativeError> {
    validate_child_count_value(element, policy, element.children.len())
}

pub(super) fn validate_child_count_value(
    element: &UiElement,
    policy: WidgetChildPolicy,
    count: usize,
) -> Result<(), DeclarativeError> {
    let valid = match policy {
        WidgetChildPolicy::None => count == 0,
        WidgetChildPolicy::Single => count == 1,
        WidgetChildPolicy::OptionalSingle => count <= 1,
        WidgetChildPolicy::Multiple | WidgetChildPolicy::KeyedMultiple => true,
    };
    if valid {
        return Ok(());
    }
    let expectation = match policy {
        WidgetChildPolicy::None => "no children",
        WidgetChildPolicy::Single => "exactly one child",
        WidgetChildPolicy::OptionalSingle => "at most one child",
        WidgetChildPolicy::Multiple | WidgetChildPolicy::KeyedMultiple => unreachable!(),
    };
    Err(build_error(
        element,
        format!("{} accepts {expectation}, got {count}", element.tag),
    ))
}

#[cfg(feature = "inspector")]

pub(super) fn build_inspector_category(
    element: &UiElement,
    property_keys: &mut HashSet<String>,
) -> Result<InspectorCategory, DeclarativeError> {
    let key = element
        .attribute("key")
        .ok_or_else(|| build_error(element, "InspectorCategory requires a key"))?;
    let label = element.attribute("label").unwrap_or(key);
    let mut category = InspectorCategory::new(key, label)
        .with_expanded(bool_attribute(element, "expanded")?.unwrap_or(true));
    for child in &element.children {
        if child.tag != "InspectorProperty" && child.tag != "Property" {
            return Err(build_error(
                child,
                "InspectorCategory only accepts InspectorProperty children",
            ));
        }
        let property = build_inspector_property(child)?;
        if !property_keys.insert(property.key.clone()) {
            return Err(build_error(
                child,
                format!("duplicate Inspector property key '{}'", property.key),
            ));
        }
        category.properties.push(property);
    }
    Ok(category)
}

#[cfg(feature = "inspector")]

pub(super) fn build_inspector_property(element: &UiElement) -> Result<InspectorProperty, DeclarativeError> {
    let key = element
        .attribute("key")
        .ok_or_else(|| build_error(element, "InspectorProperty requires a key"))?;
    let label = element.attribute("label").unwrap_or(key);
    let value_type = element.attribute("type").unwrap_or("text");
    let options = element
        .attribute("options")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let raw_value = element
        .attribute("value")
        .unwrap_or_else(|| element.text.trim());
    let value = parse_inspector_value(value_type, raw_value, &options, element)?;
    let mut property = InspectorProperty::new(key, label, value);
    if let Some(description) = element.attribute("description") {
        property = property.with_description(description);
    }
    if let Some(default) = element.attribute("default") {
        property = property.with_default(parse_inspector_value(
            value_type, default, &options, element,
        )?);
    }
    property = property
        .with_range(
            element
                .attribute("min")
                .map(|value| parse_inspector_number(value, element, "min"))
                .transpose()?,
            element
                .attribute("max")
                .map(|value| parse_inspector_number(value, element, "max"))
                .transpose()?,
        )
        .with_step(
            element
                .attribute("step")
                .map(|value| parse_inspector_number(value, element, "step"))
                .transpose()?
                .unwrap_or(1.0),
        )
        .with_favorite(bool_attribute(element, "favorite")?.unwrap_or(false))
        .with_advanced(bool_attribute(element, "advanced")?.unwrap_or(false))
        .with_enabled(!bool_attribute(element, "disabled")?.unwrap_or(false));
    Ok(property)
}

#[cfg(feature = "inspector")]

pub(super) fn parse_inspector_value(
    value_type: &str,
    raw: &str,
    options: &[String],
    element: &UiElement,
) -> Result<InspectorValue, DeclarativeError> {
    match value_type {
        "text" => Ok(InspectorValue::Text(raw.to_owned())),
        "readonly" => Ok(InspectorValue::ReadOnly(raw.to_owned())),
        "number" => Ok(InspectorValue::Number(parse_inspector_number(
            raw, element, "value",
        )?)),
        "boolean" => Ok(InspectorValue::Boolean(parse_bool(raw, element, "value")?)),
        "vector2" => {
            let values = parse_inspector_numbers(raw, element, 2)?;
            Ok(InspectorValue::Vector2([values[0], values[1]]))
        }
        "vector3" => {
            let values = parse_inspector_numbers(raw, element, 3)?;
            Ok(InspectorValue::Vector3([values[0], values[1], values[2]]))
        }
        "choice" => {
            if options.is_empty() {
                return Err(build_error(
                    element,
                    "choice InspectorProperty requires comma-separated options",
                ));
            }
            let selected = raw.parse::<usize>().map_err(|_| {
                build_error(element, "choice InspectorProperty value must be an index")
            })?;
            if selected >= options.len() {
                return Err(build_error(
                    element,
                    "choice InspectorProperty value exceeds its options",
                ));
            }
            Ok(InspectorValue::Choice {
                selected,
                options: options.to_vec(),
            })
        }
        value => Err(build_error(
            element,
            format!(
                "InspectorProperty type must be text, readonly, number, boolean, vector2, vector3 or choice, got '{value}'"
            ),
        )),
    }
}

#[cfg(feature = "inspector")]

pub(super) fn parse_inspector_number(
    raw: &str,
    element: &UiElement,
    name: &str,
) -> Result<f64, DeclarativeError> {
    let value = raw
        .parse::<f64>()
        .map_err(|_| build_error(element, format!("'{name}' must be a finite number")))?;
    if !value.is_finite() {
        return Err(build_error(
            element,
            format!("'{name}' must be a finite number"),
        ));
    }
    Ok(value)
}

#[cfg(feature = "inspector")]

pub(super) fn parse_inspector_numbers(
    raw: &str,
    element: &UiElement,
    expected: usize,
) -> Result<Vec<f64>, DeclarativeError> {
    let values = raw
        .split([',', ' '])
        .filter(|value| !value.is_empty())
        .map(|value| parse_inspector_number(value, element, "value"))
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() != expected {
        return Err(build_error(
            element,
            format!("InspectorProperty value requires {expected} numbers"),
        ));
    }
    Ok(values)
}

pub(super) fn build_dock_item(element: &UiElement, widget: WidgetRef) -> Result<DockItem, DeclarativeError> {
    let size = match element.attribute("size").unwrap_or("auto") {
        "auto" => DockSize::Pixels(widget.preferred_size().x.max(widget.preferred_size().y)),
        value if value.ends_with("fr") => {
            DockSize::Fraction(parse_number(value.trim_end_matches("fr"), element, "size")?)
        }
        value => DockSize::Pixels(parse_number(value, element, "size")?),
    };
    let mut item = DockItem::with_widget(widget, size);
    if let Some(value) = float_attribute(element, "min-size")? {
        item = item.min_size(value);
    }
    if let Some(value) = float_attribute(element, "max-size")? {
        item = item.max_size(Some(value));
    }
    if let Some(value) = bool_attribute(element, "resizable")? {
        item = item.resizable(value);
    }
    Ok(item)
}

pub(super) fn apply_button_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut ButtonStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.normal.background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.normal.text_color = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.normal.border_color = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover.background = value;
    }
    if let Some(value) = color(element, style, "hover-color")?.flatten() {
        target.hover.text_color = value;
    }
    if let Some(value) = color(element, style, "focus-background")?.flatten() {
        target.focus.background = value;
    }
    if let Some(value) = color(element, style, "pressed-background")?.flatten() {
        target.pressed.background = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = number(element, style, "width")? {
        target.min_size.x = value.max(0.0);
    }
    if let Some(value) = number(element, style, "height")? {
        target.min_size.y = value.max(0.0);
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    // 只有显式声明的普通态视觉才级联到未声明交互态；仅设置尺寸时仍保留主题各状态颜色。
    let normal_visual = has_any_property(element, style, &["background", "color", "border-color"]);
    if normal_visual && property(element, style, "hover-background").is_none() {
        target.hover = ButtonVisual { ..target.normal };
    }
    if normal_visual && property(element, style, "focus-background").is_none() {
        target.focus = target.hover;
    }
    if normal_visual && property(element, style, "pressed-background").is_none() {
        target.pressed = target.hover;
    }
    Ok(())
}

pub(super) fn only_child(element: &UiElement) -> Result<&UiElement, DeclarativeError> {
    only_child_in(element, &element.children)
}

pub(super) fn only_child_in<'a>(
    element: &UiElement,
    children: &'a [UiElement],
) -> Result<&'a UiElement, DeclarativeError> {
    if children.len() != 1 {
        return Err(build_error(
            element,
            format!("expected exactly one child, got {}", children.len()),
        ));
    }
    Ok(&children[0])
}

pub(super) fn build_tree_node(element: &UiElement) -> Result<TreeNode, DeclarativeError> {
    if element.tag != "TreeNode" {
        return Err(build_error(
            element,
            "TreeView children must use <TreeNode>",
        ));
    }
    reject_item_binding(element)?;
    let mut node = TreeNode::new(
        element
            .attribute("label")
            .filter(|value| !value.is_empty())
            .unwrap_or(element.text.as_str()),
    );
    if let Some(key) = element.attribute("key") {
        node.key = key.to_owned();
    }
    node.secondary = element.attribute("secondary").map(str::to_owned);
    node.badge = element.attribute("badge").map(str::to_owned);
    node.tooltip = element.attribute("tooltip").map(str::to_owned);
    if element.attribute("icon").is_some() && element.attribute("icon-ref").is_some() {
        return Err(build_error(element, "use only one of icon and icon-ref"));
    }
    node.icon = match element.attribute("icon-ref") {
        Some(value) => {
            parse_icon_reference(value, element, "icon-ref")?.map(crate::widgets::TreeNodeIcon::Ref)
        }
        None => element
            .attribute("icon")
            .map(|icon| crate::widgets::TreeNodeIcon::glyph(icon.to_owned())),
    };
    node.expanded_icon = element
        .attribute("expanded-icon-ref")
        .map(|value| parse_icon_reference(value, element, "expanded-icon-ref"))
        .transpose()?
        .flatten()
        .map(crate::widgets::TreeNodeIcon::Ref);
    node.expanded = bool_attribute(element, "expanded")?.unwrap_or(true);
    node.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
    for child in &element.children {
        node.add_child(build_tree_node(child)?);
    }
    Ok(node)
}

pub(super) fn build_list_item(element: &UiElement) -> Result<ListItem, DeclarativeError> {
    if element.tag != "ListItem" {
        return Err(build_error(
            element,
            "ListView children must use <ListItem>",
        ));
    }
    let label = element
        .attribute("label")
        .filter(|value| !value.is_empty())
        .unwrap_or(element.text.as_str());
    if label.trim().is_empty() {
        return Err(build_error(element, "ListItem requires a non-empty label"));
    }
    let key = element
        .attribute("key")
        .filter(|value| !value.is_empty())
        .unwrap_or(label);
    let mut item = ListItem::new(label).with_key(key);
    if let Some(secondary) = element
        .attribute("secondary")
        .filter(|value| !value.is_empty())
    {
        item = item.with_secondary(secondary);
    }
    item.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
    Ok(item)
}

pub(super) fn element_text(element: &UiElement) -> String {
    element
        .attribute("text")
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| element.text.clone())
}

/// 拒绝将 bind 写在父工厂消费的数据条目上，避免登记不存在的独立 Widget。
pub(super) fn reject_item_binding(element: &UiElement) -> Result<(), DeclarativeError> {
    if element.attribute("bind").is_some() || element.attribute("bind-property").is_some() {
        return Err(build_error(
            element,
            format!(
                "{} is a keyed item, not a bindable Widget; update it through its host",
                element.tag
            ),
        ));
    }
    Ok(())
}

pub(super) fn parse_icon_reference(
    value: &str,
    element: &UiElement,
    property: &str,
) -> Result<Option<IconRef>, DeclarativeError> {
    if value.is_empty() {
        return Ok(None);
    }
    IconRef::parse(value)
        .map(Some)
        .map_err(|error| build_error(element, format!("invalid {property}: {error}")))
}

pub(super) fn parse_icon_size(value: &str, element: &UiElement) -> Result<IconSize, DeclarativeError> {
    match value {
        "sm" => Ok(IconSize::Sm),
        "md" => Ok(IconSize::Md),
        "lg" => Ok(IconSize::Lg),
        "xl" => Ok(IconSize::Xl),
        _ => Err(build_error(
            element,
            format!("icon-size must be sm, md, lg, or xl, got '{value}'"),
        )),
    }
}

pub(super) fn property<'a>(element: &'a UiElement, style: &'a ResolvedStyle, name: &str) -> Option<&'a str> {
    element.attribute(name).or_else(|| style.get(name))
}

pub(super) fn has_any_property(element: &UiElement, style: &ResolvedStyle, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| property(element, style, name).is_some())
}

pub(super) fn number(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<f32>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_number(value, element, name))
        .transpose()
}

// 作者数值不经过布局的 f32 解析器，避免丢失数值精度。
pub(super) fn number_f64(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<f64>, DeclarativeError> {
    property(element, style, name)
        .map(|value| {
            value
                .trim()
                .trim_end_matches("px")
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| {
                    build_error(
                        element,
                        format!("'{name}' must be a finite number, got '{value}'"),
                    )
                })
        })
        .transpose()
}

pub(super) fn vector(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Vec2>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_vector(value, element, name))
        .transpose()
}

pub(super) fn margin(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Margin>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_margin(value, element, name))
        .transpose()
}

pub(super) fn optional_vector(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Vec2>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_ordered_pair(value, element, name))
        .transpose()
}

pub(super) fn size(element: &UiElement, style: &ResolvedStyle) -> Result<Option<Vec2>, DeclarativeError> {
    let width = number(element, style, "width")?;
    let height = number(element, style, "height")?;
    Ok(if width.is_some() || height.is_some() {
        Some(Vec2::new(width.unwrap_or(0.0), height.unwrap_or(0.0)))
    } else {
        None
    })
}

pub(super) fn color(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Option<Color32>>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_color(value, element, name))
        .transpose()
}

pub(super) fn parse_registered_header_icon(
    element: &UiElement,
) -> Result<Option<crate::IconRef>, DeclarativeError> {
    reject_item_binding(element)?;
    let Some(value) = element.attribute("icon-ref") else {
        return Ok(None);
    };
    if ["icon", "icon-path", "svg-path"]
        .iter()
        .any(|key| element.attribute(key).is_some())
    {
        return Err(build_error(
            element,
            "icon-ref cannot be combined with icon, icon-path, or svg-path",
        ));
    }
    parse_icon_reference(value, element, "icon-ref")
}

pub(super) fn parse_menu_entry(element: &UiElement) -> Result<MenuEntry, DeclarativeError> {
    match element.tag.as_str() {
        "MenuItem" => {
            let key = element
                .attribute("key")
                .ok_or_else(|| build_error(element, "MenuItem requires a key"))?;
            let label = element
                .attribute("label")
                .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()))
                .ok_or_else(|| build_error(element, "MenuItem requires a label"))?;
            let mut item = NavigationMenuItem::new(key, label);
            item.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
            item.danger = bool_attribute(element, "danger")?.unwrap_or(false);
            item.icon = element.attribute("icon").map(str::to_owned);
            item.icon_ref = parse_registered_header_icon(element)?;
            item.extra = element.attribute("extra").map(str::to_owned);
            Ok(MenuEntry::Item(item))
        }
        "SubMenu" => {
            let key = element
                .attribute("key")
                .ok_or_else(|| build_error(element, "SubMenu requires a key"))?;
            let label = element
                .attribute("label")
                .ok_or_else(|| build_error(element, "SubMenu requires a label"))?;
            let mut submenu = NavigationSubMenu::new(key, label);
            submenu.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
            submenu.open = bool_attribute(element, "open")?.unwrap_or(false);
            submenu.icon_ref = parse_registered_header_icon(element)?;
            for child in &element.children {
                submenu.children.push(parse_menu_entry(child)?);
            }
            Ok(MenuEntry::SubMenu(submenu))
        }
        "MenuGroup" => {
            let label = element
                .attribute("label")
                .ok_or_else(|| build_error(element, "MenuGroup requires a label"))?;
            let mut group = NavigationMenuGroup::new(label);
            for child in &element.children {
                group.children.push(parse_menu_entry(child)?);
            }
            Ok(MenuEntry::Group(group))
        }
        "MenuDivider" => Ok(MenuEntry::Divider),
        _ => Err(build_error(
            element,
            "Menu accepts MenuItem, SubMenu, MenuGroup, and MenuDivider children",
        )),
    }
}

pub(super) fn parse_dropdown_placement(
    value: &str,
    element: &UiElement,
) -> Result<DropdownPlacement, DeclarativeError> {
    let placement = match value {
        "top" => DropdownPlacement::Top,
        "top-left" | "topLeft" => DropdownPlacement::TopLeft,
        "top-right" | "topRight" => DropdownPlacement::TopRight,
        "bottom" => DropdownPlacement::Bottom,
        "bottom-left" | "bottomLeft" => DropdownPlacement::BottomLeft,
        "bottom-right" | "bottomRight" => DropdownPlacement::BottomRight,
        "left" => DropdownPlacement::Left,
        "left-top" | "leftTop" => DropdownPlacement::LeftTop,
        "left-bottom" | "leftBottom" => DropdownPlacement::LeftBottom,
        "right" => DropdownPlacement::Right,
        "right-top" | "rightTop" => DropdownPlacement::RightTop,
        "right-bottom" | "rightBottom" => DropdownPlacement::RightBottom,
        _ => {
            return Err(build_error(
                element,
                format!("unsupported Dropdown placement '{value}'"),
            ));
        }
    };
    Ok(placement)
}

pub(super) fn bool_property(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<bool>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_bool(value, element, name))
        .transpose()
}

pub(super) fn u64_property(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<u64>, DeclarativeError> {
    property(element, style, name)
        .map(|value| {
            value.trim().parse::<u64>().map_err(|_| {
                build_error(
                    element,
                    format!("'{name}' must be a non-negative integer, got '{value}'"),
                )
            })
        })
        .transpose()
}

pub(super) fn parse_badge_size(value: &str, element: &UiElement) -> Result<BadgeSize, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "medium" | "default" => Ok(BadgeSize::Medium),
        "small" => Ok(BadgeSize::Small),
        _ => Err(build_error(
            element,
            format!("unsupported Badge size '{value}'"),
        )),
    }
}

pub(super) fn parse_badge_status(value: &str, element: &UiElement) -> Result<BadgeStatus, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "success" => Ok(BadgeStatus::Success),
        "processing" => Ok(BadgeStatus::Processing),
        "default" => Ok(BadgeStatus::Default),
        "error" => Ok(BadgeStatus::Error),
        "warning" => Ok(BadgeStatus::Warning),
        _ => Err(build_error(
            element,
            format!("unsupported Badge status '{value}'"),
        )),
    }
}

pub(super) fn parse_badge_ribbon_placement(
    value: &str,
    element: &UiElement,
) -> Result<BadgeRibbonPlacement, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "start" => Ok(BadgeRibbonPlacement::Start),
        "end" => Ok(BadgeRibbonPlacement::End),
        _ => Err(build_error(
            element,
            format!("unsupported BadgeRibbon placement '{value}'"),
        )),
    }
}

pub(super) fn float_attribute(element: &UiElement, name: &str) -> Result<Option<f32>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| parse_number(value, element, name))
        .transpose()
}

pub(super) fn usize_attribute(element: &UiElement, name: &str) -> Result<Option<usize>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| build_error(element, format!("'{name}' must be an integer")))
        })
        .transpose()
}

pub(super) fn bool_attribute(element: &UiElement, name: &str) -> Result<Option<bool>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| parse_bool(value, element, name))
        .transpose()
}

/// 解析有限 f32 数值；非法或非有限输入返回带元素与字段信息的构建错误。
pub(super) fn parse_number(value: &str, element: &UiElement, name: &str) -> Result<f32, DeclarativeError> {
    let parsed = value
        .trim()
        .trim_end_matches("px")
        .trim()
        .parse::<f32>()
        .map_err(|_| {
            build_error(
                element,
                format!("'{name}' must be a finite number, got '{value}'"),
            )
        })?;
    if !parsed.is_finite() {
        return Err(build_error(
            element,
            format!("'{name}' must be a finite number"),
        ));
    }
    if name == "font-size" && parsed <= 0.0 {
        return Err(build_error(element, "font-size must be greater than zero"));
    }
    if matches!(name, "border-width" | "corner-radius" | "padding") && parsed < 0.0 {
        return Err(build_error(
            element,
            format!("'{name}' must not be negative"),
        ));
    }
    Ok(parsed)
}

pub(super) fn parse_vector(value: &str, element: &UiElement, name: &str) -> Result<Vec2, DeclarativeError> {
    let values = value
        .split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| parse_number(part, element, name))
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [both] => Ok(Vec2::splat(*both)),
        [vertical, horizontal] => Ok(Vec2::new(*horizontal, *vertical)),
        _ => Err(build_error(
            element,
            format!("'{name}' expects one value or 'vertical horizontal'"),
        )),
    }
}

pub(super) fn parse_margin(value: &str, element: &UiElement, name: &str) -> Result<Margin, DeclarativeError> {
    let values = value
        .split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| parse_number(part, element, name))
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [all] => Ok(Margin::same(*all)),
        [vertical, horizontal] => Ok(Margin::symmetric(*horizontal, *vertical)),
        [top, right, bottom, left] => Ok(Margin::new(*left, *right, *top, *bottom)),
        _ => Err(build_error(
            element,
            format!(
                "'{name}' expects one value, 'vertical horizontal', or 'top right bottom left'"
            ),
        )),
    }
}

pub(super) fn parse_nine_slice(
    value: &str,
    element: &UiElement,
    name: &str,
) -> Result<NineSlice, DeclarativeError> {
    let margin = parse_margin(value, element, name)?;
    Ok(NineSlice {
        left: margin.left,
        right: margin.right,
        top: margin.top,
        bottom: margin.bottom,
        fill_center: true,
    })
}

pub(super) fn parse_frame_role(value: &str, element: &UiElement) -> Result<FrameRole, DeclarativeError> {
    match value {
        "none" => Ok(FrameRole::None),
        "group" => Ok(FrameRole::Group),
        "window" => Ok(FrameRole::Window),
        "canvas" => Ok(FrameRole::Canvas),
        "surface" => Ok(FrameRole::Surface),
        "elevated" => Ok(FrameRole::Elevated),
        _ => Err(build_error(
            element,
            format!(
                "'frame-role' must be none, group, window, canvas, surface, or elevated, got '{value}'"
            ),
        )),
    }
}

pub(super) fn parse_ordered_pair(
    value: &str,
    element: &UiElement,
    name: &str,
) -> Result<Vec2, DeclarativeError> {
    let values = value
        .split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| parse_number(part, element, name))
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [both] => Ok(Vec2::splat(*both)),
        [x, y] => Ok(Vec2::new(*x, *y)),
        _ => Err(build_error(
            element,
            format!("'{name}' expects one value or 'x y'"),
        )),
    }
}

/// 解析支持的颜色字面值或 none；失败带回字段上下文，不把未知文本当默认颜色。
pub(super) fn parse_color(
    value: &str,
    element: &UiElement,
    name: &str,
) -> Result<Option<Color32>, DeclarativeError> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") || value.eq_ignore_ascii_case("transparent") {
        return Ok(None);
    }
    let Some(hex) = value.strip_prefix('#') else {
        return Err(build_error(
            element,
            format!("'{name}' expects #RRGGBB, #RRGGBBAA, or none"),
        ));
    };
    let parse = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&hex[range], 16)
            .map_err(|_| build_error(element, format!("invalid color '{value}'")))
    };
    match hex.len() {
        6 => Ok(Some(crate::style::color_from_srgb(
            parse(0..2)?,
            parse(2..4)?,
            parse(4..6)?,
        ))),
        8 => Ok(Some(crate::style::color_from_srgb_rgba(
            parse(0..2)?,
            parse(2..4)?,
            parse(4..6)?,
            parse(6..8)?,
        ))),
        _ => Err(build_error(element, format!("invalid color '{value}'"))),
    }
}

pub(super) fn format_bound_color(color: Color32) -> String {
    let [r, g, b, a] = color.to_rgba();
    if a < 255 {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

pub(super) fn parse_bool(value: &str, element: &UiElement, name: &str) -> Result<bool, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(build_error(
            element,
            format!("'{name}' must be true or false"),
        )),
    }
}

pub(super) fn build_error(element: &UiElement, message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: element.tag.clone(),
        message: message.into(),
    }
}

pub(super) fn parse_simple_svg_icon(
    element: &UiElement,
    path: &str,
    view_box: &str,
    mode: &str,
    stroke_width: f32,
) -> Result<Arc<SvgIcon>, DeclarativeError> {
    let path = escape_xml_attribute(path);
    let view_box = escape_xml_attribute(view_box);
    let paint = match mode {
        "fill" => "fill=\"#000000\"".to_owned(),
        "stroke" => format!(
            "fill=\"none\" stroke=\"#000000\" stroke-width=\"{}\" stroke-linecap=\"round\"",
            stroke_width.max(0.1)
        ),
        value => {
            return Err(build_error(
                element,
                format!("SVG mode must be fill or stroke, got '{value}'"),
            ));
        }
    };
    let source = format!("<svg viewBox=\"{view_box}\"><path d=\"{path}\" {paint}/></svg>");
    SvgIcon::parse(&source)
        .map(Arc::new)
        .map_err(|error| build_error(element, format!("invalid SVG icon: {error}")))
}

pub(super) fn escape_xml_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

