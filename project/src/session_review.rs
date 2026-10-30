//! Ordinary reviewed author commands, separate from durable and sealed-import plans.
use super::*;
use cell_storage::OperationContext;
use db::ReversibleOperation;

const MAX_REVIEW_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;
const MAX_REVIEW_AUTHOR_BYTES: usize = 512 * 1024 * 1024;

/// Immutable review material and its original candidate. Not Clone or serializable.
/// Only Core can create this value; apply consumes it without rerunning a reducer.
pub struct ProjectPreparedSessionEdit<G = SystemIdGenerator> {
    project: db::ProjectId,
    expected: ProjectEditCursor,
    preview: crate::ProjectCommandPreview,
    requirements: Vec<crate::AuthorizationRequirement>,
    allocation_epoch: u64,
    policy_generation: u64,
    typed_bases: BTreeMap<db::AssetId, crate::ProjectWorkingCopy>,
    /// Only produced by the authorized working-state no-op proof, never decoded.
    no_op: bool,
    body: SessionReviewBody<G>,
}

enum SessionReviewBody<G> {
    Legacy(crate::PreparedProjectCommand<G>),
    Reference(super::reference_session::ReferenceReview<G>),
}
impl<G> ProjectPreparedSessionEdit<G> {
    /// Copyable query only while the original reviewed input is still owned.
    /// Omission is a transport budget choice, never evidence of non-execution.
    pub fn result_query(&self, max_bytes: usize) -> Option<crate::ProjectCommandResultQuery> {
        let request = self.reference_request()?;
        if max_bytes < 1024 || super::bounded_json(request, max_bytes - 1024).is_err() {
            return None;
        }
        let query = crate::ProjectCommandResultQuery {
            project: self.project,
            original: crate::ProjectCommandResultBinding::Author {
                request: request.clone(),
            },
            max_bytes,
        };
        super::bounded_json(&query, max_bytes).ok()?;
        Some(query)
    }

    #[cfg(test)]
    pub(crate) fn reference_event_for_test(
        &self,
    ) -> Option<&crate::reference_format::PreparedEvent> {
        match &self.body {
            SessionReviewBody::Reference(plan) => Some(plan.event_for_test()),
            _ => None,
        }
    }
    fn request(&self) -> &ProjectCommandRequest {
        match &self.body {
            SessionReviewBody::Legacy(plan) => &plan.request,
            SessionReviewBody::Reference(plan) => &plan.request.command,
        }
    }

    pub(crate) fn reference_request(&self) -> Option<&ProjectSessionEditRequest> {
        match &self.body {
            SessionReviewBody::Reference(plan) => Some(&plan.request),
            _ => None,
        }
    }
    pub fn project(&self) -> db::ProjectId {
        self.project
    }
    pub fn expected_edit(&self) -> ProjectEditCursor {
        self.expected
    }
    pub fn expected_published_revision(&self) -> ProjectRevision {
        self.request().expected_revision
    }
    pub fn preview(&self) -> &crate::ProjectCommandPreview {
        &self.preview
    }
    /// 来自原已授权、已验证准备的事实；不是从空预览推断，也不替代 apply 来源检查。
    pub fn is_verified_domain_noop(&self) -> bool {
        match &self.body {
            SessionReviewBody::Legacy(plan) => plan.is_verified_domain_noop(),
            SessionReviewBody::Reference(plan) => plan.is_verified_domain_noop(),
        }
    }
    pub fn authorization_requirements(&self) -> &[crate::AuthorizationRequirement] {
        &self.requirements
    }
    pub(crate) fn principal(&self) -> &PrincipalContext {
        &self.request().principal
    }
}

pub(super) fn supports(command: &ProjectCommand) -> bool {
    matches!(
        command,
        ProjectCommand::ApplySemanticAction { .. } | ProjectCommand::Undo | ProjectCommand::Redo
    ) || (super::session_catalog::accepts_catalog(command)
        && !matches!(command, ProjectCommand::CreateCheckpoint { .. }))
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn author_review_snapshot(
        &self,
    ) -> ProjectResourceSession<crate::staging::BorrowedStorage<'_, S>, G> {
        ProjectResourceSession {
            reference: None,
            storage: crate::project_storage_host::ProjectStorageHost::new(
                crate::staging::BorrowedStorage(self.storage.as_inner()),
            ),
            ids: self.ids.clone(),
            state: self.state.clone(),
            revision: self.revision,
            state_epoch: self.state_epoch,
            required_capabilities: self.required_capabilities.clone(),
            author_lease_lifecycle: self.author_lease_lifecycle.clone(),
            review_allocation_epoch: self.review_allocation_epoch,
            entrypoint_policy_generation: self.entrypoint_policy_generation,
            entrypoint_policies: self.entrypoint_policies.clone(),
            edit_session: self.edit_session,
            edit_seq: self.edit_seq,
            saved_through_seq: self.saved_through_seq,
            published_state: self.published_state.clone(),
            edit_receipts: Default::default(),
            edit_receipt_order: Default::default(),
            edit_delivery_refs: Default::default(),
            accepted_edit_ids: Default::default(),
            recovery_log: None,
            recovery_pending: Vec::new(),
            recovery_disabled: false,
            recovery_synced_seq: self.recovery_synced_seq,
            recovery_restore_source: None,
            history: self.history.clone(),
            access_mode: self.access_mode,
            recovery_required: self.recovery_required,
            domain_adapters: self.domain_adapters.clone(),
            last_publication: self.last_publication.clone(),
            imports: Default::default(),
            prepared_outcomes: Default::default(),
            prepared_publication_fault: None,
        }
    }
    pub(super) fn check_review_body_budget(
        &self,
        state: &ProjectResourceState,
    ) -> Result<(), ProjectCommandError> {
        let mut total = 0usize;
        for copy in state.working_copies.values().chain(
            state
                .tombstones
                .iter()
                .flat_map(|tombstone| tombstone.working_copies.values()),
        ) {
            let bound = copy.bytes.size_upper_bound();
            if bound > MAX_REVIEW_DOCUMENT_BYTES {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "review author document exceeds 64 MiB before/after-body budget",
                ));
            }
            total = total
                .checked_add(bound)
                .filter(|sum| *sum <= MAX_REVIEW_AUTHOR_BYTES)
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "review author working set exceeds 512 MiB before/after-body budget",
                    )
                })?;
        }
        Ok(())
    }
    /// Explicit review may materialize a cold projection, but never installs an
    /// author body, changes history/cursors/IDs, stages objects or publishes Head.
    pub async fn prepare_session_edit(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<ProjectPreparedSessionEdit<G>, ProjectCommandError> {
        if self.reference.is_some() {
            let mut candidate = if self
                .needs_reference_resource_materialization(&request.command.command)
            {
                self.verify_read_authority(&OperationContext::default())
                    .await
                    .map_err(|e| {
                        ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
                    })?;
                let completion = self
                    .capture_reference_resource_task(request)?
                    .run(&self.storage)
                    .await;
                self.validate_reference_maintenance(&completion.input.ticket, request)?;
                let output = completion.result?;
                self.prepare_reference_candidate_inner(request, Some((completion.input, output)))?
            } else {
                self.prepare_reference_candidate(request)?
            };
            let mut continuations = 0u64;
            let mut prepared = loop {
                if continuations > super::reference_maintenance::MAX_REFERENCE_PREPARE_CONTINUATIONS
                {
                    return Err(crate::reference_format::budget(
                        "history admission continuation bound",
                    ));
                }
                continuations += 1;
                candidate.history_task().drive().await?;
                match self.finish_reference_candidate(candidate)? {
                    super::reference_session::ReferenceCandidateFinish::Ready(plan) => break plan,
                    super::reference_session::ReferenceCandidateFinish::Continue(original) => {
                        candidate = original
                    }
                }
            };
            if prepared.needs_exact_projection() {
                let runtime = self.reference.as_ref().expect("reference source");
                if runtime.projection_source().is_none() {
                    runtime.freeze_prefix_projection()?.drive().await?;
                }
                let task =
                    prepared.projection_task(self.reference.as_ref().expect("reference source"))?;
                task.drive().await?;
                prepared.refine_exact_projection()?;
            }
            return Ok(self.wrap_reference_review(prepared));
        }
        let command = &request.command;
        self.validate_request(command)?;
        self.check_review_body_budget(&self.state)?;
        if request.expected != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "review cursor changed",
            ));
        }
        if !supports(&command.command) || command.dry_run || command.merge_key.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "ordinary review requires an unmerged accepted author/history command; save/checkpoint/import have separate capabilities",
            ));
        }
        if command.label.len() > 4096 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "review label exceeds recovery budget",
            ));
        }
        if self.accepted_edit_ids.contains(&command.command_id)
            || self.prepared_outcomes.noop_result(command).is_some()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "review command ID was already accepted; do not replan an unknown result",
            ));
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let head = publisher
            .head()
            .await
            .map_err(|e| persistence_error(e.into()))?
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    "review requires managed Head",
                )
            })?;
        if head.generation != self.revision.value() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed before author review",
            ));
        }
        // Cold typed initialization and reducer execution are isolated from the live
        // session. The original allocator is cloned, never advanced by preparation.
        let mut snapshot = ProjectResourceSession {
            reference: None,
            storage: crate::project_storage_host::ProjectStorageHost::new(
                crate::staging::BorrowedStorage(self.storage.as_inner()),
            ),
            ids: self.ids.clone(),
            state: self.state.clone(),
            revision: self.revision,
            state_epoch: self.state_epoch,
            required_capabilities: self.required_capabilities.clone(),
            author_lease_lifecycle: self.author_lease_lifecycle.clone(),
            review_allocation_epoch: self.review_allocation_epoch,
            entrypoint_policy_generation: self.entrypoint_policy_generation,
            entrypoint_policies: self.entrypoint_policies.clone(),
            edit_session: self.edit_session,
            edit_seq: self.edit_seq,
            saved_through_seq: self.saved_through_seq,
            published_state: self.published_state.clone(),
            edit_receipts: Default::default(),
            edit_receipt_order: Default::default(),
            edit_delivery_refs: Default::default(),
            accepted_edit_ids: Default::default(),
            recovery_log: None,
            recovery_pending: Vec::new(),
            recovery_disabled: false,
            recovery_synced_seq: self.recovery_synced_seq,
            recovery_restore_source: None,
            history: self.history.clone(),
            access_mode: self.access_mode,
            recovery_required: self.recovery_required,
            domain_adapters: self.domain_adapters.clone(),
            last_publication: self.last_publication.clone(),
            imports: Default::default(),
            prepared_outcomes: Default::default(),
            prepared_publication_fault: None,
        };
        let history_undo = match command.command {
            ProjectCommand::Undo => Some(true),
            ProjectCommand::Redo => Some(false),
            _ => None,
        };
        let incremental = if history_undo.is_none() {
            snapshot
                .prepare_incremental_edit(command, request.expected)
                .await?
        } else {
            None
        };
        let mut ids = snapshot.ids.clone();
        let mut no_op = incremental.as_ref().is_some_and(|edit| edit.no_op);
        let mut change = if let Some(undo) = history_undo {
            let step = if undo {
                snapshot.history.next_undo()
            } else {
                snapshot.history.next_redo()
            }
            .cloned()
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "no history target to review",
                )
            })?;
            snapshot.authorize_history_change_set(&command.principal, &step, undo)?;
            if let [
                crate::ProjectResourceOperation::ApplyDomainDelta {
                    asset,
                    schema,
                    delta,
                    ..
                },
            ] = step.operations()
            {
                let body = snapshot
                    .prepare_history_body(&command.principal, *asset, schema, delta)
                    .await?;
                snapshot
                    .state
                    .working_copies
                    .get_mut(asset)
                    .expect("history author copy")
                    .bytes = body;
            }
            step
        } else {
            match incremental {
                Some(edit) => {
                    if !edit.no_op
                        && let Some((asset, baseline)) = edit.baseline
                    {
                        snapshot
                            .state
                            .working_copies
                            .get_mut(&asset)
                            .expect("review cold copy")
                            .bytes = baseline;
                    }
                    edit.change
                }
                None => snapshot.prepare_change_set(command, &mut ids).await?,
            }
        };
        no_op |= change.is_verified_domain_noop();
        // A domain factory can allocate persistent inner identities. Freeze its
        // initial body once; neither validation nor apply may recreate that body.
        let typed_bases = change
            .operations()
            .iter()
            .filter_map(|operation| {
                if let crate::ProjectResourceOperation::ApplyDomainDelta { asset, .. } = operation {
                    snapshot
                        .state
                        .working_copies
                        .get(asset)
                        .cloned()
                        .map(|copy| (*asset, copy))
                } else {
                    None
                }
            })
            .collect();
        let initial_assets = change.operations().iter().filter_map(|operation| {
            if let crate::ProjectResourceOperation::SetAsset { id, before: None, after: Some(record) } = operation
                && history_undo.is_none()
                && record.current_revision.is_none()
                && !change.operations().iter().any(|op| matches!(op,
                    crate::ProjectResourceOperation::SetWorkingCopy { asset, after: Some(_), .. } if asset == id))
            { Some((*id, record.kind.clone())) } else { None }
        }).collect::<Vec<_>>();
        for (asset, kind) in initial_assets {
            if let Some(adapter) = self
                .domain_adapters
                .iter()
                .find(|adapter| adapter.supports(&kind))
            {
                let bytes = adapter.create_document(asset)?;
                adapter.validate_document(&bytes)?;
                change.append_review_initial_copy(
                    &self.state.catalog,
                    asset,
                    crate::ProjectWorkingCopy {
                        domain: adapter.domain().to_string(),
                        revision: 0,
                        bytes: bytes.into(),
                        dirty: true,
                    },
                );
            }
        }
        let change = if history_undo.is_none() && !no_op {
            let change = snapshot.complete_domain_dependencies(&command.principal, change)?;
            let change = snapshot
                .complete_domain_relations(&command.principal, change, &OperationContext::default())
                .await?;
            snapshot.check_deleted_domain_references(&change).await?;
            snapshot.authorize_change_set(&command.principal, &change, false)?;
            snapshot.validate_change_documents(&change).await?;
            change
        } else {
            change
        };
        if change.estimated_bytes() > self.history.limits().max_bytes() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "review exceeds history budget",
            ));
        }
        let mut candidate = snapshot.state.clone();
        if no_op {
            // Keep the original state/history. The opaque plan still freezes
            // Head, author epoch/cursor, policies, adapters and authorization.
        } else if let Some(undo) = history_undo {
            let mut step = change.clone();
            if undo {
                step.revert(&mut candidate)
            } else {
                step.apply(&mut candidate)
            }
            .map_err(operation_error)?;
            candidate
                .retain_published_history(self.published_state.as_ref().unwrap_or(&self.state))
                .map_err(operation_error)?;
        } else {
            snapshot
                .history
                .prepare_execute(&mut candidate, change.clone())
                .map_err(history_error)?;
        }
        snapshot.check_review_body_budget(&candidate)?;
        candidate.validate().map_err(operation_error)?;
        snapshot.validate_entrypoint_transition(&snapshot.state, &candidate)?;
        if !no_op {
            let seq = self.edit_seq.checked_add(1).ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "review sequence exhausted",
                )
            })?;
            let frame = if change.is_domain_delta() {
                crate::session_recovery::PendingRecoveryFrame::from_domain_delta(
                    seq,
                    command.command_id,
                    change.operations(),
                    history_undo.unwrap_or(false),
                )
            } else {
                crate::session_recovery::PendingRecoveryFrame::from_author_transition(
                    seq,
                    command.command_id,
                    &snapshot.state,
                    &candidate,
                    change.operations(),
                )
            }
            .map_err(|e| {
                ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, e.to_string())
            })?;
            let seed =
                (self.recovery_log.is_none() && self.recovery_pending.is_empty()).then(|| {
                    // Capture this exact source as one immutable owning root.
                    self.history.clone()
                });
            let frame = if let Some(undo) = history_undo {
                frame.with_history_move(change.id, undo)
            } else {
                frame.with_history_execute(&change)
            };
            frame
                .with_history_seed(seed)
                .to_storage_frame()
                .map_err(|e| {
                    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, e.to_string())
                })?;
        }
        if publisher
            .head()
            .await
            .map_err(|e| persistence_error(e.into()))?
            != Some(head.clone())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed during author review",
            ));
        }
        let preview = crate::ProjectCommandPreview {
            command_id: command.command_id,
            expected_revision: command.expected_revision,
            changes: if history_undo == Some(true) {
                change.reverse_changes().to_vec()
            } else {
                change.forward_changes().to_vec()
            },
            affected_assets: change.affected_assets.clone(),
            semantic_mapping: if history_undo == Some(true) {
                change
                    .semantic_mapping()
                    .iter()
                    .map(|(a, b)| (b.clone(), a.clone()))
                    .collect()
            } else {
                change.semantic_mapping().to_vec()
            },
            imported_assets: Default::default(),
        };
        Ok(ProjectPreparedSessionEdit {
            project: self.state.catalog.project_id,
            expected: request.expected,
            preview,
            requirements: if let Some(undo) = history_undo {
                change.requirements_for_history(&self.state.catalog, undo)
            } else {
                change.authorization_requirements(false).to_vec()
            },
            allocation_epoch: self.review_allocation_epoch,
            policy_generation: self.entrypoint_policy_generation,
            typed_bases,
            no_op,
            body: SessionReviewBody::Legacy(crate::PreparedProjectCommand {
                outcome_ticket: self
                    .prepared_outcomes
                    .ticket(self.state.catalog.project_id, command),
                request: command.clone(),
                change,
                next_ids: ids,
                head,
                state_epoch: self.state_epoch,
                adapter_count: self.domain_adapters.len(),
                import: None,
            }),
        })
    }

    fn wrap_reference_review(
        &self,
        prepared: super::reference_session::ReferenceReview<G>,
    ) -> ProjectPreparedSessionEdit<G> {
        ProjectPreparedSessionEdit {
            project: self.state.catalog.project_id,
            expected: prepared.request.expected,
            preview: prepared.preview.clone(),
            requirements: prepared.requirements.clone(),
            allocation_epoch: self.review_allocation_epoch,
            policy_generation: self.entrypoint_policy_generation,
            typed_bases: Default::default(),
            no_op: false,
            body: SessionReviewBody::Reference(prepared),
        }
    }
    pub(crate) fn continue_reference_prepared(
        &mut self,
        mut prepared: ProjectPreparedSessionEdit<G>,
    ) -> Result<super::ReferencePrepareStep<G>, ProjectCommandError> {
        use super::ReferencePrepareStep;
        let SessionReviewBody::Reference(plan) = &mut prepared.body else {
            return Ok(ReferencePrepareStep::Ready(prepared));
        };
        let request = plan.request.clone();
        let effective = self.session_edit_command(&request.command, request.expected)?;
        self.validate_request(effective.as_ref())?;
        self.authorize(&request.command.principal, "project.view")?;
        for required in &plan.requirements {
            self.authorize_requirement(&request.command.principal, required)?;
        }
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| crate::reference_format::invalid("prepared reference source missing"))?;
        plan.check_live_source(runtime)?;
        if plan.needs_exact_projection() && plan.exact_projection_ready() {
            plan.refine_exact_projection()?;
        }
        if plan.needs_exact_projection() {
            if runtime.pending_count == 0 {
                let task = plan.projection_task(runtime)?;
                return Ok(ReferencePrepareStep::Project { prepared, task });
            }
        } else {
            // 原兼容检查作业耗尽不能靠CP恢复；保BudgetExceeded直接传播，
            // 只有下面原容量准入失败才允许进入维护。
            plan.check_compatibility(runtime)?;
            match plan.check_admission(runtime) {
                Ok(()) => return Ok(ReferencePrepareStep::Ready(prepared)),
                Err(error)
                    if error.code == ProjectErrorCode::BudgetExceeded
                        && (runtime.pending_count > 0
                            || runtime.sequence > runtime.head.head.root_view.covered_sequence) => {
                }
                Err(error) => return Err(error),
            }
        }
        // 原候选已经完成reducer/Entry/CID/IDs；维护后必须续它，不再次prepare。
        let ticket = self.capture_reference_maintenance(&request)?;
        self.request_reference_maintenance()?;
        Ok(ReferencePrepareStep::Maintenance {
            ticket,
            prepared: Some(prepared),
        })
    }
    async fn finish_reference_steps(
        &mut self,
        request: &ProjectSessionEditRequest,
        mut step: Result<super::ReferencePrepareStep<G>, ProjectCommandError>,
    ) -> Result<ProjectPreparedSessionEdit<G>, ProjectCommandError> {
        use super::ReferencePrepareStep;
        let mut maintenance = 0u16;
        let mut continuations = 0u64;
        loop {
            if continuations > super::reference_maintenance::MAX_REFERENCE_PREPARE_CONTINUATIONS {
                return Err(crate::reference_format::budget(
                    "original preparation continuation bound",
                ));
            }
            continuations += 1;
            match step? {
                ReferencePrepareStep::Ready(plan) => return Ok(plan),
                ReferencePrepareStep::Resource { task } => {
                    let completion = task.run(&self.storage).await;
                    step = self.continue_reference_resource(completion);
                }
                ReferencePrepareStep::History { candidate, task } => {
                    task.drive().await?;
                    step = self.continue_reference_candidate(candidate);
                }
                ReferencePrepareStep::Project { prepared, task } => {
                    task.drive().await?;
                    step = self.continue_reference_prepared(prepared);
                }
                ReferencePrepareStep::Maintenance { ticket, prepared } => {
                    if maintenance > 256 {
                        return Err(crate::reference_format::budget(
                            "original maintenance continuation bound",
                        ));
                    }
                    maintenance += 1;
                    self.validate_reference_maintenance(&ticket, request)?;
                    self.flush_recovery().await.map_err(|error| match error {
                        crate::session_recovery::RecoveryLogError::Reference(error) => error,
                        other => crate::reference_format::io(other),
                    })?;
                    self.validate_reference_maintenance(&ticket, request)?;
                    step = match prepared {
                        Some(plan) => self.continue_reference_prepared(plan),
                        None => self.reference_prepare_step(request),
                    };
                }
            }
        }
    }
    pub(super) async fn execute_reference_request(
        &mut self,
        request: &ProjectSessionEditRequest,
    ) -> ProjectSessionEditResult {
        let step = self.reference_prepare_step(request);
        match self.finish_reference_steps(request, step).await {
            Ok(plan) => match plan.body {
                SessionReviewBody::Reference(plan) => self.apply_reference_edit(plan),
                _ => self.edit_failure(
                    &request.command,
                    crate::reference_format::invalid("reference execution kind"),
                ),
            },
            Err(error) => self.edit_failure(&request.command, error),
        }
    }

    /// Consumes the exact reviewed candidate; no command preparation or ID allocation.
    pub(crate) fn reference_prepare_step(
        &mut self,
        request: &ProjectSessionEditRequest,
    ) -> Result<super::ReferencePrepareStep<G>, ProjectCommandError> {
        use super::ReferencePrepareStep;
        if self.reference_maintenance_needed()? {
            return Ok(ReferencePrepareStep::Maintenance {
                ticket: self.capture_reference_maintenance(request)?,
                prepared: None,
            });
        }
        if self.needs_reference_resource_materialization(&request.command.command) {
            return Ok(ReferencePrepareStep::Resource {
                task: self.capture_reference_resource_task(request)?,
            });
        }
        let candidate = self.prepare_reference_candidate(request)?;
        let task = candidate.history_task();
        Ok(ReferencePrepareStep::History { candidate, task })
    }
    /// 历史任务只完成原候选的派生准入；任何续接都不重新执行领域语义或分配 ID。
    pub(crate) fn continue_reference_candidate(
        &mut self,
        candidate: super::reference_session::ReferenceSemanticCandidate<G>,
    ) -> Result<super::ReferencePrepareStep<G>, ProjectCommandError> {
        match self.finish_reference_candidate(candidate)? {
            super::reference_session::ReferenceCandidateFinish::Ready(plan) => {
                let plan = self.wrap_reference_review(plan);
                self.continue_reference_prepared(plan)
            }
            super::reference_session::ReferenceCandidateFinish::Continue(candidate) => {
                let task = candidate.history_task();
                Ok(super::ReferencePrepareStep::History { candidate, task })
            }
        }
    }
    #[cfg(feature = "memory-first-authoring")]
    pub async fn apply_prepared_session_edit(
        &mut self,
        plan: ProjectPreparedSessionEdit<G>,
    ) -> ProjectSessionEditResult {
        if let SessionReviewBody::Reference(reference) = &plan.body {
            let request = reference.request.clone();
            let step = self.continue_reference_prepared(plan);
            return match self.finish_reference_steps(&request, step).await {
                Ok(plan) => match plan.body {
                    SessionReviewBody::Reference(reference) => self.apply_reference_edit(reference),
                    _ => self.edit_failure(
                        &request.command,
                        crate::reference_format::invalid("prepared reference kind changed"),
                    ),
                },
                Err(error) => self.edit_failure(&request.command, error),
            };
        }
        let prepared = match plan.body {
            SessionReviewBody::Reference(prepared) => return self.apply_reference_edit(prepared),
            SessionReviewBody::Legacy(prepared) => prepared,
        };
        let command = &prepared.request;
        if plan.project != self.state.catalog.project_id
            || plan.expected != self.edit_cursor()
            || plan.allocation_epoch != self.review_allocation_epoch
            || plan.policy_generation != self.entrypoint_policy_generation
            || prepared.state_epoch != self.state_epoch
            || prepared.adapter_count != self.domain_adapters.len()
        {
            return self.edit_failure(command, ProjectCommandError::new(ProjectErrorCode::RevisionConflict,
                "reviewed project/session/cursor, author state, policy, adapters or reserved IDs changed"));
        }
        if let Err(error) = self.validate_request(command) {
            return self.edit_failure(command, error);
        }
        if let Err(error) = self.check_review_body_budget(&self.state) {
            return self.edit_failure(command, error);
        }
        let history_undo = match command.command {
            ProjectCommand::Undo => Some(true),
            ProjectCommand::Redo => Some(false),
            _ => None,
        };
        if let Err(error) = if let Some(undo) = history_undo {
            self.authorize_history_change_set(&command.principal, &prepared.change, undo)
        } else {
            self.authorize_change_set(&command.principal, &prepared.change, false)
        } {
            return self.edit_failure(command, error);
        }
        if history_undo.is_none()
            && let Err(error) = self.validate_change_documents(&prepared.change).await
        {
            return self.edit_failure(command, error);
        }
        let request = ProjectSessionEditRequest {
            command: command.clone(),
            expected: plan.expected,
        };
        self.accept_in_session_with_plan(
            &request,
            Some(prepared),
            true,
            Some(plan.typed_bases),
            plan.no_op,
        )
        .await
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "session_review_tests.rs"]
mod tests;
