use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;

fn fixture(
    enabled: bool,
    value: f64,
    title: &str,
) -> (
    AssetId,
    BlueprintProgramDocument,
    NodeId,
    SemanticActionRequest,
) {
    let mut ids = SequenceIdGenerator::new(896_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = document.main_graph;
    let definition = document.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
    node.enabled = enabled;
    node.property = NodeProperty::Float(value);
    node.title = title.into();
    let id = node.id;
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(node, [17.5, -31.25]);
    let action = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.enabled".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Bool(!enabled),
            ),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    (asset, document, id, action)
}

#[test]
fn enabled_wire2_goldens_and_numeric_proof_dominate_actual_node_delta() {
    assert_eq!(
        json_len(&SemanticDiff::default()),
        DIFF_EMPTY_ENVELOPE as usize
    );
    assert_eq!(DIFF_EMPTY_ENVELOPE, 66);
    assert!(serde_json::from_str::<SemanticDiff>(r#"{"changes":[]}"#).is_err());
    for (enabled, value, title) in [
        (true, 0., "ordinary"),
        (false, -0., "\"\\\n字🚀"),
        (true, f64::MAX, "long"),
        (false, f64::MIN, ""),
    ] {
        let (asset, doc, id, action) = fixture(enabled, value, title);
        let bytes = encode_program(&doc).unwrap();
        let body = open_program(asset, &bytes).unwrap().unwrap();
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let wire = json_len(&action) as u64;
        let bound = prove(state, &action, wire).unwrap().unwrap();
        assert!(bound.fits());
        let pin = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(doc.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
            .pins[0];
        let target = GraphTarget::Definition {
            definition: doc.attachment.inline_definition().unwrap().id,
            graph: doc.main_graph,
        };
        let pin_ref = pin_semantic_ref(asset.into_raw(), target, id, pin);
        assert_eq!(
            json_len(&pin_ref),
            json_len(&action.target) + PIN_REF_GROWTH as usize
        );
        let change = SemanticChange::NodeEnabledChanged {
            target: action.target.clone(),
            before: enabled,
            after: !enabled,
        };
        assert_eq!(
            json_len(&change) - json_len(&action.target) - json_len(&enabled) - json_len(&!enabled),
            NODE_ENABLED_ENVELOPE as usize
        );
        let actual = body.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert_eq!(actual.delta["edit"]["field"], "Enabled");
        assert!(actual.delta.get("topology").is_none());
        assert_eq!(
            json_len(&actual.delta),
            ENABLED_DELTA_ENVELOPE as usize
                + json_len(&asset)
                + json_len(&action.target)
                + json_len(&enabled)
                + json_len(&!enabled)
        );
        assert!(json_len(&actual.delta) as u64 <= bound.delta);
        assert!(
            json_len(&actual.diff) as u64 + json_len(&actual.reverse_diff) as u64 <= bound.pair
        );
        assert_eq!(
            json_len(&actual.diff) + json_len(&actual.reverse_diff),
            3394
        );
        assert_eq!(actual.diff.changes.len(), 4);
        assert_eq!(
            actual
                .diff
                .changes
                .iter()
                .filter(|c| matches!(c, SemanticChange::NodeEnabledChanged { .. }))
                .count(),
            2
        );
        let next = body.transition(&actual.delta, false).unwrap();
        assert_eq!(
            next.transition(&actual.delta, true).unwrap().encode(),
            bytes
        );
    }
}

#[test]
fn enabled_noop_revision_ceiling_fallback_and_cache_work_remain_strict() {
    let (asset, doc, _, mut action) = fixture(true, 1., "same");
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    action.expected_revision = Some(u64::MAX);
    action
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Bool(true));
    let wire = json_len(&action) as u64;
    assert!(prove(state, &action, wire).unwrap().unwrap().fits());
    FLOAT_CACHE_REFRESHES.with(|c| c.set(0));
    let noop = body
        .prepare_action(asset, u64::MAX, &action)
        .unwrap()
        .unwrap();
    assert!(
        body.is_noop_action(asset, u64::MAX, &action, &noop)
            .unwrap()
    );
    assert!(noop.diff.changes.is_empty() && noop.reverse_diff.changes.is_empty());
    assert_eq!(FLOAT_CACHE_REFRESHES.with(|c| c.get()), 2);
    let upper = prepare_upper(state, &action, wire).unwrap();
    assert_eq!(
        upper.work_units,
        upper.staged_bytes + 16 * wire + 2 * cache_refresh_work(state, &action, wire).unwrap()
    );
    action
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Bool(false));
    assert!(body.prepare_action(asset, u64::MAX, &action).is_err());
    action.expected_revision = Some(0);
    assert!(prove(state, &action, u64::MAX).unwrap().is_none());
    let mut unsupported = action.clone();
    unsupported.arguments.insert(
        name("blueprint.property_value"),
        SemanticValue::Text("false".into()),
    );
    assert!(
        prove(state, &unsupported, json_len(&unsupported) as u64)
            .unwrap()
            .is_none()
    );
    let mut other_schema = state.clone();
    other_schema.schema = LIBRARY_SCHEMA;
    assert!(
        prove(&other_schema, &action, json_len(&action) as u64)
            .unwrap()
            .is_none()
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn enabled_formal_preflight_never_scans_or_allocates_author_or_request_text() {
    let (asset, doc, _, action) = fixture(true, -0., "\"\\\n字🚀");
    let adapter = BlueprintProjectAdapter::new();
    assert_eq!(adapter.persistence_descriptor().unwrap().delta_version, 5);
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let wire = json_len(&action) as u64;
    assert!(
        float_title::request_native(&action).unwrap().unwrap() >= native(&action, true).unwrap()
    );
    reset_json_output_work();
    let (upper, allocations) =
        super::super::super::wire_patch::tests::noalloc_wire_hooks::measured(|| {
            adapter.typed_action_upper_bound(asset, body.as_ref(), 0, &action, wire)
        });
    assert!(upper.unwrap().is_some());
    assert_eq!(allocations, 0);
    assert_eq!(json_output_work(), 0);
}

#[test]
fn enabled_source_cache_16k_is_inclusive_and_overflow_keeps_rebuild_reservation() {
    let (asset, mut doc, id, action) = fixture(true, 1., "");
    let graph = doc.main_graph;
    let data = &mut doc
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let node = data.nodes.iter_mut().find(|n| n.id == id).unwrap();
    let fixed = json_len(node);
    node.title = "x".repeat(MAX_DELTA_BYTES / 4 - fixed);
    assert_eq!(json_len(node), MAX_DELTA_BYTES / 4);
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let wire = json_len(&action) as u64;
    let boundary = prove(state, &action, wire).unwrap().unwrap();
    assert_eq!(boundary.node, (MAX_DELTA_BYTES / 4) as u64);
    assert!(
        boundary.fits(),
        "unlike Title, Enabled's paired proof does not grow with old title length"
    );
    let prepared = body.prepare_action(asset, 0, &action).unwrap().unwrap();
    assert_eq!(prepared.delta["edit"]["field"], "Enabled");
    assert_eq!(
        json_len(&prepared.diff) + json_len(&prepared.reverse_diff),
        3394
    );
    let data = &mut doc
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.nodes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .title
        .push('x');
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let over = prove(state, &action, wire).unwrap().unwrap();
    assert_eq!(over.node, (MAX_DELTA_BYTES / 4 + 1) as u64);
    assert!(!over.fits());
    assert!(prepare_upper(state, &action, wire).unwrap().staged_bytes > 0);
}

#[test]
fn enabled_incremental_targets_require_full_owner_identity_change_and_author_witness() {
    let (asset, doc, id, action) = fixture(true, 1., "target");
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let prepared = body.prepare_action(asset, 0, &action).unwrap().unwrap();
    let changes = |diff| {
        vec![cell_project::ProjectChange::Semantic {
            asset,
            diff,
            before_author_revision: Some(0),
            after_author_revision: Some(1),
        }]
    };
    let expected = BlueprintIncrementalTarget::Node {
        graph: GraphTarget::Definition {
            definition: doc.attachment.inline_definition().unwrap().id,
            graph: doc.main_graph,
        },
        node: id,
    };
    assert_eq!(
        project_incremental_targets(&changes(prepared.diff.clone()), asset),
        Some(vec![expected])
    );
    let patch = prepared
        .diff
        .changes
        .iter()
        .find(|c| matches!(c, SemanticChange::NodeEnabledChanged { .. }))
        .unwrap()
        .clone();
    assert!(
        project_incremental_targets(
            &changes(SemanticDiff {
                changes: vec![patch]
            }),
            asset
        )
        .is_none(),
        "state-only receipt cannot grant author footprint"
    );
    for same_value in [true, false] {
        let mut bad = prepared.diff.clone();
        let patch = bad
            .changes
            .iter_mut()
            .find(|c| matches!(c, SemanticChange::NodeEnabledChanged { .. }))
            .unwrap();
        let SemanticChange::NodeEnabledChanged {
            target,
            before,
            after,
        } = patch
        else {
            unreachable!()
        };
        if same_value {
            *after = *before;
        } else {
            let cell_semantics::SemanticIdentity::DocumentPath { document, .. } =
                &mut target.identity
            else {
                unreachable!()
            };
            *document = cell_id::SystemIdGenerator.generate::<AssetId>().into_raw();
        }
        assert!(project_incremental_targets(&changes(bad), asset).is_none());
    }
}
