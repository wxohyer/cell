use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, NodeId, NodeId) {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(820_000).generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let registry = WidgetFactoryRegistry::default();
    let mut frame = UiLayoutNode::new("Frame");
    frame.name = "frame".into();
    frame.attributes.insert("padding".into(), "12".into());
    let mut content = UiLayoutNode::new("AnchorPanel");
    content.name = "old_content".into();
    let old = content.id;
    let frame = doc
        .add_node_with_content(
            doc.root,
            0,
            crate::layout_document::UiContentContainer {
                node: frame,
                content,
            },
            doc.default_slot(doc.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let mut label = UiLayoutNode::new("Label");
    label.name = "old_label".into();
    label.text = "confirmed content".into();
    doc.add_node(
        old,
        0,
        label,
        doc.default_slot(old, &registry).unwrap(),
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    (adapter, asset, doc, frame, old)
}

fn action(asset: AssetId, target: NodeId, kind: &str) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(820_100).generate(),
        target: widget_ref(asset, target),
        operation: name("ui.widget_replace_content"),
        arguments: BTreeMap::from([
            (name("ui.widget_kind"), SemanticValue::Text(kind.into())),
            (name("ui.name"), SemanticValue::Text("new_content".into())),
        ]),
        expected_revision: Some(5),
        dry_run: false,
    }
}

#[test]
fn content_replacement_preserves_container_and_reports_the_complete_removed_subtree() {
    let (adapter, asset, doc, frame, old) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let old_ids = [old, doc.nodes[&old].children[0].child];
    for kind in ["VBox", "Frame"] {
        let result = adapter
            .apply_action(asset, &bytes, 5, &action(asset, frame, kind))
            .unwrap();
        let next = adapter.decode_layout(&result.bytes).unwrap();
        let new = next.nodes[&frame].children[0].child;
        assert_eq!(next.nodes[&frame].children.len(), 1);
        assert_eq!(next.nodes[&frame].children[0].slot, StoredSlot::Content {});
        assert_eq!(next.nodes[&new].tag, kind);
        assert_eq!(next.nodes[&frame].attributes, doc.nodes[&frame].attributes);
        assert_eq!(next.layout(frame), doc.layout(frame));
        assert_eq!(next.root, doc.root);
        assert_eq!(next.stylesheet, doc.stylesheet);
        assert!(!doc.nodes.contains_key(&new));
        assert!(old_ids.iter().all(|id| !next.nodes.contains_key(id)));
        if kind == "Frame" {
            let links = &next.nodes[&new].children;
            assert_eq!(links.len(), 1);
            assert_eq!(next.nodes[&links[0].child].tag, "AnchorPanel");
            assert!(!doc.nodes.contains_key(&links[0].child));
        }
        let before = snapshot(asset, 5, &doc).unwrap();
        let after = snapshot(asset, 6, &next).unwrap();
        let mut expected = cell_semantics::diff_complete_snapshots(&before, &after).unwrap();
        expected.changes.insert(
            0,
            SemanticChange::PropertyChanged {
                target: widget_ref(asset, doc.root),
                property: name("ui.structure_record"),
                before: Some(SemanticValue::Text(
                    String::from_utf8(bytes.clone()).unwrap(),
                )),
                after: Some(SemanticValue::Text(
                    String::from_utf8(result.bytes.clone()).unwrap(),
                )),
            },
        );
        assert_eq!(result.diff, expected,);
        let mut expected_reverse =
            cell_semantics::diff_complete_snapshots(&after, &before).unwrap();
        expected_reverse.changes.insert(
            0,
            SemanticChange::PropertyChanged {
                target: widget_ref(asset, doc.root),
                property: name("ui.structure_record"),
                before: Some(SemanticValue::Text(
                    String::from_utf8(result.bytes.clone()).unwrap(),
                )),
                after: Some(SemanticValue::Text(
                    String::from_utf8(bytes.clone()).unwrap(),
                )),
            },
        );
        assert_eq!(result.reverse_diff, expected_reverse);
        let removed = result
            .diff
            .changes
            .iter()
            .filter(|change| matches!(change, SemanticChange::NodeRemoved { .. }))
            .count();
        assert_eq!(removed, old_ids.len());
    }
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
}

#[test]
fn content_replacement_rejects_invalid_targets_parameters_revisions_and_identity_reuse() {
    let (adapter, asset, mut doc, frame, old) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let valid = action(asset, frame, "VBox");
    let mut invalid = vec![action(asset, doc.root, "VBox"), action(asset, old, "VBox")];
    invalid.push(action(asset, frame, "ApplicationLayerHost"));
    let mut stale = valid.clone();
    stale.expected_revision = Some(4);
    invalid.push(stale);
    let mut foreign = valid.clone();
    foreign.target = widget_ref(SequenceIdGenerator::new(820_200).generate(), frame);
    invalid.push(foreign);
    for (key, value) in [
        ("ui.name", SemanticValue::Text("root".into())),
        ("ui.name", SemanticValue::Integer(1)),
        ("ui.fragment", SemanticValue::Text("{}".into())),
        ("ui.on_click", SemanticValue::Text("anything".into())),
    ] {
        let mut request = valid.clone();
        request.arguments.insert(name(key), value);
        invalid.push(request);
    }
    for request in invalid {
        assert!(adapter.apply_action(asset, &bytes, 5, &request).is_err());
    }
    let registry = WidgetFactoryRegistry::default();
    let mut reused = UiLayoutNode::new("VBox");
    reused.id = old;
    reused.name = "replacement".into();
    assert!(
        doc.replace_content(frame, reused, None, &registry, LayoutBudget::default())
            .is_err()
    );
    assert_eq!(adapter.encode_layout(&doc).unwrap(), bytes);
    let old_label = doc.nodes[&old].children[0].child;
    doc.delete_subtree(old_label, &registry, LayoutBudget::default())
        .unwrap();
    let compact_bytes = adapter.encode_layout(&doc).unwrap();
    assert_eq!(doc.nodes.len(), 3);
    let mut nested = UiLayoutNode::new("Frame");
    nested.name = "replacement".into();
    let mut seed = UiLayoutNode::new("AnchorPanel");
    seed.name = "seed".into();
    assert!(
        doc.replace_content(
            frame,
            nested,
            Some(seed),
            &registry,
            LayoutBudget {
                max_nodes: 3,
                ..LayoutBudget::default()
            },
        )
        .is_err()
    );
    assert_eq!(adapter.encode_layout(&doc).unwrap(), compact_bytes);
}

#[test]
fn content_replacement_supports_optional_empty_and_occupied_content() {
    let (adapter, asset, mut doc, _, _) = fixture();
    let registry = WidgetFactoryRegistry::default();
    let mut size_box = UiLayoutNode::new("SizeBox");
    size_box.name = "optional_content_host".into();
    let host = doc
        .add_node(
            doc.root,
            1,
            size_box,
            doc.default_slot(doc.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let first = adapter
        .apply_action(
            asset,
            &adapter.encode_layout(&doc).unwrap(),
            5,
            &action(asset, host, "Label"),
        )
        .unwrap();
    let occupied = adapter.decode_layout(&first.bytes).unwrap();
    let old = occupied.nodes[&host].children[0].child;
    let mut request = action(asset, host, "VBox");
    request.expected_revision = Some(6);
    let second = adapter
        .apply_action(asset, &first.bytes, 6, &request)
        .unwrap();
    let next = adapter.decode_layout(&second.bytes).unwrap();
    assert!(!next.nodes.contains_key(&old));
    assert_eq!(next.nodes[&host].children.len(), 1);
    let link = next.nodes[&host].children[0];
    assert_eq!(link.slot, StoredSlot::Content {});
    assert_eq!(next.nodes[&link.child].tag, "VBox");
    assert!(!occupied.nodes.contains_key(&link.child));
}

#[test]
fn content_replacement_discovery_is_current_and_target_specific() {
    let (adapter, asset, doc, frame, _) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let has_action = |node: &SemanticNode| {
        node.affordances
            .iter()
            .any(|a| a.operation.as_str() == "ui.widget_replace_content")
    };
    let view = adapter
        .query_snapshot_with_project(
            db::ProjectManifest::new(
                cell_id::IdGeneratorExt::generate::<db::ProjectId>(&mut cell_id::SystemIdGenerator),
                "Current domain query",
            )
            .project_id,
            asset,
            &bytes,
            5,
        )
        .unwrap();
    for node in &view.nodes {
        assert_eq!(
            has_action(node),
            reference_widget(&node.reference).is_ok_and(|id| id == frame)
        );
    }
    assert!(
        adapter
            .operation_schema()
            .unwrap()
            .operations
            .iter()
            .any(|op| {
                op.action.operation.as_str() == "ui.widget_replace_content"
                    && op.action.parameters[0]
                        .schema
                        .allowed
                        .contains(&SemanticValue::Text("VBox".into()))
            })
    );
}
