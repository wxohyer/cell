//! Independent published-project application with one Native/Web player shell.
pub mod bundled;
#[cfg(not(target_arch = "wasm32"))]
mod loading;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
pub mod package;
pub mod prepare;
pub mod shell;
#[cfg(target_arch = "wasm32")]
pub mod web;
