use super::*;
use blueprint_editor::{
    FunctionPurity, GraphData, GraphDefinition, InterfaceVisibility, NodeData, NodeTemplate,
    PinType, public_interface::pin_type_semantic,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::{Button, FontAtlas, Label, SemanticsNode, UiSelectionKey};
use input::UiInputCollector;
use math::Vec2;

fn fixture() -> (MemberFunctionsPanel, DeclarativeUi, MemberFunctionsAuthor) {
    let mut ids = SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    definition.main_event_graph = Some(graph);
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "主事件图".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    let context = DeclarationContext {
        project: ids.generate(),
        asset: ids.generate(),
        definition: definition.id,
        graph: Some(graph),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let mut author = MemberFunctionsAuthor {
        context,
        definition: Arc::new(definition),
        availability: BlueprintAvailability {
            context: context.graph_context(),
            ..Default::default()
        },
    };
    for operation in [FUNCTION_CREATE, INTERFACE_DELETE] {
        author.availability.operations.insert(
            operation.into(),
            crate::blueprint_availability::BlueprintOperationState {
                enabled: true,
                reason: None,
            },
        );
    }
    let theme = Theme::default().with_reduced_motion(true);
    let (root, mut panel) = MemberFunctionsPanel::new(&theme);
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<OverlayPanel id="mount"/>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        theme,
        FontAtlas::default(),
    )
    .unwrap();
    let mount = ui.output().id("mount").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(mount, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<OverlayPanel>()
                .unwrap()
                .add_child(
                    root,
                    OverlaySlot {
                        horizontal: Align::Stretch,
                        vertical: Align::Stretch,
                        ..Default::default()
                    },
                )
                .unwrap();
        });
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    (panel, ui, author)
}

fn add_function(author: &mut MemberFunctionsAuthor, name: &str) -> (ExportId, GraphId) {
    let mut ids = SystemIdGenerator;
    let id = ids.generate();
    let graph = ids.generate();
    let definition = Arc::make_mut(&mut author.definition);
    definition.graphs.push(GraphDefinition {
        id: graph,
        // Navigation must not resolve by display label.
        name: "主事件图".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id,
        name: name.into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "Speed".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "Result".into(),
            data_type: PinType::Integer,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    (id, graph)
}

fn advance(author: &mut MemberFunctionsAuthor) {
    author.context.document_revision += 1;
    author.availability.context = author.context.graph_context();
}

fn click(
    panel: &mut MemberFunctionsPanel,
    ui: &mut DeclarativeUi,
    key: &str,
) -> MemberFunctionsEvent {
    panel.action(
        ui,
        &UiAction::new(panel.control_id(key).unwrap(), UiActionKind::Activated),
    )
}

fn text(panel: &mut MemberFunctionsPanel, ui: &mut DeclarativeUi, id: WidgetId, value: &str) {
    assert!(matches!(
        panel.action(
            ui,
            &UiAction::new(id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(value.into()))
        ),
        MemberFunctionsEvent::Handled
    ));
}

fn grid_action(
    panel: &mut MemberFunctionsPanel,
    ui: &mut DeclarativeUi,
    id: TreeGridRowId,
    kind: UiActionKind,
) -> MemberFunctionsEvent {
    let source = panel.control_id("function-grid").unwrap();
    panel.action(
        ui,
        &UiAction::new(source, kind).with_value(UiActionValue::Item {
            index: 0,
            id,
            key: None,
        }),
    )
}

fn label(panel: &MemberFunctionsPanel, ui: &DeclarativeUi, key: &str) -> String {
    ui.runtime()
        .scene()
        .with_widget(panel.control_id(key).unwrap(), |widget| {
            widget
                .as_any()
                .downcast_ref::<Label>()
                .unwrap()
                .text()
                .to_string()
        })
        .unwrap()
}

fn enabled(panel: &MemberFunctionsPanel, ui: &DeclarativeUi, key: &str) -> bool {
    ui.runtime()
        .scene()
        .with_widget(panel.control_id(key).unwrap(), |widget| {
            widget
                .as_any()
                .downcast_ref::<Button>()
                .unwrap()
                .is_enabled()
        })
        .unwrap()
}

fn node_center(node: &SemanticsNode) -> Vec2 {
    assert!(
        node.bounds.width() > 0.0 && node.bounds.height() > 0.0,
        "empty bounds for {:?}: {:?}",
        node.id,
        node.bounds
    );
    (node.bounds.min + node.bounds.max) * 0.5
}

fn assert_reachable(ui: &DeclarativeUi, id: WidgetId, description: &str) -> Vec2 {
    let scene = ui.runtime().scene();
    let tree = scene.semantics_tree().unwrap();
    let node = tree
        .find(id)
        .unwrap_or_else(|| panic!("{description} is absent from the accessibility tree"));
    let point = node_center(node);
    assert!(
        scene.hit_within(id, point),
        "{description} at {point:?} is covered or clipped (hit {:?})",
        scene.hit_test_widget(point)
    );
    point
}

fn advanced_header(node: &SemanticsNode) -> Option<&SemanticsNode> {
    if node.semantics.label.as_deref() == Some("高级选项") {
        return Some(node);
    }
    node.children.iter().find_map(advanced_header)
}

#[test]
fn create_form_keeps_both_signature_sides_and_commands_reachable() {
    let (mut panel, mut ui, _) = fixture();
    click(&mut panel, &mut ui, "function-add");
    let name = panel.control_id("member-name").unwrap();
    text(&mut panel, &mut ui, name, "Boost");
    click(&mut panel, &mut ui, "member-add-input");
    click(&mut panel, &mut ui, "member-add-output");

    let mut input = UiInputCollector::default();
    let size = Vec2::new(1120.0, 690.0);
    let frame = |ui: &mut DeclarativeUi, input: &mut UiInputCollector| {
        ui.runtime_mut()
            .update_with_input(size, &input.next_frame_with_delta(None, 0.0))
    };
    frame(&mut ui, &mut input);
    for (output, side) in [(false, "input"), (true, "return value")] {
        for key in ["row-name", "row-type", "row-remove"] {
            let field = panel.port_control_id(output, 0, key).unwrap();
            assert_reachable(&ui, field, &format!("{side} {key}"));
        }
    }
    let apply = panel.control_id("member-apply").unwrap();
    let cancel = panel.control_id("member-cancel").unwrap();
    assert_reachable(&ui, apply, "Create");
    assert_reachable(&ui, cancel, "Cancel");

    let tree = ui.runtime().scene().semantics_tree().unwrap();
    let header = advanced_header(&tree).unwrap();
    assert_eq!(header.semantics.expanded, Some(false));
    input.pointer_moved(node_center(header));
    input.primary_pressed();
    frame(&mut ui, &mut input);
    input.primary_released();
    frame(&mut ui, &mut input);
    let tree = ui.runtime().scene().semantics_tree().unwrap();
    assert_eq!(
        advanced_header(&tree).unwrap().semantics.expanded,
        Some(true)
    );
    assert_reachable(&ui, apply, "Create with Advanced expanded");
    assert_reachable(&ui, cancel, "Cancel with Advanced expanded");

    for _ in 1..9 {
        click(&mut panel, &mut ui, "member-add-output");
    }
    frame(&mut ui, &mut input);
    let apply_point = assert_reachable(&ui, apply, "Create before scrolling");
    let cancel_point = assert_reachable(&ui, cancel, "Cancel before scrolling");
    let first_input = panel.port_control_id(false, 0, "row-name").unwrap();
    let pointer = assert_reachable(&ui, first_input, "first input before scrolling");
    input.pointer_moved(pointer);
    input.scroll(Vec2::new(0.0, 1200.0));
    assert!(frame(&mut ui, &mut input).wheel_consumed);
    let last_output = panel.port_control_id(true, 8, "row-type").unwrap();
    assert_reachable(&ui, last_output, "last return value after scrolling");
    assert_eq!(
        assert_reachable(&ui, apply, "Create after scrolling"),
        apply_point
    );
    assert_eq!(
        assert_reachable(&ui, cancel, "Cancel after scrolling"),
        cancel_point
    );
}

#[test]
fn create_requests_typed_signature_once_and_selects_the_accepted_function() {
    let (mut panel, mut ui, mut author) = fixture();
    click(&mut panel, &mut ui, "function-add");
    let name = panel.control_id("member-name").unwrap();
    text(&mut panel, &mut ui, name, "Boost");
    click(&mut panel, &mut ui, "member-add-input");
    click(&mut panel, &mut ui, "member-add-output");
    let input = panel.port_control_id(false, 0, "row-name").unwrap();
    let output = panel.port_control_id(true, 0, "row-name").unwrap();
    text(&mut panel, &mut ui, input, "Speed");
    text(&mut panel, &mut ui, output, "Result");
    let input_type = panel.port_control_id(false, 0, "row-type").unwrap();
    panel.action(
        &mut ui,
        &UiAction::new(input_type, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 2,
                key: Some(UiSelectionKey::Text("2".into())),
            },
        ),
    );
    assert_eq!(panel.control_id("member-name"), Some(name));
    assert!(author.definition.interfaces.is_empty());
    let MemberFunctionsEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("valid draft must produce a request");
    };
    assert_eq!(submission.context, author.context);
    assert_eq!(submission.request.operation.as_str(), FUNCTION_CREATE);
    assert_eq!(
        submission.request.target,
        blueprint_editor::behavior::definition_ref(
            author.context.asset.into_raw(),
            author.context.definition
        )
    );
    let argument = |key: &str| submission.request.arguments.get(key).unwrap();
    assert_eq!(
        argument("behavior.visibility"),
        &SemanticValue::Text("private".into())
    );
    for (key, name, ty) in [
        ("behavior.inputs", "Speed", PinType::Number),
        ("behavior.outputs", "Result", PinType::Integer),
    ] {
        assert_eq!(
            argument(key),
            &SemanticValue::List(vec![SemanticValue::Object(
                [
                    (
                        "behavior.name".parse().unwrap(),
                        SemanticValue::Text(name.into())
                    ),
                    ("behavior.type".parse().unwrap(), pin_type_semantic(ty)),
                ]
                .into()
            )])
        );
    }
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberFunctionsEvent::Handled
    ));
    panel.finish_submission(&mut ui, &submission, Err("同名函数".into()));
    assert_eq!(panel.control_id("member-name"), Some(name));
    let MemberFunctionsEvent::Submit(retry) = click(&mut panel, &mut ui, "member-apply") else {
        panic!("rejection must retain the draft");
    };
    assert!(retry.request == submission.request);
    panel.finish_submission(&mut ui, &submission, Ok(MemberFunctionsOutcome::Changed));
    assert_eq!(panel.control_id("member-name"), Some(name));
    panel.finish_submission(&mut ui, &retry, Ok(MemberFunctionsOutcome::Changed));
    assert!(panel.control_id("member-name").is_none());
    assert!(panel.rows.is_empty());
    let (function, graph) = add_function(&mut author, "Boost");
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert_eq!(panel.selected, panel.row_id(function));
    assert!(matches!(
        click(&mut panel, &mut ui, "function-open"),
        MemberFunctionsEvent::Navigate(context, opened) if context == author.context && opened == graph
    ));
}

#[test]
fn stale_draft_cannot_submit_and_scope_switch_discards_controls() {
    let (mut panel, mut ui, mut author) = fixture();
    click(&mut panel, &mut ui, "function-add");
    let name = panel.control_id("member-name").unwrap();
    text(&mut panel, &mut ui, name, "Boost");
    advance(&mut author);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert!(!enabled(&panel, &ui, "member-apply"));
    assert!(label(&panel, &ui, "member-status").contains("作者版本已变化"));
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberFunctionsEvent::Handled
    ));
    click(&mut panel, &mut ui, "member-cancel");
    assert!(panel.control_id("member-name").is_none());
    assert!(author.definition.interfaces.is_empty());
    click(&mut panel, &mut ui, "function-add");
    panel.set_author(&mut ui, None).unwrap();
    assert!(panel.control_id("member-name").is_none());
    assert!(!enabled(&panel, &ui, "function-add"));
}

#[test]
fn rows_search_and_activate_by_identity_in_read_only_view() {
    let (mut panel, mut ui, mut author) = fixture();
    let (function, graph) = add_function(&mut author, "Boost");
    let (other, _) = add_function(&mut author, "Clamp");
    let other_decl = &mut Arc::make_mut(&mut author.definition).interfaces[1];
    other_decl.inputs[0].name = "Minimum".into();
    author.availability.blocked_reason = Some("只读".into());
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let row = panel.row_id(function).unwrap();
    let search = panel.control_id("function-search").unwrap();
    text(&mut panel, &mut ui, search, "speed");
    assert_eq!(panel.row_id(function), Some(row));
    assert!(panel.row_id(other).is_none());
    assert!(matches!(
        grid_action(&mut panel, &mut ui, row, UiActionKind::Activated),
        MemberFunctionsEvent::Navigate(context, opened) if context == author.context && opened == graph
    ));
    assert!(enabled(&panel, &ui, "function-open"));
    assert!(!enabled(&panel, &ui, "function-remove"));
}

#[test]
fn delete_explains_calls_and_rejects_without_removing_rows() {
    let (mut panel, mut ui, mut author) = fixture();
    let (function, graph) = add_function(&mut author, "Boost");
    let mut call = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::CallFunction);
    call.property = NodeProperty::Export(Some(function));
    call.title = "调用 Boost".into();
    let definition = Arc::make_mut(&mut author.definition);
    definition.graphs[0].data.push_node(call.clone(), [0.0; 2]);
    definition.graphs[1].data.push_node(call, [0.0; 2]);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let row = panel.row_id(function).unwrap();
    grid_action(&mut panel, &mut ui, row, UiActionKind::SelectionChanged);
    click(&mut panel, &mut ui, "function-remove");
    assert!(label(&panel, &ui, "function-delete-graph").contains("1 个节点"));
    let usage = label(&panel, &ui, "function-delete-usages");
    assert!(usage.contains("1 处引用"), "{usage}");
    assert!(usage.contains("调用 Boost"), "{usage}");
    let MemberFunctionsEvent::Submit(submission) =
        click(&mut panel, &mut ui, "function-confirm-delete")
    else {
        panic!("delete should go through Project Command");
    };
    assert_eq!(submission.context, author.context);
    assert_eq!(submission.request.operation.as_str(), INTERFACE_DELETE);
    assert_eq!(
        submission.request.target,
        member_ref(
            author.context.asset.into_raw(),
            author.context.definition,
            "interfaces",
            function
        )
    );
    panel.finish_submission(&mut ui, &submission, Err("函数仍被调用".into()));
    assert_eq!(panel.row_id(function), Some(row));
    let feedback = panel.control_id("function-feedback").unwrap();
    assert!(
        ui.runtime()
            .scene()
            .with_widget(feedback, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Message>()
                    .unwrap()
                    .items()
                    .iter()
                    .any(|message| message.content() == "函数仍被调用")
            })
            .unwrap()
    );
    let MemberFunctionsEvent::Submit(retry) = click(&mut panel, &mut ui, "function-confirm-delete")
    else {
        panic!("confirmation remains available after a definite rejection");
    };
    let definition = Arc::make_mut(&mut author.definition);
    definition.interfaces.clear();
    definition.graphs.retain(|item| item.id != graph);
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    panel.finish_submission(&mut ui, &retry, Ok(MemberFunctionsOutcome::Changed));
    assert!(panel.row_id(function).is_none());
    assert!(panel.control_id("function-confirm-delete").is_none());
}
