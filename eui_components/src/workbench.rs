use eui::OverlayWidget;
mod chrome;
mod dragging;
mod layout;
use eui::font::MeasurementStamp;
use eui::widgets::widget::text_measure::active_font_measurement_stamp;
use eui::{
    CursorIcon, EventContext, EventState, IconRequestCollector, OverlayDescriptor,
    OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy, PointerButton, PointerEvent,
    PointerEventKind, Renderer, StrokeStyle, Theme, UiAction, UiActionKind, UiActionValue,
    UiDockRegion, UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation,
    WidgetRef, WidgetUpdate,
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
    /// Compatibility metadata; the title bar no longer paints the application name.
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
            layout_control_inset: 5.0,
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
    // Last synchronized activity choice, not an authority over independent panel tabs.
    activity_selection: Option<(Option<String>, ActivityTarget, bool)>,
    primary_side_bar: WidgetRef,
    editor: WidgetRef,
    secondary_side_bar: WidgetRef,
    panel: WidgetRef,
    title_bar: WorkbenchTitleBar,
    bottom_bar: WorkbenchBottomBar,
    overlay: Option<WidgetRef>,
    modal: Option<WidgetRef>,
    exclusive_body: Option<WidgetRef>,
    /// Temporary author-area projection; never changes the saved layout state.
    editor_maximized: bool,
    /// Transient runtime attachment; never part of the persisted Dock layout.
    exclusive_auxiliary_region: Option<WorkbenchRegion>,
    geometry: WorkbenchGeometry,
    arranged_font: Option<MeasurementStamp>,
    splitters: Vec<WorkbenchSplitter>,
    hovered_splitter: Option<SplitterKind>,
    splitter_pointer: Option<Vec2>,
    dragging_splitter: Option<SplitterDrag>,
    side_bar_drag_candidate: Option<SideBarPageDragCandidate>,
    side_bar_drag: Option<SideBarPageDrag>,
    side_bar_drop_target: Option<SideBarPageDropTarget>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

/// A clean parent can contain a child that changed its intrinsic geometry.
fn region_needs_layout(widget: &dyn Widget) -> bool {
    if widget.invalidation().needs_layout() {
        return true;
    }
    let mut needs_layout = false;
    widget.visit_children(&mut |child| needs_layout |= region_needs_layout(child));
    needs_layout
}

fn arrange_region(widget: &mut dyn Widget, next: Rect, previous: Option<Rect>) {
    if previous != Some(next) || region_needs_layout(widget) {
        widget.layout(next.min, next.size());
    }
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
            activity_selection: None,
            primary_side_bar,
            editor,
            secondary_side_bar,
            panel,
            title_bar: WorkbenchTitleBar::new(),
            bottom_bar: WorkbenchBottomBar::new(),
            overlay: None,
            modal: None,
            exclusive_body: None,
            editor_maximized: false,
            exclusive_auxiliary_region: None,
            geometry: WorkbenchGeometry::default(),
            arranged_font: None,
            splitters: Vec::new(),
            hovered_splitter: None,
            splitter_pointer: None,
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

    /// Temporarily owns all space below the title bar without replacing editor state.
    /// Covered widgets remain discoverable through visit_all_children for authoritative updates.
    /// Only the title, runtime body and explicitly opted-in auxiliary region stay active.
    pub fn set_exclusive_body(&mut self, body: Option<WidgetRef>) -> Option<WidgetRef> {
        self.clear_competing_drag_interactions();
        self.cancel_side_bar_view_interactions();
        self.side_bar_drag_candidate = None;
        self.side_bar_drag = None;
        self.side_bar_drop_target = None;
        self.splitters.clear();
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            activity.cancel_drag();
        }
        if body.is_none() {
            self.exclusive_auxiliary_region = None;
        }
        self.dirty = true;
        self.layout_dirty = true;
        std::mem::replace(&mut self.exclusive_body, body)
    }

    /// Opt one existing auxiliary region into an exclusive runtime. The caller
    /// selects its intended view; covered editor regions stay outside the active tree.
    /// Use the ordinary structural UiScene mutation path, since traversal changes.
    pub fn set_exclusive_auxiliary_region(&mut self, region: Option<WorkbenchRegion>) -> bool {
        if region.is_some_and(|region| {
            !matches!(
                region,
                WorkbenchRegion::PrimarySideBar
                    | WorkbenchRegion::SecondarySideBar
                    | WorkbenchRegion::Panel
            )
        }) {
            return false;
        }
        if self.exclusive_auxiliary_region == region {
            return false;
        }
        self.clear_competing_drag_interactions();
        self.cancel_side_bar_view_interactions();
        self.exclusive_auxiliary_region = region;
        self.dirty = true;
        self.layout_dirty = true;
        true
    }
    pub fn exclusive_auxiliary_region(&self) -> Option<WorkbenchRegion> {
        self.exclusive_auxiliary_region
    }

    fn visible_exclusive_auxiliary(&self) -> Option<WorkbenchRegion> {
        self.exclusive_auxiliary_region
            .filter(|region| match region {
                WorkbenchRegion::PrimarySideBar => self.layout_state.primary_side_bar_visible,
                WorkbenchRegion::SecondarySideBar => self.layout_state.secondary_side_bar_visible,
                WorkbenchRegion::Panel => self.layout_state.panel_visible,
                _ => false,
            })
    }
    fn exclusive_auxiliary_widget(&self, region: WorkbenchRegion) -> &dyn Widget {
        match region {
            WorkbenchRegion::PrimarySideBar => self.primary_side_bar.as_ref(),
            WorkbenchRegion::SecondarySideBar => self.secondary_side_bar.as_ref(),
            WorkbenchRegion::Panel => self.panel.as_ref(),
            _ => unreachable!("validated auxiliary region"),
        }
    }
    fn exclusive_auxiliary_widget_mut(&mut self, region: WorkbenchRegion) -> &mut dyn Widget {
        match region {
            WorkbenchRegion::PrimarySideBar => self.primary_side_bar.as_mut(),
            WorkbenchRegion::SecondarySideBar => self.secondary_side_bar.as_mut(),
            WorkbenchRegion::Panel => self.panel.as_mut(),
            _ => unreachable!("validated auxiliary region"),
        }
    }

    fn arrange_exclusive_content(&mut self, content: Rect) -> Rect {
        let Some(region) = self.visible_exclusive_auxiliary() else {
            self.geometry.editor = content;
            return content;
        };
        let (position, requested) = match region {
            WorkbenchRegion::Panel => (
                self.layout_state.panel_position,
                self.layout_state
                    .panel_size
                    .clamp(self.style.panel_min_size, self.style.panel_max_size),
            ),
            WorkbenchRegion::PrimarySideBar => (
                match self.layout_state.primary_side {
                    WorkbenchSide::Left => WorkbenchPanelPosition::Left,
                    WorkbenchSide::Right => WorkbenchPanelPosition::Right,
                },
                self.layout_state
                    .primary_side_bar_size
                    .clamp(self.style.primary_min_size, self.style.primary_max_size),
            ),
            WorkbenchRegion::SecondarySideBar => (
                match self.layout_state.primary_side.opposite() {
                    WorkbenchSide::Left => WorkbenchPanelPosition::Left,
                    WorkbenchSide::Right => WorkbenchPanelPosition::Right,
                },
                self.layout_state
                    .secondary_side_bar_size
                    .clamp(self.style.secondary_min_size, self.style.secondary_max_size),
            ),
            _ => unreachable!("validated auxiliary region"),
        };
        let vertical = position == WorkbenchPanelPosition::Bottom;
        let available = if vertical {
            content.height()
        } else {
            content.width()
        };
        let runtime_min = if vertical {
            self.style.editor_min_height
        } else {
            self.style.editor_min_width
        };
        let size = requested.min((available - runtime_min - self.style.splitter_size).max(0.));
        let gap = if size > 0. {
            self.style.splitter_size.min((available - size).max(0.))
        } else {
            0.
        };
        let (runtime, auxiliary) = match position {
            WorkbenchPanelPosition::Bottom => (
                Rect::from_min_max(
                    content.min,
                    Vec2::new(content.max.x, content.max.y - size - gap),
                ),
                rect_xywh(content.min.x, content.max.y - size, content.width(), size),
            ),
            WorkbenchPanelPosition::Left => (
                Rect::from_min_max(
                    Vec2::new(content.min.x + size + gap, content.min.y),
                    content.max,
                ),
                rect_xywh(content.min.x, content.min.y, size, content.height()),
            ),
            WorkbenchPanelPosition::Right => (
                Rect::from_min_max(
                    content.min,
                    Vec2::new(content.max.x - size - gap, content.max.y),
                ),
                rect_xywh(content.max.x - size, content.min.y, size, content.height()),
            ),
        };
        self.geometry.editor = runtime;
        match region {
            WorkbenchRegion::PrimarySideBar => self.geometry.primary_side_bar = auxiliary,
            WorkbenchRegion::SecondarySideBar => self.geometry.secondary_side_bar = auxiliary,
            WorkbenchRegion::Panel => self.geometry.panel = auxiliary,
            _ => unreachable!(),
        }
        self.exclusive_auxiliary_widget_mut(region)
            .layout(auxiliary.min, auxiliary.size());
        runtime
    }

    pub fn has_exclusive_body(&self) -> bool {
        self.exclusive_body.is_some()
    }

    pub fn editor_maximized(&self) -> bool {
        self.editor_maximized
    }

    pub fn set_editor_maximized(&mut self, maximized: bool) {
        if self.editor_maximized != maximized {
            self.editor_maximized = maximized;
            self.cancel_splitter();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_activity_bar(&mut self, activity_bar: Option<WidgetRef>) {
        self.activity_bar = activity_bar;
        self.arranged_font = None;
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

    pub fn title_bar(&self) -> &WorkbenchTitleBar {
        &self.title_bar
    }

    pub fn set_title_bar(&mut self, title_bar: WorkbenchTitleBar) {
        self.title_bar = title_bar;
        self.arranged_font = None;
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
        self.arranged_font = None;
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

    /// Status text occupies a fixed footer slot; changing it only repaints.
    pub fn set_status_left(&mut self, text: impl Into<String>) -> bool {
        let text = text.into();
        if self.chrome.status_left == text {
            return false;
        }
        self.chrome.status_left = text;
        self.sync_status_bar_presentation();
        self.dirty = true;
        true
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
        self.cancel_splitter();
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
            self.cancel_splitter();
            self.layout_state.primary_side = side;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_panel_position(&mut self, position: WorkbenchPanelPosition) {
        if self.layout_state.panel_position != position {
            self.cancel_splitter();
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
            self.cancel_splitter();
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

    /// Interactive retained controls in an overlay title bar, excluding the
    /// native window buttons and empty chrome.
    pub fn is_title_bar_interactive_region(&self, position: Vec2) -> bool {
        self.title_bar.is_interactive_region(position)
    }

    /// Arranged custom title-bar chrome, excluding native window buttons.
    pub fn title_bar_custom_chrome_bounds(&self) -> Rect {
        self.title_bar.custom_chrome_bounds()
    }

    /// Arranged logical regions whose controls block native title-bar behavior.
    /// This uses the same coverage policy as title-bar point hit testing.
    pub fn title_bar_interactive_regions(&self) -> Vec<Rect> {
        self.title_bar.interactive_regions()
    }

    /// Adds retained overlay pointer coverage to the same title-bar snapshot.
    /// Overlays cannot claim the reserved native-button area; actual EUI
    /// controls retain their complete arranged bounds, including inset edges.
    pub fn title_bar_interactive_regions_with_overlays(
        &self,
        overlays: &eui::OverlayManager,
    ) -> Vec<Rect> {
        let mut regions = self.title_bar_interactive_regions();
        let chrome = self.title_bar_custom_chrome_bounds();
        if chrome.width() <= 0.0 || chrome.height() <= 0.0 {
            return regions;
        }
        for overlay in overlays.entries() {
            let bounds = match overlay.pointer_policy {
                eui::OverlayPointerPolicy::PassThrough => continue,
                eui::OverlayPointerPolicy::BlockWithin => overlay.bounds,
                eui::OverlayPointerPolicy::BlockAll => chrome,
            };
            let bounds = Rect::from_min_max(
                Vec2::new(
                    bounds.min.x.max(chrome.min.x),
                    bounds.min.y.max(chrome.min.y),
                ),
                Vec2::new(
                    bounds.max.x.min(chrome.max.x),
                    bounds.max.y.min(chrome.max.y),
                ),
            );
            if bounds.width() > 0.0 && bounds.height() > 0.0 {
                regions.push(bounds);
            }
        }
        regions
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(body) = &self.exclusive_body {
            visitor(&self.title_bar);
            visitor(body.as_ref());
            if let Some(region) = self.visible_exclusive_auxiliary() {
                let bounds = self.region_bounds(region);
                if bounds.width() > 0. && bounds.height() > 0. {
                    visitor(self.exclusive_auxiliary_widget(region));
                }
            }
            return;
        }
        if self.editor_maximized {
            visitor(&self.title_bar);
            visitor(self.editor.as_ref());
            if let Some(child) = &self.overlay {
                visitor(child.as_ref());
            }
            if let Some(child) = &self.modal {
                visitor(child.as_ref());
            }
            return;
        }
        self.all_children(visitor);
    }

    fn all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(body) = &self.exclusive_body {
            visitor(body.as_ref());
        }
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
        if self.exclusive_body.is_some() {
            let auxiliary = self.visible_exclusive_auxiliary().filter(|region| {
                let bounds = self.region_bounds(*region);
                bounds.width() > 0. && bounds.height() > 0.
            });
            visitor(&mut self.title_bar);
            visitor(self.exclusive_body.as_mut().unwrap().as_mut());
            if let Some(region) = auxiliary {
                visitor(self.exclusive_auxiliary_widget_mut(region));
            }
            return;
        }
        if self.editor_maximized {
            visitor(&mut self.title_bar);
            visitor(self.editor.as_mut());
            if let Some(child) = &mut self.overlay {
                visitor(child.as_mut());
            }
            if let Some(child) = &mut self.modal {
                visitor(child.as_mut());
            }
            return;
        }
        self.all_children_mut(visitor);
    }

    fn all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(body) = &mut self.exclusive_body {
            visitor(body.as_mut());
        }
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

#[derive(Clone, Copy)]
enum BoundedWorkbenchChild {
    Title,
    Exclusive,
    Auxiliary(WorkbenchRegion),
    Activity,
    Primary,
    Editor,
    Secondary,
    Panel,
    Bottom,
    Overlay,
    Modal,
}
impl Workbench {
    fn bounded_child_slot(&self, index: usize) -> Option<BoundedWorkbenchChild> {
        use BoundedWorkbenchChild::*;
        let mut slots = [None; 10];
        if self.exclusive_body.is_some() {
            slots[0] = Some(Title);
            slots[1] = Some(Exclusive);
            slots[2] = self
                .visible_exclusive_auxiliary()
                .filter(|region| {
                    let bounds = self.region_bounds(*region);
                    bounds.width() > 0. && bounds.height() > 0.
                })
                .map(Auxiliary);
        } else if self.editor_maximized {
            slots[0] = Some(Title);
            slots[1] = Some(Editor);
            slots[2] = self.overlay.is_some().then_some(Overlay);
            slots[3] = self.modal.is_some().then_some(Modal);
        } else {
            slots[0] = self.activity_bar.is_some().then_some(Activity);
            slots[1] = Some(Primary);
            slots[2] = Some(Editor);
            slots[3] = Some(Secondary);
            slots[4] = Some(Panel);
            slots[5] = Some(Title);
            slots[6] = Some(Bottom);
            slots[7] = self.overlay.is_some().then_some(Overlay);
            slots[8] = self.modal.is_some().then_some(Modal);
        }
        slots.into_iter().flatten().nth(index)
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
        if self.exclusive_body.is_some() {
            self.arranged_font = None;
            // Runtime chrome keeps the title bar even when the covered panel was maximized.
            let title_height = self.style.title_bar_height.min(max_size.y.max(0.));
            self.geometry.title_bar = rect_xywh(origin.x, origin.y, max_size.x, title_height);
            self.title_bar
                .layout(self.geometry.title_bar.min, self.geometry.title_bar.size());
            let title = self.geometry.title_bar;
            self.geometry = WorkbenchGeometry::default();
            self.geometry.title_bar = title;
            let content =
                Rect::from_min_max(origin + Vec2::new(0., title_height), origin + max_size);
            let runtime = self.arrange_exclusive_content(content);
            self.exclusive_body
                .as_mut()
                .unwrap()
                .layout(runtime.min, runtime.size());
            return;
        }
        let font = active_font_measurement_stamp();
        // A descendant collapse can request root layout on every animation frame.
        // An unchanged sidebar slot keeps its own settled child geometry.
        let previous = (font.is_some() && self.arranged_font == font).then_some(self.geometry);
        let splitter_previous = previous.filter(|_| self.dragging_splitter.is_some());
        let sidebar_previous = |owner| {
            previous.filter(|_| {
                !eui::layout::layout_request_affects_region(
                    self.id,
                    owner,
                    self.dragging_splitter.is_some(),
                )
            })
        };
        let primary_previous = sidebar_previous(self.primary_side_bar.id());
        let secondary_previous = sidebar_previous(self.secondary_side_bar.id());
        self.normalize_layout_state();
        let panel_fills_workbench = self.layout_state.panel_maximized
            && self.layout_state.panel_visible
            && !self.editor_maximized;
        let title_height = if (self.layout_state.title_bar_visible || self.editor_maximized)
            && !panel_fills_workbench
        {
            self.style.title_bar_height.min(max_size.y)
        } else {
            0.0
        };
        let status_height = if self.layout_state.status_bar_visible
            && !panel_fills_workbench
            && !self.editor_maximized
        {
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
        self.refresh_splitter_hover();

        if let Some(activity) = &mut self.activity_bar {
            arrange_region(
                activity.as_mut(),
                self.geometry.activity_bar,
                splitter_previous.map(|g| g.activity_bar),
            );
        }
        arrange_region(
            self.primary_side_bar.as_mut(),
            self.geometry.primary_side_bar,
            primary_previous.map(|g| g.primary_side_bar),
        );
        arrange_region(
            self.editor.as_mut(),
            self.geometry.editor,
            splitter_previous.map(|g| g.editor),
        );
        arrange_region(
            self.secondary_side_bar.as_mut(),
            self.geometry.secondary_side_bar,
            secondary_previous.map(|g| g.secondary_side_bar),
        );
        arrange_region(
            self.panel.as_mut(),
            self.geometry.panel,
            splitter_previous.map(|g| g.panel),
        );
        arrange_region(
            &mut self.title_bar,
            self.geometry.title_bar,
            splitter_previous.map(|g| g.title_bar),
        );
        arrange_region(
            &mut self.bottom_bar,
            self.geometry.status_bar,
            splitter_previous.map(|g| g.status_bar),
        );
        self.arranged_font = font;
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
        if let Some(body) = &self.exclusive_body {
            renderer.render_widget(body.as_ref());
            if let Some(region) = self.visible_exclusive_auxiliary() {
                let bounds = self.region_bounds(region);
                if bounds.width() > 0. && bounds.height() > 0. {
                    let color = if region == WorkbenchRegion::Panel {
                        self.style.panel_background
                    } else {
                        self.style.side_bar_background
                    };
                    renderer.draw_rect(bounds, Some(color), None);
                    renderer.render_widget(self.exclusive_auxiliary_widget(region));
                }
            }
            renderer.render_widget(&self.title_bar);
            return;
        }
        if self.editor_maximized {
            renderer.render_widget(&self.title_bar);
            renderer.render_widget(self.editor.as_ref());
            if let Some(child) = &self.overlay {
                renderer.render_widget(child.as_ref());
            }
            if let Some(child) = &self.modal {
                renderer.render_widget(child.as_ref());
            }
            return;
        }
        {
            let (rect, color) = (self.geometry.activity_bar, self.style.activity_background);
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

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            self.prepare_activity_event(ctx.target());
        }
        if self.exclusive_body.is_some() {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && ctx.phase() == UiEventPhase::Target
            && (self.dragging_splitter.is_some()
                || (pointer.kind == PointerEventKind::Down
                    && self
                        .splitters
                        .iter()
                        .any(|splitter| rect_contains(splitter.hit, pointer.position))))
        {
            // A resize owns the entire gesture, even after leaving its hot zone.
            // Retire a stale title candidate before it can steal the next Move.
            self.side_bar_drag_candidate = None;
            self.side_bar_drag = None;
            self.side_bar_drop_target = None;
            match pointer.kind {
                PointerEventKind::Down => {
                    self.cancel_side_bar_view_interactions();
                    ctx.capture_pointer();
                }
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
            let drag_before = self.dragging_splitter;
            let update = self.update_splitters(*pointer);
            let deferred_surface = if pointer.kind == PointerEventKind::Move
                && update.layout_requested
                && !update
                    .actions
                    .iter()
                    .any(|action| action.kind == UiActionKind::ViewChanged)
                && let (Some(before), Some(after)) = (drag_before, self.dragging_splitter)
                && before.was_collapsed == after.was_collapsed
            {
                self.pending_splitter_hit(after.kind)
            } else {
                None
            };
            ctx.apply_widget_update(update);
            if let Some(hit) = deferred_surface {
                ctx.coalesce_captured_move_layout_in(hit);
            }
            if pointer.kind == PointerEventKind::Move && !pointer.pressed {
                ctx.release_pointer();
            }
            ctx.stop_propagation();
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && pointer.kind == PointerEventKind::Down
            && ctx.phase() == UiEventPhase::Capture
            && self.side_bar_drag_candidate.is_none()
            && let Some((source, container, key, title, icon)) =
                self.side_bar_view_header_at(ctx.target(), pointer.position)
        {
            self.side_bar_drag_candidate = Some(SideBarPageDragCandidate {
                source,
                source_container: Some(container),
                key,
                title,
                icon,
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
            if ctx.phase() == UiEventPhase::Capture
                && self.dragging_splitter.is_none()
                && matches!(
                    pointer.kind,
                    PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Cancel
                )
            {
                // Clear before the new child can consume its pointer event.
                self.clear_splitter_hover();
            }
            if ctx.phase() == UiEventPhase::Capture
                && self.dragging_splitter.is_none()
                && self.title_bar.has_hovered_control()
                && matches!(
                    pointer.kind,
                    PointerEventKind::Move | PointerEventKind::Leave | PointerEventKind::Cancel
                )
                && let Some(interaction) =
                    EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
            {
                // A child can stop bubbling, so clear stale chrome hover before
                // dispatching the move into the newly hovered child.
                ctx.apply_widget_update(self.update_layout_controls(interaction));
            }
            if ctx.phase() == UiEventPhase::Target {
                match pointer.kind {
                    PointerEventKind::Down => ctx.capture_pointer(),
                    PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                    PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
                }
                if let Some(interaction) =
                    EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
                {
                    let over_layout_control =
                        self.title_bar.contains_layout_control(pointer.position);
                    let control_interaction = self.dragging_splitter.is_none()
                        && (over_layout_control
                            || self.title_bar.has_hovered_control()
                            || self.title_bar.has_pressed_control());
                    if control_interaction {
                        self.clear_splitter_hover();
                        ctx.apply_widget_update(self.update_layout_controls(interaction));
                        ctx.stop_propagation();
                        return;
                    }
                }
                ctx.apply_widget_update(self.update_splitters(*pointer));
            }
        }
        if ctx.phase() == UiEventPhase::Bubble && self.sync_changed_activity_selection() {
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
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for Workbench {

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
}

impl eui::BoundedSemanticsWidget for Workbench {

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(
            (0..10)
                .take_while(|index| self.bounded_child_slot(*index).is_some())
                .count(),
        )
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        use BoundedWorkbenchChild::*;
        Some(match self.bounded_child_slot(index)? {
            Title => &self.title_bar,
            Exclusive => self.exclusive_body.as_deref()?,
            Auxiliary(region) => self.exclusive_auxiliary_widget(region),
            Activity => self.activity_bar.as_deref()?,
            Primary => self.primary_side_bar.as_ref(),
            Editor => self.editor.as_ref(),
            Secondary => self.secondary_side_bar.as_ref(),
            Panel => self.panel.as_ref(),
            Bottom => &self.bottom_bar,
            Overlay => self.overlay.as_deref()?,
            Modal => self.modal.as_deref()?,
        })
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        use BoundedWorkbenchChild::*;
        Some(match self.bounded_child_slot(index)? {
            Title => &mut self.title_bar,
            Exclusive => self.exclusive_body.as_mut()?.as_mut(),
            Auxiliary(region) => self.exclusive_auxiliary_widget_mut(region),
            Activity => self.activity_bar.as_mut()?.as_mut(),
            Primary => self.primary_side_bar.as_mut(),
            Editor => self.editor.as_mut(),
            Secondary => self.secondary_side_bar.as_mut(),
            Panel => self.panel.as_mut(),
            Bottom => &mut self.bottom_bar,
            Overlay => self.overlay.as_mut()?.as_mut(),
            Modal => self.modal.as_mut()?.as_mut(),
        })
    }
}

impl eui::WidgetSurface for Workbench {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let (Some(drag), Some(descriptor)) = (&self.side_bar_drag, self.overlay_descriptor())
            && let Some(icon) = &drag.icon
        {
            let ghost = descriptor.bounds;
            icon.collect_icon_request(
                collector,
                rect_xywh(ghost.min.x + 7.0, ghost.min.y + 5.0, 20.0, 20.0),
                16.0,
            );
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.splitters
            .iter()
            .any(|splitter| rect_contains(splitter.hit, position))
            || self.title_bar.contains_layout_control(position)
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.all_children(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.all_children_mut(visitor);
    }
}

impl Workbench {}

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
mod surface_tests;
#[cfg(test)]
mod tests;
