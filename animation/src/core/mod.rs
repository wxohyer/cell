//! 动画基础能力：曲线、关键帧、插值与时间工具的集合。

pub mod curve;
pub mod easing;
pub mod key;
pub mod traits;

pub use curve::{AnimationCurve, CubicBezierCurve, CurveSample, FnCurve, LinearCurve};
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
        assert!((0.0..=1.0).contains(&v));
    }

    #[test]
    fn bezier_endpoint_reaches_one() {
        let c = CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0));
        let v = c.sample(1.0);
        assert!((v - 1.0).abs() < 1e-3, "endpoint value was {v}");
    }

    #[test]
    fn easing_endpoints_are_clamped() {
        use Easing::*;
        let easings = [
            Linear,
            Ease,
            EaseIn,
            EaseOut,
            EaseInOut,
            QuadIn,
            QuadOut,
            QuadInOut,
            CubicIn,
            CubicOut,
            CubicInOut,
            QuartIn,
            QuartOut,
            QuartInOut,
            QuintIn,
            QuintOut,
            QuintInOut,
            SineIn,
            SineOut,
            SineInOut,
            ExpoIn,
            ExpoOut,
            ExpoInOut,
            CircIn,
            CircOut,
            CircInOut,
            BackIn,
            BackOut,
            BackInOut,
            ElasticIn,
            ElasticOut,
            ElasticInOut,
            BounceIn,
            BounceOut,
            BounceInOut,
        ];

        for easing in easings {
            assert!(
                easing.sample(0.0).abs() < 1e-4,
                "{easing:?} did not start at 0"
            );
            assert!(
                (easing.sample(1.0) - 1.0).abs() < 1e-4,
                "{easing:?} did not end at 1"
            );
        }
    }
}
