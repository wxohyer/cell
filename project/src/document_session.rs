//! Document-addressed ProjectSession. An open document owns a verified working
//! set. A selected HEAD owns the project directory, including unopened assets.

use std::sync::Arc;

use db::{AssetId, AssetKind, AssetPath, AssetRecord, ProjectId, ProjectManifest};

use crate::{
    AuthorizationRequirement, ProjectAccessMode, ProjectCommand, ProjectCommandError,
    ProjectCommandId, ProjectCommandPreview, ProjectCommandResult,
    ProjectDocumentCommandAcknowledgement, ProjectDocumentCommandOutcome,
    ProjectDocumentCommandTicket, ProjectDocumentResultConfirmation, ProjectDomainDeltaResult,
    ProjectDomainWorkingState, ProjectEditSessionId, ProjectErrorCode, ProjectPreparedCommand,
    ProjectRevision, ProjectSessionFuture, ProjectSessionPortError,
};

#[path = "document_session_runtime.rs"]
mod runtime;
pub(crate) use runtime::PreparedProjectDocumentCommand;

#[cfg(not(target_arch = "wasm32"))]
#[path = "document_session_native.rs"]
pub(crate) mod native;

#[cfg(target_arch = "wasm32")]
#[path = "document_session_web.rs"]
pub(crate) mod web;

fn store_error(operation: &'static str, error: ProjectCommandError) -> crate::ProjectStoreError {
    use crate::ProjectStoreErrorCode as Code;
    let code = match error.code {
        ProjectErrorCode::Unsupported => Code::Unsupported,
        ProjectErrorCode::InvalidRequest | ProjectErrorCode::InvalidTarget => Code::InvalidRequest,
        ProjectErrorCode::BudgetExceeded => Code::BudgetExceeded,
        ProjectErrorCode::PermissionDenied => Code::PermissionDenied,
        ProjectErrorCode::RevisionConflict | ProjectErrorCode::PathConflict => Code::Conflict,
        ProjectErrorCode::TargetNotFound => Code::NotFound,
        _ => Code::StorageUnavailable,
    };
    crate::ProjectStoreError::provider_with_code(code, operation, error)
}

#[derive(Clone)]
pub struct ProjectDocumentPageGroup {
    pub role: u8,
    pub first: [u8; 16],
    pub last: [u8; 16],
    pub chunks: Arc<[Vec<u8>]>,
}

#[derive(Clone)]
pub struct ProjectDocumentPages {
    pub groups: Vec<ProjectDocumentPageGroup>,
}

pub struct ProjectDocumentPageEdit {
    pub candidate: Arc<dyn ProjectDomainWorkingState>,
    pub result: ProjectDomainDeltaResult,
    pub replacement: Option<(usize, ProjectDocumentPageGroup)>,
}

/// An ordered splice indexed against the original page list. Replacements,
/// insertions and removals may affect independent groups in one transaction.
pub struct ProjectDocumentPageSplice {
    pub start: usize,
    pub remove: usize,
    pub insert: Vec<ProjectDocumentPageGroup>,
}

impl ProjectDocumentPageSplice {
    /// Compare sorted domain group keys and payloads. Unchanged groups keep
    /// their immutable references even when adjacent groups are inserted.
    pub fn between(before: &ProjectDocumentPages, after: ProjectDocumentPages) -> Vec<Self> {
        let key = |group: &ProjectDocumentPageGroup| (group.role, group.first, group.last);
        let mut splices = Vec::new();
        let mut old = before.groups.iter().peekable();
        let mut new = after.groups.into_iter().peekable();
        let mut index = 0;
        while old.peek().is_some() || new.peek().is_some() {
            let ordering = match (old.peek(), new.peek()) {
                (Some(left), Some(right)) => key(left).cmp(&key(right)),
                (Some(_), None) => std::cmp::Ordering::Less,
                _ => std::cmp::Ordering::Greater,
            };
            if ordering == std::cmp::Ordering::Equal
                && old.peek().unwrap().chunks == new.peek().unwrap().chunks
            {
                old.next();
                new.next();
                index += 1;
                continue;
            }
            let remove = usize::from(!ordering.is_gt());
            let mut insert = Vec::new();
            if !ordering.is_lt() {
                insert.push(new.next().unwrap());
            }
            if remove > 0 {
                old.next();
            }
            if let Some(last) = splices
                .last_mut()
                .filter(|last: &&mut Self| last.start + last.remove == index)
            {
                last.remove += remove;
                last.insert.extend(insert);
            } else {
                splices.push(Self {
                    start: index,
                    remove,
                    insert,
                });
            }
            index += remove;
        }
        splices
    }
}

pub struct ProjectDocumentPageChanges {
    pub candidate: Arc<dyn ProjectDomainWorkingState>,
    pub result: ProjectDomainDeltaResult,
    pub splices: Vec<ProjectDocumentPageSplice>,
}

pub const PROJECT_DOCUMENT_PAGE_MAX_BYTES: usize =
    crate::document_storage::DOCUMENT_PAGE_MAX_BYTES as usize;
pub const PROJECT_DOCUMENT_MAX_GROUPS: usize = 768;
pub const PROJECT_DOCUMENT_IMPORT_MAX_ASSETS: usize = 256;
pub const PROJECT_DOCUMENT_IMPORT_MAX_BYTES: usize = 128 << 20;
pub const PROJECT_DOCUMENT_RESOURCE_MAX_BYTES: usize = 48 << 20;

/// Single-point retention bounds for the in-memory per-document revision diff journal (D3).
pub const DOCUMENT_DIFF_JOURNAL_MAX_REVISIONS: usize = 256;
pub const DOCUMENT_DIFF_JOURNAL_MAX_BYTES: usize = 32 * 1024 * 1024;

/// One monotonic in-memory document revision transition recorded without domain special cases.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentRevisionDiffEntry {
    pub project_revision_before: ProjectRevision,
    pub project_revision_after: ProjectRevision,
    pub document_revision_before: u64,
    pub document_revision_after: u64,
    pub diff: cell_semantics::SemanticDiff,
}

/// Result of querying monotonic in-memory diffs since a client's saved document revision.
#[derive(Clone, Debug, PartialEq)]
pub enum DocumentRevisionDiffRange {
    UpToDate {
        current_document_revision: u64,
        current_project_revision: ProjectRevision,
    },
    Entries {
        base_revision: u64,
        current_document_revision: u64,
        current_project_revision: ProjectRevision,
        entries: Vec<DocumentRevisionDiffEntry>,
    },
    RevisionTooOld {
        requested_revision: u64,
        earliest_available_revision: u64,
        current_document_revision: u64,
        current_project_revision: ProjectRevision,
    },
}

/// Trusted lifecycle input for a newly created container.
pub struct ProjectDocumentInitialState {
    pub main: Option<AssetId>,
    pub assets: Vec<db::AssetImport>,
}

/// One active asset and its auxiliary blobs captured for writing a new
/// latest-format v3 document project (e.g. Save As).
pub struct ProjectDocumentSnapshotAsset {
    pub asset: db::AssetImport,
    /// Original saved revision ID to preserve so pinned dependency references
    /// inside other documents remain valid after Save As.
    pub saved_revision: Option<db::AssetRevisionId>,
    /// Whether this asset must be stored in raw-blob mode (preserving its
    /// raw revision manifest for preview/catalog dependency resolution) rather
    /// than encoded into domain document pages.
    pub store_as_raw: bool,
    pub blobs: Vec<ProjectDocumentBlobImport>,
}

/// Complete author-state project snapshot for writing a new latest-format
/// v3 document project (e.g. Save As).
pub struct ProjectDocumentSnapshotState {
    pub source_manifest: ProjectManifest,
    pub explicit_folders: std::collections::BTreeSet<db::AssetPath>,
    pub assets: Vec<ProjectDocumentSnapshotAsset>,
}

/// A new asset with canonical content and an allocated exact revision.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocumentResourceImport {
    pub asset: db::AssetImport,
    pub revision: db::AssetRevisionId,
    pub blobs: Vec<ProjectDocumentBlobImport>,
}

/// Secondary immutable payload named by a role in its canonical descriptor.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocumentBlobImport {
    pub reference: db::BlobReference,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectDocumentSource {
    Author,
    Saved,
}

/// One authorized directory page in AssetId order. Resume with next_after
/// and compare revision to detect a changed selection between pages.
pub struct ProjectDocumentList {
    pub assets: Vec<AssetRecord>,
    // Do not expose a denied entry or any metadata about it. A complete
    // ownership-dependent export must refuse a partial catalog instead.
    pub has_inaccessible_assets: bool,
    pub next_after: Option<AssetId>,
    pub revision: ProjectRevision,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ProjectDocumentBaseline {
    project: ProjectId,
    asset: AssetId,
    session: ProjectEditSessionId,
    project_revision: ProjectRevision,
    document_revision: u64,
    view: u64,
    saved: bool,
}

impl ProjectDocumentBaseline {
    pub const fn project(self) -> ProjectId {
        self.project
    }
    pub const fn asset(self) -> AssetId {
        self.asset
    }
    pub const fn session(self) -> ProjectEditSessionId {
        self.session
    }
    pub const fn project_revision(self) -> ProjectRevision {
        self.project_revision
    }
    /// Process-local editing view identity. Zero identifies a Saved projection.
    pub const fn view_id(self) -> u64 {
        self.view
    }
    pub const fn document_revision(self) -> u64 {
        self.document_revision
    }
}

#[derive(Clone)]
pub struct ProjectDocumentSnapshot {
    pub asset: AssetRecord,
    pub baseline: ProjectDocumentBaseline,
    pub working: Arc<dyn ProjectDomainWorkingState>,
    pub dirty: bool,
}

pub struct ProjectDocumentCommandReceipt {
    pub result: ProjectCommandResult,
    pub baseline: ProjectDocumentBaseline,
}

pub struct ProjectDocumentPreparedCommand {
    preview: ProjectCommandPreview,
    requirements: Vec<AuthorizationRequirement>,
    body: runtime::Prepared,
}

impl ProjectDocumentPreparedCommand {
    pub fn preview(&self) -> &ProjectCommandPreview {
        &self.preview
    }
    pub fn authorization_requirements(&self) -> &[AuthorizationRequirement] {
        &self.requirements
    }
    pub fn is_verified_domain_noop(&self) -> bool {
        self.preview.changes.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDocumentSessionState {
    pub author: u64,
    pub recovery_synced: u64,
    pub saved_through: u64,
    pub dirty: bool,
    pub save_in_flight: bool,
    pub publication_uncertain: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub struct ProjectDocumentMaintenanceReceipt {
    pub examined_segments: usize,
    pub dense_segment_bytes: u64,
    pub removed_segments: usize,
    pub removed_logical_bytes: u64,
    pub deferred_for_readers: bool,
    pub compaction_budget_limited: bool,
    pub reader_epoch: u64,
}

/// Last completed maintenance result for this session. Reporting a failure
/// does not modify the outcome of the already-completed document save.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(tag = "state", content = "detail", rename_all = "snake_case")]
pub enum ProjectDocumentMaintenanceStatus {
    Completed(ProjectDocumentMaintenanceReceipt),
    Failed(crate::ProjectDiagnostic),
}

/// The project catalog has a different undo target from an open document.
#[derive(Clone, Debug, Default)]
pub struct ProjectResourceHistory {
    pub state: crate::ProjectHistoryState,
    pub undo: Option<String>,
    pub redo: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ProjectTrashItem {
    pub id: ProjectCommandId,
    pub label: String,
    pub asset_count: usize,
}

pub trait ProjectDocumentSessionPort {
    fn project_trash(&self) -> Result<Vec<ProjectTrashItem>, ProjectSessionPortError> {
        Ok(Vec::new())
    }
    fn project_resource_history(&self) -> Result<ProjectResourceHistory, ProjectSessionPortError> {
        Ok(ProjectResourceHistory::default())
    }
    fn maintain_document_storage(
        &self,
    ) -> ProjectSessionFuture<'_, ProjectDocumentMaintenanceReceipt>;
    fn document_maintenance_status(&self) -> Option<ProjectDocumentMaintenanceStatus> {
        None
    }
    /// Small presentation preferences that travel with this project, outside Author/Saved.
    fn read_project_preference(&self, key: &str) -> ProjectSessionFuture<'_, Option<Vec<u8>>>;
    fn write_project_preference(&self, key: &str, bytes: Vec<u8>) -> ProjectSessionFuture<'_, ()>;
    fn edit_session_id(&self) -> ProjectEditSessionId;
    fn registered_domain_names(&self) -> Vec<String>;
    /// Mounted project identity. For revision-bound entrypoints use project_manifest.
    fn manifest(&self) -> &ProjectManifest;
    fn project_manifest(
        &self,
        source: ProjectDocumentSource,
    ) -> Result<ProjectManifest, ProjectSessionPortError>;
    fn list_project_documents(
        &self,
        source: ProjectDocumentSource,
        after: Option<AssetId>,
        limit: usize,
    ) -> ProjectSessionFuture<'_, ProjectDocumentList>;
    fn read_project_document_metadata(
        &self,
        source: ProjectDocumentSource,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, AssetRecord>;
    fn authorize_document_creation(&self, kind: &AssetKind) -> Result<(), ProjectSessionPortError>;
    /// Review a project-scoped command at its author revision without opening a document.
    fn prepare_project_command(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
    /// Consume a reviewed project-scoped plan on its original session.
    fn apply_prepared_project_command(
        &self,
        plan: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult>;
    /// Resolve an in-project copy at the exact browser revision. Selected IDs
    /// are remapped together; other dependencies retain their original identity.
    fn prepare_asset_copy<'a>(
        &'a self,
        _source: &'a dyn crate::ProjectSessionPort,
        _assets: Vec<AssetId>,
        _destination: crate::ProjectEntryRef,
        _expected: ProjectRevision,
        _command_id: ProjectCommandId,
    ) -> ProjectSessionFuture<'a, ProjectPreparedCommand> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::Unsupported,
                "duplicate resources",
                "provider does not support in-project copies",
            ))
        })
    }
    /// Resolve a portable package with this session's adapters and return a frozen,
    /// project-scoped ImportDocumentResources plan. No resources are published here.
    fn prepare_portable_package_import<'a>(
        &'a self,
        _bytes: &'a [u8],
        _destination: crate::ProjectEntryRef,
        _expected: ProjectRevision,
        _command_id: ProjectCommandId,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, ProjectPreparedCommand> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::Unsupported,
                "prepare document package import",
                "document provider does not support portable package import",
            ))
        })
    }
    fn execute_project_command(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult>;
    fn project_command_result_ticket(
        &self,
        expected_revision: ProjectRevision,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> Result<ProjectDocumentCommandTicket, ProjectSessionPortError>;
    fn document_command_result_ticket(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> Result<ProjectDocumentCommandTicket, ProjectSessionPortError>;
    fn query_command_result(
        &self,
        ticket: ProjectDocumentCommandTicket,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandOutcome>;
    fn acknowledge_command_result(
        &self,
        confirmation: ProjectDocumentResultConfirmation,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandAcknowledgement>;
    fn acknowledge_observed_command_result(
        &self,
        result: ProjectCommandResult,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandAcknowledgement>;
    fn access_mode(&self) -> ProjectAccessMode;
    fn current_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError>;
    fn state(&self) -> Result<ProjectDocumentSessionState, ProjectSessionPortError>;
    fn authorize_project_view(&self) -> Result<(), ProjectSessionPortError>;
    fn authorize_asset_view(&self, asset: AssetId) -> Result<(), ProjectSessionPortError>;
    /// Capture the exact mounted Author and Saved source without granting export authority.
    fn capture_portable_package_source(
        &self,
        _project: ProjectId,
        _revision: ProjectRevision,
        _cursor: Option<crate::ProjectEditCursor>,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ResourcePackageSourceHead> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::Unsupported,
                "capture document resource package source",
                "document provider has no exact package source",
            ))
        })
    }
    /// Recheck the same in-process source and its asset access at delivery time.
    fn verify_portable_package_source(
        &self,
        _source: &crate::ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            crate::ProjectSessionErrorCode::Unsupported,
            "verify document resource package source",
            "document provider has no exact package source",
        ))
    }
    /// Read an exact author document or its retained Saved revision without attaching an edit view.
    fn read_execution_document(
        &self,
        request: crate::ProjectAuthorDocumentRequest,
        pin: Option<db::AssetRevisionId>,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectAuthorDocument>;
    /// Authenticated role inventory, including primary content, for an exact Saved raw
    /// resource. A domain-paged document has no raw role inventory. Reads metadata only.
    fn raw_document_blob_manifest(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: db::AssetRevisionId,
        expected: ProjectRevision,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, Option<Vec<db::BlobReference>>>;
    /// Auxiliary roles for the exact retained Saved revision of an asset.
    fn document_blob_manifest(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: db::AssetRevisionId,
        expected: ProjectRevision,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, Vec<db::BlobReference>> {
        let manifest = self.raw_document_blob_manifest(project, asset, revision, expected, context);
        Box::pin(async move {
            Ok(manifest
                .await?
                .unwrap_or_default()
                .into_iter()
                .skip(1)
                .collect())
        })
    }
    fn read_document_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob>;
    fn authorize_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<(), ProjectSessionPortError>;
    fn authorize_document_edit(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<(), ProjectSessionPortError>;
    fn recheck_saved_document(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()>;
    fn open_document(&self, asset: AssetId) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot>;
    /// Acquire a separate view. Normal open_document is idempotent.
    fn open_document_view(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot>;
    /// Returns Busy while a last view still needs its original recovery publication.
    fn try_close_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<(), ProjectSessionPortError>;
    fn close_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()>;
    fn document_history(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<crate::ProjectHistoryState, ProjectSessionPortError>;
    /// Read bounded in-memory monotonic `SemanticDiff` entries for an open document
    /// since `since_revision`. Returns `RevisionTooOld` when `since_revision` predates
    /// the retained in-memory window; never fabricates partial diffs or returns a full snapshot.
    fn document_revision_diffs(
        &self,
        _asset: AssetId,
        _since_revision: u64,
    ) -> Result<DocumentRevisionDiffRange, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            crate::ProjectSessionErrorCode::Unsupported,
            "document revision diffs",
            "provider does not retain in-memory document revision diffs",
        ))
    }
    fn current_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError>;
    fn current_open_document(
        &self,
        asset: AssetId,
    ) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError>;
    fn query_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView>;
    fn query_projected_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView>;
    fn open_saved_document(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot>;
    fn prepare_document_command(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentPreparedCommand>;
    fn apply_prepared_document_command(
        &self,
        plan: ProjectDocumentPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt>;
    fn execute_document_command(
        &self,
        baseline: ProjectDocumentBaseline,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt> {
        Box::pin(async move {
            use cell_id::{IdGeneratorExt, SystemIdGenerator};
            let plan = self
                .prepare_document_command(baseline, SystemIdGenerator.generate(), command)
                .await?;
            self.apply_prepared_document_command(plan).await
        })
    }
    fn flush_document_recovery(&self) -> ProjectSessionFuture<'_, u64>;
    fn save_document_project(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt>;
}

#[cfg(not(target_arch = "wasm32"))]
pub type ProjectDocumentProjectHandle = Arc<dyn ProjectDocumentSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
pub type ProjectDocumentProjectHandle = std::rc::Rc<dyn ProjectDocumentSessionPort>;

pub(crate) fn unsupported(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}
