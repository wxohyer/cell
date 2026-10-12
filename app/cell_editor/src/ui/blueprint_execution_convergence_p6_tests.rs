//! P6: a new current-format project has one application VM, not a frontend executor.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{NodeId, NodeTemplate};
use cell_semantics::SemanticValue;

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn create_node(app: &mut CellEditor, template: NodeTemplate) -> NodeId {
    let before: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
    edit(
        app,
        BlueprintEditKind::Create {
            template,
            position: Vec2::new(100., 100.),
        },
    );
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .id
}

fn install_wait(app: &mut CellEditor) {
    let begin = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|handler| handler.host_event == "blueprint.ready")
        .unwrap()
        .entry;
    let delay = create_node(app, NodeTemplate::Delay);
    edit(
        app,
        BlueprintEditKind::SetProperty {
            node: delay,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(10_000.),
        },
    );
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let from_pin = graph.node(begin).unwrap().pin_id(0).unwrap();
    let to_pin = graph.node(delay).unwrap().pin_id(0).unwrap();
    edit(
        app,
        BlueprintEditKind::Connect {
            from_node: begin,
            from_pin,
            to_node: delay,
            to_pin,
        },
    );
}

fn author_bytes(app: &CellEditor) -> Vec<u8> {
    serde_json::to_vec(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .author_definition
            .as_deref()
            .expect("current-format author definition"),
    )
    .unwrap()
}

fn delay_remaining(app: &CellEditor, lease: &cell_runtime::DebugTaskLease) -> std::time::Duration {
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    let wait = live
        .run
        .session()
        .debug_wait(lease)
        .unwrap()
        .expect("the exact invocation must still have an installed suspension");
    match wait.kind {
        cell_runtime::DebugWaitKind::Delay { remaining } => {
            assert!(!remaining.is_zero(), "the real Delay must not have expired");
            remaining
        }
        kind => panic!("expected an installed Suspension::Delay, got {kind:?}"),
    }
}

fn start_waiting_trial(
    app: &mut CellEditor,
) -> (cell_runtime::DebugTaskLease, std::time::Duration) {
    app.try_current_graph().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
        app.process_frame(frame, Vec2::new(1440., 1000.));
        let waiting = {
            let shared = app.application_run_ui.shared.borrow();
            shared.as_ref().and_then(|live| {
                let root = live.run.root_instance()?;
                let session = live.run.session();
                session
                    .debug_targets(session.limits().tasks)
                    .unwrap()
                    .into_iter()
                    .find(|target| {
                        target.scope.instance == root
                            && matches!(target.state, cell_runtime::DebugTargetState::Waiting)
                    })
                    .map(|target| target.task)
            })
        };
        if !app.application_run_ui.tasks.is_pending()
            && let Some(task) = waiting
        {
            let generation = app.project_controller.application_session_generation();
            let lease = app
                .application_run_ui
                .shared
                .borrow_mut()
                .as_mut()
                .unwrap()
                .run
                .session_mut()
                .debug_pause(task, generation)
                .unwrap();
            let remaining = delay_remaining(app, &lease);
            assert!(remaining <= std::time::Duration::from_secs(10_000));
            return (lease, remaining);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "trial did not reach its real Delay: {}",
            app.application_run_ui.status
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn p6_projection_sync_does_not_advance_or_cancel_the_application_vm() {
    let (_temporary, mut app, _) = fixture();
    install_wait(&mut app);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let bytes_before = author_bytes(&app);
    let (lease, remaining) = start_waiting_trial(&mut app);
    let original = app.current_graph_trial().unwrap();
    let run = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe();
    for delta in [0., 20_000., f64::NAN, -1.] {
        app.sync_blueprint_runtime(delta);
    }
    let after = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe();
    assert_eq!(after.run, run.run);
    assert_eq!(after.state, run.state);
    assert_eq!(after.tasks, run.tasks);
    assert_eq!(after.active_time, run.active_time);
    assert_eq!(after.waiting, run.waiting);
    assert_eq!(after.ready_items, run.ready_items);
    assert_eq!(after.queued_events, run.queued_events);
    assert_eq!(delay_remaining(&app, &lease), remaining);
    assert!(
        after.tasks > 0,
        "presentation must not consume the real Delay"
    );
    assert_eq!(app.current_graph_trial(), Some(original));
    let author = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(author.project_revision, before.project_revision);
    assert_eq!(author.document_revision, before.document_revision);
    assert_eq!(author.dirty, before.dirty);
    assert_eq!(author_bytes(&app), bytes_before);
    app.stop_current_graph_trial().unwrap();
    assert!(!app.application_run_ui.running());
}

#[test]
fn p6_tab_switch_preserves_frozen_run_but_does_not_claim_other_graph_toolbar() {
    let (_temporary, mut app, _) = fixture();
    let original_asset = app
        .project_controller
        .blueprint_edit_context()
        .unwrap()
        .asset;
    let other_asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, original_asset);
    install_wait(&mut app);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let bytes_before = author_bytes(&app);
    let (lease, remaining) = start_waiting_trial(&mut app);
    let original = app.current_graph_trial().unwrap();
    let run = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .run;
    open(&mut app, other_asset);
    app.sync_blueprint_runtime(20_000.);
    assert!(app.application_run_ui.running());
    assert_eq!(delay_remaining(&app, &lease), remaining);
    assert!(app.current_graph_trial().is_none());
    assert!(app.stop_current_graph_trial().is_err());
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
    open(&mut app, original_asset);
    app.sync_blueprint_runtime(0.);
    assert_eq!(app.current_graph_trial(), Some(original));
    assert_eq!(delay_remaining(&app, &lease), remaining);
    assert_eq!(author_bytes(&app), bytes_before);
    let author = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(author.project_revision, before.project_revision);
    assert_eq!(author.document_revision, before.document_revision);
    assert_eq!(author.dirty, before.dirty);
    app.stop_current_graph_trial().unwrap();
    assert!(!app.application_run_ui.running());
}
