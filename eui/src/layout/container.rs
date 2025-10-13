use math::{Color32, CornerRadii, Rect};

use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

#[derive(Clone, Copy, Debug)]
pub struct ContainerStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
}

impl Default for ContainerStyle {
    fn default() -> Self {
        Self {
            background: None,
            border_color: None,
            border_width: 0.0,
            corner_radii: CornerRadii::same(8.0),
            shadow: None,
        }
    }
}

pub(crate) fn draw_container_background(
    renderer: &mut Renderer,
    bounds: Rect,
    style: &ContainerStyle,
) {
    let border = style
        .border_color
        .map(|color| StrokeStyle::new(color, style.border_width));
    renderer.draw_rounded_rect_with_shadow(
        bounds,
        style.corner_radii,
        style.background,
        border,
        style.shadow,
    );
}
