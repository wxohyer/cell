//! P0 observation only. No document payload, authority, polling demand or input routing.
mod host_frames;
use cell_project::diagnostics::{
    ProjectPerformanceCapture, ProjectPerformanceSpan, ProjectPerformanceStage as Stage,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

static ENABLED: AtomicBool = AtomicBool::new(false);
static NEXT_TRACE: AtomicU64 = AtomicU64::new(1);
static CAPTURE_EPOCH: AtomicU64 = AtomicU64::new(0);
static GUI_CAPTURE: Mutex<Option<CaptureBinding>> = Mutex::new(None);

#[derive(Clone)]
struct CaptureBinding {
    epoch: u64,
    core: Arc<ProjectPerformanceCapture>,
    observer: Arc<Mutex<UiObserverSnapshot>>,
    frames: Arc<host_frames::HostFrameCapture>,
    definition_work: Arc<blueprint_editor::DefinitionWorkCapture>,
    ui_author_work: Arc<ui_editor::owning_working::UiAuthorWorkCapture>,
    blueprint_codec_work: Arc<blueprint_editor::BlueprintCodecWorkCapture>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
struct AuthorWorkSnapshot {
    definition: blueprint_editor::DefinitionWorkSnapshot,
    ui: ui_editor::owning_working::UiAuthorWorkSnapshot,
    blueprint_codec: blueprint_editor::BlueprintCodecWorkSnapshot,
}
impl CaptureBinding {
    fn work_snapshot(&self) -> AuthorWorkSnapshot {
        AuthorWorkSnapshot {
            definition: self.definition_work.snapshot(),
            ui: self.ui_author_work.snapshot(),
            blueprint_codec: self.blueprint_codec_work.snapshot(),
        }
    }
}
#[derive(Clone, Copy, serde::Serialize)]
struct AuthorWorkEndpoint {
    trace_id: u64,
    start: AuthorWorkSnapshot,
    end: AuthorWorkSnapshot,
    scope: &'static str,
}
fn current_epoch() -> u64 {
    if ENABLED.load(Ordering::Relaxed) {
        CAPTURE_EPOCH.load(Ordering::Relaxed)
    } else {
        0
    }
}
fn capture_binding() -> Option<CaptureBinding> {
    GUI_CAPTURE.lock().ok()?.clone()
}
fn binding_for_epoch(epoch: u64) -> Option<CaptureBinding> {
    let slot = GUI_CAPTURE.lock().ok()?;
    slot.as_ref()
        .filter(|binding| ENABLED.load(Ordering::Relaxed) && epoch == binding.epoch)
        .cloned()
}

/// Frozen at task dispatch; late worker/receipt stages stay in that original sink.
pub(crate) struct BoundCapture(Arc<ProjectPerformanceCapture>);
pub(crate) fn bind_capture() -> Option<BoundCapture> {
    let slot = GUI_CAPTURE.lock().ok()?;
    slot.as_ref()
        .filter(|_| ENABLED.load(Ordering::Relaxed))
        .map(|binding| BoundCapture(binding.core.clone()))
}
impl BoundCapture {
    pub fn span(
        &self,
        stage: Stage,
        command: Option<cell_project::ProjectCommandId>,
    ) -> ProjectPerformanceSpan {
        self.0.span(stage, command)
    }
    pub fn point(
        &self,
        stage: Stage,
        command: Option<cell_project::ProjectCommandId>,
    ) -> ProjectPerformanceSpan {
        self.0.point(stage, command)
    }
}

/// Replaces the GUI observation session. Existing author work is never cancelled.
/// Use `stop_capture` to stop GUI observation as well as the Core recorder.
pub fn start_capture(capacity: usize) -> Arc<ProjectPerformanceCapture> {
    let mut slot = GUI_CAPTURE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let epoch = CAPTURE_EPOCH.load(Ordering::Relaxed).saturating_add(1);
    let core = ProjectPerformanceCapture::start(capacity);
    let binding = CaptureBinding {
        epoch,
        core: core.clone(),
        observer: Arc::new(Mutex::new(UiObserverSnapshot::empty(epoch))),
        frames: host_frames::reset(),
        definition_work: blueprint_editor::DefinitionWorkCapture::start(),
        ui_author_work: ui_editor::owning_working::UiAuthorWorkCapture::start(),
        blueprint_codec_work: blueprint_editor::BlueprintCodecWorkCapture::start(),
    };
    *slot = Some(binding);
    CAPTURE_EPOCH.store(epoch, Ordering::Relaxed);
    ENABLED.store(true, Ordering::Relaxed);
    core
}
/// Only stops the matching GUI epoch; a superseded handle cannot stop its successor.
pub fn stop_capture(capture: &Arc<ProjectPerformanceCapture>) {
    if let Some(binding) = capture_binding().filter(|binding| Arc::ptr_eq(&binding.core, capture)) {
        stop_epoch(binding.epoch);
    } else {
        capture.stop();
    }
}
fn stop_epoch(epoch: u64) {
    if let Ok(slot) = GUI_CAPTURE.lock() {
        if let Some(binding) = slot.as_ref().filter(|binding| binding.epoch == epoch) {
            binding.core.stop();
            binding.definition_work.stop();
            binding.ui_author_work.stop();
            binding.blueprint_codec_work.stop();
            ENABLED.store(false, Ordering::Relaxed);
        }
    }
}
fn observer_snapshot(binding: &CaptureBinding) -> UiObserverSnapshot {
    binding
        .observer
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Explicit opt-in; a new epoch has an empty observer summary before the next UI tick.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn start_authoring_performance_capture(capacity: u32) {
    start_capture(capacity as usize);
}

/// Returns the current or last stopped capture; a stopped snapshot is not frozen.
/// Stop closes observation admission. Previously bound tasks and existing spans
/// may still finish observations in their original capture.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn snapshot_authoring_performance_capture() -> Result<String, wasm_bindgen::JsValue> {
    let binding =
        capture_binding().ok_or_else(|| wasm_bindgen::JsValue::from_str("capture disabled"))?;
    let mut snapshot = serde_json::to_value(binding.core.snapshot())
        .map_err(|_| wasm_bindgen::JsValue::from_str("capture serialization failed"))?;
    snapshot["capture_epoch"] = serde_json::json!(binding.epoch);
    snapshot["capture_active"] = serde_json::json!(current_epoch() == binding.epoch);
    snapshot["ui_observer"] = serde_json::to_value(observer_snapshot(&binding))
        .map_err(|_| wasm_bindgen::JsValue::from_str("observer serialization failed"))?;
    snapshot["host_frames"] = serde_json::to_value(binding.frames.snapshot())
        .map_err(|_| wasm_bindgen::JsValue::from_str("host frame serialization failed"))?;
    snapshot["definition_work"] = serde_json::to_value(binding.definition_work.snapshot())
        .map_err(|_| wasm_bindgen::JsValue::from_str("definition work serialization failed"))?;
    snapshot["ui_author_work"] = serde_json::to_value(binding.ui_author_work.snapshot())
        .map_err(|_| wasm_bindgen::JsValue::from_str("UI author work serialization failed"))?;
    snapshot["blueprint_codec_work"] =
        serde_json::to_value(binding.blueprint_codec_work.snapshot()).map_err(|_| {
            wasm_bindgen::JsValue::from_str("Blueprint codec work serialization failed")
        })?;
    serde_json::to_string(&snapshot)
        .map_err(|_| wasm_bindgen::JsValue::from_str("capture serialization failed"))
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn stop_authoring_performance_capture() {
    if let Some(binding) = capture_binding() {
        stop_epoch(binding.epoch);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Domain {
    Blueprint,
    Ui,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(crate) struct Trace {
    pub id: u64,
    pub capture_epoch: u64,
    pub command: Option<cell_project::ProjectCommandId>,
    pub domain: Domain,
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub session_generation: u64,
    pub graph: Option<blueprint_editor::GraphTarget>,
    pub operation: &'static str,
    pub request: Option<cell_semantics::SemanticRequestId>,
    pub revision: Option<cell_project::ProjectRevision>,
    work_start: Option<AuthorWorkSnapshot>,
    #[cfg(feature = "memory-authoring-test")]
    pub cursor: Option<cell_project::ProjectEditCursor>,
}
impl Trace {
    pub fn new(
        domain: Domain,
        project: db::ProjectId,
        asset: db::AssetId,
        session_generation: u64,
        graph: Option<blueprint_editor::GraphTarget>,
    ) -> Option<Self> {
        ENABLED.load(Ordering::Relaxed).then(|| Self {
            id: NEXT_TRACE.fetch_add(1, Ordering::Relaxed),
            capture_epoch: CAPTURE_EPOCH.load(Ordering::Relaxed),
            command: None,
            domain,
            project,
            asset,
            session_generation,
            graph,
            operation: "other",
            request: None,
            revision: None,
            work_start: capture_binding().map(|binding| binding.work_snapshot()),
            #[cfg(feature = "memory-authoring-test")]
            cursor: None,
        })
    }
    pub fn span(self, stage: Stage) -> Option<ProjectPerformanceSpan> {
        let binding = binding_for_epoch(self.capture_epoch)?;
        Some(
            binding
                .core
                .span(stage, self.command)
                .with_correlation_id(self.id),
        )
    }
    pub fn point(self, stage: Stage) -> Option<ProjectPerformanceSpan> {
        let binding = binding_for_epoch(self.capture_epoch)?;
        Some(
            binding
                .core
                .point(stage, self.command)
                .with_correlation_id(self.id),
        )
    }
    pub fn command_metadata(mut self, command: &cell_project::ProjectCommand) -> Self {
        if let cell_project::ProjectCommand::ApplySemanticAction { request, .. } = command {
            self.request = Some(request.request_id);
            // Fixed categories only: never export a caller-controlled label or payload.
            self.operation = match request.operation.as_str() {
                "blueprint.node_move" => "blueprint.node_move",
                "blueprint.nodes_move" => "blueprint.nodes_move",
                "blueprint.property_set" => "blueprint.property_set",
                "ui.property_set" => "ui.property_set",
                "ui.properties_set" => "ui.properties_set",
                "ui.layout_set" => "ui.layout_set",
                _ => "other_semantic_action",
            };
        } else if matches!(
            command,
            cell_project::ProjectCommand::CommitWorkingCopy { .. }
        ) {
            self.operation = "commit_working_copy";
        }
        self
    }
    pub fn prepared(&mut self, command: cell_project::ProjectCommandId) {
        self.command = Some(command);
        drop(self.point(Stage::UiCommandPrepared));
    }
    pub fn link(&mut self, command: cell_project::ProjectCommandId) {
        self.command = Some(command);
        drop(self.point(Stage::UiTraceLink));
    }
    pub fn ready(self, controller: &crate::project_controller::ProjectController) -> bool {
        if self.capture_epoch != current_epoch()
            || self.session_generation != controller.application_session_generation()
        {
            return false;
        }
        let matches = |project, asset, revision| {
            project == self.project && asset == self.asset && Some(revision) == self.revision
        };
        match self.domain {
            Domain::Blueprint => controller.blueprint_snapshot().is_some_and(|s| {
                let same =
                    matches(s.project, s.asset, s.project_revision) && self.graph == Some(s.graph);
                #[cfg(feature = "memory-authoring-test")]
                {
                    same && self
                        .cursor
                        .is_none_or(|cursor| s.edit_cursor == Some(cursor))
                }
                #[cfg(not(feature = "memory-authoring-test"))]
                {
                    same
                }
            }),
            Domain::Ui => controller.ui_snapshot().is_some_and(|s| {
                let same = matches(s.project, s.asset, s.project_revision) && s.document.is_some();
                #[cfg(feature = "memory-authoring-test")]
                {
                    same && self
                        .cursor
                        .is_none_or(|cursor| s.edit_cursor == Some(cursor))
                }
                #[cfg(not(feature = "memory-authoring-test"))]
                {
                    same
                }
            }),
        }
    }
}

#[derive(Clone, serde::Serialize)]
struct UiObserverSnapshot {
    capture_epoch: u64,
    links: Vec<Trace>,
    projection_pending: Vec<Trace>,
    update_pending: Vec<Trace>,
    observer_dropped: u64,
    endpoints_observed: u64,
    detail_complete: bool,
    endpoint: &'static str,
    present_observed: bool,
    work_endpoints: Vec<AuthorWorkEndpoint>,
}
impl UiObserverSnapshot {
    fn empty(capture_epoch: u64) -> Self {
        Self {
            capture_epoch,
            links: Vec::new(),
            projection_pending: Vec::new(),
            update_pending: Vec::new(),
            observer_dropped: 0,
            endpoints_observed: 0,
            detail_complete: true,
            endpoint: "ui_update_complete",
            present_observed: false,
            work_endpoints: Vec::new(),
        }
    }
}

#[derive(Default)]
pub(crate) struct UiObservations {
    capture_epoch: u64,
    pending: Vec<Trace>,
    installed: Vec<Trace>,
    links: Vec<Trace>,
    observer_dropped: u64,
    endpoints_observed: u64,
    work_endpoints: Vec<AuthorWorkEndpoint>,
    #[cfg(not(target_arch = "wasm32"))]
    export: Option<(CaptureBinding, std::path::PathBuf)>,
}
impl UiObservations {
    pub fn observe_host_frame(&self, stats: eui_winit::HostFrameStats) {
        if let Some(binding) = binding_for_epoch(current_epoch()) {
            binding.frames.observe(stats);
        }
    }
    pub fn from_environment() -> Self {
        #[allow(unused_mut)] // Only Native has environment opt-in and a shutdown export path.
        let mut observations = Self::default();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = std::env::var_os("CELL_AUTHORING_DIAGNOSTICS_PATH") {
            start_capture(4096);
            observations.capture_epoch = current_epoch();
            observations.export = capture_binding().map(|binding| (binding, path.into()));
        }
        observations
    }
    fn sync_epoch(&mut self) {
        let epoch = current_epoch();
        if self.capture_epoch != epoch {
            self.capture_epoch = epoch;
            self.pending.clear();
            self.installed.clear();
            self.links.clear();
            self.observer_dropped = 0;
            self.endpoints_observed = 0;
            self.work_endpoints.clear();
        }
    }
    fn publish(&self) {
        if let Some(binding) = binding_for_epoch(self.capture_epoch) {
            if let Ok(mut snapshot) = binding.observer.lock() {
                *snapshot = UiObserverSnapshot {
                    capture_epoch: self.capture_epoch,
                    links: self.links.clone(),
                    projection_pending: self.pending.clone(),
                    update_pending: self.installed.clone(),
                    observer_dropped: self.observer_dropped,
                    endpoints_observed: self.endpoints_observed,
                    detail_complete: self.observer_dropped == 0,
                    endpoint: "ui_update_complete",
                    present_observed: false,
                    work_endpoints: self.work_endpoints.clone(),
                };
            }
        }
    }
    pub fn received(&mut self, trace: Option<Trace>) {
        self.sync_epoch();
        if let Some(trace) = trace
            .filter(|trace| trace.capture_epoch == self.capture_epoch && self.capture_epoch != 0)
        {
            if self.links.len() == 64 {
                self.links.remove(0);
                self.observer_dropped += 1;
            }
            self.links.push(trace);
            // Rejected/unknown results have no claimed projection endpoint.
            if trace.revision.is_none() {
                self.publish();
                return;
            }
            // Keep independent of author state and strictly bounded even if a view retires.
            if self.pending.len() == 64 {
                self.pending.remove(0);
                self.observer_dropped += 1;
            }
            self.pending.push(trace);
            drop(trace.point(Stage::UiProjectionPending));
            self.publish();
        }
    }
    pub fn spans(
        &self,
        stage: Stage,
        controller: &crate::project_controller::ProjectController,
    ) -> Vec<ProjectPerformanceSpan> {
        self.pending
            .iter()
            .chain(&self.installed)
            .filter(|trace| {
                trace.ready(controller)
                    && controller.current_project_id() == Some(trace.project)
                    && controller
                        .active_document()
                        .is_some_and(|(asset, _)| asset == trace.asset)
            })
            .filter_map(|trace| trace.span(stage))
            .collect()
    }
    pub fn pending(&self) -> &[Trace] {
        &self.pending
    }
    /// Called only after the real document installation and Inspector reconciliation.
    pub fn after_refresh(
        &mut self,
        controller: &crate::project_controller::ProjectController,
        documents: &crate::editor_documents::EditorDocuments,
    ) {
        self.sync_epoch();
        let before = self.pending.len();
        self.pending.retain(|trace| {
            if trace.ready(controller) && documents.observed_projection_ready(*trace, controller) {
                drop(trace.point(Stage::UiAuthorProjection));
                if self.installed.len() == 64 {
                    self.installed.remove(0);
                    self.observer_dropped += 1;
                }
                self.installed.push(*trace);
                false
            } else {
                true
            }
        });
        if before != self.pending.len() {
            self.publish();
        }
    }
    pub fn update_complete(&mut self) {
        // The endpoint is CPU UI update completion. It says nothing about GPU/present.
        self.sync_epoch();
        let changed = !self.installed.is_empty();
        for trace in self.installed.drain(..) {
            drop(trace.point(Stage::UiUpdateComplete));
            if trace.capture_epoch == self.capture_epoch {
                self.endpoints_observed += 1;
                if let (Some(start), Some(binding)) =
                    (trace.work_start, binding_for_epoch(trace.capture_epoch))
                {
                    if self.work_endpoints.len() == 64 {
                        self.work_endpoints.remove(0);
                        self.observer_dropped += 1;
                    }
                    self.work_endpoints.push(AuthorWorkEndpoint {
                        trace_id: trace.id, start, end: binding.work_snapshot(),
                        scope: "process_work_between_input_dispatch_and_ui_update_complete_includes_unrelated_work",
                    });
                }
            }
        }
        if changed {
            self.publish();
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for UiObservations {
    fn drop(&mut self) {
        if let Some((binding, path)) = &self.export {
            use std::io::Write;
            // Export only on normal shutdown: no file I/O inside a measured UI frame.
            let snapshot = binding.core.snapshot();
            let frames = binding.frames.snapshot();
            let observer = observer_snapshot(binding);
            let export = || -> std::io::Result<()> {
                let mut writer = std::io::BufWriter::new(std::fs::File::create(path)?);
                for record in &snapshot.records {
                    serde_json::to_writer(&mut writer, record)?;
                    writer.write_all(b"\n")?;
                }
                for trace in &observer.links {
                    serde_json::to_writer(
                        &mut writer,
                        &serde_json::json!({"observation":"trace_link","trace":trace}),
                    )?;
                    writer.write_all(b"\n")?;
                }
                for frame in &frames.records {
                    serde_json::to_writer(
                        &mut writer,
                        &serde_json::json!({"observation":"host_frame","frame":frame,"author_revision_attribution":"unavailable"}),
                    )?;
                    writer.write_all(b"\n")?;
                }
                serde_json::to_writer(
                    &mut writer,
                    &serde_json::json!({"observation":"host_frame_summary","capacity":frames.capacity,"dropped":frames.dropped,"detail_complete":frames.detail_complete,"totals":frames.totals,"bucket_upper_ms":frames.bucket_upper_ms,"author_revision_attribution":"unavailable","gpu_execution_time_observed":false,"display_scanout_observed":false}),
                )?;
                writer.write_all(b"\n")?;
                serde_json::to_writer(
                    &mut writer,
                    &serde_json::json!({"observation":"capture_summary", "schema_version":snapshot.schema_version,"capture_epoch":binding.epoch,"ui_observer":observer,"dropped":snapshot.dropped,"observer_dropped":observer.observer_dropped,"detail_complete":snapshot.dropped == 0 && observer.observer_dropped == 0,"capacity":snapshot.capacity,"totals":snapshot.totals,"endpoint":"ui_update_complete","endpoints_observed":observer.endpoints_observed,"projection_pending":observer.projection_pending,"update_pending":observer.update_pending,"present_observed":false,"busy_interval":"dispatch_to_receipt_consumer_start","render_scope":"process_frame_explicit_runtime_render_only","duration_kind":"wall_attempt_including_await","thread_ids":"process_local_execution_metadata","definition_work":binding.definition_work.snapshot(),"ui_author_work":binding.ui_author_work.snapshot(),"blueprint_codec_work":binding.blueprint_codec_work.snapshot(),"work_observation_scope":"process_wide_capture_window_includes_unrelated_work"}),
                )?;
                writer.write_all(b"\n")?;
                writer.flush()
            };
            if let Err(error) = export() {
                log::warn!(target: "cell_editor::blueprint_latency", "P0 diagnostic export failed: {error}");
            }
            binding.core.stop();
            stop_epoch(binding.epoch);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "authoring_diagnostics_tests.rs"]
mod diagnostics_tests;

#[cfg(test)]
pub(crate) fn test_capture_lock() -> std::sync::MutexGuard<'static, ()> {
    static TEST_CAPTURE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TEST_CAPTURE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}
