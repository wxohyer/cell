//! 计算点、线、面之间的最短距离。
//!
//! 这里提供的函数覆盖常见的点-点、点-线段、线段-线段以及点-平面距离。
//! 算法实现参考经典几何推导，重点在于易读性与实用性。

use crate::core::{Plane, Point2, Point3};

/// 点到点的距离（二维）。
///
/// 只是对 [`Point2::distance`] 的语义化封装，便于统一入口。
pub fn point_to_point_2d(a: Point2, b: Point2) -> f32 {
    a.distance(b)
}

/// 点到线段的最短距离（二维）。
///
/// 对线段进行投影后，根据夹角判断最短距离位于线段内部还是端点。
pub fn point_to_segment_2d(point: Point2, segment_start: Point2, segment_end: Point2) -> f32 {
    let ab = segment_end - segment_start;
    let len_sq = ab.length_squared();
    if len_sq <= f32::EPSILON {
        return point.distance(segment_start);
    }
    let t = ((point - segment_start).dot(ab) / len_sq).clamp(0.0, 1.0);
    let projection = segment_start + ab * t;
    point.distance(projection)
}

/// 点到线段的最短距离（三维）。
///
/// 算法与二维版本一致，只是扩展到三维向量运算。
pub fn point_to_segment_3d(point: Point3, segment_start: Point3, segment_end: Point3) -> f32 {
    let ab = segment_end - segment_start;
    let len_sq = ab.length_squared();
    if len_sq <= f32::EPSILON {
        return point.distance(segment_start);
    }
    let t = ((point - segment_start).dot(ab) / len_sq).clamp(0.0, 1.0);
    let projection = segment_start + ab * t;
    point.distance(projection)
}

fn closest_point_on_segment(point: Point3, segment_start: Point3, segment_end: Point3) -> Point3 {
    let ab = segment_end - segment_start;
    let len_sq = ab.length_squared();
    if len_sq <= f32::EPSILON {
        return segment_start;
    }
    let t = ((point - segment_start).dot(ab) / len_sq).clamp(0.0, 1.0);
    segment_start + ab * t
}

/// 点到平面的距离。
///
/// 使用平面法向量的单位化假设，结果即为点在法向量方向上的投影长度。
pub fn point_to_plane(point: Point3, plane: Plane) -> f32 {
    plane.distance_to_point(point).abs()
}

/// 线段之间的最短距离（三维）。
///
/// 首先通过解析解求得无界直线上最近点，再将参数裁剪到线段范围，
/// 最后补充测试端点投影以处理平行或退化的情况。
pub fn segment_to_segment_3d(a0: Point3, a1: Point3, b0: Point3, b1: Point3) -> f32 {
    let u = a1 - a0;
    let v = b1 - b0;
    let w0 = a0 - b0;

    let a = u.dot(u);
    let b = u.dot(v);
    let c = v.dot(v);
    let d = u.dot(w0);
    let e = v.dot(w0);

    if a <= f32::EPSILON {
        if c <= f32::EPSILON {
            return a0.distance(b0);
        }
        return point_to_segment_3d(a0, b0, b1);
    }

    if c <= f32::EPSILON {
        return point_to_segment_3d(b0, a0, a1);
    }

    let denom = a * c - b * b;
    let mut sc;
    let mut tc;
    if denom.abs() <= f32::EPSILON {
        sc = 0.0;
        tc = (e / c).clamp(0.0, 1.0);
    } else {
        sc = (b * e - c * d) / denom;
        tc = (a * e - b * d) / denom;
        sc = sc.clamp(0.0, 1.0);
        tc = tc.clamp(0.0, 1.0);
    }

    let mut closest_a = a0 + u * sc;
    let mut closest_b = b0 + v * tc;
    let mut best_distance = closest_a.distance(closest_b);

    for &candidate_s in &[0.0, 1.0] {
        let point_on_a = a0 + u * candidate_s;
        let proj_on_b = closest_point_on_segment(point_on_a, b0, b1);
        let distance = point_on_a.distance(proj_on_b);
        if distance < best_distance {
            best_distance = distance;
            closest_a = point_on_a;
            closest_b = proj_on_b;
        }
    }

    for &candidate_t in &[0.0, 1.0] {
        let point_on_b = b0 + v * candidate_t;
        let proj_on_a = closest_point_on_segment(point_on_b, a0, a1);
        let distance = point_on_b.distance(proj_on_a);
        if distance < best_distance {
            best_distance = distance;
            closest_a = proj_on_a;
            closest_b = point_on_b;
        }
    }

    closest_a.distance(closest_b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Vec3;

    #[test]
    fn point_segment_distance_2d() {
        let dist = point_to_segment_2d(
            Point2::new(0.0, 1.0),
            Point2::new(-1.0, 0.0),
            Point2::new(1.0, 0.0),
        );
        assert!((dist - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn point_plane_distance() {
        let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let dist = point_to_plane(Point3::new(0.0, 2.0, 0.0), plane);
        assert!((dist - 2.0).abs() < 1.0e-6);
    }

    #[test]
    fn segment_to_segment_distance_handles_skew() {
        let a0 = Point3::new(0.0, 0.0, 0.0);
        let a1 = Point3::new(1.0, 0.0, 0.0);
        let b0 = Point3::new(0.5, -1.0, 0.5);
        let b1 = Point3::new(0.5, 1.0, 0.5);
        let dist = segment_to_segment_3d(a0, a1, b0, b1);
        assert!((dist - 0.5).abs() < 1.0e-4);
    }

    #[test]
    fn segment_to_segment_distance_handles_degenerate_a() {
        let a0 = Point3::new(0.0, 0.0, 0.0);
        let a1 = Point3::new(0.0, 0.0, 0.0);
        let b0 = Point3::new(1.0, -1.0, 0.0);
        let b1 = Point3::new(1.0, 1.0, 0.0);
        let dist = segment_to_segment_3d(a0, a1, b0, b1);
        assert!(!dist.is_nan());
        assert!((dist - 1.0).abs() < 1.0e-4);
    }

    #[test]
    fn segment_to_segment_distance_handles_degenerate_b() {
        let a0 = Point3::new(-1.0, 0.0, 0.0);
        let a1 = Point3::new(1.0, 0.0, 0.0);
        let b0 = Point3::new(0.5, 1.0, 0.0);
        let b1 = Point3::new(0.5, 1.0, 0.0);
        let dist = segment_to_segment_3d(a0, a1, b0, b1);
        assert!(!dist.is_nan());
        assert!((dist - 1.0).abs() < 1.0e-4);
    }

    #[test]
    fn segment_to_segment_distance_handles_both_degenerate() {
        let a0 = Point3::new(0.0, 0.0, 0.0);
        let a1 = Point3::new(0.0, 0.0, 0.0);
        let b0 = Point3::new(0.0, 1.0, 0.0);
        let b1 = Point3::new(0.0, 1.0, 0.0);
        let dist = segment_to_segment_3d(a0, a1, b0, b1);
        assert!(!dist.is_nan());
        assert!((dist - 1.0).abs() < 1.0e-4);
    }
}
