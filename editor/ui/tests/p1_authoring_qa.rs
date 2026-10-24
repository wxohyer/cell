//! Independent P1 differential checks through the public Domain Adapter contract.
#![cfg(feature = "memory-first-authoring")]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainWorkingState};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{
    UiProjectAdapter,
    layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode},
    widget_ref,
};

fn fixture() -> (
    UiProjectAdapter,
    db::AssetId,
    LayoutDocument,
    ui_editor::NodeId,
) {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(981_100_000).generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let registry = eui::declarative::WidgetFactoryRegistry::default();
    let mut node = UiLayoutNode::new("Label");
    node.name = "qa_label".into();
    let node = doc
        .add_node(
            doc.root,
            0,
            node,
            doc.default_slot(doc.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    (adapter, asset, doc, node)
}
fn text_action(
    asset: db::AssetId,
    node: ui_editor::NodeId,
    revision: u64,
    text: &str,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(981_200_000 + u128::from(revision)).generate(),
        target: widget_ref(asset, node),
        operation: "ui.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("text".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text(text.into()),
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn open(
    adapter: &UiProjectAdapter,
    asset: db::AssetId,
    bytes: &[u8],
) -> Arc<dyn ProjectDomainWorkingState> {
    adapter
        .open_working_state(asset, bytes)
        .unwrap()
        .expect("P1 owning UI root must open a UI with no Blueprint attachment")
}
#[test]
fn p1_independent_text_matches_full_reducer_diff_and_exact_inverse() {
    let (adapter, asset, doc, node) = fixture();
    let original = adapter.encode_layout(&doc).unwrap();
    let mut bytes = original.clone();
    let mut body = open(&adapter, asset, &bytes);
    let values = [
        "",
        "A",
        "中文😀",
        "quote\"slash\\line\n\t\r\u{0001}",
        "short",
        "",
    ];
    let mut edits = vec![];
    for (revision, value) in values.into_iter().enumerate() {
        let action = text_action(asset, node, revision as u64, value);
        let oracle = adapter
            .apply_action(asset, &bytes, revision as u64, &action)
            .unwrap();
        let prepared = body
            .prepare_action(asset, revision as u64, &action)
            .unwrap()
            .expect("supported text must use bounded effect");
        assert_eq!(prepared.diff, oracle.diff, "forward diff at {revision}");
        assert_eq!(
            prepared.reverse_diff, oracle.reverse_diff,
            "reverse diff at {revision}"
        );
        let next = body.transition(&prepared.delta, false).unwrap();
        assert_eq!(
            next.encode(),
            oracle.bytes,
            "canonical full image at {revision}"
        );
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            bytes,
            "exact inverse at {revision}"
        );
        assert!(next.encoded_size_upper_bound() >= oracle.bytes.len());
        edits.push(prepared.delta);
        bytes = oracle.bytes;
        body = next;
    }
    for delta in edits.iter().rev() {
        body = body.transition(delta, true).unwrap();
    }
    assert_eq!(body.encode(), original);
}
#[test]
fn p1_independent_identity_stale_old_value_and_bad_delta_never_change_source() {
    let (adapter, asset, doc, node) = fixture();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let body = open(&adapter, asset, &bytes);
    let action = text_action(asset, node, 5, "accepted");
    let edit = body.prepare_action(asset, 5, &action).unwrap().unwrap();
    let next = body.transition(&edit.delta, false).unwrap();
    assert!(
        next.transition(&edit.delta, false).is_err(),
        "replaying a delta must check its old value"
    );
    for mode in 0..5 {
        let mut request = action.clone();
        match mode {
            0 => {
                request.target = widget_ref(SequenceIdGenerator::new(981_300_000).generate(), node)
            }
            1 => request.target.kind = "scene.entity".parse().unwrap(),
            2 => {
                request.target = widget_ref(asset, SequenceIdGenerator::new(981_400_000).generate())
            }
            3 => request.expected_revision = Some(4),
            _ => request.expected_revision = None,
        }
        assert!(
            body.prepare_action(asset, 5, &request).is_err(),
            "invalid complete identity/revision mode={mode}"
        );
        assert_eq!(body.encode(), bytes);
    }
    let mut corrupt = edit.delta.clone();
    corrupt["asset"] =
        serde_json::to_value(SequenceIdGenerator::new(981_500_000).generate::<db::AssetId>())
            .unwrap();
    assert!(body.transition(&corrupt, false).is_err());
    assert_eq!(body.encode(), bytes);
    assert_eq!(next.transition(&edit.delta, true).unwrap().encode(), bytes);
}

#[test]
fn p1_independent_name_visibility_attributes_and_atomic_name_swap_match_full_diff() {
    let (adapter, asset, mut doc, node) = fixture();
    let registry = eui::declarative::WidgetFactoryRegistry::default();
    let mut second = UiLayoutNode::new("Label");
    second.name = "qa_second".into();
    let second = doc
        .add_node(
            doc.root,
            1,
            second,
            doc.default_slot(doc.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let original = adapter.encode_layout(&doc).unwrap();
    let mut bytes = original.clone();
    let mut body = open(&adapter, asset, &bytes);
    let fields = [
        ("name", SemanticValue::Text("renamed".into())),
        ("visible", SemanticValue::Bool(false)),
        ("attribute.font-size", SemanticValue::Text("21".into())),
        ("attribute.font-size", SemanticValue::Null),
    ];
    let mut deltas = vec![];
    for (revision, (property, value)) in fields.into_iter().enumerate() {
        let mut request = text_action(asset, node, revision as u64, "");
        request.arguments.insert(
            "ui.property_name".parse().unwrap(),
            SemanticValue::Text(property.into()),
        );
        request
            .arguments
            .insert("ui.property_value".parse().unwrap(), value);
        let expected = adapter
            .apply_action(asset, &bytes, revision as u64, &request)
            .unwrap();
        let effect = body
            .prepare_action(asset, revision as u64, &request)
            .unwrap()
            .expect("ordinary field must use typed effect");
        assert_eq!(effect.diff, expected.diff, "{property}");
        assert_eq!(effect.reverse_diff, expected.reverse_diff, "{property}");
        body = body.transition(&effect.delta, false).unwrap();
        assert_eq!(body.encode(), expected.bytes, "{property}");
        deltas.push(effect.delta);
        bytes = expected.bytes;
    }
    use ui_editor::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    let plan = UiAuthorCommandPlan::properties_set(
        Some(asset),
        vec![
            UiPropertyEdit {
                node,
                property: "name".into(),
                value: SemanticValue::Text("qa_second".into()),
            },
            UiPropertyEdit {
                node: second,
                property: "name".into(),
                value: SemanticValue::Text("renamed".into()),
            },
        ],
    )
    .unwrap();
    let request = SemanticActionRequest {
        request_id: SequenceIdGenerator::new(982_000_000).generate(),
        target: widget_ref(asset, plan.target),
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(4),
        dry_run: false,
    };
    let expected = adapter.apply_action(asset, &bytes, 4, &request).unwrap();
    let full_diff_bytes = serde_json::to_vec(&(&expected.diff, &expected.reverse_diff))
        .unwrap()
        .len();
    let mut measured_only = serde_json::to_value((&expected.diff, &expected.reverse_diff)).unwrap();
    fn remove_affordances(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                fields.remove("affordances");
                for field in fields.values_mut() {
                    remove_affordances(field);
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    remove_affordances(value);
                }
            }
            _ => {}
        }
    }
    remove_affordances(&mut measured_only);
    let without_affordances = serde_json::to_vec(&measured_only).unwrap().len();
    eprintln!(
        "two ordinary Label name swap full bidirectional Diff bytes={full_diff_bytes}, measurement-only without affordances={without_affordances}, affordance field contribution={}, original body bytes={}, total new name UTF8 bytes={}",
        full_diff_bytes - without_affordances,
        bytes.len(),
        "qa_second".len() + "renamed".len()
    );
    let effect = body.prepare_action(asset, 4, &request).unwrap().unwrap_or_else(||panic!("ordinary two-Label name swap must stay typed; full_diff_bytes={full_diff_bytes}; {:?}",ui_editor::owning_working::author_work_stats()));
    assert_eq!(effect.diff, expected.diff);
    assert_eq!(effect.reverse_diff, expected.reverse_diff);
    body = body.transition(&effect.delta, false).unwrap();
    assert_eq!(body.encode(), expected.bytes);
    body = body.transition(&effect.delta, true).unwrap();
    for delta in deltas.iter().rev() {
        body = body.transition(delta, true).unwrap();
    }
    assert_eq!(body.encode(), original);
}

#[test]
fn p1_independent_batch_diff_near_and_over_one_mib_uses_explicit_registered_boundary() {
    use ui_editor::author_commands::{UiAuthorCommandPlan, UiPropertyEdit};
    for count in [10usize, 12] {
        let (adapter, asset, mut doc, first) = fixture();
        let registry = eui::declarative::WidgetFactoryRegistry::default();
        let mut nodes = vec![first];
        for index in 1..count {
            let mut node = UiLayoutNode::new("Label");
            node.name = format!("old_{index}");
            nodes.push(
                doc.add_node(
                    doc.root,
                    index,
                    node,
                    doc.default_slot(doc.root, &registry).unwrap(),
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap(),
            );
        }
        let bytes = adapter.encode_layout(&doc).unwrap();
        let body = open(&adapter, asset, &bytes);
        let plan = UiAuthorCommandPlan::properties_set(
            Some(asset),
            nodes
                .iter()
                .enumerate()
                .map(|(index, id)| UiPropertyEdit {
                    node: *id,
                    property: "name".into(),
                    value: SemanticValue::Text(format!("new_{index}")),
                })
                .collect(),
        )
        .unwrap();
        let request = SemanticActionRequest {
            request_id: SequenceIdGenerator::new(983_600_000 + count as u128).generate(),
            target: widget_ref(asset, plan.target),
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(0),
            dry_run: false,
        };
        let expected = adapter.apply_action(asset, &bytes, 0, &request).unwrap();
        let size = serde_json::to_vec(&(&expected.diff, &expected.reverse_diff))
            .unwrap()
            .len();
        let effect = body.prepare_action(asset, 0, &request).unwrap();
        eprintln!(
            "batch_diff_boundary count={count}, bidirectional_diff_bytes={size}, typed={}",
            effect.is_some()
        );
        if count == 10 {
            assert!(size <= 1024 * 1024);
            let effect = effect.expect("near-limit registered batch must remain typed");
            assert_eq!(effect.diff, expected.diff);
            assert_eq!(effect.reverse_diff, expected.reverse_diff);
            let changed = body.transition(&effect.delta, false).unwrap();
            assert_eq!(changed.encode(), expected.bytes);
            assert_eq!(
                changed.transition(&effect.delta, true).unwrap().encode(),
                bytes
            );
        } else {
            assert!(size > 1024 * 1024);
            assert!(
                effect.is_none(),
                "over-budget complete Diff must request the explicit complete fallback"
            );
            assert_eq!(body.encode(), bytes);
        }
    }
}
