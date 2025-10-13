//! 多边形偏移（缓冲）算法。

use crate::core::{Point2, Polygon2d, Vec2};

use super::geometry::{cross, outward_normal};

/// 偏移时的连接方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffsetJoin {
    /// 直角连接。
    Square,
    /// 圆角连接。
    Round,
    /// 斜接连接。
    Miter,
}

/// 偏移选项，用于控制多边形偏移的细节。
#[derive(Clone, Copy, Debug)]
pub struct OffsetOptions {
    /// 偏移时的连接方式。
    pub join_type: OffsetJoin,
    /// 偏移时的斜接限制，仅在 [`OffsetJoin::Miter`] 下生效。
    pub miter_limit: f32,
    /// 圆角采样段数，值越大越平滑。
    pub arc_segments: u32,
}

impl Default for OffsetOptions {
    fn default() -> Self {
        Self {
            join_type: OffsetJoin::Round,
            miter_limit: 2.0,
            arc_segments: 8,
        }
    }
}

/// 对单个多边形执行偏移，返回偏移结果。
pub fn offset_single_polygon(
    polygon: &Polygon2d,
    distance: f32,
    options: OffsetOptions,
) -> Polygon2d {
    let n = polygon.len();
    if n < 3 {
        return polygon.clone();
    }
    let mut result = Vec::new();
    // 根据方向决定外法线的指向。
    let orientation = if polygon.is_clockwise() { -1.0 } else { 1.0 };
    let mut last_point: Option<Point2> = None;
    for i in 0..n {
        let prev = polygon.vertices()[(i + n - 1) % n];
        let curr = polygon.vertices()[i];
        let next = polygon.vertices()[(i + 1) % n];
        let prev_edge = curr - prev;
        let next_edge = next - curr;
        // 通过外法线构造两条平移边，再求交得到偏移后的顶点。
        let prev_normal = outward_normal(prev_edge, orientation);
        let next_normal = outward_normal(next_edge, orientation);
        let prev_shift_start = prev + prev_normal * distance;
        let prev_shift_end = curr + prev_normal * distance;
        let next_shift_start = curr + next_normal * distance;
        let next_shift_end = next + next_normal * distance;
        let intersection = line_intersection(
            prev_shift_start,
            prev_shift_end - prev_shift_start,
            next_shift_start,
            next_shift_end - next_shift_start,
        )
        .unwrap_or(curr + prev_normal * distance);
        if let Some(last) = last_point {
            if (last.x - intersection.x).abs() < 1.0e-4 && (last.y - intersection.y).abs() < 1.0e-4
            {
                continue;
            }
        }
        match options.join_type {
            OffsetJoin::Round => {
                // 圆角通过在两条法线之间均匀插入若干点来近似。
                append_round_join(
                    &mut result,
                    curr,
                    prev_normal,
                    next_normal,
                    distance,
                    orientation,
                    options.arc_segments,
                );
                result.push(intersection);
            }
            OffsetJoin::Square => {
                result.push(intersection);
            }
            OffsetJoin::Miter => {
                // 斜接需要限制最远点与原顶点的距离，避免生成极长尖角。
                let max_len = distance.abs() * options.miter_limit.max(1.0);
                if (intersection - curr).length() > max_len {
                    let direction = (intersection - curr).normalize_or_zero();
                    result.push(curr + direction * max_len);
                } else {
                    result.push(intersection);
                }
            }
        }
        last_point = result.last().copied();
    }
    Polygon2d::new(result)
}

fn append_round_join(
    output: &mut Vec<Point2>,
    center: Point2,
    prev_normal: Vec2,
    next_normal: Vec2,
    distance: f32,
    orientation: f32,
    arc_segments: u32,
) {
    if distance.abs() <= f32::EPSILON {
        return;
    }
    let steps = arc_segments.max(1);
    let start_angle = prev_normal.y.atan2(prev_normal.x);
    let mut end_angle = next_normal.y.atan2(next_normal.x);
    if orientation > 0.0 && end_angle < start_angle {
        end_angle += std::f32::consts::TAU;
    } else if orientation < 0.0 && end_angle > start_angle {
        end_angle -= std::f32::consts::TAU;
    }
    let step_angle = (end_angle - start_angle) / steps as f32;
    for i in 1..steps {
        let angle = start_angle + step_angle * i as f32;
        let dir = Vec2::new(angle.cos(), angle.sin());
        output.push(center + dir * distance);
    }
}

fn line_intersection(p0: Point2, dir0: Vec2, p1: Point2, dir1: Vec2) -> Option<Point2> {
    let denom = cross(dir0, dir1);
    if denom.abs() <= 1.0e-6 {
        return None;
    }
    let diff = p1 - p0;
    let t = cross(diff, dir1) / denom;
    Some(p0 + dir0 * t)
}
