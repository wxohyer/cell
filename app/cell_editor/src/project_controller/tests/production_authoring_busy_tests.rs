//! Natural-poll activation retries over a real authority; no synthetic author bodies.
use super::*;
use cell_project::{
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionQueryPort,
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

// These tests exercise the project-wide edit cursor and its activation retries.
// The desktop document selection port has a different, per-document authority.
impl ProjectController {
    pub(crate) fn create_session_project_for_test(
        &mut self,
        selection: ProjectSelection,
    ) -> ProjectControllerOutcome {
        let ProjectSelection::NativePath(path) = selection else {
            panic!("session fixture requires a native project path");
        };
        let root = std::path::PathBuf::from(path);
        let request = cell_project::ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: root.file_stem().unwrap().to_str().unwrap().to_owned(),
            locator: Some(ProjectLocator::DesktopPath(root)),
        });
        let provider = self.provider.clone().unwrap();
        let previous = self.session.clone();
        self.dispatch_task(
            move || async move {
                if let Some(event) = preflight_project_open(previous.as_ref(), None).await {
                    return event;
                }
                match crate::project_lifecycle_service::execute_create(provider.as_ref(), request)
                    .await
                    .into_session()
                {
                    Ok(session) => ProjectTaskEvent::ProjectOpened {
                        label: format!("创建项目 · {}", session.manifest().name),
                        session,
                        projects: Vec::new(),
                        browser_state: None,
                        scene_tool_state: None,
                        scene_tool_warning: None,
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                }
            },
            "正在创建项目…".into(),
        )
    }

    pub(crate) fn open_session_project_for_test(
        &mut self,
        path: &std::path::Path,
        access: ProjectAccessMode,
    ) -> ProjectControllerOutcome {
        let provider = self.provider.clone().unwrap();
        let previous = self.session.clone();
        let locator = ProjectLocator::DesktopPath(path.to_owned());
        self.dispatch_task(
            move || async move {
                if let Some(event) = preflight_project_open(previous.as_ref(), None).await {
                    return event;
                }
                let session = match provider.open_project(locator, access).await {
                    Ok(session) => session,
                    Err(error) => {
                        return ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error));
                    }
                };
                let project = session.manifest().project_id;
                let (scene_tool_state, scene_tool_warning) =
                    read_scene_tool_state(&provider, project).await;
                ProjectTaskEvent::ProjectOpened {
                    label: format!("打开项目 · {}", session.manifest().name),
                    session,
                    projects: Vec::new(),
                    browser_state: read_browser_state(&provider, project).await,
                    scene_tool_state,
                    scene_tool_warning,
                }
            },
            "正在打开项目…".into(),
        )
    }
}

#[derive(Default)]
struct Calls {
    cursor_reads: AtomicUsize,
    body_reads: AtomicUsize,
    codec_queries: AtomicUsize,
    verified_blob_reads: AtomicUsize,
    commands: AtomicUsize,
}

struct ProbePort {
    inner: ProjectSessionHandle,
    activation_held: AtomicBool,
    busy_remaining: AtomicUsize,
    author_busy_remaining: AtomicUsize,
    author_cursor_calls: AtomicUsize,
    author_terminal: Mutex<Option<ProjectSessionErrorCode>>,
    terminal: Mutex<Option<ProjectSessionErrorCode>>,
    calls: Calls,
}

impl ProbePort {
    fn new(inner: ProjectSessionHandle, busy: usize) -> Self {
        Self {
            inner,
            activation_held: AtomicBool::new(false),
            busy_remaining: AtomicUsize::new(busy),
            author_busy_remaining: AtomicUsize::new(0),
            author_cursor_calls: AtomicUsize::new(0),
            author_terminal: Mutex::new(None),
            terminal: Mutex::new(None),
            calls: Calls::default(),
        }
    }

    /// Hold the real cursor gate until the test observes the actual activation
    /// barrier. Recovery epoch reads must not consume this capability failure.
    fn hold_activation(&self) {
        self.activation_held.store(true, Ordering::SeqCst);
    }

    fn release_activation(&self) {
        self.activation_held.store(false, Ordering::SeqCst);
    }
}

impl ProjectSessionQueryPort for ProbePort {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn edit_cursor(&self) -> Result<cell_project::ProjectEditCursor, ProjectSessionPortError> {
        self.calls.cursor_reads.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = *self.terminal.lock().unwrap() {
            return Err(ProjectSessionPortError::new(
                code,
                "activation probe",
                "terminal capability gate",
            ));
        }
        if self.activation_held.load(Ordering::SeqCst) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "activation probe",
                "real port temporarily held",
            ));
        }
        if self
            .busy_remaining
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |remaining| {
                (remaining > 0).then(|| remaining - 1)
            })
            .is_ok()
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "activation probe",
                "real port temporarily held",
            ));
        }
        self.inner.edit_cursor()
    }
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        self.author_cursor_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = *self.author_terminal.lock().unwrap() {
            return Err(ProjectSessionPortError::new(
                code,
                "Scene read lease",
                "terminal read gate",
            ));
        }
        if self
            .author_busy_remaining
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |remaining| {
                (remaining > 0).then(|| remaining - 1)
            })
            .is_ok()
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "Scene read lease",
                "recovery holds the read gate",
            ));
        }
        self.inner.author_cursor()
    }
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        cursor: cell_project::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(project, cursor)
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }
    fn current_browser_snapshot(
        &self,
        location: Option<&cell_project::ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_browser_snapshot(location)
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
    fn session_edit_result_byte_page(
        &self,
        reference: &cell_project::ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<cell_project::ProjectSessionResultBytePage, ProjectSessionPortError> {
        self.inner
            .session_edit_result_byte_page(reference, offset, limit, max_bytes)
    }
    fn read_author_document(
        &self,
        request: cell_project::ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        self.calls.body_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_author_document(request, context)
    }
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        published: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
        budget: u64,
    ) -> Result<cell_project::ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.calls.body_reads.fetch_add(1, Ordering::SeqCst);
        self.inner
            .session_author_image(project, asset, published, cursor, budget)
    }
    fn query_domain(
        &self,
        request: cell_project::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainView> {
        self.calls.codec_queries.fetch_add(1, Ordering::SeqCst);
        self.inner.query_domain(request)
    }
    fn read_resource_blob(
        &self,
        request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.calls
            .verified_blob_reads
            .fetch_add(1, Ordering::SeqCst);
        self.inner.read_resource_blob(request, context)
    }
}
impl ProjectSessionAdapterPort for ProbePort {
    fn configure_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.configure_domain_adapter(adapter)
    }
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
    fn register_entrypoint_policy(
        &self,
        policy: cell_project::ProjectEntrypointPolicy,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_entrypoint_policy(policy)
    }
}
impl ProjectSessionCommandPort for ProbePort {
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
    fn accept_session_edit_receipt(
        &self,
        id: cell_project::ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditReceipt> {
        self.calls.commands.fetch_add(1, Ordering::SeqCst);
        self.inner
            .accept_session_edit_receipt(id, command, label, published, cursor)
    }
    fn accept_session_edit(
        &self,
        id: cell_project::ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditResult> {
        self.calls.commands.fetch_add(1, Ordering::SeqCst);
        self.inner
            .accept_session_edit(id, command, label, published, cursor)
    }
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
        self.calls.commands.fetch_add(1, Ordering::SeqCst);
        self.inner.execute_command(command, label)
    }
}
impl ProjectSessionExternalPort for ProbePort {
    fn poll_external_changes(
        &self,
    ) -> Result<cell_project::ProjectSessionExternalState, ProjectSessionPortError> {
        self.inner.poll_external_changes()
    }
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

fn session_scene_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId, AssetId) {
    with_scene_assets(session_controller_fixture(name))
}

#[test]
fn scene_structure_busy_preparation_keeps_frozen_lease_and_accepts_once() {
    let (_temporary, controller, scene, _) = session_scene_fixture("SceneStructuralReadBusy");
    let source = controller.session.as_ref().unwrap().clone();
    let cursor = source.edit_cursor().unwrap();
    let published =
        cell_project::ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let history = source.history_state().unwrap();
    let port = ProbePort::new(source.clone(), 0);
    port.author_busy_remaining.store(2, Ordering::SeqCst);
    let command = pollster::block_on(
        super::super::production_authoring::prepare_scene_structure_with_backoff(
            &port,
            SceneEditTarget {
                project: source.manifest().project_id,
                scene,
                expected_project_revision: published,
            },
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "BusyPreparedOnce".into(),
            },
            "Create with recovery read contention",
            cursor,
            OperationContext::default(),
        ),
    )
    .unwrap()
    .unwrap();
    assert!(port.author_cursor_calls.load(Ordering::SeqCst) >= 3);
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        published.value()
    );
    assert_eq!(port.calls.commands.load(Ordering::SeqCst), 0);
    let accepted = pollster::block_on(source.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        command,
        "Accept once".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(accepted.from, cursor);
    assert_eq!(accepted.to.seq, cursor.seq + 1);
    assert_eq!(
        source.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        published.value()
    );
}

#[test]
fn scene_structure_terminal_read_gate_is_not_retried_or_accepted() {
    let (_temporary, controller, scene, _) = session_scene_fixture("SceneStructuralReadDenied");
    let source = controller.session.as_ref().unwrap().clone();
    let cursor = source.edit_cursor().unwrap();
    let published =
        cell_project::ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let history = source.history_state().unwrap();
    let port = ProbePort::new(source.clone(), 0);
    *port.author_terminal.lock().unwrap() = Some(ProjectSessionErrorCode::PermissionDenied);
    let error = pollster::block_on(
        super::super::production_authoring::prepare_scene_structure_with_backoff(
            &port,
            SceneEditTarget {
                project: source.manifest().project_id,
                scene,
                expected_project_revision: published,
            },
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "MustNotExist".into(),
            },
            "Reject denied read",
            cursor,
            OperationContext::default(),
        ),
    )
    .unwrap_err();
    assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
    assert_eq!(port.author_cursor_calls.load(Ordering::SeqCst), 1);
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(port.calls.commands.load(Ordering::SeqCst), 0);
}

#[test]
fn scene_snapshot_busy_proof_retains_original_arc_without_reading_body_again() {
    let (_temporary, mut controller, scene, _) = session_scene_fixture("SceneSnapshotProofBusy");
    open_scene_for_test(&mut controller, scene);
    let snapshot = controller.scene.snapshot.as_ref().unwrap().clone();
    let key = controller.scene_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    let cursor = source.edit_cursor().unwrap();
    let history = source.history_state().unwrap();
    let port = Arc::new(ProbePort::new(source.clone(), 0));
    controller.session = Some(port.clone());
    controller.ensure_bound_authoring().unwrap();
    port.author_busy_remaining.store(2, Ordering::SeqCst);
    let waiting = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(snapshot.clone()),
    });
    assert!(waiting.error_code.is_none(), "{waiting:?}");
    assert!(controller.has_pending_operation());
    assert!(controller.scene.deferred_snapshot.is_some());
    let deadline = Instant::now() + Duration::from_secs(3);
    while controller.scene.deferred_snapshot.is_some() {
        if let Some(outcome) = controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &snapshot
    ));
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(port.calls.body_reads.load(Ordering::SeqCst), 0);
    assert_eq!(port.calls.verified_blob_reads.load(Ordering::SeqCst), 0);
    assert_eq!(port.calls.commands.load(Ordering::SeqCst), 0);
}

#[test]
fn scene_snapshot_busy_proof_has_bounded_retries_and_keeps_authority() {
    let (_temporary, mut controller, scene, _) =
        session_scene_fixture("SceneSnapshotProofExhausted");
    open_scene_for_test(&mut controller, scene);
    let snapshot = controller.scene.snapshot.as_ref().unwrap().clone();
    let key = controller.scene_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    let cursor = source.edit_cursor().unwrap();
    let port = Arc::new(ProbePort::new(source.clone(), 0));
    controller.session = Some(port.clone());
    controller.ensure_bound_authoring().unwrap();
    port.author_busy_remaining.store(100, Ordering::SeqCst);
    controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(snapshot.clone()),
    });
    let initial_calls = port.author_cursor_calls.load(Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut terminal = None;
    while controller.scene.deferred_snapshot.is_some() {
        if let Some(outcome) = controller.poll_scene_snapshot_validation() {
            terminal = outcome.error_code;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(
        terminal,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    assert_eq!(
        port.author_cursor_calls.load(Ordering::SeqCst) - initial_calls,
        8
    );
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &snapshot
    ));
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(port.calls.body_reads.load(Ordering::SeqCst), 0);
}

#[test]
fn creation_waits_for_busy_metadata_without_replaying_the_accepting_command() {
    let mut fixture = Fixture::new(false);
    fixture.controller.ensure_bound_authoring().unwrap();
    fixture.controller.author_interaction_active = true;
    let before = fixture.port.inner.edit_cursor().unwrap();
    let history = fixture.port.inner.history_state().unwrap();
    let catalog = fixture.port.inner.current_catalog().unwrap();
    fixture.port.busy_remaining.store(2, Ordering::SeqCst);
    let initial = fixture
        .controller
        .create_asset(None, ProjectAssetTemplate::Blueprint);
    let outcomes = drain_scene_tasks(&mut fixture.controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
    let accepted_status = format!("创建蓝图 · 会话编辑 {}", before.seq + 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|result| result.model_changed && result.status == accepted_status)
            .count(),
        1,
        "observe the actual CreateAsset acceptance, not the latest recent-project notification: {outcomes:?}"
    );
    let after_catalog = fixture.port.inner.current_catalog().unwrap();
    let created = after_catalog
        .assets
        .iter()
        .filter(|(id, _)| !catalog.assets.contains_key(*id))
        .collect::<Vec<_>>();
    assert_eq!(
        created.len(),
        1,
        "one CreateAsset must add exactly one asset"
    );
    assert_eq!(created[0].1.kind, AssetKind::Blueprint);
    for (id, asset) in &catalog.assets {
        assert_eq!(after_catalog.assets.get(id), Some(asset));
    }
    assert!(
        fixture
            .controller
            .model
            .items
            .iter()
            .any(|item| item.key == created[0].0.to_string())
    );
    assert!(
        !fixture
            .port
            .inner
            .session_is_fully_published(
                fixture.port.inner.manifest().project_id,
                fixture.port.inner.edit_cursor().unwrap()
            )
            .unwrap()
    );
    assert_eq!(fixture.port.calls.commands.load(Ordering::SeqCst), 1);
    assert_eq!(
        fixture.port.inner.edit_cursor().unwrap().seq,
        before.seq + 1
    );
    assert_eq!(
        fixture.port.inner.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert_eq!(
        fixture
            .port
            .inner
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        fixture.published.value()
    );
}

#[test]
fn deferred_scene_proof_keeps_the_completed_batch_continuation() {
    let (_temporary, mut controller, scene, _) =
        session_scene_fixture("SceneDeferredBatchContinuation");
    open_scene_for_test(&mut controller, scene);
    let plan = controller.scene.cached_load_plans.remove(&scene).unwrap();
    assert!(
        plan.is_complete(),
        "empty real Scene has no pending resource payload"
    );
    let key = controller.scene_request_key().unwrap();
    let source = controller.session.as_ref().unwrap().clone();
    let cursor = source.edit_cursor().unwrap();
    let port = Arc::new(ProbePort::new(source.clone(), 0));
    controller.session = Some(port.clone());
    controller.ensure_bound_authoring().unwrap();
    port.author_busy_remaining.store(2, Ordering::SeqCst);
    let progress = scene_editor::SceneLoadProgress {
        processed_objects: 0,
        payload_metadata_validations: 0,
        admitted_payload_bytes: 0,
        payload_bytes_read: 0,
        residency_generation: plan.snapshot().residency_generation,
        pending_resources: 0,
        failed_resources: 0,
        minimum_required_payload_bytes: None,
        complete: true,
    };
    let waiting = controller.apply_scene_load_batch(key, None, Ok((plan, progress)));
    assert!(waiting.error_code.is_none(), "{waiting:?}");
    assert!(
        controller
            .scene
            .deferred_snapshot
            .as_ref()
            .unwrap()
            .batch
            .is_some()
    );
    assert!(!controller.scene.cached_load_plans.contains_key(&scene));
    let deadline = Instant::now() + Duration::from_secs(3);
    while controller.scene.deferred_snapshot.is_some() {
        if let Some(result) = controller.poll_scene_snapshot_validation() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(controller.scene.cached_load_plans[&scene].is_complete());
    assert!(controller.scene.load_plan.is_none());
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(port.calls.body_reads.load(Ordering::SeqCst), 0);
    assert_eq!(port.calls.verified_blob_reads.load(Ordering::SeqCst), 0);
}

struct Fixture {
    _temporary: tempfile::TempDir,
    controller: ProjectController,
    port: Arc<ProbePort>,
    catalog: db::ResourceCatalog,
    history: cell_project::ProjectHistoryState,
    cursor: cell_project::ProjectEditCursor,
    published: cell_project::ProjectRevision,
}
impl Fixture {
    fn new(hold_activation: bool) -> Self {
        let temporary = tempfile::Builder::new()
            .prefix("activation-retry-")
            .tempdir()
            .unwrap();
        let mut controller = ProjectController::new();
        controller.set_isolated_user_state_provider_for_test(temporary.path().join("state"));
        let generation = controller.application_session_generation();
        let initial = controller.create_session_project_for_test(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Activation.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut completed_tails = 0;
        loop {
            if let Some(result) = controller.poll_async() {
                if result.error_code.is_some() {
                    // Real Create installs its session before the read-only
                    // author capability probe can temporarily report Busy.
                    // Resume that original tail; never send another Create.
                    assert_eq!(
                        result.error_code,
                        Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        )),
                        "fixture Create has a terminal error: {result:?}"
                    );
                    assert_eq!(
                        result.status,
                        "project session edit cursor failed (Busy): resource session is busy",
                        "only the original edit-cursor observer may defer: {result:?}"
                    );
                    assert!(
                        !result.model_changed && !result.restore_browser_state,
                        "Busy is not a completed Create: {result:?}"
                    );
                } else if result.model_changed && result.restore_browser_state {
                    assert_eq!(result.status, "创建项目 · Activation", "{result:?}");
                    completed_tails += 1;
                }
            }
            if completed_tails == 1
                && !controller.has_pending_operation()
                && !controller.authoring_activation_retry_pending()
                && matches!(
                    controller.production_authoring_mode(),
                    Ok(ProjectAuthoringMode::Session)
                )
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "original fixture Create did not become ready"
            );
            std::thread::yield_now();
        }
        assert_eq!(completed_tails, 1);
        assert_eq!(controller.application_session_generation(), generation + 1);
        let inner = controller.session.as_ref().unwrap().clone();
        assert_eq!(
            controller.current_project_id(),
            Some(inner.manifest().project_id)
        );
        assert_eq!(inner.manifest().name, "Activation");
        let catalog = inner.current_catalog().unwrap();
        let history = inner.history_state().unwrap();
        let cursor = inner.edit_cursor().unwrap();
        let published = cell_project::ProjectRevision::new(
            inner.current_explorer_snapshot().unwrap().generation,
        );
        let port = Arc::new(ProbePort::new(inner, 0));
        if hold_activation {
            port.hold_activation();
        }
        controller.session = Some(port.clone());
        Self {
            _temporary: temporary,
            controller,
            port,
            catalog,
            history,
            cursor,
            published,
        }
    }
    fn initial_busy(&mut self) {
        assert!(self.port.activation_held.load(Ordering::SeqCst));
        assert_eq!(
            self.controller.ensure_bound_authoring().unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );
        assert_eq!(self.controller.authoring_activation_retry.probe_attempts, 1);
        assert!(self.controller.has_pending_operation());
        assert!(!self.controller.tasks.is_pending());
        assert!(self.controller.needs_background_poll());
    }
    fn natural_poll(&mut self, expected: usize, success: bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.controller.poll_async_without_publication();
            let ready = self.controller.production_authoring_mode().is_ok();
            if self.controller.authoring_activation_retry.probe_attempts == expected
                && ready == success
                && !self.controller.authoring_activation_retry_pending()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "activation did not settle at {expected} capability probes: attempts={}, raw_cursor_reads={}",
                self.controller.authoring_activation_retry.probe_attempts,
                self.port.calls.cursor_reads.load(Ordering::SeqCst),
            );
            std::thread::yield_now();
        }
    }
    fn authority_unchanged(&self) {
        assert_eq!(self.port.inner.current_catalog().unwrap(), self.catalog);
        assert_eq!(self.port.inner.history_state().unwrap(), self.history);
        assert_eq!(self.port.inner.edit_cursor().unwrap(), self.cursor);
        assert_eq!(
            self.port
                .inner
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            self.published.value()
        );
        assert_eq!(self.port.calls.body_reads.load(Ordering::SeqCst), 0);
        assert_eq!(self.port.calls.codec_queries.load(Ordering::SeqCst), 0);
        assert_eq!(
            self.port.calls.verified_blob_reads.load(Ordering::SeqCst),
            0
        );
        assert_eq!(self.port.calls.commands.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn one_busy_recovers_from_natural_poll_without_manual_ensure_or_downgrade() {
    let mut f = Fixture::new(true);
    f.initial_busy();
    assert_eq!(
        f.controller.scene.authoring_mode,
        ProjectAuthoringMode::Session
    );
    f.port.release_activation();
    f.natural_poll(2, true);
    assert_eq!(
        f.controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Session
    );
    assert!(!f.controller.has_pending_operation());
    f.authority_unchanged();
}

#[test]
fn persistent_busy_has_initial_plus_three_probes_and_ensure_cannot_reset_budget() {
    let mut f = Fixture::new(true);
    f.initial_busy();
    f.natural_poll(4, false);
    for _ in 0..16 {
        assert_eq!(
            f.controller.ensure_bound_authoring().unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );
        f.controller.poll_async_without_publication();
    }
    assert_eq!(f.controller.authoring_activation_retry.probe_attempts, 4);
    assert!(!f.controller.authoring_activation_retry_pending());
    assert!(f.controller.has_pending_operation());
    f.authority_unchanged();
    f.port.release_activation();
    f.controller.activate_production_authoring().unwrap();
    assert_eq!(
        f.controller.authoring_activation_retry.probe_attempts, 1,
        "explicit retry starts a new capability frontier",
    );
    f.authority_unchanged();
}

#[test]
fn permission_recovery_and_unknown_gates_never_retry_or_drop_the_barrier() {
    for code in [
        ProjectSessionErrorCode::PermissionDenied,
        ProjectSessionErrorCode::RecoveryRequired,
        ProjectSessionErrorCode::FaultedSession,
        ProjectSessionErrorCode::Unsupported,
    ] {
        let mut f = Fixture::new(false);
        *f.port.terminal.lock().unwrap() = Some(code);
        assert_eq!(
            f.controller.ensure_bound_authoring().unwrap_err().code(),
            code
        );
        for _ in 0..16 {
            f.controller.poll_async_without_publication();
        }
        assert_eq!(f.controller.authoring_activation_retry.probe_attempts, 1);
        assert_eq!(
            f.controller.production_authoring_mode().unwrap_err().code(),
            code
        );
        assert!(!f.controller.authoring_activation_retry_pending());
        assert!(f.controller.has_pending_operation());
        f.authority_unchanged();
    }
}

#[test]
fn real_worker_external_and_recovery_gates_delay_probe_without_consuming_budget() {
    let mut f = Fixture::new(true);
    f.initial_busy();
    f.controller.recovery_pending = true;
    f.controller.external_command_pending = true;
    std::thread::sleep(Duration::from_millis(15));
    for _ in 0..8 {
        f.controller.poll_async_without_publication();
    }
    assert_eq!(f.controller.authoring_activation_retry.probe_attempts, 1);
    assert!(f.controller.recovery_pending && f.controller.external_command_pending);
    f.controller.recovery_pending = false;
    f.controller.external_command_pending = false;
    let (release, wait) = std::sync::mpsc::channel();
    let provider = f.controller.provider.as_ref().unwrap().clone();
    f.controller
        .tasks
        .dispatch(move || async move {
            wait.recv().unwrap();
            ProjectTaskEvent::ProviderReady {
                provider,
                projects: Vec::new(),
            }
        })
        .unwrap();
    for _ in 0..8 {
        f.controller.poll_async_without_publication();
    }
    assert_eq!(f.controller.authoring_activation_retry.probe_attempts, 1);
    assert!(f.controller.tasks.is_pending());
    f.port.release_activation();
    release.send(()).unwrap();
    f.natural_poll(2, true);
    f.authority_unchanged();
}

#[test]
fn pointer_or_generation_change_gets_a_new_initial_probe() {
    for pointer in [false, true] {
        let mut f = Fixture::new(true);
        f.initial_busy();
        f.natural_poll(4, false);
        if pointer {
            let replacement = Arc::new(ProbePort::new(f.port.inner.clone(), 0));
            f.controller.session = Some(replacement.clone());
            let deadline = Instant::now() + Duration::from_secs(1);
            while f.controller.production_authoring_mode().is_err() {
                f.controller.poll_async_without_publication();
                assert!(Instant::now() < deadline);
            }
            assert_eq!(
                f.controller.authoring_activation_retry.probe_attempts, 1,
                "a different Session pointer starts a new capability frontier",
            );
        } else {
            f.port.release_activation();
            f.controller.session_binding_generation += 1;
            f.natural_poll(1, true);
        }
        assert_eq!(
            f.controller.production_authoring_mode().unwrap(),
            ProjectAuthoringMode::Session
        );
        f.authority_unchanged();
    }
}

#[test]
fn project_open_busy_resumes_only_the_remaining_initialization() {
    let mut f = Fixture::new(true);
    let binding: ProjectSessionHandle = f.port.clone();
    let result = f
        .controller
        .apply_authoring_task_event(ProjectTaskEvent::ProjectOpened {
            session: binding.clone(),
            projects: Vec::new(),
            label: "Deferred open".into(),
            browser_state: None,
            scene_tool_state: None,
            scene_tool_warning: Some("Retained open warning".into()),
        });
    assert_eq!(
        result.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    assert_eq!(f.controller.authoring_activation_retry.probe_attempts, 1);
    f.port.release_activation();
    let generation = f.controller.session_binding_generation;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut restored = false;
    while f.controller.production_authoring_mode().is_err() {
        if let Some(result) = f.controller.poll_async_without_publication() {
            restored |= result.restore_browser_state;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(restored, "ProjectOpened tail was swallowed");
    assert_eq!(f.controller.session_binding_generation, generation);
    assert!(ProjectSessionHandle::ptr_eq(
        f.controller.session.as_ref().unwrap(),
        &binding
    ));
    assert!(
        f.controller
            .browser_state_warnings
            .iter()
            .any(|warning| warning.status.contains("Retained open warning"))
    );
    assert_eq!(f.controller.authoring_activation_retry.probe_attempts, 2);
    f.authority_unchanged();
}

/// Wrap the real provider's one Open result with the existing deterministic
/// capability observer. The provider still opens the real project; no session,
/// author image or accepting command is reconstructed by this test.
struct ActivationOpenProvider {
    inner: cell_project::ProjectStoreProviderHandle,
    project: ProjectId,
    root: std::path::PathBuf,
    opened: Mutex<Option<Arc<ProbePort>>>,
    opens: AtomicUsize,
}

impl ProjectStoreProvider for ActivationOpenProvider {
    fn capabilities(&self) -> cell_project::ProjectStoreCapabilities {
        self.inner.capabilities()
    }
    fn list_projects(&self) -> cell_project::ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        self.inner.list_projects()
    }
    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> cell_project::ProjectStoreFuture<'_, ProjectSessionHandle> {
        self.inner.create_project(request)
    }
    fn open_project(
        &self,
        locator: ProjectLocator,
        access: ProjectAccessMode,
    ) -> cell_project::ProjectStoreFuture<'_, ProjectSessionHandle> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            // Native path selection mounts the document port. Address this
            // session provider by project ID and reopen its actual backing store.
            if locator != ProjectLocator::BrowserProject(self.project) {
                return Err(ProjectStoreError::InvalidLocator(locator));
            }
            let inner = self
                .inner
                .open_project(ProjectLocator::DesktopPath(self.root.clone()), access)
                .await?;
            assert_eq!(inner.manifest().project_id, self.project);
            let port = Arc::new(ProbePort::new(inner, 0));
            port.hold_activation();
            *self.opened.lock().unwrap() = Some(port.clone());
            Ok(port as ProjectSessionHandle)
        })
    }
    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> cell_project::ProjectStoreFuture<'_, Option<Vec<u8>>> {
        self.inner.read_user_state(project, key)
    }
    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> cell_project::ProjectStoreFuture<'_, ()> {
        self.inner.write_user_state(project, key, bytes)
    }
}

#[test]
fn automation_open_busy_keeps_original_receipt_pending_until_same_activation_finishes() {
    exercise_original_automation_open_activation(false);
}

#[test]
fn automation_open_recent_reader_preserves_original_activation_retry_frontier() {
    exercise_original_automation_open_activation(true);
}

fn exercise_original_automation_open_activation(hold_recent_reader: bool) {
    let samples = if hold_recent_reader {
        vec![(None, false)]
    } else {
        vec![
            (None, false),
            (Some(ProjectSessionErrorCode::PermissionDenied), false),
            (Some(ProjectSessionErrorCode::PermissionDenied), true),
        ]
    };
    for (terminal, explicit) in samples {
        let f = Fixture::new(false);
        let provider = Arc::new(ActivationOpenProvider {
            inner: f.controller.provider.as_ref().unwrap().clone(),
            project: f.port.inner.manifest().project_id,
            root: f._temporary.path().join("Activation.cell"),
            opened: Mutex::new(None),
            opens: AtomicUsize::new(0),
        });
        let mut controller = ProjectController::new();
        controller.set_user_state_root_for_test(f._temporary.path().join("lifecycle-state"));
        controller.provider = Some(provider.clone());
        let generation = controller.application_session_generation();
        let sequence = 8102;
        let initial = controller.begin_automation_lifecycle(
            sequence,
            crate::automation::ProjectIntent::Open {
                locator: ProjectLocator::BrowserProject(provider.project),
                access: ProjectAccessMode::Writable,
                expected_session_generation: generation,
            },
        );
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(2);
        let port = loop {
            if let Some(result) = controller.poll_async_without_publication() {
                assert!(
                    result.error_code.is_none(),
                    "transient Busy must stay pending: {result:?}"
                );
                assert!(
                    !result.restore_browser_state,
                    "activation tail ran while Busy"
                );
            }
            let observed = provider.opened.lock().unwrap().clone();
            if let Some(port) = observed {
                let binding: ProjectSessionHandle = port.clone();
                if controller.authoring_activation_retry.probe_attempts == 1
                    && controller
                        .session
                        .as_ref()
                        .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &binding))
                {
                    assert_eq!(controller.lifecycle.active, Some(sequence));
                    assert_eq!(
                        controller.production_authoring_mode().unwrap_err().code(),
                        ProjectSessionErrorCode::Busy,
                    );
                    break port;
                }
            }
            assert!(
                Instant::now() < deadline,
                "original Open did not install its session"
            );
            std::thread::yield_now();
        };
        let binding: ProjectSessionHandle = port.clone();
        assert_eq!(controller.lifecycle.active, Some(sequence));
        assert!(
            controller
                .take_automation_lifecycle_completion(sequence)
                .is_none()
        );
        assert!(controller.tracks_automation_lifecycle(sequence));
        assert_eq!(controller.application_session_generation(), generation + 1);
        assert!(ProjectSessionHandle::ptr_eq(
            controller.session.as_ref().unwrap(),
            &binding
        ));
        assert_eq!(
            controller.production_authoring_mode().unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );

        let recent_release = if hold_recent_reader {
            // set_user_state_root_for_test explicitly enables Recent, so the
            // original Open already submitted discovery. Drain only that lane;
            // a whole-controller poll would spend the old activation frontier.
            while controller.recent_projects.is_pending() {
                if let Some(result) = controller.poll_recent_projects() {
                    assert!(
                        result.error_code.is_none() && !result.restore_browser_state,
                        "{result:?}"
                    );
                }
                assert_eq!(controller.authoring_activation_retry.probe_attempts, 1);
                assert_eq!(controller.lifecycle.active, Some(sequence));
                assert!(
                    controller
                        .take_automation_lifecycle_completion(sequence)
                        .is_none()
                );
                assert!(
                    Instant::now() < deadline,
                    "original Recent lane did not settle"
                );
                std::thread::yield_now();
            }
            let source = port.inner.clone();
            let project = source.manifest().project_id;
            let revision = f.published;
            let (ready, observed) = std::sync::mpsc::channel();
            let (release, wait) = std::sync::mpsc::channel();
            let dispatched = controller
                .recent_projects
                .tasks
                .dispatch(move || async move {
                    // Execute the real source's authorized root read in the actual
                    // Recent TaskHost, then retain its completion until released.
                    // Busy is provided by the same existing deterministic Port hook;
                    // neither this reader nor its wait changes author state.
                    let context = OperationContext::default();
                    let root = cell_project::retry_immutable_session_read(
                        &context,
                        "controlled recent-project read",
                        || source.query_local_project_root(project, revision),
                    )
                    .await;
                    ready.send((project, root)).unwrap();
                    let _ = wait.recv();
                    (None, None)
                })
                .unwrap();
            assert!(
                matches!(dispatched, ProjectTaskDispatch::Pending),
                "controlled Recent reader must actually be admitted, not Busy"
            );
            let (actual_project, actual_root) =
                observed.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(actual_project, binding.manifest().project_id);
            let actual_root = actual_root.expect("the same source's actual root read must succeed");
            assert_eq!(actual_root, f._temporary.path().join("Activation.cell"));
            assert!(controller.recent_projects.is_pending());
            let held_until = Instant::now() + Duration::from_millis(150);
            while Instant::now() < held_until {
                if let Some(result) = controller.poll_async_without_publication() {
                    assert!(
                        result.error_code.is_none() && !result.restore_browser_state,
                        "{result:?}"
                    );
                }
                assert!(controller.recent_projects.is_pending());
                assert_eq!(
                    controller.authoring_activation_retry.probe_attempts, 1,
                    "a known pending recent reader must not consume an activation retry"
                );
                assert_eq!(controller.lifecycle.active, Some(sequence));
                assert!(
                    controller
                        .take_automation_lifecycle_completion(sequence)
                        .is_none()
                );
                std::thread::yield_now();
            }
            Some(release)
        } else {
            None
        };
        *port.terminal.lock().unwrap() = terminal;
        port.release_activation();
        if let Some(release) = recent_release {
            release.send(()).unwrap();
        }
        if explicit {
            assert_eq!(
                controller
                    .activate_production_authoring()
                    .unwrap_err()
                    .code(),
                terminal.unwrap()
            );
            assert_eq!(
                controller.lifecycle.active, None,
                "explicit terminal probe must not depend on a future poll"
            );
        }
        let mut restored = false;
        let completion = loop {
            if let Some(result) = controller.poll_async_without_publication() {
                if result.error_code.is_some() {
                    assert_eq!(
                        result.error_code,
                        terminal.map(ProjectControllerErrorCode::Session),
                        "{result:?}"
                    );
                }
                if result.restore_browser_state {
                    assert!(
                        terminal.is_none(),
                        "a failed original lifecycle cannot restore its success tail: {result:?}"
                    );
                    assert!(result.model_changed, "{result:?}");
                    assert_eq!(result.status, "打开项目 · Activation", "{result:?}");
                    restored = true;
                }
            }
            if let Some(completion) = controller.take_automation_lifecycle_completion(sequence) {
                break completion;
            }
            assert!(
                Instant::now() < deadline,
                "the original receipt never completed"
            );
            std::thread::yield_now();
        };
        assert_eq!(completion.sequence, sequence);
        assert_eq!(completion.project, Some(binding.manifest().project_id));
        assert_eq!(completion.generation, generation + 1);
        assert_eq!(
            completion.error,
            terminal.map(ProjectControllerErrorCode::Session)
        );
        assert_eq!(restored, terminal.is_none());
        if terminal.is_none() {
            assert_eq!(completion.status, "打开项目 · Activation");
            assert_eq!(
                controller.production_authoring_mode().unwrap(),
                ProjectAuthoringMode::Session
            );
        } else {
            assert_eq!(
                controller.production_authoring_mode().unwrap_err().code(),
                terminal.unwrap()
            );
        }
        assert_eq!(controller.lifecycle.active, None);
        assert!(
            controller
                .take_automation_lifecycle_completion(sequence)
                .is_none()
        );
        assert_eq!(provider.opens.load(Ordering::SeqCst), 1);
        assert_eq!(
            controller.authoring_activation_retry.probe_attempts,
            if explicit { 1 } else { 2 },
            "an explicit retry rebuilds the frontier; a natural retry preserves it",
        );
        assert_eq!(controller.application_session_generation(), generation + 1);
        assert!(ProjectSessionHandle::ptr_eq(
            controller.session.as_ref().unwrap(),
            &binding
        ));
        assert_eq!(port.calls.commands.load(Ordering::SeqCst), 0);
        assert_eq!(port.calls.body_reads.load(Ordering::SeqCst), 0);
        assert_eq!(port.calls.codec_queries.load(Ordering::SeqCst), 0);
        assert_eq!(port.calls.verified_blob_reads.load(Ordering::SeqCst), 0);
        assert_eq!(port.inner.current_catalog().unwrap(), f.catalog);
        assert_eq!(
            port.inner.current_explorer_snapshot().unwrap().generation,
            f.published.value()
        );
        assert_eq!(port.inner.edit_cursor().unwrap(), f.cursor);
        assert_eq!(port.inner.history_state().unwrap(), f.history);
        f.authority_unchanged();
    }
}
