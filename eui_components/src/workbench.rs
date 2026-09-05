use eui::{
    CursorIcon, EventContext, EventState, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, PointerButton, PointerEventKind, Renderer, StrokeStyle, Theme, UiAction,
    UiActionKind, UiActionValue, UiDockRegion, UiEvent, UiEventKind, UiEventPhase, Widget,
    WidgetId, WidgetInvalidation, WidgetRef, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::SideBarPage;
use crate::activity_bar::ActivityTarget;
use crate::workbench_bar::{
    WorkbenchBarEdge, WorkbenchBottomBar, WorkbenchBottomBarStyle, WorkbenchTitleBar,
    WorkbenchTitleBarControl, WorkbenchTitleBarStyle,
};
use crate::{
    ActivityBar, ActivityIcon, ActivityItem, SideBarHost, SideBarViewAxis, SideBarViewPlacement,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum WorkbenchSide {
    Left,
    Right,
}

impl WorkbenchSide {
    fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum WorkbenchPanelPosition {
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkbenchRegion {
    ActivityBar,
    PrimarySideBar,
    Editor,
    SecondarySideBar,
    Panel,
    TitleBar,
    StatusBar,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkbenchLayoutState {
    pub primary_side: WorkbenchSide,
    pub panel_position: WorkbenchPanelPosition,
    pub title_bar_visible: bool,
    pub activity_bar_visible: bool,
    pub primary_side_bar_visible: bool,
    pub secondary_side_bar_visible: bool,
    pub panel_visible: bool,
    pub panel_maximized: bool,
    pub status_bar_visible: bool,
    pub layout_controls_visible: bool,
    pub centered_layout: bool,
    pub primary_side_bar_size: f32,
    pub secondary_side_bar_size: f32,
    pub panel_size: f32,
    pub centered_editor_width: f32,
}

impl Default for WorkbenchLayoutState {
    fn default() -> Self {
        Self {
            primary_side: WorkbenchSide::Left,
            panel_position: WorkbenchPanelPosition::Bottom,
            title_bar_visible: true,
            activity_bar_visible: true,
            primary_side_bar_visible: true,
            secondary_side_bar_visible: true,
            panel_visible: true,
            panel_maximized: false,
            status_bar_visible: true,
            layout_controls_visible: true,
            centered_layout: false,
            primary_side_bar_size: 260.0,
            secondary_side_bar_size: 300.0,
            panel_size: 220.0,
            centered_editor_width: 880.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkbenchChrome {
    pub application_name: String,
    pub command_center_text: String,
    pub status_left: String,
    pub status_right: String,
}

impl Default for WorkbenchChrome {
    fn default() -> Self {
        Self {
            application_name: "Cell Workbench".to_owned(),
            command_center_text: "Search".to_owned(),
            status_left: String::new(),
            status_right: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkbenchStyle {
    pub preferred_size: Vec2,
    pub title_bar_height: f32,
    pub title_bar_leading_inset: f32,
    pub activity_bar_width: f32,
    pub status_bar_height: f32,
    pub primary_min_size: f32,
    pub primary_max_size: f32,
    pub secondary_min_size: f32,
    pub secondary_max_size: f32,
    pub panel_min_size: f32,
    pub panel_max_size: f32,
    pub editor_min_width: f32,
    pub editor_min_height: f32,
    pub splitter_size: f32,
    pub splitter_hit_extend: f32,
    pub splitter_collapse_threshold: f32,
    pub region_border_width: f32,
    pub region_corner_radius: f32,
    pub background: Color32,
    pub title_background: Color32,
    pub activity_background: Color32,
    pub side_bar_background: Color32,
    pub editor_background: Color32,
    pub panel_background: Color32,
    pub status_background: Color32,
    pub border: Color32,
    pub splitter_hover: Color32,
    pub splitter_active: Color32,
    pub text: Color32,
    pub muted_text: Color32,
    pub command_center_background: Color32,
    pub layout_control_hover_background: Color32,
    pub layout_control_icon: Color32,
    pub layout_control_width: f32,
    pub layout_control_gap: f32,
    pub layout_control_inset: f32,
    pub layout_control_corner_radius: f32,
}

impl WorkbenchStyle {
    fn same_layout(&self, other: &Self) -> bool {
        self.preferred_size == other.preferred_size
            && self.title_bar_height == other.title_bar_height
            && self.title_bar_leading_inset == other.title_bar_leading_inset
            && self.activity_bar_width == other.activity_bar_width
            && self.status_bar_height == other.status_bar_height
            && self.primary_min_size == other.primary_min_size
            && self.primary_max_size == other.primary_max_size
            && self.secondary_min_size == other.secondary_min_size
            && self.secondary_max_size == other.secondary_max_size
            && self.panel_min_size == other.panel_min_size
            && self.panel_max_size == other.panel_max_size
            && self.editor_min_width == other.editor_min_width
            && self.editor_min_height == other.editor_min_height
            && self.splitter_size == other.splitter_size
            && self.splitter_hit_extend == other.splitter_hit_extend
            && self.splitter_collapse_threshold == other.splitter_collapse_threshold
            && self.region_border_width == other.region_border_width
            && self.region_corner_radius == other.region_corner_radius
            && self.layout_control_width == other.layout_control_width
            && self.layout_control_gap == other.layout_control_gap
            && self.layout_control_inset == other.layout_control_inset
            && self.layout_control_corner_radius == other.layout_control_corner_radius
    }

    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            preferred_size: Vec2::new(1440.0, 900.0),
            title_bar_height: 35.0,
            title_bar_leading_inset: 0.0,
            activity_bar_width: 48.0,
            status_bar_height: 22.0,
            primary_min_size: 170.0,
            primary_max_size: 520.0,
            secondary_min_size: 200.0,
            secondary_max_size: 560.0,
            panel_min_size: 120.0,
            panel_max_size: 640.0,
            editor_min_width: 320.0,
            editor_min_height: 180.0,
            // Workbench regions use the wider VS Code-style sash gutter.
            // Editor groups keep their independent one-pixel separator in
            // `WorkbenchViewGridStyle`.
            splitter_size: 4.0,
            splitter_hit_extend: 3.0,
            splitter_collapse_threshold: 72.0,
            region_border_width: 1.0,
            region_corner_radius: 5.0,
            background: theme.palette.canvas,
            title_background: theme.palette.surface,
            activity_background: theme.palette.surface,
            side_bar_background: theme.palette.surface,
            editor_background: theme.palette.canvas,
            panel_background: theme.palette.surface,
            status_background: theme.palette.surface,
            border: theme.palette.border,
            splitter_hover: theme.palette.accent,
            splitter_active: theme.palette.accent,
            text: theme.palette.text,
            muted_text: theme.palette.muted,
            command_center_background: theme.palette.field,
            layout_control_hover_background: theme.palette.elevated,
            layout_control_icon: theme.palette.muted,
            layout_control_width: 26.0,
            layout_control_gap: 2.0,
            layout_control_inset: 6.0,
            layout_control_corner_radius: theme.metrics.corner_radius.min(4.0),
        }
    }

    fn apply_patch(&mut self, patch: &WorkbenchStylePatch) {
        macro_rules! apply {
            ($($field:ident),+ $(,)?) => {
                $(if let Some(value) = patch.$field { self.$field = value; })+
            };
        }
        apply!(
            preferred_size,
            title_bar_height,
            title_bar_leading_inset,
            activity_bar_width,
            status_bar_height,
            primary_min_size,
            primary_max_size,
            secondary_min_size,
            secondary_max_size,
            panel_min_size,
            panel_max_size,
            editor_min_width,
            editor_min_height,
            splitter_size,
            splitter_hit_extend,
            splitter_collapse_threshold,
            region_border_width,
            region_corner_radius,
            background,
            title_background,
            activity_background,
            side_bar_background,
            editor_background,
            panel_background,
            status_background,
            border,
            splitter_hover,
            splitter_active,
            text,
            muted_text,
            command_center_background,
            layout_control_hover_background,
            layout_control_icon,
            layout_control_width,
            layout_control_gap,
            layout_control_inset,
            layout_control_corner_radius,
        );
    }
}

impl Default for WorkbenchStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// Field-level Workbench style overrides that continue to inherit unspecified Theme roles.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorkbenchStylePatch {
    pub preferred_size: Option<Vec2>,
    pub title_bar_height: Option<f32>,
    pub title_bar_leading_inset: Option<f32>,
    pub activity_bar_width: Option<f32>,
    pub status_bar_height: Option<f32>,
    pub primary_min_size: Option<f32>,
    pub primary_max_size: Option<f32>,
    pub secondary_min_size: Option<f32>,
    pub secondary_max_size: Option<f32>,
    pub panel_min_size: Option<f32>,
    pub panel_max_size: Option<f32>,
    pub editor_min_width: Option<f32>,
    pub editor_min_height: Option<f32>,
    pub splitter_size: Option<f32>,
    pub splitter_hit_extend: Option<f32>,
    pub splitter_collapse_threshold: Option<f32>,
    pub region_border_width: Option<f32>,
    pub region_corner_radius: Option<f32>,
    pub background: Option<Color32>,
    pub title_background: Option<Color32>,
    pub activity_background: Option<Color32>,
    pub side_bar_background: Option<Color32>,
    pub editor_background: Option<Color32>,
    pub panel_background: Option<Color32>,
    pub status_background: Option<Color32>,
    pub border: Option<Color32>,
    pub splitter_hover: Option<Color32>,
    pub splitter_active: Option<Color32>,
    pub text: Option<Color32>,
    pub muted_text: Option<Color32>,
    pub command_center_background: Option<Color32>,
    pub layout_control_hover_background: Option<Color32>,
    pub layout_control_icon: Option<Color32>,
    pub layout_control_width: Option<f32>,
    pub layout_control_gap: Option<f32>,
    pub layout_control_inset: Option<f32>,
    pub layout_control_corner_radius: Option<f32>,
}

impl WorkbenchStylePatch {
    fn merge(&mut self, newer: Self) {
        macro_rules! merge {
            ($($field:ident),+ $(,)?) => {
                $(if newer.$field.is_some() { self.$field = newer.$field; })+
            };
        }
        merge!(
            preferred_size,
            title_bar_height,
            title_bar_leading_inset,
            activity_bar_width,
            status_bar_height,
            primary_min_size,
            primary_max_size,
            secondary_min_size,
            secondary_max_size,
            panel_min_size,
            panel_max_size,
            editor_min_width,
            editor_min_height,
            splitter_size,
            splitter_hit_extend,
            splitter_collapse_threshold,
            region_border_width,
            region_corner_radius,
            background,
            title_background,
            activity_background,
            side_bar_background,
            editor_background,
            panel_background,
            status_background,
            border,
            splitter_hover,
            splitter_active,
            text,
            muted_text,
            command_center_background,
            layout_control_hover_background,
            layout_control_icon,
            layout_control_width,
            layout_control_gap,
            layout_control_inset,
            layout_control_corner_radius,
        );
    }
}

#[derive(Clone, Copy, Debug)]
struct WorkbenchGeometry {
    title_bar: Rect,
    activity_bar: Rect,
    primary_side_bar: Rect,
    editor: Rect,
    secondary_side_bar: Rect,
    panel: Rect,
    status_bar: Rect,
}

impl Default for WorkbenchGeometry {
    fn default() -> Self {
        Self {
            title_bar: zero_rect(),
            activity_bar: zero_rect(),
            primary_side_bar: zero_rect(),
            editor: zero_rect(),
            secondary_side_bar: zero_rect(),
            panel: zero_rect(),
            status_bar: zero_rect(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SplitterKind {
    Primary,
    Secondary,
    Panel,
}

#[derive(Clone, Copy, Debug)]
struct WorkbenchSplitter {
    kind: SplitterKind,
    visual: Rect,
    hit: Rect,
    cursor: CursorIcon,
    collapsed: bool,
}

#[derive(Clone, Copy, Debug)]
struct SplitterDrag {
    kind: SplitterKind,
    pointer_start: Vec2,
    size_start: f32,
    previous_size: f32,
    was_collapsed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SideBarSlot {
    Primary,
    Secondary,
    Panel,
}

#[derive(Clone, Debug)]
struct SideBarPageDragCandidate {
    source: SideBarSlot,
    source_container: Option<String>,
    key: String,
    title: String,
    icon: Option<ActivityIcon>,
    origin: Vec2,
}

#[derive(Clone, Debug)]
struct SideBarPageDrag {
    source: SideBarSlot,
    source_container: Option<String>,
    key: String,
    title: String,
    icon: Option<ActivityIcon>,
    position: Vec2,
}

#[derive(Clone, Debug)]
struct SideBarPageDropTarget {
    target: SideBarSlot,
    mode: SideBarPageDropMode,
    bounds: Rect,
}

#[derive(Clone, Debug)]
enum SideBarPageDropMode {
    Insert {
        index: usize,
    },
    Merge {
        target_key: String,
        placement: SideBarViewPlacement,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SideBarPageDragOutcome {
    None,
    Dragging,
    Moved,
}

/// A reusable, business-neutral application workbench inspired by VS Code's layout model.
///
/// The workbench owns only spatial state and Widget slots. Applications own view registration,
/// commands, persistence, editor documents, terminal sessions, and every other domain service.
pub struct Workbench {
    id: WidgetId,
    bounds: Rect,
    style: WorkbenchStyle,
    style_patch: WorkbenchStylePatch,
    chrome: WorkbenchChrome,
    layout_state: WorkbenchLayoutState,
    activity_bar: Option<WidgetRef>,
    primary_side_bar: WidgetRef,
    editor: WidgetRef,
    secondary_side_bar: WidgetRef,
    panel: WidgetRef,
    title_bar: WorkbenchTitleBar,
    bottom_bar: WorkbenchBottomBar,
    overlay: Option<WidgetRef>,
    modal: Option<WidgetRef>,
    geometry: WorkbenchGeometry,
    splitters: Vec<WorkbenchSplitter>,
    hovered_splitter: Option<SplitterKind>,
    dragging_splitter: Option<SplitterDrag>,
    side_bar_drag_candidate: Option<SideBarPageDragCandidate>,
    side_bar_drag: Option<SideBarPageDrag>,
    side_bar_drop_target: Option<SideBarPageDropTarget>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Workbench {
    pub(crate) fn validate_declarative_patch(
        &self,
        patch: &WorkbenchStylePatch,
        theme: &eui::Theme,
    ) -> Result<(), String> {
        let mut style = if self.theme_managed {
            WorkbenchStyle::from_theme(theme)
        } else {
            self.style
        };
        style.apply_patch(&self.style_patch);
        style.apply_patch(patch);
        for (name, min, max) in [
            ("primary", style.primary_min_size, style.primary_max_size),
            (
                "secondary",
                style.secondary_min_size,
                style.secondary_max_size,
            ),
            ("panel", style.panel_min_size, style.panel_max_size),
        ] {
            if !min.is_finite() || !max.is_finite() || min > max {
                return Err(format!(
                    "{name} min-size must be finite and at most max-size"
                ));
            }
        }
        Ok(())
    }

    fn apply_resolved_style(&mut self, style: WorkbenchStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }

    pub(crate) fn declarative_patch_state(&self) -> (WorkbenchStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn new(
        mut primary_side_bar: WidgetRef,
        editor: WidgetRef,
        mut secondary_side_bar: WidgetRef,
        mut panel: WidgetRef,
    ) -> Self {
        if let Some(host) = primary_side_bar.as_any_mut().downcast_mut::<SideBarHost>() {
            host.set_tab_bar_visibility(eui::TabBarVisibility::Hidden);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = secondary_side_bar
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        {
            host.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = panel.as_any_mut().downcast_mut::<SideBarHost>() {
            host.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
            host.set_view_axis(SideBarViewAxis::Horizontal);
        }
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            style: WorkbenchStyle::default(),
            style_patch: WorkbenchStylePatch::default(),
            chrome: WorkbenchChrome::default(),
            layout_state: WorkbenchLayoutState::default(),
            activity_bar: None,
            primary_side_bar,
            editor,
            secondary_side_bar,
            panel,
            title_bar: WorkbenchTitleBar::new(),
            bottom_bar: WorkbenchBottomBar::new(),
            overlay: None,
            modal: None,
            geometry: WorkbenchGeometry::default(),
            splitters: Vec::new(),
            hovered_splitter: None,
            dragging_splitter: None,
            side_bar_drag_candidate: None,
            side_bar_drag: None,
            side_bar_drop_target: None,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_style(mut self, style: WorkbenchStyle) -> Self {
        self.style = style;
        self.style_patch = WorkbenchStylePatch::default();
        self.theme_managed = false;
        self.normalize_layout_state();
        self
    }

    pub fn with_chrome(mut self, chrome: WorkbenchChrome) -> Self {
        self.chrome = chrome;
        self
    }

    pub fn set_activity_bar(&mut self, activity_bar: Option<WidgetRef>) {
        self.activity_bar = activity_bar;
        self.sync_activity_from_layout();
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_title_action(&mut self, action: Option<WidgetRef>) {
        self.title_bar.set_trailing(action);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_command_center(&mut self, command_center: Option<WidgetRef>) {
        self.title_bar.set_center(command_center);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_title_bar_menu(&mut self, menu: Option<WidgetRef>) {
        self.title_bar.set_leading(menu);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn title_bar_menu(&self) -> Option<&dyn Widget> {
        self.title_bar.leading()
    }

    pub fn set_status_accessory(&mut self, accessory: Option<WidgetRef>) {
        self.bottom_bar.set_right(accessory);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn title_bar(&self) -> &WorkbenchTitleBar {
        &self.title_bar
    }

    pub fn set_title_bar(&mut self, title_bar: WorkbenchTitleBar) {
        self.title_bar = title_bar;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn title_bar_mut(&mut self) -> &mut WorkbenchTitleBar {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.title_bar
    }

    pub fn bottom_bar(&self) -> &WorkbenchBottomBar {
        &self.bottom_bar
    }

    pub fn set_bottom_bar(&mut self, bottom_bar: WorkbenchBottomBar) {
        self.bottom_bar = bottom_bar;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn bottom_bar_mut(&mut self) -> &mut WorkbenchBottomBar {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.bottom_bar
    }

    pub fn set_overlay(&mut self, overlay: Option<WidgetRef>) {
        self.overlay = overlay;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_modal(&mut self, modal: Option<WidgetRef>) {
        self.modal = modal;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn chrome(&self) -> &WorkbenchChrome {
        &self.chrome
    }

    pub fn chrome_mut(&mut self) -> &mut WorkbenchChrome {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.chrome
    }

    pub fn style(&self) -> &WorkbenchStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut WorkbenchStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// Applies explicit fields without freezing the remaining Theme-managed style.
    pub fn apply_style_patch(&mut self, patch: WorkbenchStylePatch) {
        self.style_patch.merge(patch);
        let mut style = self.style;
        style.apply_patch(&patch);
        self.apply_resolved_style(style);
        self.normalize_layout_state();
    }

    pub fn style_patch(&self) -> &WorkbenchStylePatch {
        &self.style_patch
    }

    pub fn layout_state(&self) -> &WorkbenchLayoutState {
        &self.layout_state
    }

    pub fn snapshot(&self) -> WorkbenchLayoutState {
        self.layout_state.clone()
    }

    pub fn restore(&mut self, state: &WorkbenchLayoutState) {
        self.layout_state = state.clone();
        self.normalize_layout_state();
        self.sync_hosts_from_layout();
        self.sync_activity_from_layout();
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn reset_layout(&mut self) {
        self.restore(&WorkbenchLayoutState::default());
    }

    pub fn set_primary_side(&mut self, side: WorkbenchSide) {
        if self.layout_state.primary_side != side {
            self.layout_state.primary_side = side;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_panel_position(&mut self, position: WorkbenchPanelPosition) {
        if self.layout_state.panel_position != position {
            self.layout_state.panel_position = position;
            self.sync_hosts_from_layout();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_region_visible(&mut self, region: WorkbenchRegion, visible: bool) {
        let target = match region {
            WorkbenchRegion::ActivityBar => &mut self.layout_state.activity_bar_visible,
            WorkbenchRegion::PrimarySideBar => &mut self.layout_state.primary_side_bar_visible,
            WorkbenchRegion::SecondarySideBar => &mut self.layout_state.secondary_side_bar_visible,
            WorkbenchRegion::Panel => &mut self.layout_state.panel_visible,
            WorkbenchRegion::TitleBar => &mut self.layout_state.title_bar_visible,
            WorkbenchRegion::StatusBar => &mut self.layout_state.status_bar_visible,
            WorkbenchRegion::Editor => return,
        };
        if *target != visible {
            *target = visible;
            match region {
                WorkbenchRegion::PrimarySideBar => {
                    if let Some(host) = self
                        .primary_side_bar
                        .as_any_mut()
                        .downcast_mut::<SideBarHost>()
                    {
                        host.set_visible(visible);
                    }
                }
                WorkbenchRegion::SecondarySideBar => {
                    if let Some(host) = self
                        .secondary_side_bar
                        .as_any_mut()
                        .downcast_mut::<SideBarHost>()
                    {
                        host.set_visible(visible);
                    }
                }
                WorkbenchRegion::Panel => {
                    if let Some(host) = self.panel.as_any_mut().downcast_mut::<SideBarHost>() {
                        host.set_visible(visible);
                    }
                }
                WorkbenchRegion::ActivityBar
                | WorkbenchRegion::Editor
                | WorkbenchRegion::TitleBar
                | WorkbenchRegion::StatusBar => {}
            }
            if matches!(
                region,
                WorkbenchRegion::PrimarySideBar | WorkbenchRegion::Panel
            ) {
                self.sync_activity_from_layout();
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn toggle_primary_side_bar(&mut self) {
        let visible = !self.layout_state.primary_side_bar_visible;
        self.set_region_visible(WorkbenchRegion::PrimarySideBar, visible);
    }

    pub fn toggle_secondary_side_bar(&mut self) {
        let visible = !self.layout_state.secondary_side_bar_visible;
        self.set_region_visible(WorkbenchRegion::SecondarySideBar, visible);
    }

    pub fn toggle_panel(&mut self) {
        let visible = !self.layout_state.panel_visible;
        self.set_region_visible(WorkbenchRegion::Panel, visible);
    }

    pub fn set_panel_maximized(&mut self, maximized: bool) {
        let mut changed = self.layout_state.panel_maximized != maximized;
        if changed {
            self.layout_state.panel_maximized = maximized;
        }
        if maximized && !self.layout_state.panel_visible {
            self.layout_state.panel_visible = true;
            changed = true;
        }
        self.sync_hosts_from_layout();
        if maximized {
            self.sync_panel_activity_from_layout();
        } else {
            self.sync_activity_from_layout();
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_centered_layout(&mut self, centered: bool) {
        if self.layout_state.centered_layout != centered {
            self.layout_state.centered_layout = centered;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn primary_side_bar(&self) -> &dyn Widget {
        self.primary_side_bar.as_ref()
    }

    pub fn activity_bar(&self) -> Option<&dyn Widget> {
        self.activity_bar.as_deref()
    }

    pub fn activity_bar_mut(&mut self) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.layout_dirty = true;
        self.activity_bar
            .as_mut()
            .map(|widget| widget.as_mut() as &mut dyn Widget)
    }

    pub fn primary_side_bar_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.primary_side_bar.as_mut()
    }

    pub fn editor(&self) -> &dyn Widget {
        self.editor.as_ref()
    }

    pub fn editor_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.editor.as_mut()
    }

    pub fn secondary_side_bar(&self) -> &dyn Widget {
        self.secondary_side_bar.as_ref()
    }

    pub fn secondary_side_bar_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.secondary_side_bar.as_mut()
    }

    pub fn panel(&self) -> &dyn Widget {
        self.panel.as_ref()
    }

    pub fn panel_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.layout_dirty = true;
        self.panel.as_mut()
    }

    pub fn region_bounds(&self, region: WorkbenchRegion) -> Rect {
        match region {
            WorkbenchRegion::ActivityBar => self.geometry.activity_bar,
            WorkbenchRegion::PrimarySideBar => self.geometry.primary_side_bar,
            WorkbenchRegion::Editor => self.geometry.editor,
            WorkbenchRegion::SecondarySideBar => self.geometry.secondary_side_bar,
            WorkbenchRegion::Panel => self.geometry.panel,
            WorkbenchRegion::TitleBar => self.geometry.title_bar,
            WorkbenchRegion::StatusBar => self.geometry.status_bar,
        }
    }

    /// Returns whether a point belongs to non-interactive Workbench title-bar
    /// chrome that the platform host may use for native window dragging.
    pub fn is_title_bar_drag_region(&self, position: Vec2) -> bool {
        self.title_bar.is_drag_region(position)
    }

    fn normalize_layout_state(&mut self) {
        self.layout_state.primary_side_bar_size = self
            .layout_state
            .primary_side_bar_size
            .clamp(self.style.primary_min_size, self.style.primary_max_size);
        self.layout_state.secondary_side_bar_size = self
            .layout_state
            .secondary_side_bar_size
            .clamp(self.style.secondary_min_size, self.style.secondary_max_size);
        self.layout_state.panel_size = self
            .layout_state
            .panel_size
            .clamp(self.style.panel_min_size, self.style.panel_max_size);
        self.layout_state.centered_editor_width = self
            .layout_state
            .centered_editor_width
            .max(self.style.editor_min_width);
    }

    fn sync_activity_from_layout(&mut self) {
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            let visible = match activity.active_target() {
                Some(ActivityTarget::Panel) => self.layout_state.panel_visible,
                Some(ActivityTarget::PrimarySideBar) | None => {
                    self.layout_state.primary_side_bar_visible
                }
            };
            activity.set_sidebar_visible(visible);
        }
    }

    fn sync_panel_activity_from_layout(&mut self) {
        let panel_key = self
            .panel
            .as_any()
            .downcast_ref::<SideBarHost>()
            .and_then(SideBarHost::active_key)
            .map(str::to_owned);
        let mut matched_panel_activity = false;
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            && let Some(panel_key) = panel_key
            && activity.items().iter().any(|item| {
                item.key == panel_key && item.target == ActivityTarget::Panel && item.visible
            })
        {
            activity.set_active_key(Some(&panel_key));
            activity.set_sidebar_visible(self.layout_state.panel_visible);
            matched_panel_activity = true;
        }
        if !matched_panel_activity {
            self.sync_activity_from_layout();
        }
    }

    fn sync_bars_from_layout(&mut self) {
        let primary_edge = match self.layout_state.primary_side {
            WorkbenchSide::Left => WorkbenchBarEdge::Left,
            WorkbenchSide::Right => WorkbenchBarEdge::Right,
        };
        let secondary_edge = match self.layout_state.primary_side.opposite() {
            WorkbenchSide::Left => WorkbenchBarEdge::Left,
            WorkbenchSide::Right => WorkbenchBarEdge::Right,
        };
        let panel_edge = match self.layout_state.panel_position {
            WorkbenchPanelPosition::Bottom => WorkbenchBarEdge::Bottom,
            WorkbenchPanelPosition::Left => WorkbenchBarEdge::Left,
            WorkbenchPanelPosition::Right => WorkbenchBarEdge::Right,
        };
        self.title_bar.set_presentation(
            &self.chrome.application_name,
            &self.chrome.command_center_text,
            [
                WorkbenchTitleBarControl {
                    edge: primary_edge,
                    visible: self.layout_state.primary_side_bar_visible,
                },
                WorkbenchTitleBarControl {
                    edge: panel_edge,
                    visible: self.layout_state.panel_visible,
                },
                WorkbenchTitleBarControl {
                    edge: secondary_edge,
                    visible: self.layout_state.secondary_side_bar_visible,
                },
            ],
            self.layout_state.layout_controls_visible,
            WorkbenchTitleBarStyle {
                background: self.style.title_background,
                text: self.style.text,
                muted: self.style.muted_text,
                border: self.style.border,
                command_background: self.style.command_center_background,
                control_hover_background: self.style.layout_control_hover_background,
                control_icon: self.style.layout_control_icon,
                leading_inset: self.style.title_bar_leading_inset,
                control_width: self.style.layout_control_width,
                control_gap: self.style.layout_control_gap,
                control_inset: self.style.layout_control_inset,
                control_corner_radius: self.style.layout_control_corner_radius,
            },
        );
        self.bottom_bar.set_presentation(
            &self.chrome.status_left,
            &self.chrome.status_right,
            WorkbenchBottomBarStyle {
                background: self.style.status_background,
                text: self.style.muted_text,
            },
        );
    }

    fn sync_hosts_from_layout(&mut self) {
        let primary_visible = self.layout_state.primary_side_bar_visible;
        let secondary_visible = self.layout_state.secondary_side_bar_visible;
        let panel_visible = self.layout_state.panel_visible;
        if let Some(host) = self
            .primary_side_bar
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        {
            host.set_visible(primary_visible);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = self
            .secondary_side_bar
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        {
            host.set_visible(secondary_visible);
            host.set_view_axis(SideBarViewAxis::Vertical);
        }
        if let Some(host) = self.panel.as_any_mut().downcast_mut::<SideBarHost>() {
            host.set_visible(panel_visible);
            host.set_view_axis(
                if self.layout_state.panel_position == WorkbenchPanelPosition::Bottom {
                    SideBarViewAxis::Horizontal
                } else {
                    SideBarViewAxis::Vertical
                },
            );
        }
    }

    fn sync_layout_from_activity(&mut self) -> bool {
        let Some(activity) = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
        else {
            return false;
        };
        let active_key = activity.active_key().map(str::to_owned);
        let active_target = activity.active_target().unwrap_or_default();
        let visible = activity.sidebar_visible();
        let changed = match active_target {
            ActivityTarget::PrimarySideBar => {
                let mut changed = self.layout_state.primary_side_bar_visible != visible;
                self.layout_state.primary_side_bar_visible = visible;
                if let Some(sidebar) = self
                    .primary_side_bar
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                {
                    changed |= sidebar.is_visible() != visible;
                    sidebar.set_visible(visible);
                    if let Some(key) = active_key {
                        changed |= sidebar.active_key() != Some(key.as_str());
                        sidebar.set_active_key(&key);
                    }
                }
                changed
            }
            ActivityTarget::Panel => {
                let mut changed = self.layout_state.panel_visible != visible;
                self.layout_state.panel_visible = visible;
                if let Some(panel) = self.panel.as_any_mut().downcast_mut::<SideBarHost>() {
                    changed |= panel.is_visible() != visible;
                    panel.set_visible(visible);
                    if let Some(key) = active_key {
                        changed |= panel.active_key() != Some(key.as_str());
                        panel.set_active_key(&key);
                    }
                }
                changed
            }
        };
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
    }

    fn clear_competing_drag_interactions(&mut self) {
        self.hovered_splitter = None;
        self.dragging_splitter = None;
        self.title_bar.update_controls(&EventState::default());
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn side_bar_host(&self, slot: SideBarSlot) -> Option<&SideBarHost> {
        match slot {
            SideBarSlot::Primary => self.primary_side_bar.as_any().downcast_ref::<SideBarHost>(),
            SideBarSlot::Secondary => self
                .secondary_side_bar
                .as_any()
                .downcast_ref::<SideBarHost>(),
            SideBarSlot::Panel => self.panel.as_any().downcast_ref::<SideBarHost>(),
        }
    }

    fn side_bar_host_mut(&mut self, slot: SideBarSlot) -> Option<&mut SideBarHost> {
        match slot {
            SideBarSlot::Primary => self
                .primary_side_bar
                .as_any_mut()
                .downcast_mut::<SideBarHost>(),
            SideBarSlot::Secondary => self
                .secondary_side_bar
                .as_any_mut()
                .downcast_mut::<SideBarHost>(),
            SideBarSlot::Panel => self.panel.as_any_mut().downcast_mut::<SideBarHost>(),
        }
    }

    fn side_bar_slot_for_tab_target(&self, target: WidgetId) -> Option<SideBarSlot> {
        [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ]
        .into_iter()
        .find(|slot| {
            self.side_bar_host(*slot)
                .is_some_and(|host| host.tab_id() == target)
        })
    }

    fn side_bar_view_header_at(
        &self,
        target: WidgetId,
        position: Vec2,
    ) -> Option<(SideBarSlot, String, String, String)> {
        [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ]
        .into_iter()
        .find_map(|slot| {
            self.side_bar_host(slot)
                .and_then(|host| host.view_header_at_target(target, position))
                .map(|(container, key, title)| {
                    (slot, container.to_owned(), key.to_owned(), title.to_owned())
                })
        })
    }

    fn cancel_side_bar_view_interactions(&mut self) {
        for slot in [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ] {
            if let Some(host) = self.side_bar_host_mut(slot) {
                host.cancel_view_interactions();
            }
        }
    }

    fn preserve_empty_drop_host(&mut self, source: SideBarSlot) {
        if !self
            .side_bar_host(source)
            .is_some_and(|host| host.pages().is_empty())
        {
            return;
        }
        if let Some(host) = self.side_bar_host_mut(source) {
            host.set_visible(true);
        }
        match source {
            SideBarSlot::Primary => {
                self.layout_state.primary_side_bar_visible = true;
                if let Some(activity) = self
                    .activity_bar
                    .as_mut()
                    .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
                {
                    activity.set_active_key(None);
                    activity.set_sidebar_visible(true);
                }
            }
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn sync_primary_activity_presentations(&mut self) {
        let presentations = self
            .side_bar_host(SideBarSlot::Primary)
            .map(|host| {
                host.pages()
                    .iter()
                    .map(|page| {
                        let icon = page.icon.clone().unwrap_or_else(|| {
                            ActivityIcon::glyph(
                                page.title.chars().next().unwrap_or('□').to_string(),
                            )
                        });
                        (page.key.clone(), page.title.clone(), icon)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            for (key, title, icon) in presentations {
                activity.set_item_presentation(&key, title, icon);
            }
        }
    }

    fn side_bar_drop_target_at(&self, position: Vec2) -> Option<SideBarPageDropTarget> {
        if self.layout_state.activity_bar_visible
            && rect_contains(self.geometry.activity_bar, position)
        {
            let host = self.side_bar_host(SideBarSlot::Primary)?;
            let index = host
                .pages()
                .iter()
                .enumerate()
                .find_map(|(index, page)| {
                    let bounds = self
                        .activity_bar
                        .as_ref()?
                        .as_any()
                        .downcast_ref::<ActivityBar>()?
                        .item_bounds_for_key(&page.key)?;
                    if position.y < (bounds.min.y + bounds.max.y) * 0.5 {
                        Some(index)
                    } else if rect_contains(bounds, position) {
                        Some(index + 1)
                    } else {
                        None
                    }
                })
                .unwrap_or(host.pages().len());
            return Some(SideBarPageDropTarget {
                target: SideBarSlot::Primary,
                mode: SideBarPageDropMode::Insert { index },
                bounds: self.geometry.activity_bar,
            });
        }
        for target in [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ] {
            let Some(host) = self.side_bar_host(target) else {
                continue;
            };
            if !host.is_visible() || !rect_contains(host.bounds(), position) {
                continue;
            }
            let tab_bar = host.tab_bar_bounds();
            if rect_contains(tab_bar, position) {
                let index = host
                    .page_tab_at(position)
                    .map(|(index, key)| {
                        let after = host.page_tab_bounds(key).is_some_and(|bounds| {
                            position.x >= (bounds.min.x + bounds.max.x) * 0.5
                        });
                        index + usize::from(after)
                    })
                    .unwrap_or(host.pages().len());
                return Some(SideBarPageDropTarget {
                    target,
                    mode: SideBarPageDropMode::Insert { index },
                    bounds: tab_bar,
                });
            }
            let content = host.content_bounds();
            if rect_contains(content, position)
                && let Some(target_key) = host.active_key()
                && host.can_merge_into(target_key)
            {
                let horizontal = target == SideBarSlot::Panel
                    && self.layout_state.panel_position == WorkbenchPanelPosition::Bottom;
                let (placement, bounds) = if horizontal {
                    let midpoint = (content.min.x + content.max.x) * 0.5;
                    if position.x < midpoint {
                        (
                            SideBarViewPlacement::Left,
                            Rect::from_min_max(content.min, Vec2::new(midpoint, content.max.y)),
                        )
                    } else {
                        (
                            SideBarViewPlacement::Right,
                            Rect::from_min_max(Vec2::new(midpoint, content.min.y), content.max),
                        )
                    }
                } else {
                    let midpoint = (content.min.y + content.max.y) * 0.5;
                    if position.y < midpoint {
                        (
                            SideBarViewPlacement::Top,
                            Rect::from_min_max(content.min, Vec2::new(content.max.x, midpoint)),
                        )
                    } else {
                        (
                            SideBarViewPlacement::Bottom,
                            Rect::from_min_max(Vec2::new(content.min.x, midpoint), content.max),
                        )
                    }
                };
                return Some(SideBarPageDropTarget {
                    target,
                    mode: SideBarPageDropMode::Merge {
                        target_key: target_key.to_owned(),
                        placement,
                    },
                    bounds,
                });
            }
            return Some(SideBarPageDropTarget {
                target,
                mode: SideBarPageDropMode::Insert {
                    index: host.pages().len(),
                },
                bounds: host.bounds(),
            });
        }
        None
    }

    fn perform_side_bar_drop(
        &mut self,
        source: SideBarSlot,
        key: &str,
        target: SideBarPageDropTarget,
    ) -> bool {
        match target.mode {
            SideBarPageDropMode::Insert { index } => {
                self.move_side_bar_page(source, target.target, key, index)
            }
            SideBarPageDropMode::Merge {
                target_key,
                placement,
            } => self.merge_side_bar_page(source, target.target, key, &target_key, placement),
        }
    }

    fn perform_side_bar_drag_drop(
        &mut self,
        drag: &SideBarPageDrag,
        target: SideBarPageDropTarget,
    ) -> bool {
        if let Some(container) = drag.source_container.as_deref() {
            self.move_side_bar_view(drag.source, container, &drag.key, target)
        } else {
            self.perform_side_bar_drop(drag.source, &drag.key, target)
        }
    }

    fn move_side_bar_view(
        &mut self,
        source: SideBarSlot,
        source_container: &str,
        view_key: &str,
        target: SideBarPageDropTarget,
    ) -> bool {
        let Some(_source_index) = self
            .side_bar_host(source)
            .and_then(|host| host.view_keys(source_container))
            .and_then(|keys| keys.iter().position(|key| *key == view_key))
        else {
            return false;
        };
        let target_accepts = match &target.mode {
            SideBarPageDropMode::Insert { .. } => self
                .side_bar_host(target.target)
                .is_some_and(|host| !host.pages().iter().any(|page| page.key == view_key)),
            SideBarPageDropMode::Merge { target_key, .. } => {
                self.side_bar_host(target.target).is_some_and(|host| {
                    host.can_merge_into(target_key)
                        && (source == target.target && source_container == target_key
                            || !host
                                .view_keys(target_key)
                                .is_some_and(|keys| keys.contains(&view_key)))
                })
            }
        };
        if !target_accepts {
            return false;
        }
        let Some(view) = self
            .side_bar_host_mut(source)
            .and_then(|host| host.take_view(source_container, view_key))
        else {
            return false;
        };
        let view_title = view.title.clone();
        let target_slot = target.target;
        let mut independent_index = None;
        let inserted = match target.mode {
            SideBarPageDropMode::Insert { index } => {
                independent_index = Some(index);
                self.side_bar_host_mut(target_slot)
                    .is_some_and(|host| host.insert_page(index, SideBarPage::from_view(view)))
            }
            SideBarPageDropMode::Merge {
                target_key,
                placement,
            } => {
                let index = match placement {
                    SideBarViewPlacement::Top | SideBarViewPlacement::Left => 0,
                    SideBarViewPlacement::Bottom | SideBarViewPlacement::Right => self
                        .side_bar_host(target_slot)
                        .and_then(|host| host.view_count(&target_key))
                        .unwrap_or(0),
                };
                self.side_bar_host_mut(target_slot)
                    .is_some_and(|host| host.insert_view(&target_key, index, view))
            }
        };
        if !inserted {
            return false;
        }
        if let Some(host) = self.side_bar_host_mut(target_slot) {
            host.set_visible(true);
            if host.pages().iter().any(|page| page.key == view_key) {
                host.set_active_key(view_key);
            }
        }
        match target_slot {
            SideBarSlot::Primary => self.layout_state.primary_side_bar_visible = true,
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        if target_slot == SideBarSlot::Primary
            && self
                .side_bar_host(SideBarSlot::Primary)
                .is_some_and(|host| host.pages().iter().any(|page| page.key == view_key))
            && let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            if !activity.items().iter().any(|item| item.key == view_key) {
                activity.add_item(ActivityItem::new(
                    view_key,
                    view_title,
                    ActivityIcon::glyph("▤"),
                ));
            }
            activity.set_visible(view_key, true);
            activity.set_pinned(view_key, true);
            activity.set_active_key(Some(view_key));
            activity.set_sidebar_visible(true);
            if let Some(index) = independent_index {
                activity.move_item(view_key, index);
            }
        }
        self.sync_primary_activity_presentations();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    fn move_side_bar_page(
        &mut self,
        source: SideBarSlot,
        target: SideBarSlot,
        key: &str,
        mut index: usize,
    ) -> bool {
        let Some(source_index) = self
            .side_bar_host(source)
            .and_then(|host| host.pages().iter().position(|page| page.key == key))
        else {
            return false;
        };
        let page_identity = self
            .side_bar_host(source)
            .and_then(|host| host.pages().get(source_index))
            .cloned()
            .expect("source page index was resolved from this host");
        if !page_identity.movable {
            return false;
        }
        if source != target
            && self
                .side_bar_host(target)
                .is_some_and(|host| host.pages().iter().any(|page| page.key == key))
        {
            return false;
        }
        if source == target && source_index < index {
            index = index.saturating_sub(1);
        }
        let Some(page) = self
            .side_bar_host_mut(source)
            .and_then(|host| host.take_page(key))
        else {
            return false;
        };
        let inserted = self
            .side_bar_host_mut(target)
            .is_some_and(|host| host.insert_page(index, page));
        if !inserted {
            return false;
        }
        if let Some(host) = self.side_bar_host_mut(target) {
            host.set_visible(true);
            host.set_active_key(key);
        }
        if source != target {
            self.preserve_empty_drop_host(source);
        }
        match target {
            SideBarSlot::Primary => self.layout_state.primary_side_bar_visible = true,
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        if target == SideBarSlot::Primary {
            if let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            {
                if !activity.items().iter().any(|item| item.key == key) {
                    let icon = page_identity.icon.clone().unwrap_or_else(|| {
                        ActivityIcon::glyph(
                            page_identity
                                .title
                                .chars()
                                .next()
                                .unwrap_or('□')
                                .to_string(),
                        )
                    });
                    activity.add_item(ActivityItem::new(key, page_identity.title.clone(), icon));
                }
                activity.set_visible(key, true);
                activity.set_pinned(key, true);
                activity.set_active_key(Some(key));
                activity.set_sidebar_visible(true);
                activity.move_item(key, index);
            }
        } else if source == SideBarSlot::Primary {
            let fallback = self.side_bar_host(SideBarSlot::Primary).and_then(|host| {
                host.active_key()
                    .map(str::to_owned)
                    .or_else(|| host.pages().first().map(|page| page.key.clone()))
            });
            if let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            {
                activity.set_visible(key, false);
                if let Some(fallback) = fallback {
                    activity.set_visible(&fallback, true);
                    activity.set_active_key(Some(&fallback));
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                } else {
                    activity.set_active_key(None);
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                }
            }
        }
        self.sync_primary_activity_presentations();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    fn merge_side_bar_page(
        &mut self,
        source: SideBarSlot,
        target: SideBarSlot,
        key: &str,
        target_key: &str,
        placement: SideBarViewPlacement,
    ) -> bool {
        if key == target_key
            || !self
                .side_bar_host(source)
                .is_some_and(|host| host.page_is_movable(key))
            || !self
                .side_bar_host(target)
                .is_some_and(|host| host.can_merge_into(target_key))
        {
            return false;
        }
        let Some(_) = self
            .side_bar_host(source)
            .and_then(|host| host.pages().iter().position(|page| page.key == key))
        else {
            return false;
        };
        let Some(page) = self
            .side_bar_host_mut(source)
            .and_then(|host| host.take_page(key))
        else {
            return false;
        };
        let merged = self
            .side_bar_host_mut(target)
            .is_some_and(|host| host.merge_page_into(target_key, page, placement));
        if !merged {
            return false;
        }
        if let Some(host) = self.side_bar_host_mut(target) {
            host.set_visible(true);
            host.set_active_key(target_key);
        }
        match target {
            SideBarSlot::Primary => self.layout_state.primary_side_bar_visible = true,
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        if source != target {
            self.preserve_empty_drop_host(source);
        }
        if source == SideBarSlot::Primary {
            let fallback = self.side_bar_host(SideBarSlot::Primary).and_then(|host| {
                host.active_key()
                    .map(str::to_owned)
                    .or_else(|| host.pages().first().map(|page| page.key.clone()))
            });
            if let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            {
                activity.set_visible(key, false);
                if target == SideBarSlot::Primary {
                    activity.set_visible(target_key, true);
                    activity.set_active_key(Some(target_key));
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                } else if let Some(fallback) = fallback {
                    activity.set_visible(&fallback, true);
                    activity.set_active_key(Some(&fallback));
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                } else {
                    activity.set_active_key(None);
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                }
            }
        } else if target == SideBarSlot::Primary
            && let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            activity.set_visible(target_key, true);
            activity.set_active_key(Some(target_key));
            activity.set_sidebar_visible(true);
        }
        self.sync_primary_activity_presentations();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    fn update_side_bar_page_drag(
        &mut self,
        target: WidgetId,
        kind: PointerEventKind,
        position: Vec2,
    ) -> SideBarPageDragOutcome {
        match kind {
            PointerEventKind::Down => {
                let Some(source) = self.side_bar_slot_for_tab_target(target) else {
                    return SideBarPageDragOutcome::None;
                };
                let Some((_, key)) = self
                    .side_bar_host(source)
                    .and_then(|host| host.page_tab_at(position))
                else {
                    return SideBarPageDragOutcome::None;
                };
                let key = key.to_owned();
                let page = self
                    .side_bar_host(source)
                    .and_then(|host| host.pages().iter().find(|page| page.key == key))
                    .cloned();
                let title = page
                    .as_ref()
                    .map(|page| page.title.clone())
                    .unwrap_or_else(|| key.clone());
                self.side_bar_drag_candidate = Some(SideBarPageDragCandidate {
                    source,
                    source_container: None,
                    key,
                    title,
                    icon: page.and_then(|page| page.icon),
                    origin: position,
                });
                SideBarPageDragOutcome::None
            }
            PointerEventKind::Move => {
                let mut started = false;
                if self.side_bar_drag.is_none()
                    && let Some(candidate) = &self.side_bar_drag_candidate
                    && (position - candidate.origin).length_squared() >= 36.0
                {
                    self.side_bar_drag = Some(SideBarPageDrag {
                        source: candidate.source,
                        source_container: candidate.source_container.clone(),
                        key: candidate.key.clone(),
                        title: candidate.title.clone(),
                        icon: candidate.icon.clone(),
                        position,
                    });
                    started = true;
                }
                if started {
                    self.cancel_side_bar_view_interactions();
                }
                if let Some(drag) = &mut self.side_bar_drag {
                    drag.position = position;
                    self.side_bar_drop_target = self.side_bar_drop_target_at(position);
                    self.dirty = true;
                    self.layout_dirty = true;
                    SideBarPageDragOutcome::Dragging
                } else {
                    SideBarPageDragOutcome::None
                }
            }
            PointerEventKind::Up => {
                if self.side_bar_drag.is_none()
                    && let Some(candidate) = &self.side_bar_drag_candidate
                    && (position - candidate.origin).length_squared() >= 36.0
                {
                    self.side_bar_drag = Some(SideBarPageDrag {
                        source: candidate.source,
                        source_container: candidate.source_container.clone(),
                        key: candidate.key.clone(),
                        title: candidate.title.clone(),
                        icon: candidate.icon.clone(),
                        position,
                    });
                    self.side_bar_drop_target = self.side_bar_drop_target_at(position);
                }
                let drag = self.side_bar_drag.take();
                let drop_target = self.side_bar_drop_target.take();
                self.side_bar_drag_candidate = None;
                self.dirty = true;
                self.layout_dirty = true;
                match (drag, drop_target) {
                    (Some(drag), Some(target)) => {
                        if self.perform_side_bar_drag_drop(&drag, target) {
                            SideBarPageDragOutcome::Moved
                        } else {
                            SideBarPageDragOutcome::None
                        }
                    }
                    _ => SideBarPageDragOutcome::None,
                }
            }
            PointerEventKind::Cancel => {
                self.side_bar_drag_candidate = None;
                self.side_bar_drag = None;
                self.side_bar_drop_target = None;
                self.dirty = true;
                self.layout_dirty = true;
                SideBarPageDragOutcome::None
            }
            PointerEventKind::Enter | PointerEventKind::Leave => SideBarPageDragOutcome::None,
        }
    }

    fn compute_side_sizes(&self, content_width: f32) -> (f32, f32, f32) {
        let activity_width =
            if self.layout_state.activity_bar_visible && self.activity_bar.is_some() {
                self.style.activity_bar_width
            } else {
                0.0
            };
        let mut primary = if self.layout_state.primary_side_bar_visible {
            self.layout_state.primary_side_bar_size
        } else {
            0.0
        };
        let mut secondary = if self.layout_state.secondary_side_bar_visible {
            self.layout_state.secondary_side_bar_size
        } else {
            0.0
        };
        let splitter_count = usize::from(primary > 0.0) + usize::from(secondary > 0.0);
        let max_sides = (content_width
            - activity_width
            - self.style.editor_min_width
            - self.style.splitter_size * splitter_count as f32)
            .max(0.0);
        let overflow = (primary + secondary - max_sides).max(0.0);
        if overflow > 0.0 {
            let secondary_floor = if secondary > 0.0 {
                self.style.secondary_min_size.min(max_sides)
            } else {
                0.0
            };
            let secondary_reduction = overflow.min((secondary - secondary_floor).max(0.0));
            secondary -= secondary_reduction;
            let remaining = overflow - secondary_reduction;
            let primary_floor = if primary > 0.0 {
                self.style
                    .primary_min_size
                    .min((max_sides - secondary).max(0.0))
            } else {
                0.0
            };
            primary -= remaining.min((primary - primary_floor).max(0.0));
        }
        if primary + secondary > max_sides {
            let scale = if primary + secondary > 0.0 {
                max_sides / (primary + secondary)
            } else {
                0.0
            };
            primary *= scale;
            secondary *= scale;
        }
        (activity_width, primary.max(0.0), secondary.max(0.0))
    }

    fn arrange_content(&mut self, content: Rect) {
        self.splitters.clear();
        if self.layout_state.panel_maximized && self.layout_state.panel_visible {
            let hidden = zero_at(content.min);
            self.geometry.activity_bar = hidden;
            self.geometry.primary_side_bar = hidden;
            self.geometry.editor = hidden;
            self.geometry.secondary_side_bar = hidden;
            self.geometry.panel = content;
            return;
        }

        let (activity_width, primary_width, secondary_width) =
            self.compute_side_sizes(content.width());
        let splitter = self.style.splitter_size;
        let primary_side = self.layout_state.primary_side;
        let secondary_side = primary_side.opposite();
        let mut main = content;

        let (activity_rect, primary_rect, primary_splitter) = if primary_side == WorkbenchSide::Left
        {
            let activity = rect_xywh(
                content.min.x,
                content.min.y,
                activity_width,
                content.height(),
            );
            let primary = rect_xywh(
                activity.max.x,
                content.min.y,
                primary_width,
                content.height(),
            );
            let sash = if primary_width > 0.0 {
                vertical_splitter(primary.max.x, content, splitter)
            } else if activity_width > 0.0 {
                vertical_splitter(activity.max.x - splitter * 0.5, content, splitter)
            } else {
                zero_rect()
            };
            main.min.x = if primary_width > 0.0 {
                sash.max.x
            } else {
                primary.max.x
            };
            (activity, primary, sash)
        } else {
            let activity = rect_xywh(
                content.max.x - activity_width,
                content.min.y,
                activity_width,
                content.height(),
            );
            let primary = rect_xywh(
                activity.min.x - primary_width,
                content.min.y,
                primary_width,
                content.height(),
            );
            let sash = if primary_width > 0.0 {
                vertical_splitter(primary.min.x - splitter, content, splitter)
            } else if activity_width > 0.0 {
                vertical_splitter(activity.min.x - splitter * 0.5, content, splitter)
            } else {
                zero_rect()
            };
            main.max.x = if primary_width > 0.0 {
                sash.min.x
            } else {
                primary.min.x
            };
            (activity, primary, sash)
        };

        let (secondary_rect, secondary_splitter) = if secondary_side == WorkbenchSide::Left {
            let secondary = rect_xywh(main.min.x, content.min.y, secondary_width, content.height());
            let sash = if secondary_width > 0.0 {
                vertical_splitter(secondary.max.x, content, splitter)
            } else {
                zero_rect()
            };
            if secondary_width > 0.0 {
                main.min.x = sash.max.x;
            }
            (secondary, sash)
        } else {
            let secondary = rect_xywh(
                main.max.x - secondary_width,
                content.min.y,
                secondary_width,
                content.height(),
            );
            let sash = if secondary_width > 0.0 {
                vertical_splitter(secondary.min.x - splitter, content, splitter)
            } else {
                zero_rect()
            };
            if secondary_width > 0.0 {
                main.max.x = sash.min.x;
            }
            (secondary, sash)
        };

        self.geometry.activity_bar = activity_rect;
        self.geometry.primary_side_bar = primary_rect;
        self.geometry.secondary_side_bar = secondary_rect;
        if primary_width > 0.0 || activity_width > 0.0 {
            self.push_splitter(
                SplitterKind::Primary,
                primary_splitter,
                CursorIcon::EwResize,
                primary_width <= 0.0,
            );
        }
        if secondary_width > 0.0 {
            self.push_splitter(
                SplitterKind::Secondary,
                secondary_splitter,
                CursorIcon::EwResize,
                false,
            );
        }

        self.arrange_editor_and_panel(main);
    }

    fn arrange_editor_and_panel(&mut self, main: Rect) {
        if !self.layout_state.panel_visible {
            self.geometry.panel = zero_at(main.max);
            self.geometry.editor = self.centered_editor_rect(main);
            return;
        }
        let splitter = self.style.splitter_size;
        match self.layout_state.panel_position {
            WorkbenchPanelPosition::Bottom => {
                let max_panel = (main.height() - self.style.editor_min_height - splitter).max(0.0);
                let panel_size = self
                    .layout_state
                    .panel_size
                    .min(self.style.panel_max_size)
                    .min(max_panel)
                    .max(0.0);
                let panel = rect_xywh(
                    main.min.x,
                    main.max.y - panel_size,
                    main.width(),
                    panel_size,
                );
                let sash = horizontal_splitter(panel.min.y - splitter, main, splitter);
                let editor = Rect::from_min_max(main.min, Vec2::new(main.max.x, sash.min.y));
                self.geometry.panel = panel;
                self.geometry.editor = self.centered_editor_rect(editor);
                self.push_splitter(SplitterKind::Panel, sash, CursorIcon::NsResize, false);
            }
            WorkbenchPanelPosition::Left => {
                let max_panel = (main.width() - self.style.editor_min_width - splitter).max(0.0);
                let panel_size = self
                    .layout_state
                    .panel_size
                    .min(self.style.panel_max_size)
                    .min(max_panel)
                    .max(0.0);
                let panel = rect_xywh(main.min.x, main.min.y, panel_size, main.height());
                let sash = vertical_splitter(panel.max.x, main, splitter);
                let editor = Rect::from_min_max(Vec2::new(sash.max.x, main.min.y), main.max);
                self.geometry.panel = panel;
                self.geometry.editor = self.centered_editor_rect(editor);
                self.push_splitter(SplitterKind::Panel, sash, CursorIcon::EwResize, false);
            }
            WorkbenchPanelPosition::Right => {
                let max_panel = (main.width() - self.style.editor_min_width - splitter).max(0.0);
                let panel_size = self
                    .layout_state
                    .panel_size
                    .min(self.style.panel_max_size)
                    .min(max_panel)
                    .max(0.0);
                let panel = rect_xywh(
                    main.max.x - panel_size,
                    main.min.y,
                    panel_size,
                    main.height(),
                );
                let sash = vertical_splitter(panel.min.x - splitter, main, splitter);
                let editor = Rect::from_min_max(main.min, Vec2::new(sash.min.x, main.max.y));
                self.geometry.panel = panel;
                self.geometry.editor = self.centered_editor_rect(editor);
                self.push_splitter(SplitterKind::Panel, sash, CursorIcon::EwResize, false);
            }
        }
    }

    fn centered_editor_rect(&self, editor: Rect) -> Rect {
        if !self.layout_state.centered_layout
            || editor.width() <= self.layout_state.centered_editor_width
        {
            return editor;
        }
        let width = self
            .layout_state
            .centered_editor_width
            .max(self.style.editor_min_width);
        let left = editor.min.x + (editor.width() - width) * 0.5;
        rect_xywh(left, editor.min.y, width, editor.height())
    }

    fn push_splitter(
        &mut self,
        kind: SplitterKind,
        visual: Rect,
        cursor: CursorIcon,
        collapsed: bool,
    ) {
        let extension = self.style.splitter_hit_extend.max(0.0);
        let hit = match cursor {
            CursorIcon::EwResize => Rect::from_min_max(
                Vec2::new(visual.min.x - extension, visual.min.y),
                Vec2::new(visual.max.x + extension, visual.max.y),
            ),
            CursorIcon::NsResize => Rect::from_min_max(
                Vec2::new(visual.min.x, visual.min.y - extension),
                Vec2::new(visual.max.x, visual.max.y + extension),
            ),
            _ => visual,
        };
        self.splitters.push(WorkbenchSplitter {
            kind,
            visual,
            hit,
            cursor,
            collapsed,
        });
    }

    fn update_splitters(&mut self, interaction: EventState) -> WidgetUpdate {
        let Some(pointer) = interaction.pointer else {
            let changed =
                self.hovered_splitter.take().is_some() || self.dragging_splitter.take().is_some();
            if changed {
                self.dirty = true;
                self.layout_dirty = true;
            }
            return WidgetUpdate::default();
        };
        let hovered_splitter = self
            .splitters
            .iter()
            .find(|splitter| rect_contains(splitter.hit, pointer.position))
            .copied();
        let hovered = hovered_splitter.map(|splitter| splitter.kind);
        if self.hovered_splitter != hovered {
            self.hovered_splitter = hovered;
            self.dirty = true;
            self.layout_dirty = true;
        }
        if pointer.pressed
            && self.dragging_splitter.is_none()
            && let Some(kind) = hovered
        {
            self.dragging_splitter = Some(SplitterDrag {
                kind,
                pointer_start: pointer.position,
                size_start: if hovered_splitter.is_some_and(|splitter| splitter.collapsed) {
                    0.0
                } else {
                    self.size_for_splitter(kind)
                },
                previous_size: self.size_for_splitter(kind),
                was_collapsed: hovered_splitter.is_some_and(|splitter| splitter.collapsed),
            });
            self.dirty = true;
            self.layout_dirty = true;
        }

        let mut output = WidgetUpdate::default();
        if let Some(drag) = self.dragging_splitter
            && pointer.pressed
        {
            let delta = pointer.position - drag.pointer_start;
            let next = self.dragged_size(drag, delta);
            if drag.was_collapsed {
                let collapsing = next <= 0.0;
                let (visibility_changed, size_changed) = if collapsing {
                    (self.collapse_splitter(drag.kind), false)
                } else {
                    self.reopen_splitter(drag.kind, next)
                };
                if visibility_changed || size_changed {
                    output.layout_requested = true;
                    if visibility_changed {
                        output.actions.push(
                            UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                                UiActionValue::Text(format!(
                                    "{}:{}",
                                    self.splitter_region_key(drag.kind),
                                    !collapsing
                                )),
                            ),
                        );
                    }
                    output
                        .actions
                        .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                            UiActionValue::DockSize {
                                region: self.ui_region_for_splitter(drag.kind),
                                size: next.max(0.0),
                            },
                        ));
                }
            } else if next <= self.style.splitter_collapse_threshold.max(0.0)
                && self.collapse_splitter(drag.kind)
            {
                self.dragging_splitter = None;
                self.hovered_splitter = None;
                output.layout_requested = true;
                output.actions.push(
                    UiAction::new(self.id, UiActionKind::ViewChanged).with_value(
                        UiActionValue::Text(format!(
                            "{}:false",
                            self.splitter_region_key(drag.kind)
                        )),
                    ),
                );
                output
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                        UiActionValue::DockSize {
                            region: self.ui_region_for_splitter(drag.kind),
                            size: 0.0,
                        },
                    ));
            } else if self.set_splitter_size(drag.kind, next) {
                output.layout_requested = true;
                output
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::Resized).with_value(
                        UiActionValue::DockSize {
                            region: self.ui_region_for_splitter(drag.kind),
                            size: next,
                        },
                    ));
            }
        }
        if pointer.released
            && let Some(drag) = self.dragging_splitter.take()
        {
            if drag.was_collapsed && self.splitter_region_visible(drag.kind) {
                let size = self.size_for_splitter(drag.kind);
                if size <= self.style.splitter_collapse_threshold.max(0.0) {
                    if self.collapse_splitter(drag.kind) {
                        output.layout_requested = true;
                    }
                } else if self.set_splitter_size(drag.kind, size) {
                    output.layout_requested = true;
                }
            } else if drag.was_collapsed && self.set_splitter_size(drag.kind, drag.previous_size) {
                output.layout_requested = true;
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
        if let Some(splitter) = self.splitters.iter().find(|splitter| {
            Some(splitter.kind) == self.hovered_splitter
                || self
                    .dragging_splitter
                    .is_some_and(|drag| drag.kind == splitter.kind)
        }) {
            output.cursor_icon = Some(splitter.cursor);
        }
        output
    }

    fn update_layout_controls(&mut self, interaction: EventState) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if let Some(index) = self.title_bar.update_controls(&interaction) {
            let (key, visible) = match index {
                0 => {
                    self.toggle_primary_side_bar();
                    (
                        "primary-side-bar",
                        self.layout_state.primary_side_bar_visible,
                    )
                }
                1 => {
                    self.toggle_panel();
                    ("panel", self.layout_state.panel_visible)
                }
                2 => {
                    self.toggle_secondary_side_bar();
                    (
                        "secondary-side-bar",
                        self.layout_state.secondary_side_bar_visible,
                    )
                }
                _ => unreachable!("layout control index"),
            };
            output.layout_requested = true;
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ViewChanged)
                    .with_value(UiActionValue::Text(format!("{key}:{visible}"))),
            );
            self.dirty = true;
            self.layout_dirty = true;
        }
        output
    }

    fn size_for_splitter(&self, kind: SplitterKind) -> f32 {
        match kind {
            SplitterKind::Primary => self.layout_state.primary_side_bar_size,
            SplitterKind::Secondary => self.layout_state.secondary_side_bar_size,
            SplitterKind::Panel => self.layout_state.panel_size,
        }
    }

    fn dragged_size(&self, drag: SplitterDrag, delta: Vec2) -> f32 {
        match drag.kind {
            SplitterKind::Primary => match self.layout_state.primary_side {
                WorkbenchSide::Left => drag.size_start + delta.x,
                WorkbenchSide::Right => drag.size_start - delta.x,
            },
            SplitterKind::Secondary => match self.layout_state.primary_side.opposite() {
                WorkbenchSide::Left => drag.size_start + delta.x,
                WorkbenchSide::Right => drag.size_start - delta.x,
            },
            SplitterKind::Panel => match self.layout_state.panel_position {
                WorkbenchPanelPosition::Bottom => drag.size_start - delta.y,
                WorkbenchPanelPosition::Left => drag.size_start + delta.x,
                WorkbenchPanelPosition::Right => drag.size_start - delta.x,
            },
        }
    }

    fn set_splitter_size(&mut self, kind: SplitterKind, size: f32) -> bool {
        let (target, min, max) = match kind {
            SplitterKind::Primary => (
                &mut self.layout_state.primary_side_bar_size,
                self.style.primary_min_size,
                self.style.primary_max_size,
            ),
            SplitterKind::Secondary => (
                &mut self.layout_state.secondary_side_bar_size,
                self.style.secondary_min_size,
                self.style.secondary_max_size,
            ),
            SplitterKind::Panel => (
                &mut self.layout_state.panel_size,
                self.style.panel_min_size,
                self.style.panel_max_size,
            ),
        };
        let next = size.clamp(min, max);
        if (*target - next).abs() <= f32::EPSILON {
            return false;
        }
        *target = next;
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    fn collapse_splitter(&mut self, kind: SplitterKind) -> bool {
        let (region, visible) = match kind {
            SplitterKind::Primary => (
                WorkbenchRegion::PrimarySideBar,
                self.layout_state.primary_side_bar_visible,
            ),
            SplitterKind::Secondary => (
                WorkbenchRegion::SecondarySideBar,
                self.layout_state.secondary_side_bar_visible,
            ),
            SplitterKind::Panel => (WorkbenchRegion::Panel, self.layout_state.panel_visible),
        };
        if visible {
            self.set_region_visible(region, false);
        }
        visible
    }

    fn reopen_splitter(&mut self, kind: SplitterKind, size: f32) -> (bool, bool) {
        debug_assert!(size > 0.0);
        let visibility_changed = !self.splitter_region_visible(kind);
        if visibility_changed {
            match kind {
                SplitterKind::Primary => {
                    self.set_region_visible(WorkbenchRegion::PrimarySideBar, true)
                }
                SplitterKind::Secondary => {
                    self.set_region_visible(WorkbenchRegion::SecondarySideBar, true)
                }
                SplitterKind::Panel => self.set_region_visible(WorkbenchRegion::Panel, true),
            }
        }
        let (target, max) = match kind {
            SplitterKind::Primary => (
                &mut self.layout_state.primary_side_bar_size,
                self.style.primary_max_size,
            ),
            SplitterKind::Secondary => (
                &mut self.layout_state.secondary_side_bar_size,
                self.style.secondary_max_size,
            ),
            SplitterKind::Panel => (&mut self.layout_state.panel_size, self.style.panel_max_size),
        };
        let next = size.clamp(1.0, max);
        let size_changed = (*target - next).abs() > f32::EPSILON;
        if size_changed {
            *target = next;
            self.dirty = true;
            self.layout_dirty = true;
        }
        (visibility_changed, size_changed)
    }

    fn splitter_region_visible(&self, kind: SplitterKind) -> bool {
        match kind {
            SplitterKind::Primary => self.layout_state.primary_side_bar_visible,
            SplitterKind::Secondary => self.layout_state.secondary_side_bar_visible,
            SplitterKind::Panel => self.layout_state.panel_visible,
        }
    }

    fn splitter_region_key(&self, kind: SplitterKind) -> &'static str {
        match kind {
            SplitterKind::Primary => "primary-side-bar",
            SplitterKind::Secondary => "secondary-side-bar",
            SplitterKind::Panel => "panel",
        }
    }

    fn ui_region_for_splitter(&self, kind: SplitterKind) -> UiDockRegion {
        let side = match kind {
            SplitterKind::Primary => self.layout_state.primary_side,
            SplitterKind::Secondary => self.layout_state.primary_side.opposite(),
            SplitterKind::Panel => {
                return match self.layout_state.panel_position {
                    WorkbenchPanelPosition::Bottom => UiDockRegion::Bottom,
                    WorkbenchPanelPosition::Left => UiDockRegion::Left,
                    WorkbenchPanelPosition::Right => UiDockRegion::Right,
                };
            }
        };
        match side {
            WorkbenchSide::Left => UiDockRegion::Left,
            WorkbenchSide::Right => UiDockRegion::Right,
        }
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = &self.activity_bar {
            visitor(child.as_ref());
        }
        visitor(self.primary_side_bar.as_ref());
        visitor(self.editor.as_ref());
        visitor(self.secondary_side_bar.as_ref());
        visitor(self.panel.as_ref());
        visitor(&self.title_bar);
        visitor(&self.bottom_bar);
        if let Some(child) = &self.overlay {
            visitor(child.as_ref());
        }
        if let Some(child) = &self.modal {
            visitor(child.as_ref());
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = &mut self.activity_bar {
            visitor(child.as_mut());
        }
        visitor(self.primary_side_bar.as_mut());
        visitor(self.editor.as_mut());
        visitor(self.secondary_side_bar.as_mut());
        visitor(self.panel.as_mut());
        visitor(&mut self.title_bar);
        visitor(&mut self.bottom_bar);
        if let Some(child) = &mut self.overlay {
            visitor(child.as_mut());
        }
        if let Some(child) = &mut self.modal {
            visitor(child.as_mut());
        }
    }
}

impl Widget for Workbench {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.normalize_layout_state();
        let panel_fills_workbench =
            self.layout_state.panel_maximized && self.layout_state.panel_visible;
        let title_height = if self.layout_state.title_bar_visible && !panel_fills_workbench {
            self.style.title_bar_height.min(max_size.y)
        } else {
            0.0
        };
        let status_height = if self.layout_state.status_bar_visible && !panel_fills_workbench {
            self.style
                .status_bar_height
                .min((max_size.y - title_height).max(0.0))
        } else {
            0.0
        };
        self.geometry.title_bar = if panel_fills_workbench {
            zero_at(origin)
        } else {
            rect_xywh(origin.x, origin.y, max_size.x, title_height)
        };
        self.geometry.status_bar = if panel_fills_workbench {
            zero_at(origin)
        } else {
            rect_xywh(
                origin.x,
                origin.y + max_size.y - status_height,
                max_size.x,
                status_height,
            )
        };
        self.sync_bars_from_layout();
        let content = Rect::from_min_max(
            Vec2::new(origin.x, origin.y + title_height),
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y - status_height),
        );
        self.arrange_content(content);

        if let Some(activity) = &mut self.activity_bar {
            activity.layout(
                self.geometry.activity_bar.min,
                self.geometry.activity_bar.size(),
            );
        }
        self.primary_side_bar.layout(
            self.geometry.primary_side_bar.min,
            self.geometry.primary_side_bar.size(),
        );
        self.editor
            .layout(self.geometry.editor.min, self.geometry.editor.size());
        self.secondary_side_bar.layout(
            self.geometry.secondary_side_bar.min,
            self.geometry.secondary_side_bar.size(),
        );
        self.panel
            .layout(self.geometry.panel.min, self.geometry.panel.size());
        self.title_bar
            .layout(self.geometry.title_bar.min, self.geometry.title_bar.size());
        self.bottom_bar.layout(
            self.geometry.status_bar.min,
            self.geometry.status_bar.size(),
        );
        if let Some(overlay) = &mut self.overlay {
            let preferred = overlay.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x.max(0.0)),
                preferred.y.min(max_size.y.max(0.0)),
            );
            overlay.layout(
                Vec2::new(
                    origin.x + max_size.x - size.x - 12.0,
                    origin.y + title_height + 12.0,
                ),
                size,
            );
        }
        if let Some(modal) = &mut self.modal {
            modal.layout(origin, max_size);
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        for (rect, color) in [(self.geometry.activity_bar, self.style.activity_background)] {
            if rect.width() > 0.0 && rect.height() > 0.0 {
                renderer.draw_rect(rect, Some(color), None);
            }
        }
        for (rect, color) in [
            (
                self.geometry.primary_side_bar,
                self.style.side_bar_background,
            ),
            (self.geometry.editor, self.style.editor_background),
            (
                self.geometry.secondary_side_bar,
                self.style.side_bar_background,
            ),
            (self.geometry.panel, self.style.panel_background),
        ] {
            if rect.width() > 0.0 && rect.height() > 0.0 {
                renderer.draw_rounded_rect(
                    rect,
                    CornerRadii::same(self.style.region_corner_radius.max(0.0)),
                    Some(color),
                    None,
                );
            }
        }
        renderer.render_widget(&self.title_bar);
        renderer.render_widget(&self.bottom_bar);
        if let Some(child) = &self.activity_bar {
            renderer.render_widget(child.as_ref());
        }
        renderer.render_widget(self.primary_side_bar.as_ref());
        renderer.render_widget(self.editor.as_ref());
        renderer.render_widget(self.secondary_side_bar.as_ref());
        renderer.render_widget(self.panel.as_ref());
        // Activity Bar and Status Bar deliberately remain frameless. The four
        // content surfaces use the compact rounded outline seen in VS Code.
        for rect in [
            self.geometry.primary_side_bar,
            self.geometry.editor,
            self.geometry.secondary_side_bar,
            self.geometry.panel,
        ] {
            if rect.width() > 0.0 && rect.height() > 0.0 && self.style.region_border_width > 0.0 {
                renderer.draw_rounded_rect(
                    rect,
                    CornerRadii::same(self.style.region_corner_radius.max(0.0)),
                    None,
                    Some(StrokeStyle::new(
                        self.style.border,
                        self.style.region_border_width,
                    )),
                );
            }
        }
        if let Some(target) = &self.side_bar_drop_target {
            let accent = self.style.splitter_active;
            let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 38);
            renderer.draw_rounded_rect(
                target.bounds,
                CornerRadii::same(self.style.region_corner_radius.max(0.0)),
                Some(fill),
                Some(StrokeStyle::new(accent, 2.0)),
            );
        }
        // Sashes stay above child backgrounds so the structural gutter and
        // grip remain visible at fractional window scale factors.
        for splitter in &self.splitters {
            let active = self
                .dragging_splitter
                .is_some_and(|drag| drag.kind == splitter.kind);
            let hovered = self.hovered_splitter == Some(splitter.kind);
            if splitter.collapsed && !active && !hovered {
                continue;
            }
            let color = if active {
                self.style.splitter_active
            } else if hovered {
                self.style.splitter_hover
            } else {
                self.style.background
            };
            renderer.draw_rect(splitter.visual, Some(color), None);
            if !splitter.collapsed {
                self.render_splitter_handle(renderer, splitter, self.style.text);
            }
        }
        if let Some(child) = &self.overlay {
            renderer.render_widget(child.as_ref());
        }
        if let Some(child) = &self.modal {
            renderer.render_widget(child.as_ref());
        }
    }

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let drag = self.side_bar_drag.as_ref()?;
        let width = (drag.title.chars().count() as f32 * 7.0 + 42.0).clamp(120.0, 260.0);
        Some(OverlayDescriptor {
            kind: OverlayKind::DragPreview,
            bounds: rect_xywh(drag.position.x + 14.0, drag.position.y + 14.0, width, 30.0),
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        let (Some(drag), Some(descriptor)) = (&self.side_bar_drag, self.overlay_descriptor())
        else {
            return;
        };
        let ghost = descriptor.bounds;
        renderer.draw_rounded_rect(
            ghost,
            CornerRadii::same(5.0),
            Some(self.style.layout_control_hover_background),
            Some(StrokeStyle::new(self.style.splitter_active, 1.0)),
        );
        let icon_bounds = rect_xywh(ghost.min.x + 7.0, ghost.min.y + 5.0, 20.0, 20.0);
        if let Some(icon) = &drag.icon {
            icon.render(renderer, icon_bounds, 16.0, self.style.text);
        } else {
            renderer.draw_rect(
                rect_xywh(ghost.min.x + 9.0, ghost.min.y + 9.0, 11.0, 11.0),
                None,
                Some(StrokeStyle::new(self.style.text, 1.0)),
            );
        }
        renderer.draw_text(
            Vec2::new(ghost.min.x + 27.0, ghost.min.y + 9.0),
            &drag.title,
            self.style.text,
            10.5,
            Some((ghost.width() - 34.0).max(0.0)),
        );
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && pointer.kind == PointerEventKind::Down
            && ctx.phase() == UiEventPhase::Capture
            && self.side_bar_drag_candidate.is_none()
            && let Some((source, container, key, title)) =
                self.side_bar_view_header_at(ctx.target(), pointer.position)
        {
            self.side_bar_drag_candidate = Some(SideBarPageDragCandidate {
                source,
                source_container: Some(container),
                key,
                title,
                icon: None,
                origin: pointer.position,
            });
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && ctx.phase() == UiEventPhase::Capture
        {
            let activity_dragged_key = self
                .activity_bar
                .as_ref()
                .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
                .and_then(ActivityBar::dragged_key)
                .map(str::to_owned);
            if let Some(key) = activity_dragged_key
                && self
                    .side_bar_host(SideBarSlot::Primary)
                    .is_some_and(|host| host.pages().iter().any(|page| page.key == key))
            {
                self.clear_competing_drag_interactions();
                self.side_bar_drop_target = self
                    .side_bar_drop_target_at(pointer.position)
                    .filter(|target| target.target != SideBarSlot::Primary);
                match pointer.kind {
                    PointerEventKind::Move => ctx.request_paint(),
                    PointerEventKind::Up => {
                        let Some(target) = self.side_bar_drop_target.take() else {
                            // The pointer is still over the Activity Bar or its
                            // own Primary host. Leave the Up event to
                            // ActivityBar so its internal reorder can finish.
                            ctx.request_paint();
                            return;
                        };
                        let moved = self.perform_side_bar_drop(SideBarSlot::Primary, &key, target);
                        if let Some(activity) = self
                            .activity_bar
                            .as_mut()
                            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
                        {
                            activity.cancel_drag();
                        }
                        ctx.release_pointer();
                        if moved {
                            ctx.request_layout();
                            ctx.emit_action_value(
                                UiActionKind::Moved,
                                UiActionValue::Text("activity-side-bar-page".to_owned()),
                            );
                        } else {
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                        return;
                    }
                    PointerEventKind::Cancel => {
                        self.side_bar_drop_target = None;
                        ctx.request_paint();
                    }
                    PointerEventKind::Down | PointerEventKind::Enter | PointerEventKind::Leave => {}
                }
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            let side_bar_drag_owns_pointer = self.side_bar_drag.is_some()
                || (self.side_bar_drag_candidate.is_some()
                    && matches!(
                        pointer.kind,
                        PointerEventKind::Move | PointerEventKind::Cancel
                    ))
                || (ctx.phase() == UiEventPhase::Target
                    && self.side_bar_drag_candidate.is_some()
                    && pointer.kind == PointerEventKind::Up);
            if side_bar_drag_owns_pointer
                && matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            {
                self.clear_competing_drag_interactions();
                match self.update_side_bar_page_drag(ctx.target(), pointer.kind, pointer.position) {
                    SideBarPageDragOutcome::Dragging => {
                        ctx.capture_pointer();
                        ctx.request_paint();
                    }
                    SideBarPageDragOutcome::Moved => {
                        ctx.release_pointer();
                        ctx.request_layout();
                        ctx.emit_action_value(
                            UiActionKind::Moved,
                            UiActionValue::Text("side-bar-page".to_owned()),
                        );
                    }
                    SideBarPageDragOutcome::None => {
                        if matches!(
                            pointer.kind,
                            PointerEventKind::Up | PointerEventKind::Cancel
                        ) {
                            ctx.release_pointer();
                        } else {
                            ctx.request_paint();
                        }
                    }
                }
                ctx.stop_propagation();
                return;
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            if ctx.phase() == UiEventPhase::Target {
                match pointer.kind {
                    PointerEventKind::Down => ctx.capture_pointer(),
                    PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                    PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
                }
                if let Some(interaction) =
                    EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
                {
                    let over_layout_control = self
                        .title_bar
                        .control_bounds()
                        .iter()
                        .any(|bounds| rect_contains(*bounds, pointer.position));
                    let update = if self.dragging_splitter.is_none()
                        && (over_layout_control || self.title_bar.has_pressed_control())
                    {
                        ctx.apply_widget_update(self.update_splitters(interaction.clone()));
                        self.update_layout_controls(interaction)
                    } else {
                        self.update_splitters(interaction)
                    };
                    ctx.apply_widget_update(update);
                }
            } else if ctx.phase() == UiEventPhase::Bubble
                && self.dragging_splitter.is_none()
                && self.hovered_splitter.is_some()
                && matches!(
                    pointer.kind,
                    PointerEventKind::Move | PointerEventKind::Leave | PointerEventKind::Cancel
                )
                && let Some(interaction) =
                    EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
            {
                ctx.apply_widget_update(self.update_splitters(interaction));
            }
        }
        if ctx.phase() == UiEventPhase::Bubble && self.sync_layout_from_activity() {
            ctx.request_layout();
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && (ctx.phase() == UiEventPhase::Bubble
                || (ctx.phase() == UiEventPhase::Target && self.side_bar_drag.is_some()))
        {
            match self.update_side_bar_page_drag(ctx.target(), pointer.kind, pointer.position) {
                SideBarPageDragOutcome::Dragging => {
                    ctx.capture_pointer();
                    ctx.request_paint();
                }
                SideBarPageDragOutcome::Moved => {
                    ctx.release_pointer();
                    ctx.request_layout();
                    ctx.emit_action_value(
                        UiActionKind::Moved,
                        UiActionValue::Text("side-bar-page".to_owned()),
                    );
                }
                SideBarPageDragOutcome::None => {
                    if matches!(
                        pointer.kind,
                        PointerEventKind::Up | PointerEventKind::Cancel
                    ) {
                        ctx.release_pointer();
                    }
                }
            }
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.splitters
            .iter()
            .any(|splitter| rect_contains(splitter.hit, position))
            || self
                .title_bar
                .control_bounds()
                .iter()
                .any(|bounds| rect_contains(*bounds, position))
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        let mut dirty = false;
        self.children(&mut |child| dirty |= child.is_dirty());
        dirty
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.children_mut(&mut |child| child.mark_clean());
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = WorkbenchStyle::from_theme(theme);
            style.apply_patch(&self.style_patch);
            self.apply_resolved_style(style);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl Workbench {
    fn render_splitter_handle(
        &self,
        renderer: &mut Renderer,
        splitter: &WorkbenchSplitter,
        color: Color32,
    ) {
        for center in splitter_handle_centers(splitter.visual, splitter.cursor) {
            renderer.draw_rect(
                Rect::from_center_size(center, Vec2::splat(2.0)),
                Some(color),
                None,
            );
        }
    }
}

fn rect_xywh(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(x, y),
        Vec2::new(x + width.max(0.0), y + height.max(0.0)),
    )
}

fn vertical_splitter(x: f32, bounds: Rect, width: f32) -> Rect {
    rect_xywh(x, bounds.min.y, width, bounds.height())
}

fn horizontal_splitter(y: f32, bounds: Rect, height: f32) -> Rect {
    rect_xywh(bounds.min.x, y, bounds.width(), height)
}

fn splitter_handle_centers(rect: Rect, cursor: CursorIcon) -> [Vec2; 3] {
    let gap = 4.5;
    let center = (rect.min + rect.max) * 0.5;
    match cursor {
        CursorIcon::NsResize => [
            Vec2::new(center.x - gap, center.y),
            center,
            Vec2::new(center.x + gap, center.y),
        ],
        _ => [
            Vec2::new(center.x, center.y - gap),
            center,
            Vec2::new(center.x, center.y + gap),
        ],
    }
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn zero_at(point: Vec2) -> Rect {
    Rect::from_min_max(point, point)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use eui::{
        FontAtlas, Label, Menu, MenuEntry, MenuMode, NavigationSubMenu, PointerState, UiInput,
        UiScene,
    };

    use super::*;
    use crate::workbench_bar::{WorkbenchBarEdge, layout_control_icon_geometry};
    use crate::{ActivityIcon, ActivityItem};

    fn workbench() -> Workbench {
        Workbench::new(
            Box::new(Label::new("primary")),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(Label::new("panel")),
        )
    }

    #[test]
    fn default_layout_places_activity_primary_editor_secondary_and_bottom_panel() {
        let mut workbench = workbench();
        workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
        workbench.layout(Vec2::ZERO, Vec2::new(1440.0, 900.0));

        assert_eq!(
            workbench.region_bounds(WorkbenchRegion::TitleBar).height(),
            35.0
        );
        assert_eq!(
            workbench
                .region_bounds(WorkbenchRegion::ActivityBar)
                .width(),
            48.0
        );
        assert_eq!(
            workbench
                .region_bounds(WorkbenchRegion::PrimarySideBar)
                .width(),
            260.0
        );
        assert_eq!(
            workbench
                .region_bounds(WorkbenchRegion::SecondarySideBar)
                .width(),
            300.0
        );
        assert_eq!(
            workbench.region_bounds(WorkbenchRegion::Panel).height(),
            220.0
        );
        assert!(workbench.region_bounds(WorkbenchRegion::Editor).width() >= 320.0);
    }

    #[test]
    fn side_bar_pages_move_between_primary_and_secondary_hosts() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(Label::new("panel")),
        );

        assert!(workbench.move_side_bar_page(
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            "explorer",
            1,
        ));
        let primary = workbench
            .primary_side_bar()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap();
        let secondary = workbench
            .secondary_side_bar()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap();
        assert_eq!(
            primary
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["search"]
        );
        assert_eq!(
            secondary
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["outline", "explorer"]
        );
        assert_eq!(secondary.active_key(), Some("explorer"));
    }

    #[test]
    fn non_movable_panel_page_rejects_move_merge_and_tab_drag_start() {
        let mut primary = SideBarHost::new();
        primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
        let mut panel = SideBarHost::new();
        panel.insert_page(
            0,
            SideBarPage::new("project", "PROJECT", Box::new(Label::new("assets")))
                .with_movable(false),
        );
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(panel),
        );
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

        assert!(!workbench.move_side_bar_page(
            SideBarSlot::Panel,
            SideBarSlot::Primary,
            "project",
            0,
        ));
        assert!(!workbench.merge_side_bar_page(
            SideBarSlot::Panel,
            SideBarSlot::Primary,
            "project",
            "search",
            SideBarViewPlacement::Bottom,
        ));
        assert!(!workbench.merge_side_bar_page(
            SideBarSlot::Primary,
            SideBarSlot::Panel,
            "search",
            "project",
            SideBarViewPlacement::Bottom,
        ));

        let panel = workbench
            .panel()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap();
        assert_eq!(panel.pages().len(), 1);
        assert_eq!(panel.pages()[0].key, "project");
        let tab = panel.page_tab_bounds("project").unwrap();
        assert!(panel.page_tab_at((tab.min + tab.max) * 0.5).is_none());
    }

    #[test]
    fn workbench_uses_activity_icons_for_primary_and_text_tabs_for_secondary() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.insert_page(
            0,
            crate::SideBarPage::new("outline", "OUTLINE", Box::new(Label::new("symbols")))
                .with_icon(ActivityIcon::glyph("O")),
        );
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "explorer",
            "Explorer",
            ActivityIcon::glyph("E"),
        ));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(Label::new("panel")),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Primary)
                .unwrap()
                .tabs()
                .tab_bar_visibility(),
            eui::TabBarVisibility::Hidden
        );
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .tabs()
                .tab_bar_visibility(),
            eui::TabBarVisibility::Visible
        );
        assert!(workbench.move_side_bar_page(
            SideBarSlot::Secondary,
            SideBarSlot::Primary,
            "outline",
            1,
        ));
        let activity = workbench
            .activity_bar()
            .unwrap()
            .as_any()
            .downcast_ref::<ActivityBar>()
            .unwrap();
        let outline = activity
            .items()
            .iter()
            .find(|item| item.key == "outline")
            .unwrap();
        assert!(outline.visible);
        assert!(matches!(outline.icon, ActivityIcon::Glyph(ref icon) if icon == "O"));
        assert_eq!(activity.active_key(), Some("outline"));
    }

    #[test]
    fn activity_icon_can_move_its_primary_page_to_the_secondary_tab_host() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "explorer",
            "Explorer",
            ActivityIcon::glyph("E"),
        ));
        activity.add_item(ActivityItem::new(
            "search",
            "Search",
            ActivityIcon::glyph("S"),
        ));
        activity.set_active_key(Some("explorer"));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(Label::new("panel")),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let (start, destination) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let activity = workbench
                    .activity_bar()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap();
                let item = activity.item_bounds_for_key("explorer").unwrap();
                let secondary = workbench
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .tab_bar_bounds();
                (
                    (item.min + item.max) * 0.5,
                    (secondary.min + secondary.max) * 0.5,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination - Vec2::new(12.0, 0.0),
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            released
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
        );
        let (secondary_keys, primary_active, activity_active, explorer_visible) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let activity = workbench
                    .activity_bar()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap();
                (
                    workbench
                        .side_bar_host(SideBarSlot::Secondary)
                        .unwrap()
                        .pages()
                        .iter()
                        .map(|page| page.key.clone())
                        .collect::<Vec<_>>(),
                    workbench
                        .side_bar_host(SideBarSlot::Primary)
                        .unwrap()
                        .active_key()
                        .map(str::to_owned),
                    activity.active_key().map(str::to_owned),
                    activity
                        .items()
                        .iter()
                        .find(|item| item.key == "explorer")
                        .unwrap()
                        .visible,
                )
            })
            .unwrap();
        assert!(secondary_keys.iter().any(|key| key == "explorer"));
        assert_eq!(primary_active.as_deref(), Some("search"));
        assert_eq!(activity_active.as_deref(), Some("search"));
        assert!(!explorer_visible);
    }

    #[test]
    fn workbench_does_not_steal_activity_bar_internal_reordering() {
        let mut primary = SideBarHost::new();
        for key in ["explorer", "search", "source"] {
            primary.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
        }
        let mut activity = ActivityBar::new();
        for key in ["explorer", "search", "source"] {
            activity.add_item(ActivityItem::new(
                key,
                key,
                ActivityIcon::glyph(key.chars().next().unwrap().to_string()),
            ));
        }
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(SideBarHost::new()),
            Box::new(SideBarHost::new()),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let (start, target) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let activity = workbench
                    .activity_bar()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap();
                let first = activity.item_bounds_for_key("explorer").unwrap();
                let third = activity.item_bounds_for_key("source").unwrap();
                ((first.min + first.max) * 0.5, (third.min + third.max) * 0.5)
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(released.actions.iter().any(|action| {
            action.kind == UiActionKind::Moved
                && action.source
                    == scene
                        .with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<Workbench>()
                                .unwrap()
                                .activity_bar()
                                .unwrap()
                                .id()
                        })
                        .unwrap()
        }));
        let order = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .activity_bar()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .state()
                    .item_order
            })
            .unwrap();
        assert_eq!(order, vec!["search", "source", "explorer"]);
    }

    #[test]
    fn left_right_and_bottom_hosts_move_pages_pairwise() {
        let mut primary = SideBarHost::new();
        primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
        let mut panel = SideBarHost::new();
        panel.add_page("bottom", "BOTTOM", Box::new(Label::new("bottom")));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        );

        assert!(workbench.move_side_bar_page(
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
            "secondary",
            1,
        ));
        assert!(workbench.move_side_bar_page(
            SideBarSlot::Panel,
            SideBarSlot::Primary,
            "bottom",
            1,
        ));
        assert!(workbench.move_side_bar_page(
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            "primary",
            0,
        ));
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Primary)
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["bottom"]
        );
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["primary"]
        );
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Panel)
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["secondary"]
        );
    }

    #[test]
    fn tool_view_hosts_accept_pointer_drag_in_all_six_directions() {
        fn build(source: SideBarSlot, key: &str) -> Workbench {
            let mut primary = SideBarHost::new();
            let mut secondary = SideBarHost::new();
            let mut panel = SideBarHost::new();
            match source {
                SideBarSlot::Primary => {
                    primary.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
                }
                SideBarSlot::Secondary => {
                    secondary.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
                }
                SideBarSlot::Panel => {
                    panel.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
                }
            }
            let mut activity = ActivityBar::new();
            if source == SideBarSlot::Primary {
                activity.add_item(ActivityItem::new(
                    key,
                    key.to_uppercase(),
                    ActivityIcon::glyph("P"),
                ));
            }
            let mut workbench = Workbench::new(
                Box::new(primary),
                Box::new(Label::new("editor")),
                Box::new(secondary),
                Box::new(panel),
            );
            workbench.set_activity_bar(Some(Box::new(activity)));
            workbench
        }

        fn drag_point(workbench: &Workbench, slot: SideBarSlot, key: &str) -> Vec2 {
            let bounds = match slot {
                SideBarSlot::Primary => workbench
                    .activity_bar()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .item_bounds_for_key(key)
                    .unwrap(),
                SideBarSlot::Secondary | SideBarSlot::Panel => workbench
                    .side_bar_host(slot)
                    .unwrap()
                    .page_tab_bounds(key)
                    .unwrap(),
            };
            (bounds.min + bounds.max) * 0.5
        }

        fn drop_point(workbench: &Workbench, slot: SideBarSlot) -> Vec2 {
            let bounds = match slot {
                SideBarSlot::Primary => workbench.region_bounds(WorkbenchRegion::ActivityBar),
                SideBarSlot::Secondary => {
                    workbench.region_bounds(WorkbenchRegion::SecondarySideBar)
                }
                SideBarSlot::Panel => workbench.region_bounds(WorkbenchRegion::Panel),
            };
            (bounds.min + bounds.max) * 0.5
        }

        for (source, target, key) in [
            (SideBarSlot::Primary, SideBarSlot::Secondary, "primary"),
            (SideBarSlot::Primary, SideBarSlot::Panel, "primary"),
            (SideBarSlot::Secondary, SideBarSlot::Primary, "secondary"),
            (SideBarSlot::Secondary, SideBarSlot::Panel, "secondary"),
            (SideBarSlot::Panel, SideBarSlot::Primary, "panel"),
            (SideBarSlot::Panel, SideBarSlot::Secondary, "panel"),
        ] {
            let mut scene = UiScene::new(build(source, key));
            let id = scene.root().id();
            let size = Vec2::new(1200.0, 800.0);
            scene.update(size, UiInput::default());
            let (start, destination) = scene
                .with_widget(id, |widget| {
                    let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                    (
                        drag_point(workbench, source, key),
                        drop_point(workbench, target),
                    )
                })
                .unwrap();
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: start,
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..UiInput::default()
                },
            );
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: start + Vec2::new(8.0, 0.0),
                        pressed: true,
                        released: false,
                    }),
                    ..UiInput::default()
                },
            );
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: destination,
                        pressed: true,
                        released: false,
                    }),
                    ..UiInput::default()
                },
            );
            let released = scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: destination,
                        pressed: false,
                        released: true,
                    }),
                    ..UiInput::default()
                },
            );

            assert!(
                released
                    .actions
                    .iter()
                    .any(|action| action.source == id && action.kind == UiActionKind::Moved),
                "{source:?} -> {target:?} should emit a Workbench move"
            );
            let (source_contains, target_contains) = scene
                .with_widget(id, |widget| {
                    let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                    (
                        workbench
                            .side_bar_host(source)
                            .unwrap()
                            .pages()
                            .iter()
                            .any(|page| page.key == key),
                        workbench
                            .side_bar_host(target)
                            .unwrap()
                            .pages()
                            .iter()
                            .any(|page| page.key == key),
                    )
                })
                .unwrap();
            assert!(!source_contains, "{source:?} should release {key}");
            assert!(target_contains, "{target:?} should receive {key}");
        }
    }

    #[test]
    fn editor_tabs_do_not_join_the_tool_view_drag_domain() {
        let mut primary = SideBarHost::new();
        primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
        let mut editor = SideBarHost::new();
        editor.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
        editor.add_page("document", "DOCUMENT", Box::new(Label::new("document")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
        let mut panel = SideBarHost::new();
        panel.add_page("panel", "PANEL", Box::new(Label::new("panel")));
        let workbench = Workbench::new(
            Box::new(primary),
            Box::new(editor),
            Box::new(secondary),
            Box::new(panel),
        );
        let id = workbench.id();
        let mut scene = UiScene::new(workbench);
        let size = Vec2::new(1200.0, 800.0);
        scene.update(size, UiInput::default());
        let (start, destination) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let editor = workbench
                    .editor()
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap();
                let document = editor.page_tab_bounds("document").unwrap();
                let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
                (
                    (document.min + document.max) * 0.5,
                    (panel.tab_bar_bounds().min + panel.tab_bar_bounds().max) * 0.5,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            !released
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Moved)
        );
        let (editor_contains, panel_keys) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let editor = workbench
                    .editor()
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap();
                (
                    editor.pages().iter().any(|page| page.key == "document"),
                    workbench
                        .side_bar_host(SideBarSlot::Panel)
                        .unwrap()
                        .pages()
                        .iter()
                        .map(|page| page.key.clone())
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap();
        assert!(editor_contains);
        assert_eq!(panel_keys, vec!["panel"]);
    }

    #[test]
    fn a_page_can_merge_above_or_below_the_active_view_container() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.add_page(
            "properties",
            "PROPERTIES",
            Box::new(Label::new("properties")),
        );
        let mut panel = SideBarHost::new();
        panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
        panel.add_page("output", "OUTPUT", Box::new(Label::new("output")));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        );

        assert!(workbench.merge_side_bar_page(
            SideBarSlot::Panel,
            SideBarSlot::Secondary,
            "terminal",
            "properties",
            SideBarViewPlacement::Top,
        ));
        assert!(workbench.merge_side_bar_page(
            SideBarSlot::Panel,
            SideBarSlot::Secondary,
            "output",
            "properties",
            SideBarViewPlacement::Bottom,
        ));
        let secondary = workbench.side_bar_host(SideBarSlot::Secondary).unwrap();
        assert_eq!(secondary.pages().len(), 1);
        assert_eq!(secondary.view_count("properties"), Some(3));
        assert_eq!(
            secondary.view_keys("properties"),
            Some(vec!["terminal", "properties", "output"])
        );
        assert!(workbench.layout_state.panel_visible);
        assert!(
            workbench
                .side_bar_host(SideBarSlot::Panel)
                .unwrap()
                .pages()
                .is_empty()
        );
    }

    #[test]
    fn a_merged_view_header_can_move_out_as_an_independent_primary_container() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.add_page(
            "properties",
            "PROPERTIES",
            Box::new(Label::new("properties")),
        );
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("outline")));
        let outline = secondary.take_page("outline").unwrap();
        assert!(secondary.merge_page_into("properties", outline, SideBarViewPlacement::Bottom,));
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "explorer",
            "Explorer",
            ActivityIcon::glyph("E"),
        ));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(SideBarHost::new()),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let (start, destination) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let header = workbench
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .view_header_bounds("properties", "outline")
                    .unwrap();
                let activity = workbench.region_bounds(WorkbenchRegion::ActivityBar);
                (
                    (header.min + header.max) * 0.5,
                    (activity.min + activity.max) * 0.5,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            released
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
        );
        let (primary_pages, remaining_views) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench
                        .side_bar_host(SideBarSlot::Primary)
                        .unwrap()
                        .pages()
                        .iter()
                        .map(|page| page.key.clone())
                        .collect::<Vec<_>>(),
                    workbench
                        .side_bar_host(SideBarSlot::Secondary)
                        .unwrap()
                        .view_count("properties"),
                )
            })
            .unwrap();
        assert!(primary_pages.iter().any(|page| page == "outline"));
        assert_eq!(remaining_views, Some(1));
    }

    #[test]
    fn primary_activity_presentation_tracks_top_view_and_container_remains_draggable() {
        let mut primary = SideBarHost::new();
        primary.insert_page(
            0,
            SideBarPage::new("explorer", "EXPLORER", Box::new(Label::new("files")))
                .with_icon(ActivityIcon::glyph("E")),
        );
        let mut secondary = SideBarHost::new();
        secondary.insert_page(
            0,
            SideBarPage::new("outline", "OUTLINE", Box::new(Label::new("symbols")))
                .with_icon(ActivityIcon::glyph("O")),
        );
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "explorer",
            "EXPLORER",
            ActivityIcon::glyph("E"),
        ));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(SideBarHost::new()),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));

        assert!(workbench.merge_side_bar_page(
            SideBarSlot::Secondary,
            SideBarSlot::Primary,
            "outline",
            "explorer",
            SideBarViewPlacement::Top,
        ));
        let primary_page = &workbench
            .side_bar_host(SideBarSlot::Primary)
            .unwrap()
            .pages()[0];
        assert_eq!(primary_page.key, "explorer");
        assert_eq!(primary_page.title, "OUTLINE");
        let activity = workbench
            .activity_bar()
            .unwrap()
            .as_any()
            .downcast_ref::<ActivityBar>()
            .unwrap();
        let item = activity
            .items()
            .iter()
            .find(|item| item.key == "explorer")
            .unwrap();
        assert_eq!(item.label, "OUTLINE");
        assert!(matches!(item.icon, ActivityIcon::Glyph(ref icon) if icon == "O"));

        assert!(workbench.move_side_bar_view(
            SideBarSlot::Primary,
            "explorer",
            "outline",
            SideBarPageDropTarget {
                target: SideBarSlot::Secondary,
                mode: SideBarPageDropMode::Insert { index: 0 },
                bounds: zero_rect(),
            },
        ));
        let primary_page = &workbench
            .side_bar_host(SideBarSlot::Primary)
            .unwrap()
            .pages()[0];
        assert_eq!(primary_page.key, "explorer");
        assert_eq!(primary_page.title, "EXPLORER");
        let activity = workbench
            .activity_bar()
            .unwrap()
            .as_any()
            .downcast_ref::<ActivityBar>()
            .unwrap();
        let item = activity
            .items()
            .iter()
            .find(|item| item.key == "explorer")
            .unwrap();
        assert_eq!(item.label, "EXPLORER");
        assert!(matches!(item.icon, ActivityIcon::Glyph(ref icon) if icon == "E"));
        assert!(workbench.move_side_bar_page(
            SideBarSlot::Primary,
            SideBarSlot::Panel,
            "explorer",
            0,
        ));
    }

    #[test]
    fn tab_drop_uses_left_and_right_halves_for_precise_ordering() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("outline")));
        secondary.add_page(
            "properties",
            "PROPERTIES",
            Box::new(Label::new("properties")),
        );
        let mut panel = SideBarHost::new();
        panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        );
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
        let tab = workbench
            .side_bar_host(SideBarSlot::Secondary)
            .unwrap()
            .page_tab_bounds("properties")
            .unwrap();
        let left = workbench
            .side_bar_drop_target_at(Vec2::new(tab.min.x + 1.0, (tab.min.y + tab.max.y) * 0.5))
            .unwrap();
        let right = workbench
            .side_bar_drop_target_at(Vec2::new(tab.max.x - 1.0, (tab.min.y + tab.max.y) * 0.5))
            .unwrap();
        let content = workbench
            .side_bar_host(SideBarSlot::Secondary)
            .unwrap()
            .content_bounds();
        let active_key = workbench
            .side_bar_host(SideBarSlot::Secondary)
            .unwrap()
            .active_key()
            .unwrap()
            .to_owned();
        let merge_top = workbench
            .side_bar_drop_target_at(content.min + Vec2::new(8.0, 8.0))
            .unwrap();

        assert!(matches!(
            left.mode,
            SideBarPageDropMode::Insert { index: 1 }
        ));
        assert!(matches!(
            right.mode,
            SideBarPageDropMode::Insert { index: 2 }
        ));
        assert!(matches!(
            merge_top.mode,
            SideBarPageDropMode::Merge {
                ref target_key,
                placement: SideBarViewPlacement::Top,
            } if target_key == &active_key
        ));
        assert!(workbench.perform_side_bar_drop(SideBarSlot::Panel, "terminal", left));
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["outline", "terminal", "properties"]
        );
    }

    #[test]
    fn panel_content_drop_axis_follows_its_workbench_position() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.add_page(
            "properties",
            "PROPERTIES",
            Box::new(Label::new("properties")),
        );
        let mut panel = SideBarHost::new();
        panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        );
        let size = Vec2::new(1200.0, 800.0);
        workbench.layout(Vec2::ZERO, size);
        let content = workbench
            .side_bar_host(SideBarSlot::Panel)
            .unwrap()
            .content_bounds();
        let left = workbench
            .side_bar_drop_target_at(Vec2::new(
                content.min.x + 8.0,
                (content.min.y + content.max.y) * 0.5,
            ))
            .unwrap();
        let right = workbench
            .side_bar_drop_target_at(Vec2::new(
                content.max.x - 8.0,
                (content.min.y + content.max.y) * 0.5,
            ))
            .unwrap();
        assert!(matches!(
            left.mode,
            SideBarPageDropMode::Merge {
                placement: SideBarViewPlacement::Left,
                ..
            }
        ));
        assert!(matches!(
            right.mode,
            SideBarPageDropMode::Merge {
                placement: SideBarViewPlacement::Right,
                ..
            }
        ));
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Panel)
                .unwrap()
                .view_axis(),
            SideBarViewAxis::Horizontal
        );
        assert!(workbench.perform_side_bar_drop(SideBarSlot::Secondary, "properties", left));
        workbench.layout(Vec2::ZERO, size);
        let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
        let properties = panel.view_content_bounds("terminal", "properties").unwrap();
        let terminal = panel.view_content_bounds("terminal", "terminal").unwrap();
        assert_eq!(properties.max.x, terminal.min.x);
        assert_eq!(properties.min.y, terminal.min.y);

        workbench.set_panel_position(WorkbenchPanelPosition::Left);
        workbench.layout(Vec2::ZERO, size);
        let content = workbench
            .side_bar_host(SideBarSlot::Panel)
            .unwrap()
            .content_bounds();
        let top = workbench
            .side_bar_drop_target_at(Vec2::new(
                (content.min.x + content.max.x) * 0.5,
                content.min.y + 8.0,
            ))
            .unwrap();
        let bottom = workbench
            .side_bar_drop_target_at(Vec2::new(
                (content.min.x + content.max.x) * 0.5,
                content.max.y - 8.0,
            ))
            .unwrap();
        assert!(matches!(
            top.mode,
            SideBarPageDropMode::Merge {
                placement: SideBarViewPlacement::Top,
                ..
            }
        ));
        assert!(matches!(
            bottom.mode,
            SideBarPageDropMode::Merge {
                placement: SideBarViewPlacement::Bottom,
                ..
            }
        ));
        assert_eq!(
            workbench
                .side_bar_host(SideBarSlot::Panel)
                .unwrap()
                .view_axis(),
            SideBarViewAxis::Vertical
        );
        let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
        let properties = panel.view_content_bounds("terminal", "properties").unwrap();
        let terminal = panel.view_content_bounds("terminal", "terminal").unwrap();
        assert_eq!(properties.min.x, terminal.min.x);
        assert!(properties.max.y < terminal.min.y);
    }

    #[test]
    fn bottom_panel_tab_drag_moves_into_the_secondary_host() {
        let mut primary = SideBarHost::new();
        primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
        let mut panel = SideBarHost::new();
        panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
        let workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        );
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let (start, target) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
                let tab = panel.page_tab_bounds("terminal").unwrap();
                let secondary = workbench
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .tab_bar_bounds();
                (
                    (tab.min + tab.max) * 0.5,
                    (secondary.min + secondary.max) * 0.5,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            released
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
        );
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .pages()
                    .iter()
                    .any(|page| page.key == "terminal"))
                .unwrap()
        );
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .panel_visible)
                .unwrap()
        );
    }

    #[test]
    fn scene_drag_moves_a_side_bar_tab_and_emits_a_moved_action() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        let workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(Label::new("panel")),
        );
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let (start, target) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let secondary = workbench.side_bar_host(SideBarSlot::Secondary).unwrap();
                let source = secondary.page_tab_bounds("outline").unwrap();
                let destination = workbench.region_bounds(WorkbenchRegion::PrimarySideBar);
                (
                    (source.min + source.max) * 0.5,
                    Vec2::new(
                        (destination.min.x + destination.max.x) * 0.5,
                        destination.min.y + 12.0,
                    ),
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .side_bar_drag_candidate
                    .is_some())
                .unwrap(),
            "pointer down should create a side bar drag candidate"
        );
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .side_bar_drag
                    .is_some())
                .unwrap(),
            "pointer move should promote the candidate to a drag"
        );
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .side_bar_drop_target
                    .is_some())
                .unwrap(),
            "pointer move should expose a side bar drop target"
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: target,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            frame
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Moved)
        );
        let primary_pages = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .side_bar_host(SideBarSlot::Primary)
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert!(primary_pages.iter().any(|page| page == "outline"));
    }

    #[test]
    fn side_bar_tab_drag_owns_pointer_before_splitter_hit_testing() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
        secondary.add_page(
            "properties",
            "PROPERTIES",
            Box::new(Label::new("properties")),
        );
        let workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(Label::new("panel")),
        );
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let (start, splitter, secondary_size) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let secondary = workbench.side_bar_host(SideBarSlot::Secondary).unwrap();
                let tab = secondary.page_tab_bounds("properties").unwrap();
                let splitter = workbench
                    .splitters
                    .iter()
                    .find(|splitter| splitter.kind == SplitterKind::Secondary)
                    .unwrap();
                (
                    (tab.min + tab.max) * 0.5,
                    (splitter.hit.min + splitter.hit.max) * 0.5,
                    workbench.layout_state.secondary_side_bar_size,
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Workbench>()
                .unwrap()
                .hovered_splitter = Some(SplitterKind::Secondary);
        });
        let moved = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            !moved
                .actions
                .iter()
                .any(|action| { action.source == id && action.kind == UiActionKind::Resized })
        );
        let (view_dragging, splitter_dragging, splitter_hovered, current_size) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench.side_bar_drag.is_some(),
                    workbench.dragging_splitter.is_some(),
                    workbench.hovered_splitter.is_some(),
                    workbench.layout_state.secondary_side_bar_size,
                )
            })
            .unwrap();
        assert!(view_dragging);
        assert!(!splitter_dragging);
        assert!(!splitter_hovered);
        assert_eq!(current_size, secondary_size);

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        let property_still_secondary = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .pages()
                    .iter()
                    .any(|page| page.key == "properties")
            })
            .unwrap();
        assert!(property_still_secondary);
    }

    #[test]
    fn side_bar_drag_ghost_is_painted_after_splitter_chrome() {
        let mut primary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        let mut secondary = SideBarHost::new();
        secondary.add_page(
            "properties",
            "PROPERTIES",
            Box::new(Label::new("properties")),
        );
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(Label::new("panel")),
        );
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
        let splitter = workbench
            .splitters
            .iter()
            .find(|splitter| splitter.kind == SplitterKind::Secondary)
            .unwrap()
            .visual;
        let center = (splitter.min + splitter.max) * 0.5;
        workbench.hovered_splitter = Some(SplitterKind::Secondary);
        workbench.side_bar_drag = Some(SideBarPageDrag {
            source: SideBarSlot::Secondary,
            source_container: None,
            key: "properties".to_owned(),
            title: "PROPERTIES".to_owned(),
            icon: None,
            position: center - Vec2::new(14.0, 29.0),
        });
        let ghost = rect_xywh(center.x, center.y - 15.0, 120.0, 30.0);
        let splitter_color = workbench.style.splitter_hover;
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        workbench.render(&mut renderer);
        workbench.render_overlay(&mut renderer);
        let mesh = renderer.into_mesh();
        let splitter_last = mesh
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, vertex)| {
                vertex.color == splitter_color && rect_contains(splitter, vertex.pos)
            })
            .map(|(index, _)| index)
            .max()
            .unwrap();
        let ghost_first = mesh
            .vertices
            .iter()
            .enumerate()
            .skip(splitter_last + 1)
            .find(|(_, vertex)| rect_contains(ghost, vertex.pos))
            .map(|(index, _)| index)
            .unwrap();
        assert!(ghost_first > splitter_last);
    }

    #[test]
    fn moving_primary_right_moves_activity_to_outer_right_and_secondary_left() {
        let mut workbench = workbench();
        workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
        workbench.set_primary_side(WorkbenchSide::Right);
        workbench.layout(Vec2::ZERO, Vec2::new(1440.0, 900.0));

        let activity = workbench.region_bounds(WorkbenchRegion::ActivityBar);
        let primary = workbench.region_bounds(WorkbenchRegion::PrimarySideBar);
        let secondary = workbench.region_bounds(WorkbenchRegion::SecondarySideBar);
        let editor = workbench.region_bounds(WorkbenchRegion::Editor);
        assert_eq!(activity.max.x, 1440.0);
        assert_eq!(primary.max.x, activity.min.x);
        assert!(secondary.max.x < editor.min.x);
    }

    #[test]
    fn hidden_right_side_regions_do_not_collapse_editor_to_window_origin() {
        let size = Vec2::new(1200.0, 800.0);
        let mut workbench = workbench();
        workbench.layout(Vec2::ZERO, size);
        let initial = workbench.region_bounds(WorkbenchRegion::Editor);

        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
        workbench.layout(Vec2::ZERO, size);
        let without_secondary = workbench.region_bounds(WorkbenchRegion::Editor);
        assert!(without_secondary.width() > initial.width());
        assert_eq!(without_secondary.max.x, size.x);

        workbench.set_primary_side(WorkbenchSide::Right);
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
        workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
        workbench.layout(Vec2::ZERO, size);
        let without_right_primary = workbench.region_bounds(WorkbenchRegion::Editor);
        assert!(without_right_primary.width() >= workbench.style.editor_min_width);
        assert_eq!(
            without_right_primary.max.x,
            workbench.region_bounds(WorkbenchRegion::ActivityBar).min.x
        );
    }

    #[test]
    fn outer_region_splitters_use_wide_gutters_and_axis_aligned_handles() {
        let mut workbench = workbench();
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

        assert_eq!(workbench.style().splitter_size, 4.0);
        assert_eq!(workbench.style().splitter_hit_extend, 3.0);
        assert_eq!(workbench.splitters.len(), 3);
        for splitter in &workbench.splitters {
            let centers = splitter_handle_centers(splitter.visual, splitter.cursor);
            match splitter.cursor {
                CursorIcon::EwResize => {
                    assert_eq!(splitter.visual.width(), 4.0);
                    assert_eq!(centers[0].x, centers[1].x);
                    assert_eq!(centers[2].x, centers[1].x);
                }
                CursorIcon::NsResize => {
                    assert_eq!(splitter.visual.height(), 4.0);
                    assert_eq!(centers[0].y, centers[1].y);
                    assert_eq!(centers[2].y, centers[1].y);
                }
                _ => unreachable!("workbench splitters only resize on one axis"),
            }
        }

        let handle_color = workbench.style().text;
        let expected_centers: Vec<_> = workbench
            .splitters
            .iter()
            .flat_map(|splitter| splitter_handle_centers(splitter.visual, splitter.cursor))
            .collect();
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        workbench.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(expected_centers.iter().all(|center| {
            mesh.vertices.iter().any(|vertex| {
                vertex.color == handle_color
                    && (vertex.pos.x - center.x).abs() <= 1.0
                    && (vertex.pos.y - center.y).abs() <= 1.0
                    && vertex.clip_min.x <= center.x
                    && vertex.clip_min.y <= center.y
                    && vertex.clip_max.x >= center.x
                    && vertex.clip_max.y >= center.y
            })
        }));
    }

    #[test]
    fn panel_can_move_to_each_editor_edge_and_maximize() {
        let mut workbench = workbench();
        workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
        let origin = Vec2::new(17.0, 23.0);
        let size = Vec2::new(1200.0, 800.0);
        workbench.layout(origin, size);
        let bottom = workbench.region_bounds(WorkbenchRegion::Panel);
        assert!(bottom.width() > bottom.height());

        workbench.set_panel_position(WorkbenchPanelPosition::Left);
        workbench.layout(origin, size);
        let left = workbench.region_bounds(WorkbenchRegion::Panel);
        assert!(left.height() > left.width());
        assert!(left.max.x < workbench.region_bounds(WorkbenchRegion::Editor).min.x);

        let panel_id = workbench.panel().id();
        let layout_before_maximize = workbench.snapshot();
        let mut expected_maximized_layout = layout_before_maximize.clone();
        expected_maximized_layout.panel_maximized = true;
        let regions_before_maximize = [
            workbench.region_bounds(WorkbenchRegion::ActivityBar),
            workbench.region_bounds(WorkbenchRegion::PrimarySideBar),
            workbench.region_bounds(WorkbenchRegion::Editor),
            workbench.region_bounds(WorkbenchRegion::SecondarySideBar),
            workbench.region_bounds(WorkbenchRegion::Panel),
        ];
        let expected_content = Rect::from_min_max(origin, origin + size);

        workbench.set_panel_maximized(true);
        workbench.layout(origin, size);

        assert_eq!(
            workbench.region_bounds(WorkbenchRegion::Panel),
            expected_content
        );
        for region in [
            WorkbenchRegion::ActivityBar,
            WorkbenchRegion::PrimarySideBar,
            WorkbenchRegion::Editor,
            WorkbenchRegion::SecondarySideBar,
            WorkbenchRegion::TitleBar,
            WorkbenchRegion::StatusBar,
        ] {
            assert_eq!(workbench.region_bounds(region).size(), Vec2::ZERO);
        }
        assert!(workbench.splitters.is_empty());
        assert_eq!(workbench.panel().id(), panel_id);
        assert_eq!(workbench.layout_state(), &expected_maximized_layout);

        workbench.set_region_visible(WorkbenchRegion::Panel, false);
        workbench.layout(origin, size);
        assert_eq!(
            workbench.region_bounds(WorkbenchRegion::Panel).size(),
            Vec2::ZERO
        );
        assert!(workbench.region_bounds(WorkbenchRegion::Editor).width() > 0.0);
        assert!(workbench.layout_state().panel_maximized);

        workbench.set_region_visible(WorkbenchRegion::Panel, true);
        workbench.layout(origin, size);
        assert_eq!(
            workbench.region_bounds(WorkbenchRegion::Panel),
            expected_content
        );

        workbench.set_panel_maximized(false);
        workbench.layout(origin, size);

        assert_eq!(workbench.layout_state(), &layout_before_maximize);
        assert_eq!(workbench.panel().id(), panel_id);
        assert_eq!(
            [
                workbench.region_bounds(WorkbenchRegion::ActivityBar),
                workbench.region_bounds(WorkbenchRegion::PrimarySideBar),
                workbench.region_bounds(WorkbenchRegion::Editor),
                workbench.region_bounds(WorkbenchRegion::SecondarySideBar),
                workbench.region_bounds(WorkbenchRegion::Panel),
            ],
            regions_before_maximize
        );
    }

    #[test]
    fn snapshot_restore_round_trips_layout_without_touching_children() {
        let mut workbench = workbench();
        let primary_id = workbench.primary_side_bar().id();
        workbench.set_primary_side(WorkbenchSide::Right);
        workbench.set_panel_position(WorkbenchPanelPosition::Right);
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
        workbench.set_centered_layout(true);
        let snapshot = workbench.snapshot();

        workbench.reset_layout();
        assert_ne!(workbench.layout_state(), &snapshot);
        workbench.restore(&snapshot);
        assert_eq!(workbench.layout_state(), &snapshot);
        assert_eq!(workbench.primary_side_bar().id(), primary_id);
    }

    #[test]
    fn layout_snapshot_round_trips_through_application_owned_json() {
        let mut workbench = workbench();
        workbench.set_primary_side(WorkbenchSide::Right);
        workbench.set_panel_position(WorkbenchPanelPosition::Left);
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
        let snapshot = workbench.snapshot();

        let json = serde_json::to_string(&snapshot).unwrap();
        let restored: WorkbenchLayoutState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, snapshot);
    }

    #[test]
    fn theme_managed_style_tracks_light_theme_without_dark_chrome_residue() {
        let light = Theme::light();
        let mut workbench = workbench();
        workbench.apply_theme(&light);

        assert_eq!(workbench.style().background, light.palette.canvas);
        assert_eq!(workbench.style().title_background, light.palette.surface);
        assert_eq!(workbench.style().activity_background, light.palette.surface);
        assert_eq!(workbench.style().status_background, light.palette.surface);
        assert_eq!(
            workbench.style().layout_control_hover_background,
            light.palette.elevated
        );
    }

    #[test]
    fn style_patch_survives_theme_changes_while_unspecified_fields_inherit() {
        let custom_title = Color32::from_rgb(12, 34, 56);
        let mut workbench = workbench();
        workbench.apply_style_patch(WorkbenchStylePatch {
            title_background: Some(custom_title),
            splitter_size: Some(3.0),
            ..WorkbenchStylePatch::default()
        });
        let light = Theme::light();
        workbench.apply_theme(&light);

        assert_eq!(workbench.style().title_background, custom_title);
        assert_eq!(workbench.style().splitter_size, 3.0);
        assert_eq!(workbench.style().background, light.palette.canvas);
        assert_eq!(workbench.style().muted_text, light.palette.muted);
    }

    #[test]
    fn activity_selection_drives_primary_sidebar_without_domain_services() {
        let mut sidebar = SideBarHost::new();
        sidebar.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        sidebar.add_page("search", "SEARCH", Box::new(Label::new("results")));
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "explorer",
            "Explorer",
            ActivityIcon::glyph("E"),
        ));
        activity.add_item(ActivityItem::new(
            "search",
            "Search",
            ActivityIcon::glyph("S"),
        ));
        activity.set_active_key(Some("search"));
        activity.set_sidebar_visible(false);
        let mut workbench = Workbench::new(
            Box::new(sidebar),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(Label::new("panel")),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        workbench
            .activity_bar_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<ActivityBar>()
            .unwrap()
            .set_sidebar_visible(false);

        assert!(workbench.sync_layout_from_activity());
        assert!(!workbench.layout_state.primary_side_bar_visible);
        let sidebar = workbench
            .primary_side_bar()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap();
        assert_eq!(sidebar.active_key(), Some("search"));
    }

    #[test]
    fn panel_target_activity_controls_panel_without_changing_primary_sidebar() {
        let mut primary = SideBarHost::new();
        primary.add_page("structure", "STRUCTURE", Box::new(Label::new("structure")));
        let mut panel = SideBarHost::new();
        panel.add_page("project", "PROJECT", Box::new(Label::new("assets")));
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "structure",
            "Structure",
            ActivityIcon::glyph("S"),
        ));
        activity.add_item(
            ActivityItem::new("project", "Project", ActivityIcon::glyph("P"))
                .with_target(ActivityTarget::Panel),
        );
        activity.set_active_key(Some("project"));
        activity.set_sidebar_visible(false);
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(panel),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        workbench
            .activity_bar_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<ActivityBar>()
            .unwrap()
            .set_sidebar_visible(false);

        assert!(workbench.sync_layout_from_activity());
        assert!(!workbench.layout_state.panel_visible);
        assert!(workbench.layout_state.primary_side_bar_visible);
        let panel = workbench
            .panel()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap();
        assert_eq!(panel.active_key(), Some("project"));

        workbench
            .activity_bar_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<ActivityBar>()
            .unwrap()
            .set_sidebar_visible(true);
        assert!(workbench.sync_layout_from_activity());
        assert!(workbench.layout_state.panel_visible);
        assert!(workbench.layout_state.primary_side_bar_visible);
    }

    #[test]
    fn maximizing_panel_reveals_its_host_and_selects_its_activity_item() {
        let mut primary = SideBarHost::new();
        primary.add_page("structure", "STRUCTURE", Box::new(Label::new("structure")));
        let mut panel = SideBarHost::new();
        panel.add_page("project", "PROJECT", Box::new(Label::new("assets")));
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "structure",
            "Structure",
            ActivityIcon::glyph("S"),
        ));
        activity.add_item(
            ActivityItem::new("project", "Project", ActivityIcon::glyph("P"))
                .with_target(ActivityTarget::Panel),
        );
        activity.set_active_key(Some("structure"));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(panel),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        workbench.set_region_visible(WorkbenchRegion::Panel, false);

        workbench.set_panel_maximized(true);

        assert!(workbench.layout_state().panel_visible);
        assert!(workbench.layout_state().panel_maximized);
        assert!(
            workbench
                .panel()
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .is_visible()
        );
        let activity = workbench
            .activity_bar()
            .unwrap()
            .as_any()
            .downcast_ref::<ActivityBar>()
            .unwrap();
        assert_eq!(activity.active_key(), Some("project"));
        assert!(activity.sidebar_visible());
    }

    #[test]
    fn dragging_primary_splitter_changes_state_and_emits_resize_action() {
        let mut workbench = workbench();
        workbench.layout(Vec2::ZERO, Vec2::new(1400.0, 900.0));
        let splitter = workbench
            .splitters
            .iter()
            .find(|splitter| splitter.kind == SplitterKind::Primary)
            .unwrap()
            .visual;
        let start = (splitter.min + splitter.max) * 0.5;
        workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let output = workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start + Vec2::new(80.0, 0.0),
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });

        assert_eq!(workbench.layout_state.primary_side_bar_size, 340.0);
        assert_eq!(output.actions[0].kind, UiActionKind::Resized);
        assert_eq!(output.cursor_icon, Some(CursorIcon::EwResize));
    }

    #[test]
    fn dragging_a_splitter_past_the_snap_threshold_hides_its_region() {
        let mut workbench = workbench();
        workbench.layout(Vec2::ZERO, Vec2::new(1400.0, 900.0));
        let splitter = workbench
            .splitters
            .iter()
            .find(|splitter| splitter.kind == SplitterKind::Primary)
            .unwrap()
            .visual;
        let start = (splitter.min + splitter.max) * 0.5;
        workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let output = workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start - Vec2::new(220.0, 0.0),
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });

        assert!(!workbench.layout_state.primary_side_bar_visible);
        assert!(workbench.dragging_splitter.is_none());
        assert!(output.layout_requested);
        assert!(output.actions.iter().any(|action| {
            action.kind == UiActionKind::Resized
                && matches!(
                    &action.value,
                    UiActionValue::DockSize { size, .. } if *size == 0.0
                )
        }));
    }

    #[test]
    fn collapsed_primary_splitter_can_be_dragged_back_out_from_the_activity_edge() {
        let mut workbench = workbench();
        workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
        workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
        workbench.layout(Vec2::ZERO, Vec2::new(1400.0, 900.0));
        let splitter = workbench
            .splitters
            .iter()
            .find(|splitter| splitter.kind == SplitterKind::Primary)
            .copied()
            .unwrap();
        assert!(splitter.collapsed);
        let start = (splitter.hit.min + splitter.hit.max) * 0.5;
        workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let moved = workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start + Vec2::new(120.0, 0.0),
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        workbench.update_splitters(EventState {
            pointer: Some(PointerState {
                position: start + Vec2::new(120.0, 0.0),
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });

        assert!(workbench.layout_state.primary_side_bar_visible);
        assert_eq!(
            workbench.layout_state.primary_side_bar_size,
            workbench.style.primary_min_size
        );
        assert!(moved.actions.iter().any(|action| {
            action.kind == UiActionKind::ViewChanged
                && action.value == UiActionValue::Text("primary-side-bar:true".to_owned())
        }));
    }

    #[test]
    fn reopening_primary_rebuilds_its_content_in_the_same_pointer_frame() {
        let content = Label::new("primary content");
        let content_id = content.id();
        let mut primary = SideBarHost::new();
        primary.add_page("primary", "PRIMARY", Box::new(content));
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(SideBarHost::new()),
            Box::new(SideBarHost::new()),
        );
        workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
        workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        let collapsed = scene.update(size, UiInput::default());
        let start = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let splitter = workbench
                    .splitters
                    .iter()
                    .find(|splitter| splitter.kind == SplitterKind::Primary)
                    .unwrap();
                (splitter.hit.min + splitter.hit.max) * 0.5
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let opened = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start + Vec2::new(140.0, 0.0),
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );

        let (host_visible, content_bounds) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench
                        .side_bar_host(SideBarSlot::Primary)
                        .unwrap()
                        .is_visible(),
                    scene
                        .with_widget(content_id, |content| content.bounds())
                        .unwrap(),
                )
            })
            .unwrap();
        assert!(host_visible);
        assert!(content_bounds.width() > 0.0);
        assert!(content_bounds.height() > 0.0);
        assert!(opened.mesh_changed);
        assert!(opened.mesh.vertices.len() > collapsed.mesh.vertices.len());
    }

    #[test]
    fn primary_secondary_and_panel_remain_drop_targets_when_empty() {
        fn build() -> Workbench {
            let mut primary = SideBarHost::new();
            primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
            let mut secondary = SideBarHost::new();
            secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
            let mut panel = SideBarHost::new();
            panel.add_page("panel", "PANEL", Box::new(Label::new("panel")));
            Workbench::new(
                Box::new(primary),
                Box::new(Label::new("editor")),
                Box::new(secondary),
                Box::new(panel),
            )
        }

        for (source, target, key, region) in [
            (
                SideBarSlot::Primary,
                SideBarSlot::Secondary,
                "primary",
                WorkbenchRegion::PrimarySideBar,
            ),
            (
                SideBarSlot::Secondary,
                SideBarSlot::Panel,
                "secondary",
                WorkbenchRegion::SecondarySideBar,
            ),
            (
                SideBarSlot::Panel,
                SideBarSlot::Secondary,
                "panel",
                WorkbenchRegion::Panel,
            ),
        ] {
            let mut workbench = build();
            assert!(workbench.move_side_bar_page(source, target, key, usize::MAX));
            workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
            let host = workbench.side_bar_host(source).unwrap();
            assert!(host.pages().is_empty());
            assert!(host.is_visible());
            let bounds = workbench.region_bounds(region);
            assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
            let drop = workbench
                .side_bar_drop_target_at((bounds.min + bounds.max) * 0.5)
                .unwrap();
            assert_eq!(drop.target, source);
            assert!(matches!(
                drop.mode,
                SideBarPageDropMode::Insert { index: 0 }
            ));
            assert!(workbench.move_side_bar_page(target, source, key, 0));
            assert!(
                workbench
                    .side_bar_host(source)
                    .unwrap()
                    .pages()
                    .iter()
                    .any(|page| page.key == key)
            );
        }
    }

    #[test]
    fn splitter_hover_clears_when_pointer_moves_into_child_content() {
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench());
        scene.update(size, UiInput::default());
        let splitter_center = {
            let workbench = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
            let splitter = workbench
                .splitters
                .iter()
                .find(|splitter| splitter.kind == SplitterKind::Primary)
                .unwrap();
            (splitter.hit.min + splitter.hit.max) * 0.5
        };

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: splitter_center,
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .hovered_splitter
                .is_some()
        );

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(size.x * 0.5, size.y * 0.5),
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .hovered_splitter
                .is_none()
        );
    }

    #[test]
    fn title_layout_controls_toggle_primary_panel_and_secondary_regions() {
        let mut workbench = workbench();
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
        let center = (workbench.title_bar.control_bounds()[0].min
            + workbench.title_bar.control_bounds()[0].max)
            * 0.5;
        workbench.update_layout_controls(EventState {
            pointer: Some(PointerState {
                position: center,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let output = workbench.update_layout_controls(EventState {
            pointer: Some(PointerState {
                position: center,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });

        assert!(!workbench.layout_state.primary_side_bar_visible);
        assert_eq!(output.actions[0].kind, UiActionKind::ViewChanged);
        assert!(output.layout_requested);
    }

    #[test]
    fn expanded_layout_control_uses_a_solid_codex_style_divider() {
        let bounds = rect_xywh(0.0, 0.0, 18.0, 18.0);

        for edge in [
            WorkbenchBarEdge::Left,
            WorkbenchBarEdge::Bottom,
            WorkbenchBarEdge::Right,
        ] {
            let geometry = layout_control_icon_geometry(bounds, edge, true);
            assert!(geometry.collapsed_indicator.is_none());
            let segment = geometry.divider;
            match edge {
                WorkbenchBarEdge::Left => {
                    assert_eq!(segment, [Vec2::new(6.0, 0.0), Vec2::new(6.0, 18.0)]);
                }
                WorkbenchBarEdge::Bottom => {
                    assert_eq!(segment, [Vec2::new(0.0, 12.0), Vec2::new(18.0, 12.0)]);
                }
                WorkbenchBarEdge::Right => {
                    assert_eq!(segment, [Vec2::new(12.0, 0.0), Vec2::new(12.0, 18.0)]);
                }
            }
        }
    }

    #[test]
    fn collapsed_layout_control_uses_a_short_solid_edge_indicator() {
        let bounds = rect_xywh(0.0, 0.0, 18.0, 18.0);

        let bottom = layout_control_icon_geometry(bounds, WorkbenchBarEdge::Bottom, false)
            .collapsed_indicator
            .expect("collapsed bottom panel should have an indicator");
        assert_eq!((bottom.min + bottom.max) * 0.5, Vec2::new(9.0, 12.0));
        assert_eq!(bottom.width(), 9.0);
        assert_eq!(bottom.height(), 2.0);

        let right = layout_control_icon_geometry(bounds, WorkbenchBarEdge::Right, false)
            .collapsed_indicator
            .expect("collapsed right side bar should have an indicator");
        assert_eq!((right.min + right.max) * 0.5, Vec2::new(12.0, 9.0));
        assert_eq!(right.width(), 2.0);
        assert_eq!(right.height(), 9.0);
    }

    #[test]
    fn title_bar_drag_region_excludes_command_center_and_layout_controls() {
        let mut workbench = workbench();
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

        assert!(workbench.is_title_bar_drag_region(Vec2::new(120.0, 17.0)));
        assert!(!workbench.is_title_bar_drag_region(
            (workbench.title_bar.command_bounds().min + workbench.title_bar.command_bounds().max)
                * 0.5
        ));
        assert!(!workbench.is_title_bar_drag_region(
            (workbench.title_bar.control_bounds()[0].min
                + workbench.title_bar.control_bounds()[0].max)
                * 0.5
        ));
    }

    #[test]
    fn title_bar_menu_is_left_aligned_and_excluded_from_window_dragging() {
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.set_selectable(false);
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("file", "文件")
                .with_children([MenuEntry::item("file.open", "打开")]),
        ))
        .unwrap();
        let mut workbench = workbench();
        workbench.set_title_bar_menu(Some(Box::new(menu)));
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

        let bounds = workbench.title_bar_menu().unwrap().bounds();
        assert!(bounds.min.x < workbench.title_bar.command_bounds().min.x);
        assert!(bounds.max.x <= workbench.title_bar.control_bounds()[0].min.x);
        assert!(!workbench.is_title_bar_drag_region((bounds.min + bounds.max) * 0.5));
    }

    #[test]
    fn scene_routes_title_layout_control_click_to_workbench_action() {
        let workbench = workbench();
        let id = workbench.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(workbench);
        scene.update(size, UiInput::default());
        let position = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (workbench.title_bar.control_bounds()[0].min
                    + workbench.title_bar.control_bounds()[0].max)
                    * 0.5
            })
            .unwrap();

        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(frame.actions.iter().any(|action| {
            action.source == id
                && action.kind == UiActionKind::ViewChanged
                && action.value == UiActionValue::Text("primary-side-bar:false".to_owned())
        }));
        assert_eq!(
            scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .primary_side_bar_visible
            }),
            Some(false)
        );
    }

    #[test]
    fn narrow_windows_preserve_editor_before_requested_side_sizes() {
        let mut workbench = workbench();
        workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
        workbench.set_region_visible(WorkbenchRegion::Panel, false);
        workbench.layout(Vec2::ZERO, Vec2::new(760.0, 600.0));

        assert!(workbench.region_bounds(WorkbenchRegion::Editor).width() >= 320.0);
    }
}
