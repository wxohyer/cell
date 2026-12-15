//! Real Input -> number control -> Scene Draft -> Project Command lifecycle regressions.
use super::*;

fn number(app: &CellEditor, id: WidgetId) -> f64 {
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .value()
        })
        .unwrap()
}

fn lifecycle(actions: &[UiAction], id: WidgetId) -> Vec<UiActionKind> {
    actions
        .iter()
        .filter(|action| action.source == id)
        .filter_map(|action| {
            matches!(
                action.kind,
                UiActionKind::EditStarted
                    | UiActionKind::EditConfirmed
                    | UiActionKind::EditCancelled
            )
            .then_some(action.kind)
        })
        .collect()
}

fn drag_origin(app: &CellEditor, id: WidgetId) -> Vec2 {
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            Vec2::new(
                widget.bounds().max.x - 10.,
                widget.bounds().min.y + widget.bounds().height() * 0.25,
            )
        })
        .unwrap()
}

#[test]
fn enter_then_escape_in_one_batch_keeps_the_confirmed_transform() {
    for begin_in_previous_frame in [false, true] {
        let mut f = Fixture::new("TransformEnterEscape");
        let id = focus_transform(&mut f.app, "scene-position-x");
        let before = revision(&f.app);
        let history = f
            .app
            .project_controller
            .document_history_for_test()
            .undo_len;
        let release = f.app.project_controller.hold_scene_payload_for_test();
        let mut input = UiInputCollector::default();
        input.command(UiInputCommand::SelectAll);
        input.insert_text("25");
        if begin_in_previous_frame {
            let actions = present_scene_input(&mut f.app, &mut input);
            assert_eq!(lifecycle(&actions, id), vec![UiActionKind::EditStarted]);
            assert_eq!(revision(&f.app), before);
            assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
        }
        input.key_input(UiInputKey::Enter, true, false);
        input.key_input(UiInputKey::Escape, true, false);
        let actions = present_scene_input(&mut f.app, &mut input);
        let kinds = lifecycle(&actions, id);
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == UiActionKind::EditConfirmed)
                .count(),
            1
        );
        assert!(
            kinds
                .iter()
                .position(|kind| *kind == UiActionKind::EditConfirmed)
                .unwrap()
                < kinds
                    .iter()
                    .position(|kind| *kind == UiActionKind::EditCancelled)
                    .unwrap()
        );
        assert_eq!(
            actions
                .iter()
                .filter(|action| action.source == id && action.kind == UiActionKind::Submitted)
                .count(),
            1
        );
        assert!(f.app.project_controller.has_pending_author_operation());
        assert_eq!(
            f.app.scene_ui.submitted_transform().unwrap().1.translation,
            [25., 0., 0.]
        );
        assert_eq!(number(&f.app, id), 25.);
        assert_eq!(revision(&f.app), before);
        release.send(()).unwrap();
        settle(&mut f.app, None);
        assert_eq!(translation(&f.app, f.first), [25., 0., 0.]);
        assert_eq!(revision(&f.app), before + 1);
        assert_eq!(
            f.app
                .project_controller
                .document_history_for_test()
                .undo_len,
            history + 1
        );
        undo(&mut f.app);
        assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
    }
}

#[test]
fn pointer_up_then_down_in_one_batch_cannot_replace_the_pending_confirmation() {
    let mut f = Fixture::new("TransformUpDown");
    let id = f
        .app
        .scene_ui
        .transform_control_id("scene-position-x")
        .unwrap();
    let origin = drag_origin(&f.app, id);
    let before = revision(&f.app);
    let history = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    let release = f.app.project_controller.hold_scene_payload_for_test();
    let mut input = UiInputCollector::default();
    input.pointer_moved(origin);
    input.primary_pressed();
    assert_eq!(
        lifecycle(&present_scene_input(&mut f.app, &mut input), id),
        vec![UiActionKind::EditStarted]
    );
    for delta in [8., 16., 24.] {
        input.pointer_moved(origin + Vec2::new(0., -delta));
        let actions = present_scene_input(&mut f.app, &mut input);
        assert!(
            actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::ValueChanged)
        );
        assert_eq!(revision(&f.app), before);
        assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
        assert!(!f.app.project_controller.has_pending_author_operation());
    }
    let confirmed = number(&f.app, id);
    assert_ne!(confirmed, 1.);
    input.primary_released();
    input.pointer_moved(origin);
    input.primary_pressed();
    let actions = present_scene_input(&mut f.app, &mut input);
    assert_eq!(
        lifecycle(&actions, id),
        vec![UiActionKind::EditConfirmed, UiActionKind::EditStarted]
    );
    assert!(f.app.project_controller.has_pending_author_operation());
    assert_eq!(
        f.app.scene_ui.submitted_transform().unwrap().1.translation[0],
        confirmed
    );
    f.app
        .with_workbench_mut(|w| assert!(w.chrome().status_left.contains("上一段变换正在提交")));
    input.pointer_moved(origin + Vec2::new(0., -12.));
    input.primary_released();
    present_scene_input(&mut f.app, &mut input);
    assert_eq!(number(&f.app, id), confirmed);
    release.send(()).unwrap();
    settle(&mut f.app, None);
    assert_eq!(translation(&f.app, f.first), [confirmed, 0., 0.]);
    assert_eq!(revision(&f.app), before + 1);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        history + 1
    );
    // Once the receipt is read, an intentional new segment gets a fresh author baseline.
    type_transform(&mut f.app, "scene-position-x", 50.);
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before + 2);
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [confirmed, 0., 0.]);
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
}

#[test]
fn same_batch_text_segments_keep_the_first_write_and_allow_a_noop_before_a_write() {
    for first in [1., 25.] {
        let mut f = Fixture::new("TransformTextSegments");
        let id = focus_transform(&mut f.app, "scene-position-x");
        let before = revision(&f.app);
        let history = f
            .app
            .project_controller
            .document_history_for_test()
            .undo_len;
        let release = f.app.project_controller.hold_scene_payload_for_test();
        let mut input = UiInputCollector::default();
        for value in [first, 90.] {
            input.command(UiInputCommand::SelectAll);
            input.insert_text(&value.to_string());
            input.key_input(UiInputKey::Enter, true, false);
            input.key_input(UiInputKey::Enter, false, false);
        }
        input.key_input(UiInputKey::Escape, true, false);
        let actions = present_scene_input(&mut f.app, &mut input);
        assert_eq!(
            lifecycle(&actions, id)
                .iter()
                .filter(|kind| **kind == UiActionKind::EditConfirmed)
                .count(),
            // Re-entering the unchanged baseline does not start an author edit segment.
            if first == 1. { 1 } else { 2 }
        );
        let expected = if first == 1. { 90. } else { first };
        assert_eq!(number(&f.app, id), expected);
        assert_eq!(
            f.app.scene_ui.submitted_transform().unwrap().1.translation[0],
            expected
        );
        release.send(()).unwrap();
        settle(&mut f.app, None);
        assert_eq!(translation(&f.app, f.first), [expected, 0., 0.]);
        assert_eq!(revision(&f.app), before + 1);
        assert_eq!(
            f.app
                .project_controller
                .document_history_for_test()
                .undo_len,
            history + 1
        );
    }
}

#[test]
fn escape_or_window_blur_cancels_only_the_live_drag_and_held_move_cannot_restart_it() {
    for window_blur in [false, true] {
        let mut f = Fixture::new("TransformCancelLifecycle");
        let id = f
            .app
            .scene_ui
            .transform_control_id("scene-position-x")
            .unwrap();
        let origin = drag_origin(&f.app, id);
        let before = revision(&f.app);
        let mut input = UiInputCollector::default();
        input.pointer_moved(origin);
        input.primary_pressed();
        present_scene_input(&mut f.app, &mut input);
        input.pointer_moved(origin + Vec2::new(0., -20.));
        present_scene_input(&mut f.app, &mut input);
        assert_ne!(number(&f.app, id), 1.);
        if window_blur {
            input.focus_lost();
        } else {
            input.key_input(UiInputKey::Escape, true, false);
        }
        let actions = present_scene_input(&mut f.app, &mut input);
        assert!(lifecycle(&actions, id).contains(&UiActionKind::EditCancelled));
        assert!(!lifecycle(&actions, id).contains(&UiActionKind::EditConfirmed));
        if window_blur {
            input.focus_gained();
            present_scene_input(&mut f.app, &mut input);
        }
        input.pointer_moved(origin + Vec2::new(0., -40.));
        input.primary_released();
        let actions = present_scene_input(&mut f.app, &mut input);
        assert!(lifecycle(&actions, id).is_empty());
        assert!(!f.app.project_controller.has_pending_author_operation());
        assert_eq!(number(&f.app, id), 1.);
        assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
        assert_eq!(revision(&f.app), before);
    }
}

#[test]
fn ordinary_focus_navigation_confirms_one_number_without_enter_or_pointer_release() {
    let mut f = Fixture::new("TransformTabConfirm");
    let id = focus_transform(&mut f.app, "scene-position-x");
    let before = revision(&f.app);
    let mut input = UiInputCollector::default();
    input.command(UiInputCommand::SelectAll);
    input.insert_text("12.5");
    present_scene_input(&mut f.app, &mut input);
    assert_eq!(revision(&f.app), before);
    input.key_input(UiInputKey::Tab, true, false);
    let actions = present_scene_input(&mut f.app, &mut input);
    assert_eq!(lifecycle(&actions, id), vec![UiActionKind::EditConfirmed]);
    settle(&mut f.app, None);
    assert_eq!(translation(&f.app, f.first), [12.5, 0., 0.]);
    assert_eq!(revision(&f.app), before + 1);
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
}

#[test]
fn real_control_actions_captured_before_selection_change_cannot_acquire_the_new_entity() {
    let mut f = Fixture::new("TransformCapturedOwner");
    focus_transform(&mut f.app, "scene-position-x");
    let before = revision(&f.app);
    let mut input = UiInputCollector::default();
    input.command(UiInputCommand::SelectAll);
    input.insert_text("25");
    input.key_input(UiInputKey::Enter, true, false);
    let frame = f.app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    let selected = f.app.project_controller.select_scene_entity(f.second);
    assert!(selected.error_code.is_none());
    f.app.apply_project_outcome(selected);
    f.app.process_frame(frame, SIZE);
    settle(&mut f.app, None);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
    assert_eq!(translation(&f.app, f.second), [100., 0., 0.]);
    assert_eq!(revision(&f.app), before);
}

#[test]
fn scalar_or_duplicate_confirmation_without_begin_has_no_authority() {
    let mut f = Fixture::new("TransformNoLease");
    let before = revision(&f.app);
    let value = position(&f.app, 0, 25.);
    queue_frame(
        &mut f.app,
        &Default::default(),
        vec![
            value.clone(),
            transform_receipt(&value, UiActionKind::EditConfirmed),
        ],
    );
    settle(&mut f.app, None);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
    assert_eq!(revision(&f.app), before);
}
