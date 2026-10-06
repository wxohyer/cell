//! Platform-independent Cell 3D authoring data and validation.

pub mod animation;
pub mod audio;
pub mod document;
pub mod gaussian;
pub mod mechanical;
pub mod parametric;
pub mod skinning;

pub mod asset;
pub mod import_record;
pub mod light;
pub mod picking;
pub mod projection;
pub mod provenance;

pub mod effects;
pub mod runtime;

pub mod display;
pub mod render_recipe;

/// Identity of the only supported Cell author format generation.
pub const FORMAT_GENERATION: &str = "cell-baseline-1";
pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub mod camera_controller;
