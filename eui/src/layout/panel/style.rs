use math::{Color32, CornerRadii, Vec2};

use crate::frame::Shadow;
use crate::layout::metrics;

/// 面板外观相关参数
#[derive(Clone, Copy, Debug)]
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
        Self {
            background: Some(Color32::from_rgb(28, 30, 36)),
            border_color: Some(Color32::from_rgb(55, 58, 68)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(6.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 3.0),
                spread: 0.0,
                blur: 10.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 72),
            }),
            scrollbar: ScrollbarStyle::default(),
        }
    }
}

impl PanelStyle {
    pub(crate) fn normalize_layout_metrics(&mut self) {
        self.border_width = metrics::extent(self.border_width);
        self.scrollbar.thickness = metrics::extent(self.scrollbar.thickness);
        self.scrollbar.padding = metrics::extent(self.scrollbar.padding);
        self.scrollbar.min_thumb_size = metrics::extent(self.scrollbar.min_thumb_size);
        self.scrollbar.border_width = metrics::extent(self.scrollbar.border_width);
    }
}

#[derive(Clone, Copy, Debug)]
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
        Self {
            overlay: true,
            thickness: 8.0,
            padding: 3.0,
            min_thumb_size: 24.0,
            // Keep the track visually quiet, like VS Code. The thumb supplies
            // the affordance after the pointer enters the scroll container.
            track_color: Color32::from_rgba_unmultiplied(255, 255, 255, 0),
            thumb_color: Color32::from_rgba_unmultiplied(170, 176, 190, 132),
            thumb_hover_color: Color32::from_rgba_unmultiplied(195, 202, 218, 205),
            thumb_pressed_color: Color32::from_rgb(104, 150, 235),
            track_corner_radii: CornerRadii::same(4.0),
            thumb_corner_radii: CornerRadii::same(4.0),
            border_color: None,
            border_width: 0.0,
        }
    }
}
