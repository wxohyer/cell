use std::sync::Arc;

use super::events::AnimationEvent;
use super::target::AnimTarget;
use crate::core::{AnimationCurve, Lerp, NowDuration};

/// 表示一个单属性的补间动画，指定起止值、持续时间与缓动曲线。
pub struct Animation<T: Copy> {
    /// 用于记录当前进度的计时器。
    pub dur: NowDuration,
    /// 动画起始值。
    pub start: T,
    /// 动画结束值。
    pub end: T,
    /// 缓动曲线，实现统一的采样接口。
    pub curve: Arc<dyn AnimationCurve>,
    /// 目标属性绑定，通过闭包与业务逻辑交互。
    pub target: AnimTarget<T>,
    /// 动画开始时触发的事件。
    pub on_start: Option<AnimationEvent>,
    /// 动画结束时触发的事件。
    pub on_end: Option<AnimationEvent>,
    /// 是否已经触发过开始事件。
    started: bool,
    /// 是否已经播放完毕。
    finished: bool,
}

impl<T: Copy> Animation<T> {
    pub fn new(
        start: T,
        end: T,
        duration: f32,
        curve: Arc<dyn AnimationCurve>,
        target: AnimTarget<T>,
    ) -> Self {
        Self {
            dur: NowDuration::new(duration),
            start,
            end,
            curve,
            target,
            on_start: None,
            on_end: None,
            started: false,
            finished: false,
        }
    }
}

impl<T: Lerp + Copy> Animation<T> {
    /// 推进动画 `dt` 秒并写入目标属性，同时派发事件。
    pub fn update(&mut self, dt: f32, mut event_sink: impl FnMut(AnimationEvent)) {
        if !self.started {
            self.started = true;
            if let Some(e) = self.on_start.clone() {
                event_sink(e);
            }
        }
        if self.finished {
            return;
        }

        self.dur.advance(dt);
        let t = self.dur.ratio();
        let eased = self.curve.sample(t);
        let v = T::lerp(self.start, self.end, eased);
        (self.target.setter)(v);

        if self.dur.is_finished() && !self.finished {
            self.finished = true;
            if let Some(e) = self.on_end.clone() {
                event_sink(e);
            }
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }
    /// 将动画复位，常用于循环播放的场景。
    pub fn restart(&mut self) {
        self.dur.elapsed = 0.0;
        self.started = false;
        self.finished = false;
    }
}
