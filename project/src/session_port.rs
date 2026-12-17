//! Storage-neutral project session boundary consumed by editor business logic.

use std::{future::Future, pin::Pin, sync::Arc};

use db::{ProjectManifest, ResourceCatalog};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectBrowserQueryError, ProjectCommand, ProjectCommandResult, ProjectDomainAdapter,
    ProjectEntryRef, ProjectErrorCode, ProjectExplorerSnapshot, ProjectHistoryState,
    project_browser_snapshot_from_explorer_snapshot,
};

/// A local future that works for both native thread-safe sessions and browser-local sessions.
pub type ProjectSessionFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ProjectSessionPortError>> + 'a>>;

/// Normalized external-change state exposed to application business logic.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum ProjectSessionExternalState {
    #[default]
    Unchanged,
    ReloadAvailable {
        paths: Vec<String>,
    },
    Conflict {
        paths: Vec<String>,
    },
}

/// Backend-neutral error preserving the failed operation and provider message.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSessionErrorCode {
    InvalidRequest,
    /// Original execution is settled, but its complete result details retired.
    ResultDetailsExpired,
    InvalidTarget,
    BudgetExceeded,
    Cancelled,
    ReadOnly,
    Busy,
    LeaseBusy,
    NotFound,
    RevisionConflict,
    PermissionDenied,
    ExternalConflict,
    StorageUnavailable,
    AuthenticationRequired,
    Offline,
    Transport,
    Unsupported,
    RecoveryRequired,
    FaultedSession,
    Internal,
}

/// Backend-neutral error preserving a stable code, failed operation and provider message.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("project session {operation} failed ({code:?}): {message}")]
pub struct ProjectSessionPortError {
    code: ProjectSessionErrorCode,
    operation: &'static str,
    message: String,
}

impl ProjectSessionPortError {
    pub fn new(
        code: ProjectSessionErrorCode,
        operation: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            operation,
            message: message.into(),
        }
    }

    pub fn from_command(
        operation: &'static str,
        code: ProjectErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self::new(project_error_code(code), operation, message)
    }

    pub const fn code(&self) -> ProjectSessionErrorCode {
        self.code
    }

    pub const fn operation(&self) -> &'static str {
        self.operation
    }

    pub fn provider_message(&self) -> &str {
        &self.message
    }
}

/// Read-only project session queries.
pub trait ProjectSessionQueryPort {
    /// The document-addressed backend exposes its exact selected-document port
    /// when the host implements the corresponding workspace integration.
    fn document_session(&self) -> Option<&dyn crate::ProjectDocumentSessionPort> {
        None
    }
    /// Native-only QA seam. Default providers expose neither a lock nor data.
    #[cfg(all(feature = "resource-mutex-test-support", not(target_arch = "wasm32")))]
    fn hold_resource_mutex_for_test(
        &self,
        _token: &crate::ProjectResourceMutexTestToken,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "resource mutex test barrier",
            "provider has no Native resource mutex barrier",
        ))
    }
    /// 查询原来源绑定的实际作者 producer 与当前权限；不授予写入能力。
    /// 未实现的 Provider 不可回退为静态协议所列的全部命令可写。
    fn query_effective_capabilities(
        &self,
        _query: crate::ProjectEffectiveCapabilitiesQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEffectiveCapabilities> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query effective authoring capabilities",
                "provider has no source-bound authoring producer query",
            ))
        })
    }

    fn capture_resource_package_source(
        &self,
        _project: db::ProjectId,
        _revision: crate::ProjectRevision,
        _cursor: Option<crate::ProjectEditCursor>,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ResourcePackageSourceHead> {
        unsupported_import("capture resource package source")
    }
    fn verify_resource_package_source(
        &self,
        _source: &crate::ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "verify resource package source",
            "provider has no exact resource exchange source verifier",
        ))
    }
    /// Observe one original command under the bound Session principal and current
    /// permissions. This memory-only query never republishes or retries a write.
    #[cfg(feature = "memory-first-authoring")]
    fn query_command_result(
        &self,
        _query: &crate::ProjectCommandResultQuery,
        _context: &cell_storage::OperationContext,
    ) -> Result<crate::ProjectCommandResultState, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "query original command result",
            "provider has no original command result query",
        ))
    }

    /// Reauthorize a typed Core result before exposing an existing Host cache.
    /// It retains no original payload and never resurrects retired details.
    #[cfg(feature = "memory-first-authoring")]
    fn command_result_availability(
        &self,
        _command_id: crate::ProjectCommandId,
        _context: &cell_storage::OperationContext,
    ) -> Result<crate::ProjectCommandResultAvailability, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "authorize original command result",
            "provider has no original command result authorization",
        ))
    }

    /// Original accepted receipt, never a disk-only NotApplied inference. None is unknown.
    #[cfg(feature = "memory-first-authoring")]
    fn prepared_session_edit_outcome<'a>(
        &'a self,
        _ticket: &'a crate::ProjectPreparedOutcomeTicket,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'a, Option<crate::ProjectSessionEditResult>> {
        unsupported_import("prepared session edit outcome")
    }
    /// Presentation capability only; virtual and remote providers have no OS path.
    fn supports_local_paths(&self) -> bool {
        false
    }

    /// Resolve the bound native root after project-view authorization and exact
    /// revision validation. No author materialization, save or history change.
    fn query_local_project_root(
        &self,
        _project: db::ProjectId,
        _expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, std::path::PathBuf> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query local project root",
                "provider has no local filesystem location",
            ))
        })
    }

    /// Observe bounded evidence for one preparation in its original session.
    /// Unknown is never permission to retry an unknown write.
    fn prepared_command_outcome<'a>(
        &'a self,
        _ticket: &'a crate::ProjectPreparedOutcomeTicket,
    ) -> ProjectSessionFuture<'a, crate::ProjectPreparedCommandOutcome> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "prepared command outcome",
                "provider has no prepared outcome evidence",
            ))
        })
    }
    /// Synchronous authorization against the bound Principal and current session state.
    /// No storage reads, author materialization or publication. External Head observation
    /// remains a separate provider responsibility.
    fn authorize_asset_views(
        &self,
        _project: db::ProjectId,
        _assets: &[db::AssetId],
        _expected_revision: crate::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "authorize asset views",
            "provider has no synchronous bound asset authorization",
        ))
    }
    /// 归档元数据延迟交付前的当前授权：project.view与所有known owner的asset.view。
    /// 不读取存储；身份来自active union retired，空集合仍校验project.view。
    fn authorize_resource_archive_asset_views(
        &self,
        _project: db::ProjectId,
        _assets: &[db::AssetId],
        _expected_revision: crate::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "authorize resource archive asset views",
            "provider has no synchronous archive asset authorization",
        ))
    }

    /// Current Principal/policy project.view and asset.view, with asset existence
    /// from the last Published root. Project permission precedes existence checks.
    /// Dirty author deletion does not retire an otherwise authorized Saved source.
    /// No storage reads; external Head freshness remains a separate saved read.
    fn authorize_saved_publication_asset_views(
        &self,
        _project: db::ProjectId,
        _assets: &[db::AssetId],
        _expected_revision: crate::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "authorize saved publication asset views",
            "provider has no synchronous Saved source authorization",
        ))
    }

    /// Capability-neutral read cursor. Published-only providers return None;
    /// memory-first providers bind complete author reads to their session cursor.
    fn author_cursor(&self) -> Result<Option<crate::ProjectEditCursor>, ProjectSessionPortError> {
        Ok(None)
    }

    /// Query the bound session's authoritative unsaved author state without
    /// materializing bodies. Undo availability and Explorer display state are
    /// not dirty-state proofs. Providers without this query must fail closed.
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "query unsaved author changes",
            "provider has no authoritative unsaved author query",
        ))
    }

    #[cfg(feature = "memory-first-authoring")]
    fn edit_cursor(&self) -> Result<crate::ProjectEditCursor, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "edit cursor",
            "provider has no memory-first author session",
        ))
    }
    /// Trusted host query; no body reads, codecs, storage, history or cursor changes.
    /// Unsupported/Busy is not permission to release an author authority.
    #[cfg(feature = "memory-first-authoring")]
    fn session_is_fully_published(
        &self,
        _project: db::ProjectId,
        _expected: crate::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "session publication state",
            "provider has no authoritative publication-state query",
        ))
    }

    /// Exact, current-policy memory observation, also valid while publication is uncertain.
    #[cfg(feature = "memory-first-authoring")]
    fn query_session_lifecycle(
        &self,
        _project: db::ProjectId,
        _expected_revision: crate::ProjectRevision,
        _expected_cursor: crate::ProjectEditCursor,
    ) -> Result<crate::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "query session lifecycle",
            "provider has no authoritative lifecycle status",
        ))
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_edit_result_byte_page(
        &self,
        _reference: &crate::ProjectChangeSetRef,
        _offset: usize,
        _limit: usize,
        _max_bytes: usize,
    ) -> Result<crate::ProjectSessionResultBytePage, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "read session result byte page",
            "provider has no retained result byte delivery",
        ))
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_edit_change_page(
        &self,
        _reference: &crate::ProjectChangeSetRef,
        _offset: usize,
        _limit: usize,
        _max_bytes: usize,
    ) -> Result<crate::ProjectSessionChangePage, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "read session change page",
            "provider has no retained change delivery",
        ))
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_author_root_lease(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _expected_published: crate::ProjectRevision,
        _expected_cursor: crate::ProjectEditCursor,
        _max_retained_bytes: u64,
    ) -> Result<crate::ProjectAuthorRootLease, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "session author root lease",
            "provider has no local author root lease",
        ))
    }
    #[cfg(feature = "memory-first-authoring")]
    fn validate_author_root_lease(
        &self,
        _lease: &crate::ProjectAuthorRootLease,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "read author root lease",
            "provider cannot reauthorize an author root lease",
        ))
    }

    /// 原 Session 的 exact-known-revision 凭证；不自动选择 logical/Published Saved。
    #[cfg(feature = "memory-first-authoring")]
    fn session_saved_root_lease(
        &self,
        _request: crate::ProjectFullSavedReadRequest,
        _max_retained_bytes: u64,
    ) -> Result<crate::ProjectSavedRootLease, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "session saved root lease",
            "provider has no exact Saved root lease",
        ))
    }
    #[cfg(feature = "memory-first-authoring")]
    fn validate_saved_root_lease<'a>(
        &'a self,
        _lease: &'a crate::ProjectSavedRootLease,
        _context: &'a cell_storage::OperationContext,
        _meter: &'a mut crate::ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "validate saved root lease",
                "provider has no exact Saved root validator",
            ))
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn read_saved_root_full<'a>(
        &'a self,
        _lease: &'a crate::ProjectSavedRootLease,
        _context: &'a cell_storage::OperationContext,
        _meter: &'a mut crate::ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, crate::ProjectResourceBlob> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read saved root full",
                "provider has no exact Saved Full reader",
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_author_image(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _expected_published: crate::ProjectRevision,
        _expected_cursor: crate::ProjectEditCursor,
        _max_bytes: u64,
    ) -> Result<crate::ProjectSessionAuthorImage, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "session author image",
            "provider has no local author working set",
        ))
    }
    #[cfg(feature = "memory-first-authoring")]
    fn recovery_candidates(
        &self,
    ) -> ProjectSessionFuture<'_, Vec<crate::session_recovery::RecoveryCandidate>> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "recovery candidates",
                "provider has no session recovery discovery",
            ))
        })
    }
    /// Read-only authoritative reconciliation of a lost restore reply on this provider.
    #[cfg(feature = "memory-first-authoring")]
    fn reconcile_session_recovery(
        &self,
        _request: crate::session_recovery::RecoveryReconciliationRequest,
    ) -> ProjectSessionFuture<'_, crate::session_recovery::RecoveryRestoreReport> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "reconcile session recovery",
                "provider has no authoritative recovery reconciliation query",
            ))
        })
    }
    /// Domain-declared ownership companions of a bounded resource selection at one revision.
    /// Exact inventory for portable closure queries. Paged providers may report
    /// Busy until the authorized directory is complete at the original source.
    fn resource_package_catalog(
        &self,
        _selection: &[crate::ProjectEntryRef],
    ) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.current_catalog()
    }

    /// Supply an exact Saved revision omitted by the provider's catalog projection.
    fn read_resource_package_revision(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _revision: db::AssetRevisionId,
        _expected_project_revision: crate::ProjectRevision,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, db::AssetRevision> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "read resource package revision",
                "package exact source revision is absent or has a wrong owner",
            ))
        })
    }

    /// Exact portable payload read. Document providers may also materialize a
    /// verified Saved descriptor for an initialization entry without raw roles.
    fn read_resource_package_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        self.read_resource_blob(request, context)
    }

    fn resource_package_companions(
        &self,
        _assets: &[db::AssetId],
        _expected_revision: crate::ProjectRevision,
    ) -> Result<Vec<db::AssetId>, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "resource package companions",
            "provider does not support domain ownership queries for portable packages",
        ))
    }
    /// Complete bounded author bytes, including a working copy, at one exact project revision.
    fn read_author_document(
        &self,
        _request: crate::ProjectAuthorDocumentRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectAuthorDocument> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read author document",
                "provider does not support complete authorized author reads",
            ))
        })
    }
    /// Authorized, bounded access to one exact immutable resource revision role.
    fn read_saved_author_document(
        &self,
        _request: crate::ProjectSavedAuthorDocumentRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectSavedAuthorDocument> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read saved author document",
                "provider has no exact authorized domain source reader",
            ))
        })
    }
    /// Trusted saved metadata view; current Principal permissions still gate
    /// selected payload reads. Unsupported providers must not use current state.
    fn saved_publication_snapshot(
        &self,
        _project: db::ProjectId,
        _expected: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectSavedPublicationSnapshot> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "saved publication snapshot",
                "provider has no authoritative saved metadata reader",
            ))
        })
    }
    fn read_saved_publication_blob(
        &self,
        _request: crate::ProjectResourceBlobRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read saved publication blob",
                "provider has no authoritative saved payload reader",
            ))
        })
    }

    /// Authorized, bounded access to one exact immutable resource revision role.
    /// Remote providers without a trusted data-transfer protocol explicitly reject this read.
    fn read_resource_blob(
        &self,
        _request: crate::ProjectResourceBlobRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read resource blob",
                "provider does not support authorized resource block reads",
            ))
        })
    }

    /// Authorize one exact asset at a frozen project revision before exposing metadata or
    /// activating a cached editor view. Does not require a registered domain adapter.
    fn read_asset_metadata(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::AuthorizedAssetEntry> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read asset metadata",
                "provider has no authorized asset metadata read",
            ))
        })
    }

    /// Atomically authorize an exact, bounded asset set at the current project
    /// revision, including authoritative published Head validation. No partial
    /// results or permission-filtered pagination; providers must opt in.
    fn read_asset_metadata_batch(
        &self,
        _project: db::ProjectId,
        _assets: Vec<db::AssetId>,
        _expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, Vec<crate::AuthorizedAssetEntry>> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "read asset metadata batch",
                "provider has no authoritative asset metadata batch read",
            ))
        })
    }

    /// Authorized asset metadata, bound to this session's Principal. Never falls back to
    /// the trusted Catalog/Explorer getters; providers must opt in to the filtering contract.
    fn query_assets(
        &self,
        _request: crate::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPage> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query assets",
                "provider does not support authorized asset enumeration",
            ))
        })
    }

    /// Bounded saved-root metadata, filtered by the bound Principal's current permissions.
    /// A provider must not substitute its accepted author Catalog or trusted snapshot.
    fn query_saved_assets(
        &self,
        _request: crate::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPage> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query saved assets",
                "provider has no authorized saved metadata projection",
            ))
        })
    }

    /// Saved domain body and sources, with current authorization and read-only semantics.
    fn query_saved_projected_domain(
        &self,
        _request: crate::ProjectDomainQuery,
        _projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query saved projected domain",
                "provider has no authorized saved domain projection",
            ))
        })
    }

    /// Saved domain body and sources, with current authorization and read-only semantics.
    fn query_saved_domain(
        &self,
        _request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query saved domain",
                "provider has no authorized saved domain projection",
            ))
        })
    }

    /// Saved entrypoint identity and metadata, checked against current permissions.
    fn query_saved_entrypoint(
        &self,
        _query: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query saved entrypoint",
                "provider has no authorized saved entrypoint projection",
            ))
        })
    }

    /// Authorized domain discovery; raw Catalog/snapshot methods below are trusted host views.
    fn query_projected_domain(
        &self,
        _request: crate::ProjectDomainQuery,
        _projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query projected domain",
                "provider does not support projected domain discovery",
            ))
        })
    }

    /// Authorized domain discovery; raw Catalog/snapshot methods below are trusted host views.
    fn query_domain(
        &self,
        _request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query domain",
                "provider does not support domain discovery",
            ))
        })
    }

    /// Current authority, not the opening Manifest cache. Remote must declare support.
    fn query_entrypoint(
        &self,
        _query: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query entrypoint",
                "provider does not support current entrypoint queries",
            ))
        })
    }

    fn manifest(&self) -> &ProjectManifest;

    /// Current, authorized project settings and any external project.json candidate.
    fn query_project_settings(
        &self,
        _query: crate::ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query project settings",
                "provider does not support project settings",
            ))
        })
    }

    /// 精确来源的作者、logical Saved选择或真实PublishedCommit设置。
    fn query_project_settings_source(
        &self,
        _query: crate::ProjectSettingsSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsSourceView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query project settings source",
                "provider does not support explicit project settings sources",
            ))
        })
    }

    /// 仅目录集合的精确来源查询，不代表完整Saved Explorer或资产路径快照。
    fn query_project_folders_source(
        &self,
        _query: crate::ProjectFoldersSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectFoldersSourceView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query project folders source",
                "provider does not support explicit project folder sources",
            ))
        })
    }

    /// 完整有界的只读归档元数据；任一当前asset.view拒绝则整体拒绝，不过滤完整集合。
    fn query_project_resource_archive_source(
        &self,
        _query: crate::ProjectResourceArchiveSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceArchiveSourceView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query project resource archive source",
                "provider does not support explicit project resource archive sources",
            ))
        })
    }

    /// 仅资产路径投影，不代表正文或完整Saved Explorer。
    fn query_project_asset_paths_source(
        &self,
        _query: crate::ProjectAssetPathsSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPathsSourceView> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "query project asset paths source",
                "provider does not support explicit project asset path sources",
            ))
        })
    }

    fn access_mode(&self) -> Result<crate::ProjectAccessMode, ProjectSessionPortError> {
        let snapshot = self.current_explorer_snapshot()?;
        Ok(
            if snapshot.entries.iter().any(|entry| {
                matches!(entry.kind, crate::ProjectEntryKind::ProjectRoot)
                    && entry.state == crate::ProjectEntryState::ReadOnly
            }) {
                crate::ProjectAccessMode::ReadOnly
            } else {
                crate::ProjectAccessMode::Writable
            },
        )
    }

    fn current_explorer_snapshot(&self)
    -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;

    /// Current in-session published revision without materializing an Explorer tree.
    /// This is a read cursor, not authorization or proof of external Head freshness.
    /// Providers may retain the existing Explorer fallback until they expose a narrow query.
    fn current_project_revision(&self) -> Result<crate::ProjectRevision, ProjectSessionPortError> {
        let snapshot = self.current_explorer_snapshot()?;
        if snapshot.project_id != self.manifest().project_id {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "current project revision",
                "project snapshot no longer belongs to the bound session",
            ));
        }
        Ok(crate::ProjectRevision::new(snapshot.generation))
    }

    fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        let snapshot = self.current_explorer_snapshot()?;
        project_browser_snapshot_from_explorer_snapshot(&snapshot, location)
            .map_err(project_browser_query_port_error)
    }

    /// Explicit document-project directories whose subtrees have no resource entries.
    fn renamable_document_folders(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, ProjectSessionPortError> {
        Ok(Default::default())
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError>;
}

/// Domain adapter registration owned by the application composition root.
pub trait ProjectSessionAdapterPort {
    /// Trusted composition update for a cached local session. Changes invalidate
    /// prepared work; author bytes, history and published revision are unchanged.
    fn configure_domain_adapter(
        &self,
        _adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "configure domain adapter",
            "provider does not support trusted domain reconfiguration",
        ))
    }
    /// Immutable declarations from the trusted composition root, never an author operation.
    fn register_entrypoint_policy(
        &self,
        _policy: crate::ProjectEntrypointPolicy,
    ) -> Result<(), ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "register entrypoint policy",
            "provider does not support local entrypoint policies",
        ))
    }

    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError>;

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;
    /// Local composition registrations; remote server capabilities are discovered via domain query.
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError>;
}

/// Revisioned project command execution.
pub trait ProjectSessionCommandPort {
    /// Explicit project-wide discard. A real success clears author Undo/Redo;
    /// exact original request reconciliation is required after an unknown result.
    #[cfg(feature = "memory-first-authoring")]
    fn discard_all_session_edits(
        &self,
        _command_id: crate::ProjectCommandId,
        _label: String,
        _project: db::ProjectId,
        _expected_revision: crate::ProjectRevision,
        _expected_cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "discard all session edits",
                "provider has no explicit project-wide discard",
            ))
        })
    }

    /// Reconcile only an existing original discard flight; never create or publish a new one.
    #[cfg(feature = "memory-first-authoring")]
    fn reconcile_discard_all_session_edits(
        &self,
        _command_id: crate::ProjectCommandId,
        _label: String,
        _project: db::ProjectId,
        _expected_revision: crate::ProjectRevision,
        _expected_cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "reconcile discard all session edits",
                "provider has no original discard reconciliation",
            ))
        })
    }

    /// Execute a command (including history) against the caller's original published revision.
    /// Providers must not replace this baseline with the revision at dispatch time.
    fn execute_command_at_revision(
        &self,
        _command: ProjectCommand,
        _label: String,
        _expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "execute command at revision",
                "provider does not support revision-bound direct commands",
            ))
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn accept_session_edit(
        &self,
        _command_id: crate::ProjectCommandId,
        _command: ProjectCommand,
        _label: String,
        _expected_published_revision: crate::ProjectRevision,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "accept session edit",
                "provider has no memory-first author session",
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn accept_session_edit_receipt(
        &self,
        _command_id: crate::ProjectCommandId,
        _command: ProjectCommand,
        _label: String,
        _expected_published_revision: crate::ProjectRevision,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditReceipt> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "accept session edit receipt",
                "provider has no bounded acceptance delivery",
            ))
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn apply_prepared_session_edit_receipt(
        &self,
        _plan: crate::ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditReceipt> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "apply prepared session edit receipt",
                "provider has no bounded acceptance delivery",
            ))
        })
    }

    /// Prepare an ordinary author edit at the original published/cursor baseline.
    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_edit(
        &self,
        _command_id: crate::ProjectCommandId,
        _command: ProjectCommand,
        _label: String,
        _expected_published_revision: crate::ProjectRevision,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionEdit> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "prepare session edit",
                "provider has no reviewed author protocol",
            ))
        })
    }

    /// Consume the original ordinary review; never route it through durable/sealed apply.
    #[cfg(feature = "memory-first-authoring")]
    fn apply_prepared_session_edit(
        &self,
        _plan: crate::ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "apply prepared session edit",
                "provider has no reviewed author protocol",
            ))
        })
    }

    /// Consume an opaque, reviewed sealed import without publishing other author edits.
    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save(
        &self,
        _command_id: crate::ProjectCommandId,
        _asset: Option<db::AssetId>,
        _label: String,
        _expected_published_revision: crate::ProjectRevision,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionSave> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "prepare session save",
                "provider has no reviewed save protocol",
            ))
        })
    }
    /// Scope and history policy are one reviewed command binding. Providers
    /// without explicit Preserve support must reject it, never widen the scope.
    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save_scoped_with_history(
        &self,
        command_id: crate::ProjectCommandId,
        scope: crate::ProjectSessionSaveScope,
        history: crate::ProjectSessionSaveHistory,
        label: String,
        revision: crate::ProjectRevision,
        cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionSave> {
        if history == crate::ProjectSessionSaveHistory::Checkpoint {
            self.prepare_session_save_scoped(command_id, scope, label, revision, cursor)
        } else {
            Box::pin(async {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "prepare scoped save with history",
                    "provider has no scoped Preserve publication",
                ))
            })
        }
    }
    /// Explicit publication scope. Settings never aliases an absent document.
    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save_scoped(
        &self,
        command_id: crate::ProjectCommandId,
        scope: crate::ProjectSessionSaveScope,
        label: String,
        revision: crate::ProjectRevision,
        cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionSave> {
        match scope {
            crate::ProjectSessionSaveScope::Project => {
                self.prepare_session_save(command_id, None, label, revision, cursor)
            }
            crate::ProjectSessionSaveScope::Document(asset) => {
                self.prepare_session_save(command_id, Some(asset), label, revision, cursor)
            }
            crate::ProjectSessionSaveScope::Settings => Box::pin(async {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "prepare settings save",
                    "provider has no Settings publication scope",
                ))
            }),
        }
    }
    #[cfg(feature = "memory-first-authoring")]
    fn save_settings_session_edits(
        &self,
        command_id: crate::ProjectCommandId,
        label: String,
        revision: crate::ProjectRevision,
        cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async move {
            let plan = self
                .prepare_session_save_scoped(
                    command_id,
                    crate::ProjectSessionSaveScope::Settings,
                    label,
                    revision,
                    cursor,
                )
                .await?;
            self.apply_prepared_session_save(plan).await
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn apply_prepared_session_save(
        &self,
        _plan: crate::ProjectPreparedSessionSave,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "apply prepared session save",
                "provider has no reviewed save protocol",
            ))
        })
    }

    /// Consume an opaque, reviewed sealed import without publishing other author edits.
    #[cfg(feature = "memory-first-authoring")]
    fn accept_prepared_session_edit(
        &self,
        _plan: crate::ProjectPreparedCommand,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "accept prepared session edit",
                "provider has no memory-first sealed import protocol",
            ))
        })
    }

    /// Publish with an explicit history policy. Providers must not silently
    /// turn automatic publication into a manual Save checkpoint.
    #[cfg(feature = "memory-first-authoring")]
    fn save_all_session_edits_with_history(
        &self,
        command_id: crate::ProjectCommandId,
        label: String,
        expected_published_revision: crate::ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        if history == crate::ProjectSessionSaveHistory::Checkpoint {
            return self.save_all_session_edits(
                command_id,
                label,
                expected_published_revision,
                expected_edit,
            );
        }
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "automatic session publication",
                "provider has no history-preserving publication protocol",
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn save_all_session_edits(
        &self,
        _command_id: crate::ProjectCommandId,
        _label: String,
        _expected_published_revision: crate::ProjectRevision,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "save all session edits",
                "provider has no memory-first save protocol",
            ))
        })
    }

    /// Save one document without committing other dirty document revisions.
    #[cfg(feature = "memory-first-authoring")]
    fn save_document_session_edits(
        &self,
        _command_id: crate::ProjectCommandId,
        _asset: db::AssetId,
        _label: String,
        _expected_published_revision: crate::ProjectRevision,
        _expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "save document session edits",
                "provider has no scoped memory-first save protocol",
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "flush session recovery",
                "provider has no session recovery protocol",
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn restore_session_recovery(
        &self,
        _paths: Vec<cell_storage::VirtualPath>,
    ) -> ProjectSessionFuture<'_, crate::session_recovery::RecoveryRestoreReport> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "restore session recovery",
                "provider has no session recovery restoration",
            ))
        })
    }
    fn begin_import(
        &self,
        _budget: crate::ImportBudget,
        _expected_revision: crate::ProjectRevision,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ImportRun> {
        unsupported_import("begin import")
    }
    fn stage_import_blob<'a>(
        &'a self,
        _run: &'a crate::ImportRun,
        _bytes: &'a [u8],
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, crate::StagedBlob> {
        unsupported_import("stage import blob")
    }
    fn seal_import<'a>(
        &'a self,
        _run: &'a crate::ImportRun,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, crate::SealedImport> {
        unsupported_import("seal import")
    }
    fn cancel_import<'a>(
        &'a self,
        _run: &'a crate::ImportRun,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        unsupported_import("cancel import")
    }
    /// Original-session, full-Head and settled-intent proof; false remains unknown.
    fn retire_import_if_not_published<'a>(
        &'a self,
        _run: &'a crate::ImportRun,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, bool> {
        unsupported_import("retire import if not published")
    }

    fn prepare_import_graph(
        &self,
        _seal: crate::SealedImport,
        _graph: crate::ImportCandidateGraph,
        _destination: crate::ProjectEntryRef,
        _label: String,
        _expected_revision: crate::ProjectRevision,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        unsupported_import("prepare import graph")
    }
    fn prepare_command(
        &self,
        _command: ProjectCommand,
        _label: String,
        _expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "prepare command",
                "provider does not support prepared commands",
            ))
        })
    }
    /// Revalidates and consumes a reviewed plan bound to this provider/session.
    fn apply_prepared(
        &self,
        _plan: crate::ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "apply prepared command",
                "provider does not support prepared commands",
            ))
        })
    }

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult>;
}

fn unsupported_import<T>(operation: &'static str) -> ProjectSessionFuture<'static, T> {
    Box::pin(async move {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            operation,
            "provider has no trusted staged import protocol",
        ))
    })
}

#[cfg(feature = "memory-first-authoring")]
pub(crate) fn recovery_port_error(
    operation: &'static str,
    error: crate::session_recovery::RecoveryLogError,
) -> ProjectSessionPortError {
    use crate::session_recovery::RecoveryLogError;
    let code = match &error {
        RecoveryLogError::Reference(error) => project_error_code(error.code),
        RecoveryLogError::Budget => ProjectSessionErrorCode::BudgetExceeded,
        RecoveryLogError::Precondition | RecoveryLogError::Sequence => {
            ProjectSessionErrorCode::RevisionConflict
        }
        RecoveryLogError::Unsupported => ProjectSessionErrorCode::Unsupported,
        RecoveryLogError::Validation | RecoveryLogError::Corrupt => {
            ProjectSessionErrorCode::RecoveryRequired
        }
        RecoveryLogError::Storage(_) => ProjectSessionErrorCode::StorageUnavailable,
    };
    ProjectSessionPortError::new(code, operation, error.to_string())
}

pub(crate) fn storage_port_error(
    operation: &'static str,
    error: &cell_storage::StorageError,
) -> ProjectSessionPortError {
    use cell_storage::StorageError;
    let code = match error {
        StorageError::Cancelled => ProjectSessionErrorCode::Cancelled,
        StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
            ProjectSessionErrorCode::BudgetExceeded
        }
        _ => ProjectSessionErrorCode::StorageUnavailable,
    };
    ProjectSessionPortError::new(code, operation, error.to_string())
}

/// External-change observation and explicit reload.
pub trait ProjectSessionExternalPort {
    fn poll_external_changes(
        &self,
    ) -> Result<ProjectSessionExternalState, ProjectSessionPortError> {
        Ok(ProjectSessionExternalState::Unchanged)
    }

    fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, crate::ExternalChangePlan> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "prepare external changes",
                "this backend does not expose external author files",
            ))
        })
    }

    fn apply_external_changes(
        &self,
        _plan: crate::ExternalChangePlan,
        _resolutions: std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "apply external changes",
                "this backend does not expose external author files",
            ))
        })
    }

    /// Explicit original-writer publication recovery, with a frozen baseline.
    /// Success resets saved Undo/Redo. Providers must reject dirty author data,
    /// healthy sessions and missing writer authority; no author command is replayed.
    fn recover_failed_publication_and_reset_history(
        &self,
        _expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "recover failed publication and reset history",
                "provider has no explicit original-writer publication recovery",
            ))
        })
    }

    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
}

/// Complete high-level project session boundary available to editors.
///
/// Implementations own storage, leases, journals and platform coordination. The sub-interfaces
/// keep query, command, adapter and external-change responsibilities independently testable while
/// callers continue to hold one object-safe handle.
pub trait ProjectSessionPort:
    ProjectSessionQueryPort
    + ProjectSessionAdapterPort
    + ProjectSessionCommandPort
    + ProjectSessionExternalPort
{
}

impl<T> ProjectSessionPort for T where
    T: ProjectSessionQueryPort
        + ProjectSessionAdapterPort
        + ProjectSessionCommandPort
        + ProjectSessionExternalPort
{
}

pub(crate) fn project_browser_query_port_error(
    error: ProjectBrowserQueryError,
) -> ProjectSessionPortError {
    let code = match &error {
        ProjectBrowserQueryError::LocationNotFound { .. } => ProjectSessionErrorCode::NotFound,
        ProjectBrowserQueryError::InvalidLocation { .. } => ProjectSessionErrorCode::InvalidRequest,
    };
    ProjectSessionPortError::new(code, "read browser snapshot", error.to_string())
}

fn project_error_code(code: ProjectErrorCode) -> ProjectSessionErrorCode {
    match code {
        ProjectErrorCode::ResultDetailsExpired => ProjectSessionErrorCode::ResultDetailsExpired,
        ProjectErrorCode::InvalidTarget => ProjectSessionErrorCode::InvalidTarget,
        ProjectErrorCode::BudgetExceeded => ProjectSessionErrorCode::BudgetExceeded,
        ProjectErrorCode::Cancelled => ProjectSessionErrorCode::Cancelled,
        ProjectErrorCode::InvalidRequest => ProjectSessionErrorCode::InvalidRequest,
        ProjectErrorCode::RevisionConflict | ProjectErrorCode::RevisionOverflow => {
            ProjectSessionErrorCode::RevisionConflict
        }
        ProjectErrorCode::PermissionDenied => ProjectSessionErrorCode::PermissionDenied,
        ProjectErrorCode::TargetNotFound => ProjectSessionErrorCode::NotFound,
        ProjectErrorCode::PathConflict => ProjectSessionErrorCode::ExternalConflict,
        ProjectErrorCode::Unsupported => ProjectSessionErrorCode::Unsupported,
        ProjectErrorCode::RecoveryRequired => ProjectSessionErrorCode::RecoveryRequired,
        ProjectErrorCode::FaultedSession => ProjectSessionErrorCode::FaultedSession,
        ProjectErrorCode::AdapterFailure | ProjectErrorCode::OperationFailed => {
            ProjectSessionErrorCode::Internal
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub type ProjectSessionHandle = std::sync::Arc<dyn ProjectSessionPort + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub type ProjectSessionHandle = std::rc::Rc<dyn ProjectSessionPort>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_error_keeps_operation_separate_from_provider_message() {
        let error =
            ProjectSessionPortError::new(ProjectSessionErrorCode::LeaseBusy, "open", "lease busy");
        assert_eq!(error.code(), ProjectSessionErrorCode::LeaseBusy);
        assert_eq!(error.operation(), "open");
        assert_eq!(error.provider_message(), "lease busy");
        assert_eq!(
            error.to_string(),
            "project session open failed (LeaseBusy): lease busy"
        );
    }

    #[test]
    fn command_error_codes_map_to_stable_session_codes() {
        let error = ProjectSessionPortError::from_command(
            "execute command",
            ProjectErrorCode::PermissionDenied,
            "denied",
        );
        assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
    }

    #[test]
    fn browser_query_errors_map_to_stable_session_codes() {
        let location = ProjectEntryRef::Folder {
            path: db::AssetPath::new("Missing").unwrap(),
        };
        let not_found =
            project_browser_query_port_error(ProjectBrowserQueryError::LocationNotFound {
                location: location.clone(),
            });
        let invalid = project_browser_query_port_error(ProjectBrowserQueryError::InvalidLocation {
            location,
        });

        assert_eq!(not_found.code(), ProjectSessionErrorCode::NotFound);
        assert_eq!(not_found.operation(), "read browser snapshot");
        assert_eq!(invalid.code(), ProjectSessionErrorCode::InvalidRequest);
        assert_eq!(invalid.operation(), "read browser snapshot");
    }
}
