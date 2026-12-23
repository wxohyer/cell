use math::plot::{PlotPoint, SampledCurve};
use std::sync::Arc;

/// 曲线形变过渡的临界阻尼弹簧状态（0.0 -> 1.0）。
pub(super) struct CurveMorph {
    pub(super) from: Arc<SampledCurve>,
    pub(super) progress: f32,
    pub(super) velocity: f32,
    pub(super) omega: f32,
}

impl CurveMorph {
    pub(super) fn new(from: Arc<SampledCurve>, omega: f32) -> Self {
        Self {
            from,
            progress: 0.0,
            velocity: 0.0,
            omega,
        }
    }

    /// 推进一帧临界阻尼弹簧，返回是否仍在动画中。
    pub(super) fn step(&mut self, dt: f32) -> bool {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return true;
        }
        let disp = self.progress - 1.0;
        let accel = -self.omega * self.omega * disp - 2.0 * self.omega * self.velocity;
        self.velocity += accel * dt;
        self.progress = (self.progress + self.velocity * dt).clamp(0.0, 1.05);
        if (1.0 - self.progress).abs() <= 1e-3 && self.velocity.abs() <= 1e-2 {
            self.progress = 1.0;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

/// 仅保留严格落在 `[x_range[0], x_range[1]]` 内的真实采样点，不引入合成插值误差。
pub(super) fn filter_curve_to_x_range(curve: &SampledCurve, x_range: [f64; 2]) -> SampledCurve {
    let mut segments = Vec::new();
    for seg in &curve.segments {
        let mut current = Vec::new();
        for &p in seg {
            if p.x >= x_range[0] && p.x <= x_range[1] {
                current.push(p);
            } else if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            segments.push(current);
        }
    }
    SampledCurve {
        segments,
        evaluations: curve.evaluations,
        gaps: curve.gaps,
        limited: curve.limited,
    }
}

pub(super) fn is_monotonic_x(segment: &[PlotPoint]) -> bool {
    segment.windows(2).all(|pair| pair[1].x >= pair[0].x)
}

/// 在 `x` 单调分段集合中二分查找 `x` 对应的线性插值 `y` 值。
/// 同时用于 Hover 共线探针和曲线形变过渡。
pub(super) fn eval_monotonic_y(segments: &[Vec<PlotPoint>], x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    for seg in segments {
        if seg.len() < 2 || !is_monotonic_x(seg) {
            continue;
        }
        let first = seg[0];
        let last = *seg.last().unwrap();
        if x < first.x || x > last.x {
            continue;
        }
        let idx = seg.partition_point(|p| p.x < x);
        if idx == 0 {
            return Some(seg[0].y);
        }
        if idx >= seg.len() {
            return Some(last.y);
        }
        let a = seg[idx - 1];
        let b = seg[idx];
        let dx = b.x - a.x;
        if dx.abs() <= f64::EPSILON {
            return Some(b.y);
        }
        let t = ((x - a.x) / dx).clamp(0.0, 1.0);
        let y = a.y + (b.y - a.y) * t;
        if y.is_finite() {
            return Some(y);
        }
    }
    None
}

/// 将所有 `x` 单调分段的有效有限点合并为严格按 `x` 递增的连续查找表（含 `FunctionSampler`
/// 在视口外裁剪产生的单点极值），避免插值时因单点漏检导致锯齿回退。
fn merge_monotonic_points(segments: &[Vec<PlotPoint>]) -> Vec<PlotPoint> {
    let mut pts: Vec<PlotPoint> = segments
        .iter()
        .flatten()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if pts.len() < 2 {
        return pts;
    }
    pts.sort_by(|a, b| a.x.total_cmp(&b.x));
    pts.dedup_by(|b, a| (b.x - a.x).abs() <= f64::EPSILON);
    pts
}

fn eval_sorted_y(pts: &[PlotPoint], x: f64, max_gap: f64) -> Option<f64> {
    if pts.len() < 2 || !x.is_finite() {
        return None;
    }
    if x < pts[0].x || x > pts.last().unwrap().x {
        return None;
    }
    let idx = pts.partition_point(|p| p.x < x);
    if idx == 0 {
        return Some(pts[0].y);
    }
    if idx >= pts.len() {
        return Some(pts.last().unwrap().y);
    }
    let a = pts[idx - 1];
    let b = pts[idx];
    let dx = b.x - a.x;
    if dx > max_gap {
        return None;
    }
    if dx.abs() <= f64::EPSILON {
        return Some(b.y);
    }
    let t = ((x - a.x) / dx).clamp(0.0, 1.0);
    let y = a.y + (b.y - a.y) * t;
    y.is_finite().then_some(y)
}

/// 把 `from` 与 `to` 两条曲线按进度 `t` (0..=1) 平滑形变插值。
/// - 对 `x` 单调函数曲线按同 `x` 坐标在合并后的连续样本表上插值 `y`，避免视口外裁剪
///   导致的单点缺失回退锯齿，并在大跳变（如渐近线）处避免飞线；
/// - 对参数曲线 / 折线在段数相同时按归一化索引插值 `(x, y)`。
pub(super) fn interpolate_curve(
    from: &SampledCurve,
    to: &SampledCurve,
    t: f32,
    y_span: f64,
) -> SampledCurve {
    let t = (t as f64).clamp(0.0, 1.0);
    if t >= 1.0 || from.segments.is_empty() {
        return to.clone();
    }
    if t <= 0.0 {
        return from.clone();
    }
    let to_monotonic = !to.segments.is_empty()
        && to
            .segments
            .iter()
            .all(|seg| seg.len() < 2 || is_monotonic_x(seg));
    let from_monotonic = !from.segments.is_empty()
        && from
            .segments
            .iter()
            .all(|seg| seg.len() < 2 || is_monotonic_x(seg));

    // 限制单点最大插值跨度，防止渐近线切换时出现巨幅垂直拉扯。
    let max_jump = (y_span.abs() * 6.0).max(1e-6);

    let mut segments = Vec::with_capacity(to.segments.len());
    if to_monotonic && from_monotonic {
        let from_pts = merge_monotonic_points(&from.segments);
        if from_pts.len() < 2 {
            return to.clone();
        }
        let span_x = (from_pts.last().unwrap().x - from_pts[0].x).abs();
        let max_gap = if from_pts.len() >= 8 {
            (span_x * 0.2).max(1e-3)
        } else {
            f64::INFINITY
        };
        for seg in &to.segments {
            let mut out = Vec::with_capacity(seg.len());
            let mut all_covered = true;
            for &p in seg {
                match eval_sorted_y(&from_pts, p.x, max_gap) {
                    Some(y0) if (p.y - y0).abs() <= max_jump => {
                        let y = y0 + (p.y - y0) * t;
                        if y.is_finite() {
                            out.push(PlotPoint::new(p.x, y));
                        }
                    }
                    _ => {
                        all_covered = false;
                        break;
                    }
                }
            }
            // 若该段在 from 中存在定义域缺失或跨渐近线跳变，整段直接使用目标曲线，
            // 绝不在同一折线段内混用 from/to 顶点造成锯齿。
            if all_covered && !out.is_empty() {
                segments.push(out);
            } else {
                segments.push(seg.clone());
            }
        }
    } else if from.segments.len() == to.segments.len() {
        for (seg_a, seg_b) in from.segments.iter().zip(to.segments.iter()) {
            if seg_a.is_empty() || seg_b.is_empty() {
                segments.push(seg_b.clone());
                continue;
            }
            let n = seg_b.len();
            let mut out = Vec::with_capacity(n);
            for (i, &pb) in seg_b.iter().enumerate() {
                let u = if n > 1 {
                    i as f64 / (n - 1) as f64
                } else {
                    0.0
                };
                let pa = sample_by_param(seg_a, u);
                out.push(PlotPoint::new(
                    pa.x + (pb.x - pa.x) * t,
                    pa.y + (pb.y - pa.y) * t,
                ));
            }
            segments.push(out);
        }
    } else {
        return to.clone();
    }

    SampledCurve {
        segments,
        evaluations: to.evaluations,
        gaps: to.gaps,
        limited: to.limited,
    }
}

fn sample_by_param(seg: &[PlotPoint], u: f64) -> PlotPoint {
    if seg.len() <= 1 {
        return seg[0];
    }
    let pos = u.clamp(0.0, 1.0) * (seg.len() - 1) as f64;
    let i0 = (pos.floor() as usize).min(seg.len() - 1);
    let i1 = (i0 + 1).min(seg.len() - 1);
    let f = pos - i0 as f64;
    let a = seg[i0];
    let b = seg[i1];
    PlotPoint::new(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_eval_interpolates_accurately() {
        let segs = vec![vec![
            PlotPoint::new(0.0, 0.0),
            PlotPoint::new(2.0, 4.0),
            PlotPoint::new(4.0, 0.0),
        ]];
        assert!((eval_monotonic_y(&segs, 1.0).unwrap() - 2.0).abs() < 1e-12);
        assert!((eval_monotonic_y(&segs, 3.0).unwrap() - 2.0).abs() < 1e-12);
        assert!(eval_monotonic_y(&segs, -0.5).is_none());
        assert!(eval_monotonic_y(&segs, 4.5).is_none());
    }

    #[test]
    fn curve_morph_interpolates_monotonic_functions_smoothly() {
        let from = SampledCurve {
            segments: vec![vec![
                PlotPoint::new(-2.0, 0.0),
                PlotPoint::new(0.0, 0.0),
                PlotPoint::new(2.0, 0.0),
            ]],
            ..Default::default()
        };
        let to = SampledCurve {
            segments: vec![vec![
                PlotPoint::new(-2.0, 4.0),
                PlotPoint::new(0.0, 0.0),
                PlotPoint::new(2.0, 4.0),
            ]],
            ..Default::default()
        };
        let mid = interpolate_curve(&from, &to, 0.5, 10.0);
        assert_eq!(mid.segments.len(), 1);
        assert!((mid.segments[0][0].y - 2.0).abs() < 1e-9);
        assert!((mid.segments[0][1].y - 0.0).abs() < 1e-9);
        assert!((mid.segments[0][2].y - 2.0).abs() < 1e-9);
    }

    #[test]
    fn filter_curve_preserves_exact_points_in_range() {
        let full = SampledCurve {
            segments: vec![vec![
                PlotPoint::new(-5.0, 25.0),
                PlotPoint::new(-2.0, 4.0),
                PlotPoint::new(0.0, 0.0),
                PlotPoint::new(2.0, 4.0),
                PlotPoint::new(5.0, 25.0),
            ]],
            ..Default::default()
        };
        let clipped = filter_curve_to_x_range(&full, [-2.0, 2.0]);
        assert_eq!(clipped.segments.len(), 1);
        assert_eq!(clipped.segments[0].len(), 3);
        assert_eq!(clipped.segments[0][0], PlotPoint::new(-2.0, 4.0));
        assert_eq!(clipped.segments[0][2], PlotPoint::new(2.0, 4.0));
    }
}
