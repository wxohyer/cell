//! The actual builtin Task is authored with Project Commands and completed only
//! from real Host notifications. No external package/lease fixture is involved.
use super::blueprint_tests::{fixture, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::library_diagnostics::{DiagnosticProgressSnapshot, ProgressPhase};
use blueprint_editor::{NodeId, NodeTemplate};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_semantics::SemanticValue;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const START: &str = "开始 SHA-256 迭代任务";
const END: &str = "SHA-256 迭代计算已结束";

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn node_ids(app: &CellEditor) -> Vec<NodeId> {
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect()
}
fn pin(app: &CellEditor, id: NodeId, key: &str) -> blueprint_editor::BlueprintPinId {
    let n = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(id)
        .unwrap();
    (0..n.pin_count())
        .find(|i| n.pin(*i).is_some_and(|p| p.id == key))
        .and_then(|i| n.pin_id(i))
        .unwrap()
}
fn connect(app: &mut CellEditor, from: NodeId, output: &str, to: NodeId, input: &str) {
    let from_pin = pin(app, from, output);
    let to_pin = pin(app, to, input);
    edit(
        app,
        BlueprintEditKind::Connect {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        },
    );
}
fn authority(app: &CellEditor) -> String {
    let s = app.project_controller.blueprint_snapshot().unwrap();
    let session = app.project_controller.automation_session().unwrap();
    format!(
        "{:?}",
        (
            s.document.to_graph_data().unwrap(),
            s.document_revision,
            s.project_revision,
            s.edit_cursor,
            s.dirty,
            session.history_state().unwrap(),
            session.author_cursor().unwrap()
        )
    )
}
fn progress(app: &CellEditor) -> DiagnosticProgressSnapshot {
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    let o = live.run.observe();
    live.host.diagnostic_snapshot(o.run, o.state)
}
fn messages(app: &mut CellEditor) -> Vec<String> {
    app.run_output.collect();
    app.run_output
        .entries()
        .iter()
        .map(|e| e.text.clone())
        .collect()
}
fn count(app: &mut CellEditor, text: &str) -> usize {
    messages(app).iter().filter(|s| s.as_str() == text).count()
}

fn preparation_state(app: &CellEditor) -> String {
    let now = web_time::Instant::now();
    format!(
        "preparing={:?}; deferred={:?}; worker_pending={}; breakpoint_load_pending={}; needs_frame={}; status={}; source_busy={}",
        app.application_run_ui.preparing.as_ref().map(|p| (
            p.sequence,
            p.session_generation,
            p.token.is_cancelled()
        )),
        app.application_run_ui
            .deferred_start_input
            .as_ref()
            .map(|r| (r.sequence, r.retries, now >= r.retry_at)),
        app.application_run_ui.tasks.is_pending(),
        app.project_controller.breakpoint_load_pending(),
        app.application_run_ui.needs_frame(),
        app.application_run_ui.status,
        app.project_controller.source_busy_observation_for_test()
    )
}
fn prepared(
    rounds: i64,
    debug: bool,
) -> (tempfile::TempDir, CellEditor, mpsc::Receiver<()>, String) {
    let (directory, mut app, _) = fixture();
    // Runtime must not alter author authority. Freeze the independent test-only
    // autosave timer, retaining the full published/cursor/dirty/history checks.
    app.project_controller
        .hold_background_publication_for_test(true);
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|e| {
            e.library.id == "org.cell.diagnostic"
                && e.reference.identity.function_id == "sha256_chain"
        })
        .unwrap()
        .clone();
    let before = node_ids(&app);
    edit(
        &mut app,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: Vec2::new(300., 120.),
        },
    );
    let call = node_ids(&app)
        .into_iter()
        .find(|id| !before.contains(id))
        .unwrap();
    if rounds != 65536 {
        let port = derive_port_id(
            entry.library.namespace,
            "sha256_chain",
            CallablePortRole::Input,
            "rounds",
        )
        .unwrap();
        edit(
            &mut app,
            BlueprintEditKind::SetProperty {
                node: call,
                name: "blueprint.library_input".into(),
                value: blueprint_editor::function_library::override_value(
                    port,
                    SemanticValue::Integer(rounds),
                ),
            },
        );
    }
    let before = node_ids(&app);
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(500., 120.),
        },
    );
    let print = node_ids(&app)
        .into_iter()
        .find(|id| !before.contains(id))
        .unwrap();
    let begin = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    connect(&mut app, begin, "then", call, "exec");
    connect(&mut app, call, "completed", print, "exec");
    let output = derive_port_id(
        entry.library.namespace,
        "sha256_chain",
        CallablePortRole::Output,
        "digest",
    )
    .unwrap()
    .to_string();
    connect(&mut app, call, &output, print, "value");
    let author = authority(&app);
    let (send, recv) = mpsc::channel();
    app.set_host_waker(Arc::new(move || {
        let _ = send.send(());
    }));
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.start_application_graph_with_debug(context, debug)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut deferred_turns = 0;
    while app.application_run_ui.shared.borrow().is_none() {
        assert!(
            Instant::now() < deadline,
            "real diagnostic preparation did not finish: {}",
            preparation_state(&app)
        );
        if app.application_run_ui.deferred_start_input.is_some()
            && app.application_run_ui.needs_frame()
            && !app.application_run_ui.tasks.is_pending()
            && !app.project_controller.breakpoint_load_pending()
        {
            // The real frame-demand path retries this already compiled input at
            // retry_at after transient author Busy. It has no worker completion
            // left to notify. Service only preparation, never a normal VM tick.
            let ready = app
                .application_run_ui
                .deferred_start_input
                .as_ref()
                .unwrap();
            let now = web_time::Instant::now();
            if ready.retry_at > now {
                let delay = ready
                    .retry_at
                    .duration_since(now)
                    .min(deadline.saturating_duration_since(Instant::now()));
                std::thread::sleep(delay);
            }
            eprintln!(
                "diagnostic scheduled preparation lane {}: {}",
                deferred_turns + 1,
                preparation_state(&app)
            );
            assert_eq!(count(&mut app, START), 0);
            assert_eq!(count(&mut app, END), 0);
            app.service_application_run_preparation();
            deferred_turns += 1;
            if let Some(live) = app.application_run_ui.shared.borrow().as_ref() {
                assert!(!live.run.has_started_normal_tick());
                assert_eq!(live.run.observe().active_time, Duration::ZERO);
                assert_eq!(live.host.pending_library_tasks(), 0);
            }
            assert_eq!(count(&mut app, START), 0);
            assert_eq!(count(&mut app, END), 0);
        } else {
            // A pending input/breakpoint worker still requires its genuine Host
            // notification. Do not turn missing notifications into polling.
            recv.recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|error| {
                    panic!(
                        "preparation must notify its real Host: {error:?}; {}",
                        preparation_state(&app)
                    )
                });
            app.service_host_work();
        }
    }
    eprintln!("diagnostic preparation installed after {deferred_turns} scheduled retry-lane turns");
    for _ in 0..2 {
        app.application_run_ui.request_runtime_progress();
        app.service_host_work();
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let o = live.run.observe();
        assert!(!live.run.has_started_normal_tick());
        assert_eq!(o.active_time, Duration::ZERO);
        assert_eq!(o.waiting, 0);
        assert!(o.tasks > 0);
        assert_eq!(
            live.host.pending_library_tasks(),
            0,
            "late preparation notifications cannot begin the factory"
        );
    }
    assert_eq!(authority(&app), author);
    (directory, app, recv, author)
}
fn started(rounds: i64) -> (tempfile::TempDir, CellEditor, mpsc::Receiver<()>, String) {
    let (directory, mut app, recv, author) = prepared(rounds, false);
    // Only this first ordinary frame starts the authored BeginPlay invocation.
    app.update_application_run(0.);
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let o = live.run.observe();
        assert!(live.run.has_started_normal_tick());
        assert_eq!((o.tasks, o.waiting), (1, 1));
        assert_eq!(live.host.pending_library_tasks(), 1);
        assert_eq!(live.host.pending_external_library_tasks(), 0);
    }
    (directory, app, recv, author)
}
fn runtime_state(app: &CellEditor) -> String {
    let runtime = {
        let shared = app.application_run_ui.shared.borrow();
        shared.as_ref().map(|live| {
            let o=live.run.observe();
            let snapshot=live.host.diagnostic_snapshot(o.run,o.state);
            format!("run={:?} state={:?} tasks={} waiting={} ready={} queued={} authorized={} builtin_work_ready={} pending={} external_pending={} normal_started={} progress_generation={} rows={:?}",
                o.run,o.state,o.tasks,o.waiting,o.ready_items,o.queued_events,live.authorized,
                live.host.builtin_work_ready(),live.host.pending_library_tasks(),live.host.pending_external_library_tasks(),
                live.run.has_started_normal_tick(),snapshot.generation,
                snapshot.rows.iter().map(|r|(&r.scope,&r.call,r.completed,r.total,r.phase)).collect::<Vec<_>>())
        })
    };
    let credit = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .map(|live| live.host.library_advance_snapshot_for_test());
    format!(
        "runtime={runtime:?}; library_credit={credit:?}; {}",
        preparation_state(app)
    )
}
fn host_turn(app: &mut CellEditor, recv: &mpsc::Receiver<()>) {
    recv.recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|error| {
            panic!(
                "builtin must continue from a genuine Host notification: {error:?}; {}",
                runtime_state(app)
            )
        });
    // Readonly progress projection may request a UI frame. Do not run that frame:
    // algorithm completion must still be independent of drawing/input/Observe.
    app.service_host_work();
}
fn reach_progress(app: &mut CellEditor, recv: &mpsc::Receiver<()>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !progress(app).rows.iter().any(|r| r.completed > 0) {
        assert!(
            Instant::now() < deadline,
            "builtin did not make actual finite-fold progress; {}",
            runtime_state(app)
        );
        host_turn(app, recv);
    }
}
fn finish(app: &mut CellEditor, recv: &mpsc::Receiver<()>, rounds: usize) {
    let time = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .active_time;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut turns = 0;
    loop {
        let o = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe();
        assert_eq!(
            o.active_time, time,
            "Host continuations do not advance simulation time"
        );
        assert!(
            o.diagnostics.is_empty(),
            "unexpected runtime failure: {:?}",
            o.diagnostics
        );
        if o.tasks == 0 {
            break;
        }
        assert!(
            Instant::now() < deadline && turns < 8192,
            "builtin failed to terminate through bounded Host work; {}",
            runtime_state(app)
        );
        turns += 1;
        host_turn(app, recv);
    }
    assert!(turns > 0, "the actual task must need Host continuations");
    let expected = crate::builtin_function_libraries::diagnostic::reference_digest("Cell", rounds);
    assert_eq!(
        count(app, &expected),
        1,
        "the authored PrintString must receive the exact real digest"
    );
    assert_eq!(count(app, START), 1);
    assert_eq!(count(app, END), 1);
    let snapshot = progress(app);
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(
        (snapshot.rows[0].completed, snapshot.rows[0].total),
        (rounds as u64, rounds as u64)
    );
    assert_eq!(snapshot.rows[0].phase, ProgressPhase::Accepted);
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .pending_library_tasks(),
        0
    );
}

#[test]
fn diagnostic_builtin_real_host_completion_preserves_author_and_emits_each_log_once() {
    let (_directory, mut app, recv, author) = started(65536);
    finish(&mut app, &recv, 65536);
    let wake = app
        .application_run_ui
        .runtime_progress_waker
        .clone()
        .unwrap();
    for _ in 0..3 {
        wake();
        app.service_host_work();
    }
    assert_eq!(count(&mut app, START), 1);
    assert_eq!(count(&mut app, END), 1);
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}
#[test]
fn diagnostic_builtin_pause_stops_work_and_host_self_wake_then_resumes_original_call() {
    let (_directory, mut app, recv, author) = started(1_000_000);
    reach_progress(&mut app, &recv);
    app.pause_application_run().unwrap();
    app.service_host_work();
    let before = progress(&app);
    let row = &before.rows[0];
    assert!(row.completed > 0 && row.completed < row.total);
    assert_eq!(row.phase, ProgressPhase::Working);
    for _ in 0..3 {
        app.update_application_run(0.125);
        app.service_host_work();
        let after = progress(&app);
        assert_eq!(after.generation, before.generation);
        assert_eq!(after.rows[0].completed, row.completed);
        assert_eq!(
            app.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe()
                .state,
            cell_runtime::RunState::Paused
        );
        assert_eq!(
            app.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .host
                .pending_library_tasks(),
            1
        );
        assert!(
            !app.application_run_ui.needs_frame(),
            "paused builtin is not an external in-flight worker and cannot demand continuous frames"
        );
        assert!(
            !app.application_run_ui.take_runtime_progress(),
            "paused finite work must not rearm Host progress"
        );
    }
    assert_eq!(count(&mut app, END), 0);
    app.resume_application_run().unwrap();
    finish(&mut app, &recv, 1_000_000);
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}
#[test]
fn diagnostic_builtin_revoke_checks_current_run_and_epoch_and_remains_system_permission() {
    let (_directory, mut app, recv, author) = started(1_000_000);
    reach_progress(&mut app, &recv);
    let before = progress(&app);
    let foreign = SystemIdGenerator.generate();
    assert!(
        app.revoke_application_library_diagnostics(foreign, before.grant_generation)
            .is_err()
    );
    assert!(
        app.revoke_application_library_diagnostics(before.run, before.grant_generation + 1)
            .is_err()
    );
    assert!(progress(&app).enabled);
    assert_eq!(progress(&app).grant_generation, before.grant_generation);
    app.revoke_application_library_diagnostics(before.run, before.grant_generation)
        .unwrap();
    assert!(!progress(&app).enabled);
    assert_eq!(progress(&app).grant_generation, before.grant_generation + 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.service_host_work();
        let o = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe();
        if o.tasks == 0 {
            assert!(
                o.diagnostics.iter().any(|d| d
                    .library_error
                    .as_ref()
                    .is_some_and(|e| e.kind == ::blueprint::LibraryCallErrorKind::Permission)),
                "revocation must remain an uncaught system Permission: {:?}",
                o.diagnostics
            );
            break;
        }
        assert!(Instant::now() < deadline);
        host_turn(&mut app, &recv);
    }
    assert_eq!(count(&mut app, END), 0);
    assert_eq!(
        count(
            &mut app,
            &crate::builtin_function_libraries::diagnostic::reference_digest("Cell", 1_000_000)
        ),
        0
    );
    assert!(
        app.revoke_application_library_diagnostics(before.run, before.grant_generation)
            .is_err()
    );
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}
#[test]
fn diagnostic_builtin_debug_before_first_normal_frame_waits_for_resume() {
    let (_directory, mut app, recv, author) = prepared(65536, true);
    let mut lease = app
        .debugger_ui
        .lease
        .clone()
        .expect("real startup debug lease");
    for _ in 0..32 {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let report = live
            .run
            .session_mut()
            .debug_control(&lease, ::blueprint::DebugCommand::StepInto, &mut live.host)
            .unwrap();
        lease = report
            .lease
            .expect("waiting debug invocation retains its lease");
        if matches!(report.state, cell_runtime::DebugTargetState::Waiting) {
            break;
        }
    }
    for _ in 0..3 {
        app.application_run_ui.request_runtime_progress();
        app.service_host_work();
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(!live.run.has_started_normal_tick());
        assert_eq!(live.run.observe().state, cell_runtime::RunState::Paused);
        assert_eq!(live.run.observe().waiting, 1);
        assert_eq!(live.host.pending_library_tasks(), 1);
        drop(shared);
        assert!(progress(&app).rows.is_empty());
        assert!(!app.application_run_ui.take_runtime_progress());
        assert!(!app.application_run_ui.needs_frame());
    }
    assert_eq!(count(&mut app, START), 0);
    assert_eq!(count(&mut app, END), 0);
    app.resume_application_run().unwrap();
    app.update_application_run(0.);
    finish(&mut app, &recv, 65536);
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}
#[test]
fn diagnostic_builtin_stop_rejects_late_host_wake_without_algorithm_or_author_resurrection() {
    let (_directory, mut app, recv, author) = started(1_000_000);
    reach_progress(&mut app, &recv);
    let wake = app
        .application_run_ui
        .runtime_progress_waker
        .clone()
        .unwrap();
    assert_eq!(count(&mut app, START), 1);
    assert_eq!(count(&mut app, END), 0);
    app.stop_application_run();
    for _ in 0..3 {
        wake();
        app.service_host_work();
    }
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(!app.application_run_ui.take_runtime_progress());
    assert_eq!(count(&mut app, START), 1);
    assert_eq!(count(&mut app, END), 0);
    assert_eq!(authority(&app), author);
}
#[test]
fn diagnostic_builtin_debug_cancel_finishes_only_original_progress_row_and_preserves_owner() {
    let (_directory, mut app, recv, author) = started(1_000_000);
    reach_progress(&mut app, &recv);
    let before = progress(&app);
    assert_eq!(before.rows.len(), 1);
    let original = before.rows[0].clone();
    assert!(original.completed > 0 && original.completed < original.total);
    assert_eq!(original.phase, ProgressPhase::Working);
    let late_wake = app
        .application_run_ui
        .runtime_progress_waker
        .clone()
        .unwrap();
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let target = live
            .run
            .session()
            .debug_targets(32)
            .unwrap()
            .into_iter()
            .find(|target| {
                target.scope == original.scope
                    && matches!(target.state, cell_runtime::DebugTargetState::Waiting)
            })
            .expect("the original live builtin invocation must be genuinely suspended");
        assert_eq!(target.task.instance, original.scope.instance);
        let lease = live.run.session_mut().debug_pause(target.task, 0).unwrap();
        assert_eq!(lease.scope, original.scope);
        let report = live
            .run
            .session_mut()
            .debug_control(&lease, ::blueprint::DebugCommand::Cancel, &mut live.host)
            .unwrap();
        assert!(matches!(
            report.state,
            cell_runtime::DebugTargetState::Cancelled
        ));
        assert_eq!(live.host.pending_library_tasks(), 0);
        assert_eq!(live.run.observe().tasks, 0);
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Owner(original.scope.owner))
            .unwrap();
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Instance(
                original.scope.instance,
            ))
            .unwrap();
    }
    // Cancelling an invocation does not retire its Owner. The retained progress
    // row must explicitly become terminal instead of continuing to say Working.
    let after = progress(&app);
    assert_eq!(after.rows.len(), 1);
    assert_eq!(after.rows[0].scope, original.scope);
    assert_eq!(after.rows[0].call, original.call);
    assert_eq!(
        (after.rows[0].completed, after.rows[0].total),
        (original.completed, original.total)
    );
    assert_eq!(
        after.rows[0].phase,
        ProgressPhase::Failed(::blueprint::LibraryCallErrorKind::Cancelled)
    );
    assert!(after.generation > before.generation);
    for _ in 0..3 {
        late_wake();
        app.service_host_work();
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(live.host.pending_library_tasks(), 0);
        assert_eq!(live.run.observe().tasks, 0);
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Owner(original.scope.owner))
            .unwrap();
        drop(shared);
        assert_eq!(
            progress(&app).rows[0].phase,
            ProgressPhase::Failed(::blueprint::LibraryCallErrorKind::Cancelled)
        );
    }
    assert!(!app.application_run_ui.take_runtime_progress());
    assert_eq!(count(&mut app, START), 1);
    assert_eq!(count(&mut app, END), 0);
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}

// The real snapshot is returned before a real query takes the original Session
// resource mutex. No authorization result or author body is fabricated.
mod lost_wake_gate {
    use super::*;
    use cell_project::*;
    use cell_storage::OperationContext;
    use db::{AssetId, ProjectId};
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };
    pub(super) struct SnapshotThenReadLock {
        pub inner: ProjectSessionHandle,
        pub foreground: std::thread::ThreadId,
        pub arm: AtomicBool,
        pub asset: AssetId,
        pub entered: Mutex<mpsc::Receiver<()>>,
        pub worker: Mutex<Option<std::thread::JoinHandle<()>>>,
        pub done: mpsc::Sender<Result<(), ProjectSessionPortError>>,
    }
    impl ProjectSessionQueryPort for SnapshotThenReadLock {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
            self.inner.access_mode()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            let snapshot = self.inner.current_explorer_snapshot()?;
            if std::thread::current().id() == self.foreground
                && self.arm.swap(false, Ordering::AcqRel)
            {
                let session = self.inner.clone();
                let asset = self.asset;
                let done = self.done.clone();
                let worker = std::thread::spawn(move || {
                    let result =
                        pollster::block_on(session.query_domain(ProjectDomainQuery::new(asset)));
                    let _ = done.send(result.map(|_| ()));
                });
                *self.worker.lock().unwrap() = Some(worker);
                self.entered
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .expect("real query must reach the original Session resource-lock gate");
            }
            Ok(snapshot)
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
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
        fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
            self.inner.has_unsaved_author_changes()
        }
        #[cfg(feature = "memory-authoring-test")]
        fn session_is_fully_published(
            &self,
            project: ProjectId,
            cursor: ProjectEditCursor,
        ) -> Result<bool, ProjectSessionPortError> {
            self.inner.session_is_fully_published(project, cursor)
        }
        #[cfg(feature = "memory-authoring-test")]
        fn session_author_image(
            &self,
            project: ProjectId,
            asset: AssetId,
            published: ProjectRevision,
            cursor: ProjectEditCursor,
            max_bytes: u64,
        ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
            self.inner
                .session_author_image(project, asset, published, cursor, max_bytes)
        }
        fn authorize_asset_views(
            &self,
            p: ProjectId,
            a: &[AssetId],
            r: ProjectRevision,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.authorize_asset_views(p, a, r)
        }
        fn read_author_document(
            &self,
            r: ProjectAuthorDocumentRequest,
            c: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
            self.inner.read_author_document(r, c)
        }
        fn read_saved_author_document(
            &self,
            r: ProjectSavedAuthorDocumentRequest,
            c: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
            self.inner.read_saved_author_document(r, c)
        }
        fn read_resource_blob(
            &self,
            r: ProjectResourceBlobRequest,
            c: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
            self.inner.read_resource_blob(r, c)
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
    impl ProjectSessionAdapterPort for SnapshotThenReadLock {
        fn configure_domain_adapter(
            &self,
            a: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.configure_domain_adapter(a)
        }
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
    impl ProjectSessionCommandPort for SnapshotThenReadLock {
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
        fn execute_command<'a>(
            &'a self,
            c: ProjectCommand,
            l: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            self.inner.execute_command(c, l)
        }
    }
    impl ProjectSessionExternalPort for SnapshotThenReadLock {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }

    pub(super) struct BlockingBlueprintQuery {
        pub inner: blueprint_editor::BlueprintProjectAdapter,
        pub entered: mpsc::Sender<()>,
        pub release: Mutex<mpsc::Receiver<()>>,
    }
    impl ProjectDomainAdapter for BlockingBlueprintQuery {
        fn prepare_environment(
            &self,
            budget: &mut dyn ProjectDomainPreparationBudget,
        ) -> Result<(), ProjectCommandError> {
            self.inner.prepare_environment(budget)
        }
        fn domain(&self) -> cell_semantics::SemanticName {
            self.inner.domain()
        }
        fn supports(&self, kind: &db::AssetKind) -> bool {
            self.inner.supports(kind)
        }
        fn working_state_schema(&self) -> Option<&str> {
            self.inner.working_state_schema()
        }
        fn open_working_state(
            &self,
            a: AssetId,
            b: &[u8],
        ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
            self.inner.open_working_state(a, b)
        }
        fn create_document(&self, a: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            self.inner.create_document(a)
        }
        fn apply_action(
            &self,
            a: AssetId,
            b: &[u8],
            r: u64,
            q: &cell_semantics::SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            self.inner.apply_action(a, b, r, q)
        }
        fn validate_document(&self, b: &[u8]) -> Result<(), ProjectCommandError> {
            self.inner.validate_document(b)
        }
        fn query_source_requirements(
            &self,
            a: AssetId,
            b: &[u8],
            d: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
            self.inner.query_source_requirements(a, b, d)
        }
        fn query_snapshot_with_sources(
            &self,
            p: ProjectId,
            a: AssetId,
            b: &[u8],
            r: u64,
            d: &ProjectDomainDescriptors,
        ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
            self.inner.query_snapshot_with_sources(p, a, b, r, d)
        }
        fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
            self.entered.send(()).map_err(|e| {
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, e.to_string())
            })?;
            self.release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .map_err(|e| {
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        format!("bounded readonly gate: {e:?}"),
                    )
                })?;
            self.inner.operation_schema()
        }
    }
    pub(super) struct ReleaseReadLock {
        pub release: Option<mpsc::Sender<()>>,
        pub done: mpsc::Receiver<Result<(), ProjectSessionPortError>>,
        pub port: Arc<SnapshotThenReadLock>,
    }
    impl Drop for ReleaseReadLock {
        fn drop(&mut self) {
            if let Some(release) = self.release.take() {
                let _ = release.send(());
            }
            if self.done.recv_timeout(Duration::from_secs(5)).is_ok() {
                if let Some(worker) = self.port.worker.lock().unwrap().take() {
                    let _ = worker.join();
                }
            }
        }
    }
}

#[test]
fn diagnostic_builtin_real_author_busy_requeues_original_host_work_without_a_fake_wake() {
    use cell_project::*;
    use lost_wake_gate::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };
    let (_directory, mut app, recv, author) = started(1_000_000);
    reach_progress(&mut app, &recv);
    let before = progress(&app);
    let inner = app.project_controller.automation_session().unwrap();
    let asset = app
        .project_controller
        .blueprint_edit_context()
        .unwrap()
        .asset;
    let (entered_send, entered) = mpsc::channel();
    let (release_send, release) = mpsc::channel();
    let (done_send, done) = mpsc::channel();
    inner
        .configure_domain_adapter(Arc::new(BlockingBlueprintQuery {
            inner: blueprint_editor::BlueprintProjectAdapter::new(),
            entered: entered_send,
            release: Mutex::new(release),
        }))
        .unwrap();
    let port = Arc::new(SnapshotThenReadLock {
        inner: inner.clone(),
        foreground: std::thread::current().id(),
        arm: AtomicBool::new(true),
        asset,
        entered: Mutex::new(entered),
        worker: Mutex::new(None),
        done: done_send,
    });
    crate::project_controller::tests::install_query_transport_for_ui_test(
        &mut app.project_controller,
        port.clone(),
    );
    let release_guard = ReleaseReadLock {
        release: Some(release_send),
        done,
        port: port.clone(),
    };
    recv.recv_timeout(Duration::from_secs(5))
        .expect("previous real finite slice must already have queued another Host turn");
    while recv.try_recv().is_ok() {}
    assert!(
        app.application_run_ui.take_runtime_progress(),
        "consume exactly the genuine original Host work flag"
    );
    // Same safe-point dispatch as service_host_work, after its original flag take.
    // Bypass unrelated pre-pump queries so the arm is exactly the runtime source.
    app.service_application_runtime_progress();
    assert!(!port.arm.load(Ordering::Acquire));
    let busy = inner.author_cursor().unwrap_err();
    assert_eq!(busy.code(), ProjectSessionErrorCode::Busy);
    let blocked = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let o = live.run.observe();
        assert_eq!(o.state, cell_runtime::RunState::Running);
        assert_eq!((o.tasks, o.waiting), (1, 1));
        assert!(!live.authorized);
        assert!(
            !o.source_stale,
            "temporary author Busy is not evidence of an author change"
        );
        assert!(live.host.builtin_work_ready());
        assert_eq!(live.host.pending_library_tasks(), 1);
        let p = live.host.diagnostic_snapshot(o.run, o.state);
        assert_eq!(p.generation, before.generation);
        format!(
            "state={:?} tasks={} waiting={} ready={} authorized={} builtin_work_ready={} pending={} generation={} source_stale={}",
            o.state,
            o.tasks,
            o.waiting,
            o.ready_items,
            live.authorized,
            live.host.builtin_work_ready(),
            live.host.pending_library_tasks(),
            p.generation,
            o.source_stale
        )
    };
    // Release/join before any possibly blocking Project diagnostic or authority
    // query. This raw thread deliberately owns no Host-waker capability.
    drop(release_guard);
    inner
        .configure_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
        .unwrap();
    eprintln!("actual transient author Busy consumed the original turn: {blocked}");
    assert_eq!(authority(&app), author);
    // No fabricated callback or Observe call may rescue the original Task.
    finish(&mut app, &recv, 1_000_000);
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}

#[test]
fn diagnostic_builtin_stop_discards_the_original_authorization_waiter_and_late_receipt() {
    use cell_project::*;
    use lost_wake_gate::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };
    let (_directory, mut app, recv, author) = started(1_000_000);
    reach_progress(&mut app, &recv);
    let before = progress(&app);
    let inner = app.project_controller.automation_session().unwrap();
    let asset = app
        .project_controller
        .blueprint_edit_context()
        .unwrap()
        .asset;
    let (entered_send, entered) = mpsc::channel();
    let (release_send, release) = mpsc::channel();
    let (done_send, done) = mpsc::channel();
    inner
        .configure_domain_adapter(Arc::new(BlockingBlueprintQuery {
            inner: blueprint_editor::BlueprintProjectAdapter::new(),
            entered: entered_send,
            release: Mutex::new(release),
        }))
        .unwrap();
    let port = Arc::new(SnapshotThenReadLock {
        inner: inner.clone(),
        foreground: std::thread::current().id(),
        arm: AtomicBool::new(true),
        asset,
        entered: Mutex::new(entered),
        worker: Mutex::new(None),
        done: done_send,
    });
    crate::project_controller::tests::install_query_transport_for_ui_test(
        &mut app.project_controller,
        port.clone(),
    );
    let release_guard = ReleaseReadLock {
        release: Some(release_send),
        done,
        port: port.clone(),
    };
    recv.recv_timeout(Duration::from_secs(5))
        .expect("previous real finite slice must already have queued another Host turn");
    while recv.try_recv().is_ok() {}
    assert!(
        app.application_run_ui.take_runtime_progress(),
        "consume exactly the genuine original Host work flag"
    );
    // Same safe-point dispatch as service_host_work, after its original flag take.
    // Bypass unrelated pre-pump queries so the arm is exactly the runtime source.
    app.service_application_runtime_progress();
    assert!(!port.arm.load(Ordering::Acquire));
    let busy = inner.author_cursor().unwrap_err();
    assert_eq!(busy.code(), ProjectSessionErrorCode::Busy);
    let blocked = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let o = live.run.observe();
        assert_eq!(o.state, cell_runtime::RunState::Running);
        assert_eq!((o.tasks, o.waiting), (1, 1));
        assert!(!live.authorized);
        assert!(
            !o.source_stale,
            "temporary author Busy is not evidence of an author change"
        );
        assert!(live.host.builtin_work_ready());
        assert_eq!(live.host.pending_library_tasks(), 1);
        let p = live.host.diagnostic_snapshot(o.run, o.state);
        assert_eq!(p.generation, before.generation);
        format!(
            "state={:?} tasks={} waiting={} ready={} authorized={} builtin_work_ready={} pending={} generation={} source_stale={}",
            o.state,
            o.tasks,
            o.waiting,
            o.ready_items,
            live.authorized,
            live.host.builtin_work_ready(),
            live.host.pending_library_tasks(),
            p.generation,
            o.source_stale
        )
    };
    // Release/join before any possibly blocking Project diagnostic or authority
    // query. This raw thread deliberately owns no Host-waker capability.
    drop(release_guard);
    inner
        .configure_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
        .unwrap();
    eprintln!("actual transient author Busy consumed the original turn: {blocked}");
    assert_eq!(authority(&app), author);
    // The retry was dispatched by that actual Busy safe point and has not been
    // polled since. Stop must clear this original worker/result slot even when
    // the worker itself completes before its notification is serviced.
    app.stop_application_run();
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.bound_session_generation.is_none());
    // Ordinary Output wakeups do not set the runtime flag. Wait specifically
    // for the genuine late retry callback; the raw query thread has no waker.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !app.application_run_ui.take_runtime_progress() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "cancelled authorization read did not deliver its original terminal Host notification: {}",
            runtime_state(&app)
        );
        recv.recv_timeout(remaining).unwrap_or_else(|error| {
            panic!(
                "late authorization waiter Host receipt missing: {error:?}; {}",
                runtime_state(&app)
            )
        });
    }
    // This is the original completion preparation lane, after its real callback.
    // No Observe, restart or injected late callback is allowed to help it.
    app.service_application_run_preparation();
    app.service_host_work();
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.bound_session_generation.is_none());
    assert!(
        !app.application_run_ui.take_runtime_progress(),
        "retired waiter cannot rearm the old Run"
    );
    assert_eq!(count(&mut app, START), 1);
    assert_eq!(count(&mut app, END), 0);
    assert_eq!(authority(&app), author);
}

#[test]
fn expired_factory_admission_preserves_real_queued_task_until_next_advance_once() {
    let (_directory, app, _notifications, author) = prepared(1, false);
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        // Use the original current Run gate, then queue without an App drain.
        live.host
            .synchronize_gate(live.run.observe().state)
            .unwrap();
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
        assert_eq!(live.host.pending_library_tasks(), 1);
        assert_eq!(live.run.observe().waiting, 1);
        live.host
            .assert_queued_builtin_survives_expired_permit_for_test(live.run.session_mut());
        assert!(live.run.observe().diagnostics.is_empty());
    }
    assert_eq!(authority(&app), author);
}
