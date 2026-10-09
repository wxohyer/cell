//! Natural-poll activation retries over a real authority; no synthetic author bodies.
use super::*;
use cell_project::{
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionQueryPort,
};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct Calls {
    probes: AtomicUsize,
    body_reads: AtomicUsize,
    codec_queries: AtomicUsize,
    verified_blob_reads: AtomicUsize,
    commands: AtomicUsize,
}

struct ProbePort {
    inner: ProjectSessionHandle,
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
            busy_remaining: AtomicUsize::new(busy),
            author_busy_remaining: AtomicUsize::new(0),
            author_cursor_calls: AtomicUsize::new(0),
            author_terminal: Mutex::new(None),
            terminal: Mutex::new(None),
            calls: Calls::default(),
        }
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
        self.calls.probes.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = *self.terminal.lock().unwrap() {
            return Err(ProjectSessionPortError::new(
                code,
                "activation probe",
                "terminal capability gate",
            ));
        }
        if self
            .busy_remaining
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |remaining| {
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
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |remaining| {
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

#[test]
fn scene_structure_busy_preparation_keeps_frozen_lease_and_accepts_once() {
    let (_temporary, controller, scene, _) = scene_fixture("SceneStructuralReadBusy");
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
    let (_temporary, controller, scene, _) = scene_fixture("SceneStructuralReadDenied");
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
    let (_temporary, mut controller, scene, _) = scene_fixture("SceneSnapshotProofBusy");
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
    let (_temporary, mut controller, scene, _) = scene_fixture("SceneSnapshotProofExhausted");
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
    let mut fixture = Fixture::new(0);
    fixture.controller.ensure_bound_authoring().unwrap();
    fixture.controller.author_interaction_active = true;
    let before = fixture.port.inner.edit_cursor().unwrap();
    let history = fixture.port.inner.history_state().unwrap();
    fixture.port.busy_remaining.store(2, Ordering::SeqCst);
    let created = create_asset_for_test(
        &mut fixture.controller,
        None,
        ProjectAssetTemplate::Blueprint,
    );
    assert!(!created.is_empty());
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
    let (_temporary, mut controller, scene, _) = scene_fixture("SceneDeferredBatchContinuation");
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
    let waiting = controller.apply_scene_load_batch(key, Ok((plan, progress)));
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
    fn new(busy: usize) -> Self {
        let temporary = tempfile::Builder::new()
            .prefix("activation-retry-")
            .tempdir_in("/Volumes/App/codex/cell-blueprint-refactor/tmp")
            .unwrap();
        let mut controller = ProjectController::new();
        controller.set_user_state_root_for_test(temporary.path().join("state"));
        let initial = controller.create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Activation.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while controller.has_pending_operation() {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            controller.production_authoring_mode().unwrap(),
            ProjectAuthoringMode::Session
        );
        let inner = controller.session.as_ref().unwrap().clone();
        let catalog = inner.current_catalog().unwrap();
        let history = inner.history_state().unwrap();
        let cursor = inner.edit_cursor().unwrap();
        let published = cell_project::ProjectRevision::new(
            inner.current_explorer_snapshot().unwrap().generation,
        );
        let port = Arc::new(ProbePort::new(inner, busy));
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
        assert_eq!(
            self.controller.ensure_bound_authoring().unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );
        assert_eq!(self.port.calls.probes.load(Ordering::SeqCst), 1);
        assert!(self.controller.has_pending_operation());
        assert!(!self.controller.tasks.is_pending());
        assert!(self.controller.needs_background_poll());
    }
    fn natural_poll(&mut self, expected: usize, success: bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.controller.poll_async_without_publication();
            let ready = self.controller.production_authoring_mode().is_ok();
            if self.port.calls.probes.load(Ordering::SeqCst) == expected
                && ready == success
                && !self.controller.authoring_activation_retry_pending()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "activation did not settle at {expected} probes"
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
    let mut f = Fixture::new(1);
    f.initial_busy();
    assert_eq!(
        f.controller.scene.authoring_mode,
        ProjectAuthoringMode::Session
    );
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
    let mut f = Fixture::new(100);
    f.initial_busy();
    f.natural_poll(4, false);
    for _ in 0..16 {
        assert_eq!(
            f.controller.ensure_bound_authoring().unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );
        f.controller.poll_async_without_publication();
    }
    assert_eq!(f.port.calls.probes.load(Ordering::SeqCst), 4);
    assert!(!f.controller.authoring_activation_retry_pending());
    assert!(f.controller.has_pending_operation());
    f.authority_unchanged();
    f.port.busy_remaining.store(0, Ordering::SeqCst);
    f.controller.activate_production_authoring().unwrap();
    assert_eq!(f.port.calls.probes.load(Ordering::SeqCst), 5);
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
        let mut f = Fixture::new(0);
        *f.port.terminal.lock().unwrap() = Some(code);
        assert_eq!(
            f.controller.ensure_bound_authoring().unwrap_err().code(),
            code
        );
        for _ in 0..16 {
            f.controller.poll_async_without_publication();
        }
        assert_eq!(f.port.calls.probes.load(Ordering::SeqCst), 1);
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
    let mut f = Fixture::new(1);
    f.initial_busy();
    f.controller.recovery_pending = true;
    f.controller.external_command_pending = true;
    std::thread::sleep(Duration::from_millis(15));
    for _ in 0..8 {
        f.controller.poll_async_without_publication();
    }
    assert_eq!(f.port.calls.probes.load(Ordering::SeqCst), 1);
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
    assert_eq!(f.port.calls.probes.load(Ordering::SeqCst), 1);
    assert!(f.controller.tasks.is_pending());
    release.send(()).unwrap();
    f.natural_poll(2, true);
    f.authority_unchanged();
}

#[test]
fn pointer_or_generation_change_gets_a_new_initial_probe() {
    for pointer in [false, true] {
        let mut f = Fixture::new(100);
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
            assert_eq!(replacement.calls.probes.load(Ordering::SeqCst), 1);
        } else {
            f.port.busy_remaining.store(0, Ordering::SeqCst);
            f.controller.session_binding_generation += 1;
            f.natural_poll(5, true);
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
    let mut f = Fixture::new(1);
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
    assert_eq!(f.port.calls.probes.load(Ordering::SeqCst), 2);
    f.authority_unchanged();
}
