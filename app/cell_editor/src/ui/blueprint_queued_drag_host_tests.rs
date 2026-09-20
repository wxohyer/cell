//! A real writer is held behind a channel, not an arbitrary sleep.
use super::*;

#[test]
fn queued_drag_actual_host_keeps_busy_press_and_release_before_or_after_receipt() {
    for release_early in [false, true] {
        let (_tmp, mut app, _) = fixture();
        let a = create_node(&mut app, NodeTemplate::Add);
        let b = create_node(&mut app, NodeTemplate::Float);
        edit(
            &mut app,
            BlueprintEditKind::Move {
                node: b,
                position: Vec2::new(460., 220.),
            },
        );
        let context = app.project_controller.blueprint_edit_context().unwrap();
        let original = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(b)
            .unwrap()
            .position;
        let g = app.blueprint_views.canvas_geometry().unwrap();
        let start = g.origin + (original + Vec2::new(60., 14.)) * g.scale;
        let gate = app.project_controller.pause_writer_for_test();
        app.apply_blueprint_action(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Move {
                node: a,
                position: Vec2::new(80., 80.),
            },
        });
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(start);
        collector.primary_pressed();
        let output = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
        assert_eq!(
            output.cursor_icon,
            Some(eui::CursorIcon::Grabbing),
            "busy Down must capture instead of just select"
        );
        app.process_frame(output, SIZE);
        collector.pointer_moved(start + Vec2::new(64., 32.));
        input(&mut app, &mut collector);
        assert!(app.project_controller.has_pending_operation());
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(b)
                .unwrap()
                .position,
            original
        );
        if release_early {
            collector.primary_released();
            input(&mut app, &mut collector);
        }
        gate.send(()).unwrap();
        let outcome = app
            .project_controller
            .complete_pending_for_test(Default::default());
        assert!(outcome.error_code.is_none());
        app.apply_project_outcome(outcome);
        if !release_early {
            collector.primary_released();
        }
        input(&mut app, &mut collector);
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(
            snapshot.document_revision,
            context.document_revision + 2,
            "one transaction per released move"
        );
        assert!(
            (snapshot.document.node(b).unwrap().position
                - (original + Vec2::new(64., 32.) / g.scale))
                .length()
                < 0.001
        );
        assert_eq!(
            snapshot.document.node(a).unwrap().position,
            Vec2::new(80., 80.)
        );
        app.handle_blueprint_command("blueprint-undo");
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document.node(b).unwrap().position, original);
        assert_eq!(
            snapshot.document.node(a).unwrap().position,
            Vec2::new(80., 80.),
            "undo B must preserve A"
        );
    }
}
