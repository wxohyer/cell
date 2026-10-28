use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

struct Fixture {
    asset: AssetId,
    document: BlueprintProgramDocument,
    graph: GraphTarget,
    numbers: [NodeId; 2],
    adds: [NodeId; 2],
    prints: [NodeId; 2],
    ready: NodeId,
}
fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(474_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let definition = match &mut document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let ready = definition.handlers[0].entry;
    let mut add = |template| {
        let node = NodeData::new(ids.generate(), template);
        let id = node.id;
        definition.graphs[0].data.push_node(node, [21., 37.]);
        id
    };
    let numbers = [add(NodeTemplate::Float), add(NodeTemplate::Float)];
    let adds = [add(NodeTemplate::Add), add(NodeTemplate::Add)];
    let prints = [
        add(NodeTemplate::PrintString),
        add(NodeTemplate::PrintString),
    ];
    Fixture {
        asset,
        document,
        graph,
        numbers,
        adds,
        prints,
        ready,
    }
}
fn data(f: &Fixture) -> &GraphData {
    f.document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(f.document.main_graph)
        .unwrap()
}
fn pin(f: &Fixture, node: NodeId, direction: PinDirection, kind: PinType) -> SemanticRef {
    let node = data(f).nodes.iter().find(|n| n.id == node).unwrap();
    let index = (0..node.pin_count())
        .find(|i| {
            node.pin(*i)
                .is_some_and(|p| p.direction == direction && p.data_type == kind)
        })
        .unwrap();
    pin_semantic_ref(f.asset.into_raw(), f.graph, node.id, node.pins[index])
}
fn action(
    source: SemanticRef,
    target: Option<SemanticRef>,
    revision: u64,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: source,
        operation: name(if target.is_some() {
            "blueprint.pin_connect"
        } else {
            "blueprint.pin_disconnect"
        }),
        arguments: target
            .map(|target| {
                BTreeMap::from([(
                    name("blueprint.target_pin"),
                    SemanticValue::Reference(Box::new(target)),
                )])
            })
            .unwrap_or_default(),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn open(f: &Fixture) -> Arc<dyn ProjectDomainWorkingState> {
    open_program(f.asset, &encode_program(&f.document).unwrap())
        .unwrap()
        .unwrap()
}
fn apply(
    f: &Fixture,
    body: &dyn ProjectDomainWorkingState,
    request: &SemanticActionRequest,
) -> (Arc<dyn ProjectDomainWorkingState>, ProjectDomainDeltaResult) {
    let before = body.encode();
    let revision = request.expected_revision.unwrap();
    let full =
        crate::program_adapter::apply(f.asset, &before, revision, request, &Default::default())
            .unwrap();
    let prepared = body
        .prepare_action(f.asset, revision, request)
        .unwrap()
        .unwrap();
    assert_eq!(prepared.diff, full.diff);
    assert_eq!(prepared.reverse_diff, full.reverse_diff);
    assert_eq!(
        body.prepare_action(f.asset, revision, request)
            .unwrap()
            .unwrap()
            .delta,
        prepared.delta,
        "same original request must replan wire-exact"
    );
    validate_persisted_blueprint_delta(f.asset, &prepared.delta).unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    assert_eq!(next.encode(), full.bytes);
    let cold = open_program(f.asset, &next.encode()).unwrap().unwrap();
    let undone = cold.transition(&prepared.delta, true).unwrap();
    assert_eq!(
        undone.encode(),
        before,
        "cold Undo restores exact edge order and routes"
    );
    assert_eq!(
        undone.transition(&prepared.delta, false).unwrap().encode(),
        next.encode()
    );
    (next, prepared)
}
fn graph(body: &dyn ProjectDomainWorkingState) -> GraphData {
    let document = decode_program(&body.encode()).unwrap();
    document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .clone()
}
fn connect(
    f: &Fixture,
    from: NodeId,
    to: NodeId,
    kind: PinType,
    revision: u64,
) -> SemanticActionRequest {
    action(
        pin(f, from, PinDirection::Output, kind),
        Some(pin(f, to, PinDirection::Input, kind)),
        revision,
    )
}

#[test]
fn wire_replacement_preserves_complete_diff_order_and_route_in_both_directions() {
    let mut f = fixture();
    let initial = open(&f);
    let (connected, _) = apply(
        &f,
        initial.as_ref(),
        &connect(&f, f.numbers[0], f.adds[0], PinType::Number, 0),
    );
    f.document = decode_program(&connected.encode()).unwrap();
    let mut ids = SequenceIdGenerator::new(475_000_000);
    let definition = match &mut f.document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    let edge = definition.graphs[0].data.connections[0].clone();
    let id = ids.generate();
    definition.graphs[0].data.presentation.routes.insert(
        id,
        WireRoute {
            id,
            connection: edge,
            points: vec![[40., 50.]],
            name: Some("original".into()),
        },
    );
    let body = open(&f);
    let (replaced, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.numbers[1], f.adds[0], PinType::Number, 1),
    );
    let after = graph(replaced.as_ref());
    assert_eq!(after.connections.len(), 1);
    assert_eq!(after.connections[0].from_node, f.numbers[1]);
    assert!(after.presentation.routes.is_empty());
    let (flow, _) = apply(
        &f,
        replaced.as_ref(),
        &connect(&f, f.ready, f.prints[0], PinType::Flow, 2),
    );
    let (flow_replaced, _) = apply(
        &f,
        flow.as_ref(),
        &connect(&f, f.ready, f.prints[1], PinType::Flow, 3),
    );
    let edges = graph(flow_replaced.as_ref()).connections;
    assert_eq!(edges.len(), 2);
    assert_eq!(edges[1].to_node, f.prints[1]);
    assert_eq!(edges[0].from_node, f.numbers[1]);
}

#[test]
fn wire_disconnect_data_multicast_and_flow_merge_preserves_unrelated_edges() {
    let f = fixture();
    let body = open(&f);
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.numbers[0], f.adds[0], PinType::Number, 0),
    );
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.numbers[0], f.adds[1], PinType::Number, 1),
    );
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.ready, f.prints[1], PinType::Flow, 2),
    );
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.prints[0], f.prints[1], PinType::Flow, 3),
    );
    assert_eq!(graph(body.as_ref()).connections.len(), 4);
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &action(
            pin(&f, f.numbers[0], PinDirection::Output, PinType::Number),
            None,
            4,
        ),
    );
    assert_eq!(graph(body.as_ref()).connections.len(), 2);
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &action(
            pin(&f, f.prints[1], PinDirection::Input, PinType::Flow),
            None,
            5,
        ),
    );
    assert!(graph(body.as_ref()).connections.is_empty());
}

#[test]
fn wire_noop_is_verified_zero_history_proof_and_cannot_be_persisted_or_replayed() {
    let f = fixture();
    let body = open(&f);
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.numbers[0], f.adds[0], PinType::Number, 0),
    );
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.ready, f.prints[0], PinType::Flow, 1),
    );
    let original = body.encode();
    for request in [
        connect(&f, f.numbers[0], f.adds[0], PinType::Number, 2),
        action(
            pin(&f, f.numbers[1], PinDirection::Output, PinType::Number),
            None,
            2,
        ),
    ] {
        let prepared = body.prepare_action(f.asset, 2, &request).unwrap().unwrap();
        assert!(prepared.delta.get("wire_noop").is_some());
        assert!(prepared.diff.changes.is_empty() && prepared.reverse_diff.changes.is_empty());
        assert!(
            body.is_noop_action(f.asset, 2, &request, &prepared)
                .unwrap()
        );
        assert!(validate_persisted_blueprint_delta(f.asset, &prepared.delta).is_err());
        assert!(body.transition(&prepared.delta, false).is_err());
        assert_eq!(body.encode(), original);
        let mut wrong = request;
        wrong.expected_revision = Some(3);
        assert!(body.is_noop_action(f.asset, 2, &wrong, &prepared).is_err());
    }
}

#[test]
fn wire_rejects_invalid_scopes_types_directions_and_delta_tampering_atomically() {
    let f = fixture();
    let body = open(&f);
    let original = body.encode();
    let source = pin(&f, f.numbers[0], PinDirection::Output, PinType::Number);
    let destination = pin(&f, f.adds[0], PinDirection::Input, PinType::Number);
    for request in [
        action(destination.clone(), Some(source.clone()), 0),
        action(
            source.clone(),
            Some(pin(&f, f.prints[0], PinDirection::Input, PinType::Flow)),
            0,
        ),
    ] {
        assert!(body.prepare_action(f.asset, 0, &request).is_err());
        assert_eq!(body.encode(), original);
    }
    let request = action(source, Some(destination), 0);
    let prepared = body.prepare_action(f.asset, 0, &request).unwrap().unwrap();
    let mut tampered = prepared.delta.clone();
    tampered["after"]["data"]["nodes"][1]["title"] = serde_json::json!("unrelated change");
    assert!(validate_persisted_blueprint_delta(f.asset, &tampered).is_err());
    assert!(body.transition(&tampered, false).is_err());
    let mut tampered = prepared.delta.clone();
    tampered["wire"]["target"] =
        serde_json::to_value(pin(&f, f.adds[1], PinDirection::Input, PinType::Number)).unwrap();
    assert!(validate_persisted_blueprint_delta(f.asset, &tampered).is_err());
    let next = body.transition(&prepared.delta, false).unwrap();
    assert!(next.transition(&prepared.delta, false).is_err());
    assert_eq!(body.encode(), original);
}

#[test]
fn wire_result_budget_rejects_net_growth_atomically_after_valid_replacement_planning() {
    let mut f = fixture();
    let body = open(&f);
    let (body, _) = apply(
        &f,
        body.as_ref(),
        &connect(&f, f.numbers[0], f.adds[0], PinType::Number, 0),
    );
    f.document = decode_program(&body.encode()).unwrap();
    let mut ids = SequenceIdGenerator::new(476_000_000);
    let id = ids.generate();
    let definition = match &mut f.document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    definition.graphs[0].data.presentation.comments.insert(
        id,
        CommentBox {
            id,
            title: String::new(),
            members: Vec::new(),
            color: [0.5; 4],
            position: [0., 0.],
            size: [200., 100.],
        },
    );
    let replacement = connect(&f, f.numbers[1], f.adds[0], PinType::Number, 1);
    let small = open(&f)
        .prepare_action(f.asset, 1, &replacement)
        .unwrap()
        .unwrap();
    assert!(json_len(&small.delta) <= MAX_MOVE_DELTA_BYTES);
    // 普通合法替换通过；另将原作者图置于真实4MiB增量边界。
    // 大图仍同时受pairedDiff预算约束，不假定这时所有替换均可接受。
    let length = (MAX_MOVE_DELTA_BYTES - json_len(&small.delta) - 32) / 2;
    let definition = match &mut f.document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    definition.graphs[0]
        .data
        .presentation
        .comments
        .get_mut(&id)
        .unwrap()
        .title = "x".repeat(length);
    let body = open(&f);
    let before = body.encode();
    let growth = connect(&f, f.numbers[0], f.adds[1], PinType::Number, 1);
    assert_eq!(
        body.prepare_action(f.asset, 1, &growth)
            .err()
            .expect("net growth must exceed real delta budget")
            .code,
        ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(body.encode(), before);
}
