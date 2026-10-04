//! Session-local author edits. These receipts do not claim a durable Head publication.
use serde::{Deserialize, Serialize};

use super::*;
#[cfg(feature = "memory-first-authoring")]
use crate::session_recovery::{
    PendingRecoveryFrame, PreparedRecoveryBatch, RecoveryBatchSnapshot, RecoveryHeader,
    RecoveryLog, RecoveryLogError,
};
use crate::{
    ProjectChange, ProjectCommandId, ProjectCommandRequest, ProjectDiagnostic, ProjectHistoryState,
    ProjectRevision, ProjectWorkingCopy,
};

#[cfg(feature = "memory-first-authoring")]
const MAX_EDIT_RECEIPTS: usize = 256;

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

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub fn edit_cursor(&self) -> ProjectEditCursor {
        ProjectEditCursor {
            session: self.edit_session,
            seq: self.edit_seq,
        }
    }

    pub fn has_unpublished_edits(&self) -> bool {
        self.published_state.is_some()
    }

    pub fn saved_through_seq(&self) -> u64 {
        self.saved_through_seq
    }

    /// Serve local preview/projection from the one ProjectSession author authority.
    /// Saved-only documents still use the complete author read to materialize a baseline.
    #[cfg(feature = "memory-first-authoring")]
    pub fn session_author_image(
        &self,
        principal: &cell_permission::PrincipalContext,
        project: db::ProjectId,
        asset: db::AssetId,
        expected_published: ProjectRevision,
        expected_cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        let error = |code, message| {
            crate::ProjectSessionPortError::new(code, "session author image", message)
        };
        if self.recovery_required {
            return Err(error(
                Code::RecoveryRequired,
                "project needs publication recovery",
            ));
        }
        if project != self.state.catalog.project_id {
            return Err(error(
                Code::InvalidTarget,
                "author image belongs to another project",
            ));
        }
        if expected_published != self.revision || expected_cursor != self.edit_cursor() {
            return Err(error(
                Code::RevisionConflict,
                "session author cursor changed",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "asset.view", Some(asset))
            .map_err(|cause| {
                crate::ProjectSessionPortError::from_command(
                    "session author image",
                    cause.code,
                    cause.message,
                )
            })?;
        let document = self.state.working_copies.get(&asset).ok_or_else(|| {
            error(
                Code::Unsupported,
                "author body has not been materialized in this session",
            )
        })?;
        if document.bytes.len() as u64 > max_bytes {
            return Err(error(
                Code::BudgetExceeded,
                "session author image exceeds budget",
            ));
        }
        Ok(ProjectSessionAuthorImage {
            project,
            asset,
            published_revision: self.revision,
            cursor: self.edit_cursor(),
            document: document.clone(),
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    pub fn recovery_synced_seq(&self) -> u64 {
        self.recovery_synced_seq
    }

    /// Accept one author command into the ProjectSession working set without publishing Head.
    /// Existing durable `Applied` commands remain a separate path until Save is wired up.
    #[cfg(feature = "memory-first-authoring")]
    pub async fn accept_in_session(
        &mut self,
        request: &ProjectSessionEditRequest,
    ) -> ProjectSessionEditResult {
        let command = &request.command;
        if let Some((previous, receipt)) = self.edit_receipts.get(&command.command_id) {
            return if previous == request {
                receipt.clone()
            } else {
                self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "command ID was already used with different input",
                    ),
                )
            };
        }
        if self.accepted_edit_ids.contains(&command.command_id) {
            return self.edit_failure(
                command,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "command ID belongs to an older accepted edit",
                ),
            );
        }
        if request.expected != self.edit_cursor() {
            return self.edit_failure(
                command,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "session edit cursor changed",
                ),
            );
        }
        if let Err(error) = self.validate_request(command) {
            return self.edit_failure(command, error);
        }
        if command.dry_run {
            return self.edit_failure(
                command,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "session acceptance requires dry_run=false",
                ),
            );
        }
        if command.merge_key.is_some() {
            return self.edit_failure(
                command,
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "session recovery requires one unmerged command per confirmed edit",
                ),
            );
        }
        let Some(next_seq) = self.edit_seq.checked_add(1) else {
            return self.edit_failure(
                command,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "session edit sequence exhausted",
                ),
            );
        };
        let (changes, recovery_frame) = match &command.command {
            ProjectCommand::ApplySemanticAction { .. } => {
                let mut next_ids = self.ids.clone();
                let change = match self.prepare_change_set(command, &mut next_ids).await {
                    Ok(change) => change,
                    Err(error) => return self.edit_failure(command, error),
                };
                if let Err(error) = self.validate_change_documents(&change).await {
                    return self.edit_failure(command, error);
                }
                for requirement in change.authorization_requirements(false) {
                    if let Err(error) = self.authorize_requirement(&command.principal, requirement)
                    {
                        return self.edit_failure(command, error);
                    }
                }
                let changes = change.forward_changes().to_vec();
                let mut candidate = self.state.clone();
                let prepared = match self.history.prepare_execute(&mut candidate, change) {
                    Ok(prepared) => prepared,
                    Err(error) => return self.edit_failure(command, history_error(error)),
                };
                if let Err(error) = self.validate_entrypoint_transition(&self.state, &candidate) {
                    return self.edit_failure(command, error);
                }
                let recovery_frame = PendingRecoveryFrame::from_author_transition(
                    next_seq,
                    command.command_id,
                    &self.state,
                    &candidate,
                    prepared.operation_for_acceptance().operations(),
                );
                if self.published_state.is_none() {
                    self.published_state = Some(self.state.clone());
                }
                self.install_state(candidate, self.revision);
                self.history
                    .commit_prepared::<ProjectResourceState>(prepared);
                self.ids = next_ids;
                (changes, recovery_frame)
            }
            ProjectCommand::Undo | ProjectCommand::Redo => {
                let undo = matches!(command.command, ProjectCommand::Undo);
                let step = if undo {
                    self.history.next_undo()
                } else {
                    self.history.next_redo()
                };
                let Some(step) = step else {
                    return self.edit_failure(
                        command,
                        ProjectCommandError::new(
                            ProjectErrorCode::InvalidRequest,
                            if undo {
                                "nothing to undo"
                            } else {
                                "nothing to redo"
                            },
                        ),
                    );
                };
                if let Err(error) =
                    self.authorize_history_change_set(&command.principal, step, undo)
                {
                    return self.edit_failure(command, error);
                }
                let changes = if undo {
                    step.reverse_changes().to_vec()
                } else {
                    step.forward_changes().to_vec()
                };
                let mut candidate = self.state.clone();
                let moved = if undo {
                    self.history.prepare_undo(&mut candidate)
                } else {
                    self.history.prepare_redo(&mut candidate)
                };
                if let Err(error) = moved {
                    return self.edit_failure(command, history_error(error));
                }
                if let Err(error) = self.validate_entrypoint_transition(&self.state, &candidate) {
                    return self.edit_failure(command, error);
                }
                let recovery_frame = PendingRecoveryFrame::from_author_transition(
                    next_seq,
                    command.command_id,
                    &self.state,
                    &candidate,
                    step.operations(),
                );
                if self.published_state.is_none() {
                    self.published_state = Some(self.state.clone());
                }
                self.install_state(candidate, self.revision);
                if undo {
                    self.history.commit_undo::<ProjectResourceState>();
                } else {
                    self.history.commit_redo::<ProjectResourceState>();
                }
                (changes, recovery_frame)
            }
            _ => {
                return self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "only author actions and Undo/Redo support session acceptance",
                    ),
                );
            }
        };
        let from = request.expected;
        self.edit_seq = next_seq;
        let mut receipt = ProjectSessionEditResult {
            command_id: command.command_id,
            status: ProjectSessionEditStatus::AcceptedInSession,
            published_revision: self.revision,
            from,
            to: self.edit_cursor(),
            changes,
            history: self.history_state(),
            diagnostics: Vec::new(),
        };
        self.record_recovery_frame(recovery_frame, &mut receipt.diagnostics);
        self.edit_receipts
            .insert(command.command_id, (request.clone(), receipt.clone()));
        self.accepted_edit_ids.insert(command.command_id);
        self.edit_receipt_order.push_back(command.command_id);
        while self.edit_receipt_order.len() > MAX_EDIT_RECEIPTS {
            if let Some(oldest) = self.edit_receipt_order.pop_front() {
                self.edit_receipts.remove(&oldest);
            }
        }
        receipt
    }

    #[cfg(feature = "memory-first-authoring")]
    fn edit_failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectSessionEditResult {
        let status = match error.code {
            ProjectErrorCode::RevisionConflict => ProjectSessionEditStatus::Conflict,
            ProjectErrorCode::Unsupported => ProjectSessionEditStatus::Unsupported,
            _ => ProjectSessionEditStatus::Rejected,
        };
        ProjectSessionEditResult {
            command_id: request.command_id,
            status,
            published_revision: self.revision,
            from: self.edit_cursor(),
            to: self.edit_cursor(),
            changes: Vec::new(),
            history: self.history_state(),
            diagnostics: vec![error.diagnostic()],
        }
    }

    #[cfg(feature = "memory-first-authoring")]
    fn record_recovery_frame(
        &mut self,
        frame: Result<PendingRecoveryFrame, RecoveryLogError>,
        diagnostics: &mut Vec<ProjectDiagnostic>,
    ) {
        if self.recovery_disabled {
            return;
        }
        let result = frame.and_then(|frame| {
            if self.recovery_log.is_none() {
                let base_head = self
                    .last_publication
                    .as_ref()
                    .and_then(|receipt| receipt.paths.get(crate::publication::PROJECT_HEAD_PATH))
                    .copied()
                    .flatten()
                    .ok_or(RecoveryLogError::Precondition)?;
                self.recovery_log = Some(RecoveryLog::new(RecoveryHeader {
                    format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                    schema_version: 1,
                    project: self.state.catalog.project_id,
                    base_head,
                    session: self.edit_session,
                    first_seq: frame.seq(),
                }));
            }
            if self.recovery_pending.len() >= 10_000 {
                Err(RecoveryLogError::Budget)
            } else {
                self.recovery_pending.push(frame);
                Ok(())
            }
        });
        if let Err(error) = result {
            self.recovery_disabled = true;
            diagnostics.push(ProjectDiagnostic::new(
                ProjectErrorCode::OperationFailed,
                format!("edit accepted only in memory; recovery capture failed: {error}"),
            ));
        }
    }

    #[cfg(feature = "memory-first-authoring")]
    pub async fn flush_recovery(&mut self) -> Result<u64, RecoveryLogError> {
        let Some(snapshot) = self.freeze_recovery_batch()? else {
            return Ok(self.recovery_synced_seq);
        };
        let prepared = snapshot.prepare()?;
        prepared.persist(&self.storage).await?;
        self.ack_recovery_batch(prepared)
    }

    /// Freeze shared images while holding the Session lock; patching and encoding
    /// can then run on a separate worker while later EditSeq values are accepted.
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn freeze_recovery_batch(
        &self,
    ) -> Result<Option<RecoveryBatchSnapshot>, RecoveryLogError> {
        if self.recovery_disabled {
            return Err(RecoveryLogError::Unsupported);
        }
        if self.recovery_pending.is_empty() {
            return Ok(None);
        }
        let log = self
            .recovery_log
            .as_ref()
            .ok_or(RecoveryLogError::Precondition)?;
        Ok(Some(RecoveryBatchSnapshot {
            log: log.clone(),
            pending: self.recovery_pending.clone(),
            synced_seq: self.recovery_synced_seq,
        }))
    }

    /// Acknowledge only the frozen prefix; later accepted edits stay pending.
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn ack_recovery_batch(
        &mut self,
        prepared: PreparedRecoveryBatch,
    ) -> Result<u64, RecoveryLogError> {
        if self.recovery_disabled
            || !self.has_unpublished_edits()
            || self.recovery_synced_seq != prepared.from_synced_seq
            || self
                .recovery_log
                .as_ref()
                .is_none_or(|log| log.header != prepared.log.header)
            || self.recovery_pending.len() < prepared.pending_count
            || self.recovery_pending[prepared.pending_count - 1].seq() != prepared.through_seq
        {
            return Err(RecoveryLogError::Precondition);
        }
        self.recovery_pending.drain(..prepared.pending_count);
        self.recovery_synced_seq = prepared.through_seq;
        self.recovery_log = Some(prepared.log);
        Ok(self.recovery_synced_seq)
    }
}
