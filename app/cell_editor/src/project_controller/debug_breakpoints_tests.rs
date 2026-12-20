use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectStoreCapabilities, ProjectStoreFuture, ProjectStoreProvider,
    ProjectUserStateWriteCompletion,
};
use std::sync::{Mutex, atomic::AtomicBool, mpsc};

const ARTIFACT_ROOT: &str = "/Volumes/App/codex/cell-blueprint-debugging-20261011";

#[test]
fn personal_load_success_does_not_emit_a_project_completion() {
    let (_root, _provider, mut controller, _path) = fixture();
    let (notified, notification) = mpsc::channel();
    controller.set_host_completion_waker(Arc::new(move || {
        let _ = notified.send(());
    }));
    controller.poll_breakpoint_configuration();
    notification
        .recv_timeout(Duration::from_secs(5))
        .expect("personal load completion must wake the host");
    assert!(controller.breakpoint_load_pending());
    let completion = controller.poll_async();
    assert!(
        completion.is_none(),
        "personal load emitted a project completion: {completion:?}"
    );
    assert!(ready(&controller));
    assert!(!controller.has_pending_operation());
}

#[test]
fn personal_load_cannot_steal_a_pending_author_command_receipt() {
    let (_root, _provider, mut controller, _path) = fixture();
    let (notified, notification) = mpsc::channel();
    controller.set_host_completion_waker(Arc::new(move || {
        let _ = notified.send(());
    }));
    controller.poll_breakpoint_configuration();
    notification
        .recv_timeout(Duration::from_secs(5))
        .expect("personal load completion must wake the host");
    // The load receipt is ready, but the production command worker cannot run
    // until released. Poll must consume only personal state and keep waiting.
    let release = controller.pause_writer_for_test();
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    assert!(initial.error_code.is_none(), "{}", initial.status);
    assert!(controller.has_pending_operation());
    let completion = controller.poll_async();
    let still_pending = controller.has_pending_operation();
    release.send(()).unwrap();
    assert!(
        completion.is_none(),
        "personal state stole the command receipt: {completion:?}"
    );
    assert!(ready(&controller));
    assert!(
        still_pending,
        "personal load must not clear the author command gate"
    );
    let completed = controller.complete_pending_for_test(initial);
    assert!(completed.error_code.is_none(), "{}", completed.status);
    assert!(
        completed.model_changed,
        "expected the real asset creation receipt: {completed:?}"
    );
    assert!(
        controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .any(|asset| { asset.kind == AssetKind::Blueprint })
    );
}

struct ProbeProvider {
    inner: DesktopProjectStoreProvider,
    fail_read: AtomicBool,
    fail_write: AtomicBool,
    writes: AtomicU64,
    read_gate: Mutex<Option<mpsc::Receiver<()>>>,
}

fn failure(operation: &'static str) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(
        ProjectStoreErrorCode::Internal,
        operation,
        "injected failure",
    )
}

impl ProjectStoreProvider for ProbeProvider {
    fn capabilities(&self) -> ProjectStoreCapabilities {
        self.inner.capabilities()
    }
    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        self.inner.list_projects()
    }
    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        self.inner.create_project(request)
    }
    fn open_project(
        &self,
        locator: ProjectLocator,
        access: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        self.inner.open_project(locator, access)
    }
    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        let key = key.to_owned();
        Box::pin(async move {
            if key == USER_STATE_KEY {
                let gate = self.read_gate.lock().unwrap().take();
                if let Some(gate) = gate {
                    gate.recv().unwrap();
                }
                if self.fail_read.load(Ordering::Acquire) {
                    return Err(failure("read breakpoint state"));
                }
            }
            self.inner.read_user_state(project, &key).await
        })
    }
    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        let key = key.to_owned();
        Box::pin(async move {
            if key == USER_STATE_KEY {
                self.writes.fetch_add(1, Ordering::AcqRel);
                if self.fail_write.load(Ordering::Acquire) {
                    return Err(failure("write breakpoint state"));
                }
            }
            self.inner.write_user_state(project, &key, bytes).await
        })
    }
}

fn fixture() -> (
    tempfile::TempDir,
    Arc<ProbeProvider>,
    ProjectController,
    std::path::PathBuf,
) {
    std::fs::create_dir_all(ARTIFACT_ROOT).unwrap();
    let root = tempfile::Builder::new()
        .prefix("p2-controller-")
        .tempdir_in(ARTIFACT_ROOT)
        .unwrap();
    let path = root.path().join("Breakpoints.cell");
    let provider = Arc::new(ProbeProvider {
        inner: DesktopProjectStoreProvider::with_user_state_root(root.path().join("user-state")),
        fail_read: AtomicBool::new(false),
        fail_write: AtomicBool::new(false),
        writes: AtomicU64::new(0),
        read_gate: Mutex::new(None),
    });
    let session = pollster::block_on(
        crate::project_controller::document_project::create_v3_session(
            provider.as_ref(),
            ProjectCreateRequest {
                name: "Breakpoints".into(),
                locator: Some(ProjectLocator::DesktopPath(path.clone())),
            },
        ),
    )
    .unwrap();
    pollster::block_on(behavior_author::initialize_new_editor_project(
        session.as_ref(),
    ))
    .unwrap();
    let mut controller = ProjectController::new();
    controller.provider = Some(provider.clone());
    install(&mut controller, session);
    (root, provider, controller, path)
}

fn install(controller: &mut ProjectController, session: ProjectSessionHandle) {
    let outcome = controller.apply_task_event(ProjectTaskEvent::ProjectOpened {
        session,
        projects: Vec::new(),
        label: "breakpoint fixture".into(),
        browser_state: None,
        scene_tool_state: None,
        scene_tool_warning: None,
    });
    assert!(outcome.error_code.is_none(), "{}", outcome.status);
}

fn pump(controller: &mut ProjectController, ready: impl Fn(&ProjectController) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !ready(controller) {
        let _ = controller.poll_async();
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            controller.breakpoint_persistence_status()
        );
        std::thread::yield_now();
    }
}

fn ready(controller: &ProjectController) -> bool {
    controller.breakpoint_persistence_status().phase == BreakpointPersistencePhase::Ready
}

fn complete_author_operation(
    controller: &mut ProjectController,
    initial: ProjectControllerOutcome,
) {
    assert!(initial.error_code.is_none(), "{}", initial.status);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while controller.has_pending_operation() || controller.has_pending_publication() {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{}", outcome.status);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "author operation did not finish"
        );
        std::thread::yield_now();
    }
}

fn record(controller: &ProjectController) -> BreakpointRecord {
    let mut ids = SequenceIdGenerator::new(200);
    BreakpointRecord {
        target: BreakpointTarget {
            project: controller.current_project_id().unwrap(),
            asset: ids.generate(),
            definition: ids.generate(),
            graph: ids.generate(),
            node: ids.generate(),
        },
        enabled: true,
    }
}

#[test]
fn current_provider_save_close_reopen_preserves_personal_state_and_author_history() {
    let (_root, provider, mut controller, path) = fixture();
    pump(&mut controller, ready);
    let created = controller.create_asset(None, ProjectAssetTemplate::Ui);
    complete_author_operation(&mut controller, created);
    let project = controller.current_project_id().unwrap();
    let asset = *controller
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let opened = controller.open_document(project, asset);
    complete_author_operation(&mut controller, opened);
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let selected = controller.ui_select_node(root);
    complete_author_operation(&mut controller, selected);
    let edited = controller.ui_set_property(
        "name",
        cell_semantics::SemanticValue::Text("P2 published author document".into()),
    );
    complete_author_operation(&mut controller, edited);
    assert!(controller.ui_snapshot().unwrap().dirty);
    let session = controller.session.as_ref().unwrap().clone();
    let revision = session.current_explorer_snapshot().unwrap().generation;
    let cursor = session.author_cursor().unwrap();
    let history = format!("{:?}", session.history_state().unwrap());
    let mut record = record(&controller);
    let change = controller.set_breakpoint(0, record).unwrap();
    assert_eq!(change.generation, 1);
    assert_eq!(
        controller.breakpoint_persistence_status().phase,
        BreakpointPersistencePhase::Saving
    );
    assert!(!controller.set_breakpoint(1, record).unwrap().changed);
    pump(&mut controller, ready);
    assert_eq!(provider.writes.load(Ordering::Acquire), 1);
    assert_eq!(
        revision,
        session.current_explorer_snapshot().unwrap().generation
    );
    assert_eq!(cursor, session.author_cursor().unwrap());
    assert_eq!(history, format!("{:?}", session.history_state().unwrap()));
    assert!(controller.ui_snapshot().unwrap().dirty);
    let initial = controller.save_project();
    complete_author_operation(&mut controller, initial);
    let published_revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    let published = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            ),
            max_bytes: 1024 * 1024,
        },
        cell_storage::OperationContext::default(),
    ))
    .unwrap();
    assert!(!published.document.dirty);
    assert_eq!(published.saved_revision, Some(published_revision));
    // Leave this write unconsumed: close requests the existing flush and open
    // must finish that flush before the new session can load its personal state.
    record.enabled = false;
    controller.set_breakpoint(1, record).unwrap();
    assert_eq!(
        controller.breakpoint_persistence_status().phase,
        BreakpointPersistencePhase::Saving
    );
    drop(session);
    assert!(controller.close_project().error_code.is_none());
    assert_eq!(
        controller.breakpoint_persistence_status().phase,
        BreakpointPersistencePhase::Closed
    );
    let initial =
        controller.open_project_path_with_access(&path, "reopen", ProjectAccessMode::Writable);
    assert!(initial.error_code.is_none(), "{}", initial.status);
    assert!(
        controller.browser_state_writer.is_idle(),
        "the lifecycle flush must have completed"
    );
    pump(&mut controller, |c| !c.has_pending_operation() && ready(c));
    let configuration = controller.breakpoint_configuration().unwrap();
    assert_eq!(
        configuration
            .page(record.target.project, configuration.generation(), 0, 1)
            .unwrap()
            .records,
        vec![record]
    );
    assert_eq!(provider.writes.load(Ordering::Acquire), 2);
    assert_eq!(
        controller.current_catalog().unwrap().assets[&asset].current_revision,
        Some(published_revision)
    );
    let opened = controller.open_document(project, asset);
    complete_author_operation(&mut controller, opened);
    let reopened = controller.ui_snapshot().unwrap();
    assert!(!reopened.dirty);
    assert_eq!(
        reopened.document.as_ref().unwrap().nodes[&root].name,
        "P2 published author document"
    );
}

#[test]
fn breakpoint_load_completion_wakes_without_polling_or_ui_frames() {
    let (_root, provider, mut controller, _path) = fixture();
    let (release, gate) = mpsc::channel();
    *provider.read_gate.lock().unwrap() = Some(gate);
    let (notified, notification) = mpsc::channel();
    controller.set_breakpoint_completion_waker(Arc::new(move || {
        let _ = notified.send(());
    }));
    controller.poll_async();
    assert!(controller.debug_breakpoints.loads.is_pending());
    assert!(controller.breakpoint_load_pending());
    assert!(controller.needs_background_poll());
    assert!(
        !controller.has_pending_operation(),
        "personal reads must not block author editing"
    );
    assert!(notification.try_recv().is_err());
    release.send(()).unwrap();
    // No poll, render, sleep loop or UI exists between release and this receipt.
    notification
        .recv_timeout(Duration::from_secs(5))
        .expect("load completion must wake its host");
    assert!(
        controller.breakpoint_configuration().is_err(),
        "the wake does not consume the receipt"
    );
    controller.poll_async();
    assert!(ready(&controller));
    assert!(!controller.breakpoint_load_pending());
}

#[test]
fn host_completion_registration_reaches_breakpoint_loads() {
    let (_root, provider, mut controller, _path) = fixture();
    let (release, gate) = mpsc::channel();
    *provider.read_gate.lock().unwrap() = Some(gate);
    let (notified, notification) = mpsc::channel();
    // This intentionally exercises the public host registration, rather than
    // installing a private test-only callback on the breakpoint task host.
    controller.set_host_completion_waker(Arc::new(move || {
        let _ = notified.send(());
    }));
    controller.poll_async();
    release.send(()).unwrap();
    notification
        .recv_timeout(Duration::from_secs(5))
        .expect("set_host_completion_waker must include breakpoint loads");
    controller.poll_async();
    assert!(ready(&controller));
}

#[test]
fn loading_and_failed_reads_cannot_overwrite_existing_configuration() {
    let (_root, provider, mut controller, _path) = fixture();
    let record = record(&controller);
    let mut saved = BreakpointConfiguration::new(record.target.project);
    saved.set(0, record).unwrap();
    let bytes = saved.save(record.target.project).unwrap().bytes;
    pollster::block_on(provider.inner.write_user_state(
        record.target.project,
        USER_STATE_KEY,
        bytes.clone(),
    ))
    .unwrap();
    assert!(controller.set_breakpoint(0, record).is_err());
    assert!(
        controller
            .clear_breakpoints(record.target.project, 0)
            .is_err()
    );
    provider.fail_read.store(true, Ordering::Release);
    pump(&mut controller, |c| {
        c.breakpoint_persistence_status().phase == BreakpointPersistencePhase::Error
    });
    assert!(controller.breakpoint_configuration().is_err());
    assert!(controller.remove_breakpoint(0, record.target).is_err());
    assert!(controller.retry_breakpoint_persistence().is_err());
    assert_eq!(provider.writes.load(Ordering::Acquire), 0);
    assert_eq!(
        pollster::block_on(
            provider
                .inner
                .read_user_state(record.target.project, USER_STATE_KEY)
        )
        .unwrap(),
        Some(bytes)
    );
}

#[test]
fn corrupt_current_configuration_is_an_error_not_an_empty_model() {
    let (_root, provider, mut controller, _path) = fixture();
    let record = record(&controller);
    pollster::block_on(provider.inner.write_user_state(
        record.target.project,
        USER_STATE_KEY,
        b"{".to_vec(),
    ))
    .unwrap();
    pump(&mut controller, |c| {
        c.breakpoint_persistence_status().phase == BreakpointPersistencePhase::Error
    });
    assert!(controller.set_breakpoint(0, record).is_err());
    assert!(
        controller
            .clear_breakpoints(record.target.project, 0)
            .is_err()
    );
    assert_eq!(provider.writes.load(Ordering::Acquire), 0);
    assert_eq!(
        pollster::block_on(
            provider
                .inner
                .read_user_state(record.target.project, USER_STATE_KEY)
        )
        .unwrap(),
        Some(b"{".to_vec())
    );
}

#[test]
fn writer_failure_preserves_unsaved_model_and_explicit_retry_uses_same_writer() {
    let (_root, provider, mut controller, _path) = fixture();
    pump(&mut controller, ready);
    provider.fail_write.store(true, Ordering::Release);
    let record = record(&controller);
    controller.set_breakpoint(0, record).unwrap();
    pump(&mut controller, |c| {
        c.breakpoint_persistence_status().phase == BreakpointPersistencePhase::Error
    });
    assert_eq!(controller.breakpoint_configuration().unwrap().len(), 1);
    assert_eq!(
        controller.breakpoint_persistence_status().saved_generation,
        Some(0)
    );
    assert!(!controller.set_breakpoint(1, record).unwrap().changed);
    assert_eq!(provider.writes.load(Ordering::Acquire), 1);
    provider.fail_write.store(false, Ordering::Release);
    controller.retry_breakpoint_persistence().unwrap();
    pump(&mut controller, ready);
    assert_eq!(
        controller.breakpoint_persistence_status().saved_generation,
        Some(1)
    );
    assert_eq!(provider.writes.load(Ordering::Acquire), 2);
}

#[test]
fn older_writer_receipt_and_unrelated_keys_cannot_acknowledge_newer_model() {
    let (_root, _provider, mut controller, _path) = fixture();
    pump(&mut controller, ready);
    let mut record = record(&controller);
    // Advance the shared writer independently of the breakpoint model.
    assert!(
        controller
            .persist_workspace_preference(record.target.project, "p2-test-preference", vec![1])
            .is_none()
    );
    controller.set_breakpoint(0, record).unwrap();
    let old = controller
        .breakpoint_persistence_status()
        .writer_generation
        .unwrap();
    assert_ne!(old, 1);
    record.enabled = false;
    controller.set_breakpoint(1, record).unwrap();
    let latest = controller
        .breakpoint_persistence_status()
        .writer_generation
        .unwrap();
    assert!(latest > old);
    assert!(
        controller.consume_breakpoint_write_completion(&ProjectUserStateWriteCompletion {
            key: ProjectUserStateKey::new(record.target.project, USER_STATE_KEY),
            generation: old,
            result: Ok(()),
        })
    );
    assert!(
        !controller.consume_breakpoint_write_completion(&ProjectUserStateWriteCompletion {
            key: ProjectUserStateKey::new(record.target.project, "other"),
            generation: latest,
            result: Ok(()),
        })
    );
    assert_eq!(
        controller.breakpoint_persistence_status().saved_generation,
        Some(0)
    );
    assert_eq!(
        controller.breakpoint_persistence_status().phase,
        BreakpointPersistencePhase::Saving
    );
    pump(&mut controller, ready);
    assert_eq!(
        controller.breakpoint_persistence_status().saved_generation,
        Some(2)
    );
}

#[test]
fn same_project_reopen_retires_delayed_load_and_its_failure() {
    let (_root, provider, mut controller, _path) = fixture();
    let old = controller
        .debug_breakpoints
        .current
        .as_ref()
        .unwrap()
        .identity;
    let (release, receive) = mpsc::channel();
    *provider.read_gate.lock().unwrap() = Some(receive);
    controller.poll_async();
    assert!(controller.debug_breakpoints.loads.is_pending());
    let session = controller.session.as_ref().unwrap().clone();
    install(&mut controller, session);
    let new = controller
        .debug_breakpoints
        .current
        .as_ref()
        .unwrap()
        .identity;
    assert_eq!(old.project, new.project);
    assert_ne!(old.session_generation, new.session_generation);
    assert_ne!(old.serial, new.serial);
    assert!(!controller.apply_breakpoint_load(LoadedConfiguration {
        identity: old,
        result: Err("late failure".into()),
    }));
    assert_eq!(
        controller.breakpoint_persistence_status().phase,
        BreakpointPersistencePhase::Loading
    );
    release.send(()).unwrap();
    pump(&mut controller, ready);
    assert_eq!(
        controller
            .debug_breakpoints
            .current
            .as_ref()
            .unwrap()
            .identity,
        new
    );
    assert_eq!(controller.breakpoint_configuration().unwrap().len(), 0);
}

#[test]
fn explicit_remove_clear_are_idempotent_and_stale_or_foreign_mutations_fail() {
    let (_root, provider, mut controller, _path) = fixture();
    pump(&mut controller, ready);
    let record = record(&controller);
    controller.set_breakpoint(0, record).unwrap();
    assert!(controller.remove_breakpoint(0, record.target).is_err());
    let mut foreign = record.target;
    foreign.project = SequenceIdGenerator::new(9999).generate();
    assert!(controller.remove_breakpoint(1, foreign).is_err());
    assert!(controller.clear_breakpoints(foreign.project, 1).is_err());
    assert!(
        controller
            .remove_breakpoint(1, record.target)
            .unwrap()
            .changed
    );
    pump(&mut controller, ready);
    let writes = provider.writes.load(Ordering::Acquire);
    assert!(
        !controller
            .remove_breakpoint(2, record.target)
            .unwrap()
            .changed
    );
    assert!(
        !controller
            .clear_breakpoints(record.target.project, 2)
            .unwrap()
            .changed
    );
    assert_eq!(provider.writes.load(Ordering::Acquire), writes);
    controller.set_breakpoint(2, record).unwrap();
    assert!(
        controller
            .clear_breakpoints(record.target.project, 3)
            .unwrap()
            .changed
    );
    pump(&mut controller, ready);
    assert_eq!(controller.breakpoint_configuration().unwrap().len(), 0);
}

#[test]
fn switching_projects_keeps_user_state_keys_isolated() {
    let (root, provider, mut controller, _path) = fixture();
    pump(&mut controller, ready);
    let first = record(&controller);
    controller.set_breakpoint(0, first).unwrap();
    // Switch while the write is queued; the normal bind requests the shared flush.
    let session = pollster::block_on(
        crate::project_controller::document_project::create_v3_session(
            provider.as_ref(),
            ProjectCreateRequest {
                name: "Other".into(),
                locator: Some(ProjectLocator::DesktopPath(root.path().join("Other.cell"))),
            },
        ),
    )
    .unwrap();
    install(&mut controller, session);
    pump(&mut controller, ready);
    assert_ne!(controller.current_project_id(), Some(first.target.project));
    assert_eq!(controller.breakpoint_configuration().unwrap().len(), 0);
    assert!(controller.set_breakpoint(0, first).is_err());
    let bytes = pollster::block_on(
        provider
            .inner
            .read_user_state(first.target.project, USER_STATE_KEY),
    )
    .unwrap()
    .unwrap();
    let mut loaded = BreakpointConfiguration::new(first.target.project);
    loaded.restore(first.target.project, 0, &bytes).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(provider.writes.load(Ordering::Acquire), 1);
}
