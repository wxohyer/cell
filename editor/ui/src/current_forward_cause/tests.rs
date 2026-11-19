use super::*;
use crate::project_adapter::domain_full_oracle_tests::allocation_meter::measure;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

struct Quote;
impl ProjectDomainPreparationBudget for Quote {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

#[test]
fn verified_ui_cause_reproduces_paired_diffs_and_rejects_different_intent_and_birth() {
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut ids = SequenceIdGenerator::new(0x74c20);
    let asset = ids.generate();
    let source = adapter
        .open_working_state(asset, &adapter.create_layout_document(asset).unwrap())
        .unwrap()
        .unwrap();
    let root = crate::UiProjectAdapter::initial_root(asset);
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    );
    let other_context = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        ids.generate(),
        context.source_cursor(),
    );
    for (operation, args, changed_key, changed_value) in [
        (
            "ui.property_set",
            [
                ("ui.property_name", "name"),
                ("ui.property_value", "renamed"),
            ],
            "ui.property_value",
            "another name",
        ),
        (
            "ui.widget_create",
            [("ui.widget_kind", "Label"), ("ui.name", "born")],
            "ui.name",
            "another widget",
        ),
    ] {
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: crate::widget_ref(asset, root),
            operation: operation.parse().unwrap(),
            arguments: args
                .into_iter()
                .map(|(key, value)| (key.parse().unwrap(), SemanticValue::Text(value.into())))
                .collect(),
            expected_revision: Some(0),
            dry_run: false,
        };
        let delta = source
            .prepare_action_with_context(asset, 0, &request, Some(&context))
            .unwrap()
            .unwrap();
        adapter
            .validate_persisted_delta(asset, source.schema(), &delta.delta)
            .unwrap();
        let result = source.transition(&delta.delta, false).unwrap();
        let verified = ProjectDomainVerifiedForwardCause {
            request: &request,
            context,
            before_revision: 0,
            after_revision: 1,
            source: source.as_ref(),
            result: result.as_ref(),
            delta: &delta.delta,
            request_bytes: serde_json::to_vec(&request).unwrap().len() as u64,
            delta_bytes: serde_json::to_vec(&delta.delta).unwrap().len() as u64,
        };
        let upper = quote(&verified, &mut Quote).unwrap();
        let (pair, allocation) = measure(|| verify(&verified));
        let pair = pair.unwrap();
        assert_eq!(pair.forward, delta.diff);
        assert_eq!(pair.reverse, delta.reverse_diff);
        assert!(allocation.allocated <= upper.staged_bytes, "{allocation:?}");
        assert!(allocation.peak <= upper.resident_bytes, "{allocation:?}");
        let mut changed = request.clone();
        changed.arguments.insert(
            changed_key.parse().unwrap(),
            SemanticValue::Text(changed_value.into()),
        );
        assert!(
            verify(&ProjectDomainVerifiedForwardCause {
                request: &changed,
                ..verified
            })
            .is_err()
        );
        if operation == "ui.widget_create" {
            assert!(
                verify(&ProjectDomainVerifiedForwardCause {
                    context: other_context,
                    ..verified
                })
                .is_err()
            );
            let recovered = result.transition(&delta.delta, true).unwrap();
            assert!(
                verify(&ProjectDomainVerifiedForwardCause {
                    source: recovered.as_ref(),
                    ..verified
                })
                .is_err()
            );
        }
    }
}

#[test]
fn verified_ui_cause_rejects_noncanonical_blueprint_insert_with_same_typed_result() {
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut ids = SequenceIdGenerator::new(0x74d20);
    let asset = ids.generate();
    let project = ids.generate();
    let session = ids.generate();
    let initial = adapter
        .open_working_state(asset, &adapter.create_layout_document(asset).unwrap())
        .unwrap()
        .unwrap();
    let ensure = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        operation: "behavior.ensure".parse().unwrap(),
        arguments: Default::default(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let ensure_context = ProjectDomainPrepareContext::new(
        project,
        asset,
        ids.generate(),
        ProjectEditCursor { session, seq: 0 },
    );
    let created = initial
        .prepare_action_with_context(asset, 0, &ensure, Some(&ensure_context))
        .unwrap()
        .unwrap();
    let source = initial.transition(&created.delta, false).unwrap();
    let doc = adapter.decode_layout(&source.encode()).unwrap();
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let target = blueprint_editor::GraphTarget::Definition {
        definition: definition.id,
        graph: definition.main_event_graph.unwrap(),
    };
    let kind = blueprint_editor::BlueprintNodeRegistry::new()
        .definition(blueprint_definition::NodeTemplate::Float)
        .kind
        .to_string();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
        operation: "blueprint.node_create".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.node_kind".parse().unwrap(),
                SemanticValue::Text(kind),
            ),
            (
                "blueprint.position_x".parse().unwrap(),
                SemanticValue::Number(0.0),
            ),
            (
                "blueprint.position_y".parse().unwrap(),
                SemanticValue::Number(16.0),
            ),
        ]),
        expected_revision: Some(1),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        project,
        asset,
        ids.generate(),
        ProjectEditCursor { session, seq: 1 },
    );
    let prepared = source
        .prepare_action_with_context(asset, 1, &request, Some(&context))
        .unwrap()
        .unwrap();
    let result = source.transition(&prepared.delta, false).unwrap();
    let verified = ProjectDomainVerifiedForwardCause {
        request: &request,
        context,
        before_revision: 1,
        after_revision: 2,
        source: source.as_ref(),
        result: result.as_ref(),
        delta: &prepared.delta,
        request_bytes: serde_json::to_vec(&request).unwrap().len() as u64,
        delta_bytes: serde_json::to_vec(&prepared.delta).unwrap().len() as u64,
    };
    let upper = quote(&verified, &mut Quote).unwrap();
    let (pair, allocation) = measure(|| verify(&verified));
    let pair = pair.unwrap();
    assert_eq!(pair.forward, prepared.diff);
    assert_eq!(pair.reverse, prepared.reverse_diff);
    assert!(allocation.allocated <= upper.staged_bytes, "{allocation:?}");
    assert!(allocation.peak <= upper.resident_bytes, "{allocation:?}");

    let mut forged = prepared.delta.clone();
    let node = &mut forged["plan"]["edit"]["delta"]["node_insert"]["node"];
    assert!(node.get("dynamic_pins").is_none());
    node["dynamic_pins"] = serde_json::json!([]);
    let mut integer_coordinate = prepared.delta.clone();
    integer_coordinate["plan"]["edit"]["delta"]["node_insert"]["presentation"]["position"][0] =
        serde_json::json!(0);
    for noncanonical in [forged, integer_coordinate] {
        adapter
            .validate_persisted_delta(asset, source.schema(), &noncanonical)
            .unwrap();
        let forged_result = source.transition(&noncanonical, false).unwrap();
        assert_eq!(forged_result.encode(), result.encode());
        let error = verify(&ProjectDomainVerifiedForwardCause {
            result: forged_result.as_ref(),
            delta: &noncanonical,
            delta_bytes: serde_json::to_vec(&noncanonical).unwrap().len() as u64,
            ..verified
        })
        .err()
        .expect("noncanonical persisted child must not prove its cause");
        assert!(error.message.contains("canonical encoding"), "{error:?}");
    }
}
