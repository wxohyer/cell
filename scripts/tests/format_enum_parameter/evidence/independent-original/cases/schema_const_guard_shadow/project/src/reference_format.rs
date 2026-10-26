//! The sole reference-state project format. Persistent declarations are not
//! semantic proof: the owning Session validates domain endpoints before install.
mod codec;
mod creation;
pub(crate) use creation::{CreationRegistry, RegisteredTemplate, populate as populate_template};
mod flush;
mod history;
pub(crate) use flush::{FrozenFlush, PreparedFlush};
mod index;
mod load;
mod publication;
mod runtime;
pub(crate) use load::open as load;
mod schema;

pub(crate) use codec::{Budget, ObjectBatch, decode, encode};
pub(crate) use history::StoredEntry;
pub(crate) use index::Index;
pub(crate) use publication::PublicationFence;
pub use publication::{ProjectExclusiveBackendWriter, ProjectReferenceWriterGuard};
pub(crate) use runtime::{PreparedEvent, Runtime, adapter, descriptor};
pub(crate) use schema::*;

use crate::{ProjectCommandError, ProjectErrorCode};
type Result<T> = std::result::Result<T, ProjectCommandError>;
pub(crate) fn invalid(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}
pub(crate) fn budget(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, text)
}
pub(crate) fn io(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}
pub(crate) fn require(ok: bool, text: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(invalid(text)) }
}

pub(crate) fn descriptor_matches(actual: &CodecIdentity, expected: &CodecIdentity) -> Result<()> {
    require(actual == expected, "registered persistent codec mismatch")
}
