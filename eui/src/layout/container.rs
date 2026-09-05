//! 布局容器共用的视觉配置和背景绘制辅助函数。

use math::{Color32, CornerRadii, Rect};

use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// Shared styling options for layout containers that need to draw a
/// background, border, or shadow behind their children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContainerStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
}

impl Default for ContainerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl ContainerStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: Some(theme.palette.surface),
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            shadow: None,
        }
    }
}

/// Render a container background using the provided renderer and style.
pub fn draw_container_background(renderer: &mut Renderer, bounds: Rect, style: &ContainerStyle) {
    let stroke = style
        .border_color
        .filter(|_| style.border_width > f32::EPSILON)
        .map(|color| StrokeStyle::new(color, style.border_width));

    if style.background.is_none() && stroke.is_none() && style.shadow.is_none() {
        return;
    }

    renderer.draw_rounded_rect_with_shadow(
        bounds,
        style.corner_radii,
        style.background,
        stroke,
        style.shadow,
    );
}
