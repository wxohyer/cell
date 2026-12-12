use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn record_text(value: &Option<SemanticValue>) -> Option<&str> {
    match value {
        Some(SemanticValue::Text(v)) => Some(v),
        None => None,
        _ => panic!("record must be exact JSON text"),
    }
}

fn fixture(parameterized: bool) -> (AssetId, BlueprintProgramDocument, GraphTarget, Vec<NodeId>) {
    let mut ids = SequenceIdGenerator::new(96_410_000);
    let asset = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let d = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: d.id,
        graph,
    };
    let ready = d.handlers[0].entry;
    if parameterized {
        d.events[0].host_event = None;
        d.events[0].parameters = vec![blueprint_definition::PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Number,
        }];
        d.handlers[0].host_event = "behavior.custom".into();
        let before = d
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == ready)
            .unwrap()
            .clone();
        let signature = blueprint_definition::node_signature(d, graph, &before, &[]).unwrap();
        let node = d
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == ready)
            .unwrap();
        node.dynamic_pins = signature;
        while node.pins.len() < node.dynamic_pins.len() {
            node.pins.push(ids.generate());
        }
    }
    let data = &mut d.graphs.iter_mut().find(|g| g.id == graph).unwrap().data;
    let mut nodes = vec![ready];
    for template in [
        NodeTemplate::Float,
        NodeTemplate::Float,
        NodeTemplate::Add,
        NodeTemplate::Float,
        NodeTemplate::Add,
    ] {
        let node = NodeData::new(ids.generate(), template);
        nodes.push(node.id);
        data.push_node(node, [nodes.len() as f32 * 30., -0.]);
    }
    let edge = |from: usize, to: usize, input: usize| ConnectionData {
        from_node: nodes[from],
        from_pin: data
            .nodes
            .iter()
            .find(|n| n.id == nodes[from])
            .unwrap()
            .pins[0],
        to_node: nodes[to],
        to_pin: data.nodes.iter().find(|n| n.id == nodes[to]).unwrap().pins[input],
    };
    let a = edge(1, 3, 0);
    let b = edge(2, 3, 1);
    let c = edge(4, 5, 0);
    data.connections = vec![a, b.clone(), c];
    let route = ids.generate();
    data.presentation.routes.insert(
        route,
        WireRoute {
            id: route,
            connection: b,
            points: vec![[1., -0.], [20., 30.]],
            name: Some("exact-route".into()),
        },
    );
    let mut comment = |members: Vec<NodeId>| {
        let id = ids.generate();
        CommentBox {
            id,
            title: "comment".into(),
            position: [-0., 20.],
            size: [400., 200.],
            color: [-0., 0.2, 0.3, 1.],
            members,
        }
    };
    let a = comment(vec![nodes[2], nodes[4]]);
    let b = comment(vec![nodes[2], nodes[5]]);
    data.presentation.comments.insert(a.id, a);
    data.presentation.comments.insert(b.id, b);
    let parent = ids.generate();
    let child = ids.generate();
    let doomed = ids.generate();
    let independent = ids.generate();
    for (id, members, parent) in [
        (parent, vec![nodes[1], nodes[2], nodes[3], nodes[4]], None),
        (child, vec![nodes[1], nodes[3]], Some(parent)),
        (doomed, vec![nodes[2], nodes[4]], Some(parent)),
        (independent, vec![nodes[5]], None),
    ] {
        data.presentation.groups.insert(
            id,
            CollapsedGroup {
                id,
                title: "group".into(),
                members,
                parent,
                position: [0., 0.],
                size: [200., 100.],
            },
        );
    }
    let pin = data.nodes.iter().find(|n| n.id == nodes[2]).unwrap().pins[0];
    data.presentation.group_pins.insert(
        doomed,
        vec![GroupPin {
            node: nodes[2],
            pin,
        }],
    );
    data.presentation.group_pins.insert(independent, vec![]); // legal and unrelated; deletion still removes it.
    encode_program(&doc).unwrap();
    (asset, doc, target, nodes)
}
fn request(asset: AssetId, target: GraphTarget, nodes: &[NodeId]) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: graph_semantic_ref(asset.into_raw(), target),
        operation: name("blueprint.nodes_delete"),
        arguments: BTreeMap::from([(
            name("blueprint.nodes"),
            SemanticValue::List(
                nodes
                    .iter()
                    .map(|id| {
                        SemanticValue::Reference(Box::new(node_semantic_ref(
                            asset.into_raw(),
                            target,
                            *id,
                        )))
                    })
                    .collect(),
            ),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    }
}

/// Independent consumer of the actual local author record Diff, not DeletePatch.
/// Every before witness is compared with the original canonical DTO.
fn records(bytes: &[u8], diff: &SemanticDiff) -> Vec<u8> {
    let mut doc = decode_program(bytes).unwrap();
    let graph = doc.main_graph;
    let d = doc.attachment.inline_definition_mut().unwrap();
    let data = &mut d.graphs.iter_mut().find(|g| g.id == graph).unwrap().data;
    let mut nodes: BTreeMap<_, _> = data.nodes.iter().map(|n| (n.id, n.clone())).collect();
    let order = data.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
    let mut anchors = BTreeMap::new();
    for (i, id) in order.iter().enumerate() {
        anchors.insert(
            *id,
            (
                i.checked_sub(1).map(|i| order[i]),
                order.get(i + 1).copied(),
            ),
        );
    }
    let old_anchors = anchors.clone();
    let mut handlers: BTreeMap<_, _> = d.handlers.iter().map(|h| (h.id, h.clone())).collect();
    let ho = d.handlers.iter().map(|h| h.id).collect::<Vec<_>>();
    let mut ha = BTreeMap::new();
    for (i, id) in ho.iter().enumerate() {
        ha.insert(
            *id,
            (i.checked_sub(1).map(|i| ho[i]), ho.get(i + 1).copied()),
        );
    }
    let old_ha = ha.clone();
    for change in &diff.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before,
            after,
        } = change
        else {
            continue;
        };
        let text = record_text;
        let check = |actual: Option<String>| assert_eq!(actual.as_deref(), text(before));
        match property.as_str() {
            "behavior.node_record" => {
                let (_, _, id) = parse_node_target(target).unwrap();
                check(nodes.get(&id).map(|n| serde_json::to_string(n).unwrap()));
                if let Some(v) = text(after) {
                    nodes.insert(id, serde_json::from_str(v).unwrap());
                } else {
                    nodes.remove(&id);
                }
            }
            "behavior.node_presentation" => {
                let (_, _, id) = parse_node_target(target).unwrap();
                if before.is_some() {
                    check(Some(
                        serde_json::to_string(&data.presentation.nodes.get(&id)).unwrap(),
                    ));
                }
                if let Some(v) = text(after) {
                    let value: Option<NodePresentation> = serde_json::from_str(v).unwrap();
                    if let Some(v) = value {
                        data.presentation.nodes.insert(id, v);
                    } else {
                        data.presentation.nodes.remove(&id);
                    }
                } else {
                    data.presentation.nodes.remove(&id);
                }
            }
            "behavior.node_order_anchor" => {
                let (_, _, id) = parse_node_target(target).unwrap();
                check(
                    old_anchors
                        .get(&id)
                        .map(|(a, b)| serde_json::json!({"previous":a,"next":b}).to_string()),
                );
                if let Some(v) = text(after) {
                    let v: serde_json::Value = serde_json::from_str(v).unwrap();
                    anchors.insert(
                        id,
                        (
                            serde_json::from_value(v["previous"].clone()).unwrap(),
                            serde_json::from_value(v["next"].clone()).unwrap(),
                        ),
                    );
                } else {
                    anchors.remove(&id);
                }
            }
            "behavior.comment_record" | "behavior.group_record" => {
                let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &target.identity
                else {
                    panic!()
                };
                let id: PresentationId = path.as_str().rsplit('/').next().unwrap().parse().unwrap();
                if property.as_str() == "behavior.comment_record" {
                    check(
                        data.presentation
                            .comments
                            .get(&id)
                            .map(|v| serde_json::to_string(v).unwrap()),
                    );
                    if let Some(v) = text(after) {
                        data.presentation
                            .comments
                            .insert(id, serde_json::from_str(v).unwrap());
                    } else {
                        data.presentation.comments.remove(&id);
                    }
                } else {
                    check(
                        data.presentation
                            .groups
                            .get(&id)
                            .map(|v| serde_json::to_string(v).unwrap()),
                    );
                    if let Some(v) = text(after) {
                        data.presentation
                            .groups
                            .insert(id, serde_json::from_str(v).unwrap());
                    } else {
                        data.presentation.groups.remove(&id);
                    }
                }
            }
            "behavior.group_pins_record" => {
                let (_, _, id) =
                    crate::graph_address::parse_group_pins_record_target(target).unwrap();
                check(
                    data.presentation
                        .group_pins
                        .get(&id)
                        .map(|v| serde_json::to_string(v).unwrap()),
                );
                if let Some(v) = text(after) {
                    data.presentation
                        .group_pins
                        .insert(id, serde_json::from_str(v).unwrap());
                } else {
                    data.presentation.group_pins.remove(&id);
                }
            }
            "behavior.connection_record" => {
                let (_, _, edge) =
                    crate::graph_address::parse_connection_record_target(target).unwrap();
                check(
                    data.connections
                        .iter()
                        .find(|e| **e == edge)
                        .map(|v| serde_json::to_string(v).unwrap()),
                );
                if after.is_none() {
                    data.connections.retain(|e| *e != edge);
                } else if !data.connections.contains(&edge) {
                    data.connections.push(edge);
                }
            }
            "behavior.wire_route_record" => {
                let (_, _, id) =
                    crate::graph_address::parse_wire_route_record_target(target).unwrap();
                check(
                    data.presentation
                        .routes
                        .get(&id)
                        .map(|v| serde_json::to_string(v).unwrap()),
                );
                if let Some(v) = text(after) {
                    data.presentation
                        .routes
                        .insert(id, serde_json::from_str(v).unwrap());
                } else {
                    data.presentation.routes.remove(&id);
                }
            }
            "behavior.event_record" => {
                let v: EventDeclaration = serde_json::from_str(text(after).unwrap()).unwrap();
                let event = d.events.iter_mut().find(|e| e.id == v.id).unwrap();
                check(Some(serde_json::to_string(event).unwrap()));
                *event = v;
            }
            "behavior.handler_record" => {
                let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &target.identity
                else {
                    panic!()
                };
                let id: HandlerId = path.as_str().rsplit('/').next().unwrap().parse().unwrap();
                check(handlers.get(&id).map(|v| serde_json::to_string(v).unwrap()));
                if let Some(v) = text(after) {
                    handlers.insert(id, serde_json::from_str(v).unwrap());
                } else {
                    handlers.remove(&id);
                }
            }
            "behavior.handler_order_anchor" => {
                let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &target.identity
                else {
                    panic!()
                };
                let id: HandlerId = path.as_str().rsplit('/').next().unwrap().parse().unwrap();
                check(
                    old_ha
                        .get(&id)
                        .map(|(a, b)| serde_json::json!({"previous":a,"next":b}).to_string()),
                );
                if let Some(v) = text(after) {
                    let v: serde_json::Value = serde_json::from_str(v).unwrap();
                    ha.insert(
                        id,
                        (
                            serde_json::from_value(v["previous"].clone()).unwrap(),
                            serde_json::from_value(v["next"].clone()).unwrap(),
                        ),
                    );
                } else {
                    ha.remove(&id);
                }
            }
            _ => {}
        }
    }
    fn chain<K: Copy + Ord, V>(
        mut values: BTreeMap<K, V>,
        anchors: BTreeMap<K, (Option<K>, Option<K>)>,
    ) -> Vec<V> {
        let mut out = Vec::new();
        let mut next = anchors.iter().find(|(_, v)| v.0.is_none()).map(|(k, _)| *k);
        while let Some(id) = next {
            next = anchors[&id].1;
            out.push(values.remove(&id).expect("order cannot repeat"));
        }
        assert!(values.is_empty());
        out
    }
    data.nodes = chain(nodes, anchors);
    d.handlers = chain(handlers, ha);
    // Connection order has its own exact anchors; reconstruct from that record map.
    let original = decode_program(bytes).unwrap();
    let od = &original
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap()
        .presentation;
    let _ = od; // route values were checked independently above.
    let mut ea: BTreeMap<EdgeKey, (Option<EdgeKey>, Option<EdgeKey>)> = BTreeMap::new();
    let original_edges = &original
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap()
        .connections;
    for (i, e) in original_edges.iter().enumerate() {
        ea.insert(
            EdgeKey::from(e),
            (
                i.checked_sub(1).map(|i| EdgeKey::from(&original_edges[i])),
                original_edges.get(i + 1).map(EdgeKey::from),
            ),
        );
    }
    for c in &diff.changes {
        if let SemanticChange::PropertyChanged {
            target,
            property,
            after,
            ..
        } = c
        {
            if property.as_str() == "behavior.connection_order_anchor" {
                let (_, _, e) =
                    crate::graph_address::parse_connection_record_target(target).unwrap();
                let key = EdgeKey::from(&e);
                if let Some(SemanticValue::Text(v)) = after {
                    let v: serde_json::Value = serde_json::from_str(v).unwrap();
                    ea.insert(
                        key,
                        (
                            serde_json::from_value(v["previous"].clone()).unwrap(),
                            serde_json::from_value(v["next"].clone()).unwrap(),
                        ),
                    );
                } else {
                    ea.remove(&key);
                }
            }
        }
    }
    let data = &mut d.graphs.iter_mut().find(|g| g.id == graph).unwrap().data;
    data.connections = chain(
        data.connections
            .iter()
            .map(|e| (EdgeKey::from(e), e.clone()))
            .collect(),
        ea,
    );
    encode_program(&doc).unwrap()
}

#[test]
fn local_delete_rejects_missing_candidate_indexes_without_changing_source() {
    let (asset, doc, target, ids) = fixture(false);
    let original = encode_program(&doc).unwrap();
    let body = open_program(asset, &original).unwrap().unwrap();
    let current = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let delta = current
        .plan_node_delete(&request(asset, target, &[ids[2]]))
        .unwrap();
    let next = current.apply_node_delete(&delta, false).unwrap();
    let mut missing_nodes = next.clone();
    missing_nodes.node_tables = Default::default();
    assert!(
        current
            .node_delete_diffs(&delta, &missing_nodes, 0)
            .is_err()
    );
    let mut missing_wires = next;
    missing_wires.wires = None;
    assert!(
        current
            .node_delete_diffs(&delta, &missing_wires, 0)
            .is_err()
    );
    assert_eq!(body.encode(), original);
}

#[test]
fn local_delete_complete_closure_records_multirun_inverse_and_cold_restore() {
    for parameterized in [false, true] {
        let (asset, doc, target, ids) = fixture(parameterized);
        let original = encode_program(&doc).unwrap();
        let body = open_program(asset, &original).unwrap().unwrap();
        let req = request(asset, target, &[ids[0], ids[2], ids[4], ids[2]]); // duplicate Ref is the original command's deduplicated selection.
        let patch = body.prepare_action(asset, 0, &req).unwrap().unwrap();
        assert!(patch.delta.get("node_delete").is_some());
        validate_persisted(asset, &patch.delta).unwrap();
        let old =
            crate::program_adapter::apply(asset, &original, 0, &req, &Default::default()).unwrap();
        let next = body.transition(&patch.delta, false).unwrap();
        assert_eq!(next.encode(), old.bytes);
        assert_eq!(records(&original, &patch.diff), next.encode());
        assert_eq!(records(&next.encode(), &patch.reverse_diff), original);
        assert!(next.encoded_size_upper_bound() >= next.encode().len());
        assert_eq!(
            next.transition(&patch.delta, true).unwrap().encode(),
            original
        );
        let cold = open_program(asset, &next.encode()).unwrap().unwrap();
        let restored = cold.transition(&patch.delta, true).unwrap();
        assert_eq!(restored.encode(), original);
        assert_eq!(
            restored.transition(&patch.delta, false).unwrap().encode(),
            next.encode()
        );
        let text = serde_json::to_string(&patch.diff).unwrap();
        assert!(!text.contains("graph_record") && !text.contains("attachment_record"));
        assert!(
            patch.delta["node_delete"]["group_pins"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["before"] == serde_json::json!([]) && r["after"].is_null())
        );
    }
}

#[test]
fn local_delete_strict_shape_scope_tampering_and_original_ref_semantics() {
    let (asset, doc, target, ids) = fixture(false);
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let req = request(asset, target, &[ids[2], ids[4]]);
    let prepared = body.prepare_action(asset, 0, &req).unwrap().unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    for pointer in [
        "/node_delete/node_runs/0/left",
        "/node_delete/node_runs/0/right",
    ] {
        let mut bad = prepared.delta.clone();
        *bad.pointer_mut(pointer).unwrap() = serde_json::to_value(ids[2]).unwrap();
        assert!(next.transition(&bad, true).is_err());
    }
    let mut bad = prepared.delta.clone();
    bad["node_delete"]["node_runs"][0]["nodes"][0]["node"]["title"] = serde_json::json!("tampered");
    assert!(body.transition(&bad, false).is_err());
    let mut bad = prepared.delta.clone();
    bad["node_delete"]["unknown"] = serde_json::json!(true);
    assert!(validate_persisted(asset, &bad).is_err());
    let mut bad = prepared.delta.clone();
    bad["node_delete"]
        .as_object_mut()
        .unwrap()
        .remove("before_handlers");
    assert!(validate_persisted(asset, &bad).is_err());
    let mut bad = prepared.delta.clone();
    let image = bad["node_delete"]["node_runs"][0]["nodes"][0]
        .as_object()
        .unwrap()
        .values()
        .cloned()
        .collect::<Vec<_>>();
    bad["node_delete"]["node_runs"][0]["nodes"][0] = serde_json::Value::Array(image);
    assert!(validate_persisted(asset, &bad).is_err());
    assert!(
        body.prepare_action(asset, 0, &request(asset, target, &[]))
            .is_err()
    );
    let mut wrong = req.clone();
    wrong.target = node_semantic_ref(
        cell_id::SystemIdGenerator.generate::<AssetId>().into_raw(),
        target,
        ids[2],
    );
    wrong.operation = name("blueprint.node_delete");
    assert!(body.prepare_action(asset, 0, &wrong).is_err());
    assert!(next.transition(&prepared.delta, false).is_err());
    assert_eq!(body.encode(), bytes);
}

#[test]
fn local_delete_descriptor_is_the_only_current_standalone_variant() {
    use cell_project::ProjectDomainAdapter;
    let adapter = BlueprintProjectAdapter::new();
    assert_eq!(adapter.persistence_descriptor().unwrap().delta_version, 1);
    let (asset, doc, target, ids) = fixture(false);
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let mut single = request(asset, target, &[ids[2]]);
    single.operation = name("blueprint.node_delete");
    single.target = node_semantic_ref(asset.into_raw(), target, ids[2]);
    single.arguments.clear();
    let p = body.prepare_action(asset, 0, &single).unwrap().unwrap();
    adapter
        .validate_persisted_delta(asset, PROGRAM_SCHEMA, &p.delta)
        .unwrap();
    assert!(validate_persisted_blueprint_delta(asset, &p.delta).is_err());
    let old = serde_json::json!({"topology":"nodes_delete"});
    assert!(
        adapter
            .validate_persisted_delta(asset, PROGRAM_SCHEMA, &old)
            .is_err()
    );
}

#[test]
fn local_delete_cold_inverse_rejects_invalid_pin_parent_cycle_and_peer_rows() {
    let (asset, doc, target, ids) = fixture(false);
    let original = encode_program(&doc).unwrap();
    let body = open_program(asset, &original).unwrap().unwrap();
    let req = request(asset, target, &[ids[0], ids[2], ids[4]]);
    let prepared = body.prepare_action(asset, 0, &req).unwrap().unwrap();
    let after = body.transition(&prepared.delta, false).unwrap().encode();
    let cold = open_program(asset, &after).unwrap().unwrap();
    let group_row = prepared.delta["node_delete"]["group_pins"]
        .as_array()
        .unwrap()
        .iter()
        .position(|r| r["before"].as_array().is_some_and(|p| !p.is_empty()) && r["after"].is_null())
        .unwrap();
    for mode in [
        "missing_pin",
        "foreign_pin",
        "duplicate_pin",
        "missing_parent",
        "cycle",
        "unrelated_overlap",
    ] {
        let mut bad = prepared.delta.clone();
        match mode {
            "missing_pin" => {
                bad["node_delete"]["group_pins"][group_row]["before"][0]["pin"] =
                    serde_json::to_value(cell_id::SystemIdGenerator.generate::<BlueprintPinId>())
                        .unwrap()
            }
            "foreign_pin" => {
                let foreign = doc
                    .attachment
                    .inline_definition()
                    .unwrap()
                    .graph(doc.main_graph)
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|n| n.id == ids[1])
                    .unwrap()
                    .pins[0];
                bad["node_delete"]["group_pins"][group_row]["before"][0]["pin"] =
                    serde_json::to_value(foreign).unwrap();
            }
            "duplicate_pin" => {
                let duplicate = bad["node_delete"]["group_pins"][group_row]["before"][0].clone();
                bad["node_delete"]["group_pins"][group_row]["before"]
                    .as_array_mut()
                    .unwrap()
                    .push(duplicate);
                let count = bad["node_delete"]["before_group_pin_entries"]
                    .as_u64()
                    .unwrap();
                bad["node_delete"]["before_group_pin_entries"] = serde_json::json!(count + 1);
            }
            "missing_parent" => {
                let rows = bad["node_delete"]["groups"].as_array_mut().unwrap();
                let row = rows.iter_mut().find(|r| r["after"].is_null()).unwrap();
                row["before"]["parent"] =
                    serde_json::to_value(cell_id::SystemIdGenerator.generate::<PresentationId>())
                        .unwrap();
            }
            "cycle" => {
                let rows = bad["node_delete"]["groups"].as_array_mut().unwrap();
                let original = rows.iter().position(|r| r["after"].is_null()).unwrap();
                let id: PresentationId = cell_id::SystemIdGenerator.generate();
                let first = rows[original]["id"].clone();
                let mut second = rows[original].clone();
                second["id"] = serde_json::to_value(id).unwrap();
                second["before"]["id"] = serde_json::to_value(id).unwrap();
                second["before"]["parent"] = first;
                rows[original]["before"]["parent"] = serde_json::to_value(id).unwrap();
                rows.push(second);
                rows.sort_by_key(|r| r["id"].as_str().unwrap().to_owned());
            }
            "unrelated_overlap" => {
                let rows = bad["node_delete"]["groups"].as_array_mut().unwrap();
                let row = rows.iter_mut().find(|r| r["after"].is_null()).unwrap();
                row["before"]["parent"] = serde_json::Value::Null;
            }
            _ => unreachable!(),
        }
        // The attempted malformed restore must leave the canonical after root intact.
        assert!(
            cold.transition(&bad, true).is_err(),
            "{mode} must not survive inverse and a masking re-delete"
        );
        assert_eq!(cold.encode(), after, "{mode} altered the original root");
    }
    assert_eq!(
        cold.transition(&prepared.delta, true).unwrap().encode(),
        original,
        "the original legal empty groupPin row and valid parent supersets remain restorable"
    );
}

#[test]
fn local_delete_current_entry_and_parameter_upper_after_cold_undo_support_formal_redo() {
    use cell_project::ProjectDomainAdapter;
    let (asset, mut doc, target, ids) = fixture(true);
    let mut ids_source = SequenceIdGenerator::new(96_420_000);
    let graph = doc.main_graph;
    let d = doc.attachment.inline_definition_mut().unwrap();
    let port = d.events[0].parameters[0].id;
    let mut parameter = NodeData::new(ids_source.generate(), NodeTemplate::EventParameter);
    parameter.property = NodeProperty::Parameter(Some(port));
    parameter.dynamic_pins =
        blueprint_definition::node_signature(d, graph, &parameter, &[]).unwrap();
    while parameter.pins.len() < parameter.dynamic_pins.len() {
        parameter.pins.push(ids_source.generate());
    }
    let parameter_id = parameter.id;
    d.graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(parameter, [600., 20.]);
    let before = encode_program(&doc).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    let adapter = BlueprintProjectAdapter::new();
    let req = request(asset, target, &[ids[0], parameter_id]);
    let upper = adapter
        .typed_action_upper_bound(asset, body.as_ref(), 0, &req, json_len(&req) as u64)
        .unwrap()
        .unwrap();
    let prepared = body.prepare_action(asset, 0, &req).unwrap().unwrap();
    let wire = json_len(&prepared.delta) as u64;
    let _forward = body
        .transition_upper_bound(&prepared.delta, false, wire)
        .unwrap()
        .unwrap();
    let after = body.transition(&prepared.delta, false).unwrap();
    let cold = open_program(asset, &after.encode()).unwrap().unwrap();
    let _reverse = cold
        .transition_upper_bound(&prepared.delta, true, wire)
        .unwrap()
        .unwrap();
    let restored = cold.transition(&prepared.delta, true).unwrap();
    let cold_upper = adapter
        .typed_action_upper_bound(asset, restored.as_ref(), 0, &req, json_len(&req) as u64)
        .unwrap()
        .unwrap();
    assert!(cold_upper.work_units > 0 && cold_upper.staged_bytes > 0 && upper.work_units > 0);
    let _redo_upper = restored
        .transition_upper_bound(&prepared.delta, false, wire)
        .unwrap()
        .unwrap();
    let again = restored.prepare_action(asset, 0, &req).unwrap().unwrap();
    assert_eq!(again.delta, prepared.delta);
    assert_eq!(
        restored.transition(&again.delta, false).unwrap().encode(),
        after.encode()
    );
    assert_eq!(restored.encode(), before);
    // Deleting only the entry while a parameter peer survives must preserve
    // the original owning reducer's admission policy, including NeedsRebind.
    let entry_only = request(asset, target, &[ids[0]]);
    let original_entry_only =
        crate::program_adapter::apply(asset, &before, 0, &entry_only, &Default::default());
    eprintln!(
        "LOCAL_DELETE_SURVIVING_PARAMETER_PURE_ORACLE {:?}",
        original_entry_only.as_ref().err()
    );
    assert!(
        original_entry_only.is_err(),
        "the pure Definition oracle rejects a surviving Parameter without a handler/interface source"
    );
    assert!(
        adapter
            .typed_action_upper_bound(
                asset,
                restored.as_ref(),
                0,
                &entry_only,
                json_len(&entry_only) as u64,
            )
            .is_err(),
        "formal typed upper must reject the same illegal candidate source"
    );
    let local_entry_only = restored.prepare_action(asset, 0, &entry_only);
    assert!(
        local_entry_only.is_err(),
        "prepare must preserve original NeedsRebind admission"
    );
    let current = restored
        .as_any()
        .unwrap()
        .downcast_ref::<Working>()
        .unwrap();
    let illegal = current.plan_node_delete(&entry_only).unwrap();
    let illegal = serde_json::to_value(illegal).unwrap();
    assert!(
        restored
            .transition_upper_bound(&illegal, false, json_len(&illegal) as u64)
            .is_err(),
        "forward replay upper must reject the same candidate source"
    );
    assert!(
        restored.transition(&illegal, false).is_err(),
        "direct forward replay cannot strand a surviving Parameter"
    );
    assert_eq!(
        restored.encode(),
        before,
        "rejected deletion changed the author root"
    );
}

#[test]
fn local_delete_borrowed_upper_accounts_extra_arguments_before_schema_rejects() {
    use cell_project::ProjectDomainAdapter;
    let (asset, doc, target, ids) = fixture(false);
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let adapter = BlueprintProjectAdapter::new();
    let req = request(asset, target, &[ids[2]]);
    let small = adapter
        .typed_action_upper_bound(asset, body.as_ref(), 0, &req, json_len(&req) as u64)
        .unwrap()
        .unwrap();
    let mut extra = req.clone();
    extra.arguments.insert(
        name("blueprint.unexpected"),
        SemanticValue::Text("x".repeat(32768)),
    );
    let large = adapter
        .typed_action_upper_bound(asset, body.as_ref(), 0, &extra, json_len(&extra) as u64)
        .unwrap()
        .unwrap();
    assert!(large.staged_bytes > small.staged_bytes && large.work_units > small.work_units);
    assert!(body.prepare_action(asset, 0, &extra).is_err());
    assert_eq!(body.encode(), bytes);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn local_delete_budget_separates_auxiliary_text_from_actual_root_edits() {
    use cell_project::ProjectDomainAdapter;
    let (asset, mut document, target, ids) = fixture(false);
    let request = request(asset, target, &[ids[2], ids[4]]);
    let adapter = BlueprintProjectAdapter::new();
    let body = open_program(asset, &encode_program(&document).unwrap())
        .unwrap()
        .unwrap();
    let upper = adapter
        .typed_action_upper_bound(asset, body.as_ref(), 0, &request, json_len(&request) as u64)
        .unwrap()
        .unwrap();
    let before = node_budget::delete_components_for_test();
    let graph_id = document.main_graph;
    let graph = document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|graph| graph.id == graph_id)
        .unwrap();
    for comment in graph.data.presentation.comments.values_mut() {
        comment.title.push_str(&"布局 \"".repeat(512));
    }
    let body = open_program(asset, &encode_program(&document).unwrap())
        .unwrap()
        .unwrap();
    let larger = adapter
        .typed_action_upper_bound(asset, body.as_ref(), 0, &request, json_len(&request) as u64)
        .unwrap()
        .unwrap();
    let after = node_budget::delete_components_for_test();
    assert!(
        larger.staged_bytes > upper.staged_bytes,
        "actual source/DTO strings must remain paid"
    );
    for key in [
        "nodes",
        "pins",
        "edges",
        "routes",
        "auxiliary_rows",
        "node_locator_add",
        "node_locator_remove",
        "pin_locator_add",
        "pin_locator_remove",
        "parent_locator_add",
        "parent_locator_remove",
        "ordered_cow",
        "wire_cow",
        "auxiliary_cow",
        "identity_cow",
        "reference_count_cow",
        "outer_cow",
    ] {
        assert_eq!(
            before[key], after[key],
            "ordinary author text is not a {key} mutation"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn local_delete_unpaid_source_row_is_rejected_before_owning_replan() {
    use super::super::wire_patch::tests::noalloc_wire_hooks::{
        measured, measured_peak_retained_bytes,
    };
    let (asset, mut document, target, ids) = fixture(false);
    let graph_id = document.main_graph;
    let definition = document.attachment.inline_definition_mut().unwrap();
    let graph = definition
        .graphs
        .iter_mut()
        .find(|graph| graph.id == graph_id)
        .unwrap();
    let comment = graph
        .data
        .presentation
        .comments
        .values_mut()
        .find(|comment| comment.members == vec![ids[2], ids[4]])
        .unwrap();
    let long_id = comment.id;
    comment.title = "x".repeat(1 << 20);
    let long_source_bytes = comment.title.len();
    let original = encode_program(&document).unwrap();
    let body = open_program(asset, &original).unwrap().unwrap();
    let current = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let request = request(asset, target, &[ids[2]]);
    // Use the original planner outside the measured window to obtain a legal
    // source closure. This seeded large row is not a formal Hot acceptance.
    let legal = current.plan_node_delete(&request).unwrap();
    let mut bad = serde_json::to_value(&legal).unwrap();
    bad["node_delete"]["comments"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["id"] != serde_json::to_value(long_id).unwrap());
    validate_persisted(asset, &bad).unwrap(); // structural validation is not source coverage
    let wire = json_len(&bad) as u64;
    let (upper, allocations) = measured(|| body.transition_upper_bound(&bad, false, wire));
    assert_eq!(allocations, 0);
    let upper = upper.unwrap().unwrap();
    assert!(
        upper.staged_bytes <= 64 << 20
            && upper.resident_bytes <= 64 << 20
            && upper.work_units <= 256 << 20
    );
    let components = node_budget::delete_components_for_test();
    let scratch = components["scratch_stage"].as_u64().unwrap() as usize;
    assert!(
        long_source_bytes > scratch,
        "omitted source cannot fit the original fixed scratch reservation"
    );
    let typed: LocalNodeDelete = serde_json::from_value(bad.clone()).unwrap();
    let (guard, peak, total, retained) =
        measured_peak_retained_bytes(|| current.validate_delete_source_coverage(&typed, false));
    assert!(guard.is_err());
    assert!(
        peak <= scratch && total <= scratch && retained <= scratch,
        "source coverage rejection must not clone the unpaid long row"
    );
    let (result, peak, total, retained) =
        measured_peak_retained_bytes(|| body.transition(&bad, false));
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("missing source row was accepted"),
    };
    assert!(
        error.message.contains("source comment is not covered"),
        "{}",
        error.message
    );
    assert!(peak as u64 <= upper.staged_bytes && retained as u64 <= upper.resident_bytes);
    assert!(
        total < long_source_bytes,
        "formal transition reached an unpaid source-body clone"
    );
    assert_eq!(body.encode(), original);

    // Inverse replan also sees current empty rows. An extra current empty row
    // omitted from incoming data must be rejected before restoring a candidate.
    let legal_value = serde_json::to_value(&legal).unwrap();
    let after = body.transition(&legal_value, false).unwrap();
    let mut after_document = decode_program(&after.encode()).unwrap();
    let graph = after_document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|graph| graph.id == graph_id)
        .unwrap();
    let group = graph
        .data
        .presentation
        .groups
        .keys()
        .copied()
        .find(|id| {
            !legal
                .node_delete
                .group_pins
                .iter()
                .any(|row| row.group == *id)
        })
        .unwrap();
    graph.data.presentation.group_pins.insert(group, Vec::new());
    let with_extra = encode_program(&after_document).unwrap();
    let cold = open_program(asset, &with_extra).unwrap().unwrap();
    let current = cold.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let (result, peak, total, retained) =
        measured_peak_retained_bytes(|| current.validate_delete_source_coverage(&legal, true));
    assert!(result.is_err());
    assert!(peak <= scratch && total <= scratch && retained <= scratch);
    assert_eq!(cold.encode(), with_extra);
    println!(
        "G4_SOURCE_COVERAGE_NEGATIVE omitted_source_bytes={long_source_bytes} reserved_stage={} fixed_scratch={scratch} inverse_extra_empty_rejected=true",
        upper.staged_bytes
    );
}
