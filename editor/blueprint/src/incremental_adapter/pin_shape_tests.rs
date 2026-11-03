use super::*;
use crate::inspector_schema::{InspectorContext, choices};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainPrepareContext, ProjectEditCursor};
fn fixture() -> (
    AssetId,
    Arc<dyn ProjectDomainWorkingState>,
    SemanticActionRequest,
    ProjectDomainPrepareContext,
    NodeId,
) {
    let mut ids = SequenceIdGenerator::new(913_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = document.main_graph;
    let definition = document.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
    let id = node.id;
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(node, [240., 0.]);
    let body = open_program(asset, &encode_program(&document).unwrap())
        .unwrap()
        .unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.arguments".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Number(2.)),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    (asset, body, request, context, id)
}
fn pins(body: &dyn ProjectDomainWorkingState, id: NodeId) -> Vec<BlueprintPinId> {
    let doc = decode_program(&body.encode()).unwrap();
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap()
        .pins
        .clone()
}
#[test]
fn pin_shape_birth_context_survivors_inverse_and_new_branch() {
    let (asset, body, request, context, id) = fixture();
    let original = body.encode();
    let old_pins = pins(body.as_ref(), id);
    assert!(
        body.prepare_action(asset, 0, &request).is_err(),
        "formal Program wrapper has no v1 fallback"
    );
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    assert!(prepared.delta.get("pin_shape").is_some());
    assert_eq!(
        prepared.delta["pin_shape"]["birth"]["command_id"],
        serde_json::to_value(context.command_id()).unwrap()
    );
    validate_persisted(asset, &prepared.delta).unwrap();
    let after = body.transition(&prepared.delta, false).unwrap();
    let pins_a = pins(after.as_ref(), id);
    assert_eq!(&pins_a[..2], &old_pins[..2]);
    assert_eq!(pins_a[3], old_pins[2]);
    let undone = after.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), original);
    assert_eq!(
        undone.transition(&prepared.delta, false).unwrap().encode(),
        after.encode()
    );
    let mut ids = SequenceIdGenerator::new(914_000_000);
    let next_context = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: context.source_cursor().session,
            seq: 2,
        },
    );
    let next = undone
        .prepare_action_with_context(asset, 0, &request, Some(&next_context))
        .unwrap()
        .unwrap();
    let after_b = undone.transition(&next.delta, false).unwrap();
    assert_ne!(pins_a[2], pins(after_b.as_ref(), id)[2]);
    assert_eq!(
        request.request_id,
        serde_json::from_value::<SemanticActionRequest>(next.delta["pin_shape"]["request"].clone())
            .unwrap()
            .request_id
    );
}
#[test]
fn pin_shape_same_value_max_and_shrink_need_no_birth() {
    let (asset, body, mut request, context, _) = fixture();
    let original = body.encode();
    request.expected_revision = Some(u64::MAX);
    request
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(1.));
    let noop = body
        .prepare_action_with_context(asset, u64::MAX, &request, Some(&context))
        .unwrap()
        .unwrap();
    assert!(noop.delta["property_noop"]["pin_shape"]["birth"].is_null());
    assert!(noop.diff.changes.is_empty() && noop.reverse_diff.changes.is_empty());
    assert!(
        body.is_noop_action(asset, u64::MAX, &request, &noop)
            .unwrap()
    );
    assert!(body.transition(&noop.delta, false).is_err());
    request
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(2.));
    assert!(
        body.prepare_action_with_context(asset, u64::MAX, &request, Some(&context))
            .is_err()
    );
    assert_eq!(body.encode(), original);
    request.expected_revision = Some(0);
    let grow = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let next = body.transition(&grow.delta, false).unwrap();
    request.expected_revision = Some(1);
    request
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(1.));
    let shrink = next.prepare_action(asset, 1, &request).unwrap().unwrap();
    assert!(shrink.delta["pin_shape"]["birth"].is_null());
    let shrunk = next.transition(&shrink.delta, false).unwrap();
    assert_eq!(shrunk.encode(), original);
    assert_eq!(
        shrunk.transition(&shrink.delta, true).unwrap().encode(),
        next.encode()
    );
}
#[test]
fn pin_shape_strict_shapes_and_birth_replay_reject_tampering() {
    let (asset, body, request, context, _) = fixture();
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let mut missing = prepared.delta.clone();
    missing["pin_shape"]
        .as_object_mut()
        .unwrap()
        .remove("birth");
    let mut absent = prepared.delta.clone();
    absent["pin_shape"]["birth"] = serde_json::Value::Null;
    let mut extra = prepared.delta.clone();
    extra["pin_shape"]["birth"]["source_cursor"]["extra"] = serde_json::json!(0);
    let mut array = prepared.delta.clone();
    array["pin_shape"]["birth"]["source_cursor"] = serde_json::json!([
        serde_json::to_value(context.source_cursor().session).unwrap(),
        0
    ]);
    for bad in [
        missing,
        absent,
        extra,
        array,
        serde_json::json!([
            1,
            asset,
            prepared.delta["graph"],
            prepared.delta["pin_shape"]
        ]),
    ] {
        assert!(validate_persisted(asset, &bad).is_err());
    }
    let mut changed = prepared.delta.clone();
    changed["pin_shape"]["birth"]["source_cursor"]["seq"] = serde_json::json!(99);
    assert!(body.transition(&changed, false).is_err());
    let mut old = prepared.delta.clone();
    old.as_object_mut().unwrap().remove("pin_shape");
    old["topology"] = serde_json::json!("property_set");
    assert!(body.transition(&old, false).is_err());
}

#[test]
fn inverse_rejects_forged_before_event_signature_before_reducer() {
    let (asset, body, request, context, _) = fixture();
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let current = body.transition(&prepared.delta, false).unwrap();
    let expected = current.encode();
    let mut bad = prepared.delta.clone();
    bad["pin_shape"]["before"]["events"] = serde_json::json!([{"name":"Forged inverse signature"}]);
    let error = current.transition(&bad, true).err().unwrap();
    assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
    assert_eq!(current.encode(), expected);
    assert!(validate_persisted(asset, &bad).is_err());
}

#[test]
fn prepare_rejects_predicted_birth_id_retired_under_same_node() {
    let (asset, body, mut request, context, id) = fixture();
    // Canonical source legitimately contains a Pin whose ID was chosen to match
    // a future public CID/cursor hash. Retiring it must not make it Fresh again.
    request.expected_revision = Some(1);
    let context = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        context.command_id(),
        ProjectEditCursor {
            session: context.source_cursor().session,
            seq: 1,
        },
    );
    let future_birth = PropertyPinBirth::from_context(asset, &context).unwrap();
    let predicted = PinIdentitySource::ProgramConfirmed(Some(&future_birth))
        .fresh_pin(&request, 2)
        .unwrap();
    let mut doc = decode_program(&body.encode()).unwrap();
    let graph = doc.main_graph;
    let data = &mut doc
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let node = data.nodes.iter_mut().find(|node| node.id == id).unwrap();
    let output = node.pins.pop().unwrap();
    node.format_text_arguments = 2;
    node.pins.push(predicted);
    node.pins.push(output);
    data.presentation.nodes.get_mut(&id).unwrap().size[1] += 28.;
    let seeded = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let mut shrink = request.clone();
    shrink.expected_revision = Some(0);
    shrink
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(1.));
    let patch = seeded.prepare_action(asset, 0, &shrink).unwrap().unwrap();
    let retired = seeded.transition(&patch.delta, false).unwrap();
    let current = retired.as_any().unwrap().downcast_ref::<Working>().unwrap();
    assert!(current.indexes().has_known_pin(predicted));
    let error = retired
        .prepare_action_with_context(asset, 1, &request, Some(&context))
        .err()
        .unwrap();
    assert!(error.message.contains("identity already known"));
    assert_eq!(retired.encode(), body.encode());
    // The historical inverse remains permitted and exact, despite knowing the
    // retired Pin. It is not a fresh prepare or an authority bypass.
    assert_eq!(
        retired.transition(&patch.delta, true).unwrap().encode(),
        seeded.encode()
    );
}

#[test]
fn typed_host_signature_uses_same_confirmed_birth_and_preserves_survivors() {
    let (asset, base, _, context, id) = fixture();
    let mut doc = decode_program(&base.encode()).unwrap();
    let graph_id = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let node = definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph_id)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|node| node.id == id)
        .unwrap();
    *node = NodeData::new(id, NodeTemplate::HostCommand);
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: graph_id,
    };
    let editor = BlueprintEditor::from_graph_data(definition.graph(graph_id).unwrap()).unwrap();
    let inspector = InspectorContext {
        document: asset.into_raw(),
        graph: target,
        definition: Arc::new(definition.clone()),
        host_specs: blueprint::builtin_operation_specs(),
        library_bindings: None,
    };
    let values = choices(
        editor.node(id).unwrap(),
        inspector_schema::Field::HostOperation,
        &inspector,
    );
    let before = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let old = pins(before.as_ref(), id);
    let mut chosen = None;
    for choice in values {
        if choice.value == SemanticValue::Null {
            continue;
        }
        let mut ids = SequenceIdGenerator::new(918_000_000);
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset.into_raw(), target, id),
            operation: name("blueprint.property_set"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.host_signature".into()),
                ),
                (name("blueprint.property_value"), choice.value),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        if let Ok(Some(prepared)) =
            before.prepare_action_with_context(asset, 0, &request, Some(&context))
        {
            let after = before.transition(&prepared.delta, false).unwrap();
            let now = pins(after.as_ref(), id);
            if now.iter().any(|pin| !old.contains(pin)) {
                chosen = Some((request, prepared, after));
                break;
            }
        }
    }
    let (request, prepared, after_a) =
        chosen.expect("builtin HostCommand has a signature with actual fresh Pins");
    assert!(!prepared.delta["pin_shape"]["birth"].is_null());
    let a = pins(after_a.as_ref(), id);
    let undone = after_a.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), before.encode());
    assert_eq!(
        undone.transition(&prepared.delta, false).unwrap().encode(),
        after_a.encode()
    );
    let mut ids = SequenceIdGenerator::new(919_000_000);
    let next_context = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: context.source_cursor().session,
            seq: 2,
        },
    );
    let b_patch = undone
        .prepare_action_with_context(asset, 0, &request, Some(&next_context))
        .unwrap()
        .unwrap();
    let after_b = undone.transition(&b_patch.delta, false).unwrap();
    let b = pins(after_b.as_ref(), id);
    for pin in a.iter().filter(|pin| !old.contains(pin)) {
        assert!(!b.contains(pin));
    }
    assert_eq!(
        a.iter().filter(|pin| old.contains(pin)).collect::<Vec<_>>(),
        b.iter().filter(|pin| old.contains(pin)).collect::<Vec<_>>()
    );
}

#[test]
fn pin_shape_raw_root_patch_request_and_cursor_maps_reject_sequences_duplicates() {
    let (asset, body, request, context, _) = fixture();
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let value = &prepared.delta;
    let raw = serde_json::to_string(value).unwrap();
    assert!(serde_json::from_str::<PinShapeDelta>(&raw).is_ok());
    let root_duplicate = format!("{},\"schema_version\":1}}", raw.strip_suffix('}').unwrap());
    assert!(serde_json::from_str::<PinShapeDelta>(&root_duplicate).is_err());
    let patch = &value["pin_shape"];
    let patch_raw = serde_json::to_string(patch).unwrap();
    let patch_duplicate = format!(
        "{},\"request\":{}}}",
        patch_raw.strip_suffix('}').unwrap(),
        serde_json::to_string(&patch["request"]).unwrap()
    );
    let bad = raw.replace(&patch_raw, &patch_duplicate);
    assert!(serde_json::from_str::<PinShapeDelta>(&bad).is_err());
    let cursor = &patch["birth"]["source_cursor"];
    let cursor_duplicate = format!("{{\"session\":{},\"seq\":0,\"seq\":0}}", cursor["session"]);
    assert!(
        serde_json::from_str::<PinShapeDelta>(
            &raw.replace(&serde_json::to_string(cursor).unwrap(), &cursor_duplicate)
        )
        .is_err()
    );
    let mut patch_seq = value.clone();
    patch_seq["pin_shape"] = serde_json::json!([
        patch["request"],
        patch["birth"],
        patch["before"],
        patch["after"]
    ]);
    let mut root_seq = serde_json::json!([
        value["schema_version"],
        value["asset"],
        value["graph"],
        value["pin_shape"]
    ]);
    for bad in [&patch_seq, &mut root_seq] {
        assert!(serde_json::from_value::<PinShapeDelta>(bad.clone()).is_err());
        assert!(decode(asset, bad, true).is_err());
    }
    let mut version = value.clone();
    version["schema_version"] = serde_json::json!(2);
    assert!(serde_json::from_value::<PinShapeDelta>(version).is_err());
}

// Draft staged outside source while the WIP check snapshot is frozen.
// Will be appended to the migrated PinShape tests after QA unlock.
fn apply_pin_records(bytes: &[u8], diff: &SemanticDiff) -> Vec<u8> {
    fn read(v: &SemanticValue) -> &str {
        let SemanticValue::Text(text) = v else {
            panic!("record text")
        };
        text.as_str()
    }
    let mut doc = decode_program(bytes).unwrap();
    let def = doc.attachment.inline_definition_mut().unwrap();
    let mut edges = BTreeMap::new();
    let mut anchors = BTreeMap::new();
    for change in &diff.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            after,
            ..
        } = change
        else {
            continue;
        };
        match property.as_str() {
            "behavior.node_record" => {
                let (_, GraphTarget::Definition { graph, .. }, node) =
                    parse_node_target(target).unwrap();
                let value: NodeData = serde_json::from_str(read(after.as_ref().unwrap())).unwrap();
                *def.graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .unwrap()
                    .data
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == node)
                    .unwrap() = value;
            }
            "behavior.node_presentation" => {
                let (_, GraphTarget::Definition { graph, .. }, node) =
                    parse_node_target(target).unwrap();
                let p: Option<NodePresentation> =
                    serde_json::from_str(read(after.as_ref().unwrap())).unwrap();
                let map = &mut def
                    .graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .unwrap()
                    .data
                    .presentation
                    .nodes;
                match p {
                    Some(p) => {
                        map.insert(node, p);
                    }
                    None => {
                        map.remove(&node);
                    }
                }
            }
            "behavior.group_pins_record" => {
                let (_, GraphTarget::Definition { graph, .. }, group) =
                    crate::graph_address::parse_group_pins_record_target(target).unwrap();
                let map = &mut def
                    .graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .unwrap()
                    .data
                    .presentation
                    .group_pins;
                match after {
                    Some(v) => {
                        map.insert(group, serde_json::from_str(read(v)).unwrap());
                    }
                    None => {
                        map.remove(&group);
                    }
                }
            }
            "behavior.connection_record" => {
                let (_, GraphTarget::Definition { graph, .. }, edge) =
                    crate::graph_address::parse_connection_record_target(target).unwrap();
                edges.insert(
                    (graph, wire_state::EdgeKey::from(&edge)),
                    after
                        .as_ref()
                        .map(|v| serde_json::from_str::<ConnectionData>(read(v)).unwrap()),
                );
            }
            "behavior.connection_order_anchor" => {
                let (_, GraphTarget::Definition { graph, .. }, edge) =
                    crate::graph_address::parse_connection_record_target(target).unwrap();
                anchors.insert(
                    (graph, wire_state::EdgeKey::from(&edge)),
                    after
                        .as_ref()
                        .map(|v| serde_json::from_str::<serde_json::Value>(read(v)).unwrap()),
                );
            }
            "behavior.wire_route_record" => {
                let (_, GraphTarget::Definition { graph, .. }, route) =
                    crate::graph_address::parse_wire_route_record_target(target).unwrap();
                let map = &mut def
                    .graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .unwrap()
                    .data
                    .presentation
                    .routes;
                match after {
                    Some(v) => {
                        map.insert(route, serde_json::from_str(read(v)).unwrap());
                    }
                    None => {
                        map.remove(&route);
                    }
                }
            }
            _ => {}
        }
    }
    for graph in &mut def.graphs {
        let mut inventory: BTreeMap<_, _> = graph
            .data
            .connections
            .iter()
            .map(|e| (wire_state::EdgeKey::from(e), e.clone()))
            .collect();
        let mut order: BTreeMap<_, (Option<wire_state::EdgeKey>, Option<wire_state::EdgeKey>)> =
            graph
                .data
                .connections
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    (
                        wire_state::EdgeKey::from(e),
                        (
                            i.checked_sub(1)
                                .map(|p| wire_state::EdgeKey::from(&graph.data.connections[p])),
                            graph
                                .data
                                .connections
                                .get(i + 1)
                                .map(wire_state::EdgeKey::from),
                        ),
                    )
                })
                .collect();
        for ((g, key), value) in &edges {
            if *g == graph.id {
                match value {
                    Some(e) => {
                        inventory.insert(*key, e.clone());
                    }
                    None => {
                        inventory.remove(key);
                    }
                }
            }
        }
        for ((g, key), value) in &anchors {
            if *g == graph.id {
                match value {
                    Some(v) => {
                        order.insert(
                            *key,
                            (
                                serde_json::from_value(v["previous"].clone()).unwrap(),
                                serde_json::from_value(v["next"].clone()).unwrap(),
                            ),
                        );
                    }
                    None => {
                        order.remove(key);
                    }
                }
            }
        }
        let mut current = order.iter().find(|(_, a)| a.0.is_none()).map(|(k, _)| *k);
        let mut result = Vec::new();
        while let Some(key) = current {
            assert!(result.len() < inventory.len());
            result.push(inventory[&key].clone());
            current = order[&key].1;
        }
        assert_eq!(result.len(), inventory.len());
        graph.data.connections = result;
    }
    encode_program(&doc).unwrap()
}
#[path = "../../tests/support/pin_shape_sdk.rs"]
mod sdk_source;
mod error_sdk {
    pub(super) fn entry() -> crate::LibraryCatalogEntry {
        let lib = super::sdk_source::registered();
        crate::LibraryCatalogEntry {
            library: std::sync::Arc::new(lib.spec().clone()),
            reference: lib.exact_ref("bounded").unwrap(),
            package_source: None,
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn actual_retired_wire_runs_routes_group_interfaces_are_exact_and_independently_recoverable() {
    let (asset, body, mut request, context, target) = fixture();
    let mut doc = decode_program(&body.encode()).unwrap();
    let graph = doc.main_graph;
    let mut ids = SequenceIdGenerator::new(0x337001);
    let data = &mut doc.attachment.inline_definition_mut().unwrap().graphs[0].data;
    let format = data.nodes.iter_mut().find(|n| n.id == target).unwrap();
    let output = format.pins.pop().unwrap();
    format.format_text_arguments = 3;
    format.pins.extend([ids.generate(), ids.generate(), output]);
    data.presentation.nodes.get_mut(&target).unwrap().size[1] += 56.;
    let pins = format.pins.clone();
    let mut edges = Vec::new();
    let mut sources = Vec::new();
    for slot in [2usize, 1, 3] {
        let node = NodeData::new(ids.generate(), NodeTemplate::Float);
        edges.push(ConnectionData {
            from_node: node.id,
            from_pin: node.pins[0],
            to_node: target,
            to_pin: pins[slot],
        });
        sources.push(node.id);
        data.push_node(node, [0., 0.]);
    }
    data.connections = edges.clone();
    let route = ids.generate();
    data.presentation.routes.insert(
        route,
        WireRoute {
            id: route,
            connection: edges[0].clone(),
            points: vec![[-0., 0.], [8., -0.]],
            name: Some("retired route".into()),
        },
    );
    let parent = ids.generate();
    let child = ids.generate();
    let unrelated = ids.generate();
    let other = NodeData::new(ids.generate(), NodeTemplate::Float);
    let other_pin = other.pins[0];
    let other_id = other.id;
    data.push_node(other, [0., 0.]);
    for (id, members, owner) in [
        (parent, vec![target], None),
        (child, vec![target], Some(parent)),
        (unrelated, vec![other_id], None),
    ] {
        data.presentation.groups.insert(
            id,
            CollapsedGroup {
                id,
                title: "same group".into(),
                members,
                parent: owner,
                position: [0., 0.],
                size: [500., 300.],
            },
        );
    }
    let exposed = |pin| blueprint_definition::GroupPin { node: target, pin };
    data.presentation
        .group_pins
        .insert(parent, vec![exposed(pins[2]), exposed(pins[1])]);
    data.presentation
        .group_pins
        .insert(child, vec![exposed(pins[3])]);
    let untouched = vec![blueprint_definition::GroupPin {
        node: other_id,
        pin: other_pin,
    }];
    data.presentation
        .group_pins
        .insert(unrelated, untouched.clone());
    let before = encode_program(&doc).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    request
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(1.));
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    assert!(prepared.delta.get("pin_shape").is_some());
    assert!(prepared.delta.get("property_topology").is_none());
    let next = body.transition(&prepared.delta, false).unwrap();
    let after = next.encode();
    let result = decode_program(&after).unwrap();
    let result = result
        .attachment
        .inline_definition()
        .unwrap()
        .graph(graph)
        .unwrap();
    assert_eq!(result.connections, vec![edges[1].clone()]);
    assert!(!result.presentation.routes.contains_key(&route));
    assert_eq!(
        result.presentation.group_pins[&parent],
        vec![exposed(pins[1])]
    );
    assert!(!result.presentation.group_pins.contains_key(&child));
    assert_eq!(result.presentation.group_pins[&unrelated], untouched);
    let current = result.nodes.iter().find(|n| n.id == target).unwrap();
    assert_eq!(current.pins, vec![pins[0], pins[1], output]);
    assert_eq!(
        result.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
        doc.attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>()
    );
    assert_eq!(apply_pin_records(&before, &prepared.diff), after);
    assert_eq!(apply_pin_records(&after, &prepared.reverse_diff), before);
    let cold = open_program(asset, &after).unwrap().unwrap();
    assert_eq!(
        cold.transition(&prepared.delta, true).unwrap().encode(),
        before
    );
    assert_eq!(next.encoded_size_upper_bound(), after.len());
    for path in ["route", "group", "edge"] {
        let mut bad = prepared.delta.clone();
        match path {
            "route" => {
                bad["pin_shape"]["removal"]["routes"][0]["points"][0][0] = serde_json::json!(1.0);
            }
            "group" => {
                bad["pin_shape"]["group_pins"][0]["before"][0]["pin"] =
                    serde_json::to_value(other_pin).unwrap();
            }
            _ => {
                bad["pin_shape"]["removal"]["runs"][0]["edges"][0]["to_pin"] =
                    serde_json::to_value(pins[1]).unwrap();
            }
        }
        assert!(body.transition(&bad, false).is_err(), "{path}");
        assert_eq!(body.encode(), before);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_sdk_error_mode_changes_pins_with_cid_birth_and_local_cost_at_100_and_700() {
    for count in [100usize, 700] {
        let (asset, body, _, context, _) = fixture();
        let mut doc = decode_program(&body.encode()).unwrap();
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let node =
            crate::function_library::create_call(definition, graph, error_sdk::entry(), [0., 0.])
                .unwrap();
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let mut ids = SequenceIdGenerator::new(0x337002);
        while definition.graphs[0].data.nodes.len() < count {
            definition.graphs[0]
                .data
                .push_node(NodeData::new(ids.generate(), NodeTemplate::Float), [0., 0.]);
        }
        let before = encode_program(&doc).unwrap();
        let body = open_program(asset, &before).unwrap().unwrap();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset.into_raw(), target, node),
            operation: name("blueprint.library_error_mode"),
            arguments: BTreeMap::from([(
                name("blueprint.error_mode"),
                SemanticValue::Text("capture_business".into()),
            )]),
            expected_revision: Some(0),
            dry_run: false,
        };
        assert!(
            body.prepare_action(asset, 0, &request).is_err(),
            "formal fresh mode Pins require original Project context"
        );
        let capture = crate::BlueprintCodecWorkCapture::start();
        let prepared = body
            .prepare_action_with_context(asset, 0, &request, Some(&context))
            .unwrap()
            .unwrap();
        let next = body.transition(&prepared.delta, false).unwrap();
        capture.stop();
        let work = capture.snapshot();
        assert_eq!(work.document_decodes, 0);
        assert_eq!(work.document_encodes, 0);
        assert_eq!(work.typed_decode_attempts, 0);
        assert_eq!(work.typed_encode_attempts, 0);
        assert_eq!(work.graph_projection_clones, 0);
        let old = pins(body.as_ref(), node);
        let new = pins(next.as_ref(), node);
        assert!(new.len() > old.len());
        assert!(old.iter().all(|pin| new.contains(pin)));
        let delta: PinShapeDelta = serde_json::from_value(prepared.delta.clone()).unwrap();
        assert!(!delta.pin_shape.birth.is_none());
        let birth = delta.pin_shape.birth.as_ref().unwrap();
        for (slot, pin) in new.iter().enumerate().filter(|(_, pin)| !old.contains(pin)) {
            assert_eq!(
                *pin,
                PinIdentitySource::ProgramConfirmed(Some(birth))
                    .fresh_pin(&request, slot)
                    .unwrap()
            );
        }
        let current = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let upper =
            node_budget::prepare_upper(current, &request, json_len(&request) as u64).unwrap();
        assert!(
            upper.work_units <= 256 << 20
                && upper.staged_bytes <= 64 << 20
                && upper.resident_bytes <= 64 << 20,
            "{upper:?}"
        );
        assert!(
            prepared.delta["pin_shape"]["before"]["node"]["property"]["value"]
                .get("error_mode")
                .is_none(),
            "normal Propagate is omitted by the real serde producer"
        );
        let wire = json_len(&prepared.delta) as u64;
        let forward = body
            .transition_upper_bound(&prepared.delta, false, wire)
            .unwrap()
            .unwrap();
        let inverse = next
            .transition_upper_bound(&prepared.delta, true, wire)
            .unwrap()
            .unwrap();
        for bound in [forward, inverse] {
            assert!(
                bound.work_units <= 256 << 20
                    && bound.staged_bytes <= 64 << 20
                    && bound.resident_bytes <= 64 << 20,
                "{bound:?}"
            );
        }
        for invalid in [
            serde_json::Value::Null,
            serde_json::json!(true),
            serde_json::json!("unknown_mode"),
        ] {
            let mut bad = prepared.delta.clone();
            bad["pin_shape"]["before"]["node"]["property"]["value"]["error_mode"] = invalid;
            assert!(
                body.transition_upper_bound(&bad, false, json_len(&bad) as u64)
                    .is_err()
            );
            assert!(
                next.transition_upper_bound(&bad, true, json_len(&bad) as u64)
                    .is_err()
            );
        }
        let after = next.encode();
        assert_eq!(apply_pin_records(&before, &prepared.diff), after);
        assert_eq!(apply_pin_records(&after, &prepared.reverse_diff), before);
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            before
        );
        let full = crate::program_adapter::apply_with_pin_identity(
            asset,
            &before,
            0,
            &request,
            &Default::default(),
            PinIdentitySource::ProgramConfirmed(Some(birth)),
        )
        .unwrap();
        assert_eq!(full.bytes, after);
        println!(
            "PIN_SHAPE_SDK nodes={count} old_pins={} new_pins={} delta={} paired={} upper={upper:?}",
            old.len(),
            new.len(),
            json_len(&prepared.delta),
            json_len(&prepared.diff) + json_len(&prepared.reverse_diff)
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "pin_shape_allocation_tests.rs"]
mod pin_shape_allocation_tests;

