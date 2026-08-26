use eui::{
    DeclarativeError, UiActionKind, UiElement, WidgetChildPolicy, WidgetDescriptor,
    WidgetFactoryRegistry,
};

use crate::{
    ActivityBadge, ActivityBar, ActivityGroup, ActivityIcon, ActivityItem, LogView, SideBarHost,
};

pub fn register_declarative_factories(
    registry: &mut WidgetFactoryRegistry,
) -> Result<(), DeclarativeError> {
    let mut activity_descriptor = WidgetDescriptor::custom("ActivityBar");
    activity_descriptor.properties = ["selected-key", "sidebar-visible"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    activity_descriptor.style_properties = ["width", "item-height", "icon-size"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    activity_descriptor.actions = [
        UiActionKind::SelectionChanged,
        UiActionKind::Expanded,
        UiActionKind::Collapsed,
        UiActionKind::ViewChanged,
    ]
    .to_vec();
    activity_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(activity_descriptor, |_context, element, style| {
        let mut bar = ActivityBar::new();
        {
            let target = bar.style_mut();
            if let Some(value) = property(element, style, "width") {
                target.width = number(value, element, "width")?.max(1.0);
            }
            if let Some(value) = property(element, style, "item-height") {
                target.item_height = number(value, element, "item-height")?.max(1.0);
            }
            if let Some(value) = property(element, style, "icon-size") {
                target.icon_size = number(value, element, "icon-size")?.max(1.0);
            }
        }
        for child in &element.children {
            if child.tag != "ActivityItem" {
                return Err(build_error(
                    element,
                    "ActivityBar only accepts ActivityItem children",
                ));
            }
            let key = required(child, "key")?;
            let label = required(child, "label")?;
            let icon = child.attribute("icon").unwrap_or("■");
            let mut item = ActivityItem::new(key, label, ActivityIcon::glyph(icon));
            item.group = match child.attribute("group").unwrap_or("primary") {
                "primary" => ActivityGroup::Primary,
                "global" => ActivityGroup::Global,
                value => {
                    return Err(build_error(
                        child,
                        format!("ActivityItem group must be primary or global, got '{value}'"),
                    ));
                }
            };
            item.order = child
                .attribute("order")
                .map(|value| integer(value, child, "order"))
                .transpose()?
                .unwrap_or(0);
            item.enabled = boolean(child.attribute("enabled"), true, child, "enabled")?;
            item.visible = boolean(child.attribute("visible"), true, child, "visible")?;
            item.pinned = boolean(child.attribute("pinned"), true, child, "pinned")?;
            item.keybinding = child.attribute("keybinding").map(str::to_owned);
            item.badge = match child.attribute("badge") {
                None => None,
                Some("dot") => Some(ActivityBadge::Dot),
                Some(value) => Some(ActivityBadge::Count(value.parse::<u64>().map_err(
                    |_| {
                        build_error(
                            child,
                            format!("ActivityItem badge must be dot or a count, got '{value}'"),
                        )
                    },
                )?)),
            };
            if !bar.add_item(item) {
                return Err(build_error(
                    child,
                    format!("duplicate or empty ActivityItem key '{key}'"),
                ));
            }
        }
        if let Some(key) = element.attribute("selected-key")
            && !bar.set_active_key(Some(key))
        {
            return Err(build_error(
                element,
                format!("selected-key '{key}' does not name a visible ActivityItem"),
            ));
        }
        bar.set_sidebar_visible(boolean(
            element.attribute("sidebar-visible"),
            true,
            element,
            "sidebar-visible",
        )?);
        Ok(Box::new(bar))
    })?;

    let mut sidebar_descriptor = WidgetDescriptor::custom("SideBarHost");
    sidebar_descriptor.properties = ["selected-key", "visible"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    sidebar_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(sidebar_descriptor, |context, element, _style| {
        let mut host = SideBarHost::new();
        for child in &element.children {
            if child.tag != "SideBarPage" {
                return Err(build_error(
                    element,
                    "SideBarHost only accepts SideBarPage children",
                ));
            }
            let key = required(child, "key")?;
            let title = required(child, "title")?;
            if child.children.len() != 1 {
                return Err(build_error(
                    child,
                    "SideBarPage requires exactly one content child",
                ));
            }
            let content = context.build_widget(&child.children[0])?;
            if !host.add_page(key, title, content) {
                return Err(build_error(
                    child,
                    format!("duplicate or empty SideBarPage key '{key}'"),
                ));
            }
        }
        if let Some(key) = element.attribute("selected-key")
            && !host.set_active_key(key)
        {
            return Err(build_error(
                element,
                format!("selected-key '{key}' does not name a SideBarPage"),
            ));
        }
        host.set_visible(boolean(
            element.attribute("visible"),
            true,
            element,
            "visible",
        )?);
        Ok(Box::new(host))
    })?;

    let mut log_descriptor = WidgetDescriptor::custom("LogView");
    log_descriptor.properties = ["follow-tail"].into_iter().map(str::to_owned).collect();
    log_descriptor.style_properties = [
        "row-height",
        "message-offset",
        "sequence-font-size",
        "kind-font-size",
        "message-font-size",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    log_descriptor.child_policy = WidgetChildPolicy::None;
    registry.register_composite_descriptor(log_descriptor, |_context, element, style| {
        let mut log = LogView::new();
        log.set_follow_tail(boolean(
            element.attribute("follow-tail"),
            true,
            element,
            "follow-tail",
        )?);
        let properties = [
            "row-height",
            "message-offset",
            "sequence-font-size",
            "kind-font-size",
            "message-font-size",
        ];
        if properties
            .iter()
            .any(|name| property(element, style, name).is_some())
        {
            let target = log.style_mut();
            if let Some(value) = property(element, style, "row-height") {
                target.row_height = number(value, element, "row-height")?.max(1.0);
            }
            if let Some(value) = property(element, style, "message-offset") {
                target.message_offset = number(value, element, "message-offset")?.max(0.0);
            }
            if let Some(value) = property(element, style, "sequence-font-size") {
                target.sequence_font_size = number(value, element, "sequence-font-size")?.max(1.0);
            }
            if let Some(value) = property(element, style, "kind-font-size") {
                target.kind_font_size = number(value, element, "kind-font-size")?.max(1.0);
            }
            if let Some(value) = property(element, style, "message-font-size") {
                target.message_font_size = number(value, element, "message-font-size")?.max(1.0);
            }
        }
        Ok(Box::new(log))
    })?;
    Ok(())
}

fn property<'a>(
    element: &'a UiElement,
    style: &'a eui::ResolvedStyle,
    name: &str,
) -> Option<&'a str> {
    element.attribute(name).or_else(|| style.get(name))
}

fn required<'a>(element: &'a UiElement, name: &str) -> Result<&'a str, DeclarativeError> {
    element
        .attribute(name)
        .ok_or_else(|| build_error(element, format!("missing required '{name}'")))
}

fn number(value: &str, element: &UiElement, name: &str) -> Result<f32, DeclarativeError> {
    value
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| build_error(element, format!("'{name}' must be a finite number")))
}

fn integer(value: &str, element: &UiElement, name: &str) -> Result<i32, DeclarativeError> {
    value
        .parse::<i32>()
        .map_err(|_| build_error(element, format!("'{name}' must be an integer")))
}

fn boolean(
    value: Option<&str>,
    default: bool,
    element: &UiElement,
    name: &str,
) -> Result<bool, DeclarativeError> {
    match value {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(value) => Err(build_error(
            element,
            format!("'{name}' must be true or false, got '{value}'"),
        )),
    }
}

fn build_error(element: &UiElement, message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: element.tag.clone(),
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use eui::{StyleSheet, UiDocument};

    use super::*;

    #[test]
    fn registered_factories_build_activity_and_sidebar_hosts() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"
            <DockPanel>
              <Left size="48">
                <ActivityBar selected-key="explorer">
                  <ActivityItem key="explorer" label="Explorer" icon="E"/>
                  <ActivityItem key="settings" label="Settings" icon="S" group="global"/>
                </ActivityBar>
              </Left>
              <Center>
                <SideBarHost selected-key="explorer">
                  <SideBarPage key="explorer" title="EXPLORER"><Label text="Files"/></SideBarPage>
                </SideBarHost>
              </Center>
            </DockPanel>
            "#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let root = output.take_root();
        assert!(root.as_any().downcast_ref::<eui::DockPanel>().is_some());
    }

    #[test]
    fn registered_factory_builds_a_configurable_log_view() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"<LogView id="output" follow-tail="false" row-height="24" message-font-size="12"/>"#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        assert!(output.id("output").is_some());
        let root = output.take_root();
        let log = root.as_any().downcast_ref::<LogView>().unwrap();
        assert!(!log.follows_tail());
        assert_eq!(log.style().row_height, 24.0);
        assert_eq!(log.style().message_font_size, 12.0);
    }
}
