//! UI 编排效果基础单元测试。

use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectEditSessionId;
fn action(
    _asset: AssetId,
    revision: u64,
    target: cell_semantics::SemanticRef,
    operation: &str,
    args: Vec<(&str, SemanticValue)>,
) -> cell_semantics::SemanticActionRequest {
    cell_semantics::SemanticActionRequest {
        request_id: SequenceIdGenerator::new(77_300 + u128::from(revision)).generate(),
        target,
        operation: operation.parse().unwrap(),
        arguments: args
            .into_iter()
            .map(|(k, v)| (k.parse().unwrap(), v))
            .collect(),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn context(asset: AssetId, seq: u64) -> ProjectDomainPrepareContext {
    ProjectDomainPrepareContext::new(
        SequenceIdGenerator::new(77_400).generate(),
        asset,
        SequenceIdGenerator::new(77_500 + u128::from(seq)).generate(),
        ProjectEditCursor {
            session: SequenceIdGenerator::new(77_900).generate::<ProjectEditSessionId>(),
            seq,
        },
    )
}
#[test]
fn patch_presence_numeric_tokens_and_array_insert_roundtrip_without_document_images() {
    let a:Value=serde_json::from_str(r#"{"attachment":{"source":{"definition":{"variables":[{"id":"a","value":null},{"id":"b","value":-0.0}]}}}}"#).unwrap();
    let b:Value=serde_json::from_str(r#"{"attachment":{"source":{"definition":{"variables":[{"id":"a"},{"id":"b","value":0.0},{"id":"c","value":1}]}}}}"#).unwrap();
    let mut patches = Vec::new();
    diff_records(&a, &b, &mut Vec::new(), &mut patches).unwrap();
    assert!(patches.iter().any(|p| matches!(
        (&p.before, &p.after),
        (Record::Present { value: Value::Null }, Record::Missing)
    )));
    let mut next = a.clone();
    for p in &patches {
        validate_patch(p).unwrap();
        apply_patch(&mut next, p, false).unwrap();
    }
    assert!(same(&next, &b).unwrap());
    for p in patches.iter().rev() {
        apply_patch(&mut next, p, true).unwrap();
    }
    assert!(same(&next, &a).unwrap());
    assert!(!same(&serde_json::json!(-0.0), &serde_json::json!(0.0)).unwrap());
}
#[test]
fn stable_ui_node_records_insert_remove_and_reject_identity_or_order_tampering() {
    let mut ids = SequenceIdGenerator::new(76_000);
    let asset = ids.generate();
    let mut nodes = (0..7)
        .map(|_| ids.generate::<UiNodeId>())
        .collect::<Vec<_>>();
    nodes.sort();
    let record = |id: UiNodeId| serde_json::json!({"id":id,"children":[],"content":{"kind":"builtin","tag":"Label","text":"unchanged"}});
    let before =
        serde_json::json!({"nodes":[record(nodes[1]),record(nodes[3]),record(nodes[5])]});
    for id in [nodes[0], nodes[2], nodes[4], nodes[6]] {
        let mut ordered = vec![nodes[1], nodes[3], nodes[5], id];
        ordered.sort();
        let after =
            serde_json::json!({"nodes":ordered.into_iter().map(record).collect::<Vec<_>>()});
        let mut patches = Vec::new();
        diff_records(&before, &after, &mut Vec::new(), &mut patches).unwrap();
        assert_eq!(
            patches.len(),
            1,
            "inserting a sorted NodeId never rewrites successors"
        );
        let p = &patches[0];
        assert!(
            matches!(p.path.as_slice(),[Segment::Key(key),Segment::Node(found)] if key=="nodes" && *found==id)
        );
        assert!(matches!(p.before, Record::Missing));
        validate_patch(p).unwrap();
        let mut actual = before.clone();
        apply_patch(&mut actual, p, false).unwrap();
        assert!(same(&actual, &after).unwrap());
        apply_patch(&mut actual, p, true).unwrap();
        assert!(same(&actual, &before).unwrap());
        let (forward, reverse) = record_diff(asset, &patches).unwrap();
        assert!(same(&mirror_record_diff(before.clone(), &forward), &after).unwrap());
        assert!(same(&mirror_record_diff(after.clone(), &reverse), &before).unwrap());
        let mut forged = p.clone();
        forged.path[1] = Segment::Node(nodes[3]);
        assert!(validate_patch(&forged).is_err());
        forged.path = vec![Segment::Key("attachment".into()), Segment::Node(id)];
        assert!(validate_patch(&forged).is_err());
        forged.path = vec![Segment::Key("nodes".into()), Segment::Index(0)];
        assert!(validate_patch(&forged).is_err());
    }
    let changed_id = Patch {
        path: vec![
            Segment::Key("nodes".into()),
            Segment::Node(nodes[1]),
            Segment::Key("id".into()),
        ],
        before: Record::Present {
            value: serde_json::to_value(nodes[1]).unwrap(),
        },
        after: Record::Present {
            value: serde_json::to_value(nodes[2]).unwrap(),
        },
    };
    assert!(validate_patch(&changed_id).is_err());
    let mut unsorted = before.clone();
    unsorted["nodes"].as_array_mut().unwrap().swap(0, 2);
    assert!(diff_records(&before, &unsorted, &mut Vec::new(), &mut Vec::new()).is_err());
    let mut duplicate = before.clone();
    duplicate["nodes"][1] = duplicate["nodes"][0].clone();
    assert!(diff_records(&before, &duplicate, &mut Vec::new(), &mut Vec::new()).is_err());
}
fn mirror_record_diff(body: Value, diff: &SemanticDiff) -> Value {
    record_test_mirror::replay(body, diff)
}
#[test]
fn confirmed_ui_ensure_variable_and_exact_inverse_have_local_delta_and_source_birth() {
    let mut ids = SequenceIdGenerator::new(77_000);
    let asset = ids.generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut doc = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    doc.attachment = None;
    let bytes = adapter.encode_layout(&doc).unwrap();
    let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let request = action(
        asset,
        0,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.ensure",
        vec![],
    );
    assert!(body.prepare_action(asset, 0, &request).is_err());
    assert!(body.supports_native_typed_cause_settlement_for(&request));
    let source = context(asset, 0);
    let state = body
        .as_any()
        .unwrap()
        .downcast_ref::<UiOwningWorking>()
        .unwrap();
    let input = request_bytes(&request).unwrap().len() as u64;
    println!(
        "UI_AUTHORING_COST phase=ensure body={} basis={:?} prepare={:?}",
        state.encoded_size_upper_bound(),
        state.full_metadata.authoring_diagnostic(),
        typed_upper(body.as_ref(), &request, input).unwrap()
    );
    let p = body
        .prepare_action_with_context(asset, 0, &request, Some(&source))
        .unwrap()
        .unwrap();
    validate_persisted(asset, &p.delta).unwrap();
    assert!(p.delta.get("before").is_none());
    assert!(p.delta.get("after").is_none());
    println!(
        "UI_AUTHORING_COST phase=ensure transition={:?}",
        body.transition_upper_bound(
            &p.delta,
            false,
            serde_json::to_vec(&p.delta).unwrap().len() as u64
        )
        .unwrap()
    );
    let next = body.transition(&p.delta, false).unwrap();
    assert_eq!(next.transition(&p.delta, true).unwrap().encode(), bytes);
    let again = body
        .prepare_action_with_context(asset, 0, &request, Some(&source))
        .unwrap()
        .unwrap();
    assert!(same(&p.delta, &again.delta).unwrap());
    let changed = body
        .prepare_action_with_context(asset, 0, &request, Some(&context(asset, 1)))
        .unwrap()
        .unwrap();
    assert!(!same(&p.delta, &changed.delta).unwrap());
    let mut forged = p.delta.clone();
    forged["birth"]["command_id"] = changed.delta["birth"]["command_id"].clone();
    assert!(body.transition(&forged, false).is_err());
    let doc = adapter.decode_layout(&next.encode()).unwrap();
    let def = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let request = action(
        asset,
        1,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), def.id),
        "behavior.variable_create",
        vec![
            ("behavior.name", SemanticValue::Text("a".into())),
            (
                "behavior.type",
                blueprint_editor::public_interface::pin_type_semantic(
                    blueprint_definition::PinType::Number,
                ),
            ),
            (
                "behavior.value",
                blueprint_editor::behavior::author_value_semantic(
                    &blueprint_definition::AuthorValue::Number(1.0),
                ),
            ),
        ],
    );
    let prepared = next
        .prepare_action_with_context(asset, 1, &request, Some(&context(asset, 2)))
        .unwrap()
        .unwrap();
    let after = next.transition(&prepared.delta, false).unwrap();
    let current = adapter.decode_layout(&after.encode()).unwrap();
    assert_eq!(
        current
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .variables
            .len(),
        1
    );
    assert!(serde_json::to_vec(&prepared.delta).unwrap().len() < 16_384);
    assert_eq!(
        after.transition(&prepared.delta, true).unwrap().encode(),
        next.encode()
    );
    let mirror = mirror_record_diff(
        serde_json::from_slice(&next.encode()).unwrap(),
        &prepared.diff,
    );
    assert!(same(&mirror, &serde_json::from_slice(&after.encode()).unwrap()).unwrap());
    let back = mirror_record_diff(mirror, &prepared.reverse_diff);
    assert!(same(&back, &serde_json::from_slice(&next.encode()).unwrap()).unwrap());
    let mut bad = prepared.delta.clone();
    bad.as_object_mut().unwrap().remove("plan");
    assert!(validate_persisted(asset, &bad).is_err());
}
#[test]
fn stylesheet_preflight_accounts_new_rule_expansion_and_rejection_is_atomic() {
    let mut ids = SequenceIdGenerator::new(79_000);
    let asset = ids.generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let bytes = adapter.create_document(asset).unwrap();
    let doc = adapter.decode_layout(&bytes).unwrap();
    let snapshot = crate::UiProjectAdapter::owning_snapshot(asset, &doc).unwrap();
    let root_row = snapshot
        .nodes
        .iter()
        .find(|row| row.reference == crate::widget_ref(asset, doc.root))
        .unwrap();
    assert!(
        root_row
            .affordances
            .iter()
            .any(|action| action.operation.as_str() == "ui.stylesheet_set")
    );
    assert!(
        !root_row
            .affordances
            .iter()
            .any(|action| action.operation.as_str() == "ui.plot_curve_create")
    );
    assert!(!root_row.properties["ui.stylesheet"].mutable);
    let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let simple = action(
        asset,
        0,
        crate::widget_ref(asset, doc.root),
        "ui.stylesheet_set",
        vec![(
            "ui.stylesheet",
            SemanticValue::Text("Label { font-size: 16; }".into()),
        )],
    );
    let css = (0..128)
        .map(|i| format!(".card{i}, Label.group{i} {{ font-size: 16; color: #123456; }}\n"))
        .collect::<String>();
    let complex = action(
        asset,
        0,
        crate::widget_ref(asset, doc.root),
        "ui.stylesheet_set",
        vec![("ui.stylesheet", SemanticValue::Text(css))],
    );
    let a = typed_upper(
        body.as_ref(),
        &simple,
        request_bytes(&simple).unwrap().len() as u64,
    )
    .unwrap();
    let b = typed_upper(
        body.as_ref(),
        &complex,
        request_bytes(&complex).unwrap().len() as u64,
    )
    .unwrap();
    assert!(b.work_units > a.work_units);
    assert!(b.staged_bytes > a.staged_bytes);
    let invalid = action(
        asset,
        0,
        crate::widget_ref(asset, doc.root),
        "ui.stylesheet_set",
        vec![(
            "ui.stylesheet",
            SemanticValue::Text(
                "Label { background: url(https://invalid.local/a.png); }".into(),
            ),
        )],
    );
    assert!(validate_local_stylesheet("Image { src: secret; }").is_err());
    assert!(validate_local_stylesheet("Label { background: u/*x*/rl(secret); }").is_err());
    assert!(validate_local_stylesheet("Label { bind/*x*/-property: value; }").is_err());
    assert!(
        body.prepare_action_with_context(asset, 0, &invalid, Some(&context(asset, 0)))
            .is_err()
    );
    assert_eq!(body.encode(), bytes);
    let mut wide = complex.clone();
    wide.arguments.insert(
        "ui.stylesheet".parse().unwrap(),
        SemanticValue::Text("Label { font-size:16; }\n".repeat(12_000)),
    );
    assert!(
        body.prepare_action_with_context(asset, 0, &wide, Some(&context(asset, 1)))
            .is_err()
    );
    assert_eq!(body.encode(), bytes);
}
#[test]
fn widget_birth_uses_original_project_command_and_noop_proofs_cannot_persist() {
    let mut ids = SequenceIdGenerator::new(78_000);
    let asset = ids.generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let bytes = adapter.create_document(asset).unwrap();
    let root = adapter.decode_layout(&bytes).unwrap().root;
    let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let r = action(
        asset,
        0,
        crate::widget_ref(asset, root),
        "ui.widget_create",
        vec![
            ("ui.widget_kind", SemanticValue::Text("VBox".into())),
            ("ui.name", SemanticValue::Text("Lesson".into())),
        ],
    );
    let a = body
        .prepare_action_with_context(asset, 0, &r, Some(&context(asset, 0)))
        .unwrap()
        .unwrap();
    let b = body
        .prepare_action_with_context(asset, 0, &r, Some(&context(asset, 1)))
        .unwrap()
        .unwrap();
    assert!(!same(&a.delta, &b.delta).unwrap());
    let next = body.transition(&a.delta, false).unwrap();
    assert_eq!(next.transition(&a.delta, true).unwrap().encode(), bytes);
    assert!(!body.requires_transition_budget());
    assert!(body.requires_transition_budget_for(&a.delta));
    let property = action(
        asset,
        0,
        crate::widget_ref(asset, root),
        "ui.property_set",
        vec![
            ("ui.property_name", SemanticValue::Text("text".into())),
            ("ui.property_value", SemanticValue::Text("note".into())),
        ],
    );
    let old_property = body.prepare_action(asset, 0, &property).unwrap().unwrap();
    assert_eq!(
        old_property.delta["schema_id"],
        effect::UI_PROPERTY_RECORDS_SCHEMA
    );
    assert!(body.requires_transition_budget_for(&old_property.delta));
    assert!(body.supports_native_typed_cause_settlement_for(&property));
    let doc = adapter.decode_layout(&next.encode()).unwrap();
    let child = doc.nodes.values().find(|n| n.name == "Lesson").unwrap().id;
    let deleting = action(
        asset,
        1,
        crate::widget_ref(asset, child),
        "ui.widget_delete",
        vec![],
    );
    assert!(next.prepare_action(asset, 1, &deleting).is_err());
    let removal = next
        .prepare_action_with_context(asset, 1, &deleting, Some(&context(asset, 1)))
        .unwrap()
        .unwrap();
    assert_eq!(removal.delta["schema_id"], UI_AUTHORING_EFFECT_SCHEMA);
    assert!(next.requires_transition_budget_for(&removal.delta));
    let r = action(
        asset,
        0,
        crate::widget_ref(asset, root),
        "ui.stylesheet_set",
        vec![("ui.stylesheet", SemanticValue::Text(String::new()))],
    );
    let p = body
        .prepare_action_with_context(asset, 0, &r, Some(&context(asset, 2)))
        .unwrap()
        .unwrap();
    assert!(body.is_noop_action(asset, 0, &r, &p).unwrap());
    assert!(validate_persisted(asset, &p.delta).is_err());
}
