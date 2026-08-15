//! Internal visual interpolation helpers shared by interactive widgets.

use math::{Color32, CornerRadii, Rect, Rgba, Vec2};

pub(crate) fn lerp_color(from: Color32, to: Color32, amount: f32) -> Color32 {
    let from = Rgba::from(from).to_array();
    let to = Rgba::from(to).to_array();
    let amount = amount.clamp(0.0, 1.0);
    Color32::from(Rgba::from([
        from[0] + (to[0] - from[0]) * amount,
        from[1] + (to[1] - from[1]) * amount,
        from[2] + (to[2] - from[2]) * amount,
        from[3] + (to[3] - from[3]) * amount,
    ]))
}

pub(crate) fn multiply_alpha(color: Color32, amount: f32) -> Color32 {
    Color32::from(Rgba::from(color).multiply(amount.clamp(0.0, 1.0)))
}

pub(crate) fn expand_rect(rect: Rect, amount: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x - amount, rect.min.y - amount),
        Vec2::new(rect.max.x + amount, rect.max.y + amount),
    )
}

pub(crate) fn expand_radii(radii: CornerRadii, amount: f32) -> CornerRadii {
    CornerRadii::new(
        radii.top_left + amount,
        radii.top_right + amount,
        radii.bottom_right + amount,
        radii.bottom_left + amount,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_and_alpha_are_clamped() {
        let from = Color32::from_rgb(0, 0, 0);
        let to = Color32::from_rgb(255, 255, 255);
        assert_eq!(lerp_color(from, to, -1.0), from);
        assert_eq!(lerp_color(from, to, 2.0), to);
        assert_eq!(multiply_alpha(to, 0.0).a(), 0);
        assert_eq!(multiply_alpha(to, 2.0).a(), 255);
    }
}
