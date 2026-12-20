//! Real program move proofs; no Editor cache is used as author authority.
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainDeltaResult, ProjectDomainWorkingState};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticValue};
use format_environment::prepared_adapter;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
// The codec observer is process-wide. Serialize this target's observer windows.
static WINDOW: Mutex<()> = Mutex::new(());
fn asset() -> db::AssetId {
    SequenceIdGenerator::new(831_000_000).generate()
}
fn definition_mut(doc: &mut BlueprintProgramDocument) -> &mut BlueprintDefinition {
    match &mut doc.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => panic!("real inline starter required"),
    }
}
fn graph_mut(doc: &mut BlueprintProgramDocument, graph: GraphId) -> &mut GraphData {
    &mut definition_mut(doc)
        .graphs
        .iter_mut()
        .find(|candidate| candidate.id == graph)
        .unwrap()
        .data
}
fn starter() -> (db::AssetId, BlueprintProgramDocument) {
    let a = asset();
    let bytes = prepared_adapter().create_document(a).unwrap();
    (a, decode_program(&bytes).unwrap())
}
fn node(doc: &BlueprintProgramDocument) -> NodeId {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes[0]
        .id
}
fn request(
    a: db::AssetId,
    doc: &BlueprintProgramDocument,
    rev: u64,
    p: [f64; 2],
) -> SemanticActionRequest {
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: graph_semantic_ref(a.into_raw(), graph),
        operation: "blueprint.nodes_move".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.nodes".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_semantic_ref(
                    a.into_raw(),
                    graph,
                    node(doc),
                )))]),
            ),
            (
                "blueprint.positions".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::List(vec![
                    SemanticValue::Number(p[0]),
                    SemanticValue::Number(p[1]),
                ])]),
            ),
        ]),
        expected_revision: Some(rev),
        dry_run: false,
    }
}
fn open(a: db::AssetId, doc: &BlueprintProgramDocument) -> Arc<dyn ProjectDomainWorkingState> {
    prepared_adapter()
        .open_working_state(a, &encode_program(doc).unwrap())
        .unwrap()
        .unwrap()
}
fn prepare(
    s: &Arc<dyn ProjectDomainWorkingState>,
    a: db::AssetId,
    rev: u64,
    r: &SemanticActionRequest,
) -> ProjectDomainDeltaResult {
    s.prepare_action(a, rev, r).unwrap().unwrap()
}
fn proved(
    s: &Arc<dyn ProjectDomainWorkingState>,
    a: db::AssetId,
    rev: u64,
    r: &SemanticActionRequest,
    p: &ProjectDomainDeltaResult,
) -> bool {
    s.is_noop_action(a, rev, r, p).unwrap_or(false)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn repeated_exact_present_move_reprepares_without_body_codec() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let baseline = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let first = request(a, &doc, 0, [96., 48.]);
    let delta = prepare(&state, a, 0, &first);
    let current = state.transition(&delta.delta, false).unwrap();
    let same = request(a, &doc, 1, [96., 48.]);
    assert!(BlueprintProjectAdapter::new().supports_noop_action(&same));
    let capture = BlueprintCodecWorkCapture::start();
    let p = prepare(&current, a, 1, &same);
    assert!(p.diff.changes.is_empty() && p.reverse_diff.changes.is_empty());
    assert!(proved(&current, a, 1, &same, &p));
    let stats = capture.snapshot();
    capture.stop();
    assert_eq!(stats.document_encodes, 0);
    assert_eq!(stats.document_decodes, 0);
    assert_eq!(stats.typed_encode_attempts, 0);
    assert_eq!(stats.typed_decode_attempts, 0);
    assert_eq!(
        state.encode(),
        baseline,
        "historical owning root remains exact"
    );
    let bytes = current.encode();
    let canonical = decode_program(&bytes).unwrap();
    let d = canonical.attachment.inline_definition().unwrap();
    assert_eq!(
        d.graph(canonical.main_graph).unwrap().presentation.nodes[&node(&canonical)].position,
        [96., 48.]
    );
    assert_eq!(encode_program(&canonical).unwrap(), bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn absent_presentation_to_same_coordinates_is_an_authored_change() {
    let _guard = WINDOW.lock().unwrap();
    let (a, mut doc) = starter();
    let n = node(&doc);
    let graph = doc.main_graph;
    graph_mut(&mut doc, graph).presentation.nodes.remove(&n);
    let before = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let r = request(a, &doc, 0, [0., 0.]);
    let p = prepare(&state, a, 0, &r);
    assert!(!proved(&state, a, 0, &r, &p));
    assert!(p.diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged{property,..}if property.as_str()=="behavior.node_presentation")));
    let next = state.transition(&p.delta, false).unwrap();
    let bytes = next.encode();
    assert_ne!(bytes, before);
    let parsed = decode_program(&bytes).unwrap();
    assert!(
        parsed
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .presentation
            .nodes
            .contains_key(&n)
    );
    assert_eq!(next.transition(&p.delta, true).unwrap().encode(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn signed_zero_changes_canonical_image_and_has_complete_inverse_diff() {
    let _guard = WINDOW.lock().unwrap();
    for (old, new) in [(0f32, -0f32), (-0f32, 0f32)] {
        let (a, mut doc) = starter();
        let n = node(&doc);
        let graph = doc.main_graph;
        graph_mut(&mut doc, graph)
            .presentation
            .nodes
            .get_mut(&n)
            .unwrap()
            .position[0] = old;
        let before = encode_program(&doc).unwrap();
        let state = open(a, &doc);
        let r = request(a, &doc, 0, [f64::from(new), 0.]);
        let p = prepare(&state, a, 0, &r);
        assert!(!proved(&state, a, 0, &r, &p));
        for (diff, from, to) in [(&p.diff, old, new), (&p.reverse_diff, new, old)] {
            let coordinates = diff
                .changes
                .iter()
                .filter_map(|c| match c {
                    SemanticChange::PropertyChanged {
                        property,
                        before: Some(SemanticValue::Number(b)),
                        after: Some(SemanticValue::Number(a)),
                        ..
                    } if property.as_str() == "blueprint.position_x" => Some((*b, *a)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(coordinates.len(), 1);
            assert_eq!(coordinates[0].0.to_bits(), f64::from(from).to_bits());
            assert_eq!(coordinates[0].1.to_bits(), f64::from(to).to_bits());
            let records = diff
                .changes
                .iter()
                .filter_map(|c| match c {
                    SemanticChange::PropertyChanged {
                        property,
                        before: Some(SemanticValue::Text(b)),
                        after: Some(SemanticValue::Text(a)),
                        ..
                    } if property.as_str() == "behavior.node_presentation" => Some((b, a)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(records.len(), 1);
            assert_ne!(records[0].0, records[0].1);
        }
        let next = state.transition(&p.delta, false).unwrap();
        let bytes = next.encode();
        assert_ne!(bytes, before);
        let parsed = decode_program(&bytes).unwrap();
        assert_eq!(
            parsed
                .attachment
                .inline_definition()
                .unwrap()
                .graph(graph)
                .unwrap()
                .presentation
                .nodes[&n]
                .position[0]
                .to_bits(),
            new.to_bits()
        );
        assert_eq!(encode_program(&parsed).unwrap(), bytes);
        assert_eq!(next.transition(&p.delta, true).unwrap().encode(), before);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn proof_rejects_foreign_stale_dryrun_nonfinite_and_forged_prepared_data() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let state = open(a, &doc);
    let r = request(a, &doc, 0, [0., 0.]);
    let p = prepare(&state, a, 0, &r);
    assert!(proved(&state, a, 0, &r, &p));
    for kind in 0..5 {
        let mut bad = r.clone();
        match kind {
            0 => bad.expected_revision = Some(1),
            1 => bad.dry_run = true,
            2 => {
                let b: db::AssetId = SequenceIdGenerator::new(832_000_000).generate();
                bad.target = request(b, &doc, 0, [0., 0.]).target;
            }
            3 => {
                bad.arguments.insert(
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::List(vec![
                        SemanticValue::Number(f64::NAN),
                        SemanticValue::Number(0.),
                    ])]),
                );
            }
            _ => {
                bad.arguments.insert(
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(r.target.clone()))]),
                );
            }
        }
        assert!(
            !proved(&state, a, 0, &bad, &p),
            "rejected request case{kind}"
        );
    }
    let mut bad = ProjectDomainDeltaResult {
        delta: p.delta.clone(),
        diff: p.diff.clone(),
        reverse_diff: p.reverse_diff.clone(),
    };
    // Numeric Value equality may collapse signed zero; exact proof must not.
    bad.delta["moves"][0]["after"]["position"][0] = serde_json::json!(-0.0);
    assert!(!proved(&state, a, 0, &r, &bad));
    let mut changed_size = ProjectDomainDeltaResult {
        delta: p.delta.clone(),
        diff: p.diff.clone(),
        reverse_diff: p.reverse_diff.clone(),
    };
    changed_size.delta["moves"][0]["after"]["size"][0] = serde_json::json!(999.0);
    assert!(!proved(&state, a, 0, &r, &changed_size));
    let mut foreign = r.clone();
    foreign.arguments.insert(
        "origin.unregistered".parse().unwrap(),
        SemanticValue::Integer(1),
    );
    assert!(!proved(&state, a, 0, &foreign, &p));
    assert!(
        !BlueprintProjectAdapter::new().supports_noop_action(&SemanticActionRequest {
            operation: "blueprint.node_move".parse().unwrap(),
            ..r
        })
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn grouped_graph_is_outside_the_empty_group_proof() {
    let _guard = WINDOW.lock().unwrap();
    let (a, mut doc) = starter();
    let n = node(&doc);
    let graph = doc.main_graph;
    let group: PresentationId = SequenceIdGenerator::new(834_000_000).generate();
    graph_mut(&mut doc, graph).presentation.groups.insert(
        group,
        CollapsedGroup {
            id: group,
            title: "not scalar proof scope".into(),
            members: vec![n],
            parent: None,
            position: [0., 0.],
            size: [300., 180.],
        },
    );
    let state = open(a, &doc);
    let r = request(a, &doc, 0, [0., 0.]);
    let p = prepare(&state, a, 0, &r);
    assert!(!proved(&state, a, 0, &r, &p));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn descriptor_uses_real_canonical_codec_and_does_not_invent_body_ownership() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let adapter = prepared_adapter();
    let d = adapter.persistence_descriptor().unwrap();
    assert_eq!(
        (d.canonical_codec, d.canonical_version),
        ("cell.blueprint_program", 1)
    );
    assert_eq!(d.working_schema, "cell.blueprint.program-working.v1");
    assert_eq!(d.delta_version, 1);
    assert_eq!(
        d.operations,
        &[
            "blueprint.organize",
            "behavior.function_extract",
            "blueprint.node_create",
            "blueprint.input_event_create",
            "blueprint.key_event_create",
            "blueprint.key_event_set_input",
            "blueprint.key_event_set_modifiers",
            "blueprint.library_call_create",
            "blueprint.node_move",
            "blueprint.nodes_move",
            "blueprint.node_delete",
            "blueprint.nodes_delete",
            "blueprint.pin_connect",
            "blueprint.pin_disconnect",
            "blueprint.property_set",
            "blueprint.library_error_mode",
        ]
    );
    assert_eq!(
        (d.max_body_bytes, d.max_delta_bytes, d.max_paired_diff_bytes),
        (32 * 1024 * 1024, 4 * 1024 * 1024, 8 * 1024 * 1024)
    );
    let canonical = encode_program(&doc).unwrap();
    let compact = serde_json::to_vec(&doc).unwrap();
    assert_ne!(compact, canonical);
    let capture = BlueprintCodecWorkCapture::start();
    assert_eq!(
        adapter.canonical_image_bytes(a, &compact).unwrap(),
        canonical
    );
    let stats = capture.snapshot();
    capture.stop();
    assert_eq!(stats.document_decodes, 1);
    assert_eq!(stats.document_encodes, 1);
    let other: db::AssetId = SequenceIdGenerator::new(835_000_000).generate();
    assert_eq!(
        adapter.canonical_image_bytes(other, &compact).unwrap(),
        canonical,
        "owner-free body content can be reused; Core source binding owns Asset authority"
    );
    let mut bad = doc.clone();
    bad.schema_version = 2;
    assert!(
        adapter
            .canonical_image_bytes(a, &serde_json::to_vec(&bad).unwrap())
            .is_err()
    );
    assert!(
        adapter
            .canonical_image_bytes(a, b"{\"schema_id\":\"wrong\"}")
            .is_err()
    );
    assert!(
        BlueprintLibraryProjectAdapter::new()
            .persistence_descriptor()
            .is_none()
    );
}


fn planned_move_request(
    a: db::AssetId,
    graph: GraphTarget,
    view: &BlueprintEditor,
    revision: u64,
    kind: BlueprintEditKind,
) -> (SemanticActionRequest, &'static str) {
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(a, graph, view, kind)
        .unwrap()
        .unwrap();
    (
        SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(revision),
            dry_run: false,
        },
        plan.label,
    )
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn single_move_lowering_matches_batch_one_and_prepares_before_from_the_real_author_root() {
    let _guard = WINDOW.lock().unwrap();
    let (a, mut doc) = starter();
    let n = node(&doc);
    let main = doc.main_graph;
    graph_mut(&mut doc, main)
        .presentation
        .nodes
        .get_mut(&n)
        .unwrap()
        .position = [12., 7.];
    let baseline = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let (graph, mut view) = BlueprintProjectAdapter::new()
        .decode_graph(&baseline, None)
        .unwrap();
    // The view is NOT the before-image authority. Same IDs but intentionally
    // stale display geometry must not leak into the author delta's before.
    view.nodes
        .iter_mut()
        .find(|node| node.id == n)
        .unwrap()
        .position = math::Vec2::new(9000., 9000.);
    let position = math::Vec2::new(96., 48.);
    let (single, label) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::Move { node: n, position },
    );
    let (batch, batch_label) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::MoveMany {
            positions: vec![(n, position)],
        },
    );
    assert_eq!(label, "移动蓝图节点");
    assert_eq!(batch_label, "移动蓝图选择");
    assert_eq!(single.operation.as_str(), "blueprint.nodes_move");
    assert_eq!(single.target, graph_semantic_ref(a.into_raw(), graph));
    let nodes_key: cell_semantics::SemanticName = "blueprint.nodes".parse().unwrap();
    assert_eq!(
        single.arguments[&nodes_key],
        SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_semantic_ref(
            a.into_raw(),
            graph,
            n
        )))])
    );
    assert_eq!(single.target, batch.target);
    assert_eq!(single.arguments, batch.arguments);
    assert!(
        BlueprintProjectAdapter::new()
            .persistence_descriptor()
            .unwrap()
            .operations
            .contains(&single.operation.as_str())
    );
    let p = prepare(&state, a, 0, &single);
    let q = prepare(&state, a, 0, &batch);
    assert_eq!(p.delta, q.delta);
    assert_eq!(p.diff, q.diff);
    assert_eq!(p.reverse_diff, q.reverse_diff);
    assert_eq!(
        p.delta["moves"][0]["before"]["position"],
        serde_json::json!([12., 7.])
    );
    assert!(!p.diff.changes.is_empty());
    assert!(!proved(&state, a, 0, &single, &p));
    let current = state.transition(&p.delta, false).unwrap();
    assert_eq!(
        current.encode(),
        state.transition(&q.delta, false).unwrap().encode()
    );
    assert_eq!(
        current.transition(&p.delta, true).unwrap().encode(),
        baseline
    );
    assert_eq!(
        state.encode(),
        baseline,
        "retained author root stays unchanged"
    );
    let current_before_noop = current.encode();
    let capture = BlueprintCodecWorkCapture::start();
    let (repeat, _) = planned_move_request(
        a,
        graph,
        &view,
        1,
        BlueprintEditKind::Move { node: n, position },
    );
    let unchanged = prepare(&current, a, 1, &repeat);
    assert!(unchanged.diff.changes.is_empty() && unchanged.reverse_diff.changes.is_empty());
    assert!(proved(&current, a, 1, &repeat, &unchanged));
    let stats = capture.snapshot();
    capture.stop();
    assert_eq!(stats.document_encodes, 0);
    assert_eq!(stats.document_decodes, 0);
    assert_eq!(stats.typed_encode_attempts, 0);
    assert_eq!(stats.typed_decode_attempts, 0);
    assert_eq!(current.encode(), current_before_noop);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn normalized_single_move_keeps_full_owner_graph_node_and_revision_rejections() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let baseline = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let (graph, view) = BlueprintProjectAdapter::new()
        .decode_graph(&baseline, None)
        .unwrap();
    let n = node(&doc);
    let position = math::Vec2::new(36., 18.);
    let (valid, _) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::Move { node: n, position },
    );
    let mut stale = valid.clone();
    stale.expected_revision = Some(1);
    assert_eq!(
        state.prepare_action(a, 0, &stale).err().unwrap().code,
        cell_project::ProjectErrorCode::RevisionConflict
    );
    let foreign_asset: db::AssetId = SequenceIdGenerator::new(853_000_000).generate();
    let (foreign, _) = planned_move_request(
        foreign_asset,
        graph,
        &view,
        0,
        BlueprintEditKind::Move { node: n, position },
    );
    assert!(state.prepare_action(a, 0, &foreign).is_err());
    let GraphTarget::Definition {
        definition,
        graph: actual_graph,
    } = graph;
    for other in [
        GraphTarget::Definition {
            definition: SequenceIdGenerator::new(854_000_000).generate(),
            graph: actual_graph,
        },
        GraphTarget::Definition {
            definition,
            graph: SequenceIdGenerator::new(855_000_000).generate(),
        },
    ] {
        let (foreign, _) = planned_move_request(
            a,
            other,
            &view,
            0,
            BlueprintEditKind::Move { node: n, position },
        );
        assert!(state.prepare_action(a, 0, &foreign).is_err());
    }
    let foreign_node: NodeId = SequenceIdGenerator::new(856_000_000).generate();
    let (foreign, _) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::Move {
            node: foreign_node,
            position,
        },
    );
    assert!(state.prepare_action(a, 0, &foreign).is_err());
    for position in [
        math::Vec2::new(f32::NAN, 0.),
        math::Vec2::new(0., f32::INFINITY),
        math::Vec2::new(10_000_001., 0.),
    ] {
        assert!(
            author_commands::BlueprintAuthorPlan::from_kind_for_graph(
                a,
                graph,
                &view,
                BlueprintEditKind::Move { node: n, position }
            )
            .is_err()
        );
    }
    assert_eq!(
        state.encode(),
        baseline,
        "failed planning/prepare never changes the author root"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn normalized_single_move_preserves_signed_zero_wire_change_and_inverse() {
    let _guard = WINDOW.lock().unwrap();
    for (before, after) in [(0f32, -0f32), (-0f32, 0f32)] {
        let (a, mut doc) = starter();
        let n = node(&doc);
        let main = doc.main_graph;
        graph_mut(&mut doc, main)
            .presentation
            .nodes
            .get_mut(&n)
            .unwrap()
            .position[0] = before;
        let baseline = encode_program(&doc).unwrap();
        let state = open(a, &doc);
        let (graph, view) = BlueprintProjectAdapter::new()
            .decode_graph(&baseline, None)
            .unwrap();
        let (r, _) = planned_move_request(
            a,
            graph,
            &view,
            0,
            BlueprintEditKind::Move {
                node: n,
                position: math::Vec2::new(after, 0.),
            },
        );
        let positions_key: cell_semantics::SemanticName = "blueprint.positions".parse().unwrap();
        let SemanticValue::List(points) = &r.arguments[&positions_key] else {
            panic!("position batch")
        };
        let SemanticValue::List(point) = &points[0] else {
            panic!("position pair")
        };
        let SemanticValue::Number(x) = &point[0] else {
            panic!("numeric x")
        };
        assert_eq!(x.to_bits(), f64::from(after).to_bits());
        let p = prepare(&state, a, 0, &r);
        assert!(!proved(&state, a, 0, &r, &p));
        assert!(p.diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged {property,..} if property.as_str()=="behavior.node_presentation")));
        assert!(p.reverse_diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged {property,..} if property.as_str()=="behavior.node_presentation")));
        let next = state.transition(&p.delta, false).unwrap();
        let bytes = next.encode();
        assert_ne!(bytes, baseline);
        let parsed = decode_program(&bytes).unwrap();
        assert_eq!(
            parsed
                .attachment
                .inline_definition()
                .unwrap()
                .graph(main)
                .unwrap()
                .presentation
                .nodes[&n]
                .position[0]
                .to_bits(),
            after.to_bits()
        );
        assert_eq!(next.transition(&p.delta, true).unwrap().encode(), baseline);
        assert_eq!(state.encode(), baseline);
    }
}
