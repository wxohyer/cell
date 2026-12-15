//! 有序按下/拖动仲裁：不等待额外帧，值区域也不存在拖动死区。
use super::*;
use blueprint_editor::BlueprintConnection;
use cell_id::IdGeneratorExt;
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(800., 600.);

fn fixture(
    selected: bool,
    zoom: f32,
) -> (BlueprintViews, eui::UiRuntime, Arc<BlueprintEditor>, NodeId) {
    fixture_with_template(selected, zoom, blueprint_editor::NodeTemplate::Float, false)
}

fn fixture_with_template(
    selected: bool,
    zoom: f32,
    template: blueprint_editor::NodeTemplate,
    with_comment: bool,
) -> (BlueprintViews, eui::UiRuntime, Arc<BlueprintEditor>, NodeId) {
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(template, Vec2::new(40., 40.));
    graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
    if with_comment {
        let id = blueprint_editor::organization::new_presentation_id();
        graph.presentation.comments.insert(id, blueprint_editor::CommentBox {
            id,
            title: "Uncached graph".into(),
            position: [400., 360.],
            size: [220., 120.],
            color: [0.2, 0.2, 0.2, 0.2],
            members: Vec::new(),
        });
    }
    let graph = Arc::new(graph);
    let views = BlueprintViews::new();
    views.sync(
        Some(graph.clone()),
        selected.then_some(node),
        "drag test".into(),
    );
    views.set_edit_context(
        Some(BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        }),
        false,
        false,
    );
    let mut canvas = View::new(Kind::Canvas, views.state.clone());
    canvas.camera.zoom = zoom;
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(canvas));
    runtime.update(SIZE);
    (views, runtime, graph, node)
}
fn frame(runtime: &mut eui::UiRuntime, input: &mut UiInputCollector) {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
}
fn view(runtime: &eui::UiRuntime) -> &View {
    runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap()
}
fn value_point(views: &BlueprintViews, graph: &BlueprintEditor, node: NodeId) -> Vec2 {
    let g = views.canvas_geometry().unwrap();
    let node = graph.node(node).unwrap();
    let r = BlueprintPaint::value_rect(node, node.position, g.origin, g.scale).unwrap();
    (r.min + r.max) * 0.5
}
fn click(runtime: &mut eui::UiRuntime, input: &mut UiInputCollector, point: Vec2) {
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    frame(runtime, input);
}
fn fresh_first_click(runtime: &mut eui::UiRuntime, node: NodeId, point: Vec2) {
    let id = view(runtime).id;
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<View>()
                .unwrap()
                .inline_editor.last_value_click = Some((node, Instant::now(), point));
        });
}

#[test]
fn immediate_press_drag_event_batch_matrix() {
    let mut failures = Vec::new();
    let mut cases = 0;
    for area in ["title", "body", "value"] {
        for selected in [false, true] {
            for zoom in [0.6, 1.] {
                for batch in 0..4 {
                    let (views, mut runtime, graph, node) = if area == "value" {
                        fixture(selected, zoom)
                    } else {
                        fixture_with_template(
                            selected,
                            zoom,
                            blueprint_editor::NodeTemplate::PrintString,
                            false,
                        )
                    };
                    let g = views.canvas_geometry().unwrap();
                    let original = graph.node(node).unwrap().position;
                    let point = match area {
                        "value" => value_point(&views, &graph, node),
                        "body" => g.origin + (original + Vec2::new(60., 38.)) * g.scale,
                        _ => g.origin + (original + Vec2::new(60., 14.)) * g.scale,
                    };
                    let delta = Vec2::new(64., 32.);
                    assert!(
                        point.y > g.bounds.min.y,
                        "{area} at zoom={zoom} must be inside the canvas"
                    );
                    let mut input = UiInputCollector::default();
                    input.pointer_moved(point);
                    input.primary_pressed();
                    if batch >= 2 {
                        frame(&mut runtime, &mut input);
                        assert_eq!(views.state.borrow().selection.selected, Some(node));
                    }
                    if batch == 3 {
                        for _ in 0..4 {
                            frame(&mut runtime, &mut input);
                        }
                    }
                    input.pointer_moved(point + delta);
                    if batch != 0 {
                        frame(&mut runtime, &mut input);
                    }
                    assert!(
                        views.take_edit_actions().is_empty(),
                        "updates must not commit"
                    );
                    input.primary_released();
                    frame(&mut runtime, &mut input);
                    let edits = views.take_edit_actions();
                    let expected = original + delta / g.scale;
                    let correct = matches!(edits.as_slice(), [BlueprintEditAction {
                        kind: BlueprintEditKind::Move { node: id, position }, ..
                    }] if *id == node && (*position - expected).length() < 0.01);
                    if !correct {
                        failures.push(format!(
                            "{area} selected={selected} zoom={zoom} batch={batch}"
                        ));
                    }
                    assert_eq!(
                        graph.node(node).unwrap().position,
                        original,
                        "draft cannot mutate author"
                    );
                    assert!(view(&runtime).interaction.gesture.is_none());
                    assert!(
                        view(&runtime).inline_editor.field.is_none(),
                        "drag must not activate value editor"
                    );
                    input.primary_released();
                    frame(&mut runtime, &mut input);
                    assert!(
                        views.take_edit_actions().is_empty(),
                        "duplicate release cannot commit"
                    );
                    cases += 1;
                }
            }
        }
    }
    println!("PRESS_DRAG_MATRIX cases={cases} failures={failures:?}");
    assert!(failures.is_empty(), "press-drag paths failed: {failures:?}");
}

#[test]
fn value_single_click_selects_without_command_or_editor() {
    let (views, mut runtime, graph, node) = fixture(false, 1.);
    let point = value_point(&views, &graph, node);
    click(&mut runtime, &mut UiInputCollector::default(), point);
    assert_eq!(views.state.borrow().selection.selected, Some(node));
    assert!(views.take_edit_actions().is_empty());
    assert!(view(&runtime).inline_editor.field.is_none());
    assert!(view(&runtime).interaction.gesture.is_none());
}

#[test]
fn quick_second_value_press_can_drag_instead_of_opening_editor() {
    let (views, mut runtime, graph, node) = fixture(false, 1.);
    let g = views.canvas_geometry().unwrap();
    let point = value_point(&views, &graph, node);
    let mut input = UiInputCollector::default();
    click(&mut runtime, &mut input, point);
    fresh_first_click(&mut runtime, node, point);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    assert!(
        view(&runtime).inline_editor.field.is_none(),
        "second Down must not preempt a potential drag"
    );
    assert!(view(&runtime).interaction.gesture.is_some());
    input.pointer_moved(point + Vec2::new(50., 20.));
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(
        matches!(views.take_edit_actions().as_slice(), [BlueprintEditAction {
        kind: BlueprintEditKind::Move { node: id, position }, ..
    }] if *id == node && (*position - graph.node(node).unwrap().position - Vec2::new(50.,20.) / g.scale).length() < 0.01)
    );
    assert!(view(&runtime).inline_editor.field.is_none());
    assert!(
        view(&runtime).inline_editor.last_value_click.is_none(),
        "drags cannot prime double-click"
    );
}

#[test]
fn double_value_release_opens_editor_without_a_timer_or_extra_frame() {
    let (views, mut runtime, graph, node) = fixture(false, 0.6);
    let point = value_point(&views, &graph, node);
    let mut input = UiInputCollector::default();
    click(&mut runtime, &mut input, point);
    fresh_first_click(&mut runtime, node, point);
    input.primary_pressed();
    input.primary_released();
    frame(&mut runtime, &mut input);
    let view = view(&runtime);
    assert!(view.inline_editor.field.is_some());
    assert_eq!(
        runtime.scene().focused_widget(),
        Some(view.inline_editor.field_input.id())
    );
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn value_drag_out_and_back_is_not_a_click_or_a_noop_command() {
    let (views, mut runtime, graph, node) = fixture(true, 1.);
    let point = value_point(&views, &graph, node);
    let mut input = UiInputCollector::default();
    click(&mut runtime, &mut input, point);
    fresh_first_click(&mut runtime, node, point);
    input.primary_pressed();
    input.pointer_moved(point + Vec2::new(50., 20.));
    frame(&mut runtime, &mut input);
    input.pointer_moved(point);
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(
        views.take_edit_actions().is_empty(),
        "same final position is not a modification"
    );
    assert!(view(&runtime).inline_editor.field.is_none());
    assert!(view(&runtime).inline_editor.last_value_click.is_none());
}

#[test]
fn value_drag_cancel_and_stale_lease_never_commit() {
    for invalidation in 0..4 {
        let (views, mut runtime, graph, node) = fixture(true, 1.);
        let point = value_point(&views, &graph, node);
        let context = views.state.borrow().author.context.unwrap();
        let mut input = UiInputCollector::default();
        input.pointer_moved(point);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        input.pointer_moved(point + Vec2::new(50., 20.));
        frame(&mut runtime, &mut input);
        assert!(view(&runtime).interaction.gesture.is_some());
        match invalidation {
            0 => {
                input.focus_lost();
                frame(&mut runtime, &mut input);
            }
            1 => views.set_edit_context(Some(context), true, false),
            2 => views.set_edit_context(
                Some(BlueprintEditContext {
                    document_revision: context.document_revision + 1,
                    ..context
                }),
                false,
                false,
            ),
            _ => views.set_selections(&[], None),
        }
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert!(views.take_edit_actions().is_empty());
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert!(view(&runtime).inline_editor.field.is_none());
        assert!(view(&runtime).interaction.gesture.is_none());
    }
}

#[test]
fn escape_cancels_captured_drag_before_release_in_same_input_batch() {
    for split_key_frame in [false, true] {
        let (views, mut runtime, graph, node) = fixture(true, 1.);
        let original = graph.node(node).unwrap().position;
        let point = value_point(&views, &graph, node);
        let mut input = UiInputCollector::default();
        input.pointer_moved(point);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        input.pointer_moved(point + Vec2::new(50., 20.));
        frame(&mut runtime, &mut input);
        assert!(
            view(&runtime)
                .widget_policy()
                .escape_cancels_pointer_capture
        );

        input.key_input(input::UiInputKey::Escape, true, false);
        input.key_input(input::UiInputKey::Escape, false, false);
        if !split_key_frame {
            input.primary_released();
        }
        let output = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
        assert!(output.ui_events.iter().any(|record| matches!(
            &record.event.kind,
            UiEventKind::Pointer(pointer) if pointer.kind == eui::PointerEventKind::Cancel
        )));
        if split_key_frame {
            input.primary_released();
            frame(&mut runtime, &mut input);
        }

        assert!(
            !view(&runtime)
                .widget_policy()
                .escape_cancels_pointer_capture
        );
        assert_eq!(
            view(&runtime).node_position(graph.node(node).unwrap()),
            original
        );
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn connected_input_drag_preserves_original_wire_until_one_replacement_is_submitted() {
    assert_wire_replacement_drag(PinDirection::Input);
}

#[test]
fn output_drag_to_connected_input_preserves_original_wire_until_one_replacement_is_submitted() {
    assert_wire_replacement_drag(PinDirection::Output);
}

fn assert_wire_replacement_drag(start_direction: PinDirection) {
    let (views, mut runtime, graph, original_source) = fixture(true, 1.);
    let mut graph = (*graph).clone();
    let target = graph.nodes[1].id;
    let replacement = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 250.));
    let branch = graph.add_node(
        blueprint_editor::NodeTemplate::Branch,
        Vec2::new(400., 300.),
    );
    graph.connect(original_source, 0, target, 0).unwrap();
    let original_wire = graph.connections[0];
    let graph = Arc::new(graph);
    views.sync(Some(graph.clone()), Some(target), "wire test".into());
    runtime.update(SIZE);
    view(&runtime).publish_geometry();
    let geometry = views.canvas_geometry().unwrap();
    let pin = |node, index| {
        view(&runtime).pin_position(
            graph.node(node).unwrap(),
            index,
            geometry.origin,
            geometry.scale,
        )
    };
    let occupied_pin_overlap = (0..=8)
        .map(|offset| pin(target, 0) - Vec2::new(offset as f32, 0.))
        .find(|&point| {
            view(&runtime).hit_pin(&graph, point, geometry.origin, geometry.scale)
                == Some((target, 0))
                && view(&runtime)
                    .hit_wire(&graph, point, geometry.origin, geometry.scale)
                    .is_some()
        })
        .expect("the occupied Pin must overlap the old wire");
    let (start_node, start, compatible_end, incompatible_pin) = match start_direction {
        PinDirection::Input => (target, occupied_pin_overlap, pin(replacement, 0), 2),
        PinDirection::Output => (replacement, pin(replacement, 0), occupied_pin_overlap, 1),
    };
    let end = [
        compatible_end,
        geometry.bounds.max - Vec2::new(20., 20.),
        pin(branch, incompatible_pin),
    ];
    assert!(
        view(&runtime)
            .wire_candidate(
                &graph,
                start_node,
                0,
                end[0],
                geometry.origin,
                geometry.scale
            )
            .unwrap()
            .compatible
    );
    assert!(
        !view(&runtime)
            .wire_candidate(
                &graph,
                start_node,
                0,
                end[2],
                geometry.origin,
                geometry.scale
            )
            .unwrap()
            .compatible
    );
    let mut input = UiInputCollector::default();

    for (case, destination) in end.into_iter().enumerate() {
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(destination);
        frame(&mut runtime, &mut input);
        assert!(
            matches!(view(&runtime).interaction.gesture, Some(Gesture::Wire { node, pin: 0, .. }) if node == start_node)
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(view(&runtime).wire_preview(&graph).is_none());
        assert_eq!(graph.connections, [original_wire]);
        if case == 0 {
            input.key_input(input::UiInputKey::Escape, true, false);
            input.key_input(input::UiInputKey::Escape, false, false);
        }
        input.primary_released();
        let output = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
        if case == 0 {
            assert!(output.ui_events.iter().any(|record| matches!(
                &record.event.kind,
                UiEventKind::Pointer(pointer) if pointer.kind == eui::PointerEventKind::Cancel
            )));
        }
        assert!(view(&runtime).interaction.gesture.is_none());
        if case == 1 && start_direction == PinDirection::Output {
            assert!(views.node_search_open());
            input.key_input(input::UiInputKey::Escape, true, false);
            input.key_input(input::UiInputKey::Escape, false, false);
            frame(&mut runtime, &mut input);
        }
        assert!(!views.node_search_open());
        assert!(views.take_edit_actions().is_empty(), "case {case}");
        assert_eq!(graph.connections, [original_wire]);
        assert!(views.state.borrow().pending.pending_wire.is_none());
        if case == 2 {
            assert_eq!(
                views.take_ui_feedback(),
                ["无法连接：请选择方向相反且类型兼容的引脚"]
            );
            assert!(views.operation_feedback().is_none());
        } else {
            assert!(views.take_ui_feedback().is_empty());
        }
    }

    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(end[0]);
    frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.connections, [original_wire]);
    input.primary_released();
    frame(&mut runtime, &mut input);

    assert!(matches!(
        views.take_edit_actions().as_slice(),
        [BlueprintEditAction {
            kind: BlueprintEditKind::Connect { from_node, from_pin, to_node, to_pin },
            ..
        }] if *from_node == replacement && *from_pin == graph.node(replacement).unwrap().pin_id(0).unwrap()
            && *to_node == target && *to_pin == graph.node(target).unwrap().pin_id(0).unwrap()
    ));
    assert_eq!(graph.connections, [original_wire]);
    let preview = view(&runtime).wire_preview(&graph);
    assert_eq!(
        presented_edges(&graph, preview).collect::<Vec<_>>(),
        [BlueprintConnection {
            from_node: replacement,
            ..original_wire
        }]
    );
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn dragging_an_existing_wire_in_either_direction_ends_without_an_edit() {
    let (views, mut runtime, graph, source) = fixture(true, 1.);
    let mut graph = (*graph).clone();
    let target = graph.nodes[1].id;
    let other = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 250.));
    graph.connect(source, 0, target, 0).unwrap();
    graph.connect(other, 0, target, 1).unwrap();
    let edges = graph.connections.clone();
    let graph = Arc::new(graph);
    views.sync(Some(graph.clone()), Some(target), "wire test".into());
    runtime.update(SIZE);
    view(&runtime).publish_geometry();
    let geometry = views.canvas_geometry().unwrap();
    let pin = |node| {
        let position = view(&runtime).pin_position(
            graph.node(node).unwrap(),
            0,
            geometry.origin,
            geometry.scale,
        );
        assert_eq!(
            view(&runtime).hit_pin(&graph, position, geometry.origin, geometry.scale),
            Some((node, 0))
        );
        position
    };
    let (output, input) = (pin(source), pin(target));
    let mut events = UiInputCollector::default();
    for (start, from, to) in [(source, output, input), (target, input, output)] {
        events.pointer_moved(from);
        events.primary_pressed();
        events.pointer_moved(to);
        frame(&mut runtime, &mut events);
        assert!(matches!(
            view(&runtime).interaction.gesture,
            Some(Gesture::Wire { node, pin: 0, .. }) if node == start
        ));
        assert!(views.take_edit_actions().is_empty());

        events.primary_released();
        frame(&mut runtime, &mut events);
        assert!(view(&runtime).interaction.gesture.is_none());
        assert!(view(&runtime).interaction.released_fusion.is_none());
        assert!(views.state.borrow().pending.pending_wire.is_none());
        assert!(views.take_edit_actions().is_empty());
        assert!(views.take_ui_feedback().is_empty());
        assert_eq!(
            presented_edges(&graph, view(&runtime).wire_preview(&graph)).collect::<Vec<_>>(),
            edges
        );
    }
}

#[test]
fn timeline_grab_rim_stays_below_pins_during_press_and_drag() {
    for with_comment in [false, true] {
        let (views, mut runtime, graph, node) = fixture_with_template(
            true,
            1.,
            blueprint_editor::NodeTemplate::Timeline,
            with_comment,
        );
        let timeline = graph.node(node).unwrap();
        let geometry = views.canvas_geometry().unwrap();
        let down = geometry.origin + (timeline.position + Vec2::new(82., 15.)) * geometry.scale;
        let mut input = UiInputCollector::default();
        input.pointer_moved(down);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        assert!(view(&runtime).vfx.has_node_grab());
        let mark = Color32::from_rgba_unmultiplied(230, 30, 165, 255);
        let rim = eui::ThemePalette::blend(mark, Color32::white(), 0.28).with_alpha(225);
        let id = view(&runtime).id;
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let canvas = w.as_any_mut().downcast_mut::<View>().unwrap();
                canvas.vfx.begin_node_grab(node, vec![node], mark);
                canvas.vfx.advance(0.2, eui::MotionTheme::default());
                canvas.dirty = true;
            });
        for drag in [false, true] {
            if drag {
                input.pointer_moved(down + Vec2::new(50., 30.));
                frame(&mut runtime, &mut input);
            }
            let g = views.canvas_geometry().unwrap();
            let position = view(&runtime).node_position(timeline);
            let colors = view(&runtime).colors();
            let mesh = runtime.render(SIZE);
            let vertices = || mesh.indices.iter().map(|i| &mesh.vertices[*i as usize]);
            let end_of_rim = vertices()
                .enumerate()
                .filter_map(|(i, v)| (v.mode == -2. && v.color == rim).then_some(i))
                .last()
                .expect("pressed outline stays visible");
            for index in 0..timeline.pin_count() {
                let pin = timeline.pin(index).unwrap();
                let center = BlueprintPaint::pin_screen_position(
                    timeline, position, index, g.origin, g.scale,
                )
                .unwrap();
                let first_pin_stroke = vertices()
                    .position(|v| {
                        v.mode == -2.
                            && v.color == colors.pin(pin.data_type)
                            && v.pos.distance(center) < 18. * g.scale
                    })
                    .unwrap_or_else(|| {
                        panic!("visible pin missing: {index}, comment={with_comment}, drag={drag}")
                    });
                assert!(
                    end_of_rim < first_pin_stroke,
                    "pin {index} painted under the grab rim (comment={with_comment}, drag={drag})"
                );
            }
        }
    }
}

#[test]
fn hovering_a_get_node_follows_the_pill_at_high_zoom() {
    let (views, mut runtime, graph, id) = fixture_with_template(
        false,
        1.892,
        blueprint_editor::NodeTemplate::GetVariable,
        false,
    );
    let g = views.canvas_geometry().unwrap();
    let rect = view(&runtime).node_rect(graph.node(id).unwrap(), g.origin, g.scale);
    let mut input = UiInputCollector::default();
    input.pointer_moved((rect.min + rect.max) * 0.5);
    frame(&mut runtime, &mut input);
    let color = view(&runtime).colors().palette.accent.with_alpha(220);
    let mesh = runtime.render(SIZE);
    let outline = mesh
        .vertices
        .iter()
        .find(|v| v.mode == -2. && v.color == color)
        .expect("Get hover stroke");
    assert!((outline.data[0] - rect.width() * 0.5).abs() < 0.001);
    assert!((outline.data[1] - rect.height() * 0.5).abs() < 0.001);
    assert_eq!(outline.data[2], outline.data[1], "full pill radius");
}

#[test]
fn constant_inline_editor_at_189_percent_stays_inside_card_and_escape_cancels() {
    let (views, mut runtime, graph, node) = fixture(false, 1.892);
    let point = value_point(&views, &graph, node);
    let mut input = UiInputCollector::default();
    click(&mut runtime, &mut input, point);
    fresh_first_click(&mut runtime, node, point);
    click(&mut runtime, &mut input, point);
    let canvas = view(&runtime);
    let geometry = views.canvas_geometry().unwrap();
    let card = canvas.node_rect(graph.node(node).unwrap(), geometry.origin, geometry.scale);
    let field = canvas.inline_editor.field_input.bounds();
    assert!(canvas.inline_editor.field.is_some());
    assert!(field.min.x > card.min.x && field.max.x < card.max.x);
    assert!(field.min.y > card.min.y && field.max.y < card.max.y);
    input.key_input(input::UiInputKey::Escape, true, false);
    input.key_input(input::UiInputKey::Escape, false, false);
    frame(&mut runtime, &mut input);
    assert!(view(&runtime).inline_editor.field.is_none());
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn boolean_card_body_drag_moves_without_toggling() {
    let (views, mut runtime, graph, node) =
        fixture_with_template(false, 1.892, blueprint_editor::NodeTemplate::Boolean, false);
    let g = views.canvas_geometry().unwrap();
    let original = graph.node(node).unwrap().position;
    let point = g.origin + (original + Vec2::new(12., 14.)) * g.scale;
    let mut input = UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    input.pointer_moved(point + Vec2::new(48., 20.));
    frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(matches!(
        views.take_edit_actions().as_slice(),
        [BlueprintEditAction { kind: BlueprintEditKind::Move { node: id, .. }, .. }] if *id == node
    ));
    assert_eq!(graph.node(node).unwrap().position, original);
}
