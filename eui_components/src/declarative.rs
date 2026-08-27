use eui::{
    BindingProperty, DeclarativeError, UiAction, UiActionKind, UiActionValue, UiElement, UiValue,
    Widget, WidgetBindingAdapter, WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry,
};

use crate::{
    ActiveStatGroups, ActivityBadge, ActivityBar, ActivityGroup, ActivityIcon, ActivityItem,
    CommandInput, CommandSuggestion, ConsoleDrawer, EditorWorkspaceShell, LogView, SideBarHost,
    StatOverlay, WorkspacePane,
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
        if ["width", "item-height", "icon-size"]
            .iter()
            .any(|name| property(element, style, name).is_some())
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

    let mut command_descriptor = WidgetDescriptor::custom("CommandInput");
    command_descriptor.default_binding = Some(BindingProperty::Text);
    command_descriptor.binding_properties = vec![BindingProperty::Text];
    command_descriptor.properties = ["text", "placeholder", "bind"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    command_descriptor.actions = [UiActionKind::ValueChanged, UiActionKind::Submitted].to_vec();
    command_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_bindable_descriptor(
        command_descriptor,
        WidgetBindingAdapter::new(apply_command_binding, capture_command_binding),
        |element, _style| {
            let mut input = CommandInput::new();
            input.set_text(element.attribute("text").unwrap_or_default());
            if let Some(value) = element.attribute("placeholder") {
                input.set_placeholder(value);
            }
            let suggestions = element
                .children
                .iter()
                .map(|child| {
                    if child.tag != "Suggestion" {
                        return Err(build_error(
                            child,
                            "CommandInput children must use Suggestion",
                        ));
                    }
                    let value = required(child, "value")?;
                    let label = child.attribute("label").unwrap_or(value);
                    let mut suggestion = CommandSuggestion::new(value, label);
                    if let Some(secondary) = child.attribute("secondary") {
                        suggestion = suggestion.with_secondary(secondary);
                    }
                    Ok(suggestion.with_disabled(boolean(
                        child.attribute("disabled"),
                        false,
                        child,
                        "disabled",
                    )?))
                })
                .collect::<Result<Vec<_>, _>>()?;
            input.set_suggestions(suggestions);
            Ok(Box::new(input))
        },
    )?;

    let mut console_descriptor = WidgetDescriptor::custom("ConsoleDrawer");
    console_descriptor.properties = ["open"].into_iter().map(str::to_owned).collect();
    console_descriptor.actions = [UiActionKind::Opened, UiActionKind::Closed].to_vec();
    registry.register_descriptor(console_descriptor, |element, _style| {
        let mut console = ConsoleDrawer::new();
        console.set_open(boolean(element.attribute("open"), false, element, "open")?);
        Ok(Box::new(console))
    })?;

    let mut stat_descriptor = WidgetDescriptor::custom("StatOverlay");
    stat_descriptor.properties = ["fps", "drawcalls"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    registry.register_descriptor(stat_descriptor, |element, _style| {
        let mut overlay = StatOverlay::new();
        overlay.set_stats(
            ActiveStatGroups {
                fps: boolean(element.attribute("fps"), false, element, "fps")?,
                drawcalls: boolean(element.attribute("drawcalls"), false, element, "drawcalls")?,
            },
            Default::default(),
        );
        Ok(Box::new(overlay))
    })?;

    let mut workspace_descriptor = WidgetDescriptor::custom("EditorWorkspaceShell");
    workspace_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(workspace_descriptor, |context, element, _style| {
        if element.children.len() != 3 {
            return Err(build_error(
                element,
                "EditorWorkspaceShell requires LeftPane, CenterPane, and RightPane",
            ));
        }
        let mut panes = Vec::new();
        for (index, expected) in ["LeftPane", "CenterPane", "RightPane"].iter().enumerate() {
            let pane = &element.children[index];
            if pane.tag != *expected || pane.children.len() != 1 {
                return Err(build_error(
                    pane,
                    format!("{expected} requires exactly one content child"),
                ));
            }
            panes.push(WorkspacePane::new(
                pane.attribute("title").unwrap_or(expected),
                context.build_widget(&pane.children[0])?,
            ));
        }
        let right = panes.pop().unwrap();
        let center = panes.pop().unwrap();
        let left = panes.pop().unwrap();
        Ok(Box::new(EditorWorkspaceShell::new(left, center, right)))
    })?;
    Ok(())
}

fn apply_command_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<CommandInput>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

fn capture_command_binding(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &UiAction,
) -> Option<UiValue> {
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Text,
            UiActionKind::ValueChanged | UiActionKind::Submitted,
            UiActionValue::Text(value),
        ) => Some(UiValue::Text(value.clone())),
        _ => None,
    }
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

    #[test]
    fn registered_factories_cover_every_public_composite() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        for tag in [
            "ActivityBar",
            "CommandInput",
            "ConsoleDrawer",
            "EditorWorkspaceShell",
            "LogView",
            "SideBarHost",
            "StatOverlay",
        ] {
            assert!(
                registry.contains(tag),
                "missing declarative composite {tag}"
            );
        }

        let document = UiDocument::parse(
            r#"<CommandInput id="command" bind="console.command"><Suggestion value="list" label="list" secondary="catalog"/></CommandInput>"#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let root = output.take_root();
        let command = root.as_any().downcast_ref::<CommandInput>().unwrap();
        assert_eq!(command.suggestions().len(), 1);
    }
}
