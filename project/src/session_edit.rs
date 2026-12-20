//! Session-local author edits. These receipts do not claim a durable Head publication.
use serde::{Deserialize, Serialize};

use crate::{
    ProjectChange, ProjectCommandId, ProjectDiagnostic, ProjectHistoryState, ProjectRevision,
};

cell_id::define_id!(pub struct ProjectEditSessionId("projectedit"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectEditCursor {
    pub session: ProjectEditSessionId,
    pub seq: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSessionEditStatus {
    /// Original accepted fact survives, but the complete changes retired.
    ResultDetailsExpired,
    AcceptedInSession,
    Rejected,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionEditResult {
    pub command_id: ProjectCommandId,
    pub status: ProjectSessionEditStatus,
    pub published_revision: ProjectRevision,
    pub from: ProjectEditCursor,
    pub to: ProjectEditCursor,
    pub changes: Vec<ProjectChange>,
    pub history: ProjectHistoryState,
    pub diagnostics: Vec<ProjectDiagnostic>,
}
