use super::super::tests::render_recipe_author_tests;
use super::*;
use asset_preview::render_recipe_inspector::*;
use cell_3d::render_recipe::*;

fn fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller, asset) = render_recipe_author_tests::fixture(name);
    let request = render_recipe_author_tests::request(&controller, asset, 0.);
    let initial = controller.apply_render_recipe_author(request);
    let completed = controller.complete_pending_for_test(initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    render_recipe_author_tests::read(&mut controller, asset);
    (dir, controller, asset)
}
fn candidate(
    controller: &mut ProjectController,
    asset: AssetId,
    generation: u64,
    kind: RecipeCandidateKind,
    exposure: f32,
) {
    let frame = controller.render_recipe_author_frame(asset).unwrap();
    let author = frame.author.unwrap();
    let mut definition = RenderRecipeAsset::decode(&author.document.bytes)
        .unwrap()
        .definition();
    definition.settings.stage = RecipeStage::None;
    definition.settings.lighting = RecipeLighting::None;
    definition.settings.output.exposure_ev = exposure;
    candidate_definition(controller, asset, generation, kind, &definition);
}
fn candidate_definition(
    controller: &mut ProjectController,
    asset: AssetId,
    generation: u64,
    kind: RecipeCandidateKind,
    definition: &AuthorRecipeDefinition,
) {
    let frame = controller.render_recipe_author_frame(asset).unwrap();
    let author = frame.author.unwrap();
    let version = RecipeAuthorVersion {
        project: author.project,
        asset,
        project_revision: author.project_revision,
        author_revision: author.document.revision,
    };
    let lease = frame.lease;
    let options = frame.options_generation;
    controller.set_recipe_preview_candidate(
        Some(RecipePreviewCandidate {
            version,
            lease,
            generation,
            kind,
            definition,
        }),
        options,
    );
}
fn wait_source(controller: &mut ProjectController, asset: AssetId) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let _ = controller.poll_async();
        match controller.recipe_trace_frozen_input(asset) {
            Ok(Some(_)) => return,
            Err(e) if e.code() != ProjectSessionErrorCode::Busy => panic!("{e}"),
            _ => {}
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            controller.recipe_preview_diagnostic()
        );
        std::thread::yield_now();
    }
}
fn wait_trace(controller: &mut ProjectController, asset: AssetId) -> Arc<TraceRecipePreviewData> {
    let deadline = Instant::now() + Duration::from_secs(15);
    controller.request_trace_recipe_preview(asset);
    loop {
        let _ = controller.poll_async();
        if let Some(data) = controller.trace_recipe_preview_data(asset) {
            return data;
        }
        assert!(
            controller.trace_recipe_preview_error(asset).is_none(),
            "{:?}",
            controller.trace_recipe_preview_error(asset)
        );
        assert!(Instant::now() < deadline, "Trace input did not complete");
        std::thread::yield_now();
    }
}

#[test]
fn trace_recipe_host_author_draft_cancel_hot32_without_history_changes() {
    let (_dir, mut controller, asset) = fixture("TraceCPUHostRoundtrip");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let author = wait_trace(&mut controller, asset);
    controller.set_trace_recipe_external_cpu_bytes(author.retained_cpu_upper_bytes());
    for n in 0..32 {
        candidate(
            &mut controller,
            asset,
            n + 2,
            RecipeCandidateKind::Draft,
            n as f32 / 10.,
        );
        wait_source(&mut controller, asset);
        let draft = wait_trace(&mut controller, asset);
        assert!(Arc::ptr_eq(author.configured(), draft.configured()));
        assert!(Arc::ptr_eq(author.prepared(), draft.prepared()));
        assert_eq!(draft.output().exposure_ev, n as f32 / 10.);
        assert!(
            controller
                .recipe_traces
                .previous
                .as_ref()
                .unwrap()
                .statistics()
                .reused_phase_base
        );
    }
    candidate(&mut controller, asset, 40, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let cancelled = wait_trace(&mut controller, asset);
    assert_eq!(cancelled.output().exposure_ev, 0.);
    assert!(Arc::ptr_eq(author.prepared(), cancelled.prepared()));
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    controller.clear_trace_recipe_preview();
    assert!(controller.trace_recipe_preview_data(asset).is_none());
}

#[test]
fn trace_recipe_host_external_budget_overflow_is_terminal_without_dispatch() {
    let (_dir, mut controller, asset) = fixture("TraceCPUBudget");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let _ = wait_trace(&mut controller, asset);
    controller.set_trace_recipe_external_cpu_bytes(u64::MAX);
    assert!(!controller.request_trace_recipe_preview(asset));
    assert!(!controller.recipe_traces.tasks.is_pending());
    assert!(
        controller
            .trace_recipe_preview_error(asset)
            .unwrap()
            .contains("overflow")
    );
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

use cell_project::*;
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicUsize},
};
// Only transport status is injected; actual Project bytes/versions/commands are delegated.
struct GatePort {
    inner: ProjectSessionHandle,
    denied_asset: AssetId,
    mode: AtomicU8,
    forbid_io: AtomicBool,
    io_reads: AtomicUsize,
}
fn gate_error(code: ProjectSessionErrorCode, message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "Trace Host test transport", message)
}
impl GatePort {
    fn io(&self) -> Result<(), ProjectSessionPortError> {
        self.io_reads.fetch_add(1, Ordering::SeqCst);
        if self.forbid_io.load(Ordering::SeqCst) {
            Err(gate_error(
                ProjectSessionErrorCode::Internal,
                "hot Trace lane performed source IO",
            ))
        } else {
            Ok(())
        }
    }
}
impl ProjectSessionQueryPort for GatePort {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        if self.mode.load(Ordering::SeqCst) == 1 {
            return Err(gate_error(
                ProjectSessionErrorCode::Busy,
                "controlled metadata Busy",
            ));
        }
        self.inner.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.io()?;
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(project, expected)
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.inner.has_unsaved_author_changes()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        if self.mode.load(Ordering::SeqCst) == 2 && a.contains(&self.denied_asset) {
            return Err(gate_error(
                ProjectSessionErrorCode::PermissionDenied,
                "controlled current permission revoked",
            ));
        }
        self.inner.authorize_asset_views(p, a, r)
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.io()?;
            self.inner.read_author_document(r, c).await
        })
    }
    fn read_saved_author_document(
        &self,
        r: ProjectSavedAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
        Box::pin(async move {
            self.io()?;
            self.inner.read_saved_author_document(r, c).await
        })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            self.io()?;
            self.inner.read_resource_blob(r, c).await
        })
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        self.inner.read_asset_metadata(p, a, r)
    }
}
impl ProjectSessionAdapterPort for GatePort {
    fn register_domain_adapter(
        &self,
        a: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for GatePort {
    #[cfg(feature = "memory-authoring-test")]
    fn accept_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.inner
            .accept_session_edit(command_id, command, label, published, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn prepare_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectPreparedSessionEdit> {
        self.inner
            .prepare_session_edit(command_id, command, label, published, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn apply_prepared_session_edit(
        &self,
        plan: ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.inner.apply_prepared_session_edit(plan)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
    fn execute_command(
        &self,
        c: ProjectCommand,
        l: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.execute_command(c, l)
    }
    fn execute_command_at_revision(
        &self,
        c: ProjectCommand,
        l: String,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.execute_command_at_revision(c, l, r)
    }
    fn prepare_command(
        &self,
        c: ProjectCommand,
        l: String,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        self.inner.prepare_command(c, l, r)
    }
    fn apply_prepared(
        &self,
        p: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.apply_prepared(p)
    }
}
impl ProjectSessionExternalPort for GatePort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}
fn gated_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId, Arc<GatePort>) {
    let (dir, mut controller, asset) = fixture(name);
    let gate = Arc::new(GatePort {
        inner: controller.session.clone().unwrap(),
        denied_asset: controller
            .session
            .as_ref()
            .unwrap()
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Material)
            .unwrap()
            .id,
        mode: AtomicU8::new(0),
        forbid_io: AtomicBool::new(false),
        io_reads: AtomicUsize::new(0),
    });
    controller.session = Some(gate.clone());
    controller.invalidate_render_recipe_author_projection();
    render_recipe_author_tests::read(&mut controller, asset);
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    (dir, controller, asset, gate)
}
fn wait_deferred(controller: &mut ProjectController) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.recipe_traces.deferred.is_none() {
        let _ = controller.service_trace_recipe_preview();
        assert!(
            Instant::now() < deadline,
            "actual CPU receipt did not reach Busy tail"
        );
        std::thread::yield_now();
    }
}
fn start_actual_cpu(controller: &mut ProjectController, asset: AssetId) {
    let deadline = Instant::now() + Duration::from_secs(15);
    controller.request_trace_recipe_preview(asset);
    while !controller.recipe_traces.tasks.is_pending() {
        let _ = controller.service_trace_recipe_preview();
        assert!(Instant::now() < deadline, "CPU was not actually dispatched");
        assert!(controller.trace_recipe_preview_error(asset).is_none());
        std::thread::yield_now();
    }
}
#[test]
fn trace_recipe_host_actual_tail_busy_recovers_and_completed_deferred_does_not_block_command() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUTailBusy");
    let history = gate.inner.history_state().unwrap();
    assert!(controller.request_trace_recipe_preview(asset));
    gate.mode.store(1, Ordering::SeqCst);
    wait_deferred(&mut controller);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert!(!controller.background_read_in_flight());
    gate.mode.store(0, Ordering::SeqCst);
    let data = wait_trace(&mut controller, asset);
    assert_eq!(data.key().candidate_generation, 1);
    assert_eq!(gate.inner.history_state().unwrap(), history);
    candidate(&mut controller, asset, 2, RecipeCandidateKind::Draft, 1.);
    wait_source(&mut controller, asset);
    start_actual_cpu(&mut controller, asset);
    gate.mode.store(1, Ordering::SeqCst);
    wait_deferred(&mut controller);
    gate.mode.store(0, Ordering::SeqCst);
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    let completed = controller.complete_pending_for_test(initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    assert!(controller.recipe_traces.deferred.is_none());
    assert_eq!(
        gate.inner.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert!(controller.trace_recipe_preview_data(asset).is_none());
}
#[test]
fn trace_recipe_host_hot32_forbids_body_catalog_and_blob_io() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUHotNoIO");
    let author = wait_trace(&mut controller, asset);
    controller.set_trace_recipe_external_cpu_bytes(author.retained_cpu_upper_bytes());
    let reads = gate.io_reads.load(Ordering::SeqCst);
    let cache = controller.resource_cache.stats();
    let history = gate.inner.history_state().unwrap();
    gate.forbid_io.store(true, Ordering::SeqCst);
    for n in 0..32 {
        candidate(
            &mut controller,
            asset,
            n + 2,
            RecipeCandidateKind::Draft,
            n as f32 / 10.,
        );
        wait_source(&mut controller, asset);
        let data = wait_trace(&mut controller, asset);
        assert!(Arc::ptr_eq(data.prepared(), author.prepared()));
        assert!(Arc::ptr_eq(data.configured(), author.configured()));
    }
    assert_eq!(gate.io_reads.load(Ordering::SeqCst), reads);
    assert_eq!(controller.resource_cache.stats(), cache);
    assert_eq!(gate.inner.history_state().unwrap(), history);
}
fn hold_cpu(controller: &mut ProjectController) -> Arc<(Mutex<bool>, Condvar)> {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let worker_gate = gate.clone();
    controller.recipe_traces.tasks = ProjectTaskHost::with_spawner(Arc::new(move |name, task| {
        let worker_gate = worker_gate.clone();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let (lock, wake) = &*worker_gate;
                let mut ready = lock.lock().unwrap();
                while !*ready {
                    ready = wake.wait(ready).unwrap();
                }
                drop(ready);
                task();
            })
            .map(|_| ())
    }));
    gate
}
fn release_cpu(gate: &Arc<(Mutex<bool>, Condvar)>) {
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
}
fn drain_cpu(controller: &mut ProjectController) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.recipe_traces.tasks.is_pending() || controller.recipe_traces.pending.is_some()
    {
        let _ = controller.service_trace_recipe_preview();
        assert!(
            Instant::now() < deadline,
            "original CPU future was not drained"
        );
        std::thread::yield_now();
    }
}
#[test]
fn trace_recipe_host_cancel_and_late_wrong_real_session_drain_original_future() {
    let (_dir, mut controller, asset) = fixture("TraceCPUCancel");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let gate = hold_cpu(&mut controller);
    assert!(controller.request_trace_recipe_preview(asset));
    controller.clear_trace_recipe_preview();
    assert!(controller.recipe_traces.tasks.is_pending());
    release_cpu(&gate);
    drain_cpu(&mut controller);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    let (_other_dir, other, _other_asset) = fixture("TraceCPUOtherSession");
    let other_history = other.session.as_ref().unwrap().history_state().unwrap();
    controller.recipe_traces.tasks = ProjectTaskHost::new();
    let gate = hold_cpu(&mut controller);
    assert!(controller.request_trace_recipe_preview(asset));
    let original_session = controller.session.clone().unwrap();
    controller.session = other.session.clone();
    release_cpu(&gate);
    drain_cpu(&mut controller);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert_eq!(original_session.history_state().unwrap(), history);
    assert_eq!(
        other.session.as_ref().unwrap().history_state().unwrap(),
        other_history
    );
    controller.clear_trace_recipe_preview();
}
#[test]
fn trace_recipe_host_permission_options_and_lease_changes_reject_completed_input() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUStaleTail");
    let history = gate.inner.history_state().unwrap();
    assert!(controller.request_trace_recipe_preview(asset));
    gate.mode.store(2, Ordering::SeqCst);
    drain_cpu(&mut controller);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert!(
        controller
            .trace_recipe_preview_error(asset)
            .unwrap()
            .contains("revoked")
    );
    gate.mode.store(0, Ordering::SeqCst);
    controller.clear_trace_recipe_preview();
    let _ = wait_trace(&mut controller, asset);
    controller.render_recipe_author.options_generation += 1;
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    controller.render_recipe_author.options_generation -= 1;
    controller
        .render_recipe_author
        .lease
        .as_mut()
        .unwrap()
        .view_generation += 1;
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert_eq!(gate.inner.history_state().unwrap(), history);
}

#[test]
fn trace_recipe_host_unbound_real_recipe_does_not_drive_idle_poll_forever() {
    let (_dir, mut controller, asset) = render_recipe_author_tests::fixture("TraceCPUUnbound");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.recipe_preview_error(asset).is_none() {
        let _ = controller.poll_async();
        assert!(
            Instant::now() < deadline,
            "real missing Model source was not reported"
        );
        std::thread::yield_now();
    }
    assert!(!controller.request_trace_recipe_preview(asset));
    assert!(!controller.recipe_traces.tasks.is_pending());
    assert!(!controller.recipe_traces.is_pending());
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert!(controller.trace_recipe_preview_error(asset).is_some());
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

#[test]
fn trace_recipe_host_late_scalar_key_never_installs_old_view_then_reuses_phase() {
    let (_dir, mut controller, asset) = fixture("TraceCPULateScalar");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let gate = hold_cpu(&mut controller);
    assert!(controller.request_trace_recipe_preview(asset));
    candidate(&mut controller, asset, 2, RecipeCandidateKind::Draft, 1.25);
    wait_source(&mut controller, asset);
    assert!(controller.recipe_traces.tasks.is_pending());
    assert!(controller.recipe_traces.data.is_none());
    release_cpu(&gate);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let _ = controller.poll_async();
        if let Some(data) = controller.recipe_traces.data.as_ref() {
            assert_eq!(data.key().candidate_generation, 2);
            assert_eq!(data.key().kind, RecipeCandidateKind::Draft);
        }
        if let Some(data) = controller.trace_recipe_preview_data(asset) {
            assert_eq!(data.output().exposure_ev, 1.25);
            assert!(
                controller
                    .recipe_traces
                    .previous
                    .as_ref()
                    .unwrap()
                    .statistics()
                    .reused_phase_base
            );
            break;
        }
        assert!(
            Instant::now() < deadline,
            "late scalar input did not complete"
        );
        std::thread::yield_now();
    }
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

#[test]
fn trace_recipe_host_ready_external_changes_readmit_same_arc_without_dispatch() {
    let (_dir, mut controller, asset) = fixture("TraceCPUExternalReady");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let data = wait_trace(&mut controller, asset);
    let count = controller.recipe_traces.dispatch_count;
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let historical = data.retained_cpu_upper_bytes();
    let owned = data.retained_owned_cpu_upper_bytes();
    for n in 0..32 {
        let external = if n % 2 == 0 {
            8 * 1024 * 1024
        } else {
            16 * 1024 * 1024
        };
        controller.set_trace_recipe_external_cpu_bytes(external);
        let _ = controller.service_trace_recipe_preview();
        let current = controller.trace_recipe_preview_data(asset).unwrap();
        assert!(Arc::ptr_eq(&data, &current));
        assert_eq!(current.retained_cpu_upper_bytes(), historical);
        assert_eq!(
            controller.recipe_traces.admission_upper,
            Some(owned + external)
        );
        assert_eq!(controller.recipe_traces.dispatch_count, count);
    }
    controller.set_trace_recipe_external_cpu_bytes(512 * 1024 * 1024 - owned + 1);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert!(
        controller
            .trace_recipe_preview_error(asset)
            .unwrap()
            .contains("budget")
    );
    assert!(!controller.request_trace_recipe_preview(asset));
    for _ in 0..16 {
        let _ = controller.service_trace_recipe_preview();
    }
    assert_eq!(controller.recipe_traces.dispatch_count, count);
    controller.set_trace_recipe_external_cpu_bytes(0);
    let current = controller.trace_recipe_preview_data(asset).unwrap();
    assert!(Arc::ptr_eq(&data, &current));
    assert!(controller.trace_recipe_preview_error(asset).is_none());
    assert_eq!(controller.recipe_traces.dispatch_count, count);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

#[test]
fn trace_recipe_host_running_external_change_drains_then_dispatches_latest_once() {
    let (_dir, mut controller, asset) = fixture("TraceCPUExternalRunning");
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let gate = hold_cpu(&mut controller);
    assert!(controller.request_trace_recipe_preview(asset));
    assert_eq!(controller.recipe_traces.dispatch_count, 1);
    controller.set_trace_recipe_external_cpu_bytes(8 * 1024 * 1024);
    controller.set_trace_recipe_external_cpu_bytes(16 * 1024 * 1024);
    for _ in 0..32 {
        controller.set_trace_recipe_external_cpu_bytes(16 * 1024 * 1024);
        let _ = controller.service_trace_recipe_preview();
    }
    assert!(controller.recipe_traces.tasks.is_pending());
    assert_eq!(controller.recipe_traces.dispatch_count, 1);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    release_cpu(&gate);
    let data = wait_trace(&mut controller, asset);
    assert_eq!(controller.recipe_traces.dispatch_count, 2);
    assert_eq!(
        data.retained_cpu_upper_bytes() - data.retained_owned_cpu_upper_bytes(),
        16 * 1024 * 1024
    );
    for _ in 0..32 {
        controller.set_trace_recipe_external_cpu_bytes(16 * 1024 * 1024);
        let _ = controller.service_trace_recipe_preview();
        assert!(Arc::ptr_eq(
            &data,
            &controller.trace_recipe_preview_data(asset).unwrap()
        ));
    }
    assert_eq!(controller.recipe_traces.dispatch_count, 2);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

#[test]
fn trace_recipe_host_completed_deferred_external_change_readmits_without_restart() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUExternalDeferred");
    assert!(controller.request_trace_recipe_preview(asset));
    gate.mode.store(1, Ordering::SeqCst);
    wait_deferred(&mut controller);
    let deferred_data = controller
        .recipe_traces
        .deferred
        .as_ref()
        .unwrap()
        .result
        .as_ref()
        .unwrap()
        .1
        .clone();
    let count = controller.recipe_traces.dispatch_count;
    controller.set_trace_recipe_external_cpu_bytes(8 * 1024 * 1024);
    gate.mode.store(0, Ordering::SeqCst);
    let installed = wait_trace(&mut controller, asset);
    assert!(Arc::ptr_eq(&deferred_data, &installed));
    assert_eq!(
        controller.recipe_traces.admission_upper,
        Some(installed.retained_owned_cpu_upper_bytes() + 8 * 1024 * 1024)
    );
    assert_eq!(controller.recipe_traces.dispatch_count, count);
}

#[test]
fn trace_recipe_host_scoped_clear_other_real_asset_preserves_current_dto() {
    let (_dir, mut controller, asset) = fixture("TraceCPUScopedClear");
    let initial = controller.create_asset(None, ProjectAssetTemplate::RenderRecipe);
    let completed = controller.complete_pending_for_test(initial);
    assert!(completed.error_code.is_none(), "{completed:?}");
    let other_asset = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == scene_editor::render_recipe_asset_kind() && a.id != asset)
        .unwrap()
        .id;
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    let completed = controller.complete_pending_for_test(opened);
    assert!(completed.error_code.is_none());
    render_recipe_author_tests::read(&mut controller, asset);
    candidate(&mut controller, asset, 1, RecipeCandidateKind::Author, 0.);
    wait_source(&mut controller, asset);
    let data = wait_trace(&mut controller, asset);
    let count = controller.recipe_traces.dispatch_count;
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    controller.clear_trace_recipe_preview_for_asset(other_asset);
    let current = controller.trace_recipe_preview_data(asset).unwrap();
    assert!(Arc::ptr_eq(&data, &current));
    assert_eq!(controller.recipe_traces.wanted, Some(asset));
    assert_eq!(controller.recipe_traces.dispatch_count, count);
    controller.clear_trace_recipe_preview_for_asset(asset);
    assert!(controller.recipe_traces.wanted.is_none());
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

#[test]
fn trace_recipe_host_cold_busy_releases_old_private_phase_before_current_readmission() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUColdDeferredOwners");
    let old_data = wait_trace(&mut controller, asset);
    let old_input = Arc::downgrade(controller.recipe_traces.previous.as_ref().unwrap());
    let old_configured = Arc::downgrade(old_data.configured());
    let old_prepared = Arc::downgrade(old_data.prepared());
    drop(old_data); // No outside-lane old DTO remains in this case.
    let frame = controller.render_recipe_author_frame(asset).unwrap();
    let mut definition = RenderRecipeAsset::decode(&frame.author.unwrap().document.bytes)
        .unwrap()
        .definition();
    definition.settings.stage = RecipeStage::None;
    definition.settings.lighting = RecipeLighting::None;
    definition.environment = RecipeEnvironment::None; // A real cold source change.
    let history = gate.inner.history_state().unwrap();
    candidate_definition(
        &mut controller,
        asset,
        2,
        RecipeCandidateKind::Draft,
        &definition,
    );
    wait_source(&mut controller, asset);
    start_actual_cpu(&mut controller, asset);
    gate.mode.store(1, Ordering::SeqCst);
    wait_deferred(&mut controller);
    assert!(controller.recipe_traces.previous.is_none());
    assert!(controller.recipe_traces.previous_owned_upper.is_none());
    assert!(old_input.upgrade().is_none());
    assert!(old_configured.upgrade().is_none());
    assert!(old_prepared.upgrade().is_none());
    let deferred_data = controller
        .recipe_traces
        .deferred
        .as_ref()
        .unwrap()
        .result
        .as_ref()
        .unwrap()
        .1
        .clone();
    assert!(matches!(
        deferred_data.key().environment,
        asset_preview::render_recipe_data::RecipePreviewEnvironmentKey::Black
    ));
    let owned = deferred_data.retained_owned_cpu_upper_bytes();
    let count = controller.recipe_traces.dispatch_count;
    let exact_external = 512 * 1024 * 1024 - owned;
    controller.set_trace_recipe_external_cpu_bytes(exact_external + 1);
    assert!(controller.trace_recipe_preview_data(asset).is_none());
    assert!(
        controller
            .trace_recipe_preview_error(asset)
            .unwrap()
            .contains("budget")
    );
    controller.set_trace_recipe_external_cpu_bytes(exact_external);
    assert!(controller.trace_recipe_preview_error(asset).is_none());
    assert_eq!(
        controller.recipe_traces.admission_upper,
        Some(512 * 1024 * 1024)
    );
    controller.set_trace_recipe_external_cpu_bytes(8 * 1024 * 1024);
    gate.mode.store(0, Ordering::SeqCst);
    let installed = wait_trace(&mut controller, asset);
    assert!(Arc::ptr_eq(&deferred_data, &installed));
    assert!(
        !controller
            .recipe_traces
            .previous
            .as_ref()
            .unwrap()
            .statistics()
            .reused_phase_base
    );
    assert_eq!(controller.recipe_traces.dispatch_count, count);
    assert_eq!(gate.inner.history_state().unwrap(), history);
}

#[test]
fn trace_recipe_host_old_dto_pending_deadline_after_one_source_completion_dispatches_new_key() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUIdleDraftDeadline");
    let old = wait_trace(&mut controller, asset);
    let history = gate.inner.history_state().unwrap();
    let before = controller.recipe_traces.dispatch_count;
    candidate(&mut controller, asset, 2, RecipeCandidateKind::Draft, 1.25);
    // Consume the actual existing reader once, without driving the CPU lane or
    // sending another candidate/input. This models a paused view's sole source wake.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut source_receipts = 0;
    loop {
        if controller.poll_recipe_preview().is_some() {
            source_receipts += 1;
        }
        match controller.recipe_trace_frozen_input(asset) {
            Ok(Some(_)) => break,
            Err(error) if error.code() != ProjectSessionErrorCode::Busy => panic!("{error}"),
            _ => {}
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(source_receipts, 1);
    gate.mode.store(1, Ordering::SeqCst);
    let _ = controller.service_trace_recipe_preview();
    assert!(Arc::ptr_eq(
        &old,
        controller.recipe_traces.data.as_ref().unwrap()
    ));
    assert!(controller.recipe_traces.retry_at.is_some());
    assert!(
        controller.recipe_traces.is_pending(),
        "{}",
        controller.trace_recipe_preview_diagnostic()
    );
    assert!(controller.needs_background_poll());
    assert_eq!(controller.recipe_traces.dispatch_count, before);
    gate.mode.store(0, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(15);
    let current = loop {
        assert!(
            controller.needs_background_poll(),
            "{}",
            controller.trace_recipe_preview_diagnostic()
        );
        // Existing Host deadline polling only. No second request/candidate/update.
        let _ = controller.poll_async();
        if let Some(data) = controller.trace_recipe_preview_data(asset) {
            if data.key().candidate_generation == 2 {
                break data;
            }
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            controller.trace_recipe_preview_diagnostic()
        );
        std::thread::yield_now();
    };
    assert_eq!(current.output().exposure_ev, 1.25);
    assert!(Arc::ptr_eq(current.prepared(), old.prepared()));
    assert_eq!(controller.recipe_traces.dispatch_count, before + 1);
    assert!(controller.recipe_traces.retry_at.is_none());
    assert!(!controller.recipe_traces.is_pending());
    assert_eq!(gate.inner.history_state().unwrap(), history);
}

#[test]
fn trace_recipe_host_same_key_busy_deadline_is_consumed_without_rebuild_or_idle_poll() {
    let (_dir, mut controller, asset, gate) = gated_fixture("TraceCPUSameKeyBusyIdle");
    let data = wait_trace(&mut controller, asset);
    let before = controller.recipe_traces.dispatch_count;
    gate.mode.store(1, Ordering::SeqCst);
    let _ = controller.service_trace_recipe_preview();
    assert!(controller.recipe_traces.is_pending());
    gate.mode.store(0, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.recipe_traces.is_pending() {
        let _ = controller.poll_async();
        assert!(
            Instant::now() < deadline,
            "{}",
            controller.trace_recipe_preview_diagnostic()
        );
        std::thread::yield_now();
    }
    assert!(controller.recipe_traces.retry_at.is_none());
    assert!(Arc::ptr_eq(
        &data,
        &controller.trace_recipe_preview_data(asset).unwrap()
    ));
    assert_eq!(controller.recipe_traces.dispatch_count, before);
    gate.mode.store(1, Ordering::SeqCst);
    let _ = controller.service_trace_recipe_preview();
    assert!(controller.recipe_traces.is_pending());
    controller.clear_trace_recipe_preview_for_asset(asset);
    assert!(controller.recipe_traces.retry_at.is_none());
    assert!(!controller.recipe_traces.is_pending());
}
