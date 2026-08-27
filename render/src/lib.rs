//! Render crate: shared rendering abstractions for Cell engine.

pub mod altas;
pub mod core;
pub mod frame_scheduler;
pub mod graph;
pub mod playground;
pub mod scene;
pub mod surface_error;
pub mod transform;
pub mod ui;

pub use core::context::RenderContext;
pub use core::device_caps::DeviceCaps;
pub use frame_scheduler::{ActivityTransition, FramePolicy, FrameScheduler, frame_time_seconds};
pub use playground::{
    CameraUniformRaw, PlaygroundRenderer, RenderMode, SkyboxMode, SkyboxRenderer,
};
pub use scene::camera::{CameraKind, PerspectiveCamera, UiCamera};
pub use scene::camera_controller::{
    CameraController, FirstPersonController, FreeFlyController, OrbitController,
    ThirdPersonController,
};
pub use scene::light::{
    AmbientLight, DirectionalLight, HdrEnvironment, LightUniform, PointLight, SceneLights,
    SpotLight,
};
pub use scene::material::standard::{
    StandardMaterial, StandardMaterialTextures, StandardMaterialUniform, TextureReference,
    TextureSlot,
};
pub use scene::{Renderable, Scene};
pub use surface_error::{SurfaceErrorAction, surface_error_action};

pub use input::{
    ActionId, ActionKind, ActionValue, BindingConfig, InputActionSnapshot, InputConfig,
    InputConfigError, InputContext, InputFrame, InputManager, UiInputFrame,
};
pub use ui::grid::{UiGridRenderer, UiGridState, UiGridStyle};
pub use ui::mesh_renderer::{UiDebugMode, UiMeshRenderer, UiRenderStats};
pub use ui::surface::UiSurface;
