//! Bounded, platform-independent source conversion. Hosts own dependency I/O and staging.
pub mod animation;
pub mod gaussian;
mod geometry;
mod hdr_texture;
mod importer;
mod lighting;
mod material;
mod preview_geometry;
mod source;
mod transform;
mod types;

pub use hdr_texture::{
    HDR_TEXTURE_PROFILE, HdrSourceFormat, HdrTextureEstimate, HdrTextureImport, HdrTextureOptions,
    decode_hdr_environment, estimate_hdr_texture, import_hdr_texture,
};
pub use importer::{import_animated_gltf, import_static_gltf};
pub use preview_geometry::{
    CanonicalPreviewGeometry, PreviewGeometryEstimate, PreviewGeometryLimits,
    encode_preview_geometry, estimate_preview_geometry,
};
pub use types::*;
