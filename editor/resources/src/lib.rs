//! Shared immutable CPU resource cache and sealed prepared representations.
//!
//! Callers must still authorize each descriptor through ProjectSession before
//! reusing a content-keyed entry. This crate owns neither author state nor GPU
//! submission, and does not depend on an editor frontend.

pub mod effect_resources;
pub mod managed_source_admission;
mod prepared_resources;
pub mod resource_cache;

pub use prepared_resources::PreparedResources;
