//! Pure geometry helpers used by [`super::UiMeshBuilder`].
//!
//! Keeping normalization, transforms, offsets, and cap tessellation here makes
//! the builder focused on orchestration and lets the numerical pieces be tested
//! independently.

use std::f32::consts::PI;

use crate::color::Color32;
use crate::core::Vec2;
use crate::path::{Path, PathBuilder, PathCommand};
use crate::shape2d::Rect;

use super::{UiMesh, Vertex};

pub(super) struct RoundCap {
    pub center: Vec2,
    pub direction: Vec2,
    pub radius: f32,
    pub feather: f32,
    pub color: Color32,
    pub start: bool,
    pub clip: Option<Rect>,
}

pub(super) fn offset_polygon(points: &[Vec2], offset: f32) -> Vec<Vec2> {
    if points.len() < 3 || offset.abs() <= f32::EPSILON {
        return points.to_vec();
    }

    let orientation = if polygon_signed_area(points) >= 0.0 {
        -1.0
    } else {
        1.0
    };

    let mut result = Vec::with_capacity(points.len());
    for index in 0..points.len() {
        let current = points[index];
        let previous = points[(index + points.len() - 1) % points.len()];
        let next = points[(index + 1) % points.len()];

        let previous_direction = (current - previous).normalize_or_zero();
        let next_direction = (next - current).normalize_or_zero();
        let previous_normal = previous_direction.perp() * orientation;
        let next_normal = next_direction.perp() * orientation;

        let mut miter = (previous_normal + next_normal).normalize_or_zero();
        if miter.length_squared() == 0.0 {
            miter = previous_normal;
        }

        let denominator = miter.dot(previous_normal).abs().max(1.0e-3);
        let limit = offset.abs() * 8.0;
        let miter_length = (offset / denominator).clamp(-limit, limit);
        result.push(current + miter * miter_length);
    }

    result
}

pub(super) fn normalize_polygon(points: &[Vec2]) -> Vec<Vec2> {
    let mut result = deduplicate_adjacent(points);
    if result.len() >= 2 && result.first() == result.last() {
        result.pop();
    }
    result
}

pub(super) fn normalize_polyline(points: &[Vec2], closed: bool) -> Vec<Vec2> {
    let mut result = deduplicate_adjacent(points);
    if closed
        && let (Some(first), Some(last)) = (result.first().copied(), result.last().copied())
        && first != last
    {
        result.push(first);
    }
    result
}

fn deduplicate_adjacent(points: &[Vec2]) -> Vec<Vec2> {
    let mut result = Vec::with_capacity(points.len());
    for &point in points {
        if result.last().copied() != Some(point) {
            result.push(point);
        }
    }
    result
}

pub(super) fn transform_svg_path(path: &Path, view_min: Vec2, scale: Vec2, offset: Vec2) -> Path {
    let transform = |point| transform_svg_point(point, view_min, scale, offset);
    let mut builder = PathBuilder::new();
    for command in path.commands() {
        builder = match *command {
            PathCommand::MoveTo(point) => builder.move_to(transform(point)),
            PathCommand::LineTo(point) => builder.line_to(transform(point)),
            PathCommand::QuadraticTo { ctrl, to } => {
                builder.quadratic_to(transform(ctrl), transform(to))
            }
            PathCommand::CubicTo { ctrl0, ctrl1, to } => {
                builder.cubic_to(transform(ctrl0), transform(ctrl1), transform(to))
            }
            PathCommand::Close => builder.close(),
        };
    }
    builder.build()
}

fn transform_svg_point(point: Vec2, view_min: Vec2, scale: Vec2, offset: Vec2) -> Vec2 {
    Vec2::new(
        (point.x - view_min.x) * scale.x + offset.x,
        (point.y - view_min.y) * scale.y + offset.y,
    )
}

fn polygon_signed_area(points: &[Vec2]) -> f32 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .take(points.len())
        .map(|(current, next)| current.x * next.y - next.x * current.y)
        .sum::<f32>()
        * 0.5
}

pub(super) fn add_round_cap(mesh: &mut UiMesh, cap: RoundCap) {
    let angle = cap.direction.y.atan2(cap.direction.x);
    let (start_angle, end_angle) = if cap.start {
        (angle + PI / 2.0, angle - PI / 2.0)
    } else {
        (angle - PI / 2.0, angle + PI / 2.0)
    };
    const STEPS: usize = 12;
    let transparent = cap.color.with_alpha(0);
    let inner_radius = (cap.radius - cap.feather).max(0.0);
    let center_index = mesh.push_vertex(Vertex::new(cap.center, cap.color).with_clip(cap.clip));

    if inner_radius <= f32::EPSILON {
        let mut outer_indices = Vec::with_capacity(STEPS + 1);
        for index in 0..=STEPS {
            let t = index as f32 / STEPS as f32;
            let angle = start_angle + (end_angle - start_angle) * t;
            let offset = Vec2::new(angle.cos(), angle.sin()) * cap.radius;
            outer_indices.push(
                mesh.push_vertex(Vertex::new(cap.center + offset, transparent).with_clip(cap.clip)),
            );
        }
        for pair in outer_indices.windows(2) {
            mesh.push_triangle(center_index, pair[0], pair[1]);
        }
        return;
    }

    let mut inner_indices = Vec::with_capacity(STEPS + 1);
    let mut outer_indices = Vec::with_capacity(STEPS + 1);
    for index in 0..=STEPS {
        let t = index as f32 / STEPS as f32;
        let angle = start_angle + (end_angle - start_angle) * t;
        let direction = Vec2::new(angle.cos(), angle.sin());
        inner_indices.push(mesh.push_vertex(
            Vertex::new(cap.center + direction * inner_radius, cap.color).with_clip(cap.clip),
        ));
        outer_indices.push(mesh.push_vertex(
            Vertex::new(cap.center + direction * cap.radius, transparent).with_clip(cap.clip),
        ));
    }
    for (inner, outer) in inner_indices.windows(2).zip(outer_indices.windows(2)) {
        mesh.push_triangle(center_index, inner[0], inner[1]);
        mesh.push_triangle(inner[0], outer[0], inner[1]);
        mesh.push_triangle(inner[1], outer[0], outer[1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_removes_only_adjacent_duplicates() {
        let points = [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 0.0),
        ];

        assert_eq!(normalize_polygon(&points), [points[0], points[2]]);
        assert_eq!(normalize_polyline(&points, false), points[1..]);
    }

    #[test]
    fn svg_transform_applies_view_origin_scale_and_offset() {
        let path = PathBuilder::new()
            .move_to(Vec2::new(10.0, 20.0))
            .line_to(Vec2::new(12.0, 23.0))
            .build();
        let transformed = transform_svg_path(
            &path,
            Vec2::new(10.0, 20.0),
            Vec2::new(2.0, 3.0),
            Vec2::new(5.0, 7.0),
        );

        assert_eq!(
            transformed.commands(),
            &[
                PathCommand::MoveTo(Vec2::new(5.0, 7.0)),
                PathCommand::LineTo(Vec2::new(9.0, 16.0)),
            ]
        );
    }
}
