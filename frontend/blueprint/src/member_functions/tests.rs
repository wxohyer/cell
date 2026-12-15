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
    for operation in [
        FUNCTION_CREATE,
        TASK_CREATE,
        INTERFACE_SET,
        INTERFACE_DELETE,
    ] {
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

    // Signature rows are compact enough for nine to fit in a tall window.
    for _ in 1..24 {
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
    let last_output = panel.port_control_id(true, 23, "row-type").unwrap();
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
fn function_and_draft_show_each_port_type_without_coloring_the_function_row() {
    let (mut panel, mut ui, mut author) = fixture();
    let (id, _) = add_function(&mut author, "Boost");
    panel.set_author(&mut ui, Some(author)).unwrap();
    let function_id = panel.row_id(id).unwrap();
    projection::read(
        ui.runtime().scene(),
        panel.id("function-grid"),
        |grid: &TreeGrid| {
            assert_eq!(grid.cell_marker(function_id, 1), None);
            assert_eq!(panel.ports.len(), 2);
            for (&port, &(output, _)) in &panel.ports {
                let ty = if output {
                    PinType::Integer
                } else {
                    PinType::Number
                };
                assert_eq!(
                    grid.cell_marker(port, 1),
                    Some(BlueprintTypePalette::marker(ty))
                );
            }
        },
    )
    .unwrap();
    click(&mut panel, &mut ui, "function-add-input");
    for (output, ty) in [(false, PinType::Number), (true, PinType::Integer)] {
        let field = panel.port_control_id(output, 0, "row-type").unwrap();
        projection::read(ui.runtime().scene(), field, |select: &eui::Select| {
            assert_eq!(
                select.selected_option().unwrap().marker(),
                Some(BlueprintTypePalette::marker(ty))
            );
        })
        .unwrap();
    }
}

#[test]
fn hover_add_input_targets_the_clicked_owner_even_with_no_parameters() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "First");
    let (other, _) = add_function(&mut author, "Other");
    Arc::make_mut(&mut author.definition).interfaces[1]
        .inputs
        .clear();
    panel.set_author(&mut ui, Some(author)).unwrap();
    let owner = panel.row_id(other).unwrap();
    let source = panel.id("function-grid");
    for side in ["输出", "输入"] {
        let id = TreeGridRowId::new_v5(&owner, side.as_bytes());
        panel.action(
            &mut ui,
            &UiAction::new(source, UiActionKind::Activated).with_value(UiActionValue::Item {
                id,
                index: 0,
                key: Some(ADD_INPUT.into()),
            }),
        );
        assert_eq!(panel.has_draft(ui.runtime().scene()), side == "输入");
    }
    assert_eq!(panel.selected_function().unwrap().id, other);
    assert!(panel.port_control_id(false, 0, "row-name").is_some());
    assert!(panel.port_control_id(false, 1, "row-name").is_none());
    assert!(panel.cancel_unconfirmed_draft(&mut ui));
    assert!(panel.selected_function().unwrap().inputs.is_empty());
}

#[test]
fn editing_signature_retains_port_identity_and_freezes_the_original_context() {
    let (mut panel, mut ui, mut author) = fixture();
    let (id, _) = add_function(&mut author, "Boost");
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let original = &author.definition.interfaces[0];
    let speed = original.inputs[0].id;
    click(&mut panel, &mut ui, "function-add-input");
    assert!(panel.has_draft(ui.runtime().scene()));
    let name = panel.port_control_id(false, 1, "row-name").unwrap();
    text(&mut panel, &mut ui, name, "Enabled");
    let ty = panel.port_control_id(false, 1, "row-type").unwrap();
    panel.action(
        &mut ui,
        &UiAction::new(ty, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text("0".into())),
        }),
    );
    let delete = panel.port_control_id(true, 0, "row-remove").unwrap();
    panel.action(&mut ui, &UiAction::new(delete, UiActionKind::Activated));
    assert_eq!(original.inputs.len(), 1);
    assert_eq!(original.outputs.len(), 1);
    let MemberFunctionsEvent::Submit(submission) = click(&mut panel, &mut ui, "member-apply")
    else {
        panic!("editing an existing signature must submit one request")
    };
    assert_eq!(submission.context, author.context);
    assert_eq!(submission.request.operation.as_str(), INTERFACE_SET);
    assert_eq!(
        submission.request.target,
        member_ref(
            author.context.asset.into_raw(),
            author.context.definition,
            "interfaces",
            id
        )
    );
    let args = &submission.request.arguments;
    assert_eq!(args["behavior.outputs"], SemanticValue::List(vec![]));
    let SemanticValue::List(inputs) = &args["behavior.inputs"] else {
        panic!()
    };
    assert_eq!(inputs.len(), 2);
    let SemanticValue::Object(first) = &inputs[0] else {
        panic!()
    };
    assert_eq!(
        first["behavior.port"],
        SemanticValue::Reference(Box::new(blueprint_editor::behavior::declaration_port_ref(
            author.context.asset.into_raw(),
            author.context.definition,
            "interfaces",
            id,
            speed,
        )))
    );
    let SemanticValue::Object(new) = &inputs[1] else {
        panic!()
    };
    assert_eq!(new["behavior.name"], SemanticValue::Text("Enabled".into()));
    assert_eq!(new["behavior.type"], pin_type_semantic(PinType::Boolean));
    assert_eq!(new["behavior.port"], SemanticValue::Null);
    assert!(!panel.cancel_unconfirmed_draft(&mut ui));
    panel.finish_submission(&mut ui, &submission, Err("有引用".into()));
    assert!(panel.has_draft(ui.runtime().scene()));
    assert!(panel.cancel_unconfirmed_draft(&mut ui));
    assert!(panel.control_id("member-apply").is_none());
}

#[test]
fn replacing_a_port_with_the_same_name_requires_a_fresh_author_identity() {
    for kind in [InterfaceKind::Function, InterfaceKind::Task] {
        check_replaced_port(kind);
    }
}

fn check_replaced_port(kind: InterfaceKind) {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Boost");
    Arc::make_mut(&mut author.definition).interfaces[0].kind = kind;
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "function-edit");
    let delete = panel.port_control_id(true, 0, "row-remove").unwrap();
    panel.action(&mut ui, &UiAction::new(delete, UiActionKind::Activated));
    click(&mut panel, &mut ui, "member-add-output");
    let field = panel.port_control_id(true, 0, "row-name").unwrap();
    text(&mut panel, &mut ui, field, "Result");
    let MemberFunctionsEvent::Submit(change) = click(&mut panel, &mut ui, "member-apply") else {
        panic!("replacing a port is not a no-op");
    };
    if kind == InterfaceKind::Task {
        assert_eq!(change.request.operation.as_str(), INTERFACE_SET);
        assert_eq!(
            change.request.arguments["behavior.kind"],
            SemanticValue::Text("task".into())
        );
        assert!(!change.request.arguments.contains_key("behavior.pure"));
    }
    let SemanticValue::List(new) = &change.request.arguments["behavior.outputs"] else {
        panic!()
    };
    let SemanticValue::Object(new) = &new[0] else {
        panic!()
    };
    assert_eq!(new["behavior.port"], SemanticValue::Null);
    let DialogContent::Signature { form, .. } = &mut panel.dialog.as_mut().unwrap().content else {
        panic!()
    };
    form.mark_submitted(&change.request);
    advance(&mut author);
    assert!(!form.accept_submission(change.context, author.context, author.definition.clone()));
    Arc::make_mut(&mut author.definition).interfaces[0].outputs[0].id =
        SystemIdGenerator.generate();
    assert!(form.accept_submission(change.context, author.context, author.definition));
}

#[test]
fn compact_toolbar_reaches_both_creation_buttons_and_only_functions_expose_purity() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Start");
    let (task, _) = add_function(&mut author, "Fetch");
    Arc::make_mut(&mut author.definition).interfaces[1].kind = InterfaceKind::Task;
    panel.set_author(&mut ui, Some(author)).unwrap();
    let mut input = UiInputCollector::default();
    let mut frame = |ui: &mut DeclarativeUi| {
        ui.runtime_mut().update_with_input(
            Vec2::new(328., 420.),
            &input.next_frame_with_delta(None, 0.0),
        );
    };
    frame(&mut ui);
    for key in ["function-add", "function-add-task", "function-pure"] {
        assert_reachable(&ui, panel.id(key), key);
    }
    let row = panel.row_id(task).unwrap();
    grid_action(&mut panel, &mut ui, row, UiActionKind::SelectionChanged);
    frame(&mut ui);
    let tree = ui.runtime().scene().semantics_tree().unwrap();
    assert!(tree.find(panel.id("function-pure")).is_none());
    assert_eq!(
        tree.find(panel.id("function-edit"))
            .unwrap()
            .semantics
            .label
            .as_deref(),
        Some("编辑任务")
    );
    assert_reachable(&ui, panel.id("function-add-input"), "task input");
    assert_reachable(&ui, panel.id("function-add-output"), "task output");
}

#[test]
fn tasks_use_their_own_permission_and_navigate_and_delete_by_identity() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Existing");
    author.availability.operations.remove(FUNCTION_CREATE);
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert!(!enabled(&panel, &ui, "function-add"));
    assert!(enabled(&panel, &ui, "function-add-task"));
    click(&mut panel, &mut ui, "function-add-task");
    let name = panel.control_id("member-name").unwrap();
    text(&mut panel, &mut ui, name, "Fetch");
    assert_eq!(label(&panel, &ui, "function-dialog-title"), "新建任务");
    let mut denied = author.clone();
    denied.availability.operations.remove(TASK_CREATE);
    panel.set_author(&mut ui, Some(denied)).unwrap();
    assert!(!enabled(&panel, &ui, "member-apply"));
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberFunctionsEvent::Handled
    ));
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let MemberFunctionsEvent::Submit(create) = click(&mut panel, &mut ui, "member-apply") else {
        panic!("task draft should be preserved");
    };
    assert_eq!(create.context, author.context);
    assert_eq!(create.request.operation.as_str(), TASK_CREATE);
    assert!(!create.request.arguments.contains_key("behavior.pure"));
    assert_eq!(
        create.request.arguments["behavior.visibility"],
        SemanticValue::Text("private".into())
    );
    let (task, graph) = add_function(&mut author, "Fetch");
    let item = &mut Arc::make_mut(&mut author.definition).interfaces[1];
    item.kind = InterfaceKind::Task;
    item.inputs.clear();
    item.outputs.clear();
    advance(&mut author);
    panel.finish_submission(&mut ui, &create, Ok(MemberFunctionsOutcome::Changed));
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert_eq!(panel.selected, Some(panel.row_id(task).unwrap()));
    assert!(matches!(
        click(&mut panel, &mut ui, "function-open"),
        MemberFunctionsEvent::Navigate(context, opened) if context == author.context && opened == graph
    ));
    let toggle = UiAction::new(panel.id("function-pure"), UiActionKind::ValueChanged)
        .with_value(UiActionValue::Bool(true));
    assert!(matches!(
        panel.action(&mut ui, &toggle),
        MemberFunctionsEvent::Handled
    ));
    assert!(panel.pending.is_none());
    click(&mut panel, &mut ui, "function-remove");
    assert_eq!(
        label(&panel, &ui, "function-delete-description"),
        "删除任务「Fetch」？"
    );
    let MemberFunctionsEvent::Submit(delete) =
        click(&mut panel, &mut ui, "function-confirm-delete")
    else {
        panic!("task deletion must wait for confirmation");
    };
    assert_eq!(delete.request.operation.as_str(), INTERFACE_DELETE);
    assert_eq!(
        delete.request.target,
        member_ref(
            author.context.asset.into_raw(),
            author.context.definition,
            "interfaces",
            task
        )
    );
}

#[test]
fn public_task_allows_rename_without_purity_or_signature_changes() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Fetch");
    let item = &mut Arc::make_mut(&mut author.definition).interfaces[0];
    item.kind = InterfaceKind::Task;
    item.visibility = InterfaceVisibility::Public;
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert_eq!(
        label(&panel, &ui, "function-panel-status"),
        PUBLIC_TASK_LIMIT
    );
    for key in [
        "function-add-input",
        "function-add-output",
        "function-remove",
    ] {
        assert!(!enabled(&panel, &ui, key));
    }
    click(&mut panel, &mut ui, "function-edit");
    let name = panel.control_id("member-name").unwrap();
    text(&mut panel, &mut ui, name, "FetchData");
    assert!(!enabled(&panel, &ui, "member-add-input"));
    let MemberFunctionsEvent::Submit(rename) = click(&mut panel, &mut ui, "member-apply") else {
        panic!()
    };
    assert_eq!(rename.request.operation.as_str(), INTERFACE_SET);
    assert!(!rename.request.arguments.contains_key("behavior.pure"));
    assert_eq!(
        rename.request.arguments["behavior.name"],
        SemanticValue::Text("FetchData".into())
    );
}

#[test]
fn public_signature_is_read_only_but_rename_is_available() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Boost");
    Arc::make_mut(&mut author.definition).interfaces[0].visibility = InterfaceVisibility::Public;
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert_eq!(
        label(&panel, &ui, "function-panel-status"),
        PUBLIC_FUNCTION_LIMIT
    );
    assert!(enabled(&panel, &ui, "function-edit"));
    for key in [
        "function-add-input",
        "function-add-output",
        "function-remove",
    ] {
        assert!(!enabled(&panel, &ui, key));
        click(&mut panel, &mut ui, key);
        assert!(panel.dialog.is_none());
    }
    click(&mut panel, &mut ui, "function-edit");
    for key in ["member-add-input", "member-add-output"] {
        assert!(!enabled(&panel, &ui, key));
    }
    assert!(matches!(
        click(&mut panel, &mut ui, "member-apply"),
        MemberFunctionsEvent::Handled
    ));
    assert!(panel.dialog.is_none() && panel.pending.is_none());

    click(&mut panel, &mut ui, "function-edit");
    let name = panel.control_id("member-name").unwrap();
    text(&mut panel, &mut ui, name, "Raise");
    let MemberFunctionsEvent::Submit(change) = click(&mut panel, &mut ui, "member-apply") else {
        panic!()
    };
    assert_eq!(change.request.operation.as_str(), INTERFACE_SET);
    assert_eq!(
        change.request.arguments["behavior.name"],
        SemanticValue::Text("Raise".into())
    );
    assert_eq!(
        change.request.arguments["behavior.visibility"],
        SemanticValue::Text("public".into())
    );
}

#[test]
fn purity_uses_the_selected_interface_and_never_sends_a_duplicate() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Boost");
    let (second, _) = add_function(&mut author, "Limit");
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let row = panel.row_id(second).unwrap();
    grid_action(&mut panel, &mut ui, row, UiActionKind::SelectionChanged);
    let source = panel.control_id("function-pure").unwrap();
    let toggle =
        UiAction::new(source, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true));
    let MemberFunctionsEvent::Submit(change) = panel.action(&mut ui, &toggle) else {
        panic!()
    };
    assert_eq!(change.request.operation.as_str(), INTERFACE_SET);
    assert_eq!(
        change.request.target,
        member_ref(
            author.context.asset.into_raw(),
            author.context.definition,
            "interfaces",
            second
        )
    );
    assert_eq!(
        change.request.arguments["behavior.pure"],
        SemanticValue::Bool(true)
    );
    assert!(matches!(
        panel.action(&mut ui, &toggle),
        MemberFunctionsEvent::Handled
    ));
    assert_eq!(
        author.definition.interfaces[1].purity,
        FunctionPurity::Impure
    );
    panel.finish_submission(&mut ui, &change, Ok(MemberFunctionsOutcome::Changed));
    Arc::make_mut(&mut author.definition).interfaces[1].purity = FunctionPurity::Pure;
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert!(matches!(
        panel.action(&mut ui, &toggle),
        MemberFunctionsEvent::Handled
    ));
    assert!(
        ui.runtime()
            .scene()
            .with_widget(source, |w| w
                .as_any()
                .downcast_ref::<eui::Checkbox>()
                .unwrap()
                .is_checked())
            .unwrap()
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
fn opening_second_implementation_keeps_search_expansion_and_delete_target() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "MoveA");
    let (second, graph) = add_function(&mut author, "MoveB");
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "function-toggle-search");
    let search = panel.id("function-search");
    text(&mut panel, &mut ui, search, "move");
    let row = panel.row_id(second).unwrap();
    let grid = panel.id("function-grid");
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(grid, |widget| {
            let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
            grid.set_expanded(row, true);
            grid.set_selected(Some(row));
        });
    grid_action(&mut panel, &mut ui, row, UiActionKind::SelectionChanged);
    assert!(matches!(
        click(&mut panel, &mut ui, "function-open"),
        MemberFunctionsEvent::Navigate(context, opened) if context == author.context && opened == graph
    ));
    panel.suspend_for_graph_change(&mut ui).unwrap();
    assert!(!enabled(&panel, &ui, "function-edit"));
    author.context.graph = Some(graph);
    author.availability.context = author.context.graph_context();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    assert!(panel.searching);
    assert_eq!(panel.query, "move");
    assert_eq!(panel.selected, Some(row));
    ui.runtime()
        .scene()
        .with_widget(grid, |widget| {
            let grid = widget.as_any().downcast_ref::<TreeGrid>().unwrap();
            assert_eq!(grid.selected(), Some(row));
            assert_eq!(grid.is_expanded(row), Some(true));
        })
        .unwrap();

    click(&mut panel, &mut ui, "function-remove");
    let MemberFunctionsEvent::Submit(submission) =
        click(&mut panel, &mut ui, "function-confirm-delete")
    else {
        panic!("confirmation should target the second function");
    };
    assert_eq!(submission.context, author.context);
    assert_eq!(
        submission.request.target,
        member_ref(
            author.context.asset.into_raw(),
            author.context.definition,
            "interfaces",
            second
        )
    );
    // A delayed receipt cannot dismiss controls opened on a different graph.
    author.context.graph = author.definition.main_event_graph;
    author.availability.context = author.context.graph_context();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    click(&mut panel, &mut ui, "function-edit");
    let name = panel.control_id("member-name").unwrap();
    panel.finish_submission(&mut ui, &submission, Ok(MemberFunctionsOutcome::Changed));
    assert_eq!(panel.control_id("member-name"), Some(name));
    author.context.asset = SystemIdGenerator.generate();
    author.availability.context = author.context.graph_context();
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert!(!panel.searching && panel.query.is_empty());
    assert!(panel.control_id("member-name").is_none());
    assert_ne!(panel.selected, Some(row));
}

#[test]
fn searching_reveals_collapsed_parameters_and_removal_preserves_their_owner() {
    let (mut panel, mut ui, mut author) = fixture();
    add_function(&mut author, "Boost");
    let (other, _) = add_function(&mut author, "Clamp");
    Arc::make_mut(&mut author.definition).interfaces[1].inputs[0].name = "Minimum".into();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let owner = panel.row_id(other).unwrap();
    let expanded = |ui: &DeclarativeUi, panel: &MemberFunctionsPanel| {
        ui.runtime()
            .scene()
            .with_widget(panel.id("function-grid"), |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TreeGrid>()
                    .unwrap()
                    .is_expanded(owner)
            })
            .unwrap()
    };
    assert_eq!(expanded(&ui, &panel), Some(false));
    let search = panel.id("function-search");
    text(&mut panel, &mut ui, search, "minimum");
    assert_eq!(expanded(&ui, &panel), Some(true));
    let port = *panel
        .ports
        .iter()
        .find(|(_, position)| **position == (false, 0))
        .unwrap()
        .0;
    grid_action(&mut panel, &mut ui, port, UiActionKind::SelectionChanged);
    text(&mut panel, &mut ui, search, "");
    Arc::make_mut(&mut author.definition).interfaces[1]
        .inputs
        .clear();
    advance(&mut author);
    panel.set_author(&mut ui, Some(author)).unwrap();
    assert_eq!(panel.selected, Some(owner));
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

#[test]
fn inline_function_click_escape_and_enter_keep_a_single_creation_request() {
    use input::UiInputKey;
    let (mut panel, mut ui, mut author) = fixture();
    let document = crate::test_support::MemberDocument::new();
    author.context = document.context;
    author.definition = document.definition.clone();
    author.availability.context = document.context.graph_context();
    panel.set_author(&mut ui, Some(author.clone())).unwrap();
    let mut input = UiInputCollector::default();
    let frame =
        |panel: &mut MemberFunctionsPanel, ui: &mut DeclarativeUi, input: &mut UiInputCollector| {
            ui.runtime_mut()
                .update_with_input(
                    Vec2::new(328., 340.),
                    &input.next_frame_with_delta(None, 0.),
                )
                .actions
                .iter()
                .filter_map(|action| match panel.action(ui, action) {
                    MemberFunctionsEvent::Submit(s) => Some(s),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
    let key = |input: &mut UiInputCollector, key: UiInputKey| {
        input.key_input(key.clone(), true, false);
        input.key_input(key, false, false);
    };
    for cancel in [true, false] {
        frame(&mut panel, &mut ui, &mut input);
        let add = assert_reachable(&ui, panel.id("function-add"), "new function");
        input.pointer_moved(add);
        input.primary_pressed();
        input.primary_released();
        assert!(frame(&mut panel, &mut ui, &mut input).is_empty());
        frame(&mut panel, &mut ui, &mut input);
        let field = panel.control_id("member-name").unwrap();
        let scene = ui.runtime().scene();
        assert_eq!(scene.navigation_modal_scope(), None);
        assert_eq!(scene.focused_widget(), Some(field));
        let name = scene.with_widget(field, |w| w.bounds()).unwrap();
        let body = projection::read::<TreeGrid, _>(
            scene,
            panel.id("function-grid"),
            TreeGrid::body_bounds,
        )
        .unwrap();
        assert!(name.min.y >= body.min.y && name.max.y <= body.max.y && name.width() > 0.);
        assert_reachable(&ui, field, "typed inline name");
        key(&mut input, UiInputKey::Enter);
        assert!(frame(&mut panel, &mut ui, &mut input).is_empty());
        assert!(label(&panel, &ui, "member-status").contains("名称"));
        input.insert_text("Measure");
        assert!(frame(&mut panel, &mut ui, &mut input).is_empty());
        assert!(author.definition.interfaces.is_empty() && panel.pending.is_none());
        if cancel {
            key(&mut input, UiInputKey::Escape);
            assert!(frame(&mut panel, &mut ui, &mut input).is_empty());
            assert!(panel.dialog.is_none() && panel.pending.is_none());
        } else {
            key(&mut input, UiInputKey::Enter);
            let receipts = frame(&mut panel, &mut ui, &mut input);
            assert_eq!(receipts.len(), 1);
            assert_eq!(receipts[0].context, document.context);
            let reopened = document.apply_and_decode(&receipts[0].request);
            let created = reopened
                .interfaces
                .iter()
                .find(|f| f.name == "Measure")
                .unwrap();
            assert!(reopened.graph(created.graph.unwrap()).is_some());
            assert_eq!(receipts[0].request.operation.as_str(), FUNCTION_CREATE);
            assert_eq!(
                receipts[0].request.arguments.get("behavior.name"),
                Some(&SemanticValue::Text("Measure".into()))
            );
            key(&mut input, UiInputKey::Enter);
            assert!(frame(&mut panel, &mut ui, &mut input).is_empty());
        }
    }
}

#[test]
fn function_row_drag_binds_only_declaration_rows_and_retires_stale_inputs() {
    use crate::{
        blueprint_availability::{BlueprintOperationState, NODE_CREATE},
        blueprint_surface::CanvasGeometry,
    };
    let size = Vec2::new(328., 620.);
    let point = Vec2::new(418., 180.);
    for (kind, purity, template) in [
        (
            InterfaceKind::Function,
            FunctionPurity::Impure,
            NodeTemplate::CallFunction,
        ),
        (
            InterfaceKind::Function,
            FunctionPurity::Pure,
            NodeTemplate::CallFunction,
        ),
        (
            InterfaceKind::Task,
            FunctionPurity::Impure,
            NodeTemplate::CallTask,
        ),
    ] {
        let (mut panel, mut ui, mut author) = fixture();
        let (id, _) = add_function(&mut author, "Compute");
        let item = &mut Arc::make_mut(&mut author.definition).interfaces[0];
        item.kind = kind;
        item.purity = purity;
        author.availability.operations.insert(
            NODE_CREATE.into(),
            BlueprintOperationState {
                enabled: true,
                reason: None,
            },
        );
        panel.set_author(&mut ui, Some(author.clone())).unwrap();
        let geometry = CanvasGeometry {
            widget: WidgetId::new_v4(),
            bounds: math::Rect::from_min_max(Vec2::new(328., 0.), Vec2::new(900., 620.)),
            origin: Vec2::new(340., 30.),
            scale: 1.892,
            lease: 1,
            context: author.context.graph_context().unwrap(),
        };
        panel.set_drop_geometry(&mut ui, Some(geometry));
        let mut input = UiInputCollector::default();
        let tick = |ui: &mut DeclarativeUi, input: &mut UiInputCollector| {
            ui.runtime_mut()
                .update_with_input(size, &input.next_frame_with_delta(None, 0.))
        };
        tick(&mut ui, &mut input);
        let row = panel.row_id(id).unwrap();
        let parameter = *panel.ports.keys().next().unwrap();
        for (target, stale) in [(parameter, false), (row, false), (row, true)] {
            let rect = ui
                .runtime()
                .scene()
                .with_widget(panel.id("function-grid"), |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TreeGrid>()
                        .unwrap()
                        .row_bounds(target)
                        .unwrap()
                })
                .unwrap();
            input.pointer_moved((rect.min + rect.max) * 0.5);
            input.primary_pressed();
            tick(&mut ui, &mut input);
            input.pointer_moved(point);
            tick(&mut ui, &mut input);
            assert!(panel.take_drops().is_empty());
            if stale {
                advance(&mut author);
                panel.set_author(&mut ui, Some(author.clone())).unwrap();
            }
            input.primary_released();
            tick(&mut ui, &mut input);
            if target == row && !stale {
                assert_eq!(
                    panel.take_drops(),
                    [FunctionDrop {
                        geometry,
                        point,
                        template,
                        interface: member_ref(
                            author.context.asset.into_raw(),
                            author.context.definition,
                            "interfaces",
                            id
                        ),
                    }]
                );
            }
            assert!(panel.take_drops().is_empty());
        }
    }
}
