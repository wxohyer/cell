//! 项目资源会话的构造、状态查询、领域适配器注册、策略替换、重载恢复与领域文档读取。

use super::*;

impl<S, G> ProjectResourceSession<S, G>
where
    S: AsyncStorage,
    G: IdGenerator + Clone,
{
    pub(super) fn unpublished(
        storage: S,
        state: ProjectResourceState,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
    ) -> Self {
        Self {
            reference: None,
            storage: crate::project_storage_host::ProjectStorageHost::new(storage),
            ids,
            state,
            revision: ProjectRevision::INITIAL,
            author_lease_lifecycle: Arc::new(()),
            state_epoch: 0,
            #[cfg(feature = "memory-first-authoring")]
            review_allocation_epoch: 0,
            entrypoint_policy_generation: 0,
            entrypoint_policies: Default::default(),
            edit_session: SystemIdGenerator.generate(),
            edit_seq: 0,
            saved_through_seq: 0,
            published_state: None,
            #[cfg(feature = "memory-first-authoring")]
            edit_receipts: BTreeMap::new(),
            #[cfg(feature = "memory-first-authoring")]
            edit_receipt_order: VecDeque::new(),
            #[cfg(feature = "memory-first-authoring")]
            edit_delivery_refs: BTreeMap::new(),
            #[cfg(feature = "memory-first-authoring")]
            accepted_edit_ids: BTreeSet::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_log: None,
            #[cfg(feature = "memory-first-authoring")]
            recovery_pending: Vec::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_disabled: false,
            #[cfg(feature = "memory-first-authoring")]
            recovery_synced_seq: 0,
            #[cfg(feature = "memory-first-authoring")]
            recovery_restore_source: None,
            history: OperationHistory::new(limits),
            access_mode,
            recovery_required: false,
            prepared_outcomes: Default::default(),
            prepared_publication_fault: None,
            domain_adapters: Vec::new(),
            last_publication: None,
            imports: import_staging::ImportRegistry::default(),
        }
    }

    pub(crate) async fn legacy_authoritative_receipt(
        &self,
        candidate: Option<(&ProjectResourceState, ProjectRevision)>,
    ) -> Result<
        (
            crate::ProjectPublicationReceipt,
            crate::publication::ProjectHead,
        ),
        ProjectResourceSessionError,
    > {
        let (published, revision) = candidate.unwrap_or_else(|| {
            (
                self.published_state.as_ref().unwrap_or(&self.state),
                self.revision,
            )
        });
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let (head, head_bytes, catalog, session) = publisher
            .load_state_with_head_image()
            .await?
            .ok_or_else(|| crate::ProjectCommitError::InvalidPlan("managed Head missing".into()))?;
        // session_matches intentionally ignores retained_author. Read-only
        // queries must additionally retain the complete original source identity,
        // including same-generation changes of that pointer and its policies.
        if candidate.is_none()
            && self.access_mode == ProjectAccessMode::ReadOnly
            && self.last_publication.as_ref().is_some_and(|receipt| {
                receipt.head_storage_image != Some(db::BlobId::for_bytes(&head_bytes))
            })
        {
            return Err(crate::ProjectCommitError::RecoveryRequired {
                path: crate::publication::PROJECT_HEAD_PATH.into(),
                message: "read-only authority Head changed; reopen the session".into(),
            }
            .into());
        }
        if head.generation != revision.value()
            || serde_json::from_slice::<db::ResourceCatalog>(&catalog)? != published.catalog
            || !crate::managed::session_matches(&session, published, revision)?
        {
            return Err(crate::ProjectCommitError::RecoveryRequired {
                path: crate::publication::PROJECT_HEAD_PATH.into(),
                message: "Head changed while loading session".into(),
            }
            .into());
        }
        // The Head is a parsed record, but the desktop watcher compares actual
        // file bytes. Older valid projects can retain a pretty-printed Head;
        // hashing its canonical re-serialization would reject every edit as
        // an external modification immediately after opening.
        let mut receipt = crate::ProjectPublicationReceipt::default();
        if let Some(hash) = published.catalog.project_manifest_hash {
            receipt.paths.insert("project.json".into(), Some(hash));
        }
        receipt.head_storage_image = Some(db::BlobId::for_bytes(&head_bytes));
        receipt.paths.insert(
            crate::publication::PROJECT_HEAD_PATH.into(),
            Some(db::BlobId::for_bytes(
                &serde_json::to_vec(&head).map_err(crate::ProjectCommitError::from)?,
            )),
        );
        for asset in published.catalog.assets.values() {
            let hash = asset
                .current_revision
                .and_then(|revision| published.catalog.revisions.get(&revision))
                .and_then(|revision| revision.blobs.iter().find(|blob| blob.role == "content"))
                .map(|blob| blob.blob)
                .or_else(|| {
                    published
                        .working_copies
                        .get(&asset.id)
                        .filter(|copy| !copy.dirty)
                        .map(|copy| db::BlobId::for_bytes(&copy.bytes))
                });
            receipt
                .paths
                .insert(format!("Content/{}", asset.path.as_str()), hash);
        }
        Ok((receipt, head))
    }

    pub fn last_publication(&self) -> Option<&crate::ProjectPublicationReceipt> {
        self.last_publication.as_ref()
    }

    pub fn state(&self) -> &ProjectResourceState {
        &self.state
    }

    /// Last published resource metadata. Accepted author changes remain separate.
    pub(crate) fn saved_publication_state(&self) -> &ProjectResourceState {
        // 数据取真实Published；当前权限仍由调用方按作者state校验，逻辑Saved选择另走显式来源。
        self.published_state.as_ref().unwrap_or(&self.state)
    }

    pub fn storage(&self) -> &S {
        self.storage.as_inner()
    }
    pub(crate) fn storage_host(&self) -> crate::project_storage_host::ProjectStorageHost<S> {
        self.storage.clone()
    }

    pub const fn revision(&self) -> ProjectRevision {
        self.revision
    }

    pub(super) fn install_state(&mut self, state: ProjectResourceState, revision: ProjectRevision) {
        self.state = state;
        self.revision = revision;
        self.state_epoch = self
            .state_epoch
            .checked_add(1)
            .expect("state epoch exhausted");
    }

    pub const fn access_mode(&self) -> ProjectAccessMode {
        self.access_mode
    }

    /// Read-only retention inventory including this session's current Undo and Redo roots.
    pub async fn retention_report(
        &self,
    ) -> Result<crate::retention::ProjectRetentionReport, crate::ProjectCommitError> {
        if let Some(runtime) = self.reference_runtime() {
            let inventory = crate::retention::reference_retention_inventory(
                &self.storage,
                &self.domain_adapters,
                self.history.limits(),
                db::BlobId::for_bytes(&runtime.head.bytes),
            )
            .await
            .map_err(|cause| crate::ProjectCommitError::RecoveryRequired {
                path: crate::publication::PROJECT_HEAD_PATH.into(),
                message: cause.to_string(),
            })?;
            return crate::retention::from_reference_inventory(inventory);
        }
        let (undo, redo) = self.history.entries_for_backup();
        let mut roots = vec![serde_json::to_value(&self.state)?];
        roots.extend(undo.iter().chain(redo).map(ProjectChangeSet::backup_record));
        if let Some(published) = &self.published_state {
            roots.push(serde_json::to_value(published)?);
        }
        #[cfg(feature = "memory-first-authoring")]
        roots.extend(self.save_flight_retention_roots()?);
        crate::retention::project_retention_report(&self.storage, &roots).await
    }

    pub fn history_state(&self) -> ProjectHistoryState {
        history_state(&self.history)
    }

    pub fn has_uncommitted_changes(&self) -> bool {
        self.has_unpublished_edits()
            || self.history.can_undo()
            || self.state.has_dirty_author_copies()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_interrupted_publication(&mut self) {
        self.recovery_required = true;
    }

    pub const fn recovery_required(&self) -> bool {
        self.recovery_required
    }

    /// 消费原Session；在途资源I/O仍共享同一backend时完整返还Session，供调用者续接后重试。
    /// 此操作不自动保存尚未发布的作者状态。
    pub fn try_into_storage(self) -> Result<S, Self> {
        if !self.storage.is_uniquely_owned() {
            return Err(self);
        }
        // Self非Clone且已独占消费；无Weak/其它strong holder可在检查后创建新句柄。
        let Self { storage, .. } = self;
        Ok(storage.try_into_inner().unwrap_or_else(|_| {
            unreachable!("unique original StorageHost lost ownership without a clone source")
        }))
    }
    /// 兼容消费入口；前置条件是所有持有原StorageHost的任务已经结束。
    /// 需要处理Busy的调用者使用try_into_storage，正式Close不调用本panic兼容入口。
    pub fn into_storage(self) -> S {
        self.try_into_storage().unwrap_or_else(|_| {
            panic!("cannot consume storage while an original resource task owns the same host")
        })
    }

    pub fn register_domain_adapter(
        &mut self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectCommandError> {
        self.require_reference_configuration_idle()?;
        #[cfg(feature = "memory-first-authoring")]
        if self.session_discard_pending() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "adapter change is blocked by the original discard flight",
            ));
        }
        if self
            .domain_adapters
            .iter()
            .any(|existing| existing.domain() == adapter.domain())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                format!("domain adapter {} is already registered", adapter.domain()),
            ));
        }
        self.domain_adapters.push(adapter);
        Ok(())
    }

    pub fn configure_domain_adapter(
        &mut self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectCommandError> {
        self.require_reference_configuration_idle()?;
        #[cfg(feature = "memory-first-authoring")]
        if self.session_discard_pending() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "adapter change is blocked by the original discard flight",
            ));
        }
        let Some(index) = self
            .domain_adapters
            .iter()
            .position(|existing| existing.domain() == adapter.domain())
        else {
            return self.register_domain_adapter(adapter);
        };
        let next = self.state_epoch.checked_add(1).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::RevisionOverflow,
                "adapter configuration generation exhausted",
            )
        })?;
        self.domain_adapters[index] = adapter;
        self.state_epoch = next;
        Ok(())
    }

    pub fn domain_adapter_names(&self) -> Vec<String> {
        let mut names = self
            .domain_adapters
            .iter()
            .map(|adapter| adapter.domain().as_str().to_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    pub fn domain_adapter_count(&self) -> usize {
        self.domain_adapters.len()
    }

    pub async fn replace_policies_from_trusted_host(
        &mut self,
        policies: cell_permission::PolicySet,
    ) -> Result<(), ProjectResourceSessionError> {
        self.require_reference_configuration_idle()?;
        if self.reference.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "policy replacement requires a registered reference-format producer",
            )
            .into());
        }
        if self.recovery_required || self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    if self.recovery_required {
                        ProjectErrorCode::RecoveryRequired
                    } else {
                        ProjectErrorCode::PermissionDenied
                    },
                    "policy update requires a healthy writable session",
                ),
            ));
        }
        if self.state.catalog.policies == policies {
            return Ok(());
        }
        if self.has_unpublished_edits() {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "policy publication requires an explicit save of pending session edits",
                ),
            ));
        }
        let mut candidate = self.state.clone();
        candidate.catalog.policies = policies;
        let next_revision = self.next_revision()?;
        self.persist_candidate(next_revision, &candidate).await?;
        self.install_state(candidate, next_revision);
        Ok(())
    }

    pub async fn reload_from_storage(&mut self) -> Result<(), ProjectResourceSessionError> {
        if self.has_uncommitted_changes() {
            return Err(ProjectResourceSessionError::DirtyExternalReload);
        }
        self.reload_validated_publication(false).await
    }

    /// Explicit recovery on the original writer. This resets saved Undo/Redo
    /// only after a complete validated publication is installed. Dirty confirmed
    /// author data is never discarded, and a healthy session cannot use this
    /// operation as an unrestricted history reset.
    pub async fn recover_failed_publication_and_reset_history(
        &mut self,
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectResourceSessionError> {
        if self.reference.is_some() {
            return Err(ProjectCommandError::new(ProjectErrorCode::Unsupported,
            "reference publication reconciles its original plan and never resets accepted history").into());
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "publication recovery requires the original writable session",
                ),
            ));
        }
        if self.revision != expected_revision {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "publication recovery baseline changed",
                ),
            ));
        }
        if !self.recovery_required {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "session has no failed publication to recover",
                ),
            ));
        }
        if self.state.has_dirty_author_copies() {
            return Err(ProjectResourceSessionError::DirtyExternalReload);
        }
        self.reload_validated_publication(true).await
    }

    pub(super) async fn reload_validated_publication(
        &mut self,
        confirm_prepared_outcomes: bool,
    ) -> Result<(), ProjectResourceSessionError> {
        if self.access_mode == ProjectAccessMode::Writable {
            recover_resource_state(&self.storage).await?;
        }
        let stored = crate::managed::load(&self.storage).await?;
        stored.state.validate()?;
        // All fallible/awaiting work uses a candidate. Cancellation cannot install
        // a partial in-memory authority or clear earlier accepted history.
        let (mut receipt, installed_head) = self
            .legacy_authoritative_receipt(Some((&stored.state, stored.revision)))
            .await?;
        for asset in self.state.catalog.assets.values() {
            receipt
                .paths
                .entry(format!("Content/{}", asset.path.as_str()))
                .or_insert(None);
        }
        let outcomes = if confirm_prepared_outcomes {
            self.collect_prepared_outcomes_after_recovery(&installed_head)
                .await
        } else {
            Vec::new()
        };
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        if publisher.head().await?.as_ref() != Some(&installed_head) {
            return Err(crate::ProjectCommitError::RecoveryRequired {
                path: crate::publication::PROJECT_HEAD_PATH.into(),
                message: "Head changed before installing recovered writer state".into(),
            }
            .into());
        }
        // No await after this point: the Host disarms its write guard in the same poll.
        self.install_state(stored.state, stored.revision);
        self.author_lease_lifecycle = Arc::new(());
        #[cfg(feature = "memory-first-authoring")]
        self.edit_delivery_refs.clear();
        self.last_publication = Some(receipt);
        self.history.clear();
        self.recovery_required = false;
        self.prepared_outcomes.install_recovered(outcomes);
        Ok(())
    }

    /// Trusted local host document read; does not create a working copy or history entry.
    /// Saved-only and initial documents have revision 0, matching semantic action expectations.
    pub async fn read_domain_document(
        &self,
        principal: &PrincipalContext,
        asset: db::AssetId,
    ) -> Result<crate::ProjectWorkingCopy, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before domain document read",
            ));
        }
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let document = crate::domain_query::read_document_with_context(
            &self.storage,
            &self.state,
            principal,
            &self.domain_adapters,
            asset,
            &cell_storage::OperationContext::default(),
            self.reference_runtime().map(|runtime| &runtime.head.head),
        )
        .await?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(document)
    }

    pub(super) fn query_head(&self, asset: Option<db::AssetId>) -> crate::domain_query::QueryReadHead<'_> {
        let runtime = self.reference_runtime();
        crate::domain_query::QueryReadHead {
            published: self
                .last_publication
                .as_ref()
                .and_then(|p| p.head_storage_image),
            author_image: asset
                .and_then(|asset| runtime?.owners.get(&asset))
                .map(|o| o.image.into_raw()),
            pack_head: runtime.map(|runtime| &runtime.head.head),
        }
    }
    pub async fn query_domain(
        &self,
        principal: &PrincipalContext,
        request: &crate::ProjectDomainQuery,
    ) -> Result<crate::ProjectDomainView, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before domain query",
            ));
        }
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let view = crate::domain_query::query_at_head(
            &self.storage,
            &self.state,
            self.revision,
            self.access_mode,
            principal,
            &self.domain_adapters,
            request,
            self.query_head(Some(request.asset)),
        )
        .await?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(view)
    }

    /// Query the published document and dependency root, while authorizing against
    /// current session policies. This internal image is never an external Catalog DTO.
    pub async fn query_saved_domain(
        &self,
        principal: &PrincipalContext,
        request: &crate::ProjectDomainQuery,
    ) -> Result<crate::ProjectDomainView, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before saved domain query",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "asset.view", Some(request.asset))?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        bounded_json(&self.state.catalog.policies, 4 * 1024 * 1024)?;
        let mut saved = self.saved_publication_state().clone();
        saved.catalog.policies = self.state.catalog.policies.clone();
        // Saved data always comes from immutable saved revisions, never retained
        // author working copies or their session-local document revision counters.
        saved.working_copies.clear();
        let view = crate::domain_query::query_saved(
            &self.storage,
            &saved,
            self.revision,
            principal,
            &self.domain_adapters,
            request,
            self.query_head(None),
        )
        .await?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(view)
    }

    /// Authorized projected author read; uses the same source checks as full discovery.
    pub async fn query_projected_domain(
        &self,
        principal: &PrincipalContext,
        request: &crate::ProjectDomainQuery,
        projection: &crate::ProjectDomainProjection,
    ) -> Result<crate::ProjectDomainProjectedView, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before projected domain query",
            ));
        }
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let view = crate::domain_query::query_projected_at_head(
            &self.storage,
            &self.state,
            self.revision,
            self.access_mode,
            principal,
            &self.domain_adapters,
            request,
            self.query_head(Some(request.asset)),
            false,
            projection,
        )
        .await?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(view)
    }

    /// Published body/source projection, authorized with current policies, never author drafts.
    pub async fn query_saved_projected_domain(
        &self,
        principal: &PrincipalContext,
        request: &crate::ProjectDomainQuery,
        projection: &crate::ProjectDomainProjection,
    ) -> Result<crate::ProjectDomainProjectedView, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before saved projected domain query",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "asset.view", Some(request.asset))?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        bounded_json(&self.state.catalog.policies, 4 * 1024 * 1024)?;
        let mut saved = self.saved_publication_state().clone();
        saved.catalog.policies = self.state.catalog.policies.clone();
        saved.working_copies.clear();
        let view = crate::domain_query::query_projected_at_head(
            &self.storage,
            &saved,
            self.revision,
            ProjectAccessMode::ReadOnly,
            principal,
            &self.domain_adapters,
            request,
            self.query_head(None),
            true,
            projection,
        )
        .await?;
        self.read_authority_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(view)
    }

}
