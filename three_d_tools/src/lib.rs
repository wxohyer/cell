//! Bounded, platform-independent source conversion. Hosts own dependency I/O and staging.
pub mod animation;
mod geometry;
mod importer;
mod lighting;
mod material;
mod source;
mod transform;
mod types;

pub use importer::{import_animated_gltf, import_static_gltf};
pub use types::*;
