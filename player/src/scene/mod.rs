//! Shared Scene simulation and read-only raster presentation.
pub mod camera;
#[cfg(feature = "hosts")]
pub mod camera_input;
pub mod effect_render;
pub mod execution;
pub mod execution_view;
pub mod render_source;
pub mod runtime_overrides;
pub mod scene_effects;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod world_ui;
