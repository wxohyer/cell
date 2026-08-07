//! 几何基础工具函数：线段交点、点在多边形内判定等。

use crate::{Point2, Polygon2d, Vec2};

/// 计算两线段的交点，返回 (t, u, point)，其中 t、u 分别是参数化位置。
pub fn segment_intersection(
    a0: Point2,
    a1: Point2,
    b0: Point2,
    b1: Point2,
) -> Option<(f32, f32, Point2)> {
    let r = a1 - a0;
    let s = b1 - b0;
    let denom = cross(r, s);
    let diff = b0 - a0;
    if denom.abs() <= f32::EPSILON {
        // 平行或共线
        if cross(r, diff).abs() > f32::EPSILON {
            return None;
        }
        // 共线时尝试寻找重叠区间的交点
        let r_len_sq = r.length_squared();
        if r_len_sq <= f32::EPSILON {
            return None;
        }
        let t0 = dot(diff, r) / r_len_sq;
        let t1 = t0 + dot(s, r) / r_len_sq;
        let (t_min, t_max) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        let overlap_start = t_min.max(0.0);
        let overlap_end = t_max.min(1.0);
        if overlap_start > overlap_end {
            return None;
        }
        let t = if (overlap_start - overlap_end).abs() < f32::EPSILON {
            overlap_start
        } else {
            0.5 * (overlap_start + overlap_end)
        };
        let point = Point2::new(a0.x + r.x * t, a0.y + r.y * t);
        let u = project_param(point, b0, b1);
        return Some((t, u, point));
    }
    let t = cross(diff, s) / denom;
    let u = cross(diff, r) / denom;
    if (-1.0e-4..=1.0 + 1.0e-4).contains(&t) && (-1.0e-4..=1.0 + 1.0e-4).contains(&u) {
        let point = Point2::new(a0.x + r.x * t, a0.y + r.y * t);
        return Some((t.clamp(0.0, 1.0), u.clamp(0.0, 1.0), point));
    }
    None
}

fn project_param(point: Point2, start: Point2, end: Point2) -> f32 {
    let dir = end - start;
    let len_sq = dir.length_squared();
    if len_sq <= f32::EPSILON {
        return 0.0;
    }
    dot(point - start, dir) / len_sq
}

/// 判断点是否在多边形内部（包含边界）。
pub fn point_in_polygon(point: Point2, polygon: &Polygon2d) -> bool {
    let mut inside = false;
    let vertices = polygon.vertices();
    let count = vertices.len();
    if count < 3 {
        return false;
    }
    let mut j = count - 1;
    for i in 0..count {
        let pi = vertices[i];
        let pj = vertices[j];
        if is_point_on_segment(point, pi, pj) {
            return true;
        }
        let intersect = ((pi.y > point.y) != (pj.y > point.y))
            && (point.x < (pj.x - pi.x) * (point.y - pi.y) / (pj.y - pi.y + 1.0e-12) + pi.x);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 判断点是否在给定线段上。
pub fn is_point_on_segment(point: Point2, start: Point2, end: Point2) -> bool {
    let seg = end - start;
    let to_point = point - start;
    if cross(seg, to_point).abs() > 1.0e-3 {
        return false;
    }
    let dot = dot(to_point, seg);
    if dot < -1.0e-3 {
        return false;
    }
    if dot - seg.length_squared() > 1.0e-3 {
        return false;
    }
    true
}

pub fn dot(a: Vec2, b: Vec2) -> f32 {
    a.dot(b)
}

pub fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// 计算向量的单位外法线，`orientation` 为 1 表示原多边形为逆时针，-1 表示顺时针。
pub fn outward_normal(edge: Vec2, orientation: f32) -> Vec2 {
    let perp = Vec2::new(edge.y, -edge.x);
    let normal = perp * orientation;
    let len = normal.length();
    if len <= f32::EPSILON {
        return Vec2::ZERO;
    }
    normal / len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collinear_segments_report_their_overlap_midpoint() {
        let intersection = segment_intersection(
            Point2::new(0.0, 0.0),
            Point2::new(4.0, 0.0),
            Point2::new(2.0, 0.0),
            Point2::new(6.0, 0.0),
        )
        .expect("segments overlap");

        assert!((intersection.0 - 0.75).abs() < 1.0e-6);
        assert_eq!(intersection.2, Point2::new(3.0, 0.0));
    }

    #[test]
    fn disjoint_collinear_segments_do_not_intersect() {
        assert!(
            segment_intersection(
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 0.0),
                Point2::new(2.0, 0.0),
                Point2::new(3.0, 0.0),
            )
            .is_none()
        );
    }
}
