//! 轴对齐包围盒裁剪工具。

use crate::core::{Box2d, Point2, Polygon2d};

/// 将多边形裁剪到包围盒内，基于经典的 Sutherland-Hodgman 算法。
pub fn clip_polygon_to_box(polygon: &Polygon2d, bbox: &Box2d) -> Option<Polygon2d> {
    if polygon.len() < 3 {
        return None;
    }
    let mut points = polygon.vertices().to_vec();
    for edge in 0..4 {
        // 针对当前约束边遍历所有点，按 inside/outside 组合输出裁剪结果。
        let mut next = Vec::new();
        if points.is_empty() {
            break;
        }
        let mut prev = *points.last().unwrap();
        let mut prev_inside = inside(prev, bbox, edge);
        for &curr in &points {
            let curr_inside = inside(curr, bbox, edge);
            if curr_inside {
                if !prev_inside {
                    if let Some(intersect) = intersect(prev, curr, bbox, edge) {
                        next.push(intersect);
                    }
                }
                next.push(curr);
            } else if prev_inside {
                if let Some(intersect) = intersect(prev, curr, bbox, edge) {
                    next.push(intersect);
                }
            }
            prev = curr;
            prev_inside = curr_inside;
        }
        points = next;
    }
    if points.len() < 3 {
        None
    } else {
        Some(Polygon2d::new(points))
    }
}

fn inside(point: Point2, bbox: &Box2d, edge: usize) -> bool {
    match edge {
        0 => point.x >= bbox.min.x,
        1 => point.x <= bbox.max.x,
        2 => point.y >= bbox.min.y,
        _ => point.y <= bbox.max.y,
    }
}

fn intersect(p0: Point2, p1: Point2, bbox: &Box2d, edge: usize) -> Option<Point2> {
    let dir = p1 - p0;
    if dir.length_squared() <= f32::EPSILON {
        return Some(p0);
    }
    let t = match edge {
        0 => {
            if dir.x.abs() <= f32::EPSILON {
                return None;
            }
            (bbox.min.x - p0.x) / dir.x
        }
        1 => {
            if dir.x.abs() <= f32::EPSILON {
                return None;
            }
            (bbox.max.x - p0.x) / dir.x
        }
        2 => {
            if dir.y.abs() <= f32::EPSILON {
                return None;
            }
            (bbox.min.y - p0.y) / dir.y
        }
        _ => {
            if dir.y.abs() <= f32::EPSILON {
                return None;
            }
            (bbox.max.y - p0.y) / dir.y
        }
    };
    if !t.is_finite() {
        return None;
    }
    Some(Point2::new(p0.x + dir.x * t, p0.y + dir.y * t))
}
