//! Validated scalar and buffer WASM packages and bounded platform executors.
//! This adapter owns no project author state, editor widgets, or Blueprint VM.

#[cfg(test)]
extern crate self as cell_blueprint_function_wasm;

pub mod cli;
pub mod controlled_host;
pub mod pack;
pub mod package;
pub mod profile;
mod release_profile;
pub mod section;
pub mod sync_execution;
pub mod sync_guest;
pub mod sync_policy;
pub mod unified_v2;

pub use profile::{ModuleError, ModuleErrorKind, ValidatedModule, scalar_features};
pub use release_profile::supports_task_or_node_release_profile;
pub use section::{ModuleEntry, ModuleSection};

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
pub mod native;
#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
mod wasmtime_engine;

/// Opt-in, certificate-gated scalar instance reuse; defaults to fresh instances.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
pub mod sync_reuse;

#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
pub mod web;

#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
pub mod sync_web_pool;

#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process"))]
pub mod process;
/// C1 framing is shared and carries no execution/authorization authority.
pub mod process_protocol;

#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
mod controlled_native;
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
pub mod real_profiles;

#[cfg(all(target_arch = "wasm32", feature = "web-backend"))]
pub mod sync_web;
