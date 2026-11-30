use super::{RuntimeAccess, RuntimeIntent, native::Server, protocol::*};
#[cfg(test)]
#[path = "asset_paths_source_tests.rs"]
mod asset_paths_source_tests;
#[path = "breakpoint_engine.rs"]
mod breakpoint_engine;
#[path = "editor_ui_engine.rs"]
mod editor_ui_engine;
#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "effective_capabilities_tests.rs"]
mod effective_capabilities_tests;
#[cfg(test)]
#[path = "folders_source_tests.rs"]
mod folders_source_tests;
#[path = "function_package_engine.rs"]
mod function_package_engine;
#[path = "function_package_source.rs"]
mod function_package_source;
#[path = "import_engine.rs"]
mod import_engine;
#[path = "lifecycle_engine.rs"]
mod lifecycle_engine;
#[path = "publication_engine.rs"]
mod publication_engine;
#[cfg(test)]
#[path = "resource_archive_tests.rs"]
mod resource_archive_tests;
#[path = "resource_package_engine.rs"]
mod resource_package_engine;
#[path = "result_engine.rs"]
mod result_engine;
#[cfg(test)]
#[path = "result_lifecycle_tests.rs"]
mod result_lifecycle_tests;
#[path = "session_engine.rs"]
mod session_engine;
use cell_id::IdGeneratorExt;
pub use editor_ui_engine::FrozenEditorUiSource;
use import_engine::ImportLease;
#[path = "private_readback.rs"]
mod private_readback;
#[path = "runtime_engine.rs"]
mod runtime_engine;
use super::transport::AutomationTransport;
use cell_project::{AuthorizationRequirement, ProjectPreparedCommand, ProjectSessionHandle};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

/// Trusted Host supplies the already-open session. `authorize` checks the grant's operation
/// subset and ALL affected requirements. Empty requirements never imply permission to write.
pub struct HostContext<'a> {
    pub session: Option<cell_project::ProjectSessionHandle>,
    pub session_generation: u64,
    /// Workbench observations only. Author content must use authorized query ports.
    pub state: Value,
    pub busy: bool,
    pub admission: HostAdmission,
    pub runtime_access: Option<RuntimeAccess>,
    pub authorize: &'a dyn Fn(&str, &[AuthorizationRequirement]) -> bool,
}
/// Trusted, device-independent product facts supplied by GUI or a future headless Host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdmissionGate {
    #[default]
    Ready,
    Pending,
    DraftActive,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationClass {
    AuthorQuery,
    AuthorWrite,
    SaveHistory,
    AuthorFreeze,
    SavedPublication,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct HostAdmission {
    pub author_query: AdmissionGate,
    pub author_write: AdmissionGate,
    pub save_history: AdmissionGate,
    pub author_freeze: AdmissionGate,
    pub saved_publication: AdmissionGate,
}
impl HostAdmission {
    pub fn check(self, class: OperationClass) -> Result<(), BridgeError> {
        let gate = match class {
            OperationClass::AuthorQuery => self.author_query,
            OperationClass::AuthorWrite => self.author_write,
            OperationClass::SaveHistory => self.save_history,
            OperationClass::AuthorFreeze => self.author_freeze,
            OperationClass::SavedPublication => self.saved_publication,
        };
        match gate {
            AdmissionGate::Ready => Ok(()),
            AdmissionGate::Pending => Err(BridgeError::new(
                "busy",
                "Host has a pending author operation",
            )),
            AdmissionGate::DraftActive => Err(BridgeError::new(
                "draft_active",
                "confirm or cancel the active author draft first",
            )),
        }
    }
}
fn operation_class(operation: &str) -> OperationClass {
    match operation {
        "resource.package.export" | "publication.validate_saved" | "publication.publish_saved" => {
            OperationClass::SavedPublication
        }
        "project.catalog"
        | "document.query"
        | "capabilities.discover"
        | "project.entrypoint"
        | "project.settings"
        | "project.folders_source"
        | "project.resource_archive_source"
        | "project.asset_paths_source"
        | "function_package.catalog"
        | "session.status"
        | "recovery.candidates" => OperationClass::AuthorQuery,
        "project.save_all"
        | "document.save"
        | "project.save_settings"
        | "history.undo"
        | "history.redo"
        | "session.discard"
        | "session.close"
        | "recovery.restore"
        | "recovery.reconcile" => OperationClass::SaveHistory,
        "run.graph_trial" => OperationClass::AuthorFreeze,
        _ => OperationClass::AuthorWrite,
    }
}
fn headless_request_supported(request: &Request) -> bool {
    match request {
        Request::Checked { request, .. } => headless_request_supported(request),
        #[cfg(feature = "memory-authoring-test")]
        Request::SessionResult { .. } => true,
        #[cfg(feature = "headless-runtime")]
        Request::Runtime { .. }
        | Request::FunctionPackageExecution { .. }
        | Request::HeadlessGraphTrial { .. } => true,
        Request::Attach
        | Request::State
        | Request::Capabilities
        | Request::AgentCapabilities
        | Request::AgentQuery { .. }
        | Request::Catalog { .. }
        | Request::Query { .. }
        | Request::Discover { .. }
        | Request::Prepare { .. }
        | Request::Apply { .. }
        | Request::CancelPrepared { .. }
        | Request::Operation { .. }
        | Request::OperationAck { .. }
        | Request::Entrypoint { .. }
        | Request::ProjectSettings { .. }
        | Request::ProjectSettingsSource { .. }
        | Request::ProjectFoldersSource { .. }
        | Request::ProjectResourceArchiveSource { .. }
        | Request::ProjectAssetPathsSource { .. }
        | Request::Import3dPrepare { .. }
        | Request::Import3dCancel { .. }
        | Request::FunctionPackagePrepare { .. }
        | Request::FunctionPackageCancel { .. }
        | Request::FunctionPackageCatalog { .. }
        | Request::ResourcePackagePrepare { .. }
        | Request::ResourcePackageCancel { .. }
        | Request::ResourcePackageExport { .. }
        | Request::SaveAll { .. }
        | Request::SaveDocument { .. }
        | Request::History { .. }
        | Request::ValidateSaved { .. }
        | Request::PublishSaved { .. }
        | Request::SessionStatus
        | Request::RecoveryCandidates
        | Request::SaveSettings { .. }
        | Request::DiscardAll { .. }
        | Request::SessionClose { .. }
        | Request::RecoveryRestore { .. }
        | Request::RecoveryReconcile { .. } => true,
        _ => false,
    }
}
// Runtime starts may bind the caller's original accepted/saved author source.
// Legacy bare starts remain supported; controls deliberately do not join this set.
fn accepts_checked_context(request: &Request) -> bool {
    requires_author_context(request)
        || matches!(
            request,
            Request::Runtime {
                intent: RuntimeIntent::Start { .. } | RuntimeIntent::TestUi { .. }
            }
        )
}
fn requires_author_context(request: &Request) -> bool {
    matches!(
        request,
        Request::HeadlessGraphTrial { .. }
            | Request::Import3dPrepare { .. }
            | Request::Import3dCancel { .. }
            | Request::FunctionPackagePrepare { .. }
            | Request::FunctionPackageCancel { .. }
            | Request::ResourcePackagePrepare { .. }
            | Request::ResourcePackageCancel { .. }
            | Request::ResourcePackageExport { .. }
            | Request::ValidateSaved { .. }
            | Request::PublishSaved { .. }
            | Request::Prepare { .. }
            | Request::Apply { .. }
            | Request::SaveAll { .. }
            | Request::SaveDocument { .. }
            | Request::History { .. }
            | Request::SaveSettings { .. }
            | Request::DiscardAll { .. }
            | Request::SessionClose { .. }
            | Request::RecoveryRestore { .. }
            | Request::RecoveryReconcile { .. }
    )
}
#[derive(Clone, Copy)]
struct PrivateDebugReceipt {
    run: blueprint::RunId,
    generation: u64,
    host_generation: Option<u64>,
}
struct UnacknowledgedDocumentResult {
    source: std::sync::Weak<dyn cell_project::ProjectSessionPort + Send + Sync>,
    result: cell_project::ProjectCommandResult,
}

struct Receipt {
    bytes: usize,
    generation: u64,
    state: OperationState,
    changed: Instant,
}
struct Tombstone {
    generation: u64,
    acknowledged: bool,
    #[cfg(test)]
    terminal_at: Instant,
    summary: Value,
}
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
enum OriginalWrite {
    Import {
        ticket: cell_project::ProjectPreparedOutcomeTicket,
        expected_edit: cell_project::ProjectEditCursor,
        requirements: Vec<AuthorizationRequirement>,
    },
    Save {
        command_id: cell_project::ProjectCommandId,
        scope: cell_project::ProjectSessionSaveScope,
        label: String,
        requirements: Vec<AuthorizationRequirement>,
    },
    Discard {
        command_id: cell_project::ProjectCommandId,
        label: String,
    },
    Restore(cell_project::session_recovery::RecoveryReconciliationRequest),
}
#[derive(Clone)]
struct SourceLease {
    session: ProjectSessionHandle,
    project: db::ProjectId,
    generation: u64,
    published_revision: cell_project::ProjectRevision,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    #[cfg(feature = "memory-authoring-test")]
    original_write: Option<OriginalWrite>,
}
impl SourceLease {
    fn published_revision(
        session: &dyn cell_project::ProjectSessionPort,
    ) -> Result<cell_project::ProjectRevision, cell_project::ProjectSessionPortError> {
        if let Some(document) = session.document_session() {
            document.authorize_project_view()?;
            return Ok(cell_project::ProjectRevision::new(
                document.state()?.saved_through,
            ));
        }
        Ok(cell_project::ProjectRevision::new(
            session.current_explorer_snapshot()?.generation,
        ))
    }

    fn capture(session: ProjectSessionHandle, generation: u64) -> Result<Self, BridgeError> {
        let source = Self {
            project: session.manifest().project_id,
            generation,
            published_revision: Self::published_revision(session.as_ref())
                .map_err(BridgeError::from)?,
            author_cursor: session.author_cursor().map_err(BridgeError::from)?,
            #[cfg(feature = "memory-authoring-test")]
            original_write: None,
            session,
        };
        source.check_state()?;
        Ok(source)
    }
    fn check_binding(&self, ctx: &HostContext<'_>) -> Result<(), BridgeError> {
        if self.generation != ctx.session_generation
            || ctx.session.as_ref().is_none_or(|session| {
                session.manifest().project_id != self.project
                    || !ProjectSessionHandle::ptr_eq(session, &self.session)
            })
        {
            return Err(BridgeError::new(
                "instance_changed",
                "prepared source is no longer bound",
            ));
        }
        Ok(())
    }
    fn check(&self, ctx: &HostContext<'_>) -> Result<(), BridgeError> {
        self.check_binding(ctx)?;
        self.check_state()
    }
    fn context(&self, startup: &str) -> AuthorContext {
        AuthorContext {
            host_startup: startup.to_owned(),
            session_generation: self.generation,
            project: self.project,
            published_revision: self.published_revision,
            author_cursor: self.author_cursor,
        }
    }
    fn check_state(&self) -> Result<(), BridgeError> {
        self.check_state_port().map_err(Into::into)
    }
    fn check_state_port(&self) -> Result<(), cell_project::ProjectSessionPortError> {
        if self.session.author_cursor()? != self.author_cursor
            || Self::published_revision(self.session.as_ref())? != self.published_revision
        {
            return Err(cell_project::ProjectSessionPortError::new(
                cell_project::ProjectSessionErrorCode::RevisionConflict,
                "check original automation source",
                "original author lease changed",
            ));
        }
        Ok(())
    }
    /// Only immutable validation of this exact original source may wait for a short
    /// GUI snapshot critical section. Never captures a replacement cursor or reruns
    /// the data read, preparation, or a write; main-thread admission stays nonblocking.
    fn check_state_on_worker(
        &self,
        context: &cell_storage::OperationContext,
        deadline: Instant,
    ) -> Result<(), BridgeError> {
        pollster::block_on(cell_project::retry_immutable_session_read(
            context,
            "check original automation source",
            || {
                std::future::ready(if Instant::now() >= deadline {
                    Err(cell_project::ProjectSessionPortError::new(
                        cell_project::ProjectSessionErrorCode::Cancelled,
                        "check original automation source",
                        "original query source-validation deadline elapsed",
                    ))
                } else {
                    self.check_state_port()
                })
            },
        ))
        .map_err(Into::into)
    }
}
enum PreparedPlan {
    Import {
        plan: ProjectPreparedCommand,
        expected_edit: Option<cell_project::ProjectEditCursor>,
    },
    Durable(ProjectPreparedCommand),
    Document {
        plan: ProjectPreparedCommand,
        from: cell_project::ProjectEditCursor,
        published_revision: cell_project::ProjectRevision,
    },
    #[cfg(feature = "memory-authoring-test")]
    Author(Box<cell_project::ProjectPreparedSessionEdit>),
    #[cfg(feature = "memory-authoring-test")]
    Save {
        plan: Box<cell_project::ProjectPreparedSessionSave>,
        label: String,
    },
}
impl PreparedPlan {
    fn preview(&self) -> &cell_project::ProjectCommandPreview {
        match self {
            Self::Durable(plan) | Self::Import { plan, .. } | Self::Document { plan, .. } => {
                plan.preview()
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(plan) => plan.preview(),
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => plan.preview(),
        }
    }
    fn authorization_requirements(&self) -> Result<&[AuthorizationRequirement], BridgeError> {
        match self {
            Self::Durable(plan) | Self::Import { plan, .. } | Self::Document { plan, .. } => {
                plan.authorization_requirements().map_err(Into::into)
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(plan) => Ok(plan.authorization_requirements()),
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => Ok(plan.authorization_requirements()),
        }
    }
    fn encode_review(&self, source: &SourceLease) -> Result<Vec<u8>, BridgeError> {
        #[derive(serde::Serialize)]
        struct Review<'a> {
            #[serde(flatten)]
            preview: &'a cell_project::ProjectCommandPreview,
            project: db::ProjectId,
            expected_edit: Option<cell_project::ProjectEditCursor>,
            authorization_requirements: &'a [AuthorizationRequirement],
            asset: Option<db::AssetId>,
            is_reconciliation: bool,
            #[cfg(feature = "memory-authoring-test")]
            result_query: Option<cell_project::ProjectCommandResultQuery>,
        }
        let (asset, is_reconciliation) = match self {
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => (plan.asset(), plan.is_reconciliation()),
            _ => (None, false),
        };
        encode_bounded(
            &Review {
                preview: self.preview(),
                project: source.project,
                expected_edit: source.author_cursor,
                authorization_requirements: self.authorization_requirements()?,
                asset,
                is_reconciliation,
                #[cfg(feature = "memory-authoring-test")]
                result_query: match self {
                    Self::Author(plan) => plan.result_query(1024 * 1024),
                    Self::Save { plan, .. } => plan.result_query(1024 * 1024),
                    _ => None,
                },
            },
            MAX_RESULT_BYTES / 2,
        )
    }
    fn retain_original_write(&self, source: &mut SourceLease) {
        #[cfg(feature = "memory-authoring-test")]
        if let Self::Import {
            plan,
            expected_edit: Some(expected_edit),
        } = self
        {
            if let (Ok(ticket), Ok(requirements)) =
                (plan.outcome_ticket(), plan.authorization_requirements())
            {
                source.original_write = Some(OriginalWrite::Import {
                    ticket,
                    expected_edit: *expected_edit,
                    requirements: requirements.to_vec(),
                });
            }
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Self::Save { plan, label } = self {
            source.original_write = Some(OriginalWrite::Save {
                command_id: plan.preview().command_id,
                scope: plan.scope(),
                label: label.clone(),
                requirements: plan.authorization_requirements().to_vec(),
            });
        }
    }
    fn apply(self, session: &ProjectSessionHandle) -> Result<CompletedProjectOutcome, BridgeError> {
        match self {
            Self::Import {
                plan,
                expected_edit,
            } => {
                #[cfg(feature = "memory-authoring-test")]
                if let Some(cursor) = expected_edit {
                    return pollster::block_on(session.accept_prepared_session_edit(plan, cursor))
                        .map(CompletedProjectOutcome::SessionEdit)
                        .map_err(Into::into);
                }
                if expected_edit.is_some() {
                    return Err(BridgeError::unsupported(
                        "import author acceptance is unavailable in this build",
                    ));
                }
                pollster::block_on(session.apply_prepared(plan))
                    .map(CompletedProjectOutcome::Command)
                    .map_err(Into::into)
            }
            Self::Durable(plan) => pollster::block_on(session.apply_prepared(plan))
                .map(CompletedProjectOutcome::Command)
                .map_err(Into::into),
            Self::Document {
                plan,
                from,
                published_revision,
            } => {
                let command_id = plan.preview().command_id;
                let command =
                    pollster::block_on(session.apply_prepared(plan)).map_err(BridgeError::from)?;
                if command.command_id != command_id {
                    return Err(BridgeError::new(
                        "unknown",
                        "document command returned a foreign command identity",
                    ));
                }
                use cell_project::ProjectCommandStatus::{AcceptedInSession, Applied};
                if matches!(command.status, AcceptedInSession | Applied)
                    && (command.diff.from_revision.value() != from.seq
                        || command.diff.to_revision != command.revision
                        || from.seq.checked_add(1) != Some(command.revision.value()))
                {
                    return Err(BridgeError::new(
                        "unknown",
                        "document command returned a foreign author transition",
                    ));
                }
                if command.status != AcceptedInSession {
                    return Ok(CompletedProjectOutcome::Command(command));
                }
                let to = cell_project::ProjectEditCursor {
                    session: from.session,
                    seq: command.revision.value(),
                };
                Ok(CompletedProjectOutcome::DocumentEdit {
                    command,
                    from,
                    to,
                    published_revision,
                })
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(plan) => pollster::block_on(session.apply_prepared_session_edit(*plan))
                .map(CompletedProjectOutcome::SessionEdit)
                .map_err(Into::into),
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => {
                pollster::block_on(session.apply_prepared_session_save(*plan))
                    .map(CompletedProjectOutcome::SessionSave)
                    .map_err(Into::into)
            }
        }
    }
}
struct Prepared {
    bytes: usize,
    generation: u64,
    operation: String,
    source: SourceLease,
    plan: PreparedPlan,
    created: Instant,
}

enum Finished {
    EditorUiReadback {
        header: editor_ui_engine::EditorUiPrivateReceipt,
        response: SyncSender<Reply>,
        delivery: SourceLease,
        check: Result<(), BridgeError>,
    },
    EditorUi {
        proof: FrozenEditorUiSource,
        intent: super::editor_ui_protocol::EditorUiHostIntent,
        check: Result<(), BridgeError>,
    },
    FunctionImportPrepared {
        source: SourceLease,
        result: Result<
            blueprint_editor::FunctionPackageImportCandidate,
            import_engine::ImportPreparationFailure,
        >,
    },
    FunctionExecution {
        source: SourceLease,
        result: Result<
            crate::function_package_execution::VerifiedFunctionPackageExecution,
            BridgeError,
        >,
    },
    FunctionCatalog {
        source: SourceLease,
        result: Reply,
    },
    PrivateReadback {
        header: PrivateDebugReceipt,
        response: SyncSender<Reply>,
        access: RuntimeAccess,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    ImportPrepared(
        Box<Result<scene_editor::PreparedGltfImport, import_engine::ImportPreparationFailure>>,
    ),
    ResourcePackagePrepared {
        source: SourceLease,
        result: Result<
            (cell_project::ImportRun, ProjectPreparedCommand),
            import_engine::ImportPreparationFailure,
        >,
    },
    ResourceExchange {
        source: SourceLease,
        result: Result<crate::resource_exchange_delivery::BuiltExchange, BridgeError>,
    },
    ImportCleaned {
        handle: String,
        result: Result<(), BridgeError>,
    },
    Runtime {
        source: SourceLease,
        intent: RuntimeIntent,
        access: Option<RuntimeAccess>,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    #[cfg(feature = "memory-authoring-test")]
    Reconciled {
        original_operation: String,
        source: SourceLease,
        result: Result<CompletedProjectOutcome, BridgeError>,
    },
    Publication {
        source: SourceLease,
        result: Result<publication_engine::BuiltPublication, BridgeError>,
    },
    ContextValue {
        source: SourceLease,
        result: Reply,
    },
    Value(Reply),
    Project {
        source: SourceLease,
        result: Result<CompletedProjectOutcome, BridgeError>,
    },
    View {
        intent: ViewIntent,
        asset: db::AssetId,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    Prepared {
        source: SourceLease,
        plan: Result<PreparedPlan, BridgeError>,
        apply_after: bool,
    },
}
struct Completion {
    id: String,
    project: db::ProjectId,
    generation: u64,
    operation: String,
    result: Finished,
}
/// Original identity and terminal result; Host must consume Applied even after switching views.
pub struct CompletedProjectResult {
    pub project: db::ProjectId,
    pub session_generation: u64,
    pub source: ProjectSessionHandle,
    pub result: CompletedProjectOutcome,
}
/// Typed Core receipts. Accepted author edits never claim durable Applied status.
pub enum CompletedProjectOutcome {
    Command(cell_project::ProjectCommandResult),
    DocumentEdit {
        command: cell_project::ProjectCommandResult,
        from: cell_project::ProjectEditCursor,
        to: cell_project::ProjectEditCursor,
        published_revision: cell_project::ProjectRevision,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionEdit(cell_project::ProjectSessionEditResult),
    #[cfg(feature = "memory-authoring-test")]
    SessionSave(cell_project::ProjectSessionSaveResult),
    #[cfg(feature = "memory-authoring-test")]
    SessionDiscard(cell_project::ProjectSessionDiscardResult),
    #[cfg(feature = "memory-authoring-test")]
    SessionRecovery {
        report: cell_project::session_recovery::RecoveryRestoreReport,
        expected_cursor: cell_project::ProjectEditCursor,
    },
}
impl CompletedProjectOutcome {
    fn wire_value(&self) -> Result<Value, BridgeError> {
        if self.details_expired() {
            return Ok(self.bounded_known_proof());
        }
        let value = match self {
            Self::Command(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            Self::DocumentEdit {
                command,
                from,
                to,
                published_revision,
            } => {
                #[derive(serde::Serialize)]
                struct AcceptedEdit<'a> {
                    command_id: cell_project::ProjectCommandId,
                    status: cell_project::ProjectSessionEditStatus,
                    published_revision: cell_project::ProjectRevision,
                    from: cell_project::ProjectEditCursor,
                    to: cell_project::ProjectEditCursor,
                    changes: &'a [cell_project::ProjectChange],
                    history: cell_project::ProjectHistoryState,
                    diagnostics: &'a [cell_project::ProjectDiagnostic],
                }
                encode_bounded(
                    &AcceptedEdit {
                        command_id: command.command_id,
                        status: cell_project::ProjectSessionEditStatus::AcceptedInSession,
                        published_revision: *published_revision,
                        from: *from,
                        to: *to,
                        changes: &command.diff.changes,
                        history: command.history,
                        diagnostics: &command.diagnostics,
                    },
                    MAX_RESULT_BYTES - 4096,
                )
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionEdit(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionSave(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionDiscard(result) => encode_bounded(result, MAX_RESULT_BYTES - 4096),
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionRecovery {
                report,
                expected_cursor,
            } => encode_bounded(
                &session_engine::recovery_report_value(report, *expected_cursor),
                MAX_RESULT_BYTES - 4096,
            ),
        };
        Ok(value
            .and_then(|bytes| {
                serde_json::from_slice(&bytes)
                    .map_err(|_| BridgeError::new("internal", "receipt decode failed"))
            })
            .unwrap_or_else(|_| self.bounded_known_proof()))
    }

    fn details_expired(&self) -> bool {
        match self {
            Self::Command(result) => {
                result.status == cell_project::ProjectCommandStatus::ResultDetailsExpired
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionEdit(result) => {
                result.status == cell_project::ProjectSessionEditStatus::ResultDetailsExpired
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionSave(result) => {
                result.command.status == cell_project::ProjectCommandStatus::ResultDetailsExpired
            }
            _ => false,
        }
    }

    /// Preserve original Core certainty if the complete external body cannot be
    /// delivered. This is explicitly incomplete and never authorizes a replay.
    fn bounded_known_proof(&self) -> Value {
        fn diagnostics(items: &[cell_project::ProjectDiagnostic]) -> Value {
            if items.iter().any(|item| {
                matches!(
                    item.code,
                    cell_project::ProjectErrorCode::RecoveryRequired
                        | cell_project::ProjectErrorCode::FaultedSession
                )
            }) {
                json!([{"code":"recovery_required","message":"original Core publication remains unresolved"}])
            } else {
                json!([])
            }
        }
        fn command(result: &cell_project::ProjectCommandResult) -> Value {
            json!({"status":result.status,"command_id":result.command_id,"revision":result.revision,"diagnostics":diagnostics(&result.diagnostics)})
        }
        let mut proof = match self {
            Self::Command(result) => command(result),
            Self::DocumentEdit {
                command,
                from,
                to,
                published_revision,
            } => {
                json!({"status":command.status,"command_id":command.command_id,"published_revision":published_revision,"from":from,"to":to,"diagnostics":diagnostics(&command.diagnostics)})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionEdit(result) => {
                json!({"status":result.status,"command_id":result.command_id,"published_revision":result.published_revision,"from":result.from,"to":result.to,"diagnostics":diagnostics(&result.diagnostics)})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionSave(result) => {
                json!({"command":command(&result.command),"saved_through":result.saved_through})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionDiscard(result) => {
                json!({"command":command(&result.command),"from":result.from,"to":result.to})
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::SessionRecovery {
                report,
                expected_cursor,
            } => session_engine::recovery_report_value(report, *expected_cursor),
        };
        if self.details_expired() {
            // Core's expired status preserves execution certainty, but carries no
            // complete historical Diff. Only typed variants choose the effect.
            #[cfg(feature = "memory-authoring-test")]
            if matches!(self, Self::SessionEdit(_)) {
                proof["status"] = json!("accepted_in_session");
            } else if matches!(self, Self::SessionSave(_)) {
                proof["command"]["status"] = json!("applied");
            }
            proof["result_details_expired"] = json!(true);
        }
        let certain = is_acknowledgeable(&OperationState::Completed {
            result: proof.clone(),
        });
        let object = proof
            .as_object_mut()
            .expect("typed receipt proof is an object");
        object.insert("known_core_outcome".into(), json!(certain));
        object.insert("result_body_omitted".into(), json!(true));
        object.insert("complete_diff".into(), json!(false));
        object.insert("retry_safe".into(), json!(false));
        object.insert("wire_error".into(), json!("result_body_unavailable"));
        proof
    }
}
pub struct Automation {
    server: Box<dyn AutomationTransport>,
    grant: String,
    generation: u64,
    receipts: HashMap<String, Receipt>,
    // 与原receipt同寿命/容量的server-owned kind+project标记；不另存资产清单或旧授权。
    archive_query_receipts: HashMap<String, db::ProjectId>,
    private_debug_receipts: HashMap<String, PrivateDebugReceipt>,
    private_editor_ui_receipts: HashMap<String, editor_ui_engine::EditorUiPrivateReceipt>,
    editor_ui_lane: Option<editor_ui_engine::EditorUiLane>,
    private_reads_in_flight: usize,
    publication_pending: Option<Completion>,
    #[cfg(test)]
    publication_delivery_held: bool,
    publication_active: Option<(SourceLease, cell_storage::OperationContext)>,
    tombstones: HashMap<String, Tombstone>,
    #[cfg(feature = "memory-authoring-test")]
    result_read_guards: HashMap<String, result_engine::ResultReadGuard>,
    prepared: HashMap<String, Prepared>,
    tx: SyncSender<Completion>,
    rx: Receiver<Completion>,
    wake: Arc<dyn Fn() + Send + Sync>,
    in_flight: bool,
    mutating: bool,
    closing: bool,
    completed_results: Vec<CompletedProjectResult>,
    document_results: HashMap<String, UnacknowledgedDocumentResult>,
    acknowledged_document_results: Vec<(ProjectSessionHandle, cell_project::ProjectCommandResult)>,
    // Uncertain writes retain their original authority, without polling or replaying it.
    unresolved_sources: HashMap<String, SourceLease>,
    runtime_pending: HashMap<String, (u64, u64)>,
    runtime_preflights: HashMap<
        String,
        (
            u64,
            Option<::blueprint::RunId>,
            db::ProjectId,
            cell_storage::OperationContext,
        ),
    >,
    lifecycle_pending: HashMap<String, (u64, u64, String)>,
    imports: HashMap<String, ImportLease>,
    import_cleanup_receipts: HashMap<String, String>,
}
impl Automation {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, BridgeError> {
        let server = Server::start(wake.clone())?;
        Self::with_transport(server, wake)
    }
    /// Bind a windowless service to one retained Provider Session before publishing ingress.
    pub fn start_headless(
        wake: Arc<dyn Fn() + Send + Sync>,
        project: db::ProjectId,
        writable: bool,
    ) -> Result<Self, BridgeError> {
        Self::with_transport(
            Server::start_headless(wake.clone(), project, writable)?,
            wake,
        )
    }
    /// The execution/receipt owner is independent of its ingress transport.
    pub fn with_transport(
        transport: impl AutomationTransport + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, BridgeError> {
        transport.instance().validate()?;
        let (tx, rx) = mpsc::sync_channel(32);
        Ok(Self {
            server: Box::new(transport),
            grant: uuid::Uuid::new_v4().to_string(),
            generation: 0,
            receipts: HashMap::new(),
            archive_query_receipts: HashMap::new(),
            private_debug_receipts: HashMap::new(),
            private_editor_ui_receipts: HashMap::new(),
            editor_ui_lane: None,
            private_reads_in_flight: 0,
            publication_pending: None,
            #[cfg(test)]
            publication_delivery_held: false,
            publication_active: None,
            tombstones: HashMap::new(),
            #[cfg(feature = "memory-authoring-test")]
            result_read_guards: HashMap::new(),
            prepared: HashMap::new(),
            tx,
            rx,
            wake,
            in_flight: false,
            mutating: false,
            closing: false,
            completed_results: Vec::new(),
            document_results: HashMap::new(),
            acknowledged_document_results: Vec::new(),
            unresolved_sources: HashMap::new(),
            runtime_pending: HashMap::new(),
            runtime_preflights: HashMap::new(),
            lifecycle_pending: HashMap::new(),
            imports: HashMap::new(),
            import_cleanup_receipts: HashMap::new(),
        })
    }
    #[cfg(test)]
    pub(crate) fn hold_publication_delivery_for_test(&mut self, hold: bool) {
        self.publication_delivery_held = hold;
        if !hold {
            (self.wake)();
        }
    }
    pub fn instance(&self) -> &Instance {
        self.server.instance()
    }
    /// Include this in Host wake scheduling. An active write also gates GUI author commands.
    pub fn has_work(&self) -> bool {
        self.in_flight || self.editor_ui_lane.is_some() || self.publication_pending.is_some()
    }
    pub fn is_mutating(&self) -> bool {
        self.mutating
    }
    /// Establish a transport admission barrier before draining already queued requests.
    pub fn set_accepting_requests(&mut self, accepting: bool) {
        self.closing = !accepting;
        self.server.set_accepting_requests(accepting);
        if !accepting {
            self.queue_prepared_import_cleanup();
            self.schedule_import_cleanup();
        }
    }
    /// A Host may release its original Session only after all admitted work and
    /// typed receipts have been consumed. Client disconnection does not affect this gate.
    pub fn close_is_drained(&self) -> bool {
        !self.server.has_pending_requests()
            && !self.has_work()
            && self.private_reads_in_flight == 0
            && self.runtime_pending.is_empty()
            && self.runtime_preflights.is_empty()
            && self.lifecycle_pending.is_empty()
            && self.completed_results.is_empty()
            && !self.imports.values().any(|lease| {
                matches!(
                    lease.status,
                    import_engine::ImportStatus::Preparing
                        | import_engine::ImportStatus::Prepared
                        | import_engine::ImportStatus::CleanupQueued
                        | import_engine::ImportStatus::Cleaning
                )
            })
            && !self
                .receipts
                .values()
                .any(|receipt| matches!(receipt.state, OperationState::Pending))
    }
    /// Indeterminate original writes retain their source even after a worker returns.
    pub fn has_unresolved_project_results(&self) -> bool {
        !self.unresolved_sources.is_empty()
            || self.imports.values().any(|lease| {
                matches!(
                    lease.status,
                    import_engine::ImportStatus::Unknown
                        | import_engine::ImportStatus::CleanupFailed
                )
            })
    }
    pub fn take_acknowledged_document_results(
        &mut self,
    ) -> Vec<(ProjectSessionHandle, cell_project::ProjectCommandResult)> {
        std::mem::take(&mut self.acknowledged_document_results)
    }

    fn deliver_document_acknowledgement(&mut self, operation: &str) {
        if let Some(entry) = self.document_results.remove(operation)
            && let Some(source) = entry.source.upgrade()
        {
            self.acknowledged_document_results
                .push((source, entry.result));
        }
    }

    pub fn take_completed_results(&mut self) -> Vec<CompletedProjectResult> {
        std::mem::take(&mut self.completed_results)
    }
    pub fn pump(&mut self, ctx: HostContext<'_>, view: &mut dyn FnMut(ViewIntent) -> Reply) {
        for (generation, run, project, operation_context) in self.runtime_preflights.values() {
            if *generation != ctx.session_generation
                || *run != ctx.runtime_access.as_ref().map(|access| access.run)
                || ctx
                    .session
                    .as_ref()
                    .is_none_or(|session| session.manifest().project_id != *project)
            {
                operation_context.cancellation.cancel();
            }
        }
        if self.generation != ctx.session_generation {
            self.generation = ctx.session_generation;
            self.grant = uuid::Uuid::new_v4().to_string();
            self.prepared.clear();
        }
        self.prepared
            .retain(|_, v| v.created.elapsed() < Duration::from_secs(300));
        self.expire_result_bodies();
        self.document_results
            .retain(|id, _| self.receipts.contains_key(id) || self.tombstones.contains_key(id));
        self.archive_query_receipts
            .retain(|id, _| self.receipts.contains_key(id));
        self.private_debug_receipts
            .retain(|id, _| self.receipts.contains_key(id));
        if let Some((source, context)) = &self.publication_active {
            if source.generation != ctx.session_generation
                || ctx
                    .session
                    .as_ref()
                    .is_none_or(|session| !ProjectSessionHandle::ptr_eq(session, &source.session))
            {
                context.cancellation.cancel();
            }
        }
        self.poll_lifecycle(&ctx, view);
        self.poll_editor_ui(&ctx, view);
        for (operation, (generation, sequence)) in self.runtime_pending.clone() {
            if ctx.busy || self.in_flight {
                continue;
            }
            let result = if generation != ctx.session_generation {
                Err(BridgeError::new(
                    "instance_changed",
                    "project changed during run preparation",
                ))
            } else if !(ctx.authorize)("run.start", &[]) {
                denied()
            } else {
                view(ViewIntent::RuntimePoll { sequence })
            };
            // Polling performs no effect. A transient author lock/version race postpones the read,
            // never issues another Start and never rewrites its original preparation identity.
            if matches!(&result,Err(error) if matches!(error.code.as_str(),"busy"|"revision_conflict"))
            {
                continue;
            }
            if !matches!(&result,Ok(v) if v["runtime_pending"]==true) {
                self.runtime_pending.remove(&operation);
                let state = terminal(result);
                let bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                    .map(|b| b.len())
                    .unwrap_or(MAX_RESULT_BYTES);
                self.receipts.insert(
                    operation,
                    Receipt {
                        bytes,
                        generation,
                        state,
                        changed: Instant::now(),
                    },
                );
            }
        }
        if let Some(completion) = self.publication_pending.take() {
            if matches!(completion.result, Finished::ResourceExchange { .. }) {
                self.finish_resource_exchange(completion, &ctx);
            } else {
                self.finish_publication(completion, &ctx);
            }
        }
        while let Ok(completion) = self.rx.try_recv() {
            if matches!(
                completion.result,
                Finished::Publication { .. } | Finished::ResourceExchange { .. }
            ) {
                if matches!(completion.result, Finished::ResourceExchange { .. }) {
                    self.finish_resource_exchange(completion, &ctx);
                } else {
                    self.finish_publication(completion, &ctx);
                }
                continue;
            }
            #[cfg(feature = "memory-authoring-test")]
            if matches!(completion.result, Finished::Reconciled { .. }) {
                self.finish_session_reconciliation(completion);
                continue;
            }
            if matches!(completion.result, Finished::EditorUiReadback { .. }) {
                self.finish_editor_ui_readback(completion, &ctx, view);
                continue;
            }
            if matches!(completion.result, Finished::EditorUi { .. }) {
                self.finish_editor_ui(completion, &ctx, view);
                continue;
            }
            if matches!(completion.result, Finished::PrivateReadback { .. }) {
                self.finish_private_readback(completion, &ctx, view);
                continue;
            }
            self.runtime_preflights.remove(&completion.id);
            self.in_flight = false;
            self.mutating = false;
            self.publication_active = None;
            if let Finished::ImportCleaned { handle, result } = &completion.result {
                self.complete_import_cleanup(handle.clone(), result.clone());
                continue;
            }
            if let Finished::Value(result) = &completion.result {
                self.finish_import_apply(&completion.id, result);
            }
            let state = match completion.result {
                Finished::ResourcePackagePrepared { source, result } => {
                    self.complete_resource_package_import(&completion.id, source, result, &ctx)
                }
                Finished::ResourceExchange { .. } => {
                    unreachable!("exchange has retained completion")
                }
                Finished::Publication { .. } => {
                    unreachable!("publication uses retained original completion")
                }
                #[cfg(feature = "memory-authoring-test")]
                Finished::Reconciled { .. } => {
                    unreachable!("session reconciliation has its original receipt path")
                }
                Finished::EditorUi { .. } | Finished::EditorUiReadback { .. } => unreachable!(),
                Finished::PrivateReadback { .. } => {
                    unreachable!("private reads never replace original receipts")
                }
                Finished::FunctionImportPrepared { source, result } => {
                    self.complete_function_import(&completion.id, source, result, &ctx)
                }
                Finished::FunctionExecution { source, result } => {
                    terminal(result.and_then(|proof| {
                        source.check(&ctx)?;
                        if ctx.busy {
                            return Err(BridgeError::new(
                                "busy",
                                "Host became busy during execution verification",
                            ));
                        }
                        if !(ctx.authorize)(&completion.operation, &[]) {
                            return denied();
                        }
                        proof
                            .recheck(&source.session, ctx.session_generation)
                            .map_err(BridgeError::from)?;
                        view(ViewIntent::VerifiedFunctionPackageExecution { proof })
                    }))
                }
                Finished::FunctionCatalog { source, result } => {
                    terminal(result.and_then(|value| {
                        source.check(&ctx)?;
                        if !(ctx.authorize)("function_package.catalog", &[]) {
                            return denied();
                        }
                        Ok(value)
                    }))
                }
                Finished::ImportPrepared(result) => {
                    self.complete_import(&completion.id, completion.generation, *result, &ctx)
                }
                Finished::ImportCleaned { .. } => {
                    unreachable!("cleanup completions use their dedicated receipt identity")
                }
                Finished::Runtime {
                    source,
                    intent,
                    access,
                    expected_revision,
                    check,
                } => terminal(check.and_then(|_| {
                    source.check_binding(&ctx)?;
                    if matches!(
                        intent,
                        RuntimeIntent::Start { .. }
                            | RuntimeIntent::TestUi { .. }
                            | RuntimeIntent::HeadlessGraphTrial { .. }
                    ) {
                        source.check_state()?;
                    }
                    if completion.generation != ctx.session_generation
                        || access != ctx.runtime_access
                    {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "run or project changed during runtime authorization",
                        ));
                    }
                    if matches!(
                        intent,
                        RuntimeIntent::Start { .. }
                            | RuntimeIntent::TestUi { .. }
                            | RuntimeIntent::HeadlessGraphTrial { .. }
                    ) {
                        ctx.admission.check(OperationClass::AuthorFreeze)?;
                    }
                    if ctx.busy {
                        return Err(BridgeError::new(
                            "busy",
                            "Host has an active author operation",
                        ));
                    }
                    if !(ctx.authorize)(&completion.operation, &[]) {
                        return denied();
                    }
                    let session = ctx
                        .session
                        .as_ref()
                        .ok_or_else(|| BridgeError::new("instance_changed", "project closed"))?;
                    require_runtime_delivery_project(
                        completion.project,
                        session.manifest().project_id,
                    )?;
                    if session
                        .current_explorer_snapshot()
                        .map_err(BridgeError::from)?
                        .generation
                        != expected_revision.value()
                    {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "project changed during runtime authorization",
                        ));
                    }
                    view(ViewIntent::Runtime {
                        operation: completion.id.clone(),
                        control: Box::new(intent),
                    })
                })),
                Finished::ContextValue { source, result } => terminal(result.and_then(|value| {
                    ctx.admission.check(OperationClass::AuthorQuery)?;
                    source
                        .check(&ctx)
                        .map_err(|error| query_source_error("delivery source check", error))?;
                    if !(ctx.authorize)(&completion.operation, &[]) {
                        return denied();
                    }
                    if completion.operation == "project.resource_archive_source" {
                        authorize_archive_delivery(&source, &value)?;
                    }
                    with_host_domain_capabilities(value, &ctx)
                })),
                Finished::Value(result) => terminal(result),
                Finished::Project { source, result } => {
                    let reply = match result {
                        Ok(result) => {
                            #[cfg(feature = "memory-authoring-test")]
                            self.retain_result_read_guard(&completion.id, &source, &result);
                            let reply = result.wire_value();
                            if reply.is_ok()
                                && source.session.document_session().is_some()
                                && let CompletedProjectOutcome::DocumentEdit { command, .. }
                                | CompletedProjectOutcome::Command(command) = &result
                                && matches!(
                                    command.status,
                                    cell_project::ProjectCommandStatus::AcceptedInSession
                                        | cell_project::ProjectCommandStatus::Applied
                                )
                            {
                                self.document_results.insert(
                                    completion.id.clone(),
                                    UnacknowledgedDocumentResult {
                                        source: Arc::downgrade(&source.session),
                                        result: command.clone(),
                                    },
                                );
                            }
                            self.completed_results.push(CompletedProjectResult {
                                project: source.project,
                                session_generation: source.generation,
                                source: source.session.clone(),
                                result,
                            });
                            reply
                        }
                        Err(error) => Err(error),
                    };
                    self.finish_import_apply(&completion.id, &reply);
                    let state = terminal(reply);
                    if !is_acknowledgeable(&state) {
                        self.unresolved_sources
                            .insert(completion.id.clone(), source);
                    }
                    state
                }
                Finished::View {
                    intent,
                    asset,
                    expected_revision,
                    check,
                } => terminal(check.and_then(|_| {
                    if !(ctx.authorize)(&completion.operation, &[]) {
                        return Err(BridgeError::new(
                            "permission_denied",
                            "view delegation changed during authorization",
                        ));
                    }
                    if completion.generation != ctx.session_generation {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "project changed during view authorization",
                        ));
                    }
                    if ctx.busy {
                        return Err(BridgeError::new(
                            "busy",
                            "Host became busy during view authorization",
                        ));
                    }
                    let session = ctx.session.as_ref().ok_or_else(|| {
                        BridgeError::new(
                            "instance_changed",
                            "project closed during view authorization",
                        )
                    })?;
                    // Internal version comparison only. Authorizing data came from the formal port.
                    if session
                        .current_explorer_snapshot()
                        .map_err(BridgeError::from)?
                        .generation
                        != expected_revision.value()
                    {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "project changed during view authorization",
                        ));
                    }
                    if matches!(intent, ViewIntent::PreviewObserve { .. })
                        && observation_asset(&ctx.state) != Some(asset)
                    {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "preview changed during authorization",
                        ));
                    }
                    view(intent)
                })),
                Finished::Prepared {
                    mut source,
                    plan: result,
                    apply_after,
                } => match result {
                    Err(error) => OperationState::Failed { error },
                    Ok(plan) => {
                        if let Err(error) = if ctx.busy {
                            Err(BridgeError::new("busy", "Host became busy during review"))
                        } else {
                            ctx.admission.check(operation_class(&completion.operation))
                        } {
                            OperationState::Failed { error }
                        } else if let Err(error) = source.check(&ctx) {
                            OperationState::Failed { error }
                        } else if !apply_after && self.prepared.len() >= MAX_PREPARED {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "budget_exceeded",
                                    "prepared capacity reached",
                                ),
                            }
                        } else if let Err(error) = plan.authorization_requirements() {
                            OperationState::Failed { error }
                        } else if !plan.authorization_requirements().is_ok_and(|requirements| {
                            (ctx.authorize)(&completion.operation, requirements)
                                && (!apply_after || (ctx.authorize)("command.apply", requirements))
                        }) {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "permission_denied",
                                    "grant excludes affected capabilities or scope",
                                ),
                            }
                        } else if plan.encode_review(&source).is_err() {
                            OperationState::Failed {
                                error: BridgeError::new(
                                    "budget_exceeded",
                                    "complete review exceeds budget",
                                ),
                            }
                        } else if apply_after {
                            plan.retain_original_write(&mut source);
                            let (tx, wake, id, generation, operation) = (
                                self.tx.clone(),
                                self.wake.clone(),
                                completion.id.clone(),
                                completion.generation,
                                completion.operation.clone(),
                            );
                            let session = source.session.clone();
                            let project = completion.project;
                            self.in_flight = true;
                            self.mutating = true;
                            std::thread::spawn(move || {
                                let result =
                                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                        plan.apply(&session)
                                    }))
                                    .unwrap_or_else(|_| {
                                        Err(BridgeError::new(
                                            "unknown",
                                            "provider panicked; do not replay",
                                        ))
                                    });
                                let _ = tx.send(Completion {
                                    id,
                                    project,
                                    generation,
                                    operation,
                                    result: Finished::Project { source, result },
                                });
                                wake();
                            });
                            OperationState::Pending
                        } else {
                            let encoded =
                                plan.encode_review(&source).expect("review budget checked");
                            let review: Value = serde_json::from_slice(&encoded).unwrap();
                            if encoded.len()
                                + self.prepared.values().map(|v| v.bytes).sum::<usize>()
                                > MAX_PREPARED_BYTES
                            {
                                OperationState::Failed {
                                    error: BridgeError::new(
                                        "budget_exceeded",
                                        "complete preparation diff exceeds budget",
                                    ),
                                }
                            } else {
                                let handle = uuid::Uuid::new_v4().to_string();
                                let context = source.context(&self.instance().instance);
                                self.prepared.insert(
                                    handle.clone(),
                                    Prepared {
                                        bytes: encoded.len(),
                                        generation: completion.generation,
                                        operation: completion.operation,
                                        source,
                                        plan,
                                        created: Instant::now(),
                                    },
                                );
                                OperationState::Completed {
                                    result: json!({"prepared":handle,"review":review,"context":context,"expires_in_seconds":300}),
                                }
                            }
                        }
                    }
                },
            };
            let state = match state {
                OperationState::Completed { ref result } if result["runtime_pending"] == true => {
                    if let Some(sequence) = result["sequence"].as_u64() {
                        self.runtime_pending
                            .insert(completion.id.clone(), (completion.generation, sequence));
                        OperationState::Pending
                    } else {
                        OperationState::Failed {
                            error: BridgeError::new(
                                "internal",
                                "Host pending runtime result has no sequence",
                            ),
                        }
                    }
                }
                state => state,
            };
            if let OperationState::Completed { result } = &state
                && let Some(header) = self.private_debug_receipts.get_mut(&completion.id)
                && let Some(stamp) = result.get("private_debug_context")
                && stamp["run"] == json!(header.run)
                && stamp["session_generation"] == json!(header.generation)
            {
                header.host_generation = stamp["host_generation"].as_u64();
            }
            if let Some(receipt) = self.receipts.get_mut(&completion.id) {
                receipt.bytes = serde_json::to_vec(&state).map_or(MAX_RESULT_BYTES, |v| v.len());
                receipt.state = state;
                receipt.changed = Instant::now();
            }
        }
        self.maintain_imports(ctx.session_generation, ctx.busy);
        for _ in 0..8 {
            let Ok(incoming) = self.server.try_recv() else {
                break;
            };
            if let Request::Operation { operation } = &incoming.envelope.request {
                let id = canonical_operation_id(operation);
                if self.private_editor_ui_receipts.contains_key(&id) {
                    self.start_editor_ui_readback(incoming, &ctx);
                    continue;
                }
                if self.private_debug_receipts.contains_key(&id) {
                    self.start_private_readback(incoming, &ctx);
                    continue;
                }
            }
            let result = self.dispatch(incoming.envelope, &ctx, view);
            // Disconnection does not cancel any in-flight task or forget a receipt.
            let _ = incoming.response.send(result);
        }
    }
    fn dispatch(
        &mut self,
        envelope: Envelope,
        ctx: &HostContext<'_>,
        _view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        let request_id = uuid::Uuid::parse_str(&envelope.request_id)
            .map_err(|_| {
                BridgeError::new(
                    "invalid_request",
                    "request_id must be a UUID correlation ID",
                )
            })?
            .to_string();
        envelope.validate()?;
        if envelope.instance != self.instance().instance {
            return Err(BridgeError::new(
                "instance_changed",
                "request belongs to a different editor startup",
            ));
        }
        if matches!(envelope.request, Request::Attach) {
            return Ok(
                json!({"instance":self.instance(),"grant":self.grant,"session_generation":ctx.session_generation,"capabilities":host_capabilities(ctx),"principal":"authenticated_local_user_proxy"}),
            );
        }
        if envelope.grant.as_deref() != Some(&self.grant) {
            return Err(BridgeError::new(
                "authentication_required",
                "attach grant missing or expired",
            ));
        }
        let headless_trial = matches!(&envelope.request, Request::HeadlessGraphTrial { .. })
            || matches!(&envelope.request,Request::Checked {request,..} if matches!(request.as_ref(),Request::HeadlessGraphTrial {..}));
        if headless_trial
            && (self.instance().host_kind != HostKind::HeadlessSession
                || !cfg!(feature = "headless-runtime"))
        {
            return Err(BridgeError::unsupported(
                "graph trial requires the explicit windowless runtime feature and Host",
            ));
        }
        if self.instance().host_kind == HostKind::HeadlessSession
            && !headless_request_supported(&envelope.request)
        {
            return Err(BridgeError::unsupported(
                "this request requires another Host capability",
            ));
        }
        if (requires_author_context(&envelope.request)
            || matches!(envelope.request, Request::Checked { .. }))
            && (self.receipts.contains_key(&request_id)
                || self.tombstones.contains_key(&request_id))
        {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation instead of replaying",
            )
            .with_operation(request_id));
        }
        let mut envelope = envelope;
        if self.closing
            && !matches!(
                envelope.request,
                Request::State
                    | Request::Capabilities
                    | Request::AgentCapabilities
                    | Request::Operation { .. }
                    | Request::OperationAck { .. }
            )
        {
            return Err(BridgeError::new(
                "busy",
                "Host is closing; request was not admitted",
            ));
        }
        let mut checked_source = None;
        let checked_context = if let Request::Checked {
            expected_context,
            request,
        } = envelope.request
        {
            if !accepts_checked_context(&request) {
                return Err(BridgeError::new(
                    "invalid_request",
                    "checked accepts one declared context-bound operation only",
                ));
            }
            if self.closing {
                return Err(BridgeError::new(
                    "busy",
                    "Host is closing; author request was not admitted",
                ));
            }
            #[cfg(feature = "memory-authoring-test")]
            let reconciliation = if let Request::RecoveryReconcile { operation } = request.as_ref()
            {
                Some(self.reconciliation_source(operation, ctx)?)
            } else {
                None
            };
            #[cfg(not(feature = "memory-authoring-test"))]
            let reconciliation: Option<SourceLease> = None;
            let current = if let Some(source) = reconciliation {
                source
            } else {
                let session = ctx
                    .session
                    .clone()
                    .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
                SourceLease::capture(session, ctx.session_generation)?
            };
            if expected_context.host_startup != self.instance().instance
                || expected_context.session_generation != ctx.session_generation
                || expected_context.project != current.project
            {
                return Err(BridgeError::new(
                    "instance_changed",
                    "expected_context belongs to a retired Host/session source",
                ));
            }
            if expected_context != current.context(&self.instance().instance) {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "author state differs from the exact original context",
                ));
            }
            checked_source = Some(current);
            envelope.request = *request;
            Some(expected_context)
        } else {
            None
        };
        if requires_author_context(&envelope.request) && checked_context.is_none() {
            return Err(BridgeError::new(
                "context_required",
                "context-bound operations require checked and the original query context; upgrade the client",
            ));
        }
        if self.editor_ui_lane.is_some()
            && !matches!(
                &envelope.request,
                Request::Operation { .. }
                    | Request::OperationAck { .. }
                    | Request::State
                    | Request::Capabilities
                    | Request::AgentCapabilities
                    | Request::AgentQuery { .. }
                    | Request::Query { .. }
                    | Request::Discover { .. }
                    | Request::Catalog { .. }
                    | Request::Entrypoint { .. }
            )
        {
            return Err(editor_ui_engine::editor_error("busy"));
        }
        match envelope.request {
            Request::EditorUiObserve {
                context,
                expected_generation,
            } => self.start_editor_ui(
                super::editor_ui_protocol::EditorUiHostIntent::Observe {
                    context,
                    expected_generation,
                },
                request_id,
                ctx,
            ),
            Request::EditorUiPerform {
                context,
                expected_generation,
                target,
                action,
            } => self.start_editor_ui(
                super::editor_ui_protocol::EditorUiHostIntent::Perform {
                    context,
                    expected_generation,
                    target,
                    action,
                },
                request_id,
                ctx,
            ),
            Request::EditorUiSelectNode { context, target } => self.start_editor_ui(
                super::editor_ui_protocol::EditorUiHostIntent::SelectNode { context, target },
                request_id,
                ctx,
            ),
            Request::Attach | Request::Checked { .. } => unreachable!(),
            Request::Breakpoints { intent } => {
                self.dispatch_breakpoints(intent, request_id, ctx, _view)
            }
            Request::HeadlessGraphTrial { selection } => self.start_runtime_with_source(
                RuntimeIntent::HeadlessGraphTrial { selection },
                request_id,
                ctx,
                checked_source,
            ),
            Request::Runtime { intent } => match checked_source {
                Some(source) => {
                    self.start_runtime_with_source(intent, request_id, ctx, Some(source))
                }
                None => self.start_runtime(intent, request_id, ctx),
            },
            Request::FunctionPackagePrepare {
                path,
                destination,
                resource_path,
                display_name,
                expected_revision,
            } => self.start_function_import_with_source(
                path,
                destination,
                resource_path,
                display_name,
                expected_revision,
                request_id,
                ctx,
                checked_source.expect("checked import source"),
            ),
            Request::FunctionPackageCancel { prepared } => self.cancel_import_for_operation(
                prepared,
                request_id,
                ctx,
                "resource.function_package.cancel",
                "resource.function_package.prepare",
            ),
            Request::FunctionPackageExecution { intent } => {
                self.start_function_execution(intent, request_id, ctx)
            }
            Request::FunctionPackageCatalog {
                project,
                expected_revision,
            } => self.start_function_catalog(project, expected_revision, request_id, ctx),
            Request::Import3dPrepare {
                path,
                destination,
                label,
                expected_revision,
            } => self.start_import_with_source(
                path,
                destination,
                label,
                expected_revision,
                request_id,
                ctx,
                checked_source.expect("checked import source"),
            ),
            Request::Import3dCancel { prepared } => self.cancel_import(prepared, request_id, ctx),
            Request::ResourcePackagePrepare {
                path,
                destination,
                expected_revision,
            } => self.start_resource_package_import(
                path,
                destination,
                expected_revision,
                request_id,
                ctx,
                checked_source.expect("checked resource package source"),
            ),
            Request::ResourcePackageCancel { prepared } => self.cancel_import_for_operation(
                prepared,
                request_id,
                ctx,
                "resource.package.cancel",
                "resource.package.prepare",
            ),
            Request::Project { intent } => self.start_lifecycle(intent, request_id, ctx, _view),
            Request::SessionClose { expected_revision } => {
                self.start_session_close(request_id, expected_revision, ctx, _view)
            }
            Request::State => Ok(ctx.state.clone()),
            Request::Capabilities => {
                let mut capabilities = host_capabilities(ctx);
                capabilities["import_staging"] = json!({"jobs":self.imports.len(),"reserved_output_bytes":self.imports.values().map(|lease|lease.budget).sum::<u64>(),"unresolved":self.imports.values().filter(|lease|matches!(lease.status,import_engine::ImportStatus::Unknown|import_engine::ImportStatus::CleanupFailed)).count()});
                capabilities["schemas"] = super::schema::bundle();
                // 离线 schema 仍列可识别类型；当前可执行 prepare 集合来自原 Core。
                capabilities["schemas"]["supported_prepare_commands"] =
                    capabilities["supported_prepare_commands"].clone();
                Ok(capabilities)
            }
            Request::AgentCapabilities => {
                let mut value =
                    super::agent_discovery::compact_capabilities(host_capabilities(ctx));
                value["host_kind"] = json!(self.instance().host_kind);
                value["host_startup"] = json!(self.instance().instance);
                value["session_generation"] = json!(ctx.session_generation);
                let headless = self.instance().host_kind == HostKind::HeadlessSession;
                value["run_observation"] = json!({"supported":!headless || ctx.state["headless_runtime"].is_object(),"output_window_schema":"cell.run_output_window","output_window_version":1,"frozen_source":true,"diagnostics_total":true,"typed_library_codes":true,"post_stop_observe_supported":headless,"clock":"original Host schedule; reads add no normal simulation turn","authorization":"current full frozen closure, every read"});
                Ok(value)
            }
            #[cfg(feature = "memory-authoring-test")]
            Request::SessionResult { query } => self.query_original_result(&query, ctx),
            Request::OperationAck { operation } => {
                self.acknowledge(&canonical_operation_id(&operation), ctx.session_generation)
            }
            Request::CancelPrepared { prepared } => self.cancel_prepared(&prepared, ctx),
            Request::Operation { operation } => {
                let operation = canonical_operation_id(&operation);
                if self.private_editor_ui_receipts.contains_key(&operation) {
                    return Err(BridgeError::new("busy","editor UI readback requires asynchronous authorization; use the live transport").with_operation(operation));
                }
                if self.private_debug_receipts.contains_key(&operation) {
                    return Err(BridgeError::new("busy","private receipt retrieval requires asynchronous authorization; use the live transport").with_operation(operation));
                }
                #[cfg(feature = "memory-authoring-test")]
                self.authorize_cached_result(&operation, ctx)?;
                Ok(match self.receipts.get(&operation) {
                    Some(receipt) if receipt.generation == ctx.session_generation => {
                        self.authorize_cached_archive_read(&operation, receipt, ctx)?;
                        json!({"operation":operation,"session_generation":receipt.generation,"receipt":receipt.state,"runtime_preparation":self.runtime_pending.get(&operation).map(|(_,sequence)|json!({"sequence":sequence}))})
                    }
                    Some(_) => {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "receipt belongs to a retired project grant; do not replay",
                        ));
                    }
                    None => match self.tombstones.get(&operation) {
                        Some(tomb) if tomb.generation == ctx.session_generation => {
                            json!({"operation":operation,"session_generation":tomb.generation,"receipt":if tomb.acknowledged { OperationState::Acknowledged{summary:tomb.summary.clone()} } else { OperationState::PayloadExpired{summary:tomb.summary.clone()} },"retry_safe":false})
                        }
                        Some(_) => {
                            return Err(BridgeError::new(
                                "instance_changed",
                                "receipt belongs to a retired project grant; do not replay",
                            ));
                        }
                        None => {
                            json!({"operation":operation,"receipt":OperationState::Unknown,"retry_safe":false})
                        }
                    },
                })
            }
            Request::View { intent } => {
                if matches!(
                    intent,
                    ViewIntent::SessionClose
                        | ViewIntent::EditorUi { .. }
                        | ViewIntent::EditorUiPoll { .. }
                        | ViewIntent::EditorUiRetire { .. }
                        | ViewIntent::EditorUiReadback { .. }
                        | ViewIntent::VerifiedFunctionPackageExecution { .. }
                        | ViewIntent::PreviewObserve { .. }
                        | ViewIntent::Breakpoints { .. }
                        | ViewIntent::PreviewPerform { .. }
                        | ViewIntent::Runtime { .. }
                        | ViewIntent::RuntimePoll { .. }
                        | ViewIntent::Project { .. }
                        | ViewIntent::ProjectPoll { .. }
                ) {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "use the declared preview protocol method",
                    ));
                }
                self.start_view(intent, "editor.view_intent", request_id, ctx)
            }
            Request::PreviewObserve {
                expected_generation,
            } => self.start_view(
                ViewIntent::PreviewObserve {
                    expected_generation,
                },
                "preview.observe",
                request_id,
                ctx,
            ),
            Request::PreviewPerform {
                asset,
                expected_generation,
                target,
                action,
            } => {
                action.validate()?;
                self.start_view(
                    ViewIntent::PreviewPerform {
                        asset,
                        expected_generation,
                        target,
                        action,
                    },
                    "preview.perform",
                    request_id,
                    ctx,
                )
            }
            request => self.start_project(request, request_id, ctx, checked_context),
        }
    }
    /// 仅原归档query的完整Completed body在GET时重验当前授权；拒绝不改原事实。
    fn authorize_cached_archive_read(
        &self,
        operation: &str,
        receipt: &Receipt,
        ctx: &HostContext<'_>,
    ) -> Result<(), BridgeError> {
        let Some(project) = self.archive_query_receipts.get(operation).copied() else {
            return Ok(());
        };
        let OperationState::Completed { result } = &receipt.state else {
            return Ok(());
        };
        if !(ctx.authorize)("project.resource_archive_source", &[]) {
            return denied().map(|_| ());
        }
        let session = ctx.session.as_ref().ok_or_else(|| {
            BridgeError::new(
                "instance_changed",
                "archive receipt project is no longer bound",
            )
        })?;
        if session.manifest().project_id != project {
            return Err(BridgeError::new(
                "instance_changed",
                "archive receipt belongs to another project",
            ));
        }
        // 不要求原snapshot cursor/PR等于当前作者；旧body保持原来源，权限以当前Session核验。
        let current_revision = session
            .current_project_revision()
            .map_err(BridgeError::from)?;
        let assets = archive_delivery_assets(result)?;
        session
            .authorize_resource_archive_asset_views(project, &assets, current_revision)
            .map_err(BridgeError::from)
    }
    fn acknowledge(&mut self, operation: &str, generation: u64) -> Reply {
        if let Some(tomb) = self.tombstones.get_mut(operation) {
            if tomb.generation != generation {
                return Err(BridgeError::new(
                    "instance_changed",
                    "operation belongs to a retired project grant",
                ));
            }
            tomb.acknowledged = true;
            self.deliver_document_acknowledgement(operation);
            return Ok(
                json!({"operation":operation,"acknowledged":true,"session_generation":generation}),
            );
        }
        let Some(receipt) = self.receipts.get(operation) else {
            return Err(BridgeError::new(
                "unknown",
                "operation expired or was not observed; acknowledgement cannot authorize a retry",
            ));
        };
        if receipt.generation != generation {
            return Err(BridgeError::new(
                "instance_changed",
                "operation belongs to a retired project grant",
            ));
        }
        if !is_acknowledgeable(&receipt.state) {
            return Err(BridgeError::new(
                "not_terminal",
                "pending or uncertain outcomes cannot be acknowledged",
            ));
        }
        // Admission reserves this capacity before the task starts; acknowledgement cannot
        // deadlock behind a full tombstone budget and does not produce a new receipt.
        let receipt = self
            .receipts
            .remove(operation)
            .expect("checked original receipt");
        self.deliver_document_acknowledgement(operation);
        self.archive_query_receipts.remove(operation);
        self.private_debug_receipts.remove(operation);
        self.private_editor_ui_receipts.remove(operation);
        let summary = terminal_summary(&receipt.state);
        self.tombstones.insert(
            operation.to_owned(),
            Tombstone {
                generation,
                acknowledged: true,
                #[cfg(test)]
                terminal_at: receipt.changed,
                summary,
            },
        );
        Ok(json!({"operation":operation,"acknowledged":true,"session_generation":generation}))
    }
    /// Release only a still-owned ordinary candidate. Binding checks deliberately do
    /// not require its old author cursor or published revision to remain current.
    fn cancel_prepared(&mut self, handle: &str, ctx: &HostContext<'_>) -> Reply {
        if handle.is_empty() || handle.len() > 128 {
            return Err(BridgeError::new(
                "invalid_request",
                "opaque prepared handle must contain 1..=128 bytes",
            ));
        }
        if !(ctx.authorize)("command.cancel", &[]) {
            return denied();
        }
        let candidate = self.prepared.get(handle).ok_or_else(|| {
            BridgeError::new("unknown", "prepared handle expired, consumed or belongs to another startup; cancellation does not undo an applied command")
        })?;
        if candidate.created.elapsed() >= Duration::from_secs(300) {
            return Err(BridgeError::new(
                "unknown",
                "prepared handle expired; no cancellation was accepted",
            ));
        }
        if candidate.generation != ctx.session_generation {
            return Err(BridgeError::new(
                "instance_changed",
                "prepared handle belongs to a retired project",
            ));
        }
        candidate.source.check_binding(ctx)?;
        let ordinary_operation = matches!(
            candidate.operation.as_str(),
            "command.prepare.semantic"
                | "command.prepare.extract"
                | "command.prepare.create"
                | "command.prepare.rename"
                | "command.prepare.delete"
                | "command.prepare.restore"
                | "command.prepare.move"
                | "command.prepare.duplicate"
                | "command.prepare.set_entrypoint"
                | "command.prepare.settings"
        );
        let ordinary_plan = match &candidate.plan {
            PreparedPlan::Durable(_) | PreparedPlan::Document { .. } => true,
            #[cfg(feature = "memory-authoring-test")]
            PreparedPlan::Author(_) => true,
            _ => false,
        };
        if !ordinary_operation || !ordinary_plan || self.imports.contains_key(handle) {
            return Err(BridgeError::new(
                "invalid_target",
                "command.cancel only releases ordinary unconsumed command.prepare author candidates; use the original source-specific cancellation",
            ));
        }
        let requirements = candidate.plan.authorization_requirements()?;
        if !(ctx.authorize)("command.cancel", requirements)
            || !(ctx.authorize)(&candidate.operation, requirements)
        {
            return denied();
        }
        self.prepared.remove(handle);
        Ok(json!({"prepared":handle,"cancelled":true,"author_history_changed":false}))
    }

    fn start_view(
        &mut self,
        intent: ViewIntent,
        operation: &str,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        if self.receipts.contains_key(&request_id) || self.tombstones.contains_key(&request_id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation instead of replaying",
            )
            .with_operation(request_id));
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new(
                "busy",
                "Host has an active project operation",
            ));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
        let asset = match &intent {
            ViewIntent::SessionClose
            | ViewIntent::EditorUi { .. }
            | ViewIntent::EditorUiPoll { .. }
            | ViewIntent::EditorUiRetire { .. }
            | ViewIntent::EditorUiReadback { .. }
            | ViewIntent::VerifiedFunctionPackageExecution { .. }
            | ViewIntent::Breakpoints { .. }
            | ViewIntent::Runtime { .. }
            | ViewIntent::RuntimePoll { .. }
            | ViewIntent::Project { .. }
            | ViewIntent::ProjectPoll { .. } => {
                return Err(BridgeError::new("invalid_request", "use runtime protocol"));
            }
            ViewIntent::ActivateDocument { asset }
            | ViewIntent::SetMode { asset, .. }
            | ViewIntent::Fit { asset }
            | ViewIntent::SetZoom { asset, .. }
            | ViewIntent::PreviewPerform { asset, .. } => *asset,
            ViewIntent::PreviewObserve { .. } => observation_asset(&ctx.state)
                .ok_or_else(|| BridgeError::new("not_found", "no active document to observe"))?,
        };
        let project = session.manifest().project_id;
        let revision = cell_project::ProjectRevision::new(
            session
                .current_explorer_snapshot()
                .map_err(BridgeError::from)?
                .generation,
        );
        let generation = ctx.session_generation;
        self.receipts.insert(
            request_id.clone(),
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = false;
        let (tx, wake, id, operation) = (
            self.tx.clone(),
            self.wake.clone(),
            request_id.clone(),
            operation.to_owned(),
        );
        std::thread::spawn(move || {
            let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Retry only this immutable authorization read at its original
                // revision. The original operation stays pending; dispatching
                // the View intent still happens once after final Host checks.
                let context = cell_storage::OperationContext::default()
                    .with_priority(cell_storage::OperationPriority::High);
                pollster::block_on(crate::run_input::read_with_backoff(&context, || {
                    session.read_asset_metadata(project, asset, revision)
                }))
                .map(|_| ())
                .map_err(Into::into)
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "internal",
                    "view authorization provider panicked",
                ))
            });
            let _ = tx.send(Completion {
                id,
                project,
                generation,
                operation,
                result: Finished::View {
                    intent,
                    asset,
                    expected_revision: revision,
                    check,
                },
            });
            wake();
        });
        Ok(
            json!({"operation":request_id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
    fn start_project(
        &mut self,
        request: Request,
        request_id: String,
        ctx: &HostContext<'_>,
        expected_context: Option<AuthorContext>,
    ) -> Reply {
        if requires_author_context(&request) && expected_context.is_none() {
            return Err(BridgeError::new(
                "context_required",
                "author request is missing its original query context",
            ));
        }
        if self.receipts.contains_key(&request_id) || self.tombstones.contains_key(&request_id) {
            return Err(BridgeError::new(
                "already_submitted",
                "request ID exists; query original operation instead of replaying",
            )
            .with_operation(request_id));
        }
        if self.in_flight || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new(
                "busy",
                "host has an active project operation",
            ));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full; startup facts remain reserved after body retirement",
            ));
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no open project"))?;
        let (operation, mutating) = match &request {
            Request::ValidateSaved { .. } => ("publication.validate_saved", false),
            Request::PublishSaved { .. } => ("publication.publish_saved", false),
            Request::ProjectSettings { .. } | Request::ProjectSettingsSource { .. } => {
                ("project.settings", false)
            }
            Request::ProjectFoldersSource { .. } => ("project.folders_source", false),
            Request::ProjectAssetPathsSource { .. } => ("project.asset_paths_source", false),
            Request::ProjectResourceArchiveSource { .. } => {
                ("project.resource_archive_source", false)
            }
            Request::ResourcePackageExport { .. } => ("resource.package.export", false),
            Request::Catalog { .. } => ("project.catalog", false),
            Request::SessionStatus => ("session.status", false),
            Request::RecoveryCandidates => ("recovery.candidates", false),
            Request::SaveSettings { .. } => ("project.save_settings", true),
            Request::DiscardAll { .. } => ("session.discard", true),
            Request::RecoveryRestore { .. } => ("recovery.restore", true),
            Request::RecoveryReconcile { .. } => ("recovery.reconcile", true),
            Request::Query { .. } => ("document.query", false),
            Request::AgentQuery { .. } => ("document.query", false),
            Request::Discover { .. } => ("capabilities.discover", false),
            Request::Entrypoint { .. } => ("project.entrypoint", false),
            Request::Prepare { command, .. } => (command_operation(command), false),
            Request::Apply { .. } => ("command.apply", true),
            Request::SaveAll { .. } => ("project.save_all", true),
            Request::SaveDocument { .. } => ("document.save", true),
            Request::History { redo, .. } => (
                if *redo {
                    "history.redo"
                } else {
                    "history.undo"
                },
                true,
            ),
            _ => return Err(BridgeError::unsupported("request has no project handler")),
        };
        if ctx.busy && operation_class(operation) != OperationClass::AuthorQuery {
            return Err(BridgeError::new(
                "busy",
                "Host has an active local project operation",
            ));
        }
        // Apply inherits the reviewed plan's category; a save/history plan must not
        // accidentally require the unrelated AuthorWrite gate as well.
        if !matches!(request, Request::Apply { .. }) {
            ctx.admission.check(operation_class(operation))?;
        }
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        if let Request::ResourcePackageExport {
            selection, output, ..
        } = &request
        {
            output
                .validate()
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
            if selection.is_empty() || selection.len() > 2048 {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "resource export selection requires 1..2048 original entries",
                ));
            }
        }
        if let Request::PublishSaved { output, .. } = &request {
            output
                .validate()
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
        }
        let prepared = if let Request::Apply { prepared } = &request {
            let plan = self.prepared.get(prepared).ok_or_else(|| {
                BridgeError::new(
                    "unknown",
                    "prepared handle expired, consumed or belongs to another startup",
                )
            })?;
            if plan.created.elapsed() >= Duration::from_secs(300) {
                return Err(BridgeError::new(
                    "unknown",
                    "prepared handle expired; review a new request",
                ));
            }
            if plan.generation != ctx.session_generation {
                return Err(BridgeError::new(
                    "instance_changed",
                    "prepared handle belongs to a retired project",
                ));
            }
            ctx.admission.check(operation_class(&plan.operation))?;
            plan.source.check(ctx)?;
            if expected_context
                .as_ref()
                .is_some_and(|expected| *expected != plan.source.context(&self.instance().instance))
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "apply context differs from the reviewed plan",
                ));
            }
            plan.plan.authorization_requirements()?;
            if !plan
                .plan
                .authorization_requirements()
                .is_ok_and(|requirements| {
                    (ctx.authorize)(&plan.operation, requirements)
                        && (ctx.authorize)("command.apply", requirements)
                })
            {
                return denied();
            }
            self.mark_import_apply(prepared, &request_id);
            let mut retained = self.prepared.remove(prepared).unwrap();
            retained.plan.retain_original_write(&mut retained.source);
            Some(retained)
        } else {
            None
        };
        if let Request::Prepare { command, label, .. } = &request {
            validate_command(command)?;
            if label.len() > 1024 {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "command label exceeds 1024 bytes",
                ));
            }
        }
        let id = request_id;
        let generation = ctx.session_generation;
        let project = session.manifest().project_id;
        #[cfg(feature = "memory-authoring-test")]
        let reconcile_source = if let Request::RecoveryReconcile { operation } = &request {
            Some(self.reconciliation_source(operation, ctx)?)
        } else {
            None
        };
        #[cfg(not(feature = "memory-authoring-test"))]
        let reconcile_source: Option<SourceLease> = None;
        let mut source = if let Some(source) = reconcile_source {
            Some(source)
        } else if let Some(prepared) = &prepared {
            Some(prepared.source.clone())
        } else {
            Some(SourceLease::capture(session.clone(), generation)?)
        };
        #[cfg(feature = "memory-authoring-test")]
        session_engine::retain_new_request(source.as_mut().expect("captured source"), &request)?;
        #[cfg(feature = "memory-authoring-test")]
        session_engine::authorize_lifecycle_request(
            source.as_ref().expect("captured source"),
            &request,
            ctx,
        )?;
        if let Some(expected) = expected_context {
            if source
                .as_ref()
                .expect("write source")
                .context(&self.instance().instance)
                != expected
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "author source changed before preparation admission",
                ));
            }
        }
        let publication_context = matches!(
            request,
            Request::ValidateSaved { .. }
                | Request::PublishSaved { .. }
                | Request::ResourcePackageExport { .. }
        )
        .then(cell_storage::OperationContext::default);
        if let Some(context) = &publication_context {
            self.publication_active =
                Some((source.clone().expect("publication source"), context.clone()));
        }
        let query_context = (!requires_author_context(&request)).then(|| {
            source
                .as_ref()
                .expect("source captured")
                .context(&self.instance().instance)
        });
        if matches!(&request, Request::ProjectResourceArchiveSource { .. }) {
            // 复用原operation准入：上方已保留MAX_OPERATIONS/MAX_TOMBSTONES/body额度。
            self.archive_query_receipts.insert(id.clone(), project);
        }
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = mutating;
        let (tx, wake, completion_id) = (self.tx.clone(), self.wake.clone(), id.clone());
        let operation = operation.to_owned();
        let query_read_context = cell_storage::OperationContext::default();
        let query_read_deadline = Instant::now() + Duration::from_secs(30);
        std::thread::spawn(move || {
            // Future is constructed and driven on this worker; the GUI never blocks on I/O.
            // Catching a provider panic preserves Unknown instead of encouraging a replay.
            let completed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if query_context.is_some() {
                    if let Err(error) = source
                        .as_ref()
                        .expect("query source")
                        .check_state_on_worker(&query_read_context, query_read_deadline)
                    {
                        return Finished::ContextValue {
                            source: source.clone().unwrap(),
                            result: Err(query_source_error("before read", error)),
                        };
                    }
                }
                let finished = match request {
                    Request::ResourcePackageExport {
                        selection,
                        source: policy,
                        expected_revision,
                        output,
                    } => resource_package_engine::build_exchange(
                        source.clone().expect("exchange source"),
                        selection,
                        policy,
                        expected_revision,
                        output,
                        publication_context.expect("exchange context"),
                    ),
                    Request::ValidateSaved {
                        profile,
                        expected_revision,
                    } => publication_engine::build(
                        source.clone().expect("publication source"),
                        profile,
                        expected_revision,
                        None,
                        publication_context.expect("publication context"),
                    ),
                    Request::PublishSaved {
                        profile,
                        expected_revision,
                        output,
                    } => publication_engine::build(
                        source.clone().expect("publication source"),
                        profile,
                        expected_revision,
                        Some(output),
                        publication_context.expect("publication context"),
                    ),
                    request => run(session, request, prepared, source.clone()),
                };
                if let (Some(context), Finished::Value(result)) = (&query_context, &finished) {
                    let result = result.clone().and_then(|mut value| {
                        source
                            .as_ref()
                            .expect("query source")
                            .check_state_on_worker(&query_read_context, query_read_deadline)
                            .map_err(|error| query_source_error("after read", error))?;
                        value
                            .as_object_mut()
                            .ok_or_else(|| {
                                BridgeError::new("internal", "author query must return an object")
                            })?
                            .insert(
                                "context".into(),
                                serde_json::to_value(context).expect("context JSON"),
                            );
                        Ok(value)
                    });
                    Finished::ContextValue {
                        source: source.clone().unwrap(),
                        result,
                    }
                } else {
                    finished
                }
            }));
            let result = completed.unwrap_or_else(|_| {
                let error =
                    BridgeError::new("unknown", "provider panicked; do not replay the operation");
                if mutating {
                    Finished::Project {
                        source: source.expect("writes retain original source"),
                        result: Err(error),
                    }
                } else {
                    Finished::Value(Err(error))
                }
            });
            let _ = tx.send(Completion {
                id: completion_id,
                project,
                generation,
                operation,
                result,
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
}
fn query_source_error(stage: &str, mut error: BridgeError) -> BridgeError {
    error.message = format!("author query {stage}: {}", error.message);
    error
}
fn canonical_operation_id(value: &str) -> String {
    uuid::Uuid::parse_str(value)
        .map(|id| id.to_string())
        .unwrap_or_else(|_| value.to_owned())
}
fn is_uncertain_code(code: &str) -> bool {
    matches!(
        code,
        "unknown" | "recovery_required" | "faulted_session" | "storage_unavailable" | "transport"
    )
}
fn is_acknowledgeable(state: &OperationState) -> bool {
    match state {
        OperationState::Completed { result } => {
            // A resolved future can still report an indeterminate durable write through
            // ProjectCommandResult::Rejected diagnostics. Completion alone is not certainty.
            let result = result
                .get("command")
                .filter(|command| command.is_object())
                .unwrap_or(result);
            !result
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(is_uncertain_code)
                && !result
                    .get("diagnostics")
                    .and_then(Value::as_array)
                    .is_some_and(|items| {
                        items.iter().any(|item| {
                            item.get("code")
                                .and_then(Value::as_str)
                                .is_some_and(is_uncertain_code)
                        })
                    })
        }
        OperationState::Failed { error } => !is_uncertain_code(&error.code),
        OperationState::Pending
        | OperationState::Unknown
        | OperationState::Acknowledged { .. }
        | OperationState::PayloadExpired { .. } => false,
    }
}
fn terminal_summary(state: &OperationState) -> Value {
    match state {
        OperationState::Completed { result } => {
            let mut summary = json!({"state":"completed"});
            let omitted = result["result_body_omitted"] == true
                || result["command"]["result_body_omitted"] == true;
            if omitted {
                summary["result_body_omitted"] = json!(true);
                summary["complete_diff"] = json!(false);
                summary["retry_safe"] = json!(false);
                summary["wire_error"] = json!("result_body_unavailable");
            }
            if let Some(cursor) = result.get("saved_through").filter(|value| {
                serde_json::from_value::<cell_project::ProjectEditCursor>((*value).clone()).is_ok()
            }) {
                summary["saved_through"] = cursor.clone();
            }
            let result = result
                .get("command")
                .filter(|command| command.is_object())
                .unwrap_or(result);
            // Only bounded scalar command metadata, never query bodies, secrets or prepared handles.
            for key in ["command_id", "status", "revision", "published_revision"] {
                if let Some(value) = result
                    .get(key)
                    .filter(|v| v.is_u64() || v.as_str().is_some_and(|s| s.len() <= 128))
                {
                    summary[key] = value.clone();
                }
            }
            for key in ["from", "to"] {
                if let Some(value) = result.get(key).filter(|value| {
                    serde_json::from_value::<cell_project::ProjectEditCursor>((*value).clone())
                        .is_ok()
                }) {
                    summary[key] = value.clone();
                }
            }
            if let Some(command) = result
                .get("review")
                .and_then(|v| v.get("command_id"))
                .and_then(Value::as_str)
                .filter(|s| s.len() <= 128)
            {
                summary["command_id"] = json!(command);
            }
            if encode_bounded(&summary, MAX_TOMBSTONE_SUMMARY_BYTES - 192).is_err() {
                if omitted {
                    json!({"state":"completed","result_body_omitted":true,"complete_diff":false,"retry_safe":false,"wire_error":"result_body_unavailable"})
                } else {
                    json!({"state":"completed"})
                }
            } else {
                summary
            }
        }
        OperationState::Failed { error } => {
            json!({"state":"failed","code":error.code.chars().take(64).filter(|ch|ch.is_ascii_alphanumeric()||*ch=='_').collect::<String>()})
        }
        _ => unreachable!("summary only for definite terminal states"),
    }
}
fn observation_asset(state: &Value) -> Option<db::AssetId> {
    serde_json::from_value(state.get("active_view")?.get("asset")?.clone()).ok()
}
fn host_capabilities(ctx: &HostContext<'_>) -> Value {
    let mut capabilities = capabilities();
    let effective = ctx.session.as_ref().map_or_else(
        || json!({"availability":"no_project","normal_project_ready":false}),
        |session| {
            SourceLease::capture(session.clone(), ctx.session_generation)
                .and_then(|source| query_effective_capabilities(&source, None))
                .map(|core| {
                    super::agent_discovery::effective_capabilities(core, |operation| {
                        (ctx.authorize)(operation, &[])
                    })
                })
                .unwrap_or_else(|error| {
                    json!({
                        "availability":"unavailable",
                        "normal_project_ready":false,
                        "error":error,
                        "static_protocol_is_not_support":true,
                    })
                })
        },
    );
    capabilities["supported_prepare_commands"] = json!(
        super::agent_discovery::supported_prepare_commands(&effective)
    );
    capabilities["normal_project_ready"] = effective["normal_project_ready"].clone();
    capabilities["effective_authoring"] = effective;
    capabilities["authoring_admission"] = json!({
        "author_write":format!("{:?}",ctx.admission.author_write),
        "save_history":format!("{:?}",ctx.admission.save_history),
        "observation_only":true,
    });
    #[cfg(all(feature = "headless-runtime", feature = "memory-authoring-test"))]
    if ctx.state["host_kind"] == "headless_session" {
        capabilities["headless_runtime"] = crate::headless::HeadlessHost::runtime_capabilities();
    }
    capabilities["strict_author_context"] = json!(true);
    capabilities["checked_request_method"] = json!("checked");
    capabilities["optional_checked_runtime"] = json!(["run.start", "run.test_ui"]);
    capabilities["author_context_fields"] = json!([
        "host_startup",
        "session_generation",
        "project",
        "published_revision",
        "author_cursor"
    ]);
    capabilities["operation_grants"] = json!(
        super::lifecycle_protocol::inputs()
            .into_iter()
            .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            .chain(
                super::breakpoint_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                super::schema::runtime_inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                super::editor_ui_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                super::import_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .collect::<std::collections::BTreeMap<_, _>>()
    );
    let write_granted = (ctx.authorize)("command.apply", &[]);
    let has_supported_authoring = capabilities["effective_authoring"]["commands"]
        .as_array()
        .is_some_and(|commands| commands.iter().any(|command| command["supported"] == true));
    capabilities["write_granted"] = json!(write_granted);
    capabilities["write_enabled"] = json!(write_granted && has_supported_authoring);
    capabilities["write_enabled_semantics"] = json!(
        "at least one current Core producer is supported; not normal-project readiness or parameter admission"
    );
    capabilities["operation_grants"]["command.cancel"] =
        json!((ctx.authorize)("command.cancel", &[]));
    capabilities["operation_grants"]["project.folders_source"] =
        json!((ctx.authorize)("project.folders_source", &[]));
    capabilities["operation_grants"]["project.resource_archive_source"] =
        json!((ctx.authorize)("project.resource_archive_source", &[]));
    capabilities["operation_grants"]["project.asset_paths_source"] =
        json!((ctx.authorize)("project.asset_paths_source", &[]));
    capabilities["prepared_cancellation"] = json!({
        "operation":"command.cancel",
        "ordinary_author_candidates_only":true,
        "requires_current_author_cursor":false,
        "applied_commands_undo":false,
        "original_prepare_receipt_retained":true,
    });
    capabilities["saved_publication"] = json!({
        "validate": (ctx.authorize)("publication.validate_saved", &[]),
        "publish": (ctx.authorize)("publication.publish_saved", &[]),
        "checked_context_required": true,
        "source": "saved_published",
        "profiles": ["native.raster", "web.raster"],
        "output_bytes_in_wire": false,
        "output_default": "no_clobber",
    });
    capabilities["session_lifecycle"] = json!({
        "status": (ctx.authorize)("session.status", &[]),
        "save_settings": (ctx.authorize)("project.save_settings", &[])
            && capabilities["effective_authoring"]["commands"].as_array().is_some_and(|commands|
                commands.iter().any(|command| command["tag"] == "save_settings" && command["supported"] == true)),
        "discard_all": (ctx.authorize)("session.discard", &[]),
        "recovery_candidates": (ctx.authorize)("recovery.candidates", &[]),
        "recovery_restore": (ctx.authorize)("recovery.restore", &[]),
        "recovery_reconcile_original": (ctx.authorize)("recovery.reconcile", &[]),
        "close": ctx.state["host_kind"] == "headless_session" && (ctx.authorize)("session.close", &[]),
        "reconciliation_uses_original_context": true,
    });
    capabilities
}

/// 原完整查询结果交付前再核当前known-owner权限；绝不将删去未授权行的集合宣称完整。
fn archive_delivery_assets(value: &Value) -> Result<Vec<db::AssetId>, BridgeError> {
    let invalid = || BridgeError::new("internal", "invalid complete resource archive result");
    let entries = value["entries"].as_array().ok_or_else(invalid)?;
    let mut assets = std::collections::BTreeSet::new();
    for entry in entries {
        for row in entry["assets"].as_array().ok_or_else(invalid)? {
            let asset = serde_json::from_value::<db::AssetId>(row["asset"].clone())
                .map_err(|_| invalid())?;
            if assets.len() >= 2048 && !assets.contains(&asset) {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "archive delivery owner bound",
                ));
            }
            assets.insert(asset);
        }
    }
    Ok(assets.into_iter().collect())
}

fn authorize_archive_delivery(source: &SourceLease, value: &Value) -> Result<(), BridgeError> {
    let assets = archive_delivery_assets(value)?;
    source
        .session
        .authorize_resource_archive_asset_views(source.project, &assets, source.published_revision)
        .map_err(BridgeError::from)
}

fn query_effective_capabilities(
    source: &SourceLease,
    asset: Option<db::AssetId>,
) -> Result<cell_project::ProjectEffectiveCapabilities, BridgeError> {
    source.check_state()?;
    let expected_cursor = source.author_cursor.ok_or_else(|| {
        BridgeError::unsupported("effective authoring capabilities require an author cursor")
    })?;
    let result = pollster::block_on(source.session.query_effective_capabilities(
        cell_project::ProjectEffectiveCapabilitiesQuery {
            project: source.project,
            expected_revision: source.published_revision,
            expected_cursor,
            asset,
            create_kinds: Vec::new(),
        },
    ))
    .map_err(BridgeError::from)?;
    source.check_state()?;
    if result.project != source.project
        || result.revision != source.published_revision
        || result.cursor != expected_cursor
        || result.asset != asset
    {
        return Err(BridgeError::new(
            "instance_changed",
            "provider returned foreign effective authoring capabilities",
        ));
    }
    Ok(result)
}

fn with_core_domain_capabilities(
    mut value: Value,
    source: &SourceLease,
    asset: db::AssetId,
) -> Value {
    // worker只取得Core快照；交付点持有当前Host grant，统一投影后才公开支持状态。
    value["core_effective_authoring"] = match query_effective_capabilities(source, Some(asset)) {
        Ok(core) => json!({"availability":"available","capabilities":core}),
        Err(error) => json!({
            "availability":"unavailable",
            "normal_project_ready":false,
            "error":error,
            "static_schema_is_not_support":true,
        }),
    };
    value
}

fn with_host_domain_capabilities(mut value: Value, ctx: &HostContext<'_>) -> Reply {
    let Some(metadata) = value
        .as_object_mut()
        .and_then(|object| object.remove("core_effective_authoring"))
    else {
        return Ok(value);
    };
    value["effective_authoring"] = if metadata["availability"] == "available" {
        let core = serde_json::from_value::<cell_project::ProjectEffectiveCapabilities>(
            metadata["capabilities"].clone(),
        )
        .map_err(|error| {
            BridgeError::new(
                "internal",
                format!("invalid Core capability completion: {error}"),
            )
        })?;
        super::agent_discovery::effective_capabilities(core, |operation| {
            (ctx.authorize)(operation, &[])
        })
    } else {
        metadata
    };
    Ok(value)
}
fn bridge_domain_view(mut view: cell_project::ProjectDomainView) -> Value {
    // This is a narrower capability projection, not a second domain implementation.
    view.schema.operations.retain(|operation| {
        !operation
            .action
            .operation
            .as_str()
            .starts_with("ui.binding")
    });
    for node in &mut view.snapshot.nodes {
        node.affordances
            .retain(|action| !action.operation.as_str().starts_with("ui.binding"));
    }
    serde_json::to_value(view).unwrap()
}
fn denied() -> Reply {
    Err(BridgeError::new(
        "permission_denied",
        "operation is outside the Host-approved attach grant",
    ))
}
fn terminal(reply: Reply) -> OperationState {
    match reply {
        Ok(result) => OperationState::Completed { result },
        Err(error) => OperationState::Failed { error },
    }
}
fn require_runtime_delivery_project(
    expected: db::ProjectId,
    current: db::ProjectId,
) -> Result<(), BridgeError> {
    if expected != current {
        return Err(BridgeError::new(
            "instance_changed",
            "runtime authorization belongs to a retired project",
        ));
    }
    Ok(())
}
fn command_operation(command: &cell_project::ProjectCommand) -> &'static str {
    use cell_project::ProjectCommand::*;
    match command {
        ApplySemanticAction { .. } => "command.prepare.semantic",
        ExtractDomainArtifact { .. } => "command.prepare.extract",
        CreateFolder { .. } | CreateAsset { .. } => "command.prepare.create",
        RenameEntry { .. } => "command.prepare.rename",
        DeleteEntries { .. } => "command.prepare.delete",
        RestoreEntries { .. } => "command.prepare.restore",
        MoveEntries { .. } => "command.prepare.move",
        DuplicateAssets { .. } => "command.prepare.duplicate",
        CommitWorkingCopy { .. } => "document.save",
        SaveAll => "project.save_all",
        Undo => "history.undo",
        Redo => "history.redo",
        SetEntrypoint { .. } => "command.prepare.set_entrypoint",
        UpdateProjectSettings { .. } => "command.prepare.settings",
        _ => "command.prepare.unsupported",
    }
}
fn validate_command(command: &cell_project::ProjectCommand) -> Result<(), BridgeError> {
    use cell_project::ProjectCommand::*;
    match command {
        ApplySemanticAction { request, .. } => {
            let operation = request.operation.to_string();
            if request.expected_revision.is_none() || request.dry_run {
                return Err(BridgeError::new(
                    "invalid_request",
                    "semantic author edits require the exact document revision and dry_run=false",
                ));
            }
            if operation == "ui.binding_set" || operation.starts_with("ui.binding") {
                return Err(BridgeError::unsupported(
                    "Blueprint business bindings are outside this implementation",
                ));
            }
            if operation == "ui.property_set"
                && let Some(cell_semantics::SemanticValue::Text(property)) =
                    request.arguments.get("ui.property_name")
            {
                let property = property.to_ascii_lowercase();
                let attribute = property.strip_prefix("attribute.").unwrap_or(&property);
                if attribute.starts_with("bind")
                    || attribute.starts_with("on")
                    || attribute.starts_with("command")
                {
                    return Err(BridgeError::unsupported(
                        "behavior attributes are excluded from this bridge",
                    ));
                }
            }
            if operation == "ui.widget_paste" && request.arguments.contains_key("ui.fragment") {
                return Err(BridgeError::unsupported(
                    "external UI fragments require a formal behavior-policy adapter; use existing authorized source copy or create typed components",
                ));
            }
            Ok(())
        }
        ExtractDomainArtifact { request, .. } => {
            if request.expected_revision.is_none()
                || request.dry_run
                || request.operation.as_str() != "behavior.extract_shared"
                || !request.arguments.is_empty()
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "extraction requires the formal exact attachment revision, behavior.extract_shared and no caller-supplied body",
                ));
            }
            Ok(())
        }
        CreateFolder { .. }
        | CreateAsset { .. }
        | RenameEntry { .. }
        | DeleteEntries { .. }
        | RestoreEntries { .. }
        | MoveEntries { .. }
        | DuplicateAssets { .. }
        | CommitWorkingCopy { .. }
        | SaveAll
        | Undo
        | Redo
        | SetEntrypoint { .. }
        | UpdateProjectSettings { .. } => Ok(()),
        _ => Err(BridgeError::unsupported(
            "use a declared bounded operation; filesystem and lifecycle commands are unavailable",
        )),
    }
}
fn prepare_plan(
    source: &SourceLease,
    command: cell_project::ProjectCommand,
    label: String,
    expected_revision: cell_project::ProjectRevision,
) -> Result<PreparedPlan, BridgeError> {
    if expected_revision != source.published_revision {
        return Err(BridgeError::new(
            "revision_conflict",
            "request differs from its original published lease",
        ));
    }
    let session = &source.session;
    if session.document_session().is_some() {
        let cursor = source.author_cursor.ok_or_else(|| {
            BridgeError::new(
                "invalid_target",
                "document command requires its original author cursor",
            )
        })?;
        source.check_state()?;
        return pollster::block_on(session.prepare_command(
            command,
            label,
            cell_project::ProjectRevision::new(cursor.seq),
        ))
        .map(|plan| PreparedPlan::Document {
            plan,
            from: cursor,
            published_revision: expected_revision,
        })
        .map_err(Into::into);
    }
    #[cfg(feature = "memory-authoring-test")]
    if let Some(expected_edit) = source.author_cursor {
        let asset = match &command {
            cell_project::ProjectCommand::SaveAll => Some(None),
            cell_project::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(Some(*asset)),
            _ => None,
        };
        if let Some(asset) = asset {
            let plan = pollster::block_on(session.prepare_session_save(
                cell_id::SystemIdGenerator.generate(),
                asset,
                label.clone(),
                expected_revision,
                expected_edit,
            ))
            .map_err(BridgeError::from)?;
            if plan.project() != source.project
                || plan.expected_edit() != expected_edit
                || plan.expected_published_revision() != expected_revision
                || plan.asset() != asset
            {
                return Err(BridgeError::new(
                    "instance_changed",
                    "provider returned a foreign save plan",
                ));
            }
            if plan.is_reconciliation() {
                return Err(BridgeError::new(
                    "recovery_required",
                    "reconcile the original save; do not submit a new write",
                ));
            }
            return Ok(PreparedPlan::Save {
                plan: Box::new(plan),
                label,
            });
        }
        let plan = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            label,
            expected_revision,
            expected_edit,
        ))
        .map_err(BridgeError::from)?;
        if plan.project() != source.project
            || plan.expected_edit() != expected_edit
            || plan.expected_published_revision() != expected_revision
        {
            return Err(BridgeError::new(
                "instance_changed",
                "provider returned a foreign author plan",
            ));
        }
        return Ok(PreparedPlan::Author(Box::new(plan)));
    }
    if source.author_cursor.is_some() {
        return Err(BridgeError::unsupported(
            "reviewed author protocol is unavailable in this build",
        ));
    }
    pollster::block_on(session.prepare_command(command, label, expected_revision))
        .map(PreparedPlan::Durable)
        .map_err(Into::into)
}
fn run(
    session: ProjectSessionHandle,
    request: Request,
    prepared: Option<Prepared>,
    source: Option<SourceLease>,
) -> Finished {
    let result: Reply = match request {
        Request::ProjectSettings { query } => pollster::block_on(session.query_project_settings(query)).and_then(|view| {
            let source=source.as_ref().expect("settings query captures source");
            if view.project != source.project || view.revision != source.published_revision {
                return Err(cell_project::ProjectSessionPortError::new(cell_project::ProjectSessionErrorCode::RevisionConflict,"query project settings","settings result differs from original source"));
            }
            Ok(view)
        }).map(|view|serde_json::to_value(view).expect("typed SettingsView")).map_err(Into::into),
        Request::ProjectSettingsSource { query } => {
            let original = source.as_ref().expect("settings source query captures source");
            if query.project != original.project || query.expected_revision != original.published_revision
                || Some(query.expected_cursor) != original.author_cursor {
                Err(BridgeError::new("revision_conflict", "settings source query differs from original source"))
            } else {
                let expected_source = query.source;
                pollster::block_on(session.query_project_settings_source(query))
                    .map_err(BridgeError::from)
                    .and_then(|view| {
                        original.check_state()?;
                        if view.project != original.project || view.revision != original.published_revision
                            || Some(view.cursor) != original.author_cursor || view.source != expected_source {
                            return Err(BridgeError::new("revision_conflict", "settings source result differs from original source"));
                        }
                        serde_json::to_value(view).map_err(|error| BridgeError::new("internal", error.to_string()))
                    })
            }
        }
        Request::ProjectFoldersSource { query } => {
            let original = source.as_ref().expect("folders source query captures source");
            if query.project != original.project || query.expected_revision != original.published_revision
                || Some(query.expected_cursor) != original.author_cursor {
                Err(BridgeError::new("revision_conflict", "folders source query differs from original source"))
            } else {
                let expected_source = query.source.clone();
                pollster::block_on(session.query_project_folders_source(query))
                    .map_err(BridgeError::from)
                    .and_then(|view| {
                        original.check_state()?;
                        if view.project != original.project || view.revision != original.published_revision
                            || Some(view.cursor) != original.author_cursor || view.source != expected_source
                            || view.coverage != cell_project::ProjectFoldersCoverage::FoldersOnly {
                            return Err(BridgeError::new("revision_conflict", "folders source result differs from original source or coverage"));
                        }
                        serde_json::to_value(view).map_err(|error| BridgeError::new("internal", error.to_string()))
                    })
            }
        }
        Request::ProjectResourceArchiveSource { query } => {
            let original = source.as_ref().expect("resource archive source query captures source");
            if query.project != original.project || query.expected_revision != original.published_revision
                || Some(query.expected_cursor) != original.author_cursor {
                Err(BridgeError::new("revision_conflict", "resource archive source query differs from original source"))
            } else {
                let expected_source = query.source;
                pollster::block_on(session.query_project_resource_archive_source(query))
                    .map_err(BridgeError::from)
                    .and_then(|view| {
                        original.check_state()?;
                        if view.project != original.project || view.revision != original.published_revision
                            || Some(view.cursor) != original.author_cursor || view.source != expected_source
                            || view.coverage != cell_project::ProjectResourceArchiveCoverage::MetadataOnly {
                            return Err(BridgeError::new("revision_conflict", "resource archive source result differs from original source or coverage"));
                        }
                        serde_json::to_value(view).map_err(|error| BridgeError::new("internal", error.to_string()))
                    })
            }
        }
        Request::ProjectAssetPathsSource { query } => {
            let original = source.as_ref().expect("asset paths source query captures source");
            if query.project != original.project || query.expected_revision != original.published_revision
                || Some(query.expected_cursor) != original.author_cursor {
                Err(BridgeError::new("revision_conflict", "asset paths source query differs from original source"))
            } else {
                let expected_source = query.source;
                pollster::block_on(session.query_project_asset_paths_source(query))
                    .map_err(BridgeError::from)
                    .and_then(|view| {
                        original.check_state()?;
                        if view.project != original.project || view.revision != original.published_revision
                            || Some(view.cursor) != original.author_cursor || view.source != expected_source
                            || view.coverage != cell_project::ProjectAssetPathsCoverage::AssetPathsOnly {
                            return Err(BridgeError::new("revision_conflict", "asset paths source result differs from original source or coverage"));
                        }
                        serde_json::to_value(view).map_err(|error| BridgeError::new("internal", error.to_string()))
                    })
            }
        }
        Request::ValidateSaved { profile, expected_revision } => {
            return publication_engine::build(source.expect("publication retains exact source"), profile, expected_revision, None, cell_storage::OperationContext::default());
        }
        Request::PublishSaved { profile, expected_revision, output } => {
            return publication_engine::build(source.expect("publication retains exact source"), profile, expected_revision, Some(output), cell_storage::OperationContext::default());
        }
        #[cfg(feature = "memory-authoring-test")]
        Request::SessionStatus => {
            let source = source.expect("lifecycle status captures its exact read source");
            let cursor = source.author_cursor.ok_or_else(|| BridgeError::unsupported("Session lifecycle status requires author cursor"));
            cursor.and_then(|cursor| session.query_session_lifecycle(source.project, source.published_revision, cursor).map_err(BridgeError::from))
                .and_then(|status| serde_json::to_value(status).map_err(|_| BridgeError::new("internal", "lifecycle status encoding failed")))
        }
        #[cfg(feature = "memory-authoring-test")]
        Request::RecoveryCandidates => pollster::block_on(session.recovery_candidates())
            .map(|candidates| json!({"candidates":candidates.iter().map(RecoveryCandidateRef::from_candidate).collect::<Vec<_>>()})).map_err(Into::into),
        #[cfg(feature = "memory-authoring-test")]
        Request::SaveSettings { expected_revision } => {
            let source = source.expect("Settings save retains its original source");
            let label = "明确保存项目设置".to_owned();
            let plan = (|| {
                if expected_revision != source.published_revision { return Err(BridgeError::new("revision_conflict", "Settings save revision differs from context")); }
                let cursor = source.author_cursor.ok_or_else(|| BridgeError::unsupported("Settings save requires Session authoring"))?;
                let plan = pollster::block_on(session.prepare_session_save_scoped(cell_id::SystemIdGenerator.generate(), cell_project::ProjectSessionSaveScope::Settings, label.clone(), expected_revision, cursor)).map_err(BridgeError::from)?;
                if plan.project() != source.project || plan.expected_edit() != cursor || plan.expected_published_revision() != expected_revision || plan.scope() != cell_project::ProjectSessionSaveScope::Settings || plan.is_reconciliation() {
                    return Err(BridgeError::new("recovery_required", "Settings save must be a fresh exact scoped plan; reconcile the original uncertain operation"));
                }
                Ok(PreparedPlan::Save { plan:Box::new(plan), label })
            })();
            return Finished::Prepared { source, plan, apply_after:true };
        }
        #[cfg(feature = "memory-authoring-test")]
        request @ (Request::DiscardAll { .. } | Request::RecoveryRestore { .. } | Request::RecoveryReconcile { .. }) => {
            return session_engine::lifecycle_run(source.expect("lifecycle command retains exact original source"), request);
        }
        Request::Entrypoint { query } => pollster::block_on(session.query_entrypoint(query))
            .map(|v| serde_json::to_value(v).unwrap())
            .map_err(Into::into),
        Request::Catalog { query } => pollster::block_on(session.query_assets(query))
            .map(|v| serde_json::to_value(v).unwrap())
            .map_err(Into::into),
        Request::Query { query } | Request::Discover { query } => {
            let asset = query.asset;
            pollster::block_on(session.query_domain(query))
                .map(bridge_domain_view)
                .map(|value| with_core_domain_capabilities(value, source.as_ref().expect("domain query captures source"), asset))
                .map_err(Into::into)
        }
        Request::AgentQuery { query, projection } => {
            let asset = query.asset;
            pollster::block_on(session.query_projected_domain(query, projection))
                .map_err(BridgeError::from)
                .and_then(|view|super::agent_discovery::projected_value(view,false))
                .map(|value| with_core_domain_capabilities(value, source.as_ref().expect("Agent query captures source"), asset))
        }
        Request::Prepare {
            command,
            label,
            expected_revision,
        } => {
            let source = source.expect("preparation captures its original source");
            let plan = prepare_plan(&source, command, label, expected_revision);
            return Finished::Prepared {
                source,
                plan,
                apply_after: false,
            };
        }
        Request::Apply { .. } => {
            let prepared = prepared.expect("validated opaque prepared");
            let result = prepared.plan.apply(&prepared.source.session);
            return Finished::Project {
                source: prepared.source,
                result,
            };
        }
        Request::SaveAll { expected_revision } => {
            let source = source.expect("save preparation captures source");
            let plan = prepare_plan(
                &source,
                cell_project::ProjectCommand::SaveAll,
                "AI 保存全部作者文档".into(),
                expected_revision,
            );
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        Request::SaveDocument {
            asset,
            expected_revision,
        } => {
            let source = source.expect("save preparation captures source");
            let plan = prepare_plan(
                &source,
                cell_project::ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "AI 保存作者文档".into(),
                },
                "AI 保存作者文档".into(),
                expected_revision,
            );
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        Request::History {
            redo,
            expected_revision,
        } => {
            let source = source.expect("history preparation captures source");
            let command = if redo {
                cell_project::ProjectCommand::Redo
            } else {
                cell_project::ProjectCommand::Undo
            };
            let plan = prepare_plan(
                &source,
                command,
                if redo { "AI 重做" } else { "AI 撤销" }.into(),
                expected_revision,
            );
            return Finished::Prepared {
                source,
                plan,
                apply_after: true,
            };
        }
        _ => Err(BridgeError::unsupported("no project task")),
    };
    Finished::Value(result)
}

#[cfg(test)]
fn test_author_context(app: &Automation, session: &ProjectSessionHandle) -> AuthorContext {
    SourceLease::capture(session.clone(), 0)
        .unwrap()
        .context(&app.instance().instance)
}
#[cfg(test)]
fn checked_test_request(
    app: &Automation,
    session: &ProjectSessionHandle,
    generation: u64,
    request: Request,
) -> Request {
    if requires_author_context(&request) {
        Request::Checked {
            expected_context: SourceLease::capture(session.clone(), generation)
                .unwrap()
                .context(&app.instance().instance),
            request: Box::new(request),
        }
    } else {
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCreateRequest, ProjectEntryRef,
        ProjectLocator, ProjectRevision, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Automation".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temp.path().join("Automation.cell"),
                    )),
                }),
        )
        .unwrap();
        (temp, session, Automation::start(Arc::new(|| {})).unwrap())
    }
    struct CursorContention {
        inner: ProjectSessionHandle,
        busy_reads: std::sync::atomic::AtomicUsize,
        catalog_reads: std::sync::atomic::AtomicUsize,
        forced_cursor: std::sync::Mutex<Option<Option<cell_project::ProjectEditCursor>>>,
    }
    impl cell_project::ProjectSessionQueryPort for CursorContention {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, cell_project::ProjectSessionPortError>
        {
            self.inner.current_explorer_snapshot()
        }
        fn history_state(
            &self,
        ) -> Result<cell_project::ProjectHistoryState, cell_project::ProjectSessionPortError>
        {
            self.inner.history_state()
        }
        fn current_catalog(
            &self,
        ) -> Result<db::ResourceCatalog, cell_project::ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn author_cursor(
            &self,
        ) -> Result<Option<cell_project::ProjectEditCursor>, cell_project::ProjectSessionPortError>
        {
            use std::sync::atomic::Ordering;
            if self
                .busy_reads
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |remaining| {
                    remaining.checked_sub(1)
                })
                .is_ok()
            {
                return Err(cell_project::ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::Busy,
                    "edit cursor",
                    "resource session is busy",
                ));
            }
            if let Some(cursor) = *self.forced_cursor.lock().unwrap() {
                return Ok(cursor);
            }
            self.inner.author_cursor()
        }
        fn query_assets(
            &self,
            query: cell_project::ProjectAssetQuery,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
            Box::pin(async move {
                let result = self.inner.query_assets(query).await;
                self.catalog_reads
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                self.busy_reads
                    .store(2, std::sync::atomic::Ordering::Release);
                result
            })
        }
    }
    impl cell_project::ProjectSessionAdapterPort for CursorContention {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), cell_project::ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(
            &self,
        ) -> Result<usize, cell_project::ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(
            &self,
        ) -> Result<Vec<String>, cell_project::ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl cell_project::ProjectSessionCommandPort for CursorContention {
        fn execute_command(
            &self,
            command: ProjectCommand,
            label: String,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
    }
    impl cell_project::ProjectSessionExternalPort for CursorContention {
        fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }
    #[test]
    fn query_source_validation_retries_busy_without_replaying_successful_catalog() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_temp, inner, mut app) = fixture();
        let gate = Arc::new(CursorContention {
            inner,
            busy_reads: AtomicUsize::new(0),
            catalog_reads: AtomicUsize::new(0),
            forced_cursor: std::sync::Mutex::new(None),
        });
        let session: ProjectSessionHandle = gate.clone();
        let context = query_context(&mut app, &session);
        assert_eq!(context.author_cursor, session.author_cursor().unwrap());
        assert_eq!(
            gate.catalog_reads.load(Ordering::Acquire),
            1,
            "completed data read must never replay"
        );
        assert_eq!(gate.busy_reads.load(Ordering::Acquire), 0);
        let source = SourceLease::capture(session, 0).unwrap();
        gate.busy_reads.store(2, Ordering::Release);
        *gate.forced_cursor.lock().unwrap() = Some(source.author_cursor.map(|mut cursor| {
            cursor.seq += 1;
            cursor
        }));
        // Published-only providers need a different cursor shape to model the change.
        if source.author_cursor.is_none() {
            *gate.forced_cursor.lock().unwrap() = Some(Some(cell_project::ProjectEditCursor {
                session: cell_id::SystemIdGenerator.generate(),
                seq: 1,
            }));
        }
        assert_eq!(
            source
                .check_state_on_worker(
                    &cell_storage::OperationContext::default(),
                    Instant::now() + Duration::from_secs(1)
                )
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        assert_eq!(gate.catalog_reads.load(Ordering::Acquire), 1);
        assert_ne!(
            cell_project::ProjectSessionQueryPort::author_cursor(gate.as_ref()).unwrap(),
            source.author_cursor
        );
    }
    fn raw_dispatch(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
    ) -> Reply {
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        app.dispatch(envelope, &context(session, 0), &mut |_| {
            panic!("no GUI needed")
        })
    }
    fn query_context(app: &mut Automation, session: &ProjectSessionHandle) -> AuthorContext {
        let started = raw_dispatch(
            app,
            session,
            Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        )
        .unwrap();
        let result = finish(app, session, started["operation"].as_str().unwrap());
        serde_json::from_value(result["receipt"]["result"]["context"].clone()).unwrap()
    }
    #[test]
    fn strict_author_context_is_from_query_and_bare_writes_fail_closed() {
        let (_temp, session, mut app) = fixture();
        let expected = query_context(&mut app, &session);
        assert_eq!(expected.host_startup, app.instance().instance);
        assert_eq!(expected.project, session.manifest().project_id);
        assert_eq!(expected.published_revision, revision(&session));
        assert_eq!(expected.author_cursor, session.author_cursor().unwrap());
        let request = create_request(&session, "Strict", expected.published_revision);
        assert_eq!(
            raw_dispatch(&mut app, &session, request.clone())
                .unwrap_err()
                .code,
            "context_required"
        );
        for mutate in [0, 1, 2] {
            let mut foreign = expected.clone();
            match mutate {
                0 => foreign.host_startup = uuid::Uuid::new_v4().to_string(),
                1 => foreign.session_generation += 1,
                _ => {
                    foreign.published_revision =
                        ProjectRevision::new(foreign.published_revision.value() + 1)
                }
            }
            let error = raw_dispatch(
                &mut app,
                &session,
                Request::Checked {
                    expected_context: foreign,
                    request: Box::new(request.clone()),
                },
            )
            .unwrap_err();
            assert_eq!(
                error.code,
                if mutate == 2 {
                    "revision_conflict"
                } else {
                    "instance_changed"
                }
            );
        }
        for inner in [
            Request::State,
            Request::Checked {
                expected_context: expected.clone(),
                request: Box::new(request.clone()),
            },
        ] {
            assert_eq!(
                raw_dispatch(
                    &mut app,
                    &session,
                    Request::Checked {
                        expected_context: expected.clone(),
                        request: Box::new(inner)
                    }
                )
                .unwrap_err()
                .code,
                "invalid_request"
            );
        }
        let start = raw_dispatch(
            &mut app,
            &session,
            Request::Checked {
                expected_context: expected.clone(),
                request: Box::new(request),
            },
        )
        .unwrap();
        let review = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            review["receipt"]["result"]["context"],
            serde_json::to_value(expected).unwrap()
        );
    }
    #[test]
    fn classified_admission_keeps_author_queries_readable_during_drafts() {
        let blocked = HostAdmission {
            author_write: AdmissionGate::DraftActive,
            save_history: AdmissionGate::DraftActive,
            author_freeze: AdmissionGate::DraftActive,
            ..HostAdmission::default()
        };
        assert!(blocked.check(OperationClass::AuthorQuery).is_ok());
        assert!(blocked.check(OperationClass::SavedPublication).is_ok());
        for class in [
            OperationClass::AuthorWrite,
            OperationClass::SaveHistory,
            OperationClass::AuthorFreeze,
        ] {
            assert_eq!(blocked.check(class).unwrap_err().code, "draft_active");
        }
        let (_temp, session, mut app) = fixture();
        let request = checked_test_request(
            &app,
            &session,
            0,
            create_request(&session, "DraftReject", revision(&session)),
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: blocked,
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| panic!("no view"))
                .unwrap_err()
                .code,
            "draft_active"
        );
        assert!(app.prepared.is_empty());
        assert!(app.receipts.is_empty());
    }
    #[test]
    fn apply_rechecks_original_save_history_class_without_consuming_plan() {
        let (_temp, session, mut app) = fixture();
        let start = dispatch(
            &mut app,
            &session,
            create_request(&session, "HistoryGate", revision(&session)),
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let start = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: reviewed["receipt"]["result"]["prepared"]
                    .as_str()
                    .unwrap()
                    .into(),
            },
        )
        .unwrap();
        let applied = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(applied["receipt"]["state"], "completed");
        let expected = query_context(&mut app, &session);
        let start = raw_dispatch(
            &mut app,
            &session,
            Request::Checked {
                expected_context: expected.clone(),
                request: Box::new(Request::Prepare {
                    command: cell_project::ProjectCommand::Undo,
                    label: "历史审阅".into(),
                    expected_revision: expected.published_revision,
                }),
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .expect("valid real Undo plan")
            .to_owned();
        let request = Request::Checked {
            expected_context: expected,
            request: Box::new(Request::Apply {
                prepared: handle.clone(),
            }),
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: HostAdmission {
                save_history: AdmissionGate::DraftActive,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "draft_active"
        );
        assert!(app.prepared.contains_key(&handle));
        assert_eq!(
            session.author_cursor().unwrap(),
            app.prepared[&handle].source.author_cursor
        );
        let request = checked_test_request(
            &app,
            &session,
            0,
            Request::Apply {
                prepared: handle.clone(),
            },
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: HostAdmission {
                author_write: AdmissionGate::DraftActive,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        let admitted = app
            .dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
            .unwrap();
        assert!(!app.prepared.contains_key(&handle));
        let result = finish(&mut app, &session, admitted["operation"].as_str().unwrap());
        assert_eq!(result["receipt"]["state"], "completed");
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn query_context_rejects_same_publication_new_author_cursor() {
        let (_temp, session, mut app) = fixture();
        let original = query_context(&mut app, &session);
        let start = dispatch(
            &mut app,
            &session,
            create_request(&session, "Accepted", original.published_revision),
        )
        .unwrap();
        let review = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let started = raw_dispatch(
            &mut app,
            &session,
            Request::Checked {
                expected_context: original.clone(),
                request: Box::new(Request::Apply {
                    prepared: review["receipt"]["result"]["prepared"]
                        .as_str()
                        .unwrap()
                        .into(),
                }),
            },
        )
        .unwrap();
        let applied = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(applied["receipt"]["state"], "completed");
        assert_eq!(revision(&session), original.published_revision);
        assert_ne!(session.author_cursor().unwrap(), original.author_cursor);
        let stale = Request::Checked {
            expected_context: original,
            request: Box::new(create_request(&session, "Stale", revision(&session))),
        };
        assert_eq!(
            raw_dispatch(&mut app, &session, stale).unwrap_err().code,
            "revision_conflict"
        );
    }
    fn revision(session: &ProjectSessionHandle) -> ProjectRevision {
        pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .project_revision
    }
    fn context(session: &ProjectSessionHandle, generation: u64) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            state: json!({"observation_generation":5,"project":session.manifest().project_id}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        }
    }
    fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
        let request = checked_test_request(app, session, 0, request);
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        app.dispatch(envelope, &context(session, 0), &mut |_| {
            Err(BridgeError::unsupported("test view"))
        })
    }
    fn finish(app: &mut Automation, session: &ProjectSessionHandle, id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.pump(context(session, 0), &mut |_| {
                Err(BridgeError::unsupported("test view"))
            });
            let receipt = dispatch(
                app,
                session,
                Request::Operation {
                    operation: id.into(),
                },
            )
            .unwrap();
            if receipt["receipt"]["state"] != "pending" {
                return receipt;
            }
            assert!(Instant::now() < deadline, "operation timeout");
            std::thread::yield_now();
        }
    }
    #[test]
    fn saved_publication_uses_checked_read_lane_and_retains_failed_original_receipt() {
        let (_temp, session, mut app) = fixture();
        let before = (
            session.current_catalog().unwrap(),
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        let request = Request::ValidateSaved {
            profile: crate::publication_service::PublicationProfile::NativeRaster,
            expected_revision: revision(&session),
        };
        assert_eq!(
            operation_class("publication.validate_saved"),
            OperationClass::SavedPublication
        );
        assert_eq!(
            raw_dispatch(&mut app, &session, request.clone())
                .unwrap_err()
                .code,
            "context_required"
        );
        let request = checked_test_request(&app, &session, 0, request);
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let scope = "project"
            .parse::<cell_permission::ScopePath>()
            .unwrap()
            .child(session.manifest().project_id.to_string())
            .unwrap();
        let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
            super::super::authorization::authorize_host_operation(
                operation,
                requirements,
                Some(&scope),
                false,
                false,
            )
        };
        let ctx = HostContext {
            admission: HostAdmission {
                author_write: AdmissionGate::DraftActive,
                ..HostAdmission::default()
            },
            authorize: &authorize,
            ..context(&session, 0)
        };
        let started = app
            .dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
            .unwrap();
        assert!(app.has_work());
        assert!(!app.is_mutating());
        assert!(!app.close_is_drained());
        // An empty project cannot validate a saved main. The original operation
        // still resolves once, without a save, author transaction or GUI callback.
        let result = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(result["receipt"]["state"], "failed");
        assert_eq!(
            result["receipt"]["error"]["code"],
            "publication_validation_failed"
        );
        assert!(!app.has_work());
        assert!(app.close_is_drained());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
    #[test]
    fn saved_publication_gate_denies_before_worker_or_receipt() {
        let (_temp, session, mut app) = fixture();
        let request = checked_test_request(
            &app,
            &session,
            0,
            Request::ValidateSaved {
                profile: crate::publication_service::PublicationProfile::WebRaster,
                expected_revision: revision(&session),
            },
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        let ctx = HostContext {
            admission: HostAdmission {
                saved_publication: AdmissionGate::Pending,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "busy"
        );
        assert!(!app.has_work());
        assert!(app.receipts.is_empty());
    }
    #[test]
    fn settings_query_returns_formal_manifest_hash_and_original_context_without_catalog() {
        let (_temp, session, mut app) = fixture();
        let before = (
            session.current_catalog().unwrap(),
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        let request = Request::ProjectSettings {
            query: cell_project::ProjectSettingsQuery {
                project: session.manifest().project_id,
                expected_revision: revision(&session),
            },
        };
        let start = dispatch(&mut app, &session, request).unwrap();
        let result = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let view = &result["receipt"]["result"];
        assert!(
            view["manifest_hash"]
                .as_str()
                .unwrap()
                .parse::<db::BlobId>()
                .is_ok()
        );
        assert_eq!(view["project"], json!(session.manifest().project_id));
        assert_eq!(view["context"]["published_revision"], view["revision"]);
        assert!(view.get("catalog").is_none() && view.get("assets").is_none());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
    fn settings_native_dispatch(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
        expected_context: Option<AuthorContext>,
    ) -> Reply {
        let request = match expected_context {
            Some(expected_context) => Request::Checked {
                expected_context,
                request: Box::new(request),
            },
            None => request,
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request,
        };
        // Exercise the same decoder used by Native, with no CLI normalization or
        // test helper that captures a replacement author baseline.
        let decoded = super::super::editor_ui_protocol::decode_envelope(
            &serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        app.dispatch(decoded, &context(session, 0), &mut |_| {
            panic!("settings need no GUI callback")
        })
    }
    fn settings_native_terminal(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
        original: Option<&Value>,
    ) -> Value {
        let expected = original.map(|value| serde_json::from_value(value.clone()).unwrap());
        let start = settings_native_dispatch(app, session, request, expected).unwrap();
        finish(app, session, start["operation"].as_str().unwrap())
    }
    fn settings_native_view(app: &mut Automation, session: &ProjectSessionHandle) -> Value {
        let terminal = settings_native_terminal(
            app,
            session,
            Request::ProjectSettings {
                query: cell_project::ProjectSettingsQuery {
                    project: session.manifest().project_id,
                    expected_revision: revision(session),
                },
            },
            None,
        );
        assert_eq!(terminal["receipt"]["state"], "completed", "{terminal}");
        terminal["receipt"]["result"].clone()
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn native_settings_query_hash_drives_one_author_edit_history_explicit_save_and_reopen() {
        let (temporary, session, mut app) = fixture();
        let original = settings_native_view(&mut app, &session);
        let original_cursor = session.author_cursor().unwrap().unwrap();
        let original_revision = revision(&session);
        let mut settings: db::ProjectSettings =
            serde_json::from_value(original["settings"].clone()).unwrap();
        settings.name = "Formal title after one acceptance".into();
        settings.author = "Author through Command".into();
        let command = ProjectCommand::UpdateProjectSettings {
            settings: settings.clone(),
            expected_manifest: serde_json::from_value(original["manifest_hash"].clone()).unwrap(),
        };
        let prepared = settings_native_terminal(
            &mut app,
            &session,
            Request::Prepare {
                command: command.clone(),
                label: "完整设置原哈希".into(),
                expected_revision: original_revision,
            },
            Some(&original["context"]),
        );
        assert_eq!(prepared["receipt"]["state"], "completed", "{prepared}");
        assert_eq!(session.author_cursor().unwrap(), Some(original_cursor));
        assert_eq!(revision(&session), original_revision);
        let review = &prepared["receipt"]["result"];
        assert_eq!(review["context"], original["context"]);
        assert!(
            review["review"]["authorization_requirements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|requirement| requirement["capability"] == "project.settings.edit")
        );
        let applied = settings_native_terminal(
            &mut app,
            &session,
            Request::Apply {
                prepared: review["prepared"].as_str().unwrap().into(),
            },
            Some(&original["context"]),
        );
        assert_eq!(applied["receipt"]["state"], "completed", "{applied}");
        assert_eq!(
            applied["receipt"]["result"]["status"],
            "accepted_in_session"
        );
        let accepted = session.author_cursor().unwrap().unwrap();
        assert_eq!(accepted.session, original_cursor.session);
        assert_eq!(accepted.seq, original_cursor.seq + 1);
        assert_eq!(revision(&session), original_revision);
        let after = settings_native_view(&mut app, &session);
        assert_eq!(after["settings"], json!(settings));
        assert_eq!(after["manifest_hash"], original["manifest_hash"]);
        // Reusing the original observation cannot accept another edit.
        assert_eq!(
            settings_native_dispatch(
                &mut app,
                &session,
                Request::Prepare {
                    command,
                    label: "stale original context".into(),
                    expected_revision: original_revision,
                },
                Some(serde_json::from_value(original["context"].clone()).unwrap())
            )
            .unwrap_err()
            .code,
            "revision_conflict"
        );
        let undone = settings_native_terminal(
            &mut app,
            &session,
            Request::History {
                redo: false,
                expected_revision: original_revision,
            },
            Some(&after["context"]),
        );
        assert_eq!(
            undone["receipt"]["result"]["status"], "accepted_in_session",
            "{undone}"
        );
        let undo_view = settings_native_view(&mut app, &session);
        assert_eq!(undo_view["settings"], original["settings"]);
        let redone = settings_native_terminal(
            &mut app,
            &session,
            Request::History {
                redo: true,
                expected_revision: original_revision,
            },
            Some(&undo_view["context"]),
        );
        assert_eq!(
            redone["receipt"]["result"]["status"], "accepted_in_session",
            "{redone}"
        );
        let redo_view = settings_native_view(&mut app, &session);
        assert_eq!(redo_view["settings"], json!(settings));
        let saved = settings_native_terminal(
            &mut app,
            &session,
            Request::SaveSettings {
                expected_revision: original_revision,
            },
            Some(&redo_view["context"]),
        );
        assert_eq!(saved["receipt"]["state"], "completed", "{saved}");
        assert_eq!(
            saved["receipt"]["result"]["command"]["status"], "applied",
            "{saved}"
        );
        let published = settings_native_view(&mut app, &session);
        assert_ne!(published["manifest_hash"], original["manifest_hash"]);
        let before_conflict = session.author_cursor().unwrap();
        let stale_hash = settings_native_terminal(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::UpdateProjectSettings {
                    settings: db::ProjectSettings {
                        name: "must not replace accepted title".into(),
                        ..settings.clone()
                    },
                    expected_manifest: serde_json::from_value(original["manifest_hash"].clone())
                        .unwrap(),
                },
                label: "old hash with fresh explicit context".into(),
                expected_revision: revision(&session),
            },
            Some(&published["context"]),
        );
        assert_eq!(stale_hash["receipt"]["state"], "failed", "{stale_hash}");
        assert_eq!(stale_hash["receipt"]["error"]["code"], "revision_conflict");
        assert_eq!(session.author_cursor().unwrap(), before_conflict);
        assert_eq!(
            settings_native_view(&mut app, &session)["settings"],
            json!(settings)
        );
        drop(app);
        drop(session);
        let reopened = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"))
                .open_project(
                    ProjectLocator::DesktopPath(temporary.path().join("Automation.cell")),
                    cell_project::ProjectAccessMode::ReadOnly,
                ),
        )
        .unwrap();
        let mut reopened_app = Automation::start(Arc::new(|| {})).unwrap();
        let readback = settings_native_view(&mut reopened_app, &reopened);
        assert_eq!(readback["settings"], json!(settings));
        assert_eq!(readback["manifest_hash"], published["manifest_hash"]);
        assert_eq!(readback["read_only"], true);
    }
    #[test]
    fn native_settings_whole_command_requires_checked_context_and_current_write_grant() {
        let (temporary, writer, original_app) = fixture();
        drop(original_app);
        drop(writer);
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"))
                .open_project(
                    ProjectLocator::DesktopPath(temporary.path().join("Automation.cell")),
                    cell_project::ProjectAccessMode::ReadOnly,
                ),
        )
        .unwrap();
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let original = settings_native_view(&mut app, &session);
        assert_eq!(original["read_only"], true);
        let command = ProjectCommand::UpdateProjectSettings {
            settings: serde_json::from_value(original["settings"].clone()).unwrap(),
            expected_manifest: serde_json::from_value(original["manifest_hash"].clone()).unwrap(),
        };
        let request = Request::Prepare {
            command,
            label: "no implicit authority".into(),
            expected_revision: revision(&session),
        };
        let before = (
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        assert_eq!(
            settings_native_dispatch(&mut app, &session, request.clone(), None)
                .unwrap_err()
                .code,
            "context_required"
        );
        let scope = "project"
            .parse::<cell_permission::ScopePath>()
            .unwrap()
            .child(session.manifest().project_id.to_string())
            .unwrap();
        let authorize = |operation: &str, requirements: &[AuthorizationRequirement]| {
            super::super::authorization::authorize_host_operation(
                operation,
                requirements,
                Some(&scope),
                true,
                session.access_mode().unwrap() == cell_project::ProjectAccessMode::Writable,
            )
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Checked {
                expected_context: serde_json::from_value(original["context"].clone()).unwrap(),
                request: Box::new(request),
            },
        };
        let decoded = super::super::editor_ui_protocol::decode_envelope(
            &serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        let read_only = HostContext {
            authorize: &authorize,
            ..context(&session, 0)
        };
        assert_eq!(
            app.dispatch(decoded, &read_only, &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "permission_denied"
        );
        assert!(!app.in_flight && app.prepared.is_empty());
        assert_eq!(
            (
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
        assert_eq!(
            settings_native_view(&mut app, &session)["settings"],
            original["settings"]
        );
    }
    #[test]
    fn import_native_methods_require_original_checked_context_before_source_io() {
        let (_temp, session, mut app) = fixture();
        for request in [
            Request::Import3dPrepare {
                path: "/missing/source.glb".into(),
                destination: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                label: "source".into(),
                expected_revision: revision(&session),
            },
            Request::FunctionPackageCancel {
                prepared: "missing".into(),
            },
            Request::ResourcePackagePrepare {
                path: "/missing/source.cellpack".into(),
                destination: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                expected_revision: revision(&session),
            },
        ] {
            assert_eq!(
                raw_dispatch(&mut app, &session, request).unwrap_err().code,
                "context_required"
            );
        }
        assert!(app.imports.is_empty() && app.receipts.is_empty() && !app.has_work());
    }
    fn saved_publication_fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let (temporary, session, app) = fixture();
        crate::session_api::configure_product_session(session.as_ref()).unwrap();
        let execute = |command| {
            let result = pollster::block_on(session.execute_command_at_revision(
                command,
                "publication fixture".into(),
                revision(&session),
            ))
            .unwrap();
            assert_eq!(
                result.status,
                cell_project::ProjectCommandStatus::Applied,
                "{result:?}"
            );
        };
        execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Main".into(),
            kind: db::AssetKind::Custom("ui".into()),
        });
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let asset = assets.assets[0].asset;
        let before =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        execute(ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: "ui.widget_create".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "ui.widget_kind".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("button".into()),
                )]),
                expected_revision: Some(before.document_revision),
                dry_run: false,
            },
        });
        execute(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(asset),
        });
        execute(ProjectCommand::SaveAll);
        (temporary, session, app)
    }
    #[test]
    fn completed_publication_busy_retains_original_candidate_then_rebind_prevents_delivery() {
        let (temporary, session, mut app) = saved_publication_fixture();
        let output = temporary.path().join("old-source.cellapp");
        let before = (
            session.current_catalog().unwrap(),
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
        );
        let started = dispatch(
            &mut app,
            &session,
            Request::PublishSaved {
                profile: crate::publication_service::PublicationProfile::NativeRaster,
                expected_revision: revision(&session),
                output: crate::publication_delivery::NativeOutput {
                    path: output.to_str().unwrap().into(),
                    overwrite: false,
                },
            },
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap().to_owned();
        let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(
            &completion.result,
            Finished::Publication { result: Ok(_), .. }
        ));
        let busy = HostContext {
            busy: true,
            ..context(&session, 0)
        };
        app.finish_publication(completion, &busy);
        assert!(app.publication_pending.is_some());
        assert!(app.has_work());
        assert!(!app.close_is_drained());
        assert!(!output.exists());
        assert!(matches!(app.receipts[&id].state, OperationState::Pending));
        let completion = app.publication_pending.take().unwrap();
        app.finish_publication(completion, &context(&session, 1));
        let OperationState::Completed { result } = &app.receipts[&id].state else {
            panic!("bounded stage proof must remain")
        };
        assert_eq!(result["status"], "failed");
        assert_eq!(result["build"]["status"], "completed");
        assert_eq!(result["delivery"]["error"]["delivered"], false);
        assert!(!output.exists());
        assert!(!app.has_work());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.author_cursor().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
    #[test]
    fn late_publication_denial_and_conflict_keep_completed_build_proof_and_typed_status() {
        for deny in [true, false] {
            let (temporary, session, mut app) = saved_publication_fixture();
            let output = temporary.path().join("refused.cellapp");
            let started = dispatch(
                &mut app,
                &session,
                Request::PublishSaved {
                    profile: crate::publication_service::PublicationProfile::NativeRaster,
                    expected_revision: revision(&session),
                    output: crate::publication_delivery::NativeOutput {
                        path: output.to_str().unwrap().into(),
                        overwrite: false,
                    },
                },
            )
            .unwrap();
            let id = started["operation"].as_str().unwrap().to_owned();
            let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
            if !deny {
                let changed = pollster::block_on(session.execute_command_at_revision(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project {
                            id: session.manifest().project_id,
                        },
                        name: "changed after build".into(),
                    },
                    "late formal source change".into(),
                    revision(&session),
                ))
                .unwrap();
                assert_eq!(changed.status, cell_project::ProjectCommandStatus::Applied);
            }
            let authorize = |_: &str, _: &[AuthorizationRequirement]| !deny;
            let ctx = HostContext {
                authorize: &authorize,
                ..context(&session, 0)
            };
            app.finish_publication(completion, &ctx);
            let OperationState::Completed { result } = &app.receipts[&id].state else {
                panic!("known build proof retained")
            };
            assert_eq!(result["status"], "failed");
            assert_eq!(result["build"]["status"], "completed");
            assert_eq!(
                result["diagnostics"][0]["code"],
                if deny {
                    "permission_denied"
                } else {
                    "revision_conflict"
                }
            );
            assert_eq!(result["delivery"]["error"]["delivered"], false);
            assert!(!output.exists());
        }
    }
    #[test]
    fn admitted_publication_delivers_and_drains_after_close_admission_is_paused() {
        let (temporary, session, mut app) = saved_publication_fixture();
        let output = temporary.path().join("drained.cellapp");
        let started = dispatch(
            &mut app,
            &session,
            Request::PublishSaved {
                profile: crate::publication_service::PublicationProfile::NativeRaster,
                expected_revision: revision(&session),
                output: crate::publication_delivery::NativeOutput {
                    path: output.to_str().unwrap().into(),
                    overwrite: false,
                },
            },
        )
        .unwrap();
        let id = started["operation"].as_str().unwrap().to_owned();
        let completion = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.set_accepting_requests(false);
        let closing = HostContext {
            admission: HostAdmission {
                saved_publication: AdmissionGate::Pending,
                ..HostAdmission::default()
            },
            ..context(&session, 0)
        };
        app.finish_publication(completion, &closing);
        let OperationState::Completed { result } = &app.receipts[&id].state else {
            panic!("original task must terminate")
        };
        assert_eq!(result["status"], "completed", "{result}");
        assert_eq!(result["delivery"]["receipt"]["delivered"], true);
        let bytes = std::fs::read(&output).unwrap();
        assert_eq!(&bytes[..8], b"CELLAPP\0");
        assert!(app.close_is_drained());
    }
    fn create_request(
        session: &ProjectSessionHandle,
        name: &str,
        revision: ProjectRevision,
    ) -> Request {
        Request::Prepare {
            command: ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: name.into(),
            },
            label: "AI 创建目录".into(),
            expected_revision: revision,
        }
    }
    fn author_status() -> &'static str {
        if cfg!(feature = "memory-authoring-test") {
            "accepted_in_session"
        } else {
            "applied"
        }
    }
    #[test]
    fn cancel_prepared_releases_stale_author_candidate_without_history_or_receipt_changes() {
        let (_temp, session, mut app) = fixture();
        let initial = revision(&session);
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Cancelled", initial),
        )
        .unwrap();
        let operation = started["operation"].as_str().unwrap().to_owned();
        let original = finish(&mut app, &session, &operation);
        let handle = original["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        // An unrelated confirmed edit (and, for author sessions, publication) makes
        // the reviewed candidate stale. Releasing it must not need a fresh baseline.
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        prepare_plan(
            &source,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: source.project },
                name: "Confirmed".into(),
            },
            "Later confirmed edit".into(),
            source.published_revision,
        )
        .unwrap()
        .apply(&session)
        .unwrap();
        #[cfg(feature = "memory-authoring-test")]
        {
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            prepare_plan(
                &source,
                ProjectCommand::SaveAll,
                "Later publication".into(),
                source.published_revision,
            )
            .unwrap()
            .apply(&session)
            .unwrap();
        }
        assert_eq!(
            app.prepared[&handle]
                .source
                .check(&context(&session, 0))
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        let before_cursor = session.author_cursor().unwrap();
        let before_history = session.history_state().unwrap();
        let before_revision = revision(&session);
        let before_receipts = app.receipts.len();
        let result = raw_dispatch(
            &mut app,
            &session,
            Request::CancelPrepared {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        assert_eq!(result["cancelled"], true);
        assert_eq!(result["author_history_changed"], false);
        assert!(result.get("operation").is_none());
        assert!(!app.prepared.contains_key(&handle));
        assert_eq!(app.receipts.len(), before_receipts);
        assert_eq!(session.author_cursor().unwrap(), before_cursor);
        assert_eq!(session.history_state().unwrap(), before_history);
        assert_eq!(revision(&session), before_revision);
        let retained = raw_dispatch(&mut app, &session, Request::Operation { operation }).unwrap();
        assert_eq!(
            retained, original,
            "cancel must retain the complete original prepare receipt"
        );
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Apply {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared { prepared: handle }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
    }

    #[test]
    fn cancel_prepared_rechecks_grant_generation_and_original_session_binding() {
        let (_temp, session, mut app) = fixture();
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Owned", revision(&session)),
        )
        .unwrap();
        let original = finish(&mut app, &session, started["operation"].as_str().unwrap());
        let handle = original["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let envelope = |app: &Automation| Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::CancelPrepared {
                prepared: handle.clone(),
            },
        };
        let deny_cancel =
            |operation: &str, _: &[AuthorizationRequirement]| operation != "command.cancel";
        let deny_original =
            |operation: &str, _: &[AuthorizationRequirement]| operation == "command.cancel";
        let deny_affected =
            |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
        for authorize in [
            &deny_cancel as &dyn Fn(&str, &[AuthorizationRequirement]) -> bool,
            &deny_original,
            &deny_affected,
        ] {
            let ctx = HostContext {
                authorize,
                ..context(&session, 0)
            };
            assert_eq!(
                app.dispatch(envelope(&app), &ctx, &mut |_| panic!("no GUI"))
                    .unwrap_err()
                    .code,
                "permission_denied"
            );
            assert!(app.prepared.contains_key(&handle));
        }
        let mut forged = envelope(&app);
        forged.grant = Some("forged".into());
        assert_eq!(
            app.dispatch(forged, &context(&session, 0), &mut |_| panic!("no GUI"))
                .unwrap_err()
                .code,
            "authentication_required"
        );
        let mut foreign_host = envelope(&app);
        foreign_host.instance = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            app.dispatch(foreign_host, &context(&session, 0), &mut |_| panic!(
                "no GUI"
            ))
            .unwrap_err()
            .code,
            "instance_changed"
        );
        assert_eq!(
            app.dispatch(envelope(&app), &context(&session, 1), &mut |_| panic!(
                "no GUI"
            ))
            .unwrap_err()
            .code,
            "instance_changed"
        );
        let (_other_temp, other_session, _other_app) = fixture();
        assert_eq!(
            app.dispatch(
                envelope(&app),
                &context(&other_session, 0),
                &mut |_| panic!("no GUI")
            )
            .unwrap_err()
            .code,
            "instance_changed"
        );
        assert!(app.prepared.contains_key(&handle));
        app.prepared.get_mut(&handle).unwrap().created = Instant::now() - Duration::from_secs(301);
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        assert!(app.prepared.contains_key(&handle));
    }

    #[test]
    fn cancel_prepared_cannot_cancel_consumed_apply_or_source_specific_candidates() {
        let (_temp, session, mut app) = fixture();
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Applied", revision(&session)),
        )
        .unwrap();
        let original = finish(&mut app, &session, started["operation"].as_str().unwrap());
        let handle = original["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        // A source-specific staged plan must not be released by this generic endpoint.
        app.prepared.get_mut(&handle).unwrap().operation = "resource.import3d.prepare".into();
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "invalid_target"
        );
        assert!(app.prepared.contains_key(&handle));
        app.prepared.get_mut(&handle).unwrap().operation = "command.prepare.create".into();
        let applying = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        assert!(!app.prepared.contains_key(&handle));
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        let applied = finish(&mut app, &session, applying["operation"].as_str().unwrap());
        assert_eq!(applied["receipt"]["result"]["status"], author_status());
        let history = session.history_state().unwrap();
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared { prepared: handle }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(
            app.take_completed_results().len(),
            1,
            "original Applied must still be consumed"
        );
        let save = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Save review".into(),
                expected_revision: revision(&session),
            },
        )
        .unwrap();
        let review = finish(&mut app, &session, save["operation"].as_str().unwrap());
        let save_handle = review["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            raw_dispatch(
                &mut app,
                &session,
                Request::CancelPrepared {
                    prepared: save_handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "invalid_target"
        );
        assert!(app.prepared.contains_key(&save_handle));
    }

    #[test]
    fn real_session_prepare_apply_single_consumption_stale_revision_history_and_receipts() {
        let (_temp, session, mut app) = fixture();
        let initial = revision(&session);
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "Draft", initial),
        )
        .unwrap();
        assert!(!app.is_mutating());
        assert!(app.has_work());
        let prepared = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(prepared["receipt"]["state"], "completed", "{prepared}");
        let handle = prepared["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(revision(&session), initial);
        let applied = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        assert!(app.is_mutating());
        let result = finish(&mut app, &session, applied["operation"].as_str().unwrap());
        assert_eq!(
            result["receipt"]["result"]["status"],
            author_status(),
            "{result}"
        );
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
        let completed = app.take_completed_results();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].project, session.manifest().project_id);
        #[cfg(not(feature = "memory-authoring-test"))]
        assert!(
            matches!(&completed[0].result, CompletedProjectOutcome::Command(result)
            if result.status == cell_project::ProjectCommandStatus::Applied)
        );
        #[cfg(feature = "memory-authoring-test")]
        assert!(
            matches!(&completed[0].result, CompletedProjectOutcome::SessionEdit(result)
            if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession)
        );
        let stale = dispatch(
            &mut app,
            &session,
            create_request(
                &session,
                "Stale",
                if cfg!(feature = "memory-authoring-test") {
                    ProjectRevision::new(initial.value() + 1)
                } else {
                    initial
                },
            ),
        )
        .unwrap();
        let rejected = finish(&mut app, &session, stale["operation"].as_str().unwrap());
        assert_eq!(rejected["receipt"]["state"], "failed");
        assert_eq!(rejected["receipt"]["error"]["code"], "revision_conflict");
        let now = revision(&session);
        let undo = dispatch(
            &mut app,
            &session,
            Request::History {
                redo: false,
                expected_revision: now,
            },
        )
        .unwrap();
        let undone = finish(&mut app, &session, undo["operation"].as_str().unwrap());
        assert_eq!(
            undone["receipt"]["result"]["status"],
            author_status(),
            "{undone}"
        );
        let unknown = dispatch(
            &mut app,
            &session,
            Request::Operation {
                operation: "not-in-this-instance".into(),
            },
        )
        .unwrap();
        assert_eq!(unknown["receipt"]["state"], "unknown");
        assert_eq!(unknown["retry_safe"], false);
    }
    #[test]
    fn unknown_request_schema_is_rejected_before_preparation_or_author_mutation() {
        let (_temp, session, mut app) = fixture();
        let before = revision(&session);
        let envelope = Envelope {
            schema_id: "unknown.request".into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: create_request(&session, "must-not-exist", before),
        };
        let error = app
            .dispatch(envelope, &context(&session, 0), &mut |_| {
                panic!("old transport must never invoke a view")
            })
            .unwrap_err();
        assert_eq!(error.code, "unsupported");
        assert_eq!(revision(&session), before);
        assert!(app.prepared.is_empty());
        assert!(app.receipts.is_empty());
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn reviewed_author_completion_keeps_original_source_cursor_and_unpublished_root() {
        let (_temp, session, mut app) = fixture();
        let published = revision(&session);
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let started = dispatch(
            &mut app,
            &session,
            create_request(&session, "AuthorReviewed", published),
        )
        .unwrap();
        let review = finish(&mut app, &session, started["operation"].as_str().unwrap());
        assert_eq!(review["receipt"]["state"], "completed", "{review}");
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        let handle = review["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let applied = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        let receipt = finish(&mut app, &session, applied["operation"].as_str().unwrap());
        assert_eq!(
            receipt["receipt"]["result"]["status"], "accepted_in_session",
            "{receipt}"
        );
        let results = app.take_completed_results();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].project, session.manifest().project_id);
        assert_eq!(results[0].session_generation, 0);
        assert!(ProjectSessionHandle::ptr_eq(&results[0].source, &session));
        let CompletedProjectOutcome::SessionEdit(result) = &results[0].result else {
            panic!("ordinary author completion must not be durable Applied");
        };
        assert_eq!(
            result.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(result.from, cursor);
        assert_eq!(result.to, session.edit_cursor().unwrap());
        assert_eq!(result.to.session, cursor.session);
        assert_eq!(result.to.seq, cursor.seq + 1);
        assert_eq!(result.published_revision, published);
        assert_eq!(revision(&session), published);
        assert!(
            !session
                .session_is_fully_published(session.manifest().project_id, result.to)
                .unwrap()
        );
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
    }
    #[cfg(feature = "memory-authoring-test")]
    fn dirty_ui_command(session: &ProjectSessionHandle) -> ProjectCommand {
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Reviewed UI".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "Create published save fixture".into(),
            revision(session),
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let asset = assets.assets[0].asset;
        let document =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: "ui.widget_create".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "ui.widget_kind".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("button".into()),
                )]),
                expected_revision: Some(document.document_revision),
                dry_run: false,
            },
        }
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn author_history_and_opaque_save_use_reviewed_plans_and_original_receipts() {
        let (_temp, session, mut app) = fixture();
        let command = dirty_ui_command(&session);
        let published = revision(&session);
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command,
                label: "Review author UI".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let start = dispatch(&mut app, &session, Request::Apply { prepared: handle }).unwrap();
        let accepted = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            accepted["receipt"]["result"]["status"], "accepted_in_session",
            "{accepted}"
        );
        assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
        assert_eq!(
            session.history_state().unwrap().undo_len,
            history.undo_len + 1
        );
        for (redo, seq, undo_len, redo_len) in [
            (false, cursor.seq + 2, history.undo_len, 1),
            (true, cursor.seq + 3, history.undo_len + 1, 0),
        ] {
            let start = dispatch(
                &mut app,
                &session,
                Request::History {
                    redo,
                    expected_revision: published,
                },
            )
            .unwrap();
            let receipt = finish(&mut app, &session, start["operation"].as_str().unwrap());
            assert_eq!(
                receipt["receipt"]["result"]["status"], "accepted_in_session",
                "{receipt}"
            );
            assert_eq!(session.edit_cursor().unwrap().seq, seq);
            assert_eq!(session.history_state().unwrap().undo_len, undo_len);
            assert_eq!(session.history_state().unwrap().redo_len, redo_len);
            assert_eq!(revision(&session), published);
        }
        let expected = session.edit_cursor().unwrap();
        let before_save_history = session.history_state().unwrap();
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Review save".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(reviewed["receipt"]["state"], "completed", "{reviewed}");
        assert_eq!(
            reviewed["receipt"]["result"]["review"]["expected_edit"],
            json!(expected)
        );
        assert!(
            !reviewed["receipt"]["result"]["review"]["authorization_requirements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(session.edit_cursor().unwrap(), expected);
        assert_eq!(session.history_state().unwrap(), before_save_history);
        assert_eq!(revision(&session), published);
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(matches!(
            app.prepared[&handle].plan,
            PreparedPlan::Save { .. }
        ));
        let start = dispatch(
            &mut app,
            &session,
            Request::Apply {
                prepared: handle.clone(),
            },
        )
        .unwrap();
        let saved = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            saved["receipt"]["result"]["command"]["status"], "applied",
            "{saved}"
        );
        assert_eq!(saved["receipt"]["result"]["saved_through"], json!(expected));
        assert_eq!(session.edit_cursor().unwrap(), expected);
        assert!(revision(&session) > published);
        assert!(app.prepared.is_empty());
        assert!(dispatch(&mut app, &session, Request::Apply { prepared: handle }).is_err());
        let completed = app.take_completed_results();
        assert_eq!(completed.len(), 4);
        assert!(
            completed
                .iter()
                .all(|result| ProjectSessionHandle::ptr_eq(&result.source, &session))
        );
        assert!(
            matches!(&completed[3].result, CompletedProjectOutcome::SessionSave(save)
            if save.saved_through == expected)
        );
        eprintln!(
            "author counters: published={} -> {}, seq={} -> {}, undo={} -> {}, prepared={}, live_sources={}",
            published.value(),
            revision(&session).value(),
            cursor.seq,
            expected.seq,
            history.undo_len,
            session.history_state().unwrap().undo_len,
            app.prepared.len(),
            completed.len()
        );
    }
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn author_history_and_save_review_recheck_grants_cursor_ttl_and_budgets() {
        let (_temp, session, mut app) = fixture();
        let command = dirty_ui_command(&session);
        let published = revision(&session);
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let edit = prepare_plan(&source, command, "Seed accepted state".into(), published).unwrap();
        let CompletedProjectOutcome::SessionEdit(accepted) = edit.apply(&session).unwrap() else {
            panic!("author edit expected")
        };
        let cursor = accepted.to;
        let history = session.history_state().unwrap();
        for request in [
            Request::SaveAll {
                expected_revision: published,
            },
            Request::History {
                redo: false,
                expected_revision: published,
            },
        ] {
            let start = dispatch(&mut app, &session, request).unwrap();
            let done = app.rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let Finished::Prepared { plan: Ok(plan), .. } = &done.result else {
                panic!("expected reviewed plan")
            };
            assert!(!plan.authorization_requirements().unwrap().is_empty());
            app.tx.send(done).unwrap();
            let deny_affected =
                |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
            app.pump(
                HostContext {
                    authorize: &deny_affected,
                    ..context(&session, 0)
                },
                &mut |_| panic!("no view"),
            );
            let id = start["operation"].as_str().unwrap();
            assert!(
                matches!(&app.receipts[id].state, OperationState::Failed { error } if error.code == "permission_denied")
            );
            assert_eq!(session.edit_cursor().unwrap(), cursor);
            assert_eq!(session.history_state().unwrap(), history);
            assert_eq!(revision(&session), published);
        }
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Frozen save".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reviewed = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = reviewed["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        app.prepared.get_mut(&handle).unwrap().created = Instant::now() - Duration::from_secs(301);
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Apply {
                    prepared: handle.clone()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
        app.prepared.get_mut(&handle).unwrap().created = Instant::now();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        prepare_plan(
            &source,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: source.project },
                name: "Later".into(),
            },
            "Later author edit".into(),
            published,
        )
        .unwrap()
        .apply(&session)
        .unwrap();
        assert_eq!(
            dispatch(&mut app, &session, Request::Apply { prepared: handle })
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        let before = session.edit_cursor().unwrap();
        let start = dispatch(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SaveAll,
                label: "Budgeted save".into(),
                expected_revision: published,
            },
        )
        .unwrap();
        let reserved = app.prepared.values().map(|plan| plan.bytes).sum::<usize>();
        app.prepared.values_mut().next().unwrap().bytes += MAX_PREPARED_BYTES - reserved;
        let rejected = finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(
            rejected["receipt"]["error"]["code"], "budget_exceeded",
            "{rejected}"
        );
        assert_eq!(session.edit_cursor().unwrap(), before);
        assert_eq!(revision(&session), published);
        assert!(app.take_completed_results().is_empty());
    }
    #[test]
    fn grants_busy_capacity_and_original_scope_are_checked_before_apply() {
        let (_temp, session, mut app) = fixture();
        let rev = revision(&session);
        let start = dispatch(&mut app, &session, create_request(&session, "Denied", rev)).unwrap();
        let review = finish(&mut app, &session, start["operation"].as_str().unwrap());
        let handle = review["receipt"]["result"]["prepared"]
            .as_str()
            .unwrap()
            .to_owned();
        let authorize =
            |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
        let ctx = HostContext {
            authorize: &authorize,
            ..context(&session, 0)
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(
                &app,
                &session,
                0,
                Request::Apply {
                    prepared: handle.clone(),
                },
            ),
        };
        let error = app
            .dispatch(envelope, &ctx, &mut |_| Ok(json!({})))
            .unwrap_err();
        assert_eq!(error.code, "permission_denied");
        assert!(
            app.prepared.contains_key(&handle),
            "denial must not consume plan"
        );
        assert_eq!(revision(&session), rev);
        let ctx = HostContext {
            busy: true,
            admission: HostAdmission::default(),
            runtime_access: None,
            ..context(&session, 0)
        };
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(&app, &session, 0, create_request(&session, "Busy", rev)),
        };
        assert_eq!(
            app.dispatch(envelope, &ctx, &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "busy"
        );
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some("forged".into()),
            request: Request::State,
        };
        assert_eq!(
            app.dispatch(envelope, &context(&session, 0), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "authentication_required"
        );
        for index in 0..MAX_OPERATIONS {
            app.receipts.insert(
                index.to_string(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Pending,
                    changed: Instant::now(),
                },
            );
        }
        assert_eq!(
            dispatch(&mut app, &session, create_request(&session, "Full", rev))
                .unwrap_err()
                .code,
            "budget_exceeded"
        );
    }
    #[test]
    fn switching_session_retires_prepared_and_grant_but_retains_terminal_receipt() {
        let (_temp, session, mut app) = fixture();
        let rev = revision(&session);
        let start = dispatch(&mut app, &session, create_request(&session, "Old", rev)).unwrap();
        finish(&mut app, &session, start["operation"].as_str().unwrap());
        assert_eq!(app.prepared.len(), 1);
        let grant = app.grant.clone();
        app.pump(context(&session, 1), &mut |_| Ok(json!({})));
        assert!(app.prepared.is_empty());
        assert_ne!(app.grant, grant);
        assert!(
            app.receipts
                .contains_key(start["operation"].as_str().unwrap())
        );
    }
    #[test]
    fn peer_transport_reconnect_uses_same_host_session_without_opening_another() {
        let (_temp, session, mut app) = fixture();
        let instance = app.instance().clone();
        let client = std::thread::spawn(move || super::super::request(&instance, Request::State));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !client.is_finished() {
            app.pump(context(&session, 0), &mut |_| Ok(json!({})));
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            client.join().unwrap().unwrap()["project"],
            serde_json::to_value(session.manifest().project_id).unwrap()
        );
    }
    #[test]
    fn view_metadata_authorization_runs_before_gui_and_rechecks_exact_revision() {
        let (_temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let create = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "View".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立视图测试".into(),
            revision(&session),
        ))
        .unwrap();
        assert_eq!(create.status, cell_project::ProjectCommandStatus::Applied);
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let started = dispatch(
            &mut app,
            &session,
            Request::View {
                intent: ViewIntent::ActivateDocument { asset },
            },
        )
        .unwrap();
        assert_eq!(started["receipt"]["state"], "pending");
        let mut calls = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        let id = started["operation"].as_str().unwrap();
        while matches!(app.receipts[id].state, OperationState::Pending) {
            app.pump(context(&session, 0), &mut |intent| {
                assert!(
                    matches!(intent,ViewIntent::ActivateDocument{asset:target} if target==asset)
                );
                calls += 1;
                Ok(json!({"activated":true}))
            });
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(calls, 1);
        assert!(matches!(
            app.receipts[id].state,
            OperationState::Completed { .. }
        ));
        let second = dispatch(
            &mut app,
            &session,
            Request::View {
                intent: ViewIntent::ActivateDocument { asset },
            },
        )
        .unwrap();
        // Hold a completed authorized preflight while a GUI command advances the Head.
        let authorized = app.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let changed = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Changed".into(),
            },
            "视图授权期间修改版本".into(),
            revision(&session),
        ))
        .unwrap();
        assert_eq!(changed.status, cell_project::ProjectCommandStatus::Applied);
        app.tx.send(authorized).unwrap();
        let id = second["operation"].as_str().unwrap();
        while matches!(app.receipts[id].state, OperationState::Pending) {
            app.pump(context(&session, 0), &mut |_| {
                calls += 1;
                Ok(json!({}))
            });
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(calls, 1);
        assert!(
            matches!(&app.receipts[id].state,OperationState::Failed{error} if error.code=="revision_conflict"),
            "{:?}",
            app.receipts[id].state
        );
    }
    #[test]
    fn save_all_is_one_approved_prepare_then_apply() {
        let (temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "login".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立测试UI".into(),
            revision(&session),
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let asset = assets.assets[0].asset;
        let before =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        let edit = cell_semantics::SemanticActionRequest {
            request_id: cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
            target: cell_semantics::SemanticRef::document_path(
                "ui.widget".parse().unwrap(),
                asset.into_raw(),
                cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
            ),
            operation: "ui.widget_create".parse().unwrap(),
            arguments: std::collections::BTreeMap::from([(
                "ui.widget_kind".parse().unwrap(),
                cell_semantics::SemanticValue::Text("button".into()),
            )]),
            expected_revision: Some(before.document_revision),
            dry_run: false,
        };
        let edited = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: edit,
            },
            "测试修改UI".into(),
            before.project_revision,
        ))
        .unwrap();
        assert_eq!(
            edited.status,
            cell_project::ProjectCommandStatus::Applied,
            "{edited:?}"
        );
        assert!(
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap()
                .dirty
        );
        let rev = revision(&session);
        let started = dispatch(
            &mut app,
            &session,
            Request::SaveAll {
                expected_revision: rev,
            },
        )
        .unwrap();
        let result = finish(&mut app, &session, started["operation"].as_str().unwrap());
        let saved = &result["receipt"]["result"];
        assert_eq!(
            saved.get("command").unwrap_or(saved)["status"],
            "applied",
            "{result}"
        );
        assert!(
            app.prepared.is_empty(),
            "save must execute instead of handing out a new plan"
        );
        assert_eq!(app.take_completed_results().len(), 1);
        assert!(
            !pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap()
                .dirty
        );
        let observed =
            pollster::block_on(session.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        assert_eq!(
            observed
                .snapshot
                .nodes
                .iter()
                .filter(|node| node.description.as_deref() == Some("Button"))
                .count(),
            1
        );
        let bytes = std::fs::read(
            temp.path()
                .join("Automation.cell")
                .join("Content")
                .join(assets.assets[0].relative_path.as_str()),
        )
        .unwrap();
        let decoded = ui_editor::UiProjectAdapter::new()
            .decode_layout(&bytes)
            .unwrap();
        assert_eq!(
            decoded
                .nodes
                .values()
                .filter(|node| node.tag == "Button")
                .count(),
            1
        );
        drop(app);
        drop(session);
        let reopened = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .open_project(
                    ProjectLocator::DesktopPath(temp.path().join("Automation.cell")),
                    cell_project::ProjectAccessMode::ReadOnly,
                ),
        )
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let after =
            pollster::block_on(reopened.query_domain(cell_project::ProjectDomainQuery::new(asset)))
                .unwrap();
        assert!(!after.dirty);
        assert_eq!(after.snapshot.nodes.len(), observed.snapshot.nodes.len());
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn disconnected_client_does_not_cancel_write_and_duplicate_id_never_replays() {
        let temp = tempfile::tempdir().unwrap();
        use cell_project::ProjectStoreProvider;
        let session = pollster::block_on(
            cell_project::DesktopProjectStoreProvider::with_user_state_root(
                temp.path().join("state"),
            )
            .create_project(cell_project::ProjectCreateRequest {
                name: "Disconnect".into(),
                locator: Some(cell_project::ProjectLocator::DesktopPath(
                    temp.path().join("Disconnect.cell"),
                )),
            }),
        )
        .unwrap();
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let ctx = || HostContext {
            session: Some(session.clone()),
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        };
        let command = cell_project::ProjectCommand::CreateFolder {
            parent: cell_project::ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Disconnected".into(),
        };
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let plan = prepare_plan(&source, command.clone(), "断连测试".into(), revision).unwrap();
        let handle = uuid::Uuid::new_v4().to_string();
        app.prepared.insert(
            handle.clone(),
            Prepared {
                bytes: 0,
                generation: 0,
                operation: "command.prepare.create".into(),
                source,
                plan,
                created: Instant::now(),
            },
        );
        let id = uuid::Uuid::new_v4().to_string();
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(&app, &session, 0, Request::Apply { prepared: handle }),
        };
        let mut socket = std::os::unix::net::UnixStream::connect(&app.instance().socket).unwrap();
        let mut bytes = serde_json::to_vec(&envelope).unwrap();
        bytes.push(b'\n');
        socket.write_all(&bytes).unwrap();
        let accepted_deadline = Instant::now() + Duration::from_secs(5);
        while !app.receipts.contains_key(&id) {
            app.pump(ctx(), &mut |_| Ok(json!({})));
            assert!(Instant::now() < accepted_deadline);
            std::thread::yield_now();
        }
        // The one-envelope server may already close its side after admitting the write.
        if let Err(error) = socket.shutdown(std::net::Shutdown::Both) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotConnected,
                "unexpected disconnect failure: {error}"
            );
        }
        drop(socket);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.pump(ctx(), &mut |_| Ok(json!({})));
            if app
                .receipts
                .get(&id)
                .is_some_and(|receipt| !matches!(receipt.state, OperationState::Pending))
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        let completed = app.take_completed_results();
        #[cfg(not(feature = "memory-authoring-test"))]
        assert!(matches!(&completed[0].result,
            CompletedProjectOutcome::Command(result)
                if result.status == cell_project::ProjectCommandStatus::Applied));
        #[cfg(feature = "memory-authoring-test")]
        assert!(
            matches!(&completed[0].result, CompletedProjectOutcome::SessionEdit(result)
            if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession)
        );
        let repeat = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: id.clone(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: checked_test_request(
                &app,
                &session,
                0,
                Request::Prepare {
                    command,
                    label: "不会重放".into(),
                    expected_revision: revision,
                },
            ),
        };
        assert_eq!(
            app.dispatch(repeat, &ctx(), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "already_submitted"
        );
        assert_eq!(session.history_state().unwrap().undo_len, 1);
    }
    #[test]
    fn unknown_provider_outcomes_and_pending_receipts_are_not_expired() {
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        for (id, state) in [
            (
                "unknown",
                OperationState::Failed {
                    error: BridgeError::new("unknown", "write outcome unknown"),
                },
            ),
            ("pending", OperationState::Pending),
            ("completed", OperationState::Completed { result: json!({}) }),
        ] {
            app.receipts.insert(
                id.into(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state,
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
        }
        app.pump(
            HostContext {
                session: None,
                session_generation: 0,
                state: json!({}),
                busy: false,
                admission: HostAdmission::default(),
                runtime_access: None,
                authorize: &|_, _| false,
            },
            &mut |_| Ok(json!({})),
        );
        assert!(app.receipts.contains_key("unknown"));
        assert!(app.receipts.contains_key("pending"));
        assert!(!app.receipts.contains_key("completed"));
    }
}

#[cfg(test)]
mod behavior_policy_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    #[test]
    fn single_behavior_properties_and_external_fragments_are_excluded() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset = ids.generate::<db::AssetId>();
        let root = ui_editor::UiProjectAdapter::initial_root(asset);
        let command = |operation: &str,
                       arguments: std::collections::BTreeMap<
            cell_semantics::SemanticName,
            cell_semantics::SemanticValue,
        >| cell_project::ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: cell_semantics::SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: operation.parse().unwrap(),
                arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        };
        for property in [
            "attribute.bind",
            "attribute.bind:text",
            "attribute.onClick",
            "attribute.command",
            "attribute.command-id",
        ] {
            let edit = command(
                "ui.property_set",
                std::collections::BTreeMap::from([(
                    "ui.property_name".parse().unwrap(),
                    cell_semantics::SemanticValue::Text(property.into()),
                )]),
            );
            assert_eq!(validate_command(&edit).unwrap_err().code, "unsupported");
        }
        let text = command(
            "ui.property_set",
            std::collections::BTreeMap::from([(
                "ui.property_name".parse().unwrap(),
                cell_semantics::SemanticValue::Text("attribute.text".into()),
            )]),
        );
        assert!(validate_command(&text).is_ok());
        let paste = command(
            "ui.widget_paste",
            std::collections::BTreeMap::from([(
                "ui.fragment".parse().unwrap(),
                cell_semantics::SemanticValue::Text("{}".into()),
            )]),
        );
        assert_eq!(validate_command(&paste).unwrap_err().code, "unsupported");
    }
}

#[cfg(test)]
mod acknowledgement_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCreateRequest, ProjectEntryRef,
        ProjectLocator, ProjectRevision, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation) {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Ack".into(),
                    locator: Some(ProjectLocator::DesktopPath(temp.path().join("Ack.cell"))),
                }),
        )
        .unwrap();
        (temp, session, Automation::start(Arc::new(|| {})).unwrap())
    }
    fn context(session: &ProjectSessionHandle, generation: u64) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        }
    }
    fn dispatch(app: &mut Automation, session: &ProjectSessionHandle, request: Request) -> Reply {
        let request = checked_test_request(app, session, 0, request);
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: uuid::Uuid::new_v4().to_string(),
            grant: Some(app.grant.clone()),
            request,
        };
        app.dispatch(envelope, &context(session, 0), &mut |_| Ok(json!({})))
    }
    fn run(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        request: Request,
    ) -> (String, Value) {
        let start = dispatch(app, session, request).unwrap();
        let id = start["operation"].as_str().unwrap().to_owned();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.pump(context(session, 0), &mut |_| Ok(json!({})));
            let result = dispatch(
                app,
                session,
                Request::Operation {
                    operation: id.clone(),
                },
            )
            .unwrap();
            if result["receipt"]["state"] != "pending" {
                assert_eq!(result["receipt"]["state"], "completed", "{result}");
                return (id, result["receipt"]["result"].clone());
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
    fn ack(app: &mut Automation, session: &ProjectSessionHandle, id: &str) {
        let result = dispatch(
            app,
            session,
            Request::OperationAck {
                operation: id.into(),
            },
        )
        .unwrap();
        assert_eq!(result["acknowledged"], true);
    }
    #[test]
    fn acknowledge_releases_payload_is_idempotent_and_keeps_original_deadline() {
        let (_temp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        let terminal_at = Instant::now() - Duration::from_secs(599);
        app.receipts.insert(id.clone(),Receipt{bytes:100000,generation:0,state:OperationState::Completed{result:json!({"command_id":"projectcmd:original","status":"applied","revision":7,"secret_payload":"removed","prepared":"not-returned"})},changed:terminal_at});
        ack(&mut app, &session, &id);
        assert!(!app.receipts.contains_key(&id));
        assert_eq!(app.tombstones[&id].terminal_at, terminal_at);
        ack(&mut app, &session, &id);
        assert_eq!(app.tombstones[&id].terminal_at, terminal_at);
        assert_eq!(app.receipts.len(), 0);
        let lookup = dispatch(
            &mut app,
            &session,
            Request::Operation {
                operation: id.clone(),
            },
        )
        .unwrap();
        assert_eq!(lookup["receipt"]["state"], "acknowledged");
        assert!(!lookup.to_string().contains("secret_payload"));
        assert!(!lookup.to_string().contains("not-returned"));
        app.tombstones.get_mut(&id).unwrap().terminal_at =
            Instant::now() - Duration::from_secs(601);
        app.pump(context(&session, 0), &mut |_| Ok(json!({})));
        assert_eq!(
            dispatch(&mut app, &session, Request::Operation { operation: id }).unwrap()["receipt"]
                ["state"],
            "acknowledged"
        );
    }
    #[test]
    fn pending_unknown_and_uncertain_outcomes_cannot_be_acknowledged() {
        let (_temp, session, mut app) = fixture();
        let mut states = vec![OperationState::Pending, OperationState::Unknown];
        for code in [
            "unknown",
            "recovery_required",
            "faulted_session",
            "storage_unavailable",
            "transport",
        ] {
            states.push(OperationState::Failed {
                error: BridgeError::new(code, "not definite"),
            });
        }
        for (index, state) in states.into_iter().enumerate() {
            let id = index.to_string();
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state,
                    changed: Instant::now(),
                },
            );
            assert_eq!(
                dispatch(
                    &mut app,
                    &session,
                    Request::OperationAck {
                        operation: id.clone()
                    }
                )
                .unwrap_err()
                .code,
                "not_terminal"
            );
            assert!(app.receipts.contains_key(&id));
        }
        assert!(app.tombstones.is_empty());
    }
    #[test]
    fn encoded_rejected_project_results_with_recovery_diagnostics_cannot_ack_or_expire() {
        let (_temp, session, mut app) = fixture();
        let history = cell_project::ProjectHistoryState::default();
        for (index, code) in [
            cell_project::ProjectErrorCode::RecoveryRequired,
            cell_project::ProjectErrorCode::FaultedSession,
        ]
        .into_iter()
        .enumerate()
        {
            let result = cell_project::ProjectCommandResult {
                command_id: cell_id::SystemIdGenerator.generate(),
                status: cell_project::ProjectCommandStatus::Rejected,
                revision: ProjectRevision::INITIAL,
                diff: cell_project::ProjectDiff::empty(ProjectRevision::INITIAL, history),
                history,
                diagnostics: vec![cell_project::ProjectDiagnostic::new(
                    code,
                    "recover before determining write outcome",
                )],
            };
            let encoded = serde_json::to_value(result).unwrap();
            assert_eq!(encoded["status"], "rejected");
            let id = format!("recovery_{index}");
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Completed { result: encoded },
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
            assert_eq!(
                dispatch(
                    &mut app,
                    &session,
                    Request::OperationAck {
                        operation: id.clone()
                    }
                )
                .unwrap_err()
                .code,
                "not_terminal"
            );
        }
        for code in ["unknown", "transport", "storage_unavailable"] {
            let id = format!("diagnostic_{code}");
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Completed {
                        result: json!({"status":"rejected","diagnostics":[{"code":code}]}),
                    },
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
            assert_eq!(
                dispatch(&mut app, &session, Request::OperationAck { operation: id })
                    .unwrap_err()
                    .code,
                "not_terminal"
            );
        }
        app.pump(context(&session, 0), &mut |_| Ok(json!({})));
        assert_eq!(app.receipts.len(), 5);
        assert!(app.tombstones.is_empty());
        let safe = OperationState::Completed {
            result: json!({"status":"rejected","diagnostics":[{"code":"permission_denied"}]}),
        };
        assert!(is_acknowledgeable(&safe));
    }
    #[test]
    fn oversized_typed_receipt_keeps_known_applied_proof_and_true_uncertain_source() {
        let (_temporary, session, mut app) = fixture();
        for (status, code, certain) in [
            (
                cell_project::ProjectCommandStatus::Applied,
                cell_project::ProjectErrorCode::OperationFailed,
                true,
            ),
            (
                cell_project::ProjectCommandStatus::Rejected,
                cell_project::ProjectErrorCode::RecoveryRequired,
                false,
            ),
        ] {
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            let id = uuid::Uuid::new_v4().to_string();
            let result = cell_project::ProjectCommandResult {
                command_id: cell_id::SystemIdGenerator.generate(),
                status,
                revision: source.published_revision,
                diff: cell_project::ProjectDiff {
                    from_revision: source.published_revision,
                    to_revision: source.published_revision,
                    changes: Vec::new(),
                    history: Default::default(),
                },
                history: Default::default(),
                diagnostics: vec![cell_project::ProjectDiagnostic::new(
                    code,
                    "x".repeat(MAX_RESULT_BYTES),
                )],
            };
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state: OperationState::Pending,
                    changed: Instant::now(),
                },
            );
            app.in_flight = true;
            app.mutating = true;
            app.tx
                .send(Completion {
                    id: id.clone(),
                    project: source.project,
                    generation: 0,
                    operation: "project.save_all".into(),
                    result: Finished::Project {
                        source,
                        result: Ok(CompletedProjectOutcome::Command(result)),
                    },
                })
                .unwrap();
            app.pump(context(&session, 0), &mut |_| panic!("no view"));
            let state = &app.receipts[&id].state;
            let OperationState::Completed { result } = state else {
                panic!("typed Core outcome must retain its known proof")
            };
            assert_eq!(result["result_body_omitted"], true);
            assert_eq!(result["complete_diff"], false);
            assert_eq!(result["retry_safe"], false);
            assert_eq!(result["known_core_outcome"], certain);
            assert!(encode_bounded(state, 4096).is_ok());
            assert_eq!(is_acknowledgeable(state), certain);
            assert_eq!(app.unresolved_sources.contains_key(&id), !certain);
            let completed = app.take_completed_results();
            assert_eq!(
                completed.len(),
                1,
                "Host still consumes the complete original typed receipt"
            );
            let CompletedProjectOutcome::Command(typed) = &completed[0].result else {
                panic!("original outcome changed")
            };
            assert_eq!(typed.status, status);
            assert_eq!(typed.diagnostics[0].message.len(), MAX_RESULT_BYTES);
            if certain {
                app.acknowledge(&id, 0).unwrap();
                assert_eq!(
                    app.tombstones[&id].summary["result_body_omitted"], true,
                    "acknowledgment must not turn incomplete delivery into full success"
                );
                assert_eq!(app.tombstones[&id].summary["complete_diff"], false);
            } else {
                assert_eq!(app.acknowledge(&id, 0).unwrap_err().code, "not_terminal");
                assert!(ProjectSessionHandle::ptr_eq(
                    &app.unresolved_sources[&id].session,
                    &session
                ));
            }
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn discard_requires_nonempty_full_project_grant_before_core_noop_or_write() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let before = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let grant = |_: &str, requirements: &[AuthorizationRequirement]| requirements.is_empty();
        let request = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: app.instance().instance.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Checked {
                expected_context: source.context(&app.instance().instance),
                request: Box::new(Request::DiscardAll {
                    expected_revision: source.published_revision,
                }),
            },
        };
        let error = app
            .dispatch(
                request,
                &HostContext {
                    authorize: &grant,
                    ..context(&session, 0)
                },
                &mut |_| panic!("no view"),
            )
            .unwrap_err();
        assert_eq!(error.code, "permission_denied");
        assert_eq!(session.edit_cursor().unwrap(), before);
        assert_eq!(session.history_state().unwrap(), history);
        assert!(app.receipts.is_empty());
        assert!(app.take_completed_results().is_empty());
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn unknown_save_reconciliation_never_freezes_a_new_candidate_or_clears_failed_proof() {
        let (_temporary, session, mut app) = fixture();
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let original_context = source.context(&app.instance().instance);
        let cursor = source.author_cursor.unwrap();
        let published = source.published_revision;
        let mut retained = source;
        retained.original_write = Some(OriginalWrite::Save {
            command_id: cell_id::SystemIdGenerator.generate(),
            scope: cell_project::ProjectSessionSaveScope::Project,
            label: "Original lost provider reply".into(),
            requirements: Vec::new(),
        });
        let original = uuid::Uuid::new_v4().to_string();
        app.unresolved_sources.insert(original.clone(), retained);
        app.receipts.insert(
            original.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Unknown,
                changed: Instant::now(),
            },
        );
        let history = session.history_state().unwrap();
        let missing = app.dispatch(
            Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: app.instance().instance.clone(),
                grant: Some(app.grant.clone()),
                request: Request::RecoveryReconcile {
                    operation: original.clone(),
                },
            },
            &context(&session, 0),
            &mut |_| panic!("no view"),
        );
        assert_eq!(missing.unwrap_err().code, "context_required");
        let started = app
            .dispatch(
                Envelope {
                    schema_id: REQUEST_SCHEMA_ID.into(),
                    version: PROTOCOL_VERSION,
                    request_id: uuid::Uuid::new_v4().to_string(),
                    instance: app.instance().instance.clone(),
                    grant: Some(app.grant.clone()),
                    request: Request::Checked {
                        expected_context: original_context,
                        request: Box::new(Request::RecoveryReconcile {
                            operation: original.clone(),
                        }),
                    },
                },
                &context(&session, 0),
                &mut |_| panic!("no view"),
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let done = loop {
            app.pump(context(&session, 0), &mut |_| panic!("no view"));
            let done = dispatch(
                &mut app,
                &session,
                Request::Operation {
                    operation: started["operation"].as_str().unwrap().into(),
                },
            )
            .unwrap();
            if done["receipt"]["state"] != "pending" {
                break done;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert_eq!(done["receipt"]["state"], "failed", "{done}");
        assert_eq!(done["receipt"]["error"]["code"], "recovery_required");
        assert!(app.unresolved_sources.contains_key(&original));
        assert!(matches!(
            app.receipts[&original].state,
            OperationState::Unknown
        ));
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(
            cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation
            ),
            published
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert!(app.take_completed_results().is_empty());
    }

    #[test]
    fn nested_save_unknowns_retain_original_source_and_never_allow_ack_or_retry() {
        let (_temp, session, mut app) = fixture();
        for code in [
            "unknown",
            "transport",
            "storage_unavailable",
            "recovery_required",
            "faulted_session",
        ] {
            let id = uuid::Uuid::new_v4().to_string();
            let source = SourceLease::capture(session.clone(), 0).unwrap();
            let state = OperationState::Completed {
                result: json!({
                    "command":{"status":"rejected","diagnostics":[{"code":code}]},
                    "saved_through":{"session":"retained","seq":1},
                }),
            };
            assert!(!is_acknowledgeable(&state));
            app.unresolved_sources.insert(id.clone(), source);
            app.receipts.insert(
                id.clone(),
                Receipt {
                    bytes: 0,
                    generation: 0,
                    state,
                    changed: Instant::now() - Duration::from_secs(601),
                },
            );
            assert_eq!(app.acknowledge(&id, 0).unwrap_err().code, "not_terminal");
            let envelope = Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                instance: app.instance().instance.clone(),
                request_id: id.clone(),
                grant: Some(app.grant.clone()),
                request: checked_test_request(
                    &app,
                    &session,
                    0,
                    Request::SaveAll {
                        expected_revision: ProjectRevision::INITIAL,
                    },
                ),
            };
            assert_eq!(
                app.dispatch(envelope, &context(&session, 0), &mut |_| panic!("no view"))
                    .unwrap_err()
                    .code,
                "already_submitted"
            );
        }
        app.pump(context(&session, 0), &mut |_| panic!("no view"));
        assert_eq!(app.receipts.len(), 5);
        assert_eq!(app.unresolved_sources.len(), 5);
        assert!(
            app.has_unresolved_project_results(),
            "close must retain indeterminate original writes"
        );
        assert!(
            app.unresolved_sources
                .values()
                .all(|source| ProjectSessionHandle::ptr_eq(&source.session, &session))
        );
        assert!(app.tombstones.is_empty());
    }
    #[test]
    fn tombstones_reject_old_ids_across_generations_without_disclosing_payload() {
        let (_temp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Completed {
                    result: json!({"revision":99,"secret":"hidden"}),
                },
                changed: Instant::now(),
            },
        );
        ack(&mut app, &session, &id);
        app.pump(context(&session, 1), &mut |_| Ok(json!({})));
        for request in [
            Request::Operation {
                operation: id.clone(),
            },
            Request::OperationAck {
                operation: id.clone(),
            },
        ] {
            let envelope = Envelope {
                schema_id: crate::automation::protocol::REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                instance: app.instance().instance.clone(),
                request_id: uuid::Uuid::new_v4().to_string(),
                grant: Some(app.grant.clone()),
                request,
            };
            let error = app
                .dispatch(envelope, &context(&session, 1), &mut |_| Ok(json!({})))
                .unwrap_err();
            assert_eq!(error.code, "instance_changed");
            assert!(!error.message.contains("hidden"));
        }
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: id.clone(),
            grant: Some(app.grant.clone()),
            request: Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        };
        assert_eq!(
            app.dispatch(envelope, &context(&session, 1), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "already_submitted"
        );
        assert!(!app.has_work());
    }
    #[test]
    fn admission_reserves_tombstones_and_backpressure_cannot_block_existing_ack() {
        let (_temp, session, mut app) = fixture();
        for index in 0..MAX_TOMBSTONES - 1 {
            app.tombstones.insert(
                index.to_string(),
                Tombstone {
                    generation: 0,
                    acknowledged: true,
                    terminal_at: Instant::now(),
                    summary: json!({}),
                },
            );
        }
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Completed { result: json!({}) },
                changed: Instant::now(),
            },
        );
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Catalog {
                    query: cell_project::ProjectAssetQuery::new(session.manifest().project_id)
                }
            )
            .unwrap_err()
            .code,
            "budget_exceeded"
        );
        ack(&mut app, &session, &id);
        assert_eq!(app.tombstones.len(), MAX_TOMBSTONES);
        assert!(app.receipts.is_empty());
    }
    #[test]
    fn uuid_aliases_cannot_replay_acked_operations_and_summary_is_bounded() {
        let (_temp, session, mut app) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        app.receipts.insert(id.clone(),Receipt{bytes:0,generation:0,state:OperationState::Completed{result:json!({"status":"\n".repeat(128),"command_id":"\r".repeat(128),"private":"payload"})},changed:Instant::now()});
        ack(&mut app, &session, &id);
        assert!(encode_bounded(&app.tombstones[&id].summary, MAX_TOMBSTONE_SUMMARY_BYTES).is_ok());
        let envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            instance: app.instance().instance.clone(),
            request_id: id.to_uppercase(),
            grant: Some(app.grant.clone()),
            request: Request::Catalog {
                query: cell_project::ProjectAssetQuery::new(session.manifest().project_id),
            },
        };
        assert_eq!(
            app.dispatch(envelope, &context(&session, 0), &mut |_| Ok(json!({})))
                .unwrap_err()
                .code,
            "already_submitted"
        );
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::OperationAck {
                    operation: id.to_uppercase()
                }
            )
            .unwrap()["acknowledged"],
            true
        );
    }
    #[test]
    fn bridge_entrypoint_query_and_prepared_write_use_registered_policy_and_original_revision() {
        let (_temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        session
            .register_entrypoint_policy(cell_project::ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![db::AssetKind::Custom("ui".into())],
            })
            .unwrap();
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Main".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立入口测试".into(),
            revision,
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let (id, review) = run(
            &mut app,
            &session,
            Request::Prepare {
                command: ProjectCommand::SetEntrypoint {
                    role: "main".into(),
                    asset: Some(asset),
                },
                label: "公开命令设置main".into(),
                expected_revision: created.revision,
            },
        );
        ack(&mut app, &session, &id);
        let (id, result) = run(
            &mut app,
            &session,
            Request::Apply {
                prepared: review["prepared"].as_str().unwrap().to_owned(),
            },
        );
        ack(&mut app, &session, &id);
        assert_eq!(
            result["status"],
            if cfg!(feature = "memory-authoring-test") {
                "accepted_in_session"
            } else {
                "applied"
            }
        );
        let published = result
            .get("published_revision")
            .unwrap_or(&result["revision"])
            .clone();
        let (id, entry) = run(
            &mut app,
            &session,
            Request::Entrypoint {
                query: cell_project::ProjectEntrypointQuery {
                    project: session.manifest().project_id,
                    expected_revision: ProjectRevision::new(published.as_u64().unwrap()),
                    role: "main".into(),
                },
            },
        );
        ack(&mut app, &session, &id);
        assert_eq!(
            entry["entry"]["asset"],
            serde_json::to_value(asset).unwrap()
        );
        assert_eq!(entry["project_revision"], published);
        assert_eq!(entry["policy"]["allowed_kinds"], json!([{"custom":"ui"}]));
    }
    #[test]
    fn five_hundred_query_prepare_apply_cycles_with_ack_keep_active_slots_free() {
        let (_temp, session, mut app) = fixture();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        let revision = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap()
        .project_revision;
        let created = pollster::block_on(session.execute_command_at_revision(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Counter".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "建立ack压力测试资源".into(),
            revision,
        ))
        .unwrap();
        assert_eq!(created.status, cell_project::ProjectCommandStatus::Applied);
        let asset = pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
            session.manifest().project_id,
        )))
        .unwrap()
        .assets[0]
            .asset;
        let mut consumed = None;
        for index in 0..500 {
            let (query_id, query) = run(
                &mut app,
                &session,
                Request::Query {
                    query: cell_project::ProjectDomainQuery::new(asset),
                },
            );
            ack(&mut app, &session, &query_id);
            let target: cell_semantics::SemanticRef = serde_json::from_value(
                query["snapshot"]["nodes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|node| node["reference"]["kind"] == "ui.widget")
                    .unwrap()["reference"]
                    .clone(),
            )
            .unwrap();
            let request = cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: target.clone(),
                operation: "ui.properties_set".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "ui.edits".parse().unwrap(),
                    cell_semantics::SemanticValue::List(vec![
                        cell_semantics::SemanticValue::Object(std::collections::BTreeMap::from([
                            (
                                "ui.node".parse().unwrap(),
                                cell_semantics::SemanticValue::Reference(Box::new(target.clone())),
                            ),
                            (
                                "ui.property_name".parse().unwrap(),
                                cell_semantics::SemanticValue::Text("name".into()),
                            ),
                            (
                                "ui.property_value".parse().unwrap(),
                                cell_semantics::SemanticValue::Text(format!("iteration_{index}")),
                            ),
                        ])),
                    ]),
                )]),
                expected_revision: Some(query["document_revision"].as_u64().unwrap()),
                dry_run: false,
            };
            let (prepared_id, review) = run(
                &mut app,
                &session,
                Request::Prepare {
                    command: ProjectCommand::ApplySemanticAction { asset, request },
                    label: format!("连续确认第{index}次"),
                    expected_revision: ProjectRevision::new(
                        query["project_revision"].as_u64().unwrap(),
                    ),
                },
            );
            let handle = review["prepared"].as_str().unwrap().to_owned();
            ack(&mut app, &session, &prepared_id);
            let (applied_id, applied) = run(
                &mut app,
                &session,
                Request::Apply {
                    prepared: handle.clone(),
                },
            );
            assert_eq!(
                applied["status"],
                if cfg!(feature = "memory-authoring-test") {
                    "accepted_in_session"
                } else {
                    "applied"
                }
            );
            ack(&mut app, &session, &applied_id);
            consumed = Some(handle);
            assert!(app.receipts.is_empty());
            assert!(app.prepared.is_empty());
            let results = app.take_completed_results();
            assert_eq!(results.len(), 1);
        }
        assert_eq!(app.tombstones.len(), 1500);
        assert_eq!(
            dispatch(
                &mut app,
                &session,
                Request::Apply {
                    prepared: consumed.unwrap()
                }
            )
            .unwrap_err()
            .code,
            "unknown"
        );
    }
}

#[cfg(test)]
#[path = "tests/hosted_behavior_protocol_tests.rs"]
mod hosted_behavior_protocol_tests;

#[cfg(test)]
#[path = "tests/m7_protocol_tests.rs"]
mod m7_protocol_tests;

#[cfg(test)]
mod p4_context_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn equal_generation_cannot_substitute_another_current_project() {
        let expected = SystemIdGenerator.generate();
        assert!(require_runtime_delivery_project(expected, expected).is_ok());
        assert_eq!(
            require_runtime_delivery_project(expected, SystemIdGenerator.generate())
                .unwrap_err()
                .code,
            "instance_changed"
        );
    }
    #[test]
    fn p4_capabilities_report_the_actual_private_operation_grant() {
        let ctx = HostContext {
            session: None,
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|operation, _| operation == "run.observe",
        };
        let capabilities = host_capabilities(&ctx);
        for (name, ..) in super::super::schema::debug_inspection_inputs() {
            assert_eq!(capabilities["operation_grants"][name], false);
        }
        assert_eq!(capabilities["operation_grants"]["run.observe"], true);
        assert_eq!(capabilities["write_enabled"], false);
    }
}

#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "result_guard_runtime_tests.rs"]
mod result_guard_runtime_tests;
