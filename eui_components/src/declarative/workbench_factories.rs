//! 工作区壳层、工作台与多视图网格的声明式工厂。

use eui::{
    DeclarativeError, UiActionKind, WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry,
};

use crate::{
    EditorWorkspaceShell, ViewDropDirection, Workbench, WorkbenchBottomBar, WorkbenchLayoutState,
    WorkbenchPanelPosition, WorkbenchSide, WorkbenchTitleBar, WorkbenchView, WorkbenchViewGrid,
    WorkspacePane,
};

use super::helpers::{
    boolean, build_error, number, optional_icon_ref, reject_item_binding, required,
};
use super::patches::{editor_workspace_patch, view_grid_patch, workbench_patch};

pub(super) fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    let mut workspace_descriptor = WidgetDescriptor::custom("EditorWorkspaceShell");
    workspace_descriptor.style_properties = [
        "menu-height",
        "shell-height",
        "tab-height",
        "status-height",
        "left-width",
        "right-width",
        "splitter-size",
        "background",
        "chrome-background",
        "border",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    workspace_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(workspace_descriptor, |context, element, style| {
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
        let Ok([left, center, right]) = <[WorkspacePane; 3]>::try_from(panes) else {
            return Err(build_error(
                element,
                "EditorWorkspaceShell requires LeftPane, CenterPane, and RightPane",
            ));
        };
        let mut shell = EditorWorkspaceShell::new(left, center, right);
        shell.apply_style_patch(editor_workspace_patch(element, style)?);
        Ok(Box::new(shell))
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
        "secondary-side-bar-maximized",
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
    workbench_descriptor.actions = [UiActionKind::Activated, UiActionKind::Resized, UiActionKind::ViewChanged].to_vec();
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
        "splitter-style",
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
        let mut command_center_text = None;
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
                        use crate::shell::workbench_bar::LayoutControlPlacement;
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
                if let Some(text) = child.attribute("command-center") {
                    command_center_text = Some(text.to_owned());
                }
                if let Some(shortcut) = child.attribute("command-shortcut") {
                    bar.set_command_shortcut((!shortcut.is_empty()).then(|| shortcut.to_owned()));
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
        if let Some(text) = command_center_text {
            workbench.chrome_mut().command_center_text = text;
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
        state.secondary_side_bar_maximized = boolean(
            element.attribute("secondary-side-bar-maximized"),
            state.secondary_side_bar_maximized,
            element,
            "secondary-side-bar-maximized",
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
    view_grid_descriptor.style_properties = [
        "min-group-size",
        "splitter-size",
        "background",
        "border",
        "tab-bar-height",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    view_grid_descriptor.actions = [UiActionKind::Moved, UiActionKind::Resized].to_vec();
    view_grid_descriptor.child_policy = WidgetChildPolicy::KeyedMultiple;
    registry.register_composite_descriptor(view_grid_descriptor, |context, element, style| {
        let mut grid = WorkbenchViewGrid::new();
        grid.apply_style_patch(view_grid_patch(element, style)?);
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
    registry.register_layout_descriptor(
        "WorkbenchViewGrid",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )
}
