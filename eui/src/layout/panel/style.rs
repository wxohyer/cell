use math::{Color32, CornerRadii};

use crate::{frame::Shadow, layout::metrics, style::Theme};

/// 面板外观相关参数
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub scrollbar: ScrollbarStyle,
}

impl Default for PanelStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl PanelStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: Some(theme.palette.surface),
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            shadow: Some(theme.frame().visuals.window.shadow),
            scrollbar: ScrollbarStyle::from_theme(theme),
        }
    }

    pub(crate) fn normalize_layout_metrics(&mut self) {
        self.border_width = metrics::extent(self.border_width);
        self.scrollbar.thickness = metrics::extent(self.scrollbar.thickness);
        self.scrollbar.padding = metrics::extent(self.scrollbar.padding);
        self.scrollbar.min_thumb_size = metrics::extent(self.scrollbar.min_thumb_size);
        self.scrollbar.border_width = metrics::extent(self.scrollbar.border_width);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarStyle {
    /// Draw the scrollbar above content instead of reserving layout space.
    /// This is the default editor-style behavior and keeps the viewport stable
    /// when an axis starts or stops overflowing.
    pub overlay: bool,
    pub thickness: f32,
    pub padding: f32,
    pub min_thumb_size: f32,
    pub track_color: Color32,
    pub thumb_color: Color32,
    pub thumb_hover_color: Color32,
    pub thumb_pressed_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub thumb_corner_radii: CornerRadii,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for ScrollbarStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl ScrollbarStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            overlay: true,
            thickness: 8.0,
            padding: 3.0,
            min_thumb_size: 24.0,
            // Keep the track visually quiet, like VS Code. The thumb supplies
            // the affordance after the pointer enters the scroll container.
            track_color: Color32::transparent(),
            thumb_color: with_alpha(theme.palette.muted, 132),
            thumb_hover_color: with_alpha(theme.palette.muted, 205),
            thumb_pressed_color: theme.palette.accent,
            track_corner_radii: CornerRadii::same(4.0),
            thumb_corner_radii: CornerRadii::same(4.0),
            border_color: None,
            border_width: 0.0,
        }
    }
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

impl PanelStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.scrollbar.overlay == other.scrollbar.overlay
            && self.scrollbar.thickness == other.scrollbar.thickness
            && self.scrollbar.padding == other.scrollbar.padding
            && self.scrollbar.min_thumb_size == other.scrollbar.min_thumb_size
            && self.scrollbar.track_corner_radii == other.scrollbar.track_corner_radii
            && self.scrollbar.thumb_corner_radii == other.scrollbar.thumb_corner_radii
            && self.scrollbar.border_width == other.scrollbar.border_width
    }
}
