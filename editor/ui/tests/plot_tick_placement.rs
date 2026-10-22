use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::collections::BTreeMap;
#[test]
fn tick_placement_author_command_roundtrips_and_rejects_invalid_values_atomically() {
    let adapter = ui_editor::UiProjectAdapter::new();
    let asset = SystemIdGenerator.generate();
    let node = cell_ui::UiLayoutNode::new("Plot");
    let id = node.id;
    let doc = ui_editor::layout_document::LayoutDocument::new("Tick placement", node);
    let mut bytes = adapter.encode_layout(&doc).unwrap();
    for (revision, value) in [(0, "axes"), (1, "frame")] {
        let action = SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: ui_editor::UiProjectAdapter::widget_reference(asset, id),
            operation: "ui.property_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("attribute.tick-placement".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text(value.into()),
                ),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        };
        bytes = adapter
            .apply_action(asset, &bytes, revision, &action)
            .unwrap()
            .bytes;
        let reopened = adapter.decode_layout(&bytes).unwrap();
        assert_eq!(reopened.nodes[&id].attributes["tick-placement"], value);
        assert_eq!(adapter.encode_layout(&reopened).unwrap(), bytes);
    }
    let original = bytes.clone();
    let action = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: ui_editor::UiProjectAdapter::widget_reference(asset, id),
        operation: "ui.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("attribute.tick-placement".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text("axis".into()),
            ),
        ]),
        expected_revision: Some(2),
        dry_run: false,
    };
    assert!(adapter.apply_action(asset, &bytes, 2, &action).is_err());
    assert_eq!(bytes, original);
    assert_eq!(
        adapter.decode_layout(&bytes).unwrap().nodes[&id].attributes["tick-placement"],
        "frame"
    );
}
