//! 普通资源的结构 delta 与原完整 reducer 必须得到同一作者结果。
use super::*;
use crate::{UiProjectAdapter, widget_ref};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticName, SemanticValue as V};

fn key(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn action(
    asset: AssetId,
    node: UiNodeId,
    revision: u64,
    operation: &str,
    args: Vec<(&str, V)>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(8_150_000 + u128::from(revision)).generate(),
        target: widget_ref(asset, node),
        operation: key(operation),
        arguments: args.into_iter().map(|(k, v)| (key(k), v)).collect(),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn fixture() -> (
    UiProjectAdapter,
    AssetId,
    Arc<dyn ProjectDomainWorkingState>,
    UiNodeId,
) {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(8_100_000).generate();
    let bytes = adapter.create_document(asset).unwrap();
    let root = adapter.decode_layout(&bytes).unwrap().root;
    (
        adapter,
        asset,
        UiProjectAdapter::new()
            .open_working_state(asset, &bytes)
            .unwrap()
            .unwrap(),
        root,
    )
}
fn context(asset: AssetId, revision: u64) -> cell_project::ProjectDomainPrepareContext {
    cell_project::ProjectDomainPrepareContext::new(
        SequenceIdGenerator::new(8_190_000).generate(),
        asset,
        SequenceIdGenerator::new(8_190_200 + u128::from(revision)).generate(),
        cell_project::ProjectEditCursor {
            session: SequenceIdGenerator::new(8_190_100).generate(),
            seq: revision,
        },
    )
}
fn prepare(
    state: &Arc<dyn ProjectDomainWorkingState>,
    asset: AssetId,
    revision: u64,
    request: &SemanticActionRequest,
) -> ProjectDomainDeltaResult {
    state
        .prepare_action_with_context(asset, revision, request, Some(&context(asset, revision)))
        .unwrap()
        .unwrap()
}
fn apply(
    state: &Arc<dyn ProjectDomainWorkingState>,
    asset: AssetId,
    revision: u64,
    request: &SemanticActionRequest,
) -> (Arc<dyn ProjectDomainWorkingState>, ProjectDomainDeltaResult) {
    let adapter = UiProjectAdapter::new();
    let prepared = prepare(state, asset, revision, request);
    let full = blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
        asset,
        revision,
        request,
        &context(asset, revision),
        || adapter.apply_action(asset, &state.encode(), revision, request),
    )
    .unwrap();
    {
        let before: serde_json::Value = serde_json::from_slice(&state.encode()).unwrap();
        let after: serde_json::Value = serde_json::from_slice(&full.bytes).unwrap();
        let mirrored = crate::owning_working::authoring_effect::record_test_mirror::replay(
            before.clone(),
            &prepared.diff,
        );
        assert_eq!(
            serde_json::to_vec(&mirrored).unwrap(),
            serde_json::to_vec(&after).unwrap()
        );
        let restored = crate::owning_working::authoring_effect::record_test_mirror::replay(
            after,
            &prepared.reverse_diff,
        );
        assert_eq!(
            serde_json::to_vec(&restored).unwrap(),
            serde_json::to_vec(&before).unwrap()
        );
    }
    adapter
        .validate_persisted_delta(asset, state.schema(), &prepared.delta)
        .unwrap();
    let next = state.transition(&prepared.delta, false).unwrap();
    assert_eq!(next.encode(), full.bytes);
    let cold = adapter
        .open_working_state(asset, &next.encode())
        .unwrap()
        .unwrap();
    assert_eq!(
        next.preparation_metrics(),
        cold.preparation_metrics(),
        "typed structure must rebuild the complete Full preparation metadata",
    );
    (next, prepared)
}

#[test]
fn resource_ui_create_preserves_single_content_ids_history_and_property_fast_path() {
    let (adapter, asset, state, root) = fixture();
    let original = state.encode();
    let request = action(
        asset,
        root,
        0,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("Frame".into()))],
    );
    let prepared = prepare(&state, asset, 0, &request);
    assert_eq!(prepared.delta, prepare(&state, asset, 0, &request).delta);
    let (border_state, create) = apply(&state, asset, 0, &request);
    let doc = adapter.decode_layout(&border_state.encode()).unwrap();
    assert_eq!(doc.nodes.len(), 3);
    let border = doc.nodes.values().find(|n| n.tag == "Frame").unwrap().id;
    let content = doc.nodes[&border].children[0].child;
    assert_eq!(doc.nodes[&content].tag, "AnchorPanel");
    assert_ne!(content, border);
    let request = action(
        asset,
        content,
        1,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("Label".into()))],
    );
    let (label_state, _) = apply(&border_state, asset, 1, &request);
    let label = adapter
        .decode_layout(&label_state.encode())
        .unwrap()
        .nodes
        .values()
        .find(|n| n.tag == "Label")
        .unwrap()
        .id;
    let property = action(
        asset,
        label,
        2,
        "ui.property_set",
        vec![
            ("ui.property_name", V::Text("text".into())),
            ("ui.property_value", V::Text("结构之后继续编辑".into())),
        ],
    );
    let patch = label_state
        .prepare_action(asset, 2, &property)
        .unwrap()
        .unwrap();
    assert_eq!(patch.delta["schema_id"], effect::UI_PROPERTY_RECORDS_SCHEMA);
    let edited = label_state.transition(&patch.delta, false).unwrap();
    assert_eq!(
        adapter.decode_layout(&edited.encode()).unwrap().nodes[&label].text,
        "结构之后继续编辑"
    );
    let request = action(
        asset,
        border,
        3,
        "ui.widget_replace_content",
        vec![("ui.widget_kind", V::Text("Button".into()))],
    );
    let (replaced, replace) = apply(&edited, asset, 3, &request);
    let doc = adapter.decode_layout(&replaced.encode()).unwrap();
    assert!(!doc.nodes.contains_key(&content));
    assert!(!doc.nodes.contains_key(&label));
    assert_eq!(
        doc.nodes[&doc.nodes[&border].children[0].child].tag,
        "Button"
    );
    let restored = replaced.transition(&replace.delta, true).unwrap();
    assert_eq!(restored.encode(), edited.encode());
    let cold = adapter
        .open_working_state(asset, &restored.encode())
        .unwrap()
        .unwrap();
    let delete = action(asset, border, 4, "ui.widget_delete", vec![]);
    let (deleted, remove) = apply(&cold, asset, 4, &delete);
    assert_eq!(
        adapter
            .decode_layout(&deleted.encode())
            .unwrap()
            .nodes
            .len(),
        1
    );
    assert_eq!(
        deleted.transition(&remove.delta, true).unwrap().encode(),
        cold.encode()
    );
    assert_eq!(
        border_state
            .transition(&create.delta, true)
            .unwrap()
            .encode(),
        original
    );
}

#[test]
fn resource_ui_reparent_reorder_slot_exactness_and_cold_continue() {
    let (adapter, asset, state, root) = fixture();
    let a = action(
        asset,
        root,
        0,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("AnchorPanel".into()))],
    );
    let (one, _) = apply(&state, asset, 0, &a);
    let first = adapter.decode_layout(&one.encode()).unwrap().nodes[&root].children[0].child;
    let b = action(
        asset,
        root,
        1,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("AnchorPanel".into()))],
    );
    let (two, _) = apply(&one, asset, 1, &b);
    let second = adapter.decode_layout(&two.encode()).unwrap().nodes[&root].children[1].child;
    let create = action(
        asset,
        first,
        2,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("Button".into()))],
    );
    let (three, _) = apply(&two, asset, 2, &create);
    let button = adapter.decode_layout(&three.encode()).unwrap().nodes[&first].children[0].child;
    let reparent = action(
        asset,
        button,
        3,
        "ui.widget_reparent",
        vec![
            (
                "ui.parent",
                V::Reference(Box::new(widget_ref(asset, second))),
            ),
            ("ui.index", V::Integer(0)),
            ("ui.layout_policy", V::Text("reset".into())),
        ],
    );
    let (moved, movement) = apply(&three, asset, 3, &reparent);
    assert_eq!(
        adapter
            .decode_layout(&moved.encode())
            .unwrap()
            .parent_of(button),
        Some(second)
    );
    assert_eq!(
        moved.transition(&movement.delta, true).unwrap().encode(),
        three.encode()
    );
    let reorder = action(
        asset,
        second,
        4,
        "ui.widget_reorder",
        vec![("ui.index", V::Integer(0))],
    );
    let (ordered, _) = apply(&moved, asset, 4, &reorder);
    assert_eq!(
        adapter.decode_layout(&ordered.encode()).unwrap().nodes[&root].children[0].child,
        second
    );
    let mut slot = *adapter
        .decode_layout(&ordered.encode())
        .unwrap()
        .layout(first)
        .unwrap();
    if let crate::layout_document::StoredSlot::Overlay { item, .. } = &mut slot {
        item.margin[0] = -0.0;
    }
    let layout = action(
        asset,
        first,
        5,
        "ui.layout_set",
        vec![("ui.slot", UiProjectAdapter::slot_value(&slot).unwrap())],
    );
    let (positioned, position) = apply(&ordered, asset, 5, &layout);
    assert_ne!(
        positioned.encode(),
        ordered.encode(),
        "explicit negative zero is a real author byte change"
    );
    assert!(!position.diff.changes.is_empty());
    assert_eq!(
        positioned
            .transition(&position.delta, true)
            .unwrap()
            .encode(),
        ordered.encode()
    );
    let cold = adapter
        .open_working_state(asset, &positioned.encode())
        .unwrap()
        .unwrap();
    assert_eq!(cold.encode(), positioned.encode());
}

#[test]
fn resource_ui_noop_proof_stale_foreign_and_forged_history_are_rejected() {
    let (adapter, asset, state, root) = fixture();
    let create = action(
        asset,
        root,
        0,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("Button".into()))],
    );
    let (next, made) = apply(&state, asset, 0, &create);
    let child = adapter.decode_layout(&next.encode()).unwrap().nodes[&root].children[0].child;
    let same = action(
        asset,
        child,
        1,
        "ui.widget_reorder",
        vec![("ui.index", V::Integer(0))],
    );
    let proof = prepare(&next, asset, 1, &same);
    reset_author_work_stats();
    assert!(next.is_noop_action(asset, 1, &same, &proof).unwrap());
    assert_eq!(
        author_work_stats().materializations,
        0,
        "no-op check must not encode its author root"
    );
    stop_author_work_stats();
    let other_root = next
        .as_any()
        .unwrap()
        .downcast_ref::<UiOwningWorking>()
        .unwrap()
        .clone();
    assert!(
        !other_root.is_noop_action(asset, 1, &same, &proof).unwrap(),
        "proof cache is bound to the original immutable root"
    );
    assert!(proof.diff.changes.is_empty());
    assert!(
        adapter
            .validate_persisted_delta(asset, next.schema(), &proof.delta)
            .is_err()
    );
    assert!(next.transition(&proof.delta, false).is_err());
    assert!(next.prepare_action(asset, 2, &same).is_err());
    let mut foreign = create.clone();
    foreign.target = widget_ref(SequenceIdGenerator::new(9_000_000).generate(), root);
    assert!(state.prepare_action(asset, 0, &foreign).is_err());
    let mut forged = made.delta.clone();
    forged["after"] = "bad".into();
    assert!(
        adapter
            .validate_persisted_delta(asset, state.schema(), &forged)
            .is_err()
    );
    assert!(state.transition(&forged, false).is_err());
    let mut wrong_action = made.delta.clone();
    wrong_action["request"]["operation"] = "ui.binding_set".into();
    assert!(state.transition(&wrong_action, false).is_err());
    let mut huge = made.delta;
    huge["after"] = "x".repeat(MAX_STRUCTURE_EFFECT_BYTES + 1).into();
    assert_eq!(
        state.transition(&huge, false).err().unwrap().code,
        cell_project::ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(state.encode(), adapter.create_document(asset).unwrap());
}

#[test]
fn resource_ui_new_author_revision_does_not_reuse_retired_widget_identity() {
    let (adapter, asset, state, root) = fixture();
    let original = action(
        asset,
        root,
        0,
        "ui.widget_create",
        vec![("ui.widget_kind", V::Text("Button".into()))],
    );
    let (created, _) = apply(&state, asset, 0, &original);
    let retired = adapter.decode_layout(&created.encode()).unwrap().nodes[&root].children[0].child;
    let remove = action(asset, retired, 1, "ui.widget_delete", vec![]);
    let (empty, _) = apply(&created, asset, 1, &remove);
    assert_eq!(empty.encode(), state.encode());
    // RequestId 不充当服务端去重；新的作者基线必须派生新的持久身份。
    let mut reissue = original;
    reissue.expected_revision = Some(2);
    let (recreated, prepared) = apply(&empty, asset, 2, &reissue);
    assert_eq!(prepared.delta, prepare(&empty, asset, 2, &reissue).delta);
    let current =
        adapter.decode_layout(&recreated.encode()).unwrap().nodes[&root].children[0].child;
    assert_ne!(current, retired);
}
