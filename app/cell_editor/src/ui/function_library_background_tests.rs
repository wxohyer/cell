//! Real package + App Host notifications; no drawing/input frames after dispatch.
use super::*;
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn pin(app: &CellEditor, node: NodeId, key: &str) -> blueprint_editor::BlueprintPinId {
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap();
    (0..node.pin_count())
        .find(|i| node.pin(*i).is_some_and(|p| p.id == key))
        .and_then(|i| node.pin_id(i))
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
fn started_run(
    limits: Option<cell_runtime::RunLimits>,
) -> (
    tempfile::TempDir,
    CellEditor,
    mpsc::Receiver<()>,
    String,
    Duration,
) {
    prepared_run(limits, false)
}
fn prepared_run(
    limits: Option<cell_runtime::RunLimits>,
    debug: bool,
) -> (
    tempfile::TempDir,
    CellEditor,
    mpsc::Receiver<()>,
    String,
    Duration,
) {
    let (directory, mut app, _, entry) = fixture();
    let call = create_call(&mut app, entry.clone());
    for (key, value) in [("a", 10.), ("b", 20.), ("t", 0.25)] {
        let port = derive_port_id(
            entry.library.namespace,
            "lerp",
            CallablePortRole::Input,
            key,
        )
        .unwrap();
        edit(
            &mut app,
            BlueprintEditKind::SetProperty {
                node: call,
                name: "blueprint.library_input".into(),
                value: blueprint_editor::function_library::override_value(
                    port,
                    SemanticValue::Number(value),
                ),
            },
        );
    }
    let before_nodes: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::PrintString,
            position: Vec2::new(500., 120.),
        },
    );
    let print = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !before_nodes.contains(&n.id))
        .unwrap()
        .id;
    let begin = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| n.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    connect(&mut app, begin, "then", call, "exec");
    connect(&mut app, call, "completed", print, "exec");
    let output = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Output,
        "result",
    )
    .unwrap()
    .to_string();
    connect(&mut app, call, &output, print, "value");
    let proof = verify_button(&mut app, "允许本次执行");
    app.apply_verified_function_package_execution(proof)
        .unwrap();
    app.function_libraries.hide();
    let author = authority(&app);
    let (send, recv) = mpsc::channel();
    app.set_host_waker(Arc::new(move || {
        let _ = send.send(());
    }));
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.application_run_ui.test_run_limits = limits;
    app.start_application_graph_with_debug(context, debug)
        .unwrap();
    while app.application_run_ui.shared.borrow().is_none() {
        recv.recv_timeout(Duration::from_secs(10))
            .expect("actual preparation must wake Host");
        // Model a retired Task/scene notification arriving in the same safe
        // point that installs the new run. It cannot execute startup.
        app.application_run_ui.request_runtime_progress();
        app.service_host_work();
    }
    for _ in 0..2 {
        app.application_run_ui.request_runtime_progress();
        app.service_host_work();
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let observed = live.run.observe();
        assert!(!live.run.has_started_normal_tick());
        assert_eq!(observed.active_time, Duration::ZERO);
        assert_eq!(observed.waiting, 0);
        assert!(observed.tasks > 0);
        if !debug {
            assert!(observed.ready_items > 0);
        }
    }
    assert_eq!(authority(&app), author);
    if debug {
        return (directory, app, recv, author, Duration::ZERO);
    }
    // The ordinary frame runtime path bootstraps the genuine suspended task.
    // All subsequent progress below must come solely from Host notifications.
    app.update_application_run(0.);
    let before = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe();
    assert_eq!((before.tasks, before.waiting), (1, 1));
    (directory, app, recv, author, before.active_time)
}
fn finish_from_notifications(app: &mut CellEditor, recv: &mpsc::Receiver<()>, before: Duration) {
    let mut notifications = 0;
    loop {
        let observation = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe();
        assert_eq!(
            observation.active_time, before,
            "background work must not advance simulation time"
        );
        if observation.tasks == 0 {
            break;
        }
        recv.recv_timeout(Duration::from_secs(5))
            .expect("real task terminal must wake Host without a redraw or Observe request");
        notifications += 1;
        assert!(
            notifications <= 32,
            "waiting must not self-wake in a busy loop"
        );
        assert!(
            !app.service_host_work(),
            "runtime-only wake must not request advance_frame"
        );
    }
    app.run_output.collect();
    assert!(
        app.run_output
            .entries()
            .iter()
            .any(|entry| entry.text == "12.5")
    );
}
#[test]
fn background_debug_task_receipt_drains_before_first_ordinary_tick_without_stepping() {
    let (_directory, mut app, recv, author, time) = prepared_run(None, true);
    let mut lease = app
        .debugger_ui
        .lease
        .clone()
        .expect("real startup debug lease");
    let scope = lease.scope;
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
            .expect("suspended debug invocation keeps its lease");
        assert_eq!(lease.scope, scope);
        if matches!(report.state, cell_runtime::DebugTargetState::Waiting) {
            break;
        }
    }
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(!live.run.has_started_normal_tick());
        assert_eq!(live.run.observe().state, cell_runtime::RunState::Paused);
        assert_eq!(live.run.observe().waiting, 1);
        assert_eq!(live.host.pending_library_tasks(), 1);
    }
    for attempt in 0..32 {
        recv.recv_timeout(Duration::from_secs(5))
            .expect("debug task intent/completion wakes its original Host");
        // Debugger projection/breakpoint receipts may request presentation;
        // deliberately consume only the Host work and verify the VM stays put.
        app.service_host_work();
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(!live.run.has_started_normal_tick());
        assert_eq!(live.run.observe().state, cell_runtime::RunState::Paused);
        assert_eq!(live.run.observe().active_time, time);
        assert_eq!(live.run.observe().tasks, 1);
        if live.host.pending_library_tasks() == 0 {
            assert!(live.run.observe().ready_items > 0);
            break;
        }
        assert!(
            attempt < 31,
            "completion must enter the original paused FIFO"
        );
    }
    for _ in 0..3 {
        app.service_host_work();
    }
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert!(!live.run.has_started_normal_tick());
    assert_eq!(live.run.observe().state, cell_runtime::RunState::Paused);
    assert_eq!(live.run.observe().active_time, time);
    assert_eq!(live.run.observe().tasks, 1);
    assert!(live.run.observe().ready_items > 0);
    drop(shared);
    assert!(!app.application_run_ui.take_runtime_progress());
    app.run_output.collect();
    assert!(
        !app.run_output
            .entries()
            .iter()
            .any(|entry| entry.text == "12.5")
    );
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}

#[test]
fn actual_library_completion_advances_from_host_wake_without_a_ui_frame() {
    let (_directory, mut app, recv, author, time) = started_run(None);
    finish_from_notifications(&mut app, &recv, time);
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}

#[test]
fn background_library_completion_respects_pause_and_original_resume() {
    let (_directory, mut app, recv, author, time) = started_run(None);
    let run = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .run;
    app.pause_application_run().unwrap();
    let mut notices = 0;
    while app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .pending_library_tasks()
        != 0
    {
        recv.recv_timeout(Duration::from_secs(5))
            .expect("paused receipt must still wake for FIFO admission");
        notices += 1;
        assert!(notices <= 32);
        assert!(!app.service_host_work());
    }
    let paused = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe();
    assert_eq!(paused.state, cell_runtime::RunState::Paused);
    assert_eq!(paused.active_time, time);
    assert_eq!(paused.tasks, 1);
    app.run_output.collect();
    assert!(
        !app.run_output
            .entries()
            .iter()
            .any(|entry| entry.text == "12.5")
    );
    for _ in 0..3 {
        assert!(!app.service_host_work());
    }
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .tasks,
        1
    );
    assert!(
        !app.application_run_ui.take_runtime_progress(),
        "Paused queued work must not self-wake"
    );
    app.resume_application_run().unwrap();
    finish_from_notifications(&mut app, &recv, time);
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .run,
        run
    );
    assert_eq!(
        app.run_output
            .entries()
            .iter()
            .filter(|entry| entry.text == "12.5")
            .count(),
        1
    );
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}
#[test]
fn background_library_late_wake_cannot_resurrect_a_stopped_run() {
    let (_directory, mut app, _recv, author, _) = started_run(None);
    let old_wake = app
        .application_run_ui
        .runtime_progress_waker
        .clone()
        .unwrap();
    app.stop_application_run();
    old_wake(); // the same capability-free callback may arrive after Owner retirement
    app.service_host_work();
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!(authority(&app), author);
    app.run_output.collect();
    assert!(
        !app.run_output
            .entries()
            .iter()
            .any(|entry| entry.text == "12.5")
    );
    assert!(!app.application_run_ui.take_runtime_progress());
}
#[test]
fn background_library_fifo_retry_gets_a_followup_wake_without_a_second_completion() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let (_directory, mut app, recv, author, time) = started_run(Some(cell_runtime::RunLimits {
        ready_items: 1,
        ..Default::default()
    }));
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let owner = live.run.root_owner();
        let source = live.run.prepared_input().programs[&live.run.root_key()].owner;
        let mut ids = SystemIdGenerator;
        let graph_id = ids.generate();
        let entry = ::blueprint::EntryKey::Task(ids.generate());
        let mut graph = ::blueprint::Graph::new();
        graph.add_node(::blueprint::Node::new(
            "idle",
            ::blueprint::NodeKind::BeginPlay,
        ));
        let mut program = ::blueprint::CompiledProgram::new(source);
        program.graphs.insert(graph_id, Arc::new(graph));
        program.entries.insert(
            entry,
            ::blueprint::CompiledEntry {
                graph: graph_id,
                node: "idle".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        let instance = live
            .run
            .session_mut()
            .register_instance(owner, Arc::new(program), Default::default(), &live.host)
            .unwrap();
        live.run
            .session_mut()
            .start(instance, entry, Default::default())
            .unwrap();
        assert_eq!(live.run.observe().ready_items, 1);
    }
    // Hold the Host safe point until the genuine backend receipt exists, without
    // polling/taking it or running any UI frame. This fixes the adverse schedule.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .library_receipt_ready_for_test()
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(!app.service_host_work());
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(
            live.host.pending_library_tasks(),
            0,
            "post-drain must admit the original candidate after idle freed FIFO"
        );
        assert_eq!(
            live.run.observe().ready_items,
            1,
            "one bounded slice schedules, not re-executes, the continuation"
        );
        assert_eq!(live.run.observe().active_time, time);
    }
    finish_from_notifications(&mut app, &recv, time);
    assert_eq!(
        app.run_output
            .entries()
            .iter()
            .filter(|entry| entry.text == "12.5")
            .count(),
        1
    );
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}

#[test]
fn background_library_cached_completion_rechecks_revoked_grant() {
    let (_directory, mut app, recv, author, time) = started_run(None);
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .library_receipt_ready_for_test()
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let project = app.project_controller.current_project_id().unwrap();
    let digests: Vec<_> = app
        .function_execution_approvals
        .for_project(project)
        .into_keys()
        .collect();
    assert_eq!(digests.len(), 1);
    app.function_execution_approvals
        .revoke(project, &digests[0]);
    let mut notices = 0;
    while app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .tasks
        > 0
    {
        recv.recv_timeout(Duration::from_secs(5))
            .expect("original cached completion notification");
        notices += 1;
        assert!(notices <= 32);
        assert!(!app.service_host_work());
    }
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    let observation = live.run.observe();
    assert_eq!(observation.active_time, time);
    assert_eq!(live.host.pending_library_tasks(), 0);
    assert!(observation.diagnostics.iter().any(|d| {
        d.library_error
            .as_ref()
            .is_some_and(|e| e.kind == ::blueprint::LibraryCallErrorKind::Permission)
    }));
    drop(shared);
    app.run_output.collect();
    assert!(
        !app.run_output
            .entries()
            .iter()
            .any(|entry| entry.text == "12.5")
    );
    assert_eq!(authority(&app), author);
    app.stop_application_run();
}
