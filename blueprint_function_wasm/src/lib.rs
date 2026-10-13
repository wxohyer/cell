//! Validated scalar WASM packages and bounded platform executors.
//! This adapter owns no project author state, editor widgets, or Blueprint VM.

pub mod cli;
pub mod pack;
pub mod package;
pub mod profile;
pub mod section;

pub use profile::{ModuleError, ModuleErrorKind, ValidatedModule, scalar_features};
pub use section::{ModuleEntry, ModuleSection};

#[cfg(not(target_arch = "wasm32"))]
pub mod native;

#[cfg(target_arch = "wasm32")]
pub mod web;
