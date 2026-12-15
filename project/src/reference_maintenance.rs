//! Preterminal maintenance continuation over the same owning Session/request.
//! No new CID, author revision or writable shadow Session is created.
use super::*;
use crate::ProjectCommandId;
use crate::reference_format as refs;
#[derive(Clone)]
pub(crate) struct ReferenceMaintenanceTicket {
    binding: std::sync::Weak<()>,
    pub(crate) command_id: ProjectCommandId,
    input: db::BlobId,
    // 维护只重验原接受事实；派生投影完成不改变同一作者来源。
    live_source: refs::LiveSource,
    sequence: u64,
    cursor: ProjectEditCursor,
    epoch: u64,
    allocation: u64,
    policy: u64,
    history: OperationHistory<ProjectChangeSet>,
}
pub(crate) enum ReferencePrepareStep<G> {
    Resource {
        task: super::reference_resource_prepare::ReferenceResourceTask,
    },
    Ready(crate::ProjectPreparedSessionEdit<G>),
    History {
        candidate: super::reference_session::ReferenceSemanticCandidate<G>,
        task: refs::HistoryAdmissionTask,
    },
    Project {
        prepared: crate::ProjectPreparedSessionEdit<G>,
        task: refs::FrozenPrefixProjection,
    },
    Maintenance {
        ticket: ReferenceMaintenanceTicket,
        prepared: Option<crate::ProjectPreparedSessionEdit<G>>,
    },
}
impl ReferenceMaintenanceTicket {
    pub(crate) fn live_source(&self) -> &refs::LiveSource {
        &self.live_source
    }
}

// 每轮 History drive 内部逐步让出；此界仅统计完成后的 trim/维护续接。
// 最多淘汰原历史的 1000 项，另保原 pending 维护与精确投影的有限轮次。
pub(crate) const MAX_REFERENCE_PREPARE_CONTINUATIONS: u64 = refs::HISTORY_COUNT + 514;
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(crate) fn reference_failure_result(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectSessionEditResult {
        self.edit_failure(request, error)
    }
    pub(crate) fn reference_cached_edit(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Option<ProjectSessionEditResult> {
        self.edit_receipts
            .get(&request.command.command_id)
            .map(|(original, result, _)| {
                if original == request {
                    result.clone()
                } else {
                    self.edit_failure(
                        &request.command,
                        refs::invalid("command ID reused with different original input"),
                    )
                }
            })
    }
    pub(crate) fn capture_reference_maintenance(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<ReferenceMaintenanceTicket, ProjectCommandError> {
        let effective = self.session_edit_command(&request.command, request.expected)?;
        self.validate_request(effective.as_ref())?;
        self.authorize(&request.command.principal, "project.view")?;
        if request.expected != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "maintenance original cursor changed",
            ));
        }
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference maintenance source missing"))?;
        if runtime
            .lane
            .lock()
            .map_err(|_| refs::invalid("publication lane poisoned"))?
            .uncertain()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "original publication requires explicit reconciliation",
            ));
        }
        Ok(ReferenceMaintenanceTicket {
            binding: self.prepared_outcomes.source_binding(),
            command_id: request.command.command_id,
            input: refs::author_binding(request, &mut refs::Budget::hot())?,
            live_source: runtime.live_source(),
            sequence: runtime.sequence,
            cursor: self.edit_cursor(),
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy: self.entrypoint_policy_generation,
            history: self.history.clone(),
        })
    }
    pub(crate) fn validate_reference_maintenance(
        &self,
        ticket: &ReferenceMaintenanceTicket,
        request: &ProjectSessionEditRequest,
    ) -> Result<(), ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference maintenance source missing"))?;
        refs::require(
            ticket
                .binding
                .ptr_eq(&self.prepared_outcomes.source_binding())
                && ticket.command_id == request.command.command_id
                && ticket.input == refs::author_binding(request, &mut refs::Budget::hot())?
                && ticket.live_source == runtime.live_source()
                && ticket.sequence == runtime.sequence
                && ticket.cursor == self.edit_cursor()
                && request.expected == ticket.cursor
                && ticket.epoch == self.state_epoch
                && ticket.allocation == self.review_allocation_epoch
                && ticket.policy == self.entrypoint_policy_generation
                && ticket.history.shares_root_with(&self.history),
            "maintenance original source changed",
        )
        .map_err(|_| {
            ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "maintenance original source changed; request was not accepted",
            )
        })?;
        let effective = self.session_edit_command(&request.command, request.expected)?;
        self.validate_request(effective.as_ref())?;
        self.authorize(&request.command.principal, "project.view")
    }
    pub(crate) fn reference_maintenance_needed(&self) -> Result<bool, ProjectCommandError> {
        self.reference
            .as_ref()
            .map_or(Ok(false), |runtime| runtime.maintenance_required())
    }
    pub(crate) fn request_reference_maintenance(&mut self) -> Result<(), ProjectCommandError> {
        self.reference
            .as_mut()
            .ok_or_else(|| refs::invalid("reference maintenance source missing"))?
            .maintenance_requested = true;
        Ok(())
    }
}
