//! UI-neutral project session contracts.
//!
//! M1 intentionally contains no filesystem opening, write lease, EUI, or domain implementation.

mod adapter;
mod command;
mod diff;
mod error;
mod explorer_projection;
mod identity;
#[cfg(not(target_arch = "wasm32"))]
mod lease;
#[cfg(not(target_arch = "wasm32"))]
mod open;
#[cfg(not(target_arch = "wasm32"))]
mod registry;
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
pub use explorer_projection::{ProjectExplorerSnapshot, project_explorer_snapshot};
pub use identity::ProjectEntryRef;
#[cfg(not(target_arch = "wasm32"))]
pub use lease::{ProjectLeaseError, ProjectLeaseId, ProjectWriteLease, ProjectWriteLeaseRecord};
#[cfg(not(target_arch = "wasm32"))]
pub use open::{DesktopProjectOpenError, DesktopProjectSession};
#[cfg(not(target_arch = "wasm32"))]
pub use registry::DesktopProjectSessionRegistry;
pub use revision::{ProjectRevision, ProjectRevisionError};
pub use session::{ProjectAccessMode, ProjectSessionCore};
pub use snapshot::{
    ProjectEntryKind, ProjectEntrySnapshot, ProjectEntryState, ProjectHistoryState,
    ProjectSessionState, ProjectSnapshot,
};

/// Serialized protocol version for project command/snapshot/diff contracts.
pub const PROJECT_SESSION_SCHEMA_VERSION: u32 = 1;
