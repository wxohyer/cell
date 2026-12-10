//! Shared execution composition. This crate owns no Project session, authoring
//! commands, compiler, platform event loop, GPU device, or author history.
mod application;
#[cfg(feature = "hosts")]
pub mod application_runtime_host;
#[cfg(feature = "scene")]
pub mod audio_device;
#[cfg(feature = "hosts")]
pub mod blueprint_input;
mod descriptor;
#[cfg(feature = "hosts")]
pub mod driver;
#[cfg(feature = "hosts")]
pub mod frozen_library_types;
#[cfg(feature = "functions")]
pub mod functions;
#[cfg(feature = "hosts")]
mod host_bridge;
pub mod platform;
#[cfg(feature = "ui")]
pub mod plot_sampling;
#[cfg(feature = "hosts")]
pub mod prepared;
#[cfg(feature = "hosts")]
pub mod runtime_effect_host;
#[cfg(feature = "hosts")]
pub mod runtime_scene_host;
#[cfg(feature = "scene")]
pub mod scene;
#[cfg(feature = "ui")]
pub mod ui;
#[cfg(feature = "hosts")]
pub use ui::host as runtime_ui_host;

pub use application::{
    ApplicationHost, ApplicationRun, prepare_runtime_instance,
    prepare_runtime_instance_with_overrides,
};
pub use descriptor::{
    RunEntryKind, RuntimeAsset, RuntimeAssetKey, RuntimeDescriptor, RuntimeInput,
};

/// The first player release supports raster rendering. Capability checks must
/// reject path tracing before loading a pipeline or issuing any render work.
pub fn require_pathtrace() -> Result<(), &'static str> {
    Err("Unsupported: Cell 本版未提供 pathtrace 渲染能力")
}

#[cfg(test)]
mod tests;
