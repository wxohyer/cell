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
fn property_topology_birth_context_survivors_inverse_and_new_branch() {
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
    assert!(prepared.delta.get("property_topology").is_some());
    assert_eq!(
        prepared.delta["property_topology"]["birth"]["command_id"],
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
        serde_json::from_value::<SemanticActionRequest>(
            next.delta["property_topology"]["request"].clone()
        )
        .unwrap()
        .request_id
    );
}
#[test]
fn property_topology_same_value_max_and_shrink_need_no_birth() {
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
    assert!(noop.delta["property_noop"]["property_topology"]["birth"].is_null());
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
    assert!(shrink.delta["property_topology"]["birth"].is_null());
    let shrunk = next.transition(&shrink.delta, false).unwrap();
    assert_eq!(shrunk.encode(), original);
    assert_eq!(
        shrunk.transition(&shrink.delta, true).unwrap().encode(),
        next.encode()
    );
}
#[test]
fn property_topology_strict_shapes_and_birth_replay_reject_tampering() {
    let (asset, body, request, context, _) = fixture();
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let mut missing = prepared.delta.clone();
    missing["property_topology"]
        .as_object_mut()
        .unwrap()
        .remove("birth");
    let mut absent = prepared.delta.clone();
    absent["property_topology"]["birth"] = serde_json::Value::Null;
    let mut extra = prepared.delta.clone();
    extra["property_topology"]["birth"]["source_cursor"]["extra"] = serde_json::json!(0);
    let mut array = prepared.delta.clone();
    array["property_topology"]["birth"]["source_cursor"] = serde_json::json!([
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
            prepared.delta["property_topology"]
        ]),
    ] {
        assert!(validate_persisted(asset, &bad).is_err());
    }
    let mut changed = prepared.delta.clone();
    changed["property_topology"]["birth"]["source_cursor"]["seq"] = serde_json::json!(99);
    assert!(body.transition(&changed, false).is_err());
    let mut old = prepared.delta.clone();
    old.as_object_mut().unwrap().remove("property_topology");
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
    let events = bad["property_topology"]["before"]["events"]
        .as_array_mut()
        .unwrap();
    assert!(!events.is_empty());
    events[0]["name"] = serde_json::json!("Forged inverse signature");
    let error = current.transition(&bad, true).err().unwrap();
    assert!(error.message.contains("cannot change events or handlers"));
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
    assert!(!prepared.delta["property_topology"]["birth"].is_null());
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
fn property_topology_raw_root_patch_request_and_cursor_maps_reject_sequences_duplicates() {
    let (asset, body, request, context, _) = fixture();
    let prepared = body
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let value = &prepared.delta;
    let raw = serde_json::to_string(value).unwrap();
    assert!(serde_json::from_str::<PropertyTopologyDelta>(&raw).is_ok());
    let root_duplicate = format!(
        "{{\"schema_version\":1,\"schema_version\":1,\"asset\":{},\"graph\":{},\"property_topology\":{}}}",
        value["asset"], value["graph"], value["property_topology"]
    );
    assert!(serde_json::from_str::<PropertyTopologyDelta>(&root_duplicate).is_err());
    let patch = &value["property_topology"];
    let patch_duplicate = format!(
        "{{\"request\":{},\"request\":{},\"birth\":{},\"before\":{},\"after\":{}}}",
        patch["request"], patch["request"], patch["birth"], patch["before"], patch["after"]
    );
    let bad = raw.replace(&serde_json::to_string(patch).unwrap(), &patch_duplicate);
    assert!(serde_json::from_str::<PropertyTopologyDelta>(&bad).is_err());
    let cursor = &patch["birth"]["source_cursor"];
    let cursor_duplicate = format!("{{\"session\":{},\"seq\":0,\"seq\":0}}", cursor["session"]);
    assert!(
        serde_json::from_str::<PropertyTopologyDelta>(
            &raw.replace(&serde_json::to_string(cursor).unwrap(), &cursor_duplicate)
        )
        .is_err()
    );
    let mut patch_seq = value.clone();
    patch_seq["property_topology"] = serde_json::json!([
        patch["request"],
        patch["birth"],
        patch["before"],
        patch["after"]
    ]);
    let mut root_seq = serde_json::json!([
        value["schema_version"],
        value["asset"],
        value["graph"],
        value["property_topology"]
    ]);
    for bad in [&patch_seq, &mut root_seq] {
        assert!(serde_json::from_value::<PropertyTopologyDelta>(bad.clone()).is_err());
        assert!(decode(asset, bad, true).is_err());
    }
    let mut version = value.clone();
    version["schema_version"] = serde_json::json!(2);
    assert!(serde_json::from_value::<PropertyTopologyDelta>(version).is_err());
}
