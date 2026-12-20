//! 项目会话契约门面：汇总 V3 会话查询、导入、设置、编辑游标与只读视图协议类型。

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use cell_storage::AsyncStorage;
use crate::{ProjectCommandError, ProjectCommandRequest, ProjectCommandResult, ProjectErrorCode, ProjectResourceState, ProjectRevision};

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
pub(crate) use asset_query::bounded_json;
pub use asset_query::{
    ASSET_QUERY_MAX_BYTES, ASSET_QUERY_MAX_LIMIT, ASSET_QUERY_MAX_SCANNED,
    ASSET_QUERY_SCHEMA_VERSION, AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery,
};

#[path = "author_read.rs"]
mod author_read;
pub use author_read::{ProjectAuthorDocument, ProjectAuthorDocumentRequest};

#[path = "import_staging.rs"]
mod import_staging;
pub use import_staging::{
    ImportBudget, ImportRun, ImportRunId, ImportStats, SealedImport, StagedBlob,
};

#[path = "session_receipt.rs"]
mod session_receipt;
pub use session_receipt::{
    PROJECT_SESSION_CHANGE_PAGE_BYTES, PROJECT_SESSION_INLINE_RECEIPT_BYTES,
    PROJECT_SESSION_RESULT_ROOT_CACHE_BYTES, ProjectAcceptedAuthorRoot, ProjectChangeSetRef,
    ProjectSessionChangeDelivery, ProjectSessionChangePage, ProjectSessionEditReceipt,
    ProjectSessionResultBytePage,
};

#[path = "session_edit.rs"]
mod session_edit;
pub use session_edit::{
    ProjectAuthorRootLease, ProjectEditCursor, ProjectEditSessionId, ProjectSessionAuthorImage,
    ProjectSessionEditRequest, ProjectSessionEditResult, ProjectSessionEditStatus,
};

mod contracts;
pub use contracts::{
    PROJECT_FOLDERS_MAX_COUNT, PROJECT_FOLDERS_MAX_CREATE_NAME_BYTES, PROJECT_FOLDERS_MAX_DEPTH,
    PROJECT_FOLDERS_MAX_PATH_BYTES, PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES,
    PROJECT_FOLDERS_OBJECT_BYTES, PROJECT_FOLDERS_QUERY_MAX_BYTES, ProjectAssetPathRecord,
    ProjectAssetPathsCoverage, ProjectAssetPathsSource, ProjectAssetPathsSourceQuery,
    ProjectAssetPathsSourceView, ProjectEffectiveAssetCreationCapability,
    ProjectEffectiveCapabilities, ProjectEffectiveCapabilitiesQuery,
    ProjectEffectiveCommandCapability, ProjectEffectiveOperationCapability, ProjectFolderTombstone,
    ProjectFoldersCoverage, ProjectFoldersSource, ProjectFoldersSourceQuery,
    ProjectFoldersSourceView, ProjectResourceArchiveCoverage, ProjectResourceArchiveEntrySummary,
    ProjectResourceArchiveSource, ProjectResourceArchiveSourceQuery,
    ProjectResourceArchiveSourceView,
};

#[allow(dead_code)]
pub(crate) struct StoredProjectResourceState {
    pub(crate) revision: ProjectRevision,
    pub(crate) state: ProjectResourceState,
    pub(crate) published_state: Option<ProjectResourceState>,
    pub(crate) retained: Option<crate::session_refs::RetainedAuthor>,
}
