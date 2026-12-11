use super::*;
use cell_id::IdGeneratorExt;

fn test_context() -> BlueprintEditContext {
    BlueprintEditContext {
        graph: crate::test_support::current_graph(&BlueprintEditor::new()),
        project: cell_id::SystemIdGenerator.generate(),
        asset: cell_id::SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    }
}

fn fixture() -> (BlueprintViews, eui::UiScene, NodeId, NodeId) {
    let mut graph = BlueprintEditor::new();
    let event = graph.add_node(
        blueprint_editor::NodeTemplate::BeginPlay,
        Vec2::new(40., 40.),
    );
    let ordinary = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(400., 80.));
    let views = BlueprintViews::new();
    views.sync(Some(Arc::new(graph)), None, "test".into());
    views.set_edit_context(Some(test_context()), false, false);
    let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(Vec2::new(800., 600.), Default::default());
    scene
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap()
        .publish_geometry();
    (views, scene, event, ordinary)
}

fn point(scene: &eui::UiScene, node: NodeId) -> Vec2 {
    let view = scene.root().as_any().downcast_ref::<View>().unwrap();
    let state = view.state.borrow();
    let graph = state.author.document.as_ref().unwrap();
    let (origin, scale) = view.transform(graph);
    let bounds = view.node_rect(graph.node(node).unwrap(), origin, scale);
    (bounds.min + bounds.max) * 0.5
}

fn pointer(
    scene: &mut eui::UiScene,
    position: Vec2,
    button: eui::PointerButton,
    kind: eui::PointerEventKind,
) -> eui::UiFrame {
    scene.update_with_event(
        Vec2::new(800., 600.),
        Default::default(),
        UiEventKind::Pointer(eui::PointerEvent {
            kind,
            button,
            position,
            pressed: kind == eui::PointerEventKind::Down,
            modifiers: Default::default(),
        }),
    )
}

fn activate_menu(scene: &mut eui::UiScene, views: &BlueprintViews) {
    let bounds = scene
        .root()
        .as_any()
        .downcast_ref::<View>()
        .unwrap()
        .inline_editor.event_once_menu
        .item_bounds(0)
        .unwrap();
    let position = (bounds.min + bounds.max) * 0.5;
    let _ = pointer(
        scene,
        position,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Down,
    );
    let frame = pointer(
        scene,
        position,
        eui::PointerButton::Primary,
        eui::PointerEventKind::Up,
    );
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::SelectionChanged)
    );
    for action in frame.actions {
        views.handle_action(&action);
    }
}

#[test]
fn event_once_real_context_menu_emits_one_readonly_intent() {
    let (views, mut scene, event, _) = fixture();
    let before = views.state.borrow().author.document.clone().unwrap();
    let position = point(&scene, event);
    pointer(
        &mut scene,
        position,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    assert_eq!(scene.overlay_manager().entries().len(), 1);
    assert_eq!(
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .inline_editor.event_once_menu
            .items()[0]
            .label,
        "触发此事件一次"
    );
    activate_menu(&mut scene, &views);
    assert_eq!(
        views.take_event_once_requests(),
        vec![EventOnceRequest {
            context: views.state.borrow().author.context.unwrap(),
            node: event
        }]
    );
    assert!(views.take_event_once_requests().is_empty());
    assert!(views.take_edit_actions().is_empty());
    assert!(views.take_actions().is_empty());
    assert!(Arc::ptr_eq(
        &before,
        views.state.borrow().author.document.as_ref().unwrap()
    ));
}

#[test]
fn event_once_retired_context_and_surface_reject_old_menu_actions() {
    for transition in 0..4 {
        let (views, mut scene, event, _) = fixture();
        let position = point(&scene, event);
        pointer(
            &mut scene,
            position,
            eui::PointerButton::Secondary,
            eui::PointerEventKind::Down,
        );
        let lease = views.state.borrow().event_once_menu.unwrap();
        match transition {
            0 => {
                let mut next = lease.request.context;
                next.document_revision += 1;
                views.set_edit_context(Some(next), false, false);
            }
            1 => views.retire_event_once_menu(),
            2 => {
                scene.root_mut().layout(Vec2::ZERO, Vec2::new(700., 600.));
            }
            _ => {
                let mut next = lease.request.context;
                next.asset = cell_id::SystemIdGenerator.generate();
                views.set_edit_context(Some(next), false, false);
            }
        }
        let action = UiAction::new(lease.menu, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(lease.item)),
            },
        );
        views.handle_action(&action);
        assert!(views.take_event_once_requests().is_empty());
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn event_once_preserves_secondary_ordinary_and_blank_panning() {
    for target in 0..2 {
        let (views, mut scene, event, ordinary) = fixture();
        let position = match target {
            0 => point(&scene, ordinary),
            1 => Vec2::new(760., 550.),
            _ => point(&scene, event),
        };
        let button = eui::PointerButton::Secondary;
        let before = scene.root().as_any().downcast_ref::<View>().unwrap().camera.pan;
        pointer(&mut scene, position, button, eui::PointerEventKind::Down);
        pointer(
            &mut scene,
            position + Vec2::new(15., 10.),
            button,
            eui::PointerEventKind::Move,
        );
        pointer(
            &mut scene,
            position + Vec2::new(15., 10.),
            button,
            eui::PointerEventKind::Up,
        );
        let view = scene.root().as_any().downcast_ref::<View>().unwrap();
        assert!(!view.inline_editor.event_once_menu.is_visible());
        assert_eq!(view.camera.pan, before + Vec2::new(15., 10.));
        assert!(views.take_event_once_requests().is_empty());
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn event_once_reopening_menu_retires_previous_source() {
    let (views, mut scene, event, _) = fixture();
    let position = point(&scene, event);
    pointer(
        &mut scene,
        position,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    let old = views.state.borrow().event_once_menu.unwrap();
    views.cancel_input_drafts(&mut scene);
    pointer(
        &mut scene,
        position,
        eui::PointerButton::Secondary,
        eui::PointerEventKind::Down,
    );
    let current = views.state.borrow().event_once_menu.unwrap();
    assert_ne!(old.menu, current.menu);
    let stale = UiAction::new(old.menu, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(old.item)),
        },
    );
    assert!(!views.handle_action(&stale));
    assert!(views.take_event_once_requests().is_empty());
    activate_menu(&mut scene, &views);
    assert_eq!(views.take_event_once_requests().len(), 1);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn widget_reference_node_menu_emits_getters_with_frozen_context_and_no_author_edit() {
    for operation in [WidgetGetterOperation::Value, WidgetGetterOperation::Text] {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(
            blueprint_editor::NodeTemplate::GetBinding,
            Vec2::new(40., 40.),
        );
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        let context = test_context();
        views.sync(Some(graph.clone()), None, "test".into());
        views.set_edit_context(Some(context), false, false);
        views.set_widget_reference_capabilities(
            Some(context),
            std::collections::BTreeMap::from([(node, (true, true))]),
        );
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(Vec2::new(800., 600.), Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        let position = point(&scene, node);
        let geometry = views.canvas_geometry().unwrap();
        pointer(
            &mut scene,
            position,
            eui::PointerButton::Secondary,
            eui::PointerEventKind::Down,
        );
        let index = if operation == WidgetGetterOperation::Value {
            0
        } else {
            1
        };
        let bounds = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .inline_editor.event_once_menu
            .item_bounds(index)
            .unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        pointer(
            &mut scene,
            position,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Down,
        );
        let frame = pointer(
            &mut scene,
            position,
            eui::PointerButton::Primary,
            eui::PointerEventKind::Up,
        );
        for action in frame.actions {
            views.handle_action(&action);
        }
        assert_eq!(
            views.take_widget_getter_requests(),
            vec![WidgetGetterRequest {
                context,
                node,
                operation,
                geometry
            }]
        );
        assert!(views.take_event_once_requests().is_empty());
        assert!(views.take_edit_actions().is_empty());
        assert!(Arc::ptr_eq(
            &graph,
            views.state.borrow().author.document.as_ref().unwrap()
        ));
    }
}
