use std::f32::consts::PI;

use crate::core::Vec2;

use super::{CornerRadii, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
/// 带有圆角信息的矩形。
pub struct RoundedRect {
    /// 外接的轴对齐矩形。
    pub rect: Rect,
    /// 对应四个角的圆角半径。
    pub radii: CornerRadii,
}

impl RoundedRect {
    pub fn new(rect: Rect, radii: impl Into<CornerRadii>) -> Self {
        Self {
            rect,
            radii: radii.into(),
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    pub fn radii(&self) -> CornerRadii {
        self.radii
    }

    pub fn normalized_radii(&self) -> CornerRadii {
        self.radii.normalized(self.rect.size())
    }

    pub fn to_path(&self, segments_per_corner: usize) -> Vec<Vec2> {
        let radii = self.normalized_radii();
        if radii.is_zero() {
            return self.rect.corners().to_vec();
        }

        let rect = self.rect;
        let segments = segments_per_corner.max(1);

        let corners = [
            (
                radii.bottom_right,
                Vec2::new(
                    rect.max.x - radii.bottom_right,
                    rect.max.y - radii.bottom_right,
                ),
                Vec2::new(rect.max.x, rect.max.y),
                (PI / 2.0, 0.0),
            ),
            (
                radii.top_right,
                Vec2::new(rect.max.x - radii.top_right, rect.min.y + radii.top_right),
                Vec2::new(rect.max.x, rect.min.y),
                (0.0, -PI / 2.0),
            ),
            (
                radii.top_left,
                Vec2::new(rect.min.x + radii.top_left, rect.min.y + radii.top_left),
                Vec2::new(rect.min.x, rect.min.y),
                (-PI / 2.0, -PI),
            ),
            (
                radii.bottom_left,
                Vec2::new(
                    rect.min.x + radii.bottom_left,
                    rect.max.y - radii.bottom_left,
                ),
                Vec2::new(rect.min.x, rect.max.y),
                (PI, PI / 2.0),
            ),
        ];

        let mut points = Vec::with_capacity(corners.len() * (segments + 1));
        for (index, (radius, center, corner_point, (start, end))) in corners.iter().enumerate() {
            if *radius <= f32::EPSILON {
                if index == 0 || points.last().copied() != Some(*corner_point) {
                    points.push(*corner_point);
                }
                continue;
            }

            for step in 0..=segments {
                if index != 0 && step == 0 {
                    continue;
                }
                let t = step as f32 / segments as f32;
                let angle = start + (end - start) * t;
                let offset = Vec2::new(angle.cos(), angle.sin()) * *radius;
                points.push(*center + offset);
            }
        }

        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rect_path_handles_mixed_radii() {
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 80.0));
        let rounded = RoundedRect::new(rect, CornerRadii::new(20.0, 10.0, 5.0, 0.0));
        let points = rounded.to_path(4);
        assert!(points.len() > 8);
        let first = points.first().unwrap();
        let last = points.last().unwrap();
        assert!((first.y - rect.max.y).abs() < 1.0e-4);
        assert!(first.x <= rect.max.x + 1.0e-4 && first.x >= rect.min.x - 1.0e-4);
        assert!((last.y - rect.max.y).abs() < 1.0e-4);
        assert!(last.x <= rect.max.x + 1.0e-4 && last.x >= rect.min.x - 1.0e-4);
        for point in &points {
            assert!(point.x >= rect.min.x - 1.0e-4 && point.x <= rect.max.x + 1.0e-4);
            assert!(point.y >= rect.min.y - 1.0e-4 && point.y <= rect.max.y + 1.0e-4);
        }
    }
}
