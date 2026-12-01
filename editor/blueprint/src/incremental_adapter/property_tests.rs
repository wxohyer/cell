//! 节点属性真实 producer 的精确身份、历史和冷校验回归。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;

fn fixture(template: NodeTemplate) -> (AssetId, BlueprintProgramDocument, GraphTarget, NodeId) {
    let mut ids = SequenceIdGenerator::new(481_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        unreachable!()
    };
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let node = ids.generate();
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == document.main_graph)
        .unwrap()
        .data
        .push_node(NodeData::new(node, template), [24., 32.]);
    (asset, document, target, node)
}
fn request(
    asset: AssetId,
    graph: GraphTarget,
    node: NodeId,
    field: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), graph, node),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text(field.into()),
            ),
            (name("blueprint.property_value"), value),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    }
}

// Real typed preparation provenance is separate from the semantic request ID.
fn project_context(asset: AssetId, revision: u64) -> cell_project::ProjectDomainPrepareContext {
    let mut ids = cell_id::SystemIdGenerator;
    cell_project::ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: revision,
        },
    )
}
fn full_with_context(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    context: &cell_project::ProjectDomainPrepareContext,
) -> cell_project::ProjectDomainApplyResult {
    let birth = crate::property_pin_birth::PropertyPinBirth::from_context(asset, context).unwrap();
    crate::program_adapter::apply_with_pin_identity(
        asset,
        bytes,
        revision,
        request,
        &Default::default(),
        crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(Some(&birth)),
    )
    .unwrap()
}

// Full carries whole attachment/graph witnesses; PinShape carries only changed
// author rows. Derive their exact correspondence from independent canonical
// before/Full-after DTOs, never from the PinShape delta or production planner.
fn assert_pin_shape_full_oracle(
    asset: AssetId,
    bytes: &[u8],
    full: &cell_project::ProjectDomainApplyResult,
    prepared: &cell_project::ProjectDomainDeltaResult,
) {
    let before = decode_program(bytes).unwrap();
    let after = decode_program(&full.bytes).unwrap();
    let old_definition = before.attachment.inline_definition().unwrap();
    let new_definition = after.attachment.inline_definition().unwrap();
    assert_eq!(old_definition.id, new_definition.id);
    assert_eq!(before.main_graph, after.main_graph);
    let graph = GraphTarget::Definition {
        definition: old_definition.id,
        graph: before.main_graph,
    };
    let old = old_definition.graph(before.main_graph).unwrap();
    let new = new_definition.graph(after.main_graph).unwrap();
    fn text(value: &impl serde::Serialize) -> SemanticValue {
        SemanticValue::Text(serde_json::to_string(value).unwrap())
    }
    let record = |target, property: &str, before, after| SemanticChange::PropertyChanged {
        target,
        property: name(property),
        before,
        after,
    };
    let aggregates = [
        record(
            crate::attachment_authoring::attachment_ref(
                asset.into_raw(),
                before.attachment.slot_id,
            ),
            "behavior.attachment_record",
            Some(text(&before.attachment)),
            Some(text(&after.attachment)),
        ),
        record(
            graph_semantic_ref(asset.into_raw(), graph),
            "behavior.graph_record",
            Some(text(old)),
            Some(text(new)),
        ),
    ];
    let mut rows = Vec::new();
    assert_eq!(old.nodes.len(), new.nodes.len());
    for (a, b) in old.nodes.iter().zip(&new.nodes) {
        assert_eq!(
            a.id, b.id,
            "PinShape must preserve every node and its order"
        );
        if text(a) != text(b) {
            rows.push(record(
                node_semantic_ref(asset.into_raw(), graph, a.id),
                "behavior.node_record",
                Some(text(a)),
                Some(text(b)),
            ));
        }
    }
    let ids: BTreeSet<_> = old
        .presentation
        .nodes
        .keys()
        .chain(new.presentation.nodes.keys())
        .copied()
        .collect();
    for id in ids {
        let a = old.presentation.nodes.get(&id);
        let b = new.presentation.nodes.get(&id);
        if text(&a) != text(&b) {
            rows.push(record(
                node_semantic_ref(asset.into_raw(), graph, id),
                "behavior.node_presentation",
                Some(text(&a)),
                Some(text(&b)),
            ));
        }
    }
    let groups: BTreeSet<_> = old
        .presentation
        .group_pins
        .keys()
        .chain(new.presentation.group_pins.keys())
        .copied()
        .collect();
    for group in groups {
        let a = old.presentation.group_pins.get(&group);
        let b = new.presentation.group_pins.get(&group);
        if text(&a) != text(&b) {
            rows.push(record(
                crate::graph_address::group_pins_record_semantic_ref(
                    asset.into_raw(),
                    graph,
                    group,
                ),
                "behavior.group_pins_record",
                a.map(|v| text(v)),
                b.map(|v| text(v)),
            ));
        }
    }
    let inverse = |change: &SemanticChange| {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before,
            after,
        } = change
        else {
            unreachable!()
        };
        SemanticChange::PropertyChanged {
            target: target.clone(),
            property: property.clone(),
            before: after.clone(),
            after: before.clone(),
        }
    };
    for (complete, actual, reverse) in [
        (&full.diff, &prepared.diff, false),
        (&full.reverse_diff, &prepared.reverse_diff, true),
    ] {
        let replaced: Vec<_> = aggregates
            .iter()
            .map(|r| if reverse { inverse(r) } else { r.clone() })
            .collect();
        for aggregate in &replaced {
            assert_eq!(
                complete.changes.iter().filter(|c| *c == aggregate).count(),
                1,
                "verify the exact complete author witness before replacing it"
            );
        }
        let mut expected = SemanticDiff {
            changes: complete
                .changes
                .iter()
                .filter(|c| !replaced.contains(c))
                .cloned()
                .collect(),
        };
        expected.changes.extend(
            rows.iter()
                .map(|r| if reverse { inverse(r) } else { r.clone() }),
        );
        assert_eq!(
            connected_property_canonical_changes(actual),
            connected_property_canonical_changes(&expected),
            "all public and local author changes must match exact identities and values"
        );

        // Apply the ACTUAL row values to an independent canonical document.
        // Unrepresented changes to order, wires, declarations, comments, routes
        // or any other auxiliary state cannot survive this whole-byte check.
        let mut rebuilt = if reverse {
            after.clone()
        } else {
            before.clone()
        };
        let data = &mut rebuilt
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .iter_mut()
            .find(|g| g.id == before.main_graph)
            .unwrap()
            .data;
        for change in &actual.changes {
            let SemanticChange::PropertyChanged {
                target,
                property,
                after,
                ..
            } = change
            else {
                continue;
            };
            fn json(value: &Option<SemanticValue>) -> &str {
                match value {
                    Some(SemanticValue::Text(value)) => value.as_str(),
                    _ => panic!("local author row requires exact JSON text"),
                }
            }
            match property.as_str() {
                "behavior.node_record" | "behavior.node_presentation" => {
                    let (owner, scope, node) = parse_node_target(target).unwrap();
                    assert_eq!((owner, scope), (asset.into_raw(), graph));
                    if property.as_str() == "behavior.node_record" {
                        let row: NodeData = serde_json::from_str(json(after)).unwrap();
                        assert_eq!(row.id, node);
                        *data.nodes.iter_mut().find(|r| r.id == node).unwrap() = row;
                    } else {
                        let row: Option<NodePresentation> =
                            serde_json::from_str(json(after)).unwrap();
                        if let Some(row) = row {
                            data.presentation.nodes.insert(node, row);
                        } else {
                            data.presentation.nodes.remove(&node);
                        }
                    }
                }
                "behavior.group_pins_record" => {
                    let (owner, scope, group) =
                        crate::graph_address::parse_group_pins_record_target(target).unwrap();
                    assert_eq!((owner, scope), (asset.into_raw(), graph));
                    if after.is_some() {
                        data.presentation
                            .group_pins
                            .insert(group, serde_json::from_str(json(after)).unwrap());
                    } else {
                        data.presentation.group_pins.remove(&group);
                    }
                }
                _ => {}
            }
        }
        assert_eq!(
            encode_program(&rebuilt).unwrap(),
            if reverse {
                bytes
            } else {
                full.bytes.as_slice()
            },
            "actual local rows must reconstruct every canonical author byte"
        );
    }
}

#[test]
fn format_parameters_replan_exact_pins_undo_and_cold_continue() {
    let (asset, document, graph, node) = fixture(NodeTemplate::FormatText);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        graph,
        node,
        "blueprint.arguments",
        SemanticValue::Number(4.),
    );
    let prepare_context = project_context(asset, 0);
    let prepared = state
        .prepare_action_with_context(asset, 0, &action, Some(&prepare_context))
        .unwrap()
        .unwrap();
    assert_eq!(prepared.delta["schema_version"], 1);
    assert!(prepared.delta.get("pin_shape").is_some());
    assert_eq!(
        prepared.delta,
        state
            .prepare_action_with_context(asset, 0, &action, Some(&prepare_context))
            .unwrap()
            .unwrap()
            .delta
    );
    crate::BlueprintProjectAdapter::new()
        .validate_persisted_delta(asset, PROGRAM_SCHEMA, &prepared.delta)
        .unwrap();
    assert!(
        validate_persisted_blueprint_delta(asset, &prepared.delta).is_err(),
        "embedded/Library helper does not admit standalone PropertyTopology"
    );
    let full = full_with_context(asset, &bytes, 0, &action, &prepare_context);
    assert_pin_shape_full_oracle(asset, &bytes, &full, &prepared);
    let next = state.transition(&prepared.delta, false).unwrap();
    assert_eq!(next.encode(), full.bytes);
    let undone = next.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), bytes);
    let redone = undone.transition(&prepared.delta, false).unwrap();
    assert_eq!(redone.encode(), next.encode());
    let old = &document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes[1];
    let new = decode_program(&next.encode()).unwrap();
    let new = &new
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes[1];
    assert_eq!(old.pins[0], new.pins[0]);
    assert_eq!(old.pins.last(), new.pins.last(), "output retains identity");
    assert!(old.pins.iter().all(|pin| new.pins.contains(pin)));
    // 既有折叠组暴露被删参数时，沿 owning GraphPresentation 规则清理旧接口，
    // 而不是让拓扑准入误把正式 reducer 的清理识别为无关变化。
    let mut grouped = decode_program(&next.encode()).unwrap();
    let BehaviorSource::Inline { definition } = &mut grouped.attachment.source else {
        unreachable!()
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == document.main_graph)
        .unwrap()
        .data;
    let group = cell_id::SystemIdGenerator.generate();
    let retired = data
        .nodes
        .iter()
        .find(|current| current.id == node)
        .unwrap()
        .pins[4];
    data.presentation.groups.insert(
        group,
        crate::CollapsedGroup {
            id: group,
            title: "既有组".into(),
            members: vec![node],
            parent: None,
            position: [0., 0.],
            size: [600., 400.],
        },
    );
    data.presentation
        .group_pins
        .insert(group, vec![crate::GroupPin { node, pin: retired }]);
    let grouped_bytes = encode_program(&grouped).unwrap();
    let cold = open_program(asset, &grouped_bytes).unwrap().unwrap();
    let mut shrink = request(
        asset,
        graph,
        node,
        "blueprint.arguments",
        SemanticValue::Number(1.),
    );
    shrink.expected_revision = Some(1);
    let reduced = cold.prepare_action(asset, 1, &shrink).unwrap().unwrap();
    let state = cold.transition(&reduced.delta, false).unwrap();
    let shrunk = decode_program(&state.encode()).unwrap();
    assert!(
        shrunk
            .attachment
            .inline_definition()
            .unwrap()
            .graph(document.main_graph)
            .unwrap()
            .presentation
            .group_pins
            .is_empty()
    );
    assert_eq!(
        state.transition(&reduced.delta, true).unwrap().encode(),
        grouped_bytes
    );
}

#[test]
fn pin_shape_rejects_forged_unrelated_changes_and_request() {
    let (asset, document, graph, node) = fixture(NodeTemplate::FormatText);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        graph,
        node,
        "blueprint.arguments",
        SemanticValue::Number(4.),
    );
    let prepare_context = project_context(asset, 0);
    let prepared = state
        .prepare_action_with_context(asset, 0, &action, Some(&prepare_context))
        .unwrap()
        .unwrap();
    let owner = crate::BlueprintProjectAdapter::new();
    owner
        .validate_persisted_delta(asset, PROGRAM_SCHEMA, &prepared.delta)
        .unwrap();
    let mut changed = prepared.delta.clone();
    changed["pin_shape"]["after"]["node"]["title"] = "forged".into();
    let error = owner
        .validate_persisted_delta(asset, PROGRAM_SCHEMA, &changed)
        .unwrap_err();
    assert!(error.message.contains("unrelated node title"));
    assert!(state.transition(&changed, false).is_err());
    let mut changed = prepared.delta.clone();
    changed["pin_shape"]["request"]["arguments"]["blueprint.property_value"] =
        serde_json::to_value(SemanticValue::Number(3.)).unwrap();
    assert!(
        state.transition(&changed, false).is_err(),
        "valid structure still requires exact owning reducer proof"
    );
    assert_eq!(state.encode(), bytes);
}

#[test]
fn print_settings_use_sparse_delta_and_exact_history() {
    let (asset, document, graph, node) = fixture(NodeTemplate::PrintString);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    for (field, value) in [
        ("blueprint.value", SemanticValue::Text("中文参数".into())),
        ("blueprint.print_to_screen", SemanticValue::Bool(false)),
        ("blueprint.print_to_log", SemanticValue::Bool(false)),
        ("blueprint.duration", SemanticValue::Number(1.25)),
        ("blueprint.text_color", SemanticValue::Text("red".into())),
        ("blueprint.key", SemanticValue::Text("status".into())),
    ] {
        let action = request(asset, graph, node, field, value);
        let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert!(
            prepared.delta.get("topology").is_none() && prepared.delta.get("pin_shape").is_none(),
            "{field}"
        );
        validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
        let next = state.transition(&prepared.delta, false).unwrap();
        let undone = next.transition(&prepared.delta, true).unwrap();
        assert_eq!(undone.encode(), bytes, "{field}");
        let cold = open_program(asset, &next.encode()).unwrap().unwrap();
        assert_eq!(cold.encode(), next.encode());
    }
}

#[test]
fn print_color_preserves_named_author_bytes_and_replays_rgba_with_alpha() {
    let (asset, document, graph, node) = fixture(NodeTemplate::PrintString);
    let bytes = encode_program(&document).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains(r#""color": "cyan""#));
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let rgba = |values: [f64; 4]| {
        SemanticValue::List(values.into_iter().map(SemanticValue::Number).collect())
    };
    let unchanged = request(
        asset,
        graph,
        node,
        "blueprint.text_color",
        rgba([0., 0.66, 1., 1.]),
    );
    let proof = state.prepare_action(asset, 0, &unchanged).unwrap().unwrap();
    assert!(state.is_noop_action(asset, 0, &unchanged, &proof).unwrap());

    let value = rgba([0.25, 0.5, 0.75, 0.375]);
    let action = request(asset, graph, node, "blueprint.text_color", value.clone());
    let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
    let color_change = |before, after| SemanticChange::PropertyChanged {
        target: action.target.clone(),
        property: name("blueprint.text_color"),
        before: Some(before),
        after: Some(after),
    };
    let cyan = SemanticValue::Text("cyan".into());
    assert!(
        prepared
            .diff
            .changes
            .contains(&color_change(cyan.clone(), value.clone()))
    );
    assert!(
        prepared
            .reverse_diff
            .changes
            .contains(&color_change(value, cyan))
    );
    validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();

    let next = state.transition(&prepared.delta, false).unwrap();
    let persisted = next.encode();
    let cold = open_program(asset, &persisted).unwrap().unwrap();
    let definition = decode_program(&persisted)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    let settings = definition
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|current| current.id == node)
        .unwrap();
    let NodeProperty::PrintString(settings) = &settings.property else {
        panic!("must retain Print String settings")
    };
    assert_eq!(settings.color.rgba(), [0.25, 0.5, 0.75, 0.375]);
    assert_eq!(
        serde_json::to_value(settings.color).unwrap(),
        serde_json::json!([0.25, 0.5, 0.75, 0.375])
    );
    let undone = cold.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), bytes);
    assert_eq!(
        undone.transition(&prepared.delta, false).unwrap().encode(),
        persisted
    );

    for input in [
        SemanticValue::List(vec![SemanticValue::Number(0.); 3]),
        rgba([0., 0., 0., 1.01]),
        rgba([0., 0., 0., f64::NAN]),
        SemanticValue::Text("purple".into()),
    ] {
        let invalid = request(asset, graph, node, "blueprint.text_color", input);
        assert!(state.prepare_action(asset, 0, &invalid).is_err());
    }
    let mut forged = prepared.delta;
    forged["edit"]["after"]["value"]["color"][3] = serde_json::json!(1.01);
    assert!(validate_persisted_blueprint_delta(asset, &forged).is_err());
    assert!(state.transition(&forged, false).is_err());
    assert_eq!(state.encode(), bytes);
}

#[test]
fn node_size_preserves_presentation_history_and_rejects_unrelated_geometry() {
    for explicit in [false, true] {
        let (asset, mut document, graph, node) = fixture(NodeTemplate::FormatText);
        let data = &mut document.attachment.inline_definition_mut().unwrap().graphs[0].data;
        if !explicit {
            data.presentation.nodes.remove(&node);
        }
        let data_node = data
            .nodes
            .iter()
            .find(|candidate| candidate.id == node)
            .unwrap();
        let old = data.node_presentation(data_node);
        let bytes = encode_program(&document).unwrap();
        let state = open_program(asset, &bytes).unwrap().unwrap();
        let no_change = request(
            asset,
            graph,
            node,
            "blueprint.width",
            SemanticValue::Number(f64::from(old.size[0])),
        );
        let proof = state.prepare_action(asset, 0, &no_change).unwrap().unwrap();
        assert!(state.is_noop_action(asset, 0, &no_change, &proof).unwrap());
        assert!(validate_persisted_blueprint_delta(asset, &proof.delta).is_err());

        let action = request(
            asset,
            graph,
            node,
            "blueprint.width",
            SemanticValue::Number(375.25),
        );
        let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert_eq!(prepared.delta["edit"]["field"], "Presentation");
        let change = |before, after| SemanticChange::PropertyChanged {
            target: action.target.clone(),
            property: name("blueprint.width"),
            before: Some(SemanticValue::Number(f64::from(before))),
            after: Some(SemanticValue::Number(f64::from(after))),
        };
        assert_eq!(prepared.diff.changes.len(), 2);
        assert_eq!(prepared.reverse_diff.changes.len(), 2);
        assert!(prepared.diff.changes.contains(&change(old.size[0], 375.25)));
        assert!(
            prepared
                .reverse_diff
                .changes
                .contains(&change(375.25, old.size[0]))
        );
        let definition = working_definition_from_component(state.as_any().unwrap()).unwrap();
        assert!(
            definition
                .verifies_sparse_request(0, &action, &prepared.delta)
                .unwrap()
        );
        let wrong_axis = request(
            asset,
            graph,
            node,
            "blueprint.height",
            SemanticValue::Number(375.25),
        );
        assert!(
            definition
                .verifies_sparse_request(0, &wrong_axis, &prepared.delta)
                .is_err()
        );
        validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
        let next = state.transition(&prepared.delta, false).unwrap();
        let persisted = next.encode();
        let cold = open_program(asset, &persisted).unwrap().unwrap();
        let undone = cold.transition(&prepared.delta, true).unwrap();
        assert_eq!(undone.encode(), bytes);
        assert_eq!(
            undone.transition(&prepared.delta, false).unwrap().encode(),
            persisted
        );
        let mut expected = document.clone();
        expected.attachment.inline_definition_mut().unwrap().graphs[0]
            .data
            .presentation
            .nodes
            .insert(
                node,
                NodePresentation {
                    position: old.position,
                    size: [375.25, old.size[1]],
                },
            );
        assert_eq!(persisted, encode_program(&expected).unwrap());

        let mut foreign_position = prepared.delta.clone();
        foreign_position["edit"]["after"]["position"][0] = serde_json::json!(111.);
        assert!(state.transition(&foreign_position, false).is_err());
        let mut both_axes = prepared.delta;
        both_axes["edit"]["after"]["size"][1] = serde_json::json!(111.);
        assert!(state.transition(&both_axes, false).is_err());
        for size in [
            0.,
            -1.,
            f64::NAN,
            f64::INFINITY,
            f64::MIN_POSITIVE,
            10_000_001.,
        ] {
            let bad = request(
                asset,
                graph,
                node,
                "blueprint.width",
                SemanticValue::Number(size),
            );
            assert!(state.prepare_action(asset, 0, &bad).is_err());
        }
        assert_eq!(state.encode(), bytes);
    }
}

#[test]
fn unchanged_properties_validate_then_return_only_ephemeral_proof() {
    for (template, field, value) in [
        (
            NodeTemplate::Float,
            "blueprint.value",
            SemanticValue::Number(1.),
        ),
        (
            NodeTemplate::FormatText,
            "blueprint.arguments",
            SemanticValue::Number(1.),
        ),
    ] {
        let (asset, document, graph, node) = fixture(template);
        let bytes = encode_program(&document).unwrap();
        let state = open_program(asset, &bytes).unwrap().unwrap();
        let action = request(asset, graph, node, field, value);
        let proof = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert!(
            proof.delta.get("property_noop").is_some(),
            "{template:?} {field}: {:?}",
            proof.delta
        );
        assert!(state.is_noop_action(asset, 0, &action, &proof).unwrap());
        assert!(proof.diff.changes.is_empty());
        assert!(proof.reverse_diff.changes.is_empty());
        assert!(validate_persisted_blueprint_delta(asset, &proof.delta).is_err());
        assert!(state.transition(&proof.delta, false).is_err());
        let mut stale = action.clone();
        stale.expected_revision = Some(1);
        assert!(state.prepare_action(asset, 0, &stale).is_err());
        let mut forged = action.clone();
        forged.target.kind = name("blueprint.graph");
        assert!(state.prepare_action(asset, 0, &forged).is_err());
        assert_eq!(state.encode(), bytes);
    }
}

#[test]
fn scalar_negative_zero_is_real_author_change_and_invalid_values_are_atomic() {
    let (asset, mut document, graph, node) = fixture(NodeTemplate::Float);
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        unreachable!()
    };
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == document.main_graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|current| current.id == node)
        .unwrap()
        .property = NodeProperty::Float(0.);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        graph,
        node,
        "blueprint.value",
        SemanticValue::Number(-0.),
    );
    let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
    assert!(prepared.delta.get("property_noop").is_none());
    assert!(!prepared.diff.changes.is_empty());
    let next = state.transition(&prepared.delta, false).unwrap();
    assert_ne!(next.encode(), bytes);
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    for value in [
        SemanticValue::Number(f64::NAN),
        SemanticValue::Number(f64::INFINITY),
        SemanticValue::Text("invalid".into()),
    ] {
        assert!(
            state
                .prepare_action(
                    asset,
                    0,
                    &request(asset, graph, node, "blueprint.value", value)
                )
                .is_err()
        );
    }
    assert_eq!(state.encode(), bytes);
}

#[test]
fn typed_parameter_choices_replay_same_signature_and_cold_history() {
    use crate::inspector_schema::{Field, InspectorContext, choices, field_value};
    for (template, field, property) in [
        (
            NodeTemplate::Convert,
            Field::ConversionType,
            "blueprint.conversion_type",
        ),
        (
            NodeTemplate::Compare,
            Field::Comparison,
            "blueprint.comparison",
        ),
        (
            NodeTemplate::HostQuery,
            Field::HostOperation,
            "blueprint.host_signature",
        ),
        (
            NodeTemplate::HostCommand,
            Field::HostOperation,
            "blueprint.host_signature",
        ),
    ] {
        let (asset, document, graph, node) = fixture(template);
        let bytes = encode_program(&document).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let context = InspectorContext {
            document: asset.into_raw(),
            graph,
            definition: Arc::new(definition.clone()),
            host_specs: blueprint::builtin_operation_specs(),
            library_bindings: None,
        };
        let editor =
            BlueprintEditor::from_graph_data(definition.graph(document.main_graph).unwrap())
                .unwrap();
        let view = editor.node(node).unwrap();
        let selected = field_value(view, field, &context);
        let value = choices(view, field, &context)
            .into_iter()
            .find(|choice| {
                Some(&choice.value) != selected.as_ref() && choice.value != SemanticValue::Null
            })
            .unwrap_or_else(|| panic!("{template:?} has an alternate formal choice"))
            .value;
        let state = open_program(asset, &bytes).unwrap().unwrap();
        let action = request(asset, graph, node, property, value);
        let prepare_context = project_context(asset, 0);
        let prepared = state
            .prepare_action_with_context(asset, 0, &action, Some(&prepare_context))
            .unwrap()
            .unwrap();
        assert_eq!(prepared.delta["schema_version"], 1);
        assert!(prepared.delta.get("pin_shape").is_some());
        assert_eq!(
            prepared.delta,
            state
                .prepare_action_with_context(asset, 0, &action, Some(&prepare_context))
                .unwrap()
                .unwrap()
                .delta,
            "{template:?}"
        );
        crate::BlueprintProjectAdapter::new()
            .validate_persisted_delta(asset, PROGRAM_SCHEMA, &prepared.delta)
            .unwrap();
        let full = full_with_context(asset, &bytes, 0, &action, &prepare_context);
        assert_pin_shape_full_oracle(asset, &bytes, &full, &prepared);
        let next = state.transition(&prepared.delta, false).unwrap();
        assert_eq!(next.encode(), full.bytes);
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            bytes
        );
        let cold = open_program(asset, &next.encode()).unwrap().unwrap();
        assert_eq!(
            cold.transition(&prepared.delta, true).unwrap().encode(),
            bytes
        );
    }
}

#[test]
fn existing_library_scalar_same_value_keeps_its_original_delta_contract() {
    // 独立 Library 未开通本版一般属性 no-op producer，不能收到 Program 的临时证明。
    for template in [NodeTemplate::Float, NodeTemplate::PrintString] {
        let (asset, document, graph, node) = fixture(template);
        let definition = document.attachment.inline_definition().unwrap().clone();
        let title = definition
            .graph(document.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|current| current.id == node)
            .unwrap()
            .title
            .clone();
        let library = library_document::LibraryDocument::new(
            definition,
            blueprint_definition::LibraryRequirements {
                host_kind: blueprint_definition::LibraryHostKind::Blueprint,
                bindings: Default::default(),
            },
        );
        let bytes = library_document::encode_library(&library).unwrap();
        let state = open_library(asset, &bytes, Vec::new()).unwrap().unwrap();
        let (field, value) = if template == NodeTemplate::Float {
            ("blueprint.value", SemanticValue::Number(1.))
        } else {
            ("blueprint.title", SemanticValue::Text(title))
        };
        let action = request(asset, graph, node, field, value);
        let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert!(prepared.delta.get("property_noop").is_none());
        validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
        assert_eq!(
            state.transition(&prepared.delta, false).unwrap().encode(),
            bytes
        );
    }
}

// This oracle deliberately projects each complete owning GraphData, rather
// than Working::editor or node_family_snapshot: a NodeUpdated row must retain
// real Pin relations even when the author change itself preserves topology.
fn connected_property_complete_snapshot(
    asset: AssetId,
    document: &BlueprintProgramDocument,
    revision: u64,
) -> cell_semantics::SemanticSnapshot {
    let definition = document.attachment.inline_definition().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let editor = BlueprintEditor::from_graph_data(definition.graph(document.main_graph).unwrap())
        .expect("oracle uses the complete validated owning graph");
    let registry = BlueprintNodeRegistry::default();
    let mut snapshot = BlueprintSemanticAdapter::new_for_graph(
        asset.into_raw(),
        target,
        revision,
        &editor,
        &registry,
    )
    .complete_snapshot();
    for row in &mut snapshot.nodes {
        behavior::normalize_graph_node(row);
    }
    snapshot.canonicalize();
    snapshot
}

fn connected_property_public_changes(
    actual: &SemanticDiff,
    witness: &SemanticChange,
) -> SemanticDiff {
    assert_eq!(
        actual
            .changes
            .iter()
            .filter(|change| *change == witness)
            .count(),
        1,
        "strip exactly the expected target/value author witness, not arbitrary unknown fields"
    );
    SemanticDiff {
        changes: actual
            .changes
            .iter()
            .filter(|change| *change != witness)
            .cloned()
            .collect(),
    }
}

fn connected_property_canonical_changes(diff: &SemanticDiff) -> Vec<String> {
    let mut changes = diff
        .changes
        .iter()
        .map(|change| serde_json::to_string(change).unwrap())
        .collect::<Vec<_>>();
    changes.sort();
    assert!(
        changes.windows(2).all(|pair| pair[0] != pair[1]),
        "public changes must not contain duplicate canonical items"
    );
    changes
}

fn connected_property_diff_matches_complete_oracle(
    property: &str,
    value: SemanticValue,
    expected_edit: &str,
    witness_property: &str,
) {
    let (asset, mut document, target, number_id) = fixture(NodeTemplate::Float);
    let mut ids = SequenceIdGenerator::new(482_000_000);
    let graph = &mut document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|graph| graph.id == document.main_graph)
        .unwrap()
        .data;
    let number = graph
        .nodes
        .iter()
        .find(|node| node.id == number_id)
        .unwrap();
    let number_pin = number.pins[0];
    assert!(number.enabled);
    let add = NodeData::new(ids.generate(), NodeTemplate::Add);
    let destination = pin_semantic_ref(asset.into_raw(), target, add.id, add.pins[0]);
    let connection = ConnectionData {
        from_node: number_id,
        from_pin: number_pin,
        to_node: add.id,
        to_pin: add.pins[0],
    };
    graph.push_node(add, [240., 32.]);
    graph.connections.push(connection.clone());
    assert_eq!((graph.nodes.len(), graph.connections.len()), (3, 1));
    // The existing fixture preserves the real default ready node/handler. Pin
    // identities come from NodeData::new, and the owning codec checks the edge.
    let bytes = encode_program(&document).expect("connected Program fixture must encode");
    let document = decode_program(&bytes).expect("connected Program fixture must cold-decode");
    assert_eq!(encode_program(&document).unwrap(), bytes);
    let before = connected_property_complete_snapshot(asset, &document, 0);
    let source_pin = pin_semantic_ref(asset.into_raw(), target, number_id, number_pin);
    let before_pin = before
        .nodes
        .iter()
        .find(|row| row.reference == source_pin)
        .unwrap();
    let connected = before_pin
        .relations
        .iter()
        .filter(|relation| relation.kind == name("blueprint.connected_to"))
        .collect::<Vec<_>>();
    assert_eq!(
        connected.len(),
        1,
        "full source Pin must expose the real edge"
    );
    assert_eq!(connected[0].source, source_pin);
    assert_eq!(connected[0].target, destination);

    let body = open_program(asset, &bytes).unwrap().unwrap();
    let working = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let action = request(asset, target, number_id, property, value.clone());
    let prepared = working.prepare_action(asset, 0, &action).unwrap().unwrap();
    assert!(prepared.delta.get("topology").is_none());
    assert!(prepared.delta.get("property_noop").is_none());
    let delta: NodeDelta = serde_json::from_value(prepared.delta.clone())
        .expect("the actual producer must return the original small NodeDelta");
    assert_eq!(prepared.delta["edit"]["field"], expected_edit);
    assert!(json_len(&delta) <= MAX_DELTA_BYTES);
    assert!(json_len(&prepared.diff) + json_len(&prepared.reverse_diff) <= MAX_DIFF_BYTES);
    let next = body.transition(&prepared.delta, false).unwrap();
    let after_document = decode_program(&next.encode()).unwrap();
    let after_graph = after_document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(after_document.main_graph)
        .unwrap();
    assert_eq!(after_graph.connections, vec![connection]);
    let edited = after_graph
        .nodes
        .iter()
        .find(|node| node.id == number_id)
        .unwrap();
    match value {
        SemanticValue::Bool(enabled) => assert_eq!(edited.enabled, enabled),
        SemanticValue::Text(title) => assert_eq!(edited.title, title),
        _ => unreachable!("only Enabled and its Title positive control are covered"),
    }
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    let after = connected_property_complete_snapshot(asset, &after_document, 1);
    let after_pin = after
        .nodes
        .iter()
        .find(|row| row.reference == source_pin)
        .unwrap();
    assert_eq!(
        before_pin.relations, after_pin.relations,
        "author edit keeps the real edge"
    );

    let witness_value = |value: &serde_json::Value| {
        Some(SemanticValue::Text(serde_json::to_string(value).unwrap()))
    };
    let witness = SemanticChange::PropertyChanged {
        target: action.target.clone(),
        property: name(witness_property),
        before: witness_value(&prepared.delta["edit"]["before"]),
        after: witness_value(&prepared.delta["edit"]["after"]),
    };
    let inverse_witness = SemanticChange::PropertyChanged {
        target: action.target.clone(),
        property: name(witness_property),
        before: witness_value(&prepared.delta["edit"]["after"]),
        after: witness_value(&prepared.delta["edit"]["before"]),
    };
    let actual = connected_property_public_changes(&prepared.diff, &witness);
    let inverse = connected_property_public_changes(&prepared.reverse_diff, &inverse_witness);
    let expected = cell_semantics::diff_complete_snapshots(&before, &after).unwrap();
    let expected_inverse = cell_semantics::diff_complete_snapshots(&after, &before).unwrap();
    assert!(!expected.changes.is_empty());
    // Enabled is a strict local state change. It must not replace the complete
    // Pin row or carry copies of its unchanged connected_to relation list.
    if property == "blueprint.enabled" {
        let pin_changes = actual.changes.iter().filter(|change| matches!(change,
            SemanticChange::NodeEnabledChanged { target, before: true, after: false } if target == &source_pin)).count();
        assert_eq!(pin_changes, 1);
        assert!(!actual.changes.iter().any(|change| matches!(change,
            SemanticChange::NodeUpdated { before, .. } if before.reference == source_pin)));
    }
    let strict_apply = |source: &cell_semantics::SemanticSnapshot, diff: &SemanticDiff| {
        let mut rows = source.nodes.clone();
        for change in &diff.changes {
            match change {
                SemanticChange::NodeEnabledChanged {
                    target,
                    before,
                    after,
                } => {
                    let row = rows
                        .iter_mut()
                        .find(|row| &row.reference == target)
                        .expect("complete target identity required");
                    assert_eq!(row.state.enabled, *before);
                    row.state.enabled = *after;
                }
                SemanticChange::PropertyChanged {
                    target,
                    property,
                    before,
                    after,
                } => {
                    let row = rows
                        .iter_mut()
                        .find(|row| &row.reference == target)
                        .unwrap();
                    let value = row.properties.get_mut(property).unwrap();
                    assert_eq!(Some(&value.value), before.as_ref());
                    value.value = after.as_ref().unwrap().clone();
                }
                SemanticChange::NodeUpdated { before, after } => {
                    let row = rows
                        .iter_mut()
                        .find(|row| row.reference == before.reference)
                        .unwrap();
                    assert_eq!(row, before.as_ref());
                    *row = after.as_ref().clone();
                }
                _ => panic!("unexpected public property change"),
            }
        }
        rows
    };
    assert_eq!(strict_apply(&before, &actual), after.nodes);
    assert_eq!(strict_apply(&after, &inverse), before.nodes);
    assert_eq!(
        connected_property_canonical_changes(&actual),
        connected_property_canonical_changes(&expected),
        "all forward public changes must match the complete-snapshot oracle"
    );
    assert_eq!(
        connected_property_canonical_changes(&inverse),
        connected_property_canonical_changes(&expected_inverse),
        "all inverse public changes must restore the complete public facts"
    );
}

#[test]
fn connected_enabled_sparse_diff_matches_complete_snapshot_and_inverse() {
    connected_property_diff_matches_complete_oracle(
        "blueprint.enabled",
        SemanticValue::Bool(false),
        "Enabled",
        "behavior.node_enabled",
    );
}

#[test]
fn connected_title_sparse_diff_matches_complete_snapshot_and_inverse() {
    connected_property_diff_matches_complete_oracle(
        "blueprint.title",
        SemanticValue::Text("Connected Float title".into()),
        "Title",
        "behavior.node_title",
    );
}

#[test]
fn current_wire_connect_disconnect_reconnect_then_enabled_preserves_complete_facts() {
    let (asset, mut document, target, number) = fixture(NodeTemplate::Float);
    let mut ids = SequenceIdGenerator::new(487_000_000);
    let a = NodeData::new(ids.generate(), NodeTemplate::Add);
    let b = NodeData::new(ids.generate(), NodeTemplate::Add);
    let from = document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == number)
        .unwrap()
        .pins[0];
    let a_pin = a.pins[0];
    let b_pin = b.pins[1];
    let a_id = a.id;
    let b_id = b.id;
    let graph = document.main_graph;
    let data = &mut document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.push_node(a, [240., 0.]);
    data.push_node(b, [480., 0.]);
    assert!(data.connections.is_empty());
    let mut body = open_program(asset, &encode_program(&document).unwrap())
        .unwrap()
        .unwrap();
    let source = pin_semantic_ref(asset.into_raw(), target, number, from);
    for (revision, to) in [Some((a_id, a_pin)), None, Some((b_id, b_pin))]
        .into_iter()
        .enumerate()
    {
        let action = SemanticActionRequest {
            request_id: ids.generate(),
            target: source.clone(),
            operation: name(if to.is_some() {
                "blueprint.pin_connect"
            } else {
                "blueprint.pin_disconnect"
            }),
            arguments: to
                .map(|(node, pin)| {
                    BTreeMap::from([(
                        name("blueprint.target_pin"),
                        SemanticValue::Reference(Box::new(pin_semantic_ref(
                            asset.into_raw(),
                            target,
                            node,
                            pin,
                        ))),
                    )])
                })
                .unwrap_or_default(),
            expected_revision: Some(revision as u64),
            dry_run: false,
        };
        let prepared = body
            .prepare_action(asset, revision as u64, &action)
            .unwrap()
            .unwrap();
        assert!(prepared.delta.get("wire_patch").is_some());
        body = body.transition(&prepared.delta, false).unwrap();
    }
    let current_bytes = body.encode();
    let current = decode_program(&current_bytes).unwrap();
    let expected_edge = ConnectionData {
        from_node: number,
        from_pin: from,
        to_node: b_id,
        to_pin: b_pin,
    };
    assert_eq!(
        current
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .connections,
        vec![expected_edge]
    );
    let before = connected_property_complete_snapshot(asset, &current, 3);
    let mut action = request(
        asset,
        target,
        number,
        "blueprint.enabled",
        SemanticValue::Bool(false),
    );
    action.expected_revision = Some(3);
    let prepared = body.prepare_action(asset, 3, &action).unwrap().unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    let next_bytes = next.encode();
    let after =
        connected_property_complete_snapshot(asset, &decode_program(&next_bytes).unwrap(), 4);
    let witness = SemanticChange::PropertyChanged {
        target: action.target.clone(),
        property: name("behavior.node_enabled"),
        before: Some(SemanticValue::Text("true".into())),
        after: Some(SemanticValue::Text("false".into())),
    };
    let actual = connected_property_public_changes(&prepared.diff, &witness);
    assert_eq!(
        connected_property_canonical_changes(&actual),
        connected_property_canonical_changes(
            &cell_semantics::diff_complete_snapshots(&before, &after).unwrap()
        )
    );
    let old_pin = before
        .nodes
        .iter()
        .find(|row| row.reference == source)
        .unwrap();
    let new_pin = after
        .nodes
        .iter()
        .find(|row| row.reference == source)
        .unwrap();
    assert_eq!(old_pin.relations, new_pin.relations);
    assert_eq!(
        old_pin
            .relations
            .iter()
            .filter(|relation| relation.kind.as_str() == "blueprint.connected_to")
            .map(|r| &r.target)
            .collect::<Vec<_>>(),
        vec![&pin_semantic_ref(asset.into_raw(), target, b_id, b_pin)]
    );
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        current_bytes
    );
    assert_eq!(
        next.transition(&prepared.delta, true)
            .unwrap()
            .transition(&prepared.delta, false)
            .unwrap()
            .encode(),
        next_bytes
    );
}
