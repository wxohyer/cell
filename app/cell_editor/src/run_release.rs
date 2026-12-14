//! Editor compatibility adapter for the existing saved resource-exchange export.
//! Actual freezing, compilation, archive verification and report encoding are shared.
pub use cell_publish::legacy_release::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "run_release_tests.rs"]
mod tests;
