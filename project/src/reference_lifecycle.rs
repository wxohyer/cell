//! Guarded single-format lifecycle in the existing resource Session.
use super::*;
use crate::reference_format as refs;
/// In-process evidence for the actual current reference authority. It is not a
/// disk envelope, a writer capability, or a synthetic legacy Head.
#[derive(Clone, Debug)]
pub(crate) struct ReferenceReadAuthority {
    pub(crate) receipt: crate::ProjectPublicationReceipt,
    head: refs::Head,
    live_source: refs::LiveSource,
    revision: ProjectRevision,
    cursor: ProjectEditCursor,
    epoch: u64,
}
impl ReferenceReadAuthority {
    pub(crate) fn same_source(&self, other: &Self) -> bool {
        self.head == other.head
            && self.live_source == other.live_source
            && self.revision == other.revision
            && self.cursor == other.cursor
            && self.epoch == other.epoch
            && self.receipt.head_storage_image == other.receipt.head_storage_image
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    #[allow(clippy::too_many_arguments)]
    pub async fn create_with_domains(
        storage: S,
        state: ProjectResourceState,
        settings: db::ProjectSettings,
        ids: G,
        limits: HistoryLimits,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
        principal: PrincipalContext,
        guard: crate::ProjectReferenceWriterGuard,
    ) -> Result<Self, ProjectResourceSessionError> {
        Self::create_with_domains_budgeted(
            storage,
            state,
            settings,
            ids,
            limits,
            domains,
            principal,
            guard,
            refs::Budget::cold(),
        )
        .await
    }
    /// Host template 与初始 reference 发布共用一个原创建作业，不能在完成
    /// populate 后重新获得 Cold 额度。外部调用仍使用原公开 create_with_domains。
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn create_with_domains_budgeted(
        storage: S,
        mut state: ProjectResourceState,
        settings: db::ProjectSettings,
        ids: G,
        limits: HistoryLimits,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
        principal: PrincipalContext,
        guard: crate::ProjectReferenceWriterGuard,
        budget: refs::Budget,
    ) -> Result<Self, ProjectResourceSessionError> {
        require_atomic_replace(storage.capabilities_async(StorageScheme::Project).await?)?;
        settings
            .validate()
            .map_err(|e| ProjectResourceSessionError::Command(refs::invalid(e)))?;
        if state.catalog.project_name != settings.name {
            return Err(refs::invalid("creation settings/name mismatch").into());
        }
        if state.catalog.project_metadata.is_none() {
            state.catalog.project_metadata = Some(settings.metadata());
        }

        let mut session =
            Self::unpublished(storage, state, ProjectAccessMode::Writable, ids, limits);
        session.domain_adapters = domains;
        let cursor = session.edit_cursor();
        let reference = refs::Runtime::initialize(
            &session.storage,
            &mut session.state,
            &settings,
            &session.domain_adapters,
            &mut session.ids,
            cursor,
            &principal,
            guard,
            &session.history,
            budget,
        )
        .await
        .map_err(|failure| match failure.recovery {
            Some(recovery) => ProjectResourceSessionError::CreationPublication {
                error: failure.command,
                recovery,
            },
            None => ProjectResourceSessionError::Command(failure.command),
        })?;
        session.revision = ProjectRevision::new(1);
        session.published_state = Some(session.state.clone());
        session.reference = Some(reference);
        session.last_publication = Some(session.reference_publication_receipt());
        Ok(session)
    }
    pub(crate) fn creation_publication_context(
        &self,
    ) -> Option<crate::ProjectReferencePublicationRecovery> {
        self.reference
            .as_ref()
            .and_then(|runtime| runtime.creation_publication.clone())
    }
    pub async fn open_with_domains(
        storage: S,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
        guard: Option<crate::ProjectReferenceWriterGuard>,
    ) -> Result<Self, ProjectResourceSessionError> {
        let loaded = refs::load(&storage, access_mode, &domains, limits, guard)
            .await
            .map_err(ProjectResourceSessionError::Command)?;
        Self::from_reference_loaded(storage, access_mode, ids, limits, domains, loaded)
    }
    /// 消费原创建确认，沿同guard在真实存储复核exact Final后安装已验证候选；
    /// 不运行template/populate、不重解码、不恢复另一个Intent。
    pub(crate) async fn open_confirmed_creation(
        storage: S,
        confirmed: crate::creation_recovery::CreationPublicationConfirmed,
        ids: G,
    ) -> Result<Self, ProjectResourceSessionError> {
        let (loaded, domains, limits) = confirmed
            .into_verified(&storage)
            .await
            .map_err(ProjectResourceSessionError::Command)?;
        Self::from_reference_loaded(
            storage,
            ProjectAccessMode::Writable,
            ids,
            limits,
            domains,
            loaded,
        )
    }
    fn from_reference_loaded(
        storage: S,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
        loaded: refs::ReferenceLoaded,
    ) -> Result<Self, ProjectResourceSessionError> {
        let mut session = Self::unpublished(storage, loaded.state, access_mode, ids, limits);
        session.domain_adapters = domains;
        session.history = loaded.history;
        session.revision = loaded.revision;
        session.edit_session = loaded.cursor.session;
        session.edit_seq = loaded.cursor.seq;
        session.saved_through_seq = loaded.saved_through.seq;
        #[cfg(feature = "memory-first-authoring")]
        {
            session.recovery_synced_seq = loaded.cursor.seq;
        }
        session.published_state = Some(loaded.published);
        session.reference = Some(loaded.runtime);
        #[cfg(feature = "memory-first-authoring")]
        for (request, result) in loaded.receipts {
            // A recovered historical receipt never captures today's body under
            // its old cursor. Exact retained snapshots are loaded explicitly.
            let command_id = request.command.command_id;
            session.accepted_edit_ids.insert(command_id);
            session
                .edit_receipts
                .insert(command_id, (request, result, None));
            session.edit_receipt_order.push_back(command_id);
        }
        session.last_publication = Some(session.reference_publication_receipt());
        Ok(session)
    }
    pub(crate) async fn read_authority_receipt(
        &self,
    ) -> Result<ReferenceReadAuthority, ProjectResourceSessionError> {
        let reference = self.reference.as_ref().ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "read requires a managed reference-format authority",
            )
        })?;
        self.verify_read_authority(&cell_storage::OperationContext::default())
            .await
            .map_err(|error| {
                ProjectResourceSessionError::Command(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    error.to_string(),
                ))
            })?;
        Ok(ReferenceReadAuthority {
            receipt: self.reference_publication_receipt(),
            head: reference.head.head.clone(),
            live_source: reference.live_source(),
            revision: self.revision,
            cursor: self.edit_cursor(),
            epoch: self.state_epoch,
        })
    }
    pub(crate) fn reference_runtime(&self) -> Option<&refs::Runtime> {
        self.reference.as_ref()
    }
    pub(crate) async fn verify_read_authority(
        &self,
        context: &cell_storage::OperationContext,
    ) -> Result<(), crate::ProjectSessionPortError> {
        self.verify_read_authority_with_storage(&self.storage, context, None)
            .await
    }
    pub(crate) async fn verify_read_authority_with_storage<R: AsyncStorage>(
        &self,
        storage: &R,
        context: &cell_storage::OperationContext,
        budget: Option<&mut refs::Budget>,
    ) -> Result<(), crate::ProjectSessionPortError> {
        if let Some(reference) = &self.reference {
            let verified = if let Some(budget) = budget {
                reference
                    .verify_read_source_with_budget(storage, context, budget)
                    .await
            } else {
                reference.verify_read_source(storage, context).await
            };
            return verified.map_err(|e| {
                crate::ProjectSessionPortError::from_command(
                    "verify project read source",
                    if e.code == ProjectErrorCode::InvalidRequest {
                        ProjectErrorCode::RevisionConflict
                    } else {
                        e.code
                    },
                    e.message,
                )
            });
        }
        let expected = self
            .last_publication
            .as_ref()
            .and_then(|p| p.head_storage_image)
            .ok_or_else(|| {
                crate::ProjectSessionPortError::new(
                    crate::ProjectSessionErrorCode::RecoveryRequired,
                    "verify project read source",
                    "no verified HEAD",
                )
            })?;
        crate::resource_read::verify_head(storage, expected, context).await
    }
    pub(crate) fn require_reference_configuration_idle(&self) -> Result<(), ProjectCommandError> {
        #[cfg(feature = "memory-first-authoring")]
        if let Some(reference) = &self.reference {
            if reference
                .lane
                .lock()
                .map_err(|_| refs::invalid("publication lane poisoned"))?
                .save
                .is_some()
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "Save Busy; configuration remains unchanged",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn require_reference_acceptance_available(
        &self,
        operation: &'static str,
    ) -> Result<(), crate::ProjectSessionPortError> {
        if self
            .reference
            .as_ref()
            .is_some_and(|r| r.lane.lock().map(|lane| lane.sealed()).unwrap_or(true))
        {
            return Err(crate::ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::Busy,
                operation,
                "publication lane is sealed; command has not been accepted",
            ));
        }
        Ok(())
    }
    pub(crate) fn reference_settings(&self) -> Option<db::ProjectSettings> {
        self.reference.as_ref()?;
        let metadata = self.state.catalog.project_metadata.as_ref()?;
        Some(db::ProjectSettings {
            name: self.state.catalog.project_name.clone(),
            author: metadata.author.clone(),
            description: metadata.description.clone(),
            version: metadata.version.clone(),
            icon: metadata.icon.clone(),
            raytracing_enabled: metadata.raytracing_enabled,
            main: self.state.entrypoints.get("main").copied(),
        })
    }
    pub(super) fn reference_publication_receipt(&self) -> crate::ProjectPublicationReceipt {
        let mut receipt = crate::ProjectPublicationReceipt::default();
        if let Some(reference) = &self.reference {
            let hash = db::BlobId::for_bytes(&reference.head.bytes);
            receipt.head_storage_image = Some(hash);
            // The bootstrap is immutable identity, not the editable settings document.
            if let Ok(bytes) = refs::encode(
                &db::ProjectBootstrap::new(reference.project),
                refs::CONTROL_BYTES,
                &mut refs::Budget::cold(),
            ) {
                receipt
                    .paths
                    .insert("project.json".into(), Some(db::BlobId::for_bytes(&bytes)));
            }

            receipt
                .paths
                .insert(crate::publication::PROJECT_HEAD_PATH.into(), Some(hash));
        }
        receipt
    }
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Validation-only lower Command entry. It never reserves an accepted CID,
    /// installs roots, advances IDs/cursors, stages CAS objects or writes WAL.
    pub(crate) fn prepare_reference_intent(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        self.validate_request(request)?;
        if matches!(
            request.command,
            ProjectCommand::UpdateProjectSettings { .. }
        ) {
            let original = ProjectSessionEditRequest {
                command: request.clone(),
                expected: self.edit_cursor(),
            };
            return Ok(self
                .stage_reference_settings(&original, &mut refs::Budget::hot())?
                .change);
        }
        if super::reference_folders::capability(&request.command).is_some() {
            let original = ProjectSessionEditRequest {
                command: request.clone(),
                expected: self.edit_cursor(),
            };
            return Ok(self
                .stage_reference_folders(&original, &mut refs::Budget::hot())?
                .change);
        }
        let ProjectCommand::ApplySemanticAction {
            asset,
            request: action,
        } = &request.command
        else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "reference preview supports the registered scalar producer",
            ));
        };
        self.authorize_requirement(
            &request.principal,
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
                "persistent domain profile missing",
            )
        })?;
        if !profile.operations.contains(&action.operation.as_str())
            || (!adapter.supports_incremental_action(action)
                && !adapter.supports_full_action(action))
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "producer is outside reference scalar profile",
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
            .ok_or_else(|| refs::invalid("resident reducer unavailable"))?;
        let mut budget = refs::Budget::hot();
        let request_bytes = if adapter.supports_full_action(action)
            || adapter.supports_incremental_action(action)
        {
            refs::encode(request, refs::DATA_BYTES, &mut budget)?.len() as u64
        } else {
            0
        };
        let typed_upper = super::reference_domain_full::reserve_typed_try(
            adapter.as_ref(),
            *asset,
            body.as_ref(),
            copy.revision,
            action,
            request_bytes,
            &mut budget,
        )?;
        // 请求复制也在 A 预收之后；None 的旧 Adapter 保留其原预览路径。
        let mut input = action.clone();
        input.dry_run = false;
        let prepare_context = crate::ProjectDomainPrepareContext::new(
            self.state.catalog.project_id,
            *asset,
            request.command_id,
            self.edit_cursor(),
        );
        let applied = if adapter.supports_incremental_action(&input) {
            body.prepare_action_with_context(*asset, copy.revision, &input, Some(&prepare_context))?
        } else {
            None
        };
        let Some(applied) = applied else {
            let upper = super::reference_domain_full::admit_full_after_typed(
                adapter.as_ref(),
                *asset,
                body.as_ref(),
                copy.revision,
                &input,
                request_bytes,
                typed_upper,
                &mut budget,
            )?;
            super::reference_domain_full::reserve(upper, &mut budget)?;
            copy.bytes.materialize(profile.max_body_bytes as usize)?;
            let current = self
                .reference
                .as_ref()
                .ok_or_else(|| refs::invalid("reference source missing"))?;
            let before = current
                .owners
                .get(asset)
                .ok_or_else(|| refs::invalid("Full preview owner missing"))?
                .image;
            let mut original = ProjectSessionEditRequest {
                command: request.clone(),
                expected: self.edit_cursor(),
            };
            original.command.dry_run = false;
            original.command.command = ProjectCommand::ApplySemanticAction {
                asset: *asset,
                request: input.clone(),
            };
            let binding = refs::author_binding(&original, &mut budget)?;
            let id =
                refs::derive_change(current.project, &original.command, binding, *asset, before);
            let kind = &self
                .state
                .catalog
                .assets
                .get(asset)
                .ok_or_else(|| refs::invalid("Full preview asset missing"))?
                .kind;
            let mut context = crate::ProjectDomainActionContext::new(
                current.project,
                *asset,
                kind,
                self.revision,
            )?;
            if adapter.requires_local_identity_allocation(&input) {
                context = context.with_allocated_identity(refs::derive_domain_allocation(
                    current.project,
                    &original.command,
                    binding,
                    *asset,
                    before,
                ));
            }
            // 仅原同步 preview 的 immutable RAM 验证；正式 Checked 使用 owned source/witness。
            return crate::transaction::prepare_reference_full_change_set(
                &self.state,
                *asset,
                &input,
                &request.label,
                adapter.as_ref(),
                &request.principal,
                &Default::default(),
                &context,
                id,
                upper,
                None,
            );
        };
        let delta = refs::encode_for_role(
            &applied.delta,
            refs::Role::Delta,
            profile.max_delta_bytes,
            &mut budget,
        )?;
        let forward = refs::encode_for_role(
            &applied.diff,
            refs::Role::Diff,
            profile.max_paired_diff_bytes,
            &mut budget,
        )?;
        let reverse = refs::encode_for_role(
            &applied.reverse_diff,
            refs::Role::Diff,
            profile.max_paired_diff_bytes,
            &mut budget,
        )?;
        refs::require(
            forward
                .len()
                .checked_add(reverse.len())
                .is_some_and(|n| n as u64 <= profile.max_paired_diff_bytes),
            "paired Diff budget",
        )?;
        let current = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference authority absent"))?;
        let before = current
            .owners
            .get(asset)
            .ok_or_else(|| refs::invalid("source image absent"))?
            .image;
        let original = ProjectSessionEditRequest {
            command: request.clone(),
            expected: self.edit_cursor(),
        };
        let binding = refs::author_binding(&original, &mut budget)?;
        let id = refs::derive_change(current.project, request, binding, *asset, before);
        if adapter.supports_noop_action(&input)
            && crate::domain::verified_noop_action(
                body.as_ref(),
                *asset,
                copy.revision,
                &input,
                &applied,
            )?
        {
            return Ok(ProjectChangeSet::from_verified_domain_noop(
                id,
                &request.label,
                &self.state.catalog,
                *asset,
            ));
        }
        // 临时同值证明先由原来源重算，不能当持久delta解码；真实修改仍完整校验。
        let next =
            crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                body.as_ref(),
                &applied.delta,
                false,
                delta.len() as u64,
                &mut budget,
                || {
                    adapter
                        .validate_persisted_delta(*asset, profile.working_schema, &applied.delta)
                        .map(|_| ())
                },
            )?;
        refs::require(
            next.referenced_assets() == body.referenced_assets(),
            "scalar preview changed source topology",
        )?;
        let after = crate::session_recovery::RecoveryCopyMeta {
            domain: copy.domain.clone(),
            revision: copy
                .revision
                .checked_add(1)
                .ok_or_else(|| refs::budget("author revision"))?,
            dirty: true,
        };
        Ok(ProjectChangeSet::from_prepared_domain_delta(
            id,
            &request.label,
            &self.state.catalog,
            *asset,
            profile.working_schema,
            crate::session_recovery::RecoveryCopyMeta::from(copy),
            after,
            applied,
        ))
    }
}

#[cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
impl ProjectResourceSession<cell_storage::DesktopFsStorage> {
    pub(crate) fn queue_saved_object_collection(&self, root: &std::path::Path) {
        let Some(runtime) = &self.reference else {
            return;
        };
        if !runtime.head.head.supports_object_collection()
            || self.access_mode != ProjectAccessMode::Writable
        {
            return;
        }
        let mount = match self.storage.project_mount_identity() {
            Ok(Some(mount)) => mount,
            Ok(None) => return,
            Err(error) => {
                eprintln!("Project object collection could not pin its mount: {error}");
                return;
            }
        };
        crate::open::post_save_gc::schedule(
            root,
            crate::open::post_save_gc::CollectionRequest {
                project: runtime.project,
                mount,
                head: db::BlobId::for_bytes(&runtime.head.bytes),
                generation: runtime.head.head.storage_generation,
                limits: self.history.limits(),
                adapters: self.domain_adapters.clone(),
            },
        );
    }
}
