//! Asset generation utilities for gradients, SDF textures, and UI atlases.

use std::time::Duration;

pub(crate) const GPU_READBACK_TIMEOUT: Duration = Duration::from_secs(30);

pub mod atlas;
pub mod gradient;
pub mod sdf;
pub mod ui_assets;

pub use atlas::{AtlasEntry, AtlasPage, TextureAtlas};
pub use gradient::{GradientImage, generate_gradients, generate_ui_gradient_images};
pub use sdf::{SdfImage, generate_sdfs, generate_ui_sdf_images};
pub use ui_assets::{UiAtlasResult, generate_ui_assets, generate_ui_assets_into};
