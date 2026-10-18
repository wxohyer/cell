//! Shared read-only resource inputs, immutable CPU cache and sealed prepared values.
//!
//! Cache identity proves bytes, never permission. Sources retain their own authorization
//! and freshness policy; no author state, ProjectSession, UI or GPU lives here.

pub mod effect_resources;
mod error;
pub mod managed_source_admission;
mod prepared_resources;
pub mod read_port;
pub mod resource_cache;
pub mod scene;
pub mod scene_picking;

pub use error::{ResourceError, ResourceErrorCode};
pub use prepared_resources::PreparedResources;

mod runtime_identity;
pub use runtime_identity::{RuntimeAssetKey, RuntimeEntryKind};

pub mod scene_release;

pub mod scene_effects;

pub mod runtime_source;

pub mod scene_budget;
