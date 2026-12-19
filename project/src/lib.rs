//! UI-neutral project session contracts.
//!
//! Desktop/Web adapters compose storage, leases, recovery and registered domain implementations.

#[cfg(test)]
extern crate self as cell_project;

mod access;
mod budget;
mod change_set;
mod command;
mod creation_recovery;
pub use creation_recovery::{
    ProjectCreationRecoveryContext, ProjectCreationRecoveryRequest, ProjectCreationRecoveryStage,
    ProjectReferencePublicationRecovery,
};
#[cfg(not(target_arch = "wasm32"))]
mod desktop_startup;
pub mod diagnostics;
mod diff;
#[cfg(feature = "memory-first-authoring")]
mod document_read_meter;
#[cfg(feature = "memory-first-authoring")]
mod document_root_reader;
#[allow(
    dead_code,
    reason = "staged document storage primitives await session integration"
)]
mod document_storage;
pub use document_storage::results::{
    ProjectDocumentCommandAcknowledgement, ProjectDocumentCommandOutcome,
    ProjectDocumentCommandTicket, ProjectDocumentResultConfirmation,
};
#[cfg(feature = "memory-first-authoring")]
mod saved_document_root_reader;
#[cfg(feature = "memory-first-authoring")]
pub use document_read_meter::ProjectSavedDocumentReadMeter;
#[cfg(feature = "memory-first-authoring")]
pub use history::ProjectSavedRootLease;
#[cfg(feature = "memory-first-authoring")]
pub use saved_document_root_reader::{
    ProjectExactSavedSource, ProjectFullSavedReadRequest, ProjectFullSavedReader,
    ProjectSavedDocumentReadLimits, ProjectSavedDocumentReadUsage,
};
mod document_page_payload;
mod document_session;
mod domain;
pub use document_session::{
    PROJECT_DOCUMENT_IMPORT_MAX_ASSETS, PROJECT_DOCUMENT_IMPORT_MAX_BYTES,
    PROJECT_DOCUMENT_MAX_GROUPS, PROJECT_DOCUMENT_PAGE_MAX_BYTES,
    PROJECT_DOCUMENT_RESOURCE_MAX_BYTES, ProjectDocumentBaseline, ProjectDocumentBlobImport,
    ProjectDocumentCommandReceipt, ProjectDocumentInitialState, ProjectDocumentSnapshotAsset, ProjectDocumentSnapshotState, canonicalize_latest_asset_kind, ProjectDocumentList,
    ProjectDocumentMaintenanceReceipt, ProjectDocumentMaintenanceStatus,
    ProjectDocumentPageChanges, ProjectDocumentPageEdit, ProjectDocumentPageGroup,
    ProjectDocumentPageSplice, ProjectDocumentPages, ProjectDocumentPreparedCommand,
    ProjectDocumentProjectHandle, ProjectDocumentResourceImport, ProjectDocumentSessionPort,
    ProjectDocumentSessionState, ProjectDocumentSnapshot, ProjectDocumentSource,
    ProjectResourceHistory, ProjectTrashItem,
};
mod domain_preparation;
#[cfg(feature = "memory-first-authoring")]
pub use document_root_reader::{
    ProjectConfirmedAuthorSource, ProjectDocumentReadLimits, ProjectDocumentReadUsage,
    ProjectFullAuthorReadRequest, ProjectFullAuthorReader,
};
mod reference_format;
#[cfg(feature = "packed-object-test-support")]
pub use reference_format::{inspect_packed_object_for_test, stage_packed_records_for_test};
/// Read a bounded immutable record from a disposable fixture's selected packed HEAD.
#[cfg(feature = "packed-object-test-support")]
#[doc(hidden)]
pub async fn read_packed_object_for_test<S: cell_storage::AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
) -> Result<Vec<u8>, ProjectCommandError> {
    reference_format::read_packed_resource(
        storage,
        project,
        digest,
        length,
        &mut reference_format::Budget::cold(),
        &cell_storage::OperationContext::default().with_budget(64 << 20),
    )
    .await
}
pub use reference_format::{ProjectExclusiveBackendWriter, ProjectReferenceWriterGuard};
mod working_document;
pub use working_document::{ProjectDocumentBytes, ProjectDocumentRootId, WeakProjectDocumentBytes};
mod domain_extraction;
mod domain_query;
mod domain_relations;
mod entry_origin;
mod error;
mod explorer_projection;
#[cfg(not(target_arch = "wasm32"))]
mod external;
mod external_plan;
mod history;
mod project_storage_host;
pub(crate) use history::settings;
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
pub mod history_objects;
pub mod history_payloads;
#[cfg(feature = "memory-first-authoring")]
pub use history::ProjectPreparedSessionEdit;
#[cfg(feature = "memory-first-authoring")]
pub use history::ProjectPreparedSessionSave;
#[cfg(feature = "memory-first-authoring")]
pub use history::ProjectSessionSaveScope;
#[cfg(feature = "memory-first-authoring")]
pub use history::{
    PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES, ProjectSessionDiscardResult,
    ProjectSessionLifecycleStatus,
};

/// Automatic publication retains the author Undo/Redo branch; explicit Save
/// keeps the existing reversible publication checkpoint.
#[cfg(feature = "memory-first-authoring")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSessionSaveHistory {
    Checkpoint,
    Preserve,
}
mod host;
mod identity;
mod import_graph;
#[cfg(not(target_arch = "wasm32"))]
mod lease;
mod lifecycle;
mod managed;
#[cfg(not(target_arch = "wasm32"))]
mod open;
mod prepared;
mod project_import;
#[cfg(not(target_arch = "wasm32"))]
mod project_object_lease;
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
mod recovery_record_transport;
#[cfg(not(target_arch = "wasm32"))]
mod registry;
mod remote_http;
mod resource_operation;
pub use resource_operation::{ProjectResourceBodyTransition, ProjectResourceTopologyState};
mod resource_package;
pub use package_source_read::{ProjectSavedAuthorDocument, ProjectSavedAuthorDocumentRequest};
mod resource_read;
#[cfg(feature = "memory-first-authoring")]
pub mod session_autosave;
pub mod session_recovery;
pub use history::{
    PROJECT_SESSION_CHANGE_PAGE_BYTES, PROJECT_SESSION_INLINE_RECEIPT_BYTES,
    PROJECT_SESSION_RESULT_ROOT_CACHE_BYTES, ProjectAcceptedAuthorRoot, ProjectChangeSetRef,
    ProjectSessionChangeDelivery, ProjectSessionChangePage, ProjectSessionEditReceipt,
    ProjectSessionResultBytePage,
};
pub use history::{
    ResourcePackageSourceEvidence, ResourcePackageSourceHead, ResourcePackageSourcePolicy,
};
pub use resource_package::{
    RESOURCE_PACKAGE_MAX_BYTES, ResourcePackageExport, ResourcePackageImportError,
    SavedResourcePackageExport, SavedResourcePackageVersion, export_resource_package,
    export_saved_resource_package, import_resource_package, prepare_resource_package_import,
    prepare_resource_package_import_retained, validate_resource_package,
};
mod read_retry;
pub mod retention;
mod revision;
pub use read_retry::retry_immutable_session_read;
#[cfg(all(feature = "resource-mutex-test-support", not(target_arch = "wasm32")))]
mod resource_mutex_test_support;
mod session_port;
#[cfg(all(feature = "resource-mutex-test-support", not(target_arch = "wasm32")))]
pub use resource_mutex_test_support::{
    ProjectResourceMutexTestBarrier, ProjectResourceMutexTestToken,
};
mod session_refs;
mod snapshot;
mod staging;
mod store;
pub use lifecycle::{
    ProjectLifecycleCommand, ProjectLifecycleCommands, ProjectLifecycleOutcome,
    ProjectLifecycleRequest, ProjectLifecycleResult,
};
pub use reference_format::open_preview::ProjectSavedOpenPreview;
mod transaction;
mod user_state_writer;
#[cfg(target_arch = "wasm32")]
mod web_external;
#[cfg(target_arch = "wasm32")]
mod web_lease;
#[cfg(target_arch = "wasm32")]
mod web_resource_cell;
#[cfg(target_arch = "wasm32")]
mod web_session;

pub use access::ProjectAccessMode;
pub use change_set::{
    ProjectChangeSet, ProjectDependencyImpact, project_domain_delta_shell_upper_bound,
};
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
    ProjectBrowserQueryError, ProjectExplorerSnapshot, project_browser_snapshot,
    project_browser_snapshot_from_explorer_snapshot, project_browser_snapshot_from_resource_state,
    project_explorer_snapshot, project_explorer_snapshot_from_resource_state,
};
#[cfg(not(target_arch = "wasm32"))]
pub use external::{DesktopProjectWatcher, ProjectExternalChangeError, ProjectExternalChangeState};
#[cfg(feature = "memory-first-authoring")]
pub use history::PROJECT_SESSION_IMPORT_MAX_RECEIPT_BYTES;
#[cfg(feature = "memory-first-authoring")]
pub use history::ProjectSessionSaveResult;
pub use history::{
    ASSET_QUERY_MAX_BYTES, ASSET_QUERY_MAX_LIMIT, ASSET_QUERY_MAX_SCANNED,
    ASSET_QUERY_SCHEMA_VERSION, AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery,
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectAuthorRootLease, ProjectEditCursor,
    ProjectEditSessionId, ProjectPreparedCommandOutcome, ProjectPreparedOutcomeTicket,
    ProjectPreparedOutcomeUnknownReason, ProjectResourceSession, ProjectResourceSessionError,
    ProjectSessionAuthorImage, ProjectSessionEditRequest, ProjectSessionEditResult,
    ProjectSessionEditStatus, ProjectSettingsQuery, ProjectSettingsView,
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
pub use open::{
    DesktopProjectCommandError, DesktopProjectOpenError, DesktopProjectSession,
    finish_idle_project_object_collection,
};
#[cfg(not(target_arch = "wasm32"))]
pub use registry::DesktopProjectSessionRegistry;
pub use remote_http::{
    HttpRemoteProjectConfig, HttpRemoteProjectGateway, REMOTE_PROJECT_API_VERSION,
    RemoteApplyPreparedRequest, RemoteCommandRequest, RemoteCommandResponse,
    RemoteCreateProjectRequest, RemoteEmptyRequest, RemoteEmptyResponse, RemoteHttpMethod,
    RemoteHttpRequest, RemoteHttpResponse, RemoteHttpTransport, RemoteHttpTransportHandle,
    RemoteOpenSessionRequest, RemoteOpenSessionResponse, RemotePrepareCommandRequest,
    RemotePrepareCommandResponse, RemoteProjectListResponse, RemoteProjectSummary,
    RemoteSessionState, RemoteStateResponse, RemoteUserStateRequest, RemoteUserStateResponse,
    http_remote_gateway_handle,
};
pub use resource_operation::{
    ProjectResourceOperation, ProjectResourceOperationError, ProjectResourceState,
    ProjectResourceTombstone, ProjectWorkingCopy,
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
pub(crate) use staging::{commit_resource_state, recover_resource_state};
#[cfg(not(target_arch = "wasm32"))]
pub use store::DesktopProjectStoreProvider;
pub use store::{
    EXPLORER_VIEW_STATE_KEY, ProjectCreateRequest, ProjectCreationTemplate, ProjectLocator,
    ProjectStoreCapabilities, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreFuture,
    ProjectStoreProvider, ProjectStoreProviderHandle, ProjectStoreRecord, ProjectTemplateAsset,
    RemoteProjectGateway, RemoteProjectGatewayHandle, RemoteProjectStoreProvider,
};
#[cfg(target_arch = "wasm32")]
pub use store::{WebProjectStoreProvider, web_provider_handle};
pub(crate) use transaction::{prepare_commit_working_copy, prepare_resource_change_set};
pub use user_state_writer::{
    ProjectUserStateKey, ProjectUserStateWriteCompletion, ProjectUserStateWriter,
};
#[cfg(target_arch = "wasm32")]
pub use web_external::WebProjectGenerationChannel;
#[cfg(target_arch = "wasm32")]
pub use web_lease::{WebProjectLeaseError, WebProjectWriteLease};
#[cfg(target_arch = "wasm32")]
pub use web_session::{
    WebProjectError, WebProjectIndex, WebProjectRecord, WebProjectSession,
    WebProjectSessionRegistry,
};

/// Serialized protocol version for project command/snapshot/diff contracts.
pub const PROJECT_SESSION_SCHEMA_VERSION: u32 = 1;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod domain_action_source_tests;
#[cfg(test)]
mod test_support;

mod copy;

mod authorization;
pub use authorization::AuthorizationRequirement;

pub use staging::ProjectPublicationReceipt;

pub use external_plan::{
    ExternalChangeEntry, ExternalChangeKind, ExternalChangePlan, ExternalChangeResolution,
};

pub use prepared::{PreparedProjectCommand, ProjectCommandPreview, ProjectPreparedCommand};

pub mod task_host;

pub use history::{
    ImportBudget, ImportRun, ImportRunId, ImportStats, ProjectEntrypointPolicy,
    ProjectEntrypointQuery, ProjectEntrypointView, SealedImport, StagedBlob,
};

#[cfg(test)]
mod object_codec_tests;

#[cfg(feature = "memory-first-authoring")]
pub use history::{
    ProjectCommandResultAvailability, ProjectCommandResultBinding, ProjectCommandResultDetails,
    ProjectCommandResultQuery, ProjectCommandResultState, ProjectSettledCommandDetails,
    ProjectSettledCommandFact, ProjectSettledCommandOutcome,
};
