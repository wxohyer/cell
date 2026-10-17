//! Live runs retain frozen bytes while every frame independently earns authorization.
use super::*;
use crate::{application_run::ApplicationHost, project_controller::ProjectAssetTemplate};
use ::blueprint::{
    CompiledEntry, CompiledProgram, EntryKey, Graph, HostOperation, Node, NodeKind, SourceOwner,
    Value,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_runtime::{HostDispatcher, RunState};
use std::{collections::BTreeMap, sync::mpsc};

fn live_fixture(
    template: ProjectAssetTemplate,
) -> (tempfile::TempDir, CellEditor, AssetId, Arc<FrameGate>) {
    let (temporary, mut app, _) = super::super::blueprint_tests::fixture();
    let scene_root = matches!(template, ProjectAssetTemplate::Scene);
    let asset = super::super::blueprint_tests::create_asset(&mut app, template);
    super::super::blueprint_tests::open(&mut app, asset);
    if scene_root {
        let created = app.project_controller.scene_create_entity();
        super::super::blueprint_tests::settle(&mut app, Some(created));
        let entity = app.project_controller.scene_selected_entity().unwrap();
        let added = app.project_controller.scene_submit_edit(
            scene_editor::SceneEditRequest::AddCamera {
                entity,
                camera: cell_3d::document::SceneCamera::perspective_default(),
            },
            "Add runtime query test camera",
            false,
        );
        super::super::blueprint_tests::settle(&mut app, Some(added));
        let camera = app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components
            .values()
            .find(|component| {
                component.entity == entity
                    && matches!(
                        component.kind,
                        cell_3d::document::SceneComponentKind::Camera { .. }
                    )
            })
            .unwrap()
            .id;
        let selected = app.project_controller.scene_submit_edit(
            scene_editor::SceneEditRequest::SetMainCamera {
                camera: Some(camera),
            },
            "Select runtime query test camera",
            false,
        );
        super::super::blueprint_tests::settle(&mut app, Some(selected));
    }
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: asset.to_string(),
        }]);
    super::super::blueprint_tests::settle(&mut app, Some(outcome));
    // Publish only fixture setup. Runtime suspension/retry must not race an old setup
    // autosave deadline, and assertions below still require zero runtime author writes.
    let saved = app.project_controller.save_project();
    super::super::blueprint_tests::settle(&mut app, Some(saved));
    let gate = Arc::new(FrameGate::new(
        app.project_controller.application_run_source().unwrap().0,
    ));
    crate::project_controller::tests::install_query_transport_for_ui_test(
        &mut app.project_controller,
        gate.clone(),
    );
    let (sender, ready) = mpsc::channel();
    app.application_run_ui
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    app.start_application_run().unwrap();
    ready
        .recv_timeout(Duration::from_secs(30))
        .expect("run resolver completion");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        app.update_application_run(0.);
        if app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .is_some_and(|live| live.authorized)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "run was not installed: {}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    (temporary, app, asset, gate)
}

/// Install a tiny runtime-only probe using the same session/host interfaces as normal programs.
/// It creates no author document, permission grant or fabricated task ticket.
fn probe_instance(
    live: &mut crate::application_run_control::LiveApplicationUi,
    scene_replace: bool,
) -> (::blueprint::InstanceHandle, EntryKey) {
    let mut ids = SystemIdGenerator;
    let frozen = live.run.frozen_input();
    let mut program = CompiledProgram::new(SourceOwner {
        project: frozen.project.into_raw(),
        resource: frozen.root.asset.into_raw(),
        definition: ids.generate(),
    });
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    if scene_replace {
        let reference =
            crate::run_compile::frozen_reference(frozen, frozen.root.asset, frozen.root.pinned)
                .unwrap();
        let spec = live
            .host
            .operation_spec(HostOperation::SceneReplace)
            .unwrap();
        graph.add_node(Node::new(
            "resource",
            NodeKind::Const {
                value: Value::Resource(reference),
            },
        ));
        graph.add_node(Node::new(
            "replace",
            NodeKind::HostTask {
                operation: HostOperation::SceneReplace,
                inputs: spec
                    .inputs
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone()))
                    .collect(),
                outputs: spec
                    .outputs
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone()))
                    .collect(),
            },
        ));
        graph
            .connect("resource", "out", "replace", "resource")
            .unwrap();
        graph.connect_execution("begin", "then", "replace").unwrap();
        program.required_specs.push(spec);
    }
    let graph_id = ids.generate();
    let entry = EntryKey::Task(ids.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let owner = live.run.root_owner();
    let instance = live
        .run
        .session_mut()
        .register_instance(owner, Arc::new(program), BTreeMap::new(), &live.host)
        .unwrap();
    live.host.bind_instance(owner, Some(instance)).unwrap();
    (instance, entry)
}

#[test]
fn live_cursor_busy_retires_input_and_diagnostic_without_staling_or_reauthorizing_then_recovers() {
    let (_temporary, mut app, _, gate) = live_fixture(ProjectAssetTemplate::Ui);
    let (run_id, fingerprint, time, cursor, history) = {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let (instance, _) = probe_instance(live, false);
        live.run
            .session_mut()
            .report_host_failure(instance, "retained diagnostic")
            .unwrap();
        (
            live.run.observe().run,
            live.run.frozen_input().fingerprint,
            live.run.observe().active_time,
            gate.inner.author_cursor().unwrap(),
            gate.inner.history_state().unwrap(),
        )
    };
    app.update_application_run(0.);
    assert!(
        app.application_run_ui
            .visible_diagnostic
            .as_ref()
            .is_some_and(|message| message.contains("retained diagnostic"))
    );
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        live.focused = Some(live.run.root_owner());
        live.flush_input = true;
    }
    gate.foreground_asset_checks.store(0, Ordering::SeqCst);
    gate.cursor_failure.store(1, Ordering::Release);
    for _ in 0..8 {
        app.update_application_run(0.25);
    }
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(!live.authorized);
        assert!(
            !live.run.observe().source_stale,
            "Busy is not a changed author cursor"
        );
        assert_eq!(live.run.observe().state, RunState::Running);
        assert_eq!(
            live.run.observe().active_time,
            time,
            "temporarily unauthorized frames cannot tick"
        );
        assert_eq!(live.run.observe().run, run_id);
        assert_eq!(live.run.frozen_input().fingerprint, fingerprint);
        assert!(live.focused.is_none());
        assert!(!live.flush_input);
    }
    assert_eq!(
        gate.foreground_asset_checks.load(Ordering::SeqCst),
        0,
        "cursor Busy must not be followed by a new asset grant"
    );
    assert!(app.application_run_ui.visible_diagnostic.is_none());
    gate.cursor_failure.store(0, Ordering::Release);
    app.update_application_run(0.25);
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(live.authorized);
        assert!(!live.run.observe().source_stale);
        assert_eq!(live.run.observe().run, run_id);
        assert_eq!(live.run.frozen_input().fingerprint, fingerprint);
        assert!(live.run.observe().active_time > time);
    }
    assert!(
        app.application_run_ui
            .visible_diagnostic
            .as_ref()
            .is_some_and(|message| message.contains("retained diagnostic"))
    );
    assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
    assert_eq!(gate.inner.history_state().unwrap(), history);
    app.stop_application_run();
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn live_successful_real_cursor_change_marks_frozen_source_stale_without_replacing_run() {
    let (_temporary, mut app, asset, gate) = live_fixture(ProjectAssetTemplate::Ui);
    let (run_id, fingerprint, cursor) = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        (
            live.run.observe().run,
            live.run.frozen_input().fingerprint,
            gate.inner.author_cursor().unwrap(),
        )
    };
    super::super::blueprint_tests::open(&mut app, asset);
    let outcome = app.project_controller.ui_create_widget("Label", None);
    super::super::blueprint_tests::settle(&mut app, Some(outcome));
    assert_ne!(gate.inner.author_cursor().unwrap(), cursor);
    app.update_application_run(0.);
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(live.authorized);
        assert!(live.run.observe().source_stale);
        assert_eq!(live.run.observe().run, run_id);
        assert_eq!(live.run.frozen_input().fingerprint, fingerprint);
    }
    app.stop_application_run();
}

#[test]
fn live_source_busy_retains_original_scene_request_and_later_completes_authorized_read() {
    let (_temporary, mut app, _, gate) = live_fixture(ProjectAssetTemplate::Scene);
    let (run_id, old_owner, fingerprint, cursor, history) = {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let (instance, entry) = probe_instance(live, true);
        let key = live.run.root_key();
        live.host.scene_host.defer_snapshot_for_test(key);
        live.run
            .session_mut()
            .start(instance, entry, BTreeMap::new())
            .unwrap();
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
        assert_eq!(live.host.scene_host.pending_len(), 1);
        (
            live.run.observe().run,
            live.run.root_owner(),
            live.run.frozen_input().fingerprint,
            gate.inner.author_cursor().unwrap(),
            gate.inner.history_state().unwrap(),
        )
    };
    gate.source_failure.store(1, Ordering::Release);
    app.update_application_run(0.25);
    let (queued_run, request) = app
        .application_run_ui
        .scene_read_queue
        .front()
        .expect("Busy must retain the genuine SceneReplace read")
        .clone();
    assert_eq!(queued_run, run_id);
    for _ in 0..8 {
        app.update_application_run(0.25);
    }
    assert_eq!(app.application_run_ui.scene_read_queue.len(), 1);
    let (still_run, still) = app.application_run_ui.scene_read_queue.front().unwrap();
    assert_eq!(*still_run, run_id);
    assert_eq!(still.sequence, request.sequence);
    assert_eq!(still.key, request.key);
    assert!(!request.context.cancellation.is_cancelled());
    assert!(!app.application_run_ui.scene_tasks.is_pending());
    assert!(app.application_run_ui.scene_read_active.is_none());
    assert!(app.application_run_ui.visible_diagnostic.is_none());
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(!live.authorized);
        assert!(!live.run.observe().source_stale);
        assert_eq!(live.run.observe().active_time, Duration::ZERO);
        assert_eq!(live.host.scene_host.pending_len(), 1);
    }
    gate.source_failure.store(0, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.update_application_run(0.);
        let finished = app.application_run_ui.scene_read_queue.is_empty()
            && !app.application_run_ui.scene_tasks.is_pending()
            && app.application_run_ui.scene_read_active.is_none()
            && app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.host.scene_host.pending_len() == 0
                        && live
                            .host
                            .scene_host
                            .active_scene()
                            .is_some_and(|owner| owner != old_owner)
                });
        if finished {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "retained read did not install: {}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(live.authorized);
        assert!(!live.run.observe().source_stale);
        assert_eq!(live.run.observe().run, run_id);
        assert_eq!(live.run.frozen_input().fingerprint, fingerprint);
        assert!(
            live.run.observe().diagnostics.is_empty(),
            "{:?}",
            live.run.observe().diagnostics
        );
    }
    assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
    assert_eq!(gate.inner.history_state().unwrap(), history);
    app.stop_application_run();
}

#[test]
fn live_terminal_cursor_or_source_denial_retires_the_run_instead_of_retrying_or_granting() {
    for deny_cursor in [true, false] {
        let (_temporary, mut app, _, gate) = live_fixture(ProjectAssetTemplate::Ui);
        gate.foreground_asset_checks.store(0, Ordering::SeqCst);
        if deny_cursor {
            gate.cursor_failure.store(2, Ordering::Release);
        } else {
            gate.source_failure.store(2, Ordering::Release);
        }
        app.update_application_run(0.25);
        assert!(app.application_run_ui.shared.borrow().is_none());
        assert_eq!(gate.foreground_asset_checks.load(Ordering::SeqCst), 0);
        assert!(
            app.application_run_ui
                .status
                .contains("source permission revoked")
        );
    }
}
