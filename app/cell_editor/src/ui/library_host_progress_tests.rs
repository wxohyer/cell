//! Opt-in actual signed helper + sealed SDK package + formal author Commands.
//! The ordinary source suite cannot pretend an absent deployed helper passed.
use super::blueprint_tests::{fixture, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::function_package_execution::{
    FunctionPackageExecutionAction, FunctionPackageExecutionIntent,
};
use crate::library_diagnostics::ProgressPhase;
use blueprint_editor::{NodeId, NodeTemplate};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_project::ProjectEntryRef;
use cell_semantics::SemanticValue;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn nodes(app: &CellEditor) -> Vec<NodeId> {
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
fn connect(app: &mut CellEditor, from: NodeId, out: &str, to: NodeId, input: &str) {
    let from_pin = pin(app, from, out);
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
fn observation(app: &CellEditor) -> String {
    let shared = app.application_run_ui.shared.borrow();
    let Some(live) = shared.as_ref() else {
        return "no installed Run".into();
    };
    let run = live.run.observe();
    format!(
        "run={run:?}, authorized={}, pending_library={}, pending_external={}, receipt_ready={}, progress={:?}",
        live.authorized,
        live.host.pending_library_tasks(),
        live.host.pending_external_library_tasks(),
        live.host.library_receipt_ready_for_test(),
        live.host.diagnostic_snapshot(run.run, run.state),
    )
}
fn prepare() -> (
    tempfile::TempDir,
    CellEditor,
    mpsc::Receiver<()>,
    String,
    Arc<AtomicUsize>,
) {
    let package =
        std::env::var_os("CELL_HOST_TASK_QA_PACKAGE").expect("set actual sealed SDK package path");
    let bytes = std::fs::read(package).unwrap();
    let (directory, mut app, _) = fixture();
    app.project_controller
        .hold_background_publication_for_test(true);
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    let project = session.manifest().project_id;
    let outcome = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            revision,
            destination: ProjectEntryRef::Project { id: project },
            name: "HostProgress.cellfn".into(),
            bytes,
        },
    );
    settle(&mut app, Some(outcome));
    app.refresh_function_catalog().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.function_libraries.is_pending() {
        app.function_libraries.poll();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|e| {
            e.library.id == "org.cell.probe.host_task" && e.reference.identity.function_id == "sum"
        })
        .unwrap();
    let before = nodes(&app);
    edit(
        &mut app,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: Vec2::new(300., 120.),
        },
    );
    let call = nodes(&app)
        .into_iter()
        .find(|n| !before.contains(n))
        .unwrap();
    let input = derive_port_id(
        entry.library.namespace,
        "sum",
        CallablePortRole::Input,
        "iterations",
    )
    .unwrap();
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: call,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                SemanticValue::Integer(4096),
            ),
        },
    );
    let before = nodes(&app);
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(520., 120.),
        },
    );
    let print = nodes(&app)
        .into_iter()
        .find(|n| !before.contains(n))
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
        "sum",
        CallablePortRole::Output,
        "sum",
    )
    .unwrap()
    .to_string();
    connect(&mut app, call, &output, print, "value");
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let before = authority(&app);
    let (session, revision, generation) = app.project_controller.application_run_source().unwrap();
    let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
        &entry.reference.implementation
    else {
        panic!()
    };
    app.function_libraries
        .request_execution_verification(
            session,
            FunctionPackageExecutionIntent {
                action: FunctionPackageExecutionAction::Grant,
                project,
                session_generation: generation,
                expected_revision: revision,
                source: entry.package_source.unwrap(),
                package_digest: package_digest.clone(),
            },
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = app.function_libraries.poll_execution_verification() {
            app.apply_verified_function_package_execution(result.unwrap())
                .unwrap();
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(authority(&app), before);
    let (send, recv) = mpsc::channel();
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_count = wakes.clone();
    app.set_host_waker(Arc::new(move || {
        wake_count.fetch_add(1, Ordering::Relaxed);
        let _ = send.send(());
    }));
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.start_application_graph_with_debug(context, false)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.application_run_ui.shared.borrow().is_none() {
        assert!(Instant::now() < deadline);
        if let Some(ready) = app.application_run_ui.deferred_start_input.as_ref() {
            let now = web_time::Instant::now();
            if ready.retry_at > now {
                std::thread::sleep(ready.retry_at.duration_since(now));
            }
            app.service_application_run_preparation();
        } else {
            recv.recv_timeout(Duration::from_secs(10)).unwrap();
            app.service_host_work();
        }
    }
    assert_eq!(authority(&app), before);
    (directory, app, recv, before, wakes)
}
fn turn(app: &mut CellEditor, recv: &mpsc::Receiver<()>, wakes: &AtomicUsize, deadline: Instant) {
    // Preparing may legitimately take longer than five seconds without a callback.
    // Wait within the caller's original end-to-end deadline, never a fresh window.
    let remaining = deadline.saturating_duration_since(Instant::now());
    recv.recv_timeout(remaining)
        .unwrap_or_else(|error| {
            panic!(
                "real helper Host exchange/completion must wake original App: {error:?}; host_wake_callbacks={}; {}",
                wakes.load(Ordering::Relaxed),
                observation(app),
            )
        });
    eprintln!(
        "M6_HOST_APP_DIAG before-service callbacks={} {}",
        wakes.load(Ordering::Relaxed),
        observation(app)
    );
    app.service_host_work();
    eprintln!(
        "M6_HOST_APP_DIAG after-service callbacks={} {}",
        wakes.load(Ordering::Relaxed),
        observation(app)
    );
}
#[test]
#[ignore = "requires pinned helper deployment and CELL_HOST_TASK_QA_PACKAGE sealed SDK artifact"]
fn external_host_progress_real_app_and_optional_qa_export() {
    let (directory, mut app, recv, before, wakes) = prepare();
    app.update_application_run(0.);
    eprintln!(
        "M6_HOST_APP_DIAG after-initial-update {}",
        observation(&app)
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut saw_progress = false;
    loop {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let o = live.run.observe();
        assert_eq!(o.active_time, Duration::ZERO);
        assert!(o.diagnostics.is_empty(), "{:?}", o.diagnostics);
        let progress = live.host.diagnostic_snapshot(o.run, o.state);
        saw_progress |= !progress.rows.is_empty();
        if o.tasks == 0 {
            assert_eq!(progress.rows.len(), 1);
            assert_eq!(
                (progress.rows[0].completed, progress.rows[0].total),
                (4096, 4096)
            );
            assert_eq!(progress.rows[0].phase, ProgressPhase::Accepted);
            break;
        }
        drop(shared);
        assert!(Instant::now() < deadline);
        turn(&mut app, &recv, &wakes, deadline);
    }
    assert!(saw_progress);
    app.run_output.collect();
    assert_eq!(
        app.run_output
            .entries()
            .iter()
            .filter(|e| e.text == "8390656")
            .count(),
        1
    );
    assert_eq!(authority(&app), before);
    app.stop_application_run();
    assert_eq!(authority(&app), before);
    if let Some(output) = std::env::var_os("CELL_HOST_TASK_QA_EXPORT") {
        let output = std::path::PathBuf::from(output);
        assert!(!output.exists(), "QA export never overwrites source");
        let outcome = app.project_controller.close_project();
        settle(&mut app, Some(outcome));
        drop(app);
        fn copy(a: &std::path::Path, b: &std::path::Path) {
            std::fs::create_dir_all(b).unwrap();
            for e in std::fs::read_dir(a).unwrap() {
                let e = e.unwrap();
                let target = b.join(e.file_name());
                if e.file_type().unwrap().is_dir() {
                    copy(&e.path(), &target)
                } else {
                    std::fs::copy(e.path(), target).unwrap();
                }
            }
        }
        copy(&directory.path().join("blueprint.cell"), &output);
    }
}
#[test]
#[ignore = "requires pinned helper deployment and CELL_HOST_TASK_QA_PACKAGE sealed SDK artifact"]
fn external_host_progress_pause_revoke_and_late_stop_do_not_resume() {
    let (_directory, mut app, recv, before, _wakes) = prepare();
    app.update_application_run(0.);
    app.pause_application_run().unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if recv.recv_timeout(Duration::from_millis(20)).is_ok() {
            app.service_host_work();
        }
    }
    let grant = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let o = live.run.observe();
        assert!(
            live.host
                .diagnostic_snapshot(o.run, o.state)
                .rows
                .is_empty()
        );
        live.host.diagnostic_grant_generation()
    };
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        shared
            .as_mut()
            .unwrap()
            .host
            .revoke_diagnostics(grant)
            .unwrap();
    }
    app.stop_application_run();
    for _ in 0..4 {
        app.service_host_work();
    }
    assert_eq!(authority(&app), before);
    app.run_output.collect();
    assert!(!app.run_output.entries().iter().any(|e| e.text == "8390656"));
}
