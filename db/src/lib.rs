pub mod document_storage;
pub mod operation_history;
pub mod project_layout;
pub mod project_settings;
pub mod publication_object_codec;
pub mod resource;
pub mod resource_access;
pub mod resource_error;
pub mod resource_id;
pub mod resource_repository;

pub use document_storage::{
    DOCUMENT_STORAGE_FORMAT, DOCUMENT_STORAGE_VERSION, DocumentStorageBootstrap,
    DocumentStorageRecordRef,
};
pub use operation_history::{
    ChangeSet, ChangeSetError, HistoryLimitError, HistoryLimits, OperationHistory,
    OperationHistoryError, ReversibleOperation,
};
pub use project_layout::{
    ARCHIVE_EXTENSION, PACKAGE_EXTENSION, PROJECT_FORMAT, PROJECT_FORMAT_VERSION, ProjectBootstrap,
    ProjectContainerKind, ProjectLayout, ProjectLayoutError, ProjectManifest, WORKSPACE_EXTENSION,
};
#[cfg(not(target_arch = "wasm32"))]
pub use project_layout::{ProjectWorkspace, StagedProjectWorkspace};
pub use project_settings::{ProjectSettings, ProjectSettingsMetadata};
pub use resource::{
    AssetImport, AssetKind, AssetPath, AssetRecord, AssetRevision, BlobReference,
    CATALOG_SCHEMA_VERSION, DependencyEdge, ProjectCheckpoint, ResourceCatalog,
};
pub use resource_access::{
    AuthorizedResourceRepository, ResourceAccessError, ResourceCapability, asset_scope,
    asset_scope_for, project_scope, project_scope_for,
};
pub use resource_error::ResourceError;
pub use resource_id::{
    AssetId, AssetRevisionId, BlobId, ChangeSetId, ProjectCheckpointId, ProjectId,
};
pub use resource_repository::{ResourceRepository, validate_catalog};
