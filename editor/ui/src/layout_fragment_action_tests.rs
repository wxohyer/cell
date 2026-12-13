use super::*;
use crate::author_commands::UiAuthorCommandPlan;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_ui::StoredLength;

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
    let adapter = UiProjectAdapter::new();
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
fn ui_fragment_discovery_advertises_paste_and_batch_duplicate() {
    for operation in ["ui.widget_paste", "ui.widget_duplicate"] {
        assert!(
            UiProjectAdapter::new()
                .operation_schema()
                .unwrap()
                .operations
                .iter()
                .any(|item| item.action.operation.as_str() == operation)
        );
    }
}

#[test]
fn ui_widget_duplicate_with_slot_overrides_commits_atomically_and_rejects_invalid_requests() {
    let adapter = UiProjectAdapter::new();
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut ids = SequenceIdGenerator::new(600);
    let asset = ids.generate();

    let mut doc = LayoutDocument::new("Canvas Duplicate", UiLayoutNode::new("Canvas"));
    let root = doc.root;
    let first = doc
        .add_node(
            root,
            0,
            UiLayoutNode::new("Button"),
            StoredSlot::Canvas {
                x: 20.,
                y: 30.,
                width: StoredLength::Pixels(100.),
                height: StoredLength::Pixels(40.),
                z_index: 1,
            },
            &registry,
            budget,
        )
        .unwrap();
    let second = doc
        .add_node(
            root,
            1,
            UiLayoutNode::new("Label"),
            StoredSlot::Canvas {
                x: 160.,
                y: 30.,
                width: StoredLength::Pixels(80.),
                height: StoredLength::Pixels(30.),
                z_index: 2,
            },
            &registry,
            budget,
        )
        .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();

    let first_target = StoredSlot::Canvas {
        x: 60.,
        y: 90.,
        width: StoredLength::Pixels(100.),
        height: StoredLength::Pixels(40.),
        z_index: 1,
    };
    let second_target = StoredSlot::Canvas {
        x: 200.,
        y: 90.,
        width: StoredLength::Pixels(80.),
        height: StoredLength::Pixels(30.),
        z_index: 2,
    };
    let plan = UiAuthorCommandPlan::duplicate_nodes_with_slots(
        Some(asset),
        Some(root),
        vec![(first, first_target), (second, second_target)],
    )
    .unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: widget_ref(asset, plan.target),
        operation: name(plan.operation),
        arguments: plan.arguments,
        expected_revision: Some(3),
        dry_run: false,
    };
    let result = adapter.apply_action(asset, &bytes, 3, &request).unwrap();
    let updated = adapter.decode_layout(&result.bytes).unwrap();
    let children = &updated.nodes[&root].children;
    assert_eq!(children.len(), 4);
    assert_eq!(updated.layout(first), doc.layout(first));
    assert_eq!(updated.layout(second), doc.layout(second));
    let clone_slots: Vec<StoredSlot> = children
        .iter()
        .filter(|link| link.child != first && link.child != second)
        .map(|link| link.slot)
        .collect();
    assert_eq!(clone_slots, vec![first_target, second_target]);

    // ui.edits 与 ui.nodes 互斥
    let mut both = request.clone();
    both.arguments.insert(
        name("ui.nodes"),
        SemanticValue::List(vec![SemanticValue::Reference(Box::new(widget_ref(
            asset, first,
        )))]),
    );
    assert!(adapter.apply_action(asset, &bytes, 3, &both).is_err());

    // 重复的 ui.node 项被拒绝
    let dup_plan = UiAuthorCommandPlan::duplicate_nodes_with_slots(
        Some(asset),
        Some(root),
        vec![(first, first_target), (first, second_target)],
    )
    .unwrap();
    let dup_req = SemanticActionRequest {
        request_id: ids.generate(),
        target: widget_ref(asset, dup_plan.target),
        operation: name(dup_plan.operation),
        arguments: dup_plan.arguments,
        expected_revision: Some(3),
        dry_run: false,
    };
    assert!(adapter.apply_action(asset, &bytes, 3, &dup_req).is_err());

    // 与父容器不匹配的 slot 被原子拒绝
    let bad_plan = UiAuthorCommandPlan::duplicate_nodes_with_slots(
        Some(asset),
        Some(root),
        vec![(first, StoredSlot::Content {})],
    )
    .unwrap();
    let bad_req = SemanticActionRequest {
        request_id: ids.generate(),
        target: widget_ref(asset, bad_plan.target),
        operation: name(bad_plan.operation),
        arguments: bad_plan.arguments,
        expected_revision: Some(3),
        dry_run: false,
    };
    assert!(adapter.apply_action(asset, &bytes, 3, &bad_req).is_err());
}
