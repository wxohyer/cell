pub mod traits;
pub mod key;
pub mod curve;
pub mod easing;

pub use traits::{Lerp, NowDuration};
pub use key::{Key, KeyBezier};
pub use curve::{AnimationCurve, LinearCurve, CubicBezierCurve, CurveSample};
pub use easing::Easing;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bezier_basic() {
        let c = CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0));
        let v = c.sample(0.5);
        assert!(v >= 0.0 && v <= 1.0);
    }
}
