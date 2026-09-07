//! Frame-owned sources for bounded GPU vector preparation and explicit raster comparison.
use crate::svg::VectorGeometry;
use std::sync::Arc;
pub const VECTOR_IMAGE_MODE: f32 = 9.0;
pub const RASTER_IMAGE_MODE: f32 = 10.0;
#[derive(Clone, Debug)]
pub enum PaintImage {
    Vector(Arc<VectorGeometry>),
    Raster {
        pixels: Arc<[u8]>,
        width: u32,
        height: u32,
    },
}
pub fn prepared_image_mode(mode: f32) -> bool {
    mode == VECTOR_IMAGE_MODE || mode == RASTER_IMAGE_MODE
}
