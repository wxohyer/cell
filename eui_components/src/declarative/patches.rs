//! 复合组件 CSS 样式补丁构建器与 `WidgetStyleAdapter` 注册。

use eui::{DeclarativeError, UiElement, Widget, WidgetFactoryRegistry};
use math::Color32;

use crate::{
    ActivityBar, ActivityBarStylePatch, LogView, LogViewStylePatch, ProjectBrowser,
    ProjectBrowserStylePatch, ProjectExplorer, ProjectExplorerStylePatch, SideBarHost, Workbench,
    WorkbenchStylePatch,
};

use super::helpers::{number, parse_color, property};

pub(super) fn register_style_adapters(
    registry: &mut WidgetFactoryRegistry,
) -> Result<(), DeclarativeError> {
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

pub(super) fn browser_patch(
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

pub(super) fn explorer_patch(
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

pub(super) fn activity_patch(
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

pub(super) fn workbench_patch(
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

pub(super) fn log_patch(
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

pub(super) fn sidebar_patch(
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

