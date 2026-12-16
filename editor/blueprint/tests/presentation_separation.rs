#[path = "support/format_environment.rs"]
mod format_environment;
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
fn program_roundtrip_preserves_presentation_and_rejects_unknown_node_fields() {
    let mut ids = SequenceIdGenerator::new(9_101_000);
    let asset = ids.generate();
    use cell_project::ProjectDomainAdapter;
    let initial = format_environment::prepared_adapter()
        .create_document(asset)
        .unwrap();
    let mut document = decode_program(&initial).unwrap();
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        panic!("expected inline starter");
    };
    let graph = &mut definition.graphs[0].data;
    let node = &graph.nodes[0];
    graph
        .presentation
        .nodes
        .insert(node.id, NodePresentation::for_node(node, [128., 64.]));
    let bytes = encode_program(&document).unwrap();
    assert_eq!(decode_program(&bytes).unwrap(), document);

    let mut invalid: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let node = &mut invalid["attachment"]["source"]["definition"]["graphs"][0]["data"]["nodes"][0];
    assert!(node.is_object());
    node["unexpected"] = true.into();
    assert!(decode_program(&serde_json::to_vec(&invalid).unwrap()).is_err());
}
