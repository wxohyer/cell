//! Platform-independent Cell 3D authoring data and validation.

pub mod animation;
pub mod audio;
pub mod document;
pub mod gaussian;
pub mod parametric;
pub mod skinning;
pub mod ui_surface;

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

/// Version of the current complete Cell resource format.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub mod camera_controller;

pub mod bounded_json;

pub mod gaussian_decode;
