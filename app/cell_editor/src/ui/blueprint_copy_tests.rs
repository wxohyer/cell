//! 通过工作台的实际输入、选择同步与项目会话验证副本的落点和事务边界。
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::ui::blueprint_tests::{fixture, settle};
use blueprint_editor::{NodeId, NodeTemplate};
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn create(app: &mut CellEditor, template: NodeTemplate, position: Vec2) -> NodeId {
    edit(app, BlueprintEditKind::Create { template, position });
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .last()
        .unwrap()
        .id
}

fn assert_same_nodes(
    actual: &blueprint_editor::BlueprintEditor,
    expected: &blueprint_editor::BlueprintEditor,
) {
    assert_eq!(actual.nodes.len(), expected.nodes.len());
    for node in &expected.nodes {
        let restored = actual.node(node.id).unwrap();
        assert_eq!(restored.position, node.position);
        assert_eq!(restored.template, node.template);
        assert_eq!(restored.pin_id(0), node.pin_id(0));
    }
}

fn dispatch(app: &mut CellEditor, collector: &mut UiInputCollector) {
    let mut input = input::InputManager::new().next_frame_with_delta(0.);
    *input.ui_mut() = collector.next_frame_with_delta(None, 0.);
    app.process_input(&input, SIZE);
    let frame = app.update(input.ui(), SIZE);
    app.process_frame(frame, SIZE);
}

#[test]
fn alt_drag_duplicate_copies_the_selection_and_internal_wires_in_one_undo() {
    let (_temporary, mut app, _) = fixture();
    let from = create(&mut app, NodeTemplate::Float, Vec2::new(300., 210.));
    let to = create(&mut app, NodeTemplate::Add, Vec2::new(600., 250.));
    let document = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let connect = BlueprintEditKind::Connect {
        from_node: from,
        from_pin: document.node(from).unwrap().pin_id(0).unwrap(),
        to_node: to,
        to_pin: document.node(to).unwrap().pin_id(0).unwrap(),
    };
    edit(&mut app, connect);
    for selection in [vec![from], vec![from, to]] {
        let outcome = app
            .project_controller
            .blueprint_select_nodes(selection.clone(), Some(from));
        settle(&mut app, Some(outcome));
        app.blueprint_views
            .fit_canvas(app.declarative.runtime_mut().scene_mut());
        let mut collector = UiInputCollector::default();
        dispatch(&mut app, &mut collector);
        let geometry = app.blueprint_views.canvas_geometry().unwrap();
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let before = snapshot.document_revision;
        let original = snapshot.document.clone();
        let start = geometry.origin
            + (original.node(from).unwrap().position + Vec2::new(60., 14.)) * geometry.scale;
        let delta = Vec2::new(32., 96.);
        collector.modifiers_input(input::UiModifiers {
            alt: true,
            ..Default::default()
        });
        collector.pointer_moved(start);
        collector.primary_pressed();
        collector.pointer_moved(start + delta);
        dispatch(&mut app, &mut collector);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision,
            before
        );
        collector.primary_released();
        dispatch(&mut app, &mut collector);
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, before + 1);
        let graph = &snapshot.document;
        assert_eq!(graph.nodes.len(), original.nodes.len() + selection.len());
        for &id in &selection {
            let source = original.node(id).unwrap();
            assert_eq!(graph.node(id).unwrap().position, source.position);
            let copy = graph.nodes[original.nodes.len()..]
                .iter()
                .find(|n| n.template == source.template)
                .unwrap();
            assert!((copy.position - source.position - delta / geometry.scale).length() < 0.01);
        }
        assert_eq!(
            graph.connections.len(),
            original.connections.len() + selection.len() - 1
        );
        if selection.len() == 2 {
            assert!(graph.connections.iter().any(|edge| {
                original.node(edge.from_node).is_none() && original.node(edge.to_node).is_none()
            }));
        }
        app.handle_blueprint_command("blueprint-undo");
        settle(&mut app, None);
        let restored = &app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document;
        assert_same_nodes(restored, &original);
        assert_eq!(restored.connections, original.connections);
    }
}

#[test]
fn paste_at_pointer_freezes_the_command_sample_and_survives_undo_redo_and_reopen() {
    use crate::command::ProjectSelection;
    use crate::ui::blueprint_tests::{app as new_app, open};

    let (temporary, mut app, asset) = fixture();
    let id = create(&mut app, NodeTemplate::Float, Vec2::new(340., 240.));
    let outcome = app.project_controller.blueprint_select_node(Some(id));
    settle(&mut app, Some(outcome));
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    let mut collector = UiInputCollector::default();
    dispatch(&mut app, &mut collector);
    let target = app.author_target().unwrap();
    let text = app.encode_author_fragment(&target).unwrap();
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let before = snapshot.document_revision;
    let original = snapshot.document.clone();
    let size = original.node(id).unwrap().size;
    let (point, anchor) = (1..5)
        .flat_map(|row| (1..5).map(move |col| (row, col)))
        .find_map(|(row, col)| {
            let point = geometry.bounds.min
                + Vec2::new(
                    geometry.bounds.width() * col as f32 / 5.,
                    geometry.bounds.height() * row as f32 / 5.,
                );
            let anchor = geometry.screen_to_document(point)?;
            original
                .nodes
                .iter()
                .all(|n| {
                    let delta = anchor - (n.position + n.size * 0.5);
                    let radius = (n.size + size) * 0.5 + Vec2::splat(30.);
                    delta.x.abs() > radius.x || delta.y.abs() > radius.y
                })
                .then_some((point, anchor))
        })
        .expect("fixture must have an unoccupied paste position");

    collector.pointer_moved(point);
    collector.clipboard_command(input::UiInputCommand::Paste, Some(text.clone()));
    collector.pointer_moved(point + Vec2::new(85., 66.));
    dispatch(&mut app, &mut collector);
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, before + 1);
    assert_eq!(snapshot.document.nodes.len(), original.nodes.len() + 1);
    let copy = snapshot.document.nodes.last().unwrap().clone();
    assert!((copy.position + copy.size * 0.5 - anchor).length() < 0.01);
    // Native menu accelerators deliver their clipboard result after the input frame.
    collector.pointer_moved(point);
    dispatch(&mut app, &mut collector);
    assert!(app.queue_basic_menu(CellEditorCommand::Paste));
    assert!(matches!(
        app.basic_edits.commands.last().unwrap().paste_destination,
        Some(PasteDestination::BlueprintPoint(p)) if (p - anchor).length() < 0.01
    ));
    assert!(app.process_basic_edits());
    let request = app.basic_edits.requests.pop().unwrap();
    app.basic_edits.complete(request.completion(Ok(Some(text))));
    collector.pointer_moved(point + Vec2::new(73., 90.));
    dispatch(&mut app, &mut collector);
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, before + 2);
    let second = snapshot.document.nodes.last().unwrap();
    let delta = second.position - copy.position;
    assert!(delta.x.abs() >= size.x || delta.y.abs() >= size.y);
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document.nodes.len(), original.nodes.len() + 1);
    assert!(snapshot.document.node(copy.id).is_some());
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_same_nodes(
        &app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document,
        &original,
    );
    app.handle_blueprint_command("blueprint-redo");
    settle(&mut app, None);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    drop(app);
    let mut reopened = new_app(&temporary);
    let outcome = reopened
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    let snapshot = reopened.project_controller.blueprint_snapshot().unwrap();
    let restored = snapshot.document.node(copy.id).unwrap();
    assert_eq!(restored.position, copy.position);
    assert_eq!(restored.pin_id(0), copy.pin_id(0));
}
