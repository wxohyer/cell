//! 二维布尔运算与偏移算法实现。
//!
//! 本模块提供多边形的并集、交集、差集、偏移与矩形裁剪等能力。
//! 算法均为独立实现，不依赖第三方几何库，单元测试阶段会使用
//! `clipper2` 进行精度校验。

mod boolean_ops;
mod clip;
mod geometry;
mod linked_polygon;
mod offset;

use boolean_ops::{BooleanOp, apply_boolean};
pub use offset::{OffsetJoin, OffsetOptions, offset_single_polygon};

use crate::{Box2d, Point2, Polygon2d};

/// 多边形整体偏移。
pub fn offset_polygons_with_options(
    polygons: &[Polygon2d],
    distance: f32,
    options: OffsetOptions,
) -> Vec<Polygon2d> {
    if polygons.is_empty() {
        return Vec::new();
    }
    polygons
        .iter()
        .map(|poly| offset::offset_single_polygon(poly, distance, options))
        .collect()
}

/// 使用默认参数对多边形集合进行偏移。
pub fn offset_polygons(polygons: &[Polygon2d], distance: f32) -> Vec<Polygon2d> {
    offset_polygons_with_options(polygons, distance, OffsetOptions::default())
}

/// 偏移单个多边形并返回面积最大的结果。
pub fn offset_polygon(polygon: &Polygon2d, distance: f32) -> Polygon2d {
    offset_single_polygon(polygon, distance, OffsetOptions::default())
}

/// 内缩多边形的便捷函数。
pub fn inset_polygon(polygon: &Polygon2d, inset: f32) -> Polygon2d {
    offset_polygon(polygon, -inset.abs())
}

/// 将一组多边形裁剪到轴对齐包围盒内。
pub fn clip_polygons_to_box(polygons: &[Polygon2d], clip_box: &Box2d) -> Vec<Polygon2d> {
    polygons
        .iter()
        .filter_map(|poly| clip::clip_polygon_to_box(poly, clip_box))
        .collect()
}

/// 将单个多边形裁剪到轴对齐包围盒内。
pub fn clip_polygon_to_box(polygon: &Polygon2d, clip_box: &Box2d) -> Polygon2d {
    clip::clip_polygon_to_box(polygon, clip_box).unwrap_or_default()
}

/// 求多边形之间的并集。
pub fn union_polygons(subject: &[Polygon2d], clip: &[Polygon2d]) -> Vec<Polygon2d> {
    apply_to_sets(subject, clip, BooleanOp::Union)
}

/// 求多边形之间的交集。
pub fn intersect_polygons(subject: &[Polygon2d], clip: &[Polygon2d]) -> Vec<Polygon2d> {
    apply_to_sets(subject, clip, BooleanOp::Intersection)
}

/// 求多边形之间的差集（subject - clip）。
pub fn difference_polygons(subject: &[Polygon2d], clip: &[Polygon2d]) -> Vec<Polygon2d> {
    apply_to_sets(subject, clip, BooleanOp::Difference)
}

fn apply_to_sets(subject: &[Polygon2d], clip: &[Polygon2d], op: BooleanOp) -> Vec<Polygon2d> {
    let mut result = if !subject.is_empty() {
        vec![subject[0].clone()]
    } else if op == BooleanOp::Union && !clip.is_empty() {
        vec![clip[0].clone()]
    } else {
        Vec::new()
    };

    for poly in subject.iter().skip(1) {
        result = combine(result, poly, op);
    }

    for (index, poly) in clip.iter().enumerate() {
        if subject.is_empty() && op == BooleanOp::Union && index == 0 {
            continue;
        }
        result = combine(result, poly, op);
    }

    dedup_polygons(result)
}

fn combine(current: Vec<Polygon2d>, polygon: &Polygon2d, op: BooleanOp) -> Vec<Polygon2d> {
    if current.is_empty() {
        return match op {
            BooleanOp::Union => vec![polygon.clone()],
            BooleanOp::Intersection => Vec::new(),
            BooleanOp::Difference => Vec::new(),
        };
    }
    let mut next = Vec::new();
    for existing in current {
        let outputs = apply_boolean(&existing, polygon, op);
        if outputs.is_empty() {
            match op {
                BooleanOp::Union => push_unique(&mut next, existing),
                BooleanOp::Intersection => {}
                BooleanOp::Difference => {}
            }
        } else {
            for poly in outputs {
                push_unique(&mut next, poly);
            }
        }
    }
    next
}

fn dedup_polygons(polygons: Vec<Polygon2d>) -> Vec<Polygon2d> {
    let mut unique = Vec::new();
    for poly in polygons {
        push_unique(&mut unique, poly);
    }
    unique
}

fn push_unique(polygons: &mut Vec<Polygon2d>, polygon: Polygon2d) {
    if polygons.iter().any(|p| polygons_equal(p, &polygon)) {
        return;
    }
    polygons.push(polygon);
}

fn polygons_equal(a: &Polygon2d, b: &Polygon2d) -> bool {
    if a.vertices().len() != b.vertices().len() {
        return false;
    }
    if (a.area() - b.area()).abs() > 1.0e-3 {
        return false;
    }
    let norm_a = normalize_vertices(a);
    let norm_b = normalize_vertices(b);
    norm_a
        .iter()
        .zip(norm_b.iter())
        .all(|(pa, pb)| (pa.x - pb.x).abs() < 1.0e-3 && (pa.y - pb.y).abs() < 1.0e-3)
}

fn normalize_vertices(polygon: &Polygon2d) -> Vec<Point2> {
    let vertices = polygon.vertices();
    if vertices.is_empty() {
        return Vec::new();
    }
    let mut best_index = 0;
    for (i, v) in vertices.iter().enumerate() {
        if v.x < vertices[best_index].x
            || (v.x == vertices[best_index].x && v.y < vertices[best_index].y)
        {
            best_index = i;
        }
    }
    let mut normalized = Vec::with_capacity(vertices.len());
    for i in 0..vertices.len() {
        normalized.push(vertices[(best_index + i) % vertices.len()]);
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_square_outwards() {
        let square = Polygon2d::from_slice(&[
            Point2::new(0.0, 0.0),
            Point2::new(2.0, 0.0),
            Point2::new(2.0, 2.0),
            Point2::new(0.0, 2.0),
        ]);
        let offset = offset_polygon(&square, 1.0);
        assert!((offset.area() - 16.0).abs() < 1.0);
    }

    #[test]
    fn union_of_disjoint_polygons_keeps_both() {
        let left = Polygon2d::from_slice(&[
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
        ]);
        let right = Polygon2d::from_slice(&[
            Point2::new(2.0, 0.0),
            Point2::new(3.0, 0.0),
            Point2::new(3.0, 1.0),
            Point2::new(2.0, 1.0),
        ]);
        let result = union_polygons(std::slice::from_ref(&left), std::slice::from_ref(&right));
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .any(|p| (p.area() - left.area()).abs() < 1.0e-3)
        );
        assert!(
            result
                .iter()
                .any(|p| (p.area() - right.area()).abs() < 1.0e-3)
        );
    }

    #[cfg(feature = "clipper-calibration")]
    mod calibration {
        use super::*;
        use clipper2::{FillRule, Paths, difference, intersect, union};

        fn polygon_to_path(polygon: &Polygon2d) -> Vec<(f64, f64)> {
            polygon
                .vertices()
                .iter()
                .map(|p| (p.x as f64, p.y as f64))
                .collect()
        }

        fn polygons_to_paths(polygons: &[Polygon2d]) -> Paths {
            let tuples: Vec<Vec<(f64, f64)>> = polygons.iter().map(polygon_to_path).collect();
            Paths::from(tuples)
        }

        fn paths_to_polygons(paths: Paths) -> Vec<Polygon2d> {
            let tuples: Vec<Vec<(f64, f64)>> = paths.into();
            tuples
                .into_iter()
                .map(|path| {
                    let vertices = path
                        .into_iter()
                        .map(|(x, y)| Point2::new(x as f32, y as f32))
                        .collect();
                    Polygon2d::new(vertices)
                })
                .collect()
        }

        fn assert_close(left: &[Polygon2d], right: &[Polygon2d]) {
            assert_eq!(left.len(), right.len());
            for (a, b) in left.iter().zip(right.iter()) {
                assert!((a.area() - b.area()).abs() < 5.0e-2);
            }
        }

        #[test]
        fn union_matches_clipper() {
            let subject = Polygon2d::from_slice(&[
                Point2::new(0.0, 0.0),
                Point2::new(4.0, 0.0),
                Point2::new(4.0, 4.0),
                Point2::new(0.0, 4.0),
            ]);
            let clip_poly = Polygon2d::from_slice(&[
                Point2::new(2.0, -1.0),
                Point2::new(6.0, -1.0),
                Point2::new(6.0, 3.0),
                Point2::new(2.0, 3.0),
            ]);
            let ours = union_polygons(
                std::slice::from_ref(&subject),
                std::slice::from_ref(&clip_poly),
            );
            let theirs = union::<clipper2::Centi>(
                polygons_to_paths(std::slice::from_ref(&subject)),
                polygons_to_paths(std::slice::from_ref(&clip_poly)),
                FillRule::NonZero,
            )
            .unwrap();
            let theirs = paths_to_polygons(theirs);
            assert_close(&ours, &theirs);
        }

        #[test]
        fn intersection_matches_clipper() {
            let subject = Polygon2d::from_slice(&[
                Point2::new(0.0, 0.0),
                Point2::new(4.0, 0.0),
                Point2::new(4.0, 4.0),
                Point2::new(0.0, 4.0),
            ]);
            let clip_poly = Polygon2d::from_slice(&[
                Point2::new(2.0, -1.0),
                Point2::new(6.0, -1.0),
                Point2::new(6.0, 3.0),
                Point2::new(2.0, 3.0),
            ]);
            let ours = intersect_polygons(
                std::slice::from_ref(&subject),
                std::slice::from_ref(&clip_poly),
            );
            let theirs = intersect::<clipper2::Centi>(
                polygons_to_paths(std::slice::from_ref(&subject)),
                polygons_to_paths(std::slice::from_ref(&clip_poly)),
                FillRule::NonZero,
            )
            .unwrap();
            let theirs = paths_to_polygons(theirs);
            assert_close(&ours, &theirs);
        }

        #[test]
        fn difference_matches_clipper() {
            let subject = Polygon2d::from_slice(&[
                Point2::new(0.0, 0.0),
                Point2::new(4.0, 0.0),
                Point2::new(4.0, 4.0),
                Point2::new(0.0, 4.0),
            ]);
            let clip_poly = Polygon2d::from_slice(&[
                Point2::new(1.0, 1.0),
                Point2::new(3.0, 1.0),
                Point2::new(3.0, 3.0),
                Point2::new(1.0, 3.0),
            ]);
            let ours = difference_polygons(
                std::slice::from_ref(&subject),
                std::slice::from_ref(&clip_poly),
            );
            let theirs = difference::<clipper2::Centi>(
                polygons_to_paths(std::slice::from_ref(&subject)),
                polygons_to_paths(std::slice::from_ref(&clip_poly)),
                FillRule::NonZero,
            )
            .unwrap();
            let theirs = paths_to_polygons(theirs);
            assert_close(&ours, &theirs);
        }
    }
}
