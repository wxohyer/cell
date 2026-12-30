//! Render crate: shared rendering abstractions for Cell engine.
mod sheen;

mod anisotropy;
pub mod core;
pub mod display;
pub mod effects;
pub mod fire_preview;
pub mod fire_scene;
pub mod fluid_scene;
pub mod frame_scheduler;
pub mod gaussian;
pub mod graph;
mod material_layers;
#[cfg(feature = "pathtrace")]
pub mod pathtrace;
mod subsurface;
pub mod surface_error;
pub mod three_d;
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
pub use ui::graph::{
    GRAPH_GRID_WGSL_SOURCE, GRAPH_PIN_WGSL_SOURCE, GRAPH_WIRE_WGSL_SOURCE, GraphCanvasDrawData,
    GraphCanvasGpuTarget, GraphGpuFrameStats, GraphGridPipeline, GraphPinPipeline,
    GraphWirePipeline, WireUploadStats,
};
pub use ui::grid::{UiGridPattern, UiGridRenderer, UiGridState, UiGridStyle, UiGridTarget};
pub use ui::mesh_renderer::{EarlyZStats, UiDebugMode, UiMeshRenderer, UiRenderStats};
pub use ui::post_process::{
    FullscreenTarget, MAX_LIQUIFY_BRUSHES, UiLiquifyPass, UiPostProcessFrameInfo,
    UiPostProcessPass, UiPostProcessStack, UiPostProcessStats,
};
