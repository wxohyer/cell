pub mod error;
pub mod history;
pub mod legacy_import;
pub mod model;
pub mod operation_history;
pub mod project_layout;
pub mod project_settings;
pub mod resource;
pub mod resource_access;
pub mod resource_error;
pub mod resource_id;
pub mod resource_repository;
pub mod storage;
#[cfg(not(target_arch = "wasm32"))]
pub mod transaction;

pub use error::DocError;
pub use history::History;
pub use legacy_import::{
    CanvasSnapshot, DOCUMENT_SNAPSHOT_VERSION, DocumentNodeSnapshot, DocumentSnapshot,
    LegacyImportError, LegacyImportReport, LegacyProjectImporter,
    PROJECT_METADATA_SNAPSHOT_VERSION, ProjectMetadataSnapshot,
};
pub use model::{Canvas, Document, Node, NodeKind, Point, Project, ProjectMetadata};
pub use operation_history::{
    ChangeSet, ChangeSetError, HistoryLimitError, HistoryLimits, OperationHistory,
    OperationHistoryError, ReversibleOperation,
};
pub use project_layout::{
    ARCHIVE_EXTENSION, PACKAGE_EXTENSION, PROJECT_FORMAT, PROJECT_FORMAT_VERSION,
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
    project_scope,
};
pub use resource_error::ResourceError;
pub use resource_id::{
    AssetId, AssetRevisionId, BlobId, CanvasId, ChangeSetId, DocumentId, DocumentNodeId,
    ProjectCheckpointId, ProjectId,
};
pub use resource_repository::{ResourceRepository, validate_catalog};
pub use storage::{ProjectLoader, ProjectSaver};
#[cfg(not(target_arch = "wasm32"))]
pub use transaction::{ProjectRepository, ProjectTransaction};
