//! Production author Command, saved reopen, frozen compiler and real application Host.
use super::*;
use cell_blueprint_function::{CallablePortRole, derive_port_id};

fn static_pin(
    controller: &ProjectController,
    node: NodeId,
    key: &str,
) -> blueprint_editor::BlueprintPinId {
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap();
    (0..node.pin_count())
        .find(|index| node.pin(*index).is_some_and(|pin| pin.id.as_ref() == key))
        .and_then(|index| node.pin_id(index))
        .expect("formal node pin")
}
fn run_current_library_program(controller: &ProjectController, asset: AssetId) -> Vec<String> {
    let snapshot = controller.blueprint_snapshot().unwrap();
    let session = controller.session.as_ref().unwrap();
    let frozen = pollster::block_on(crate::run_input::resolve_asset(
        session.as_ref(),
        asset,
        snapshot.project_revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        OperationContext::default(),
    ))
    .unwrap();
    let prepared = Arc::new(
        crate::run_compile::prepare_run(Arc::new(frozen), &blueprint::builtin_operation_specs())
            .unwrap(),
    );
    assert!(
        prepared
            .programs
            .values()
            .any(|program| !program.required_library_calls.is_empty())
    );
    let ui = crate::runtime_ui_host::RuntimeUiHost::new(
        prepared.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host =
        crate::application_runtime_host::ApplicationRuntimeHost::new(prepared.clone(), ui).unwrap();
    let mut run = crate::application_run::ApplicationRun::start(prepared, &mut host).unwrap();
    for _ in 0..100 {
        run.tick(Duration::ZERO, &mut host).unwrap();
        if run.observe().tasks == 0 && run.observe().queued_events == 0 {
            break;
        }
    }
    assert!(
        run.observe().diagnostics.is_empty(),
        "{:?}",
        run.observe().diagnostics
    );
    let outputs = host
        .take_outputs()
        .into_iter()
        .map(|output| output.message.text)
        .collect();
    run.stop(&mut host);
    outputs
}

fn set_library_input(
    controller: &mut ProjectController,
    node: NodeId,
    port: blueprint_editor::PortId,
    value: Option<f64>,
) {
    edit(
        controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_input".into(),
            value: SemanticValue::Object(BTreeMap::from([
                (
                    "library.field".parse().unwrap(),
                    SemanticValue::Text(port.to_string()),
                ),
                (
                    "library.value".parse().unwrap(),
                    value.map_or(SemanticValue::Null, SemanticValue::Number),
                ),
            ])),
        },
    );
}

#[test]
fn production_library_call_command_undo_save_reopen_and_real_application_execution() {
    let (temp, mut controller, asset) = fixture();
    let project = controller.current_project_id().unwrap();
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .unwrap()
        .clone();
    let before = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<Vec<_>>();
    edit(
        &mut controller,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: math::Vec2::new(220., 120.),
        },
    );
    let call = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .clone();
    assert_eq!(call.template, blueprint_editor::NodeTemplate::LibraryCall);
    let created_graph = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    assert!(controller.blueprint_snapshot().unwrap().dirty);
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(undo.error_code.is_none());
    settle(&mut controller);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(call.id)
            .is_none()
    );
    let redo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    assert!(redo.error_code.is_none());
    settle(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        created_graph
    );

    // A non-GUI caller submits exactly the plan/Command contract used above.
    let snapshot = controller.blueprint_snapshot().unwrap();
    let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        snapshot.graph,
        &snapshot.document,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: math::Vec2::new(220., 380.),
        },
    )
    .unwrap()
    .unwrap();
    let request = cell_semantics::SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(snapshot.document_revision),
        dry_run: false,
    };
    let accepted = controller.execute_blueprint_command(
        ProjectCommand::ApplySemanticAction { asset, request },
        "无窗口创建函数库节点",
    );
    assert!(accepted.error_code.is_none());
    settle(&mut controller);
    let calls = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .filter(|node| node.template == blueprint_editor::NodeTemplate::LibraryCall)
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].property, calls[1].property);
    assert_ne!(calls[0].id, calls[1].id);

    let print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    let ready = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let from_pin = static_pin(&controller, ready, "then");
    let to_pin = static_pin(&controller, print, "exec");
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: ready,
            from_pin,
            to_node: print,
            to_pin,
        },
    );
    let port = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Output,
        "result",
    )
    .unwrap();
    let call_now = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(call.id)
        .unwrap();
    let output_index = call_now
        .dynamic_pins
        .iter()
        .position(|pin| pin.port == Some(port))
        .unwrap();
    let from_pin = call_now.pin_id(output_index).unwrap();
    let to_pin = static_pin(&controller, print, "value");
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: call.id,
            from_pin,
            to_node: print,
            to_pin,
        },
    );
    assert!(
        run_current_library_program(&controller, asset)
            .iter()
            .any(|text| text == "0.5")
    );
    let input = |name: &str| {
        derive_port_id(
            entry.library.namespace,
            "lerp",
            CallablePortRole::Input,
            name,
        )
        .unwrap()
    };
    set_library_input(&mut controller, call.id, input("a"), Some(10.0));
    set_library_input(&mut controller, call.id, input("b"), Some(20.0));
    set_library_input(&mut controller, call.id, input("t"), Some(0.25));
    assert!(
        run_current_library_program(&controller, asset)
            .iter()
            .any(|text| text == "12.5")
    );
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(undo.error_code.is_none());
    settle(&mut controller);
    assert!(
        run_current_library_program(&controller, asset)
            .iter()
            .any(|text| text == "15")
    );
    let redo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    assert!(redo.error_code.is_none());
    settle(&mut controller);
    assert!(
        run_current_library_program(&controller, asset)
            .iter()
            .any(|text| text == "12.5")
    );
    set_library_input(&mut controller, call.id, input("t"), None);
    assert!(
        run_current_library_program(&controller, asset)
            .iter()
            .any(|text| text == "15")
    );
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(undo.error_code.is_none());
    settle(&mut controller);
    let saved_graph = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{}", saved.status);
    settle(&mut controller);
    assert!(!controller.blueprint_snapshot().unwrap().dirty);
    drop(controller);
    let mut reopened = ProjectController::new();
    let opened = reopened.open_project(ProjectSelection::NativePath(
        temp.path()
            .join("Blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(opened.error_code.is_none());
    settle(&mut reopened);
    reopened.open_document(project, asset);
    settle(&mut reopened);
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        saved_graph
    );
    assert!(
        run_current_library_program(&reopened, asset)
            .iter()
            .any(|text| text == "12.5")
    );
}
