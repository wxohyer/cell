//! Application-facing composite widgets built from EUI primitives.
//!
//! This crate owns reusable presentation structure and view models. It does
//! not own application services, commands, persistence, platform event loops,
//! or GPU submission.

mod console_drawer;
mod editor_workspace;
mod log_view;
mod stat_overlay;
mod theme;

pub use console_drawer::{ConsoleDrawer, ConsoleDrawerIds, ConsoleDrawerStyle};
pub use editor_workspace::{
    EditorWorkspaceShell, EditorWorkspaceShellStyle, WorkspaceChrome, WorkspacePane,
};
pub use log_view::{LogEntry, LogKind, LogView, LogViewStyle};
pub use stat_overlay::{ActiveStatGroups, StatOverlay, StatOverlayStyle, StatSnapshot};
