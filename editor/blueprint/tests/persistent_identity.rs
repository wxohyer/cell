use blueprint_editor::{BlueprintEditor, BlueprintProjectAdapter, NodeTemplate};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use math::Vec2;

#[test]
fn data_only_blueprint_can_be_saved_and_reopened_before_it_can_run() {
    let adapter = BlueprintProjectAdapter::new();
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(NodeTemplate::Boolean, Vec2::new(30., 40.));
    let bytes = adapter.encode(&graph).unwrap();
    adapter.validate_commit(&bytes).unwrap();
    let reopened = adapter.decode(&bytes).unwrap();
    assert_eq!(reopened.nodes.len(), 1);
    assert_eq!(reopened.nodes[0].id, node);
    assert!(reopened.compile_runtime_graph().is_err());
}

#[test]
fn node_and_dynamic_pin_identity_survive_reopen_and_change_on_branching() {
    let adapter = BlueprintProjectAdapter::new();
    let mut editor = BlueprintEditor::new();
    let format = editor.add_node(NodeTemplate::FormatText, Vec2::ZERO);
    let print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
    editor.connect(format, 2, print, 1).unwrap();
    let output = editor.node(format).unwrap().pin_id(2).unwrap();
    let before = adapter.encode(&editor).unwrap();
    assert!(editor.add_format_text_argument(format));
    let first_argument = editor.node(format).unwrap().pin_id(2).unwrap();
    assert_eq!(editor.node(format).unwrap().pin_id(3), Some(output));
    assert_eq!(editor.connections[0].from_pin, 3);
    let reopened = adapter.decode(&adapter.encode(&editor).unwrap()).unwrap();
    assert_eq!(reopened.node(format).unwrap().pin_id(3), Some(output));
    assert_eq!(reopened.connections[0].from_pin, 3);
    let mut branch = adapter.decode(&before).unwrap();
    assert!(branch.add_format_text_argument(format));
    assert_ne!(branch.node(format).unwrap().pin_id(2), Some(first_argument));
    branch.remove_node(format).unwrap();
    assert_ne!(
        branch.add_node(NodeTemplate::FormatText, Vec2::ZERO),
        format
    );
}

#[test]
fn legacy_nodes_and_wires_migrate_deterministically_and_copy_remaps_all_pins() {
    let adapter = BlueprintProjectAdapter::new();
    let mut editor = BlueprintEditor::new();
    let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
    let print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
    editor.connect(begin, 0, print, 0).unwrap();
    let mut old: serde_json::Value =
        serde_json::from_slice(&adapter.encode(&editor).unwrap()).unwrap();
    old["schema_version"] = 1.into();
    for node in old["nodes"].as_array_mut().unwrap() {
        node["id"] = if node["id"] == serde_json::to_value(begin).unwrap() {
            1.into()
        } else {
            2.into()
        };
        node.as_object_mut().unwrap().remove("pins");
    }
    old["connections"][0] = serde_json::json!({"from_node":1,"from_pin":0,"to_node":2,"to_pin":0});
    let mut ids = SequenceIdGenerator::default();
    let asset = ids.generate();
    let bytes = serde_json::to_vec(&old).unwrap();
    assert!(adapter.decode(&bytes).is_err());
    let migration = adapter.migrate_document(asset, &bytes).unwrap().unwrap();
    assert_eq!(
        migration.bytes,
        adapter
            .migrate_document(asset, &bytes)
            .unwrap()
            .unwrap()
            .bytes
    );
    let migrated = adapter.decode(&migration.bytes).unwrap();
    assert!(migrated.compile_runtime_graph().is_ok());
    let copied = adapter
        .duplicate_document(asset, ids.generate(), &migration.bytes, &Default::default())
        .unwrap();
    let copied = adapter.decode(&copied).unwrap();
    assert!(copied.compile_runtime_graph().is_ok());
    let old_nodes: std::collections::BTreeSet<_> =
        migrated.nodes.iter().map(|node| node.id).collect();
    let old_pins: std::collections::BTreeSet<_> = migrated
        .nodes
        .iter()
        .flat_map(|node| (0..node.pin_count()).map(|index| node.pin_id(index).unwrap()))
        .collect();
    for node in copied.nodes {
        assert!(!old_nodes.contains(&node.id));
        for index in 0..node.pin_count() {
            assert!(!old_pins.contains(&node.pin_id(index).unwrap()));
        }
    }
}

#[test]
fn semantic_argument_resize_preserves_output_and_rejects_removed_or_foreign_pins() {
    use cell_semantics::{
        SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
    };
    let mut ids = SequenceIdGenerator::new(70_000);
    let asset: db::AssetId = ids.generate();
    let adapter = BlueprintProjectAdapter::new();
    let mut graph = BlueprintEditor::new();
    let begin = graph.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
    let format = graph.add_node(NodeTemplate::FormatText, Vec2::ZERO);
    let print = graph.add_node(NodeTemplate::PrintString, Vec2::ZERO);
    graph.add_format_text_argument(format);
    let removed_pin = graph.node(format).unwrap().pin_id(2).unwrap();
    let output_pin = graph.node(format).unwrap().pin_id(3).unwrap();
    graph.connect(format, 3, print, 1).unwrap();
    let text = graph.add_node(NodeTemplate::String, Vec2::ZERO);
    graph.connect(text, 0, format, 2).unwrap();
    let name = |value: &str| SemanticName::new(value).unwrap();
    let target = |document: db::AssetId, kind: &str, path: String| {
        SemanticRef::document_path(
            name(kind),
            document.into_raw(),
            SemanticPath::new(path).unwrap(),
        )
    };
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: target(asset, "blueprint.node", format!("graph/main/node/{format}")),
        operation: name("blueprint.property_set"),
        arguments: [
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.arguments".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Number(1.)),
        ]
        .into(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let bytes = adapter.encode(&graph).unwrap();
    let result = adapter.apply_action(asset, &bytes, 0, &request).unwrap();
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    let changed = adapter.decode(&result.bytes).unwrap();
    assert_eq!(changed.node(format).unwrap().pin_id(2), Some(output_pin));
    assert_eq!(changed.connections.len(), 1);
    assert_eq!(changed.connections[0].from_pin, 2);
    let mut savable = changed.clone();
    savable.connect(begin, 0, print, 0).unwrap();
    adapter
        .validate_commit(&adapter.encode(&savable).unwrap())
        .unwrap();
    for (document, pin) in [(asset, removed_pin), (ids.generate(), output_pin)] {
        let invalid = SemanticActionRequest {
            target: target(
                document,
                "blueprint.pin",
                format!("graph/main/node/{format}/pin/{pin}"),
            ),
            operation: name("blueprint.pin_disconnect"),
            arguments: Default::default(),
            expected_revision: Some(1),
            ..request.clone()
        };
        assert!(
            adapter
                .apply_action(asset, &result.bytes, 1, &invalid)
                .is_err()
        );
    }
    let mut invalid = request.clone();
    invalid
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(1.5));
    assert!(adapter.apply_action(asset, &bytes, 0, &invalid).is_err());
    let mut grown = changed.clone();
    assert!(grown.set_format_text_arguments(format, 2));
    assert_ne!(grown.node(format).unwrap().pin_id(2), Some(removed_pin));
    assert_eq!(grown.node(format).unwrap().pin_id(3), Some(output_pin));
}
