//! Session-local author edits. These receipts do not claim a durable Head publication.
use serde::{Deserialize, Serialize};

use crate::{
    ProjectChange, ProjectCommandId, ProjectCommandRequest, ProjectDiagnostic, ProjectHistoryState,
    ProjectRevision, ProjectWorkingCopy,
};



cell_id::define_id!(pub struct ProjectEditSessionId("projectedit"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectEditCursor {
    pub session: ProjectEditSessionId,
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionEditRequest {
    pub command: ProjectCommandRequest,
    pub expected: ProjectEditCursor,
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

/// A bounded, read-only projection input from the accepted session working set.
/// It is never evidence of a published or externally verified Head.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSessionAuthorImage {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub published_revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub document: ProjectWorkingCopy,
}

/// An opaque read credential created by the owning Session. Its body keeps the
/// exact old root alive, while the weak lifecycle cannot keep a closed Session alive.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ProjectAuthorRootLease {
    image: ProjectSessionAuthorImage,
    principal: cell_permission::PrincipalContext,
    lifecycle: std::sync::Weak<()>,
}
impl ProjectAuthorRootLease {

    pub fn project(&self) -> db::ProjectId {
        self.image.project
    }
    pub fn asset(&self) -> db::AssetId {
        self.image.asset
    }
    pub fn published_revision(&self) -> ProjectRevision {
        self.image.published_revision
    }
    pub fn cursor(&self) -> ProjectEditCursor {
        self.image.cursor
    }
    pub fn author_revision(&self) -> u64 {
        self.image.document.revision
    }
    pub fn dirty(&self) -> bool {
        self.image.document.dirty
    }
    pub fn domain(&self) -> &str {
        &self.image.document.domain
    }
    pub fn working_schema(&self) -> Option<&str> {
        self.image
            .document
            .bytes
            .working_state()
            .map(|body| body.schema())
    }
    pub fn root_identity(&self) -> crate::ProjectDocumentRootId {
        self.image.document.bytes.root_identity()
    }
    /// 原正文的保守编码上界；不是完整 typed 根的驻留内存计量。
    pub fn encoded_size_upper_bound(&self) -> usize {
        self.image.document.bytes.size_upper_bound()
    }
}

