use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn action(
    asset: AssetId,
    target: NodeId,
    revision: u64,
    operation: &str,
    arguments: Vec<(&str, SemanticValue)>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(100).generate(),
        target: widget_ref(asset, target),
        operation: name(operation),
        arguments: arguments
            .into_iter()
            .map(|(key, value)| (name(key), value))
            .collect(),
        expected_revision: Some(revision),
        dry_run: false,
    }
}

#[test]
fn ui_fragment_actions_are_headless_and_reject_stale_foreign_and_ambiguous_requests() {
    let adapter = UiProjectAdapter::layout_authoring();
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut ids = SequenceIdGenerator::new(300);
    let source_asset = ids.generate();
    let target_asset = ids.generate();
    let mut source = adapter
        .decode_layout(&adapter.create_layout_document(source_asset).unwrap())
        .unwrap();
    let source_root = source.root;
    let source_id = source
        .add_node(
            source_root,
            0,
            UiLayoutNode::new("Label"),
            source.default_slot(source_root, &registry).unwrap(),
            &registry,
            budget,
        )
        .unwrap();
    source.nodes.get_mut(&source_id).unwrap().text = "copied snapshot".into();
    let payload = source
        .copy_fragment(&[source_id], &registry, budget)
        .unwrap()
        .encode(&registry, budget)
        .unwrap();
    source
        .delete_subtrees(vec![source_id], &registry, budget)
        .unwrap();
    let bytes = adapter.create_layout_document(target_asset).unwrap();
    let target = adapter.decode_layout(&bytes).unwrap();
    let request = action(
        target_asset,
        target.root,
        7,
        "ui.widget_paste",
        vec![("ui.fragment", SemanticValue::Text(payload))],
    );
    let result = adapter
        .apply_action(target_asset, &bytes, 7, &request)
        .unwrap();
    let pasted = adapter.decode_layout(&result.bytes).unwrap();
    let new_id = pasted.nodes[&target.root].children[0].child;
    assert_ne!(source_id, new_id);
    assert_eq!(pasted.nodes[&new_id].text, "copied snapshot");
    assert!(!result.diff.changes.is_empty());
    let before = snapshot(target_asset, 7, &target).unwrap();
    let after = snapshot(target_asset, 8, &pasted).unwrap();
    assert_eq!(
        result.diff,
        cell_semantics::diff_complete_snapshots(&before, &after).unwrap()
    );
    let mut stale = request.clone();
    stale.expected_revision = Some(6);
    assert!(
        adapter
            .apply_action(target_asset, &bytes, 7, &stale)
            .is_err()
    );
    let mut foreign = request.clone();
    foreign.target = widget_ref(source_asset, target.root);
    assert!(
        adapter
            .apply_action(target_asset, &bytes, 7, &foreign)
            .is_err()
    );
    let mut ambiguous = request;
    ambiguous.arguments.insert(
        name("ui.source"),
        SemanticValue::Reference(Box::new(widget_ref(target_asset, target.root))),
    );
    assert!(
        adapter
            .apply_action(target_asset, &bytes, 7, &ambiguous)
            .is_err()
    );
    assert_eq!(adapter.encode_layout(&target).unwrap(), bytes);
    let duplicate = action(
        target_asset,
        new_id,
        8,
        "ui.widget_duplicate",
        vec![(
            "ui.nodes",
            SemanticValue::List(vec![SemanticValue::Reference(Box::new(widget_ref(
                target_asset,
                new_id,
            )))]),
        )],
    );
    let result = adapter
        .apply_action(target_asset, &result.bytes, 8, &duplicate)
        .unwrap();
    assert_eq!(adapter.decode_layout(&result.bytes).unwrap().nodes.len(), 3);
}

#[test]
fn ui_fragment_discovery_preserves_legacy_paste_without_advertising_batch_duplicate() {
    for operation in ["ui.widget_paste", "ui.widget_duplicate"] {
        assert!(
            UiProjectAdapter::layout_authoring()
                .operation_schema()
                .unwrap()
                .operations
                .iter()
                .any(|item| item.action.operation.as_str() == operation)
        );
        assert_eq!(
            UiProjectAdapter::new()
                .operation_schema()
                .unwrap()
                .operations
                .iter()
                .any(|item| item.action.operation.as_str() == operation),
            operation == "ui.widget_paste"
        );
    }
}
