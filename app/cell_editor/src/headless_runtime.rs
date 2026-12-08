//! Optional windowless adapter for the original product factory and Player.
//! This owns platform scheduling and leases; Project remains author authority.
use crate::{
    application_run::ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    author_run_service::{self, AuthorRunEntry, AuthorRunRequest, RunInputLimits, RunReadPolicy},
    automation::{BridgeError, Reply, RuntimeAccess, RuntimeIntent, ViewIntent},
    frozen_function_input::FunctionExecutionApprovals,
    run_compile::PreparedRunInput,
};
use cell_project::{
    ProjectEditCursor, ProjectRevision, ProjectSessionHandle, task_host::ProjectTaskHost,
};
use cell_storage::OperationContext;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
    time::Duration,
};

#[path = "headless_runtime/debug.rs"]
mod debug;
#[path = "headless_runtime/ui.rs"]
mod ui;
struct Preparation {
    sequence: u64,
    revision: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    context: OperationContext,
    debug: bool,
    result: Option<Arc<PreparedRunInput>>,
}
struct Live {
    run: ApplicationRun,
    host: ApplicationRuntimeHost,
    output_window: crate::run_observation::RunOutputWindow,
}
pub(super) struct HeadlessRuntime {
    session: ProjectSessionHandle,
    approvals: FunctionExecutionApprovals,
    tasks: ProjectTaskHost<Result<Arc<PreparedRunInput>, String>>,
    preparing: Option<Preparation>,
    sequence: u64,
    outcome: Option<Result<(), BridgeError>>,
    live: Option<Live>,
    retired_host: Option<ApplicationRuntimeHost>,
    wake: Arc<std::sync::atomic::AtomicBool>,
    driver: crate::library_diagnostics::LibraryAdvanceDriver,
    closing: bool,
    fault: Option<Value>,
    output: VecDeque<Value>,
    output_bytes: usize,
    output_dropped: u64,
    debug_install: Option<cell_runtime::DebugInstallPermit>,
    debug_advancing: bool,
    focused: Option<blueprint::OwnerHandle>,
    scene_tasks: ProjectTaskHost<(
        blueprint::RunId,
        u64,
        Result<crate::frozen_scene_input::PreparedSceneRuntimeInput, String>,
    )>,
    scene_queue: VecDeque<(
        blueprint::RunId,
        crate::runtime_scene_host::ScenePreparationRequest,
    )>,
    scene_active: Option<(blueprint::RunId, u64, OperationContext)>,
}
fn advance_error_value(error: cell_player::driver::AdvanceError) -> Value {
    json!({"code":"runtime_fault","stage":format!("{:?}",error.stage).to_lowercase(),
        "message":error.message,"tick_attempted":error.tick_attempted,
        "partial_tick":error.partial_tick.map(|tick|json!({"steps":tick.steps,"dispatched_events":tick.dispatched_events,"completed":tick.completed,"yielded":tick.yielded,"faults":tick.faults}))})
}
fn rejected(error: impl std::fmt::Display) -> BridgeError {
    BridgeError::new("runtime_rejected", error.to_string())
}
impl HeadlessRuntime {
    pub(super) fn new(session: ProjectSessionHandle) -> Self {
        let wake = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let tasks = ProjectTaskHost::default();
        let scene_tasks = ProjectTaskHost::default();
        for host in [&tasks] {
            let signal = wake.clone();
            host.set_completion_waker(Some(Arc::new(move || {
                signal.store(true, std::sync::atomic::Ordering::Release)
            })));
        }
        let signal = wake.clone();
        scene_tasks.set_completion_waker(Some(Arc::new(move || {
            signal.store(true, std::sync::atomic::Ordering::Release)
        })));
        Self {
            session,
            approvals: Default::default(),
            tasks,
            preparing: None,
            sequence: 0,
            outcome: None,
            live: None,
            retired_host: None,
            wake,
            driver: Default::default(),
            closing: false,
            fault: None,
            output: VecDeque::new(),
            output_bytes: 0,
            output_dropped: 0,
            debug_install: None,
            debug_advancing: false,
            focused: None,
            scene_tasks,
            scene_queue: VecDeque::new(),
            scene_active: None,
        }
    }
    pub(super) fn capabilities() -> Value {
        json!({"enabled":true,"lazy":true,"logic":true,"ui_model":true,"scene_model":true,"graph_trial":true,
            "gpu_presentation":false,"physical_audio":false,"external_functions":"explicit_session_approval_and_original_pinned_helper",
            "simulation_clock":"explicit_timed_turn","observer_advances_time":false,
            "output_window":{"schema_id":"cell.run_output_window","schema_version":1,"run_bound":true,"epoch_bound":true,"cursor":"exclusive next_sequence","retained_after_stop":true},
            "frozen_source":true})
    }
    pub(super) fn access(&self) -> Option<RuntimeAccess> {
        let live = self.live.as_ref()?;
        Some(RuntimeAccess {
            run: live.run.observe().run,
            assets: live
                .run
                .frozen_input()
                .assets
                .keys()
                .map(|key| key.asset)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        })
    }
    pub(super) fn handle(&mut self, intent: ViewIntent) -> Reply {
        match intent {
            ViewIntent::Runtime { control, .. } => self.control(*control),
            ViewIntent::RuntimePoll { sequence } => {
                if sequence != self.sequence {
                    return Err(BridgeError::new(
                        "stale_run",
                        "original preparation retired",
                    ));
                }
                if self.preparing.is_some() {
                    return Ok(json!({"runtime_pending":true,"sequence":sequence}));
                }
                self.outcome
                    .as_ref()
                    .ok_or_else(|| {
                        BridgeError::new("run_start_cancelled", "preparation cancelled")
                    })?
                    .as_ref()
                    .map_err(|error| {
                        if error.code == "revision_conflict" {
                            BridgeError::new(
                                "run_start_failed",
                                format!(
                                    "original preparation failed ({}): {}",
                                    error.code, error.message
                                ),
                            )
                        } else {
                            error.clone()
                        }
                    })?;
                self.observation()
            }
            ViewIntent::VerifiedFunctionPackageExecution { proof } => {
                proof.recheck(&self.session, 1).map_err(BridgeError::from)?;
                let intent = proof.intent();
                match intent.action {
                    crate::function_package_execution::FunctionPackageExecutionAction::Grant => {
                        self.approvals
                            .approve(intent.project, &intent.package_digest)
                            .map_err(rejected)?
                    }
                    crate::function_package_execution::FunctionPackageExecutionAction::Revoke => {
                        self.approvals
                            .revoke(intent.project, &intent.package_digest);
                    }
                }
                Ok(
                    json!({"project":intent.project,"package_digest":intent.package_digest,
                    "action":intent.action,"session_generation":1,"execution_approval_changed":true,"author_history_changed":false}),
                )
            }
            _ => Err(BridgeError::unsupported(
                "windowless runtime does not supply this Host capability",
            )),
        }
    }
    fn start(&mut self, revision: ProjectRevision, entry: AuthorRunEntry, debug: bool) -> Reply {
        if self.closing
            || !self.is_drained()
            || self.preparing.is_some()
            || self.tasks.is_pending()
            || self.live.as_ref().is_some_and(|live| {
                matches!(
                    live.run.observe().state,
                    cell_runtime::RunState::Running | cell_runtime::RunState::Paused
                )
            })
        {
            return Err(BridgeError::new(
                "busy",
                "stop and drain the original Run before another start",
            ));
        }
        let actual = ProjectRevision::new(
            self.session
                .current_explorer_snapshot()
                .map_err(BridgeError::from)?
                .generation,
        );
        if actual != revision {
            return Err(BridgeError::new(
                "revision_conflict",
                "original run source changed",
            ));
        }
        let cursor = self.session.author_cursor().map_err(BridgeError::from)?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| BridgeError::new("budget_exceeded", "run sequence exhausted"))?;
        let context = OperationContext::default();
        let request = AuthorRunRequest {
            project: self.session.manifest().project_id,
            revision,
            author_cursor: cursor,
            policy: RunReadPolicy::ConfirmedAuthor,
            entry,
            limits: RunInputLimits::default(),
        };
        let session = self.session.clone();
        let grants = self.approvals.for_project(request.project);
        let worker_context = context.clone();
        let dispatched = self
            .tasks
            .dispatch(move || async move {
                author_run_service::prepare_source(
                    session.as_ref(),
                    request,
                    &grants,
                    None,
                    worker_context,
                )
                .await
            })
            .map_err(rejected)?;
        if matches!(
            dispatched,
            cell_project::task_host::ProjectTaskDispatch::Busy
        ) {
            return Err(BridgeError::new(
                "busy",
                "original preparation is still retained",
            ));
        }
        self.sequence = sequence;
        self.output.clear();
        self.output_bytes = 0;
        self.output_dropped = 0;
        self.debug_install = None;
        self.debug_advancing = false;
        self.focused = None;
        self.outcome = None;
        self.preparing = Some(Preparation {
            sequence,
            revision,
            cursor,
            context,
            debug,
            result: None,
        });
        Ok(json!({"runtime_pending":true,"sequence":sequence}))
    }
    fn control(&mut self, intent: RuntimeIntent) -> Reply {
        intent.validate()?;
        match intent {
            RuntimeIntent::HeadlessGraphTrial { selection } => {
                return self.start(
                    selection.project_revision,
                    AuthorRunEntry::GraphTrial(selection.into()),
                    false,
                );
            }
            RuntimeIntent::Start {
                expected_revision,
                debug,
            } => return self.start(expected_revision, AuthorRunEntry::Main, debug),
            RuntimeIntent::TestUi {
                asset,
                expected_revision,
            } => return self.start(expected_revision, AuthorRunEntry::UiTest(asset), false),
            RuntimeIntent::CancelStart { sequence } => {
                let pending = self
                    .preparing
                    .as_ref()
                    .filter(|p| p.sequence == sequence)
                    .ok_or_else(|| BridgeError::new("stale_run", "original preparation retired"))?;
                pending.context.cancellation.cancel();
                return Ok(
                    json!({"sequence":sequence,"cancel_requested":true,"author_history_changed":false}),
                );
            }
            RuntimeIntent::Observe { run: None } if self.live.is_none() => {
                return Ok(json!({"run":null,
                "state":if self.preparing.is_some(){"preparing"}else{"stopped"},"preparation":self.preparing.as_ref().map(|p|json!({"sequence":p.sequence})),"author_history_changed":false}));
            }
            _ => {}
        }
        self.authorize_current()?;
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| BridgeError::new("stale_run", "no installed Run"))?;
        let run = live.run.observe().run;
        if intent.run().is_some_and(|expected| expected != run) {
            return Err(BridgeError::new("stale_run", "exact Run retired"));
        }
        match intent {
            RuntimeIntent::Pause { .. } => {
                live.run.pause().map_err(rejected)?;
                live.host
                    .synchronize_gate(cell_runtime::RunState::Paused)
                    .map_err(rejected)?;
            }
            RuntimeIntent::Resume { .. } => {
                live.run.resume().map_err(rejected)?;
                live.host
                    .synchronize_gate(cell_runtime::RunState::Running)
                    .map_err(rejected)?;
            }
            RuntimeIntent::Stop { .. } => {
                live.run.stop(&mut live.host);
            }
            RuntimeIntent::RevokeDiagnostics {
                expected_grant_generation,
                ..
            } => live
                .host
                .revoke_diagnostics(expected_grant_generation)
                .map_err(rejected)?,
            RuntimeIntent::RevokeUiValue {
                expected_grant_generation,
                ..
            } => live
                .host
                .revoke_ui_value(run, expected_grant_generation)
                .map_err(rejected)?,
            RuntimeIntent::RevokeSceneAnimator {
                expected_grant_generation,
                access,
                ..
            } => {
                let access = match access {
                    cell_editor_protocol::wire_types::SceneAnimatorAccess::Read => {
                        cell_player::application_runtime_host::SceneAnimatorAccess::Read
                    }
                    cell_editor_protocol::wire_types::SceneAnimatorAccess::Seek => {
                        cell_player::application_runtime_host::SceneAnimatorAccess::Seek
                    }
                };
                live.host
                    .revoke_scene_animator(run, expected_grant_generation, access)
                    .map_err(rejected)?
            }
            RuntimeIntent::RevokePublicNumber {
                expected_grant_generation,
                access,
                ..
            } => {
                let access = match access {
                    cell_editor_protocol::wire_types::PublicNumberAccess::Read => {
                        cell_player::application_runtime_host::PublicNumberAccess::Read
                    }
                    cell_editor_protocol::wire_types::PublicNumberAccess::Write => {
                        cell_player::application_runtime_host::PublicNumberAccess::Write
                    }
                };
                live.host
                    .revoke_public_number(run, expected_grant_generation, access)
                    .map_err(rejected)?
            }
            RuntimeIntent::Debug { control } => return self.debug(control),
            RuntimeIntent::Interfaces { instance } => {
                let values = live
                    .run
                    .session()
                    .observe_public_interfaces(instance.into())
                    .map_err(rejected)?;
                return Ok(
                    json!({"instance":instance,"interfaces":values.into_iter().map(|item|json!({"signature":item.signature,
                    "definition_source":item.definition_source.map(crate::automation::debug_output::definition),
                    "endpoint_source":item.endpoint_source.map(crate::automation::debug_output::resource),
                    "property":item.property.map(|v|crate::automation::debug_output::redacted(Some(&v)))})).collect::<Vec<_>>(),"private_variables_available":false}),
                );
            }
            RuntimeIntent::UiObserve { owner } => return self.ui_observation(owner),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation,
                target,
                action,
            } => return self.ui_perform(owner, expected_generation, target, action),
            RuntimeIntent::Observe { .. } => {}
            _ => unreachable!(),
        }
        self.observation()
    }
    fn authorize_current(&self) -> Result<(), BridgeError> {
        let Some(live) = &self.live else {
            return Ok(());
        };
        let revision = ProjectRevision::new(
            self.session
                .current_explorer_snapshot()
                .map_err(BridgeError::from)?
                .generation,
        );
        let assets = live
            .run
            .frozen_input()
            .assets
            .keys()
            .map(|key| key.asset)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        self.session
            .authorize_asset_views(live.run.frozen_input().project, &assets, revision)
            .map_err(Into::into)
    }
    pub(super) fn service(&mut self, delta: Duration, presentation: bool) {
        if let Some(event) = self.tasks.poll() {
            let result = event
                .map_err(rejected)
                .and_then(|result| result.map_err(rejected));
            if let Some(pending) = self.preparing.as_mut() {
                match result {
                    _ if pending.context.cancellation.is_cancelled() => {
                        self.outcome = Some(Err(BridgeError::new(
                            "cancelled",
                            "original runtime preparation cancelled",
                        )));
                        self.preparing = None;
                    }
                    Ok(input) => pending.result = Some(input),
                    Err(error) => {
                        self.outcome = Some(Err(error));
                        self.preparing = None;
                    }
                }
            }
        }
        self.wake.store(false, std::sync::atomic::Ordering::Release);
        self.install_ready();
        self.service_scenes();
        if presentation {
            self.driver.begin_frame();
        }
        let authorization = self.authorize_current();
        let busy = authorization
            .as_ref()
            .is_err_and(|error| matches!(error.code.as_str(), "busy" | "revision_conflict"));
        if let Some(live) = self.live.as_mut() {
            if let Err(error) = &authorization {
                if !busy {
                    live.run.stop(&mut live.host);
                    self.fault = Some(
                        json!({"code":error.code,"message":error.message,"stage":"authorization","tick_attempted":false,"partial_tick":null}),
                    );
                }
            }
            if let Ok(cursor) = self.session.author_cursor() {
                if cursor != live.run.frozen_input().author_cursor {
                    live.run.source_changed();
                }
            }
            if self
                .session
                .current_explorer_snapshot()
                .is_ok_and(|snapshot| {
                    snapshot.generation != live.run.frozen_input().project_revision.value()
                })
            {
                live.run.source_changed();
            }
            let may_advance =
                !self.closing && !busy && (presentation || live.run.has_started_normal_tick());
            let state = live.run.observe().state;
            let needs_epoch = authorization.is_ok()
                && ((may_advance && state == cell_runtime::RunState::Running)
                    || (matches!(
                        state,
                        cell_runtime::RunState::Running | cell_runtime::RunState::Paused
                    ) && live.host.builtin_work_ready()));
            let epoch = if needs_epoch {
                self.driver.work_epoch()
            } else {
                None
            };
            if let Err(error) = live.run.drive_frame(
                &mut live.host.core,
                delta,
                cell_player::driver::AdvanceOptions {
                    authorized: authorization.is_ok(),
                    may_advance,
                    presentation,
                },
                epoch,
            ) {
                self.fault = Some(advance_error_value(error));
            }
            for output in live.host.take_outputs() {
                // Drain the real Host queue once. The Agent window retains exact
                // runtime identities independently of legacy presentation limits.
                live.output_window.push(&output.message);
                let channel = match output.message.channel {
                    blueprint::RuntimeMessageChannel::Console => "console",
                    blueprint::RuntimeMessageChannel::Screen => "screen",
                };
                let value = json!({"message":output.message.text,"asset":output.origin.asset,"channel":channel});
                let bytes = value.to_string().len();
                if bytes > 64 * 1024 {
                    self.output_dropped = self.output_dropped.saturating_add(1);
                    continue;
                }
                while self.output.len() >= 256 || self.output_bytes + bytes > 256 * 1024 {
                    if let Some(old) = self.output.pop_front() {
                        self.output_bytes = self.output_bytes.saturating_sub(old.to_string().len());
                        self.output_dropped = self.output_dropped.saturating_add(1);
                    } else {
                        break;
                    }
                }
                self.output_bytes += bytes;
                self.output.push_back(value);
            }
        }
        if authorization.is_ok() && !self.closing {
            if let Err(error) = self.progress_debug() {
                self.fault = Some(
                    json!({"code":error.code,"message":error.message,"stage":"debug","tick_attempted":false,"partial_tick":null}),
                );
            }
        }
        if presentation {
            self.driver.end_frame();
        }
    }
    fn service_scenes(&mut self) {
        if let Some(event) = self.scene_tasks.poll() {
            let active = self.scene_active.take();
            let completed = match event {
                Ok(value) => Some(value),
                Err(error) => {
                    active.map(|(run, sequence, _)| (run, sequence, Err(error.to_string())))
                }
            };
            if let Some((run, sequence, result)) = completed {
                if let Some(live) = self
                    .live
                    .as_mut()
                    .filter(|live| live.run.observe().run == run)
                {
                    if let Err(error) = live.host.deliver_scene_preparation(sequence, result) {
                        self.fault = Some(
                            json!({"code":"runtime_fault","stage":"scene_preparation","message":error.to_string(),"tick_attempted":false,"partial_tick":null}),
                        );
                    }
                }
            }
        }
        if let Some(live) = &mut self.live {
            for request in live.host.scene_host.take_preparation_requests() {
                self.scene_queue
                    .push_back((live.run.observe().run, request));
            }
        }
        if self.closing || self.scene_tasks.is_pending() || self.authorize_current().is_err() {
            return;
        }
        while let Some((run, request)) = self.scene_queue.pop_front() {
            if request.context.cancellation.is_cancelled() {
                continue;
            }
            let Some(live) = self
                .live
                .as_ref()
                .filter(|live| live.run.observe().run == run)
            else {
                request.context.cancellation.cancel();
                continue;
            };
            let input = live.host.frozen_input().clone();
            let session = self.session.clone();
            let sequence = request.sequence;
            let original = request.context.clone();
            let dispatched = self.scene_tasks.dispatch(move || async move {
                let result = crate::frozen_scene_input::prepare_scene_with_cache(
                    &input.frozen,
                    session.as_ref(),
                    request.key,
                    request.context,
                    None,
                )
                .await;
                (run, sequence, result)
            });
            match dispatched {
                Ok(cell_project::task_host::ProjectTaskDispatch::Pending) => {
                    self.scene_active = Some((run, sequence, original))
                }
                Ok(cell_project::task_host::ProjectTaskDispatch::Busy) => {
                    self.fault = Some(
                        json!({"code":"busy","stage":"scene_preparation","message":"original scene lane unexpectedly busy"}),
                    );
                }
                Err(error) => {
                    if let Some(live) = &mut self.live {
                        let _ = live
                            .host
                            .deliver_scene_preparation(sequence, Err(error.to_string()));
                    }
                }
            }
            break;
        }
    }
    fn install_ready(&mut self) {
        let Some(pending) = self.preparing.as_ref() else {
            return;
        };
        let Some(input) = pending.result.clone() else {
            return;
        };
        let check = (|| {
            pending
                .context
                .check(0)
                .map_err(|e| BridgeError::new("cancelled", e.to_string()))?;
            let cursor = self.session.author_cursor().map_err(BridgeError::from)?;
            let revision = ProjectRevision::new(
                self.session
                    .current_explorer_snapshot()
                    .map_err(BridgeError::from)?
                    .generation,
            );
            if cursor != pending.cursor
                || revision != pending.revision
                || input.frozen.author_cursor != pending.cursor
                || input.frozen.project_revision != pending.revision
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "original prepared source changed",
                ));
            }
            let assets = input
                .frozen
                .assets
                .keys()
                .map(|key| key.asset)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            self.session
                .authorize_asset_views(input.frozen.project, &assets, revision)
                .map_err(BridgeError::from)
        })();
        if check.as_ref().is_err_and(|e| e.code == "busy") {
            return;
        }
        let debug = pending.debug;
        let outcome = check.and_then(|_| {
            let registry = author_run_service::runtime_registry().map_err(rejected)?;
            let ui = crate::runtime_ui_host::RuntimeUiHost::new(
                input.clone(),
                registry,
                eui::FontAtlas::default_shared(),
                eui::UiTextureAtlas::default_shared(),
                eui::Theme::default(),
            );
            let mut host = ApplicationRuntimeHost::new(input.clone(), ui).map_err(rejected)?;
            for region in ["main", "left", "right"] {
                host.set_region_size(region, math::Vec2::new(1280., 720.))
                    .map_err(rejected)?;
            }
            let wake = self.wake.clone();
            host.set_runtime_progress_waker(Some(Arc::new(move || {
                wake.store(true, std::sync::atomic::Ordering::Release)
            })));
            let run = match ApplicationRun::start(input, &mut host) {
                Ok(run) => run,
                Err(error) => {
                    self.retired_host = Some(host);
                    return Err(rejected(error));
                }
            };
            let output_window = crate::run_observation::RunOutputWindow::new(run.observe().run);
            self.live = Some(Live {
                run,
                host,
                output_window,
            });
            if debug {
                let live = self.live.as_mut().expect("original candidate retained");
                let epoch = self.driver.work_epoch().ok_or_else(|| {
                    BridgeError::new("budget_exceeded", "runtime epoch exhausted")
                })?;
                live.host.begin_library_advance_for_epoch(epoch);
                if let Err(error) = live.run.debug_on_start(self.sequence, &mut live.host) {
                    live.run.stop(&mut live.host);
                    return Err(rejected(error));
                }
            }
            self.fault = None;
            Ok(())
        });
        self.outcome = Some(outcome);
        self.preparing = None;
    }
    pub(super) fn request_close(&mut self) {
        self.closing = true;
        if let Some(pending) = &self.preparing {
            pending.context.cancellation.cancel();
        }
        if let Some(live) = &mut self.live {
            live.run.stop(&mut live.host);
        }
        for (_, request) in self.scene_queue.drain(..) {
            request.context.cancellation.cancel();
        }
        if let Some((_, _, context)) = &self.scene_active {
            context.cancellation.cancel();
        }
        self.debug_advancing = false;
        self.approvals
            .revoke_project(self.session.manifest().project_id);
    }
    pub(super) fn is_drained(&self) -> bool {
        self.preparing.is_none()
            && !self.tasks.is_pending()
            && !self.scene_tasks.is_pending()
            && self.scene_queue.is_empty()
            && self
                .retired_host
                .as_ref()
                .is_none_or(|host| host.native_helper_drain_state().is_settled() == Some(true))
            && self
                .live
                .as_ref()
                .is_none_or(|live| live.host.native_helper_drain_state().is_settled() == Some(true))
    }
    pub(super) fn resume_admission(&mut self) {
        self.closing = false;
    }
    fn observation(&self) -> Reply {
        self.authorize_current()?;
        let live = self
            .live
            .as_ref()
            .ok_or_else(|| BridgeError::new("stale_run", "Run retired"))?;
        let observed = live.run.observe();
        let owners=live.run.session().observe_owners().into_iter().map(|owner|json!({"handle":crate::automation::RuntimeOwnerRef::from(owner.handle),"kind":format!("{:?}",owner.kind).to_lowercase(),"state":format!("{:?}",owner.state).to_lowercase(),"parent":owner.parent.map(crate::automation::RuntimeOwnerRef::from),"instances":owner.instances.into_iter().map(crate::automation::RuntimeInstanceRef::from).collect::<Vec<_>>()})).collect::<Vec<_>>();
        let instances=live.run.session().observe_owners().into_iter().flat_map(|owner|owner.instances).map(|handle| {
            let instance=live.run.session().observe_instance(handle).map_err(rejected)?;
            Ok(json!({"handle":crate::automation::RuntimeInstanceRef::from(handle),"source":{"project":db::ProjectId::from_raw(instance.source.project),"asset":db::AssetId::from_raw(instance.source.resource),"definition":instance.source.definition},"owner_state":format!("{:?}",instance.owner_state).to_lowercase(),"faulted":instance.faulted,"tasks":instance.tasks,"waiting":instance.waiting,"queued_events":instance.queued_events}))
        }).collect::<Result<Vec<_>,BridgeError>>()?;
        let ui=live.host.renderables().into_iter().map(|entry|json!({"owner":crate::automation::RuntimeOwnerRef::from(entry.owner),"asset":entry.asset.asset,"root":entry.root,"region":entry.region,"mount_generation":entry.mount_generation})).collect::<Vec<_>>();
        let regions=live.host.observe_regions(observed.run).map_err(rejected)?.into_iter().map(|region|json!({"run":region.run,"name":region.name,"generation":region.generation,"size":{"width":region.size.x,"height":region.size.y},"available":region.available,"occupant":region.occupant.map(crate::automation::RuntimeOwnerRef::from),"reserved":region.reserved.map(crate::automation::RuntimeOwnerRef::from)})).collect::<Vec<_>>();
        let helper = match live.host.native_helper_drain_state() {
            cell_player::application_runtime_host::NativeHelperDrainObservation::Unsupported => {
                json!({"supported":false})
            }
            cell_player::application_runtime_host::NativeHelperDrainObservation::NotInitialized => {
                json!({"supported":true,"initialized":false,"settled":true})
            }
            cell_player::application_runtime_host::NativeHelperDrainObservation::State {
                active_jobs,
                owned_credits,
                quarantined,
            } => {
                json!({"supported":true,"initialized":true,"active_jobs":active_jobs,"owned_credits":owned_credits,"quarantined":quarantined,"settled":active_jobs==0&&owned_credits==0})
            }
        };
        // These are the existing bounded Run diagnostics, not private library
        // values or a debugger capture. Current frozen-asset authorization above
        // still gates every observation; diagnostic text and paths stay hidden.
        let diagnostics = observed
            .diagnostics
            .iter()
            .map(crate::run_observation::diagnostic_value)
            .collect::<Vec<_>>();
        Ok(
            json!({"run":observed.run,"state":format!("{:?}",observed.state).to_lowercase(),"source_stale":observed.source_stale,
            "active_seconds":observed.active_time.as_secs_f64(),"owners":owners,"instances":instances,"ui":ui,"regions":regions,"helper":helper,
            "library_diagnostics":{"grant_generation":live.host.diagnostic_grant_generation(),"enabled":live.host.diagnostic_enabled()&&matches!(observed.state,cell_runtime::RunState::Running|cell_runtime::RunState::Paused)},
            "ui_value_access":live.host.ui_value_snapshot(observed.run,observed.state).map(|v|json!({"run":v.run,"grant_generation":v.generation,"enabled":v.enabled})),
            "scene_animator_access":live.host.scene_animator_snapshot(observed.run,observed.state).map(|v|json!({"run":v.run,"grant_generation":v.generation,"read_enabled":v.read_enabled,"seek_enabled":v.seek_enabled})),
            "public_number_access":live.host.public_number_snapshot(observed.run,observed.state).map(|v|json!({"run":v.run,"grant_generation":v.generation,"read_enabled":v.read_enabled,"write_enabled":v.write_enabled})),"tasks":observed.tasks,"waiting":observed.waiting,
            "queued_events":observed.queued_events,"faulted_instances":observed.faulted_instances,"fault":self.fault,
            "host_diagnostic_present":self.fault.is_some(),"post_stop_observe_supported":true,"diagnostics_total":observed.diagnostics_total,"diagnostics":diagnostics,
            "output":self.output,"output_dropped":self.output_dropped,
            "output_window":live.output_window.snapshot(),
            "frozen_source":crate::run_observation::frozen_source(live.run.frozen_input()),
            "capabilities":Self::capabilities(),"author_history_changed":false}),
        )
    }
}

pub fn supported_operation(operation: &str) -> bool {
    matches!(
        operation,
        "run.start"
            | "run.test_ui"
            | "run.graph_trial"
            | "run.cancel_start"
            | "run.pause"
            | "run.resume"
            | "run.stop"
            | "run.observe"
            | "run.ui.observe"
            | "run.ui.perform"
            | "run.interfaces"
            | "run.diagnostics.revoke"
            | "run.ui_value.revoke"
            | "run.scene_animator.revoke"
            | "run.public_number.revoke"
            | "function_package.execution.grant"
            | "function_package.execution.revoke"
            | "run.debug.readback"
            | "run.debug.targets"
            | "run.debug.pause"
            | "run.debug.continue"
            | "run.debug.step_into"
            | "run.debug.step_over"
            | "run.debug.step_out"
            | "run.debug.cancel"
            | "run.debug.frames"
            | "run.debug.variables"
            | "run.debug.breakpoints"
    )
}

impl cell_editor_host::headless::HeadlessRuntimeDriver for HeadlessRuntime {
    fn service(&mut self, delta: Duration, advance_clock: bool) {
        HeadlessRuntime::service(self, delta, advance_clock);
    }

    fn access(&self) -> Option<RuntimeAccess> {
        HeadlessRuntime::access(self)
    }

    fn handle(&mut self, intent: ViewIntent) -> Reply {
        HeadlessRuntime::handle(self, intent)
    }

    fn request_close(&mut self) {
        HeadlessRuntime::request_close(self);
    }

    fn resume_admission(&mut self) {
        HeadlessRuntime::resume_admission(self);
    }

    fn is_drained(&self) -> bool {
        HeadlessRuntime::is_drained(self)
    }
}

pub struct ProductHeadlessRuntimeFactory;

impl cell_editor_host::headless::HeadlessRuntimeFactory for ProductHeadlessRuntimeFactory {
    fn capabilities(&self) -> Value {
        HeadlessRuntime::capabilities()
    }

    fn supports_operation(&self, operation: &str) -> bool {
        supported_operation(operation)
    }

    fn create(
        &self,
        session: ProjectSessionHandle,
    ) -> Box<dyn cell_editor_host::headless::HeadlessRuntimeDriver> {
        Box::new(HeadlessRuntime::new(session))
    }
}

/// Open a writable windowless Host wired to the full product runtime driver.
pub fn open_headless_host_with_runtime(
    path: impl Into<std::path::PathBuf>,
) -> Result<cell_editor_host::headless::HeadlessHost, BridgeError> {
    cell_editor_host::headless::HeadlessHost::open_with_runtime(
        path,
        Box::new(ProductHeadlessRuntimeFactory),
    )
}

#[cfg(test)]
#[path = "headless_runtime/tests.rs"]
mod tests;
