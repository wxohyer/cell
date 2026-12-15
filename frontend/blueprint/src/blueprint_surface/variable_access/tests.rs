use super::*;
use blueprint_editor::{AuthorValue, PinType, VariableDeclaration, behavior::member_ref};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

const SIZE: Vec2 = Vec2::new(800., 600.);
const DROP_POINT: Vec2 = Vec2::new(400., 280.);

fn fixture() -> (BlueprintViews, UiScene, BlueprintEditContext, VariableId) {
    let mut ids = SequenceIdGenerator::new(850_000);
    let graph = Arc::new(BlueprintEditor::new());
    let context = BlueprintEditContext {
        project: ids.generate(),
        asset: ids.generate(),
        graph: crate::test_support::current_graph(&graph),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let views = BlueprintViews::new();
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(graph, context, None, String::new());
    let mut scene = UiScene::new(View::new(Kind::Canvas, views.state.clone()));
    scene.update(SIZE, Default::default());
    canvas(&scene).publish_geometry();
    (views, scene, context, ids.generate())
}

fn canvas(scene: &UiScene) -> &View {
    scene.root().as_any().downcast_ref::<View>().unwrap()
}

fn drop_payload(
    views: &BlueprintViews,
    variable: VariableId,
    mode: BlueprintVariableDropMode,
) -> BlueprintVariableDrop {
    let geometry = views.canvas_geometry().unwrap();
    let context = geometry.context;
    let GraphTarget::Definition { definition, .. } = context.graph;
    BlueprintVariableDrop {
        context,
        geometry,
        variable: member_ref(context.asset.into_raw(), definition, "variables", variable),
        label: "Health".into(),
        point: DROP_POINT,
        mode,
    }
}

fn pointer(scene: &mut UiScene, position: Vec2, kind: eui::PointerEventKind) -> eui::UiFrame {
    scene.update_with_event(
        SIZE,
        Default::default(),
        UiEventKind::Pointer(eui::PointerEvent {
            kind,
            button: eui::PointerButton::Primary,
            position,
            pressed: kind == eui::PointerEventKind::Down,
            modifiers: Default::default(),
        }),
    )
}

fn key(scene: &mut UiScene, key: eui::UiKey) -> eui::UiFrame {
    scene.update_with_event(
        SIZE,
        Default::default(),
        UiEventKind::Key(eui::UiKeyEvent {
            key,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    )
}

fn dispatch(views: &BlueprintViews, scene: &mut UiScene, frame: &eui::UiFrame) {
    for action in &frame.actions {
        views.handle_variable_drop_action(action, scene);
    }
}

fn expect_edit(views: &BlueprintViews, drop: &BlueprintVariableDrop, template: NodeTemplate) {
    let [action]: [BlueprintEditAction; 1] = views.take_edit_actions().try_into().unwrap();
    assert_eq!(action.context, drop.context);
    let BlueprintEditKind::CreateVariableAccess {
        template: actual,
        variable,
        position,
    } = action.kind
    else {
        panic!("expected a variable access edit");
    };
    assert_eq!(actual, template);
    assert_eq!(variable, drop.variable);
    let geometry = drop.geometry;
    if matches!(template, NodeTemplate::GetVariable | NodeTemplate::GetLocal) {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(template, position);
        let visible = BlueprintPaint::get_rect(
            graph.node(id).unwrap(),
            Some(&format!("Get {}", drop.label)),
            geometry.origin + position * geometry.scale,
            geometry.scale,
        );
        let delta = (visible.min + visible.max) * 0.5 - drop.point;
        assert!(delta.x.abs() < 0.001 && delta.y.abs() < 0.001, "{delta:?}");
    } else {
        assert_eq!(position, geometry.screen_to_document(drop.point).unwrap());
    }
}

#[test]
fn direct_drop_uses_the_presented_transform_without_mutating_the_view_document() {
    let (views, mut scene, _, variable) = fixture();
    let original = views.canvas_geometry().unwrap();
    let retired = drop_payload(&views, variable, BlueprintVariableDropMode::Get);
    let author = views.state.borrow().author.document.clone().unwrap();
    assert!(views.navigate_canvas(&mut scene, DROP_POINT, Vec2::new(40., 20.), 1.4, false));
    scene.update(SIZE, Default::default());
    canvas(&scene).publish_geometry();
    assert_ne!(views.canvas_geometry(), Some(original));
    assert!(!views.drop_variable(retired, &mut scene));
    for (mode, template) in [
        (BlueprintVariableDropMode::Get, NodeTemplate::GetVariable),
        (BlueprintVariableDropMode::Set, NodeTemplate::SetVariable),
    ] {
        let drop = drop_payload(&views, variable, mode);
        assert!(views.drop_variable(drop.clone(), &mut scene));
        assert!(!canvas(&scene).variable_access_menu.is_visible());
        expect_edit(&views, &drop, template);
    }
    assert!(Arc::ptr_eq(
        &author,
        views.state.borrow().author.document.as_ref().unwrap(),
    ));
}

#[test]
fn direct_drop_retires_if_busy_before_the_host_drains_the_intent() {
    let (views, mut scene, context, variable) = fixture();
    let drop = drop_payload(&views, variable, BlueprintVariableDropMode::Get);
    assert!(views.drop_variable(drop, &mut scene));
    views.set_edit_context(Some(context), false, true);
    views.set_edit_context(Some(context), false, false);
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn menu_uses_the_frozen_drop_anchor_for_pointer_and_keyboard_confirmations() {
    let (views, mut scene, _, variable) = fixture();
    let drop = drop_payload(&views, variable, BlueprintVariableDropMode::Choose);
    assert!(views.drop_variable(drop.clone(), &mut scene));
    scene.update(SIZE, Default::default());
    assert!(scene.overlay_keyboard_owned());
    assert!(views.take_edit_actions().is_empty());
    let menu = &canvas(&scene).variable_access_menu;
    assert_eq!(menu.items()[0].label, "Get Health");
    assert_eq!(menu.items()[1].label, "Set Health");
    let bounds = menu.item_bounds(1).unwrap();
    let point = (bounds.min + bounds.max) * 0.5;
    let down = pointer(&mut scene, point, eui::PointerEventKind::Down);
    dispatch(&views, &mut scene, &down);
    assert!(views.take_edit_actions().is_empty());
    let up = pointer(&mut scene, point, eui::PointerEventKind::Up);
    dispatch(&views, &mut scene, &up);
    dispatch(&views, &mut scene, &up);
    expect_edit(&views, &drop, NodeTemplate::SetVariable);

    scene.update(SIZE, Default::default());
    assert!(views.drop_variable(drop.clone(), &mut scene));
    scene.update(SIZE, Default::default());
    let highlight = key(&mut scene, eui::UiKey::ArrowDown);
    dispatch(&views, &mut scene, &highlight);
    let selected = key(&mut scene, eui::UiKey::Enter);
    dispatch(&views, &mut scene, &selected);
    expect_edit(&views, &drop, NodeTemplate::GetVariable);
}

#[test]
fn choosing_get_centers_the_visible_capsule_on_release_at_189_percent_zoom() {
    let (views, mut scene, _, variable) = fixture();
    assert!(views.navigate_canvas(&mut scene, DROP_POINT, Vec2::new(40., 20.), 1.892, false));
    scene.update(SIZE, Default::default());
    canvas(&scene).publish_geometry();
    for label in ["a", "b", "HorizontalSpeed"] {
        let mut drop = drop_payload(&views, variable, BlueprintVariableDropMode::Choose);
        drop.label = label.into();
        assert!(views.drop_variable(drop.clone(), &mut scene));
        scene.update(SIZE, Default::default());
        let bounds = canvas(&scene).variable_access_menu.item_bounds(0).unwrap();
        let point = (bounds.min + bounds.max) * 0.5;
        for kind in [eui::PointerEventKind::Down, eui::PointerEventKind::Up] {
            let frame = pointer(&mut scene, point, kind);
            dispatch(&views, &mut scene, &frame);
        }
        expect_edit(&views, &drop, NodeTemplate::GetVariable);
        scene.update(SIZE, Default::default());
    }
}

#[test]
fn dismissing_or_expiring_a_menu_cannot_queue_a_node() {
    let (views, mut scene, context, variable) = fixture();
    let drop = drop_payload(&views, variable, BlueprintVariableDropMode::Choose);
    assert!(views.drop_variable(drop.clone(), &mut scene));
    scene.update(SIZE, Default::default());
    let escape = scene.update(
        SIZE,
        eui::UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    dispatch(&views, &mut scene, &escape);
    assert!(!canvas(&scene).variable_access_menu.is_visible());
    assert!(views.take_edit_actions().is_empty());

    scene.update(SIZE, Default::default());
    assert!(views.drop_variable(drop.clone(), &mut scene));
    scene.update(SIZE, Default::default());
    key(&mut scene, eui::UiKey::ArrowDown);
    let selected = key(&mut scene, eui::UiKey::Enter);
    assert!(
        selected
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::SelectionChanged)
    );
    views.set_edit_context(Some(context), false, true);
    views.set_edit_context(Some(context), false, false);
    dispatch(&views, &mut scene, &selected);
    views.invalidate_changed_views(&mut scene);
    scene.update(SIZE, Default::default());
    assert!(!canvas(&scene).variable_access_menu.is_visible());
    assert!(views.take_edit_actions().is_empty());

    let mut outside = drop.clone();
    outside.point = Vec2::new(-10., -10.);
    assert!(!views.drop_variable(outside, &mut scene));
    views.set_edit_context(Some(context), true, false);
    assert!(!views.drop_variable(drop, &mut scene));
}

#[test]
fn window_blur_and_outside_click_close_the_menu() {
    let (views, mut scene, _, variable) = fixture();
    let drop = drop_payload(&views, variable, BlueprintVariableDropMode::Choose);
    assert!(views.drop_variable(drop.clone(), &mut scene));
    scene.update(SIZE, Default::default());
    assert_eq!(
        scene.focused_widget(),
        Some(canvas(&scene).variable_access_menu.id())
    );
    let blur = scene.update(
        SIZE,
        eui::UiInput {
            window_focused: Some(false),
            ..Default::default()
        },
    );
    dispatch(&views, &mut scene, &blur);
    assert!(!canvas(&scene).variable_access_menu.is_visible());
    assert!(views.take_edit_actions().is_empty());

    scene.update(
        SIZE,
        eui::UiInput {
            window_focused: Some(true),
            ..Default::default()
        },
    );
    assert!(views.drop_variable(drop, &mut scene));
    scene.update(SIZE, Default::default());
    let outside = scene.update(
        SIZE,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: Vec2::new(30., 30.),
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..Default::default()
        },
    );
    dispatch(&views, &mut scene, &outside);
    assert!(!canvas(&scene).variable_access_menu.is_visible());
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn bound_titles_follow_declaration_names_and_keep_custom_titles() {
    let mut ids = SequenceIdGenerator::new(860_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let variable = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "Health".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(1),
    });
    let mut get = BlueprintNode::new(ids.generate(), NodeTemplate::GetVariable, Vec2::ZERO);
    get.property = NodeProperty::Variable(Some(variable));
    let mut set = BlueprintNode::new(ids.generate(), NodeTemplate::SetVariable, Vec2::ZERO);
    set.property = NodeProperty::Variable(Some(variable));
    let titles = variable_access_titles(&definition, None);
    assert_eq!(variable_access_title(&get, &titles), Some("Get Health"));
    assert_eq!(variable_access_title(&set, &titles), Some("Set Health"));
    let graph = ids.generate();
    let local = ids.generate();
    definition.graphs.push(blueprint_editor::GraphDefinition {
        id: graph,
        name: "main".into(),
        data: BlueprintEditor::new().to_graph_data().unwrap(),
        locals: vec![blueprint_editor::LocalVariableDeclaration {
            id: local,
            name: "Health".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(2),
        }],
    });
    let mut read = BlueprintNode::new(ids.generate(), NodeTemplate::GetLocal, Vec2::ZERO);
    read.property = NodeProperty::Local(Some(local));
    let scoped = variable_access_titles(&definition, Some(graph));
    assert_eq!(
        variable_access_title(&get, &scoped),
        Some("Get 实例·Health")
    );
    assert_eq!(
        variable_access_title(&read, &scoped),
        Some("Get 局部·Health")
    );
    definition.variables[0].name = "MaxHealth".into();
    let scoped = variable_access_titles(&definition, Some(graph));
    assert_eq!(variable_access_title(&read, &scoped), Some("Get Health"));
    let renamed = variable_access_titles(&definition, None);
    assert_eq!(variable_access_title(&get, &renamed), Some("Get MaxHealth"));
    assert_eq!(get.title, get.template.title());
    set.title = "Restore Health".into();
    assert_eq!(variable_access_title(&set, &renamed), None);
}

#[test]
fn variable_drop_uses_pin_direction_and_rejects_conflicts_without_fallback() {
    use blueprint_editor::{GraphDefinition, author_commands::ConnectedBinding};
    let (views, mut scene, context, variable) = fixture();
    let mut graph = BlueprintEditor::new();
    let source = graph.add_node(NodeTemplate::Float, Vec2::new(30., 210.));
    let add = graph.add_node(NodeTemplate::Add, Vec2::new(350., 200.));
    let branch = graph.add_node(NodeTemplate::Branch, Vec2::new(420., 350.));
    graph.connect(source, 0, add, 0).unwrap();
    let GraphTarget::Definition {
        definition,
        graph: id,
    } = context.graph;
    let mut metadata = BlueprintDefinition::new(definition);
    metadata.variables.push(VariableDeclaration {
        id: variable,
        name: "Health".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(42.),
    });
    metadata.graphs.push(GraphDefinition {
        id,
        name: "main".into(),
        locals: vec![],
        data: graph.to_graph_data().unwrap(),
    });
    let graph = Arc::new(graph);
    views.sync_author_snapshot(graph.clone(), context, None, String::new());
    views
        .set_author_metadata_source(context, Some(Arc::new(metadata)), vec![], None)
        .unwrap();
    scene.update(SIZE, Default::default());
    canvas(&scene).publish_geometry();
    assert!(views.navigate_canvas(&mut scene, DROP_POINT, Vec2::new(8., 4.), 1.2, false));
    scene.update(SIZE, Default::default());
    canvas(&scene).publish_geometry();
    let geometry = views.canvas_geometry().unwrap();
    let mut release = |node: NodeId, index: usize, mode| {
        let mut drop = drop_payload(&views, variable, mode);
        drop.point = canvas(&scene).pin_position(
            graph.node(node).unwrap(),
            index,
            geometry.origin,
            geometry.scale,
        );
        let expected = drop.variable.clone();
        assert!(views.drop_variable(drop, &mut scene));
        assert!(!canvas(&scene).variable_access_menu.is_visible());
        expected
    };
    for (slot, template) in [
        (1, NodeTemplate::GetVariable),
        (2, NodeTemplate::SetVariable),
    ] {
        let expected = release(add, slot, BlueprintVariableDropMode::Choose);
        let actions = views.take_edit_actions();
        let [
            BlueprintEditAction {
                kind:
                    BlueprintEditKind::CreateConnected {
                        template: t,
                        node,
                        pin,
                        binding: ConnectedBinding::Variable(reference),
                        position,
                    },
                ..
            },
        ] = actions.as_slice()
        else {
            panic!("unexpected drop {actions:?}")
        };
        assert_eq!(*node, add);
        assert_eq!(Some(*pin), graph.node(add).unwrap().pin_id(slot));
        assert_eq!(*reference, expected);
        assert_eq!(*t, template);
        assert_eq!(position.x < graph.node(add).unwrap().position.x, slot == 1);
        views.take_ui_feedback();
    }
    for (node, slot, mode) in [
        (add, 0, BlueprintVariableDropMode::Choose),
        (add, 1, BlueprintVariableDropMode::Set),
        (add, 2, BlueprintVariableDropMode::Get),
        (branch, 0, BlueprintVariableDropMode::Choose),
        (branch, 1, BlueprintVariableDropMode::Choose),
    ] {
        release(node, slot, mode);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(views.take_ui_feedback().len(), 1);
    }
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(graph.connections.len(), 1);
}

#[test]
fn function_drop_uses_the_live_canvas_transform_and_enqueues_one_bound_call() {
    let (views, mut scene, context, _) = fixture();
    let retired = views.canvas_geometry().unwrap();
    assert!(views.navigate_canvas(&mut scene, DROP_POINT, Vec2::new(40., 20.), 1.892, false));
    scene.update(SIZE, Default::default());
    canvas(&scene).publish_geometry();
    let GraphTarget::Definition { definition, .. } = context.graph;
    let interface = member_ref(
        context.asset.into_raw(),
        definition,
        "interfaces",
        cell_id::SystemIdGenerator.generate::<blueprint_editor::ExportId>(),
    );
    let geometry = views.canvas_geometry().unwrap();
    let drop = |geometry| crate::member_functions::FunctionDrop {
        geometry,
        point: DROP_POINT,
        template: NodeTemplate::CallFunction,
        interface: interface.clone(),
    };
    assert!(!views.drop_function(drop(retired), &mut scene));
    assert!(views.take_edit_actions().is_empty());
    assert!(views.drop_function(drop(geometry), &mut scene));
    assert!(matches!(
        views.take_edit_actions().as_slice(),
        [BlueprintEditAction {
            context: actual,
            kind: BlueprintEditKind::CreateInterfaceCall {
                template: NodeTemplate::CallFunction,
                interface: target,
                position,
            },
        }] if *actual == context && target == &interface
            && Some(*position) == geometry.screen_to_document(DROP_POINT)
    ));
    assert!(views.drop_function(drop(geometry), &mut scene));
    views.set_edit_context(Some(context), false, true);
    views.set_edit_context(Some(context), false, false);
    assert!(views.take_edit_actions().is_empty());
}
