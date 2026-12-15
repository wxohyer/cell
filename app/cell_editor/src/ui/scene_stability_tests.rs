//! These tests deliberately keep completion receipts pending across presentation frames.
use super::*;

fn input_id(app: &CellEditor, name: &str) -> eui::WidgetId {
    app.scene_ui.transform_control_id(name).unwrap()
}

fn field(app: &CellEditor, name: &str) -> (f64, bool, bool) {
    app.declarative
        .runtime()
        .scene()
        .with_widget(input_id(app, name), |w| {
            let input = w.as_any().downcast_ref::<eui::InputNumber>().unwrap();
            (input.value(), input.is_enabled(), input.is_read_only())
        })
        .unwrap()
}

fn focus_position(app: &mut CellEditor) -> eui::WidgetId {
    let id = input_id(app, "scene-position-x");
    app.declarative.runtime_mut().scene_mut().request_focus(id);
    queue_frame(app, &eui::UiInputFrame::default(), Vec::new());
    assert_eq!(app.declarative.runtime().scene().focused_widget(), Some(id));
    id
}

#[test]
fn payload_batches_do_not_toggle_transform_or_create_controls() {
    let mut f = Fixture::new("StableResidencyControls");
    let focus = focus_position(&mut f.app);
    for _ in 0..3 {
        let release = f.app.project_controller.hold_scene_payload_for_test();
        for _ in 0..4 {
            f.app.refresh_scene_ui();
            assert_eq!(field(&f.app, "scene-position-x"), (1., true, false));
            assert!(button_enabled(&f.app, "scene-create-button"));
            assert_eq!(
                f.app.declarative.runtime().scene().focused_widget(),
                Some(focus)
            );
        }
        release.send(()).unwrap();
        settle(&mut f.app, None);
        assert_eq!(field(&f.app, "scene-position-x"), (1., true, false));
    }
}

#[test]
fn submitted_number_and_viewport_do_not_revert_while_payload_drains() {
    let mut f = Fixture::new("StableInspectorSubmission");
    let focus = focus_position(&mut f.app);
    let before = revision(&f.app);
    let release = f.app.project_controller.hold_scene_payload_for_test();
    f.app.refresh_scene_ui();
    type_transform(&mut f.app, "scene-position-x", 25.);
    for _ in 0..4 {
        f.app.refresh_scene_ui();
        assert_eq!(field(&f.app, "scene-position-x"), (25., true, true));
        assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
        assert_eq!(revision(&f.app), before);
        assert_eq!(
            f.app.declarative.runtime().scene().focused_widget(),
            Some(focus)
        );
        assert_eq!(
            f.app
                .editor_documents
                .scene_visual_transform()
                .unwrap()
                .translation,
            [25., 0., 0.]
        );
    }
    release.send(()).unwrap();
    settle(&mut f.app, None);
    assert_eq!(translation(&f.app, f.first), [25., 0., 0.]);
    assert_eq!(field(&f.app, "scene-position-x"), (25., true, false));
    assert_eq!(revision(&f.app), before + 1);
    assert_eq!(
        f.app.declarative.runtime().scene().focused_widget(),
        Some(focus)
    );
    assert!(f.app.scene_ui.submitted_transform().is_none());
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
}

#[test]
fn ordinary_submission_keeps_number_through_apply_and_snapshot_read() {
    let mut f = Fixture::new("StableOrdinarySubmission");
    let focus = focus_position(&mut f.app);
    let before = revision(&f.app);
    let history_before = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    type_transform(&mut f.app, "scene-position-x", 25.);
    // A warm Session scalar command may be accepted synchronously. The
    // presentation contract holds across both immediate and queued acceptance.
    for _ in 0..4 {
        f.app.refresh_scene_ui();
        assert_eq!(
            field(&f.app, "scene-position-x"),
            (25., true, f.app.scene_ui.submitted_transform().is_some())
        );
        assert_eq!(
            f.app.declarative.runtime().scene().focused_widget(),
            Some(focus)
        );
    }
    settle(&mut f.app, None);
    assert_eq!(field(&f.app, "scene-position-x"), (25., true, false));
    assert_eq!(translation(&f.app, f.first), [25., 0., 0.]);
    assert_eq!(revision(&f.app), before + 1);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        history_before + 1
    );
    assert_eq!(
        f.app.declarative.runtime().scene().focused_widget(),
        Some(focus)
    );
    assert!(f.app.scene_ui.submitted_transform().is_none());
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
}

#[test]
fn retiring_the_inspector_after_confirmation_still_consumes_applied_and_its_read() {
    let mut f = Fixture::new("InspectorLateApplied");
    let before = revision(&f.app);
    let history = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    // Keep the actual writer pending through view retirement, including when a
    // warm Session would otherwise finish within the confirmation frame.
    let release = f.app.project_controller.pause_writer_for_test();
    type_transform(&mut f.app, "scene-position-x", 25.);
    assert!(f.app.project_controller.has_pending_author_operation());
    f.app.inspector_owner = InspectorOwner::ProjectBrowser;
    f.app.scene_ui.cancel_author_drafts(&mut f.app.declarative);
    f.app.refresh_scene_ui();
    assert_eq!(
        f.app.scene_ui.submitted_transform().unwrap().1.translation,
        [25., 0., 0.]
    );
    // The write has been dispatched. Retiring the view does not drop its task/result.
    assert_eq!(revision(&f.app), before);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        history
    );
    release.send(()).unwrap();
    let applied = f
        .app
        .project_controller
        .complete_pending_for_test(Default::default());
    assert!(applied.error_code.is_none(), "{applied:?}");
    f.app.apply_project_outcome(applied);
    if f.app.project_controller.has_pending_author_operation() {
        assert!(f.app.scene_ui.submitted_transform().is_some());
    }
    settle(&mut f.app, None);
    f.app.inspector_owner = InspectorOwner::Editor;
    f.app.refresh_scene_ui();
    assert_eq!(translation(&f.app, f.first), [25., 0., 0.]);
    assert_eq!(translation(&f.app, f.second), [100., 0., 0.]);
    assert_eq!(revision(&f.app), before + 1);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        history + 1
    );
    assert!(f.app.scene_ui.submitted_transform().is_none());
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
}

#[test]
fn selection_change_rejects_queued_edit_without_retargeting() {
    let mut f = Fixture::new("QueuedSelectionChanged");
    let before = revision(&f.app);
    let release = f.app.project_controller.hold_scene_payload_for_test();
    let queued = f
        .app
        .project_controller
        .scene_set_translation([25., 0., 0.]);
    assert!(queued.error_code.is_none());
    let selected = f.app.project_controller.select_scene_entity(f.second);
    assert!(selected.error_code.is_none());
    f.app.apply_project_outcome(selected);
    release.send(()).unwrap();
    let result = f
        .app
        .project_controller
        .complete_pending_for_test(Default::default());
    assert_eq!(
        result.error_code,
        Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                cell_project::ProjectSessionErrorCode::RevisionConflict
            )
        )
    );
    assert!(result.discard_submitted_edit);
    f.app.apply_project_outcome(result);
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
    assert_eq!(translation(&f.app, f.second), [100., 0., 0.]);
}

#[test]
fn second_edit_cannot_replace_the_queued_confirmed_request() {
    let mut f = Fixture::new("SingleQueuedSceneEdit");
    let before = revision(&f.app);
    let release = f.app.project_controller.hold_scene_payload_for_test();
    let first = f
        .app
        .project_controller
        .scene_set_translation([25., 0., 0.]);
    assert!(first.error_code.is_none());
    let second = f
        .app
        .project_controller
        .scene_set_translation([90., 0., 0.]);
    assert_eq!(
        second.error_code,
        Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                cell_project::ProjectSessionErrorCode::Busy
            )
        )
    );
    release.send(()).unwrap();
    settle(&mut f.app, None);
    assert_eq!(translation(&f.app, f.first), [25., 0., 0.]);
    assert_eq!(revision(&f.app), before + 1);
}

#[test]
fn unchanged_transform_does_not_dispatch_or_drop_focus() {
    let mut f = Fixture::new("InspectorNoop");
    let focus = focus_position(&mut f.app);
    let before = revision(&f.app);
    type_transform(&mut f.app, "scene-position-x", 1.);
    assert!(!f.app.project_controller.has_pending_operation());
    assert_eq!(revision(&f.app), before);
    assert_eq!(field(&f.app, "scene-position-x"), (1., true, false));
    assert_eq!(
        f.app.declarative.runtime().scene().focused_widget(),
        Some(focus)
    );
}

#[test]
fn invalid_transform_is_rejected_without_a_submitted_ghost() {
    let mut f = Fixture::new("InspectorInvalidTransform");
    let before = revision(&f.app);
    type_transform(&mut f.app, "scene-scale-x", 0.);
    assert!(!f.app.project_controller.has_pending_operation());
    assert!(f.app.scene_ui.submitted_transform().is_none());
    assert_eq!(revision(&f.app), before);
    assert_eq!(field(&f.app, "scene-scale-x"), (1., true, false));
}
