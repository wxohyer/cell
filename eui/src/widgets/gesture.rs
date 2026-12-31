//! 共享的指针点击连击与拖动启动阈值判定，避免各控件各自硬编码时间与距离规则。

use math::Vec2;
use web_time::{Duration, Instant};

/// 双击／三击连击最大时间间隔（毫秒）。
pub(crate) const MULTI_CLICK_INTERVAL: Duration = Duration::from_millis(450);

/// 连续点击被识别为双击／三击的最大位移（逻辑像素）。
pub(crate) const MULTI_CLICK_DISTANCE: f32 = 6.0;

/// 区分点击与拖动启动的默认移动阈值（逻辑像素）。
pub(crate) const DRAG_THRESHOLD: f32 = 4.0;

/// 判断两点距离是否在给定阈值内；非有限坐标一律返回 `false`。
pub(crate) fn within_distance(a: Vec2, b: Vec2, max_distance: f32) -> bool {
    let delta = a - b;
    let max_sq = max_distance * max_distance;
    delta.x.is_finite()
        && delta.y.is_finite()
        && max_sq.is_finite()
        && delta.x * delta.x + delta.y * delta.y <= max_sq
}

/// 判断两点是否仍在默认点击抖动阈值（[`DRAG_THRESHOLD`]）内。
pub(crate) fn within_click_distance(a: Vec2, b: Vec2) -> bool {
    within_distance(a, b, DRAG_THRESHOLD)
}

/// 记录同一控件上的连续主按键点击，用于统一识别双击与三击。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct MultiClickTracker {
    last_at: Option<Instant>,
    last_pos: Vec2,
    count: u8,
}

impl MultiClickTracker {
    /// 重置连击历史（例如失焦、取消、禁用或完成一次双击重置后）。
    pub(crate) fn reset(&mut self) {
        self.last_at = None;
        self.last_pos = Vec2::ZERO;
        self.count = 0;
    }

    /// 按给定时间与坐标记录一次点击，返回 `1..=max_count` 范围内的连击次数。
    pub(crate) fn register_at(&mut self, now: Instant, position: Vec2, max_count: u8) -> u8 {
        let max_count = max_count.max(1);
        let continues = self.last_at.is_some_and(|prev| {
            now.saturating_duration_since(prev) <= MULTI_CLICK_INTERVAL
                && within_distance(position, self.last_pos, MULTI_CLICK_DISTANCE)
        });
        let count = if continues {
            (self.count % max_count) + 1
        } else {
            1
        };
        self.last_at = Some(now);
        self.last_pos = position;
        self.count = count;
        count
    }

    /// 使用当前单调时钟记录一次点击并返回连击次数。
    pub(crate) fn register(&mut self, position: Vec2, max_count: u8) -> u8 {
        self.register_at(Instant::now(), position, max_count)
    }

    /// 识别一次双击并在命中时重置连击历史，避免第三次点击误触再次双击。
    pub(crate) fn register_double_click(&mut self, position: Vec2) -> bool {
        if self.register(position, 2) == 2 {
            self.reset();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_distance_handles_boundaries_and_non_finite_coords() {
        assert!(within_click_distance(Vec2::ZERO, Vec2::new(DRAG_THRESHOLD, 0.)));
        assert!(!within_click_distance(
            Vec2::ZERO,
            Vec2::new(DRAG_THRESHOLD + 0.01, 0.)
        ));
        assert!(!within_distance(
            Vec2::ZERO,
            Vec2::new(f32::NAN, 0.),
            MULTI_CLICK_DISTANCE
        ));
        assert!(!within_distance(
            Vec2::new(f32::INFINITY, 0.),
            Vec2::ZERO,
            MULTI_CLICK_DISTANCE
        ));
    }

    #[test]
    fn multi_click_tracker_respects_interval_distance_wrap_and_reset() {
        let mut tracker = MultiClickTracker::default();
        let t0 = Instant::now();
        assert_eq!(tracker.register_at(t0, Vec2::new(10., 10.), 3), 1);
        assert_eq!(
            tracker.register_at(t0 + Duration::from_millis(200), Vec2::new(13., 10.), 3),
            2
        );
        assert_eq!(
            tracker.register_at(t0 + Duration::from_millis(400), Vec2::new(13., 14.), 3),
            3
        );
        // Fourth click within window wraps back to 1.
        assert_eq!(
            tracker.register_at(t0 + Duration::from_millis(500), Vec2::new(13., 14.), 3),
            1
        );
        // Beyond interval restarts at 1.
        assert_eq!(
            tracker.register_at(
                t0 + Duration::from_millis(500) + MULTI_CLICK_INTERVAL + Duration::from_millis(1),
                Vec2::new(13., 14.),
                3
            ),
            1
        );
        // Beyond distance restarts at 1.
        let t1 = t0 + Duration::from_millis(1500);
        assert_eq!(tracker.register_at(t1, Vec2::new(10., 10.), 3), 1);
        assert_eq!(
            tracker.register_at(
                t1 + Duration::from_millis(50),
                Vec2::new(10. + MULTI_CLICK_DISTANCE + 0.5, 10.),
                3
            ),
            1
        );
        // Reset clears prior history.
        tracker.reset();
        assert_eq!(
            tracker.register_at(
                t1 + Duration::from_millis(80),
                Vec2::new(10. + MULTI_CLICK_DISTANCE + 0.5, 10.),
                3
            ),
            1
        );
    }

    #[test]
    fn double_click_resets_after_firing_so_third_click_starts_fresh() {
        let mut tracker = MultiClickTracker::default();
        assert!(!tracker.register_double_click(Vec2::new(20., 20.)));
        assert!(tracker.register_double_click(Vec2::new(22., 20.)));
        assert!(!tracker.register_double_click(Vec2::new(22., 20.)));
    }
}
