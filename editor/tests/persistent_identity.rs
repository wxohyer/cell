use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use editor::{BlueprintEditor, BlueprintProjectAdapter, NodeTemplate};
use math::Vec2;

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
