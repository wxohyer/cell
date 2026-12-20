//! Bounded acceptance delivery, independent of author-view projection.
use super::*;
use serde::{Deserialize, Serialize};

pub const PROJECT_SESSION_INLINE_RECEIPT_BYTES: usize = 16 * 1024;
pub const PROJECT_SESSION_CHANGE_PAGE_BYTES: usize = 8 * 1024 * 1024;
pub const PROJECT_SESSION_RESULT_ROOT_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectAcceptedAuthorRoot {
    pub asset: db::AssetId,
    pub root: crate::ProjectDocumentRootId,
    pub author_revision: u64,
    pub dirty: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectChangeSetRef {
    pub project: db::ProjectId,
    pub command_id: crate::ProjectCommandId,
    pub from: crate::ProjectEditCursor,
    pub to: crate::ProjectEditCursor,
    pub published_revision: crate::ProjectRevision,
    pub digest: db::BlobId,
    pub total_changes: usize,
    pub root_digest: db::BlobId,
    pub total_roots: usize,
    pub result_digest: db::BlobId,
    pub result_bytes: usize,
    pub diagnostic_count: usize,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "delivery", rename_all = "snake_case")]
pub enum ProjectSessionChangeDelivery {
    Inline { changes: Vec<crate::ProjectChange> },
    Reference { reference: ProjectChangeSetRef },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionEditReceipt {
    pub project: db::ProjectId,
    pub command_id: crate::ProjectCommandId,
    pub status: crate::ProjectSessionEditStatus,
    pub published_revision: crate::ProjectRevision,
    pub from: crate::ProjectEditCursor,
    pub to: crate::ProjectEditCursor,
    pub roots: Vec<ProjectAcceptedAuthorRoot>,
    pub changes: ProjectSessionChangeDelivery,
    pub history: crate::ProjectHistoryState,
    pub diagnostics: Vec<crate::ProjectDiagnostic>,
}
impl ProjectSessionEditReceipt {
    /// Verify the complete byte delivery, including diagnostics, before decoding
    /// the original accepted outcome. The reference never substitutes a new result.
    pub fn with_complete_result_bytes(
        &self,
        bytes: &[u8],
    ) -> Result<crate::ProjectSessionEditResult, crate::ProjectCommandError> {
        let ProjectSessionChangeDelivery::Reference { reference } = &self.changes else {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "receipt has no result reference",
            ));
        };
        if bytes.len() != reference.result_bytes
            || db::BlobId::for_bytes(bytes) != reference.result_digest
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "incomplete or mismatched accepted result bytes",
            ));
        }
        let result: crate::ProjectSessionEditResult =
            serde_json::from_slice(bytes).map_err(|error| {
                crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::InvalidRequest,
                    error.to_string(),
                )
            })?;
        if result.command_id != self.command_id
            || result.status != self.status
            || result.from != self.from
            || result.to != self.to
            || result.published_revision != self.published_revision
            || result.history != self.history
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "accepted result identity mismatch",
            ));
        }
        Ok(result)
    }

    /// Construct the legacy complete result only after the exact delivery has
    /// been reassembled. This cannot turn a missing page into an empty Diff.
    pub fn with_complete_changes(
        self,
        changes: Vec<crate::ProjectChange>,
    ) -> Result<crate::ProjectSessionEditResult, crate::ProjectCommandError> {
        let valid = match &self.changes {
            ProjectSessionChangeDelivery::Inline { changes: expected } => expected == &changes,
            ProjectSessionChangeDelivery::Reference { reference } => {
                reference.diagnostic_count == 0
                    && reference.total_changes == changes.len()
                    && serde_json::to_vec(&changes)
                        .map(|bytes| db::BlobId::for_bytes(&bytes) == reference.digest)
                        .unwrap_or(false)
            }
        };
        if !valid {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "incomplete or mismatched accepted change delivery",
            ));
        }
        Ok(crate::ProjectSessionEditResult {
            command_id: self.command_id,
            status: self.status,
            published_revision: self.published_revision,
            from: self.from,
            to: self.to,
            changes,
            history: self.history,
            diagnostics: self.diagnostics,
        })
    }

    /// Legacy consumers can keep their complete inline-diff code while migrating
    /// to bounded delivery. A reference must be fetched explicitly, never truncated.
    pub fn into_inline_result(self) -> Result<crate::ProjectSessionEditResult, Self> {
        let ProjectSessionChangeDelivery::Inline { .. } = &self.changes else {
            return Err(self);
        };
        let ProjectSessionChangeDelivery::Inline { changes } = self.changes else {
            unreachable!()
        };
        Ok(crate::ProjectSessionEditResult {
            command_id: self.command_id,
            status: self.status,
            published_revision: self.published_revision,
            from: self.from,
            to: self.to,
            changes,
            history: self.history,
            diagnostics: self.diagnostics,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionChangePage {
    pub reference: ProjectChangeSetRef,
    pub offset: usize,
    pub next_offset: usize,
    pub complete: bool,
    pub changes: Vec<crate::ProjectChange>,
    pub roots: Vec<ProjectAcceptedAuthorRoot>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionResultBytePage {
    pub reference: ProjectChangeSetRef,
    pub offset: usize,
    pub next_offset: usize,
    pub complete: bool,
    pub bytes: Vec<u8>,
}

