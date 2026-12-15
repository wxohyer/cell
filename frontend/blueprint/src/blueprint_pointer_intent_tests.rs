//! 测试 Busy 期间的按下、释放和选择，不依赖休眠或预先稳定的帧。
use super::*;
use cell_id::IdGeneratorExt;
use input::UiInputCollector;
const SIZE: Vec2 = Vec2::new(800., 600.);
fn fixture() -> (
    BlueprintViews,
    eui::UiRuntime,
    Arc<BlueprintEditor>,
    NodeId,
    NodeId,
    BlueprintEditContext,
) {
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let b = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
    graph.connect(a, 0, b, 0).unwrap();
    let graph = Arc::new(graph);
    let context = BlueprintEditContext {
        graph: crate::test_support::current_graph(&graph),
        project: cell_id::SystemIdGenerator.generate(),
        asset: cell_id::SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let views = BlueprintViews::new();
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(graph.clone(), context, Some(a), "fixture".into());
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(View::new(
        Kind::Canvas,
        views.state.clone(),
    )));
    runtime.update(SIZE);
    (views, runtime, graph, a, b, context)
}
fn frame(runtime: &mut eui::UiRuntime, input: &mut UiInputCollector) -> eui::UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
fn view(runtime: &eui::UiRuntime) -> &View {
    runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap()
}
fn point(runtime: &eui::UiRuntime, graph: &BlueprintEditor, node: NodeId) -> Vec2 {
    let v = view(runtime);
    let (o, s) = v.transform(graph);
    o + (v.node_position(graph.node(node).unwrap()) + Vec2::new(60., 14.)) * s
}
#[test]
fn busy_drag_regression_press_moves_immediately_and_release_is_not_lost() {
    let (views, mut runtime, graph, a, _, context) = fixture();
    let g = views.canvas_geometry().unwrap();
    let original = graph.node(a).unwrap().position;
    let start = point(&runtime, &graph, a);
    views.set_edit_context(Some(context), false, true);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    let output = frame(&mut runtime, &mut input);
    assert_eq!(
        output.cursor_icon,
        Some(eui::CursorIcon::Grabbing),
        "busy press was silently lost"
    );
    input.pointer_moved(start + Vec2::new(64., 32.));
    frame(&mut runtime, &mut input);
    assert_eq!(
        view(&runtime).node_position(graph.node(a).unwrap()),
        original + Vec2::new(64., 32.) / g.scale,
        "busy drag must follow the pointer before the previous transaction completes"
    );
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(
        views.take_edit_actions().is_empty(),
        "busy preview cannot write"
    );
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(runtime.scene_mut());
    let edits = views.take_edit_actions();
    assert!(
        matches!(edits.as_slice(),[BlueprintEditAction{context:c,kind:BlueprintEditKind::Move{node,position}}]
        if *c==context && *node==a && *position==original+Vec2::new(64.,32.)/g.scale)
    );
    assert_eq!(graph.node(a).unwrap().position, original);
    assert!(views.take_edit_actions().is_empty());
}
#[test]
fn marquee_regression_blank_primary_selects_instead_of_panning() {
    let (views, mut runtime, graph, a, _, _) = fixture();
    let g = views.canvas_geometry().unwrap();
    let n = graph.node(a).unwrap();
    let start = g.origin + (n.position - Vec2::splat(18.)) * g.scale;
    let end = g.origin + (n.position + n.size + Vec2::splat(12.)) * g.scale;
    let pan = view(&runtime).camera.pan;
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    input.pointer_moved(end);
    frame(&mut runtime, &mut input);
    assert_eq!(
        view(&runtime).camera.pan,
        pan,
        "blank primary drag panned instead of selecting"
    );
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert_eq!(views.state.borrow().selection.selected_nodes, vec![a]);
    assert_eq!(views.take_selection_actions().len(), 1);
    assert!(views.take_edit_actions().is_empty());
}
// GREEN_ONLY：以下回执和队列 API 属于修复，不属于基线复现。
fn deliver(
    views: &BlueprintViews,
    runtime: &mut eui::UiRuntime,
    graph: &Arc<BlueprintEditor>,
    before: BlueprintEditContext,
    moved: NodeId,
    position: Vec2,
) -> (Arc<BlueprintEditor>, BlueprintEditContext) {
    let mut g = (**graph).clone();
    g.node_mut(moved).unwrap().position = position;
    let g = Arc::new(g);
    let mut after = before;
    after.document_revision += 1;
    after.project_revision =
        cell_project::ProjectRevision::new(before.project_revision.value() + 1);
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before,
        after,
    }));
    views.set_edit_context(Some(after), false, false);
    let selected = views.state.borrow().selection.selected;
    views.sync_author_snapshot(g.clone(), after, selected, "applied".into());
    views.invalidate_changed_views(runtime.scene_mut());
    (g, after)
}
fn drag(
    views: &BlueprintViews,
    runtime: &mut eui::UiRuntime,
    graph: &BlueprintEditor,
    node: NodeId,
    release: bool,
) {
    let start = point(runtime, graph, node);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(start + Vec2::new(60., 30.));
    if release {
        input.primary_released();
    }
    frame(runtime, &mut input);
    assert_eq!(views.state.borrow().selection.selected, Some(node));
}
#[test]
fn local_receipt_revalidates_held_drag_without_requiring_another_down() {
    for same_node in [false, true] {
        let (views, mut runtime, graph, a, b, context) = fixture();
        let first = BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Move {
                node: a,
                position: Vec2::new(100., 70.),
            },
        };
        views.state.borrow_mut().pending.pending_move = Some(PendingMove {
            context,
            node: a,
            position: Vec2::new(100., 70.),
            accepted: true,
            others: Default::default(),
        });
        views.set_edit_context(Some(context), false, true);
        let target = if same_node { a } else { b };
        let start = point(&runtime, &graph, target);
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + Vec2::new(60., 30.));
        frame(&mut runtime, &mut input);
        let displayed = view(&runtime).node_position(graph.node(target).unwrap());
        assert!(views.take_edit_actions().is_empty());
        let (g, after) = deliver(
            &views,
            &mut runtime,
            &graph,
            context,
            a,
            Vec2::new(100., 70.),
        );
        assert!(matches!(view(&runtime).interaction.gesture,Some(Gesture::Node{context:c,..}) if c==after));
        assert_eq!(
            view(&runtime).node_position(g.node(target).unwrap()),
            displayed
        );
        // 作者交付期间保留运行时收集器与捕获流；另行以默认输入更新 UiScene 会先合成取消。
        input.primary_released();
        frame(&mut runtime, &mut input);
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        assert!(
            matches!(edits[0].kind,BlueprintEditKind::Move{node,position}if node==target&&position==displayed)
        );
        assert_eq!(edits[0].context, after);
        views.move_submission_result(&first, true); // 迟到的旧确认不能改写第二次手势的目标。
    }
}
#[test]
fn rapid_released_drags_are_fifo_and_same_node_uses_visible_predecessor_position() {
    let (views, mut runtime, mut graph, a, b, mut context) = fixture();
    views.set_edit_context(Some(context), false, true);
    drag(&views, &mut runtime, &graph, a, true);
    drag(&views, &mut runtime, &graph, b, true);
    drag(&views, &mut runtime, &graph, a, true);
    assert_eq!(view(&runtime).interaction.queued_drags.len(), 3);
    let target_final = view(&runtime).node_position(graph.node(a).unwrap());
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(runtime.scene_mut());
    for expected in [a, b, a] {
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1, "one writer per receipt");
        assert_eq!(edits[0].context, context);
        let BlueprintEditKind::Move { node, position } = edits[0].kind else {
            panic!()
        };
        assert_eq!(node, expected);
        views.move_submission_result(&edits[0], true);
        views.set_edit_context(Some(context), false, true);
        (graph, context) = deliver(&views, &mut runtime, &graph, context, node, position);
    }
    assert_eq!(graph.node(a).unwrap().position, target_final);
    assert!(view(&runtime).interaction.queued_drags.is_empty());
    assert!(views.take_edit_actions().is_empty());
}
#[test]
fn queued_drag_rejects_unexplained_revision_changed_target_failure_or_permission_loss() {
    for cause in 0..5 {
        let (views, mut runtime, graph, a, _, context) = fixture();
        views.set_edit_context(Some(context), false, true);
        drag(&views, &mut runtime, &graph, a, true);
        assert!(!view(&runtime).interaction.queued_drags.is_empty());
        match cause {
            0 => {
                let mut next = context;
                next.document_revision += 1;
                views.set_edit_context(Some(next), false, false);
                views.sync_author_snapshot(graph.clone(), next, Some(a), "external".into());
            }
            1 => {
                let mut changed = (*graph).clone();
                changed.node_mut(a).unwrap().title = "external title".into();
                let mut next = context;
                next.document_revision += 1;
                views.set_applied_receipt(Some(
                    crate::blueprint_actions::BlueprintAppliedReceipt {
                        before: context,
                        after: next,
                    },
                ));
                views.set_edit_context(Some(next), false, false);
                views.sync_author_snapshot(Arc::new(changed), next, Some(a), "changed".into());
            }
            2 => views.reject_submitted_move(),
            3 => views.set_edit_context(Some(context), true, false),
            _ => views.sync(None, None, "closed".into()),
        }
        views.invalidate_changed_views(runtime.scene_mut());
        assert!(view(&runtime).interaction.queued_drags.is_empty());
        assert!(views.take_edit_actions().is_empty());
    }
}
#[test]
fn marquee_modifiers_reverse_direction_and_cancel_are_view_local() {
    use winit::keyboard::ModifiersState;
    for intent in 0..3 {
        for reverse in [false, true] {
            let (views, mut runtime, graph, a, b, context) = fixture();
            views.set_selections(&[b], Some(b));
            views.set_edit_context(Some(context), true, true);
            let g = views.canvas_geometry().unwrap();
            let n = graph.node(a).unwrap();
            let mut start = g.origin + (n.position - Vec2::splat(18.)) * g.scale;
            let mut end = g.origin + (n.position + n.size + Vec2::splat(12.)) * g.scale;
            if reverse {
                std::mem::swap(&mut start, &mut end);
            }
            let mut input = UiInputCollector::default();
            input.modifiers_changed(match intent {
                1 => ModifiersState::SHIFT,
                2 => ModifiersState::CONTROL,
                _ => ModifiersState::empty(),
            });
            input.pointer_moved(start);
            input.primary_pressed();
            frame(&mut runtime, &mut input);
            input.pointer_moved(end);
            frame(&mut runtime, &mut input);
            assert_eq!(
                views.node_drag_cursor(runtime.scene()),
                Some(eui::CursorIcon::Crosshair)
            );
            // 预览不能改变选择权威或排队作者命令。
            assert_eq!(views.state.borrow().selection.selected_nodes, vec![b]);
            assert!(views.take_edit_actions().is_empty());
            input.primary_released();
            frame(&mut runtime, &mut input);
            let selected = views.state.borrow().selection.selected_nodes.clone();
            assert_eq!(selected.contains(&a), intent != 2);
            assert_eq!(selected.contains(&b), intent != 0);
            assert_eq!(views.node_drag_cursor(runtime.scene()), None);
        }
    }
    let (views, mut runtime, graph, a, _, _) = fixture();
    let g = views.canvas_geometry().unwrap();
    let mut input = UiInputCollector::default();
    input.pointer_moved(g.bounds.min + Vec2::splat(4.));
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    input.pointer_moved(g.bounds.max - Vec2::splat(4.));
    frame(&mut runtime, &mut input);
    assert!(
        view(&runtime).interaction.marquee.is_some(),
        "cancel must retire a real captured marquee"
    );
    input.focus_lost();
    frame(&mut runtime, &mut input);
    assert_eq!(views.state.borrow().selection.selected, Some(a));
    assert!(view(&runtime).interaction.marquee.is_none());
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(graph.nodes.len(), 2);
}

#[test]
fn marquee_ctrl_or_command_only_removes_selected_nodes() {
    use winit::keyboard::ModifiersState;
    for modifier in [ModifiersState::CONTROL, ModifiersState::SUPER] {
        let (views, mut runtime, graph, a, b, _) = fixture();
        let g = views.canvas_geometry().unwrap();
        let first = graph.node(a).unwrap();
        let second = graph.node(b).unwrap();
        let start = g.origin + (first.position - Vec2::splat(18.)) * g.scale;
        let end = g.origin + (second.position + second.size + Vec2::splat(18.)) * g.scale;
        let mut input = UiInputCollector::default();
        input.modifiers_changed(modifier);
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(end);
        frame(&mut runtime, &mut input);
        assert_eq!(views.state.borrow().selection.selected_nodes, vec![a]);

        input.primary_released();
        frame(&mut runtime, &mut input);
        assert_eq!(views.take_selection_actions(), vec![(vec![], None)]);
        assert!(views.take_edit_actions().is_empty());

        input.pointer_moved(point(&runtime, &graph, b));
        input.primary_pressed();
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert_eq!(views.state.borrow().selection.selected_nodes, vec![b]);
    }
}

#[test]
fn escape_cancels_captured_marquee_before_release() {
    use winit::keyboard::ModifiersState;
    for modifier in [
        ModifiersState::empty(),
        ModifiersState::SHIFT,
        ModifiersState::CONTROL,
        ModifiersState::SUPER,
    ] {
        for split_key_frame in [false, true] {
            let (views, mut runtime, graph, a, b, _) = fixture();
            let (mut selected, primary) = if modifier == ModifiersState::SHIFT {
                (vec![b], Some(b))
            } else {
                (vec![a, b], Some(a))
            };
            selected.sort_unstable();
            views.set_selections(&selected, primary);
            let g = views.canvas_geometry().unwrap();
            let node = graph.node(a).unwrap();
            let start = g.origin + (node.position - Vec2::splat(18.)) * g.scale;
            let end = g.origin + (node.position + node.size + Vec2::splat(12.)) * g.scale;
            let mut input = UiInputCollector::default();
            input.modifiers_changed(modifier);
            input.pointer_moved(start);
            input.primary_pressed();
            input.pointer_moved(end);
            frame(&mut runtime, &mut input);
            assert!(view(&runtime).interaction.marquee.is_some());

            input.key_input(input::UiInputKey::Escape, true, false);
            input.key_input(input::UiInputKey::Escape, false, false);
            if !split_key_frame {
                input.primary_released();
            }
            let output = frame(&mut runtime, &mut input);
            assert!(view(&runtime).interaction.marquee.is_none());
            assert!(output.ui_events.iter().any(|record| matches!(
                &record.event.kind,
                UiEventKind::Pointer(pointer) if pointer.kind == eui::PointerEventKind::Cancel
            )));
            if split_key_frame {
                input.primary_released();
                frame(&mut runtime, &mut input);
            }

            assert_eq!(views.state.borrow().selection.selected_nodes, selected);
            assert_eq!(views.state.borrow().selection.selected, primary);
            assert!(views.take_selection_actions().is_empty());
            assert!(views.take_actions().is_empty());
            assert!(views.take_edit_actions().is_empty());
        }
    }
}

#[test]
fn background_busy_starting_after_down_does_not_cancel_the_capture() {
    let (views, mut runtime, graph, a, _, context) = fixture();
    let start = point(&runtime, &graph, a);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    views.set_edit_context(Some(context), false, true);
    views.invalidate_changed_views(runtime.scene_mut());
    input.pointer_moved(start + Vec2::new(60., 30.));
    frame(&mut runtime, &mut input);
    assert_eq!(
        views.node_drag_cursor(runtime.scene()),
        Some(eui::CursorIcon::Grabbing)
    );
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(runtime.scene_mut());
    assert_eq!(views.take_edit_actions().len(), 1);
}

#[test]
fn escape_after_promotion_cancels_only_the_unaccepted_dispatch() {
    let (views, mut runtime, graph, a, _, context) = fixture();
    views.set_edit_context(Some(context), false, true);
    drag(&views, &mut runtime, &graph, a, true);
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(runtime.scene_mut());
    assert_eq!(views.state.borrow().edits.len(), 1);
    runtime.scene_mut().update_with_event(
        SIZE,
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Escape,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    assert!(views.take_edit_actions().is_empty());
    assert!(views.state.borrow().pending.pending_move.is_none());
    assert!(view(&runtime).interaction.queued_drags.is_empty());
    assert_eq!(
        view(&runtime).node_position(graph.node(a).unwrap()),
        graph.node(a).unwrap().position
    );
}

#[test]
fn queued_wire_hits_follow_both_displaced_endpoints() {
    let (views, mut runtime, graph, a, b, context) = fixture();
    views.set_edit_context(Some(context), false, true);
    drag(&views, &mut runtime, &graph, a, true);
    drag(&views, &mut runtime, &graph, b, true);
    let v = view(&runtime);
    let (origin, scale) = v.transform(&graph);
    let from = graph.node(a).unwrap();
    let to = graph.node(b).unwrap();
    let points = BlueprintPaint::wire_points(
        v.pin_position(from, 0, origin, scale),
        v.pin_position(to, 0, origin, scale),
    );
    let middle = points[points.len() / 2];
    assert_eq!(v.hit_wire(&graph, middle, origin, scale), Some((b, 0)));
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn directional_marquee_and_forced_start_inside_a_node() {
    use winit::keyboard::ModifiersState;
    for (from_inside, reverse) in [(false, false), (false, true), (true, true)] {
        let (views, mut runtime, graph, a, _, _) = fixture();
        let g = views.canvas_geometry().unwrap();
        let rect = view(&runtime).node_rect(graph.node(a).unwrap(), g.origin, g.scale);
        let mut first = rect.min - Vec2::splat(12.);
        let mut last = Vec2::new((rect.min.x + rect.max.x) * 0.5, rect.max.y + 12.);
        if from_inside {
            last = (rect.min + rect.max) * 0.5;
        }
        if reverse {
            std::mem::swap(&mut first, &mut last);
        }
        let mut input = UiInputCollector::default();
        if from_inside {
            input.modifiers_changed(ModifiersState::SHIFT | ModifiersState::SUPER);
        }
        input.pointer_moved(first);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        assert!(view(&runtime).interaction.marquee.is_some());
        input.pointer_moved(last);
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert_eq!(
            views.state.borrow().selection.selected_nodes.contains(&a),
            reverse
        );
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn captured_drag_tracks_the_pointer_while_the_camera_scrolls_and_stops_on_escape() {
    for kind in 0..3 {
        let (views, mut runtime, graph, a, _, _) = fixture();
        let g = views.canvas_geometry().unwrap();
        let v = view(&runtime);
        let down = match kind {
            0 => point(&runtime, &graph, a),
            1 => v.pin_position(graph.node(a).unwrap(), 0, g.origin, g.scale),
            _ => g.bounds.min + Vec2::splat(12.),
        };
        let edge = Vec2::new(g.bounds.max.x - 4., 300.);
        let mut input = UiInputCollector::default();
        input.pointer_moved(down);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        input.pointer_moved(edge);
        frame(&mut runtime, &mut input);
        for _ in 0..4 {
            views.tick_pan_inertia(runtime.scene_mut(), 1. / 60.);
            frame(&mut runtime, &mut input);
        }
        let v = view(&runtime);
        assert!(v.camera.pan.x < -10., "kind {kind}");
        match kind {
            0 => assert!(point(&runtime, &graph, a).distance(edge) < 0.1),
            1 => assert!(
                matches!(v.interaction.gesture,Some(Gesture::Wire{pointer,..}) if pointer==edge)
            ),
            _ => assert!(v.interaction.marquee.as_ref().unwrap().rect().min.x < down.x),
        }
        assert!(views.take_edit_actions().is_empty());
        input.key_input(input::UiInputKey::Escape, true, false);
        input.key_input(input::UiInputKey::Escape, false, false);
        input.primary_released();
        frame(&mut runtime, &mut input);
        let pan = view(&runtime).camera.pan;
        views.tick_pan_inertia(runtime.scene_mut(), 1. / 30.);
        assert_eq!(view(&runtime).camera.pan, pan);
        assert!(views.take_edit_actions().is_empty());
    }
}
