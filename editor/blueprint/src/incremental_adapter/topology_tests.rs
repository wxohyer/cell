use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn fixture() -> (AssetId, BlueprintProgramDocument, GraphTarget) {
    let mut ids = SequenceIdGenerator::new(471_000_000);
    let asset: AssetId = ids.generate();
    let document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    (asset, document, target)
}
fn request(
    asset: AssetId,
    target: GraphTarget,
    operation: &str,
    arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: graph_semantic_ref(asset.into_raw(), target),
        operation: name(operation),
        arguments,
        expected_revision: Some(0),
        dry_run: false,
    }
}
fn create(
    asset: AssetId,
    target: GraphTarget,
    template: NodeTemplate,
) -> super::super::node_insert::tests::Creation {
    super::super::node_insert::tests::contextual(
        asset,
        request(
            asset,
            target,
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text(
                        BlueprintNodeRegistry::new()
                            .definition(template)
                            .kind
                            .to_string(),
                    ),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(27.)),
                (name("blueprint.position_y"), SemanticValue::Number(53.)),
            ]),
        ),
    )
}
#[test]
fn every_template_matches_the_official_create_admission_and_roundtrips() {
    let (asset, document, target) = fixture();
    let bytes = encode_program(&document).unwrap();
    let working = open_program(asset, &bytes).unwrap().unwrap();
    let mut accepted = 0;
    for template in NodeTemplate::ALL {
        let action = create(asset, target, template);
        let full = super::super::node_insert::tests::full_creation(asset, &bytes, 0, &action);
        let typed = super::super::node_insert::tests::prepare_creation(&working, asset, 0, &action);
        if full.is_ok() {
            let prepared = typed
                .unwrap_or_else(|e| panic!("{template:?}: {e:?}"))
                .unwrap();
            let repeated =
                super::super::node_insert::tests::prepare_creation(&working, asset, 0, &action)
                    .unwrap()
                    .unwrap();
            assert_eq!(
                prepared.delta, repeated.delta,
                "{template:?} replan identity"
            );
            assert_eq!(
                super::super::node_insert::tests::apply_records(&bytes, &prepared.diff),
                full.as_ref().unwrap().bytes,
                "{template:?} complete local author records"
            );
            assert_eq!(
                super::super::node_insert::tests::apply_records(
                    &full.as_ref().unwrap().bytes,
                    &prepared.reverse_diff
                ),
                bytes,
                "{template:?} complete inverse author records"
            );
            let added = |diff: &SemanticDiff| {
                diff.changes
                    .iter()
                    .filter_map(|change| match change {
                        SemanticChange::NodeAdded { node } => Some(node.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                added(&prepared.diff),
                added(&full.as_ref().unwrap().diff),
                "{template:?} exact added Node/Pin family metadata and contained_by relations"
            );
            assert_eq!(prepared.diff, repeated.diff);
            super::super::node_insert::validate_persisted(asset, &prepared.delta).unwrap();
            let next = working.transition(&prepared.delta, false).unwrap();
            assert_eq!(
                next.encode(),
                full.as_ref().unwrap().bytes,
                "{template:?} candidate"
            );
            let decoded = decode_program(&next.encode()).unwrap();
            assert_eq!(
                decoded
                    .attachment
                    .inline_definition()
                    .unwrap()
                    .graph(document.main_graph)
                    .unwrap()
                    .nodes
                    .len(),
                2,
                "{template:?}"
            );
            let undone = next.transition(&prepared.delta, true).unwrap();
            assert_eq!(undone.encode(), bytes, "{template:?}");
            assert_eq!(
                undone.transition(&prepared.delta, false).unwrap().encode(),
                next.encode()
            );
            accepted += 1;
        } else {
            assert!(
                typed.is_err(),
                "{template:?} must preserve official rejection"
            );
        }
    }
    assert!(
        accepted >= 15,
        "ordinary templates must remain usable: {accepted}"
    );
}
#[test]
fn deletion_cleans_incident_edges_and_event_entries_and_undo_is_exact() {
    let (asset, mut document, target) = fixture();
    let definition = match &mut document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    let mut ids = SequenceIdGenerator::new(472_000_000);
    let source = NodeData::new(ids.generate(), NodeTemplate::Float);
    let sink = NodeData::new(ids.generate(), NodeTemplate::Add);
    let source_id = source.id;
    definition.graphs[0].data.connections.push(ConnectionData {
        from_node: source.id,
        from_pin: source.pins[0],
        to_node: sink.id,
        to_pin: sink.pins[0],
    });
    definition.graphs[0].data.push_node(source, [8., 12.]);
    definition.graphs[0].data.push_node(sink, [48., 12.]);
    let ready = definition.handlers[0].entry;
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let delete = request(
        asset,
        target,
        "blueprint.nodes_delete",
        BTreeMap::from([(
            name("blueprint.nodes"),
            SemanticValue::List(
                [source_id, ready]
                    .into_iter()
                    .map(|id| {
                        SemanticValue::Reference(Box::new(node_semantic_ref(
                            asset.into_raw(),
                            target,
                            id,
                        )))
                    })
                    .collect(),
            ),
        )]),
    );
    let prepared = body.prepare_action(asset, 0, &delete).unwrap().unwrap();
    let full =
        crate::program_adapter::apply(asset, &bytes, 0, &delete, &Default::default()).unwrap();
    let removed = |diff: &SemanticDiff| {
        diff.changes
            .iter()
            .filter_map(|c| match c {
                SemanticChange::NodeRemoved { target } => Some(target.clone()),
                _ => None,
            })
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(removed(&prepared.diff), removed(&full.diff));
    super::super::node_delete::validate_persisted(asset, &prepared.delta).unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    assert_eq!(next.encode(), full.bytes);
    let decoded = decode_program(&next.encode()).unwrap();
    let definition = decoded.attachment.inline_definition().unwrap();
    assert!(definition.graphs[0].data.connections.is_empty());
    assert!(definition.handlers.is_empty());
    assert!(definition.events.iter().all(|event| event.entry.is_none()));
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    // 首次保存的canonical重新打开后仍能按同一Delta撤销，而非依赖旧resident地址。
    let reopened = open_program(asset, &next.encode()).unwrap().unwrap();
    assert_eq!(
        reopened.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
}
#[test]
fn create_preserves_other_graph_overlays_and_new_nodes_accept_move_and_delete() {
    let (asset, mut document, target) = fixture();
    let mut ids = SequenceIdGenerator::new(473_000_000);
    let node = NodeData::new(ids.generate(), NodeTemplate::Float);
    let node_id = node.id;
    let definition = match &mut document.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => unreachable!(),
    };
    let other = GraphTarget::Definition {
        definition: definition.id,
        graph: ids.generate(),
    };
    let GraphTarget::Definition { graph, .. } = other;
    let mut data = GraphData {
        nodes: Vec::new(),
        connections: Vec::new(),
        presentation: Default::default(),
    };
    data.push_node(node, [0., 0.]);
    definition
        .graphs
        .push(blueprint_definition::GraphDefinition {
            id: graph,
            name: "Other".into(),
            locals: Vec::new(),
            data,
        });
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let mut movement = request(
        asset,
        other,
        "blueprint.node_move",
        BTreeMap::from([
            (name("blueprint.position_x"), SemanticValue::Number(350.)),
            (name("blueprint.position_y"), SemanticValue::Number(65.)),
        ]),
    );
    movement.target = node_semantic_ref(asset.into_raw(), other, node_id);
    let moved = body.prepare_action(asset, 0, &movement).unwrap().unwrap();
    let body = body.transition(&moved.delta, false).unwrap();
    let mut creation = create(asset, target, NodeTemplate::Float);
    creation.expected_revision = Some(1);
    let created = super::super::node_insert::tests::prepare_creation(&body, asset, 1, &creation)
        .unwrap()
        .unwrap();
    let next = body.transition(&created.delta, false).unwrap();
    let graph_view = working_definition_from_state(next.as_ref())
        .unwrap()
        .graph(other)
        .unwrap();
    assert_eq!(
        graph_view
            .node_presentation_override(node_id)
            .unwrap()
            .position,
        [350., 65.]
    );
    let node_id = working_definition_from_state(next.as_ref())
        .unwrap()
        .graph(target)
        .unwrap()
        .nodes()
        .last()
        .unwrap()
        .id;
    movement.target = node_semantic_ref(asset.into_raw(), target, node_id);
    movement.expected_revision = Some(2);
    let movement = next.prepare_action(asset, 2, &movement).unwrap().unwrap();
    let moved = next.transition(&movement.delta, false).unwrap();
    let mut deletion = request(asset, target, "blueprint.node_delete", BTreeMap::new());
    deletion.target = node_semantic_ref(asset.into_raw(), target, node_id);
    deletion.expected_revision = Some(3);
    let deleted = moved.prepare_action(asset, 3, &deletion).unwrap().unwrap();
    let absent = moved.transition(&deleted.delta, false).unwrap();
    assert!(
        working_definition_from_state(absent.as_ref())
            .unwrap()
            .graph(target)
            .unwrap()
            .node(node_id)
            .is_none()
    );
    assert_eq!(
        absent.transition(&deleted.delta, true).unwrap().encode(),
        moved.encode()
    );
    assert_eq!(
        next.transition(&created.delta, true).unwrap().encode(),
        body.encode()
    );
}
#[test]
fn topology_rejects_tampering_wrong_scope_and_stale_base() {
    let (asset, document, target) = fixture();
    let bytes = encode_program(&document).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let action = create(asset, target, NodeTemplate::Float);
    let prepared = super::super::node_insert::tests::prepare_creation(&body, asset, 0, &action)
        .unwrap()
        .unwrap();
    let mut tampered = prepared.delta.clone();
    tampered["node_insert"]["node"]["title"] = serde_json::json!("unrelated");
    // A valid title can still differ from the node reconstructed by the
    // owning creation rules. Check forward and cold inverse replay.
    super::super::node_insert::validate_persisted(asset, &tampered).unwrap();
    assert!(body.transition(&tampered, false).is_err());
    assert_eq!(body.encode(), bytes);
    let mut wrong_birth = prepared.delta.clone();
    wrong_birth["node_insert"]["node"]["id"] =
        serde_json::json!(cell_id::SystemIdGenerator.generate::<NodeId>());
    assert!(super::super::node_insert::validate_persisted(asset, &wrong_birth).is_err());
    let foreign: AssetId = cell_id::SystemIdGenerator.generate();
    assert!(super::super::node_insert::validate_persisted(foreign, &prepared.delta).is_err());
    let next = body.transition(&prepared.delta, false).unwrap();
    let reopened = open_program(asset, &next.encode()).unwrap().unwrap();
    assert!(reopened.transition(&tampered, true).is_err());
    assert_eq!(
        reopened.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    assert!(next.transition(&prepared.delta, false).is_err());
    let mut stale = action;
    stale.expected_revision = Some(9);
    assert!(super::super::node_insert::tests::prepare_creation(&body, asset, 0, &stale).is_err());
}
