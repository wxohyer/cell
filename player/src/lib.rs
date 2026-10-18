//! Shared execution composition. This crate owns no Project session, authoring
//! commands, compiler, platform event loop, GPU device, or author history.
mod application;
mod descriptor;
#[cfg(feature = "ui")]
pub mod ui;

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
