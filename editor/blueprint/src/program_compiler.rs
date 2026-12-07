//! Compatibility exports; the unique compiler lives in `blueprint_compiler`.
pub use blueprint_compiler::program_compiler::*;

// Author-command integration fixtures remain in the editor crate.
#[cfg(test)]
use crate::*;
#[cfg(test)]
use blueprint::{CompiledProgram, NodeKind, SourceOwner, Value, ValueType};
#[cfg(test)]
use std::{collections::BTreeMap, sync::Arc};
#[cfg(test)]
fn runtime_id(id: NodeId) -> String {
    format!("editor_{id}")
}
#[cfg(test)]
mod library_error_tests;
#[cfg(test)]
pub(crate) mod library_tests;
#[cfg(test)]
mod trial;
