//! Real Session publication and exact UI metadata-callpoint faults; never fake Applied.
#![cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
use super::*;
use cell_project::*;
use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

thread_local! { static UI_METADATA_CALL:Cell<bool> = const {Cell::new(false)}; }
pub(super) fn at_ui_metadata<T>(read: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            UI_METADATA_CALL.with(|flag| flag.set(self.0));
        }
    }
    let previous = UI_METADATA_CALL.with(|flag| flag.replace(true));
    let _restore = Restore(previous);
    read()
}
#[derive(Clone, Debug)]
struct Saved {
    asset: AssetId,
    id: ProjectCommandId,
    revision: ProjectRevision,
    cursor: ProjectEditCursor,
    status: ProjectCommandStatus,
}
#[derive(Default)]
struct Observations {
    saves: Vec<Saved>,
    target: Option<(AssetId, ProjectRevision)>,
    inject: Option<ProjectSessionErrorCode>,
    remaining: usize,
    callpoint_reads: usize,
    injected: usize,
    reader_remaining: usize,
    reader_reads: usize,
    last_result: Option<ProjectSessionSaveResult>,
}
struct Probe {
    inner: ProjectSessionHandle,
    state: Arc<Mutex<Observations>>,
}
macro_rules! forward {
        ($(
            $(#[$attribute:meta])*
            fn $name:ident $(<$generic:lifetime>)? (
                &$($borrow:lifetime)? self $(, $argument:ident: $type:ty)* $(,)?
            ) -> $result:ty;
        )*) => {
            $(
                $(#[$attribute])*
                fn $name $(<$generic>)? (
                    &$($borrow)? self $(, $argument: $type)*
                ) -> $result {
                    self.inner.$name($($argument),*)
                }
            )*
        };
    }

impl ProjectSessionQueryPort for Probe {
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.metadata(project, asset, revision, cursor, max_bytes)
    }
    forward! {
        fn authorize_asset_views(&self, project: db::ProjectId, assets: &[db::AssetId], revision: ProjectRevision) -> Result<(), ProjectSessionPortError>;
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        fn session_is_fully_published(&self, project: db::ProjectId, cursor: ProjectEditCursor) -> Result<bool, ProjectSessionPortError>;
        #[cfg(feature = "memory-authoring-test")]
        #[cfg(feature = "memory-authoring-test")]
        fn recovery_candidates(&self) -> ProjectSessionFuture<'_, Vec<cell_project::session_recovery::RecoveryCandidate>>;
        #[cfg(feature = "memory-authoring-test")]
        fn reconcile_session_recovery(&self, request: cell_project::session_recovery::RecoveryReconciliationRequest) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
        fn resource_package_companions(&self, assets: &[db::AssetId], revision: ProjectRevision) -> Result<Vec<db::AssetId>, ProjectSessionPortError>;
        fn read_saved_author_document(&self, request: ProjectSavedAuthorDocumentRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument>;
        fn read_resource_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
        fn read_asset_metadata(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision) -> ProjectSessionFuture<'_, AuthorizedAssetEntry>;
        fn query_assets(&self, request: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage>;
        fn query_domain(&self, request: ProjectDomainQuery) -> ProjectSessionFuture<'_, ProjectDomainView>;
        fn query_entrypoint(&self, query: ProjectEntrypointQuery) -> ProjectSessionFuture<'_, ProjectEntrypointView>;
        fn manifest(&self) -> &db::ProjectManifest;
        fn query_project_settings(&self, query: ProjectSettingsQuery) -> ProjectSessionFuture<'_, ProjectSettingsView>;
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError>;
        fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
        fn current_browser_snapshot(&self, location: Option<&ProjectEntryRef>) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError>;
    }

    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        self.inner.read_author_document(request, context)
    }
}

impl ProjectSessionAdapterPort for Probe {
    forward! {
        fn configure_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
        fn register_entrypoint_policy(&self, policy: ProjectEntrypointPolicy) -> Result<(), ProjectSessionPortError>;
        fn register_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError>;
    }
}

impl ProjectSessionCommandPort for Probe {
    fn save_document_session_edits(
        &self,
        id: ProjectCommandId,
        asset: AssetId,
        label: String,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionSaveResult> {
        self.document_save(id, asset, label, revision, cursor)
    }
    forward! {
        fn prepare_session_edit(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectPreparedSessionEdit>;
        fn apply_prepared_session_edit(&self, plan: ProjectPreparedSessionEdit) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
        fn accept_session_edit_receipt(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditReceipt>;
        fn apply_prepared_session_edit_receipt(&self, plan: ProjectPreparedSessionEdit) -> ProjectSessionFuture<'_, ProjectSessionEditReceipt>;
        fn execute_command_at_revision(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectCommandResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn accept_session_edit(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn accept_prepared_session_edit(&self, plan: ProjectPreparedCommand, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
        #[cfg(feature = "memory-authoring-test")]
        fn save_all_session_edits(&self, id: ProjectCommandId, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionSaveResult>;
        #[cfg(feature = "memory-authoring-test")]
        #[cfg(feature = "memory-authoring-test")]
        fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64>;
        #[cfg(feature = "memory-authoring-test")]
        fn restore_session_recovery(&self, paths: Vec<cell_storage::VirtualPath>) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
        fn begin_import(&self, budget: ImportBudget, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ImportRun>;
        fn stage_import_blob<'a>(&'a self, run: &'a ImportRun, bytes: &'a [u8], context: OperationContext) -> ProjectSessionFuture<'a, StagedBlob>;
        fn seal_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, SealedImport>;
        fn cancel_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, ()>;
        fn prepare_import_graph(&self, seal: SealedImport, graph: ImportCandidateGraph, destination: ProjectEntryRef, label: String, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
        fn prepare_command(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
        fn apply_prepared(&self, plan: ProjectPreparedCommand) -> ProjectSessionFuture<'_, ProjectCommandResult>;
        fn execute_command<'a>(&'a self, command: ProjectCommand, label: String) -> ProjectSessionFuture<'a, ProjectCommandResult>;
    }
}

impl ProjectSessionExternalPort for Probe {
    forward! {
        fn poll_external_changes(&self) -> Result<ProjectSessionExternalState, ProjectSessionPortError>;
        fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, ExternalChangePlan>;
        fn apply_external_changes(&self, plan: ExternalChangePlan, resolutions: BTreeMap<String, ExternalChangeResolution>) -> ProjectSessionFuture<'_, ProjectCommandResult>;
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
    }
}
impl Probe {
    fn arm(
        &self,
        asset: AssetId,
        revision: ProjectRevision,
        code: ProjectSessionErrorCode,
        remaining: usize,
    ) {
        let mut s = self.state.lock().unwrap();
        s.target = Some((asset, revision));
        s.inject = Some(code);
        s.remaining = remaining;
    }
}
impl Probe {
    fn metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        if UI_METADATA_CALL.with(Cell::get) {
            let mut s = self.state.lock().unwrap();
            s.callpoint_reads += 1;
            if s.target == Some((asset, revision)) && s.remaining > 0 {
                s.remaining -= 1;
                s.injected += 1;
                return Err(ProjectSessionPortError::new(
                    s.inject.unwrap(),
                    "UI publication metadata injected",
                    "one correlated metadata read fault",
                ));
            }
        }
        {
            let mut s = self.state.lock().unwrap();
            if s.target == Some((asset, revision)) && s.injected > 0 {
                s.reader_reads += 1;
                if s.reader_remaining > 0 {
                    s.reader_remaining -= 1;
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "UI handoff read injected",
                        "bounded read remains Busy",
                    ));
                }
            }
        }
        self.inner
            .session_author_image(project, asset, revision, cursor, max_bytes)
    }
    fn document_save(
        &self,
        id: ProjectCommandId,
        asset: AssetId,
        label: String,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionSaveResult> {
        Box::pin(async move {
            let result = self
                .inner
                .save_document_session_edits(id, asset, label, revision, cursor)
                .await?;
            let mut s = self.state.lock().unwrap();
            s.saves.push(Saved {
                asset,
                id: result.command.command_id,
                revision: result.command.revision,
                cursor: result.saved_through,
                status: result.command.status,
            });
            s.last_result = Some(result.clone());
            if s.inject.is_some() {
                s.target = Some((asset, result.command.revision));
            }
            drop(s);
            Ok(result)
        })
    }
}

fn settle(controller: &mut ProjectController) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(o) = controller.poll_async_without_publication() {
            assert!(o.error_code.is_none(), "{o:?}");
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.author_read_requested()
        {
            return;
        }
        assert!(
            Instant::now() < end,
            "UI source/publication did not settle: {}",
            controller.ui_status()
        );
        std::thread::yield_now();
    }
}
struct Fixture {
    _temporary: tempfile::TempDir,
    controller: ProjectController,
    probe: Arc<Probe>,
    session: ProjectSessionHandle,
    asset: AssetId,
}
impl Fixture {
    fn new() -> Self {
        let (temporary, mut controller) =
            crate::project_controller::tests::session_controller_fixture("UiPublicationHandoff");
        let asset: AssetId = crate::project_controller::tests::create_asset_for_test(
            &mut controller,
            None,
            ProjectAssetTemplate::Ui,
        )
        .parse()
        .unwrap();
        // Publish the new catalog entry before injecting scoped UI save faults.
        let baseline = controller.save_project();
        assert!(baseline.error_code.is_none(), "{baseline:?}");
        settle(&mut controller);
        assert!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_catalog()
                .unwrap()
                .assets[&asset]
                .current_revision
                .is_some()
        );
        let probe = Arc::new(Probe {
            inner: controller.session.as_ref().unwrap().clone(),
            state: Arc::new(Mutex::new(Observations::default())),
        });
        let session: ProjectSessionHandle = probe.clone();
        controller.session = Some(session.clone());
        controller.activate_production_authoring().unwrap();
        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPreview {
                key: asset.to_string(),
            },
        );
        assert!(initial.error_code.is_none(), "{initial:?}");
        settle(&mut controller);
        let root = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        assert!(controller.ui_select_node(root).error_code.is_none());
        let edited =
            controller.ui_set_property("name", SemanticValue::Text("Real saved UI".into()));
        assert!(edited.error_code.is_none(), "{edited:?}");
        settle(&mut controller);
        assert!(controller.ui_snapshot().unwrap().dirty);
        Self {
            _temporary: temporary,
            controller,
            probe,
            session,
            asset,
        }
    }
    fn save_receipt(&mut self) -> ProjectControllerOutcome {
        let dispatched = self.controller.ui_save();
        assert!(dispatched.error_code.is_none(), "{dispatched:?}");
        assert!(self.controller.has_pending_publication());
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(o) = self.controller.poll_async_without_publication() {
                assert!(o.error_code.is_none(), "{o:?}");
                if !self.controller.has_pending_publication() {
                    return o;
                }
            }
            assert!(Instant::now() < end, "real save receipt timed out");
            std::thread::yield_now();
        }
    }
    fn actual(&self) -> ProjectSessionAuthorImage {
        let current = self.session.current_explorer_snapshot().unwrap();
        let cursor = self.session.edit_cursor().unwrap();
        self.probe
            .inner
            .session_author_image(
                current.project_id,
                self.asset,
                ProjectRevision::new(current.generation),
                cursor,
                32 * 1024 * 1024,
            )
            .unwrap()
    }
}
#[test]
fn ui_save_applied_metadata_busy_retries_original_receipt_without_replay() {
    let mut f = Fixture::new();
    let before = f.controller.ui_snapshot().unwrap().clone();
    f.probe.arm(
        f.asset,
        before.project_revision,
        ProjectSessionErrorCode::Busy,
        1,
    );
    let _receipt = f.save_receipt();
    let real = f.actual();
    assert!(!real.document.dirty, "real Core save is durable and clean");
    let observed = f.probe.state.lock().unwrap();
    assert_eq!(observed.saves.len(), 1);
    assert_eq!(observed.injected, 1);
    assert_eq!(observed.saves[0].status, ProjectCommandStatus::Applied);
    assert_eq!(observed.saves[0].asset, f.asset);
    assert_eq!(observed.saves[0].revision, real.published_revision);
    assert_eq!(
        observed.saves[0].id,
        observed.last_result.as_ref().unwrap().command.command_id
    );
    assert_eq!(
        observed.saves[0].cursor.session,
        before.edit_cursor.unwrap().session
    );
    eprintln!(
        "real UI save={:?}; exact-callpoint-reads={}; injected={}; projection-dirty={}",
        observed.saves[0],
        observed.callpoint_reads,
        observed.injected,
        f.controller.ui_snapshot().unwrap().dirty
    );
    drop(observed);
    assert!(
        f.controller.ui_author.refresh_requested || f.controller.has_pending_operation(),
        "Applied metadata Busy must schedule a correlated readonly handoff, not leave a settled stale dirty projection"
    );
    let history = f.session.history_state().unwrap();
    settle(&mut f.controller);
    assert!(!f.controller.ui_snapshot().unwrap().dirty);
    assert_eq!(
        f.controller.ui_snapshot().unwrap().document_revision,
        real.document.revision
    );
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(
        f.probe.state.lock().unwrap().saves.len(),
        1,
        "read handoff must never replay Save"
    );
}

#[test]
fn ui_save_busy_handoff_exhausts_read_budget_without_replaying_save() {
    let mut f = Fixture::new();
    let before = f.controller.ui_snapshot().unwrap().clone();
    f.probe.arm(
        f.asset,
        before.project_revision,
        ProjectSessionErrorCode::Busy,
        1,
    );
    f.probe.state.lock().unwrap().reader_remaining = 9;
    f.save_receipt();
    assert!(!f.actual().document.dirty);
    let history = f.session.history_state().unwrap();
    settle(&mut f.controller);
    assert!(
        f.controller.ui_snapshot().unwrap().dirty,
        "unverified old projection is never guessed clean"
    );
    assert!(
        f.controller
            .ui_author
            .error
            .as_ref()
            .unwrap()
            .starts_with("保存已完成，UI 回显读取失败")
    );
    assert!(f.controller.ui_author.publication_read.is_none());
    assert!(!f.controller.ui_author.refresh_requested);
    let state = f.probe.state.lock().unwrap();
    assert_eq!(state.saves.len(), 1);
    assert_eq!(state.reader_reads, 9);
    assert_eq!(state.reader_remaining, 0);
    drop(state);
    for _ in 0..4 {
        f.controller.poll_async_without_publication();
    }
    assert_eq!(f.probe.state.lock().unwrap().reader_reads, 9);
    assert_eq!(f.session.history_state().unwrap(), history);
}

#[test]
fn ui_save_permission_metadata_failure_preserves_applied_without_automatic_retry() {
    let mut f = Fixture::new();
    let before = f.controller.ui_snapshot().unwrap().clone();
    f.probe.arm(
        f.asset,
        before.project_revision,
        ProjectSessionErrorCode::PermissionDenied,
        1,
    );
    f.save_receipt();
    assert!(!f.actual().document.dirty);
    assert!(f.controller.ui_snapshot().unwrap().dirty);
    assert!(
        f.controller
            .ui_author
            .error
            .as_ref()
            .unwrap()
            .starts_with("保存已完成，UI 回显读取失败")
    );
    assert!(!f.controller.ui_author.refresh_requested);
    assert!(f.controller.ui_author.publication_read.is_none());
    let history = f.session.history_state().unwrap();
    for _ in 0..4 {
        f.controller.poll_async_without_publication();
    }
    let state = f.probe.state.lock().unwrap();
    assert_eq!(state.saves.len(), 1);
    assert_eq!(state.injected, 1);
    assert_eq!(state.reader_reads, 0);
    drop(state);
    assert_eq!(f.session.history_state().unwrap(), history);
}

#[test]
fn ui_save_handoff_reads_newer_author_instead_of_clearing_its_dirty() {
    use cell_id::IdGeneratorExt;
    let mut f = Fixture::new();
    let before = f.controller.ui_snapshot().unwrap().clone();
    f.probe.arm(
        f.asset,
        before.project_revision,
        ProjectSessionErrorCode::Busy,
        1,
    );
    f.save_receipt();
    let actual = f.actual();
    let root = before.document.as_ref().unwrap().root;
    let edit = pollster::block_on(
        f.session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset: f.asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: SemanticRef::document_path(
                        name("ui.widget"),
                        f.asset.into_raw(),
                        SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                    ),
                    operation: name("ui.property_set"),
                    arguments: [
                        (name("ui.property_name"), SemanticValue::Text("name".into())),
                        (
                            name("ui.property_value"),
                            SemanticValue::Text("newer confirmed author".into()),
                        ),
                    ]
                    .into(),
                    expected_revision: Some(actual.document.revision),
                    dry_run: false,
                },
            },
            "Concurrent confirmed edit".into(),
            actual.published_revision,
            actual.cursor,
        ),
    )
    .unwrap();
    assert_eq!(edit.status, ProjectSessionEditStatus::AcceptedInSession);
    let history = f.session.history_state().unwrap();
    settle(&mut f.controller);
    let after = f.controller.ui_snapshot().unwrap();
    assert!(after.dirty);
    assert_eq!(after.document_revision, actual.document.revision + 1);
    assert_eq!(
        after.document.as_ref().unwrap().nodes[&root].name,
        "newer confirmed author"
    );
    assert_eq!(after.edit_cursor, Some(edit.to));
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.probe.state.lock().unwrap().saves.len(), 1);
}

#[test]
fn ui_save_old_owner_receipt_cannot_rebase_a_foreign_ui() {
    let mut original = Fixture::new();
    let before = original.controller.ui_snapshot().unwrap().clone();
    original.probe.arm(
        original.asset,
        before.project_revision,
        ProjectSessionErrorCode::Busy,
        1,
    );
    original.save_receipt();
    let saved = original
        .probe
        .state
        .lock()
        .unwrap()
        .last_result
        .clone()
        .unwrap();
    let key = original.controller.ui_request_key().unwrap();
    let mut foreign = Fixture::new();
    let other = foreign.controller.ui_snapshot().unwrap().clone();
    let history = foreign.session.history_state().unwrap();
    let outcome = foreign
        .controller
        .apply_ui_event(UiTaskEvent::SessionSaved {
            key,
            session: original.session.clone(),
            label: "old owner's real Applied".into(),
            result: Ok(saved),
        });
    assert!(outcome.error_code.is_none());
    let after = foreign.controller.ui_snapshot().unwrap();
    assert_eq!(after.project, other.project);
    assert_eq!(after.asset, other.asset);
    assert_eq!(after.project_revision, other.project_revision);
    assert_eq!(after.document_revision, other.document_revision);
    assert_eq!(after.document, other.document);
    assert_eq!(after.dirty, other.dirty);
    assert!(foreign.controller.ui_author.publication_read.is_none());
    assert_eq!(foreign.session.history_state().unwrap(), history);
    assert!(foreign.probe.state.lock().unwrap().saves.is_empty());
    settle(&mut original.controller);
    assert!(!original.controller.ui_snapshot().unwrap().dirty);
}

#[test]
fn ui_save_no_change_receipt_reconciles_stale_ui_without_advancing_publication() {
    use cell_id::IdGeneratorExt;
    let mut f = Fixture::new();
    let before = f.controller.ui_snapshot().unwrap().clone();
    f.probe.arm(
        f.asset,
        before.project_revision,
        ProjectSessionErrorCode::PermissionDenied,
        1,
    );
    f.save_receipt();
    assert!(f.controller.ui_snapshot().unwrap().dirty);
    let actual = f.actual();
    let history = f.session.history_state().unwrap();
    let explorer = f.session.current_explorer_snapshot().unwrap();
    let saved = pollster::block_on(f.session.save_document_session_edits(
        cell_id::SystemIdGenerator.generate(),
        f.asset,
        "Explicit no-change Save".into(),
        actual.published_revision,
        actual.cursor,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Validated);
    assert!(saved.command.diff.changes.is_empty());
    f.probe.state.lock().unwrap().inject = None;
    let outcome = f.controller.apply_ui_event(UiTaskEvent::SessionSaved {
        key: f.controller.ui_request_key().unwrap(),
        session: f.session.clone(),
        label: "No-change publication proof".into(),
        result: Ok(saved),
    });
    assert!(outcome.error_code.is_none());
    assert!(!f.controller.ui_snapshot().unwrap().dirty);
    assert!(f.controller.ui_author.error.is_none());
    assert_eq!(
        f.session.current_explorer_snapshot().unwrap().generation,
        explorer.generation
    );
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.actual().cursor, actual.cursor);
    assert_eq!(f.probe.state.lock().unwrap().saves.len(), 2);
}

#[test]
fn ui_save_real_failed_request_is_not_a_successful_handoff() {
    use cell_id::IdGeneratorExt;
    let mut f = Fixture::new();
    let before = f.controller.ui_snapshot().unwrap().clone();
    let history = f.session.history_state().unwrap();
    let result = pollster::block_on(f.session.save_document_session_edits(
        cell_id::SystemIdGenerator.generate(),
        f.asset,
        "Stale actual Save".into(),
        ProjectRevision::new(before.project_revision.value() + 99),
        before.edit_cursor.unwrap(),
    ));
    assert!(
        result.as_ref().is_err()
            || result.as_ref().is_ok_and(|saved| saved.command.status
                != ProjectCommandStatus::Applied
                && saved.command.status != ProjectCommandStatus::Validated),
        "Core may report a known failed command inside Ok(save receipt): {result:?}"
    );
    let outcome = f.controller.apply_ui_event(UiTaskEvent::SessionSaved {
        key: f.controller.ui_request_key().unwrap(),
        session: f.session.clone(),
        label: "Failed Save".into(),
        result,
    });
    assert!(outcome.error_code.is_some());
    assert!(f.controller.ui_snapshot().unwrap().dirty);
    assert!(f.controller.ui_author.publication_read.is_none());
    assert!(!f.controller.ui_author.refresh_requested);
    assert_eq!(f.session.history_state().unwrap(), history);
    assert!(
        f.probe
            .state
            .lock()
            .unwrap()
            .saves
            .iter()
            .all(|save| save.status != ProjectCommandStatus::Applied)
    );
}
