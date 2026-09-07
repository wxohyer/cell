//! CPU two-dimensional paint data. No Widget or GPU ownership.
pub mod export;
pub mod legacy;
pub mod paint;
pub use legacy::svg_icon::{SvgIcon, SvgIconError};
pub use paint::{
    GlyphQuad, SvgIconOptions, TextureMapping, UiDrawKind, UiDrawRange, UiMesh, UiMeshBuilder,
    UiMeshCheckpoint, UiPrimitiveKind, UiPrimitiveRange, Vertex,
};

pub mod paint_image;
pub mod svg;
pub mod vector_cache;
