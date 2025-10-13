//! 曲线离散化与采样相关的工具函数。
//!
//! 这些函数以清晰易懂为主，方便在调试或原型阶段快速得到曲线采样。
//! 如果需要更高的性能或自适应精度，可在上层实现更复杂的策略。

use crate::core::{Point2, Point3};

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

fn de_casteljau_2d(points: &[Point2], t: f32) -> Point2 {
    // 使用 De Casteljau 算法对贝塞尔曲线进行稳健插值。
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

fn de_casteljau_3d(points: &[Point3], t: f32) -> Point3 {
    // 三维版本的 De Casteljau 算法。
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
}
