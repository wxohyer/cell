//! Production author Command, saved reopen, frozen compiler and real application Host.
use super::*;
use cell_blueprint_function::{CallablePortRole, derive_port_id};

pub(super) fn static_pin(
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
fn consecutive_library_calls_and_undo_need_no_manual_recovery_wait() {
    let (_temp, mut controller, _) = fixture();
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .unwrap();
    let count = |controller: &ProjectController| {
        controller.blueprint_snapshot().map(|snapshot| {
            snapshot
                .document
                .nodes
                .iter()
                .filter(|node| node.template == blueprint_editor::NodeTemplate::LibraryCall)
                .count()
        })
    };
    for index in 0..2 {
        let context = controller.blueprint_edit_context().unwrap();
        let submitted = controller.apply_blueprint_edit(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::new(220., 120. + index as f32 * 200.),
            },
        });
        assert!(submitted.error_code.is_none(), "{}", submitted.status);
        // Submit the next action as soon as the accepted graph is visible.
        // Waiting for the recovery queue here would hide the receipt race.
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation() || count(&controller) != Some(index + 1) {
            if let Some(outcome) = controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{}", outcome.status);
            }
            assert!(Instant::now() < deadline, "accepted graph did not appear");
            std::thread::yield_now();
        }
    }
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(undo.error_code.is_none(), "{}", undo.status);
    settle(&mut controller);
    assert_eq!(count(&controller), Some(1));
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
    let opening = reopened.open_document(project, asset);
    assert!(opening.error_code.is_none(), "{}", opening.status);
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

pub(super) fn prepare_external_program(
    controller: &ProjectController,
    asset: AssetId,
    approved: bool,
) -> Result<Arc<crate::run_compile::PreparedRunInput>, String> {
    let session = controller.session.as_ref().ok_or("missing project")?;
    let snapshot = controller.blueprint_snapshot().ok_or("missing graph")?;
    let frozen = pollster::block_on(crate::run_input::resolve_asset(
        session.as_ref(),
        asset,
        snapshot.project_revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        OperationContext::default(),
    ))
    .map_err(|error| error.to_string())?;
    assert!(
        frozen
            .assets
            .values()
            .any(|asset| asset.kind == blueprint_editor::function_package_kind())
    );
    let mut prepared =
        crate::run_compile::prepare_run(Arc::new(frozen), &blueprint::builtin_operation_specs())?;
    let mut grants = BTreeMap::new();
    if approved {
        for entry in prepared.library_catalog.iter() {
            if let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
                &entry.reference.implementation
            {
                grants
                    .entry(package_digest.clone())
                    .or_insert_with(crate::frozen_function_input::FunctionExecutionGrant::approved);
            }
        }
    }
    prepared.function_libraries = Arc::new(pollster::block_on(
        crate::frozen_function_input::prepare_functions(
            &prepared,
            session.as_ref(),
            &grants,
            OperationContext::default(),
        ),
    )?);
    Ok(Arc::new(prepared))
}
fn execute_external_program(prepared: Arc<crate::run_compile::PreparedRunInput>) -> Vec<String> {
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
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        host.drain_library_completions(run.session_mut()).unwrap();
        host.pump(run.session_mut()).unwrap();
        run.tick(Duration::ZERO, &mut host).unwrap();
        let observation = run.observe();
        assert!(
            observation.diagnostics.is_empty(),
            "{:?}",
            observation.diagnostics
        );
        if observation.tasks == 0
            && observation.queued_events == 0
            && host.pending_library_tasks() == 0
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "actual Rust guest did not complete"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let messages = host.take_outputs();
    assert_eq!(
        messages.len(),
        2,
        "one Print effect emits one Console and one Screen message"
    );
    assert_eq!(messages[0].message.scope, messages[1].message.scope);
    assert_eq!(messages[0].message.call, messages[1].message.call);
    let outputs = messages
        .into_iter()
        .filter(|output| output.message.channel == blueprint::RuntimeMessageChannel::Console)
        .map(|output| output.message.text)
        .collect();
    run.stop(&mut host);
    outputs
}

#[test]
fn external_function_package_command_and_actual_rust_guest_save_cold_reopen() {
    let (directory, mut controller, asset) = fixture();
    let project = controller.current_project_id().unwrap();
    let (_, revision, _) = controller.application_run_source().unwrap();
    let imported = controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            destination: ProjectEntryRef::Project { id: project },
            revision,
            name: "Probe.cellfn".into(),
            bytes: include_bytes!(
                "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
            )
            .to_vec(),
        },
    );
    assert!(imported.error_code.is_none(), "{imported:?}");
    settle(&mut controller);
    let session = controller.session.as_ref().unwrap();
    let (_, revision, _) = controller.application_run_source().unwrap();
    let packages = pollster::block_on(
        crate::function_library_catalog::read_project_function_catalog(
            session.as_ref(),
            project,
            revision,
            OperationContext::default(),
        ),
    )
    .unwrap();
    assert_eq!(packages.len(), 1);
    assert_eq!(
        packages[0].descriptor.package_digest,
        "sha256:dd83971ba6a1ac204b576df1caa3558e29fe8bbe7ab9193d588a8812fcb60fbd"
    );
    let entry = packages[0]
        .entries
        .iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .unwrap()
        .clone();
    let source = entry.package_source.unwrap();
    let before = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    edit(
        &mut controller,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: math::Vec2::new(220., 140.),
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
        .id;
    let begin = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    for (from, from_key, to, to_key) in [
        (begin, "then", call, "exec"),
        (call, "completed", print, "exec"),
    ] {
        let from_pin = static_pin(&controller, from, from_key);
        let to_pin = static_pin(&controller, to, to_key);
        edit(
            &mut controller,
            BlueprintEditKind::Connect {
                from_node: from,
                from_pin,
                to_node: to,
                to_pin,
            },
        );
    }
    for (key, value) in [("a", 10.), ("b", 20.), ("t", 0.25)] {
        let port = derive_port_id(
            entry.library.namespace,
            "lerp",
            CallablePortRole::Input,
            key,
        )
        .unwrap();
        set_library_input(&mut controller, call, port, Some(value));
    }
    let output = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Output,
        "result",
    )
    .unwrap();
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(call)
        .unwrap();
    let index = node
        .dynamic_pins
        .iter()
        .position(|pin| pin.port == Some(output))
        .unwrap();
    let from_pin = node.pin_id(index).unwrap();
    let to_pin = static_pin(&controller, print, "value");
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: call,
            from_pin,
            to_node: print,
            to_pin,
        },
    );
    assert!(
        prepare_external_program(&controller, asset, false)
            .err()
            .unwrap()
            .contains("批准")
    );
    let prepared = prepare_external_program(&controller, asset, true).unwrap();
    assert!(!prepared.function_libraries.is_empty());
    assert_eq!(execute_external_program(prepared), vec!["12.5"]);
    let graph = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    settle(&mut controller);
    drop(controller);
    let mut reopened = ProjectController::new();
    let opened = reopened.open_project(ProjectSelection::NativePath(
        directory
            .path()
            .join("Blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle(&mut reopened);
    let opening = reopened.open_document(project, asset);
    assert!(opening.error_code.is_none(), "{}", opening.status);
    settle(&mut reopened);
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        graph
    );
    let snapshot = reopened.blueprint_snapshot().unwrap();
    let author = pollster::block_on(reopened.session.as_ref().unwrap().read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: snapshot.project_revision,
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let document = blueprint_editor::decode_program(&author.document.bytes).unwrap();
    assert_eq!(
        document
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports[0]
            .package_source,
        Some(source)
    );
    assert!(
        prepare_external_program(&reopened, asset, false)
            .err()
            .unwrap()
            .contains("批准")
    );
    assert_eq!(
        execute_external_program(prepare_external_program(&reopened, asset, true).unwrap()),
        vec!["12.5"]
    );
}

#[path = "function_library_capture_tests.rs"]
mod capture_tests;
