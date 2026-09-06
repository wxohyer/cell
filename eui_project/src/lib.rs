//! EUI adapter layer for project models; no editor layout or domain semantics.
mod harness;
mod projection;
pub use harness::{ProjectExplorerHarness, ProjectExplorerOutcome, outcome};
pub use projection::*;
