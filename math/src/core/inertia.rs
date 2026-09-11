use super::Vec2;

/// A small, frame-rate independent velocity integrator for direct-manipulation canvases.
///
/// `push` receives the latest pointer/trackpad displacement and `advance` returns the
/// displacement to apply for the next frame. Exponential decay avoids a frame-rate dependent
/// tail while keeping the release motion soft on both 60 Hz and ProMotion displays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanInertia {
    velocity: Vec2,
}

impl PanInertia {
    const HALF_LIFE_SECONDS: f32 = 0.14;
    const MAX_SPEED: f32 = 8_000.0;
    const STOP_SPEED: f32 = 0.5;

    pub fn velocity(self) -> Vec2 {
        self.velocity
    }

    pub fn is_active(self) -> bool {
        self.velocity.length_squared() > Self::STOP_SPEED * Self::STOP_SPEED
    }

    pub fn cancel(&mut self) {
        self.velocity = Vec2::ZERO;
    }

    /// Adds a measured displacement. Invalid or zero-length time steps are ignored so tests and
    /// deterministic hosts can still apply the direct displacement without creating infinity.
    pub fn push(&mut self, delta: Vec2, dt_seconds: f32) {
        if !delta.x.is_finite()
            || !delta.y.is_finite()
            || !dt_seconds.is_finite()
            || dt_seconds <= 0.0
        {
            return;
        }
        let sample = (delta / dt_seconds).clamp_length(Self::MAX_SPEED);
        // Keep a little of the previous velocity so a high-frequency trackpad stream does not
        // turn into a jagged sequence of independent afterglows.
        self.velocity = (self.velocity * 0.25 + sample * 0.75).clamp_length(Self::MAX_SPEED);
    }

    /// Advances the velocity and returns the integrated displacement for this frame.
    pub fn advance(&mut self, dt_seconds: f32) -> Vec2 {
        if !dt_seconds.is_finite() || dt_seconds <= 0.0 || !self.is_active() {
            if self.velocity.length_squared() <= Self::STOP_SPEED * Self::STOP_SPEED {
                self.cancel();
            }
            return Vec2::ZERO;
        }
        let dt = dt_seconds.min(0.1);
        let decay = (-dt * std::f32::consts::LN_2 / Self::HALF_LIFE_SECONDS).exp();
        let integral = Self::HALF_LIFE_SECONDS / std::f32::consts::LN_2 * (1.0 - decay);
        let displacement = self.velocity * integral;
        self.velocity *= decay;
        if !self.is_active() {
            self.cancel();
        }
        displacement
    }
}

trait ClampLength {
    fn clamp_length(self, max: f32) -> Self;
}

impl ClampLength for Vec2 {
    fn clamp_length(self, max: f32) -> Self {
        let length = self.length();
        if length > max {
            self * (max / length)
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PanInertia;
    use crate::Vec2;

    #[test]
    fn release_has_a_soft_frame_rate_independent_tail() {
        let mut inertia = PanInertia::default();
        inertia.push(Vec2::new(120., 0.), 1. / 60.);
        let first = inertia.advance(1. / 60.);
        let second = inertia.advance(1. / 60.);
        assert!(first.x > 0.);
        assert!(second.x > 0.);
        assert!(second.x < first.x);
        assert!(inertia.is_active());
        for _ in 0..120 {
            inertia.advance(1. / 60.);
        }
        assert!(!inertia.is_active());
    }

    #[test]
    fn invalid_time_does_not_poison_the_velocity() {
        let mut inertia = PanInertia::default();
        inertia.push(Vec2::new(10., 2.), 0.);
        inertia.push(Vec2::new(10., 2.), f32::NAN);
        assert_eq!(inertia.velocity(), Vec2::ZERO);
    }
}
