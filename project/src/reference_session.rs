//! The reference producer is the ordinary ProjectSession prepare/apply path.
//! Prepared values own immutable candidates, never another mutable Session.
use super::*;
use crate::ProjectResourceOperation;
use crate::reference_format as refs;

pub(crate) struct ReferenceReview<G> {
    pub(super) request: ProjectSessionEditRequest,
    pub(super) preview: crate::ProjectCommandPreview,
    pub(super) requirements: Vec<crate::AuthorizationRequirement>,
    live_source: refs::LiveSource,
    projection_source: Option<refs::ProjectionSource>,
    epoch: u64,
    allocation: u64,
    policy: u64,
    history: OperationHistory<ProjectChangeSet>,
    candidate: Option<ProjectResourceState>,
    next: Next,
    event: refs::PreparedEvent,
    result: ProjectSessionEditResult,
    next_ids: G,
    next_epoch: Option<u64>,
}
impl<G> ReferenceReview<G> {
    pub(super) fn is_verified_domain_noop(&self) -> bool {
        matches!(
            self.request.command.command,
            ProjectCommand::ApplySemanticAction { .. }
        ) && matches!(self.next, Next::Noop)
    }
    pub(super) fn needs_exact_projection(&self) -> bool {
        self.event.reservation.is_none()
    }
    pub(super) fn exact_projection_ready(&self) -> bool {
        self.event.facts.projected.get().is_some()
    }
    pub(super) fn check_live_source(
        &self,
        runtime: &refs::Runtime,
    ) -> Result<(), ProjectCommandError> {
        if self.live_source != runtime.live_source() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "prepared command original author source changed",
            ));
        }
        Ok(())
    }
    pub(super) fn check_admission(
        &self,
        runtime: &refs::Runtime,
    ) -> Result<(), ProjectCommandError> {
        runtime.check_prepared_event_admission(&self.event)
    }
    pub(super) fn check_compatibility(
        &self,
        runtime: &refs::Runtime,
    ) -> Result<(), ProjectCommandError> {
        runtime.check_prepared_event_compatibility(&self.event)
    }
    #[cfg(test)]
    pub(super) fn event_for_test(&self) -> &refs::PreparedEvent {
        &self.event
    }
    pub(super) fn projection_task(
        &self,
        runtime: &refs::Runtime,
    ) -> Result<refs::FrozenPrefixProjection, ProjectCommandError> {
        self.check_live_source(runtime)?;
        runtime.prepare_event_projection(&self.event)
    }
    pub(super) fn refine_exact_projection(&mut self) -> Result<(), ProjectCommandError> {
        // 只消费原事实的派生结果；领域候选、EntryArc、IDs 与 CID 保持原样。
        // Exact frame 已编码 before/previous，因此接受时仍须核这个确切坐标。
        let source = self
            .event
            .facts
            .projected
            .get()
            .and_then(|projected| projected.before.clone())
            .ok_or_else(|| refs::invalid("exact candidate projection source missing"))?;
        self.event.refine_exact()?;
        self.projection_source = Some(source);
        Ok(())
    }
}
pub(crate) struct ReferenceSemanticCandidate<G> {
    pub(crate) request: ProjectSessionEditRequest,
    live_source: refs::LiveSource,
    epoch: u64,
    allocation: u64,
    policy: u64,
    history: OperationHistory<ProjectChangeSet>,
    candidate: Option<ProjectResourceState>,
    next: Next,
    next_history: OperationHistory<ProjectChangeSet>,
    author: refs::Index,
    images: refs::Index,
    owners: std::collections::BTreeMap<db::AssetId, refs::AuthorOwner>,
    saved: refs::Index,
    selections: std::collections::BTreeMap<db::AssetId, refs::SavedOwner>,
    changes: Vec<ProjectChange>,
    requirements: Vec<crate::AuthorizationRequirement>,
    kind: refs::WalKind,
    result: ProjectSessionEditResult,
    next_ids: G,
    next_epoch: Option<u64>,
    hot: refs::Budget,
    task: refs::HistoryAdmissionTask,
    catalog: refs::ObjectRef,
    catalog_value: Arc<db::ResourceCatalog>,
    settings: refs::ObjectRef,
    settings_value: Arc<db::ProjectSettings>,
    selected_settings_value: Arc<db::ProjectSettings>,
    archive: refs::ObjectRef,
    selected_archive: refs::ObjectRef,
    archive_value: Arc<refs::ResourceArchive>,
    selected_archive_value: Arc<refs::ResourceArchive>,
    folders_value: Arc<refs::Folders>,
    selected_folders_value: Arc<refs::Folders>,
    selected_settings: refs::ObjectRef,

    selected_resource_catalog: refs::ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    folders: Option<refs::ObjectRef>,
    selected_folders: Option<refs::ObjectRef>,
    folders_ref: refs::ObjectRef,
    selected_folders_ref: refs::ObjectRef,
}
pub(crate) enum ReferenceCandidateFinish<G> {
    Ready(ReferenceReview<G>),
    Continue(ReferenceSemanticCandidate<G>),
}
impl<G> ReferenceSemanticCandidate<G> {
    pub(crate) fn history_task(&self) -> refs::HistoryAdmissionTask {
        self.task.clone()
    }
    #[cfg(test)]
    pub(crate) fn entry_reference_for_test(&self) -> Option<refs::ObjectRef> {
        self.next_history
            .next_undo()
            .and_then(|entry| entry.reference_entry())
            .map(|entry| entry.reference.clone())
    }
}
enum Next {
    Execute(db::operation_history::PreparedHistoryExecution<ProjectChangeSet>),
    Move(OperationHistory<ProjectChangeSet>),
    Noop,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) async fn reference_accept(
        &mut self,
        request: &ProjectSessionEditRequest,
    ) -> ProjectSessionEditResult {
        match self.reference_author_duplicate(request) {
            Ok(Some(result)) => return result,
            Err(error) => return self.edit_failure(&request.command, error),
            Ok(None) => {}
        }
        self.execute_reference_request(request).await
    }
    #[cfg(test)]
    pub(super) fn prepare_reference_edit(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<ReferenceReview<G>, ProjectCommandError> {
        let mut candidate = self.prepare_reference_candidate(request)?;
        loop {
            while candidate.task.step()? != refs::ProjectionStep::Ready {}
            match self.finish_reference_candidate(candidate)? {
                ReferenceCandidateFinish::Ready(review) => return Ok(review),
                ReferenceCandidateFinish::Continue(next) => candidate = next,
            }
        }
    }
    pub(crate) fn needs_reference_resource_materialization(
        &self,
        command: &ProjectCommand,
    ) -> bool {
        super::reference_resources::is_topology_command(command)
            || matches!(command,ProjectCommand::ApplySemanticAction{asset,request} if self.reference.as_ref().is_some_and(|r|!r.selections.contains_key(asset))
                || self.adapter_for(*asset).is_ok_and(|a| a.supports_full_action(request) || a.supports_resource_action(request)))
    }
    pub(crate) fn prepare_reference_candidate(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<ReferenceSemanticCandidate<G>, ProjectCommandError> {
        self.prepare_reference_candidate_inner(request, None)
    }
    pub(crate) fn continue_reference_resource(
        &mut self,
        mut completion: super::reference_resource_prepare::ReferenceResourceCompletion,
    ) -> Result<super::ReferencePrepareStep<G>, ProjectCommandError> {
        self.validate_reference_maintenance(&completion.input.ticket, &completion.input.request)?;
        let request = completion.input.request.clone();
        let output = completion.result?;
        self.validate_saved_present_typed(&completion.input, &output)?;
        self.validate_born_unsaved_typed(&mut completion.input, &output)?;
        let candidate =
            self.prepare_reference_candidate_inner(&request, Some((completion.input, output)))?;
        let task = candidate.history_task();
        Ok(super::ReferencePrepareStep::History { candidate, task })
    }
    fn validate_saved_present_typed(
        &self,
        input: &super::reference_resource_prepare::ResourcePreparationInput,
        output: &super::reference_resource_prepare::ResourcePreparationOutput,
    ) -> Result<(), ProjectCommandError> {
        let super::reference_resource_prepare::ResourcePreparationOutput::SavedPresentTyped(tag) =
            output
        else {
            return Ok(());
        };
        let ProjectCommand::ApplySemanticAction { asset, .. } = &input.request.command.command
        else {
            return Err(refs::invalid("RAM typed tag is not a domain command"));
        };
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("RAM typed authority missing"))?;
        let captured = input
            .owners
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed captured author missing"))?;
        let current = runtime
            .owners
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed current author missing"))?;
        let saved_before = input
            .selections
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed requires SavedPresent source"))?;
        let saved_now = runtime
            .selections
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed SavedPresent retired"))?;
        let captured_copy = input
            .source
            .working_copies
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed captured body missing"))?;
        let current_copy = self
            .state
            .working_copies
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed current body missing"))?;
        refs::require(
            input.source.catalog.project_id == self.state.catalog.project_id
                && tag.owner == *asset
                && captured.owner == *asset
                && tag.applied.is_some()
                && tag.author.owner == *asset
                && tag.author.image == captured.image
                && tag.author.revision == captured.revision
                && current.owner == *asset
                && current.image == captured.image
                && current.revision == captured.revision
                && tag.saved.owner == *asset
                && super::reference_resource_save::same_saved(&tag.saved, saved_before)
                && super::reference_resource_save::same_saved(saved_before, saved_now)
                && tag.root == captured_copy.bytes.root_identity()
                && tag.root == current_copy.bytes.root_identity()
                && captured_copy.revision == current_copy.revision
                && current_copy.revision == current.revision
                && captured_copy.domain == current_copy.domain,
            "RAM typed captured/current full identity changed",
        )?;
        let captured_record = input
            .source
            .catalog
            .assets
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed captured asset missing"))?;
        let current_record = self
            .state
            .catalog
            .assets
            .get(asset)
            .ok_or_else(|| refs::invalid("RAM typed current asset missing"))?;
        refs::require(
            captured_record.id == *asset
                && current_record.id == *asset
                && captured_record.kind == current_record.kind
                && captured_record.created_at == current_record.created_at,
            "RAM typed persistent asset identity changed",
        )?;
        let captured_adapter = refs::adapter(&input.source, *asset, &input.domains)?;
        let current_adapter = self.adapter_for(*asset)?;
        refs::require(
            Arc::ptr_eq(captured_adapter, &current_adapter),
            "RAM typed registered adapter changed",
        )?;
        self.authorize_requirement(
            &input.request.command.principal,
            &crate::AuthorizationRequirement::asset(
                &self.state.catalog,
                "project.domain.edit",
                *asset,
            ),
        )?;
        tag.physical.validate(runtime)
    }
    pub(super) fn prepare_reference_candidate_inner(
        &self,
        request: &ProjectSessionEditRequest,
        mut resource: Option<(
            Box<super::reference_resource_prepare::ResourcePreparationInput>,
            super::reference_resource_prepare::ResourcePreparationOutput,
        )>,
    ) -> Result<ReferenceSemanticCandidate<G>, ProjectCommandError> {
        let (mut budget, history_budget) = if let Some((input, _)) = resource.as_mut() {
            (
                input.budget.take_remaining(),
                input.history_budget.take_remaining(),
            )
        } else {
            refs::Budget::reference_preparation()?
        };
        let mut b = &mut budget;
        if let Some(expired) = self.reference_author_duplicate_status(request)? {
            return Err(ProjectCommandError::new(
                if expired {
                    ProjectErrorCode::ResultDetailsExpired
                } else {
                    ProjectErrorCode::InvalidRequest
                },
                "CID already settled; query its original result instead of preparing again",
            ));
        }
        if self.accepted_edit_ids.contains(&request.command.command_id) {
            return Err(refs::invalid(
                "CID already accepted; query its original result",
            ));
        }
        if request.expected != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "session edit cursor changed",
            ));
        }
        let effective = self.session_edit_command(&request.command, request.expected)?;
        let command = effective.as_ref();
        self.validate_request(command)?;
        if command.dry_run || command.merge_key.is_some() {
            return Err(refs::invalid(
                "ordinary author prepare requires non-dry unmerged input",
            ));
        }
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference session missing"))?;
        reference.ensure_accept()?;
        if reference
            .results
            .get(&request.command.command_id.to_string(), &mut b)?
            .is_some()
        {
            return Err(refs::invalid(
                "CID already belongs to an immutable settled result",
            ));
        }

        super::reference_dependencies::reserve_owner_metadata(&reference.owners, 2, &mut b)?;
        let mut ids = self.ids.clone();
        let from = self.edit_cursor();
        let mut interpretation = None;
        let mut catalog = reference.catalog.clone();
        let mut catalog_value = reference.catalog_value.clone();
        let mut settings = reference.settings.clone();
        let mut settings_value = reference.settings_value.clone();
        let mut selected_settings_value = reference.selected_settings_value.clone();
        let mut archive = reference.archive.clone();
        let mut selected_archive = reference.selected_archive.clone();
        let mut archive_value = reference.archive_value.clone();
        let mut selected_archive_value = reference.selected_archive_value.clone();
        let mut folders_value = reference.folders_value.clone();
        let mut selected_folders_value = reference.selected_folders_value.clone();
        let mut selected_settings = reference.selected_settings.clone();
        let mut selected_resource_catalog = reference.selected_resource_catalog.clone();
        let mut selected_resource_catalog_value = reference.selected_resource_catalog_value.clone();
        let mut folders = reference.folders.clone();
        let mut selected_folders = reference.selected_folders.clone();
        let mut folders_ref = reference.folders_ref.clone();
        let mut selected_folders_ref = reference.selected_folders_ref.clone();
        let (
            candidate,
            next,
            author,
            images,
            owners,
            objects,
            changes,
            requirements,
            kind,
            next_epoch,
            next_seq,
        ) = match &command.command {
            cmd if super::reference_resources::is_topology_command(cmd)
                || resource
                    .as_ref()
                    .is_some_and(|(_, output)| output.is_resource_proposal()) =>
            {
                let (input, output) = resource.take().ok_or_else(|| {
                    refs::invalid("resource topology requires original async materialization")
                })?;
                let stage =
                    self.stage_reference_resource(&input, output.into_witness()?, &mut b)?;
                catalog = stage.catalog;
                catalog_value = stage.catalog_value;
                settings = stage.settings;
                settings_value = stage.settings_value;
                archive = stage.archive;
                archive_value = stage.archive_value;
                folders_ref = stage.folders;
                folders = Some(folders_ref.clone());
                folders_value = stage.folders_value;
                let changes = stage.change.forward_changes().to_vec();
                let requirements = stage.change.authorization_requirements(false).to_vec();
                let mut candidate = self.state.clone();
                let plan = self
                    .history
                    .prepare_execute(&mut candidate, stage.change)
                    .map_err(history_error)?;
                refs::require(
                    super::reference_resources::same_resource_metadata(
                        &candidate.catalog,
                        catalog_value.as_ref(),
                    ),
                    "resource history candidate must retain the complete prepared author metadata",
                )?;
                super::reference_resources::normalize_active_from_sparse(
                    &mut candidate,
                    &stage.owners,
                    &reference.selections,
                )?;
                (
                    Some(candidate),
                    Next::Execute(plan),
                    stage.author,
                    stage.images,
                    stage.owners,
                    stage.objects,
                    changes,
                    requirements,
                    refs::WalKind::Execute,
                    Some(
                        self.state_epoch
                            .checked_add(1)
                            .ok_or_else(|| refs::budget("resource state epoch"))?,
                    ),
                    self.edit_seq
                        .checked_add(1)
                        .ok_or_else(|| refs::budget("resource edit sequence"))?,
                )
            }

            command
                if super::reference_asset_paths::is_joint_path_command(&self.state, command) =>
            {
                let stage = self.stage_reference_asset_paths(request, &mut b)?;
                if stage.noop {
                    (
                        None,
                        Next::Noop,
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        stage.objects,
                        Vec::new(),
                        stage.change.authorization_requirements(false).to_vec(),
                        refs::WalKind::ResultOnly,
                        None,
                        self.edit_seq,
                    )
                } else {
                    folders_ref = stage.folders;
                    folders = Some(folders_ref.clone());
                    folders_value = stage.folders_value;
                    catalog = stage.catalog;
                    catalog_value = stage.catalog_value;
                    selected_resource_catalog = stage.selected_resource_catalog;
                    selected_resource_catalog_value = stage.selected_resource_catalog_value;
                    let changes = stage.change.forward_changes().to_vec();
                    let requirements = stage.change.authorization_requirements(false).to_vec();
                    super::reference_folders::reserve_state(&self.state, 1, &mut b)?;
                    let mut candidate = self.state.clone();
                    let plan = self
                        .history
                        .prepare_execute(&mut candidate, stage.change)
                        .map_err(history_error)?;
                    folders_value =
                        Arc::new(super::reference_folders::from_state(&candidate, &mut b)?);
                    (
                        Some(candidate),
                        Next::Execute(plan),
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        stage.objects,
                        changes,
                        requirements,
                        refs::WalKind::Execute,
                        Some(
                            self.state_epoch
                                .checked_add(1)
                                .ok_or_else(|| refs::budget("asset path epoch exhausted"))?,
                        ),
                        self.edit_seq
                            .checked_add(1)
                            .ok_or_else(|| refs::budget("asset path sequence exhausted"))?,
                    )
                }
            }
            ProjectCommand::CreateFolder { .. }
            | ProjectCommand::RenameEntry { .. }
            | ProjectCommand::MoveEntries { .. }
            | ProjectCommand::DeleteEntries { .. }
            | ProjectCommand::RestoreEntries { .. } => {
                let stage = self.stage_reference_folders(request, &mut b)?;
                if stage.noop {
                    (
                        None,
                        Next::Noop,
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        stage.objects,
                        Vec::new(),
                        stage.change.authorization_requirements(false).to_vec(),
                        refs::WalKind::ResultOnly,
                        None,
                        self.edit_seq,
                    )
                } else {
                    folders_ref = stage.folders;
                    selected_folders_ref = stage.selected_folders;
                    folders = Some(folders_ref.clone());
                    selected_folders = Some(selected_folders_ref.clone());
                    let changes = stage.change.forward_changes().to_vec();
                    let requirements = stage.change.authorization_requirements(false).to_vec();
                    super::reference_folders::reserve_state(&self.state, 1, &mut b)?;
                    let mut candidate = self.state.clone();
                    let plan = self
                        .history
                        .prepare_execute(&mut candidate, stage.change)
                        .map_err(history_error)?;
                    folders_value =
                        Arc::new(super::reference_folders::from_state(&candidate, &mut b)?);
                    (
                        Some(candidate),
                        Next::Execute(plan),
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        stage.objects,
                        changes,
                        requirements,
                        refs::WalKind::Execute,
                        Some(
                            self.state_epoch
                                .checked_add(1)
                                .ok_or_else(|| refs::budget("folder epoch exhausted"))?,
                        ),
                        self.edit_seq
                            .checked_add(1)
                            .ok_or_else(|| refs::budget("folder sequence exhausted"))?,
                    )
                }
            }
            ProjectCommand::UpdateProjectSettings { .. } => {
                let stage = self.stage_reference_settings(request, &mut b)?;
                if stage.noop {
                    (
                        None,
                        Next::Noop,
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        stage.objects,
                        Vec::new(),
                        stage.change.authorization_requirements(false).to_vec(),
                        refs::WalKind::ResultOnly,
                        None,
                        self.edit_seq,
                    )
                } else {
                    catalog = stage.catalog;
                    catalog_value = stage.catalog_value;
                    settings = stage.settings;
                    if let ProjectCommand::UpdateProjectSettings {
                        settings: target, ..
                    } = &command.command
                    {
                        settings_value = Arc::new(target.clone());
                    }
                    let changes = stage.change.forward_changes().to_vec();
                    let requirements = stage.change.authorization_requirements(false).to_vec();
                    let mut candidate = self.state.clone();
                    let plan = self
                        .history
                        .prepare_execute(&mut candidate, stage.change)
                        .map_err(history_error)?;
                    folders_value =
                        Arc::new(super::reference_folders::from_state(&candidate, &mut b)?);
                    (
                        Some(candidate),
                        Next::Execute(plan),
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        stage.objects,
                        changes,
                        requirements,
                        refs::WalKind::Execute,
                        Some(
                            self.state_epoch
                                .checked_add(1)
                                .ok_or_else(|| refs::budget("Settings epoch exhausted"))?,
                        ),
                        self.edit_seq
                            .checked_add(1)
                            .ok_or_else(|| refs::budget("Settings sequence exhausted"))?,
                    )
                }
            }
            ProjectCommand::ApplySemanticAction {
                asset,
                request: action,
            } => {
                self.authorize_requirement(
                    &command.principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "project.domain.edit",
                        *asset,
                    ),
                )?;
                let adapter = self.adapter_for(*asset)?;
                let profile = adapter.persistence_descriptor().ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "domain has no persistent reference profile",
                    )
                })?;
                if !profile.operations.contains(&action.operation.as_str())
                    || (!adapter.supports_incremental_action(action)
                        && !adapter.supports_full_action(action))
                {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "action has no persistent reference producer",
                    ));
                }
                let copy = self
                    .state
                    .working_copies
                    .get(asset)
                    .ok_or_else(|| refs::invalid("author copy missing"))?;
                let body = copy
                    .bytes
                    .working_state()
                    .filter(|s| s.schema() == profile.working_schema)
                    .ok_or_else(|| refs::invalid("resident domain reducer unavailable"))?;
                crate::transaction::validate_domain_reference_list(
                    &self.state,
                    &command.principal,
                    body.referenced_assets(),
                )?;
                let mut settled_request_bytes = resource
                    .as_ref()
                    .and_then(|(input, _)| input.hot_typed_settled.then_some(input.request_bytes));
                let owned = resource
                    .as_mut()
                    .map(|(_, output)| output.take_domain())
                    .transpose()?
                    .flatten();
                let mut full_stage = None;
                let mut full_noop = false;
                let applied = match owned {
                    Some(super::reference_domain_full::PreparedDomainAction::Typed(applied)) => {
                        Some(applied)
                    }
                    Some(super::reference_domain_full::PreparedDomainAction::Full(stage)) => {
                        full_stage = Some(stage);
                        None
                    }
                    Some(super::reference_domain_full::PreparedDomainAction::Noop) => {
                        full_noop = true;
                        None
                    }
                    None => {
                        // SavedPresent且无Full的原同步typed入口也消费其显式A。
                        // 用真实原request编码长度，额外编码费用沿同一原b；不以0探针
                        // 或第二次hook猜上界。DefaultNone不新增A/Full，validator/reducer各一次。
                        let request_bytes =
                            refs::encode(request, refs::DATA_BYTES, &mut b)?.len() as u64;
                        let upper = super::reference_domain_full::typed_try_upper(
                            adapter.as_ref(),
                            *asset,
                            body.as_ref(),
                            copy.revision,
                            action,
                            request_bytes,
                            &mut b,
                        )?;
                        let context = crate::ProjectDomainPrepareContext::new(
                            self.state.catalog.project_id,
                            *asset,
                            command.command_id,
                            request.expected,
                        );
                        let (applied, settled) = super::reference_domain_full::prepare_hot_typed(
                            adapter.as_ref(),
                            *asset,
                            body.as_ref(),
                            copy.revision,
                            action,
                            &context,
                            upper,
                            &mut b,
                        )?;
                        settled_request_bytes = settled.then_some(request_bytes);
                        Some(applied.ok_or_else(|| {
                            ProjectCommandError::new(
                                ProjectErrorCode::Unsupported,
                                "unsupported typed action",
                            )
                        })?)
                    }
                };
                let noop = if let Some(applied) = applied.as_ref() {
                    adapter.supports_noop_action(action)
                        && crate::domain::verified_noop_action(
                            body.as_ref(),
                            *asset,
                            copy.revision,
                            action,
                            applied,
                        )?
                } else {
                    full_noop
                };
                if noop {
                    (
                        None,
                        Next::Noop,
                        reference.author.clone(),
                        reference.images.clone(),
                        reference.owners.clone(),
                        refs::ObjectBatch::default(),
                        Vec::new(),
                        vec![crate::AuthorizationRequirement::asset(
                            &self.state.catalog,
                            "project.domain.edit",
                            *asset,
                        )],
                        refs::WalKind::ResultOnly,
                        None,
                        self.edit_seq,
                    )
                } else {
                    let next_seq = self
                        .edit_seq
                        .checked_add(1)
                        .ok_or_else(|| refs::budget("edit sequence exhausted"))?;
                    let next_epoch = self
                        .state_epoch
                        .checked_add(1)
                        .ok_or_else(|| refs::budget("state epoch exhausted"))?;
                    let stage = if let Some(stage) = full_stage {
                        self.authorize_change_set(&command.principal, &stage.change, false)?;
                        stage
                    } else {
                        let applied =
                            applied.ok_or_else(|| refs::invalid("typed candidate missing"))?;
                        let sparse_source = resource
                            .as_ref()
                            .filter(|_| !reference.selections.contains_key(asset))
                            .map(|(_, output)| {
                                output
                                    .witness()
                                    .map(|output| (&output.witness, &output.verified_sources))
                            })
                            .transpose()?;
                        if let Some(bytes) = settled_request_bytes {
                            super::reference_domain_full::hot_typed_ownership::reserve(
                                &applied,
                                request,
                                body.as_ref(),
                                &copy.domain,
                                profile,
                                bytes,
                                sparse_source.map(|(source, _)| source),
                                &mut b,
                            )?;
                        }
                        let before = crate::session_recovery::RecoveryCopyMeta::from(copy);
                        let after = crate::session_recovery::RecoveryCopyMeta {
                            domain: copy.domain.clone(),
                            revision: copy
                                .revision
                                .checked_add(1)
                                .ok_or_else(|| refs::budget("author revision exhausted"))?,
                            dirty: true,
                        };

                        let binding = refs::author_binding(request, &mut b)?;
                        let before_image = reference
                            .owners
                            .get(asset)
                            .ok_or_else(|| refs::invalid("source image missing"))?
                            .image;
                        let logical_id = refs::derive_change(
                            reference.project,
                            &request.command,
                            binding,
                            *asset,
                            before_image,
                        );
                        let change = ProjectChangeSet::from_prepared_domain_delta(
                            logical_id,
                            &command.label,
                            &self.state.catalog,
                            *asset,
                            profile.working_schema,
                            before,
                            after,
                            applied,
                        )
                        .with_source_reads(
                            &self.state.catalog,
                            body.referenced_assets().iter().map(|r| r.asset),
                        );
                        self.authorize_change_set(&command.principal, &change, false)?;
                        let producer = crate::entry_origin::EntryProducer::from_validated_request(
                            self.state.catalog.project_id,
                            &request.command,
                            crate::entry_origin::ProducerKind::SessionCommand,
                            Some(request.expected.into()),
                        );
                        let change = change.with_fresh_entry_producer(producer)?;
                        reference.stage_domain(
                            &self.state,
                            request,
                            change,
                            adapter.as_ref(),
                            &mut ids,
                            &mut b,
                            sparse_source,
                            settled_request_bytes.is_some(),
                        )?
                    };
                    let changes = stage.change.forward_changes().to_vec();
                    let requirements = stage.change.authorization_requirements(false).to_vec();
                    super::reference_folders::reserve_state(&self.state, 1, &mut b)?;
                    let mut candidate = self.state.clone();
                    // The real operation invokes transition exactly once. Apply
                    // consumes this candidate and never reruns the reducer.
                    let plan = self
                        .history
                        .prepare_execute(&mut candidate, stage.change)
                        .map_err(history_error)?;
                    if let Some(reservation) = stage.transition_reservation {
                        let next = candidate
                            .working_copies
                            .get(asset)
                            .and_then(|copy| copy.bytes.working_state())
                            .ok_or_else(|| {
                                refs::invalid("domain transition candidate root missing")
                            })?;
                        reservation.validate_candidate(next.as_ref())?;
                    }
                    folders_value =
                        Arc::new(super::reference_folders::from_state(&candidate, &mut b)?);
                    (
                        Some(candidate),
                        Next::Execute(plan),
                        stage.author,
                        stage.images,
                        stage.owners,
                        stage.objects,
                        changes,
                        requirements,
                        refs::WalKind::Execute,
                        Some(next_epoch),
                        next_seq,
                    )
                }
            }
            ProjectCommand::Undo | ProjectCommand::Redo => {
                let undo = matches!(command.command, ProjectCommand::Undo);
                let step = if undo {
                    self.history.next_undo()
                } else {
                    self.history.next_redo()
                }
                .ok_or_else(|| refs::invalid("nothing to undo/redo"))?;
                self.authorize_history_change_set(&command.principal, step, undo)?;
                let stored = step
                    .reference_entry()
                    .ok_or_else(|| refs::invalid("mixed/unproven history entry"))?;
                super::reference_folders::reserve_state(&self.state, 2, &mut b)?;
                let mut candidate = self.state.clone();
                let mut owners = reference.owners.clone();
                let mut author = reference.author.clone();
                let mut objects = refs::ObjectBatch::default();
                let changes = match &stored.effect {
                    refs::Effect::ResourceTopology {
                        before,
                        after,
                        before_owners,
                        after_owners,
                        ..
                    } => {
                        let (source, target, source_owners, target_owners) = if undo {
                            (after, before, after_owners, before_owners)
                        } else {
                            (before, after, before_owners, after_owners)
                        };
                        let expected: BTreeMap<_, _> =
                            source_owners.iter().map(|v| (v.owner, v.clone())).collect();
                        refs::require(
                            expected == reference.owners,
                            "topology history exact current author images",
                        )?;
                        let source_catalog = step
                            .asset_path_catalog(&source.catalog)
                            .ok_or_else(|| refs::invalid("topology source Catalog cache"))?;
                        refs::require(
                            super::reference_resources::same_resource_metadata(
                                &self.state.catalog,
                                source_catalog.as_ref(),
                            ),
                            "topology history original business endpoint",
                        )?;
                        for required in step.authorization_requirements(undo) {
                            self.authorize_requirement(&command.principal, required)?;
                        }
                        use db::ReversibleOperation;
                        let mut replay = step.clone();
                        if undo {
                            replay.revert(&mut candidate).map_err(operation_error)?;
                        } else {
                            replay.apply(&mut candidate).map_err(operation_error)?;
                        }
                        owners = target_owners.iter().map(|v| (v.owner, v.clone())).collect();
                        super::reference_resources::normalize_active_from_sparse(
                            &mut candidate,
                            &owners,
                            &reference.selections,
                        )?;
                        author = refs::Index::default();
                        for slot in owners.values() {
                            let reference = objects.put(
                                reference.project,
                                refs::Role::AuthorOwner,
                                slot,
                                &mut b,
                            )?;
                            author = author.put(slot.owner.to_string(), reference, &mut b)?;
                        }
                        catalog_value = super::reference_resources::project_resource_metadata(
                            reference.catalog_value.as_ref(),
                            &candidate.catalog,
                            &mut b,
                        )?;
                        let mut raw = catalog_value.as_ref().clone();
                        for (id, record) in &candidate.catalog.revisions {
                            if raw.revisions.get(id).is_some_and(|old| old != record) {
                                return Err(refs::invalid("topology history immutable revision"));
                            }
                            raw.revisions.entry(*id).or_insert_with(|| record.clone());
                        }
                        catalog_value = Arc::new(raw);
                        catalog = objects.put(
                            reference.project,
                            refs::Role::Catalog,
                            catalog_value.as_ref(),
                            &mut b,
                        )?;
                        folders_ref = target.folders.clone();
                        folders = Some(folders_ref.clone());
                        folders_value = step
                            .resource_folders(&target.folders)
                            .ok_or_else(|| refs::invalid("topology target Folder cache"))?
                            .clone();
                        archive = target.archive.clone();
                        archive_value = step
                            .resource_archive(&target.archive)
                            .ok_or_else(|| refs::invalid("topology target Archive cache"))?
                            .clone();
                        settings_value = Arc::new(crate::settings::current_settings(&candidate));
                        settings = objects.put(
                            reference.project,
                            refs::Role::Settings,
                            settings_value.as_ref(),
                            &mut b,
                        )?;
                        let original_changes = if undo {
                            step.reverse_changes()
                        } else {
                            step.forward_changes()
                        };
                        super::reference_resources::resource_transition_changes(
                            original_changes,
                            &reference.owners,
                            &owners,
                            &reference.selections,
                            &mut b,
                        )?
                    }

                    refs::Effect::AssetPaths {
                        before_catalog,
                        after_catalog,
                        before_folders,
                        after_folders,
                        ..
                    } => {
                        let (source_folder, target_folder) = if undo {
                            (after_folders, before_folders)
                        } else {
                            (before_folders, after_folders)
                        };
                        refs::require(
                            reference.folders_ref == *source_folder,
                            "joint path history original Folder source",
                        )?;
                        let (source, target) = if undo {
                            (after_catalog, before_catalog)
                        } else {
                            (before_catalog, after_catalog)
                        };
                        let source_value = step.asset_path_catalog(source).ok_or_else(|| {
                            refs::invalid("asset path history source cache missing")
                        })?;
                        let target_value = step.asset_path_catalog(target).ok_or_else(|| {
                            refs::invalid("asset path history target cache missing")
                        })?;
                        refs::require(
                            super::reference_asset_paths::same_paths(
                                &self.state.catalog,
                                source_value.as_ref(),
                            ),
                            "asset path history exact source projection",
                        )?;
                        for required in step.authorization_requirements(undo) {
                            self.authorize_requirement(&command.principal, required)?;
                        }
                        use db::ReversibleOperation;
                        let mut replay = step.clone();
                        if undo {
                            replay.revert(&mut candidate).map_err(operation_error)?;
                        } else {
                            replay.apply(&mut candidate).map_err(operation_error)?;
                        }
                        refs::require(
                            super::reference_asset_paths::same_paths(
                                &candidate.catalog,
                                target_value.as_ref(),
                            ),
                            "asset path history full target projection",
                        )?;
                        let actual_folders =
                            super::reference_folders::from_state(&candidate, &mut b)?;
                        let folder_ref = objects.put(
                            reference.project,
                            refs::Role::Folders,
                            &actual_folders,
                            &mut b,
                        )?;
                        refs::require(
                            folder_ref == *target_folder,
                            "joint path exact Folder endpoint",
                        )?;
                        folders_ref = target_folder.clone();
                        folders = Some(folders_ref.clone());
                        folders_value = Arc::new(actual_folders);
                        catalog_value = super::reference_asset_paths::project_catalog_paths(
                            reference.catalog_value.as_ref(),
                            &candidate.catalog,
                            &mut b,
                        )?;
                        catalog = objects.put(
                            reference.project,
                            refs::Role::Catalog,
                            catalog_value.as_ref(),
                            &mut b,
                        )?;
                        if undo {
                            step.reverse_changes().to_vec()
                        } else {
                            step.forward_changes().to_vec()
                        }
                    }
                    refs::Effect::Folders { before, after, .. } => {
                        let (source, target) = if undo {
                            (after, before)
                        } else {
                            (before, after)
                        };
                        refs::require(
                            reference.folders_ref == *source,
                            "folder history exact source",
                        )?;
                        for required in step.authorization_requirements(undo) {
                            self.authorize_requirement(&command.principal, required)?;
                        }
                        use db::ReversibleOperation;
                        let mut replay = step.clone();
                        if undo {
                            replay.revert(&mut candidate).map_err(operation_error)?;
                        } else {
                            replay.apply(&mut candidate).map_err(operation_error)?;
                        }
                        let value = super::reference_folders::from_state(&candidate, &mut b)?;
                        let actual =
                            objects.put(reference.project, refs::Role::Folders, &value, &mut b)?;
                        refs::require(actual == *target, "folder replay full endpoint")?;
                        folders_ref = target.clone();
                        folders = Some(target.clone());
                        folders_value = Arc::new(value);
                        if undo {
                            step.reverse_changes().to_vec()
                        } else {
                            step.forward_changes().to_vec()
                        }
                    }
                    refs::Effect::Settings { before, after, .. } => {
                        let (source, target) = if undo {
                            (after, before)
                        } else {
                            (before, after)
                        };
                        refs::require(
                            reference.settings == *source,
                            "Settings history exact source",
                        )?;
                        for required in step.authorization_requirements(undo) {
                            self.authorize_requirement(&command.principal, required)?;
                        }
                        use db::ReversibleOperation;
                        let mut replay = step.clone();
                        if undo {
                            replay.revert(&mut candidate).map_err(operation_error)?;
                        } else {
                            replay.apply(&mut candidate).map_err(operation_error)?;
                        }
                        settings = target.clone();
                        settings_value = Arc::new(crate::settings::current_settings(&candidate));
                        catalog_value = super::reference_settings::project_catalog_metadata(
                            reference.catalog_value.as_ref(),
                            &candidate,
                            &mut b,
                        )?;
                        catalog = objects.put(
                            reference.project,
                            refs::Role::Catalog,
                            catalog_value.as_ref(),
                            &mut b,
                        )?;
                        if undo {
                            step.reverse_changes().to_vec()
                        } else {
                            step.forward_changes().to_vec()
                        }
                    }
                    refs::Effect::Domain {
                        owner,
                        before,
                        after,
                        before_revision,
                        after_revision,
                        codec,
                        delta: delta_ref,
                        ..
                    } => {
                        let (source, target, source_revision, target_revision) = if undo {
                            (after, before, after_revision, before_revision)
                        } else {
                            (before, after, before_revision, after_revision)
                        };
                        let actual = owners
                            .get(owner)
                            .ok_or_else(|| refs::invalid("replay owner missing"))?;
                        refs::require(
                            actual.image == *source && actual.revision == *source_revision,
                            "replay source semantic image",
                        )?;
                        let [ProjectResourceOperation::ApplyDomainDelta { delta, .. }] =
                            step.operations()
                        else {
                            return Err(refs::invalid("normalized replay payload"));
                        };
                        let copy = candidate
                            .working_copies
                            .get_mut(owner)
                            .ok_or_else(|| refs::invalid("replay author copy missing"))?;
                        let body = copy
                            .bytes
                            .working_state()
                            .filter(|s| s.schema() == codec.working_schema)
                            .ok_or_else(|| refs::invalid("replay reducer schema"))?;
                        let adapter = self.adapter_for(*owner)?;
                        refs::descriptor_matches(&refs::descriptor(adapter.as_ref())?, codec)?;
                        let next =
                            crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                                body.as_ref(),
                                delta,
                                undo,
                                delta_ref.length,
                                &mut b,
                                || adapter.validate_persisted_delta(*owner, &codec.working_schema, delta),
                            )?;
                        let dirty = reference
                            .selections
                            .get(owner)
                            .is_none_or(|saved| *target != saved.image);
                        copy.bytes = crate::ProjectDocumentBytes::from_working_state(next);
                        copy.revision = *target_revision;
                        copy.dirty = dirty;
                        let slot = refs::AuthorOwner {
                            pinned_content: super::reference_dependencies::clone_blobs(
                                &reference
                                    .owners
                                    .get(owner)
                                    .ok_or_else(|| refs::invalid("replay source owner missing"))?
                                    .pinned_content,
                                &mut b,
                            )?,
                            auxiliary: super::reference_dependencies::clone_blobs(
                                &reference
                                    .owners
                                    .get(owner)
                                    .ok_or_else(|| refs::invalid("replay source owner missing"))?
                                    .auxiliary,
                                &mut b,
                            )?,
                            owner: *owner,
                            image: *target,
                            revision: *target_revision,
                        };
                        let r = objects.put(
                            reference.project,
                            refs::Role::AuthorOwner,
                            &slot,
                            &mut b,
                        )?;
                        author = author.put(owner.to_string(), r, &mut b)?;
                        owners.insert(*owner, slot);
                        let mut actual = if undo {
                            step.reverse_changes().to_vec()
                        } else {
                            step.forward_changes().to_vec()
                        };
                        for c in &mut actual {
                            if let ProjectChange::WorkingCopyChanged { asset, dirty: flag } = c {
                                if asset == owner {
                                    *flag = dirty;
                                }
                            }
                        }
                        actual
                    }
                    refs::Effect::DomainFull {
                        owner,
                        before,
                        after,
                        before_revision,
                        after_revision,
                        codec,
                        ..
                    } => {
                        let (source, target, source_revision, target_revision) = if undo {
                            (after, before, after_revision, before_revision)
                        } else {
                            (before, after, before_revision, after_revision)
                        };
                        let actual = owners
                            .get(owner)
                            .ok_or_else(|| refs::invalid("Full replay owner missing"))?;
                        refs::require(
                            actual.image == *source && actual.revision == *source_revision,
                            "Full replay exact semantic source",
                        )?;
                        for required in step.authorization_requirements(undo) {
                            self.authorize_requirement(&command.principal, required)?;
                        }
                        let adapter = self.adapter_for(*owner)?;
                        refs::descriptor_matches(&refs::descriptor(adapter.as_ref())?, codec)?;
                        use db::ReversibleOperation;
                        let mut replay = step.clone();
                        // SetWorkingCopy 的 dirty 位可能被后来的 Saved selection 改变；
                        // 原正文/revision/opaque root 不变，只按当前选择重定派生 dirty。
                        if let Some(copy) = candidate.working_copies.get_mut(owner) {
                            let expected = if undo {
                                step.operations().iter().find_map(|op| match op {
                                    ProjectResourceOperation::SetWorkingCopy {
                                        after: Some(c),
                                        ..
                                    } => Some(c.dirty),
                                    _ => None,
                                })
                            } else {
                                step.operations().iter().find_map(|op| match op {
                                    ProjectResourceOperation::SetWorkingCopy {
                                        before: Some(c),
                                        ..
                                    } => Some(c.dirty),
                                    _ => None,
                                })
                            };
                            if let Some(dirty) = expected {
                                copy.dirty = dirty;
                            }
                        }
                        if undo {
                            replay.revert(&mut candidate).map_err(operation_error)?;
                        } else {
                            replay.apply(&mut candidate).map_err(operation_error)?;
                        }
                        let dirty = reference
                            .selections
                            .get(owner)
                            .is_none_or(|saved| *target != saved.image);
                        let copy = candidate
                            .working_copies
                            .get_mut(owner)
                            .ok_or_else(|| refs::invalid("Full replay body missing"))?;
                        refs::require(
                            copy.revision == *target_revision
                                && copy
                                    .bytes
                                    .working_state()
                                    .is_some_and(|root| root.schema() == codec.working_schema),
                            "Full replay owning endpoint",
                        )?;
                        copy.dirty = dirty;
                        let slot = refs::AuthorOwner {
                            pinned_content: super::reference_dependencies::clone_blobs(
                                &reference
                                    .owners
                                    .get(owner)
                                    .ok_or_else(|| refs::invalid("replay source owner missing"))?
                                    .pinned_content,
                                &mut b,
                            )?,
                            auxiliary: super::reference_dependencies::clone_blobs(
                                &reference
                                    .owners
                                    .get(owner)
                                    .ok_or_else(|| refs::invalid("replay source owner missing"))?
                                    .auxiliary,
                                &mut b,
                            )?,
                            owner: *owner,
                            image: *target,
                            revision: *target_revision,
                        };
                        let r = objects.put(
                            reference.project,
                            refs::Role::AuthorOwner,
                            &slot,
                            &mut b,
                        )?;
                        author = author.put(owner.to_string(), r, &mut b)?;
                        owners.insert(*owner, slot);
                        let mut actual = if undo {
                            step.reverse_changes().to_vec()
                        } else {
                            step.forward_changes().to_vec()
                        };
                        for change in &mut actual {
                            if let ProjectChange::WorkingCopyChanged { asset, dirty: flag } = change
                            {
                                if asset == owner {
                                    *flag = dirty;
                                }
                            }
                        }
                        actual
                    }
                    refs::Effect::SavedSelection { .. } => {
                        for required in step.authorization_requirements(undo) {
                            self.authorize_requirement(&command.principal, required)?;
                        }
                        let patch = super::reference_selection::SelectionReplay::prepare(
                            reference,
                            &self.state,
                            step,
                            undo,
                            &mut objects,
                            &mut b,
                        )?;
                        refs::require(
                            patch.matches(&self.state),
                            "selection prepare actual source",
                        )?;
                        selected_settings = patch.selected_settings.clone();
                        selected_settings_value = patch.selected_settings_value.clone();
                        selected_archive = patch.selected_archive.clone();
                        selected_archive_value = patch.selected_archive_value.clone();
                        selected_folders_value = patch.selected_folders_value.clone();
                        selected_resource_catalog = patch.selected_resource_catalog.clone();
                        selected_resource_catalog_value =
                            patch.selected_resource_catalog_value.clone();
                        selected_folders_ref = patch.selected_folders_ref.clone();
                        selected_folders = patch.selected_folders.clone();
                        interpretation = Some((patch.saved.clone(), patch.selections.clone()));
                        let changes = patch.changes.clone();
                        patch.install(&mut candidate)?;
                        changes
                    }
                };
                let mut next_history = self.history.clone();
                if undo {
                    refs::require(
                        next_history.commit_undo::<ProjectResourceState>(),
                        "undo original leaf",
                    )?;
                } else {
                    refs::require(
                        next_history.commit_redo::<ProjectResourceState>(),
                        "redo original leaf",
                    )?;
                }
                (
                    Some(candidate),
                    Next::Move(next_history),
                    author,
                    reference.images.clone(),
                    owners,
                    objects,
                    changes,
                    step.requirements_for_history(&self.state.catalog, undo),
                    if undo {
                        refs::WalKind::Undo
                    } else {
                        refs::WalKind::Redo
                    },
                    Some(
                        self.state_epoch
                            .checked_add(1)
                            .ok_or_else(|| refs::budget("state epoch exhausted"))?,
                    ),
                    self.edit_seq
                        .checked_add(1)
                        .ok_or_else(|| refs::budget("edit sequence exhausted"))?,
                )
            }
            _ => {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "no reference-format producer; rejected before acceptance",
                ));
            }
        };
        let next_history = match &next {
            Next::Execute(plan) => plan.candidate_history(),
            Next::Move(history) => history.clone(),
            Next::Noop => self.history.clone(),
        };
        let result = ProjectSessionEditResult {
            command_id: request.command.command_id,
            status: ProjectSessionEditStatus::AcceptedInSession,
            published_revision: self.revision,
            from,
            to: ProjectEditCursor {
                session: from.session,
                seq: next_seq,
            },
            changes: changes.clone(),
            history: history_state(&next_history),
            diagnostics: Vec::new(),
        };
        let (saved, selections) = interpretation
            .unwrap_or_else(|| (reference.saved.clone(), reference.selections.clone()));
        let task =
            refs::HistoryAdmissionTask::new(reference, &next_history, objects, history_budget)?;
        Ok(ReferenceSemanticCandidate {
            request: request.clone(),
            live_source: reference.live_source(),
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy: self.entrypoint_policy_generation,
            history: self.history.clone(),
            candidate,
            next,
            next_history,
            author,
            images,
            owners,
            saved,
            selections,
            changes,
            requirements,
            kind,
            result,
            next_ids: ids,
            next_epoch,
            hot: budget,
            task,
            catalog,
            catalog_value,
            settings,
            selected_settings,
            selected_resource_catalog,
            selected_resource_catalog_value,
            settings_value,
            selected_settings_value,
            archive,
            selected_archive,
            archive_value,
            selected_archive_value,
            folders_value,
            selected_folders_value,
            folders,
            selected_folders,
            folders_ref,
            selected_folders_ref,
        })
    }
    pub(crate) fn finish_reference_candidate(
        &self,
        mut value: ReferenceSemanticCandidate<G>,
    ) -> Result<ReferenceCandidateFinish<G>, ProjectCommandError> {
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference candidate source missing"))?;
        if self.state_epoch != value.epoch
            || self.review_allocation_epoch != value.allocation
            || self.entrypoint_policy_generation != value.policy
            || !self.history.shares_root_with(&value.history)
            || self.edit_cursor() != value.request.expected
            || reference.live_source() != value.live_source
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "original history candidate source changed",
            ));
        }
        let effective =
            self.session_edit_command(&value.request.command, value.request.expected)?;
        self.validate_request(effective.as_ref())?;
        for requirement in &value.requirements {
            self.authorize_requirement(&value.request.command.principal, requirement)?;
        }
        reference.ensure_accept()?;
        let reserve = if matches!(&value.next, Next::Execute(_)) {
            64 * 1024
        } else {
            0
        };
        if value
            .task
            .logical_bytes()?
            .checked_add(reserve)
            .is_none_or(|n| n > refs::HISTORY_BYTES as u128)
        {
            let trimmed = match &mut value.next {
                Next::Execute(prepared) => prepared.trim_oldest_undo_for_admission(),
                _ => false,
            };
            if !trimmed {
                return Err(refs::budget(
                    "single operation / protected history closure exceeds admission",
                ));
            }
            if let Next::Execute(prepared) = &value.next {
                value.next_history = prepared.candidate_history();
                value.result.history = history_state(&value.next_history);
            }
            value.task.restart(&value.next_history)?;
            return Ok(ReferenceCandidateFinish::Continue(value));
        }
        let (history_ref, history_ledger, objects) = value.task.take_result()?;
        let event = reference.event_with_history(
            &value.request,
            &value.result,
            value.kind.clone(),
            &value.next_history,
            value.author.clone(),
            value.images.clone(),
            value.owners.clone(),
            value.saved.clone(),
            value.selections.clone(),
            objects,
            value.catalog.clone(),
            value.catalog_value.clone(),
            value.settings.clone(),
            value.selected_settings.clone(),
            value.selected_resource_catalog.clone(),
            value.selected_resource_catalog_value.clone(),
            value.archive.clone(),
            value.selected_archive.clone(),
            value.archive_value.clone(),
            value.selected_archive_value.clone(),
            value.settings_value.clone(),
            value.selected_settings_value.clone(),
            value.folders.clone(),
            value.selected_folders.clone(),
            value.folders_ref.clone(),
            value.selected_folders_ref.clone(),
            value.folders_value.clone(),
            value.selected_folders_value.clone(),
            history_ref,
            history_ledger,
            &mut value.hot,
        )?;
        let ReferenceSemanticCandidate {
            request,
            live_source,
            epoch,
            allocation,
            policy,
            history,
            candidate,
            next,
            changes,
            requirements,
            result,
            next_ids,
            next_epoch,
            ..
        } = value;
        let affected_assets = changes
            .iter()
            .filter_map(|c| match c {
                ProjectChange::Semantic { asset, .. }
                | ProjectChange::WorkingCopyChanged { asset, .. } => Some(*asset),
                _ => None,
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let preview = crate::ProjectCommandPreview {
            command_id: request.command.command_id,
            expected_revision: request.command.expected_revision,
            changes,
            affected_assets,
            semantic_mapping: Vec::new(),
            imported_assets: Default::default(),
        };
        Ok(ReferenceCandidateFinish::Ready(ReferenceReview {
            request,
            preview,
            requirements,
            live_source,
            // 普通事件只绑定原作者事实；后台投影进展不使原候选失效。
            projection_source: None,
            epoch,
            allocation,
            policy,
            history,
            candidate,
            next,
            event,
            result,
            next_ids,
            next_epoch,
        }))
    }
    pub(super) fn apply_reference_edit(
        &mut self,
        plan: ReferenceReview<G>,
    ) -> ProjectSessionEditResult {
        let check = (|| {
            if self.state_epoch != plan.epoch
                || self.review_allocation_epoch != plan.allocation
                || self.entrypoint_policy_generation != plan.policy
                || !self.history.shares_root_with(&plan.history)
                || self.edit_cursor() != plan.request.expected
                || self.reference.as_ref().is_none_or(|r| {
                    r.live_source() != plan.live_source
                        || plan
                            .projection_source
                            .as_ref()
                            .is_some_and(|source| r.projection_source().as_ref() != Some(source))
                })
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "prepared command source/interpretation/history changed",
                ));
            }
            let effective =
                self.session_edit_command(&plan.request.command, plan.request.expected)?;
            self.validate_request(effective.as_ref())?;
            // 延后期间权限仍按原候选的完整需求重验，不能以投影任务代替授权。
            for requirement in &plan.requirements {
                self.authorize_requirement(&plan.request.command.principal, requirement)?;
            }
            self.reference
                .as_ref()
                .ok_or_else(|| refs::invalid("reference session missing"))?
                .ensure_accept()?;
            if let Next::Execute(prepared) = &plan.next {
                require_history_source(&self.history, prepared)?;
            }
            Ok(())
        })();
        if let Err(error) = check {
            return self.edit_failure(&plan.request.command, error);
        }
        let lane_handle = self
            .reference
            .as_ref()
            .expect("checked reference source")
            .lane
            .clone();
        let lane = match lane_handle.lock() {
            Ok(lane) => lane,
            Err(_) => {
                return self.edit_failure(
                    &plan.request.command,
                    refs::invalid("publication lane poisoned"),
                );
            }
        };
        if let Err(error) = lane.acceptance_gate() {
            return self.edit_failure(&plan.request.command, error);
        }
        let (reserved, pending_bytes) = match self
            .reference
            .as_ref()
            .expect("checked reference source")
            .reserve_prepared_event(&plan.event)
        {
            Ok(reserved) => reserved,
            Err(error) => return self.edit_failure(&plan.request.command, error),
        };
        let history_after = match &plan.next {
            Next::Execute(next) => next.candidate_history(),
            Next::Move(next) => next.clone(),
            Next::Noop => self.history.clone(),
        };
        let (tail_kind, entry) = match &plan.next {
            Next::Execute(next) => (
                super::reference_save::AcceptedTailKind::Execute,
                Some(next.entry_lease()),
            ),
            Next::Move(_) => {
                if matches!(plan.request.command.command, ProjectCommand::Undo) {
                    (
                        super::reference_save::AcceptedTailKind::Undo,
                        self.history.next_undo_entry(),
                    )
                } else {
                    (
                        super::reference_save::AcceptedTailKind::Redo,
                        self.history.next_redo_entry(),
                    )
                }
            }
            Next::Noop => (super::reference_save::AcceptedTailKind::Noop, None),
        };
        let original_save_flight = lane.save.clone();
        let tail_ticket = if let Some(flight) = &original_save_flight {
            match flight.before_accept(
                self,
                plan.candidate.as_ref().unwrap_or(&self.state),
                &history_after,
                &plan.event,
                &plan.result,
                plan.next_epoch.unwrap_or(self.state_epoch),
                tail_kind,
                entry,
            ) {
                Ok(ticket) => Some(ticket),
                Err(error) => return self.edit_failure(&plan.request.command, error),
            }
        } else {
            None
        };
        if let Some(candidate) = plan.candidate {
            self.state = candidate;
        }
        match plan.next {
            Next::Execute(prepared) => self
                .history
                .commit_prepared::<ProjectResourceState>(prepared),
            Next::Move(history) => self.history = history,
            Next::Noop => {}
        }
        if let Some(epoch) = plan.next_epoch {
            self.state_epoch = epoch;
            self.edit_seq = plan.result.to.seq;
            self.ids = plan.next_ids;
        }
        let runtime = self.reference.as_mut().expect("checked reference source");
        runtime.install_reservations(reserved);
        runtime.install(plan.event, pending_bytes);
        if let Some(ticket) = tail_ticket {
            ticket.commit();
        }
        drop(lane);
        self.remember_edit_receipt(&plan.request, &plan.result);
        plan.result
    }
}
