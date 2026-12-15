//! Exercise receipt-before-input ordering in the real CellEditor, not a settled fixture only.
use super::*;

#[test]
fn autosaved_blueprint_move_undo_survives_subsequent_publication() {
    fn idle_publication(app: &mut CellEditor) {
        let before = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .project_revision;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            if app
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|s| s.project_revision != before)
                && !app.project_controller.has_pending_publication()
                && !app.project_controller.has_pending_operation()
            {
                settle(app, None);
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "idle publication timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    for create_extra_node in [true, false] {
        let (_tmp, mut app, _) = session_fixture();
        let node = if create_extra_node {
            create_node(&mut app, NodeTemplate::Float)
        } else {
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .nodes[0]
                .id
        };
        idle_publication(&mut app);
        let original = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position;
        let moved = original + Vec2::new(64., 32.);
        edit(
            &mut app,
            BlueprintEditKind::Move {
                node,
                position: moved,
            },
        );
        idle_publication(&mut app);
        app.handle_blueprint_command("blueprint-undo");
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let source = app.project_controller.automation_session().unwrap();
        let read_context = cell_storage::OperationContext::default();
        let read_request = cell_project::ProjectAuthorDocumentRequest {
            project: snapshot.project,
            asset: snapshot.asset,
            expected_project_revision: snapshot.project_revision,
            max_bytes: 16 * 1024 * 1024,
        };
        let author = pollster::block_on(crate::run_input::read_with_backoff(&read_context, || {
            source.read_author_document(read_request.clone(), read_context.clone())
        }))
        .unwrap();
        let (_, actual) = blueprint_editor::BlueprintProjectAdapter::new()
            .decode_graph(&author.document.bytes, Some(snapshot.graph))
            .unwrap();
        assert_eq!(
            actual.node(node).unwrap().position,
            original,
            "authority must undo the move"
        );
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
        assert!(app.project_controller.can_redo());
        idle_publication(&mut app);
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
        assert!(
            app.project_controller.can_redo(),
            "publication must retain redo"
        );
        app.handle_blueprint_command("blueprint-redo");
        settle(&mut app, None);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .position,
            moved
        );
    }
}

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
