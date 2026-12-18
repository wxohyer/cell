//! 浏览器、资源管理器、活动栏、侧边栏、日志与命令输入组件的声明式工厂。

use eui::{
    BindingProperty, DeclarativeError, UiActionKind, WidgetBindingAdapter, WidgetChildPolicy,
    WidgetDescriptor, WidgetFactoryRegistry,
};

use crate::{
    ActiveStatGroups, ActivityBadge, ActivityBar, ActivityGroup, ActivityIcon, ActivityItem,
    ActivityTarget,
    CommandInput, CommandSuggestion, ConsoleDrawer, LogView, ProjectBrowser,
    ProjectBrowserViewMode, ProjectExplorer, ProjectExplorerModel, SideBarHost, SideBarPage,
    StatOverlay,
};

use super::helpers::{
    apply_command_binding, boolean, build_error, capture_command_binding, explorer_state, integer,
    optional_activity_icon, required,
};
use super::patches::{
    activity_patch, browser_patch, console_drawer_patch, explorer_patch, log_patch,
    stat_overlay_patch,
};

pub(super) fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    let mut browser_descriptor = WidgetDescriptor::custom("ProjectBrowser");
    browser_descriptor.properties = [
        "state",
        "title",
        "message",
        "source-tree-visible",
        "asset-view-visible",
        "view-mode",
        "maximized",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    browser_descriptor.style_properties = ["header-height", "source-width", "tile-width"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    browser_descriptor.actions = [
        UiActionKind::Activated,
        UiActionKind::ContextRequested,
        UiActionKind::SelectionChanged,
        UiActionKind::Expanded,
        UiActionKind::Collapsed,
        UiActionKind::ViewChanged,
    ]
    .to_vec();
    browser_descriptor.child_policy = WidgetChildPolicy::None;
    registry.register_composite_descriptor(browser_descriptor, |_context, element, style| {
        let mut browser = ProjectBrowser::new();
        browser.apply_style_patch(browser_patch(element, style)?);
        browser.set_source_tree_visible(boolean(
            element.attribute("source-tree-visible"),
            true,
            element,
            "source-tree-visible",
        )?);
        browser.set_asset_view_visible(boolean(
            element.attribute("asset-view-visible"),
            true,
            element,
            "asset-view-visible",
        )?);
        browser.set_view_mode(match element.attribute("view-mode").unwrap_or("tiles") {
            "tiles" => ProjectBrowserViewMode::Tiles,
            "list" => ProjectBrowserViewMode::List,
            value => {
                return Err(build_error(
                    element,
                    format!("ProjectBrowser view-mode must be tiles or list, got '{value}'"),
                ));
            }
        });
        browser.set_maximized(boolean(
            element.attribute("maximized"),
            false,
            element,
            "maximized",
        )?);
        let state = explorer_state(element)?;
        browser
            .set_model(ProjectExplorerModel {
                state,
                title: element.attribute("title").unwrap_or("PROJECT").into(),
                message: element
                    .attribute("message")
                    .unwrap_or("尚未打开项目")
                    .into(),
                ..ProjectExplorerModel::default()
            })
            .map_err(|error| build_error(element, error.to_string()))?;
        Ok(Box::new(browser))
    })?;

    let mut explorer_descriptor = WidgetDescriptor::custom("ProjectExplorer");
    explorer_descriptor.properties = ["state", "title", "message"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    explorer_descriptor.style_properties = ["preferred-width", "header-height"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    explorer_descriptor.actions = [
        UiActionKind::Activated,
        UiActionKind::ContextRequested,
        UiActionKind::SelectionChanged,
        UiActionKind::Expanded,
        UiActionKind::Collapsed,
    ]
    .to_vec();
    explorer_descriptor.child_policy = WidgetChildPolicy::None;
    registry.register_composite_descriptor(explorer_descriptor, |_context, element, style| {
        let mut explorer = ProjectExplorer::new();
        explorer.apply_style_patch(explorer_patch(element, style)?);
        let state = explorer_state(element)?;
        explorer
            .set_model(ProjectExplorerModel {
                state,
                title: element.attribute("title").unwrap_or("EXPLORER").into(),
                message: element
                    .attribute("message")
                    .unwrap_or("尚未打开项目")
                    .into(),
                ..ProjectExplorerModel::default()
            })
            .map_err(|error| build_error(element, error.to_string()))?;
        Ok(Box::new(explorer))
    })?;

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
        UiActionKind::Moved,
    ]
    .to_vec();
    activity_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(activity_descriptor, |_context, element, style| {
        let mut bar = ActivityBar::new();
        bar.apply_style_patch(activity_patch(element, style)?);
        for child in &element.children {
            if child.tag != "ActivityItem" {
                return Err(build_error(
                    element,
                    "ActivityBar only accepts ActivityItem children",
                ));
            }
            let key = required(child, "key")?;
            let label = required(child, "label")?;
            let icon = optional_activity_icon(child)?.unwrap_or_else(|| {
                ActivityIcon::glyph(if child.attribute("icon-ref").is_some() {
                    ""
                } else {
                    "■"
                })
            });
            let mut item = ActivityItem::new(key, label, icon);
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
            item.target = match child.attribute("target").unwrap_or("primary") {
                "primary" => ActivityTarget::PrimarySideBar,
                "panel" => ActivityTarget::Panel,
                value => {
                    return Err(build_error(
                        child,
                        format!("ActivityItem target must be primary or panel, got '{value}'"),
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
    sidebar_descriptor.style_properties = [
        "preferred-width",
        "title-height",
        "background",
        "title-background",
        "border-color",
        "color",
    ]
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
            let mut page = SideBarPage::new(key, title, content).with_movable(boolean(
                child.attribute("movable"),
                true,
                child,
                "movable",
            )?);
            if let Some(icon) = optional_activity_icon(child)? {
                page = page.with_icon(icon);
            }
            let index = host.pages().len();
            if !host.insert_page(index, page) {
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
        log.apply_style_patch(log_patch(element, style)?);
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
    console_descriptor.style_properties = [
        "preferred-height",
        "min-height",
        "toolbar-height",
        "command-height",
        "background",
        "border",
        "accent",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    console_descriptor.actions = [UiActionKind::Opened, UiActionKind::Closed].to_vec();
    registry.register_descriptor(console_descriptor, |element, style| {
        let mut console = ConsoleDrawer::new();
        console.apply_style_patch(console_drawer_patch(element, style)?);
        console.set_open(boolean(element.attribute("open"), false, element, "open")?);
        Ok(Box::new(console))
    })?;

    let mut stat_descriptor = WidgetDescriptor::custom("StatOverlay");
    stat_descriptor.properties = ["fps", "drawcalls"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    stat_descriptor.style_properties = [
        "width",
        "panel-gap",
        "background",
        "border",
        "title-color",
        "label-color",
        "value-color",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    registry.register_descriptor(stat_descriptor, |element, style| {
        let mut overlay = StatOverlay::new();
        overlay.apply_style_patch(stat_overlay_patch(element, style)?);
        overlay.set_stats(
            ActiveStatGroups {
                fps: boolean(element.attribute("fps"), false, element, "fps")?,
                drawcalls: boolean(element.attribute("drawcalls"), false, element, "drawcalls")?,
            },
            Default::default(),
        );
        Ok(Box::new(overlay))
    })?;

    Ok(())
}
