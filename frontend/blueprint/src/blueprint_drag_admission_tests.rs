//! 作者快照与相机交接不能吞掉刚捕获的拖动。
use super::*;
use cell_id::IdGeneratorExt;
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(800., 600.);
fn fixture() -> (
    BlueprintViews,
    eui::UiRuntime,
    Arc<BlueprintEditor>,
    NodeId,
    BlueprintEditContext,
) {
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    graph.add_node(blueprint_editor::NodeTemplate::Add, Vec2::new(400., 80.));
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
    views.sync_author_snapshot(graph.clone(), context, Some(node), "fixture".into());
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(View::new(
        Kind::Canvas,
        views.state.clone(),
    )));
    runtime.update(SIZE);
    (views, runtime, graph, node, context)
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
fn next_context(mut context: BlueprintEditContext) -> BlueprintEditContext {
    context.document_revision += 1;
    context.project_revision =
        cell_project::ProjectRevision::new(context.project_revision.value() + 1);
    context
}

#[test]
fn drag_admission_receipt_before_down_does_not_require_a_paint_frame() {
    let mut cases = 0;
    for changed_revision in [false, true] {
        for area in ["title", "value"] {
            for all_in_one_frame in [false, true] {
                let (views, mut runtime, graph, node, context) = fixture();
                let g = views.canvas_geometry().unwrap();
                let original = graph.node(node).unwrap().position;
                let start = if area == "value" {
                    let rect = BlueprintPaint::value_rect(
                        graph.node(node).unwrap(),
                        original,
                        g.origin,
                        g.scale,
                    )
                    .unwrap();
                    (rect.min + rect.max) * 0.5
                } else {
                    g.origin + (original + Vec2::new(60., 14.)) * g.scale
                };
                let context = if changed_revision {
                    next_context(context)
                } else {
                    context
                };
                views.set_edit_context(Some(context), false, false);
                views.sync_author_snapshot(
                    Arc::new((*graph).clone()),
                    context,
                    Some(node),
                    "delivered".into(),
                );
                // 作者交付后故意不调用更新或绘制。
                let mut input = UiInputCollector::default();
                input.pointer_moved(start);
                input.primary_pressed();
                if !all_in_one_frame {
                    frame(&mut runtime, &mut input);
                    assert!(
                        view(&runtime).interaction.gesture.is_some(),
                        "receipt-before-down lost the captured node drag"
                    );
                }
                input.pointer_moved(start + Vec2::new(64., 32.));
                frame(&mut runtime, &mut input);
                assert!(
                    view(&runtime).interaction.gesture.is_some(),
                    "receipt-before-down lost the captured node drag"
                );
                assert_eq!(views.state.borrow().selection.selected, Some(node));
                assert_eq!(
                    view(&runtime).node_position(graph.node(node).unwrap()),
                    original + Vec2::new(64., 32.) / g.scale
                );
                assert!(views.take_edit_actions().is_empty());
                input.primary_released();
                frame(&mut runtime, &mut input);
                let edits = views.take_edit_actions();
                assert!(
                    matches!(edits.as_slice(), [BlueprintEditAction {context: c, kind:BlueprintEditKind::Move {node:id,position}}]
                    if *c==context && *id==node && (*position-original-Vec2::new(64.,32.)/g.scale).length()<0.001)
                );
                assert_eq!(graph.node(node).unwrap().position, original);
                cases += 1;
            }
        }
    }
    println!("DRAG_ADMISSION_RECEIPT_MATRIX cases={cases} failures=0");
}

#[test]
fn drag_admission_release_waits_for_the_current_move_capability() {
    use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};

    for allowed in [true, false] {
        let (views, mut runtime, graph, node, context) = fixture();
        let g = views.canvas_geometry().unwrap();
        let original = graph.node(node).unwrap().position;
        let start = g.origin + (original + Vec2::new(60., 14.)) * g.scale;
        let delta = Vec2::new(64., 32.);
        let availability = |enabled| BlueprintAvailability {
            context: Some(context),
            operations: BTreeMap::from([(
                "blueprint.nodes_move".into(),
                BlueprintOperationState {
                    enabled,
                    reason: None,
                },
            )]),
            ..Default::default()
        };
        views.set_operation_availability(BlueprintAvailability {
            context: Some(context),
            pending: true,
            blocked_reason: Some("正在核对可用操作".into()),
            ..Default::default()
        });
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + delta);
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert_eq!(view(&runtime).interaction.queued_drags.len(), 1);
        assert!(views.state.borrow().edits.is_empty());
        assert!(views.state.borrow().pending.pending_move.is_none());
        assert_eq!(graph.node(node).unwrap().position, original);

        // 没有新输入时，能力回执也必须唤醒或退役已松手的意图。
        views.set_operation_availability(availability(allowed));
        views.invalidate_changed_views(runtime.scene_mut());
        if allowed {
            let edits = views.take_edit_actions();
            assert!(matches!(edits.as_slice(), [BlueprintEditAction {
                context: c,
                kind: BlueprintEditKind::Move { node: id, position },
            }] if *c == context && *id == node
                && (*position - original - delta / g.scale).length() < 0.001));
        } else {
            assert!(view(&runtime).interaction.queued_drags.is_empty());
            assert!(views.state.borrow().edits.is_empty());
            views.set_operation_availability(availability(true));
            views.invalidate_changed_views(runtime.scene_mut());
        }
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn drag_admission_same_revision_reread_does_not_cancel_a_live_drag() {
    let (views, mut runtime, graph, node, context) = fixture();
    let g = views.canvas_geometry().unwrap();
    let original = graph.node(node).unwrap().position;
    let start = g.origin + (original + Vec2::new(60., 14.)) * g.scale;
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    views.sync_author_snapshot(
        Arc::new((*graph).clone()),
        context,
        Some(node),
        "reread".into(),
    );
    views.invalidate_changed_views(runtime.scene_mut());
    input.pointer_moved(start + Vec2::new(64., 32.));
    frame(&mut runtime, &mut input);
    assert!(
        view(&runtime).interaction.gesture.is_some(),
        "same-author reread discarded an unchanged screen-space camera"
    );
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert_eq!(views.take_edit_actions().len(), 1);
}

#[test]
fn drag_admission_real_revision_change_still_cancels_existing_draft() {
    let (views, mut runtime, graph, node, context) = fixture();
    let g = views.canvas_geometry().unwrap();
    let start = g.origin + (graph.node(node).unwrap().position + Vec2::new(60., 14.)) * g.scale;
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    let next = next_context(context);
    views.set_edit_context(Some(next), false, false);
    views.sync_author_snapshot(
        Arc::new((*graph).clone()),
        next,
        Some(node),
        "external".into(),
    );
    input.pointer_moved(start + Vec2::new(64., 32.));
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(views.take_edit_actions().is_empty());
    assert!(view(&runtime).interaction.gesture.is_none());
}

#[test]
fn drag_admission_context_without_graph_and_unpainted_owner_cannot_start() {
    for changed_owner in [false, true] {
        let (views, mut runtime, graph, node, context) = fixture();
        let g = views.canvas_geometry().unwrap();
        let original = graph.node(node).unwrap().position;
        let start = g.origin + (graph.node(node).unwrap().position + Vec2::new(60., 14.)) * g.scale;
        let mut next = next_context(context);
        if changed_owner {
            next.asset = cell_id::SystemIdGenerator.generate();
        }
        views.set_edit_context(Some(next), false, false);
        if changed_owner {
            views.sync_author_snapshot(
                Arc::new((*graph).clone()),
                next,
                Some(node),
                "new owner".into(),
            );
        }
        assert!(view(&runtime).capture_gesture_geometry(next).is_none());
        assert!(views.take_edit_actions().is_empty());
        if changed_owner {
            assert!(views.state.borrow().viewport.painted_canvas.is_none());
        }
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + Vec2::new(64., 32.));
        input.primary_released();
        frame(&mut runtime, &mut input);
        let edits = views.take_edit_actions();
        if changed_owner {
            // UiRuntime 在分派内容输入前准备脏 CPU 绘制；新所属来源已呈现，允许接入一次拖动。
            assert_eq!(
                views.state.borrow().viewport.painted_canvas.unwrap().context,
                Some(next)
            );
            assert!(matches!(edits.as_slice(), [BlueprintEditAction {
                context: c,
                kind: BlueprintEditKind::Move { node: id, position },
            }] if *c == next && *id == node
                && (*position - original - Vec2::new(64., 32.) / g.scale).length() < 0.001));
            assert_eq!(graph.node(node).unwrap().position, original);
        } else {
            // 绘制不能代替尚未交付的作者修订。
            assert!(edits.is_empty());
        }
        assert!(view(&runtime).interaction.gesture.is_none());
    }
}

// CURSOR_TESTS：基线执行只安装以上独立输入回归。
#[test]
fn drag_admission_cursor_is_grabbing_on_down_and_move_then_resets_on_up() {
    let (views, mut runtime, graph, node, _) = fixture();
    let g = views.canvas_geometry().unwrap();
    let start = g.origin + (graph.node(node).unwrap().position + Vec2::new(60., 14.)) * g.scale;
    let mut input = UiInputCollector::default();
    input.pointer_moved(start);
    input.primary_pressed();
    assert_eq!(
        frame(&mut runtime, &mut input).cursor_icon,
        Some(eui::CursorIcon::Grabbing)
    );
    assert_eq!(
        views.node_drag_cursor(runtime.scene()),
        Some(eui::CursorIcon::Grabbing)
    );
    input.pointer_moved(start + Vec2::new(64., 32.));
    assert_eq!(
        frame(&mut runtime, &mut input).cursor_icon,
        Some(eui::CursorIcon::Grabbing)
    );
    input.primary_released();
    assert_eq!(
        frame(&mut runtime, &mut input).cursor_icon,
        Some(eui::CursorIcon::Default)
    );
    assert_eq!(views.node_drag_cursor(runtime.scene()), None);
    assert_eq!(views.take_edit_actions().len(), 1);
}

#[test]
fn drag_admission_cursor_does_not_claim_a_readonly_selection_is_dragging() {
    for (readonly, busy) in [(true, false), (true, true)] {
        let (views, mut runtime, graph, node, context) = fixture();
        let g = views.canvas_geometry().unwrap();
        let start = g.origin + (graph.node(node).unwrap().position + Vec2::new(60., 14.)) * g.scale;
        views.set_edit_context(Some(context), readonly, busy);
        let mut input = UiInputCollector::default();
        input.pointer_moved(start);
        input.primary_pressed();
        let output = frame(&mut runtime, &mut input);
        assert_ne!(output.cursor_icon, Some(eui::CursorIcon::Grabbing));
        assert_eq!(views.node_drag_cursor(runtime.scene()), None);
        assert!(views.take_edit_actions().is_empty());
    }
}
