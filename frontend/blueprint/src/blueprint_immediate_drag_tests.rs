//! 点击与拖动仲裁遵守同一输入和单次命令合同。
use super::*;
use cell_id::IdGeneratorExt;
use input::UiInputCollector;
const SIZE: Vec2 = Vec2::new(800., 600.);

fn fixture() -> (BlueprintViews, eui::UiRuntime, Arc<BlueprintEditor>, NodeId) {
    let mut document = BlueprintEditor::new();
    let node = document.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let other = document.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
    document.connect(node, 0, other, 0).unwrap();
    let document = Arc::new(document);
    let views = BlueprintViews::new();
    views.sync(Some(document.clone()), Some(node), "fixture".into());
    views.set_edit_context(
        Some(BlueprintEditContext {
            graph: crate::test_support::current_graph(&document),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        }),
        false,
        false,
    );
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(View::new(
        Kind::Canvas,
        views.state.clone(),
    )));
    runtime.update_with_input(SIZE, &Default::default());
    (views, runtime, document, node)
}
fn frame(runtime: &mut eui::UiRuntime, collector: &mut UiInputCollector) {
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
}
fn point(views: &BlueprintViews, document: &BlueprintEditor, node: NodeId) -> Vec2 {
    let geometry = views.canvas_geometry().unwrap();
    let node = document.node(node).unwrap();
    let r =
        BlueprintPaint::value_rect(node, node.position, geometry.origin, geometry.scale).unwrap();
    (r.min + r.max) * 0.5
}

#[test]
fn value_press_click_and_double_click_keep_field_semantics() {
    let (views, mut runtime, document, node) = fixture();
    let start = point(&views, &document, node);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    let view = runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap();
    assert!(matches!(view.interaction.gesture, Some(Gesture::Node { node: id, .. }) if id==node));
    assert!(view.inline_editor.field.is_none());
    input.pointer_moved(start + Vec2::new(1., 1.));
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
    let widget = views.canvas_geometry().unwrap().widget;
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(widget, |w| {
            w.as_any_mut()
                .downcast_mut::<View>()
                .unwrap()
                .inline_editor.last_value_click = Some((node, Instant::now(), start));
        });
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    let view = runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap();
    assert!(matches!(view.interaction.gesture, Some(Gesture::Node { node: id, .. }) if id==node));
    assert!(view.inline_editor.field.is_none());
    input.primary_released();
    frame(&mut runtime, &mut input);
    let view = runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap();
    assert!(
        view.inline_editor.field
            .is_some_and(|f| f.node == node && f.field == Field::Value)
    );
    assert!(view.interaction.gesture.is_none());
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn value_drag_is_not_remembered_as_a_double_click() {
    for include_move in [true, false] {
        let (views, mut runtime, document, node) = fixture();
        let start = point(&views, &document, node);
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        if include_move {
            input.pointer_moved(start + Vec2::new(40., 20.));
            frame(&mut runtime, &mut input);
        } else {
            // 即使没有中间 Move 事件，End 也可以携带位移。
            runtime.scene_mut().update(
                SIZE,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: start + Vec2::new(40., 20.),
                        pressed: false,
                        released: true,
                    }),
                    ..Default::default()
                },
            );
        }
        let view = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap();
        assert!(
            view.inline_editor.last_value_click.is_none(),
            "a drag must not prime double-click field activation"
        );
        if include_move {
            input.primary_released();
            frame(&mut runtime, &mut input);
        }
        let edits = views.take_edit_actions();
        assert!(
            matches!(edits.as_slice(),[BlueprintEditAction {kind:BlueprintEditKind::Move{node:id,..},..}] if *id==node)
        );
    }
}

#[test]
fn value_drag_cancellation_keeps_the_author_and_command_queue_unchanged() {
    for cancel in 0..5 {
        let (views, mut runtime, document, node) = fixture();
        let start = point(&views, &document, node);
        let context = views.state.borrow().author.context.unwrap();
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        input.pointer_moved(start + Vec2::new(40., 20.));
        frame(&mut runtime, &mut input);
        assert!(views.take_edit_actions().is_empty());
        match cancel {
            0 => input.key_input(input::UiInputKey::Escape, true, false),
            1 => input.focus_lost(),
            2 => views.set_edit_context(Some(context), true, false),
            3 => {
                let mut c = context;
                c.document_revision += 1;
                views.set_edit_context(Some(c), false, false);
            }
            _ => views.set_selections(&[], None),
        }
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert!(
            views.take_edit_actions().is_empty(),
            "cancel route {cancel}"
        );
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert_eq!(document.node(node).unwrap().position, Vec2::new(40., 40.));
    }
}

#[test]
fn value_drag_at_small_zoom_does_not_turn_into_wire_drag() {
    for zoom in [0.1, 0.5, 1.] {
        let (views, mut runtime, document, node) = fixture();
        assert!(views.navigate_canvas(runtime.scene_mut(), SIZE * 0.5, Vec2::ZERO, zoom, false));
        let mut input = UiInputCollector::default();
        frame(&mut runtime, &mut input);
        let geometry = views.canvas_geometry().unwrap();
        let start = point(&views, &document, node);
        input.pointer_moved(start);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        let view = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap();
        assert!(
            matches!(view.interaction.gesture, Some(Gesture::Node { node: id, .. }) if id == node),
            "value region must retain node-drag priority over expanded pin hit targets: zoom={zoom}"
        );
        let end = start + Vec2::new(30., 20.);
        input.pointer_moved(end);
        input.primary_released();
        frame(&mut runtime, &mut input);
        let edits = views.take_edit_actions();
        assert!(
            matches!(edits.as_slice(), [BlueprintEditAction { kind: BlueprintEditKind::Move { node: id, position }, .. }]
            if *id == node && (*position - (document.node(node).unwrap().position + (end-start)/geometry.scale)).length() < 0.01)
        );
    }
}
