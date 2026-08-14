use crate::core::{Easing, Lerp};

/// A small, allocation-free interpolation that can be safely retargeted while
/// it is running.
///
/// `Transition` owns its sampled value instead of writing through a callback,
/// which makes it suitable for high-frequency UI state such as hover and press
/// feedback. The host remains responsible for advancing it with frame delta
/// time.
#[derive(Clone, Copy, Debug)]
pub struct Transition<T>
where
    T: Copy,
{
    from: T,
    target: T,
    value: T,
    elapsed: f32,
    duration: f32,
    easing: Easing,
    active: bool,
}

impl<T> Transition<T>
where
    T: Copy + PartialEq,
{
    /// Creates an idle transition at `value`.
    pub fn new(value: T) -> Self {
        Self {
            from: value,
            target: value,
            value,
            elapsed: 0.0,
            duration: 0.0,
            easing: Easing::Linear,
            active: false,
        }
    }

    /// Creates a transition and immediately targets `end`.
    pub fn between(start: T, end: T, duration: f32, easing: Easing) -> Self {
        let mut transition = Self::new(start);
        transition.retarget(end, duration, easing);
        transition
    }

    pub fn value(&self) -> T {
        self.value
    }

    pub fn target(&self) -> T {
        self.target
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Returns normalized linear progress before easing is applied.
    pub fn progress(&self) -> f32 {
        if !self.active || self.duration <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.duration).clamp(0.0, 1.0)
        }
    }

    /// Starts moving toward a new target from the currently sampled value.
    /// Retargeting to the existing target preserves the current timeline.
    pub fn retarget(&mut self, target: T, duration: f32, easing: Easing) {
        if self.target == target && (self.active || self.value == target) {
            return;
        }

        self.from = self.value;
        self.target = target;
        self.elapsed = 0.0;
        self.duration = sanitize_duration(duration);
        self.easing = easing;
        self.active = self.value != target && self.duration > 0.0;

        if !self.active {
            self.value = target;
            self.from = target;
        }
    }

    /// Immediately completes at `value` and cancels any active interpolation.
    pub fn snap_to(&mut self, value: T) {
        self.from = value;
        self.target = value;
        self.value = value;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.active = false;
    }
}

impl<T> Transition<T>
where
    T: Copy + PartialEq + Lerp,
{
    /// Advances the transition and returns whether the sampled value changed.
    pub fn advance(&mut self, delta_seconds: f32) -> bool {
        if !self.active || delta_seconds <= 0.0 {
            return false;
        }

        let previous = self.value;
        if !delta_seconds.is_finite() {
            self.snap_to(self.target);
            return previous != self.value;
        }

        self.elapsed = (self.elapsed + delta_seconds).min(self.duration);
        if self.elapsed >= self.duration {
            self.value = self.target;
            self.active = false;
        } else {
            let eased = self.easing.sample(self.progress());
            self.value = T::lerp(self.from, self.target, eased);
        }
        previous != self.value
    }
}

impl<T> Default for Transition<T>
where
    T: Copy + Default + PartialEq,
{
    fn default() -> Self {
        Self::new(T::default())
    }
}

fn sanitize_duration(duration: f32) -> f32 {
    if duration.is_finite() {
        duration.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_or_invalid_duration_snaps_to_target() {
        let zero = Transition::between(0.0, 1.0, 0.0, Easing::EaseOut);
        assert_eq!(zero.value(), 1.0);
        assert!(!zero.is_active());

        let invalid = Transition::between(0.0, 1.0, f32::NAN, Easing::EaseOut);
        assert_eq!(invalid.value(), 1.0);
        assert!(!invalid.is_active());
    }

    #[test]
    fn advance_reaches_the_exact_target() {
        let mut transition = Transition::between(0.0, 1.0, 0.2, Easing::CubicOut);
        assert!(transition.advance(0.1));
        assert!(transition.value() > 0.0 && transition.value() < 1.0);
        assert!(transition.advance(0.1));
        assert_eq!(transition.value(), 1.0);
        assert_eq!(transition.progress(), 1.0);
        assert!(!transition.is_active());
    }

    #[test]
    fn retarget_continues_from_the_current_sample_without_a_jump() {
        let mut transition = Transition::between(0.0, 1.0, 1.0, Easing::Linear);
        transition.advance(0.4);
        let current = transition.value();
        assert!((current - 0.4).abs() < 1.0e-6);

        transition.retarget(0.0, 0.4, Easing::Linear);
        assert_eq!(transition.value(), current);
        transition.advance(0.2);
        assert!((transition.value() - 0.2).abs() < 1.0e-6);
        transition.advance(0.2);
        assert_eq!(transition.value(), 0.0);
    }

    #[test]
    fn retargeting_to_the_same_target_does_not_restart_progress() {
        let mut transition = Transition::between(0.0, 1.0, 1.0, Easing::Linear);
        transition.advance(0.4);
        transition.retarget(1.0, 5.0, Easing::BounceOut);
        assert!((transition.progress() - 0.4).abs() < 1.0e-6);
    }

    #[test]
    fn negative_delta_is_ignored_and_infinite_delta_finishes() {
        let mut transition = Transition::between(0.0, 1.0, 1.0, Easing::Linear);
        assert!(!transition.advance(-1.0));
        assert_eq!(transition.value(), 0.0);
        assert!(transition.advance(f32::INFINITY));
        assert_eq!(transition.value(), 1.0);
        assert!(!transition.is_active());
    }
}
