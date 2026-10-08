use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn moving_and_resizing_changes_only_presentation() {
    let mut editor = BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::Float, math::Vec2::new(20., 30.));
    let before = editor.to_graph_data().unwrap();
    editor.move_node(node, math::Vec2::new(40., 60.));
    editor.node_mut(node).unwrap().size = math::Vec2::new(250., 140.);
    let after = editor.to_graph_data().unwrap();
    assert_eq!(before.nodes, after.nodes);
    assert_eq!(before.connections, after.connections);
    assert_ne!(before.presentation, after.presentation);
    let json = serde_json::to_value(&after).unwrap();
    assert!(json["nodes"][0].get("position").is_none());
    assert!(json["nodes"][0].get("size").is_none());
    let reopened = BlueprintEditor::from_graph_data(&after).unwrap();
    assert_eq!(
        reopened.node(node).unwrap().position,
        math::Vec2::new(40., 60.)
    );
    assert_eq!(
        reopened.node(node).unwrap().size,
        math::Vec2::new(250., 140.)
    );
}

#[test]
fn a_logic_only_graph_has_a_non_mutating_default_view() {
    let mut ids = SequenceIdGenerator::new(9_100_000);
    let node = NodeData::new(ids.generate(), NodeTemplate::Float);
    let data = GraphData {
        nodes: vec![node],
        ..Default::default()
    };
    let before = serde_json::to_vec(&data).unwrap();
    let view = BlueprintEditor::from_graph_data(&data).unwrap();
    assert_eq!(view.nodes.len(), 1);
    assert_eq!(before, serde_json::to_vec(&data).unwrap());
    assert!(data.presentation.nodes.is_empty());
}

#[test]
fn explicit_migration_preserves_logic_identity_and_original_bytes() {
    let mut ids = SequenceIdGenerator::new(9_101_000);
    let asset = ids.generate();
    use cell_project::ProjectDomainAdapter;
    let initial = BlueprintProjectAdapter::new()
        .create_document(asset)
        .unwrap();
    let mut document = decode_program(&initial).unwrap();
    let definition = document
        .attachment
        .source
        .inline_definition()
        .unwrap()
        .clone();
    let mut definition = definition;
    for graph in &mut definition.graphs {
        for node in &graph.data.nodes {
            graph
                .data
                .presentation
                .nodes
                .insert(node.id, NodePresentation::for_node(node, [0., 0.]));
        }
    }
    if let BehaviorSource::Inline { definition: stored } = &mut document.attachment.source {
        *stored = definition;
    }
    let bytes = encode_program(&document).unwrap();
    let mut legacy: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let graph = &mut legacy["attachment"]["source"]["definition"]["graphs"][0]["data"];
    assert!(graph.is_object());
    let presentation = graph
        .as_object_mut()
        .unwrap()
        .remove("presentation")
        .unwrap();
    for node in graph["nodes"].as_array_mut().unwrap() {
        let id = node["id"].as_str().unwrap().to_owned();
        node["position"] = presentation["nodes"][&id]["position"].clone();
        node["size"] = presentation["nodes"][&id]["size"].clone();
    }
    let original = serde_json::to_vec(&legacy).unwrap();
    let backup = original.clone();
    let migrated = presentation_migration::migrate_node_presentation(&original).unwrap();
    assert_eq!(original, backup);
    assert_eq!(
        decode_program(&migrated).unwrap(),
        decode_program(&bytes).unwrap()
    );
}
