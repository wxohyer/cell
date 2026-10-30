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
/// Complete import Diff plus bounded surrounding receipt fits the existing wire budget.
#[cfg(feature = "memory-first-authoring")]
pub const PROJECT_SESSION_IMPORT_MAX_RECEIPT_BYTES: usize = 8 * 1024 * 1024;

#[cfg(feature = "memory-first-authoring")]
pub(super) struct PreparedIncrementalEdit {
    pub change: ProjectChangeSet,
    pub no_op: bool,
    pub baseline: Option<(db::AssetId, crate::ProjectDocumentBytes)>,
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "session_history_body_tests.rs"]
mod session_history_body_tests;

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
pub struct ProjectAuthorRootLease {
    image: ProjectSessionAuthorImage,
    principal: cell_permission::PrincipalContext,
    lifecycle: std::sync::Weak<()>,
}
impl ProjectAuthorRootLease {
    /// 仅供 crate 内测试构造受控根；生产凭证仍只能由原 Session 签发。
    #[cfg(test)]
    pub(crate) fn for_test(
        image: ProjectSessionAuthorImage,
        principal: cell_permission::PrincipalContext,
        lifecycle: std::sync::Weak<()>,
    ) -> Self {
        Self {
            image,
            principal,
            lifecycle,
        }
    }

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
    /// Reauthorize the held root on every typed read. A stale root remains an
    /// observation, never a credential for preparing or writing current state.
    #[cfg(feature = "memory-first-authoring")]
    pub fn read_component<'a>(
        &'a self,
        port: &dyn crate::ProjectSessionQueryPort,
        schema: &str,
    ) -> Result<Option<&'a dyn std::any::Any>, crate::ProjectSessionPortError> {
        port.validate_author_root_lease(self)?;
        Ok(self.image.document.bytes.component(schema))
    }
    #[cfg(feature = "memory-first-authoring")]
    pub fn materialize<'a>(
        &'a self,
        port: &dyn crate::ProjectSessionQueryPort,
        max_bytes: usize,
    ) -> Result<&'a [u8], crate::ProjectSessionPortError> {
        port.validate_author_root_lease(self)?;
        self.image
            .document
            .bytes
            .materialize(max_bytes)
            .map_err(|error| {
                crate::ProjectSessionPortError::from_command(
                    "materialize author root",
                    error.code,
                    error.message,
                )
            })
    }
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub fn edit_cursor(&self) -> ProjectEditCursor {
        ProjectEditCursor {
            session: self.edit_session,
            seq: self.edit_seq,
        }
    }

    pub(crate) fn has_dirty_author_copies(&self) -> bool {
        if self.reference.is_some() {
            // Archive保留删除时的dirty事实；当前作者正文只属于活动working copy。
            // 墓碑本身未选择或未发布，由资源/Archive根比较继续判定。
            self.state.working_copies.values().any(|copy| copy.dirty)
        } else {
            self.state.has_dirty_author_copies()
        }
    }

    /// 原作者Settings相对logical Saved选择的dirty；不把物理发布回滚成作者。
    pub fn has_unpublished_settings(&self) -> bool {
        self.reference
            .as_ref()
            .is_some_and(|reference| reference.settings != reference.selected_settings)
    }

    pub fn has_unpublished_folders(&self) -> bool {
        self.reference
            .as_ref()
            .is_some_and(|runtime| runtime.folders_ref != runtime.selected_folders_ref)
    }

    pub fn has_unpublished_edits(&self) -> bool {
        if let Some(reference) = &self.reference {
            let logical = !super::reference_resources::same_resource_metadata(
                &self.state.catalog,
                reference.selected_resource_catalog_value.as_ref(),
            ) || reference.folders_ref != reference.selected_folders_ref
                || reference.archive != reference.selected_archive
                || reference.settings != reference.selected_settings
                || !reference.owners.keys().eq(reference.selections.keys())
                || reference.owners.iter().any(|(id, owner)| {
                    reference.selections.get(id).is_none_or(|saved| {
                        saved.image != owner.image || saved.author_revision != owner.revision
                    })
                });
            let physical = self.published_state.as_ref().is_none_or(|published| {
                !super::reference_resources::same_resource_metadata(
                    &self.state.catalog,
                    &published.catalog,
                )
            }) || reference.folders_ref != reference.physical_folders
                || reference.archive != reference.physical_archive
                || reference.settings != reference.physical_settings
                || !reference
                    .owners
                    .keys()
                    .eq(reference.physical_selections.keys())
                || reference.owners.iter().any(|(id, owner)| {
                    reference
                        .physical_selections
                        .get(id)
                        .is_none_or(|physical| {
                            physical.image != owner.image
                                || physical.author_revision != owner.revision
                                || reference.selections.get(id).is_some_and(|logical| {
                                    logical.image == owner.image
                                        && logical.author_revision == owner.revision
                                        && logical.revision != physical.revision
                                })
                        })
                });
            return logical || physical;
        }
        self.published_state.is_some()
    }

    pub fn saved_through_seq(&self) -> u64 {
        self.saved_through_seq
    }

    /// Memory-only proof that this exact author cursor has no unpublished state.
    /// Recovery synchronization and a document-save prefix alone are not proof.
    #[cfg(feature = "memory-first-authoring")]
    pub fn session_is_fully_published(
        &self,
        project: db::ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<bool, crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        let error = |code, message| {
            crate::ProjectSessionPortError::new(code, "session publication state", message)
        };
        if project != self.state.catalog.project_id {
            return Err(error(
                Code::InvalidTarget,
                "publication query belongs to another project",
            ));
        }
        if expected != self.edit_cursor() {
            return Err(error(
                Code::RevisionConflict,
                "publication query author cursor changed",
            ));
        }
        if let Some(reference) = &self.reference {
            let lane = reference
                .lane
                .lock()
                .map_err(|_| error(Code::FaultedSession, "publication lane poisoned"))?;
            return Ok(!self.recovery_required
                && !self.has_unpublished_edits()
                && !self.has_dirty_author_copies()
                && reference.pending_count == 0
                && !lane.occupied()
                && !lane.uncertain());
        }
        Ok(!self.recovery_required
            && !self.has_unpublished_edits()
            && !self.has_dirty_author_copies()
            && self.saved_through_seq == self.edit_seq
            && !self.session_save_in_progress()
            && !self.session_save_needs_reconciliation())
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
        // An uncertain save gates writes, not observation of already accepted
        // memory authority. This I/O-free lease reports the last confirmed
        // Published revision; it does not assert a recovered/durable Head.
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
        if document.bytes.size_upper_bound() as u64 > max_bytes {
            return Err(error(
                Code::BudgetExceeded,
                "session author image exceeds budget",
            ));
        }
        let document = self
            .import_author_view(asset, document.clone())
            .map_err(|cause| {
                crate::ProjectSessionPortError::from_command(
                    "session author image",
                    cause.code,
                    cause.message,
                )
            })?;
        Ok(ProjectSessionAuthorImage {
            project,
            asset,
            published_revision: self.revision,
            cursor: self.edit_cursor(),
            document,
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    pub fn session_author_root_lease(
        &self,
        principal: &cell_permission::PrincipalContext,
        project: db::ProjectId,
        asset: db::AssetId,
        expected_published: ProjectRevision,
        expected_cursor: ProjectEditCursor,
        max_retained_bytes: u64,
    ) -> Result<ProjectAuthorRootLease, crate::ProjectSessionPortError> {
        crate::external_plan::authorize(&self.state, principal, "project.view", None).map_err(
            |error| {
                crate::ProjectSessionPortError::from_command(
                    "session author root lease",
                    error.code,
                    error.message,
                )
            },
        )?;
        let image = if expected_cursor == self.edit_cursor() && expected_published == self.revision
        {
            self.session_author_image(
                principal,
                project,
                asset,
                expected_published,
                expected_cursor,
                max_retained_bytes,
            )?
        } else {
            self.retained_result_author_image(
                principal,
                project,
                asset,
                expected_published,
                expected_cursor,
                max_retained_bytes,
            )?
        };
        Ok(ProjectAuthorRootLease {
            image,
            principal: principal.clone(),
            lifecycle: std::sync::Arc::downgrade(&self.author_lease_lifecycle),
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    pub fn validate_author_root_lease(
        &self,
        principal: &cell_permission::PrincipalContext,
        lease: &ProjectAuthorRootLease,
    ) -> Result<(), crate::ProjectSessionPortError> {
        if lease.principal != *principal
            || lease.project() != self.state.catalog.project_id
            || lease.lifecycle.upgrade().is_none()
            || !std::sync::Weak::ptr_eq(
                &lease.lifecycle,
                &std::sync::Arc::downgrade(&self.author_lease_lifecycle),
            )
        {
            return Err(crate::ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::RevisionConflict,
                "read author root lease",
                "author lease belongs to a different Session lifecycle or principal",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "project.view", None).map_err(
            |error| {
                crate::ProjectSessionPortError::from_command(
                    "read author root lease",
                    error.code,
                    error.message,
                )
            },
        )?;
        crate::external_plan::authorize(&self.state, principal, "asset.view", Some(lease.asset()))
            .map_err(|error| {
                crate::ProjectSessionPortError::from_command(
                    "read author root lease",
                    error.code,
                    error.message,
                )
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
        self.accept_in_session_with_plan(request, None, false, None, false)
            .await
    }

    /// Install an opaque sealed import through the same author/history/recovery path.
    /// The reviewed epoch and seal remain mandatory; this does not publish Head.
    #[cfg(feature = "memory-first-authoring")]
    pub async fn accept_prepared_in_session(
        &mut self,
        prepared: crate::PreparedProjectCommand<G>,
        expected: ProjectEditCursor,
    ) -> ProjectSessionEditResult {
        let request = ProjectSessionEditRequest {
            command: prepared.request.clone(),
            expected,
        };
        let ticket = prepared.outcome_ticket.clone();
        let already_observed = self.edit_receipts.contains_key(&request.command.command_id);
        let result = self
            .accept_in_session_with_plan(&request, Some(prepared), false, None, false)
            .await;
        if !already_observed && result.status == ProjectSessionEditStatus::AcceptedInSession {
            if let Some((original, _, binding)) =
                self.edit_receipts.get_mut(&request.command.command_id)
            {
                // Never relabel an existing accepted receipt with a different
                // preparation, even when caller command IDs are reused.
                if original == &request && binding.is_none() {
                    *binding = Some(ticket);
                }
            }
        }
        result
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) async fn accept_in_session_with_plan(
        &mut self,
        request: &ProjectSessionEditRequest,
        mut prepared: Option<crate::PreparedProjectCommand<G>>,
        reviewed_author: bool,
        reviewed_bases: Option<BTreeMap<db::AssetId, crate::ProjectWorkingCopy>>,
        verified_noop: bool,
    ) -> ProjectSessionEditResult {
        if self.reference.is_some() {
            if prepared.is_some() {
                return self.edit_failure(
                    &request.command,
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "legacy prepared plan is not a reference-format source proof",
                    ),
                );
            }
            return self.reference_accept(request).await;
        }
        let command = &request.command;
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::Accept,
            Some(command.command_id),
        );
        if let Some((previous, receipt, _)) = self.edit_receipts.get(&command.command_id) {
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
        if let Some(previous) = self.prepared_outcomes.noop_result(command) {
            return match previous {
                Ok((receipt, cursor)) if request.expected == cursor => ProjectSessionEditResult {
                    command_id: receipt.command_id,
                    status: ProjectSessionEditStatus::AcceptedInSession,
                    published_revision: receipt.revision,
                    from: cursor,
                    to: cursor,
                    changes: Vec::new(),
                    history: receipt.history,
                    diagnostics: Vec::new(),
                },
                Ok(_) => self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "command ID was already used with a different no-op cursor",
                    ),
                ),
                Err(error) => self.edit_failure(command, error),
            };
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
        // Capture ORIGINAL coordinates before session_edit_command may produce
        // a save-alias Cow with an effective expected publication revision.
        // This association is not an accepted receipt; no-op/move never binds it.
        let original_producer = crate::entry_origin::EntryProducer::from_validated_request(
            self.state.catalog.project_id,
            &request.command,
            crate::entry_origin::ProducerKind::SessionCommand,
            Some(request.expected.into()),
        );
        let command = match self.session_edit_command(command, request.expected) {
            Ok(command) => command,
            Err(error) => return self.edit_failure(command, error),
        };
        let command = command.as_ref();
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
        if let Some(plan) = prepared.as_ref() {
            if if reviewed_author {
                !super::session_review::supports(&command.command) || plan.import.is_some()
            } else {
                !matches!(command.command, ProjectCommand::ImportResourceGraph { .. })
                    || plan.import.is_none()
            } {
                return self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "prepared session acceptance requires its original ordinary review or sealed import capability",
                    ),
                );
            }
            if self.state_epoch != plan.state_epoch
                || self.domain_adapters.len() != plan.adapter_count
            {
                return self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "reviewed import no longer matches the author state or adapter registry",
                    ),
                );
            }
            let authorization = match command.command {
                ProjectCommand::Undo => {
                    self.authorize_history_change_set(&command.principal, &plan.change, true)
                }
                ProjectCommand::Redo => {
                    self.authorize_history_change_set(&command.principal, &plan.change, false)
                }
                _ => self.authorize_change_set(&command.principal, &plan.change, false),
            };
            if let Err(error) = authorization {
                return self.edit_failure(command, error);
            }
            if reviewed_author {
                let publisher = crate::publication::ProjectPublisher::new(
                    crate::staging::BorrowedStorage(&self.storage),
                );
                if !matches!(publisher.head().await, Ok(Some(head)) if head == plan.head) {
                    return self.edit_failure(
                        command,
                        ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "reviewed author Head changed",
                        ),
                    );
                }
            } else {
                let import = plan.import.as_ref().expect("checked sealed import");
                match self
                    .validate_import_seal(&import.seal, &command.principal, &import.context)
                    .await
                {
                    Ok((head, blobs))
                        if head == plan.head && blobs == *plan.change.staged_objects => {}
                    Ok(_) => {
                        return self.edit_failure(
                            command,
                            ProjectCommandError::new(
                                ProjectErrorCode::RevisionConflict,
                                "reviewed import Head or sealed objects changed",
                            ),
                        );
                    }
                    Err(error) => {
                        return self.edit_failure(command, import_prepare::import_error(error));
                    }
                }
            }
        }
        let reviewed_head = if reviewed_author {
            prepared.as_ref().map(|plan| plan.head.clone())
        } else {
            None
        };
        if verified_noop {
            if !reviewed_author
                || !matches!(command.command, ProjectCommand::ApplySemanticAction { .. })
                || prepared.as_ref().is_none_or(|plan| {
                    !plan.change.operations().is_empty()
                        || !plan.change.forward_changes().is_empty()
                        || !plan.change.reverse_changes().is_empty()
                })
            {
                return self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "invalid internal no-op review",
                    ),
                );
            }
            return self.accept_noop(request);
        }
        // Prepare once before the edit-sequence/recovery allocation. A proven
        // no-op remains legal even when the next mutation sequence is exhausted.
        let incremental = if matches!(command.command, ProjectCommand::ApplySemanticAction { .. })
            && prepared.is_none()
        {
            match self
                .prepare_incremental_edit(command, request.expected)
                .await
            {
                Ok(Some(edit)) if edit.no_op => return self.accept_noop(request),
                Ok(edit) => edit,
                Err(error) => return self.edit_failure(command, error),
            }
        } else {
            None
        };
        let fallback = if matches!(command.command, ProjectCommand::ApplySemanticAction { .. })
            && prepared.is_none()
            && incremental.is_none()
        {
            let mut next_ids = self.ids.clone();
            let change = match self.prepare_change_set(command, &mut next_ids).await {
                Ok(change) => change,
                Err(error) => return self.edit_failure(command, error),
            };
            if change.is_verified_domain_noop() {
                if let Err(error) = self.authorize_change_set(&command.principal, &change, false) {
                    return self.edit_failure(command, error);
                }
                return self.accept_noop(request);
            }
            Some((change, next_ids))
        } else {
            None
        };
        let Some(next_seq) = self.edit_seq.checked_add(1) else {
            return self.edit_failure(
                command,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "session edit sequence exhausted",
                ),
            );
        };
        let recovery_seed =
            (self.recovery_log.is_none() && self.recovery_pending.is_empty()).then(|| {
                let mut span = crate::diagnostics::ProjectPerformanceSpan::start(
                    crate::diagnostics::ProjectPerformanceStage::HistorySeedCapture,
                    Some(command.command_id),
                );
                // One owning immutable root handle; no entry enumeration or
                // operation/document clone occurs at acceptance.
                span.set_work(crate::diagnostics::ProjectPerformanceWork {
                    items: 1,
                    ..Default::default()
                });
                self.history.clone()
            });
        let mut nonundo_change = None;
        let (changes, recovery_frame) = match &command.command {
            ProjectCommand::ApplySemanticAction { .. } if prepared.is_none() => {
                if let Some(mut change) = incremental {
                    change.change = match change
                        .change
                        .with_fresh_entry_producer(original_producer.clone())
                    {
                        Ok(change) => change,
                        Err(error) => return self.edit_failure(command, error),
                    };
                    let next_epoch = match self.state_epoch.checked_add(1) {
                        Some(epoch) => epoch,
                        None => {
                            return self.edit_failure(
                                command,
                                ProjectCommandError::new(
                                    ProjectErrorCode::RevisionOverflow,
                                    "state epoch exhausted",
                                ),
                            );
                        }
                    };
                    let changes = change.change.forward_changes().to_vec();
                    let recovery_frame = PendingRecoveryFrame::from_domain_delta(
                        next_seq,
                        command.command_id,
                        change.change.operations(),
                        false,
                    )
                    .map(|frame| frame.with_history_execute(&change.change));
                    let published = self.published_state.is_none().then(|| self.state.clone());
                    let prepared = if let Some((asset, baseline)) = change.baseline {
                        let mut candidate = self.state.clone();
                        candidate
                            .working_copies
                            .get_mut(&asset)
                            .expect("same cold asset")
                            .bytes = baseline;
                        let prepared = match self
                            .history
                            .prepare_execute(&mut candidate, change.change)
                        {
                            Ok(prepared) => prepared,
                            Err(error) => return self.edit_failure(command, history_error(error)),
                        };
                        if let Err(error) = require_history_source(&self.history, &prepared) {
                            return self.edit_failure(command, error);
                        }
                        self.state = candidate;
                        prepared
                    } else {
                        match self.history.prepare_execute(&mut self.state, change.change) {
                            Ok(prepared) => prepared,
                            Err(error) => return self.edit_failure(command, history_error(error)),
                        }
                    };
                    if let Some(published) = published {
                        self.published_state = Some(published);
                    }
                    self.state_epoch = next_epoch;
                    // Hot prepare may apply directly to state; exclusive &mut
                    // Session and no await/history mutation between preparation
                    // and this commit preserve the exact source root. The cold
                    // candidate branch checked it before installing its state.
                    self.history
                        .commit_prepared::<ProjectResourceState>(prepared);
                    (changes, recovery_frame)
                } else {
                    let (change, next_ids) = fallback.expect("prepared semantic fallback");
                    if let Err(error) = self.validate_change_documents(&change).await {
                        return self.edit_failure(command, error);
                    }
                    for requirement in change.authorization_requirements(false) {
                        if let Err(error) =
                            self.authorize_requirement(&command.principal, requirement)
                        {
                            return self.edit_failure(command, error);
                        }
                    }
                    let change = match change.with_fresh_entry_producer(original_producer.clone()) {
                        Ok(change) => change,
                        Err(error) => return self.edit_failure(command, error),
                    };
                    let changes = change.forward_changes().to_vec();
                    let mut candidate = self.state.clone();
                    let prepared = match self.history.prepare_execute(&mut candidate, change) {
                        Ok(prepared) => prepared,
                        Err(error) => return self.edit_failure(command, history_error(error)),
                    };
                    if let Err(error) = self.validate_entrypoint_transition(&self.state, &candidate)
                    {
                        return self.edit_failure(command, error);
                    }
                    let recovery_frame = PendingRecoveryFrame::from_author_transition(
                        next_seq,
                        command.command_id,
                        &self.state,
                        &candidate,
                        prepared.operation_for_acceptance().operations(),
                    )
                    .map(|frame| frame.with_history_execute(prepared.operation_for_acceptance()));
                    if let Err(error) = require_history_source(&self.history, &prepared) {
                        return self.edit_failure(command, error);
                    }
                    if self.published_state.is_none() {
                        self.published_state = Some(self.state.clone());
                    }
                    self.install_state(candidate, self.revision);
                    self.history
                        .commit_prepared::<ProjectResourceState>(prepared);
                    self.ids = next_ids;
                    (changes, recovery_frame)
                }
            }
            ProjectCommand::Undo | ProjectCommand::Redo => {
                let undo = matches!(command.command, ProjectCommand::Undo);
                let frozen_step = if reviewed_author {
                    prepared.take().map(|plan| plan.change)
                } else {
                    None
                };
                let current_step = if undo {
                    self.history.next_undo()
                } else {
                    self.history.next_redo()
                };
                let Some(step) = frozen_step.as_ref().or(current_step) else {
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
                if reviewed_author && current_step.is_none_or(|current| current.id != step.id) {
                    return self.edit_failure(
                        command,
                        ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "reviewed history target changed",
                        ),
                    );
                }
                if let Err(error) =
                    self.authorize_history_change_set(&command.principal, step, undo)
                {
                    return self.edit_failure(command, error);
                }
                if reviewed_author {
                    let mut candidate = self.state.clone();
                    if let Some(bases) = &reviewed_bases {
                        for (asset, base) in bases {
                            let Some(actual) = candidate.working_copies.get_mut(asset) else {
                                return self.edit_failure(
                                    command,
                                    ProjectCommandError::new(
                                        ProjectErrorCode::RevisionConflict,
                                        "reviewed history before-body missing",
                                    ),
                                );
                            };
                            if actual.domain != base.domain
                                || actual.revision != base.revision
                                || actual.dirty != base.dirty
                                || actual.bytes != base.bytes
                            {
                                return self.edit_failure(
                                    command,
                                    ProjectCommandError::new(
                                        ProjectErrorCode::RevisionConflict,
                                        "reviewed history before-body changed",
                                    ),
                                );
                            }
                            actual.bytes = base.bytes.clone();
                        }
                    }
                    let mut original = step.clone();
                    if let Err(error) = if undo {
                        db::ReversibleOperation::revert(&mut original, &mut candidate)
                    } else {
                        db::ReversibleOperation::apply(&mut original, &mut candidate)
                    } {
                        return self.edit_failure(command, operation_error(error));
                    }
                    if let Err(error) = candidate
                        .retain_published_history(
                            self.published_state.as_ref().unwrap_or(&self.state),
                        )
                        .map_err(operation_error)
                        .and_then(|_| self.check_review_body_budget(&candidate))
                    {
                        return self.edit_failure(command, error);
                    }
                    if let Err(error) = self
                        .validate_candidate_relations(
                            &command.principal,
                            &candidate,
                            &Default::default(),
                            &cell_storage::OperationContext::default(),
                        )
                        .await
                    {
                        return self.edit_failure(command, error);
                    }
                    let frame = if step.is_domain_delta() {
                        PendingRecoveryFrame::from_domain_delta(
                            next_seq,
                            command.command_id,
                            step.operations(),
                            undo,
                        )
                    } else {
                        PendingRecoveryFrame::from_author_transition(
                            next_seq,
                            command.command_id,
                            &self.state,
                            &candidate,
                            step.operations(),
                        )
                    }
                    .map(|frame| frame.with_history_move(step.id, undo));
                    if let Err(error) = frame.as_ref().map_err(Clone::clone).and_then(|frame| {
                        frame
                            .clone()
                            .with_history_seed(recovery_seed.clone())
                            .to_storage_frame()
                            .map(|_| ())
                    }) {
                        return self.edit_failure(
                            command,
                            ProjectCommandError::new(
                                ProjectErrorCode::BudgetExceeded,
                                error.to_string(),
                            ),
                        );
                    }
                    if let Some(expected_head) = &reviewed_head {
                        let publisher = crate::publication::ProjectPublisher::new(
                            crate::staging::BorrowedStorage(&self.storage),
                        );
                        if !matches!(publisher.head().await, Ok(Some(head)) if &head == expected_head)
                        {
                            return self.edit_failure(
                                command,
                                ProjectCommandError::new(
                                    ProjectErrorCode::RevisionConflict,
                                    "history review source changed before installation",
                                ),
                            );
                        }
                    }
                    let changes = if undo {
                        step.reverse_changes()
                    } else {
                        step.forward_changes()
                    }
                    .to_vec();
                    if self.published_state.is_none() {
                        self.published_state = Some(self.state.clone());
                    }
                    self.install_state(candidate, self.revision);
                    if undo {
                        self.history.commit_undo::<ProjectResourceState>();
                    } else {
                        self.history.commit_redo::<ProjectResourceState>();
                    }
                    (changes, frame)
                } else if step.is_domain_delta() {
                    let [
                        crate::ProjectResourceOperation::ApplyDomainDelta {
                            asset,
                            schema,
                            delta,
                            ..
                        },
                    ] = step.operations()
                    else {
                        unreachable!("domain history contains one delta")
                    };
                    let asset = *asset;
                    // SetWorkingCopy history and deserialized bodies are byte-backed.
                    // Reopen that same author image before replaying a typed delta.
                    let body = match self
                        .prepare_history_body(&command.principal, asset, schema, delta)
                        .await
                    {
                        Ok(body) => body,
                        Err(error) => return self.edit_failure(command, error),
                    };
                    let Some(next_epoch) = self.state_epoch.checked_add(1) else {
                        return self.edit_failure(
                            command,
                            ProjectCommandError::new(
                                ProjectErrorCode::RevisionOverflow,
                                "state epoch exhausted",
                            ),
                        );
                    };
                    let changes = if undo {
                        step.reverse_changes()
                    } else {
                        step.forward_changes()
                    }
                    .to_vec();
                    let recovery_frame = PendingRecoveryFrame::from_domain_delta(
                        next_seq,
                        command.command_id,
                        step.operations(),
                        undo,
                    )
                    .map(|frame| frame.with_history_move(step.id, undo));
                    let published = self.published_state.is_none().then(|| self.state.clone());
                    let previous_body = std::mem::replace(
                        &mut self
                            .state
                            .working_copies
                            .get_mut(&asset)
                            .expect("checked copy")
                            .bytes,
                        body,
                    );
                    let moved = if undo {
                        self.history.prepare_undo(&mut self.state)
                    } else {
                        self.history.prepare_redo(&mut self.state)
                    };
                    if let Err(error) = moved {
                        self.state
                            .working_copies
                            .get_mut(&asset)
                            .expect("checked copy")
                            .bytes = previous_body;
                        return self.edit_failure(command, history_error(error));
                    }
                    if let Some(published) = published {
                        self.published_state = Some(published);
                    }
                    self.state_epoch = next_epoch;
                    if undo {
                        self.history.commit_undo::<ProjectResourceState>();
                    } else {
                        self.history.commit_redo::<ProjectResourceState>();
                    }
                    (changes, recovery_frame)
                } else {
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
                    if let Err(error) = candidate.retain_published_history(
                        self.published_state.as_ref().unwrap_or(&self.state),
                    ) {
                        return self.edit_failure(command, operation_error(error));
                    }
                    if let Err(error) = self.validate_entrypoint_transition(&self.state, &candidate)
                    {
                        return self.edit_failure(command, error);
                    }
                    let recovery_frame = PendingRecoveryFrame::from_author_transition(
                        next_seq,
                        command.command_id,
                        &self.state,
                        &candidate,
                        step.operations(),
                    )
                    .map(|frame| frame.with_history_move(step.id, undo));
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
            }
            _ if super::session_catalog::accepts_catalog(&command.command)
                || prepared.is_some() =>
            {
                use db::ReversibleOperation;
                let mut ids = self.ids.clone();
                let (mut change, import) = if let Some(plan) = prepared.take() {
                    ids = plan.next_ids;
                    (plan.change, plan.import)
                } else {
                    match self.prepare_accepted_catalog(command, &mut ids).await {
                        Ok(change) => (change, None),
                        Err(error) => return self.edit_failure(command, error),
                    }
                };
                let no_history = matches!(command.command, ProjectCommand::CreateCheckpoint { .. });
                change = match change.with_fresh_entry_producer(original_producer.clone()) {
                    Ok(change) => change,
                    Err(error) => return self.edit_failure(command, error),
                };
                let changes = change.forward_changes().to_vec();
                if import.is_some()
                    && let Err(error) = super::asset_query::bounded_json(
                        &changes,
                        PROJECT_SESSION_IMPORT_MAX_RECEIPT_BYTES - 64 * 1024,
                    )
                {
                    return self.edit_failure(command, error);
                }
                let mut candidate = self.state.clone();
                if let Some(bases) = &reviewed_bases {
                    for (asset, base) in bases {
                        let Some(actual) = candidate.working_copies.get_mut(asset) else {
                            return self.edit_failure(
                                command,
                                ProjectCommandError::new(
                                    ProjectErrorCode::RevisionConflict,
                                    "reviewed typed base missing",
                                ),
                            );
                        };
                        if actual.domain != base.domain
                            || actual.revision != base.revision
                            || actual.dirty != base.dirty
                            || actual.bytes != base.bytes
                        {
                            return self.edit_failure(
                                command,
                                ProjectCommandError::new(
                                    ProjectErrorCode::RevisionConflict,
                                    "reviewed typed before-body changed",
                                ),
                            );
                        }
                        actual.bytes = base.bytes.clone();
                    }
                }
                let prepared = if no_history {
                    if let Err(error) = change.apply(&mut candidate) {
                        return self.edit_failure(command, operation_error(error));
                    }
                    None
                } else {
                    match self.history.prepare_execute(&mut candidate, change.clone()) {
                        Ok(prepared) => Some(prepared),
                        Err(error) => return self.edit_failure(command, history_error(error)),
                    }
                };
                if reviewed_author && let Err(error) = self.check_review_body_budget(&candidate) {
                    return self.edit_failure(command, error);
                }
                if let Err(error) = candidate.validate() {
                    return self.edit_failure(command, operation_error(error));
                }
                let frame = if reviewed_author && change.is_domain_delta() {
                    PendingRecoveryFrame::from_domain_delta(
                        next_seq,
                        command.command_id,
                        change.operations(),
                        false,
                    )
                } else {
                    PendingRecoveryFrame::from_author_transition(
                        next_seq,
                        command.command_id,
                        &self.state,
                        &candidate,
                        change.operations(),
                    )
                }
                .map(|frame| {
                    if no_history {
                        frame.with_checkpoint(&change)
                    } else {
                        frame.with_history_execute(&change)
                    }
                });
                // Fail before acceptance if a new Catalog frame cannot be recovered.
                if let Err(error) = frame.as_ref().map_err(Clone::clone).and_then(|frame| {
                    let (frame, _) = frame
                        .clone()
                        .with_history_seed(recovery_seed.clone())
                        .to_storage_frame()?;
                    let bytes =
                        serde_json::to_vec(&frame).map_err(|_| RecoveryLogError::Corrupt)?;
                    if bytes.len() > crate::session_recovery::MAX_RECOVERY_FRAME_BYTES {
                        return Err(RecoveryLogError::Budget);
                    }
                    Ok(())
                }) {
                    return self.edit_failure(
                        command,
                        ProjectCommandError::new(
                            ProjectErrorCode::BudgetExceeded,
                            error.to_string(),
                        ),
                    );
                }
                if reviewed_author {
                    let objects = change.new_objects();
                    if let Err(error) = self
                        .validate_candidate_relations(
                            &command.principal,
                            &candidate,
                            &objects,
                            &cell_storage::OperationContext::default(),
                        )
                        .await
                    {
                        return self.edit_failure(command, error);
                    }
                }
                if let Err(error) = self.stage_accepted_objects(&change, &candidate).await {
                    return self.edit_failure(command, error);
                }
                if let Some(prepared) = &prepared
                    && let Err(error) = require_history_source(&self.history, prepared)
                {
                    return self.edit_failure(command, error);
                }
                // Exclusive &mut Session is retained through seal consumption,
                // final Head read and installation; none mutates history. The
                // deferred review's original state-epoch/edit CAS was checked by
                // apply_prepared_session_edit before this fresh history prepare.
                if let Some(import) = import {
                    // Recheck cancellation and exact live seal after object staging.
                    if let Err(error) = import.context.check(0) {
                        return self.edit_failure(command, persistence_error(error.into()));
                    }
                    if let Err(error) = self.consume_import_seal(&import.seal, &command.principal) {
                        return self.edit_failure(command, import_prepare::import_error(error));
                    }
                }
                if let Some(expected_head) = reviewed_head {
                    let publisher = crate::publication::ProjectPublisher::new(
                        crate::staging::BorrowedStorage(&self.storage),
                    );
                    if !matches!(publisher.head().await, Ok(Some(head)) if head == expected_head) {
                        return self.edit_failure(
                            command,
                            ProjectCommandError::new(
                                ProjectErrorCode::RevisionConflict,
                                "Head changed before reviewed author installation",
                            ),
                        );
                    }
                }
                if self.published_state.is_none() {
                    self.published_state = Some(self.state.clone());
                }
                self.install_state(candidate, self.revision);
                if let Some(prepared) = prepared {
                    self.history
                        .commit_prepared::<ProjectResourceState>(prepared);
                } else {
                    nonundo_change = Some(change);
                }
                self.ids = ids;
                (changes, frame)
            }
            _ => {
                return self.edit_failure(
                    command,
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "command has no accepted-root implementation; original author state retained",
                    ),
                );
            }
        };
        let recovery_frame = recovery_frame.map(|frame| frame.with_history_seed(recovery_seed));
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
        if let Some(change) = nonundo_change {
            self.record_session_checkpoint_save_edit(&change, &receipt);
        } else {
            self.record_session_save_edit(command, &receipt);
        }
        self.record_recovery_frame(recovery_frame, &mut receipt.diagnostics);
        self.remember_edit_receipt(request, &receipt);
        receipt
    }

    #[cfg(feature = "memory-first-authoring")]
    fn accept_noop(&mut self, request: &ProjectSessionEditRequest) -> ProjectSessionEditResult {
        let receipt = ProjectSessionEditResult {
            command_id: request.command.command_id,
            status: ProjectSessionEditStatus::AcceptedInSession,
            published_revision: self.revision,
            from: self.edit_cursor(),
            to: self.edit_cursor(),
            changes: Vec::new(),
            history: self.history_state(),
            diagnostics: Vec::new(),
        };
        self.prepared_outcomes.remember_noop(
            &request.command,
            &self.validated(&request.command),
            self.edit_cursor(),
        );
        self.remember_edit_receipt(request, &receipt);
        receipt
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) fn remember_edit_receipt(
        &mut self,
        request: &ProjectSessionEditRequest,
        receipt: &ProjectSessionEditResult,
    ) {
        let command_id = request.command.command_id;
        self.freeze_session_delivery_reference(receipt);
        self.edit_receipts
            .insert(command_id, (request.clone(), receipt.clone(), None));
        self.accepted_edit_ids.insert(command_id);
        self.edit_receipt_order.push_back(command_id);
        while self.edit_receipt_order.len() > MAX_EDIT_RECEIPTS {
            if let Some(oldest) = self.edit_receipt_order.pop_front() {
                self.edit_receipts.remove(&oldest);
                self.edit_delivery_refs.remove(&oldest);
            }
        }
        self.prune_retained_result_documents();
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) fn require_delta_capabilities(
        &self,
        adapter: &dyn ProjectDomainAdapter,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if adapter
            .required_capabilities_for_delta(delta)
            .iter()
            .any(|required| {
                !self
                    .required_capabilities
                    .iter()
                    .any(|actual| actual == required)
            })
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "persistent domain delta requires explicit project capability migration",
            ));
        }
        Ok(())
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) async fn prepare_history_body(
        &self,
        principal: &cell_permission::PrincipalContext,
        asset: db::AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<crate::ProjectDocumentBytes, ProjectCommandError> {
        let adapter = self.adapter_for(asset)?;
        self.require_delta_capabilities(adapter.as_ref(), delta)?;
        let copy = self.state.working_copies.get(&asset).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "incremental history body missing",
            )
        })?;
        if adapter.working_state_schema() != Some(schema)
            || copy.domain != adapter.domain().as_str()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "incremental history codec changed",
            ));
        }
        let bytes = if let Some(body) = copy.bytes.working_state() {
            if body.schema() != schema {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "incremental history codec changed",
                ));
            }
            copy.bytes.clone()
        } else {
            const MAX_BODY_BYTES: u64 = 64 * 1024 * 1024;
            if copy.bytes.size_upper_bound() as u64 > MAX_BODY_BYTES {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "incremental history body exceeds budget",
                ));
            }
            let baseline = copy.bytes.as_ref();
            adapter.validate_document(baseline)?;
            let context = cell_storage::OperationContext::default().with_budget(MAX_BODY_BYTES);
            let evidence = crate::domain_relations::validate_document(
                &self.storage,
                &self.state,
                principal,
                &self.domain_adapters,
                asset,
                baseline,
                &Default::default(),
                &context,
            )
            .await?;
            crate::domain_relations::verify_stored_objects(
                &self.storage,
                &evidence.objects,
                &context,
            )
            .await?;
            let body = adapter
                .open_working_state(asset, baseline)?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "incremental history codec unavailable",
                    )
                })?;
            if body.schema() != schema {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "incremental history codec changed",
                ));
            }
            if body.encoded_size_upper_bound() as u64 > MAX_BODY_BYTES {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "incremental history body exceeds budget",
                ));
            }
            crate::ProjectDocumentBytes::with_baseline(body, baseline.clone())
        };
        crate::transaction::validate_domain_reference_list(
            &self.state,
            principal,
            bytes
                .working_state()
                .expect("checked history body")
                .referenced_assets(),
        )?;
        Ok(bytes)
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) async fn prepare_incremental_edit(
        &mut self,
        command: &ProjectCommandRequest,
        source_cursor: ProjectEditCursor,
    ) -> Result<Option<PreparedIncrementalEdit>, ProjectCommandError> {
        use crate::diagnostics::{
            ProjectPerformanceSpan, ProjectPerformanceStage, ProjectTypedAdmission,
        };
        let mut span = ProjectPerformanceSpan::start(
            ProjectPerformanceStage::TypedAdmission,
            Some(command.command_id),
        );
        let ProjectCommand::ApplySemanticAction { asset, request } = &command.command else {
            return Ok(None);
        };
        self.authorize_requirement(
            &command.principal,
            &crate::AuthorizationRequirement::asset(
                &self.state.catalog,
                "project.domain.edit",
                *asset,
            ),
        )?;
        let adapter = self.adapter_for(*asset)?;
        if !adapter.supports_incremental_action(request) {
            span.set_typed_admission(ProjectTypedAdmission::UnsupportedAction);
            return Ok(None);
        }
        let Some(schema) = adapter.working_state_schema() else {
            span.set_typed_admission(ProjectTypedAdmission::MissingSchema);
            return Ok(None);
        };
        let Some(copy) = self.state.working_copies.get(asset) else {
            span.set_typed_admission(ProjectTypedAdmission::MissingWorkingCopy);
            return Ok(None);
        };
        if copy.domain != adapter.domain().as_str() {
            span.set_typed_admission(ProjectTypedAdmission::DomainMismatch);
            return Ok(None);
        }
        let mut cold_baseline = None;
        if copy
            .bytes
            .working_state()
            .is_none_or(|state| state.schema() != schema)
        {
            // Cold initialization validates the existing body and its complete sources once.
            // The byte adapter remains the explicit fallback for unsupported document shapes.
            let _cold = ProjectPerformanceSpan::start(
                ProjectPerformanceStage::TypedColdOpen,
                Some(command.command_id),
            );
            let bytes = copy.bytes.as_ref().clone();
            let Some(state) = adapter.open_working_state(*asset, &bytes)? else {
                span.set_typed_admission(ProjectTypedAdmission::UnsupportedDocument);
                return Ok(None);
            };
            let descriptors = crate::domain_relations::resolve_action_sources(
                &self.storage,
                &self.state,
                &command.principal,
                &self.domain_adapters,
                crate::domain_relations::DomainSourceDocument {
                    adapter: adapter.as_ref(),
                    asset: *asset,
                    bytes: &bytes,
                },
                request,
                &cell_storage::OperationContext::default().with_budget(64 * 1024 * 1024),
            )
            .await?;
            if adapter.validate_relations(*asset, &bytes, &descriptors)?
                != crate::ProjectDomainRelationCheck::Complete
            {
                span.set_typed_admission(ProjectTypedAdmission::IncompleteRelations);
                return Ok(None);
            }
            cold_baseline = Some(crate::ProjectDocumentBytes::with_baseline(state, bytes));
        }
        let copy = &self.state.working_copies[asset];
        let root = cold_baseline.as_ref().unwrap_or(&copy.bytes);
        let body = root.working_state().expect("initialized typed body");
        crate::transaction::validate_domain_reference_list(
            &self.state,
            &command.principal,
            body.referenced_assets(),
        )?;
        let prepare_context = crate::ProjectDomainPrepareContext::new(
            self.state.catalog.project_id,
            *asset,
            command.command_id,
            source_cursor,
        );
        let Some(applied) = body.prepare_action_with_context(
            *asset,
            copy.revision,
            request,
            Some(&prepare_context),
        )?
        else {
            span.set_typed_admission(ProjectTypedAdmission::UnsupportedTransition);
            return Ok(None);
        };
        if crate::domain::verified_noop_action(
            body.as_ref(),
            *asset,
            copy.revision,
            request,
            &applied,
        )? {
            let change = ProjectChangeSet::from_verified_domain_noop(
                db::ChangeSetId::from_raw(command.command_id.into_raw()),
                &command.label,
                &self.state.catalog,
                *asset,
            )
            .with_source_reads(
                &self.state.catalog,
                body.referenced_assets()
                    .iter()
                    .map(|reference| reference.asset),
            );
            self.authorize_change_set(&command.principal, &change, false)?;
            span.set_typed_admission(ProjectTypedAdmission::VerifiedNoop);
            return Ok(Some(PreparedIncrementalEdit {
                change,
                no_op: true,
                baseline: None,
            }));
        }
        if adapter
            .required_capabilities_for_delta(&applied.delta)
            .iter()
            .any(|required| {
                !self
                    .required_capabilities
                    .iter()
                    .any(|actual| actual == required)
            })
        {
            // An unchanged v1 project remains on its registered byte adapter path.
            // Never install or persist the new delta before explicit migration.
            span.set_typed_admission(ProjectTypedAdmission::UnsupportedTransition);
            return Ok(None);
        }
        span.set_typed_admission(ProjectTypedAdmission::Typed);
        let before = crate::session_recovery::RecoveryCopyMeta::from(copy);
        let after = crate::session_recovery::RecoveryCopyMeta {
            domain: copy.domain.clone(),
            revision: copy.revision.checked_add(1).ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "author revision exhausted",
                )
            })?,
            dirty: true,
        };
        let operation = crate::ProjectResourceOperation::ApplyDomainDelta {
            asset: *asset,
            schema: schema.into(),
            before,
            after,
            delta: applied.delta.clone(),
            reversed: false,
        };
        let change = ProjectChangeSet::from_domain_delta(
            cell_id::SystemIdGenerator.generate::<db::ChangeSetId>(),
            &command.label,
            &self.state.catalog,
            operation,
            *asset,
            applied,
        )
        .with_source_reads(
            &self.state.catalog,
            body.referenced_assets()
                .iter()
                .map(|reference| reference.asset),
        );
        self.authorize_change_set(&command.principal, &change, false)?;
        Ok(Some(PreparedIncrementalEdit {
            change,
            no_op: false,
            baseline: cold_baseline.map(|body| (*asset, body)),
        }))
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(super) fn edit_failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectSessionEditResult {
        if error.code == ProjectErrorCode::ResultDetailsExpired {
            if let Some(fact) = self
                .reference
                .as_ref()
                .and_then(|runtime| runtime.result_facts.get(&request.command_id))
            {
                return self.expired_author_result(fact);
            }
        }
        let status = match error.code {
            ProjectErrorCode::ResultDetailsExpired => {
                ProjectSessionEditStatus::ResultDetailsExpired
            }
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
        let target = self.recovery_flush_target();
        let mut snapshot = self.freeze_recovery_batch_through(&target)?;
        for _ in 0..=256 {
            let Some(batch) = snapshot else {
                if self.recovery_flush_reached(&target)? {
                    return Ok(self.recovery_synced_seq);
                }
                return Err(RecoveryLogError::Precondition);
            };
            let prepared = batch.prepare()?;
            prepared.persist(&self.storage).await?;
            let through = self.ack_recovery_batch(prepared)?;
            if self.recovery_flush_reached(&target)? {
                return Ok(through);
            }
            snapshot = self.freeze_recovery_batch_through(&target)?;
        }
        Err(RecoveryLogError::Budget)
    }

    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn recovery_flush_target(&self) -> crate::session_recovery::RecoveryFlushTarget {
        crate::session_recovery::RecoveryFlushTarget {
            binding: self.prepared_outcomes.source_binding(),
            cursor: self.edit_cursor(),
            reference: self.reference.as_ref().map(|runtime| {
                (
                    runtime.project,
                    runtime.head.head.root_view.wal_epoch,
                    runtime.sequence,
                )
            }),
        }
    }
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn recovery_flush_reached(
        &self,
        target: &crate::session_recovery::RecoveryFlushTarget,
    ) -> Result<bool, RecoveryLogError> {
        if !target
            .binding
            .ptr_eq(&self.prepared_outcomes.source_binding())
            || target.cursor.session != self.edit_session
        {
            return Err(RecoveryLogError::Precondition);
        }
        match (&self.reference, target.reference) {
            (Some(runtime), Some((project, epoch, sequence)))
                if runtime.project == project && runtime.head.head.root_view.wal_epoch == epoch =>
            {
                Ok(runtime.head.head.root_view.last_sequence >= sequence)
            }
            (None, None) => Ok(self.recovery_synced_seq >= target.cursor.seq),
            _ => Err(RecoveryLogError::Precondition),
        }
    }
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn freeze_recovery_batch_through(
        &self,
        target: &crate::session_recovery::RecoveryFlushTarget,
    ) -> Result<Option<crate::session_recovery::SessionRecoverySnapshot>, RecoveryLogError> {
        let reached = self.recovery_flush_reached(target)?;
        let snapshot =
            self.freeze_recovery_batch_limit(target.reference.map(|(_, _, sequence)| sequence))?;
        if snapshot.is_none() && !reached {
            return Err(RecoveryLogError::Precondition);
        }
        Ok(snapshot)
    }

    /// Freeze shared images while holding the Session lock; patching and encoding
    /// can then run on a separate worker while later EditSeq values are accepted.
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) fn freeze_recovery_batch(
        &self,
    ) -> Result<Option<crate::session_recovery::SessionRecoverySnapshot>, RecoveryLogError> {
        self.freeze_recovery_batch_limit(None)
    }
    #[cfg(feature = "memory-first-authoring")]
    fn freeze_recovery_batch_limit(
        &self,
        through_limit: Option<u64>,
    ) -> Result<Option<crate::session_recovery::SessionRecoverySnapshot>, RecoveryLogError> {
        if let Some(reference) = &self.reference {
            return reference
                .freeze_flush(
                    &self.state,
                    &self.history,
                    &self.domain_adapters,
                    self.edit_cursor(),
                    through_limit,
                )
                .map(|snapshot| {
                    snapshot.map(crate::session_recovery::SessionRecoverySnapshot::Reference)
                })
                .map_err(RecoveryLogError::Reference);
        }
        self.freeze_legacy_recovery_batch()
            .map(|s| s.map(crate::session_recovery::SessionRecoverySnapshot::Legacy))
    }
    #[cfg(feature = "memory-first-authoring")]
    fn freeze_legacy_recovery_batch(
        &self,
    ) -> Result<Option<RecoveryBatchSnapshot>, RecoveryLogError> {
        let mut performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::RecoveryFreeze,
            None,
        );
        if let Some(frame) = self.recovery_pending.last() {
            performance.set_recovery_cursor(ProjectEditCursor {
                session: self.edit_session,
                seq: frame.seq(),
            });
        }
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
    pub(crate) fn ack_recovery_batch<P: Into<crate::session_recovery::SessionPreparedRecovery>>(
        &mut self,
        prepared: P,
    ) -> Result<u64, RecoveryLogError> {
        match prepared.into() {
            crate::session_recovery::SessionPreparedRecovery::Reference(prepared) => {
                let reference = self
                    .reference
                    .as_mut()
                    .ok_or(RecoveryLogError::Precondition)?;
                if reference.project != self.state.catalog.project_id
                    || reference.head.head.root_view.wal_epoch != self.edit_session
                {
                    return Err(RecoveryLogError::Precondition);
                }
                let through = reference
                    .ack_flush(prepared)
                    .map_err(RecoveryLogError::Reference)?;
                // Another observer may already have installed later jobs from
                // this same epoch before this observer consumes an old ACK.
                // Join only the validated confirmation, never the request's
                // target or a cursor from a different owning Session/epoch.
                self.recovery_synced_seq = self.recovery_synced_seq.max(through);
                self.last_publication = Some(self.reference_publication_receipt());
                Ok(self.recovery_synced_seq)
            }
            crate::session_recovery::SessionPreparedRecovery::Legacy(prepared) => {
                self.ack_legacy_recovery_batch(prepared)
            }
        }
    }
    #[cfg(feature = "memory-first-authoring")]
    fn ack_legacy_recovery_batch(
        &mut self,
        prepared: PreparedRecoveryBatch,
    ) -> Result<u64, RecoveryLogError> {
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::RecoveryAck,
            None,
        )
        .with_recovery_cursor(ProjectEditCursor {
            session: prepared.log.header.session,
            seq: prepared.through_seq,
        });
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

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "session_publication_state_tests.rs"]
mod session_publication_state_tests;
