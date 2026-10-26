//! 受控目标值的纯展示动画；作者值始终保存在 ProgressBar 中。

use crate::motion::{MotionTheme, SelectionPositionMotion};

/// 插值和活动高光状态，不产生输入事件，不拥有宿主目标值。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ProgressMotion {
    value: SelectionPositionMotion,
    initialized: bool,
    reduced: bool,
    pub(super) phase: f32,
}

impl ProgressMotion {
    /// 初始赋值立即到达目标，后续变化留给共享时序插值。
    pub(super) fn retarget(&mut self, target: f32, animate: bool) {
        if !self.initialized || !animate || self.reduced {
            self.value.snap_to(target);
        }
    }

    /// 返回纯展示比例。
    pub(super) fn value(&self) -> f32 {
        self.value.value()
    }

    /// 推进有界时间步；初次展示和减少动效时直接完成，返回是否需要重绘。
    pub(super) fn advance(
        &mut self,
        target: f32,
        active: bool,
        animate: bool,
        seconds: f32,
        theme: MotionTheme,
    ) -> bool {
        let before = (self.value(), self.phase, self.reduced);
        self.reduced = !theme.enabled || theme.reduced_motion;
        let dt = if seconds.is_finite() {
            seconds.clamp(0.0, 0.1)
        } else {
            0.0
        };
        if !self.initialized || !animate || self.reduced {
            self.value.snap_to(target);
            self.initialized = true;
        } else {
            self.value.update(target, dt, theme);
        }
        if active && animate && !self.reduced && dt > 0.0 {
            self.phase = (self.phase + dt / 2.4).rem_euclid(1.0);
        }
        before != (self.value(), self.phase, self.reduced)
    }

    /// 换肤时立即遵守减少动效设置。
    pub(super) fn apply_theme(&mut self, target: f32, theme: MotionTheme) -> bool {
        let before = (self.value(), self.reduced);
        self.reduced = !theme.enabled || theme.reduced_motion;
        if self.reduced {
            self.value.snap_to(target);
        }
        before != (self.value(), self.reduced)
    }

    /// 目标不匹配也请求下一帧，覆盖宿主在上一帧摘要之后写值的情况。
    pub(super) fn needs_frame(&self, target: f32, active: bool, animate: bool) -> bool {
        animate && !self.reduced && (active || self.value.is_active() || self.value() != target)
    }
}
