//! Bounded, platform-independent source conversion. Hosts own dependency I/O and staging.
pub mod animation;
pub mod gaussian;
mod geometry;
mod importer;
mod lighting;
mod material;
mod preview_geometry;
mod source;
mod transform;
mod types;

pub use importer::{import_animated_gltf, import_static_gltf};
pub use preview_geometry::{
    CanonicalPreviewGeometry, PreviewGeometryEstimate, PreviewGeometryLimits,
    encode_preview_geometry, estimate_preview_geometry,
};
pub use types::*;
