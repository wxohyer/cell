//! Read-only proof of an actually installed recovery, never a second restore.
use super::*;
use crate::session_recovery::{RecoveryReconciliationRequest, RecoveryRestoreReport};
use crate::{ProjectSessionErrorCode as Code, ProjectSessionPortError};
use cell_storage::VirtualPath;

/// Session-owned provenance recorded only after the fully validated installation.
/// It contains no second author image; current state/history remain the authority.
pub(super) struct RecoveryRestoreSource {
    pub proof: RecoveryReconciliationRequest,
    pub paths: Vec<VirtualPath>,
    pub state_epoch: u64,
    pub report: RecoveryRestoreReport,
}

fn error(code: Code, message: &'static str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "reconcile session recovery", message)
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Observe an unknown reply on the original provider. No live mutation, IDs,
    /// journal write, restore dispatch or Head publication occurs in this query.
    pub async fn reconcile_session_recovery(
        &self,
        principal: &PrincipalContext,
        request: &RecoveryReconciliationRequest,
    ) -> Result<RecoveryRestoreReport, ProjectSessionPortError> {
        if request.project != self.state.catalog.project_id {
            return Err(error(
                Code::InvalidTarget,
                "recovery belongs to another project",
            ));
        }
        let source = self.recovery_restore_source.as_ref().ok_or_else(|| {
            error(
                Code::RecoveryRequired,
                "no successful restore installation is recorded",
            )
        })?;
        if request != &source.proof
            || request.expected_published_revision != self.revision
            || request.expected_cursor != self.edit_cursor()
            || source.state_epoch != self.state_epoch
        {
            return Err(error(
                Code::RevisionConflict,
                "recovery source or author lease changed",
            ));
        }
        if self.recovery_required || self.recovery_disabled || !self.recovery_pending.is_empty() {
            return Err(error(
                Code::RecoveryRequired,
                "recovery authority is not fully confirmed",
            ));
        }
        let baseline = self.published_state.as_ref().ok_or_else(|| {
            error(
                Code::RecoveryRequired,
                "original published recovery baseline is missing",
            )
        })?;
        // Author observation is separately authorized; a previously granted restore
        // does not give a newly bound principal access to recovered document data.
        for asset in self.state.working_copies.keys() {
            crate::external_plan::authorize(&self.state, principal, "asset.view", Some(*asset))
                .map_err(|cause| {
                    ProjectSessionPortError::from_command(
                        "reconcile session recovery",
                        cause.code,
                        cause.message,
                    )
                })?;
        }
        let prepared = self
            .prepare_recovery_restore(principal, &source.paths, baseline)
            .await
            .map_err(|cause| {
                crate::session_port::recovery_port_error("reconcile session recovery", cause)
            })?;
        prepared.state.validate().map_err(|_| {
            error(
                Code::RecoveryRequired,
                "recovered resource invariants differ",
            )
        })?;
        self.validate_entrypoint_transition(baseline, &prepared.state)
            .map_err(|cause| {
                ProjectSessionPortError::from_command(
                    "reconcile session recovery",
                    cause.code,
                    cause.message,
                )
            })?;
        for (asset, copy) in &prepared.state.working_copies {
            let kind = &prepared
                .state
                .catalog
                .assets
                .get(asset)
                .ok_or_else(|| error(Code::RecoveryRequired, "recovered working asset is missing"))?
                .kind;
            if copy.domain == "cell.import" {
                if copy.dirty {
                    return Err(error(
                        Code::RecoveryRequired,
                        "imported object is not a verified saved image",
                    ));
                }
                let adapter = self
                    .domain_adapters
                    .iter()
                    .find(|adapter| adapter.supports(kind));
                if let Some(adapter) = adapter {
                    adapter
                        .validate_content_only_commit(kind, &copy.bytes)
                        .map_err(|cause| {
                            ProjectSessionPortError::from_command(
                                "reconcile session recovery",
                                cause.code,
                                cause.message,
                            )
                        })?;
                } else if crate::transaction::import_requires_adapter(
                    prepared.state.catalog.assets[asset].path.as_str(),
                ) {
                    return Err(error(
                        Code::RecoveryRequired,
                        "canonical imported object requires its domain adapter",
                    ));
                }
                // Shared restore validation proved clean primary bytes and actual CAS.
                continue;
            }
            let adapter = self
                .domain_adapters
                .iter()
                .find(|adapter| adapter.supports(kind))
                .ok_or_else(|| {
                    error(
                        Code::RecoveryRequired,
                        "recovered domain adapter is missing",
                    )
                })?;
            if adapter.domain().as_str() != copy.domain {
                return Err(error(
                    Code::RecoveryRequired,
                    "recovered domain identity differs",
                ));
            }
            adapter.validate_document(&copy.bytes).map_err(|cause| {
                ProjectSessionPortError::from_command(
                    "reconcile session recovery",
                    cause.code,
                    cause.message,
                )
            })?;
        }
        let log = self
            .recovery_log
            .as_ref()
            .ok_or_else(|| error(Code::RecoveryRequired, "installed recovery log is missing"))?;
        let (undo, redo) = self.history.entries_for_backup();
        let (expected_undo, expected_redo) = prepared.history.entries_for_backup();
        let records = |entries: db::operation_history::HistoryEntries<'_, ProjectChangeSet>| {
            entries
                .iter()
                .map(ProjectChangeSet::recovery_record)
                .collect::<Vec<_>>()
        };
        if self.state != prepared.state
            || records(undo) != records(expected_undo)
            || records(redo) != records(expected_redo)
            || log.header != prepared.log.header
            || log.frames != prepared.log.frames
            || self.accepted_edit_ids != prepared.command_ids
            || self.saved_through_seq != prepared.report.saved_through_seq
            || self.recovery_synced_seq != prepared.report.recovery_synced_seq
            || self.edit_seq != prepared.report.restored_through_seq
            || source.report != prepared.report
        {
            return Err(error(
                Code::RecoveryRequired,
                "installed body, history or recovery prefixes differ",
            ));
        }
        // Recheck after domain validation too; the query never acknowledges a changed Head.
        crate::resource_read::verify_head(
            &self.storage,
            request.base_head,
            &cell_storage::OperationContext::default(),
        )
        .await
        .map_err(|_| error(Code::RevisionConflict, "published recovery Head changed"))?;
        Ok(prepared.report)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "session_reconcile_tests.rs"]
mod tests;
