#[path = "support/current.rs"]
mod current;
#[path = "support/format_environment.rs"]
mod format_environment;
use current::*;
use std::collections::{BTreeMap, BTreeSet};

use blueprint_editor::{
    BlueprintEditor, NodeId, NodeProperty, NodeTemplate, PrintStringColor, StandaloneBehaviorHost,
    attachment_authoring, copy_blueprint_fragment, decode_program,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectErrorCode};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use db::AssetId;
use math::Vec2;

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}

fn reference(asset: AssetId, kind: &str, path: &str) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(path).unwrap(),
    )
}

fn request(
    asset: AssetId,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(500).generate(),
        target: reference(asset, "blueprint.graph", &fixture_graph().graph_path()),
        operation: name(operation),
        arguments,
        expected_revision: Some(0),
        dry_run: false,
    }
}

fn paste_arguments(payload: String) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([
        (name("blueprint.payload"), SemanticValue::Text(payload)),
        (name("blueprint.offset_x"), SemanticValue::Number(32.)),
        (name("blueprint.offset_y"), SemanticValue::Number(48.)),
    ])
}

fn node_arguments(asset: AssetId, nodes: &[NodeId]) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([(
        name("blueprint.nodes"),
        SemanticValue::List(
            nodes
                .iter()
                .map(|id| {
                    SemanticValue::Reference(Box::new(reference(
                        asset,
                        "blueprint.node",
                        &format!("{}/nodes/{id}", fixture_graph().graph_path()),
                    )))
                })
                .collect(),
        ),
    )])
}

#[test]
fn fragment_round_trips_every_basic_template_and_format_pin_inventory() {
    let adapter = format_environment::prepared_adapter();
    let asset = SequenceIdGenerator::new(100).generate();
    for count in [1, 2, 8] {
        let mut source = BlueprintEditor::new();
        for (index, template) in NodeTemplate::BASIC_ALL.into_iter().enumerate() {
            let id = source.add_node(template, Vec2::new(index as f32 * 100., 12.));
            if template == NodeTemplate::FormatText {
                assert!(source.set_format_text_arguments(id, count));
            }
            let node = source.node_mut(id).unwrap();
            node.title = format!("Original {index}");
            node.enabled = false;
            node.size.x += 10.;
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.text = "Copied once".into();
                settings.print_to_screen = false;
                settings.print_to_log = true;
                settings.duration = 12.5;
                settings.color = PrintStringColor::Red;
                settings.key = "persistent-key".into();
            }
        }
        let source_bytes = adapter.encode(&source).unwrap();
        let payload = copy_blueprint_fragment(
            &source,
            &source.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(adapter.encode(&source).unwrap(), source_bytes);
        let applied = adapter
            .apply_action(
                asset,
                &adapter.encode(&BlueprintEditor::new()).unwrap(),
                0,
                &request(asset, "blueprint.fragment_paste", paste_arguments(payload)),
            )
            .unwrap();
        let copied = adapter.decode(&applied.bytes).unwrap();
        assert_eq!(copied.nodes.len(), source.nodes.len());
        for node in &source.nodes {
            let clone = copied
                .nodes
                .iter()
                .find(|copy| copy.title == node.title)
                .unwrap();
            assert_ne!(clone.id, node.id);
            assert_eq!(clone.template, node.template);
            assert_eq!(clone.property, node.property);
            assert_eq!(clone.enabled, node.enabled);
            assert_eq!(clone.position, node.position + Vec2::new(32., 48.));
            assert_eq!(clone.size, node.size);
            assert_eq!(clone.format_text_arguments, node.format_text_arguments);
            assert_eq!(clone.pin_count(), node.pin_count());
            for index in 0..node.pin_count() {
                assert_ne!(clone.pin_id(index), node.pin_id(index));
            }
        }
        let added_nodes = applied
            .diff
            .changes
            .iter()
            .filter(|change| matches!(change, SemanticChange::NodeAdded { node } if node.reference.kind.as_str() == "blueprint.node"))
            .count();
        assert_eq!(added_nodes, source.nodes.len());
        assert!(applied.diff.changes.iter().all(|change| match change {
            SemanticChange::NodeAdded { node } => !node.state.selected,
            _ => true,
        }));
    }
}

#[test]
fn fragment_retains_only_internal_connections_and_remaps_dynamic_output() {
    let adapter = format_environment::prepared_adapter();
    let asset = SequenceIdGenerator::new(200).generate();
    let mut source = BlueprintEditor::new();
    let outside = source.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
    let text = source.add_node(NodeTemplate::String, Vec2::ZERO);
    let format = source.add_node(NodeTemplate::FormatText, Vec2::new(100., 0.));
    source.set_format_text_arguments(format, 8);
    let print = source.add_node(NodeTemplate::PrintString, Vec2::new(200., 0.));
    source.connect(outside, 0, print, 0).unwrap();
    source.connect(text, 0, format, 8).unwrap();
    source.connect(format, 9, print, 1).unwrap();
    let payload = copy_blueprint_fragment(&source, &[text, format, print]).unwrap();
    source.remove_node(text);
    source.remove_node(format);
    source.remove_node(print);
    let applied = adapter
        .apply_action(
            asset,
            &adapter.encode(&source).unwrap(),
            0,
            &request(asset, "blueprint.fragment_paste", paste_arguments(payload)),
        )
        .unwrap();
    let pasted = adapter.decode(&applied.bytes).unwrap();
    assert_eq!(pasted.nodes.len(), 4);
    assert_eq!(pasted.connections.len(), 2);
    assert!(
        pasted
            .connections
            .iter()
            .all(|edge| edge.from_node != outside)
    );
    let format_copy = pasted
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::FormatText)
        .unwrap();
    assert!(
        pasted
            .connections
            .iter()
            .any(|edge| edge.to_node == format_copy.id && edge.to_pin == 8)
    );
    assert!(
        pasted
            .connections
            .iter()
            .any(|edge| edge.from_node == format_copy.id && edge.from_pin == 9)
    );
}

#[test]
fn batch_delete_validates_every_full_reference_before_mutation() {
    let adapter = format_environment::prepared_adapter();
    let mut ids = SequenceIdGenerator::new(300);
    let asset = ids.generate();
    let other_asset = ids.generate();
    let source = BlueprintEditor {
        selected_node: None,
        ..BlueprintEditor::default()
    };
    let selected = source
        .nodes
        .iter()
        .take(2)
        .map(|node| node.id)
        .collect::<Vec<_>>();
    let before = adapter.encode(&source).unwrap();
    let request = request(
        asset,
        "blueprint.nodes_delete",
        node_arguments(asset, &selected),
    );
    let removed = adapter.apply_action(asset, &before, 0, &request).unwrap();
    let after = adapter.decode(&removed.bytes).unwrap();
    assert_eq!(after.nodes.len(), source.nodes.len() - 2);
    assert!(
        after
            .connections
            .iter()
            .all(|edge| !selected.contains(&edge.from_node) && !selected.contains(&edge.to_node))
    );
    assert_eq!(removed.diff.changes.iter().filter(|change| matches!(change, SemanticChange::NodeRemoved { target } if target.kind.as_str() == "blueprint.node")).count(), 2);
    for wrong in [
        reference(
            other_asset,
            "blueprint.node",
            &format!("graph/main/node/{}", selected[1]),
        ),
        reference(
            asset,
            "blueprint.pin",
            &format!("graph/main/node/{}", selected[1]),
        ),
        reference(
            asset,
            "blueprint.node",
            &format!("graph/main/node/{}", ids.generate::<NodeId>()),
        ),
    ] {
        let mut invalid = request.clone();
        let SemanticValue::List(values) =
            invalid.arguments.get_mut(&name("blueprint.nodes")).unwrap()
        else {
            unreachable!()
        };
        values[1] = SemanticValue::Reference(Box::new(wrong));
        assert_eq!(
            adapter
                .apply_action(asset, &before, 0, &invalid)
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidRequest
        );
        assert_eq!(adapter.encode(&source).unwrap(), before);
    }
    let mut stale = request;
    stale.expected_revision = Some(10);
    assert_eq!(
        adapter
            .apply_action(asset, &before, 0, &stale)
            .unwrap_err()
            .code,
        ProjectErrorCode::RevisionConflict
    );
}

#[test]
fn batch_duplicate_and_single_clone_generate_fresh_dynamic_pin_identities() {
    let adapter = format_environment::prepared_adapter();
    let asset = SequenceIdGenerator::new(400).generate();
    let mut source = BlueprintEditor::new();
    let id = source.add_node(NodeTemplate::FormatText, Vec2::ZERO);
    source.set_format_text_arguments(id, 8);
    let mut bytes = adapter.encode(&source).unwrap();
    for operation in [
        "blueprint.nodes_duplicate",
        "blueprint.nodes_duplicate",
        "blueprint.node_clone",
    ] {
        let mut action = request(asset, operation, node_arguments(asset, &[id]));
        if operation == "blueprint.node_clone" {
            action.target = reference(
                asset,
                "blueprint.node",
                &format!("{}/nodes/{id}", fixture_graph().graph_path()),
            );
            action.arguments = BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(64.)),
                (name("blueprint.position_y"), SemanticValue::Number(96.)),
            ]);
        } else {
            action
                .arguments
                .insert(name("blueprint.offset_x"), SemanticValue::Number(32.));
            action
                .arguments
                .insert(name("blueprint.offset_y"), SemanticValue::Number(48.));
        }
        bytes = adapter
            .apply_action(asset, &bytes, 0, &action)
            .unwrap()
            .bytes;
    }
    let copied = adapter.decode(&bytes).unwrap();
    assert_eq!(copied.nodes.len(), 4);
    let nodes = copied
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<BTreeSet<_>>();
    let pins = copied
        .nodes
        .iter()
        .flat_map(|node| (0..node.pin_count()).map(move |index| node.pin_id(index).unwrap()))
        .collect::<BTreeSet<_>>();
    assert_eq!(nodes.len(), 4);
    assert_eq!(pins.len(), 40);
    assert!(
        copied
            .nodes
            .iter()
            .all(|node| node.format_text_arguments == 8)
    );
    assert_eq!(
        copied
            .nodes
            .iter()
            .filter(|node| node.title.ends_with(" Copy"))
            .count(),
        1
    );
}

#[test]
fn invalid_fragment_payloads_are_rejected_without_partial_insertion() {
    let adapter = format_environment::prepared_adapter();
    let asset = SequenceIdGenerator::new(600).generate();
    let source = BlueprintEditor::default();
    let payload = copy_blueprint_fragment(
        &source,
        &source.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let before = adapter.encode(&source).unwrap();
    let mut invalids = Vec::new();
    for (field, invalid) in [
        ("domain", serde_json::json!("cell.ui")),
        ("schema_version", serde_json::json!(2)),
    ] {
        let mut malformed = value.clone();
        malformed[field] = invalid;
        invalids.push(malformed);
    }
    let mut duplicate_node = value.clone();
    duplicate_node["nodes"][1]["id"] = duplicate_node["nodes"][0]["id"].clone();
    invalids.push(duplicate_node);
    let mut duplicate_pin = value.clone();
    duplicate_pin["nodes"][1]["pins"][0] = duplicate_pin["nodes"][0]["pins"][0].clone();
    invalids.push(duplicate_pin);
    let mut wrong_property = value.clone();
    wrong_property["nodes"][0]["property"] = serde_json::json!({"kind": "text", "value": "wrong"});
    invalids.push(wrong_property);
    let mut wrong_count = value.clone();
    wrong_count["nodes"][0]["format_text_arguments"] = serde_json::json!(usize::MAX);
    invalids.push(wrong_count);
    let mut missing_pin = value.clone();
    missing_pin["nodes"][0]["pins"] = serde_json::json!([]);
    invalids.push(missing_pin);
    let mut out_of_range = value.clone();
    out_of_range["nodes"][0]["position"][0] = serde_json::json!(10000001);
    invalids.push(out_of_range);
    let mut duplicate_edge = value.clone();
    let edge = duplicate_edge["connections"][0].clone();
    duplicate_edge["connections"]
        .as_array_mut()
        .unwrap()
        .push(edge);
    invalids.push(duplicate_edge);
    let mut external_edge = value.clone();
    external_edge["connections"][0]["from_node"] =
        serde_json::to_value(SequenceIdGenerator::new(999).generate::<NodeId>()).unwrap();
    invalids.push(external_edge);
    let mut reversed_edge = value.clone();
    let edge = reversed_edge["connections"][0].clone();
    reversed_edge["connections"][0] = serde_json::json!({
        "from_node": edge["to_node"], "from_pin": edge["to_pin"],
        "to_node": edge["from_node"], "to_pin": edge["from_pin"],
    });
    invalids.push(reversed_edge);
    let mut self_edge = value.clone();
    self_edge["connections"][0]["from_node"] = self_edge["connections"][0]["to_node"].clone();
    self_edge["connections"][0]["from_pin"] = self_edge["connections"][0]["to_pin"].clone();
    invalids.push(self_edge);
    for malformed in invalids {
        let action = request(
            asset,
            "blueprint.fragment_paste",
            paste_arguments(malformed.to_string()),
        );
        assert!(adapter.apply_action(asset, &before, 0, &action).is_err());
        assert_eq!(adapter.encode(&source).unwrap(), before);
    }
    let action = request(
        asset,
        "blueprint.fragment_paste",
        paste_arguments(" ".repeat(1024 * 1024 + 1)),
    );
    assert!(adapter.apply_action(asset, &before, 0, &action).is_err());
    let mut action = request(asset, "blueprint.fragment_paste", paste_arguments(payload));
    action
        .arguments
        .insert(name("blueprint.offset_x"), SemanticValue::Number(1e7));
    assert!(adapter.apply_action(asset, &before, 0, &action).is_err());
}

fn move_arguments(
    asset: AssetId,
    positions: &[(NodeId, Vec2)],
) -> BTreeMap<SemanticName, SemanticValue> {
    let mut args = node_arguments(
        asset,
        &positions.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
    );
    args.insert(
        name("blueprint.positions"),
        SemanticValue::List(
            positions
                .iter()
                .map(|(_, p)| {
                    SemanticValue::List(vec![
                        SemanticValue::Number(p.x as f64),
                        SemanticValue::Number(p.y as f64),
                    ])
                })
                .collect(),
        ),
    );
    args
}
#[test]
fn group_move_validates_all_targets_and_changes_only_the_requested_positions() {
    let adapter = format_environment::prepared_adapter();
    let asset = SequenceIdGenerator::new(700).generate();
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(NodeTemplate::Float, Vec2::new(10., 20.));
    let b = graph.add_node(NodeTemplate::Add, Vec2::new(200., 20.));
    let c = graph.add_node(NodeTemplate::Add, Vec2::new(400., 40.));
    graph.connect(a, 0, b, 0).unwrap();
    graph.connect(a, 0, c, 0).unwrap();
    let before = adapter.encode(&graph).unwrap();
    let positions = [(a, Vec2::new(30., 50.)), (b, Vec2::new(220., 50.))];
    let result = adapter
        .apply_action(
            asset,
            &before,
            0,
            &request(
                asset,
                "blueprint.nodes_move",
                move_arguments(asset, &positions),
            ),
        )
        .unwrap();
    let changed = adapter.decode(&result.bytes).unwrap();
    for (id, p) in positions {
        assert_eq!(changed.node(id).unwrap().position, p);
    }
    assert_eq!(
        changed.node(c).unwrap().position,
        graph.node(c).unwrap().position
    );
    assert_eq!(changed.connections, graph.connections);
    assert_eq!(result.diff.changes.len(), 6);
    assert_eq!(result.reverse_diff.changes.len(), 6);
    let before_doc = decode_program(&before).unwrap();
    let after_doc = decode_program(&result.bytes).unwrap();
    let before_snapshot = attachment_authoring::shared_attachment_snapshot(
        asset.into_raw(),
        0,
        Some(&before_doc.attachment),
        None,
        &StandaloneBehaviorHost,
    )
    .unwrap();
    let after_snapshot = attachment_authoring::shared_attachment_snapshot(
        asset.into_raw(),
        1,
        Some(&after_doc.attachment),
        None,
        &StandaloneBehaviorHost,
    )
    .unwrap();
    assert_eq!(
        result.diff,
        cell_semantics::diff_complete_snapshots(&before_snapshot, &after_snapshot).unwrap()
    );
    assert_eq!(
        result.reverse_diff,
        cell_semantics::diff_complete_snapshots(&after_snapshot, &before_snapshot).unwrap()
    );
    for bad in 0..5 {
        let mut args = move_arguments(asset, &positions);
        match bad {
            0 => {
                args = move_arguments(asset, &[(a, positions[0].1), (a, positions[1].1)]);
            }
            1 => {
                args = move_arguments(
                    asset,
                    &[
                        (a, positions[0].1),
                        (SequenceIdGenerator::new(9999).generate(), positions[1].1),
                    ],
                );
            }
            2 => {
                args.insert(
                    name("blueprint.positions"),
                    SemanticValue::List(vec![SemanticValue::List(vec![
                        SemanticValue::Number(30.),
                        SemanticValue::Number(50.),
                    ])]),
                );
            }
            3 => {
                args = move_arguments(
                    asset,
                    &[(a, positions[0].1), (b, Vec2::new(f32::INFINITY, 0.))],
                );
            }
            _ => {
                args = move_arguments(asset, &[(a, positions[0].1), (b, Vec2::new(1e8, 0.))]);
            }
        }
        assert!(
            adapter
                .apply_action(
                    asset,
                    &before,
                    0,
                    &request(asset, "blueprint.nodes_move", args)
                )
                .is_err(),
            "case {bad}"
        );
        assert_eq!(adapter.encode(&graph).unwrap(), before);
    }
}

#[test]
fn flow_merge_fragment_retains_all_incoming_edges_and_rejects_output_fork() {
    let adapter = format_environment::prepared_adapter();
    let asset = SequenceIdGenerator::new(950_000).generate();
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
    let b = graph.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
    let delay = graph.add_node(NodeTemplate::Delay, Vec2::ZERO);
    let other = graph.add_node(NodeTemplate::Delay, Vec2::ZERO);
    graph.connect(a, 0, delay, 0).unwrap();
    graph.connect(b, 0, delay, 0).unwrap();
    let payload = copy_blueprint_fragment(&graph, &[a, b, delay, other]).unwrap();
    let empty = adapter.encode(&BlueprintEditor::new()).unwrap();
    let result = adapter
        .apply_action(
            asset,
            &empty,
            0,
            &request(
                asset,
                "blueprint.fragment_paste",
                paste_arguments(payload.clone()),
            ),
        )
        .unwrap();
    assert_eq!(adapter.decode(&result.bytes).unwrap().connections.len(), 2);
    let mut raw: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let mut edge = raw["connections"][0].clone();
    edge["to_node"] = serde_json::to_value(other).unwrap();
    edge["to_pin"] = serde_json::to_value(graph.node(other).unwrap().pin_id(0).unwrap()).unwrap();
    raw["connections"].as_array_mut().unwrap().push(edge);
    assert!(
        adapter
            .apply_action(
                asset,
                &empty,
                0,
                &request(
                    asset,
                    "blueprint.fragment_paste",
                    paste_arguments(serde_json::to_string(&raw).unwrap())
                )
            )
            .is_err()
    );
    assert_eq!(adapter.decode(&empty).unwrap().connections.len(), 0);
}
