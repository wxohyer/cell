//! Real input, one writer, group history and deletion share the formal author path.
use super::*;
fn select_group(app: &mut CellEditor, ids: [NodeId; 3], collector: &mut UiInputCollector) {
    let g = app.blueprint_views.canvas_geometry().unwrap();
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let a = graph.node(ids[0]).unwrap();
    let b = graph.node(ids[1]).unwrap();
    let start = g.origin + (a.position - Vec2::splat(10.)) * g.scale;
    let end = g.origin
        + Vec2::new(
            b.position.x + b.size.x + 10.,
            (a.position.y + a.size.y).max(b.position.y + b.size.y) + 10.,
        ) * g.scale;
    collector.pointer_moved(start);
    collector.primary_pressed();
    collector.pointer_moved(end);
    collector.primary_released();
    input(app, collector);
    assert_eq!(app.project_controller.blueprint_selected_nodes().len(), 2);
}
#[test]
fn group_drag_actual_host_is_atomic_through_busy_delivery_delete_and_undo() {
    for busy in [false, true] {
        for release_early in [false, true] {
            let (_tmp, mut app, _) = fixture();
            let baseline = nodes(&app);
            let a = create_node(&mut app, NodeTemplate::Float);
            let b = create_node(&mut app, NodeTemplate::Add);
            let c = create_node(&mut app, NodeTemplate::Add);
            edit(
                &mut app,
                BlueprintEditKind::Move {
                    node: a,
                    position: Vec2::new(400., 400.),
                },
            );
            edit(
                &mut app,
                BlueprintEditKind::Move {
                    node: b,
                    position: Vec2::new(720., 420.),
                },
            );
            edit(
                &mut app,
                BlueprintEditKind::Move {
                    node: c,
                    position: Vec2::new(1200., 800.),
                },
            );
            connect(&mut app, a, 0, b);
            connect(&mut app, a, 0, c);
            app.blueprint_views
                .fit_canvas(app.declarative.runtime_mut().scene_mut());
            app.blueprint_views
                .invalidate_changed_views(app.declarative.runtime_mut().scene_mut());
            settle(&mut app, None);
            let mut collector = UiInputCollector::default();
            select_group(&mut app, [a, b, c], &mut collector);
            let context = app.project_controller.blueprint_edit_context().unwrap();
            let graph = app
                .project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .clone();
            let g = app.blueprint_views.canvas_geometry().unwrap();
            let start =
                g.origin + (graph.node(a).unwrap().position + Vec2::new(60., 14.)) * g.scale;
            let delta = Vec2::new(48., 24.) / g.scale;
            let gate = busy.then(|| app.project_controller.pause_writer_for_test());
            if busy {
                app.apply_blueprint_action(BlueprintEditAction {
                    context,
                    kind: BlueprintEditKind::Move {
                        node: c,
                        position: Vec2::new(1220., 800.),
                    },
                });
            }
            collector.pointer_moved(start);
            collector.primary_pressed();
            let output = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
            assert_eq!(output.cursor_icon, Some(eui::CursorIcon::Grabbing));
            app.process_frame(output, SIZE);
            collector.pointer_moved(start + Vec2::new(48., 24.));
            input(&mut app, &mut collector);
            assert_eq!(app.project_controller.blueprint_selected_nodes().len(), 2);
            for id in [a, b] {
                assert_eq!(
                    app.project_controller
                        .blueprint_snapshot()
                        .unwrap()
                        .document
                        .node(id)
                        .unwrap()
                        .position,
                    graph.node(id).unwrap().position,
                    "held Draft modified authority"
                );
            }
            if release_early {
                collector.primary_released();
                input(&mut app, &mut collector);
            }
            if let Some(gate) = gate {
                gate.send(()).unwrap();
                let outcome = app
                    .project_controller
                    .complete_pending_for_test(Default::default());
                assert!(outcome.error_code.is_none());
                app.apply_project_outcome(outcome);
            }
            if !release_early {
                collector.primary_released();
            }
            input(&mut app, &mut collector);
            settle(&mut app, None);
            let snapshot = app.project_controller.blueprint_snapshot().unwrap();
            assert_eq!(
                snapshot.document_revision,
                context.document_revision + 1 + u64::from(busy),
                "group must be one transaction: busy={busy}, release_early={release_early}, author={:?}, original={context:?}, snapshot=({:?}, {}), receipt={:?}, status={}",
                app.project_controller
                    .automation_session()
                    .unwrap()
                    .author_cursor(),
                snapshot.edit_cursor,
                snapshot.document_revision,
                app.project_controller.blueprint_applied_receipt(),
                app.project_controller.blueprint_status()
            );
            for id in [a, b] {
                assert!(
                    (snapshot.document.node(id).unwrap().position
                        - (graph.node(id).unwrap().position + delta))
                        .length()
                        < 0.001
                );
            }
            let moved = snapshot.document.clone();
            app.handle_blueprint_command("blueprint-undo");
            settle(&mut app, None);
            for id in [a, b] {
                assert_eq!(
                    app.project_controller
                        .blueprint_snapshot()
                        .unwrap()
                        .document
                        .node(id)
                        .unwrap()
                        .position,
                    graph.node(id).unwrap().position,
                    "one Undo must restore the whole group"
                );
            }
            app.handle_blueprint_command("blueprint-redo");
            settle(&mut app, None);
            for id in [a, b] {
                assert_eq!(
                    app.project_controller
                        .blueprint_snapshot()
                        .unwrap()
                        .document
                        .node(id)
                        .unwrap()
                        .position,
                    moved.node(id).unwrap().position
                );
            }
            // Select by marquee again, then execute the actual focus-bound Delete menu route.
            select_group(&mut app, [a, b, c], &mut collector);
            let before = app
                .project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision;
            assert!(app.queue_basic_menu(CellEditorCommand::Delete));
            input(&mut app, &mut collector);
            settle(&mut app, None);
            let snapshot = app.project_controller.blueprint_snapshot().unwrap();
            assert_eq!(snapshot.document_revision, before + 1);
            assert_eq!(snapshot.document.nodes.len(), baseline.len() + 1);
            assert!(
                baseline
                    .iter()
                    .all(|id| snapshot.document.node(*id).is_some())
            );
            assert!(snapshot.document.node(c).is_some());
            assert!(snapshot.document.connections.is_empty());
            app.handle_blueprint_command("blueprint-undo");
            settle(&mut app, None);
            let snapshot = app.project_controller.blueprint_snapshot().unwrap();
            assert_eq!(snapshot.document.nodes.len(), baseline.len() + 3);
            assert_eq!(snapshot.document.connections.len(), 2);
            for id in [a, b, c] {
                assert_eq!(
                    snapshot.document.node(id).unwrap().position,
                    moved.node(id).unwrap().position
                );
            }
        }
    }
}
