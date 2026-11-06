use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fixture() -> (AssetId, BlueprintProgramDocument, GraphTarget, SemanticRef) {
    let mut ids = SequenceIdGenerator::new(901_000_000);
    let asset: AssetId = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let a = NodeData::new(ids.generate(), NodeTemplate::Float);
    let b = NodeData::new(ids.generate(), NodeTemplate::Float);
    let x = NodeData::new(ids.generate(), NodeTemplate::Add);
    let y = NodeData::new(ids.generate(), NodeTemplate::Add);
    let source = pin_semantic_ref(asset.into_raw(), target, a.id, a.pins[0]);
    let data = &mut definition.graphs[0].data;
    for (from, to, input) in [(&a, &x, 0), (&b, &x, 1), (&a, &y, 0)] {
        data.connections.push(ConnectionData {
            from_node: from.id,
            from_pin: from.pins[0],
            to_node: to.id,
            to_pin: to.pins[input],
        });
    }
    for (i, node) in [a, b, x, y].into_iter().enumerate() {
        data.push_node(node, [i as f32 * 240., 0.]);
    }
    for i in [0, 2] {
        let id = ids.generate();
        data.presentation.routes.insert(
            id,
            WireRoute {
                id,
                connection: data.connections[i].clone(),
                points: vec![[-0., 0.], [1., -0.]],
                name: Some("route \"字\"".into()),
            },
        );
    }
    (asset, doc, target, source)
}
fn disconnect(source: SemanticRef) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: source,
        operation: name("blueprint.pin_disconnect"),
        arguments: BTreeMap::new(),
        expected_revision: Some(0),
        dry_run: false,
    }
}
// Independent consumer of the full local author records. It knows neither the
// producer's removed runs nor its patch reducer, and reconstructs the whole DTO.
pub(crate) fn apply_records(
    doc: &BlueprintProgramDocument,
    diff: &SemanticDiff,
) -> BlueprintProgramDocument {
    let mut result = doc.clone();
    let graph = result.main_graph;
    let data = &mut result
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let mut edges: BTreeMap<EdgeKey, ConnectionData> = data
        .connections
        .iter()
        .map(|e| (EdgeKey::from(e), e.clone()))
        .collect();
    let mut links: BTreeMap<EdgeKey, (Option<EdgeKey>, Option<EdgeKey>)> = data
        .connections
        .iter()
        .enumerate()
        .map(|(i, e)| {
            (
                EdgeKey::from(e),
                (
                    i.checked_sub(1)
                        .map(|i| EdgeKey::from(&data.connections[i])),
                    data.connections.get(i + 1).map(EdgeKey::from),
                ),
            )
        })
        .collect();
    let original_count = data.connections.len();
    let mut expected_count = None;
    for change in &diff.changes {
        if let SemanticChange::RelationAdded { relation }
        | SemanticChange::RelationRemoved { relation } = change
        {
            assert_eq!(relation.kind.as_str(), "blueprint.connected_to");
            assert!(relation.label.is_none());
            let (owner, scope, _, _) = parse_pin_target(&relation.source).unwrap();
            let (other_owner, other_scope, _, _) = parse_pin_target(&relation.target).unwrap();
            assert_eq!(owner, other_owner);
            assert_eq!(scope, other_scope);
            continue;
        }
        let SemanticChange::PropertyChanged {
            target,
            property,
            before,
            after,
        } = change
        else {
            panic!("nonlocal unexpected semantic change");
        };
        if property.as_str() == "blueprint.connection_count" {
            assert!(expected_count.is_none(), "single graph counter change");
            let (
                _,
                GraphTarget::Definition {
                    graph: counter_graph,
                    ..
                },
            ) = parse_graph_target(target).unwrap();
            assert_eq!(counter_graph, graph);
            assert_eq!(before, &Some(SemanticValue::Integer(original_count as i64)));
            let Some(SemanticValue::Integer(count)) = after else {
                panic!("graph counter requires integer");
            };
            assert!(*count >= 0);
            assert_ne!(*count, original_count as i64);
            expected_count = Some(*count as usize);
            continue;
        }
        let text = after.as_ref().map(|v| {
            if let SemanticValue::Text(s) = v {
                s.as_str()
            } else {
                panic!("author record text")
            }
        });
        match property.as_str() {
            "behavior.connection_record" => {
                let (_, _, edge) =
                    crate::graph_address::parse_connection_record_target(target).unwrap();
                let key = EdgeKey::from(&edge);
                if let Some(text) = text {
                    assert_eq!(edge, serde_json::from_str::<ConnectionData>(text).unwrap());
                    edges.insert(key, edge);
                } else {
                    edges.remove(&key);
                }
            }
            "behavior.connection_order_anchor" => {
                let (_, _, edge) =
                    crate::graph_address::parse_connection_record_target(target).unwrap();
                let key = EdgeKey::from(&edge);
                if let Some(text) = text {
                    let v: serde_json::Value = serde_json::from_str(text).unwrap();
                    links.insert(
                        key,
                        (
                            serde_json::from_value(v["previous"].clone()).unwrap(),
                            serde_json::from_value(v["next"].clone()).unwrap(),
                        ),
                    );
                } else {
                    links.remove(&key);
                }
            }
            "behavior.wire_route_record" => {
                let (_, _, id) =
                    crate::graph_address::parse_wire_route_record_target(target).unwrap();
                if let Some(text) = text {
                    let route: WireRoute = serde_json::from_str(text).unwrap();
                    assert_eq!(id, route.id);
                    data.presentation.routes.insert(id, route);
                } else {
                    data.presentation.routes.remove(&id);
                }
            }
            other => panic!("nonlocal unexpected field {other}"),
        }
    }
    let mut ordered = Vec::new();
    let mut cursor = links.iter().find(|(_, v)| v.0.is_none()).map(|(k, _)| *k);
    while let Some(key) = cursor {
        assert!(ordered.len() < edges.len());
        ordered.push(edges.get(&key).unwrap().clone());
        cursor = links.get(&key).unwrap().1;
    }
    assert_eq!(ordered.len(), edges.len());
    assert_eq!(links.len(), edges.len());
    assert_eq!(expected_count.is_some(), original_count != ordered.len());
    if let Some(expected) = expected_count {
        assert_eq!(ordered.len(), expected);
    }
    data.connections = ordered;
    result
}
#[test]
fn multi_run_disconnect_matches_full_reducer_and_independent_diff_oracle_both_directions() {
    let (asset, doc, _, source) = fixture();
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = disconnect(source);
    let prepared = state
        .prepare_wire_patch(asset, 0, &request)
        .unwrap()
        .unwrap();
    let delta: WireDelta = serde_json::from_value(prepared.delta.clone()).unwrap();
    assert_eq!(delta.wire_patch.removed_runs.len(), 2);
    assert_eq!(delta.wire_patch.removed_routes.len(), 2);
    let next = state.apply_wire_patch(&delta, false).unwrap();
    let full = state.prepare_topology(asset, 0, &request).unwrap().unwrap();
    let full_delta: topology::TopologyDelta = serde_json::from_value(full.delta).unwrap();
    let full_next = state.apply_topology(&full_delta, false).unwrap();
    assert_eq!(next.encode(), full_next.encode());
    let rebuilt = apply_records(&doc, &prepared.diff);
    assert_eq!(encode_program(&rebuilt).unwrap(), next.encode());
    assert_eq!(
        encode_program(&apply_records(&rebuilt, &prepared.reverse_diff)).unwrap(),
        bytes
    );
    let undone = next.apply_wire_patch(&delta, true).unwrap();
    assert_eq!(undone.encode(), bytes);
    assert_eq!(undone.encoded_upper_bound, state.encoded_upper_bound);
    let GraphTarget::Definition { graph, .. } = delta.target().unwrap();
    assert!(
        undone
            .wires
            .as_ref()
            .unwrap()
            .graph(graph)
            .exact_contents(state.wires.as_ref().unwrap().graph(graph))
    );
    assert_eq!(next.encoded_upper_bound, next.encode().len());
    assert_eq!(
        next.indexes().payload_native(),
        state.indexes().payload_native()
    );
    let round = next
        .apply_wire_patch(&delta, true)
        .unwrap()
        .apply_wire_patch(&delta, false)
        .unwrap();
    assert_eq!(round.encode(), next.encode());
    let mut tampered = delta.clone();
    tampered.wire_patch.removed_runs.pop();
    assert!(state.apply_wire_patch(&tampered, false).is_err());
    let mut tampered = delta.clone();
    tampered.wire_patch.removed_routes[0].points[0][0] = 0.;
    assert!(state.apply_wire_patch(&tampered, false).is_err());
    let mut tampered = delta.clone();
    tampered.wire_patch.removed_runs[0].left =
        Some(EdgeKey::from(&tampered.wire_patch.removed_runs[0].edges[0]));
    assert!(state.apply_wire_patch(&tampered, false).is_err());
}
#[test]
fn strict_required_nulls_unknowns_and_noncanonical_undo_are_preserved() {
    let (asset, doc, _, source) = fixture();
    let canonical = encode_program(&doc).unwrap();
    let mut bytes = b" \n".to_vec();
    bytes.extend_from_slice(&canonical);
    bytes.extend_from_slice(b"\n ");
    bytes.extend(std::iter::repeat_n(b' ', 16 * 1024));
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    assert!(state.encode().len() <= state.encoded_size_upper_bound());
    assert!(bytes.len() > state.encoded_upper_bound);
    let delta = state
        .plan_wire(asset, 0, &disconnect(source))
        .unwrap()
        .unwrap();
    let value = serde_json::to_value(&delta).unwrap();
    for field in ["target", "inserted"] {
        let mut missing = value.clone();
        missing["wire_patch"].as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<WireDelta>(missing).is_err());
    }
    for field in ["left", "right"] {
        let mut missing = value.clone();
        missing["wire_patch"]["removed_runs"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(serde_json::from_value::<WireDelta>(missing).is_err());
    }
    let mut unknown = value;
    unknown["wire_patch"]["extra"] = serde_json::json!(true);
    assert!(serde_json::from_value::<WireDelta>(unknown).is_err());
    let next = state.apply_wire_patch(&delta, false).unwrap();
    assert!(next.encode().len() <= next.encoded_size_upper_bound());
    let undone = next.apply_wire_patch(&delta, true).unwrap();
    assert!(undone.encode().len() <= undone.encoded_size_upper_bound());
    assert_eq!(undone.encode(), bytes);
}
#[test]
fn duplicate_connect_is_zero_change_and_deleted_tuple_reconnects_at_tail() {
    let (asset, doc, target, source) = fixture();
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let edge = state
        .wires
        .as_ref()
        .unwrap()
        .graph(graph)
        .connections()
        .next()
        .unwrap()
        .clone();
    let connect = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: source.clone(),
        operation: name("blueprint.pin_connect"),
        arguments: BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(pin_semantic_ref(
                asset.into_raw(),
                target,
                edge.to_node,
                edge.to_pin,
            ))),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let noop = state.plan_wire(asset, 0, &connect).unwrap().unwrap();
    assert!(noop.is_noop());
    let nooped = state.apply_wire_patch(&noop, false).unwrap();
    assert!(
        nooped
            .wires
            .as_ref()
            .unwrap()
            .shares_root(state.wires.as_ref().unwrap())
    );
    let result = state
        .prepare_wire_patch(asset, 0, &connect)
        .unwrap()
        .unwrap();
    assert!(result.diff.changes.is_empty());
    assert!(result.reverse_diff.changes.is_empty());
    let removed = state
        .plan_wire(asset, 0, &disconnect(source))
        .unwrap()
        .unwrap();
    let next = state.apply_wire_patch(&removed, false).unwrap();
    let inserted = next.plan_wire(asset, 0, &connect).unwrap().unwrap();
    let after = next.apply_wire_patch(&inserted, false).unwrap();
    assert_eq!(
        after
            .wires
            .as_ref()
            .unwrap()
            .graph(graph)
            .connections()
            .last(),
        Some(&edge)
    );
    assert_eq!(
        after.apply_wire_patch(&inserted, true).unwrap().encode(),
        next.encode()
    );
}

#[test]
fn reverse_unknown_graph_returns_invalid_request_without_panicking() {
    let (asset, doc, target, source) = fixture();
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let mut delta = state
        .plan_wire(asset, 0, &disconnect(source))
        .unwrap()
        .unwrap();
    let GraphTarget::Definition { definition, .. } = target;
    let unknown = GraphTarget::Definition {
        definition,
        graph: cell_id::SystemIdGenerator.generate(),
    };
    let (_, _, node, pin) = parse_pin_target(&delta.wire_patch.source.reference).unwrap();
    delta.graph = graph_semantic_ref(asset.into_raw(), unknown);
    delta.wire_patch.source.reference = pin_semantic_ref(asset.into_raw(), unknown, node, pin);
    delta.wire_patch.request.target = delta.wire_patch.source.reference.clone();
    delta.validate_shape().unwrap();
    for reverse in [false, true] {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.apply_wire_patch(&delta, reverse)
        }));
        assert!(
            result.is_ok(),
            "untrusted unknown graph must not reach internal expect"
        );
        let error = result.unwrap().err().expect("unknown graph must fail");
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
    }
}

#[test]
fn complete_scope_and_witness_tampering_rejects_without_mutating_the_source() {
    let (asset, doc, target, source) = fixture();
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = disconnect(source.clone());
    let original = state.plan_wire(asset, 0, &request).unwrap().unwrap();
    let (owner, _, node, pin) = parse_pin_target(&source).unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let mut ids = SequenceIdGenerator::new(904_000_000);
    let foreign_asset: AssetId = ids.generate();
    for reference in [
        pin_semantic_ref(foreign_asset.into_raw(), target, node, pin),
        pin_semantic_ref(
            owner,
            GraphTarget::Definition {
                definition: ids.generate(),
                graph,
            },
            node,
            pin,
        ),
    ] {
        let mut request = request.clone();
        request.target = reference;
        assert!(state.plan_wire(asset, 0, &request).is_err());
        assert_eq!(state.encode(), bytes);
    }
    let next = state.apply_wire_patch(&original, false).unwrap();
    for mut delta in [original.clone(), original.clone()] {
        delta.wire_patch.source.direction = PinDirection::Input;
        assert!(state.apply_wire_patch(&delta, false).is_err());
        assert!(next.apply_wire_patch(&delta, true).is_err());
        delta.wire_patch.source.direction = original.wire_patch.source.direction;
        delta.wire_patch.source.data_type = PinType::Boolean;
        assert!(state.apply_wire_patch(&delta, false).is_err());
        assert!(next.apply_wire_patch(&delta, true).is_err());
    }
    let mut omitted = original.clone();
    omitted.wire_patch.removed_routes.pop();
    assert!(state.apply_wire_patch(&omitted, false).is_err());
    let raw = serde_json::to_string(&original).unwrap();
    let duplicate = raw.replacen(
        "\"schema_version\":1",
        "\"schema_version\":1,\"schema_version\":1",
        1,
    );
    assert_ne!(raw, duplicate);
    assert!(serde_json::from_str::<WireDelta>(&duplicate).is_err());
    assert_eq!(state.encode(), bytes);
}

#[test]
fn high_degree_closure_is_prepaid_by_cached_size_and_real_map_paths() {
    for count in [1usize, 32, 128] {
        let mut ids = SequenceIdGenerator::new(905_000_000);
        let asset: AssetId = ids.generate();
        let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let data = &mut definition.graphs[0].data;
        let source = NodeData::new(ids.generate(), NodeTemplate::Float);
        let source_id = source.id;
        let pin = source.pins[0];
        data.push_node(source, [0., 0.]);
        for i in 0..count {
            let node = NodeData::new(ids.generate(), NodeTemplate::Add);
            let edge = ConnectionData {
                from_node: source_id,
                from_pin: pin,
                to_node: node.id,
                to_pin: node.pins[0],
            };
            data.push_node(node, [240., i as f32 * 120.]);
            data.connections.push(edge.clone());
            if i % 2 == 0 {
                let id = ids.generate();
                data.presentation.routes.insert(
                    id,
                    WireRoute {
                        id,
                        connection: edge,
                        points: vec![[-0., 0.], [12.5, -0.]],
                        name: Some("cached route".repeat(8)),
                    },
                );
            }
        }
        let body = open_program(asset, &encode_program(&doc).unwrap())
            .unwrap()
            .unwrap();
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let request = disconnect(pin_semantic_ref(asset.into_raw(), target, source_id, pin));
        let wire = json_len(&request) as u64;
        let upper = state.wire_prepare_upper(&request, wire).unwrap().unwrap();
        assert_eq!(upper.removed, count);
        assert_eq!(upper.routes, count.div_ceil(2));
        assert_eq!(upper.type_comparison_native, 0);
        let prepared = state
            .prepare_wire_patch(asset, 0, &request)
            .unwrap()
            .unwrap();
        let delta: WireDelta = serde_json::from_value(prepared.delta.clone()).unwrap();
        if count == 128 {
            let mut tiny = delta.clone();
            tiny.wire_patch.removed_runs.clear();
            tiny.wire_patch.removed_routes.clear();
            for reverse in [false, true] {
                PLAN_ENUMERATED_EDGES.with(|n| n.set(0));
                let paid = state.wire_transition_upper(&tiny, reverse).unwrap();
                assert_eq!(
                    PLAN_ENUMERATED_EDGES.with(|n| n.get()),
                    0,
                    "fee query must not enumerate actual adjacency"
                );
                assert!(paid.removed >= count);
                assert!(paid.routes >= count.div_ceil(2));
                assert!(
                    paid.route_work > 0,
                    "small frozen payload cannot erase current route work"
                );
                assert!(state.apply_wire_patch(&tiny, reverse).is_err());
                assert!(
                    PLAN_ENUMERATED_EDGES.with(|n| n.get()) >= count,
                    "this malformed payload really reaches a large request replan"
                );
            }
        }
        let next = state.apply_wire_patch(&delta, false).unwrap();
        assert!(upper.paths.branch_allocations >= next.collection_edit_stats.branch_nodes_created);
        // Removal reports a replaced entry but allocates no new V Arc. The
        // owner branch count and full returned native payload are the distinct
        // allocation observations, rather than treating removal as a new V.
        let actual_result = node_budget::sum(&[
            node_budget::native(&prepared.delta, true).unwrap(),
            node_budget::native(&prepared.diff, true).unwrap(),
            node_budget::native(&prepared.reverse_diff, true).unwrap(),
        ])
        .unwrap();
        assert!(
            upper.bound.resident_bytes >= actual_result,
            "returned complete delta + paired Diff must be prepaid"
        );
        let replay = next.wire_transition_upper(&delta, true).unwrap();
        let restored = next.apply_wire_patch(&delta, true).unwrap();
        assert!(
            replay.paths.branch_allocations >= restored.collection_edit_stats.branch_nodes_created
        );
        assert_eq!(restored.encode(), state.encode());
        let materialized = working_definition_from_state(&next).unwrap().materialize();
        let rebuilt = node_insert::NodeIndexes::cold(&materialized).unwrap();
        for row in &materialized.graphs {
            for node in &row.data.nodes {
                assert_eq!(
                    next.indexes().reference_count((row.id, node.id)),
                    rebuilt.reference_count((row.id, node.id))
                );
                for (index, pin) in node.pins.iter().enumerate() {
                    assert_eq!(
                        next.indexes().live_pin_position((row.id, node.id), *pin),
                        Some(index)
                    );
                }
            }
        }
        assert!(
            next.wires
                .as_ref()
                .unwrap()
                .graph(graph)
                .connections()
                .next()
                .is_none()
        );
        println!(
            "WIRE_FEE count={count} routes={} stage={} resident={} actual_result={} branches_upper={} branches_actual={} replay_stage={}",
            upper.routes,
            upper.bound.staged_bytes,
            upper.bound.resident_bytes,
            actual_result,
            upper.paths.branch_allocations,
            next.collection_edit_stats.branch_nodes_created,
            replay.bound.staged_bytes
        );
    }
}

#[test]
fn flow_replacement_matches_full_reducer_and_does_not_change_connection_count() {
    let (asset, mut doc, target, _) = fixture();
    let mut ids = SequenceIdGenerator::new(906_000_000);
    let GraphTarget::Definition { graph, .. } = target;
    let data = &mut doc.attachment.inline_definition_mut().unwrap().graphs[0].data;
    let ready = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .clone();
    let a = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    let b = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    let edge = ConnectionData {
        from_node: ready.id,
        from_pin: ready.pins[0],
        to_node: a.id,
        to_pin: a.pins[0],
    };
    let to = (b.id, b.pins[0]);
    data.push_node(a, [480., 0.]);
    data.push_node(b, [720., 0.]);
    data.connections.insert(1, edge.clone());
    let id = ids.generate();
    data.presentation.routes.insert(
        id,
        WireRoute {
            id,
            connection: edge,
            points: vec![[-0., 1.]],
            name: None,
        },
    );
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: pin_semantic_ref(asset.into_raw(), target, ready.id, ready.pins[0]),
        operation: name("blueprint.pin_connect"),
        arguments: BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(pin_semantic_ref(
                asset.into_raw(),
                target,
                to.0,
                to.1,
            ))),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let upper = state
        .wire_prepare_upper(&request, json_len(&request) as u64)
        .unwrap()
        .unwrap();
    assert_eq!(upper.removed, 1);
    assert_eq!(upper.routes, 1);
    let prepared = state
        .prepare_wire_patch(asset, 0, &request)
        .unwrap()
        .unwrap();
    let delta: WireDelta = serde_json::from_value(prepared.delta.clone()).unwrap();
    let next = state.apply_wire_patch(&delta, false).unwrap();
    let full = state.prepare_topology(asset, 0, &request).unwrap().unwrap();
    let full_delta: topology::TopologyDelta = serde_json::from_value(full.delta).unwrap();
    assert_eq!(
        next.encode(),
        state.apply_topology(&full_delta, false).unwrap().encode()
    );
    assert!(!prepared.diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged{property,..}if property.as_str()=="blueprint.connection_count")));
    assert_eq!(
        encode_program(&apply_records(&doc, &prepared.diff)).unwrap(),
        next.encode()
    );
    assert_eq!(next.apply_wire_patch(&delta, true).unwrap().encode(), bytes);
    assert_eq!(
        next.wires
            .as_ref()
            .unwrap()
            .graph(graph)
            .connections()
            .last()
            .unwrap()
            .to_node,
        to.0
    );
    let mut missing = prepared.delta;
    missing["wire_patch"]["inserted"]
        .as_object_mut()
        .unwrap()
        .remove("previous");
    assert!(serde_json::from_value::<WireDelta>(missing).is_err());
    let mut forged = delta.clone();
    forged.wire_patch.target.as_mut().unwrap().data_type = PinType::Boolean;
    assert!(state.apply_wire_patch(&forged, false).is_err());
}

#[test]
fn library_pin_admission_preserves_shared_shape_and_exact_source_contract() {
    use blueprint_definition::{
        LibraryImport, StructFieldDeclaration, TypeDeclaration, TypeDeclarationKind,
    };
    use function_library_contract::{
        CallableIdentity, ExactCallableRef, ImplementationRef, LibrarySpec, LibraryTarget,
    };
    let mut ids = SequenceIdGenerator::new(907_000_000);
    let asset: AssetId = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let type_id = ids.generate();
    let field = ids.generate();
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.types = vec![TypeDeclaration {
        id: type_id,
        name: "WireRecord".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![StructFieldDeclaration {
                numeric: None,
                id: field,
                name: "value".into(),
                data_type: PinType::Number,
            }],
        },
    }];
    library.validate(Default::default()).unwrap();
    let function = &library.functions[0];
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: function.id.clone(),
            contract_version: function.version.clone(),
            contract_digest: cell_blueprint_function::contract_digest(&library, &function.id)
                .unwrap(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "wire-qa-a".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let a = ids.generate();
    let b = ids.generate();
    let mut other = reference.clone();
    if let ImplementationRef::Builtin {
        implementation_release,
        ..
    } = &mut other.implementation
    {
        *implementation_release = "wire-qa-b".into();
    }
    definition.library_imports = vec![
        LibraryImport {
            reference_owner: None,
            id: a,
            library: library.clone(),
            callables: vec![reference],
            package_source: None,
        },
        LibraryImport {
            reference_owner: None,
            id: b,
            library,
            callables: vec![other],
            package_source: None,
        },
    ];
    let ty_a = PinType::LibraryType { import: a, type_id };
    let ty_b = PinType::LibraryType { import: b, type_id };
    let va = ids.generate();
    let vb = ids.generate();
    for (id, name, ty) in [(va, "a", ty_a), (vb, "b", ty_b)] {
        definition.variables.push(VariableDeclaration {
            id,
            name: name.into(),
            data_type: ty,
            default: AuthorValue::Struct {
                ty,
                fields: BTreeMap::from([(field, AuthorValue::Number(1.))]),
            },
        });
    }
    let mut nodes = Vec::new();
    for (template, variable) in [
        (NodeTemplate::GetVariable, va),
        (NodeTemplate::SetVariable, va),
        (NodeTemplate::SetVariable, vb),
    ] {
        let mut node = NodeData::new(ids.generate(), template);
        node.property = NodeProperty::Variable(Some(variable));
        node.dynamic_pins =
            blueprint_definition::node_signature(definition, graph, &node, &[]).unwrap();
        node.pins = node.dynamic_pins.iter().map(|_| ids.generate()).collect();
        nodes.push(node);
    }
    let from = (nodes[0].id, nodes[0].pins[0]);
    let good = (nodes[1].id, nodes[1].pins[1]);
    let bad = (nodes[2].id, nodes[2].pins[1]);
    for (i, node) in nodes.into_iter().enumerate() {
        definition.graphs[0]
            .data
            .push_node(node, [i as f32 * 240., 0.]);
    }
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: pin_semantic_ref(asset.into_raw(), target, from.0, from.1),
        operation: name("blueprint.pin_connect"),
        arguments: BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(pin_semantic_ref(
                asset.into_raw(),
                target,
                good.0,
                good.1,
            ))),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let upper = state
        .wire_prepare_upper(&request, json_len(&request) as u64)
        .unwrap()
        .unwrap();
    assert!(upper.type_comparison_native > 0);
    let prepared = state
        .prepare_wire_patch(asset, 0, &request)
        .unwrap()
        .unwrap();
    let delta: WireDelta = serde_json::from_value(prepared.delta).unwrap();
    let next = state.apply_wire_patch(&delta, false).unwrap();
    assert_eq!(next.apply_wire_patch(&delta, true).unwrap().encode(), bytes);
    let mut foreign = request.clone();
    foreign.arguments.insert(
        name("blueprint.target_pin"),
        SemanticValue::Reference(Box::new(pin_semantic_ref(
            asset.into_raw(),
            target,
            bad.0,
            bad.1,
        ))),
    );
    assert!(
        !state
            .base
            .document
            .definition()
            .pin_types_compatible(ty_b, ty_a)
    );
    assert!(!ty_b.accepts(ty_a));
    assert!(state.plan_wire(asset, 0, &foreign).is_err());
    let mut primitive = delta.clone();
    primitive.wire_patch.source.data_type = PinType::Number;
    primitive.wire_patch.target.as_mut().unwrap().data_type = PinType::Number;
    PLAN_ENUMERATED_EDGES.with(|n| n.set(0));
    let actual_type_fee = state.wire_transition_upper(&primitive, false).unwrap();
    assert_eq!(PLAN_ENUMERATED_EDGES.with(|n| n.get()), 0);
    assert_eq!(
        actual_type_fee.type_comparison_native,
        upper.type_comparison_native
    );
    assert!(
        actual_type_fee.type_comparison_native > 0,
        "self-reported primitive witnesses cannot avoid actual Library lookup allocation"
    );
    assert!(state.apply_wire_patch(&primitive, false).is_err());
    let mut witness = delta.clone();
    witness.wire_patch.source.data_type = ty_b;
    assert!(state.apply_wire_patch(&witness, false).is_err());
    assert!(next.apply_wire_patch(&witness, true).is_err());
    println!(
        "WIRE_LIBRARY_FEE type_native={} stage={} work={}",
        upper.type_comparison_native, upper.bound.staged_bytes, upper.bound.work_units
    );
}

#[test]
fn fee_pin_lookup_uses_the_current_singular_pin_address_contract() {
    let (asset, doc, target, source) = fixture();
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    for (_, image) in state.node_tables.get(&graph).unwrap().iter() {
        for (index, pin) in image.node.pins.iter().enumerate() {
            let reference = pin_semantic_ref(asset.into_raw(), target, image.node.id, *pin);
            assert_eq!(fee_pin(&reference), Some((graph, image.node.id, *pin)));
            assert_eq!(
                state
                    .indexes()
                    .live_pin_position((graph, image.node.id), *pin),
                Some(index)
            );
            assert_eq!(
                state.fee_pin_definition((graph, image.node.id, *pin)),
                image.node.pin(index)
            );
        }
    }
    let mut plural = source;
    if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &mut plural.identity {
        *path =
            cell_semantics::SemanticPath::new(path.as_str().replace("/pin/", "/pins/")).unwrap();
    }
    assert!(fee_pin(&plural).is_none());
    assert!(state.wire_prepare_upper(&disconnect(plural), 512).is_err());
}

#[test]
fn escaped_route_names_prepay_each_real_serializer_pass_and_native_route_walk() {
    let (asset, mut doc, _, source) = fixture();
    for route in doc.attachment.inline_definition_mut().unwrap().graphs[0]
        .data
        .presentation
        .routes
        .values_mut()
    {
        route.name = Some("\0\u{1}\n\"\\".repeat(4096));
    }
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = disconnect(source);
    let key = fee_pin(&request.target).unwrap();
    let adjacency = state
        .wires
        .as_ref()
        .unwrap()
        .graph(key.0)
        .outgoing
        .get(&(key.1, key.2))
        .unwrap();
    let route_wire = adjacency.route_encoded_bytes as u64;
    let route_native = adjacency.route_native_bytes;
    let routes = adjacency.route_count;
    let upper = state
        .wire_prepare_upper(&request, json_len(&request) as u64)
        .unwrap()
        .unwrap();
    assert_eq!(
        upper.route_work,
        18 * route_wire + 10 * route_native + 4 * routes as u64
    );
    node_budget::reset_json_output_work();
    let prepared = state
        .prepare_wire_patch(asset, 0, &request)
        .unwrap()
        .unwrap();
    let observed = node_budget::json_output_work();
    assert!(
        upper.bound.work_units >= observed,
        "all observed compact/count/pretty/Diff Text JSON output must be prepaid"
    );
    let delta: WireDelta = serde_json::from_value(prepared.delta).unwrap();
    let next = state.apply_wire_patch(&delta, false).unwrap();
    let replay = next.wire_transition_upper(&delta, true).unwrap();
    node_budget::reset_json_output_work();
    let restored = next.apply_wire_patch(&delta, true).unwrap();
    let reverse_observed = node_budget::json_output_work();
    assert!(replay.bound.work_units >= reverse_observed);
    assert_eq!(restored.encode(), bytes);
    println!(
        "WIRE_ESCAPED_WORK route_native={route_native} route_wire={route_wire} routes={routes} route_pass_work={} observed_json_bytes={observed} total_prepare_work={} reverse_observed_json_bytes={reverse_observed} reverse_work={}",
        upper.route_work, upper.bound.work_units, replay.bound.work_units
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod noalloc_wire_hooks {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    std::thread_local! {static ENABLED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};static COUNT:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
    struct TrackingSystem;
    std::thread_local! {static BYTES:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
    std::thread_local! {static PEAK_MODE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};static LIVE:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};static PEAK:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
    fn live_add(bytes: usize) {
        if PEAK_MODE.try_with(|n| n.get()).unwrap_or(false) {
            let now = LIVE.with(|n| {
                let now = n.get().checked_add(bytes).expect("test live bytes");
                n.set(now);
                now
            });
            PEAK.with(|n| n.set(n.get().max(now)));
        }
    }
    fn live_remove(bytes: usize) {
        if PEAK_MODE.try_with(|n| n.get()).unwrap_or(false) {
            LIVE.with(|n| {
                n.set(
                    n.get()
                        .checked_sub(bytes)
                        .expect("measurement freed preexisting allocation"),
                )
            });
        }
    }
    fn observe(bytes: usize) {
        if ENABLED.try_with(|flag| flag.get()).unwrap_or(false) {
            let _ = COUNT.try_with(|n| n.set(n.get() + 1));
            let _ = BYTES.try_with(|n| {
                n.set(
                    n.get()
                        .checked_add(bytes)
                        .expect("test allocation byte count"),
                )
            });
        }
    }
    // The spy is present only in the Native unit-test binary. It delegates all
    // allocation semantics to System; production/Provider binaries are untouched.
    unsafe impl GlobalAlloc for TrackingSystem {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            observe(layout.size());
            live_add(layout.size());
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            observe(layout.size());
            live_add(layout.size());
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn realloc(&self, p: *mut u8, layout: Layout, new: usize) -> *mut u8 {
            observe(new);
            // Conservative moving-realloc overlap, including both buffers.
            live_add(new);
            live_remove(layout.size());
            unsafe { System.realloc(p, layout, new) }
        }
        unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
            live_remove(layout.size());
            unsafe { System.dealloc(p, layout) }
        }
    }
    #[global_allocator]
    static ALLOCATOR: TrackingSystem = TrackingSystem;
    pub(crate) fn measured<T>(f: impl FnOnce() -> T) -> (T, usize) {
        COUNT.with(|n| n.set(0));
        BYTES.with(|n| n.set(0));
        ENABLED.with(|n| n.set(true));
        let result = f();
        ENABLED.with(|n| n.set(false));
        (result, COUNT.with(|n| n.get()))
    }
    pub(crate) fn measured_allocated_bytes<T>(f: impl FnOnce() -> T) -> (T, usize, usize) {
        let (value, count) = measured(f);
        (value, count, BYTES.with(|n| n.get()))
    }
    /// Closure must borrow preexisting roots and may only free allocations it
    /// creates. All standard allocator semantics still delegate to System.
    pub(crate) fn measured_peak_bytes<T>(f: impl FnOnce() -> T) -> (T, usize, usize) {
        LIVE.with(|n| n.set(0));
        PEAK.with(|n| n.set(0));
        PEAK_MODE.with(|n| n.set(true));
        let (result, _) = measured(f);
        PEAK_MODE.with(|n| n.set(false));
        (result, PEAK.with(|n| n.get()), BYTES.with(|n| n.get()))
    }
    /// Same measurement, including live allocations owned by the returned
    /// result. The closure must preserve the borrowing/freeing rule above.
    pub(crate) fn measured_peak_retained_bytes<T>(
        f: impl FnOnce() -> T,
    ) -> (T, usize, usize, usize) {
        let (result, peak, total) = measured_peak_bytes(f);
        (result, peak, total, LIVE.with(|n| n.get()))
    }
    #[test]
    fn formal_wire_typed_and_value_preflight_do_not_allocate() {
        let (asset, doc, _, source) = fixture();
        let body = open_program(asset, &encode_program(&doc).unwrap())
            .unwrap()
            .unwrap();
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let request = disconnect(source);
        let request_bytes = json_len(&request) as u64;
        let delta = state.plan_wire(asset, 0, &request).unwrap().unwrap();
        let value = serde_json::to_value(&delta).unwrap();
        let wire = json_len(&value) as u64;
        let (prepare, allocations) =
            measured(|| node_budget::prepare_upper(state, &request, request_bytes));
        assert_eq!(
            allocations, 0,
            "typed wire hook must not serialize SemanticPath or construct owning DTOs"
        );
        assert!(prepare.is_ok());
        let (replay, allocations) =
            measured(|| node_budget::transition_upper(state, &value, wire, false));
        assert_eq!(
            allocations, 0,
            "Value hook must borrow strings and cached current shape"
        );
        assert!(replay.is_ok());
        let patch = value.get("wire_patch").unwrap();
        let view = WireFeeRequest::value(patch.get("request").unwrap()).unwrap();
        let layout = wire_value_layout(&value, patch, view).unwrap();
        assert!(layout.dto >= std::mem::size_of::<WireDelta>() as u64);
        assert!(layout.parse_scratch > 0);
        assert!(layout.path_scratch > 0);
        let decoded = decode_for_transition(asset, &value).unwrap();
        assert!(decoded.exact(&delta));
        let mut current = body;
        for reverse in [false, true] {
            let budget = current
                .transition_budget_upper_bound(&value, reverse, wire)
                .unwrap()
                .unwrap();
            let (next, peak, total, retained) = measured_peak_retained_bytes(|| {
                decode_for_transition(asset, &value)?;
                current.transition(&value, reverse)
            });
            let retained_upper = budget.retained_resident_bytes.unwrap();
            println!(
                "WIRE_TRANSITION reverse={reverse} peak={peak} cumulative={total} retained={retained} budget={budget:?}"
            );
            assert!(peak as u64 <= budget.peak.staged_bytes);
            assert!(
                retained as u64 <= retained_upper && retained_upper < budget.peak.resident_bytes
            );
            current = next.unwrap();
        }
        assert_eq!(current.encode(), encode_program(&doc).unwrap());
    }
    #[test]
    fn noop_reserves_two_prepares_and_comparison_buffers_on_all_axes() {
        let (asset, doc, _, source) = fixture();
        let body = open_program(asset, &encode_program(&doc).unwrap())
            .unwrap()
            .unwrap();
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let first = disconnect(source);
        let delta = state.plan_wire(asset, 0, &first).unwrap().unwrap();
        let next = state.apply_wire_patch(&delta, false).unwrap();
        let request = SemanticActionRequest {
            expected_revision: Some(1),
            ..first
        };
        let wire = json_len(&request) as u64;
        let (upper, allocations) = measured(|| next.wire_prepare_upper(&request, wire));
        assert_eq!(allocations, 0, "no-op sizing must remain borrowed");
        let upper = upper.unwrap().unwrap();
        let view = WireFeeRequest::typed(&request).unwrap();
        let shape = next.wire_current_shape(view, false).unwrap().unwrap();
        assert_eq!(shape.removed, 0);
        assert_eq!(shape.inserted, 0);
        let once = next
            .wire_upper_from_shape(
                shape.graph,
                0,
                0,
                0,
                0,
                0,
                view.owned_upper().unwrap(),
                wire,
                shape.pin_ref_native,
                shape.type_native,
                false,
                true,
            )
            .unwrap();
        let proof = next
            .wire_noop_proof_bytes_upper(&request, view, shape.graph)
            .unwrap();
        let buffers = 4 * proof + 256;
        assert_eq!(
            upper.bound.staged_bytes,
            2 * once.bound.staged_bytes + buffers
        );
        assert_eq!(
            upper.bound.resident_bytes,
            2 * once.bound.resident_bytes + buffers
        );
        assert_eq!(
            upper.bound.work_units,
            2 * once.bound.work_units + buffers + 3 * proof
        );
        let (result, _) = measured(|| {
            let prepared = next
                .prepare_wire_patch(asset, 1, &request)
                .unwrap()
                .unwrap();
            assert!(next.is_noop_action(asset, 1, &request, &prepared).unwrap());
            prepared
        });
        let allocated = BYTES.with(|n| n.get()) as u64;
        assert!(proof >= json_len(&result.delta) as u64);
        assert!(upper.bound.staged_bytes >= allocated);
        assert!(upper.bound.resident_bytes >= allocated);
        assert!(upper.bound.staged_bytes < 64 * 1024 * 1024);
        println!(
            "WIRE_NOOP_FEE proof_upper={proof} buffers={buffers} measured_allocated={allocated} work={} stage={} resident={}",
            upper.bound.work_units, upper.bound.staged_bytes, upper.bound.resident_bytes
        );
    }
}
#[test]
fn standalone_current_wire_variant_rejects_old_topology_and_transient_proofs() {
    use cell_project::ProjectDomainAdapter;
    let (asset, doc, _, source) = fixture();
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = disconnect(source);
    let adapter = crate::BlueprintProjectAdapter::new();
    assert_eq!(adapter.persistence_descriptor().unwrap().delta_version, 1);
    let current = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    assert!(current.delta.get("wire_patch").is_some());
    adapter
        .validate_persisted_delta(asset, PROGRAM_SCHEMA, &current.delta)
        .unwrap();
    assert!(
        validate_persisted_blueprint_delta(asset, &current.delta).is_err(),
        "Library/embedded helper must not admit standalone wire variant"
    );
    let full = state.prepare_topology(asset, 0, &request).unwrap().unwrap();
    assert!(
        adapter
            .validate_persisted_delta(asset, PROGRAM_SCHEMA, &full.delta)
            .is_err()
    );
    assert!(body.transition(&full.delta, false).is_err());
    let next = body.transition(&current.delta, false).unwrap();
    let nooped = next
        .prepare_action(
            asset,
            1,
            &SemanticActionRequest {
                expected_revision: Some(1),
                ..request
            },
        )
        .unwrap()
        .unwrap();
    assert!(nooped.delta.get("wire_noop").is_some());
    assert!(
        adapter
            .validate_persisted_delta(asset, PROGRAM_SCHEMA, &nooped.delta)
            .is_err()
    );
    assert!(next.transition(&nooped.delta, false).is_err());
}

#[test]
fn wire_local_decoder_rejects_unknown_nested_request_ref_identity_and_pin_type_fields() {
    let (asset, doc, target, source) = fixture();
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let data = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap();
    let destination = &data.connections[1];
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: source,
        operation: name("blueprint.pin_connect"),
        arguments: BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(pin_semantic_ref(
                asset.into_raw(),
                target,
                destination.to_node,
                destination.to_pin,
            ))),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let delta = state.plan_wire(asset, 0, &request).unwrap().unwrap();
    let value = serde_json::to_value(&delta).unwrap();
    validate_persisted(asset, &value).unwrap();
    for path in [
        "/graph",
        "/graph/identity",
        "/wire_patch/request",
        "/wire_patch/request/target",
        "/wire_patch/request/target/identity",
        "/wire_patch/request/arguments/blueprint.target_pin",
        "/wire_patch/request/arguments/blueprint.target_pin/value",
        "/wire_patch/request/arguments/blueprint.target_pin/value/identity",
        "/wire_patch/source/reference",
        "/wire_patch/source/reference/identity",
        "/wire_patch/target/reference",
        "/wire_patch/target/reference/identity",
    ] {
        let mut bad = value.clone();
        bad.pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unexpected".into(), serde_json::Value::Bool(true));
        assert!(
            validate_persisted(asset, &bad).is_err(),
            "strict local nested shape {path}"
        );
        assert!(
            decode_for_transition(asset, &bad).is_err(),
            "transition must share strict nested shape {path}"
        );
    }
    let mut ids = SequenceIdGenerator::new(909_000_000);
    let import: blueprint_definition::LibraryImportId = ids.generate();
    let ty: blueprint_definition::TypeId = ids.generate();
    let mut bad = value;
    bad["wire_patch"]["source"]["data_type"] = serde_json::to_value(PinType::LibraryType {
        import,
        type_id: ty,
    })
    .unwrap();
    bad["wire_patch"]["source"]["data_type"]["library_type"]
        .as_object_mut()
        .unwrap()
        .insert("unexpected".into(), serde_json::Value::Bool(true));
    assert!(
        WireDelta::deserialize(&bad).is_ok(),
        "shared enum alone would ignore the extra field"
    );
    assert!(validate_persisted(asset, &bad).is_err());
    assert!(decode_for_transition(asset, &bad).is_err());
}
