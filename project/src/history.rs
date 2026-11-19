use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use cell_permission::{AuthorizationRequest, CapabilityId, PrincipalContext, ScopePath};
use cell_storage::{AsyncStorage, StorageCapabilities, StorageScheme};
use db::{HistoryLimits, OperationHistory, OperationHistoryError};
use serde::{Deserialize, Serialize};
#[cfg(feature = "memory-first-authoring")]
use std::collections::VecDeque;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[path = "prepared_outcome.rs"]
mod prepared_outcome;
#[path = "resource_package_source.rs"]
mod resource_package_source;
pub use prepared_outcome::{
    ProjectPreparedCommandOutcome, ProjectPreparedOutcomeTicket,
    ProjectPreparedOutcomeUnknownReason,
};
pub(crate) use resource_package_source::{
    ResourcePackageAssetSource, ResourcePackageVersionSource,
};
pub use resource_package_source::{
    ResourcePackageSourceEvidence, ResourcePackageSourceHead, ResourcePackageSourcePolicy,
};

use crate::{
    ProjectAccessMode, ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectCommandResult, ProjectCommandStatus, ProjectDiagnostic,
    ProjectDomainAdapter, ProjectErrorCode, ProjectHistoryState, ProjectResourceState,
    ProjectRevision, commit_resource_state, initialize_resource_state, prepare_commit_working_copy,
    prepare_resource_change_set, recover_resource_state,
};

#[cfg(test)]
#[path = "session_history_root_tests.rs"]
mod session_history_root_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "import_publication_session_tests.rs"]
mod import_publication_session_tests;
#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "recovery_split_tests.rs"]
mod recovery_split_tests;
#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "reference_pending_projection_tests.rs"]
mod reference_pending_projection_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "relation_publication_tests.rs"]
mod relation_publication_tests;

#[path = "entrypoint.rs"]
mod entrypoint;
pub use entrypoint::{ProjectEntrypointPolicy, ProjectEntrypointQuery, ProjectEntrypointView};
#[path = "settings.rs"]
pub(crate) mod settings;
pub use settings::{
    ProjectSettingsQuery, ProjectSettingsSource, ProjectSettingsSourceQuery,
    ProjectSettingsSourceView, ProjectSettingsView,
};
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
#[path = "reference_dependencies.rs"]
pub(crate) mod reference_dependencies;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_import.rs"]
pub(crate) mod reference_import;
#[path = "reference_import_plan.rs"]
pub(crate) mod reference_import_plan;
#[path = "reference_import_proof.rs"]
pub(crate) mod reference_import_proof;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_import_source.rs"]
mod reference_import_source;
#[path = "reference_pin_closure.rs"]
pub(crate) mod reference_pin_closure;
#[path = "relation_validation.rs"]
mod relation_validation;
#[cfg(feature = "memory-first-authoring")]
#[path = "saved_document_root_lease.rs"]
mod saved_document_root_lease;
pub(crate) use asset_query::bounded_json;
pub use asset_query::{
    ASSET_QUERY_MAX_BYTES, ASSET_QUERY_MAX_LIMIT, ASSET_QUERY_MAX_SCANNED,
    ASSET_QUERY_SCHEMA_VERSION, AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery,
};
#[cfg(feature = "memory-first-authoring")]
pub use saved_document_root_lease::ProjectSavedRootLease;
#[path = "content_replace.rs"]
mod content_replace;
#[path = "save_all.rs"]
mod save_all;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "save_all_tests.rs"]
mod save_all_tests;
#[path = "session_catalog.rs"]
mod session_catalog;
#[path = "session_receipt.rs"]
mod session_receipt;
pub use session_receipt::{
    PROJECT_SESSION_CHANGE_PAGE_BYTES, PROJECT_SESSION_INLINE_RECEIPT_BYTES,
    PROJECT_SESSION_RESULT_ROOT_CACHE_BYTES, ProjectAcceptedAuthorRoot, ProjectChangeSetRef,
    ProjectSessionChangeDelivery, ProjectSessionChangePage, ProjectSessionEditReceipt,
    ProjectSessionResultBytePage,
};
#[path = "reference_asset_copy.rs"]
pub(crate) mod reference_asset_copy;
#[path = "reference_asset_creation.rs"]
pub(crate) mod reference_asset_creation;
#[path = "reference_asset_lifecycle.rs"]
pub(crate) mod reference_asset_lifecycle;
#[path = "reference_asset_paths.rs"]
pub(crate) mod reference_asset_paths;
#[path = "reference_capabilities.rs"]
mod reference_capabilities;
#[path = "reference_resource_archive.rs"]
pub(crate) mod reference_resource_archive;
#[path = "reference_resource_paths.rs"]
pub(crate) mod reference_resource_paths;
pub use reference_resource_archive::{
    ProjectResourceArchiveCoverage, ProjectResourceArchiveEntrySummary,
    ProjectResourceArchiveSource, ProjectResourceArchiveSourceQuery,
    ProjectResourceArchiveSourceView,
};
#[path = "reference_domain_full.rs"]
pub(crate) mod reference_domain_full;
#[path = "reference_domain_resource.rs"]
pub(crate) mod reference_domain_resource;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_resource_prepare.rs"]
pub(crate) mod reference_resource_prepare;
#[path = "reference_resource_save.rs"]
pub(crate) mod reference_resource_save;
#[path = "reference_resources.rs"]
pub(crate) mod reference_resources;
pub use reference_asset_paths::{
    ProjectAssetPathRecord, ProjectAssetPathsCoverage, ProjectAssetPathsSource,
    ProjectAssetPathsSourceQuery, ProjectAssetPathsSourceView,
};
#[path = "reference_folders.rs"]
pub(crate) mod reference_folders;
pub use reference_folders::{
    PROJECT_FOLDERS_MAX_COUNT, PROJECT_FOLDERS_MAX_CREATE_NAME_BYTES, PROJECT_FOLDERS_MAX_DEPTH,
    PROJECT_FOLDERS_MAX_PATH_BYTES, PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES,
    PROJECT_FOLDERS_OBJECT_BYTES, PROJECT_FOLDERS_QUERY_MAX_BYTES, ProjectFolderTombstone,
    ProjectFoldersCoverage, ProjectFoldersSource, ProjectFoldersSourceQuery,
    ProjectFoldersSourceView,
};

#[path = "reference_settings.rs"]
pub(crate) mod reference_settings;
pub use reference_capabilities::{
    ProjectEffectiveAssetCreationCapability, ProjectEffectiveCapabilities,
    ProjectEffectiveCapabilitiesQuery, ProjectEffectiveCommandCapability,
    ProjectEffectiveOperationCapability,
};

#[path = "reference_lifecycle.rs"]
mod reference_lifecycle;
pub(crate) use reference_lifecycle::ReferenceReadAuthority;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_maintenance.rs"]
pub(crate) mod reference_maintenance;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_save.rs"]
pub(crate) mod reference_save;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_selection.rs"]
mod reference_selection;
#[cfg(feature = "memory-first-authoring")]
pub(crate) use reference_maintenance::{ReferenceMaintenanceTicket, ReferencePrepareStep};
#[cfg(feature = "memory-first-authoring")]
pub(crate) use reference_save::{ReferenceSavePrepareStep, ReferenceSaveProjectionTicket};
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_result.rs"]
mod reference_result;
#[cfg(feature = "memory-first-authoring")]
#[path = "reference_session.rs"]
mod reference_session;
#[cfg(feature = "memory-first-authoring")]
pub use reference_result::{
    ProjectCommandResultAvailability, ProjectCommandResultBinding, ProjectCommandResultDetails,
    ProjectCommandResultQuery, ProjectCommandResultState, ProjectSettledCommandDetails,
    ProjectSettledCommandFact, ProjectSettledCommandOutcome,
};
#[path = "session_edit.rs"]
mod session_edit;
#[cfg(feature = "memory-first-authoring")]
#[path = "session_review.rs"]
mod session_review;
#[cfg(feature = "memory-first-authoring")]
pub use session_review::ProjectPreparedSessionEdit;
#[cfg(feature = "memory-first-authoring")]
#[path = "session_objects.rs"]
mod session_objects;
#[cfg(feature = "memory-first-authoring")]
#[path = "session_reconcile.rs"]
mod session_reconcile;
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
#[cfg(feature = "memory-first-authoring")]
pub use session_edit::PROJECT_SESSION_IMPORT_MAX_RECEIPT_BYTES;
pub use session_edit::{
    ProjectAuthorRootLease, ProjectEditCursor, ProjectEditSessionId, ProjectSessionAuthorImage,
    ProjectSessionEditRequest, ProjectSessionEditResult, ProjectSessionEditStatus,
};
#[cfg(feature = "memory-first-authoring")]
pub use session_save::{
    PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES, ProjectPreparedSessionSave,
    ProjectSessionDiscardResult, ProjectSessionLifecycleStatus, ProjectSessionSaveResult,
    ProjectSessionSaveScope,
};

pub(crate) struct StoredProjectResourceState {
    pub(crate) revision: ProjectRevision,
    pub(crate) state: ProjectResourceState,
    pub(crate) published_state: Option<ProjectResourceState>,
    pub(crate) retained: Option<crate::session_refs::RetainedAuthor>,
}

struct DomainReferenceChange {
    source: db::AssetId,
    role: String,
    targets: std::collections::BTreeSet<(db::AssetId, Option<db::AssetRevisionId>)>,
}

pub struct ProjectResourceSession<S, G = SystemIdGenerator> {
    reference: Option<crate::reference_format::Runtime>,
    storage: crate::project_storage_host::ProjectStorageHost<S>,
    ids: G,
    state: ProjectResourceState,
    revision: ProjectRevision,
    state_epoch: u64,
    author_lease_lifecycle: Arc<()>,
    #[cfg(feature = "memory-first-authoring")]
    review_allocation_epoch: u64,
    entrypoint_policy_generation: u64,
    entrypoint_policies: std::collections::BTreeMap<String, ProjectEntrypointPolicy>,
    edit_session: ProjectEditSessionId,
    edit_seq: u64,
    saved_through_seq: u64,
    published_state: Option<ProjectResourceState>,
    #[cfg(feature = "memory-first-authoring")]
    edit_receipts: BTreeMap<
        crate::ProjectCommandId,
        (
            ProjectSessionEditRequest,
            ProjectSessionEditResult,
            Option<ProjectPreparedOutcomeTicket>,
        ),
    >,
    #[cfg(feature = "memory-first-authoring")]
    edit_receipt_order: VecDeque<crate::ProjectCommandId>,
    #[cfg(feature = "memory-first-authoring")]
    edit_delivery_refs: BTreeMap<crate::ProjectCommandId, session_receipt::AcceptedDelivery>,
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
    #[cfg(feature = "memory-first-authoring")]
    recovery_restore_source: Option<session_reconcile::RecoveryRestoreSource>,
    // Current consumer satisfies db's stable-charge/clone-isolation contract:
    // ProjectResourceOperation::transition borrows operation data with &self;
    // ProjectChangeSet's Arc::make_mut detaches semantic data on replay scratch.
    // These roots are in-memory ownership, not ChangeSetId/codec EntryId aliases.
    history: OperationHistory<ProjectChangeSet>,
    access_mode: ProjectAccessMode,
    recovery_required: bool,
    domain_adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    last_publication: Option<crate::ProjectPublicationReceipt>,
    imports: import_staging::ImportRegistry,
    prepared_outcomes: prepared_outcome::PreparedOutcomes,
    prepared_publication_fault: Option<prepared_outcome::PreparedPublicationFault>,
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
    fn unpublished(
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

    /// Writable storage requires the actual owning writer capability and the
    /// domain registry before decoding. Use create_with_domains/open_with_domains.
    pub async fn create(
        _storage: S,
        _state: ProjectResourceState,
        _access_mode: ProjectAccessMode,
        _ids: G,
        _limits: HistoryLimits,
    ) -> Result<Self, ProjectResourceSessionError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "explicit owning writer guard and domain registry required; use create_with_domains",
        )
        .into())
    }
    pub async fn open(
        _storage: S,
        _access_mode: ProjectAccessMode,
        _ids: G,
        _limits: HistoryLimits,
    ) -> Result<Self, ProjectResourceSessionError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "explicit domain registry required; use open_with_domains",
        )
        .into())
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

    async fn reload_validated_publication(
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

    fn query_head(&self, asset: Option<db::AssetId>) -> crate::domain_query::QueryReadHead<'_> {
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

    async fn apply_prepared_inner(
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

    #[doc(hidden)]
    pub async fn execute_with_operation_failure(
        &mut self,
        request: &ProjectCommandRequest,
        applied_operations: usize,
    ) -> ProjectCommandResult {
        if self.has_unpublished_edits() {
            return self.failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "durable operation cannot implicitly publish pending session edits",
                ),
            );
        }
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
            .commit_change_set(request, change_set, next_ids, changes)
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
        let mut ids = self.ids.clone();
        let mut change = match self
            .prepare_checkpoint_change(request, message, &mut ids)
            .await
        {
            Ok(change) => change,
            Err(error) => return self.failure(request, error),
        };
        if request.dry_run {
            return self.validated(request);
        }
        let next_revision = match self.next_revision() {
            Ok(revision) => revision,
            Err(error) => return self.failure(request, error),
        };
        let mut candidate = self.state.clone();
        use db::ReversibleOperation;
        if let Err(error) = change.apply(&mut candidate) {
            return self.failure(request, operation_error(error));
        }
        if let Err(error) = self
            .persist_candidate_objects(
                next_revision,
                &candidate,
                &Default::default(),
                &Default::default(),
                None,
                &change.relation_evidence.objects,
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
            change.forward_changes().to_vec(),
            self.history_state(),
        )
    }

    async fn commit_change_set(
        &mut self,
        request: &ProjectCommandRequest,
        change_set: ProjectChangeSet,
        next_ids: G,
        changes: Vec<ProjectChange>,
    ) -> Result<(ProjectRevision, Vec<ProjectChange>, ProjectHistoryState), ProjectCommandError>
    {
        self.validate_change_documents(&change_set).await?;
        let principal = &request.principal;
        let change_set = change_set.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                self.state.catalog.project_id,
                request,
                crate::entry_origin::ProducerKind::DurableCommand,
                None,
            ),
        )?;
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
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "domain relation reads changed after preparation",
            ));
        }
        // Reject a stale complete history plan BEFORE durable publication.
        // Exclusive &mut Session is held through persistence and installation;
        // that path never mutates history, so no late tail can be overwritten.
        require_history_source(&self.history, &prepared_history)?;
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
                self.prepared_publication_fault = Some(match &error {
                    crate::ProjectCommitError::PublishIncomplete { id, .. } => {
                        prepared_outcome::PreparedPublicationFault::Incomplete(*id)
                    }
                    crate::ProjectCommitError::RecoveryRequired { .. } => {
                        prepared_outcome::PreparedPublicationFault::Uncertain
                    }
                    _ => prepared_outcome::PreparedPublicationFault::BeforePublication,
                });
                self.recovery_required |= matches!(
                    error,
                    crate::ProjectCommitError::PublishIncomplete { .. }
                        | crate::ProjectCommitError::RecoveryRequired { .. }
                );
                Err(error.into())
            }
        }
    }

    async fn validate_change_documents(
        &self,
        change: &ProjectChangeSet,
    ) -> Result<(), ProjectCommandError> {
        for operation in change.operations() {
            #[cfg(feature = "memory-first-authoring")]
            if let crate::ProjectResourceOperation::ApplyDomainDelta { asset, delta, .. } =
                operation
            {
                let adapter = self.adapter_for(*asset)?;
            }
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
                    adapter.validate_document(&copy.bytes)?;
                }
            }
        }
        Ok(())
    }

    fn validate_request(&self, request: &ProjectCommandRequest) -> Result<(), ProjectCommandError> {
        #[cfg(feature = "memory-first-authoring")]
        if self.session_discard_pending() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "explicit discard is active or needs original-request reconciliation",
            ));
        }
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
        // Bound only new request metadata; persisted legacy labels remain readable.
        // Labels are navigation/audit text, never a serialized command body.
        const MAX_REQUEST_TEXT_BYTES: usize = 1024;
        if request.label.len() > MAX_REQUEST_TEXT_BYTES
            || request
                .merge_key
                .as_ref()
                .is_some_and(|key| key.len() > MAX_REQUEST_TEXT_BYTES)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "command label and merge key must each fit within 1024 UTF-8 bytes",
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
        // A current catalog may lack a complete domain dependency index. Do not trust absence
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
            if let crate::ProjectResourceOperation::ApplyResourceTopology {
                before,
                after,
                bodies,
            } = operation
            {
                let selected = if reverse { before } else { after };
                state.catalog = selected.catalog.clone();
                // 来源端点决定活动身份；原Session已知的较新immutable版本仍可用作精确引用材料。
                for (&revision, record) in &self.state.catalog.revisions {
                    state
                        .catalog
                        .revisions
                        .entry(revision)
                        .or_insert_with(|| record.clone());
                }
                for body in bodies {
                    match if reverse { &body.before } else { &body.after } {
                        Some(copy) => {
                            state.working_copies.insert(body.owner, copy.clone());
                        }
                        None => {
                            state.working_copies.remove(&body.owner);
                        }
                    }
                }
                state
                    .working_copies
                    .retain(|owner, _| state.catalog.assets.contains_key(owner));
            }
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
    ) -> Result<Vec<DomainReferenceChange>, ProjectCommandError> {
        let state = self.referenced_state(change, reverse);
        let mut records = Vec::new();
        if change.operations().iter().any(|operation| {
            matches!(
                operation,
                crate::ProjectResourceOperation::ApplyResourceTopology { .. }
            )
        }) {
            // 拓扑正反方向均检查真实目标作者；剩余资源不能引用已被移除的活动对象。
            for (owner, copy) in &state.working_copies {
                let Some(record) = state.catalog.assets.get(owner) else {
                    continue;
                };
                let mut adapters = self
                    .domain_adapters
                    .iter()
                    .filter(|adapter| adapter.supports(&record.kind));
                let adapter = adapters.next().ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "topology reference domain missing",
                    )
                })?;
                if adapters.next().is_some() {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::Unsupported,
                        "topology reference domain ambiguous",
                    ));
                }
                let reads = crate::transaction::validate_domain_reference_details(
                    &state,
                    principal,
                    adapter.as_ref(),
                    &copy.bytes,
                )?;
                records.push(DomainReferenceChange {
                    source: *owner,
                    role: format!("domain:{}", adapter.domain()),
                    targets: reads
                        .into_iter()
                        .map(|reference| (reference.asset, reference.pinned_revision))
                        .collect(),
                });
            }
        }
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
                    records.push(DomainReferenceChange {
                        source: *asset,
                        role: format!("domain:{}", adapter.domain()),
                        targets: reads
                            .into_iter()
                            .map(|reference| (reference.asset, reference.pinned_revision))
                            .collect(),
                    });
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
        for DomainReferenceChange {
            source,
            role,
            targets,
        } in references
        {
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

/// A root match is a preparation-source check, not a second author Revision.
/// Call only before acceptance; callers then keep exclusive history access until
/// the infallible prepared root installation.
fn require_history_source(
    history: &OperationHistory<ProjectChangeSet>,
    prepared: &db::operation_history::PreparedHistoryExecution<ProjectChangeSet>,
) -> Result<(), ProjectCommandError> {
    if history.matches_prepared(prepared) {
        return Ok(());
    }
    Err(ProjectCommandError::new(
        ProjectErrorCode::RevisionConflict,
        "history root changed after preparation; reconcile before accepting",
    ))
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
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
            crate::ProjectReadAdmissionError::BudgetExceeded
            | crate::ProjectReadAdmissionError::Overflow,
        )) => ProjectErrorCode::BudgetExceeded,
        ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
            crate::ProjectReadAdmissionError::Unavailable,
        )) => ProjectErrorCode::Unsupported,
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

#[cfg(test)]
mod read_admission_error_tests {
    use super::*;

    #[test]
    fn read_quota_failure_is_not_a_publication_recovery_fault() {
        for (error, expected) in [
            (
                crate::ProjectReadAdmissionError::BudgetExceeded,
                ProjectErrorCode::BudgetExceeded,
            ),
            (
                crate::ProjectReadAdmissionError::Overflow,
                ProjectErrorCode::BudgetExceeded,
            ),
            (
                crate::ProjectReadAdmissionError::Unavailable,
                ProjectErrorCode::Unsupported,
            ),
        ] {
            let mapped = persistence_error(ProjectResourceSessionError::Commit(
                crate::ProjectCommitError::ReadAdmission(error),
            ));
            assert_eq!(mapped.code, expected);
            assert_ne!(mapped.code, ProjectErrorCode::RecoveryRequired);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectResourceSessionError {
    #[error("creation publication result is unknown: {error}")]
    CreationPublication {
        error: ProjectCommandError,
        recovery: crate::ProjectReferencePublicationRecovery,
    },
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
    #[error("resource transaction state schema {actual} is unsupported; expected {expected}")]
    UnsupportedSchema { expected: u32, actual: u32 },
    #[error("resource transaction storage must provide writable atomic replacement")]
    AtomicReplaceRequired,
    #[error("dirty project session cannot reload external changes")]
    DirtyExternalReload,
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "p1_receipt_qa_tests.rs"]
mod p1_receipt_qa_tests;

#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "entry_origin_session_tests.rs"]
mod entry_origin_session_tests;
