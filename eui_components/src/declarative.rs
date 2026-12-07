use cell_graphics::SvgIcon;
use eui::{
    BindingProperty, DeclarativeError, IconRef, UiAction, UiActionKind, UiActionValue, UiElement,
    UiValue, Widget, WidgetBindingAdapter, WidgetChildPolicy, WidgetDescriptor,
    WidgetFactoryRegistry,
};
use math::Color32;
use std::sync::Arc;

use crate::{
    ActiveStatGroups, ActivityBadge, ActivityBar, ActivityBarStylePatch, ActivityGroup,
    ActivityIcon, ActivityItem, ActivityTarget, CommandInput, CommandSuggestion, ConsoleDrawer,
    EditorWorkspaceShell, LogView, LogViewStylePatch, ProjectBrowser, ProjectBrowserStylePatch,
    ProjectBrowserViewMode, ProjectExplorer, ProjectExplorerModel, ProjectExplorerState,
    ProjectExplorerStylePatch, SideBarHost, SideBarPage, StatOverlay, ViewDropDirection, Workbench,
    WorkbenchBottomBar, WorkbenchLayoutState, WorkbenchPanelPosition, WorkbenchSide,
    WorkbenchStylePatch, WorkbenchTitleBar, WorkbenchView, WorkbenchViewGrid, WorkspacePane,
};

pub fn register_declarative_factories(
    registry: &mut WidgetFactoryRegistry,
) -> Result<(), DeclarativeError> {
    crate::plot::register_declarative(registry)?;
    crate::inspector::register_row_factory(registry)?;
    let mut alignment_descriptor = WidgetDescriptor::custom("AlignmentStrip");
    alignment_descriptor.child_policy = WidgetChildPolicy::None;
    alignment_descriptor.properties = vec!["axis".into(), "selected".into(), "disabled".into()];
    alignment_descriptor.actions = vec![UiActionKind::SelectionChanged];
    registry.register_composite_descriptor(alignment_descriptor, |_, element, _| {
        let axis = match element.attribute("axis").unwrap_or("horizontal") {
            "horizontal" => crate::AlignmentAxis::Horizontal,
            "vertical" => crate::AlignmentAxis::Vertical,
            "cross" => crate::AlignmentAxis::Cross,
            _ => {
                return Err(build_error(
                    element,
                    "AlignmentStrip axis must be horizontal, vertical or cross",
                ));
            }
        };
        let mut widget = crate::AlignmentStripWidget::new(axis);
        if let Some(value) = element.attribute("selected") {
            widget
                .set_selected(Some(crate::AlignmentChoice::parse(value).ok_or_else(
                    || build_error(element, "invalid AlignmentStrip choice"),
                )?));
        }
        widget.set_enabled(match element.attribute("disabled") {
            None | Some("false") => true,
            Some("true") => false,
            _ => {
                return Err(build_error(
                    element,
                    "AlignmentStrip disabled must be true or false",
                ));
            }
        });
        Ok(Box::new(widget))
    })?;
    registry.register_layout_descriptor(
        "AlignmentStrip",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            ..Default::default()
        },
    )?;
    let mut anchor_descriptor = WidgetDescriptor::custom("AnchorPresetPicker");
    anchor_descriptor.child_policy = WidgetChildPolicy::None;
    anchor_descriptor.properties = vec!["disabled".into(), "value".into()];
    anchor_descriptor.actions = vec![UiActionKind::SelectionChanged];
    registry.register_composite_descriptor(anchor_descriptor, |_, element, _| {
        let mut widget = crate::AnchorPresetPickerWidget::new();
        widget.set_value(element.attribute("value").unwrap_or("自定义"));
        widget.set_enabled(match element.attribute("disabled") {
            None | Some("false") => true,
            Some("true") => false,
            _ => {
                return Err(build_error(
                    element,
                    "AnchorPresetPicker disabled must be true or false",
                ));
            }
        });
        Ok(Box::new(widget))
    })?;
    registry.register_layout_descriptor(
        "AnchorPresetPicker",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            ..Default::default()
        },
    )?;
    let mut viewport_descriptor = WidgetDescriptor::custom("ImageViewport");
    viewport_descriptor.properties = vec!["alt".into()];
    viewport_descriptor.actions = vec![
        UiActionKind::Moved,
        UiActionKind::Activated,
        UiActionKind::ValueChanged,
        UiActionKind::Cancelled,
    ];
    viewport_descriptor.child_policy = WidgetChildPolicy::None;
    registry.register_composite_descriptor(viewport_descriptor, |_context, element, _style| {
        // GPU image identity is created per UI instance and assigned by its host, never persisted.
        let mut viewport =
            crate::ImageViewport::new(cell_graphics::paint_image::ExternalImageId::new());
        viewport.set_alt(element.attribute("alt").unwrap_or("图像视口"));
        Ok(Box::new(viewport))
    })?;
    let mut tools_descriptor = WidgetDescriptor::custom("ViewportTools");
    tools_descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry.register_composite_descriptor(tools_descriptor, |context, element, _style| {
        let mut content = None;
        let mut tools = None;
        let mut tool_layer = None;
        for region in &element.children {
            if region.children.len() != 1 {
                return Err(build_error(
                    region,
                    "viewport region requires exactly one child",
                ));
            }
            match region.tag.as_str() {
                "Content" if content.is_none() => {
                    content = Some(context.build_widget(&region.children[0])?)
                }
                "Tools" if tools.is_none() => {
                    tools = Some(context.build_widget(&region.children[0])?)
                }
                "ToolLayer" if tool_layer.is_none() => {
                    tool_layer = Some(context.build_widget(&region.children[0])?)
                }
                _ => {
                    return Err(build_error(
                        region,
                        "ViewportTools requires Content and either Tools or ToolLayer",
                    ));
                }
            }
        }
        let content = content.ok_or_else(|| build_error(element, "missing Content region"))?;
        let viewport = match (tools, tool_layer) {
            (Some(tools), None) => crate::ViewportTools::new(content, tools),
            (None, Some(layer)) => crate::ViewportTools::from_tool_layer(content, layer),
            _ => {
                return Err(build_error(
                    element,
                    "choose exactly one Tools or ToolLayer region",
                ));
            }
        };
        viewport
            .map(|widget| Box::new(widget) as Box<dyn Widget>)
            .map_err(|error| build_error(element, error.to_string()))
    })?;
    registry.register_layout_descriptor(
        "ImageViewport",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    registry.register_layout_descriptor(
        "ViewportTools",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            child_topology: eui::LayoutChildTopology::SingleContentRegions(&[
                "Content",
                "Tools",
                "ToolLayer",
            ]),
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut floating_descriptor = WidgetDescriptor::custom("FloatingToolPanel");
    floating_descriptor.child_policy = WidgetChildPolicy::Single;
    registry.register_composite_descriptor(floating_descriptor, |context, element, _style| {
        let body = element
            .children
            .first()
            .ok_or_else(|| build_error(element, "FloatingToolPanel requires one body"))?;
        Ok(Box::new(crate::FloatingToolPanel::new(
            context.build_widget(body)?,
        )))
    })?;
    registry.register_layout_descriptor(
        "FloatingToolPanel",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut toolbar_descriptor = WidgetDescriptor::custom("EditToolbar");
    toolbar_descriptor.child_policy = WidgetChildPolicy::Single;
    toolbar_descriptor.properties = vec!["width".into()];
    registry.register_composite_descriptor(toolbar_descriptor, |context, element, _style| {
        let body = element
            .children
            .first()
            .ok_or_else(|| build_error(element, "EditToolbar requires one body"))?;
        let mut toolbar = crate::EditToolbar::new(context.build_widget(body)?);
        if let Some(width) = element.attribute("width") {
            let width = width
                .parse::<f32>()
                .map_err(|_| build_error(element, "invalid EditToolbar width"))?;
            toolbar.set_width(width);
        }
        Ok(Box::new(toolbar))
    })?;
    registry.register_layout_descriptor(
        "EditToolbar",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            child_topology: eui::LayoutChildTopology::Widgets,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut button_descriptor = WidgetDescriptor::custom("EditToolbarButton");
    button_descriptor.child_policy = WidgetChildPolicy::None;
    button_descriptor.properties = vec!["text".into(), "icon-ref".into(), "on-click".into()];
    button_descriptor.actions = vec![UiActionKind::Activated];
    registry.register_composite_descriptor(button_descriptor, |_, element, _| {
        let icon = element
            .attribute("icon-ref")
            .ok_or_else(|| build_error(element, "EditToolbarButton requires icon-ref"))?;
        let icon = IconRef::parse(icon)
            .map_err(|error| build_error(element, format!("invalid icon-ref: {error}")))?;
        Ok(Box::new(
            crate::edit_toolbar::edit_toolbar_button_with_icon_ref(
                element.attribute("text").unwrap_or_default(),
                icon,
            ),
        ))
    })?;
    registry.register_layout_descriptor(
        "EditToolbarButton",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut axes_descriptor = WidgetDescriptor::custom("AxisTripleField");
    axes_descriptor.child_policy = WidgetChildPolicy::Multiple;
    axes_descriptor.properties = vec!["labels".into()];
    registry.register_composite_descriptor(axes_descriptor, |context, element, style| {
        let inside = match element.attribute("labels").unwrap_or("outside") {
            "inside" => true,
            "outside" => false,
            _ => {
                return Err(build_error(
                    element,
                    "AxisTripleField labels must be inside or outside",
                ));
            }
        };
        let mut fields = [None, None, None];
        for region in &element.children {
            let index = match region.tag.as_str() {
                "X" => 0,
                "Y" => 1,
                "Z" => 2,
                _ => return Err(build_error(region, "AxisTripleField accepts X, Y and Z")),
            };
            if fields[index].replace(region).is_some() || region.children.len() != 1 {
                return Err(build_error(region, "each axis requires exactly one field"));
            }
        }
        let mut row = eui::HBox::new();
        row.set_padding(math::Vec2::ZERO);
        row.set_spacing(
            property(element, style, "spacing")
                .map(|value| number(value, element, "spacing"))
                .transpose()?
                .unwrap_or(4.)
                .max(0.),
        );
        for (index, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let region = fields[index]
                .ok_or_else(|| build_error(element, "AxisTripleField needs X, Y and Z"))?;
            let color = match index {
                0 => math::Color32::from_rgb(233, 117, 128),
                1 => math::Color32::from_rgb(119, 194, 139),
                _ => math::Color32::from_rgb(118, 171, 233),
            };
            if inside {
                let mut field = context.build_widget(&region.children[0])?;
                let input = field
                    .as_any_mut()
                    .downcast_mut::<eui::InputNumber>()
                    .ok_or_else(|| build_error(region, "inside axis labels require InputNumber"))?;
                input.set_prefix(axis);
                input.set_prefix_color(color);
                row.add_child_with_slot(
                    field,
                    eui::layout::LinearSlot {
                        grow: 1.,
                        cross_align: eui::layout::Align::Stretch,
                        ..Default::default()
                    },
                )
                .map_err(|error| build_error(region, error.to_string()))?;
                continue;
            }
            let mut axis_row = eui::HBox::new();
            axis_row.set_padding(math::Vec2::ZERO);
            axis_row.set_spacing(2.);
            let mut label = eui::Label::new(axis);
            let style = label.style_mut();
            style.font_size = 11.;
            style.padding = math::Vec2::new(1., 4.);
            style.min_size = Some(math::Vec2::new(14., 26.));
            style.text_color = color;
            axis_row.push(label);
            axis_row.add_child(context.build_widget(&region.children[0])?);
            row.push(axis_row);
        }
        Ok(Box::new(row))
    })?;
    registry.register_layout_descriptor(
        "AxisTripleField",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            child_topology: eui::LayoutChildTopology::SingleContentRegions(&["X", "Y", "Z"]),
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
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

    let mut workbench_descriptor = WidgetDescriptor::custom("Workbench");
    workbench_descriptor.properties = [
        "primary-side",
        "panel-position",
        "title-bar-visible",
        "activity-bar-visible",
        "primary-visible",
        "secondary-visible",
        "panel-visible",
        "panel-maximized",
        "status-bar-visible",
        "layout-controls-visible",
        "centered-layout",
        "primary-size",
        "secondary-size",
        "panel-size",
        "centered-editor-width",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    workbench_descriptor.actions = [UiActionKind::Resized, UiActionKind::ViewChanged].to_vec();
    workbench_descriptor.style_properties = [
        "title-bar-height",
        "title-bar-leading-inset",
        "activity-bar-width",
        "status-bar-height",
        "primary-min-size",
        "primary-max-size",
        "secondary-min-size",
        "secondary-max-size",
        "panel-min-size",
        "panel-max-size",
        "editor-min-width",
        "editor-min-height",
        "splitter-size",
        "splitter-hit-extend",
        "splitter-collapse-threshold",
        "region-border-width",
        "region-corner-radius",
        "background",
        "title-background",
        "activity-background",
        "side-bar-background",
        "editor-background",
        "panel-background",
        "status-background",
        "border-color",
        "splitter-hover-color",
        "splitter-active-color",
        "color",
        "muted-color",
        "command-center-background",
        "layout-control-hover-background",
        "layout-control-icon-color",
        "layout-control-width",
        "layout-control-gap",
        "layout-control-inset",
        "layout-control-corner-radius",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    workbench_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(workbench_descriptor, |context, element, style| {
        let mut activity = None;
        let mut title_bar = None;
        let mut bottom_bar = None;
        let mut primary = None;
        let mut editor = None;
        let mut secondary = None;
        let mut panel = None;
        for child in &element.children {
            if child.tag == "TitleBar" {
                if title_bar.is_some() {
                    return Err(build_error(child, "Workbench contains duplicate TitleBar"));
                }
                let mut bar = WorkbenchTitleBar::new();
                let mut leading = None;
                let mut center = None;
                let mut trailing = None;
                let mut controls = Vec::new();
                for slot in &child.children {
                    if slot.tag == "LayoutControl" {
                        use crate::workbench_bar::LayoutControlPlacement;
                        if !slot.children.is_empty() {
                            return Err(build_error(slot, "LayoutControl cannot contain children"));
                        }
                        let index = match slot.attribute("target") {
                            Some("primary-side-bar") => 0,
                            Some("panel") => 1,
                            Some("secondary-side-bar") => 2,
                            _ => return Err(build_error(slot, "LayoutControl requires a valid target")),
                        };
                        let placement = match slot.attribute("placement") {
                            Some("leading") => LayoutControlPlacement::Leading,
                            Some("trailing") => LayoutControlPlacement::Trailing,
                            _ => return Err(build_error(slot, "LayoutControl placement must be leading or trailing")),
                        };
                        if controls.iter().any(|&(target, _)| target == index) {
                            return Err(build_error(slot, "TitleBar contains duplicate LayoutControl target"));
                        }
                        controls.push((index, placement));
                        continue;
                    }
                    let target = match slot.tag.as_str() {
                        "LeadingSlot" => &mut leading,
                        "CenterSlot" => &mut center,
                        "TrailingSlot" => &mut trailing,
                        other => {
                            return Err(build_error(
                                slot,
                                format!(
                                    "TitleBar child must be LayoutControl, LeadingSlot, CenterSlot, or TrailingSlot; got '{other}'"
                                ),
                            ));
                        }
                    };
                    if slot.children.len() != 1 {
                        return Err(build_error(
                            slot,
                            format!("{} requires exactly one content child", slot.tag),
                        ));
                    }
                    if target.is_some() {
                        return Err(build_error(
                            slot,
                            format!("TitleBar contains duplicate {}", slot.tag),
                        ));
                    }
                    *target = Some(context.build_widget(&slot.children[0])?);
                }
                bar.set_leading(leading);
                bar.set_center(center);
                bar.set_trailing(trailing);
                if !controls.is_empty() {
                    bar.set_control_placements(controls);
                }
                title_bar = Some(bar);
                continue;
            }
            if child.tag == "BottomBar" {
                if bottom_bar.is_some() {
                    return Err(build_error(child, "Workbench contains duplicate BottomBar"));
                }
                let mut bar = WorkbenchBottomBar::new();
                let mut left = None;
                let mut center = None;
                let mut right = None;
                for slot in &child.children {
                    let target = match slot.tag.as_str() {
                        "LeftSlot" => &mut left,
                        "CenterSlot" => &mut center,
                        "RightSlot" => &mut right,
                        other => {
                            return Err(build_error(
                                slot,
                                format!(
                                    "BottomBar child must be LeftSlot, CenterSlot, or RightSlot; got '{other}'"
                                ),
                            ));
                        }
                    };
                    if slot.children.len() != 1 {
                        return Err(build_error(
                            slot,
                            format!("{} requires exactly one content child", slot.tag),
                        ));
                    }
                    if target.is_some() {
                        return Err(build_error(
                            slot,
                            format!("BottomBar contains duplicate {}", slot.tag),
                        ));
                    }
                    *target = Some(context.build_widget(&slot.children[0])?);
                }
                bar.set_left(left);
                bar.set_center(center);
                bar.set_right(right);
                bottom_bar = Some(bar);
                continue;
            }
            let target = match child.tag.as_str() {
                "ActivityBarSlot" => &mut activity,
                "PrimarySideBar" => &mut primary,
                "EditorArea" => &mut editor,
                "SecondarySideBar" => &mut secondary,
                "PanelRegion" => &mut panel,
                other => {
                    return Err(build_error(
                        child,
                        format!(
                            "Workbench child must be TitleBar, BottomBar, ActivityBarSlot, PrimarySideBar, EditorArea, SecondarySideBar, or PanelRegion; got '{other}'"
                        ),
                    ));
                }
            };
            if child.children.len() != 1 {
                return Err(build_error(
                    child,
                    format!("{} requires exactly one content child", child.tag),
                ));
            }
            if target.is_some() {
                return Err(build_error(
                    child,
                    format!("Workbench contains duplicate {}", child.tag),
                ));
            }
            *target = Some(context.build_widget(&child.children[0])?);
        }
        let required_slot = |slot: Option<_>, name: &str| {
            slot.ok_or_else(|| build_error(element, format!("Workbench requires {name}")))
        };
        let mut workbench = Workbench::new(
            required_slot(primary, "PrimarySideBar")?,
            required_slot(editor, "EditorArea")?,
            required_slot(secondary, "SecondarySideBar")?,
            required_slot(panel, "PanelRegion")?,
        );
        if let Some(title_bar) = title_bar {
            workbench.set_title_bar(title_bar);
        }
        if let Some(bottom_bar) = bottom_bar {
            workbench.set_bottom_bar(bottom_bar);
        }
        workbench.apply_style_patch(workbench_patch(element, style)?);
        let mut state = WorkbenchLayoutState::default();
        state.primary_side = match element.attribute("primary-side").unwrap_or("left") {
            "left" => WorkbenchSide::Left,
            "right" => WorkbenchSide::Right,
            value => {
                return Err(build_error(
                    element,
                    format!("primary-side must be left or right, got '{value}'"),
                ));
            }
        };
        state.panel_position = match element.attribute("panel-position").unwrap_or("bottom") {
            "bottom" => WorkbenchPanelPosition::Bottom,
            "left" => WorkbenchPanelPosition::Left,
            "right" => WorkbenchPanelPosition::Right,
            value => {
                return Err(build_error(
                    element,
                    format!("panel-position must be bottom, left, or right, got '{value}'"),
                ));
            }
        };
        state.title_bar_visible = boolean(
            element.attribute("title-bar-visible"),
            state.title_bar_visible,
            element,
            "title-bar-visible",
        )?;
        state.activity_bar_visible = boolean(
            element.attribute("activity-bar-visible"),
            state.activity_bar_visible,
            element,
            "activity-bar-visible",
        )?;
        state.primary_side_bar_visible = boolean(
            element.attribute("primary-visible"),
            state.primary_side_bar_visible,
            element,
            "primary-visible",
        )?;
        state.secondary_side_bar_visible = boolean(
            element.attribute("secondary-visible"),
            state.secondary_side_bar_visible,
            element,
            "secondary-visible",
        )?;
        state.panel_visible = boolean(
            element.attribute("panel-visible"),
            state.panel_visible,
            element,
            "panel-visible",
        )?;
        state.panel_maximized = boolean(
            element.attribute("panel-maximized"),
            state.panel_maximized,
            element,
            "panel-maximized",
        )?;
        state.status_bar_visible = boolean(
            element.attribute("status-bar-visible"),
            state.status_bar_visible,
            element,
            "status-bar-visible",
        )?;
        state.layout_controls_visible = boolean(
            element.attribute("layout-controls-visible"),
            state.layout_controls_visible,
            element,
            "layout-controls-visible",
        )?;
        state.centered_layout = boolean(
            element.attribute("centered-layout"),
            state.centered_layout,
            element,
            "centered-layout",
        )?;
        for (name, target) in [
            ("primary-size", &mut state.primary_side_bar_size),
            ("secondary-size", &mut state.secondary_side_bar_size),
            ("panel-size", &mut state.panel_size),
            ("centered-editor-width", &mut state.centered_editor_width),
        ] {
            if let Some(value) = element.attribute(name) {
                *target = number(value, element, name)?;
            }
        }
        workbench.restore(&state);
        workbench.set_activity_bar(activity);
        Ok(Box::new(workbench))
    })?;

    let mut view_grid_descriptor = WidgetDescriptor::custom("WorkbenchViewGrid");
    view_grid_descriptor.actions = [UiActionKind::Moved, UiActionKind::Resized].to_vec();
    view_grid_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(view_grid_descriptor, |context, element, _style| {
        let mut grid = WorkbenchViewGrid::new();
        for (group_index, group) in element.children.iter().enumerate() {
            if group.tag != "ViewGroup" {
                return Err(build_error(
                    group,
                    "WorkbenchViewGrid only accepts ViewGroup children",
                ));
            }
            let key = required(group, "key")?;
            if group_index == 0 {
                if !grid.add_group(key) {
                    return Err(build_error(group, format!("invalid root ViewGroup '{key}'")));
                }
            } else {
                let target = required(group, "target")?;
                let direction = match group.attribute("placement").unwrap_or("right") {
                    "left" => ViewDropDirection::Left,
                    "right" => ViewDropDirection::Right,
                    "top" => ViewDropDirection::Top,
                    "bottom" => ViewDropDirection::Bottom,
                    value => {
                        return Err(build_error(
                            group,
                            format!(
                                "ViewGroup placement must be left, right, top, or bottom, got '{value}'"
                            ),
                        ));
                    }
                };
                let ratio = group
                    .attribute("ratio")
                    .map(|value| number(value, group, "ratio"))
                    .transpose()?
                    .unwrap_or(0.5);
                if !grid.split_group(target, key, direction, ratio) {
                    return Err(build_error(
                        group,
                        format!("cannot split ViewGroup '{target}' with '{key}'"),
                    ));
                }
            }
            grid.set_group_locked(
                key,
                boolean(group.attribute("locked"), false, group, "locked")?,
            );
            for view in &group.children {
                if view.tag != "View" || !(1..=2).contains(&view.children.len()) {
                    return Err(build_error(
                        view,
                        "ViewGroup children must be View with one content child and optional split content",
                    ));
                }
                let view_key = required(view, "key")?;
                reject_item_binding(view)?;
                let icon = optional_icon_ref(view)?;
                let title = view.attribute("title").unwrap_or(view_key);
                let content = context.build_widget(&view.children[0])?;
                let split_content = view
                    .children
                    .get(1)
                    .map(|child| context.build_widget(child))
                    .transpose()?;
                let has_split = split_content.is_some();
                let split_axis = match view.attribute("split-axis").unwrap_or("horizontal") {
                    "horizontal" => crate::ViewSplitAxis::Horizontal,
                    "vertical" => crate::ViewSplitAxis::Vertical,
                    value => {
                        return Err(build_error(
                            view,
                            format!(
                                "View split-axis must be horizontal or vertical, got '{value}'"
                            ),
                        ));
                    }
                };
                let mut built_view = WorkbenchView::new(view_key, title, content).closable(boolean(
                    view.attribute("closable"),
                    false,
                    view,
                    "closable",
                )?)
                .pinned(boolean(
                    view.attribute("pinned"),
                    false,
                    view,
                    "pinned",
                )?)
                .preview(boolean(
                    view.attribute("preview"),
                    false,
                    view,
                    "preview",
                )?);
                if let Some(icon) = icon {
                    built_view = built_view.with_icon(icon);
                }
                if let Some(split_content) = split_content {
                    built_view = built_view.split_with(split_content, split_axis);
                }
                if !grid.add_view(key, built_view) {
                    return Err(build_error(
                        group,
                        format!("duplicate or invalid View key '{view_key}'"),
                    ));
                }
                if has_split
                    && boolean(
                        view.attribute("split-visible"),
                        false,
                        view,
                        "split-visible",
                    )?
                {
                    grid.set_split_in_group(view_key, true);
                }
            }
            if let Some(selected) = group.attribute("selected-key")
                && !grid.set_active_view(key, selected)
            {
                return Err(build_error(
                    group,
                    format!("selected-key '{selected}' does not name a View"),
                ));
            }
        }
        if element.children.is_empty() {
            return Err(build_error(
                element,
                "WorkbenchViewGrid requires at least one ViewGroup",
            ));
        }
        Ok(Box::new(grid))
    })?;
    registry.register_style_adapter(
        "SideBarHost",
        patch_adapter::<SideBarHost, crate::SideBarHostStylePatch>(
            "SideBarHost",
            sidebar_patch,
            SideBarHost::apply_style_patch,
        ),
    )?;
    registry.register_style_adapter(
        "ProjectBrowser",
        patch_adapter::<ProjectBrowser, ProjectBrowserStylePatch>(
            "ProjectBrowser",
            browser_patch,
            ProjectBrowser::apply_style_patch,
        ),
    )?;
    registry.register_style_adapter(
        "ProjectExplorer",
        patch_adapter::<ProjectExplorer, ProjectExplorerStylePatch>(
            "ProjectExplorer",
            explorer_patch,
            ProjectExplorer::apply_style_patch,
        ),
    )?;
    registry.register_style_adapter(
        "ActivityBar",
        patch_adapter::<ActivityBar, ActivityBarStylePatch>(
            "ActivityBar",
            activity_patch,
            ActivityBar::apply_style_patch,
        ),
    )?;
    registry.register_style_adapter(
        "Workbench",
        patch_adapter::<Workbench, WorkbenchStylePatch>(
            "Workbench",
            workbench_patch,
            Workbench::apply_style_patch,
        ),
    )?;
    registry.register_style_adapter(
        "LogView",
        patch_adapter::<LogView, LogViewStylePatch>(
            "LogView",
            log_patch,
            LogView::apply_style_patch,
        ),
    )?;
    Ok(())
}

fn reject_item_binding(element: &UiElement) -> Result<(), DeclarativeError> {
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

fn optional_icon_ref(element: &UiElement) -> Result<Option<IconRef>, DeclarativeError> {
    let Some(value) = element.attribute("icon-ref") else {
        return Ok(None);
    };
    if [
        "icon",
        "icon-path",
        "icon-view-box",
        "icon-mode",
        "icon-stroke-width",
    ]
    .iter()
    .any(|name| element.attribute(name).is_some())
    {
        return Err(build_error(
            element,
            "icon-ref cannot be combined with legacy icon or icon-path attributes",
        ));
    }
    if value.is_empty() {
        return Ok(None);
    }
    IconRef::parse(value)
        .map(Some)
        .map_err(|error| build_error(element, format!("invalid icon-ref: {error}")))
}

fn optional_activity_icon(element: &UiElement) -> Result<Option<ActivityIcon>, DeclarativeError> {
    reject_item_binding(element)?;
    if element.attribute("icon-ref").is_some() {
        return optional_icon_ref(element).map(|reference| reference.map(ActivityIcon::Ref));
    }
    if element.attribute("icon").is_some() && element.attribute("icon-path").is_some() {
        return Err(build_error(element, "use only one of icon and icon-path"));
    }
    if let Some(glyph) = element.attribute("icon") {
        return Ok(Some(ActivityIcon::glyph(glyph)));
    }
    let Some(path) = element.attribute("icon-path") else {
        return Ok(None);
    };
    let view_box = element.attribute("icon-view-box").unwrap_or("0 0 24 24");
    let mode = element.attribute("icon-mode").unwrap_or("stroke");
    let stroke_width = element
        .attribute("icon-stroke-width")
        .map(|value| number(value, element, "icon-stroke-width"))
        .transpose()?
        .unwrap_or(1.5)
        .max(0.1);
    let path = escape_xml_attribute(path);
    let view_box = escape_xml_attribute(view_box);
    let paint = match mode {
        "fill" => "fill=\"#000000\"".to_owned(),
        "stroke" => format!(
            "fill=\"none\" stroke=\"#000000\" stroke-width=\"{stroke_width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\""
        ),
        value => {
            return Err(build_error(
                element,
                format!("icon-mode must be fill or stroke, got '{value}'"),
            ));
        }
    };
    let source = format!("<svg viewBox=\"{view_box}\"><path d=\"{path}\" {paint}/></svg>");
    let icon = SvgIcon::parse(&source)
        .map(Arc::new)
        .map_err(|error| build_error(element, format!("invalid Activity SVG icon: {error}")))?;
    Ok(Some(match mode {
        "fill" => ActivityIcon::svg(icon),
        "stroke" => ActivityIcon::svg_stroke(icon, stroke_width),
        _ => unreachable!("icon mode was validated"),
    }))
}

fn escape_xml_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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

fn explorer_state(element: &UiElement) -> Result<ProjectExplorerState, DeclarativeError> {
    match element.attribute("state").unwrap_or("no-project") {
        "no-project" => Ok(ProjectExplorerState::NoProject),
        "loading" => Ok(ProjectExplorerState::Loading),
        "ready" => Ok(ProjectExplorerState::Ready),
        "read-only" => Ok(ProjectExplorerState::ReadOnly),
        "error" => Ok(ProjectExplorerState::Error),
        "conflict" => Ok(ProjectExplorerState::Conflict),
        value => Err(build_error(
            element,
            format!("project browser state is invalid: '{value}'"),
        )),
    }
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

fn parse_color(value: &str, element: &UiElement, name: &str) -> Result<Color32, DeclarativeError> {
    Color32::from_hex_str(value).map_err(|_| {
        build_error(
            element,
            format!("'{name}' expects #RGB, #RGBA, #RRGGBB, or #RRGGBBAA"),
        )
    })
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

fn browser_patch(
    element: &UiElement,
    style: &eui::ResolvedStyle,
) -> Result<ProjectBrowserStylePatch, DeclarativeError> {
    let mut patch = ProjectBrowserStylePatch::default();
    if let Some(value) = property(element, style, "header-height") {
        patch.header_height = Some(number(value, element, "header-height")?);
    }
    if let Some(value) = property(element, style, "source-width") {
        patch.source_width = Some(number(value, element, "source-width")?);
    }
    if let Some(value) = property(element, style, "tile-width") {
        patch.tile_width = Some(number(value, element, "tile-width")?);
    }

    Ok(patch)
}

fn explorer_patch(
    element: &UiElement,
    style: &eui::ResolvedStyle,
) -> Result<ProjectExplorerStylePatch, DeclarativeError> {
    let mut patch = ProjectExplorerStylePatch::default();
    if let Some(value) = property(element, style, "preferred-width") {
        patch.preferred_width = Some(number(value, element, "preferred-width")?);
    }
    if let Some(value) = property(element, style, "header-height") {
        patch.header_height = Some(number(value, element, "header-height")?);
    }

    Ok(patch)
}

fn activity_patch(
    element: &UiElement,
    style: &eui::ResolvedStyle,
) -> Result<ActivityBarStylePatch, DeclarativeError> {
    let mut style_patch = ActivityBarStylePatch::default();
    if let Some(value) = property(element, style, "width") {
        style_patch.width = Some(number(value, element, "width")?.max(1.0));
    }
    if let Some(value) = property(element, style, "item-height") {
        style_patch.item_height = Some(number(value, element, "item-height")?.max(1.0));
    }
    if let Some(value) = property(element, style, "icon-size") {
        style_patch.icon_size = Some(number(value, element, "icon-size")?.max(1.0));
    }

    Ok(style_patch)
}

fn workbench_patch(
    element: &UiElement,
    style: &eui::ResolvedStyle,
) -> Result<WorkbenchStylePatch, DeclarativeError> {
    let mut style_patch = WorkbenchStylePatch::default();
    macro_rules! style_number {
        ($field:ident, $name:literal) => {
            if let Some(value) = property(element, style, $name) {
                style_patch.$field = Some(number(value, element, $name)?);
            }
        };
    }
    macro_rules! style_color {
        ($field:ident, $name:literal) => {
            if let Some(value) = property(element, style, $name) {
                style_patch.$field = Some(parse_color(value, element, $name)?);
            }
        };
    }
    style_number!(title_bar_height, "title-bar-height");
    style_number!(title_bar_leading_inset, "title-bar-leading-inset");
    style_number!(activity_bar_width, "activity-bar-width");
    style_number!(status_bar_height, "status-bar-height");
    style_number!(primary_min_size, "primary-min-size");
    style_number!(primary_max_size, "primary-max-size");
    style_number!(secondary_min_size, "secondary-min-size");
    style_number!(secondary_max_size, "secondary-max-size");
    style_number!(panel_min_size, "panel-min-size");
    style_number!(panel_max_size, "panel-max-size");
    style_number!(editor_min_width, "editor-min-width");
    style_number!(editor_min_height, "editor-min-height");
    style_number!(splitter_size, "splitter-size");
    style_number!(splitter_hit_extend, "splitter-hit-extend");
    style_number!(splitter_collapse_threshold, "splitter-collapse-threshold");
    style_number!(region_border_width, "region-border-width");
    style_number!(region_corner_radius, "region-corner-radius");
    style_number!(layout_control_width, "layout-control-width");
    style_number!(layout_control_gap, "layout-control-gap");
    style_number!(layout_control_inset, "layout-control-inset");
    style_number!(layout_control_corner_radius, "layout-control-corner-radius");
    style_color!(background, "background");
    style_color!(title_background, "title-background");
    style_color!(activity_background, "activity-background");
    style_color!(side_bar_background, "side-bar-background");
    style_color!(editor_background, "editor-background");
    style_color!(panel_background, "panel-background");
    style_color!(status_background, "status-background");
    style_color!(border, "border-color");
    style_color!(splitter_hover, "splitter-hover-color");
    style_color!(splitter_active, "splitter-active-color");
    style_color!(text, "color");
    style_color!(muted_text, "muted-color");
    style_color!(command_center_background, "command-center-background");
    style_color!(
        layout_control_hover_background,
        "layout-control-hover-background"
    );
    style_color!(layout_control_icon, "layout-control-icon-color");

    Ok(style_patch)
}

fn log_patch(
    element: &UiElement,
    style: &eui::ResolvedStyle,
) -> Result<LogViewStylePatch, DeclarativeError> {
    Ok(LogViewStylePatch {
        row_height: property(element, style, "row-height")
            .map(|value| number(value, element, "row-height").map(|value| value.max(1.0)))
            .transpose()?,
        message_offset: property(element, style, "message-offset")
            .map(|value| number(value, element, "message-offset").map(|value| value.max(0.0)))
            .transpose()?,
        sequence_font_size: property(element, style, "sequence-font-size")
            .map(|value| number(value, element, "sequence-font-size").map(|value| value.max(1.0)))
            .transpose()?,
        kind_font_size: property(element, style, "kind-font-size")
            .map(|value| number(value, element, "kind-font-size").map(|value| value.max(1.0)))
            .transpose()?,
        message_font_size: property(element, style, "message-font-size")
            .map(|value| number(value, element, "message-font-size").map(|value| value.max(1.0)))
            .transpose()?,
        ..LogViewStylePatch::default()
    })
}

fn sidebar_patch(
    element: &UiElement,
    style: &eui::ResolvedStyle,
) -> Result<crate::SideBarHostStylePatch, DeclarativeError> {
    let mut patch = crate::SideBarHostStylePatch::default();
    for (field, target) in [
        ("preferred-width", &mut patch.preferred_width),
        ("title-height", &mut patch.title_height),
    ] {
        if let Some(value) = property(element, style, field) {
            *target = Some(number(value, element, field)?);
        }
    }
    for (field, target) in [
        ("background", &mut patch.background),
        ("title-background", &mut patch.title_background),
        ("border-color", &mut patch.border),
        ("color", &mut patch.title),
    ] {
        if let Some(value) = property(element, style, field) {
            *target = Some(if value == "none" {
                Color32::transparent()
            } else {
                parse_color(value, element, field)?
            });
        }
    }
    Ok(patch)
}
impl PatchOwner<crate::SideBarHostStylePatch> for SideBarHost {
    fn declared_patch(&self) -> crate::SideBarHostStylePatch {
        self.declarative_patch_state().0
    }
    fn whole_style_owned(&self) -> bool {
        self.declarative_patch_state().1
    }
}

trait PatchOwner<P> {
    fn validate_patch(&self, _patch: &P, _theme: &eui::Theme) -> Result<(), DeclarativeError> {
        Ok(())
    }
    fn declared_patch(&self) -> P;
    fn whole_style_owned(&self) -> bool;
}
trait PatchFields {
    fn retain_declarative(
        &mut self,
        previous: &Self,
        current: &Self,
        owned: &mut std::collections::HashSet<&'static str>,
    );
}
macro_rules! impl_patch_fields {
    ($patch:ty; $($field:ident),+ $(,)?) => {
        impl PatchFields for $patch {
            fn retain_declarative(&mut self, previous: &Self, current: &Self, owned: &mut std::collections::HashSet<&'static str>) {
                $(if previous.$field != current.$field { owned.insert(stringify!($field)); }
                if owned.contains(stringify!($field)) { self.$field = None; })+
            }
        }
    };
}
impl_patch_fields!(crate::SideBarHostStylePatch; preferred_width, title_height, background, title_background, border, title);
impl_patch_fields!(ProjectBrowserStylePatch; header_height, source_width, tile_width);
impl_patch_fields!(ProjectExplorerStylePatch; preferred_width, header_height);
impl_patch_fields!(ActivityBarStylePatch; width, item_height, icon_size);
impl_patch_fields!(WorkbenchStylePatch; preferred_size, title_bar_height, title_bar_leading_inset, activity_bar_width, status_bar_height, primary_min_size, primary_max_size, secondary_min_size, secondary_max_size, panel_min_size, panel_max_size, editor_min_width, editor_min_height, splitter_size, splitter_hit_extend, splitter_collapse_threshold, region_border_width, region_corner_radius, background, title_background, activity_background, side_bar_background, editor_background, panel_background, status_background, border, splitter_hover, splitter_active, text, muted_text, command_center_background, layout_control_hover_background, layout_control_icon, layout_control_width, layout_control_gap, layout_control_inset, layout_control_corner_radius);
impl_patch_fields!(LogViewStylePatch; row_height, content_padding, message_offset, sequence_font_size, kind_font_size, message_font_size, border_color, selection_color, progress_track, progress_fill, empty_text, sequence_text, message_text, muted_message_text, row_hover, focus_border, divider_color, command_color, success_color, pending_color, error_color, info_color, error_background, message_font_role, meta_font_role);
fn patch_adapter<W: Widget + PatchOwner<P>, P: PatchFields + Clone + 'static>(
    tag: &'static str,
    parse: fn(&UiElement, &eui::ResolvedStyle) -> Result<P, DeclarativeError>,
    apply: fn(&mut W, P),
) -> eui::declarative::WidgetStyleAdapter {
    eui::declarative::WidgetStyleAdapter::stateful_with_static_context(
        (tag, parse, apply),
        |(tag, parse, apply), widget, style, theme, previous| {
            let widget =
                widget
                    .as_any()
                    .downcast_ref::<W>()
                    .ok_or_else(|| DeclarativeError::Build {
                        tag: tag.into(),
                        message: "style adapter target mismatch".into(),
                    })?;
            let element = UiElement {
                source_key: None,
                tag: tag.into(),
                attributes: Default::default(),
                children: Vec::new(),
                text: String::new(),
            };
            let mut patch = parse(&element, style)?;
            type Owned = std::collections::HashSet<&'static str>;
            // The cell is filled only by commit; failed preparation never changes it.
            type State<P> = std::rc::Rc<std::cell::RefCell<(P, Owned)>>;
            let previous = previous.and_then(|value| value.downcast_ref::<State<P>>());
            let mut owned = previous
                .map(|state| state.borrow().1.clone())
                .unwrap_or_default();
            if let Some(previous) = previous {
                patch.retain_declarative(
                    &previous.borrow().0,
                    &widget.declared_patch(),
                    &mut owned,
                );
            }
            let whole_owned = previous.is_some() && widget.whole_style_owned();
            if !whole_owned {
                widget.validate_patch(&patch, theme)?;
            }
            let state = std::rc::Rc::new(std::cell::RefCell::new((widget.declared_patch(), owned)));
            let committed = state.clone();
            Ok(eui::declarative::PreparedWidgetStyle::new(move |widget| {
                let widget = widget
                    .as_any_mut()
                    .downcast_mut::<W>()
                    .expect("validated style target");
                if !whole_owned {
                    apply(widget, patch);
                }
                committed.borrow_mut().0 = widget.declared_patch();
            })
            .with_state(state))
        },
    )
}

impl PatchOwner<ProjectBrowserStylePatch> for ProjectBrowser {
    fn declared_patch(&self) -> ProjectBrowserStylePatch {
        self.declarative_patch_state().0
    }
    fn whole_style_owned(&self) -> bool {
        self.declarative_patch_state().1
    }
}

impl PatchOwner<ProjectExplorerStylePatch> for ProjectExplorer {
    fn declared_patch(&self) -> ProjectExplorerStylePatch {
        self.declarative_patch_state().0
    }
    fn whole_style_owned(&self) -> bool {
        self.declarative_patch_state().1
    }
}

impl PatchOwner<ActivityBarStylePatch> for ActivityBar {
    fn declared_patch(&self) -> ActivityBarStylePatch {
        self.declarative_patch_state().0
    }
    fn whole_style_owned(&self) -> bool {
        self.declarative_patch_state().1
    }
}

impl PatchOwner<WorkbenchStylePatch> for Workbench {
    fn validate_patch(
        &self,
        patch: &WorkbenchStylePatch,
        theme: &eui::Theme,
    ) -> Result<(), DeclarativeError> {
        self.validate_declarative_patch(patch, theme)
            .map_err(|message| DeclarativeError::Build {
                tag: "Workbench".into(),
                message,
            })
    }

    fn declared_patch(&self) -> WorkbenchStylePatch {
        self.declarative_patch_state().0
    }
    fn whole_style_owned(&self) -> bool {
        self.declarative_patch_state().1
    }
}

impl PatchOwner<LogViewStylePatch> for LogView {
    fn declared_patch(&self) -> LogViewStylePatch {
        self.declarative_patch_state().0
    }
    fn whole_style_owned(&self) -> bool {
        self.declarative_patch_state().1
    }
}

#[cfg(test)]
mod tests {
    use eui::{StyleSheet, UiDocument};

    use super::*;

    #[test]
    fn axis_triple_field_preserves_declared_input_ids_and_requires_three_axes() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let source = r#"<AxisTripleField>
            <X><InputNumber id="position-x" value="0"/></X>
            <Y><InputNumber id="position-y" value="1"/></Y>
            <Z><InputNumber id="position-z" value="2"/></Z>
        </AxisTripleField>"#;
        let mut output = UiDocument::parse(source)
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .unwrap();
        let root = output.take_root();
        assert!(root.as_any().is::<eui::HBox>());
        for name in ["position-x", "position-y", "position-z"] {
            assert!(output.id(name).is_some());
        }
        let invalid = UiDocument::parse(
            r#"<AxisTripleField><X><InputNumber/></X><Z><InputNumber/></Z></AxisTripleField>"#,
        )
        .unwrap();
        assert!(invalid.build(&StyleSheet::default(), &registry).is_err());
    }

    #[test]
    fn embedded_axis_fields_share_available_width_and_keep_numeric_identity() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let mut output = UiDocument::parse(
            r#"<AxisTripleField labels="inside">
            <X><InputNumber id="x"/></X><Y><InputNumber id="y"/></Y><Z><InputNumber id="z"/></Z>
        </AxisTripleField>"#,
        )
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
        let mut root = output.take_root();
        for width in [200., 300., 480.] {
            root.arrange_in_slot(math::Rect::from_min_max(
                math::Vec2::ZERO,
                math::Vec2::new(width, 30.),
            ));
            let row = root.as_any().downcast_ref::<eui::HBox>().unwrap();
            for (index, child) in row.children().iter().enumerate() {
                let input = child.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                assert_eq!(input.prefix(), ["X", "Y", "Z"][index]);
                assert_eq!(input.id(), output.id(["x", "y", "z"][index]).unwrap());
                assert!((child.bounds().width() - (width - 8.) / 3.).abs() < 0.1);
                assert_eq!(child.bounds().height(), 30.);
            }
        }
    }

    #[test]
    fn declared_viewport_tool_layer_uses_one_anchor_panel_and_all_tool_regions() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"<ViewportTools>
                 <Content><ImageViewport alt="Preview"/></Content>
                 <ToolLayer><AnchorPanel>
                   <FloatingToolPanel>
                     <EditToolbar width="320"><Button text="Move"/></EditToolbar>
                   </FloatingToolPanel>
                   <Button text="Navigate" slot-x="point(1, -12px)" slot-y="point(0, 12px)"/>
                 </AnchorPanel></ToolLayer>
               </ViewportTools>"#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let mut root = output.take_root();
        let viewport = root
            .as_any_mut()
            .downcast_mut::<crate::ViewportTools>()
            .unwrap();
        viewport
            .arrange_checked(math::Rect::from_min_max(
                math::Vec2::ZERO,
                math::Vec2::new(800., 600.),
            ))
            .unwrap();
        assert_eq!(viewport.tool_region_bounds().len(), 2);
        assert_eq!(viewport.panel().id(), viewport.panel_id());
    }

    #[test]
    fn declared_viewport_rejects_missing_primary_floating_host() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        {
            let layer = "<AnchorPanel><Button text=\"Fixed\"/></AnchorPanel>";
            let xml = format!(
                "<ViewportTools><Content><ImageViewport/></Content><ToolLayer>{layer}</ToolLayer></ViewportTools>"
            );
            let document = UiDocument::parse(&xml).unwrap();
            assert!(document.build(&StyleSheet::default(), &registry).is_err());
        }
    }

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
    fn activity_and_sidebar_icon_refs_preserve_legacy_glyph_sources() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let mut output = UiDocument::parse(
            r#"<ActivityBar selected-key="resource">
                 <ActivityItem key="resource" label="Resource" icon-ref="test/folder"/>
                 <ActivityItem key="legacy" label="Legacy" icon="L"/>
                 <ActivityItem key="empty" label="Empty" icon-ref=""/>
               </ActivityBar>"#,
        )
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
        let root = output.take_root();
        let activity = root.as_any().downcast_ref::<ActivityBar>().unwrap();
        assert!(
            matches!(&activity.items()[0].icon, ActivityIcon::Ref(value) if value.as_str() == "test/folder")
        );
        assert!(matches!(&activity.items()[1].icon, ActivityIcon::Glyph(value) if value == "L"));
        assert!(
            matches!(&activity.items()[2].icon, ActivityIcon::Glyph(value) if value.is_empty())
        );

        let mut output = UiDocument::parse(
            r#"<SideBarHost selected-key="resource">
                 <SideBarPage key="resource" title="Resource" icon-ref="test/folder">
                   <Label id="content" text="Stateful content"/>
                 </SideBarPage>
               </SideBarHost>"#,
        )
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
        assert!(output.id("content").is_some());
        assert!(output.bindings().is_empty());
        let mut root = output.take_root();
        let host = root.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
        assert!(
            matches!(&host.pages()[0].icon, Some(ActivityIcon::Ref(value)) if value.as_str() == "test/folder")
        );
        let page = host.take_page("resource").unwrap();
        assert!(
            matches!(&page.icon, Some(ActivityIcon::Ref(value)) if value.as_str() == "test/folder")
        );
        assert_eq!(page.key, "resource");
    }

    #[test]
    fn workbench_view_icon_ref_survives_detaching_the_built_view() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let mut output = UiDocument::parse(
            r#"<WorkbenchViewGrid>
                 <ViewGroup key="main" selected-key="resource">
                   <View key="resource" title="Resource" icon-ref="test/file" closable="true">
                     <Label id="content" text="Content"/>
                   </View>
                 </ViewGroup>
               </WorkbenchViewGrid>"#,
        )
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
        assert!(output.id("content").is_some());
        assert!(output.bindings().is_empty());
        let mut root = output.take_root();
        let grid = root
            .as_any_mut()
            .downcast_mut::<WorkbenchViewGrid>()
            .unwrap();
        let view = grid.detach_view("resource").unwrap();
        assert_eq!(view.key, "resource");
        assert_eq!(view.icon.as_ref().map(IconRef::as_str), Some("test/file"));
        assert!(view.closable);
    }

    #[test]
    fn composite_icon_source_conflicts_and_invalid_refs_fail_building() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        for source in [
            r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon="B" icon-ref="test/bad"/></ActivityBar>"#,
            r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon-path="M0 0H10" icon-ref="test/bad"/></ActivityBar>"#,
            r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon="B" icon-path="M0 0H10"/></ActivityBar>"#,
            r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon-ref="INVALID/key"/></ActivityBar>"#,
            r#"<ActivityBar><ActivityItem key="bad" label="Bad" bind="icon" bind-property="icon-ref"/></ActivityBar>"#,
            r#"<SideBarHost><SideBarPage key="bad" title="Bad" icon-ref="test/bad" icon-mode="stroke"><Label/></SideBarPage></SideBarHost>"#,
            r#"<SideBarHost><SideBarPage key="bad" title="Bad" bind="icon" bind-property="icon-ref"><Label/></SideBarPage></SideBarHost>"#,
            r#"<WorkbenchViewGrid><ViewGroup key="main"><View key="bad" title="Bad" icon-ref="INVALID/key"><Label/></View></ViewGroup></WorkbenchViewGrid>"#,
            r#"<WorkbenchViewGrid><ViewGroup key="main"><View key="bad" title="Bad" bind="icon" bind-property="icon-ref"><Label/></View></ViewGroup></WorkbenchViewGrid>"#,
        ] {
            assert!(
                UiDocument::parse(source)
                    .unwrap()
                    .build(&StyleSheet::default(), &registry)
                    .is_err(),
                "unexpectedly accepted {source}"
            );
        }
    }

    #[test]
    fn project_explorer_factory_builds_empty_loading_and_read_only_states() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        for (state, expected) in [
            ("loading", ProjectExplorerState::Loading),
            ("read-only", ProjectExplorerState::ReadOnly),
            ("error", ProjectExplorerState::Error),
        ] {
            let document = UiDocument::parse(&format!(
                r#"<ProjectExplorer state="{state}" title="PROJECT" message="state"/>"#
            ))
            .unwrap();
            let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
            let root = output.take_root();
            let explorer = root.as_any().downcast_ref::<ProjectExplorer>().unwrap();
            assert_eq!(explorer.model().state, expected);
            assert_eq!(explorer.model().title, "PROJECT");
        }
    }

    #[test]
    fn project_browser_factory_builds_two_view_presentation_state() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"<ProjectBrowser state="read-only" title="PROJECT" message="library"
                 source-tree-visible="false" asset-view-visible="true"
                 view-mode="list" maximized="true"
                 source-width="240" tile-width="96"/>"#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let root = output.take_root();
        let browser = root.as_any().downcast_ref::<ProjectBrowser>().unwrap();
        let state = browser.snapshot();
        assert!(!state.source_tree_visible);
        assert!(state.asset_view_visible);
        assert_eq!(state.view_mode, ProjectBrowserViewMode::List);
        assert!(state.maximized);
    }

    #[test]
    fn activity_items_and_side_bar_pages_share_svg_icon_metadata() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let activity = UiDocument::parse(
            r#"<ActivityBar selected-key="explorer">
                 <ActivityItem key="explorer" label="Explorer"
                   target="panel" icon-path="M3 5 H10 L12 7 H21 V19 H3 Z" icon-stroke-width="1.7"/>
               </ActivityBar>"#,
        )
        .unwrap();
        let mut output = activity.build(&StyleSheet::default(), &registry).unwrap();
        let activity_root = output.take_root();
        let activity = activity_root
            .as_any()
            .downcast_ref::<ActivityBar>()
            .unwrap();
        assert!(matches!(
            activity.items()[0].icon,
            ActivityIcon::SvgStroke { .. }
        ));
        assert_eq!(activity.items()[0].target, ActivityTarget::Panel);

        let sidebar = UiDocument::parse(
            r#"<SideBarHost selected-key="explorer">
                 <SideBarPage key="explorer" title="EXPLORER" movable="false"
                   icon-path="M3 5 H10 L12 7 H21 V19 H3 Z" icon-stroke-width="1.7">
                   <Label text="Files"/>
                 </SideBarPage>
               </SideBarHost>"#,
        )
        .unwrap();
        let mut output = sidebar.build(&StyleSheet::default(), &registry).unwrap();
        let sidebar_root = output.take_root();
        let sidebar = sidebar_root.as_any().downcast_ref::<SideBarHost>().unwrap();
        assert!(matches!(
            sidebar.pages()[0].icon,
            Some(ActivityIcon::SvgStroke { .. })
        ));
        assert!(!sidebar.pages()[0].movable);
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
            "Workbench",
            "WorkbenchViewGrid",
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

    #[test]
    fn registered_factory_builds_a_configurable_workbench() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"
            <Workbench id="workbench" primary-side="right" panel-position="left"
                       secondary-visible="false" panel-size="240">
              <ActivityBarSlot>
                <ActivityBar selected-key="explorer">
                  <ActivityItem key="explorer" label="Explorer" icon="E"/>
                </ActivityBar>
              </ActivityBarSlot>
              <TitleBar>
                <LeadingSlot>
                  <Menu id="title-menu" mode="horizontal" selectable="false">
                    <SubMenu key="file" label="File"><MenuItem key="file.open" label="Open"/></SubMenu>
                  </Menu>
                </LeadingSlot>
              </TitleBar>
              <BottomBar><RightSlot><Label id="status-right" text="Ready"/></RightSlot></BottomBar>
              <PrimarySideBar><Label text="Primary"/></PrimarySideBar>
              <EditorArea><Label text="Editor"/></EditorArea>
              <SecondarySideBar><Label text="Secondary"/></SecondarySideBar>
              <PanelRegion><Label text="Panel"/></PanelRegion>
            </Workbench>
            "#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        assert!(output.id("workbench").is_some());
        let root = output.take_root();
        let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();
        assert_eq!(workbench.layout_state().primary_side, WorkbenchSide::Right);
        assert_eq!(
            workbench.layout_state().panel_position,
            WorkbenchPanelPosition::Left
        );
        assert!(!workbench.layout_state().secondary_side_bar_visible);
        assert_eq!(workbench.layout_state().panel_size, 240.0);
        assert!(workbench.activity_bar().is_some());
        assert!(workbench.title_bar_menu().is_some());
        assert!(workbench.bottom_bar().right().is_some());
        assert!(output.id("title-menu").is_some());
        assert!(output.id("status-right").is_some());
    }

    #[test]
    fn declared_title_bar_controls_follow_placement_and_omit_unlisted_targets() {
        use math::Vec2;

        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"<Workbench>
              <TitleBar>
                <LayoutControl target="secondary-side-bar" placement="leading"/>
                <LayoutControl target="primary-side-bar" placement="trailing"/>
              </TitleBar>
              <PrimarySideBar><Label/></PrimarySideBar>
              <EditorArea><Label/></EditorArea>
              <SecondarySideBar><Label/></SecondarySideBar>
              <PanelRegion><Label/></PanelRegion>
            </Workbench>"#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let mut root = output.take_root();
        root.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
        let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();
        let [primary, panel, secondary] = *workbench.title_bar().control_bounds();
        assert!(primary.min.x > 1100.0);
        assert_eq!(panel.width(), 0.0);
        assert_eq!(secondary.min.x, 11.0);
        for bounds in [primary, secondary] {
            let center = (bounds.min + bounds.max) * 0.5;
            assert!(!workbench.is_title_bar_drag_region(center));
        }
    }

    #[test]
    fn workbench_rejects_children_outside_current_slot_contract() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        for slot in ["TitleBarMenu", "CommandCenter", "UnknownSlot"] {
            let document =
                UiDocument::parse(&format!("<Workbench><{slot}><Label/></{slot}></Workbench>"))
                    .unwrap();
            let error = document
                .build(&StyleSheet::default(), &registry)
                .err()
                .unwrap();
            assert!(
                error
                    .to_string()
                    .contains("Workbench child must be TitleBar")
            );
        }
    }

    #[test]
    fn workbench_css_patch_resolves_theme_tokens_without_freezing_other_roles() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"
            <Workbench class="styled-workbench">
              <PrimarySideBar><Label text="Primary"/></PrimarySideBar>
              <EditorArea><Label text="Editor"/></EditorArea>
              <SecondarySideBar><Label text="Secondary"/></SecondarySideBar>
              <PanelRegion><Label text="Panel"/></PanelRegion>
            </Workbench>
            "#,
        )
        .unwrap();
        let styles = StyleSheet::parse(
            r#"
            .styled-workbench {
              title-background: token(color.elevated);
              title-bar-leading-inset: 78;
              region-border-width: 1;
              region-corner-radius: 7;
              splitter-hover-color: token(color.accent);
              splitter-size: 3;
              layout-control-width: 30;
            }
            "#,
        )
        .unwrap();
        let light = eui::Theme::light();
        let mut output = document
            .build_with_theme(&styles, &registry, &light)
            .unwrap();
        let mut root = output.take_root();
        root.apply_theme(&light);
        let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();

        assert_eq!(workbench.style().title_background, light.palette.elevated);
        assert_eq!(workbench.style().title_bar_leading_inset, 78.0);
        assert_eq!(workbench.style().region_border_width, 1.0);
        assert_eq!(workbench.style().region_corner_radius, 7.0);
        assert_eq!(workbench.style().splitter_hover, light.palette.accent);
        assert_eq!(workbench.style().splitter_size, 3.0);
        assert_eq!(workbench.style().layout_control_width, 30.0);
        assert_eq!(workbench.style().background, light.palette.canvas);
    }

    #[test]
    fn workbench_view_grid_builds_nested_groups_and_views() {
        let mut registry = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"
            <WorkbenchViewGrid id="grid">
              <ViewGroup key="main" selected-key="rust">
                <View key="rust" title="workbench.rs" pinned="true" split-visible="true" split-axis="vertical">
                  <Label text="Rust"/><Label text="Rust Split"/>
                </View>
                <View key="xml" title="workbench.xml" preview="true"><Label text="XML"/></View>
              </ViewGroup>
              <ViewGroup key="right" target="main" placement="right" ratio="0.6" locked="true">
                <View key="preview" title="Preview"><Label text="Preview"/></View>
              </ViewGroup>
              <ViewGroup key="bottom" target="main" placement="bottom" ratio="0.65">
                <View key="output" title="Output"><Label text="Output"/></View>
              </ViewGroup>
            </WorkbenchViewGrid>
            "#,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        assert!(output.id("grid").is_some());
        let root = output.take_root();
        let grid = root.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
        assert_eq!(grid.group_count(), 3);
        assert_eq!(grid.group_view_keys("main").unwrap(), vec!["rust", "xml"]);
        assert_eq!(grid.is_group_locked("right"), Some(true));
        assert_eq!(grid.is_view_pinned("rust"), Some(true));
        assert!(grid.split_in_group_state("rust").unwrap().visible);
        assert_eq!(
            grid.snapshot().groups[0].preview_view.as_deref(),
            Some("xml")
        );
    }
}
