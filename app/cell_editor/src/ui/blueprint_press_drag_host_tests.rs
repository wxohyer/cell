//! Full application route, including selection synchronization, transaction and Undo.
use super::*;

#[test]
fn immediate_press_drag_full_host_event_matrix_commits_once() {
    let mut failures = Vec::new();
    let mut cases = 0;
    for area in ["title", "value"] {
        for selected in [false, true] {
            for batch in 0..4 {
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
                let outcome = app
                    .project_controller
                    .blueprint_select_node(Some(if selected { node } else { other }));
                settle(&mut app, Some(outcome));
                app.blueprint_views
                    .fit_canvas(app.declarative.runtime_mut().scene_mut());
                let mut collector = UiInputCollector::default();
                input(&mut app, &mut collector);
                let geometry = app.blueprint_views.canvas_geometry().unwrap();
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                let n = snapshot.document.node(node).unwrap();
                let original = n.position;
                let before = snapshot.document_revision;
                let point = if area == "value" {
                    let rect = crate::blueprint_paint::BlueprintPaint::value_rect(
                        n,
                        original,
                        geometry.origin,
                        geometry.scale,
                    )
                    .unwrap();
                    (rect.min + rect.max) * 0.5
                } else {
                    geometry.origin + (original + Vec2::new(60., 14.)) * geometry.scale
                };
                let delta = Vec2::new(64., 32.);
                collector.pointer_moved(point);
                collector.primary_pressed();
                if batch >= 2 {
                    input(&mut app, &mut collector);
                }
                if batch == 3 {
                    for _ in 0..4 {
                        input(&mut app, &mut collector);
                    }
                }
                collector.pointer_moved(point + delta);
                if batch != 0 {
                    input(&mut app, &mut collector);
                }
                assert_eq!(
                    app.project_controller
                        .blueprint_snapshot()
                        .unwrap()
                        .document_revision,
                    before
                );
                collector.primary_released();
                input(&mut app, &mut collector);
                settle(&mut app, None);
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                let actual = snapshot.document.node(node).unwrap().position;
                let expected = original + delta / geometry.scale;
                let correct =
                    (actual - expected).length() < 0.01 && snapshot.document_revision == before + 1;
                if !correct {
                    failures.push(format!("{area} selected={selected} batch={batch} revision={} actual={actual:?} expected={expected:?}",snapshot.document_revision-before));
                }
                assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
                assert!(app.blueprint_views.submitted_move_for_test().is_none());
                if correct {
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
                cases += 1;
            }
        }
    }
    println!("PRESS_DRAG_HOST_MATRIX cases={cases} failures={failures:?}");
    assert!(
        failures.is_empty(),
        "full-host press-drag paths failed: {failures:?}"
    );
}
