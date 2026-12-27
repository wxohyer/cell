//! Single-pass analytic SDF `Surface` widget module.
//!
//! Coexists non-destructively alongside legacy `Frame` and `Button`.

pub mod motion;
pub mod style;
pub mod widget;

pub use motion::{
    SpringParams, SpringValue, SurfaceInteractionState, SurfaceMotionPreset, SurfaceMotionState,
    SurfaceMotionTargets,
};
pub use style::{
    CornerRadii, StrokeAlign, SurfaceEffect, SurfaceFocusRing, SurfaceInnerGlow, SurfaceOuterGlow,
    SurfaceShadow, SurfaceStroke, SurfaceStyle,
};
pub use widget::Surface;
