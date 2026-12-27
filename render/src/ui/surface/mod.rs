//! Single-pass instanced `Surface` GPU rendering module.

pub mod pipeline;

pub use cell_graphics::{SurfaceDrawEntry, SurfaceGlobals, SurfaceInstance, SurfaceUniforms};
pub use pipeline::{EARLY_Z_DEPTH_FORMAT, SURFACE_WGSL_SOURCE, SurfacePipeline};
