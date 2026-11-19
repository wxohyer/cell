//! Raw request extent is checked before owning request/plan/alias decoding. A
//! large legitimate deletion Delta is not mistaken for a large request.
use super::*;
use crate::project_adapter::domain_full_oracle_tests::allocation_meter;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainPreparationBudget;
struct Environment([u64; 3]);
impl ProjectDomainPreparationBudget for Environment {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        let mut next = self.0;
        for (i, v) in [w, s, r].into_iter().enumerate() {
            next[i] = next[i]
                .checked_sub(v)
                .ok_or_else(|| budget("hint fixture environment"))?;
        }
        self.0 = next;
        Ok(())
    }
}
fn fixture() -> (
    crate::UiProjectAdapter,
    AssetId,
    Arc<dyn ProjectDomainWorkingState>,
    Value,
    Vec<u8>,
) {
    let mut ids = SequenceIdGenerator::new(0x3dc910);
    let asset = ids.generate();
    let adapter = crate::UiProjectAdapter::new();
    adapter
        .prepare_environment(&mut Environment([256 << 20, 64 << 20, 64 << 20]))
        .unwrap();
    let mut doc = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    let mut node = crate::layout_document::UiLayoutNode::new_with_id("Label", ids.generate());
    node.text = "large child payload ".repeat(16384);
    let child = node.id;
    let registry = cell_ui_eui::author_registry();
    let slot = doc.default_slot(doc.root, &registry).unwrap();
    doc.add_node(
        doc.root,
        0,
        node,
        slot,
        &registry,
        crate::layout_document::LayoutBudget::default(),
    )
    .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let plan = crate::author_commands::UiAuthorCommandPlan::delete_nodes(Some(asset), vec![child])
        .unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: crate::widget_ref(asset, plan.target),
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(0),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    let delta = root
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap()
        .delta;
    (adapter, asset, root, delta, bytes)
}
#[test]
fn large_child_delta_with_short_original_request_keeps_exact_hint_and_roundtrips() {
    let (adapter, asset, root, delta, bytes) = fixture();
    let actual = serde_json::to_vec(&delta["request"]).unwrap().len() as u64;
    assert!(actual < 2048);
    assert_eq!(request_extent_hint(&delta).unwrap(), actual);
    assert_eq!(checked_raw_request(&delta).unwrap().1, actual);
    assert!(serde_json::to_vec(&delta).unwrap().len() as u64 > actual * 100);
    adapter
        .validate_persisted_delta(asset, root.schema(), &delta)
        .unwrap();
    let removed = root.transition(&delta, false).unwrap();
    assert_eq!(removed.transition(&delta, true).unwrap().encode(), bytes);
    let (_, allocation) = allocation_meter::measure(|| checked_raw_request(&delta).unwrap());
    assert_eq!(
        allocation.allocated, 0,
        "successful raw extent verification borrows the Value and allocates no DTO"
    );
}
#[test]
fn every_owning_consumer_rejects_missing_forged_or_overflow_hint_before_large_payload_allocation() {
    let (adapter, asset, root, delta, bytes) = fixture();
    let actual = request_extent_hint(&delta).unwrap();
    let mut bad = Vec::new();
    let mut missing = delta.clone();
    missing.as_object_mut().unwrap().remove("request_bytes");
    bad.push(missing);
    for hint in [
        serde_json::json!(0),
        serde_json::json!(true),
        serde_json::json!(1.0),
        serde_json::json!(-1),
        serde_json::json!(u64::MAX),
        serde_json::json!(262145u64),
        serde_json::json!(1),
        serde_json::json!(actual + 1),
        serde_json::json!(actual - 1),
    ] {
        let mut value = delta.clone();
        value["request_bytes"] = hint;
        bad.push(value);
    }
    let mut overlong = delta.clone();
    overlong["request"]["arguments"]
        .as_object_mut()
        .unwrap()
        .insert(
            "ui.extra".into(),
            serde_json::to_value(SemanticValue::Text("x".repeat(256 * 1024))).unwrap(),
        );
    overlong["request_bytes"] = serde_json::json!(1);
    bad.push(overlong);
    for (index, value) in bad.iter().enumerate() {
        let wire = serde_json::to_vec(value).unwrap().len() as u64;
        for consumer in 0..5 {
            let (result, allocation) = allocation_meter::measure(|| match consumer {
                0 => checked_raw_request(value).map(|_| ()),
                1 => adapter.validate_persisted_delta(asset, root.schema(), value),
                2 => root
                    .transition_budget_upper_bound(value, false, wire)
                    .map(|_| ()),
                3 => root.transition(value, false).map(|_| ()),
                _ => root.transition(value, true).map(|_| ()),
            });
            assert!(
                result.is_err(),
                "case {index} consumer {consumer} must reject"
            );
            assert!(
                allocation.allocated <= 4096,
                "case {index} consumer {consumer}: only fixed diagnostics may allocate; owning long child/request data before raw guard is forbidden: {allocation:?}"
            );
        }
        assert_eq!(
            root.encode(),
            bytes,
            "rejection keeps accepted author source exact"
        );
    }
}
