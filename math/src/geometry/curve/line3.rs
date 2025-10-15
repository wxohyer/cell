use crate::core::Vec3;

/// 三维线段，用于描述空间中的两点连线。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line3 {
    /// 线段的起点。
    pub start: Vec3,
    /// 线段的终点。
    pub end: Vec3,
}

impl Line3 {
    /// 创建一条新的三维线段。
    pub const fn new(start: Vec3, end: Vec3) -> Self {
        Self { start, end }
    }

    /// 返回线段的位移向量。
    pub fn delta(self) -> Vec3 {
        self.end - self.start
    }

    /// 线段的长度。
    pub fn length(self) -> f32 {
        self.delta().length()
    }

    /// 归一化后的方向向量。
    pub fn direction(self) -> Vec3 {
        self.delta().normalize_or_zero()
    }

    /// 返回线段上参数为 `t` 的点。
    pub fn point_at(self, t: f32) -> Vec3 {
        self.start + self.delta() * t
    }

    /// 计算线段上距离给定点最近的位置。
    pub fn closest_point(self, point: Vec3) -> Vec3 {
        let delta = self.delta();
        let len_sq = delta.length_squared();
        if len_sq <= f32::EPSILON {
            return self.start;
        }
        let t = ((point - self.start).dot(delta) / len_sq).clamp(0.0, 1.0);
        self.point_at(t)
    }

    /// 计算点到线段的最短距离。
    pub fn distance_to_point(self, point: Vec3) -> f32 {
        point.distance(self.closest_point(point))
    }
}

#[cfg(test)]
mod tests {
    use super::Line3;
    use crate::core::Vec3;
    use cgmath::{InnerSpace, vec3};

    fn approx_eq(lhs: Vec3, rhs: Vec3) {
        assert!((lhs.x - rhs.x).abs() < 1.0e-5);
        assert!((lhs.y - rhs.y).abs() < 1.0e-5);
        assert!((lhs.z - rhs.z).abs() < 1.0e-5);
    }

    #[test]
    fn line3_direction_matches_cgmath() {
        let line = Line3::new(Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 6.0, 3.0));
        let cg_dir = (vec3(4.0f32, 6.0, 3.0) - vec3(1.0, 2.0, 3.0)).normalize();
        approx_eq(line.direction(), Vec3::new(cg_dir.x, cg_dir.y, cg_dir.z));
    }

    #[test]
    fn line3_length_matches_cgmath() {
        let line = Line3::new(Vec3::new(-2.0, 0.0, 1.0), Vec3::new(1.0, 4.0, 5.0));
        let cg_len = (vec3(1.0f32, 4.0, 5.0) - vec3(-2.0, 0.0, 1.0)).magnitude();
        assert!((line.length() - cg_len).abs() < 1.0e-5);
    }

    #[test]
    fn line3_distance_to_point_matches_cgmath_projection() {
        let line = Line3::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 3.0, 4.0));
        let point = Vec3::new(2.0, 1.0, 2.0);
        let cg_start = vec3(0.0f32, 0.0, 0.0);
        let cg_end = vec3(0.0f32, 3.0, 4.0);
        let cg_delta = cg_end - cg_start;
        let len_sq = cg_delta.magnitude2();
        let t =
            ((vec3(point.x, point.y, point.z) - cg_start).dot(cg_delta) / len_sq).clamp(0.0, 1.0);
        let proj = cg_start + cg_delta * t;
        let cg_distance = (vec3(point.x, point.y, point.z) - proj).magnitude();
        assert!((line.distance_to_point(point) - cg_distance).abs() < 1.0e-5);
    }
}
