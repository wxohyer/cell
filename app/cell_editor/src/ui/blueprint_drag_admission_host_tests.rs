//! Exercise receipt-before-input ordering in the real CellEditor, not a settled fixture only.
use super::*;

#[test]
fn drag_admission_host_receipt_before_input_preserves_next_drag_and_single_commit() {
    let (_tmp, mut app, _) = fixture();
    let other = create_node(&mut app, NodeTemplate::Add);
    let node = create_node(&mut app, NodeTemplate::Float);
    edit(
        &mut app,
        BlueprintEditKind::Move {
            node,
            position: Vec2::new(420., 180.),
        },
    );
    let g = app.blueprint_views.canvas_geometry().unwrap();
    let original = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap()
        .position;
    let start = g.origin + (original + Vec2::new(60., 14.)) * g.scale;
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Move {
            node: other,
            position: Vec2::new(80., 80.),
        },
    });
    let outcome = app
        .project_controller
        .complete_pending_for_test(Default::default());
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document_revision;
    // Crucially, do not call settle/render between delivery and the next press.
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(start);
    collector.primary_pressed();
    collector.pointer_moved(start + Vec2::new(64., 32.));
    input(&mut app, &mut collector);
    assert!(
        app.blueprint_views
            .has_active_interaction(app.declarative.runtime().scene()),
        "host receipt-before-input lost the new drag"
    );
    collector.primary_released();
    input(&mut app, &mut collector);
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, before + 1);
    let expected = original + Vec2::new(64., 32.) / g.scale;
    assert!((snapshot.document.node(node).unwrap().position - expected).length() < 0.001);
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position,
        original
    );
}

// CURSOR_TESTS
#[test]
fn drag_admission_host_cursor_is_immediate_and_clears_without_a_pointer_move() {
    let (_tmp, mut app, _) = fixture();
    let node = create_node(&mut app, NodeTemplate::Float);
    let g = app.blueprint_views.canvas_geometry().unwrap();
    let position = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap()
        .position;
    let start = g.origin + (position + Vec2::new(60., 14.)) * g.scale;
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(start);
    collector.primary_pressed();
    let output = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    assert_eq!(output.cursor_icon, Some(eui::CursorIcon::Grabbing));
    app.process_frame(output, SIZE);
    let output = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    assert_eq!(output.cursor_icon, Some(eui::CursorIcon::Grabbing));
    app.process_frame(output, SIZE);
    collector.focus_lost();
    let output = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    assert_eq!(output.cursor_icon, Some(eui::CursorIcon::Default));
    app.process_frame(output, SIZE);
    assert!(app.blueprint_views.take_edit_actions().is_empty());
}
