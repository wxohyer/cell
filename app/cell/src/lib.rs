//! Independent published-project application and native shell.
#[cfg(not(target_arch = "wasm32"))]
mod loading;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub mod package;
pub mod prepare;
