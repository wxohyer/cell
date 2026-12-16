//! 独立完整领域 reducer 对照；本文件不把编辑器投影当作作者事实。
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::*;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn fixture(template: NodeTemplate) -> (db::AssetId, BlueprintProgramDocument, NodeId) {
    let asset = SystemIdGenerator.generate();
    let adapter = format_environment::prepared_adapter();
    let mut doc = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
    let mut node = NodeData::new(SystemIdGenerator.generate(), template);
    if template == NodeTemplate::Float {
        node.property = NodeProperty::Float(0.);
    }
    let id = node.id;
    let graph = doc.main_graph;
    doc.attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(node, [10., 20.]);
    (asset, doc, id)
}
fn request(
    asset: db::AssetId,
    doc: &BlueprintProgramDocument,
    node: NodeId,
    field: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: doc.attachment.inline_definition().unwrap().id,
                graph: doc.main_graph,
            },
            node,
        ),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text(field.into()),
            ),
            ("blueprint.property_value".parse().unwrap(), value),
        ]),
        expected_revision: Some(7),
        dry_run: false,
    }
}
// ADR-0021 permits full owning records and exact sparse fields to express the
// same mutation. Verify every persistence record before comparing ALL residual
// changes; no NodeUpdated/property/relationship is discarded to obtain equality.
fn equivalent_diff(
    asset: db::AssetId,
    target: &SemanticRef,
    field: &str,
    before: &BlueprintProgramDocument,
    after: &BlueprintProgramDocument,
    sparse: &SemanticDiff,
    full: &SemanticDiff,
) {
    let graph_target = GraphTarget::Definition {
        definition: before.attachment.inline_definition().unwrap().id,
        graph: before.main_graph,
    };
    let bg = before
        .attachment
        .inline_definition()
        .unwrap()
        .graph(before.main_graph)
        .unwrap();
    let ag = after
        .attachment
        .inline_definition()
        .unwrap()
        .graph(after.main_graph)
        .unwrap();
    let node = bg
        .nodes
        .iter()
        .find(|n| node_semantic_ref(asset.into_raw(), graph_target, n.id) == *target)
        .unwrap();
    let next = ag.nodes.iter().find(|n| n.id == node.id).unwrap();
    let json = |v: &serde_json::Value| Some(SemanticValue::Text(serde_json::to_string(v).unwrap()));
    let (key, old, new) = match field {
        "blueprint.title" => (
            "behavior.node_title",
            serde_json::to_value(&node.title).unwrap(),
            serde_json::to_value(&next.title).unwrap(),
        ),
        "blueprint.enabled" => (
            "behavior.node_enabled",
            serde_json::to_value(node.enabled).unwrap(),
            serde_json::to_value(next.enabled).unwrap(),
        ),
        "blueprint.value" => (
            "behavior.node_property",
            serde_json::to_value(&node.property).unwrap(),
            serde_json::to_value(&next.property).unwrap(),
        ),
        _ => unreachable!(),
    };
    let expected_sparse = SemanticChange::PropertyChanged {
        target: target.clone(),
        property: key.parse().unwrap(),
        before: json(&old),
        after: json(&new),
    };
    let mut residual_sparse = vec![];
    let mut sparse_records = 0;
    for change in &sparse.changes {
        if matches!(change, SemanticChange::PropertyChanged { property, .. } if property.as_str() == key)
        {
            assert_eq!(
                serde_json::to_vec(change).unwrap(),
                serde_json::to_vec(&expected_sparse).unwrap()
            );
            sparse_records += 1;
        } else {
            residual_sparse.push(change);
        }
    }
    assert_eq!(
        sparse_records, 1,
        "exactly one complete sparse field record"
    );
    let attachment_target =
        attachment_authoring::attachment_ref(asset.into_raw(), before.attachment.slot_id);
    let graph_ref = graph_semantic_ref(asset.into_raw(), graph_target);
    let expected = [
        (
            "behavior.attachment_record",
            attachment_target,
            serde_json::to_string(&before.attachment).unwrap(),
            serde_json::to_string(&after.attachment).unwrap(),
        ),
        (
            "behavior.graph_record",
            graph_ref,
            serde_json::to_string(bg).unwrap(),
            serde_json::to_string(ag).unwrap(),
        ),
    ];
    let mut counts = [0, 0];
    let mut residual_full = vec![];
    for change in &full.changes {
        if let Some(index) = expected.iter().position(|(key,_,_,_)| matches!(change, SemanticChange::PropertyChanged {property,..} if property.as_str() == *key)) {
            let (key, reference, old, new) = &expected[index];
            let wanted = SemanticChange::PropertyChanged { target: reference.clone(), property: key.parse().unwrap(), before: Some(SemanticValue::Text(old.clone())), after: Some(SemanticValue::Text(new.clone())) };
            assert_eq!(serde_json::to_vec(change).unwrap(), serde_json::to_vec(&wanted).unwrap());
            counts[index] += 1;
        } else { residual_full.push(change); }
    }
    assert_eq!(
        counts,
        [1, 1],
        "full owning records cannot be omitted or duplicated"
    );
    assert_eq!(
        serde_json::to_vec(&residual_sparse).unwrap(),
        serde_json::to_vec(&residual_full).unwrap(),
        "all remaining changes in exact order"
    );
    let mut only = before.clone();
    let owned = only
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == before.main_graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == node.id)
        .unwrap();
    match field {
        "blueprint.title" => owned.title = next.title.clone(),
        "blueprint.enabled" => owned.enabled = next.enabled,
        "blueprint.value" => owned.property = next.property.clone(),
        _ => unreachable!(),
    }
    assert_eq!(
        encode_program(&only).unwrap(),
        encode_program(after).unwrap(),
        "only exact owning field changed"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn every_allowed_property_matches_complete_reducer_and_inverse() {
    for (template, field, value) in [
        (
            NodeTemplate::Float,
            "blueprint.title",
            SemanticValue::Text("精确标题".into()),
        ),
        (
            NodeTemplate::Float,
            "blueprint.enabled",
            SemanticValue::Bool(false),
        ),
        (
            NodeTemplate::Float,
            "blueprint.value",
            SemanticValue::Number(42.25),
        ),
        (
            NodeTemplate::Integer,
            "blueprint.value",
            SemanticValue::Integer(42),
        ),
        (
            NodeTemplate::Boolean,
            "blueprint.value",
            SemanticValue::Bool(false),
        ),
        (
            NodeTemplate::Text,
            "blueprint.value",
            SemanticValue::Text("值".into()),
        ),
        // main v4 already exposes these values. DomainFull integration must not
        // restore the earlier four-literal request or template allowlist.
        (
            NodeTemplate::String,
            "blueprint.value",
            SemanticValue::Text("String 完整作者值".into()),
        ),
        (
            NodeTemplate::Name,
            "blueprint.value",
            SemanticValue::Text("Name 完整作者值".into()),
        ),
        (
            NodeTemplate::Object,
            "blueprint.value",
            SemanticValue::Text("Object 完整作者值".into()),
        ),
        (
            NodeTemplate::Color,
            "blueprint.value",
            SemanticValue::List(
                vec![0.25, 0.5, 0.75, 1.0]
                    .into_iter()
                    .map(SemanticValue::Number)
                    .collect(),
            ),
        ),
        (
            NodeTemplate::Vector,
            "blueprint.value",
            SemanticValue::List(
                vec![1.25, -2.5, 3.75]
                    .into_iter()
                    .map(SemanticValue::Number)
                    .collect(),
            ),
        ),
        (
            NodeTemplate::PrintString,
            "blueprint.value",
            SemanticValue::Text("Print String 完整作者值".into()),
        ),
    ] {
        let (asset, doc, node) = fixture(template);
        let before = encode_program(&doc).unwrap();
        let adapter = format_environment::prepared_adapter();
        let state = adapter.open_working_state(asset, &before).unwrap().unwrap();
        let req = request(asset, &doc, node, field, value);
        assert!(
            adapter.supports_incremental_action(&req),
            "main v4 request remains typed: {template:?}"
        );
        let complete = adapter.apply_action(asset, &before, 7, &req).unwrap();
        assert_ne!(
            before, complete.bytes,
            "{template:?}/{field}: changed matrix must change actual codec body; request={:?}",
            req.arguments
        );
        let sparse = state.prepare_action(asset, 7, &req).unwrap().unwrap();
        let after_doc = decode_program(&complete.bytes).unwrap();
        equivalent_diff(
            asset,
            &req.target,
            field,
            &doc,
            &after_doc,
            &sparse.diff,
            &complete.diff,
        );
        equivalent_diff(
            asset,
            &req.target,
            field,
            &after_doc,
            &doc,
            &sparse.reverse_diff,
            &complete.reverse_diff,
        );
        let next = state.transition(&sparse.delta, false).unwrap();
        assert_eq!(next.encode(), complete.bytes, "complete author body");
        assert_eq!(
            next.transition(&sparse.delta, true).unwrap().encode(),
            before
        );
        assert_eq!(state.encode(), before, "retained root immutable");
        let again = state.prepare_action(asset, 7, &req).unwrap().unwrap();
        assert_eq!(again.delta, sparse.delta, "prepare deterministic");
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exact_same_value_proof_is_ephemeral_and_signed_zero_is_authored() {
    let (asset, doc, node) = fixture(NodeTemplate::Float);
    let adapter = format_environment::prepared_adapter();
    let before = encode_program(&doc).unwrap();
    let state = adapter.open_working_state(asset, &before).unwrap().unwrap();
    for value in [0., -0.] {
        let req = request(
            asset,
            &doc,
            node,
            "blueprint.value",
            SemanticValue::Number(value),
        );
        let prepared = state.prepare_action(asset, 7, &req).unwrap().unwrap();
        let noop = state.is_noop_action(asset, 7, &req, &prepared).unwrap();
        if value.is_sign_negative() {
            assert!(!noop);
            let complete = adapter.apply_action(asset, &before, 7, &req).unwrap();
            let after_doc = decode_program(&complete.bytes).unwrap();
            equivalent_diff(
                asset,
                &req.target,
                "blueprint.value",
                &doc,
                &after_doc,
                &prepared.diff,
                &complete.diff,
            );
            equivalent_diff(
                asset,
                &req.target,
                "blueprint.value",
                &after_doc,
                &doc,
                &prepared.reverse_diff,
                &complete.reverse_diff,
            );
            assert_ne!(complete.bytes, before);
            assert_eq!(
                state.transition(&prepared.delta, false).unwrap().encode(),
                complete.bytes
            );
        } else {
            assert!(noop);
            assert!(prepared.diff.changes.is_empty());
            assert!(prepared.reverse_diff.changes.is_empty());
            assert!(
                state.transition(&prepared.delta, false).is_err(),
                "proof is not history"
            );
            assert!(
                adapter
                    .validate_persisted_delta(asset, state.schema(), &prepared.delta)
                    .is_err()
            );
            let mut stale = req.clone();
            stale.expected_revision = Some(6);
            assert!(
                !state
                    .is_noop_action(asset, 7, &stale, &prepared)
                    .unwrap_or(false)
            );
            assert!(
                !state
                    .is_noop_action(asset, 8, &req, &prepared)
                    .unwrap_or(false)
            );
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exact_value_type_and_full_identity_rejections_preserve_root() {
    let (asset, doc, node) = fixture(NodeTemplate::Float);
    let adapter = format_environment::prepared_adapter();
    let before = encode_program(&doc).unwrap();
    let state = adapter.open_working_state(asset, &before).unwrap().unwrap();
    let valid = request(
        asset,
        &doc,
        node,
        "blueprint.value",
        SemanticValue::Number(3.),
    );
    let mut wrong_type = valid.clone();
    wrong_type.arguments.insert(
        "blueprint.property_value".parse().unwrap(),
        SemanticValue::Integer(3),
    );
    let mut wrong_revision = valid.clone();
    wrong_revision.expected_revision = Some(6);
    let mut wrong_owner = valid.clone();
    wrong_owner.target = request(
        SystemIdGenerator.generate(),
        &doc,
        node,
        "blueprint.value",
        SemanticValue::Number(3.),
    )
    .target;
    let mut wrong_node = valid.clone();
    wrong_node.target = request(
        asset,
        &doc,
        SystemIdGenerator.generate(),
        "blueprint.value",
        SemanticValue::Number(3.),
    )
    .target;
    let mut wrong_definition = valid.clone();
    let mut other_doc = doc.clone();
    other_doc.attachment.inline_definition_mut().unwrap().id = SystemIdGenerator.generate();
    wrong_definition.target = request(
        asset,
        &other_doc,
        node,
        "blueprint.value",
        SemanticValue::Number(3.),
    )
    .target;
    let mut wrong_graph = valid.clone();
    other_doc = doc.clone();
    other_doc.main_graph = SystemIdGenerator.generate();
    wrong_graph.target = request(
        asset,
        &other_doc,
        node,
        "blueprint.value",
        SemanticValue::Number(3.),
    )
    .target;
    for invalid in [
        wrong_type,
        wrong_revision,
        wrong_owner,
        wrong_node,
        wrong_definition,
        wrong_graph,
    ] {
        assert!(!matches!(
            state.prepare_action(asset, 7, &invalid),
            Ok(Some(_))
        ));
        assert_eq!(state.encode(), before);
    }
    for template in [
        NodeTemplate::String,
        NodeTemplate::Name,
        NodeTemplate::Color,
        NodeTemplate::Vector,
        NodeTemplate::Object,
    ] {
        let (a, d, n) = fixture(template);
        let bytes = encode_program(&d).unwrap();
        let root = adapter.open_working_state(a, &bytes).unwrap().unwrap();
        // Text is valid for String/Name/Object in main v4; reject the actual
        // wrong typed input rather than treating those supported nodes as forbidden.
        let wrong_value = if matches!(
            template,
            NodeTemplate::String | NodeTemplate::Name | NodeTemplate::Object
        ) {
            SemanticValue::Bool(false)
        } else {
            SemanticValue::Text("rejected".into())
        };
        let invalid = request(a, &d, n, "blueprint.value", wrong_value);
        assert!(!matches!(root.prepare_action(a, 7, &invalid), Ok(Some(_))));
        assert_eq!(root.encode(), bytes);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn revision_ceiling_allows_only_validated_exact_noop() {
    for template in [
        NodeTemplate::Float,
        NodeTemplate::String,
        NodeTemplate::Name,
        NodeTemplate::Object,
        NodeTemplate::Color,
        NodeTemplate::Vector,
        NodeTemplate::PrintString,
    ] {
        let (asset, doc, node) = fixture(template);
        let adapter = format_environment::prepared_adapter();
        let before = encode_program(&doc).unwrap();
        let state = adapter.open_working_state(asset, &before).unwrap().unwrap();
        let n = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(doc.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == node)
            .unwrap();
        let (same, changed) = match &n.property {
            NodeProperty::Float(value) => (
                SemanticValue::Number(*value),
                SemanticValue::Number(*value + 1.0),
            ),
            NodeProperty::Text(value) | NodeProperty::Object(value) => (
                SemanticValue::Text(value.clone()),
                SemanticValue::Text(format!("{value} changed")),
            ),
            NodeProperty::PrintString(settings) => (
                SemanticValue::Text(settings.text.clone()),
                SemanticValue::Text(format!("{} changed", settings.text)),
            ),
            NodeProperty::Color(value) => {
                let same: Vec<_> = value
                    .iter()
                    .map(|v| SemanticValue::Number(f64::from(*v)))
                    .collect();
                let mut changed = same.clone();
                changed[0] = SemanticValue::Number(if value[0] == 0.0 { 1.0 } else { 0.0 });
                (SemanticValue::List(same), SemanticValue::List(changed))
            }
            NodeProperty::Vector(value) => {
                let same: Vec<_> = value.iter().map(|v| SemanticValue::Number(*v)).collect();
                let mut changed = same.clone();
                changed[0] = SemanticValue::Number(value[0] + 1.0);
                (SemanticValue::List(same), SemanticValue::List(changed))
            }
            other => panic!("test template has unexpected property: {other:?}"),
        };
        for (field, same, changed) in [
            (
                "blueprint.title",
                SemanticValue::Text(n.title.clone()),
                SemanticValue::Text(format!("{} changed", n.title)),
            ),
            (
                "blueprint.enabled",
                SemanticValue::Bool(n.enabled),
                SemanticValue::Bool(!n.enabled),
            ),
            ("blueprint.value", same, changed),
        ] {
            let mut req = request(asset, &doc, node, field, same);
            req.expected_revision = Some(u64::MAX);
            let proof = state
                .prepare_action(asset, u64::MAX, &req)
                .unwrap()
                .unwrap();
            assert!(
                state.is_noop_action(asset, u64::MAX, &req, &proof).unwrap(),
                "{template:?}/{field}"
            );
            assert!(state.transition(&proof.delta, false).is_err());
            req.arguments
                .insert("blueprint.property_value".parse().unwrap(), changed);
            assert!(
                state.prepare_action(asset, u64::MAX, &req).is_err(),
                "actual change at revision ceiling: {template:?}/{field}"
            );
            assert_eq!(state.encode(), before);
        }
    }
}
