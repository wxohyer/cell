//! Feature-gated batch driver of the real Inspector, Controller and normal UI frame lifecycle.
//! No author writes or Widget setters live here. Preparation/proofs are outside sample windows.
use super::*;
use crate::read_scale_benchmark::{self as bench, BATCH, Config, Fixture, Report, Sample};
use cell_project::{ProjectSessionHandle, ProjectSessionLifecycleStatus};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use web_time::Instant;

type Created = Arc<Mutex<Option<Result<(Config, Fixture), String>>>>;
enum Stage {
    Disabled,
    Loading(Created),
    Opening,
    Document,
    Setup(u8),
    Hold {
        until: Instant,
        final_proof: bool,
    },
    Ready,
    Waiting {
        before: ProjectSessionLifecycleStatus,
        revision: u64,
        started: Instant,
    },
    DrainCapture {
        measured: bool,
        warm_only: bool,
        final_batch: bool,
    },
    Barrier {
        started: Instant,
        final_batch: bool,
    },
    Done,
}
pub(super) struct Driver {
    stage: Stage,
    report: Option<Report>,
    sequence: usize,
    capture: Option<Arc<cell_project::diagnostics::ProjectPerformanceCapture>>,
    maintenance_capture: Option<Arc<cell_project::diagnostics::ProjectPerformanceCapture>>,
    cold_started: Instant,
    after_save_warm: bool,
    dpr: Option<f64>,
    failure_context: Option<Value>,
    completed_pending: Option<crate::authoring_diagnostics::CompletedAllocationObservation>,
    #[cfg(feature = "allocation-diagnostics")]
    completed_stack_details: Option<crate::allocation_diagnostics::StackDetails>,
    #[cfg(feature = "allocation-diagnostics")]
    stack_drain_started: Option<Instant>,
    completed_endpoint_focus: Option<bool>,
    first_gpu_frame_wait_started: Option<Instant>,
    waiting_for_focus_status: bool,
    pending_updates_focused: bool,
    pending_updates_observed: u64,
}
impl Default for Driver {
    fn default() -> Self {
        Self {
            stage: Stage::Disabled,
            report: None,
            sequence: 0,
            capture: None,
            maintenance_capture: None,
            cold_started: Instant::now(),
            after_save_warm: false,
            dpr: None,
            failure_context: None,
            completed_pending: None,
            #[cfg(feature = "allocation-diagnostics")]
            completed_stack_details: None,
            #[cfg(feature = "allocation-diagnostics")]
            stack_drain_started: None,
            completed_endpoint_focus: None,
            first_gpu_frame_wait_started: None,
            waiting_for_focus_status: false,
            pending_updates_focused: true,
            pending_updates_observed: 0,
        }
    }
}
impl Driver {
    pub(super) fn from_environment() -> Self {
        #[cfg(feature = "allocation-diagnostics")]
        if let Err(error) = crate::allocation_diagnostics::configure_platform() {
            eprintln!("allocation diagnostics configuration rejected: {error}");
            return Self::default();
        }
        let created: Created = Arc::new(Mutex::new(None));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = std::env::var_os("CELL_READ_SCALE_GUI_CONFIG") else {
                return Self::default();
            };
            let result = (|| {
                if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 64 * 1024 {
                    return Err("config byte budget".into());
                }
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                if bytes.len() > 64 * 1024 {
                    return Err("config byte budget".into());
                }
                let config: Config = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                config.validate()?;
                if config.path != "B" {
                    return Err("GUI driver requires B".into());
                }
                Ok(config)
            })();
            let sink = created.clone();
            std::thread::spawn(move || {
                let result = result.and_then(|config| {
                    pollster::block_on(async {
                        let fixture = bench::create_fixture(&config).await?;
                        Ok((config, fixture))
                    })
                });
                *sink.lock().unwrap_or_else(|p| p.into_inner()) = Some(result);
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let url = web_sys::window()
                .and_then(|w| w.location().search().ok())
                .and_then(|search| web_sys::UrlSearchParams::new_with_str(&search).ok())
                .and_then(|q| q.get("read_scale_gui"));
            let Some(url) = url else {
                return Self::default();
            };
            let sink = created.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = async {
                    let config = bench::fetch_config(&url).await?;
                    if config.path != "B" {
                        return Err("GUI driver requires B".into());
                    }
                    let fixture = bench::create_fixture(&config).await?;
                    Ok((config, fixture))
                }
                .await;
                *sink.lock().unwrap_or_else(|p| p.into_inner()) = Some(result);
            });
        }
        Self {
            stage: Stage::Loading(created),
            ..Self::default()
        }
    }
    pub(super) fn observe_scale_factor(&mut self, scale: f64) {
        if scale.is_finite() && scale > 0. {
            self.dpr = Some(scale);
        }
    }
    pub(super) fn needs_frame(&self) -> bool {
        !matches!(self.stage, Stage::Disabled | Stage::Done)
    }
    /// Observe real Host focus only. Activation remains a physical QA action.
    fn await_foreground_focus(&mut self, app: &CellEditor) -> Result<bool, String> {
        if !app.declarative.runtime().scene().is_window_focused() {
            if !self.waiting_for_focus_status {
                self.status("awaiting_foreground_focus", None)?;
                if let Some(report) = self.report.as_mut() {
                    report.maintenance.push(json!({"kind":"actual_window_focus_observation","phase":"awaiting_foreground_focus","actual_window_focused":false,"sequence":self.sequence,"accepted_samples":report.samples.len()}));
                }
                self.waiting_for_focus_status = true;
            }
            return Ok(false);
        }
        if self.waiting_for_focus_status {
            self.status("foreground_focus_observed", None)?;
            if let Some(report) = self.report.as_mut() {
                report.maintenance.push(json!({"kind":"actual_window_focus_observation","phase":"foreground_focus_observed","actual_window_focused":true,"sequence":self.sequence,"accepted_samples":report.samples.len()}));
            }
            self.waiting_for_focus_status = false;
        }
        Ok(true)
    }
    fn config(&self) -> &Config {
        &self.report.as_ref().expect("initialized report").config
    }
    fn fixture(&self) -> &Fixture {
        &self.report.as_ref().expect("initialized report").fixture
    }
    fn source(app: &CellEditor) -> Result<ProjectSessionHandle, String> {
        app.project_controller
            .recovery_ui_source()
            .map(|(_, session, _, _)| session)
            .ok_or("original project Session missing".into())
    }
    fn status(&self, phase: &str, proof: Option<&Value>) -> Result<(), String> {
        let Some(report) = &self.report else {
            return Ok(());
        };
        let text=json!({"schema_id":"cell.qa.read-scale.status","schema_version":1,"run_id":report.config.run_id,"phase":phase,"samples":report.samples.len(),"proof":proof,"screenshot_required":phase=="initial_visible_proof"||phase=="final_visible_proof"}).to_string();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = &report.config.output_path {
            std::fs::write(format!("{path}.status.json"), &text).map_err(|e| e.to_string())?;
        }
        #[cfg(target_arch = "wasm32")]
        {
            js_sys::Reflect::set(
                &js_sys::global(),
                &"__cellReadScaleStatus".into(),
                &text.into(),
            )
            .map_err(|e| format!("status publish {e:?}"))?;
        }
        Ok(())
    }
    fn fail(&mut self, error: String) {
        let raw = crate::authoring_diagnostics::abort_allocation_observation();
        if let Some(capture) = self.capture.take() {
            crate::authoring_diagnostics::stop_capture(&capture);
        }
        if let Some(capture) = self.maintenance_capture.take() {
            crate::authoring_diagnostics::stop_capture(&capture);
        }
        if let Some(report) = self.report.as_mut() {
            report.invalid_samples.push(
                json!({"error":error,"attempt":self.failure_context,"aborted_allocation":raw,"pending_focus_observation":{"all_observed_pending_updates":self.pending_updates_focused,"observed_pending_updates":self.pending_updates_observed}}),
            );
        }
        #[cfg(feature = "allocation-diagnostics")]
        if let Some(report) = self.report.as_mut() {
            if let Some(details) = self.completed_stack_details.as_ref() {
                report
                    .invalid_samples
                    .push(json!({"drained_stack_details":details}));
            }
        }
        let text=json!({"schema_id":bench::REPORT_SCHEMA,"schema_version":1,"complete":false,"error":error,"aborted_allocation":raw,"partial_report":self.report}).to_string();
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(path) = self
                .report
                .as_ref()
                .and_then(|r| r.config.output_path.as_ref())
            {
                let _ = std::fs::write(path, &text);
            }
            eprintln!("CELL_READ_SCALE_FAILED={text}");
        }
        #[cfg(target_arch = "wasm32")]
        bench::web_publish(&text);
        // Keep the actual app running so all original accepted/recovery receipts are consumed.
        self.stage = Stage::Done;
    }
    fn finish(&mut self) -> Result<(), String> {
        let report = self.report.as_mut().ok_or("report missing")?;
        report.finish();
        let text = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
        #[cfg(not(target_arch = "wasm32"))]
        std::fs::write(
            report
                .config
                .output_path
                .as_ref()
                .ok_or("report output missing")?,
            &text,
        )
        .map_err(|e| e.to_string())?;
        #[cfg(target_arch = "wasm32")]
        bench::web_publish(&text);
        self.status("complete", None)?;
        self.stage = Stage::Done;
        Ok(())
    }
    fn advance(&mut self, app: &mut CellEditor, size: Vec2) -> Result<(), String> {
        let stage = std::mem::replace(&mut self.stage, Stage::Done);
        match stage {
            Stage::Disabled => self.stage = Stage::Disabled,
            Stage::Done => {}
            Stage::Loading(slot) => {
                if !app.project_controller.project_service_ready() {
                    self.stage = Stage::Loading(slot);
                    return Ok(());
                }
                let result = slot.lock().unwrap_or_else(|p| p.into_inner()).take();
                let Some(result) = result else {
                    self.stage = Stage::Loading(slot);
                    return Ok(());
                };
                let (config, fixture) = result?;
                self.report = Some(Report::new(
                    config,
                    fixture,
                    json!({"create_upgrade_ms":self.cold_started.elapsed().as_secs_f64()*1000.}),
                ));
                let selection = match &self.fixture().locator {
                    cell_project::ProjectLocator::DesktopPath(path) => {
                        crate::command::ProjectSelection::NativePath(
                            path.to_string_lossy().into_owned(),
                        )
                    }
                    cell_project::ProjectLocator::BrowserProject(id) => {
                        crate::command::ProjectSelection::WebProject(*id)
                    }
                    _ => return Err("benchmark does not admit remote provider".into()),
                };
                let outcome = app.project_controller.open_project(selection);
                let error = outcome.error_code.map(|_| outcome.status.clone());
                app.apply_project_outcome(outcome);
                if let Some(error) = error {
                    return Err(error);
                }
                self.stage = Stage::Opening;
            }
            Stage::Opening => {
                if app.project_controller.has_pending_operation()
                    || app.project_controller.current_project_id() != Some(self.fixture().project)
                {
                    self.stage = Stage::Opening;
                    return Ok(());
                }
                let outcome = app.project_controller.handle(
                    "project",
                    eui_components::ProjectExplorerAction::OpenPinned {
                        key: self.fixture().asset.to_string(),
                    },
                );
                app.apply_project_outcome(outcome);
                self.stage = Stage::Document;
            }
            Stage::Document => {
                if app.project_controller.has_pending_operation()
                    || app
                        .project_controller
                        .ui_snapshot()
                        .is_none_or(|s| s.asset != self.fixture().asset || s.document.is_none())
                {
                    self.stage = Stage::Document;
                    return Ok(());
                }
                let outcome = app.project_controller.ui_select_node(self.fixture().target);
                app.apply_project_outcome(outcome);
                app.inspector_owner = InspectorOwner::Editor;
                app.show_author_hierarchy(EditorKind::Ui);
                app.author_views.activate_titlebar_action(
                    ui_editor_frontend::author_view::UiAuthorToolbarAction::CycleCanvasSize,
                );
                app.author_views.set_zoom_factor(1.);
                self.stage = Stage::Setup(0);
            }
            Stage::Setup(turn) => {
                // Preparation only: the Host must supply a real GPU-frame DPR.
                // The watchdog keeps running even if focus changes during this wait.
                if self.dpr.is_none()
                    && self
                        .first_gpu_frame_wait_started
                        .is_some_and(|started| started.elapsed().as_secs() >= 30)
                {
                    self.failure_context = Some(
                        json!({"phase":"awaiting_first_gpu_frame","timeout_seconds":30,"actual_gpu_frame_dpr_observed":false,"actual_window_focused":app.declarative.runtime().scene().is_window_focused(),"author_commands_dispatched":0}),
                    );
                    return Err("actual first GPU frame was not observed within the 30s diagnostic preparation budget; no DPR default or author edit was supplied".into());
                }
                if turn < 2 {
                    self.stage = Stage::Setup(turn + 1);
                    return Ok(());
                }
                let tree = app
                    .declarative
                    .runtime()
                    .scene()
                    .semantics_tree()
                    .ok_or("live UI semantics unavailable")?;
                let hidden = find_semantics(&tree, "hidden-content")
                    .ok_or("live hidden hierarchy row missing")?;
                if hidden.semantics.expanded == Some(true) {
                    let target = hidden.id;
                    app.declarative.runtime_mut().perform_semantics_action(
                        eui::SemanticsActionRequest {
                            target,
                            action: eui::SemanticsAction::Collapse,
                        },
                    );
                    self.stage = Stage::Setup(turn + 1);
                    return Ok(());
                }
                if !self.await_foreground_focus(app)? {
                    self.stage = Stage::Setup(turn);
                    return Ok(());
                }
                if self.dpr.is_none() {
                    if self.first_gpu_frame_wait_started.is_none() {
                        self.first_gpu_frame_wait_started = Some(Instant::now());
                        self.status("awaiting_first_gpu_frame", None)?;
                        self.report.as_mut().unwrap().maintenance.push(json!({"kind":"actual_first_gpu_frame_qualification","phase":"awaiting_first_gpu_frame","actual_window_focused":true,"actual_gpu_frame_dpr_observed":false,"timeout_seconds":30,"sampling_window_open":false}));
                    }
                    self.stage = Stage::Setup(turn);
                    return Ok(());
                }
                if let Some(started) = self.first_gpu_frame_wait_started.take() {
                    self.report.as_mut().unwrap().maintenance.push(json!({"kind":"actual_first_gpu_frame_qualification","phase":"first_gpu_frame_observed","actual_window_focused":true,"actual_gpu_frame_dpr_observed":true,"dpr":self.dpr,"wait_wall_ms":started.elapsed().as_secs_f64()*1000.,"sampling_window_open":false}));
                }
                let proof = self.visible_proof(app, size)?;
                self.status("initial_visible_proof", Some(&proof))?;
                self.report.as_mut().unwrap().visible_proofs.push(proof);
                self.stage = Stage::Hold {
                    until: Instant::now()
                        + std::time::Duration::from_millis(self.config().visual_hold_ms as u64),
                    final_proof: false,
                };
            }
            Stage::Hold { until, final_proof } => {
                if Instant::now() < until {
                    self.stage = Stage::Hold { until, final_proof };
                    return Ok(());
                }
                if final_proof {
                    if !self.await_foreground_focus(app)? {
                        self.stage = Stage::Hold { until, final_proof };
                        return Ok(());
                    }
                    self.finish()?
                } else {
                    if !self.await_foreground_focus(app)? {
                        self.stage = Stage::Hold { until, final_proof };
                        return Ok(());
                    }
                    self.capture = Some(crate::authoring_diagnostics::start_capture(4096));
                    self.stage = Stage::Ready;
                }
            }
            Stage::Ready => {
                if self
                    .report
                    .as_ref()
                    .is_some_and(|report| !report.samples.is_empty())
                    && !app.declarative.runtime().scene().is_window_focused()
                {
                    self.failure_context = Some(
                        json!({"phase":"ready_after_formal_samples","actual_window_focused":false,"sequence":self.sequence,"accepted_samples":self.report.as_ref().unwrap().samples.len(),"error":"formal run interrupted by foreground focus loss before next dispatch"}),
                    );
                    return Err("foreground focus lost between formal samples; run invalid rather than silently waiting through autosave/cold-prefix changes".into());
                }
                if !self.await_foreground_focus(app)? {
                    self.stage = Stage::Ready;
                    return Ok(());
                }
                if app.project_controller.has_pending_operation()
                    || app.project_controller.has_pending_publication()
                    || !app.project_controller.read_scale_capture_quiescent()
                {
                    self.stage = Stage::Ready;
                    return Ok(());
                }
                let source = Self::source(app)?;
                let before = match bench::lifecycle(source.as_ref()) {
                    Ok(v) => v,
                    Err(_) => {
                        self.stage = Stage::Ready;
                        return Ok(());
                    }
                };
                let snapshot = app
                    .project_controller
                    .ui_snapshot()
                    .ok_or("UI snapshot missing")?;
                if snapshot.edit_cursor != Some(before.cursor)
                    || snapshot.asset != self.fixture().asset
                    || app.project_controller.ui_selected_node() != Some(self.fixture().target)
                {
                    return Err("UI target/selection/cursor changed before dispatch".into());
                }
                let revision = snapshot.document_revision;
                let lease = ui_editor_frontend::author_view::UiInspectorLease {
                    revision,
                    selected: self.fixture().target,
                    selected_nodes: vec![self.fixture().target],
                    geometry: None,
                };
                let target = cell_semantics::SemanticRef::document_path(
                    cell_semantics::SemanticName::new("ui.widget").unwrap(),
                    self.fixture().asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!(
                        "ui/widget/{}",
                        self.fixture().target
                    ))
                    .unwrap(),
                );
                self.failure_context = Some(
                    json!({"sequence":self.sequence,"before":before,"document_revision":revision,"target":self.fixture().target,"property":"text","value":bench::text(self.sequence)}),
                );
                self.pending_updates_focused = true;
                self.pending_updates_observed = 0;
                self.completed_endpoint_focus = None;
                #[cfg(feature = "allocation-diagnostics")]
                {
                    self.completed_stack_details = None;
                    self.stack_drain_started = None;
                }
                let formal_index = (self.sequence >= self.config().warmup && !self.after_save_warm)
                    .then(|| self.report.as_ref().unwrap().samples.len());
                let window = bench::start_window(formal_index)?;
                crate::authoring_diagnostics::arm_next_allocation_observation(
                    self.fixture().project,
                    self.fixture().asset,
                    "ui.property_set",
                    target,
                    "text",
                    revision,
                    window,
                )
                .map_err(|_| "allocation scope arm busy")?;
                let started = Instant::now();
                #[cfg(feature = "allocation-diagnostics")]
                let _inspector_prepare = crate::allocation_diagnostics::stage(
                    crate::allocation_diagnostics::INSPECTOR_PREPARE,
                );
                if !app.author_views.submit_inspector_field(
                    lease,
                    "widget.text",
                    bench::text(self.sequence),
                )? {
                    return Err("standard Inspector rejected semantic field submission".into());
                }
                self.stage = Stage::Waiting {
                    before,
                    revision,
                    started,
                };
            }
            Stage::Waiting {
                before,
                revision,
                started,
            } => {
                let observed_focus = app.declarative.runtime().scene().is_window_focused();
                let endpoint_focus = self.completed_endpoint_focus.unwrap_or(observed_focus);
                if self.completed_pending.is_none() {
                    self.pending_updates_focused &= observed_focus;
                    self.pending_updates_observed = self.pending_updates_observed.saturating_add(1);
                }
                // This one-slot take is allocation-free. All report/counter/JSON work waits
                // until the exact real UI endpoint has frozen the allocator window.
                let Some(completed) = self
                    .completed_pending
                    .take()
                    .or_else(crate::authoring_diagnostics::take_allocation_observation)
                else {
                    if started.elapsed().as_secs() > 30 {
                        return Err(
                            "normal UI endpoint timed out; original command remains owned by app"
                                .into(),
                        );
                    }
                    self.stage = Stage::Waiting {
                        before,
                        revision,
                        started,
                    };
                    return Ok(());
                };
                self.completed_endpoint_focus = Some(endpoint_focus);
                #[cfg(feature = "allocation-diagnostics")]
                if crate::allocation_diagnostics::stacks_pending() {
                    let drain_started = *self.stack_drain_started.get_or_insert_with(Instant::now);
                    if drain_started.elapsed().as_secs() >= 30 {
                        self.completed_stack_details =
                            crate::allocation_diagnostics::details(&completed.allocation);
                        self.failure_context = Some(
                            json!({"sequence":self.sequence,"trace":completed.trace,"allocation":completed.allocation,"wall_ms":completed.wall_ms,"work_before":completed.work_before,"work_after":completed.work_after,"stack_drain_watchdog_seconds":30,"callbacks_still_inflight":true,"raw_scope":"partial snapshot after watchdog; incomplete, no new diagnostic windows; original author result stays owned by normal app"}),
                        );
                        return Err("stack callback drain watchdog expired; retained frozen Completed plus partial raw, normal app continues original author work".into());
                    }
                    self.completed_pending = Some(completed);
                    self.stage = Stage::Waiting {
                        before,
                        revision,
                        started,
                    };
                    return Ok(());
                }
                #[cfg(feature = "allocation-diagnostics")]
                if self.completed_stack_details.is_none() {
                    self.completed_stack_details =
                        crate::allocation_diagnostics::details(&completed.allocation);
                }
                self.failure_context = Some(
                    json!({"sequence":self.sequence,"before":before,"document_revision":revision,"target":self.fixture().target,"trace":completed.trace,"allocation":completed.allocation,"wall_ms":completed.wall_ms,"work_before":completed.work_before,"work_after":completed.work_after,"invalid_reason":completed.invalid_reason,"foreground_focus":{"at_dispatch":true,"all_observed_pending_updates":self.pending_updates_focused,"at_endpoint_consumption":endpoint_focus,"observed_pending_updates":self.pending_updates_observed}}),
                );
                if !completed.allocation.accounting_complete
                    || !bench::diagnostic_snapshot_complete(&completed.allocation)
                    || !completed.wall_ms.is_finite()
                    || completed.invalid_reason.is_some()
                {
                    self.report.as_mut().unwrap().invalid_samples.push(json!({"sequence":self.sequence,"trace":completed.trace,"allocation":completed.allocation,"wall_ms":completed.wall_ms,"work_before":completed.work_before,"work_after":completed.work_after,"invalid_reason":completed.invalid_reason}));
                }
                if let Some(reason) = completed.invalid_reason {
                    return Err(format!(
                        "invalid sample retained by allocator hook: {reason}"
                    ));
                }
                if !self.pending_updates_focused {
                    return Err("actual window lost foreground focus during the sample; original Completed raw retained, Command is not replayed".into());
                }
                let trace = completed.trace;
                let cursor = trace.cursor.ok_or("UI endpoint missing exact cursor")?;
                let source = Self::source(app)?;
                let after = match bench::lifecycle(source.as_ref()) {
                    Ok(after) => after,
                    Err(_) if started.elapsed().as_secs() < 30 => {
                        self.completed_pending = Some(completed);
                        self.stage = Stage::Waiting {
                            before,
                            revision,
                            started,
                        };
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                let receipt = app
                    .project_controller
                    .ui_property_receipt()
                    .ok_or("UI endpoint missing normal field receipt")?;
                let expected = bench::text(self.sequence);
                if trace.project != self.fixture().project
                    || trace.asset != self.fixture().asset
                    || cursor.session != before.cursor.session
                    || cursor.seq != before.cursor.seq + 1
                    || after.cursor != cursor
                    || receipt.before_cursor != before.cursor
                    || receipt.after_cursor != cursor
                    || receipt.before_revision != revision
                    || !receipt.nodes.iter().any(|patch| {
                        patch.after.id == self.fixture().target && patch.after.text == expected
                    })
                {
                    return Err("UI completion did not match exact original target/text/revision/cursor; no command retry".into());
                }
                let lease = source.session_author_root_lease(
                    after.project,
                    self.fixture().asset,
                    after.published_revision,
                    cursor,
                    8 * 1024 * 1024,
                );
                let lease = match lease {
                    Ok(lease) => lease,
                    Err(_) if started.elapsed().as_secs() < 30 => {
                        self.completed_pending = Some(completed);
                        self.stage = Stage::Waiting {
                            before,
                            revision,
                            started,
                        };
                        return Ok(());
                    }
                    Err(error) => return Err(error.to_string()),
                };
                let installed = app
                    .project_controller
                    .ui_snapshot()
                    .ok_or("installed UI snapshot absent")?;
                if receipt.project != self.fixture().project
                    || receipt.asset != self.fixture().asset
                    || receipt.project_revision != after.published_revision
                    || receipt.after_revision != lease.author_revision()
                    || installed.edit_cursor != Some(cursor)
                    || installed.document_revision != lease.author_revision()
                {
                    return Err(
                        "receipt, owning root lease and installed UI projection identity mismatch"
                            .into(),
                    );
                }
                let measured = self.sequence >= self.config().warmup && !self.after_save_warm;
                if measured {
                    let index = self.report.as_ref().unwrap().samples.len();
                    self.report.as_mut().unwrap().samples.push(Sample {
                        index,
                        command_id: trace.command.ok_or("endpoint CID missing")?,
                        from: before.cursor,
                        to: cursor,
                        root: Some(lease.root_identity()),
                        wall_ms: completed.wall_ms,
                        allocation: completed.allocation,
                        work_before: completed.work_before,
                        work_after: completed.work_after,
                        history: source.history_state().map_err(|e| e.to_string())?,
                        lifecycle_before: before,
                        lifecycle_after: after,
                        #[cfg(feature = "allocation-diagnostics")]
                        stack_details: self.completed_stack_details.take(),
                        foreground_focus: Some(bench::ForegroundFocusEvidence {
                            at_dispatch: true,
                            all_observed_pending_updates: self.pending_updates_focused,
                            at_endpoint_consumption: endpoint_focus,
                            observed_pending_updates: self.pending_updates_observed,
                        }),
                    });
                }
                if !measured && (self.sequence == 0 || self.after_save_warm) {
                    self.report.as_mut().unwrap().maintenance.push(json!({"kind":if self.after_save_warm{"first_command_after_save_excluded_from_warm_samples"}else{"cold_first_command_excluded_from_warm_samples"},"sequence":self.sequence,"trace":trace,"allocation":completed.allocation,"wall_ms":completed.wall_ms,"work_before":completed.work_before,"work_after":completed.work_after}));
                }
                let finished_after_save_warm = self.after_save_warm;
                self.after_save_warm = false;
                self.sequence += 1;
                self.failure_context = None;
                if finished_after_save_warm {
                    self.stage = Stage::DrainCapture {
                        measured: false,
                        warm_only: true,
                        final_batch: false,
                    };
                } else if self.sequence == self.config().warmup
                    || measured && self.report.as_ref().unwrap().samples.len() % BATCH == 0
                {
                    self.stage = Stage::DrainCapture {
                        measured,
                        warm_only: false,
                        final_batch: self.report.as_ref().unwrap().samples.len()
                            == self.config().samples,
                    };
                } else {
                    self.stage = Stage::Ready;
                }
            }
            Stage::DrainCapture {
                measured,
                warm_only,
                final_batch,
            } => {
                // A stop closes new observations, not already-bound spans. Consume the
                // original source worker and recovery ACK before freezing/exporting it.
                if !app.project_controller.read_scale_capture_quiescent() {
                    self.stage = Stage::DrainCapture {
                        measured,
                        warm_only,
                        final_batch,
                    };
                    return Ok(());
                }
                if let Some(capture) = self.capture.take() {
                    crate::authoring_diagnostics::stop_capture(&capture);
                    let snapshot = crate::authoring_diagnostics::capture_snapshot_value()?;
                    validate_capture(&snapshot, true)?;
                    if measured {
                        self.report.as_mut().unwrap().batches.push(snapshot);
                    } else {
                        self.report
                            .as_mut()
                            .unwrap()
                            .maintenance
                            .push(json!({"kind":"warmup_capture","capture":snapshot}));
                    }
                }
                if warm_only {
                    self.capture = Some(crate::authoring_diagnostics::start_capture(4096));
                    self.stage = Stage::Ready;
                } else {
                    self.maintenance_capture =
                        Some(crate::authoring_diagnostics::start_capture(4096));
                    self.stage = Stage::Barrier {
                        started: Instant::now(),
                        final_batch,
                    };
                }
            }
            Stage::Barrier {
                started,
                final_batch,
            } => {
                // Let the unchanged product idle/max-wait/recovery policies run. No test hold,
                // synthetic clock advance, UI stop, manual history reset or opaque retry.
                let source = Self::source(app)?;
                let status = match bench::lifecycle(source.as_ref()) {
                    Ok(v) => v,
                    Err(_) => {
                        self.stage = Stage::Barrier {
                            started,
                            final_batch,
                        };
                        return Ok(());
                    }
                };
                if !status.fully_published
                    || app.project_controller.has_pending_operation()
                    || app.project_controller.has_pending_publication()
                    || !app.project_controller.read_scale_capture_quiescent()
                {
                    if started.elapsed().as_secs() > 75 {
                        return Err("normal autosave/recovery barrier timed out".into());
                    }
                    self.stage = Stage::Barrier {
                        started,
                        final_batch,
                    };
                    return Ok(());
                }
                if let Some(capture) = self.maintenance_capture.take() {
                    crate::authoring_diagnostics::stop_capture(&capture);
                    let snapshot = crate::authoring_diagnostics::capture_snapshot_value()?;
                    validate_capture(&snapshot, false)?;
                    self.report.as_mut().unwrap().maintenance.push(json!({"kind":"normal_product_idle_autosave_recovery_ack","wall_ms":started.elapsed().as_secs_f64()*1000.,"lifecycle":status,"history":source.history_state().map_err(|e|e.to_string())?,"capture":snapshot}));
                }
                if final_batch {
                    if !self.await_foreground_focus(app)? {
                        self.stage = Stage::Barrier {
                            started,
                            final_batch,
                        };
                        return Ok(());
                    }
                    let proof = self.visible_proof(app, size)?;
                    self.status("final_visible_proof", Some(&proof))?;
                    self.report.as_mut().unwrap().visible_proofs.push(proof);
                    self.stage = Stage::Hold {
                        until: Instant::now()
                            + std::time::Duration::from_millis(self.config().visual_hold_ms as u64),
                        final_proof: true,
                    };
                } else {
                    self.after_save_warm = true;
                    self.capture = Some(crate::authoring_diagnostics::start_capture(4096));
                    self.stage = Stage::Ready;
                }
            }
        }
        Ok(())
    }
    fn visible_proof(&self, app: &CellEditor, size: Vec2) -> Result<Value, String> {
        let actual_window_focused = app.declarative.runtime().scene().is_window_focused();
        if !actual_window_focused {
            return Err("visible proof requires actual foreground window focus".into());
        }
        let observation = app
            .author_views
            .observe_preview_automation()
            .map_err(|e| e.to_string())?;
        let fixture = self.fixture();
        let visible: Vec<_> = observation
            .nodes
            .iter()
            .filter(|node| node.visible)
            .collect();
        if visible.len() != 2
            || !visible.iter().any(|n| n.source == fixture.root)
            || !visible.iter().any(|n| n.source == fixture.target)
            || observation
                .nodes
                .iter()
                .any(|n| n.source == fixture.hidden && n.visible)
        {
            return Err(
                "actual retained preview visible set differs from root + fixed Label".into(),
            );
        }
        let tree = app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .ok_or("actual UI semantics absent")?;
        let hidden =
            find_semantics(&tree, "hidden-content").ok_or("actual hierarchy row absent")?;
        if hidden.semantics.expanded != Some(false) {
            return Err("actual hierarchy hidden-content is not collapsed".into());
        }
        let inspector = app
            .author_views
            .inspector_snapshot()
            .ok_or("Inspector proof missing")?;
        let (bounds, pan, zoom) = app.author_views.preview_canvas_transform();
        if zoom != 1.
            || app.author_views.canvas_size_mode()
                != (ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
                    width: 800,
                    height: 600,
                })
            || inspector.selected != fixture.target
            || inspector.selected_nodes != vec![fixture.target]
        {
            return Err("fixed canvas/zoom/selection proof differs".into());
        }
        let dpr = self.dpr.ok_or("actual host GPU frame DPR not observed")?;
        let signature = json!({"actual_window_focused":actual_window_focused,"window":[size.x,size.y],"bounds":[bounds.min.x,bounds.min.y,bounds.max.x,bounds.max.y],"pan":[pan.x,pan.y],"zoom":zoom,"viewport":[observation.viewport.x,observation.viewport.y],"dpr":dpr,"inspector_keys":inspector.fields.iter().map(|f|f.key.as_str()).collect::<Vec<_>>()});
        if let Some(first) = self.report.as_ref().and_then(|r| r.visible_proofs.first())
            && first["comparison_signature"] != signature
        {
            return Err(
                "real first/final visible geometry, pan, DPR or Inspector fields drifted".into(),
            );
        }
        let mut semantics = Vec::new();
        flatten_semantics(&tree, &mut semantics);
        Ok(
            json!({"actual_window_focused":actual_window_focused,"comparison_signature":signature,"dpr":dpr,"window_logical_size":[size.x,size.y],"canvas_mode":[800,600],"canvas_bounds":[bounds.min.x,bounds.min.y,bounds.max.x,bounds.max.y],"pan":[pan.x,pan.y],"zoom":zoom,"preview_viewport":[observation.viewport.x,observation.viewport.y],"preview_document_revision":observation.document_revision,"retained_preview_total_nodes":observation.nodes.len(),"visible_nodes":visible.into_iter().map(|node|json!({"source":node.source,"role":format!("{:?}",node.semantics.role),"label":node.semantics.label,"value":node.semantics.value,"bounds":[node.bounds.min.x,node.bounds.min.y,node.bounds.max.x,node.bounds.max.y],"clip":[node.clip.min.x,node.clip.min.y,node.clip.max.x,node.clip.max.y]})).collect::<Vec<_>>(),"hierarchy_hidden_expanded":hidden.semantics.expanded,"inspector_selected":inspector.selected,"inspector_fields":inspector.fields.iter().map(|f|json!({"key":f.key,"value":f.value})).collect::<Vec<_>>(),"live_semantics":semantics,"screenshot_observed":false,"screenshot_gate":"external real window screenshot required at this status; this structural proof is not a screenshot"}),
        )
    }
}
fn validate_capture(snapshot: &Value, ui: bool) -> Result<(), String> {
    if snapshot["dropped"].as_u64() != Some(0)
        || snapshot["ui_observer"]["observer_dropped"].as_u64() != Some(0)
    {
        return Err("diagnostic capture dropped records; retain invalid report".into());
    }
    if ui
        && (!snapshot["ui_observer"]["projection_pending"]
            .as_array()
            .is_some_and(Vec::is_empty)
            || !snapshot["ui_observer"]["update_pending"]
                .as_array()
                .is_some_and(Vec::is_empty))
    {
        return Err("normal UI endpoint left pending work".into());
    }
    Ok(())
}
fn find_semantics<'a>(node: &'a eui::SemanticsNode, label: &str) -> Option<&'a eui::SemanticsNode> {
    if node.semantics.label.as_deref() == Some(label)
        && node.semantics.role == eui::SemanticsRole::TreeItem
    {
        Some(node)
    } else {
        node.children
            .iter()
            .find_map(|child| find_semantics(child, label))
    }
}
fn flatten_semantics(node: &eui::SemanticsNode, out: &mut Vec<Value>) {
    out.push(json!({"role":format!("{:?}",node.semantics.role),"label":node.semantics.label,"value":node.semantics.value,"expanded":node.semantics.expanded,"focused":node.focused,"bounds":[node.bounds.min.x,node.bounds.min.y,node.bounds.max.x,node.bounds.max.y]}));
    for child in &node.children {
        flatten_semantics(child, out)
    }
}
impl CellEditor {
    pub(super) fn advance_read_scale_benchmark(&mut self, size: Vec2) {
        let mut driver = std::mem::take(&mut self.read_scale_benchmark);
        if let Err(error) = driver.advance(self, size) {
            driver.fail(error)
        }
        self.read_scale_benchmark = driver;
    }
}
