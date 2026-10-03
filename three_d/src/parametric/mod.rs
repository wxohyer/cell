//! Versioned parametric Mesh and Curve authors and deterministic validated generation.
mod types;
pub use types::*;
mod generation;
mod validation;
pub use generation::*;
mod curve_edit;
mod estimate;
#[cfg(test)]
mod tests;
pub use estimate::*;
