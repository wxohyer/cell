//! B1 deterministic current-root reader and canonical projection regressions.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fixture() -> (AssetId, BlueprintProgramDocument, GraphTarget) {
    let mut ids = SequenceIdGenerator::new(880_100_000);
    let asset: AssetId = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let ready = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .clone();
    let a = NodeData::new(ids.generate(), NodeTemplate::Float);
    let b = NodeData::new(ids.generate(), NodeTemplate::Float);
    let add = NodeData::new(ids.generate(), NodeTemplate::Add);
    let print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    let edges = vec![
        ConnectionData {
            from_node: a.id,
            from_pin: a.pins[0],
            to_node: add.id,
            to_pin: add.pins[0],
        },
        ConnectionData {
            from_node: ready.id,
            from_pin: ready.pins[0],
            to_node: print.id,
            to_pin: print.pins[0],
        },
        ConnectionData {
            from_node: b.id,
            from_pin: b.pins[0],
            to_node: add.id,
            to_pin: add.pins[1],
        },
        ConnectionData {
            from_node: add.id,
            from_pin: add.pins[2],
            to_node: print.id,
            to_pin: print.pins[5],
        },
    ];
    for (i, node) in [a, b, add, print].into_iter().enumerate() {
        data.push_node(node, [i as f32 * 240., 80.]);
    }
    data.connections = edges;
    for index in [3usize, 0] {
        let id = ids.generate();
        data.presentation.routes.insert(
            id,
            WireRoute {
                id,
                connection: data.connections[index].clone(),
                points: vec![[-0., 0.], [12.5, -0.]],
                name: Some("路径 / quoted \"x\" \\ 😀".into()),
            },
        );
    }
    (asset, doc, target)
}
#[test]
fn linked_wire_readers_match_canonical_order_adjacency_and_routes_exactly() {
    let (asset, doc, target) = fixture();
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let working = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let original = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap();
    let indexed = working.wires.as_ref().unwrap().graph(graph);
    assert_eq!(
        indexed.connections().cloned().collect::<Vec<_>>(),
        original.connections
    );
    assert_eq!(
        indexed.head,
        original.connections.first().map(EdgeKey::from)
    );
    assert_eq!(indexed.tail, original.connections.last().map(EdgeKey::from));
    for (i, edge) in original.connections.iter().enumerate() {
        let key = EdgeKey::from(edge);
        let link = indexed.edges.get(&key).unwrap();
        assert_eq!(
            link.previous,
            i.checked_sub(1)
                .map(|p| EdgeKey::from(&original.connections[p]))
        );
        assert_eq!(
            link.next,
            original.connections.get(i + 1).map(EdgeKey::from)
        );
        assert!(
            indexed
                .outgoing
                .get(&(edge.from_node, edge.from_pin))
                .unwrap()
                .edges
                .get(&key)
                .is_some()
        );
        assert!(
            indexed
                .incoming
                .get(&(edge.to_node, edge.to_pin))
                .unwrap()
                .edges
                .get(&key)
                .is_some()
        );
    }
    assert_eq!(indexed.route_points, 4);
    assert_eq!(indexed.routes.len(), 2);
    for (id, route) in &original.presentation.routes {
        let actual = indexed.routes.get(id).unwrap();
        assert!(exact_json_eq(actual, route));
        let key = EdgeKey::from(&route.connection);
        assert_eq!(indexed.edge_route.get(&key), Some(id));
        assert_eq!(
            indexed
                .outgoing
                .get(&(key.from_node, key.from_pin))
                .unwrap()
                .route_count,
            1
        );
        assert_eq!(
            indexed
                .incoming
                .get(&(key.to_node, key.to_pin))
                .unwrap()
                .route_count,
            1
        );
    }
    let lease = working_definition_from_state(body.as_ref()).unwrap();
    let view = lease.graph(target).unwrap();
    assert_eq!(view.connection_count(), original.connections.len());
    let mut first = view.connections_iter();
    let mut copy = first.clone();
    assert_eq!(first.len(), 4);
    assert_eq!(first.next(), copy.next());
    assert_eq!(first.len(), 3);
    assert_eq!(
        first.collect::<Vec<_>>(),
        original.connections.iter().skip(1).collect::<Vec<_>>()
    );
    assert_eq!(
        copy.collect::<Vec<_>>(),
        original.connections.iter().skip(1).collect::<Vec<_>>()
    );
    let routes: BTreeMap<_, _> = view.routes_iter().map(|(id, r)| (id, r.clone())).collect();
    assert!(exact_json_eq(&routes, &original.presentation.routes));
    for id in routes.keys() {
        assert!(exact_json_eq(view.route(*id).unwrap(), &routes[id]));
    }
    assert_eq!(body.encode(), bytes);
    assert_eq!(
        lease.materialize(),
        *doc.attachment.inline_definition().unwrap()
    );
    assert!(working.is_original());
    assert!(working.wires.as_ref().unwrap().retained_native() > 0);
}
#[test]
fn node_overlay_materialization_keeps_current_wires_and_retained_byte_contract() {
    let (asset, doc, target) = fixture();
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let original = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap();
    let node = original
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Float)
        .unwrap();
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node.id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.value".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Number(42.)),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    let current = decode_program(&next.encode()).unwrap();
    let current_graph = current
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap();
    assert_eq!(current_graph.connections, original.connections);
    assert!(exact_json_eq(
        &current_graph.presentation.routes,
        &original.presentation.routes
    ));
    let lease = working_definition_from_state(next.as_ref()).unwrap();
    assert_eq!(
        lease.materialize(),
        *current.attachment.inline_definition().unwrap()
    );
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    let current_state = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let mut installed = current_state.base.document.definition().clone();
    current_state.write_current_members(&mut installed);
    current_state.apply_node_images(&mut installed);
    assert_eq!(
        installed.graph(graph).unwrap().connections,
        original.connections
    );
    assert!(exact_json_eq(
        &installed.graph(graph).unwrap().presentation.routes,
        &original.presentation.routes
    ));
    let upper = node_budget::opening_bound_after_reservation(&next.encode()).unwrap();
    assert!(next.retained_root_upper_bound().unwrap() <= upper.resident_bytes);
}
#[test]
fn non_program_roots_keep_original_wire_storage_and_no_new_budget_claim() {
    let (asset, doc, target) = fixture();
    let mut definition = doc.attachment.inline_definition().unwrap().clone();
    definition.handlers.clear();
    for event in &mut definition.events {
        event.entry = None;
    }
    let bytes = serde_json::to_vec_pretty(&definition).unwrap();
    definition.validate(DefinitionLimits::default()).unwrap();
    let embedded = open(
        asset,
        &bytes,
        Document::Definition(definition.clone()),
        Vec::new(),
        "qa.embedded-scope",
        None,
    )
    .unwrap();
    let state = embedded
        .as_any()
        .unwrap()
        .downcast_ref::<Working>()
        .unwrap();
    assert!(state.wires.is_none());
    assert!(state.base.initial_wires.is_none());
    assert!(!embedded.requires_transition_budget());
    assert!(embedded.retained_root_upper_bound().is_none());
    let view = working_definition_from_state(embedded.as_ref())
        .unwrap()
        .graph(target)
        .unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let expected = definition.graph(graph).unwrap();
    assert_eq!(
        view.connections_iter().cloned().collect::<Vec<_>>(),
        expected.connections
    );
    assert!(exact_json_eq(
        &view
            .routes_iter()
            .map(|(id, r)| (id, r.clone()))
            .collect::<BTreeMap<_, _>>(),
        &expected.presentation.routes
    ));
    assert_eq!(embedded.encode(), bytes);
}

#[test]
fn high_fanout_and_route_construction_are_explicitly_prepaid_not_final_root_only() {
    let (asset, mut doc, target) = fixture();
    let mut ids = SequenceIdGenerator::new(881_000_000);
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let data = &mut definition.graphs[0].data;
    data.connections.clear();
    data.presentation.routes.clear();
    let source = NodeData::new(ids.generate(), NodeTemplate::Float);
    let from = (source.id, source.pins[0]);
    data.push_node(source, [0., 0.]);
    for index in 0..256 {
        let target = NodeData::new(ids.generate(), NodeTemplate::Add);
        let edge = ConnectionData {
            from_node: from.0,
            from_pin: from.1,
            to_node: target.id,
            to_pin: target.pins[0],
        };
        data.push_node(target, [240., index as f32 * 180.]);
        data.connections.push(edge);
    }
    for index in (0..256).step_by(8) {
        let id = ids.generate();
        data.presentation.routes.insert(
            id,
            WireRoute {
                id,
                connection: data.connections[index].clone(),
                points: vec![[-0., 1.], [12., 14.]],
                name: Some(format!("route {index} \"quoted\" \\ 😀")),
            },
        );
    }
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let indexed = state.wires.as_ref().unwrap().graph(graph);
    assert_eq!(indexed.outgoing.get(&from).unwrap().edges.len(), 256);
    assert_eq!(indexed.outgoing.get(&from).unwrap().route_count, 32);
    let bound = node_budget::opening_bound_after_reservation(&bytes).unwrap();
    assert!(body.retained_root_upper_bound().unwrap() <= bound.resident_bytes);
    let construction = state
        .wires
        .as_ref()
        .unwrap()
        .reconstruction_upper(0, 0, 0, 0)
        .unwrap();
    assert!(
        construction.staged_bytes > construction.resident_bytes,
        "all COW writes are staged, only final roots and one nested update are resident"
    );
    assert!(construction.resident_bytes >= state.wires.as_ref().unwrap().retained_native());
    assert_eq!(body.encode(), bytes);
    println!(
        "WIRE_COLD_FANOUT edges=256 routes=32 constructor_stage={} constructor_resident={} cached_wire_retained={} root_retained={}",
        construction.staged_bytes,
        construction.resident_bytes,
        state.wires.as_ref().unwrap().retained_native(),
        body.retained_root_upper_bound().unwrap()
    );
}

#[test]
fn dense_600_node_small_float_delta_must_not_require_wire_reconstruction_peak() {
    // Current-codec QA seed only, not the formal per-node construction recipe.
    // Keep this red until a proved fixed-field preflight excludes full fallback.
    let mut ids = SequenceIdGenerator::new(882_000_000);
    let asset: AssetId = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph_id = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let definition_id = definition.id;
    let data = &mut definition.graphs[0].data;
    let number = NodeData::new(ids.generate(), NodeTemplate::Float);
    let text = NodeData::new(ids.generate(), NodeTemplate::Text);
    let number_id = number.id;
    let number_pin = number.pins[0];
    let text_id = text.id;
    let text_pin = text.pins[0];
    data.push_node(number, [0., 0.]);
    data.push_node(text, [0., 180.]);
    for index in 0..597 {
        let mut node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
        node.format_text_arguments = 4;
        let namespace = cell_id::NamespacedIdGenerator::new(*node.id.as_raw());
        node.pins = (0..node.format_text_arguments + 2)
            .map(|pin| {
                namespace.derive(format!(
                    "pin/{}",
                    blueprint_definition::node_pin(node.template, node.format_text_arguments, pin)
                        .unwrap()
                        .id
                ))
            })
            .collect();
        data.connections.push(ConnectionData {
            from_node: text_id,
            from_pin: text_pin,
            to_node: node.id,
            to_pin: node.pins[0],
        });
        for argument in 1..=4 {
            data.connections.push(ConnectionData {
                from_node: number_id,
                from_pin: number_pin,
                to_node: node.id,
                to_pin: node.pins[argument],
            });
        }
        data.push_node(
            node,
            [
                240. + (index % 25) as f32 * 240.,
                (index / 25) as f32 * 240.,
            ],
        );
    }
    assert_eq!(data.nodes.len(), 600);
    assert_eq!(data.connections.len(), 2985);
    let pins = data.nodes.iter().map(|node| node.pins.len()).sum::<usize>();
    assert!(pins < DefinitionLimits::default().ports);
    let bytes = encode_program(&doc).unwrap();
    let validated = decode_program(&bytes).unwrap();
    assert_eq!(encode_program(&validated).unwrap(), bytes);
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let target = GraphTarget::Definition {
        definition: definition_id,
        graph: graph_id,
    };
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, number_id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.value".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Number(1.25),
            ),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    super::super::COUNTS.with(|counts| counts.set((0, 0)));
    let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    assert!(
        prepared.delta.get("edit").is_some() && prepared.delta.get("topology").is_none(),
        "the existing producer is actually sparse"
    );
    assert_eq!(
        super::super::COUNTS.with(|counts| counts.get()),
        (0, 0),
        "no complete document codec on this small scalar producer"
    );
    let upper = node_budget::prepare_upper(state, &request, json_len(&request) as u64).unwrap();
    println!(
        "DENSE_SCALAR_HOT_GATE nodes=600 pins={pins} edges=2985 work={} stage={} resident={} root_retained={} doc_bytes={} actual_producer=node_delta",
        upper.work_units,
        upper.staged_bytes,
        upper.resident_bytes,
        body.retained_root_upper_bound().unwrap(),
        bytes.len()
    );
    assert!(
        upper.work_units <= 256u64 * 1024 * 1024
            && upper.staged_bytes <= 64u64 * 1024 * 1024
            && upper.resident_bytes <= 64u64 * 1024 * 1024,
        "a proved small sparse scalar edit must fit the unchanged original Hot profile"
    );
}

#[test]
fn local_fragment_edges_preserve_author_order_after_middle_restoration() {
    let (_, doc, _) = fixture();
    let data = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap();
    let mut wires = GraphWireState::cold(data).unwrap();
    let mut nodes = data.nodes.clone();
    nodes.reverse();
    let selected = nodes.iter().map(|n| n.id).collect();
    assert_eq!(
        wires.internal_connections(&nodes, &selected),
        data.connections
    );
    let key = EdgeKey::from(&data.connections[1]);
    let link = wires.edges.get(&key).unwrap().clone();
    wires.remove_edge(key).unwrap();
    let remaining: Vec<_> = data
        .connections
        .iter()
        .filter(|e| EdgeKey::from(*e) != key)
        .cloned()
        .collect();
    assert_eq!(wires.internal_connections(&nodes, &selected), remaining);
    wires
        .insert_between(&link.edge, link.previous, link.next)
        .unwrap();
    nodes.pop();
    let selected: BTreeSet<_> = nodes.iter().map(|n| n.id).collect();
    let expected: Vec<_> = data
        .connections
        .iter()
        .filter(|e| selected.contains(&e.from_node) && selected.contains(&e.to_node))
        .cloned()
        .collect();
    assert_eq!(wires.internal_connections(&nodes, &selected), expected);
}
