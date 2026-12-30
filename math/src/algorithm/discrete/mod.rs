//! 曲线离散化与采样相关的工具函数。
//!
//! 这些函数以清晰易懂为主，方便在调试或原型阶段快速得到曲线采样。
//! 如果需要更高的性能或自适应精度，可在上层实现更复杂的策略。

use crate::core::{Point2, Point3, Vec2};
use crate::shape2d::Rect;

/// 使用最大分段长度对折线进行等距采样。
///
/// # 参数
/// - `points`: 输入折线的顶点序列。
/// - `max_segment_length`: 输出折线中允许的最大段长。
///
/// # 返回
/// 返回新的采样点集合，其中相邻点之间的距离不会超过给定的最大段长。
pub fn sample_polyline(points: &[Point2], max_segment_length: f32) -> Vec<Point2> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::new();
    result.push(points[0]);
    if points.len() == 1 {
        return result;
    }
    let max_segment_length = max_segment_length.max(1.0e-6);
    for window in points.windows(2) {
        let start = window[0];
        let end = window[1];
        let delta = end - start;
        let length = delta.length();
        let steps = (length / max_segment_length).ceil().max(1.0) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            result.push(start + delta * t);
        }
    }
    result
}

/// 使用 De Casteljau 算法对二维贝塞尔曲线进行稳健求值。
pub fn de_casteljau_2d(points: &[Point2], t: f32) -> Point2 {
    if points.is_empty() {
        return Point2::ORIGIN;
    }
    let mut temp = points.to_vec();
    let mut n = temp.len();
    while n > 1 {
        for i in 0..(n - 1) {
            temp[i] = temp[i] + (temp[i + 1] - temp[i]) * t;
        }
        n -= 1;
    }
    temp[0]
}

/// 使用 De Casteljau 算法对三维贝塞尔曲线进行稳健求值。
pub fn de_casteljau_3d(points: &[Point3], t: f32) -> Point3 {
    if points.is_empty() {
        return Point3::ORIGIN;
    }
    let mut temp = points.to_vec();
    let mut n = temp.len();
    while n > 1 {
        for i in 0..(n - 1) {
            temp[i] = temp[i] + (temp[i + 1] - temp[i]) * t;
        }
        n -= 1;
    }
    temp[0]
}

/// 在参数 `t` 处使用 De Casteljau 算法将二维三次贝塞尔曲线一分为二。
#[inline]
pub fn split_cubic_bezier_2d(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    t: f32,
) -> ([Point2; 4], [Point2; 4]) {
    let lerp = |a: Point2, b: Point2| a + (b - a) * t;
    let q0 = lerp(p0, p1);
    let q1 = lerp(p1, p2);
    let q2 = lerp(p2, p3);
    let r0 = lerp(q0, q1);
    let r1 = lerp(q1, q2);
    let s = lerp(r0, r1);
    ([p0, q0, r0, s], [s, r1, q2, p3])
}

/// 计算二维三次贝塞尔曲线控制点到弦 `p0 -> p3` 的最大距离平方（用于平坦度判定）。
///
/// 当弦长近似为零（`chord_len_sq <= 1e-6`）时，退化为控制点到 `p0` 的最大距离平方，
/// 避免零除或漏判闭环/回折曲线。
#[inline]
pub fn cubic_bezier_flatness_sq(p0: Point2, p1: Point2, p2: Point2, p3: Point2) -> f32 {
    let chord = p3 - p0;
    let chord_len_sq = chord.length_squared();
    if chord_len_sq <= 1.0e-6 {
        let d1 = (p1 - p0).length_squared();
        let d2 = (p2 - p0).length_squared();
        return d1.max(d2);
    }
    let inv_len_sq = 1.0 / chord_len_sq;
    let v1 = p1 - p0;
    let v2 = p2 - p0;
    let cross1 = chord.x * v1.y - chord.y * v1.x;
    let cross2 = chord.x * v2.y - chord.y * v2.x;
    let d1_sq = (cross1 * cross1) * inv_len_sq;
    let d2_sq = (cross2 * cross2) * inv_len_sq;
    d1_sq.max(d2_sq)
}

/// 计算二维三次贝塞尔曲线控制点凸包的保守 AABB。
#[inline]
pub fn cubic_bezier_aabb_2d(p0: Point2, p1: Point2, p2: Point2, p3: Point2) -> Rect {
    let min_x = p0.x.min(p1.x).min(p2.x).min(p3.x);
    let min_y = p0.y.min(p1.y).min(p2.y).min(p3.y);
    let max_x = p0.x.max(p1.x).max(p2.x).max(p3.x);
    let max_y = p0.y.max(p1.y).max(p2.y).max(p3.y);
    Rect::from_min_max(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
}

/// 线段的紧凑旋转包围盒（OBB），用于胶囊连线片元包围与粗剔除。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentObb2D {
    pub center: Point2,
    /// 单位切线方向（零长线段退化为 `(1, 0)`）。
    pub dir: Vec2,
    /// 沿切线方向的半长（包含端点半宽余量）。
    pub half_length: f32,
    /// 沿法线方向的半宽。
    pub half_width: f32,
}

impl SegmentObb2D {
    /// 返回 OBB 的四个顶点（顺时针/逆时针包围矩形）。
    #[inline]
    pub fn corners(&self) -> [Point2; 4] {
        let normal = Vec2::new(-self.dir.y, self.dir.x);
        let dx = self.dir * self.half_length;
        let dy = normal * self.half_width;
        [
            self.center - dx - dy,
            self.center + dx - dy,
            self.center + dx + dy,
            self.center - dx + dy,
        ]
    }

    /// 返回该 OBB 在轴对齐空间中的外接 AABB。
    #[inline]
    pub fn aabb(&self) -> Rect {
        let abs_dx = self.dir.x.abs() * self.half_length + self.dir.y.abs() * self.half_width;
        let abs_dy = self.dir.y.abs() * self.half_length + self.dir.x.abs() * self.half_width;
        Rect::from_min_max(
            Vec2::new(self.center.x - abs_dx, self.center.y - abs_dy),
            Vec2::new(self.center.x + abs_dx, self.center.y + abs_dy),
        )
    }
}

/// 根据端点 `[a, b]` 与胶囊半宽构造紧凑旋转 OBB（含 `baba > 1e-6` 防零保护）。
#[inline]
pub fn compute_segment_obb_2d(a: Point2, b: Point2, half_width: f32) -> SegmentObb2D {
    let hw = half_width.max(0.0);
    let delta = b - a;
    let len_sq = delta.length_squared();
    let center = Point2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
    if len_sq <= 1.0e-6 {
        return SegmentObb2D {
            center,
            dir: Vec2::new(1.0, 0.0),
            half_length: hw,
            half_width: hw,
        };
    }
    let len = len_sq.sqrt();
    SegmentObb2D {
        center,
        dir: delta * (1.0 / len),
        half_length: len * 0.5 + hw,
        half_width: hw,
    }
}

/// 计算点 `p` 到线段 `[a, b]` 的最近距离平方及投影参数 `t ∈ [0, 1]`（带 `baba > 1e-6` 防零保护）。
#[inline]
pub fn point_to_segment_distance_sq(p: Point2, a: Point2, b: Point2) -> (f32, f32) {
    let pa = p - a;
    let ba = b - a;
    let baba = ba.length_squared();
    if baba <= 1.0e-6 {
        return (pa.length_squared(), 0.0);
    }
    let t = (pa.dot(ba) / baba).clamp(0.0, 1.0);
    let diff = pa - ba * t;
    (diff.length_squared(), t)
}

/// 自适应细分生成的曲线采样点，附带归一化累加弧长 `arc_u ∈ [0.0, 1.0]`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdaptiveCurvePoint {
    pub pos: Point2,
    pub arc_u: f32,
}

/// 使用 De Casteljau 平坦度递归自适应细分二维三次贝塞尔曲线，并计算归一化累加弧长 `[0, 1]`。
pub fn subdivide_cubic_bezier_adaptive(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    flatness_tol: f32,
    max_depth: u8,
) -> Vec<AdaptiveCurvePoint> {
    let tol = flatness_tol.max(1.0e-3);
    let tol_sq = tol * tol;
    let max_depth = max_depth.min(10);

    let mut positions = Vec::with_capacity(16);
    positions.push(p0);

    fn recurse(
        c: [Point2; 4],
        tol_sq: f32,
        depth: u8,
        max_depth: u8,
        out: &mut Vec<Point2>,
    ) {
        if depth >= max_depth || cubic_bezier_flatness_sq(c[0], c[1], c[2], c[3]) <= tol_sq {
            out.push(c[3]);
            return;
        }
        let (left, right) = split_cubic_bezier_2d(c[0], c[1], c[2], c[3], 0.5);
        recurse(left, tol_sq, depth + 1, max_depth, out);
        recurse(right, tol_sq, depth + 1, max_depth, out);
    }

    recurse([p0, p1, p2, p3], tol_sq, 0, max_depth, &mut positions);

    let mut cum_lengths = Vec::with_capacity(positions.len());
    cum_lengths.push(0.0_f32);
    let mut total_len = 0.0_f32;
    for w in positions.windows(2) {
        total_len += (w[1] - w[0]).length();
        cum_lengths.push(total_len);
    }

    let inv_total = if total_len > 1.0e-6 {
        1.0 / total_len
    } else {
        0.0
    };

    positions
        .into_iter()
        .zip(cum_lengths)
        .enumerate()
        .map(|(idx, (pos, len))| {
            let arc_u = if inv_total > 0.0 {
                (len * inv_total).clamp(0.0, 1.0)
            } else if idx == 0 {
                0.0
            } else {
                1.0
            };
            AdaptiveCurvePoint { pos, arc_u }
        })
        .collect()
}

/// 对二维贝塞尔曲线进行离散化。
///
/// `steps` 参数表示输出点的细分级别，会额外包含首尾两个端点。
pub fn sample_bezier2(control_points: &[Point2], steps: usize) -> Vec<Point2> {
    let steps = steps.max(1);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            de_casteljau_2d(control_points, t)
        })
        .collect()
}

/// 对三维贝塞尔曲线进行离散化。
///
/// 行为与 [`sample_bezier2`] 一致，只是控制点和结果都位于三维空间。
pub fn sample_bezier3(control_points: &[Point3], steps: usize) -> Vec<Point3> {
    let steps = steps.max(1);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            de_casteljau_3d(control_points, t)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_polyline_generates_points() {
        let pts = [
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
        ];
        let samples = sample_polyline(&pts, 0.25);
        assert!(samples.len() > pts.len());
        assert_eq!(*samples.first().unwrap(), pts[0]);
        assert_eq!(*samples.last().unwrap(), pts[2]);
    }

    #[test]
    fn sample_bezier_returns_requested_steps() {
        let control = [
            Point2::new(0.0, 0.0),
            Point2::new(0.5, 1.0),
            Point2::new(1.0, 0.0),
        ];
        let samples = sample_bezier2(&control, 10);
        assert_eq!(samples.len(), 11);
    }

    #[test]
    fn de_casteljau_and_split_match_midpoint() {
        let p0 = Point2::new(0.0, 0.0);
        let p1 = Point2::new(40.0, 0.0);
        let p2 = Point2::new(60.0, 100.0);
        let p3 = Point2::new(100.0, 100.0);
        let mid = de_casteljau_2d(&[p0, p1, p2, p3], 0.5);
        let (left, right) = split_cubic_bezier_2d(p0, p1, p2, p3, 0.5);
        assert!((left[3] - mid).length() < 1e-4);
        assert!((right[0] - mid).length() < 1e-4);
    }

    #[test]
    fn adaptive_subdivision_monotone_arc_length_and_flat_line_minimal() {
        // Straight line should produce just 2 points (1 segment).
        let straight = subdivide_cubic_bezier_adaptive(
            Point2::new(0.0, 0.0),
            Point2::new(33.0, 0.0),
            Point2::new(66.0, 0.0),
            Point2::new(100.0, 0.0),
            0.5,
            6,
        );
        assert_eq!(straight.len(), 2);
        assert_eq!(straight[0].arc_u, 0.0);
        assert!((straight[1].arc_u - 1.0).abs() < 1e-5);

        // Curved S-bezier subdivides adaptively with monotonic arc_u in [0, 1].
        let curved = subdivide_cubic_bezier_adaptive(
            Point2::new(0.0, 0.0),
            Point2::new(120.0, 0.0),
            Point2::new(80.0, 160.0),
            Point2::new(200.0, 160.0),
            0.5,
            6,
        );
        assert!(curved.len() > 4);
        assert_eq!(curved.first().unwrap().arc_u, 0.0);
        assert!((curved.last().unwrap().arc_u - 1.0).abs() < 1e-5);
        for w in curved.windows(2) {
            assert!(w[1].arc_u >= w[0].arc_u);
        }
    }

    #[test]
    fn segment_obb_and_distance_guard_degenerate() {
        let obb = compute_segment_obb_2d(Point2::new(10.0, 20.0), Point2::new(10.0, 20.0), 4.0);
        assert_eq!(obb.half_length, 4.0);
        assert_eq!(obb.half_width, 4.0);

        let (dist_sq, t) = point_to_segment_distance_sq(
            Point2::new(13.0, 24.0),
            Point2::new(10.0, 20.0),
            Point2::new(10.0, 20.0),
        );
        assert!((dist_sq - 25.0).abs() < 1e-4);
        assert_eq!(t, 0.0);

        let (dist_sq2, t2) = point_to_segment_distance_sq(
            Point2::new(5.0, 3.0),
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
        );
        assert!((dist_sq2 - 9.0).abs() < 1e-4);
        assert!((t2 - 0.5).abs() < 1e-4);
    }
}
