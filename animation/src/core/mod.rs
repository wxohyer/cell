pub mod curve;
pub mod easing;
pub mod key;
pub mod traits;

pub use curve::{AnimationCurve, CubicBezierCurve, CurveSample, LinearCurve};
pub use easing::Easing;
pub use key::{Key, KeyBezier};
pub use traits::{Lerp, NowDuration, clamp01};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bezier_basic() {
        let c = CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0));
        let v = c.sample(0.5);
        assert!(v >= 0.0 && v <= 1.0);
    }

    #[test]
    fn bezier_endpoint_reaches_one() {
        let c = CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0));
        let v = c.sample(1.0);
        assert!((v - 1.0).abs() < 1e-3, "endpoint value was {v}");
    }
}
