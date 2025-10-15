use crate::core::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
/// 以最小点和最大点表示的轴对齐矩形。
pub struct Rect {
    /// 矩形左下角（最小值）坐标。
    pub min: Vec2,
    /// 矩形右上角（最大值）坐标。
    pub max: Vec2,
}

impl Rect {
    pub fn from_min_max(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    pub fn from_center_size(center: Vec2, size: Vec2) -> Self {
        let half = size * 0.5;
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn size(self) -> Vec2 {
        self.max - self.min
    }

    pub fn width(self) -> f32 {
        self.size().x
    }

    pub fn height(self) -> f32 {
        self.size().y
    }

    pub fn corners(self) -> [Vec2; 4] {
        [
            Vec2::new(self.min.x, self.min.y),
            Vec2::new(self.max.x, self.min.y),
            Vec2::new(self.max.x, self.max.y),
            Vec2::new(self.min.x, self.max.y),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_construction() {
        let rect = Rect::from_center_size(Vec2::new(0.0, 0.0), Vec2::new(4.0, 2.0));
        assert_eq!(rect.width(), 4.0);
        assert_eq!(rect.height(), 2.0);
        let corners = rect.corners();
        assert_eq!(corners[0], Vec2::new(-2.0, -1.0));
        assert_eq!(corners[2], Vec2::new(2.0, 1.0));
    }
}
