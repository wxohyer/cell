//! 框选集合是冻结的原子编辑目标，不只是绘制装饰。
use super::*;
use cell_id::IdGeneratorExt;
use input::UiInputCollector;
const SIZE: Vec2 = Vec2::new(1200., 800.);
fn fixture() -> (
    BlueprintViews,
    eui::UiRuntime,
    Arc<BlueprintEditor>,
    [NodeId; 3],
    BlueprintEditContext,
) {
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let b = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(320., 50.));
    let c = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(780., 500.));
    graph.connect(a, 0, b, 0).unwrap();
    graph.connect(a, 0, c, 0).unwrap();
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
    views.sync_author_snapshot(graph.clone(), context, None, "group".into());
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(View::new(
        Kind::Canvas,
        views.state.clone(),
    )));
    runtime.update(SIZE);
    (views, runtime, graph, [a, b, c], context)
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
fn marquee_pair(
    views: &BlueprintViews,
    runtime: &mut eui::UiRuntime,
    graph: &BlueprintEditor,
    ids: [NodeId; 3],
) {
    let g = views.canvas_geometry().unwrap();
    let a = graph.node(ids[0]).unwrap();
    let b = graph.node(ids[1]).unwrap();
    let start = g.origin + (a.position - Vec2::splat(12.)) * g.scale;
    let end = g.origin
        + Vec2::new(
            b.position.x + b.size.x + 12.,
            (a.position.y + a.size.y).max(b.position.y + b.size.y) + 12.,
        ) * g.scale;
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(end);
    input.primary_released();
    frame(runtime, &mut input);
    assert_eq!(
        views
            .state
            .borrow()
            .selection.selected_nodes
            .iter()
            .copied()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([ids[0], ids[1]])
    );
}
fn check_pose(runtime: &eui::UiRuntime, graph: &BlueprintEditor, ids: [NodeId; 3], delta: Vec2) {
    let v = view(runtime);
    let (o, s) = v.transform(graph);
    for (index, id) in ids.iter().enumerate() {
        let node = graph.node(*id).unwrap();
        let expected = node.position + if index < 2 { delta } else { Vec2::ZERO };
        assert!(
            (v.node_position(node) - expected).length() < 0.001,
            "group member did not follow"
        );
        assert!((v.node_rect(node, o, s).min - (o + expected * s)).length() < 0.001);
        assert!(
            (v.pin_position(node, 0, o, s)
                - BlueprintPaint::pin_screen_position(node, expected, 0, o, s).unwrap())
            .length()
                < 0.001
        );
    }
}
#[test]
fn marquee_pair_moves_every_member_without_collapsing_selection() {
    let (views, mut runtime, graph, ids, _) = fixture();
    marquee_pair(&views, &mut runtime, &graph, ids);
    let g = views.canvas_geometry().unwrap();
    let start = point(&runtime, &graph, ids[0]);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    assert_eq!(
        frame(&mut runtime, &mut input).cursor_icon,
        Some(eui::CursorIcon::Grabbing)
    );
    assert_eq!(
        views.state.borrow().selection.selected_nodes.len(),
        2,
        "member Down collapsed marquee selection"
    );
    input.pointer_moved(start + Vec2::new(60., 30.));
    frame(&mut runtime, &mut input);
    check_pose(&runtime, &graph, ids, Vec2::new(60., 30.) / g.scale);
    assert!(
        views.take_edit_actions().is_empty(),
        "Draft must not write author data"
    );
    assert_eq!(graph.node(ids[0]).unwrap().position, Vec2::new(40., 40.));
}
// GREEN_ONLY：以下原子动作断言依赖新增操作。
fn deliver(
    views: &BlueprintViews,
    runtime: &mut eui::UiRuntime,
    graph: &Arc<BlueprintEditor>,
    action: &BlueprintEditAction,
) -> (Arc<BlueprintEditor>, BlueprintEditContext) {
    let mut next = (**graph).clone();
    let BlueprintEditKind::MoveMany { positions } = &action.kind else {
        panic!("expected one group move")
    };
    for &(id, p) in positions {
        next.node_mut(id).unwrap().position = p;
    }
    let mut after = action.context;
    after.document_revision += 1;
    after.project_revision = cell_project::ProjectRevision::new(after.project_revision.value() + 1);
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: action.context,
        after,
    }));
    views.set_edit_context(Some(after), false, false);
    let selected = views.state.borrow().selection.selected;
    let next = Arc::new(next);
    views.sync_author_snapshot(next.clone(), after, selected, "applied".into());
    views.invalidate_changed_views(runtime.scene_mut());
    (next, after)
}
#[test]
fn group_release_is_one_action_and_all_pending_positions_survive_selection_change() {
    for anchor in [0, 1] {
        let (views, mut runtime, graph, ids, context) = fixture();
        marquee_pair(&views, &mut runtime, &graph, ids);
        let g = views.canvas_geometry().unwrap();
        let start = point(&runtime, &graph, ids[anchor]);
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + Vec2::new(60., 30.));
        input.primary_released();
        frame(&mut runtime, &mut input);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(&actions[0].kind,BlueprintEditKind::MoveMany{positions} if positions.len()==2)
        );
        views.move_submission_result(&actions[0], true);
        views.set_edit_context(Some(context), false, true);
        views.set_selections(&[ids[2]], Some(ids[2]));
        for _ in 0..3 {
            frame(&mut runtime, &mut input);
            check_pose(&runtime, &graph, ids, Vec2::new(60., 30.) / g.scale);
        }
        let (new, _) = deliver(&views, &mut runtime, &graph, &actions[0]);
        assert!(views.state.borrow().pending.pending_move.is_none());
        check_pose(&runtime, &new, ids, Vec2::ZERO);
        assert_eq!(views.state.borrow().selection.selected, Some(ids[2]));
        assert!(views.take_edit_actions().is_empty());
    }
}
#[test]
fn busy_group_drags_queue_as_atomic_sets_and_keep_relative_offsets() {
    let (views, mut runtime, mut graph, ids, context) = fixture();
    marquee_pair(&views, &mut runtime, &graph, ids);
    views.set_edit_context(Some(context), false, true);
    let mut input = UiInputCollector::default();
    for anchor in [0, 1, 0] {
        let start = point(&runtime, &graph, ids[anchor]);
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + Vec2::new(48., 24.));
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert_eq!(views.state.borrow().selection.selected_nodes.len(), 2);
        assert!(views.take_edit_actions().is_empty());
    }
    assert_eq!(view(&runtime).interaction.queued_drags.len(), 3);
    let final_a = view(&runtime).node_position(graph.node(ids[0]).unwrap());
    let final_b = view(&runtime).node_position(graph.node(ids[1]).unwrap());
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(runtime.scene_mut());
    for _ in 0..3 {
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        views.move_submission_result(&actions[0], true);
        views.set_edit_context(Some(actions[0].context), false, true);
        (graph, _) = deliver(&views, &mut runtime, &graph, &actions[0]);
    }
    assert!((graph.node(ids[0]).unwrap().position - final_a).length() < 0.001);
    assert!((graph.node(ids[1]).unwrap().position - final_b).length() < 0.001);
    assert!(view(&runtime).interaction.queued_drags.is_empty());
}
#[test]
fn changed_group_member_rejects_whole_waiting_group() {
    let (views, mut runtime, graph, ids, context) = fixture();
    marquee_pair(&views, &mut runtime, &graph, ids);
    views.set_edit_context(Some(context), false, true);
    let start = point(&runtime, &graph, ids[0]);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(start + Vec2::new(40., 20.));
    input.primary_released();
    frame(&mut runtime, &mut input);
    let mut changed = (*graph).clone();
    changed.node_mut(ids[1]).unwrap().title = "changed elsewhere".into();
    let mut after = context;
    after.document_revision += 1;
    views.set_applied_receipt(Some(crate::blueprint_actions::BlueprintAppliedReceipt {
        before: context,
        after,
    }));
    views.set_edit_context(Some(after), false, false);
    views.sync_author_snapshot(Arc::new(changed), after, Some(ids[0]), "changed".into());
    views.invalidate_changed_views(runtime.scene_mut());
    assert!(view(&runtime).interaction.queued_drags.is_empty());
    assert!(views.take_edit_actions().is_empty());
    assert!(views.state.borrow().status.contains("取消"));
}
#[test]
fn group_noop_and_cancel_do_not_write() {
    for cancel in [false, true] {
        let (views, mut runtime, graph, ids, _) = fixture();
        marquee_pair(&views, &mut runtime, &graph, ids);
        let start = point(&runtime, &graph, ids[0]);
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + Vec2::new(40., 20.));
        frame(&mut runtime, &mut input);
        if cancel {
            input.focus_lost();
        } else {
            input.pointer_moved(start);
            input.primary_released();
        }
        frame(&mut runtime, &mut input);
        assert!(views.take_edit_actions().is_empty());
        assert!(views.state.borrow().pending.pending_move.is_none());
    }
}
