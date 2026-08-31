//! UI-neutral project session contracts.
//!
//! M1 intentionally contains no filesystem opening, write lease, EUI, or domain implementation.

mod adapter;
mod command;
mod diff;
mod error;
mod identity;
mod revision;
mod session;
mod snapshot;

pub use adapter::{
    ProjectOperation, ProjectPrepareContext, ProjectResourceAdapter, ProjectTransactionContext,
};
pub use command::{
    ProjectCommand, ProjectCommandId, ProjectCommandRequest, ProjectCommandResult,
    ProjectCommandStatus,
};
pub use diff::{ProjectChange, ProjectDiff};
pub use error::{ProjectCommandError, ProjectDiagnostic, ProjectErrorCode};
pub use identity::ProjectEntryRef;
pub use revision::{ProjectRevision, ProjectRevisionError};
pub use session::ProjectSessionCore;
pub use snapshot::{
    ProjectEntryKind, ProjectEntrySnapshot, ProjectEntryState, ProjectHistoryState,
    ProjectSessionState, ProjectSnapshot,
};

/// Serialized protocol version for project command/snapshot/diff contracts.
pub const PROJECT_SESSION_SCHEMA_VERSION: u32 = 1;
