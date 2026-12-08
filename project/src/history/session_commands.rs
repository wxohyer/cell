//! 项目资源会话的外部变更应用、命令准备/执行与变更集构建。

use super::*;

impl<S, G> ProjectResourceSession<S, G>
where
    S: AsyncStorage,
    G: IdGenerator + Clone,
{
    pub async fn prepare_external_changes(
        &self,
        principal: PrincipalContext,
        paths: &[String],
    ) -> Result<crate::ExternalChangePlan, ProjectCommandError> {
        crate::external_plan::prepare(
            &self.storage,
            &self.state,
            self.revision,
            principal,
            paths,
            &self.domain_adapters,
        )
        .await
    }

    pub async fn apply_external_changes(
        &mut self,
        plan: crate::ExternalChangePlan,
        resolutions: &std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> ProjectCommandResult {
        let request = ProjectCommandRequest {
            command_id: plan.command,
            expected_revision: plan.revision,
            principal: plan.principal.clone(),
            label: "Resolve external author content".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ReloadExternalChanges,
        };
        if self.has_unpublished_edits() {
            return self.failure(
                &request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "external publication cannot implicitly publish pending session edits",
                ),
            );
        }
        if let Err(error) = self.validate_request(&request) {
            return self.failure(&request, error);
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        match publisher.head().await {
            Ok(Some(head)) if head == plan.head => {}
            _ => {
                return self.failure(
                    &request,
                    ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "external plan Head changed",
                    ),
                );
            }
        }
        // Re-read every reviewed source before building the candidate. The publication kernel
        // also compares these hashes when capturing before-images and again before each write.
        for entry in plan.entries() {
            match crate::external_plan::read_optional(&self.storage, &entry.path).await {
                Ok(bytes)
                    if bytes.as_ref().map(|bytes| db::BlobId::for_bytes(bytes)) == entry.hash => {}
                Ok(_) => {
                    return self.failure(
                        &request,
                        ProjectCommandError::new(
                            ProjectErrorCode::RevisionConflict,
                            "external content changed after planning",
                        ),
                    );
                }
                Err(error) => return self.failure(&request, error),
            }
        }
        let mut ids = self.ids.clone();
        let change = match crate::external_plan::build(
            &self.storage,
            &self.state,
            &plan,
            resolutions,
            &self.domain_adapters,
            &mut ids,
        )
        .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(&request, error),
        };
        let change = match self.complete_domain_dependencies(&request.principal, change) {
            Ok(change) => change,
            Err(error) => return self.failure(&request, error),
        };
        let change = match self
            .complete_domain_relations(
                &request.principal,
                change,
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(&request, error),
        };
        if let Err(error) = self.authorize_change_set(&request.principal, &change, false) {
            return self.failure(&request, error);
        }
        if let Err(error) = self.check_deleted_domain_references(&change).await {
            return self.failure(&request, error);
        }
        let forward = change.forward_changes().to_vec();
        match self.commit_change_set(&request, change, ids, forward).await {
            Ok((revision, changes, history)) => self.applied(&request, revision, changes, history),
            Err(error) => self.failure(&request, error),
        }
    }

    /// Prepares a committable review object; it performs no persistent writes.
    pub async fn prepare_command(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<crate::PreparedProjectCommand<G>, ProjectCommandError> {
        if self.reference.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "reference author commands require the exact edit-cursor prepare_session_edit API; Save uses scoped publication",
            ));
        }
        if self.has_unpublished_edits() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "session has unpublished edits; publish before a durable command",
            ));
        }
        self.validate_request(request)?;
        if self.prepared_outcomes.noop_result(request).is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "command ID was already accepted as a no-op; read its original receipt",
            ));
        }
        if request.dry_run
            || matches!(
                request.command,
                ProjectCommand::Undo
                    | ProjectCommand::Redo
                    | ProjectCommand::CreateCheckpoint { .. }
            )
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "prepare_command needs a regular command with dry_run=false; preparing itself never commits",
            ));
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let head = publisher
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?
            .ok_or_else(|| {
                ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, "managed Head missing")
            })?;
        if head.generation != self.revision.value() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed before preparation",
            ));
        }
        let mut next_ids = self.ids.clone();
        let change = self.prepare_change_set(request, &mut next_ids).await?;
        let change = self.complete_domain_dependencies(&request.principal, change)?;
        let change = self
            .complete_domain_relations(
                &request.principal,
                change,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        self.check_deleted_domain_references(&change).await?;
        self.authorize_change_set(&request.principal, &change, false)?;
        self.validate_change_documents(&change).await?;
        if publisher
            .head()
            .await
            .map_err(|error| persistence_error(error.into()))?
            != Some(head.clone())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "Head changed while preparing command",
            ));
        }
        Ok(crate::PreparedProjectCommand {
            outcome_ticket: self
                .prepared_outcomes
                .ticket(self.state.catalog.project_id, request),
            request: request.clone(),
            change,
            next_ids,
            head,
            state_epoch: self.state_epoch,
            adapter_count: self.domain_adapters.len(),
            import: None,
        })
    }

    pub async fn apply_prepared(
        &mut self,
        prepared: crate::PreparedProjectCommand<G>,
    ) -> ProjectCommandResult {
        if !self.prepared_outcomes.matches_plan(
            &prepared.outcome_ticket,
            self.state.catalog.project_id,
            &prepared.request,
        ) {
            return self.failure(
                &prepared.request,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidTarget,
                    "prepared command belongs to another session or preparation identity",
                ),
            );
        }
        let ticket = prepared.outcome_ticket.clone();
        if !self
            .prepared_outcomes
            .begin(ticket.clone(), prepared.head.clone())
        {
            return self.failure(
                &prepared.request,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "prepared command has already been attempted",
                ),
            );
        }
        self.prepared_publication_fault = None;
        let result = self.apply_prepared_inner(prepared).await;
        let fault = self.prepared_publication_fault.take();
        self.prepared_outcomes.finish(&ticket, &result, fault);
        result
    }

    pub(super) async fn apply_prepared_inner(
        &mut self,
        prepared: crate::PreparedProjectCommand<G>,
    ) -> ProjectCommandResult {
        let request = &prepared.request;
        if self.has_unpublished_edits() {
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "session has unpublished edits; publish before a durable command",
                ),
            );
        }
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        if self.state_epoch != prepared.state_epoch
            || self.domain_adapters.len() != prepared.adapter_count
            || !matches!(publisher.head().await, Ok(Some(head)) if head == prepared.head)
        {
            return self.failure(request, ProjectCommandError::new(ProjectErrorCode::RevisionConflict,
                "reviewed command no longer matches this project, Head, state, or adapter registry"));
        }
        if let Err(error) = self.authorize_change_set(&request.principal, &prepared.change, false) {
            return self.failure(request, error);
        }
        if let Some(previous) = self.prepared_outcomes.noop_result(request) {
            return match previous {
                Ok((receipt, _)) => receipt,
                Err(error) => self.failure(request, error),
            };
        }
        // An empty Save All or a domain-proven semantic no-op is a successful
        // observation, not another publication or Undo item. Semantic byte and
        // delta edits always retain operations even when their Diff is empty.
        if prepared.change.operations().is_empty()
            && (matches!(request.command, ProjectCommand::SaveAll)
                || matches!(request.command, ProjectCommand::ApplySemanticAction { .. })
                    && prepared.change.is_verified_domain_noop())
        {
            let receipt = self.validated(request);
            if matches!(request.command, ProjectCommand::ApplySemanticAction { .. }) {
                self.prepared_outcomes
                    .remember_noop(request, &receipt, self.edit_cursor());
            }
            return receipt;
        }
        if matches!(request.command, ProjectCommand::ImportResourceGraph { .. })
            != prepared.import.is_some()
        {
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "import command requires its bound sealed graph",
                ),
            );
        }
        if let Some(import) = &prepared.import {
            let sealed = match self
                .validate_import_seal(&import.seal, &request.principal, &import.context)
                .await
            {
                Ok((_, blobs)) => blobs,
                Err(error) => return self.failure(request, import_prepare::import_error(error)),
            };
            if sealed != *prepared.change.staged_objects {
                return self.failure(
                    request,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "prepared graph no longer matches its seal",
                    ),
                );
            }
            if let Err(error) = self.consume_import_seal(&import.seal, &request.principal) {
                return self.failure(request, import_prepare::import_error(error));
            }
        }
        let changes = prepared.change.forward_changes().to_vec();
        match self
            .commit_change_set(request, prepared.change, prepared.next_ids, changes)
            .await
        {
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    pub async fn prepare(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        if self.reference.is_some() {
            return self.prepare_reference_intent(request);
        }
        self.validate_request(request)?;
        if matches!(request.command, ProjectCommand::Undo | ProjectCommand::Redo) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "Undo and Redo are prepared from project history",
            ));
        }
        let mut ids = self.ids.clone();
        let prepared = self.prepare_change_set(request, &mut ids).await?;
        let prepared = self.complete_domain_dependencies(&request.principal, prepared)?;
        let prepared = self
            .complete_domain_relations(
                &request.principal,
                prepared,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        self.check_deleted_domain_references(&prepared).await?;
        self.authorize_change_set(&request.principal, &prepared, false)?;
        self.validate_change_documents(&prepared).await?;
        Ok(prepared)
    }

    pub async fn execute(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        if self.reference.is_some() {
            if request.dry_run {
                return match self.prepare_reference_intent(request) {
                    Ok(_) => self.validated(request),
                    Err(error) => self.failure(request, error),
                };
            }
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "reference project writes require cursor-bound author or scoped Save commands",
                ),
            );
        }
        if let Some(previous) = self.prepared_outcomes.noop_result(request) {
            return match previous {
                Ok((receipt, _)) => receipt,
                Err(error) => self.failure(request, error),
            };
        }
        if self.has_unpublished_edits() {
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "session has unpublished edits; publish before a durable command",
                ),
            );
        }
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        match request.command {
            ProjectCommand::Undo => self.undo(request).await,
            ProjectCommand::Redo => self.redo(request).await,
            ProjectCommand::CreateCheckpoint { ref message } => {
                self.create_checkpoint(request, message).await
            }
            _ => {
                if request.dry_run {
                    return match self.prepare(request).await {
                        Ok(_) => self.validated(request),
                        Err(error) => self.failure(request, error),
                    };
                }
                match self.prepare_command(request).await {
                    Ok(prepared) => self.apply_prepared(prepared).await,
                    Err(error) => self.failure(request, error),
                }
            }
        }
    }

    pub(super) async fn prepare_change_set(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        match &request.command {
            ProjectCommand::UpdateProjectSettings { .. }
            | ProjectCommand::RefreshProjectSettings { .. } => {
                self.prepare_settings_change(request, ids).await
            }
            ProjectCommand::SaveAll => self.prepare_save_all(request, ids),
            ProjectCommand::ReplaceAssetContent { .. } => {
                self.prepare_content_replacement(request, ids).await
            }
            ProjectCommand::ExtractDomainArtifact { .. } => {
                self.prepare_domain_extraction(request, ids).await
            }
            ProjectCommand::DuplicateAssets { assets, .. } => {
                self.authorize(&request.principal, "project.resource.duplicate")?;
                self.authorize(&request.principal, "project.resource.create")?;
                for asset in assets {
                    self.authorize_requirement(
                        &request.principal,
                        &crate::AuthorizationRequirement::asset(
                            &self.state.catalog,
                            "asset.view",
                            *asset,
                        ),
                    )?;
                }
                crate::copy::prepare_copy(
                    &self.storage,
                    &self.state,
                    request,
                    &self.domain_adapters,
                )
                .await
            }

            ProjectCommand::ApplySemanticAction {
                asset,
                request: action,
            } => {
                self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "project.domain.edit",
                        *asset,
                    ),
                )?;
                let adapter = self.adapter_for(*asset)?;
                let baseline = if !self.state.working_copies.contains_key(asset) {
                    if let Some(revision) = self.state.catalog.assets[asset].current_revision {
                        let blob = self.state.catalog.revisions[&revision]
                            .blobs
                            .iter()
                            .find(|blob| blob.role == "content")
                            .ok_or_else(|| {
                                ProjectCommandError::new(
                                    ProjectErrorCode::InvalidRequest,
                                    "saved document lacks content",
                                )
                            })?;
                        let hex = blob.blob.hex();
                        let bytes = crate::external_plan::read_optional(
                            &self.storage,
                            &format!(".cell/objects/{}/{hex}", &hex[..2]),
                        )
                        .await?
                        .ok_or_else(|| {
                            ProjectCommandError::new(
                                ProjectErrorCode::InvalidRequest,
                                "saved document object missing",
                            )
                        })?;
                        if db::BlobId::for_bytes(&bytes) != blob.blob
                            || bytes.len() as u64 != blob.len
                        {
                            return Err(ProjectCommandError::new(
                                ProjectErrorCode::InvalidRequest,
                                "saved document hash or size mismatch",
                            ));
                        }
                        Some(bytes)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let source_bytes = self
                    .state
                    .working_copies
                    .get(asset)
                    .map(|copy| copy.bytes.as_ref().clone())
                    .or_else(|| baseline.clone());
                let source_bytes = match source_bytes {
                    Some(bytes) => bytes,
                    None => adapter.create_document(*asset)?,
                };
                let descriptors = crate::domain_relations::resolve_action_sources(
                    &self.storage,
                    &self.state,
                    &request.principal,
                    &self.domain_adapters,
                    crate::domain_relations::DomainSourceDocument {
                        adapter: adapter.as_ref(),
                        asset: *asset,
                        bytes: &source_bytes,
                    },
                    action,
                    &cell_storage::OperationContext::default().with_budget(64 * 1024 * 1024),
                )
                .await?;
                let mut action_context = crate::ProjectDomainActionContext::new(
                    self.state.catalog.project_id,
                    *asset,
                    &self
                        .state
                        .catalog
                        .assets
                        .get(asset)
                        .ok_or_else(|| {
                            ProjectCommandError::new(
                                ProjectErrorCode::TargetNotFound,
                                "action owner missing",
                            )
                        })?
                        .kind,
                    self.revision,
                )?;
                if adapter.requires_local_identity_allocation(action) {
                    action_context = action_context.with_allocated_identity(ids.next_raw());
                }
                crate::transaction::prepare_domain_change_set_with_sources(
                    &self.state,
                    *asset,
                    action,
                    &request.label,
                    request.merge_key.clone(),
                    adapter.as_ref(),
                    &request.principal,
                    baseline,
                    ids,
                    &descriptors,
                    &action_context,
                )
                .map(|change| {
                    change.with_source_reads(&self.state.catalog, descriptors.asset_ids())
                })
            }
            ProjectCommand::CommitWorkingCopy { asset, .. } => {
                let adapter = self.adapter_for(*asset)?;
                let copy = self.state.working_copies.get(asset).ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "working copy missing",
                    )
                })?;
                let reads = crate::transaction::validate_domain_references(
                    &self.state,
                    &request.principal,
                    adapter.as_ref(),
                    &copy.bytes,
                )?;
                prepare_commit_working_copy(
                    &self.state,
                    *asset,
                    &request.label,
                    adapter.as_ref(),
                    request.principal.principal(),
                    ids,
                )
                .map(|change| change.with_source_reads(&self.state.catalog, reads))
            }
            ProjectCommand::ImportFiles { files, .. } => {
                for file in files {
                    let kind = crate::transaction::imported_kind(&file.name);
                    if let Some(adapter) = self.domain_adapters.iter().find(|a| a.supports(&kind)) {
                        adapter.validate_content_only_commit(&kind, &file.bytes)?;
                    } else if crate::transaction::import_requires_adapter(&file.name) {
                        return Err(ProjectCommandError::new(
                            ProjectErrorCode::Unsupported,
                            "canonical author resource import requires a domain adapter",
                        ));
                    }
                }
                prepare_resource_change_set(
                    &self.state,
                    &request.command,
                    &request.label,
                    request.merge_key.clone(),
                    request.principal.principal(),
                    ids,
                )
            }
            _ => prepare_resource_change_set(
                &self.state,
                &request.command,
                &request.label,
                request.merge_key.clone(),
                request.principal.principal(),
                ids,
            ),
        }
    }

    /// 历史/归档/精确版本读共用已知身份解析；CurrentAuthor入口仍使用active-only adapter_for。
    pub(crate) fn known_adapter_for(
        &self,
        asset: db::AssetId,
    ) -> Result<Arc<dyn ProjectDomainAdapter>, ProjectCommandError> {
        crate::reference_format::adapter(&self.state, asset, &self.domain_adapters).cloned()
    }

    pub(crate) fn adapter_for(
        &self,
        asset: db::AssetId,
    ) -> Result<Arc<dyn ProjectDomainAdapter>, ProjectCommandError> {
        let kind = &self
            .state
            .catalog
            .assets
            .get(&asset)
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    format!("asset {asset} does not exist"),
                )
            })?
            .kind;
        self.domain_adapters
            .iter()
            .find(|adapter| adapter.supports(kind))
            .cloned()
            .ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    format!("no domain adapter is registered for {kind:?}"),
                )
            })
    }

}
