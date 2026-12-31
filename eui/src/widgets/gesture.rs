//! 共享的指针点击连击、长按与拖动启动阈值判定，避免各控件各自硬编码时间与距离规则。

use std::cell::RefCell;

use math::Vec2;
use web_time::{Duration, Instant};

/// 双击／三击连击默认最大时间间隔（毫秒）。
pub(crate) const MULTI_CLICK_INTERVAL: Duration = Duration::from_millis(450);

/// 连续点击被识别为双击／三击的默认最大位移（逻辑像素）。
pub(crate) const MULTI_CLICK_DISTANCE: f32 = 6.0;

/// 区分点击与拖动启动的默认移动阈值（逻辑像素）。
pub(crate) const DRAG_THRESHOLD: f32 = 4.0;

/// 默认长按触发延迟（秒）。
pub(crate) const LONG_PRESS_DELAY_SECS: f32 = 0.45;

/// 默认长按期间允许的指针抖动半径（逻辑像素）。
pub(crate) const LONG_PRESS_SLOP_PX: f32 = 10.0;

/// 可由宿主按系统设置注入的手势时间与距离参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GestureConfig {
    pub multi_click_interval: Duration,
    pub multi_click_distance: f32,
    pub drag_threshold: f32,
    pub long_press_delay_secs: f32,
    pub long_press_slop_px: f32,
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self {
            multi_click_interval: MULTI_CLICK_INTERVAL,
            multi_click_distance: MULTI_CLICK_DISTANCE,
            drag_threshold: DRAG_THRESHOLD,
            long_press_delay_secs: LONG_PRESS_DELAY_SECS,
            long_press_slop_px: LONG_PRESS_SLOP_PX,
        }
    }
}

impl GestureConfig {
    /// 将非有限或越界参数钳制为安全值，避免异常宿主配置导致手势失灵。
    pub fn normalized(mut self) -> Self {
        if self.multi_click_interval.is_zero() {
            self.multi_click_interval = Duration::from_millis(1);
        }
        if !self.multi_click_distance.is_finite() || self.multi_click_distance < 0.0 {
            self.multi_click_distance = MULTI_CLICK_DISTANCE;
        }
        if !self.drag_threshold.is_finite() || self.drag_threshold < 0.0 {
            self.drag_threshold = DRAG_THRESHOLD;
        }
        if !self.long_press_delay_secs.is_finite() || self.long_press_delay_secs <= 0.0 {
            self.long_press_delay_secs = LONG_PRESS_DELAY_SECS;
        }
        if !self.long_press_slop_px.is_finite() || self.long_press_slop_px < 0.0 {
            self.long_press_slop_px = LONG_PRESS_SLOP_PX;
        }
        self
    }
}

thread_local! {
    static CURRENT_GESTURE_CONFIG: RefCell<GestureConfig> = RefCell::new(GestureConfig::default());
}

/// 返回当前线程活动的手势参数配置。
pub fn current_gesture_config() -> GestureConfig {
    CURRENT_GESTURE_CONFIG.with(|slot| *slot.borrow())
}

/// 在给定作用域内临时覆盖当前线程的手势参数（panic 安全且隔离并行测试）。
pub fn with_gesture_config<R>(config: GestureConfig, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<GestureConfig>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                CURRENT_GESTURE_CONFIG.with(|slot| {
                    *slot.borrow_mut() = previous;
                });
            }
        }
    }
    let previous = CURRENT_GESTURE_CONFIG.with(|slot| slot.replace(config.normalized()));
    let _restore = Restore(Some(previous));
    f()
}

/// 判断两点距离是否在给定阈值内；非有限坐标一律返回 `false`。
pub(crate) fn within_distance(a: Vec2, b: Vec2, max_distance: f32) -> bool {
    let delta = a - b;
    let max_sq = max_distance * max_distance;
    delta.x.is_finite()
        && delta.y.is_finite()
        && max_sq.is_finite()
        && delta.x * delta.x + delta.y * delta.y <= max_sq
}

/// 判断两点是否仍在当前配置的点击抖动阈值（默认 [`DRAG_THRESHOLD`]）内。
pub(crate) fn within_click_distance(a: Vec2, b: Vec2) -> bool {
    within_distance(a, b, current_gesture_config().drag_threshold)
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
        let config = current_gesture_config();
        let max_count = max_count.max(1);
        let continues = self.last_at.is_some_and(|prev| {
            now.saturating_duration_since(prev) <= config.multi_click_interval
                && within_distance(position, self.last_pos, config.multi_click_distance)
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

/// 帧驱动的长按识别器（零系统定时器，兼容 Desktop 与 `wasm32`）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LongPressTracker {
    origin: Option<Vec2>,
    elapsed_secs: f32,
    fired: bool,
}

impl LongPressTracker {
    /// 按下时开始计时；非有限坐标会安全取消。
    pub fn begin(&mut self, position: Vec2) {
        if position.x.is_finite() && position.y.is_finite() {
            self.origin = Some(position);
            self.elapsed_secs = 0.0;
            self.fired = false;
        } else {
            self.cancel();
        }
    }

    /// 移动时检查是否超出抖动半径；超出则立即取消并返回 `false`。
    pub fn update_position(&mut self, position: Vec2) -> bool {
        let Some(origin) = self.origin else {
            return false;
        };
        if self.fired || !within_distance(origin, position, current_gesture_config().long_press_slop_px)
        {
            self.origin = None;
            return false;
        }
        true
    }

    /// 按帧推进计时，达到阈值时仅返回一次 `true`。
    pub fn advance(&mut self, delta_seconds: f32) -> bool {
        if self.origin.is_none() || self.fired || !delta_seconds.is_finite() || delta_seconds <= 0.0
        {
            return false;
        }
        self.elapsed_secs += delta_seconds;
        if self.elapsed_secs >= current_gesture_config().long_press_delay_secs {
            self.origin = None;
            self.fired = true;
            return true;
        }
        false
    }

    /// 释放、失焦、拖动启动或系统取消时终止当前长按。
    pub fn cancel(&mut self) {
        self.origin = None;
        self.elapsed_secs = 0.0;
        self.fired = false;
    }

    pub fn is_active(&self) -> bool {
        self.origin.is_some() && !self.fired
    }

    pub fn has_fired(&self) -> bool {
        self.fired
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

    #[test]
    fn long_press_fires_once_and_cancels_on_move_or_cancel() {
        let mut lp = LongPressTracker::default();
        lp.begin(Vec2::new(50., 50.));
        assert!(lp.is_active());
        assert!(!lp.advance(f32::NAN));
        assert!(!lp.advance(-0.2));
        assert!(!lp.advance(0.25));
        assert!(lp.update_position(Vec2::new(55., 50.)));
        assert!(lp.advance(0.25));
        assert!(lp.has_fired());
        assert!(!lp.is_active());
        assert!(!lp.advance(1.0));

        lp.begin(Vec2::new(50., 50.));
        assert!(!lp.update_position(Vec2::new(65., 50.)));
        assert!(!lp.is_active());
        assert!(!lp.advance(1.0));

        lp.begin(Vec2::new(10., 10.));
        lp.cancel();
        assert!(!lp.is_active());
        assert!(!lp.advance(1.0));
    }

    #[test]
    fn with_gesture_config_overrides_and_normalizes_values() {
        let custom = GestureConfig {
            multi_click_interval: Duration::ZERO,
            multi_click_distance: -3.0,
            drag_threshold: f32::NAN,
            long_press_delay_secs: 0.2,
            long_press_slop_px: 4.0,
        };
        with_gesture_config(custom, || {
            let active = current_gesture_config();
            assert_eq!(active.multi_click_interval, Duration::from_millis(1));
            assert_eq!(active.multi_click_distance, MULTI_CLICK_DISTANCE);
            assert_eq!(active.drag_threshold, DRAG_THRESHOLD);
            assert_eq!(active.long_press_delay_secs, 0.2);
            assert_eq!(active.long_press_slop_px, 4.0);
        });
        assert_eq!(current_gesture_config(), GestureConfig::default());

        with_gesture_config(
            GestureConfig {
                multi_click_interval: Duration::from_millis(100),
                multi_click_distance: 2.0,
                ..GestureConfig::default()
            },
            || {
                let mut tracker = MultiClickTracker::default();
                let t0 = Instant::now();
                assert_eq!(tracker.register_at(t0, Vec2::ZERO, 2), 1);
                assert_eq!(
                    tracker.register_at(t0 + Duration::from_millis(150), Vec2::ZERO, 2),
                    1
                );
                assert_eq!(
                    tracker.register_at(t0 + Duration::from_millis(180), Vec2::new(3.0, 0.0), 2),
                    1
                );
                assert_eq!(
                    tracker.register_at(t0 + Duration::from_millis(210), Vec2::new(4.0, 0.0), 2),
                    2
                );
            },
        );
    }
}
