//! UI-neutral project session contracts.
//!
//! Desktop/Web adapters compose storage, leases, recovery and registered domain implementations.

#[cfg(test)]
extern crate self as cell_project;

mod access;
mod budget;
mod change_set;
mod command;
#[cfg(not(target_arch = "wasm32"))]
mod desktop_startup;
pub mod diagnostics;
mod diff;
#[allow(
    dead_code,
    reason = "staged document storage primitives await session integration"
)]
mod document_storage;
pub use document_storage::results::{
    ProjectDocumentCommandAcknowledgement, ProjectDocumentCommandOutcome,
    ProjectDocumentCommandTicket, ProjectDocumentResultConfirmation,
};
mod document_page_payload;
mod document_session;
mod domain;
pub use document_session::{
    PROJECT_DOCUMENT_IMPORT_MAX_ASSETS, PROJECT_DOCUMENT_IMPORT_MAX_BYTES,
    PROJECT_DOCUMENT_MAX_GROUPS, PROJECT_DOCUMENT_PAGE_MAX_BYTES,
    PROJECT_DOCUMENT_RESOURCE_MAX_BYTES, ProjectDocumentBaseline, ProjectDocumentBlobImport,
    ProjectDocumentCommandReceipt, ProjectDocumentInitialState, ProjectDocumentList,
    ProjectDocumentSnapshotAsset, ProjectDocumentSnapshotState,
    ProjectDocumentMaintenanceReceipt, ProjectDocumentMaintenanceStatus,
    ProjectDocumentPageChanges, ProjectDocumentPageEdit, ProjectDocumentPageGroup,
    ProjectDocumentPageSplice, ProjectDocumentPages, ProjectDocumentPreparedCommand,
    ProjectDocumentProjectHandle, ProjectDocumentResourceImport, ProjectDocumentSessionPort,
    ProjectDocumentSessionState, ProjectDocumentSnapshot, ProjectDocumentSource,
    ProjectResourceHistory, ProjectTrashItem,
};
mod working_document;
pub use working_document::{ProjectDocumentBytes, ProjectDocumentRootId, WeakProjectDocumentBytes};
mod domain_extraction;
mod domain_query;
mod domain_relations;
mod error;
mod explorer_projection;
mod history;
pub use history::{
    PROJECT_FOLDERS_MAX_COUNT, PROJECT_FOLDERS_MAX_CREATE_NAME_BYTES, PROJECT_FOLDERS_MAX_DEPTH,
    PROJECT_FOLDERS_MAX_PATH_BYTES, PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES,
    PROJECT_FOLDERS_OBJECT_BYTES, PROJECT_FOLDERS_QUERY_MAX_BYTES, ProjectFolderTombstone,
    ProjectFoldersCoverage, ProjectFoldersSource, ProjectFoldersSourceQuery,
    ProjectFoldersSourceView,
};
pub use history::{
    ProjectAssetPathRecord, ProjectAssetPathsCoverage, ProjectAssetPathsSource,
    ProjectAssetPathsSourceQuery, ProjectAssetPathsSourceView,
};
pub use history::{
    ProjectEffectiveAssetCreationCapability, ProjectEffectiveCapabilities,
    ProjectEffectiveCapabilitiesQuery, ProjectEffectiveCommandCapability,
    ProjectEffectiveOperationCapability,
};
pub use history::{
    ProjectResourceArchiveCoverage, ProjectResourceArchiveEntrySummary,
    ProjectResourceArchiveSource, ProjectResourceArchiveSourceQuery,
    ProjectResourceArchiveSourceView,
};
pub use history::{ProjectSettingsSource, ProjectSettingsSourceQuery, ProjectSettingsSourceView};
/// Unwired P3.0a immutable history codecs; not a supported persistence path.

/// Automatic publication retains the author Undo/Redo branch; explicit Save
/// keeps the existing reversible publication checkpoint.
mod host;
mod identity;
mod import_graph;
#[cfg(not(target_arch = "wasm32"))]
mod lease;
mod writer_guard;
pub use writer_guard::{ProjectExclusiveBackendWriter, ProjectReferenceWriterGuard};
mod lifecycle;
mod prepared;
mod project_import;
mod read_admission;
pub use project_import::{
    PROJECT_IMPORT_MAX_BYTES, PROJECT_IMPORT_MAX_FILE_BYTES, PROJECT_IMPORT_MAX_FILES,
    ProjectImportFileEntry, ProjectImportRequest, project_import_includes_path,
};
pub use read_admission::{
    ProjectReadAdmission, ProjectReadAdmissionError, ProjectReadAdmissionHandle,
    ProjectReadAdmissionPhase,
};
mod object_codec;
mod package_source_read;
pub mod publication;
mod resource_operation;
mod resource_package;
pub use package_source_read::{ProjectSavedAuthorDocument, ProjectSavedAuthorDocumentRequest};
mod resource_read;
pub use history::{
    ResourcePackageSourceEvidence, ResourcePackageSourceHead, ResourcePackageSourcePolicy,
};
pub use resource_package::{
    RESOURCE_PACKAGE_MAX_BYTES, ResourcePackageExport, ResourcePackageImportError,
    SavedResourcePackageExport, SavedResourcePackageVersion, export_resource_package,
    export_saved_resource_package, import_resource_package, prepare_resource_package_import,
    prepare_resource_package_import_retained, validate_resource_package,
};
pub use resource_package::library_ops::{
    LibraryAssetClosure, MaterializedLibraryAsset, PackageAssetSummary,
    build_standalone_resource_package, extract_asset_closure_from_package, library_origin_tag,
    list_package_assets, materialize_library_asset_dedup, materialize_library_asset_dedup_document,
};
mod read_retry;
mod revision;
pub use read_retry::retry_immutable_session_read;
#[cfg(all(feature = "resource-mutex-test-support", not(target_arch = "wasm32")))]
mod resource_mutex_test_support;
mod session_port;
#[cfg(all(feature = "resource-mutex-test-support", not(target_arch = "wasm32")))]
pub use resource_mutex_test_support::{
    ProjectResourceMutexTestBarrier, ProjectResourceMutexTestToken,
};
mod snapshot;
mod staging;
mod store;
pub use lifecycle::{
    ProjectLifecycleCommand, ProjectLifecycleCommands, ProjectLifecycleOutcome,
    ProjectLifecycleRequest, ProjectLifecycleResult,
};
mod transaction;
mod user_state_writer;
#[cfg(target_arch = "wasm32")]
mod web_lease;
#[cfg(target_arch = "wasm32")]
mod web_session;

pub use access::ProjectAccessMode;
pub use change_set::project_domain_delta_shell_upper_bound;
pub use command::{
    ProjectCommand, ProjectCommandId, ProjectCommandRequest, ProjectCommandResult,
    ProjectCommandStatus, ProjectImportFile,
};
#[cfg(not(target_arch = "wasm32"))]
pub use desktop_startup::{DesktopProjectStartup, DesktopProjectStartupError};
pub use diff::{ProjectChange, ProjectDiff};
pub use domain::{
    ProjectDocumentIdentityMap, ProjectDomainActionContext, ProjectDomainAdapter,
    ProjectDomainApplyResult, ProjectDomainAssetReference, ProjectDomainDeltaResult,
    ProjectDomainFullActionUpperBound, ProjectDomainFullImageOpenKind,
    ProjectDomainFullImageOpening, ProjectDomainPersistenceDescriptor,
    ProjectDomainPreparationBudget, ProjectDomainPreparationMetrics, ProjectDomainPrepareContext,
    ProjectDomainRetainedOpenReport, ProjectDomainRetainedOpenUsage,
    ProjectDomainTransitionUpperBound, ProjectDomainTypedActionUpperBound,
    ProjectDomainVerifiedForwardCause, ProjectDomainVerifiedForwardDiffs,
    ProjectDomainWorkingState, ProjectDomainWorkingStateOpenUpperBound, ProjectImportBlobValidator,
    derive_domain_local_identity,
};
pub use domain_extraction::*;
pub use domain_query::{
    DOMAIN_QUERY_MAX_BYTES, ProjectDomainOperation, ProjectDomainProjectedNode,
    ProjectDomainProjectedView, ProjectDomainProjection, ProjectDomainProjectionCoverage,
    ProjectDomainQuery, ProjectDomainSchema, ProjectDomainView, domain_operation, domain_parameter,
    filter_domain_snapshot, validate_domain_request,
};
pub use domain_relations::{
    ProjectDomainAuthorDescriptor, ProjectDomainDescriptor, ProjectDomainDescriptors,
    ProjectDomainRelationCheck,
};
pub use error::{ProjectCommandError, ProjectDiagnostic, ProjectErrorCode};
pub use explorer_projection::{
    ProjectBrowserQueryError, ProjectExplorerSnapshot,
    project_browser_snapshot_from_explorer_snapshot,
};
pub use history::{
    ASSET_QUERY_MAX_BYTES, ASSET_QUERY_MAX_LIMIT, ASSET_QUERY_MAX_SCANNED,
    ASSET_QUERY_SCHEMA_VERSION, AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery,
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectEditCursor, ProjectEditSessionId,
    ProjectPreparedCommandOutcome, ProjectPreparedOutcomeTicket,
    ProjectPreparedOutcomeUnknownReason, ProjectSessionEditResult, ProjectSessionEditStatus,
    ProjectSettingsQuery, ProjectSettingsView,
};
pub use identity::ProjectEntryRef;
pub use import_graph::{
    CandidateAssetKey, IMPORT_DESCRIPTOR_BYTES, IMPORT_GRAPH_ASSETS, IMPORT_GRAPH_DESCRIPTOR_BYTES,
    IMPORT_GRAPH_REFERENCES, ImportAssetIdentity, ImportAssetTarget, ImportCandidateAsset,
    ImportCandidateBlob, ImportCandidateGraph, ImportDocumentContext, ImportPackageSavedImage,
};
#[cfg(not(target_arch = "wasm32"))]
pub use lease::{ProjectLeaseError, ProjectLeaseId, ProjectWriteLease, ProjectWriteLeaseRecord};
#[cfg(not(target_arch = "wasm32"))]
pub fn finish_idle_project_object_collection() {}
pub use resource_operation::{
    ProjectResourceOperationError, ProjectResourceState, ProjectResourceTombstone,
    ProjectWorkingCopy,
};
pub use resource_read::{
    ProjectResourceBlob, ProjectResourceBlobRequest, ProjectSavedPublicationSnapshot,
};
pub use revision::{ProjectRevision, ProjectRevisionError};
pub use session_port::{
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionErrorCode,
    ProjectSessionExternalPort, ProjectSessionExternalState, ProjectSessionFuture,
    ProjectSessionHandle, ProjectSessionPort, ProjectSessionPortError, ProjectSessionQueryPort,
};
pub use snapshot::{
    ProjectEntryKind, ProjectEntrySnapshot, ProjectEntryState, ProjectHistoryState,
    ProjectSessionState, ProjectSnapshot,
};
pub use staging::{ProjectCommitError, ProjectCommitId};
#[cfg(not(target_arch = "wasm32"))]
pub use store::DesktopProjectStoreProvider;
pub use store::{
    EXPLORER_VIEW_STATE_KEY, ProjectCreateRequest, ProjectCreationTemplate, ProjectLocator,
    ProjectStoreCapabilities, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreFuture,
    ProjectStoreProvider, ProjectStoreProviderHandle, ProjectStoreRecord, ProjectTemplateAsset,
};
#[cfg(target_arch = "wasm32")]
pub use store::{WebProjectStoreProvider, web_provider_handle};
pub use user_state_writer::{
    ProjectUserStateKey, ProjectUserStateWriteCompletion, ProjectUserStateWriter,
};
#[cfg(target_arch = "wasm32")]
pub use web_lease::{WebProjectLeaseError, WebProjectWriteLease};
#[cfg(target_arch = "wasm32")]
pub use web_session::{
    WebProjectError, WebProjectIndex, WebProjectRecord, WebProjectSessionRegistry,
};

/// Serialized protocol version for project command/snapshot/diff contracts.
pub const PROJECT_SESSION_SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
mod test_support;


mod authorization;
pub use authorization::AuthorizationRequirement;

pub use staging::ProjectPublicationReceipt;


pub use prepared::{ProjectCommandPreview, ProjectPreparedCommand};

pub mod task_host;

pub use history::{
    ImportBudget, ImportRun, ImportRunId, ImportStats, ProjectEntrypointPolicy,
    ProjectEntrypointQuery, ProjectEntrypointView, SealedImport, StagedBlob,
};

#[cfg(test)]
mod object_codec_tests;


#[cfg(not(target_arch = "wasm32"))]
pub mod template_ops;
#[cfg(not(target_arch = "wasm32"))]
pub use template_ops::{
    MAX_TEMPLATE_ARCHIVE_EXTRACTED_BYTES, MAX_TEMPLATE_ARCHIVE_FILES,
    create_project_from_template_bytes, create_project_from_template_path,
    extract_project_archive_to_dir, open_sample_scratch_copy,
    open_sample_scratch_copy_from_bytes, pack_project_dir_to_zip,
};
