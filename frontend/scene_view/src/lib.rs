//! Reusable, read-only 3D Scene view and transient Gizmo/Effect presentation.
//!
//! Scene authoring and Prefab asset preview share this implementation. There is no
//! ProjectSession, document persistence, history, or GPU submit in this crate.
pub mod scene_camera;
pub mod scene_effects;
pub mod scene_gizmo;
pub mod scene_helpers;
pub mod scene_interaction;
pub mod scene_preview;

pub mod runtime_overrides;

pub mod parametric_gizmo;

mod parametric_preparation;
