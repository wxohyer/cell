use std::sync::Arc;

use super::events::AnimationEvent;
use super::target::AnimTarget;
use crate::core::{AnimationCurve, Lerp, NowDuration};

/// A single-property animation from start->end over duration with an easing curve.
pub struct Animation<T: Copy> {
    pub dur: NowDuration,
    pub start: T,
    pub end: T,
    pub curve: Arc<dyn AnimationCurve>,
    pub target: AnimTarget<T>,
    pub on_start: Option<AnimationEvent>,
    pub on_end: Option<AnimationEvent>,
    started: bool,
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
    /// Advance by dt seconds and apply to target.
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
    pub fn restart(&mut self) {
        self.dur.elapsed = 0.0;
        self.started = false;
        self.finished = false;
    }
}
