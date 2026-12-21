use super::*;

#[path = "function_library_source_tests.rs"]
mod function_library_source_tests;
#[path = "function_library_tests.rs"]
mod function_library_tests;
#[path = "sync_instance_reuse_tests.rs"]
mod sync_instance_reuse_tests;
#[path = "sync_number_business_tests.rs"]
mod sync_number_business_tests;
#[path = "sync_number_tests.rs"]
mod sync_number_tests;

fn settle(controller: &mut ProjectController) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{}", result.status);
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.document_work_pending_for_test()
            && !controller.background_read_in_flight()
            && !controller.blueprint_author_queued()
            && (controller.active_document().is_none() || controller.blueprint_snapshot().is_some())
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Blueprint task timed out: {}",
            controller.blueprint_status()
        );
        std::thread::yield_now();
    }
}
fn fixture() -> (tempfile::TempDir, ProjectController, AssetId) {
    let temp = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    let result = controller.create_project(ProjectSelection::NativePath(
        temp.path()
            .join("Blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(result.error_code.is_none(), "{}", result.status);
    settle(&mut controller);
    open_blueprint_fixture(temp, controller)
}

fn open_blueprint_fixture(
    temp: tempfile::TempDir,
    mut controller: ProjectController,
) -> (tempfile::TempDir, ProjectController, AssetId) {
    let result = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    assert!(result.error_code.is_none(), "{}", result.status);
    settle(&mut controller);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller);
    (temp, controller, asset)
}

#[test]
fn graph_switch_discards_old_view_delivery_but_consumes_accepted_author_write() {
    let (_temp, mut controller, asset) = fixture();
    if controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .is_empty()
    {
        let context = controller.blueprint_edit_context().unwrap();
        let result = controller.apply_blueprint_edit(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Text,
                position: math::Vec2::ZERO,
            },
        });
        assert!(result.error_code.is_none());
        settle(&mut controller);
    }
    let graph_a = controller.blueprint_graph_target().unwrap();
    let blueprint_editor::GraphTarget::Definition { definition, .. } = graph_a;
    semantic(
        &mut controller,
        "blueprint.definition",
        format!("behavior/{definition}"),
        "behavior.task_create",
        vec![("behavior.name", SemanticValue::Text("Graph B".into()))],
    );
    let session = controller.session.as_ref().unwrap();
    let owner = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: controller.current_project_id().unwrap(),
            asset,
            expected_project_revision: controller.blueprint_snapshot().unwrap().project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let definition_body = blueprint_editor::decode_program(&owner.document.bytes).unwrap();
    let expected_b = definition_body
        .attachment
        .inline_definition()
        .unwrap()
        .graphs
        .iter()
        .find(|g| g.name == "Graph B")
        .unwrap();
    let graph_b = blueprint_editor::GraphTarget::Definition {
        definition,
        graph: expected_b.id,
    };
    let before = controller
        .authoring.blueprint_author
        .snapshot
        .as_ref()
        .unwrap()
        .clone();
    let old_key = controller.blueprint_key().unwrap();
    let context = controller.blueprint_edit_context().unwrap();
    let node = before.document.nodes[0].id;
    let initial = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("已确认的 A 修改".into()),
        },
    });
    assert!(initial.error_code.is_none());
    assert!(controller.select_blueprint_graph_target(graph_b));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut accepted = Vec::new();
    while controller.has_pending_operation() {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            if let Some(receipt) = outcome.blueprint_submission {
                let BlueprintSubmissionResult::Accepted { before, .. } = receipt.result else {
                    panic!("the submitted edit on graph A was rejected");
                };
                accepted.push(before);
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(accepted, [context]);
    assert_eq!(controller.blueprint_graph_target(), Some(graph_b));
    controller.start_blueprint_refresh();
    settle(&mut controller);
    assert_eq!(controller.blueprint_snapshot().unwrap().graph, graph_b);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .project_revision
            .value(),
        old_key.2 + 1
    );
    assert!(controller.blueprint_applied_receipt().is_none());
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        expected_b.data
    );
    // Even a delayed successful read of A cannot install into B's view.
    controller.apply_blueprint_event(BlueprintTaskEvent::Loaded {
        key: old_key,
        session: controller.session.clone(),
        cursor: controller
            .session
            .as_ref()
            .and_then(|source| source.author_cursor().ok())
            .flatten(),
        result: Ok(before),
    });
    assert_eq!(controller.blueprint_snapshot().unwrap().graph, graph_b);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        expected_b.data
    );
    assert!(controller.select_blueprint_graph_target(old_key.3.unwrap()));
    controller.start_blueprint_refresh();
    settle(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "已确认的 A 修改"
    );
    assert_eq!(
        controller.active_document(),
        Some((asset, EditorKind::Blueprint))
    );
}
fn semantic(
    controller: &mut ProjectController,
    kind: &str,
    path: String,
    operation: &str,
    args: Vec<(&str, SemanticValue)>,
) {
    let snapshot = controller.blueprint_snapshot().unwrap();
    let command = ProjectCommand::ApplySemanticAction {
        asset: snapshot.asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: blueprint_ref(snapshot.asset, kind, path),
            operation: blueprint_name(operation),
            arguments: args
                .into_iter()
                .map(|(key, value)| (blueprint_name(key), value))
                .collect(),
            expected_revision: Some(snapshot.document_revision),
            dry_run: false,
        },
    };
    let result = controller.execute_blueprint_command(command, operation);
    assert!(result.error_code.is_none(), "{}", result.status);
    settle(controller);
}
fn create(controller: &mut ProjectController, template: blueprint_editor::NodeTemplate) -> NodeId {
    let before: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    let graph = controller.blueprint_snapshot().unwrap().graph;
    semantic(
        controller,
        "blueprint.graph",
        graph.graph_path().to_string(),
        "blueprint.node_create",
        vec![
            (
                "blueprint.node_kind",
                SemanticValue::Text(
                    blueprint_editor::BlueprintNodeRegistry::new()
                        .definition(template)
                        .kind
                        .to_string(),
                ),
            ),
            ("blueprint.position_x", SemanticValue::Number(20.)),
            ("blueprint.position_y", SemanticValue::Number(30.)),
        ],
    );
    controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .id
}
#[test]
fn author_create_move_property_delete_and_shared_undo_redo() {
    let (_temp, mut controller, _asset) = fixture();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let graph = controller.blueprint_snapshot().unwrap().graph;
    semantic(
        &mut controller,
        "blueprint.node",
        graph.node_path(node).to_string(),
        "blueprint.node_move",
        vec![
            ("blueprint.position_x", SemanticValue::Number(125.)),
            ("blueprint.position_y", SemanticValue::Number(240.)),
        ],
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position,
        math::Vec2::new(125., 240.)
    );
    semantic(
        &mut controller,
        "blueprint.node",
        graph.node_path(node).to_string(),
        "blueprint.property_set",
        vec![
            (
                "blueprint.property_name",
                SemanticValue::Text("blueprint.value".into()),
            ),
            ("blueprint.property_value", SemanticValue::Number(42.)),
        ],
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .property,
        blueprint_editor::NodeProperty::Float(42.)
    );
    semantic(
        &mut controller,
        "blueprint.node",
        graph.node_path(node).to_string(),
        "blueprint.node_delete",
        vec![],
    );
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .is_none()
    );
    let result = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(result.error_code.is_none());
    settle(&mut controller);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .is_some()
    );
    let result = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    assert!(result.error_code.is_none());
    settle(&mut controller);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .is_none()
    );
}
#[test]
fn author_connect_save_and_reopen_keeps_persistent_pin_identity() {
    let (temp, mut controller, asset) = fixture();
    let source = create(&mut controller, blueprint_editor::NodeTemplate::BeginPlay);
    let target = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    let s = controller.blueprint_snapshot().unwrap();
    let graph = s.graph;
    let from = s.document.node(source).unwrap().pin_id(0).unwrap();
    let to = s.document.node(target).unwrap().pin_id(0).unwrap();
    let target_ref = blueprint_ref(
        asset,
        "blueprint.pin",
        graph.pin_path(target, to).to_string(),
    );
    semantic(
        &mut controller,
        "blueprint.pin",
        graph.pin_path(source, from).to_string(),
        "blueprint.pin_connect",
        vec![(
            "blueprint.target_pin",
            SemanticValue::Reference(Box::new(target_ref)),
        )],
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        1
    );
    // The newly created asset also needs its project directory entry published.
    let result = controller.save_project();
    assert!(result.error_code.is_none());
    settle(&mut controller);
    assert!(!controller.blueprint_snapshot().unwrap().dirty);
    controller.close_document(asset);
    // Native read workers can retain the real Session after the command
    // receipt is consumed. Reopen only after its final owner releases the lease.
    let session_source = controller.session.as_ref().unwrap().clone();
    crate::project_controller::tests::retire_controller_for_reopen(controller, session_source);
    let mut reopened = ProjectController::new();
    let result = reopened.open_project_path_with_access(
        &temp.path().join("Blueprint.cell"),
        "重开",
        ProjectAccessMode::Writable,
    );
    assert!(result.error_code.is_none());
    settle(&mut reopened);
    reopened.open_document(reopened.current_project_id().unwrap(), asset);
    settle(&mut reopened);
    let s = reopened.blueprint_snapshot().unwrap();
    assert_eq!(s.document.connections.len(), 1);
    assert_eq!(s.document.node(source).unwrap().pin_id(0), Some(from));
}

#[test]
fn identity_bound_actions_reject_old_revision_and_other_asset() {
    let (_temp, mut controller, _asset) = fixture();
    let context = controller.blueprint_edit_context().unwrap();
    let node = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let rejected = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Delete { node },
    });
    assert_eq!(
        rejected.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))
    );
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .is_some()
    );
    let mut context = controller.blueprint_edit_context().unwrap();
    context.asset = cell_id::SystemIdGenerator.generate();
    let rejected = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Delete { node },
    });
    assert_eq!(
        rejected.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))
    );
    assert!(!controller.has_pending_operation());
}
#[test]
fn switched_document_cancels_unpublished_command_and_busy_does_not_queue() {
    let (_temp, mut controller, asset) = fixture();
    let original_nodes: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    let context = controller.blueprint_edit_context().unwrap();
    let gate = Arc::new(std::sync::Barrier::new(2));
    let worker_gate = gate.clone();
    controller.tasks = ProjectTaskHost::with_spawner(Arc::new(move |_, task| {
        let gate = worker_gate.clone();
        std::thread::spawn(move || {
            gate.wait();
            task();
        });
        Ok(())
    }));
    let action = BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: math::Vec2::ZERO,
        },
    };
    assert!(
        controller
            .apply_blueprint_edit(action.clone())
            .error_code
            .is_none()
    );
    assert_eq!(
        controller.apply_blueprint_edit(action).error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    controller.invalidate_blueprint_work();
    controller.workbench.active_document = None;
    gate.wait();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while controller.tasks.is_pending() {
        if let Some(event) = controller.tasks.poll() {
            controller.apply_task_event(event.unwrap());
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    controller.tasks = ProjectTaskHost::new();
    controller.open_document(context.project, asset);
    settle(&mut controller);
    assert_eq!(
        controller
            .blueprint_edit_context()
            .unwrap()
            .project_revision,
        context.project_revision
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        original_nodes
    );
}
#[test]
fn readonly_project_rejects_blueprint_write_before_dispatch() {
    let (temp, mut controller, asset) = fixture();
    let original_nodes: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    // The readonly reopen needs a published asset, not an unsaved session-only one.
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{}", saved.status);
    settle(&mut controller);
    assert!(!controller.has_pending_operation());
    assert!(!controller.has_pending_publication());
    assert!(!controller.blueprint_snapshot().unwrap().dirty);
    controller.close_document(asset);
    drop(controller);
    let mut controller = ProjectController::new();
    let opened = controller.open_project_path_with_access(
        &temp.path().join("Blueprint.cell"),
        "只读",
        ProjectAccessMode::ReadOnly,
    );
    assert!(opened.error_code.is_none());
    settle(&mut controller);
    controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller);
    let rejected = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: math::Vec2::ZERO,
        },
    });
    assert_eq!(
        rejected.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::ReadOnly
        ))
    );
    assert!(!controller.has_pending_operation());
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        original_nodes
    );
}

fn edit(controller: &mut ProjectController, kind: BlueprintEditKind) {
    let context = controller.blueprint_edit_context().unwrap();
    let result = controller.apply_blueprint_edit(BlueprintEditAction { context, kind });
    assert!(result.error_code.is_none(), "{}", result.status);
    settle(controller);
}

#[test]
fn multiple_selection_copy_delete_paste_and_duplicate_share_one_project_history() {
    let (_temp, mut controller, _) = fixture();
    let original_nodes: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    let a = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    let b = create(&mut controller, blueprint_editor::NodeTemplate::Boolean);
    let revision = controller.blueprint_snapshot().unwrap().document_revision;
    controller.blueprint_select_nodes(vec![a, b, a], Some(b));
    let mut selected = vec![a, b];
    selected.sort_unstable();
    assert_eq!(controller.blueprint_selected_nodes(), selected);
    assert_eq!(controller.blueprint_selected_node(), Some(b));
    let copied = controller.blueprint_copy_fragment(&[a, b]).unwrap();
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        revision
    );
    edit(
        &mut controller,
        BlueprintEditKind::DeleteMany { nodes: vec![a, b] },
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        original_nodes
    );
    assert!(controller.blueprint_selected_nodes().is_empty());
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        revision + 1
    );
    let result = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(result.error_code.is_none());
    settle(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        original_nodes.len() + 2
    );
    let result = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    assert!(result.error_code.is_none());
    settle(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        original_nodes
    );

    edit(
        &mut controller,
        BlueprintEditKind::Paste {
            payload: copied,
            offset: math::Vec2::splat(32.),
        },
    );
    let pasted = controller.blueprint_selected_nodes();
    assert_eq!(pasted.len(), 2);
    assert!(!pasted.contains(&a) && !pasted.contains(&b));
    let before = controller.blueprint_snapshot().unwrap().document_revision;
    edit(
        &mut controller,
        BlueprintEditKind::DuplicateMany {
            nodes: pasted.clone(),
            offset: math::Vec2::splat(32.),
        },
    );
    let duplicates = controller.blueprint_selected_nodes();
    assert_eq!(duplicates.len(), 2);
    assert!(duplicates.iter().all(|node| !pasted.contains(node)));
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        before + 1
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        original_nodes.len() + 4
    );
    let result = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    assert!(result.error_code.is_none());
    settle(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        original_nodes.len() + 2
    );
    assert!(pasted.iter().all(|node| {
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(*node)
            .is_some()
    }));
}

#[test]
fn multiple_selection_rejects_unknown_nodes_and_copy_retains_original_snapshot() {
    let (_temp, mut controller, _) = fixture();
    let a = create(&mut controller, blueprint_editor::NodeTemplate::Float);
    controller.blueprint_select_nodes(vec![a], Some(a));
    let unknown: NodeId = cell_id::SystemIdGenerator.generate();
    controller.blueprint_select_nodes(vec![a, unknown], Some(unknown));
    assert_eq!(controller.blueprint_selected_nodes(), vec![a]);
    assert!(controller.blueprint_copy_fragment(&[unknown]).is_err());
    let copied = controller.blueprint_copy_fragment(&[a]).unwrap();
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node: a,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(73.),
        },
    );
    edit(
        &mut controller,
        BlueprintEditKind::Paste {
            payload: copied,
            offset: math::Vec2::splat(32.),
        },
    );
    let snapshot = controller.blueprint_snapshot().unwrap();
    assert_eq!(
        snapshot.document.node(a).unwrap().property,
        blueprint_editor::NodeProperty::Float(73.)
    );
    let pasted = controller.blueprint_selected_node().unwrap();
    assert_ne!(pasted, a);
    assert_eq!(
        snapshot.document.node(pasted).unwrap().property,
        blueprint_editor::NodeProperty::Float(1.)
    );
}
#[test]
fn disconnect_and_special_properties_use_domain_transactions() {
    let (_temp, mut controller, _asset) = fixture();
    let source = create(&mut controller, blueprint_editor::NodeTemplate::BeginPlay);
    let target = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    let graph = &controller.blueprint_snapshot().unwrap().document;
    let from_pin = graph.node(source).unwrap().pin_id(0).unwrap();
    let to_pin = graph.node(target).unwrap().pin_id(0).unwrap();
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: source,
            from_pin,
            to_node: target,
            to_pin,
        },
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        1
    );
    edit(
        &mut controller,
        BlueprintEditKind::Disconnect {
            node: source,
            pin: from_pin,
        },
    );
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .is_empty()
    );
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node: target,
            name: "blueprint.duration".into(),
            value: SemanticValue::Number(6.),
        },
    );
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node: target,
            name: "blueprint.value".into(),
            value: SemanticValue::Text("Hello".into()),
        },
    );
    let graph = &controller.blueprint_snapshot().unwrap().document;
    let blueprint_editor::NodeProperty::PrintString(settings) =
        &graph.node(target).unwrap().property
    else {
        panic!("Print settings missing")
    };
    assert_eq!(settings.duration, 6.);
    assert_eq!(settings.text, "Hello");
    let format = create(&mut controller, blueprint_editor::NodeTemplate::FormatText);
    let original_pins: Vec<_> = (0..controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(format)
        .unwrap()
        .pin_count())
        .map(|index| {
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(format)
                .unwrap()
                .pin_id(index)
                .unwrap()
        })
        .collect();
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node: format,
            name: "blueprint.arguments".into(),
            value: SemanticValue::Number(3.),
        },
    );
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(format)
        .unwrap();
    assert_eq!(node.format_text_arguments, 3);
    for pin in original_pins {
        assert!(node.pin_index(pin).is_some());
    }
}

#[path = "blueprint_latency_tests.rs"]
mod latency;
