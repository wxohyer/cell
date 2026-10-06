//! Render crate: shared rendering abstractions for Cell engine.

pub mod altas;
pub mod core;
pub mod display;
pub mod effects;
pub mod frame_scheduler;
pub mod gaussian;
pub mod graph;
#[cfg(feature = "pathtrace")]
pub mod pathtrace;
pub mod surface_error;
pub mod three_d;
pub mod transform;
pub mod ui;

pub use core::context::RenderContext;
pub use core::device_caps::DeviceCaps;
pub use core::device_resources::DeviceResources;
pub use frame_scheduler::{ActivityTransition, FramePolicy, FrameScheduler, frame_time_seconds};
pub use surface_error::{SurfaceErrorAction, surface_error_action};

pub use input::{
    ActionId, ActionKind, ActionValue, BindingConfig, InputActionSnapshot, InputConfig,
    InputConfigError, InputContext, InputFrame, InputManager, UiInputFrame,
};
pub use ui::grid::{UiGridRenderer, UiGridState, UiGridStyle};
pub use ui::mesh_renderer::{UiDebugMode, UiMeshRenderer, UiRenderStats};
