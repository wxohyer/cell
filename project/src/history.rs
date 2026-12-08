//! 项目资源会话与操作历史门面：聚合各参考/会话子模块与会话核心状态，并拆分查询、命令准备与提交授权子模块。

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
    ProjectRevision, commit_resource_state, prepare_commit_working_copy,
    prepare_resource_change_set, recover_resource_state,
};

#[cfg(test)]
#[path = "session_history_root_tests.rs"]
mod session_history_root_tests;

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "reference_pending_projection_tests.rs"]
mod reference_pending_projection_tests;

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
pub(crate) use reference_save::ReferenceSavePrepareStep;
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


mod session_commands;
mod session_commit_and_auth;
mod session_queries;

use session_commit_and_auth::{
    history_error, history_state, operation_error, persistence_error,
    require_atomic_replace, require_history_source,
};

#[cfg(test)]
mod read_admission_error_tests;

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
