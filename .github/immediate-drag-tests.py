from pathlib import Path

surface = Path('app/cell_editor/src/blueprint_surface.rs')
assert 'mod immediate_drag_tests;' not in surface.read_text()
surface.write_text(surface.read_text() + '\n#[cfg(test)]\n#[path = "blueprint_immediate_drag_tests.rs"]\nmod immediate_drag_tests;\n')

ui = Path('app/cell_editor/src/ui/blueprint_tests.rs')
assert 'fn immediate_drag_starts_from_body_and_value_across_frame_batches' not in ui.read_text()
ui.write_text(ui.read_text() + r'''

// Selection and drag must consume ordered input without requiring an idle frame.
#[test]
fn immediate_drag_starts_from_body_and_value_across_frame_batches() {
    for mode in 0..4 {
        for preselected in [false, true] {
            for pill in [false, true] {
                let (_temporary, mut app, _) = fixture();
                let other = create_node(&mut app, NodeTemplate::Add);
                let target = create_node(&mut app, NodeTemplate::Float);
                edit(&mut app, BlueprintEditKind::Move {
                    node: target, position: Vec2::new(420., 180.),
                });
                let outcome = app.project_controller.blueprint_select_node(
                    Some(if preselected { target } else { other }));
                settle(&mut app, Some(outcome));
                app.blueprint_views.fit_canvas(app.declarative.runtime_mut().scene_mut());
                let mut collector = UiInputCollector::default();
                input(&mut app, &mut collector);
                let geometry = app.blueprint_views.canvas_geometry().unwrap();
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                let node = snapshot.document.node(target).unwrap();
                let original = node.position;
                let revision = snapshot.document_revision;
                let start = if pill {
                    let rect = crate::blueprint_paint::BlueprintPaint::value_rect(
                        node, original, geometry.origin, geometry.scale).unwrap();
                    (rect.min + rect.max) * 0.5
                } else {
                    geometry.origin + (original + Vec2::new(60., 14.)) * geometry.scale
                };
                let end = start + Vec2::new(64., 32.);
                collector.pointer_moved(start);
                collector.primary_pressed();
                if mode == 0 || mode == 3 {
                    input(&mut app, &mut collector);
                    assert_eq!(app.project_controller.blueprint_selected_node(), Some(target));
                    assert!(app.blueprint_views.has_active_interaction(app.declarative.runtime().scene()),
                        "press must arm the drag immediately: mode={mode} selected={preselected} pill={pill}");
                }
                if mode == 3 {
                    for _ in 0..4 { input(&mut app, &mut collector); }
                }
                collector.pointer_moved(end);
                if mode != 2 {
                    input(&mut app, &mut collector);
                    assert!(app.blueprint_views.has_active_interaction(app.declarative.runtime().scene()),
                        "drag lost before release: mode={mode} selected={preselected} pill={pill}");
                    assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document_revision, revision);
                    assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document.node(target).unwrap().position, original);
                    assert!(!app.project_controller.has_pending_operation(), "Draft must not submit a transaction");
                }
                collector.primary_released();
                input(&mut app, &mut collector);
                let expected = original + (end - start) / geometry.scale;
                settle(&mut app, None);
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                assert_eq!(snapshot.document_revision, revision + 1, "exactly one move");
                assert!((snapshot.document.node(target).unwrap().position - expected).length() < 0.01,
                    "wrong final pose: mode={mode} selected={preselected} pill={pill}");
                assert_eq!(app.project_controller.blueprint_selected_node(), Some(target));
                assert!(app.blueprint_views.submitted_move_for_test().is_none());
                collector.primary_released();
                input(&mut app, &mut collector);
                settle(&mut app, None);
                assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document_revision, revision + 1);
                app.handle_blueprint_command("blueprint-undo");
                settle(&mut app, None);
                assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document.node(target).unwrap().position, original);
                eprintln!("DRAG_MATRIX_PASS mode={mode} selected={preselected} pill={pill}");
            }
        }
    }
}

#[test]
fn immediate_drag_survives_multiple_selection_changes_in_one_input_batch() {
    for batched in [true, false] {
        let (_temporary, mut app, _) = fixture();
        let other = create_node(&mut app, NodeTemplate::Add);
        let target = create_node(&mut app, NodeTemplate::Float);
        edit(&mut app, BlueprintEditKind::Move {
            node: target, position: Vec2::new(420., 180.),
        });
        app.blueprint_views.fit_canvas(app.declarative.runtime_mut().scene_mut());
        let mut collector = UiInputCollector::default();
        input(&mut app, &mut collector);
        let geometry = app.blueprint_views.canvas_geometry().unwrap();
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let original = snapshot.document.node(target).unwrap().position;
        let revision = snapshot.document_revision;
        let previous = geometry.origin
            + (snapshot.document.node(other).unwrap().position + Vec2::new(60., 14.)) * geometry.scale;
        let start = geometry.origin + (original + Vec2::new(60., 14.)) * geometry.scale;
        let end = start + Vec2::new(64., 32.);
        // A click followed by the next drag before the host drains frame actions.
        collector.pointer_moved(previous);
        collector.primary_pressed();
        collector.primary_released();
        if !batched { input(&mut app, &mut collector); }
        collector.pointer_moved(start);
        collector.primary_pressed();
        collector.pointer_moved(end);
        input(&mut app, &mut collector);
        assert_eq!(app.project_controller.blueprint_selected_node(), Some(target));
        assert!(app.blueprint_views.has_active_interaction(app.declarative.runtime().scene()),
            "earlier replacement selection must not cancel the current drag: batched={batched}");
        assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document_revision, revision);
        assert_eq!(app.project_controller.blueprint_snapshot().unwrap().document.node(target).unwrap().position, original);
        collector.primary_released();
        input(&mut app, &mut collector);
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, revision + 1);
        assert!((snapshot.document.node(target).unwrap().position - (original + (end-start)/geometry.scale)).length() < 0.01);
        eprintln!("BATCHED_SELECTION_PASS batched={batched}");
    }
}
''')

Path('app/cell_editor/src/blueprint_immediate_drag_tests.rs').write_text(r'''//! Click/drag arbitration uses the same input and single-command contract.
use super::*;
use cell_id::IdGeneratorExt;
use input::UiInputCollector;
const SIZE: Vec2 = Vec2::new(800., 600.);

fn fixture() -> (BlueprintViews, eui::UiRuntime, Arc<BlueprintEditor>, NodeId) {
    let mut document = BlueprintEditor::new();
    let node = document.add_node(editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let other = document.add_node(editor::NodeTemplate::Add, Vec2::new(400., 80.));
    document.connect(node, 0, other, 0).unwrap();
    let document = Arc::new(document);
    let views = BlueprintViews::new();
    views.sync(Some(document.clone()), Some(node), "fixture".into());
    views.set_edit_context(Some(BlueprintEditContext {
        project: cell_id::SystemIdGenerator.generate(), asset: cell_id::SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(1), document_revision: 1,
    }), false, false);
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(View::new(Kind::Canvas, views.state.clone())));
    runtime.update_with_input(SIZE, &Default::default());
    (views, runtime, document, node)
}
fn frame(runtime: &mut eui::UiRuntime, collector: &mut UiInputCollector) {
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
}
fn point(views: &BlueprintViews, document: &BlueprintEditor, node: NodeId) -> Vec2 {
    let geometry = views.canvas_geometry().unwrap();
    let node = document.node(node).unwrap();
    let r = BlueprintPaint::value_rect(node, node.position, geometry.origin, geometry.scale).unwrap();
    (r.min+r.max)*0.5
}

#[test]
fn value_press_click_and_double_click_keep_field_semantics() {
    let (views, mut runtime, document, node) = fixture();
    let start = point(&views, &document, node);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start); input.primary_pressed(); frame(&mut runtime, &mut input);
    let view = runtime.scene().root().as_any().downcast_ref::<View>().unwrap();
    assert!(matches!(view.gesture, Some(Gesture::Node { node: id, .. }) if id==node));
    assert!(view.field.is_none());
    input.pointer_moved(start+Vec2::new(1.,1.)); input.primary_released(); frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
    let widget = views.canvas_geometry().unwrap().widget;
    runtime.scene_mut().with_widget_mut_preserving_structure(widget, |w| {
        w.as_any_mut().downcast_mut::<View>().unwrap().last_value_click=Some((node,Instant::now(),start));
    });
    input.pointer_moved(start); input.primary_pressed(); frame(&mut runtime, &mut input);
    let view = runtime.scene().root().as_any().downcast_ref::<View>().unwrap();
    assert!(view.field.is_some_and(|f| f.node==node && f.field==Field::Value));
    assert!(view.gesture.is_none());
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn value_drag_is_not_remembered_as_a_double_click() {
    for include_move in [true, false] {
        let (views, mut runtime, document, node) = fixture();
        let start = point(&views, &document, node);
        let mut input = UiInputCollector::default();
        input.pointer_moved(start); input.primary_pressed(); frame(&mut runtime,&mut input);
        if include_move {
            input.pointer_moved(start+Vec2::new(40.,20.)); frame(&mut runtime,&mut input);
        } else {
            // End can carry a displacement even without intermediate Move events.
            runtime.scene_mut().update_with_event(SIZE, Default::default(), UiEventKind::Pointer(eui::PointerEvent {
                kind:eui::PointerEventKind::Up, button:eui::PointerButton::Primary,
                position:start+Vec2::new(40.,20.), pressed:false, modifiers:Default::default(),
            }));
        }
        let view=runtime.scene().root().as_any().downcast_ref::<View>().unwrap();
        assert!(view.last_value_click.is_none(), "a drag must not prime double-click field activation");
        if include_move { input.primary_released(); frame(&mut runtime,&mut input); }
        let edits=views.take_edit_actions();
        assert!(matches!(edits.as_slice(),[BlueprintEditAction {kind:BlueprintEditKind::Move{node:id,..},..}] if *id==node));
    }
}

#[test]
fn value_drag_cancellation_keeps_the_author_and_command_queue_unchanged() {
    for cancel in 0..5 {
        let (views, mut runtime, document, node) = fixture();
        let start=point(&views,&document,node);
        let context=views.state.borrow().context.unwrap();
        let mut input=UiInputCollector::default();
        input.pointer_moved(start); input.primary_pressed(); frame(&mut runtime,&mut input);
        input.pointer_moved(start+Vec2::new(40.,20.)); frame(&mut runtime,&mut input);
        assert!(views.take_edit_actions().is_empty());
        match cancel {
            0 => input.key_input(input::UiInputKey::Escape,true,false),
            1 => input.focus_lost(),
            2 => views.set_edit_context(Some(context),true,false),
            3 => { let mut c=context; c.document_revision+=1; views.set_edit_context(Some(c),false,false); },
            _ => views.set_selections(&[],None),
        }
        input.primary_released(); frame(&mut runtime,&mut input);
        assert!(views.take_edit_actions().is_empty(), "cancel route {cancel}");
        assert!(views.state.borrow().pending_move.is_none());
        assert_eq!(document.node(node).unwrap().position,Vec2::new(40.,40.));
    }
}
''')
print('Added immediate-drag regression tests only; production behavior is unchanged')
