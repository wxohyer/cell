use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use cell_permission::{AuthorizationRequest, CapabilityId, PrincipalContext, ScopePath};
use cell_storage::{AsyncStorage, StorageCapabilities, StorageScheme};
use db::{HistoryLimits, OperationHistory, OperationHistoryError};
use serde::{Deserialize, Serialize};
#[cfg(feature = "memory-first-authoring")]
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::{
    ProjectAccessMode, ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectCommandResult, ProjectCommandStatus, ProjectDiagnostic,
    ProjectDomainAdapter, ProjectErrorCode, ProjectHistoryState, ProjectResourceState,
    ProjectRevision, commit_resource_state, initialize_resource_state, prepare_commit_working_copy,
    prepare_resource_change_set, recover_resource_state,
};

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "domain_epoch_tests.rs"]
mod domain_epoch_tests;
#[cfg(test)]
#[path = "import_publication_session_tests.rs"]
mod import_publication_session_tests;
#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "recovery_split_tests.rs"]
mod recovery_split_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "relation_publication_tests.rs"]
mod relation_publication_tests;

#[path = "entrypoint.rs"]
mod entrypoint;
pub use entrypoint::{ProjectEntrypointPolicy, ProjectEntrypointQuery, ProjectEntrypointView};
#[path = "settings.rs"]
pub(crate) mod settings;
pub use settings::{PROJECT_SETTINGS_EPOCH, ProjectSettingsQuery, ProjectSettingsView};
#[path = "asset_query.rs"]
mod asset_query;
#[path = "author_read.rs"]
mod author_read;
#[path = "extraction_prepare.rs"]
mod extraction_prepare;
#[path = "import_prepare.rs"]
mod import_prepare;
#[path = "import_staging.rs"]
mod import_staging;
#[path = "relation_validation.rs"]
mod relation_validation;
pub use asset_query::{
    ASSET_QUERY_MAX_BYTES, ASSET_QUERY_MAX_LIMIT, ASSET_QUERY_MAX_SCANNED,
    ASSET_QUERY_SCHEMA_VERSION, AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery,
};
#[path = "save_all.rs"]
mod save_all;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "save_all_tests.rs"]
mod save_all_tests;
#[path = "session_edit.rs"]
mod session_edit;
#[cfg(feature = "memory-first-authoring")]
#[path = "session_restore.rs"]
mod session_restore;
#[cfg(feature = "memory-first-authoring")]
#[path = "session_save.rs"]
mod session_save;
pub use author_read::{ProjectAuthorDocument, ProjectAuthorDocumentRequest};
pub use import_staging::{
    ImportBudget, ImportRun, ImportRunId, ImportStats, SealedImport, StagedBlob,
};
pub use session_edit::{
    ProjectEditCursor, ProjectEditSessionId, ProjectSessionAuthorImage, ProjectSessionEditRequest,
    ProjectSessionEditResult, ProjectSessionEditStatus,
};
#[cfg(feature = "memory-first-authoring")]
pub use session_save::ProjectSessionSaveResult;

pub(crate) const RESOURCE_STATE_PATH: &str = ".cell/session/resource-state.json";
pub(crate) const RESOURCE_STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StoredProjectResourceState {
    pub(crate) schema_version: u32,
    pub(crate) revision: ProjectRevision,
    pub(crate) state: ProjectResourceState,
}

pub struct ProjectResourceSession<S, G = SystemIdGenerator> {
    storage: S,
    ids: G,
    state: ProjectResourceState,
    revision: ProjectRevision,
    state_epoch: u64,
    entrypoint_policy_generation: u64,
    entrypoint_policies: std::collections::BTreeMap<String, ProjectEntrypointPolicy>,
    edit_session: ProjectEditSessionId,
    edit_seq: u64,
    saved_through_seq: u64,
    published_state: Option<ProjectResourceState>,
    #[cfg(feature = "memory-first-authoring")]
    edit_receipts:
        BTreeMap<crate::ProjectCommandId, (ProjectSessionEditRequest, ProjectSessionEditResult)>,
    #[cfg(feature = "memory-first-authoring")]
    edit_receipt_order: VecDeque<crate::ProjectCommandId>,
    #[cfg(feature = "memory-first-authoring")]
    accepted_edit_ids: BTreeSet<crate::ProjectCommandId>,
    #[cfg(feature = "memory-first-authoring")]
    recovery_log: Option<crate::session_recovery::RecoveryLog>,
    #[cfg(feature = "memory-first-authoring")]
    recovery_pending: Vec<crate::session_recovery::PendingRecoveryFrame>,
    #[cfg(feature = "memory-first-authoring")]
    recovery_disabled: bool,
    #[cfg(feature = "memory-first-authoring")]
    recovery_synced_seq: u64,
    history: OperationHistory<ProjectChangeSet>,
    access_mode: ProjectAccessMode,
    recovery_required: bool,
    domain_adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    last_publication: Option<crate::ProjectPublicationReceipt>,
    imports: import_staging::ImportRegistry,
}

impl<S> ProjectResourceSession<S, SystemIdGenerator>
where
    S: AsyncStorage,
{
    pub async fn create_with_system_ids(
        storage: S,
        state: ProjectResourceState,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, ProjectResourceSessionError> {
        Self::create(
            storage,
            state,
            access_mode,
            SystemIdGenerator,
            HistoryLimits::default(),
        )
        .await
    }

    pub async fn open_with_system_ids(
        storage: S,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, ProjectResourceSessionError> {
        Self::open(
            storage,
            access_mode,
            SystemIdGenerator,
            HistoryLimits::default(),
        )
        .await
    }
}

impl<S, G> ProjectResourceSession<S, G>
where
    S: AsyncStorage,
    G: IdGenerator + Clone,
{
    pub async fn create(
        storage: S,
        mut state: ProjectResourceState,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
    ) -> Result<Self, ProjectResourceSessionError> {
        if access_mode != ProjectAccessMode::Writable {
            return Err(ProjectResourceSessionError::Command(
                ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "creating persistent state requires writable access",
                ),
            ));
        }
        let manifest_path = cell_storage::VirtualPath::new(StorageScheme::Project, "project.json")?;
        match storage.metadata_async(&manifest_path).await {
            Ok(_) => {
                let (manifest, _) = settings::read_manifest(&storage, state.catalog.project_id)
                    .await
                    .map_err(ProjectResourceSessionError::Command)?;
                state.catalog.project_metadata = Some(manifest.settings().metadata());
                state.catalog.project_manifest_hash = Some(db::BlobId::for_bytes(
                    &crate::publication::readable_json_bytes(&manifest)?,
                ));
            }
            Err(cell_storage::StorageError::NotFound(_)) => {}
            Err(error) => return Err(error.into()),
        }
        state.validate()?;
        require_atomic_replace(storage.capabilities_async(StorageScheme::Project).await?)?;
        let mut session = Self {
            storage,
            ids,
            state,
            revision: ProjectRevision::INITIAL,
            state_epoch: 0,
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
            accepted_edit_ids: BTreeSet::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_log: None,
            #[cfg(feature = "memory-first-authoring")]
            recovery_pending: Vec::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_disabled: false,
            #[cfg(feature = "memory-first-authoring")]
            recovery_synced_seq: 0,
            history: OperationHistory::new(limits),
            access_mode,
            recovery_required: false,
            domain_adapters: Vec::new(),
            last_publication: None,
            imports: import_staging::ImportRegistry::default(),
        };
        initialize_resource_state(&session.storage, session.revision, &session.state).await?;
        session.last_publication = Some(session.authoritative_receipt().await?);
        Ok(session)
    }

    pub async fn open(
        storage: S,
        access_mode: ProjectAccessMode,
        ids: G,
        limits: HistoryLimits,
    ) -> Result<Self, ProjectResourceSessionError> {
        if access_mode == ProjectAccessMode::Writable {
            require_atomic_replace(storage.capabilities_async(StorageScheme::Project).await?)?;
        }
        if access_mode == ProjectAccessMode::Writable {
            recover_resource_state(&storage).await?;
        }
        let stored = crate::managed::load(&storage).await?;
        stored.state.validate()?;
        let mut session = Self {
            storage,
            ids,
            state: stored.state,
            revision: stored.revision,
            state_epoch: 0,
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
            accepted_edit_ids: BTreeSet::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_log: None,
            #[cfg(feature = "memory-first-authoring")]
            recovery_pending: Vec::new(),
            #[cfg(feature = "memory-first-authoring")]
            recovery_disabled: false,
            #[cfg(feature = "memory-first-authoring")]
            recovery_synced_seq: 0,
            history: OperationHistory::new(limits),
            access_mode,
            recovery_required: false,
            domain_adapters: Vec::new(),
            last_publication: None,
            imports: import_staging::ImportRegistry::default(),
        };
        session.last_publication = Some(session.authoritative_receipt().await?);
        Ok(session)
    }

    async fn authoritative_receipt(
        &self,
    ) -> Result<crate::ProjectPublicationReceipt, ProjectResourceSessionError> {
        let published = self.published_state.as_ref().unwrap_or(&self.state);
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let (head, head_bytes, catalog, session) = publisher
            .load_state_with_head_image()
            .await?
            .ok_or_else(|| crate::ProjectCommitError::InvalidPlan("managed Head missing".into()))?;
        if head.generation != self.revision.value()
            || serde_json::from_slice::<db::ResourceCatalog>(&catalog)? != published.catalog
            || !crate::managed::session_matches(&session, published, self.revision)?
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
        Ok(receipt)
    }

    pub fn last_publication(&self) -> Option<&crate::ProjectPublicationReceipt> {
        self.last_publication.as_ref()
    }

    pub fn state(&self) -> &ProjectResourceState {
        &self.state
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub const fn revision(&self) -> ProjectRevision {
        self.revision
    }

    fn install_state(&mut self, state: ProjectResourceState, revision: ProjectRevision) {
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
        let (undo, redo) = self.history.entries_for_backup();
        let mut roots = vec![serde_json::to_value(&self.state)?];
        roots.extend(undo.iter().chain(redo).map(ProjectChangeSet::backup_record));
        crate::retention::project_retention_report(&self.storage, &roots).await
    }

    pub fn history_state(&self) -> ProjectHistoryState {
        history_state(&self.history)
    }

    pub fn has_uncommitted_changes(&self) -> bool {
        self.history.can_undo() || self.state.working_copies.values().any(|copy| copy.dirty)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn mark_interrupted_publication(&mut self) {
        self.recovery_required = true;
    }

    pub const fn recovery_required(&self) -> bool {
        self.recovery_required
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub fn register_domain_adapter(
        &mut self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectCommandError> {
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

    /// The experimental Journal cannot currently establish authorized, exact replay.
    /// Keep this compatibility entry point non-mutating until a reviewed protocol replaces it.
    pub async fn enable_delta_journal(&mut self) -> Result<Vec<u64>, ProjectResourceSessionError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "experimental Delta Journal is disabled pending recovery and format review",
        )
        .into())
    }

    pub fn delta_journal_enabled(&self) -> bool {
        false
    }

    /// Never replay an experimental journal into an authoritative project.
    pub async fn recover_delta_journal(
        &mut self,
        _principal: &PrincipalContext,
    ) -> Result<usize, ProjectResourceSessionError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "experimental Delta Journal recovery is disabled; use the managed publisher recovery",
        )
        .into())
    }

    pub async fn replace_policies_from_trusted_host(
        &mut self,
        policies: cell_permission::PolicySet,
    ) -> Result<(), ProjectResourceSessionError> {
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
        if self.access_mode == ProjectAccessMode::Writable {
            recover_resource_state(&self.storage).await?;
        }
        let stored = crate::managed::load(&self.storage).await?;
        stored.state.validate()?;
        let before_state = self.state.clone();
        let before_revision = self.revision;
        self.install_state(stored.state, stored.revision);
        let receipt = match self.authoritative_receipt().await {
            Ok(mut receipt) => {
                for asset in before_state.catalog.assets.values() {
                    receipt
                        .paths
                        .entry(format!("Content/{}", asset.path.as_str()))
                        .or_insert(None);
                }
                receipt
            }
            Err(error) => {
                self.install_state(before_state, before_revision);
                return Err(error);
            }
        };
        self.last_publication = Some(receipt);
        self.history.clear();
        self.recovery_required = false;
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
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let document = crate::domain_query::read_document(
            &self.storage,
            &self.state,
            principal,
            &self.domain_adapters,
            asset,
        )
        .await?;
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(document)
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
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        let view = crate::domain_query::query(
            &self.storage,
            &self.state,
            self.revision,
            self.access_mode,
            principal,
            &self.domain_adapters,
            request,
        )
        .await?;
        self.authoritative_receipt().await.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::RevisionConflict, error.to_string())
        })?;
        Ok(view)
    }

    pub async fn prepare_domain_migration(
        &self,
        principal: PrincipalContext,
        assets: &[db::AssetId],
    ) -> Result<crate::ProjectDomainMigrationPlan, ProjectCommandError> {
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "recover before preparing an author-format migration",
            ));
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "read-only sessions cannot prepare author-format migration",
            ));
        }
        if self.has_unpublished_edits() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "publish accepted session edits before preparing author-format migration",
            ));
        }
        let (undo, redo) = self.history.entries_for_backup();
        let history = serde_json::to_vec(&serde_json::json!({"schema": 1,
            "undo": undo.iter().map(ProjectChangeSet::backup_record).collect::<Vec<_>>(),
            "redo": redo.iter().map(ProjectChangeSet::backup_record).collect::<Vec<_>>()
        }))
        .map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })?;
        let mut plan = crate::domain_migration::prepare(
            &self.storage,
            &self.state,
            self.revision,
            principal,
            assets,
            &self.domain_adapters,
            history,
        )
        .await?;
        plan.author_stamp = Some((
            self.state_epoch,
            self.domain_adapters.len(),
            self.entrypoint_policy_generation,
        ));
        Ok(plan)
    }

    pub async fn apply_domain_migration(
        &mut self,
        plan: crate::ProjectDomainMigrationPlan,
    ) -> ProjectCommandResult {
        let assets = plan
            .entries()
            .iter()
            .map(|entry| entry.asset)
            .collect::<std::collections::BTreeSet<_>>();
        let request = ProjectCommandRequest {
            command_id: plan.id,
            expected_revision: plan.expected_revision(),
            principal: plan.principal.clone(),
            label: plan.label.clone(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::MigrateDomains {
                assets: assets.iter().copied().collect(),
            },
        };
        if let Err(error) = self.validate_request(&request) {
            return self.failure(&request, error);
        }
        if plan.author_stamp.is_some_and(|stamp| {
            stamp
                != (
                    self.state_epoch,
                    self.domain_adapters.len(),
                    self.entrypoint_policy_generation,
                )
        }) {
            return self.failure(
                &request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "migration author state or registered capabilities changed after preparation",
                ),
            );
        }
        if self.state != plan.before {
            return self.failure(
                &request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "migration state changed",
                ),
            );
        }
        for capability in ["project.migrate", "project.checkpoint"] {
            if let Err(error) = self.authorize(&request.principal, capability) {
                return self.failure(&request, error);
            }
        }
        if let Err(error) = crate::domain_migration::validate_plan_relations(
            &self.storage,
            &plan,
            &self.domain_adapters,
        )
        .await
        {
            return self.failure(&request, error);
        }
        for asset in &assets {
            for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
                if let Err(error) = crate::external_plan::authorize(
                    &self.state,
                    &request.principal,
                    capability,
                    Some(*asset),
                ) {
                    return self.failure(&request, error);
                }
            }
        }
        // A no-op is still an observation of the reviewed authority. Installation
        // checks this too, but Validated must not bypass the physical Head check.
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        match publisher.head().await {
            Ok(Some(head)) if head == plan.head => {}
            Ok(_) => {
                return self.failure(
                    &request,
                    ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "migration Head changed after preparation",
                    ),
                );
            }
            Err(error) => return self.failure(&request, persistence_error(error.into())),
        }
        if !plan.needs_migration() {
            return self.validated(&request);
        }
        let checkpoint = plan.checkpoint();
        let before_head = plan.head.clone();
        if let Err(error) = crate::domain_migration::install(&self.storage, plan).await {
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&self.storage),
            );
            self.recovery_required = crate::domain_migration::pending(&self.storage)
                .await
                .unwrap_or(true)
                || publisher.head().await.ok().flatten() != Some(before_head);
            return self.failure(&request, persistence_error(error.into()));
        }
        let loaded = match crate::managed::load(&self.storage).await {
            Ok(loaded) => loaded,
            Err(error) => {
                self.recovery_required = true;
                return self.failure(&request, persistence_error(error.into()));
            }
        };
        let previous_settings = settings::current_settings(&self.state);
        self.install_state(loaded.state, loaded.revision);
        self.history.clear();
        self.last_publication = match self.authoritative_receipt().await {
            Ok(receipt) => Some(receipt),
            Err(error) => {
                self.recovery_required = true;
                return self.failure(&request, persistence_error(error));
            }
        };
        let mut changes = vec![ProjectChange::CheckpointCreated { checkpoint }];
        let current_settings = settings::current_settings(&self.state);
        if previous_settings != current_settings {
            changes.push(ProjectChange::ProjectSettingsChanged {
                before: previous_settings,
                after: current_settings,
            });
        }
        changes.extend(assets.into_iter().map(|asset| {
            ProjectChange::WorkingCopyChanged {
                asset,
                dirty: self
                    .state
                    .working_copies
                    .get(&asset)
                    .is_some_and(|copy| copy.dirty),
            }
        }));
        self.applied(&request, self.revision, changes, self.history_state())
    }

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
        match self
            .commit_change_set(&request.principal, change, ids, forward)
            .await
        {
            Ok((revision, changes, history)) => self.applied(&request, revision, changes, history),
            Err(error) => self.failure(&request, error),
        }
    }

    /// Prepares a committable review object; it performs no persistent writes.
    pub async fn prepare_command(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<crate::PreparedProjectCommand<G>, ProjectCommandError> {
        if self.has_unpublished_edits() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "session has unpublished edits; publish before a durable command",
            ));
        }
        self.validate_request(request)?;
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
        self.ensure_change_epoch(&change).await?;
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
        // An empty Save All is a successful observation, not another publication or Undo item.
        if matches!(request.command, ProjectCommand::SaveAll)
            && prepared.change.operations().is_empty()
        {
            return self.validated(request);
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
            .commit_change_set(
                &request.principal,
                prepared.change,
                prepared.next_ids,
                changes,
            )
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
        self.ensure_change_epoch(&prepared).await?;
        Ok(prepared)
    }

    pub async fn execute(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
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
            ProjectCommand::UpgradeProjectSettings => self.upgrade_project_settings(request).await,
            ProjectCommand::MigrateDomains { ref assets } => {
                match self
                    .prepare_domain_migration(request.principal.clone(), assets)
                    .await
                {
                    Ok(_) if request.dry_run => self.validated(request),
                    Ok(plan) => {
                        let mut result = self.apply_domain_migration(plan).await;
                        result.command_id = request.command_id;
                        result
                    }
                    Err(error) => self.failure(request, error),
                }
            }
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

    async fn prepare_change_set(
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
                    adapter.as_ref(),
                    *asset,
                    &source_bytes,
                    action,
                    &cell_storage::OperationContext::default().with_budget(64 * 1024 * 1024),
                )
                .await?;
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

    #[doc(hidden)]
    pub async fn execute_with_operation_failure(
        &mut self,
        request: &ProjectCommandRequest,
        applied_operations: usize,
    ) -> ProjectCommandResult {
        if let Err(error) = self.validate_request(request) {
            return self.failure(request, error);
        }
        let mut next_ids = self.ids.clone();
        let mut change_set = match prepare_resource_change_set(
            &self.state,
            &request.command,
            &request.label,
            request.merge_key.clone(),
            request.principal.principal(),
            &mut next_ids,
        ) {
            Ok(change_set) => change_set,
            Err(error) => return self.failure(request, error),
        };
        if let Err(error) = self.authorize_change_set(&request.principal, &change_set, false) {
            return self.failure(request, error);
        }
        change_set = match self
            .complete_domain_relations(
                &request.principal,
                change_set,
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        change_set.inject_failure_after(applied_operations);
        let changes = change_set.forward_changes().to_vec();
        match self
            .commit_change_set(&request.principal, change_set, next_ids, changes)
            .await
        {
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    async fn undo(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        let Some(change_set) = self.history.next_undo() else {
            return self.failure(
                request,
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "nothing to undo"),
            );
        };
        if let Err(error) = self.authorize_history_change_set(&request.principal, change_set, true)
        {
            return self.failure(request, error);
        }
        let changes = change_set.reverse_changes().to_vec();
        match self.commit_history_move(request, changes, true).await {
            Ok(_) if request.dry_run => self.validated(request),
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    async fn redo(&mut self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        let Some(change_set) = self.history.next_redo() else {
            return self.failure(
                request,
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "nothing to redo"),
            );
        };
        if let Err(error) = self.authorize_history_change_set(&request.principal, change_set, false)
        {
            return self.failure(request, error);
        }
        let changes = change_set.forward_changes().to_vec();
        match self.commit_history_move(request, changes, false).await {
            Ok(_) if request.dry_run => self.validated(request),
            Ok((revision, changes, history)) => self.applied(request, revision, changes, history),
            Err(error) => self.failure(request, error),
        }
    }

    async fn create_checkpoint(
        &mut self,
        request: &ProjectCommandRequest,
        message: &str,
    ) -> ProjectCommandResult {
        if let Err(error) = self.authorize(&request.principal, "project.checkpoint") {
            return self.failure(request, error);
        }
        for (asset, record) in &self.state.catalog.assets {
            if record.current_revision.is_some()
                && let Err(error) = self.authorize_requirement(
                    &request.principal,
                    &crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        "asset.view",
                        *asset,
                    ),
                )
            {
                return self.failure(request, error);
            }
        }
        let evidence = match self
            .validate_candidate_relations(
                &request.principal,
                &self.state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
            )
            .await
        {
            Ok(evidence) => evidence,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        let next_revision = match self.next_revision() {
            Ok(revision) => revision,
            Err(error) => return self.failure(request, error),
        };
        let mut ids = self.ids.clone();
        let checkpoint = cell_id::IdGeneratorExt::generate::<db::ProjectCheckpointId>(&mut ids);
        let mut candidate = self.state.clone();
        candidate.catalog.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                created_at: chrono::Utc::now(),
                author: request.principal.principal(),
                message: message.to_owned(),
                revisions: candidate
                    .catalog
                    .assets
                    .iter()
                    .filter_map(|(asset, record)| {
                        record.current_revision.map(|revision| (*asset, revision))
                    })
                    .collect(),
            },
        );
        candidate.catalog.updated_at = chrono::Utc::now();
        if let Err(error) = self
            .persist_candidate_objects(
                next_revision,
                &candidate,
                &Default::default(),
                &Default::default(),
                None,
                &evidence.objects,
            )
            .await
        {
            return self.failure(request, persistence_error(error));
        }
        self.install_state(candidate, next_revision);
        self.ids = ids;
        self.applied(
            request,
            next_revision,
            vec![ProjectChange::CheckpointCreated { checkpoint }],
            self.history_state(),
        )
    }

    async fn commit_change_set(
        &mut self,
        principal: &PrincipalContext,
        change_set: ProjectChangeSet,
        next_ids: G,
        changes: Vec<ProjectChange>,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        self.ensure_change_epoch(&change_set).await?;
        let new_objects = change_set.new_objects();
        let staged_objects = change_set.staged_objects.clone();
        let external = change_set.external_inputs.clone();
        let reviewed_evidence = change_set.relation_evidence.clone();
        let next_revision = self.next_revision()?;
        let mut candidate_state = self.state.clone();
        let prepared_history = self
            .history
            .prepare_execute(&mut candidate_state, change_set)
            .map_err(history_error)?;
        candidate_state
            .retain_published_history(&self.state)
            .map_err(operation_error)?;
        candidate_state.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        self.bind_settings_manifest(&mut candidate_state, external.as_deref())
            .await?;
        candidate_state.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                principal,
                &candidate_state,
                &new_objects,
                &cell_storage::OperationContext::default(),
            )
            .await?;
        if evidence.objects != reviewed_evidence.objects
            || evidence.assets != reviewed_evidence.assets
            || evidence.minimum_epoch != reviewed_evidence.minimum_epoch
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "domain relation reads changed after preparation",
            ));
        }
        self.persist_candidate_objects(
            next_revision,
            &candidate_state,
            &new_objects,
            &staged_objects,
            external.as_deref(),
            &evidence.objects,
        )
        .await
        .map_err(persistence_error)?;
        self.install_state(candidate_state, next_revision);
        self.history
            .commit_prepared::<ProjectResourceState>(prepared_history);
        self.ids = next_ids;
        Ok((next_revision, changes, self.history_state()))
    }

    async fn commit_history_move(
        &mut self,
        request: &ProjectCommandRequest,
        changes: Vec<ProjectChange>,
        undo: bool,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        let next_revision = self.next_revision()?;
        let mut candidate_state = self.state.clone();
        let changed = if undo {
            self.history.prepare_undo(&mut candidate_state)
        } else {
            self.history.prepare_redo(&mut candidate_state)
        }
        .map_err(history_error)?;
        if !changed {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                if undo {
                    "nothing to undo"
                } else {
                    "nothing to redo"
                },
            ));
        }
        candidate_state
            .retain_published_history(&self.state)
            .map_err(operation_error)?;
        candidate_state.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        self.bind_settings_manifest(&mut candidate_state, None)
            .await?;
        candidate_state.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate_state,
                &Default::default(),
                &cell_storage::OperationContext::default(),
            )
            .await?;
        if request.dry_run {
            return Ok((self.revision, changes, self.history_state()));
        }
        self.persist_candidate_objects(
            next_revision,
            &candidate_state,
            &Default::default(),
            &Default::default(),
            None,
            &evidence.objects,
        )
        .await
        .map_err(persistence_error)?;
        self.install_state(candidate_state, next_revision);
        if undo {
            self.history.commit_undo::<ProjectResourceState>();
        } else {
            self.history.commit_redo::<ProjectResourceState>();
        }
        Ok((next_revision, changes, self.history_state()))
    }

    async fn persist_candidate(
        &mut self,
        revision: ProjectRevision,
        candidate: &ProjectResourceState,
    ) -> Result<(), ProjectResourceSessionError> {
        self.persist_candidate_objects(
            revision,
            candidate,
            &Default::default(),
            &Default::default(),
            None,
            &Default::default(),
        )
        .await
    }

    async fn persist_candidate_objects(
        &mut self,
        next_revision: ProjectRevision,
        candidate: &ProjectResourceState,
        new_objects: &std::collections::BTreeMap<db::BlobId, Vec<u8>>,
        staged_objects: &std::collections::BTreeMap<db::BlobId, u64>,
        external: Option<&crate::staging::ExternalPublicationInputs>,
        relation_objects: &std::collections::BTreeMap<db::BlobId, u64>,
    ) -> Result<(), ProjectResourceSessionError> {
        candidate.validate()?;
        match commit_resource_state(
            &self.storage,
            self.revision,
            next_revision,
            &self.state,
            candidate,
            new_objects,
            staged_objects,
            external,
            relation_objects,
        )
        .await
        {
            Ok(receipt) => {
                self.last_publication = Some(receipt);
                Ok(())
            }
            Err(error) => {
                self.recovery_required |= matches!(
                    error,
                    crate::ProjectCommitError::PublishIncomplete { .. }
                        | crate::ProjectCommitError::RecoveryRequired { .. }
                );
                Err(error.into())
            }
        }
    }

    async fn ensure_change_epoch(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        let mut minimum = 2;
        for operation in change.operations() {
            // Metadata-only creation has an implicit initial author document. Check
            // its format now, before publishing an asset the current Head cannot open.
            if let crate::ProjectResourceOperation::SetAsset {
                id, before: None, after: Some(record),
            } = operation
                && record.current_revision.is_none()
                && !change.operations().iter().any(|op| matches!(op,
                    crate::ProjectResourceOperation::SetWorkingCopy { asset, after: Some(_), .. } if asset == id))
                && let Some(adapter) = self.domain_adapters.iter().find(|adapter| adapter.supports(&record.kind))
            {
                let initial = adapter.create_document(*id)?;
                adapter.validate_document(&initial)?;
                minimum = minimum.max(adapter.minimum_document_epoch(&initial)?);
            }
            if let crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                after: Some(copy),
                ..
            } = operation
            {
                let kind = self
                    .state
                    .catalog
                    .assets
                    .get(asset)
                    .map(|record| &record.kind)
                    .or_else(|| {
                        change
                            .operations()
                            .iter()
                            .find_map(|operation| match operation {
                                crate::ProjectResourceOperation::SetAsset {
                                    id,
                                    after: Some(record),
                                    ..
                                } if id == asset => Some(&record.kind),
                                _ => None,
                            })
                    });
                if let Some(adapter) = kind.and_then(|kind| {
                    self.domain_adapters
                        .iter()
                        .find(|adapter| adapter.supports(kind))
                }) {
                    minimum = minimum.max(adapter.minimum_document_epoch(&copy.bytes)?);
                }
            }
        }
        if minimum > 2 {
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&self.storage),
            );
            if publisher
                .head()
                .await
                .map_err(|error| persistence_error(error.into()))?
                .is_none_or(|head| head.schema_version < minimum)
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "prepare and apply a project domain migration before writing this author format",
                ));
            }
        }
        Ok(())
    }

    fn validate_request(&self, request: &ProjectCommandRequest) -> Result<(), ProjectCommandError> {
        if request.expected_revision != self.revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                format!(
                    "expected revision {}, current revision {}",
                    request.expected_revision.value(),
                    self.revision.value()
                ),
            ));
        }
        if self.recovery_required {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "project session requires journal recovery before accepting commands",
            ));
        }
        if self.access_mode != ProjectAccessMode::Writable {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "project resource session is read-only",
            ));
        }
        Ok(())
    }

    async fn check_deleted_domain_references(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        let deleted: std::collections::BTreeSet<_> = change
            .operations()
            .iter()
            .filter_map(|operation| match operation {
                crate::ProjectResourceOperation::SetAsset {
                    id, after: None, ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        if deleted.is_empty() {
            return Ok(());
        }
        let mut remaining = 256usize * 1024 * 1024;
        // A legacy catalog may not yet have a domain dependency index. Do not trust absence
        // of an edge as proof that deletion is safe. This internal check returns no source data.
        for record in self
            .state
            .catalog
            .assets
            .values()
            .filter(|asset| !deleted.contains(&asset.id))
        {
            let Some(adapter) = self
                .domain_adapters
                .iter()
                .find(|adapter| adapter.supports(&record.kind))
            else {
                continue;
            };
            let changed_copy =
                change
                    .operations()
                    .iter()
                    .find_map(|operation| match operation {
                        crate::ProjectResourceOperation::SetWorkingCopy {
                            asset, after, ..
                        } if *asset == record.id => Some(after.as_deref()),
                        _ => None,
                    });
            let cached = changed_copy.unwrap_or_else(|| self.state.working_copies.get(&record.id));
            let bytes = if let Some(copy) = cached {
                copy.bytes.as_ref().clone()
            } else if let Some(revision) = record.current_revision {
                let blob = self.state.catalog.revisions[&revision]
                    .blobs
                    .iter()
                    .find(|blob| blob.role == "content")
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::InvalidTarget,
                            "domain baseline has no content",
                        )
                    })?;
                if blob.len > remaining as u64 {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "deletion dependency scan exceeds 256 MiB",
                    ));
                }
                let hex = blob.blob.hex();
                let bytes = crate::external_plan::read_optional(
                    &self.storage,
                    &format!(".cell/objects/{}/{hex}", &hex[..2]),
                )
                .await?
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "domain baseline missing",
                    )
                })?;
                if bytes.len() as u64 != blob.len || db::BlobId::for_bytes(&bytes) != blob.blob {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "domain baseline integrity mismatch",
                    ));
                }
                bytes
            } else {
                continue;
            };
            remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "deletion dependency scan exceeds 256 MiB",
                )
            })?;
            if adapter
                .referenced_assets(&bytes)?
                .iter()
                .any(|reference| deleted.contains(&reference.asset))
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidTarget,
                    "deletion is blocked by an active domain reference",
                ));
            }
        }
        Ok(())
    }

    fn referenced_state(&self, change: &ProjectChangeSet, reverse: bool) -> ProjectResourceState {
        let mut state = self.state.clone();
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::SetAsset { id, before, after } = operation {
                match if reverse { before } else { after } {
                    Some(record) => {
                        state.catalog.assets.insert(*id, *record.clone());
                    }
                    None => {
                        state.catalog.assets.remove(id);
                    }
                }
            }
            if let crate::ProjectResourceOperation::SetRevisionRecord { id, before, after } =
                operation
            {
                match if reverse { before } else { after } {
                    Some(record) => {
                        state.catalog.revisions.insert(*id, *record.clone());
                    }
                    None => {
                        state.catalog.revisions.remove(id);
                    }
                }
            }
        }
        state
    }

    fn check_reference_changes(
        &self,
        principal: &PrincipalContext,
        change: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<
        Vec<(
            db::AssetId,
            String,
            std::collections::BTreeSet<(db::AssetId, Option<db::AssetRevisionId>)>,
        )>,
        ProjectCommandError,
    > {
        let state = self.referenced_state(change, reverse);
        let mut records = Vec::new();
        for operation in change.operations() {
            if let crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                before,
                after,
            } = operation
            {
                let Some(copy) = (if reverse { before } else { after }) else {
                    continue;
                };
                let Some(record) = state.catalog.assets.get(asset) else {
                    continue;
                };
                if let Some(adapter) = self
                    .domain_adapters
                    .iter()
                    .find(|adapter| adapter.supports(&record.kind))
                {
                    let reads = crate::transaction::validate_domain_reference_details(
                        &state,
                        principal,
                        adapter.as_ref(),
                        &copy.bytes,
                    )?;
                    records.push((
                        *asset,
                        format!("domain:{}", adapter.domain()),
                        reads
                            .into_iter()
                            .map(|reference| (reference.asset, reference.pinned_revision))
                            .collect(),
                    ));
                }
            }
        }
        Ok(records)
    }

    fn complete_domain_dependencies(
        &self,
        principal: &PrincipalContext,
        mut change: ProjectChangeSet,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        let references = self.check_reference_changes(principal, &change, false)?;
        let before = change
            .operations()
            .iter()
            .rev()
            .find_map(|operation| match operation {
                crate::ProjectResourceOperation::SetDependencies { after, .. } => {
                    Some(after.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| self.state.catalog.dependencies.clone());
        let mut after = before.clone();
        let mut reads = std::collections::BTreeSet::new();
        for (source, role, targets) in references {
            after.retain(|edge| !(edge.source == source && edge.role == role));
            after.extend(targets.iter().map(|(target, revision)| db::DependencyEdge {
                source,
                target: *target,
                pinned_revision: *revision,
                role: role.clone(),
            }));
            reads.extend(targets.into_iter().map(|(asset, _)| asset));
        }
        if before != after {
            change.append_operation(crate::ProjectResourceOperation::SetDependencies {
                before,
                after,
            });
        }
        Ok(change.with_source_reads(&self.state.catalog, reads))
    }

    fn authorize_history_change_set(
        &self,
        principal: &PrincipalContext,
        change_set: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        for change in change_set.forward_changes() {
            if let ProjectChange::ProjectSettingsChanged { before, after } = change {
                self.authorize_settings_main(principal, before.main)?;
                self.authorize_settings_main(principal, after.main)?;
            }
        }
        self.check_reference_changes(principal, change_set, reverse)?;
        for requirement in change_set.requirements_for_history(&self.state.catalog, reverse) {
            self.authorize_requirement(principal, &requirement)?;
        }
        Ok(())
    }

    fn authorize_change_set(
        &self,
        principal: &PrincipalContext,
        change_set: &ProjectChangeSet,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        for change in change_set.forward_changes() {
            if let ProjectChange::ProjectSettingsChanged { before, after } = change {
                self.authorize_settings_main(principal, before.main)?;
                self.authorize_settings_main(principal, after.main)?;
            }
        }
        self.check_reference_changes(principal, change_set, reverse)?;
        for requirement in change_set.authorization_requirements(reverse) {
            self.authorize_requirement(principal, requirement)?;
        }
        Ok(())
    }
    fn authorize_requirement(
        &self,
        principal: &PrincipalContext,
        requirement: &crate::AuthorizationRequirement,
    ) -> Result<(), ProjectCommandError> {
        let decision = self
            .state
            .catalog
            .policies
            .authorize(AuthorizationRequest::new(
                principal,
                &requirement.capability,
                &requirement.scope,
            ));
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                format!(
                    "permission denied for {} on {}",
                    requirement.capability, requirement.scope
                ),
            ))
        }
    }

    fn authorize(
        &self,
        principal: &PrincipalContext,
        capability: &str,
    ) -> Result<(), ProjectCommandError> {
        let capability = capability.parse::<CapabilityId>().map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })?;
        let scope = project_scope(self.state.catalog.project_id)?;
        let request = AuthorizationRequest::new(principal, &capability, &scope);
        let decision = self.state.catalog.policies.authorize(request);
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                format!("permission denied for {capability} on {scope}"),
            ))
        }
    }

    fn next_revision(&self) -> Result<ProjectRevision, ProjectCommandError> {
        self.revision.next().map_err(|_| {
            ProjectCommandError::new(
                ProjectErrorCode::RevisionOverflow,
                "project revision overflow",
            )
        })
    }

    fn validated(&self, request: &ProjectCommandRequest) -> ProjectCommandResult {
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Validated,
            revision: self.revision,
            diff: crate::ProjectDiff::empty(self.revision, self.history_state()),
            history: self.history_state(),
            diagnostics: Vec::new(),
        }
    }

    fn applied(
        &self,
        request: &ProjectCommandRequest,
        revision: ProjectRevision,
        changes: Vec<ProjectChange>,
        history: ProjectHistoryState,
    ) -> ProjectCommandResult {
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Applied,
            revision,
            diff: crate::ProjectDiff {
                from_revision: ProjectRevision::new(revision.value() - 1),
                to_revision: revision,
                changes,
                history,
            },
            history,
            diagnostics: Vec::new(),
        }
    }

    fn failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectCommandResult {
        let status = match error.code {
            ProjectErrorCode::RevisionConflict => ProjectCommandStatus::Conflict,
            ProjectErrorCode::Unsupported => ProjectCommandStatus::Unsupported,
            _ => ProjectCommandStatus::Rejected,
        };
        ProjectCommandResult {
            command_id: request.command_id,
            status,
            revision: self.revision,
            diff: crate::ProjectDiff::empty(self.revision, self.history_state()),
            history: self.history_state(),
            diagnostics: vec![ProjectDiagnostic::new(error.code, error.message)],
        }
    }
}

fn history_state(history: &OperationHistory<ProjectChangeSet>) -> ProjectHistoryState {
    ProjectHistoryState {
        can_undo: history.can_undo(),
        can_redo: history.can_redo(),
        undo_len: history.undo_len(),
        redo_len: history.redo_len(),
    }
}

fn require_atomic_replace(
    capabilities: StorageCapabilities,
) -> Result<(), ProjectResourceSessionError> {
    if capabilities.read_only || !capabilities.atomic_replace {
        Err(ProjectResourceSessionError::AtomicReplaceRequired)
    } else {
        Ok(())
    }
}

fn project_scope(project: db::ProjectId) -> Result<ScopePath, ProjectCommandError> {
    "project"
        .parse::<ScopePath>()
        .and_then(|scope| scope.child(project.to_string()))
        .map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
}

fn history_error<E: std::error::Error>(error: OperationHistoryError<E>) -> ProjectCommandError {
    match error {
        OperationHistoryError::OperationTooLarge { estimated, limit } => ProjectCommandError::new(
            ProjectErrorCode::InvalidRequest,
            format!("operation history size {estimated} exceeds budget {limit}"),
        ),
        OperationHistoryError::Operation(error) => {
            ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
        }
    }
}

fn operation_error(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}

fn persistence_error(error: ProjectResourceSessionError) -> ProjectCommandError {
    let code = match &error {
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::PreconditionConflict {
            ..
        }) => ProjectErrorCode::RevisionConflict,
        ProjectResourceSessionError::Commit(
            crate::ProjectCommitError::PublishIncomplete { .. }
            | crate::ProjectCommitError::RecoveryRequired { .. },
        ) => ProjectErrorCode::RecoveryRequired,
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectResourceSessionError {
    #[error(transparent)]
    Command(#[from] ProjectCommandError),
    #[error(transparent)]
    Storage(#[from] cell_storage::StorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Operation(#[from] crate::ProjectResourceOperationError),
    #[error(transparent)]
    Commit(#[from] crate::ProjectCommitError),
    #[error(transparent)]
    DeltaJournal(#[from] crate::delta_journal::DeltaJournalStorageError),
    #[error(transparent)]
    DeltaJournalProtocol(#[from] crate::delta_journal::DeltaJournalError),
    #[error("resource transaction state schema {actual} is unsupported; expected {expected}")]
    UnsupportedSchema { expected: u32, actual: u32 },
    #[error("resource transaction storage must provide writable atomic replacement")]
    AtomicReplaceRequired,
    #[error("dirty project session cannot reload external changes")]
    DirtyExternalReload,
}
