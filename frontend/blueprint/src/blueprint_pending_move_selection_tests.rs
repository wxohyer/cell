//! 已接受移动的展示独立于临时选择变化。
use super::*;
use cell_id::IdGeneratorExt;
use eui::PointerEventKind;

const SIZE: Vec2 = Vec2::new(800., 600.);
const ROUTES: [&str; 8] = [
    "canvas",
    "hierarchy-pointer",
    "hierarchy-keyboard",
    "sync",
    "selections",
    "focus",
    "toggle",
    "clear",
];

fn fixture() -> (
    BlueprintViews,
    eui::UiScene,
    Arc<BlueprintEditor>,
    NodeId,
    NodeId,
) {
    let mut graph = BlueprintEditor::new();
    let first = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let second = graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
    graph.connect(first, 0, second, 0).unwrap();
    let graph = Arc::new(graph);
    let views = BlueprintViews::new();
    views.sync(Some(graph.clone()), Some(first), "fixture".into());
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
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(SIZE, Default::default());
    (views, scene, graph, first, second)
}

fn pointer(scene: &mut eui::UiScene, point: Vec2, kind: PointerEventKind) {
    scene.update_with_event(
        SIZE,
        Default::default(),
        UiEventKind::Pointer(eui::PointerEvent {
            kind,
            button: eui::PointerButton::Primary,
            position: point,
            pressed: !matches!(kind, PointerEventKind::Up | PointerEventKind::Cancel),
            modifiers: Default::default(),
        }),
    );
}

fn release_move(
    views: &BlueprintViews,
    scene: &mut eui::UiScene,
    graph: &BlueprintEditor,
    node: NodeId,
) -> BlueprintEditAction {
    let geometry = views.canvas_geometry().unwrap();
    let start = geometry.origin
        + (graph.node(node).unwrap().position + Vec2::new(30., 14.)) * geometry.scale;
    pointer(scene, start, PointerEventKind::Down);
    pointer(scene, start + Vec2::new(60., 30.), PointerEventKind::Move);
    assert!(views.take_edit_actions().is_empty());
    pointer(scene, start + Vec2::new(60., 30.), PointerEventKind::Up);
    let state = views.state.borrow();
    assert_eq!(state.edits.len(), 1);
    assert!(!state.pending.pending_move.as_ref().unwrap().accepted);
    state.edits[0].clone()
}

fn accept(views: &BlueprintViews, action: &BlueprintEditAction) {
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].kind, action.kind);
    views.move_submission_result(action, true);
    views.set_edit_context(Some(action.context), false, true);
}

fn select_other(
    route: &str,
    views: &BlueprintViews,
    scene: &mut eui::UiScene,
    graph: &BlueprintEditor,
    other: NodeId,
) {
    match route {
        "canvas" => {
            let view = scene.root().as_any().downcast_ref::<View>().unwrap();
            let (origin, scale) = view.transform(graph);
            let point =
                origin + (graph.node(other).unwrap().position + Vec2::new(60., 14.)) * scale;
            pointer(scene, point, PointerEventKind::Down);
            pointer(scene, point, PointerEventKind::Up);
        }
        "hierarchy-pointer" | "hierarchy-keyboard" => {
            let mut hierarchy = eui::UiScene::new(View::new(Kind::Hierarchy, views.state.clone()));
            hierarchy.update(SIZE, Default::default());
            if route == "hierarchy-pointer" {
                pointer(&mut hierarchy, Vec2::new(60., 78.), PointerEventKind::Down);
                pointer(&mut hierarchy, Vec2::new(60., 78.), PointerEventKind::Up);
            } else {
                hierarchy.request_focus(hierarchy.root().id());
                hierarchy.update_with_event(
                    SIZE,
                    Default::default(),
                    UiEventKind::Key(eui::UiKeyEvent {
                        key: eui::UiKey::ArrowDown,
                        repeat_count: 1,
                        modifiers: Default::default(),
                    }),
                );
            }
        }
        "sync" => {
            let document = views.state.borrow().author.document.clone();
            views.sync(document, Some(other), "selection".into());
        }
        "selections" => views.set_selections(&[other], Some(other)),
        "focus" => assert!(views.focus_node(scene, other)),
        "toggle" => views
            .state
            .borrow_mut()
            .select_target(Some(other), editor_input::SelectionIntent::Toggle),
        "clear" => views
            .state
            .borrow_mut()
            .select_target(None, editor_input::SelectionIntent::Replace),
        _ => unreachable!(),
    }
    assert_eq!(
        views.state.borrow().selection.selected,
        if route == "clear" { None } else { Some(other) },
        "selection route {route}"
    );
}

fn assert_pose(
    scene: &eui::UiScene,
    graph: &BlueprintEditor,
    first: NodeId,
    second: NodeId,
    position: Vec2,
) {
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let (origin, scale) = view.transform(graph);
    let node = graph.node(first).unwrap();
    assert_eq!(
        view.node_position(node),
        position,
        "accepted move must not show its old author position"
    );
    assert_eq!(
        view.node_rect(node, origin, scale).min,
        origin + position * scale
    );
    assert_eq!(
        view.pin_position(node, 0, origin, scale),
        BlueprintPaint::pin_screen_position(node, position, 0, origin, scale).unwrap()
    );
    let other = graph.node(second).unwrap();
    assert_eq!(view.node_position(other), other.position);
    assert_eq!(
        view.pin_position(other, 0, origin, scale),
        BlueprintPaint::pin_screen_position(other, other.position, 0, origin, scale).unwrap()
    );
}

#[test]
fn accepted_move_survives_all_selection_routes() {
    for route in ROUTES {
        let (views, mut scene, graph, first, second) = fixture();
        let original = graph.node(first).unwrap().position;
        let action = release_move(&views, &mut scene, &graph, first);
        let BlueprintEditKind::Move { position, .. } = action.kind else {
            panic!()
        };
        accept(&views, &action);
        select_other(route, &views, &mut scene, &graph, second);
        assert!(
            views
                .state
                .borrow()
                .pending
                .pending_move
                .as_ref()
                .is_some_and(|p| p.accepted),
            "accepted move lost after {route} selection"
        );
        let selected = views.state.borrow().selection.selected;
        let selected_nodes = views.state.borrow().selection.selected_nodes.clone();
        // 延迟旧作者快照并重放真实 Host 顺序；重绘或相机变化不能把新选择解释成回退。
        for _ in 0..4 {
            views.set_edit_context(Some(action.context), false, true);
            views.sync_author_snapshot(graph.clone(), action.context, selected, "pending".into());
            views.set_selections(&selected_nodes, selected);
            views.invalidate_changed_views(&mut scene);
            scene.update(SIZE, Default::default());
            assert_pose(&scene, &graph, first, second, position);
            assert_eq!(graph.node(first).unwrap().position, original);
            assert!(views.take_edit_actions().is_empty());
        }
        let mut committed = (*graph).clone();
        committed.node_mut(first).unwrap().position = position;
        let committed = Arc::new(committed);
        let mut next = action.context;
        next.document_revision += 1;
        next.project_revision =
            cell_project::ProjectRevision::new(next.project_revision.value() + 1);
        views.set_edit_context(Some(next), false, false);
        views.sync_author_snapshot(committed.clone(), next, selected, "applied".into());
        views.set_selections(&selected_nodes, selected);
        scene.update(SIZE, Default::default());
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert_eq!(views.state.borrow().selection.selected, selected);
        assert_pose(&scene, &committed, first, second, position);
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn unaccepted_move_and_its_queued_action_retire_on_selection_change() {
    for route in ROUTES {
        let (views, mut scene, graph, first, second) = fixture();
        let action = release_move(&views, &mut scene, &graph, first);
        select_other(route, &views, &mut scene, &graph, second);
        assert!(
            views.state.borrow().pending.pending_move.is_none(),
            "queued move survived {route}"
        );
        assert!(
            views.take_edit_actions().is_empty(),
            "cancelled move still queued after {route}"
        );
        views.move_submission_result(&action, true);
        scene.update(SIZE, Default::default());
        assert_pose(
            &scene,
            &graph,
            first,
            second,
            graph.node(first).unwrap().position,
        );
    }
}

#[test]
fn selection_cancellation_removes_only_the_matching_unaccepted_move() {
    let (views, mut scene, graph, first, second) = fixture();
    let action = release_move(&views, &mut scene, &graph, first);
    let unrelated = BlueprintEditAction {
        context: action.context,
        kind: BlueprintEditKind::Move {
            node: second,
            position: Vec2::new(440., 120.),
        },
    };
    views.state.borrow_mut().edits.push(unrelated.clone());
    views.set_selections(&[second], Some(second));
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].kind, unrelated.kind);
}

#[test]
fn accepted_move_rejection_after_selection_does_not_resurrect() {
    let (views, mut scene, graph, first, second) = fixture();
    let action = release_move(&views, &mut scene, &graph, first);
    accept(&views, &action);
    views.set_selections(&[second], Some(second));
    assert!(views.state.borrow().pending.pending_move.is_some());
    views.reject_submitted_move();
    for _ in 0..4 {
        views.set_edit_context(Some(action.context), false, false);
        views.sync_author_snapshot(
            graph.clone(),
            action.context,
            Some(second),
            "rejected".into(),
        );
        scene.update(SIZE, Default::default());
        assert_pose(
            &scene,
            &graph,
            first,
            second,
            graph.node(first).unwrap().position,
        );
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert_eq!(views.state.borrow().selection.selected, Some(second));
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn accepted_move_still_retires_when_document_or_permission_is_lost() {
    for change in 0..4 {
        let (views, mut scene, graph, first, second) = fixture();
        let action = release_move(&views, &mut scene, &graph, first);
        accept(&views, &action);
        views.set_selections(&[second], Some(second));
        let mut next = action.context;
        match change {
            0 => views.sync(None, None, "closed".into()),
            1 => {
                next.project = cell_id::SystemIdGenerator.generate();
                views.set_edit_context(Some(next), false, true);
            }
            2 => {
                next.asset = cell_id::SystemIdGenerator.generate();
                views.set_edit_context(Some(next), false, true);
            }
            _ => views.set_edit_context(Some(next), true, true),
        }
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert!(views.take_edit_actions().is_empty());
        views.move_submission_result(&action, true);
        assert!(views.state.borrow().pending.pending_move.is_none());
    }
}

#[test]
fn accepted_move_keeps_writer_gate_but_allows_next_pointer_preview() {
    let (views, mut scene, graph, first, second) = fixture();
    let action = release_move(&views, &mut scene, &graph, first);
    let BlueprintEditKind::Move { position, .. } = action.kind else {
        panic!()
    };
    accept(&views, &action);
    views.set_selections(&[second], Some(second));
    // 临时 busy=false 空隙不能允许在过期图上再次写入。
    views.set_edit_context(Some(action.context), false, false);
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let (origin, scale) = view.transform(&graph);
    let start = origin + (graph.node(second).unwrap().position + Vec2::new(60., 14.)) * scale;
    pointer(&mut scene, start, PointerEventKind::Down);
    pointer(
        &mut scene,
        start + Vec2::new(40., 20.),
        PointerEventKind::Move,
    );
    pointer(
        &mut scene,
        start + Vec2::new(40., 20.),
        PointerEventKind::Up,
    );
    assert!(views.take_edit_actions().is_empty());
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .interaction
            .gesture
            .is_none()
    );
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    assert_eq!(view.node_position(graph.node(first).unwrap()), position);
    assert_eq!(
        view.node_position(graph.node(second).unwrap()),
        graph.node(second).unwrap().position + Vec2::new(40., 20.) / scale
    );
    assert_eq!(
        views
            .state
            .borrow()
            .pending
            .pending_move
            .as_ref()
            .unwrap()
            .node,
        first
    );
    assert!(
        views
            .state
            .borrow()
            .pending
            .pending_move
            .as_ref()
            .unwrap()
            .accepted
    );
    assert_eq!(graph.node(first).unwrap().position, Vec2::new(40., 40.));
}

#[test]
fn cancelled_drag_then_release_only_move_keeps_one_command_and_matching_pins() {
    let (views, mut scene, graph, first, second) = fixture();
    let geometry = views.canvas_geometry().unwrap();
    let original = graph.node(first).unwrap().position;
    let down = geometry.origin + (original + Vec2::new(30., 14.)) * geometry.scale;
    let delta = Vec2::new(64., 32.);
    pointer(&mut scene, down, PointerEventKind::Down);
    pointer(&mut scene, down + delta, PointerEventKind::Move);
    assert_pose(
        &scene,
        &graph,
        first,
        second,
        original + delta / geometry.scale,
    );
    pointer(&mut scene, down + delta, PointerEventKind::Cancel);
    pointer(&mut scene, down + delta, PointerEventKind::Up);
    assert!(views.take_edit_actions().is_empty());
    assert_pose(&scene, &graph, first, second, original);

    // Some hosts coalesce movement into the release. The next gesture must use
    // its own displacement, even after the cancelled preview was painted.
    let end = down + Vec2::new(26., 18.);
    let expected = original + (end - down) / geometry.scale;
    pointer(&mut scene, down, PointerEventKind::Down);
    pointer(&mut scene, end, PointerEventKind::Up);
    pointer(&mut scene, end, PointerEventKind::Up);
    scene.update(SIZE, Default::default());
    let actions = views.take_edit_actions();
    assert!(matches!(
        actions.as_slice(),
        [BlueprintEditAction { kind: BlueprintEditKind::Move { node, position }, .. }]
            if *node == first && *position == expected
    ));
    assert_pose(&scene, &graph, first, second, expected);
    assert_eq!(graph.node(first).unwrap().position, original);
}
