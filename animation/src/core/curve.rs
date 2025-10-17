use crate::core::clamp01;

/// Unified curve sampler returning a normalized value in [0,1] for a given t in [0,1].
pub trait AnimationCurve: Send + Sync {
    fn sample(&self, t: f32) -> f32;
}

/// Linear curve.
#[derive(Debug, Clone, Copy)]
pub struct LinearCurve;
impl AnimationCurve for LinearCurve {
    #[inline]
    fn sample(&self, t: f32) -> f32 {
        clamp01(t)
    }
}

/// A cubic-bezier easing curve in unit square, similar to CSS cubic-bezier.
#[derive(Debug, Clone, Copy)]
pub struct CubicBezierCurve {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl CubicBezierCurve {
    pub fn new(p1: (f32, f32), p2: (f32, f32)) -> Self {
        Self {
            x1: p1.0,
            y1: p1.1,
            x2: p2.0,
            y2: p2.1,
        }
    }

    #[inline]
    fn sample_curve_x(&self, t: f32) -> f32 {
        // Bezier x(t) with p0=0, p1=x1, p2=x2, p3=1
        let u = 1.0 - t;
        3.0 * u * u * t * self.x1 + 3.0 * u * t * t * self.x2 + t * t * t
    }
    #[inline]
    fn sample_curve_y(&self, t: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * t * self.y1 + 3.0 * u * t * t * self.y2 + t * t * t
    }

    #[inline]
    fn sample_curve_derivative_x(&self, t: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * self.x1 + 6.0 * u * t * (self.x2 - self.x1) + 3.0 * t * t * (1.0 - self.x2)
    }

    /// Given x in [0,1], find param t such that curve_x(t) ~= x (Newton fallback).
    fn solve_t_for_x(&self, x: f32) -> f32 {
        const EPSILON: f32 = 1e-6;
        let mut t = x;

        for _ in 0..8 {
            let x_t = self.sample_curve_x(t) - x;
            if x_t.abs() < EPSILON {
                return t.clamp(0.0, 1.0);
            }
            let derivative = self.sample_curve_derivative_x(t);
            if derivative.abs() < EPSILON {
                break;
            }
            t -= x_t / derivative;
            if !(0.0..=1.0).contains(&t) {
                break;
            }
        }

        let mut lo = 0.0f32;
        let mut hi = 1.0f32;
        t = t.clamp(0.0, 1.0);
        for _ in 0..12 {
            let x_mid = self.sample_curve_x(t);
            if (x_mid - x).abs() < EPSILON {
                return t;
            }
            if x_mid < x {
                lo = t;
            } else {
                hi = t;
            }
            t = 0.5 * (lo + hi);
        }
        t
    }
}

impl AnimationCurve for CubicBezierCurve {
    fn sample(&self, t: f32) -> f32 {
        let x = clamp01(t);
        let param = self.solve_t_for_x(x);
        self.sample_curve_y(param).clamp(0.0, 1.0)
    }
}

/// Helper wrapper for dynamic dispatch users.
pub struct CurveSample<'a> {
    pub curve: &'a dyn AnimationCurve,
}
impl<'a> CurveSample<'a> {
    #[inline]
    pub fn sample(&self, t: f32) -> f32 {
        self.curve.sample(t)
    }
}

/// Generic curve backed by a closure.
pub struct FnCurve<F>
where
    F: Fn(f32) -> f32 + Send + Sync + 'static,
{
    sampler: F,
}

impl<F> FnCurve<F>
where
    F: Fn(f32) -> f32 + Send + Sync + 'static,
{
    pub fn new(sampler: F) -> Self {
        Self { sampler }
    }
}

impl<F> AnimationCurve for FnCurve<F>
where
    F: Fn(f32) -> f32 + Send + Sync + 'static,
{
    fn sample(&self, t: f32) -> f32 {
        (self.sampler)(clamp01(t))
    }
}
