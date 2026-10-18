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

pub use error::{ResourceError, ResourceErrorCode};
pub use prepared_resources::PreparedResources;
