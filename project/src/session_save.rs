//! Full Project publication for an explicitly frozen session edit cursor.
use super::*;
use db::{ChangeSetId, ReversibleOperation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionSaveResult {
    pub command: ProjectCommandResult,
    pub saved_through: ProjectEditCursor,
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Save all accepted session author edits in one durable Project publication.
    /// This first implementation holds the Session writer during Save; background
    /// snapshotting and continued editing are later rollout gates.
    pub async fn save_all_in_session(
        &mut self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> ProjectSessionSaveResult {
        let fail = |session: &Self, error| ProjectSessionSaveResult {
            command: session.failure(request, error),
            saved_through: ProjectEditCursor {
                session: session.edit_session,
                seq: session.saved_through_seq,
            },
        };
        if !matches!(request.command, ProjectCommand::SaveAll) || request.dry_run {
            return fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "session save requires SaveAll with dry_run=false",
                ),
            );
        }
        if expected != self.edit_cursor() {
            return fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "session edit cursor changed before save",
                ),
            );
        }
        if let Err(error) = self.validate_request(request) {
            return fail(self, error);
        }
        let Some(published) = self.published_state.as_ref().cloned() else {
            return ProjectSessionSaveResult {
                command: self.validated(request),
                saved_through: self.edit_cursor(),
            };
        };
        let next_revision = match self.next_revision() {
            Ok(revision) => revision,
            Err(error) => return fail(self, error),
        };
        let mut next_ids = self.ids.clone();
        let mut after = self.state.clone();
        let mut forward = Vec::new();
        let mut reverse_chunks = Vec::new();
        let dirty = after
            .working_copies
            .iter()
            .filter_map(|(asset, copy)| copy.dirty.then_some(*asset))
            .collect::<Vec<_>>();
        for asset in &dirty {
            let adapter = match self.adapter_for(*asset) {
                Ok(adapter) => adapter,
                Err(error) => return fail(self, error),
            };
            let mut change = match prepare_commit_working_copy(
                &after,
                *asset,
                &request.label,
                adapter.as_ref(),
                request.principal.principal(),
                &mut next_ids,
            ) {
                Ok(change) => change,
                Err(error) => return fail(self, error),
            };
            if let Err(error) = self.authorize_change_set(&request.principal, &change, false) {
                return fail(self, error);
            }
            forward.extend_from_slice(change.forward_changes());
            reverse_chunks.push(change.reverse_changes().to_vec());
            if let Err(error) = change.apply(&mut after) {
                return fail(self, operation_error(error));
            }
        }
        let reverse = reverse_chunks.into_iter().rev().flatten().collect();
        let combined = ProjectChangeSet::from_states(
            next_ids.generate::<ChangeSetId>(),
            &request.label,
            None,
            &self.state,
            &after,
            forward.clone(),
            reverse,
            "project.domain.commit",
            crate::ProjectDependencyImpact {
                affected_assets: dirty,
                blocking_dependents: Vec::new(),
            },
        );
        if let Err(error) = self.authorize_change_set(&request.principal, &combined, false) {
            return fail(self, error);
        }
        let mut candidate = self.state.clone();
        let prepared_history = match self.history.prepare_execute(&mut candidate, combined) {
            Ok(prepared) => prepared,
            Err(error) => return fail(self, history_error(error)),
        };
        if let Err(error) = candidate.retain_published_history(&published) {
            return fail(self, operation_error(error));
        }
        candidate.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        if let Err(error) = candidate.validate() {
            return fail(self, operation_error(error));
        }
        let evidence = match self
            .validate_candidate_relations(
                &request.principal,
                &candidate,
                &BTreeMap::new(),
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(evidence) => evidence,
            Err(error) => return fail(self, error),
        };
        let publication = commit_resource_state(
            &self.storage,
            self.revision,
            next_revision,
            &published,
            &candidate,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            &evidence.objects,
        )
        .await;
        let receipt = match publication {
            Ok(receipt) => receipt,
            Err(error) => {
                self.recovery_required |= matches!(
                    error,
                    crate::ProjectCommitError::PublishIncomplete { .. }
                        | crate::ProjectCommitError::RecoveryRequired { .. }
                );
                return fail(self, persistence_error(error.into()));
            }
        };
        self.last_publication = Some(receipt);
        self.install_state(candidate, next_revision);
        self.history
            .commit_prepared::<ProjectResourceState>(prepared_history);
        self.ids = next_ids;
        self.published_state = None;
        self.saved_through_seq = self.edit_seq;
        self.recovery_log = None;
        self.recovery_pending.clear();
        self.recovery_disabled = false;
        self.recovery_synced_seq = self.edit_seq;
        let mut command = self.applied(request, next_revision, forward, self.history_state());
        if let Err(error) =
            crate::session_recovery::discard_published_segments(&self.storage, self.edit_session)
                .await
        {
            command.diagnostics.push(ProjectDiagnostic::new(
                ProjectErrorCode::OperationFailed,
                format!("save published; stale recovery segment cleanup failed: {error}"),
            ));
        }
        ProjectSessionSaveResult {
            command,
            saved_through: self.edit_cursor(),
        }
    }
}
