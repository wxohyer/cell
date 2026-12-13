//! Real retained EUI input against current Project Commands, Draft and history.
use super::*;
use cell_3d::{
    camera_controller::CameraControllerKind,
    document::{SceneCamera, SceneComponentKind, SceneTransform},
};
use input::{UiInputCollector, UiInputKey};
use cell_player::scene::execution::SceneRenderSource;
const SIZE: Vec2 = Vec2::new(1440., 1000.);
pub(super) fn settle(app: &mut CellEditor, initial: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = initial {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        // Consume the original author/publication receipts without starting a new
        // autosave. A completed author lane does not imply its save has completed.
        if let Some(result) = app.project_controller.poll_async_without_publication() {
            assert!(result.error_code.is_none(), "{result:?}");
            app.apply_project_outcome(result);
        }
        #[cfg(feature = "memory-first-authoring")]
        app.poll_recovery_prompt();
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.has_pending_publication()
            && !app.project_controller.document_work_pending_for_test()
            && !app.project_controller.scene_residency_loading()
            && !app.recovery_prompt_needs_frame()
        {
            app.refresh_scene_ui();
            return;
        }
        // Unsaved authority and legal retained roots are not an IO drain signal.
        assert!(
            std::time::Instant::now() < deadline,
            "preview fixture did not settle: author={} publication={} residency={} recovery={}",
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.scene_residency_loading(),
            app.recovery_prompt_needs_frame(),
        );
        std::thread::yield_now();
    }
}
fn frame(app: &mut CellEditor, collector: &mut UiInputCollector) -> Vec<eui::UiAction> {
    let input = collector.next_frame_with_delta(None, 0.);
    let output = app.update(&input, SIZE);
    let actions = output.actions.clone();
    app.process_frame(output, SIZE);
    actions
}
fn fixture(
    name: &str,
) -> (
    super::scene_tests::Fixture,
    cell_3d::document::SceneComponentId,
    WidgetId,
) {
    let mut f = super::scene_tests::Fixture::new(name);
    let outcome = f.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateControlledCamera {
            parent: None,
            name: "Orbit Camera".into(),
            camera: SceneCamera::perspective_default(),
            controller: CameraControllerKind::Orbit.default_config(),
            transform: SceneTransform::default(),
        },
        "创建轨道相机",
        true,
    );
    settle(&mut f.app, Some(outcome));
    let entity = f.app.project_controller.scene_selected_entity().unwrap();
    let snapshot = f.app.project_controller.scene_snapshot().unwrap();
    let controller = snapshot.scene.entities[&entity]
        .components
        .iter()
        .find(|id| {
            matches!(
                snapshot.scene.components[id].kind,
                SceneComponentKind::OrbitCameraController(_)
            )
        })
        .copied()
        .unwrap();
    let mut input = UiInputCollector::default();
    frame(&mut f.app, &mut input);
    settle(&mut f.app, None);
    let field = f
        .app
        .scene_ui
        .component_control_id(controller, "scene-controller-focus-distance")
        .unwrap();
    (f, controller, field)
}
#[test]
fn controller_numeric_real_eui_updates_are_draft_confirm_once_cancel_and_save_reopen() {
    let (mut f, controller, field) = fixture("ControllerNumericLifecycle");
    let before = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let history = f.app.project_controller.history_state_for_test().undo_len;
    let mut input = UiInputCollector::default();
    // Use the actual retained focus and number widget; no fabricated value actions.
    f.app.declarative.runtime_mut().focus_widget(field);
    frame(&mut f.app, &mut input);
    input.command(input::UiInputCommand::SelectAll);
    input.insert_text("19.5");
    let typing = frame(&mut f.app, &mut input);
    assert!(
        typing
            .iter()
            .any(|a| a.source == field && a.kind == eui::UiActionKind::EditStarted)
    );
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        before
    );
    assert_eq!(
        f.app.project_controller.history_state_for_test().undo_len,
        history
    );
    input.key_input(UiInputKey::Enter, true, false);
    let confirmed = frame(&mut f.app, &mut input);
    assert!(
        confirmed
            .iter()
            .any(|a| a.source == field && a.kind == eui::UiActionKind::EditConfirmed)
    );
    settle(&mut f.app, None);
    assert_eq!(
        f.app.project_controller.history_state_for_test().undo_len,
        history + 1
    );
    let accepted = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    assert!(
        matches!(&accepted.components[&controller].kind,SceneComponentKind::OrbitCameraController(c) if c.focus_distance==19.5)
    );
    input.key_input(UiInputKey::Enter, false, false);
    input.command(input::UiInputCommand::SelectAll);
    input.insert_text("29.5");
    frame(&mut f.app, &mut input);
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = frame(&mut f.app, &mut input);
    assert!(
        cancelled
            .iter()
            .any(|a| a.source == field && a.kind == eui::UiActionKind::EditCancelled)
    );
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        accepted
    );
    assert_eq!(
        f.app.project_controller.history_state_for_test().undo_len,
        history + 1
    );
    let undo = f
        .app
        .project_controller
        .handle("project", eui_components::ProjectExplorerAction::Undo);
    settle(&mut f.app, Some(undo));
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&controller]
            .kind,
        before.components[&controller].kind
    );
    let redo = f
        .app
        .project_controller
        .handle("project", eui_components::ProjectExplorerAction::Redo);
    settle(&mut f.app, Some(redo));
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&controller]
            .kind,
        accepted.components[&controller].kind
    );
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        accepted
    );
    let asset = f.app.project_controller.active_scene_asset().unwrap();
    let closed = f.app.project_controller.close_project();
    settle(&mut f.app, Some(closed));
    let reopened =
        f.app
            .project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                f._temporary
                    .path()
                    .join("ControllerNumericLifecycle.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut f.app, Some(reopened));
    let opened = f.app.project_controller.handle(
        "project",
        eui_components::ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    );
    settle(&mut f.app, Some(opened));
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        accepted
    );
}
#[test]
fn same_batch_confirm_then_escape_preserves_one_accepted_author_transaction() {
    let (mut f, controller, field) = fixture("ControllerOrderedConfirmCancel");
    let history = f.app.project_controller.history_state_for_test().undo_len;
    let mut input = UiInputCollector::default();
    f.app.declarative.runtime_mut().focus_widget(field);
    frame(&mut f.app, &mut input);
    input.command(input::UiInputCommand::SelectAll);
    input.insert_text("17.5");
    input.key_input(UiInputKey::Enter, true, false);
    input.key_input(UiInputKey::Escape, true, false);
    let actions = frame(&mut f.app, &mut input);
    assert!(
        actions
            .iter()
            .any(|a| a.source == field && a.kind == eui::UiActionKind::EditConfirmed)
    );
    settle(&mut f.app, None);
    assert_eq!(
        f.app.project_controller.history_state_for_test().undo_len,
        history + 1
    );
    assert!(
        matches!(&f.app.project_controller.scene_snapshot().unwrap().scene.components[&controller].kind,SceneComponentKind::OrbitCameraController(c) if c.focus_distance==17.5)
    );
}

#[test]
fn controller_hundred_real_drag_updates_leave_author_unchanged_until_one_release() {
    let (mut f, controller, field) = fixture("ControllerRealDragHundred");
    let mut input = UiInputCollector::default();
    let before = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let history = f.app.project_controller.history_state_for_test().undo_len;
    // Scroll the real Inspector into view before exercising pointer routing.
    for _ in 0..12 {
        let bounds = f
            .app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .and_then(|tree| tree.find(field).map(|node| node.bounds));
        if bounds.is_some_and(|b| {
            f.app
                .declarative
                .runtime()
                .scene()
                .hit_test_widget(b.min + Vec2::new(40., 15.))
                == Some(field)
        }) {
            break;
        }
        input.pointer_moved(Vec2::new(1300., 750.));
        input.scroll(Vec2::new(0., 160.));
        frame(&mut f.app, &mut input);
    }
    let bounds = f
        .app
        .declarative
        .runtime()
        .scene()
        .semantics_tree()
        .unwrap()
        .find(field)
        .expect("numeric field is visible after scrolling")
        .bounds;
    let origin = bounds.min + Vec2::new(40., 15.);
    assert_eq!(
        f.app.declarative.runtime().scene().hit_test_widget(origin),
        Some(field),
        "numeric field must have a real pointer target; bounds={bounds:?}"
    );
    input.pointer_moved(origin);
    input.primary_pressed();
    let begin = frame(&mut f.app, &mut input);
    assert!(
        begin
            .iter()
            .any(|a| a.source == field && a.kind == eui::UiActionKind::EditStarted)
    );
    for i in 1..=100 {
        input.pointer_moved(origin + Vec2::new(i as f32 * 0.5, 0.));
        frame(&mut f.app, &mut input);
        assert_eq!(
            f.app.project_controller.scene_snapshot().unwrap().scene,
            before
        );
        assert_eq!(
            f.app.project_controller.history_state_for_test().undo_len,
            history
        );
    }
    // The only final movement is on Up; its value must precede the Confirm receipt.
    input.pointer_moved(origin + Vec2::new(55., 0.));
    input.primary_released();
    let end = frame(&mut f.app, &mut input);
    assert_eq!(
        end.iter()
            .filter(|a| a.source == field && a.kind == eui::UiActionKind::EditConfirmed)
            .count(),
        1
    );
    settle(&mut f.app, None);
    assert_eq!(
        f.app.project_controller.history_state_for_test().undo_len,
        history + 1
    );
    assert!(
        matches!(&f.app.project_controller.scene_snapshot().unwrap().scene.components[&controller].kind,SceneComponentKind::OrbitCameraController(c) if c.focus_distance>10.)
    );
}

#[test]
fn live_run_camera_navigation_changes_projection_but_no_author_bytes_dirty_or_history() {
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };
    let (mut f, _, _) = fixture("ControllerRunReadOnly");
    let snapshot = f.app.project_controller.scene_snapshot().unwrap();
    let entity = f.app.project_controller.scene_selected_entity().unwrap();
    let camera = snapshot.scene.entities[&entity]
        .components
        .iter()
        .find(|id| {
            matches!(
                snapshot.scene.components[id].kind,
                SceneComponentKind::Camera { .. }
            )
        })
        .copied()
        .unwrap();
    let outcome = f.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::SetMainCamera {
            camera: Some(camera),
        },
        "设置主相机",
        false,
    );
    settle(&mut f.app, Some(outcome));
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    let source = f.app.project_controller.scene_snapshot().unwrap();
    let asset = source.scene_asset;
    let author = serde_json::to_vec(&source.scene).unwrap();
    let revision = source.author_revision;
    let dirty = source.author_dirty;
    let history = f.app.project_controller.history_state_for_test();
    let (tx, rx) = mpsc::channel();
    f.app
        .application_run_ui
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = tx.send(());
        })));
    f.app
        .start_application_target(
            super::ui_behavior_test::RunPurpose::ScenePreview(asset),
            None,
            false,
            None,
        )
        .unwrap();
    rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let mut input = UiInputCollector::default();
    // Resolver completion precedes deferred installation and Scene preparation.
    // Wait for the real runtime projection, not a fixed number of empty frames.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        frame(&mut f.app, &mut input);
        let ready = f.app.application_run_ui.view.is_some()
            && f.app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.run.observe().state == cell_runtime::RunState::Running
                        && live.host.scene_host.active_scene().is_some_and(|owner| {
                            live.host
                                .scene_host
                                .render_source(owner)
                                .is_ok_and(|source| source.render_snapshot().is_some())
                        })
                });
        if ready {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "camera runtime projection did not become ready: {}",
            f.app.application_run_ui.status,
        );
        std::thread::yield_now();
    }
    let view = f.app.application_run_ui.view.unwrap();
    let bounds = f
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(view, |w| w.bounds())
        .unwrap();
    let initial = {
        let shared = f.app.application_run_ui.shared.borrow();
        let live = shared.as_ref().expect("Scene run prepared");
        assert_eq!(live.run.observe().state, cell_runtime::RunState::Running);
        let owner = live.host.scene_host.active_scene().unwrap();
        live.host
            .scene_host
            .render_source(owner)
            .unwrap()
            .render_snapshot()
            .unwrap()
            .projection
            .cameras[0]
            .world
    };
    input.pointer_moved(bounds.min + bounds.size() * 0.5);
    input.primary_pressed();
    frame(&mut f.app, &mut input);
    input.pointer_moved(bounds.min + bounds.size() * 0.5 + Vec2::new(55., 12.));
    input.primary_released();
    frame(&mut f.app, &mut input);
    let after = {
        let shared = f.app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let owner = live.host.scene_host.active_scene().unwrap();
        live.host
            .scene_host
            .render_source(owner)
            .unwrap()
            .render_snapshot()
            .unwrap()
            .projection
            .cameras[0]
            .world
    };
    assert_ne!(initial, after);
    f.app.pause_application_run().unwrap();
    {
        let shared = f.app.application_run_ui.shared.borrow();
        assert!(!shared.as_ref().unwrap().host.scene_host.needs_frame());
    }
    let current = f.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(serde_json::to_vec(&current.scene).unwrap(), author);
    assert_eq!(current.author_revision, revision);
    assert_eq!(current.author_dirty, dirty);
    assert_eq!(f.app.project_controller.history_state_for_test(), history);
    f.app.stop_application_run();
    let current = f.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(serde_json::to_vec(&current.scene).unwrap(), author);
}

#[test]
fn real_invalid_numeric_confirmation_retains_cancel_lease_and_never_commits_last_legal_value() {
    let (mut f, controller, field) = fixture("ControllerInvalidConfirmEscape");
    let before = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let history = f.app.project_controller.history_state_for_test();
    let mut input = UiInputCollector::default();
    f.app.declarative.runtime_mut().focus_widget(field);
    frame(&mut f.app, &mut input);
    input.command(input::UiInputCommand::SelectAll);
    input.insert_text("-1");
    input.key_input(UiInputKey::Enter, true, false);
    frame(&mut f.app, &mut input);
    assert!(f.app.scene_parameter_draft.is_some());
    assert!(f.app.scene_ui.parameter_editing());
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        before
    );
    assert_eq!(f.app.project_controller.history_state_for_test(), history);
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = frame(&mut f.app, &mut input);
    assert!(
        cancelled
            .iter()
            .any(|a| a.source == field && a.kind == eui::UiActionKind::EditCancelled)
    );
    assert!(f.app.scene_parameter_draft.is_none());
    assert!(!f.app.scene_ui.parameter_editing());
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&controller]
            .kind,
        before.components[&controller].kind
    );
    assert_eq!(f.app.project_controller.history_state_for_test(), history);
}
