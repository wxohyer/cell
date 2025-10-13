//! 基于 Clipper2 的二维布尔与裁剪算法封装。
//!
//! 这些函数将引擎内部使用的 `Polygon2d` 类型与 `clipper2` 提供的
//! 布尔、裁剪与偏移功能对接，以便在需要高鲁棒性的场景下直接复用
//! Clipper2 的成熟实现。

use clipper2::{
    Centi, ClipperError, EndType, FillRule, JoinType, Paths, difference, intersect, union,
};

use crate::core::{Box2d, Point2, Polygon2d};

/// 偏移选项，用于控制多边形偏移的细节。
#[derive(Clone, Copy, Debug)]
pub struct OffsetOptions {
    /// 偏移时的连接方式（直角、圆角或斜角）。
    pub join_type: JoinType,
    /// 偏移时的斜接限制，对 `JoinType::Miter` 生效。
    pub miter_limit: f64,
    /// 偏移结束后的简化阈值，若小于等于 0 则不执行简化。
    pub simplify_epsilon: f64,
}

impl Default for OffsetOptions {
    fn default() -> Self {
        Self {
            join_type: JoinType::Round,
            miter_limit: 2.0,
            simplify_epsilon: 1.0e-4,
        }
    }
}

fn polygon_to_tuples(polygon: &Polygon2d) -> Vec<(f64, f64)> {
    polygon
        .vertices()
        .iter()
        .map(|p| (p.x as f64, p.y as f64))
        .collect()
}

fn polygons_to_paths(polygons: &[Polygon2d]) -> Paths {
    let tuples: Vec<Vec<(f64, f64)>> = polygons.iter().map(polygon_to_tuples).collect();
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

fn box_to_polygon(bbox: &Box2d) -> Polygon2d {
    Polygon2d::from_slice(&[
        Point2::new(bbox.min.x, bbox.min.y),
        Point2::new(bbox.max.x, bbox.min.y),
        Point2::new(bbox.max.x, bbox.max.y),
        Point2::new(bbox.min.x, bbox.max.y),
    ])
}

fn run_boolean_operation<F>(subject: &[Polygon2d], clip: &[Polygon2d], op: F) -> Vec<Polygon2d>
where
    F: FnOnce(Paths, Paths) -> Result<Paths, ClipperError>,
{
    let result = op(polygons_to_paths(subject), polygons_to_paths(clip));
    match result {
        Ok(paths) => paths_to_polygons(paths),
        Err(_) => Vec::new(),
    }
}

/// 多边形整体偏移。
///
/// `distance` 为正表示向外扩张，为负表示向内收缩。
pub fn offset_polygons_with_options(
    polygons: &[Polygon2d],
    distance: f32,
    options: OffsetOptions,
) -> Vec<Polygon2d> {
    if polygons.is_empty() {
        return Vec::new();
    }
    if distance.abs() <= f32::EPSILON {
        return polygons.iter().cloned().collect();
    }

    let source = polygons_to_paths(polygons);
    let offset = source.inflate(
        distance as f64,
        options.join_type,
        EndType::Polygon,
        options.miter_limit,
    );
    let offset = if options.simplify_epsilon > 0.0 {
        offset.simplify(options.simplify_epsilon, false)
    } else {
        offset
    };
    paths_to_polygons(offset)
}

/// 使用默认参数对多边形集合进行偏移。
pub fn offset_polygons(polygons: &[Polygon2d], distance: f32) -> Vec<Polygon2d> {
    offset_polygons_with_options(polygons, distance, OffsetOptions::default())
}

/// 偏移单个多边形并返回首个结果。
pub fn offset_polygon(polygon: &Polygon2d, distance: f32) -> Polygon2d {
    let subject = [polygon.clone()];
    offset_polygons(&subject, distance)
        .into_iter()
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .unwrap_or_default()
}

/// 内缩多边形的便捷函数。
pub fn inset_polygon(polygon: &Polygon2d, inset: f32) -> Polygon2d {
    offset_polygon(polygon, -inset.abs())
}

/// 将一组多边形裁剪到轴对齐包围盒内。
pub fn clip_polygons_to_box(polygons: &[Polygon2d], clip_box: &Box2d) -> Vec<Polygon2d> {
    if polygons.is_empty() {
        return Vec::new();
    }
    let clip = [box_to_polygon(clip_box)];
    intersect_polygons(polygons, &clip)
}

/// 将单个多边形裁剪到轴对齐包围盒内。
pub fn clip_polygon_to_box(polygon: &Polygon2d, clip_box: &Box2d) -> Polygon2d {
    let subject = [polygon.clone()];
    clip_polygons_to_box(&subject, clip_box)
        .into_iter()
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .unwrap_or_default()
}

/// 求多边形之间的并集。
pub fn union_polygons(subject: &[Polygon2d], clip: &[Polygon2d]) -> Vec<Polygon2d> {
    if subject.is_empty() {
        return clip.iter().cloned().collect();
    }
    if clip.is_empty() {
        return subject.iter().cloned().collect();
    }
    run_boolean_operation(subject, clip, |s, c| {
        union::<Centi>(s, c, FillRule::NonZero)
    })
}

/// 求多边形之间的交集。
pub fn intersect_polygons(subject: &[Polygon2d], clip: &[Polygon2d]) -> Vec<Polygon2d> {
    if subject.is_empty() || clip.is_empty() {
        return Vec::new();
    }
    run_boolean_operation(subject, clip, |s, c| {
        intersect::<Centi>(s, c, FillRule::NonZero)
    })
}

/// 求多边形之间的差集（subject - clip）。
pub fn difference_polygons(subject: &[Polygon2d], clip: &[Polygon2d]) -> Vec<Polygon2d> {
    if subject.is_empty() {
        return Vec::new();
    }
    if clip.is_empty() {
        return subject.iter().cloned().collect();
    }
    run_boolean_operation(subject, clip, |s, c| {
        difference::<Centi>(s, c, FillRule::NonZero)
    })
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use clipper2::{EndType, FillRule, JoinType};

    use super::*;

    fn normalized_vertices(polygon: &Polygon2d) -> Vec<Point2> {
        if polygon.is_empty() {
            return Vec::new();
        }
        let mut vertices = polygon.vertices().to_vec();
        if polygon.is_clockwise() {
            vertices.reverse();
        }
        let start_index = vertices
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let cmp_x = a.x.total_cmp(&b.x);
                if cmp_x == Ordering::Equal {
                    a.y.total_cmp(&b.y)
                } else {
                    cmp_x
                }
            })
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        vertices.rotate_left(start_index);
        vertices
    }

    fn sort_polygons(polygons: Vec<Polygon2d>) -> Vec<(f32, Vec<Point2>)> {
        let mut data: Vec<(f32, Vec<Point2>)> = polygons
            .into_iter()
            .map(|poly| {
                let area = poly.area();
                let verts = normalized_vertices(&poly);
                (area, verts)
            })
            .collect();
        data.sort_by(|a, b| {
            let area_cmp = a.0.total_cmp(&b.0);
            if area_cmp != Ordering::Equal {
                return area_cmp;
            }
            a.1.len().cmp(&b.1.len())
        });
        data
    }

    fn assert_polygons_close(left: Vec<Polygon2d>, right: Vec<Polygon2d>) {
        let left_sorted = sort_polygons(left);
        let right_sorted = sort_polygons(right);
        assert_eq!(left_sorted.len(), right_sorted.len());
        for ((area_l, verts_l), (area_r, verts_r)) in left_sorted.iter().zip(right_sorted.iter()) {
            assert!(
                (area_l - area_r).abs() <= 1.0e-3,
                "area mismatch: {area_l} vs {area_r}"
            );
            assert_eq!(verts_l.len(), verts_r.len(), "vertex count mismatch");
            for (a, b) in verts_l.iter().zip(verts_r.iter()) {
                assert!(
                    (a.x - b.x).abs() <= 1.0e-3,
                    "x mismatch: {} vs {}",
                    a.x,
                    b.x
                );
                assert!(
                    (a.y - b.y).abs() <= 1.0e-3,
                    "y mismatch: {} vs {}",
                    a.y,
                    b.y
                );
            }
        }
    }

    #[test]
    fn outward_offset_matches_clipper() {
        let polygon = Polygon2d::from_slice(&[
            Point2::new(0.0, 0.0),
            Point2::new(4.0, 0.0),
            Point2::new(4.0, 3.0),
            Point2::new(0.0, 3.0),
        ]);
        let options = OffsetOptions {
            join_type: JoinType::Round,
            miter_limit: 2.0,
            simplify_epsilon: 1.0e-4,
        };

        let ours = offset_polygons_with_options(&[polygon.clone()], 0.75, options);
        let expected_paths = polygons_to_paths(&[polygon.clone()])
            .inflate(
                0.75,
                options.join_type,
                EndType::Polygon,
                options.miter_limit,
            )
            .simplify(options.simplify_epsilon, false);
        let expected = paths_to_polygons(expected_paths);

        assert_polygons_close(ours, expected);
    }

    #[test]
    fn inward_offset_matches_clipper() {
        let polygon = Polygon2d::from_slice(&[
            Point2::new(-2.0, -1.0),
            Point2::new(3.0, -1.0),
            Point2::new(3.0, 4.0),
            Point2::new(-2.0, 4.0),
        ]);
        let options = OffsetOptions {
            join_type: JoinType::Square,
            miter_limit: 1.5,
            simplify_epsilon: 1.0e-4,
        };

        let ours = offset_polygons_with_options(&[polygon.clone()], -0.5, options);
        let expected_paths = polygons_to_paths(&[polygon.clone()])
            .inflate(
                -0.5,
                options.join_type,
                EndType::Polygon,
                options.miter_limit,
            )
            .simplify(options.simplify_epsilon, false);
        let expected = paths_to_polygons(expected_paths);

        assert_polygons_close(ours, expected);
    }

    #[test]
    fn clipping_matches_clipper() {
        let polygon = Polygon2d::from_slice(&[
            Point2::new(-1.0, -1.0),
            Point2::new(2.5, -1.0),
            Point2::new(2.5, 2.5),
            Point2::new(-1.0, 2.5),
        ]);
        let clip_box = Box2d::new(Point2::new(0.0, 0.0), Point2::new(2.0, 1.5));

        let ours = clip_polygons_to_box(&[polygon.clone()], &clip_box);
        let expected_clip = [box_to_polygon(&clip_box)];
        let expected_paths = intersect::<Centi>(
            polygons_to_paths(&[polygon.clone()]),
            polygons_to_paths(&expected_clip),
            FillRule::NonZero,
        )
        .unwrap();
        let expected = paths_to_polygons(expected_paths);

        assert_polygons_close(ours, expected);
    }

    #[test]
    fn boolean_operations_match_clipper() {
        let subject = Polygon2d::from_slice(&[
            Point2::new(0.0, 0.0),
            Point2::new(4.0, 0.0),
            Point2::new(4.0, 4.0),
            Point2::new(0.0, 4.0),
        ]);
        let clip = Polygon2d::from_slice(&[
            Point2::new(2.0, -1.0),
            Point2::new(6.0, -1.0),
            Point2::new(6.0, 3.0),
            Point2::new(2.0, 3.0),
        ]);
        let subject_slice = [subject.clone()];
        let clip_slice = [clip.clone()];

        let union_result = union_polygons(&subject_slice, &clip_slice);
        let expected_union = paths_to_polygons(
            union::<Centi>(
                polygons_to_paths(&subject_slice),
                polygons_to_paths(&clip_slice),
                FillRule::NonZero,
            )
            .unwrap(),
        );
        assert_polygons_close(union_result, expected_union);

        let intersection_result = intersect_polygons(&subject_slice, &clip_slice);
        let expected_intersection = paths_to_polygons(
            intersect::<Centi>(
                polygons_to_paths(&subject_slice),
                polygons_to_paths(&clip_slice),
                FillRule::NonZero,
            )
            .unwrap(),
        );
        assert_polygons_close(intersection_result, expected_intersection);

        let difference_result = difference_polygons(&subject_slice, &clip_slice);
        let expected_difference = paths_to_polygons(
            difference::<Centi>(
                polygons_to_paths(&subject_slice),
                polygons_to_paths(&clip_slice),
                FillRule::NonZero,
            )
            .unwrap(),
        );
        assert_polygons_close(difference_result, expected_difference);
    }
}
