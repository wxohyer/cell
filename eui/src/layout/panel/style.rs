use math::{Color32, CornerRadii, Vec2};

use crate::frame::Shadow;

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
            background: Some(Color32::from_rgb(32, 32, 36)),
            border_color: Some(Color32::from_rgb(64, 64, 72)),
            border_width: 1.0,
            corner_radii: CornerRadii::same(12.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 6.0),
                spread: 0.0,
                blur: 16.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 100),
            }),
            scrollbar: ScrollbarStyle::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollbarStyle {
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
            thickness: 12.0,
            padding: 6.0,
            min_thumb_size: 28.0,
            track_color: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
            thumb_color: Color32::from_rgba_unmultiplied(200, 200, 210, 180),
            thumb_hover_color: Color32::from_rgba_unmultiplied(220, 220, 230, 210),
            thumb_pressed_color: Color32::from_rgba_unmultiplied(180, 180, 190, 220),
            track_corner_radii: CornerRadii::same(6.0),
            thumb_corner_radii: CornerRadii::same(6.0),
            border_color: None,
            border_width: 0.0,
        }
    }
}
