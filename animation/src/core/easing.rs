use std::f32::consts::PI;
use std::sync::Arc;

use crate::core::{AnimationCurve, CubicBezierCurve, FnCurve, LinearCurve, clamp01};

/// A rich set of easing presets inspired by common tween libraries.
#[derive(Debug, Clone, Copy)]
pub enum Easing {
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
    /// Custom cubic-bezier defined by control points (x1, y1, x2, y2).
    Custom(f32, f32, f32, f32),
}

impl Easing {
    /// Optional cubic-bezier control points when the easing is representable as such.
    pub fn control_points(self) -> Option<(f32, f32, f32, f32)> {
        use Easing::*;
        match self {
            Linear => Some((0.0, 0.0, 1.0, 1.0)),
            Ease => Some((0.25, 0.1, 0.25, 1.0)),
            EaseIn => Some((0.42, 0.0, 1.0, 1.0)),
            EaseOut => Some((0.0, 0.0, 0.58, 1.0)),
            EaseInOut => Some((0.42, 0.0, 0.58, 1.0)),
            Custom(x1, y1, x2, y2) => Some((x1, y1, x2, y2)),
            _ => None,
        }
    }

    /// Sample the easing curve at `t` in [0,1].
    pub fn sample(self, t: f32) -> f32 {
        use Easing::*;
        let t = clamp01(t);
        match self {
            Linear => t,
            Ease => CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0)).sample(t),
            EaseIn => CubicBezierCurve::new((0.42, 0.0), (1.0, 1.0)).sample(t),
            EaseOut => CubicBezierCurve::new((0.0, 0.0), (0.58, 1.0)).sample(t),
            EaseInOut => CubicBezierCurve::new((0.42, 0.0), (0.58, 1.0)).sample(t),
            Custom(x1, y1, x2, y2) => CubicBezierCurve::new((x1, y1), (x2, y2)).sample(t),

            QuadIn => t * t,
            QuadOut => 1.0 - (1.0 - t) * (1.0 - t),
            QuadInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            CubicIn => t * t * t,
            CubicOut => 1.0 - (1.0 - t).powi(3),
            CubicInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            QuartIn => t.powi(4),
            QuartOut => 1.0 - (1.0 - t).powi(4),
            QuartInOut => {
                if t < 0.5 {
                    8.0 * t.powi(4)
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(4) / 2.0
                }
            }
            QuintIn => t.powi(5),
            QuintOut => 1.0 - (1.0 - t).powi(5),
            QuintInOut => {
                if t < 0.5 {
                    16.0 * t.powi(5)
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(5) / 2.0
                }
            }
            SineIn => 1.0 - (t * PI / 2.0).cos(),
            SineOut => (t * PI / 2.0).sin(),
            SineInOut => -(PI * t).cos() / 2.0 + 0.5,
            ExpoIn => {
                if t == 0.0 {
                    0.0
                } else {
                    (2.0f32).powf(10.0 * (t - 1.0))
                }
            }
            ExpoOut => {
                if t == 1.0 {
                    1.0
                } else {
                    1.0 - (2.0f32).powf(-10.0 * t)
                }
            }
            ExpoInOut => {
                if t == 0.0 {
                    0.0
                } else if t == 1.0 {
                    1.0
                } else if t < 0.5 {
                    (2.0f32).powf(20.0 * t - 10.0) / 2.0
                } else {
                    (2.0f32).powf(10.0 - 20.0 * t) / 2.0 + 0.5
                }
            }
            CircIn => 1.0 - (1.0 - t * t).sqrt(),
            CircOut => (1.0 - (1.0 - t).powi(2)).sqrt(),
            CircInOut => {
                if t < 0.5 {
                    (1.0 - (1.0 - (2.0 * t).powi(2)).sqrt()) / 2.0
                } else {
                    ((1.0 - (-2.0 * t + 2.0).powi(2)).sqrt() + 1.0) / 2.0
                }
            }
            BackIn => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                C3 * t.powi(3) - C1 * t.powi(2)
            }
            BackOut => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
            }
            BackInOut => {
                const C1: f32 = 1.70158;
                const C2: f32 = C1 * 1.525;
                if t < 0.5 {
                    ((2.0 * t).powi(2) * ((C2 + 1.0) * 2.0 * t - C2)) / 2.0
                } else {
                    ((2.0 * t - 2.0).powi(2) * ((C2 + 1.0) * (2.0 * t - 2.0) + C2) + 2.0) / 2.0
                }
            }
            ElasticIn => {
                if t == 0.0 || t == 1.0 {
                    t
                } else {
                    -((2.0f32).powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * PI * 2.0 / 3.0).sin()
                }
            }
            ElasticOut => {
                if t == 0.0 || t == 1.0 {
                    t
                } else {
                    (2.0f32).powf(-10.0 * t) * ((t * 10.0 - 0.75) * PI * 2.0 / 3.0).sin() + 1.0
                }
            }
            ElasticInOut => {
                if t == 0.0 || t == 1.0 {
                    t
                } else if t < 0.5 {
                    -0.5 * (2.0f32).powf(20.0 * t - 10.0)
                        * ((20.0 * t - 11.125) * PI * 2.0 / 4.5).sin()
                } else {
                    (2.0f32).powf(-20.0 * t + 10.0) * ((20.0 * t - 11.125) * PI * 2.0 / 4.5).sin()
                        / 2.0
                        + 1.0
                }
            }
            BounceIn => 1.0 - bounce_out(1.0 - t),
            BounceOut => bounce_out(t),
            BounceInOut => {
                if t < 0.5 {
                    (1.0 - bounce_out(1.0 - 2.0 * t)) / 2.0
                } else {
                    (1.0 + bounce_out(2.0 * t - 1.0)) / 2.0
                }
            }
        }
    }

    /// Create a shareable curve implementation for this easing.
    pub fn curve(self) -> Arc<dyn AnimationCurve> {
        use Easing::*;
        match self {
            Linear => Arc::new(LinearCurve),
            Ease => Arc::new(CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0))),
            EaseIn => Arc::new(CubicBezierCurve::new((0.42, 0.0), (1.0, 1.0))),
            EaseOut => Arc::new(CubicBezierCurve::new((0.0, 0.0), (0.58, 1.0))),
            EaseInOut => Arc::new(CubicBezierCurve::new((0.42, 0.0), (0.58, 1.0))),
            Custom(x1, y1, x2, y2) => Arc::new(CubicBezierCurve::new((x1, y1), (x2, y2))),
            other => {
                let easing = other;
                Arc::new(FnCurve::new(move |t| easing.sample(t)))
            }
        }
    }
}

fn bounce_out(t: f32) -> f32 {
    const N1: f32 = 7.5625;
    const D1: f32 = 2.75;

    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        let t = t - 1.5 / D1;
        N1 * t * t + 0.75
    } else if t < 2.5 / D1 {
        let t = t - 2.25 / D1;
        N1 * t * t + 0.9375
    } else {
        let t = t - 2.625 / D1;
        N1 * t * t + 0.984375
    }
}
