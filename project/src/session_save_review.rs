//! Read-only reviewed save candidates; apply installs one existing save flight.
use super::*;

enum SaveReviewBody {
    Reference(Arc<super::super::reference_save::SaveBinding>),
    ReferencePending(Arc<super::super::reference_save::ReferenceSaveFlight>),
    ReferenceSettled(crate::ProjectSessionSaveResult),
    ReferenceNoop(crate::reference_format::LiveSource),
    Candidate(Arc<PreparedSessionSave>),
    Noop,
    Reconcile(Arc<Mutex<SaveFlight>>),
}
pub struct ProjectPreparedSessionSave<G = SystemIdGenerator> {
    project: db::ProjectId,
    expected: ProjectEditCursor,
    request: ProjectCommandRequest,
    history_policy: crate::ProjectSessionSaveHistory,
    preview: crate::ProjectCommandPreview,
    requirements: Vec<crate::AuthorizationRequirement>,
    head: Option<crate::publication::ProjectHead>,
    epoch: u64,
    allocation: u64,
    policy: u64,
    adapters: usize,
    next_ids: G,
    body: SaveReviewBody,
}
impl<G> ProjectPreparedSessionSave<G> {
    /// The query is exported only from a reference-format preparation window.
    /// It does not extend the lifecycle of a Host completion or result body.
    pub fn result_query(&self, max_bytes: usize) -> Option<crate::ProjectCommandResultQuery> {
        if !matches!(
            self.body,
            SaveReviewBody::Reference(_)
                | SaveReviewBody::ReferencePending(_)
                | SaveReviewBody::ReferenceSettled(_)
                | SaveReviewBody::ReferenceNoop(_)
        ) || max_bytes < 1024
            || super::super::bounded_json(&self.request, max_bytes - 1024).is_err()
        {
            return None;
        }
        let query = crate::ProjectCommandResultQuery {
            project: self.project,
            original: crate::ProjectCommandResultBinding::Save {
                request: self.request.clone(),
                expected: self.expected,
                history: self.history_policy,
            },
            max_bytes,
        };
        super::super::bounded_json(&query, max_bytes).ok()?;
        Some(query)
    }

    pub fn history_policy(&self) -> crate::ProjectSessionSaveHistory {
        self.history_policy
    }

    pub fn project(&self) -> db::ProjectId {
        self.project
    }
    pub fn expected_edit(&self) -> ProjectEditCursor {
        self.expected
    }
    pub fn expected_published_revision(&self) -> ProjectRevision {
        self.request.expected_revision
    }
    pub fn asset(&self) -> Option<AssetId> {
        match self.request.command {
            ProjectCommand::CommitWorkingCopy { asset, .. } => Some(asset),
            _ => None,
        }
    }
    pub fn scope(&self) -> ProjectSessionSaveScope {
        match self.request.command {
            ProjectCommand::SaveSettings => ProjectSessionSaveScope::Settings,
            ProjectCommand::CommitWorkingCopy { asset, .. } => {
                ProjectSessionSaveScope::Document(asset)
            }
            _ => ProjectSessionSaveScope::Project,
        }
    }
    pub fn preview(&self) -> &crate::ProjectCommandPreview {
        &self.preview
    }
    pub fn authorization_requirements(&self) -> &[crate::AuthorizationRequirement] {
        &self.requirements
    }
    pub fn is_reconciliation(&self) -> bool {
        matches!(
            self.body,
            SaveReviewBody::Reconcile(_) | SaveReviewBody::ReferencePending(_)
        )
    }
    pub(crate) fn principal(&self) -> &PrincipalContext {
        &self.request.principal
    }
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub async fn prepare_session_save_with_history(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> Result<ProjectPreparedSessionSave<G>, ProjectCommandError> {
        if self.reference.is_some() {
            return self
                .drive_reference_save_prepare(request, expected, history)
                .await;
        }
        if history != crate::ProjectSessionSaveHistory::Checkpoint {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "scoped Preserve requires the reference publication producer",
            ));
        }
        self.prepare_session_save(request, expected).await
    }

    pub async fn prepare_session_save(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> Result<ProjectPreparedSessionSave<G>, ProjectCommandError> {
        if self.reference.is_some() {
            return self
                .drive_reference_save_prepare(
                    request,
                    expected,
                    crate::ProjectSessionSaveHistory::Checkpoint,
                )
                .await;
        }
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::SaveReview,
            Some(request.command_id),
        );
        if !matches!(
            request.command,
            ProjectCommand::SaveAll
                | ProjectCommand::CommitWorkingCopy { .. }
                | ProjectCommand::SaveSettings
        ) || request.dry_run
            || request.merge_key.is_some()
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "reviewed save requires an exact project/document save command",
            ));
        }
        if request.label.len() > 4096 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "save review label exceeds budget",
            ));
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let pending = saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .cloned();
        let (body, head, requirements, changes, affected, next_ids) = if let Some(flight) = pending
        {
            if self.access_mode != ProjectAccessMode::Writable {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "read-only save reconciliation",
                ));
            }
            let prepared = {
                let pending = flight.lock().expect("save flight lock");
                if matches!(
                    pending.phase,
                    SavePhase::Preparing | SavePhase::Publishing | SavePhase::Reconciling
                ) {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::OperationFailed,
                        "save flight is active",
                    ));
                }
                if pending.request != *request || pending.cursor != expected {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "only the original reviewed save request may reconcile",
                    ));
                }
                pending.prepared.clone().ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "save candidate unavailable for review",
                    )
                })?
            };
            let head = publisher
                .head()
                .await
                .map_err(|e| persistence_error(e.into()))?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "save Head missing",
                    )
                })?;
            let requirements = prepared
                .checkpoint
                .authorization_requirements(false)
                .to_vec();
            let changes = prepared.forward.clone();
            let affected = prepared.checkpoint.affected_assets.clone();
            (
                SaveReviewBody::Reconcile(flight),
                head,
                requirements,
                changes,
                affected,
                self.ids.clone(),
            )
        } else {
            self.validate_request(request)?;
            self.reject_archived_only_save(request)?;
            self.check_review_body_budget(&self.state)?;
            if expected != self.edit_cursor() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "save review cursor changed",
                ));
            }
            let head = publisher
                .head()
                .await
                .map_err(|e| persistence_error(e.into()))?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "save Head missing",
                    )
                })?;
            if head.generation != self.revision.value() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "save review Head changed",
                ));
            }
            let mut requirements = Vec::new();
            let mut noop = self.published_state.is_none() && !self.has_dirty_author_copies();
            if let ProjectCommand::CommitWorkingCopy { asset, .. } = request.command {
                if !self.state.catalog.assets.contains_key(&asset) {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "save document missing",
                    ));
                }
                let requirement = crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "project.domain.commit",
                    asset,
                );
                self.authorize_requirement(&request.principal, &requirement)?;
                requirements.push(requirement);
                noop = self
                    .state
                    .working_copies
                    .get(&asset)
                    .is_none_or(|copy| !copy.dirty);
            }
            if matches!(request.command, ProjectCommand::SaveSettings) {
                self.authorize_settings_publication(&request.principal)?;
                let published = self.published_state.as_ref().unwrap_or(&self.state);
                noop = super::super::settings::current_settings(published)
                    == super::super::settings::current_settings(&self.state);
            }
            if noop {
                (
                    SaveReviewBody::Noop,
                    head,
                    requirements,
                    Vec::new(),
                    Vec::new(),
                    self.ids.clone(),
                )
            } else {
                let mut snapshot = self.author_review_snapshot();
                snapshot.accepted_edit_ids = self.accepted_edit_ids.clone();
                snapshot.published_state =
                    Some(self.published_state.as_ref().unwrap_or(&self.state).clone());
                let prepared = snapshot
                    .prepare_session_save_candidate(
                        request,
                        crate::ProjectSessionSaveHistory::Checkpoint,
                    )
                    .await?;
                self.check_review_body_budget(&prepared.candidate)?;
                requirements
                    .extend_from_slice(prepared.checkpoint.authorization_requirements(false));
                if prepared.settings_only {
                    requirements.push(crate::AuthorizationRequirement {
                        capability: "project.settings.edit".parse().expect("static capability"),
                        scope: db::project_scope(&self.state.catalog).map_err(|e| {
                            ProjectCommandError::new(
                                ProjectErrorCode::InvalidRequest,
                                e.to_string(),
                            )
                        })?,
                    });
                }
                for asset in &prepared.evidence.assets {
                    requirements.push(crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "asset.view",
                        *asset,
                    ));
                }
                requirements.sort();
                requirements.dedup();
                let mut next = self.ids.clone();
                let count = self
                    .state
                    .working_copies
                    .iter()
                    .filter(|(asset, copy)| {
                        copy.dirty && save_selects_asset(&request.command, **asset)
                    })
                    .count();
                for _ in 0..count * 2 + 1 {
                    next.next_raw();
                }
                if publisher
                    .head()
                    .await
                    .map_err(|e| persistence_error(e.into()))?
                    != Some(head.clone())
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "Head changed while reviewing save",
                    ));
                }
                let changes = prepared.forward.clone();
                let affected = prepared.checkpoint.affected_assets.clone();
                (
                    SaveReviewBody::Candidate(Arc::new(prepared)),
                    head,
                    requirements,
                    changes,
                    affected,
                    next,
                )
            }
        };
        Ok(ProjectPreparedSessionSave {
            project: self.state.catalog.project_id,
            expected,
            request: request.clone(),
            history_policy: crate::ProjectSessionSaveHistory::Checkpoint,
            preview: crate::ProjectCommandPreview {
                command_id: request.command_id,
                expected_revision: request.expected_revision,
                changes,
                affected_assets: affected,
                semantic_mapping: Vec::new(),
                imported_assets: Default::default(),
            },
            requirements,
            head: Some(head),
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy: self.entrypoint_policy_generation,
            adapters: self.domain_adapters.len(),
            next_ids,
            body,
        })
    }

    pub(in crate::history) fn reference_save_review(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> Result<ProjectPreparedSessionSave<G>, ProjectCommandError> {
        let runtime = self.reference.as_ref().ok_or_else(|| {
            ProjectCommandError::new(ProjectErrorCode::Unsupported, "reference authority missing")
        })?;
        let digest = crate::reference_format::save_binding(
            request,
            expected,
            history.into(),
            &mut crate::reference_format::Budget::hot(),
        )?;
        let (body, preview, requirements) = if let Some(result) =
            self.reference_save_duplicate(request, expected, history)?
        {
            (
                SaveReviewBody::ReferenceSettled(result.clone()),
                crate::ProjectCommandPreview {
                    command_id: request.command_id,
                    expected_revision: request.expected_revision,
                    changes: result.command.diff.changes.clone(),
                    affected_assets: Vec::new(),
                    semantic_mapping: Vec::new(),
                    imported_assets: Default::default(),
                },
                Vec::new(),
            )
        } else if let Some(flight) = runtime
            .lane
            .lock()
            .map_err(|_| {
                ProjectCommandError::new(ProjectErrorCode::OperationFailed, "Save lane poisoned")
            })?
            .save
            .clone()
        {
            let binding = flight.original_binding();
            if binding.request.command_id != request.command_id || binding.digest != digest {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "another Save owns the lane",
                ));
            }
            if !flight.needs_reconcile() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "original Save is still in progress",
                ));
            }
            (
                SaveReviewBody::ReferencePending(flight),
                binding.preview.clone(),
                binding.requirements.clone(),
            )
        } else {
            if runtime
                .results
                .get(
                    &request.command_id.to_string(),
                    &mut crate::reference_format::Budget::hot(),
                )?
                .is_some()
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "CID already belongs to an immutable accepted result",
                ));
            }
            if self.reference_save_preflight(request, expected)? {
                let mut requirements = std::collections::BTreeSet::new();
                for owner in runtime
                    .owners
                    .keys()
                    .filter(|owner| save_selects_asset(&request.command, **owner))
                {
                    for capability in ["asset.view", "project.domain.commit"] {
                        requirements.insert(crate::AuthorizationRequirement::asset(
                            &self.state.catalog,
                            capability,
                            *owner,
                        ));
                    }
                }
                (
                    SaveReviewBody::ReferenceNoop(runtime.live_source()),
                    crate::ProjectCommandPreview {
                        command_id: request.command_id,
                        expected_revision: request.expected_revision,
                        changes: Vec::new(),
                        affected_assets: Vec::new(),
                        semantic_mapping: Vec::new(),
                        imported_assets: Default::default(),
                    },
                    requirements.into_iter().collect(),
                )
            } else {
                let binding =
                    Arc::new(self.prepare_reference_save_binding(request, expected, history)?);
                (
                    SaveReviewBody::Reference(binding.clone()),
                    binding.preview.clone(),
                    binding.requirements.clone(),
                )
            }
        };
        Ok(ProjectPreparedSessionSave {
            project: self.state.catalog.project_id,
            expected,
            request: request.clone(),
            history_policy: history,
            preview,
            requirements,
            head: None,
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy: self.entrypoint_policy_generation,
            adapters: self.domain_adapters.len(),
            next_ids: self.ids.clone(),
            body,
        })
    }
    pub fn freeze_prepared_session_save(
        &mut self,
        plan: ProjectPreparedSessionSave<G>,
    ) -> Result<FrozenSessionSave, Box<ProjectSessionSaveResult>> {
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::SaveFreeze,
            Some(plan.request.command_id),
        );
        let reference_body = match &plan.body {
            SaveReviewBody::Reference(binding) => Some(binding.clone()),
            SaveReviewBody::ReferencePending(flight) => {
                return Ok(FrozenSessionSave::for_reference(
                    self.resume_reference_save(flight.clone())
                        .map_err(|error| Box::new(self.save_failure(&plan.request, error)))?,
                ));
            }
            SaveReviewBody::ReferenceSettled(result) => return Err(Box::new(result.clone())),
            SaveReviewBody::ReferenceNoop(source) => {
                let check = (|| {
                    if self
                        .reference
                        .as_ref()
                        .is_none_or(|runtime| runtime.live_source() != *source)
                        || self.state_epoch != plan.epoch
                        || self.review_allocation_epoch != plan.allocation
                        || self.entrypoint_policy_generation != plan.policy
                        || self.domain_adapters.len() != plan.adapters
                    {
                        return Err(ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "no-op Save original source changed",
                        ));
                    }
                    if !self.reference_save_preflight(&plan.request, plan.expected)? {
                        return Err(ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "no-op Save original source changed",
                        ));
                    }
                    Ok(())
                })();
                if let Err(error) = check {
                    return Err(Box::new(self.save_failure(&plan.request, error)));
                }
                return Err(Box::new(ProjectSessionSaveResult {
                    command: self.validated(&plan.request),
                    saved_through: ProjectEditCursor {
                        session: self.edit_session,
                        seq: self.saved_through_seq,
                    },
                }));
            }
            _ => None,
        };
        if let Some(binding) = reference_body {
            if binding.selected.is_empty()
                && binding.settings.is_none()
                && binding.folders.is_none()
                && binding.resource_catalog.is_none()
                && binding.archive.is_none()
                && !binding.physical_changed
            {
                if self.reference.as_ref().is_none_or(|r| {
                    r.live_source() != binding.live_source
                        || r.projection_source().as_ref() != Some(&binding.source)
                }) || self.state_epoch != binding.epoch
                    || self.edit_cursor() != binding.expected
                {
                    return Err(Box::new(self.save_failure(
                        &plan.request,
                        ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "no-op Save source changed",
                        ),
                    )));
                }
                return Err(Box::new(ProjectSessionSaveResult {
                    command: self.validated(&plan.request),
                    saved_through: ProjectEditCursor {
                        session: self.edit_session,
                        seq: self.saved_through_seq,
                    },
                }));
            }
            return self
                .start_reference_save(binding)
                .map(FrozenSessionSave::for_reference)
                .map_err(|error| Box::new(self.save_failure(&plan.request, error)));
        }

        let fail = |s: &Self, error| Box::new(s.save_failure(&plan.request, error));
        if plan.project != self.state.catalog.project_id
            || plan.expected.session != self.edit_session
        {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "reviewed save authority changed",
                ),
            ));
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "reviewed save is read-only",
                ),
            ));
        }
        if let SaveReviewBody::Reconcile(flight) = &plan.body {
            let original = saves()
                .lock()
                .expect("save registry lock")
                .get(&self.edit_session)
                .cloned();
            if original.is_none_or(|original| !Arc::ptr_eq(&original, flight)) {
                return Err(fail(
                    self,
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "original save flight no longer matches",
                    ),
                ));
            }
            let mut pending = flight.lock().expect("save flight lock");
            if pending.request != plan.request
                || pending.history_policy != crate::ProjectSessionSaveHistory::Checkpoint
                || pending.cursor != plan.expected
                || matches!(
                    pending.phase,
                    SavePhase::Preparing | SavePhase::Publishing | SavePhase::Reconciling
                )
            {
                return Err(fail(
                    self,
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "reviewed reconciliation request changed",
                    ),
                ));
            }
            if pending.phase == SavePhase::Uncertain {
                pending.phase = SavePhase::Reconciling;
            }
            drop(pending);
            return Ok(FrozenSessionSave {
                reference: None,
                author: None,
                flight: Some(flight.clone()),
                finished: false,
                reviewed_ready: false,
            });
        }
        self.validate_request(&plan.request)
            .map_err(|error| fail(self, error))?;
        self.check_review_body_budget(&self.state)
            .map_err(|error| fail(self, error))?;
        if plan.expected != self.edit_cursor()
            || plan.epoch != self.state_epoch
            || plan.allocation != self.review_allocation_epoch
            || plan.policy != self.entrypoint_policy_generation
            || plan.adapters != self.domain_adapters.len()
        {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "reviewed save state/cursor/configuration changed",
                ),
            ));
        }
        for requirement in &plan.requirements {
            self.authorize_requirement(&plan.request.principal, requirement)
                .map_err(|e| fail(self, e))?;
        }
        if matches!(plan.body, SaveReviewBody::Noop) {
            return Err(Box::new(ProjectSessionSaveResult {
                command: self.validated(&plan.request),
                saved_through: ProjectEditCursor {
                    session: self.edit_session,
                    seq: self.saved_through_seq,
                },
            }));
        }
        let mut registry = saves().lock().expect("save registry lock");
        if registry.contains_key(&self.edit_session) || registry.len() >= MAX_SAVE_FLIGHTS {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "another save flight occupies authority",
                ),
            ));
        }
        let allocation = self.review_allocation_epoch.checked_add(1).ok_or_else(|| {
            fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "save allocation epoch exhausted",
                ),
            )
        })?;
        let SaveReviewBody::Candidate(prepared) = plan.body else {
            unreachable!()
        };
        let flight = Arc::new(Mutex::new(SaveFlight {
            request: plan.request,
            history_policy: crate::ProjectSessionSaveHistory::Checkpoint,
            cursor: plan.expected,
            phase: SavePhase::Publishing,
            prepared: Some(prepared),
            outcome: None,
            diagnostics: Vec::new(),
            tail: Vec::new(),
            retention_objects: Default::default(),
        }));
        registry.insert(self.edit_session, flight.clone());
        self.ids = plan.next_ids;
        self.review_allocation_epoch = allocation;
        Ok(FrozenSessionSave {
            reference: None,
            author: None,
            flight: Some(flight),
            finished: false,
            reviewed_ready: true,
        })
    }

    pub async fn apply_prepared_session_save(
        &mut self,
        plan: ProjectPreparedSessionSave<G>,
    ) -> ProjectSessionSaveResult {
        if self.reference.is_none() && !plan.is_reconciliation() {
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&self.storage),
            );
            if !matches!(publisher.head().await,Ok(Some(head))if plan.head.as_ref()==Some(&head)) {
                return self.save_failure(
                    &plan.request,
                    ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "reviewed save Head changed",
                    ),
                );
            }
        }
        let frozen = match self.freeze_prepared_session_save(plan) {
            Ok(frozen) => frozen,
            Err(result) => return *result,
        };
        let completed = frozen.publish(&self.storage).await;
        self.complete_session_save(completed)
    }
    pub(crate) async fn check_reviewed_save_head(
        &self,
        plan: &ProjectPreparedSessionSave<G>,
    ) -> Result<(), ProjectCommandError> {
        if self.reference.is_some() {
            return self
                .read_authority_receipt()
                .await
                .map(|_| ())
                .map_err(|e| {
                    ProjectCommandError::new(ProjectErrorCode::RevisionConflict, e.to_string())
                });
        }
        if plan.is_reconciliation() {
            return Ok(());
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        match publisher
            .head()
            .await
            .map_err(|e| persistence_error(e.into()))?
        {
            Some(head) if plan.head.as_ref() == Some(&head) => Ok(()),
            _ => Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "reviewed save Head changed",
            )),
        }
    }
}
