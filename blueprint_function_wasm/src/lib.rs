//! Validated scalar WASM packages and bounded platform executors.
//! This adapter owns no project author state, editor widgets, or Blueprint VM.

pub mod cli;
pub mod pack;
pub mod package;
pub mod profile;
pub mod section;

pub use profile::{ModuleError, ModuleErrorKind, ValidatedModule, scalar_features};
pub use section::{ModuleEntry, ModuleSection};

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
pub mod native;

#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
pub mod web;
