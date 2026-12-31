//! 复合组件 CSS 样式补丁构建器与 `WidgetStyleAdapter` 注册。

use eui::{DeclarativeError, UiElement, Widget, WidgetFactoryRegistry};
use math::Color32;

use crate::{
    ActivityBar, ActivityBarStylePatch, ConsoleDrawer, ConsoleDrawerStylePatch,
    EditorWorkspaceShell, EditorWorkspaceShellStylePatch, LogView, LogViewStylePatch,
    ProjectBrowser, ProjectBrowserStylePatch, ProjectExplorer, ProjectExplorerStylePatch,
    SideBarHost, StatOverlay, StatOverlayStylePatch, Workbench, WorkbenchStylePatch,
    WorkbenchViewGrid, WorkbenchViewGridStylePatch,
};

use super::helpers::{number, parse_color, property};

macro_rules! register_style_patches {
    ($registry:expr; $( $tag:literal => ($widget:ty, $patch:ty, $parser:ident) ),+ $(,)?) => {{
        $(
            $registry.register_style_adapter(
                $tag,
                patch_adapter::<$widget, $patch>($tag, $parser, <$widget>::apply_style_patch),
            )?;
        )+
        Ok(())
    }};
}

macro_rules! apply_style_patch_field {
    ($patch:expr, $element:expr, $style:expr, number, $field:ident, $name:literal) => {
        if let Some(value) = property($element, $style, $name) {
            $patch.$field = Some(number(value, $element, $name)?);
        }
    };
    ($patch:expr, $element:expr, $style:expr, number_min($min:expr), $field:ident, $name:literal) => {
        if let Some(value) = property($element, $style, $name) {
            $patch.$field = Some(number(value, $element, $name)?.max($min));
        }
    };
    ($patch:expr, $element:expr, $style:expr, color, $field:ident, $name:literal) => {
        if let Some(value) = property($element, $style, $name) {
            $patch.$field = Some(parse_color(value, $element, $name)?);
        }
    };
    ($patch:expr, $element:expr, $style:expr, color_or_none, $field:ident, $name:literal) => {
        if let Some(value) = property($element, $style, $name) {
            $patch.$field = Some(if value == "none" {
                Color32::transparent()
            } else {
                parse_color(value, $element, $name)?
            });
        }
    };
    ($patch:expr, $element:expr, $style:expr, splitter_style, $field:ident, $name:literal) => {
        if let Some(value) = property($element, $style, $name) {
            $patch.$field = Some(if value.eq_ignore_ascii_case("line") {
                crate::WorkbenchSplitterStyle::Line
            } else if value.eq_ignore_ascii_case("dots") {
                crate::WorkbenchSplitterStyle::Dots
            } else {
                return Err(super::helpers::build_error(
                    $element,
                    format!("{}: expected 'dots' or 'line', got '{value}'", $name),
                ));
            });
        }
    };
}

macro_rules! define_style_patch_parser {
    (
        $fn_name:ident -> $patch:ty {
            $( $field:ident : $name:literal => $kind:ident $(($arg:expr))? ),* $(,)?
        }
    ) => {
        pub(super) fn $fn_name(
            element: &UiElement,
            style: &eui::ResolvedStyle,
        ) -> Result<$patch, DeclarativeError> {
            let mut patch = <$patch>::default();
            $(
                apply_style_patch_field!(patch, element, style, $kind $(($arg))?, $field, $name);
            )*
            Ok(patch)
        }
    };
}

pub(super) fn register_style_adapters(
    registry: &mut WidgetFactoryRegistry,
) -> Result<(), DeclarativeError> {
    register_style_patches!(registry;
        "SideBarHost" => (SideBarHost, crate::SideBarHostStylePatch, sidebar_patch),
        "ProjectBrowser" => (ProjectBrowser, ProjectBrowserStylePatch, browser_patch),
        "ProjectExplorer" => (ProjectExplorer, ProjectExplorerStylePatch, explorer_patch),
        "ActivityBar" => (ActivityBar, ActivityBarStylePatch, activity_patch),
        "Workbench" => (Workbench, WorkbenchStylePatch, workbench_patch),
        "LogView" => (LogView, LogViewStylePatch, log_patch),
        "ConsoleDrawer" => (ConsoleDrawer, ConsoleDrawerStylePatch, console_drawer_patch),
        "StatOverlay" => (StatOverlay, StatOverlayStylePatch, stat_overlay_patch),
        "WorkbenchViewGrid" => (WorkbenchViewGrid, WorkbenchViewGridStylePatch, view_grid_patch),
        "EditorWorkspaceShell" => (EditorWorkspaceShell, EditorWorkspaceShellStylePatch, editor_workspace_patch),
    )
}

define_style_patch_parser!(console_drawer_patch -> ConsoleDrawerStylePatch {
    preferred_height: "preferred-height" => number_min(120.0),
    min_height: "min-height" => number_min(80.0),
    toolbar_height: "toolbar-height" => number_min(24.0),
    command_height: "command-height" => number_min(24.0),
    background: "background" => color,
    border: "border" => color,
    accent: "accent" => color,
});

define_style_patch_parser!(stat_overlay_patch -> StatOverlayStylePatch {
    width: "width" => number_min(120.0),
    panel_gap: "panel-gap" => number_min(0.0),
    background: "background" => color,
    border: "border" => color,
    title: "title-color" => color,
    label: "label-color" => color,
    value: "value-color" => color,
});

define_style_patch_parser!(view_grid_patch -> WorkbenchViewGridStylePatch {
    min_group_size: "min-group-size" => number_min(80.0),
    splitter_size: "splitter-size" => number_min(1.0),
    background: "background" => color,
    border: "border" => color,
    tab_bar_height: "tab-bar-height" => number_min(20.0),
});

define_style_patch_parser!(editor_workspace_patch -> EditorWorkspaceShellStylePatch {
    menu_height: "menu-height" => number_min(0.0),
    shell_height: "shell-height" => number_min(0.0),
    tab_height: "tab-height" => number_min(20.0),
    status_height: "status-height" => number_min(0.0),
    left_width: "left-width" => number_min(120.0),
    right_width: "right-width" => number_min(120.0),
    splitter_size: "splitter-size" => number_min(1.0),
    background: "background" => color,
    chrome_background: "chrome-background" => color,
    border: "border" => color,
});

define_style_patch_parser!(browser_patch -> ProjectBrowserStylePatch {
    header_height: "header-height" => number,
    source_width: "source-width" => number,
    tile_width: "tile-width" => number,
});

define_style_patch_parser!(explorer_patch -> ProjectExplorerStylePatch {
    preferred_width: "preferred-width" => number,
    header_height: "header-height" => number,
});

define_style_patch_parser!(activity_patch -> ActivityBarStylePatch {
    width: "width" => number_min(1.0),
    item_height: "item-height" => number_min(1.0),
    icon_size: "icon-size" => number_min(1.0),
});

define_style_patch_parser!(workbench_patch -> WorkbenchStylePatch {
    title_bar_height: "title-bar-height" => number,
    title_bar_leading_inset: "title-bar-leading-inset" => number,
    activity_bar_width: "activity-bar-width" => number,
    status_bar_height: "status-bar-height" => number,
    primary_min_size: "primary-min-size" => number,
    primary_max_size: "primary-max-size" => number,
    secondary_min_size: "secondary-min-size" => number,
    secondary_max_size: "secondary-max-size" => number,
    panel_min_size: "panel-min-size" => number,
    panel_max_size: "panel-max-size" => number,
    editor_min_width: "editor-min-width" => number,
    editor_min_height: "editor-min-height" => number,
    splitter_size: "splitter-size" => number,
    splitter_style: "splitter-style" => splitter_style,
    splitter_hit_extend: "splitter-hit-extend" => number,
    splitter_collapse_threshold: "splitter-collapse-threshold" => number,
    region_border_width: "region-border-width" => number,
    region_corner_radius: "region-corner-radius" => number,
    layout_control_width: "layout-control-width" => number,
    layout_control_gap: "layout-control-gap" => number,
    layout_control_inset: "layout-control-inset" => number,
    layout_control_corner_radius: "layout-control-corner-radius" => number,
    background: "background" => color,
    title_background: "title-background" => color,
    activity_background: "activity-background" => color,
    side_bar_background: "side-bar-background" => color,
    editor_background: "editor-background" => color,
    panel_background: "panel-background" => color,
    status_background: "status-background" => color,
    border: "border-color" => color,
    splitter_hover: "splitter-hover-color" => color,
    splitter_active: "splitter-active-color" => color,
    text: "color" => color,
    muted_text: "muted-color" => color,
    command_center_background: "command-center-background" => color,
    layout_control_hover_background: "layout-control-hover-background" => color,
    layout_control_icon: "layout-control-icon-color" => color,
});

define_style_patch_parser!(log_patch -> LogViewStylePatch {
    row_height: "row-height" => number_min(1.0),
    message_offset: "message-offset" => number_min(0.0),
    sequence_font_size: "sequence-font-size" => number_min(1.0),
    kind_font_size: "kind-font-size" => number_min(1.0),
    message_font_size: "message-font-size" => number_min(1.0),
});

define_style_patch_parser!(sidebar_patch -> crate::SideBarHostStylePatch {
    preferred_width: "preferred-width" => number,
    title_height: "title-height" => number,
    background: "background" => color_or_none,
    title_background: "title-background" => color_or_none,
    border: "border-color" => color_or_none,
    title: "color" => color_or_none,
});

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
impl_patch_fields!(WorkbenchStylePatch; preferred_size, title_bar_height, title_bar_leading_inset, activity_bar_width, status_bar_height, primary_min_size, primary_max_size, secondary_min_size, secondary_max_size, panel_min_size, panel_max_size, editor_min_width, editor_min_height, splitter_size, splitter_style, splitter_hit_extend, splitter_collapse_threshold, region_border_width, region_corner_radius, background, title_background, activity_background, side_bar_background, editor_background, panel_background, status_background, border, splitter_hover, splitter_active, text, muted_text, command_center_background, layout_control_hover_background, layout_control_icon, layout_control_width, layout_control_gap, layout_control_inset, layout_control_corner_radius);
impl_patch_fields!(LogViewStylePatch; row_height, content_padding, message_offset, sequence_font_size, kind_font_size, message_font_size, border_color, selection_color, progress_track, progress_fill, empty_text, sequence_text, message_text, muted_message_text, row_hover, focus_border, divider_color, command_color, success_color, pending_color, error_color, info_color, error_background, message_font_role, meta_font_role);
impl_patch_fields!(ConsoleDrawerStylePatch; preferred_height, min_height, toolbar_height, command_height, background, border, accent);
impl_patch_fields!(StatOverlayStylePatch; width, panel_gap, background, border, title, label, value);
impl_patch_fields!(WorkbenchViewGridStylePatch; min_group_size, splitter_size, background, border, tab_bar_height);
impl_patch_fields!(EditorWorkspaceShellStylePatch; menu_height, shell_height, tab_height, status_height, left_width, right_width, splitter_size, background, chrome_background, border);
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

macro_rules! impl_patch_owner {
    ($widget:ty => $patch:ty) => {
        impl PatchOwner<$patch> for $widget {
            fn declared_patch(&self) -> $patch {
                self.declarative_patch_state().0
            }
            fn whole_style_owned(&self) -> bool {
                self.declarative_patch_state().1
            }
        }
    };
    ($widget:ty => $patch:ty, tag = $tag:literal, validate = $validate:ident) => {
        impl PatchOwner<$patch> for $widget {
            fn validate_patch(
                &self,
                patch: &$patch,
                theme: &eui::Theme,
            ) -> Result<(), DeclarativeError> {
                self.$validate(patch, theme)
                    .map_err(|message| DeclarativeError::Build {
                        tag: $tag.into(),
                        message,
                    })
            }

            fn declared_patch(&self) -> $patch {
                self.declarative_patch_state().0
            }
            fn whole_style_owned(&self) -> bool {
                self.declarative_patch_state().1
            }
        }
    };
}

impl_patch_owner!(SideBarHost => crate::SideBarHostStylePatch);
impl_patch_owner!(ProjectBrowser => ProjectBrowserStylePatch);
impl_patch_owner!(ProjectExplorer => ProjectExplorerStylePatch);
impl_patch_owner!(ActivityBar => ActivityBarStylePatch);
impl_patch_owner!(Workbench => WorkbenchStylePatch, tag = "Workbench", validate = validate_declarative_patch);
impl_patch_owner!(LogView => LogViewStylePatch);
impl_patch_owner!(ConsoleDrawer => ConsoleDrawerStylePatch);
impl_patch_owner!(StatOverlay => StatOverlayStylePatch);
impl_patch_owner!(WorkbenchViewGrid => WorkbenchViewGridStylePatch);
impl_patch_owner!(EditorWorkspaceShell => EditorWorkspaceShellStylePatch);

