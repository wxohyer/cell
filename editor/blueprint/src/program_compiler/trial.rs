//! Compatibility entry for editor trial-authoring regression tests.
#[cfg(test)]
use super::*;
pub use blueprint_compiler::program_compiler::trial_definition;
#[cfg(test)]
mod tests;
