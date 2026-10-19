//! Project authority adapters for the shared `cell_resources` implementation.
//!
//! Temporary re-exports preserve editor callers while the runtime migrates to
//! direct neutral dependencies. No cache or decoder implementation is duplicated.

pub mod effect_resources;
mod error;
pub mod project_read_port;

pub use cell_resources::{PreparedResources, ResourceError, ResourceErrorCode};
pub use cell_resources::{
    managed_source_admission, read_port, resource_cache, scene, scene_picking,
};
pub use error::{from_project_error, into_project_error};

pub use cell_resources::scene_effects;
