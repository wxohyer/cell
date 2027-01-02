use eui::{CursorIcon, TabId, Theme};
use math::{Color32, Rect, Vec2};
use serde::{Deserialize, Serialize};

use crate::{ActivityIcon, SideBarViewPlacement};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum WorkbenchSide {
    Left,
    Right,
}

impl WorkbenchSide {
    pub(super) fn opposite(self) -> Self {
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
    #[serde(default)]
    pub secondary_side_bar_maximized: bool,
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
            secondary_side_bar_maximized: false,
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

/// Visual appearance of workbench region splitters (sashes).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkbenchSplitterStyle {
    /// 3-dot grip handle inside the gutter.
    Dots,
    /// Transparent when idle; minimal VS Code-style 1px hairline accent on hover or active drag.
    #[default]
    Line,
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
    pub splitter_style: WorkbenchSplitterStyle,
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
    /// Single-pass SDF `SurfaceStyle` backing Workbench content panels.
    pub panel_surface: eui::SurfaceStyle,
}

pub(super) fn color32_to_rgba(color: Color32) -> [f32; 4] {
    [
        f32::from(color.r()) / 255.0,
        f32::from(color.g()) / 255.0,
        f32::from(color.b()) / 255.0,
        f32::from(color.a()) / 255.0,
    ]
}

impl WorkbenchStyle {
    /// Builds the default docked-panel `SurfaceStyle` from the active `Theme`.
    pub fn default_panel_surface(theme: &Theme, corner_radius: f32) -> eui::SurfaceStyle {
        let mut surface = eui::SurfaceStyle::from_theme(theme);
        surface.radii = eui::SurfaceCornerRadii::all(corner_radius.max(0.0));
        surface.squircle = 0.0;
        surface.fill_color = color32_to_rgba(theme.palette.surface);
        surface.fill_grad_strength = 0.0;
        surface.glass_frost = 0.0;
        surface.stroke = eui::SurfaceStroke {
            width: 1.0,
            align: eui::StrokeAlign::Inside,
            color: color32_to_rgba(theme.palette.border),
            gradient_strength: 0.0,
        };
        surface.inner_glow.intensity = 0.0;
        surface.inner_glow.hairline_strength = 0.0;
        surface.outer_glow.intensity = 0.0;
        surface.shadow.offset = [0.0, 0.0];
        surface.shadow.blur_radius = 1.0;
        surface.shadow.strength = 0.0;
        surface.dither_strength = 0.0;
        surface
    }

    /// Resolves the backing `SurfaceStyle` (fill pass, no stroke) for a panel region.
    pub fn panel_surface_style(&self, fill: Color32) -> eui::SurfaceStyle {
        let mut surface = self.panel_surface;
        surface.radii = eui::SurfaceCornerRadii::all(self.region_corner_radius.max(0.0));
        surface.fill_color = color32_to_rgba(fill);
        surface.stroke.width = 0.0;
        surface
    }

    /// Resolves the border-only `SurfaceStyle` drawn above panel children so borders stay crisp.
    pub fn panel_border_surface_style(&self) -> eui::SurfaceStyle {
        let mut surface = self.panel_surface;
        surface.radii = eui::SurfaceCornerRadii::all(self.region_corner_radius.max(0.0));
        surface.fill_color = [0.0, 0.0, 0.0, 0.0];
        surface.fill_grad_strength = 0.0;
        surface.glass_frost = 0.0;
        surface.inner_glow.intensity = 0.0;
        surface.inner_glow.hairline_strength = 0.0;
        surface.outer_glow.intensity = 0.0;
        surface.shadow.strength = 0.0;
        surface.stroke.width = self.region_border_width.max(0.0);
        surface.stroke.align = eui::StrokeAlign::Inside;
        surface.stroke.color = color32_to_rgba(self.border);
        surface
    }

    pub(super) fn same_layout(&self, other: &Self) -> bool {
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
            && self.splitter_style == other.splitter_style
            && self.region_border_width == other.region_border_width
            && self.region_corner_radius == other.region_corner_radius
            && self.layout_control_width == other.layout_control_width
            && self.layout_control_gap == other.layout_control_gap
            && self.layout_control_inset == other.layout_control_inset
            && self.layout_control_corner_radius == other.layout_control_corner_radius
    }

    pub fn from_theme(theme: &Theme) -> Self {
        let region_corner_radius = eui::TabStyle::from_theme(theme).tab_corner_radii.top_left;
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
            splitter_hit_extend: 2.0,
            splitter_collapse_threshold: 72.0,
            splitter_style: WorkbenchSplitterStyle::Line,
            region_border_width: 1.0,
            region_corner_radius,
            background: theme.palette.canvas,
            title_background: theme.palette.surface,
            activity_background: theme.palette.surface,
            side_bar_background: theme.palette.surface,
            editor_background: theme.palette.canvas,
            panel_background: theme.palette.surface,
            status_background: theme.palette.surface,
            border: theme.palette.border,
            splitter_hover: Color32::from_rgba_unmultiplied(
                theme.palette.accent.r(),
                theme.palette.accent.g(),
                theme.palette.accent.b(),
                110,
            ),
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
            panel_surface: Self::default_panel_surface(theme, region_corner_radius),
        }
    }

    pub(super) fn apply_patch(&mut self, patch: &WorkbenchStylePatch) {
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
            splitter_style,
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
    pub splitter_style: Option<WorkbenchSplitterStyle>,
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
    pub(super) fn merge(&mut self, newer: Self) {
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
            splitter_style,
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
pub(super) struct WorkbenchGeometry {
    pub(super) title_bar: Rect,
    pub(super) activity_bar: Rect,
    pub(super) primary_side_bar: Rect,
    pub(super) editor: Rect,
    pub(super) secondary_side_bar: Rect,
    pub(super) panel: Rect,
    pub(super) status_bar: Rect,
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
pub(super) enum SplitterKind {
    Primary,
    Secondary,
    Panel,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct WorkbenchSplitter {
    pub(super) kind: SplitterKind,
    pub(super) visual: Rect,
    pub(super) hit: Rect,
    pub(super) cursor: CursorIcon,
    pub(super) collapsed: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SplitterDrag {
    pub(super) kind: SplitterKind,
    pub(super) pointer_start: Vec2,
    pub(super) size_start: f32,
    pub(super) previous_size: f32,
    pub(super) was_collapsed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SideBarSlot {
    Primary,
    Secondary,
    Panel,
}

#[derive(Clone, Debug)]
pub(super) struct SideBarPageDragCandidate {
    pub(super) source: SideBarSlot,
    pub(super) source_container: Option<String>,
    pub(super) source_tab_id: Option<TabId>,
    pub(super) key: String,
    pub(super) title: String,
    pub(super) icon: Option<ActivityIcon>,
    pub(super) origin: Vec2,
    pub(super) grab_offset: Vec2,
    pub(super) ghost_size: Vec2,
}

#[derive(Clone, Debug)]
pub(super) struct SideBarPageDrag {
    pub(super) source: SideBarSlot,
    pub(super) source_container: Option<String>,
    pub(super) key: String,
    pub(super) title: String,
    pub(super) icon: Option<ActivityIcon>,
    pub(super) position: Vec2,
    pub(super) grab_offset: Vec2,
    pub(super) ghost_size: Vec2,
}

#[derive(Clone, Debug)]
pub(super) struct SideBarPageDropTarget {
    pub(super) target: SideBarSlot,
    pub(super) mode: SideBarPageDropMode,
    pub(super) bounds: Rect,
    pub(super) caret_x: Option<f32>,
}

#[derive(Clone, Debug)]
pub(super) enum SideBarPageDropMode {
    Insert {
        index: usize,
    },
    Merge {
        target_key: String,
        placement: SideBarViewPlacement,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SideBarPageDragOutcome {
    None,
    Dragging,
    Moved,
}


pub(super) fn rect_xywh(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(x, y),
        Vec2::new(x + width.max(0.0), y + height.max(0.0)),
    )
}

pub(super) fn vertical_splitter(x: f32, bounds: Rect, width: f32) -> Rect {
    rect_xywh(x, bounds.min.y, width, bounds.height())
}

pub(super) fn horizontal_splitter(y: f32, bounds: Rect, height: f32) -> Rect {
    rect_xywh(bounds.min.x, y, bounds.width(), height)
}

pub(super) fn splitter_handle_centers(rect: Rect, cursor: CursorIcon) -> [Vec2; 3] {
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

pub(super) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

pub(super) fn zero_at(point: Vec2) -> Rect {
    Rect::from_min_max(point, point)
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

