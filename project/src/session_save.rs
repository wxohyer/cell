//! Full Project publication for an explicitly frozen session edit cursor.
use super::*;
use db::{ChangeSetId, ReversibleOperation, operation_history::PreparedHistoryExecution};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionSaveResult {
    pub command: ProjectCommandResult,
    pub saved_through: ProjectEditCursor,
}

/// One immutable Save boundary. Preparation may be separated from publication
/// only after the Host can retain this candidate while later accepted edits
/// are rebased without replacing their history or recovery identities.
struct PreparedSessionSave<G> {
    published: ProjectResourceState,
    candidate: ProjectResourceState,
    next_revision: ProjectRevision,
    next_ids: G,
    history: PreparedHistoryExecution<ProjectChangeSet>,
    forward: Vec<ProjectChange>,
    evidence: crate::domain_relations::ProjectRelationEvidence,
    frozen_seq: u64,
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
        if self.published_state.is_none() {
            // A reopened production session can already contain durable dirty WorkingCopies
            // without any memory-only edits. Commit those through the regular atomic path;
            // the unchanged edit cursor still identifies exactly what this save accepted.
            if self.state.working_copies.values().any(|copy| copy.dirty) {
                return ProjectSessionSaveResult {
                    command: self.execute(request).await,
                    saved_through: self.edit_cursor(),
                };
            }
            return ProjectSessionSaveResult {
                command: self.validated(request),
                saved_through: self.edit_cursor(),
            };
        }
        let prepared = match self.prepare_session_save(request).await {
            Ok(prepared) => prepared,
            Err(error) => return fail(self, error),
        };
        let PreparedSessionSave {
            published,
            candidate,
            next_revision,
            next_ids,
            history: prepared_history,
            forward,
            evidence,
            frozen_seq,
        } = prepared;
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
        self.saved_through_seq = frozen_seq;
        self.recovery_log = None;
        self.recovery_pending.clear();
        self.recovery_disabled = false;
        self.recovery_synced_seq = frozen_seq;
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
            saved_through: ProjectEditCursor {
                session: self.edit_session,
                seq: frozen_seq,
            },
        }
    }

    async fn prepare_session_save(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<PreparedSessionSave<G>, ProjectCommandError> {
        let published = self.published_state.as_ref().cloned().ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "no unpublished session edits",
            )
        })?;
        let frozen_seq = self.edit_seq;
        let next_revision = self.next_revision()?;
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
            let adapter = self.adapter_for(*asset)?;
            let mut change = prepare_commit_working_copy(
                &after,
                *asset,
                &request.label,
                adapter.as_ref(),
                request.principal.principal(),
                &mut next_ids,
            )?;
            self.authorize_change_set(&request.principal, &change, false)?;
            forward.extend_from_slice(change.forward_changes());
            reverse_chunks.push(change.reverse_changes().to_vec());
            change.apply(&mut after).map_err(operation_error)?;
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
        self.authorize_change_set(&request.principal, &combined, false)?;
        let mut candidate = self.state.clone();
        let history = self
            .history
            .prepare_execute(&mut candidate, combined)
            .map_err(history_error)?;
        candidate
            .retain_published_history(&published)
            .map_err(operation_error)?;
        candidate.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        candidate.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate,
                &BTreeMap::new(),
                &cell_storage::OperationContext::default(),
            )
            .await?;
        Ok(PreparedSessionSave {
            published,
            candidate,
            next_revision,
            next_ids,
            history,
            forward,
            evidence,
            frozen_seq,
        })
    }
}
