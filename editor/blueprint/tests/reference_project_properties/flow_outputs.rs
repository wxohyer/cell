//! 从画布使用的作者意图进入正式分页文档，检查动态分支的身份、历史和保存。
use super::*;
use blueprint_editor::author_commands::BlueprintAuthorPlan;

async fn submit(
    session: &ProjectDocumentProjectHandle,
    asset: db::AssetId,
    edit: BlueprintEditKind,
) {
    let before = session.current_open_document(asset).unwrap();
    let program = decode_program(&before.working.encode()).unwrap();
    let definition = program.attachment.inline_definition().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: program.main_graph,
    };
    let graph = definition.graph(program.main_graph).unwrap();
    let editor = BlueprintEditor::from_graph_data(graph).unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(asset, target, &editor, edit)
        .unwrap()
        .unwrap();
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(before.baseline.document_revision()),
            dry_run: false,
        },
    };
    let receipt = session
        .execute_document_command(before.baseline, command)
        .await
        .unwrap();
    assert_eq!(
        receipt.result.status,
        ProjectCommandStatus::AcceptedInSession
    );
    session.flush_document_recovery().await.unwrap();
}

fn output_change(
    node: NodeId,
    action: &str,
    key: Option<i64>,
    label: Option<&str>,
) -> BlueprintEditKind {
    let mut fields = BTreeMap::from([(
        "flow.action".parse().unwrap(),
        SemanticValue::Text(action.into()),
    )]);
    if let Some(key) = key {
        fields.insert("flow.key".parse().unwrap(), SemanticValue::Integer(key));
    }
    if let Some(label) = label {
        fields.insert(
            "flow.value".parse().unwrap(),
            SemanticValue::Text(label.into()),
        );
    }
    BlueprintEditKind::SetProperty {
        node,
        name: "blueprint.flow_outputs".into(),
        value: SemanticValue::Object(fields),
    }
}

fn current_graph(session: &ProjectDocumentProjectHandle, asset: db::AssetId) -> GraphData {
    let current = session.current_open_document(asset).unwrap();
    let program = decode_program(&current.working.encode()).unwrap();
    program
        .attachment
        .inline_definition()
        .unwrap()
        .graph(program.main_graph)
        .unwrap()
        .clone()
}

fn template_node(graph: &GraphData, template: NodeTemplate) -> &NodeData {
    graph.nodes.iter().find(|n| n.template == template).unwrap()
}

fn pin_id(node: &NodeData, role: &str) -> BlueprintPinId {
    let index = (0..node.pin_count())
        .find(|index| node.pin(*index).unwrap().id.as_ref() == role)
        .unwrap();
    node.pins[index]
}

async fn lifecycle() {
    #[cfg(not(target_arch = "wasm32"))]
    let backend = {
        let id: ProjectCommandId = SystemIdGenerator.generate();
        let directory = std::env::temp_dir().join(format!("cell-flow-outputs-{id}"));
        std::fs::create_dir(&directory).unwrap();
        Backend { directory }
    };
    #[cfg(target_arch = "wasm32")]
    let backend = Backend::new("flow-outputs");
    let provider = backend.provider().await;
    let (session, asset) = create_paged_blueprint(&backend, &provider, "Flow outputs").await;
    let project = session.manifest().project_id;
    session.open_document(asset).await.unwrap();

    for template in [
        NodeTemplate::SwitchOnInt,
        NodeTemplate::SwitchOnString,
        NodeTemplate::DoN,
        NodeTemplate::DoOnce,
        NodeTemplate::FlipFlop,
        NodeTemplate::ForLoop,
        NodeTemplate::ForLoopWithBreak,
        NodeTemplate::Gate,
        NodeTemplate::MultiGate,
        NodeTemplate::Sequence,
        NodeTemplate::WhileLoop,
    ] {
        let create = BlueprintEditKind::Create {
            template,
            position: math::Vec2::ZERO,
        };
        submit(&session, asset, create).await;
    }
    let graph = current_graph(&session, asset);
    let switch = template_node(&graph, NodeTemplate::SwitchOnString).id;
    let gate = template_node(&graph, NodeTemplate::Gate);
    let gate_id = gate.id;
    let enter = pin_id(gate, "exec");
    for _ in 0..2 {
        submit(&session, asset, output_change(switch, "add", None, None)).await;
    }
    let graph = current_graph(&session, asset);
    let switch_node = template_node(&graph, NodeTemplate::SwitchOnString);
    let first = pin_id(switch_node, "case_0");
    let second = pin_id(switch_node, "case_1");
    for from_pin in [first, second] {
        let connect = BlueprintEditKind::Connect {
            from_node: switch,
            from_pin,
            to_node: gate_id,
            to_pin: enter,
        };
        submit(&session, asset, connect).await;
    }
    let rename = output_change(switch, "rename", Some(1), Some("继续"));
    submit(&session, asset, rename).await;
    let graph = current_graph(&session, asset);
    let switch_node = template_node(&graph, NodeTemplate::SwitchOnString);
    assert_eq!(pin_id(switch_node, "case_1"), second);
    let renamed_pin = switch_node
        .pin(switch_node.pin_index(second).unwrap())
        .unwrap();
    assert_eq!(renamed_pin.label.as_ref(), "继续");
    assert_eq!(graph.connections.len(), 2);
    let bytes = || {
        session
            .current_open_document(asset)
            .unwrap()
            .working
            .encode()
    };
    let renamed = bytes();
    for enabled in [false, true] {
        let toggle = BlueprintEditKind::SetProperty {
            node: switch,
            name: "blueprint.enabled".into(),
            value: SemanticValue::Bool(enabled),
        };
        submit(&session, asset, toggle).await;
        let toggled = current_graph(&session, asset);
        let node = template_node(&toggled, NodeTemplate::SwitchOnString);
        assert_eq!(node.enabled, enabled);
        assert_eq!(node.pins, switch_node.pins);
        assert_eq!(toggled.connections, graph.connections);
    }
    assert_eq!(bytes(), renamed);
    submit(
        &session,
        asset,
        output_change(switch, "remove", Some(0), None),
    )
    .await;
    let graph = current_graph(&session, asset);
    let switch_node = template_node(&graph, NodeTemplate::SwitchOnString);
    assert!(switch_node.pin_index(first).is_none());
    assert_eq!(pin_id(switch_node, "case_1"), second);
    let [wire] = graph.connections.as_slice() else {
        panic!("应只保留第二条分支连线");
    };
    assert_eq!(
        (wire.from_node, wire.from_pin, wire.to_node, wire.to_pin),
        (switch, second, gate_id, enter)
    );
    let deleted = bytes();
    let mut baseline = session.current_open_document(asset).unwrap().baseline;
    for (command, expected) in [
        (ProjectCommand::Undo, &renamed),
        (ProjectCommand::Redo, &deleted),
    ] {
        let receipt = session
            .execute_document_command(baseline, command)
            .await
            .unwrap();
        assert_eq!(
            receipt.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        baseline = receipt.baseline;
        assert_eq!(&bytes(), expected);
        session.flush_document_recovery().await.unwrap();
    }
    let saved = session
        .save_document_project(baseline, SystemIdGenerator.generate())
        .await
        .unwrap();
    assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
    drop(session);
    drop(provider);
    let provider = backend.provider().await;
    let reopened = provider
        .open_document_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    let author = reopened.open_document(asset).await.unwrap();
    let saved = reopened.open_saved_document(asset).await.unwrap();
    assert_eq!(author.working.encode(), deleted);
    assert_eq!(saved.working.encode(), deleted);
    drop(reopened);
    drop(provider);
    #[cfg(not(target_arch = "wasm32"))]
    std::fs::remove_dir_all(backend.directory).unwrap();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn flow_output_identity_history_and_reopen() {
    pollster::block_on(lifecycle());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn flow_output_identity_history_and_reopen() {
    lifecycle().await;
}
