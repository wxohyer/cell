//! Shared normalization helpers for layout inputs.

use math::Vec2;

pub(crate) fn extent(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

pub(crate) fn optional_extent(value: Option<f32>) -> Option<f32> {
    value.map(extent)
}

pub(crate) fn size(value: Vec2) -> Vec2 {
    Vec2::new(extent(value.x), extent(value.y))
}

pub(crate) fn inset_size(outer: Vec2, symmetric_padding: Vec2) -> Vec2 {
    let outer = size(outer);
    let padding = size(symmetric_padding);
    Vec2::new(
        (outer.x - padding.x * 2.0).max(0.0),
        (outer.y - padding.y * 2.0).max(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_layout_metrics_collapse_to_zero() {
        assert_eq!(extent(-12.0), 0.0);
        assert_eq!(extent(f32::NAN), 0.0);
        assert_eq!(extent(f32::INFINITY), 0.0);
        assert_eq!(size(Vec2::new(-1.0, 8.0)), Vec2::new(0.0, 8.0));
        assert_eq!(
            inset_size(Vec2::new(10.0, 4.0), Vec2::new(8.0, 3.0)),
            Vec2::ZERO
        );
    }
}
