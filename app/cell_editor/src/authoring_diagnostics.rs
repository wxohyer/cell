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

#[cfg(feature = "read-scale-benchmark")]
struct ArmedAllocationObservation {
    project: db::ProjectId,
    asset: db::AssetId,
    operation: &'static str,
    target: cell_semantics::SemanticRef,
    property: &'static str,
    document_revision: u64,
    trace: Option<Trace>,
    started: web_time::Instant,
    work_before: ReadScaleWorkSnapshot,
    window: cell_perf::allocation::AllocationWindow,
}
#[cfg(feature = "read-scale-benchmark")]
static ARMED_ALLOCATION: Mutex<Option<ArmedAllocationObservation>> = Mutex::new(None);
#[cfg(feature = "read-scale-benchmark")]
static COMPLETED_ALLOCATION: Mutex<Option<CompletedAllocationObservation>> = Mutex::new(None);
#[cfg(feature = "read-scale-benchmark")]
pub(crate) struct CompletedAllocationObservation {
    pub trace: Trace,
    pub allocation: cell_perf::allocation::AllocationSnapshot,
    pub invalid_reason: Option<&'static str>,
    pub wall_ms: f64,
    pub work_before: ReadScaleWorkSnapshot,
    pub work_after: ReadScaleWorkSnapshot,
}
/// Arm one serialized benchmark operation. Normal command identity generation is unchanged.
#[cfg(feature = "read-scale-benchmark")]
pub(crate) fn arm_next_allocation_observation(
    project: db::ProjectId,
    asset: db::AssetId,
    operation: &'static str,
    target: cell_semantics::SemanticRef,
    property: &'static str,
    document_revision: u64,
    window: cell_perf::allocation::AllocationWindow,
) -> Result<(), cell_perf::allocation::AllocationWindow> {
    let started = web_time::Instant::now();
    let Some(work_before) = numeric_work_snapshot().filter(|_| current_epoch() != 0) else {
        return Err(window);
    };
    let mut slot = ARMED_ALLOCATION.lock().unwrap_or_else(|p| p.into_inner());
    if slot.is_some() {
        return Err(window);
    }
    *COMPLETED_ALLOCATION
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = None;
    *slot = Some(ArmedAllocationObservation {
        project,
        asset,
        operation,
        target,
        property,
        document_revision,
        trace: None,
        started,
        work_before,
        window,
    });
    Ok(())
}
#[cfg(feature = "read-scale-benchmark")]
pub(crate) fn take_allocation_observation() -> Option<CompletedAllocationObservation> {
    COMPLETED_ALLOCATION
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
}
#[cfg(feature = "read-scale-benchmark")]
pub(crate) fn abort_allocation_observation() -> Option<cell_perf::allocation::AllocationSnapshot> {
    ARMED_ALLOCATION
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()?
        .window
        .finish()
}
#[cfg(feature = "read-scale-benchmark")]
fn bind_allocation_observation(trace: Trace, command: &cell_project::ProjectCommand) {
    let mut slot = ARMED_ALLOCATION.lock().unwrap_or_else(|p| p.into_inner());
    let Some(armed) = slot.as_mut() else { return };
    let invalid = if armed.trace.is_some() {
        Some("multiple_command_traces_in_allocation_window")
    } else if trace.domain != Domain::Ui
        || trace.project != armed.project
        || trace.asset != armed.asset
        || trace.operation != armed.operation
    {
        Some("unexpected_command_trace")
    } else if let cell_project::ProjectCommand::ApplySemanticAction { request, .. } = command {
        if request.target != armed.target || request.expected_revision != Some(armed.document_revision)
            || request.dry_run || !request.arguments.iter().any(|(name, value)| {
                name.as_str() == "ui.property_name"
                    && matches!(value, cell_semantics::SemanticValue::Text(property) if property == armed.property)
            }) {
            Some("unexpected_target_field_or_document_revision")
        } else { None }
    } else {
        Some("unexpected_command_kind")
    };
    if let Some(reason) = invalid {
        if let Some(armed) = slot.take() {
            if let Some(completed) = complete_allocation_observation(armed, trace, Some(reason)) {
                *COMPLETED_ALLOCATION
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(completed);
            }
        }
    } else {
        armed.trace = Some(trace);
    }
}
#[cfg(feature = "read-scale-benchmark")]
fn finish_allocation_observation(trace: Trace) {
    let mut slot = ARMED_ALLOCATION.lock().unwrap_or_else(|p| p.into_inner());
    if slot.as_ref().is_some_and(|armed| {
        armed
            .trace
            .is_some_and(|bound| bound.id == trace.id && bound.capture_epoch == trace.capture_epoch)
    }) {
        if let Some(armed) = slot.take() {
            if let Some(completed) = complete_allocation_observation(armed, trace, None) {
                *COMPLETED_ALLOCATION
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(completed);
            }
        }
    }
}

#[cfg(feature = "read-scale-benchmark")]
fn complete_allocation_observation(
    armed: ArmedAllocationObservation,
    trace: Trace,
    invalid_reason: Option<&'static str>,
) -> Option<CompletedAllocationObservation> {
    let wall_ms = armed.started.elapsed().as_secs_f64() * 1000.;
    let allocation = armed.window.finish()?;
    let work_after = numeric_work_snapshot(); // Like A, numeric after-read is outside allocation window.
    Some(CompletedAllocationObservation {
        trace,
        allocation,
        wall_ms,
        work_before: armed.work_before,
        work_after: work_after.unwrap_or(armed.work_before),
        invalid_reason: invalid_reason.or(if work_after.is_none() {
            Some("numeric_observation_missing")
        } else {
            None
        }),
    })
}
#[cfg(feature = "read-scale-benchmark")]
fn invalidate_allocation_observation(reason: &'static str) {
    let mut slot = ARMED_ALLOCATION.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(armed) = slot.take() {
        if let Some(trace) = armed.trace {
            if let Some(completed) = complete_allocation_observation(armed, trace, Some(reason)) {
                *COMPLETED_ALLOCATION
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(completed);
            }
        }
        // An unbound guard drops here and closes its own window, without inventing a Trace.
    }
}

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
pub(crate) struct AuthorWorkSnapshot {
    pub definition: blueprint_editor::DefinitionWorkSnapshot,
    pub ui: ui_editor::owning_working::UiAuthorWorkSnapshot,
    pub blueprint_codec: blueprint_editor::BlueprintCodecWorkSnapshot,
}
#[cfg(feature = "read-scale-benchmark")]
pub(crate) type ReadScaleWorkSnapshot = AuthorWorkSnapshot;
#[cfg(feature = "read-scale-benchmark")]
pub(crate) fn numeric_work_snapshot() -> Option<ReadScaleWorkSnapshot> {
    capture_binding().map(|binding| binding.work_snapshot())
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
    #[cfg(feature = "read-scale-benchmark")]
    invalidate_allocation_observation("diagnostic_capture_replaced");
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
    #[cfg(feature = "read-scale-benchmark")]
    if current_epoch() == epoch {
        invalidate_allocation_observation("diagnostic_capture_stopped");
    }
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
    let snapshot =
        capture_snapshot_value().map_err(|error| wasm_bindgen::JsValue::from_str(&error))?;
    serde_json::to_string(&snapshot)
        .map_err(|_| wasm_bindgen::JsValue::from_str("capture serialization failed"))
}
/// The benchmark calls this only after closing its allocation window. This
/// creates JSON values and is deliberately separate from raw endpoint freezing.
#[cfg(any(target_arch = "wasm32", feature = "read-scale-benchmark"))]
pub(crate) fn capture_snapshot_value() -> Result<serde_json::Value, String> {
    let binding = capture_binding().ok_or_else(|| "capture disabled".to_owned())?;
    let mut snapshot = serde_json::to_value(binding.core.snapshot())
        .map_err(|_| "capture serialization failed".to_owned())?;
    snapshot["capture_epoch"] = serde_json::json!(binding.epoch);
    snapshot["capture_active"] = serde_json::json!(current_epoch() == binding.epoch);
    snapshot["ui_observer"] = serde_json::to_value(observer_snapshot(&binding))
        .map_err(|_| "observer serialization failed".to_owned())?;
    snapshot["host_frames"] = serde_json::to_value(binding.frames.snapshot())
        .map_err(|_| "host frame serialization failed".to_owned())?;
    snapshot["definition_work"] = serde_json::to_value(binding.definition_work.snapshot())
        .map_err(|_| "definition work serialization failed".to_owned())?;
    snapshot["ui_author_work"] = serde_json::to_value(binding.ui_author_work.snapshot())
        .map_err(|_| "UI author work serialization failed".to_owned())?;
    snapshot["blueprint_codec_work"] =
        serde_json::to_value(binding.blueprint_codec_work.snapshot())
            .map_err(|_| "Blueprint codec work serialization failed".to_owned())?;
    Ok(snapshot)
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
        #[cfg(feature = "read-scale-benchmark")]
        bind_allocation_observation(self, command);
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
        #[cfg(feature = "allocation-diagnostics")]
        let _observer_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::OBSERVER_RUST);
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
        #[cfg(feature = "allocation-diagnostics")]
        let _observer_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::OBSERVER_RUST);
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
        #[cfg(feature = "allocation-diagnostics")]
        let _observer_phase =
            crate::allocation_diagnostics::stage(crate::allocation_diagnostics::OBSERVER_RUST);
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
            // Freeze raw counters at the exact existing CPU update endpoint;
            // snapshot serialization and observer publication happen afterwards.
            #[cfg(feature = "read-scale-benchmark")]
            finish_allocation_observation(trace);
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
