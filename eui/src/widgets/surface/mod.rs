//! Single-pass analytic SDF `Surface` widget module.
//!
//! Coexists non-destructively alongside legacy `Frame` and `Button`, with L3 sparse
//! `NodeDecorations`, three-tier `UiEffect` classification, and `Frame` 3-tier migration bridge.

pub mod decorations;
pub mod legacy_bridge;
pub mod motion;
pub mod style;
pub mod widget;

pub use decorations::{
    BackdropGroupPlan, DecoratedWidget, EffectClassification, EffectStack, EffectTier,
    NodeDecorations, SurfacePreset, SurfaceThemeBinding, UiEffect, WidgetDecorationsExt,
    classify_effects, coalesce_backdrop_groups, render_decorated_node, render_decorated_surface,
};
pub use legacy_bridge::{FrameMigrationRoute, classify_legacy_frame};
pub use motion::{
    SpringParams, SpringValue, SurfaceInteractionState, SurfaceMotionPreset, SurfaceMotionState,
    SurfaceMotionTargets,
};
pub use style::{
    CornerRadii, StrokeAlign, SurfaceEffect, SurfaceFocusRing, SurfaceInnerGlow, SurfaceOuterGlow,
    SurfaceShadow, SurfaceStroke, SurfaceStyle,
};
pub use widget::Surface;
