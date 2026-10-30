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
fn validate_current(asset: AssetId, value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    use cell_project::ProjectDomainAdapter;
    crate::BlueprintProjectAdapter::new()
        .validate_persisted_delta(asset, PROGRAM_SCHEMA, value)
        .map(|_| ())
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
    // Public relation/count items remain identical to the independent Full
    // reducer. Local author records independently reconstruct the whole DTO in
    // both directions; no modified state is discarded from the comparison.
    let public = |diff: &SemanticDiff| {
        let mut items:Vec<_>=diff.changes.iter().filter(|c|matches!(c,SemanticChange::RelationAdded{relation}|SemanticChange::RelationRemoved{relation} if relation.kind.as_str()=="blueprint.connected_to")||matches!(c,SemanticChange::PropertyChanged{property,..}if property.as_str()=="blueprint.connection_count")).map(|c|serde_json::to_string(c).unwrap()).collect();
        items.sort();
        items
    };
    assert_eq!(public(&prepared.diff), public(&full.diff));
    assert_eq!(public(&prepared.reverse_diff), public(&full.reverse_diff));
    let before_doc = decode_program(&before).unwrap();
    let rebuilt = crate::program_adapter::incremental::wire_patch::tests::apply_records(
        &before_doc,
        &prepared.diff,
    );
    assert_eq!(encode_program(&rebuilt).unwrap(), full.bytes);
    let restored = crate::program_adapter::incremental::wire_patch::tests::apply_records(
        &rebuilt,
        &prepared.reverse_diff,
    );
    assert_eq!(encode_program(&restored).unwrap(), before);
    assert_eq!(
        body.prepare_action(f.asset, revision, request)
            .unwrap()
            .unwrap()
            .delta,
        prepared.delta,
        "same original request must replan wire-exact"
    );
    {
        use cell_project::ProjectDomainAdapter;
        crate::BlueprintProjectAdapter::new()
            .validate_persisted_delta(f.asset, PROGRAM_SCHEMA, &prepared.delta)
            .unwrap();
    }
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
        assert!(validate_current(f.asset, &prepared.delta).is_err());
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
    assert!(
        prepared
            .delta
            .get("wire_patch")
            .is_some_and(serde_json::Value::is_object)
    );
    assert!(prepared.delta.get("after").is_none() && prepared.delta.get("before").is_none());
    let mut tampered = prepared.delta.clone();
    // WireDelta has no full node image that a payload may quietly edit. An
    // attempted unrelated-node author write is an unsupported field and must
    // be rejected by the current standalone decoder, not a legacy helper.
    tampered.get_mut("wire_patch").unwrap().as_object_mut().unwrap().insert(
        "node_changes".into(),serde_json::json!([{"target":node_semantic_ref(f.asset.into_raw(),f.graph,f.adds[1]),"title":"unrelated change"}]));
    assert!(validate_current(f.asset, &tampered).is_err());
    assert!(body.transition(&tampered, false).is_err());
    let mut tampered = prepared.delta.clone();
    assert!(
        tampered
            .get("wire_patch")
            .and_then(|p| p.get("target"))
            .and_then(|t| t.get("reference"))
            .is_some()
    );
    tampered["wire_patch"]["target"]["reference"] =
        serde_json::to_value(pin(&f, f.adds[1], PinDirection::Input, PinType::Number)).unwrap();
    assert!(validate_current(f.asset, &tampered).is_err());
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
    // Preserve the original large-text document premise. Unrelated comment
    // bytes belong to neither the local wire receipt nor its result budget.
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
    let (grown, receipt) = apply(&f, body.as_ref(), &growth);
    assert!(json_len(&receipt.delta) < MAX_MOVE_DELTA_BYTES);
    assert_eq!(
        graph(grown.as_ref())
            .presentation
            .comments
            .get(&id)
            .unwrap()
            .title
            .len(),
        length
    );
    assert_eq!(
        body.encode(),
        before,
        "successful local planning must not mutate the source"
    );

    // The negative must exceed the actual local receipt, not an untouched
    // author field: this route is in the real disconnect adjacency closure.
    let route_id = ids.generate();
    let definition = match &mut f.document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    let data = &mut definition.graphs[0].data;
    let edge = data.connections.first().unwrap().clone();
    data.presentation.routes.insert(
        route_id,
        WireRoute {
            id: route_id,
            connection: edge.clone(),
            points: vec![[-0., 0.]],
            name: Some("r".repeat(MAX_MOVE_DELTA_BYTES + 1)),
        },
    );
    let text = data
        .presentation
        .comments
        .values()
        .map(|c| c.title.len())
        .sum::<usize>()
        + data
            .presentation
            .routes
            .values()
            .map(|r| r.name.as_ref().map_or(0, String::len))
            .sum::<usize>();
    assert!(text < DefinitionLimits::default().text_bytes);
    definition.validate(DefinitionLimits::default()).unwrap();
    let bytes = encode_program(&f.document).unwrap();
    assert!(bytes.len() < 32 * 1024 * 1024);
    let body = open(&f);
    let before = body.encode();
    let disconnect = action(
        pin_semantic_ref(f.asset.into_raw(), f.graph, edge.from_node, edge.from_pin),
        None,
        1,
    );
    let error = body
        .prepare_action(f.asset, 1, &disconnect)
        .err()
        .expect("actual removed-route payload must exceed the unchanged delta budget");
    assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
    assert!(
        error.message.contains("wire delta exceeds 4MiB"),
        "unrelated input rejection is not result-budget evidence: {error:?}"
    );
    assert_eq!(body.encode(), before);
    println!(
        "WIRE_REAL_RESULT_BUDGET unrelated_comment={length} local_delta={} valid_input_body={} valid_presentation_text={text} rejected_route_name={}",
        json_len(&receipt.delta),
        bytes.len(),
        MAX_MOVE_DELTA_BYTES + 1
    );
}
