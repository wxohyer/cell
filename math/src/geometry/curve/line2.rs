use crate::core::Vec2;

/// 二维线段，使用起点与终点描述。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line2 {
    /// 线段的起点。
    pub start: Vec2,
    /// 线段的终点。
    pub end: Vec2,
}

impl Line2 {
    /// 创建一条新的线段。
    pub const fn new(start: Vec2, end: Vec2) -> Self {
        Self { start, end }
    }

    /// 返回线段的位移向量（终点减去起点）。
    pub fn delta(self) -> Vec2 {
        self.end - self.start
    }

    /// 返回线段长度。
    pub fn length(self) -> f32 {
        self.delta().length()
    }

    /// 返回线段方向，归一化后的位移向量。
    pub fn direction(self) -> Vec2 {
        self.delta().normalize_or_zero()
    }

    /// 根据参数 `t`（0 表示起点，1 表示终点）获取线段上的点。
    pub fn point_at(self, t: f32) -> Vec2 {
        self.start + self.delta() * t
    }

    /// 计算与目标点最近的点（位于线段上）。
    pub fn closest_point(self, point: Vec2) -> Vec2 {
        let delta = self.delta();
        let len_sq = delta.length_squared();
        if len_sq <= f32::EPSILON {
            return self.start;
        }
        let t = ((point - self.start).dot(delta) / len_sq).clamp(0.0, 1.0);
        self.point_at(t)
    }

    /// 计算线段到目标点的最短距离。
    pub fn distance_to_point(self, point: Vec2) -> f32 {
        point.distance(self.closest_point(point))
    }
}

#[cfg(test)]
mod tests {
    use super::Line2;
    use crate::core::Vec2;
    fn approx_eq(lhs: Vec2, rhs: Vec2) {
        assert!((lhs.x - rhs.x).abs() < 1.0e-5);
        assert!((lhs.y - rhs.y).abs() < 1.0e-5);
    }

    #[test]
    fn line2_direction_matches_known_result() {
        let line = Line2::new(Vec2::new(0.0, 0.0), Vec2::new(3.0, 4.0));
        approx_eq(line.direction(), Vec2::new(0.6, 0.8));
    }

    #[test]
    fn line2_length_matches_known_result() {
        let line = Line2::new(Vec2::new(-1.0, 2.0), Vec2::new(2.0, 6.0));
        assert!((line.length() - 5.0).abs() < 1.0e-5);
    }

    #[test]
    fn line2_distance_to_point_matches_known_projection() {
        let line = Line2::new(Vec2::new(-2.0, 0.0), Vec2::new(2.0, 0.0));
        let point = Vec2::new(1.0, 3.0);
        approx_eq(line.closest_point(point), Vec2::new(1.0, 0.0));
        assert!((line.distance_to_point(point) - 3.0).abs() < 1.0e-5);
    }
}
