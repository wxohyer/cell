//! Compatibility entry to the shared immutable Scene frame contract.
pub use cell_player::scene::execution::*;
#[cfg(test)]
#[path = "scene_execution/tests.rs"]
mod tests;
