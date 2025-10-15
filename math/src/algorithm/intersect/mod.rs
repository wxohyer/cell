//! 求解常见几何对象之间的交点。
//!
//! 当前实现覆盖二维线段求交与三维射线-平面相交，用于构建更复杂的
//! 几何算法时的基础模块。

use crate::core::{Plane, Point2, Point3, Ray3, Vec2};

fn cross_2d(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// 计算二维线段的交点。
///
/// 若线段严格相交则返回交点，平行（含共线）情况下返回 `None`。
pub fn segment_segment_2d(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> Option<Point2> {
    let r = a1 - a0;
    let s = b1 - b0;
    let denom = cross_2d(r, s);
    let qp = b0 - a0;
    if denom.abs() <= f32::EPSILON {
        // 平行或共线，不处理共线重叠。
        return None;
    }
    let t = cross_2d(qp, s) / denom;
    let u = cross_2d(qp, r) / denom;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some(a0 + r * t)
    } else {
        None
    }
}

/// 射线和平面的交点。
///
/// 当射线与平面平行或指向背面时返回 `None`，否则给出命中点。
pub fn ray_plane(ray: Ray3, plane: Plane) -> Option<Point3> {
    let denom = plane.normal.dot(ray.dir);
    if denom.abs() <= 1.0e-6 {
        return None;
    }
    let t = -(plane.normal.dot(ray.origin.into()) + plane.d) / denom;
    if t < 0.0 { None } else { Some(ray.at(t)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_segment_intersection_detects_crossing() {
        let hit = segment_segment_2d(
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
            Point2::new(1.0, 0.0),
        )
        .unwrap();
        assert!((hit.x - 0.5).abs() < 1.0e-6);
        assert!((hit.y - 0.5).abs() < 1.0e-6);
    }

    #[test]
    fn ray_plane_hits_forward_direction() {
        let plane = Plane::from_point_normal(
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 1.0).to_vec3(),
        );
        let ray = Ray3::new(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 1.0).to_vec3(),
        );
        let hit = ray_plane(ray, plane).unwrap();
        assert!((hit.z - 1.0).abs() < 1.0e-6);
    }
}
