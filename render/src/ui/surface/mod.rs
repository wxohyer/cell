//! Single-pass instanced `Surface` GPU rendering module.

pub mod border_beam_pipeline;
mod pipeline;

pub use cell_graphics::{SurfaceDrawEntry, SurfaceGlobals, SurfaceInstance, SurfaceUniforms};
pub use border_beam_pipeline::{BORDER_BEAM_WGSL, BorderBeamPipeline};
pub use pipeline::{EARLY_Z_DEPTH_FORMAT, SURFACE_WGSL_SOURCE, SurfacePipeline};
