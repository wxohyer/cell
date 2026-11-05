//! Real allocator observations for the complete move producer window. Fixture
//! construction and body opening are outside the meter; the immutable source
//! remains borrowed, and the returned Delta/Diffs stay alive through its end.
use super::super::super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainTypedActionUpperBound};
use wire_patch::tests::noalloc_wire_hooks::{measured, measured_peak_retained_bytes};

#[path = "../../../tests/support/pin_shape_sdk.rs"]
mod sdk_source;

fn document(count: usize) -> (AssetId, BlueprintProgramDocument, GraphTarget, Vec<NodeId>) {
    let mut ids = SequenceIdGenerator::new(0x4d4f_5645_1000);
    let asset = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    assert!(count >= data.nodes.len());
    while data.nodes.len() < count {
        let node = NodeData::new(ids.generate(), NodeTemplate::Text);
        data.push_node(node, [0., 8.]);
    }
    for (index, node) in data.nodes.iter().enumerate() {
        data.presentation.nodes.insert(
            node.id,
            NodePresentation::for_node(node, [index as f32, 8.]),
        );
    }
    assert!(data.presentation.groups.is_empty());
    let nodes = data.nodes.iter().map(|node| node.id).collect();
    (asset, doc, target, nodes)
}

fn graph_mut(doc: &mut BlueprintProgramDocument) -> &mut GraphData {
    let graph = doc.main_graph;
    &mut doc
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|candidate| candidate.id == graph)
        .unwrap()
        .data
}

fn open(asset: AssetId, doc: &BlueprintProgramDocument) -> Arc<dyn ProjectDomainWorkingState> {
    let bytes = encode_program(doc).unwrap();
    open_program(asset, &bytes).unwrap().unwrap()
}

fn request(
    asset: AssetId,
    graph: GraphTarget,
    nodes: &[NodeId],
    positions: &[[f64; 2]],
    batch: bool,
    revision: u64,
) -> SemanticActionRequest {
    assert_eq!(nodes.len(), positions.len());
    assert!(batch || nodes.len() == 1);
    let mut ids = SequenceIdGenerator::new(0x4d4f_5645_2000);
    let (target, operation, arguments) = if batch {
        (
            graph_semantic_ref(asset.into_raw(), graph),
            name("blueprint.nodes_move"),
            BTreeMap::from([
                (
                    name("blueprint.nodes"),
                    SemanticValue::List(
                        nodes
                            .iter()
                            .map(|node| {
                                SemanticValue::Reference(Box::new(node_semantic_ref(
                                    asset.into_raw(),
                                    graph,
                                    *node,
                                )))
                            })
                            .collect(),
                    ),
                ),
                (
                    name("blueprint.positions"),
                    SemanticValue::List(
                        positions
                            .iter()
                            .map(|position| {
                                SemanticValue::List(vec![
                                    SemanticValue::Number(position[0]),
                                    SemanticValue::Number(position[1]),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        )
    } else {
        (
            node_semantic_ref(asset.into_raw(), graph, nodes[0]),
            name("blueprint.node_move"),
            BTreeMap::from([
                (
                    name("blueprint.position_x"),
                    SemanticValue::Number(positions[0][0]),
                ),
                (
                    name("blueprint.position_y"),
                    SemanticValue::Number(positions[0][1]),
                ),
            ]),
        )
    };
    SemanticActionRequest {
        request_id: ids.generate(),
        target,
        operation,
        arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}

fn axes(upper: ProjectDomainTypedActionUpperBound) -> (u64, u64, u64) {
    (upper.work_units, upper.staged_bytes, upper.resident_bytes)
}

struct Observation {
    upper: ProjectDomainTypedActionUpperBound,
    prepared: ProjectDomainDeltaResult,
    noop: bool,
    peak: usize,
    cumulative: usize,
    retained: usize,
}

fn observe(
    label: &str,
    body: &Arc<dyn ProjectDomainWorkingState>,
    asset: AssetId,
    revision: u64,
    action: &SemanticActionRequest,
    expected_local: Option<bool>,
) -> Observation {
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let wire = json_len(action) as u64;
    let adapter = BlueprintProjectAdapter::new();
    let (local, local_allocations) = measured(|| super::prepare(state, action, wire));
    let local = local.unwrap();
    if let Some(expected) = expected_local {
        assert_eq!(local.is_some(), expected, "{label}: local eligibility");
    }
    assert_eq!(local_allocations, 0, "{label}: borrowed local budget hook");
    let (upper, allocations) =
        measured(|| adapter.typed_action_upper_bound(asset, body.as_ref(), revision, action, wire));
    let upper = upper.unwrap().unwrap();
    if let Some(local) = local {
        assert_eq!(allocations, 0, "{label}: integrated typed budget hook");
        assert_eq!(
            axes(upper),
            axes(local),
            "{label}: production selects local proof"
        );
    }
    // The original hot ceilings remain a separate gate, even when this local
    // proof is much smaller than the old whole-root preparation estimate.
    assert!(upper.work_units <= 256 << 20, "{label}: original work cap");
    assert!(
        upper.staged_bytes <= 64 << 20,
        "{label}: original stage cap"
    );
    assert!(
        upper.resident_bytes <= 64 << 20,
        "{label}: original resident cap"
    );
    let (result, peak, cumulative, retained) = measured_peak_retained_bytes(|| {
        let prepared = body
            .prepare_action(asset, revision, action)?
            .ok_or_else(|| invalid("test move did not reach the real producer"))?;
        // Batch exact no-op performs a second complete prepare and compares
        // its proof. Keep the first result alive while measuring that path.
        let noop = body.is_noop_action(asset, revision, action, &prepared)?;
        Ok::<_, ProjectCommandError>((prepared, noop))
    });
    let (prepared, noop) = result.unwrap();
    assert!(
        peak > 0 && retained > 0,
        "{label}: allocator window must observe real output"
    );
    assert!(
        peak as u64 <= upper.staged_bytes,
        "{label}: peak={peak} upper={upper:?}"
    );
    if local.is_some() {
        // The new local proof sums the complete preparation allocation. The
        // unchanged generic fallback promises peak admission, not cumulative
        // allocation over all sequentially freed temporary buffers.
        assert!(
            cumulative as u64 <= upper.staged_bytes,
            "{label}: cumulative={cumulative} upper={upper:?}"
        );
    }
    assert!(
        retained as u64 <= upper.resident_bytes,
        "{label}: retained={retained} upper={upper:?}"
    );
    println!(
        "MOVE_ALLOCATION {label} peak={peak} cumulative={cumulative} retained={retained} noop={noop} upper={upper:?}"
    );
    Observation {
        upper,
        prepared,
        noop,
        peak,
        cumulative,
        retained,
    }
}

#[test]
fn real_single_and_batch_move_allocations_fit_from_one_to_eight_hundred_nodes() {
    for count in [1usize, 32, 100, 600, 800] {
        let (asset, doc, graph, nodes) = document(count);
        let body = open(asset, &doc);
        for batch in [false, true] {
            let selected = if batch && count > 1 {
                vec![0, count / 2, count - 1]
            } else {
                vec![0]
            };
            let ids: Vec<_> = selected.iter().map(|index| nodes[*index]).collect();
            for changed in [false, true] {
                let positions: Vec<_> = selected
                    .iter()
                    .map(|index| [*index as f64 + if changed { 41. } else { 0. }, 8.])
                    .collect();
                let action = request(asset, graph, &ids, &positions, batch, 0);
                let row = observe(
                    &format!("nodes={count} batch={batch} changed={changed}"),
                    &body,
                    asset,
                    0,
                    &action,
                    if count >= 600 { Some(true) } else { None },
                );
                assert_eq!(row.noop, batch && !changed);
                assert_eq!(row.prepared.diff.changes.is_empty(), !changed);
                assert_eq!(row.prepared.reverse_diff.changes.is_empty(), !changed);
                assert_eq!(
                    row.prepared.delta["moves"].as_array().unwrap().len(),
                    ids.len()
                );
            }
        }
        if count == 800 {
            for changed in [false, true] {
                let positions: Vec<_> = (0..count)
                    .map(|index| [index as f64 + if changed { 100. } else { 0. }, 8.])
                    .collect();
                let action = request(asset, graph, &nodes, &positions, true, 0);
                let row = observe(
                    &format!("all-800-fallback changed={changed}"),
                    &body,
                    asset,
                    0,
                    &action,
                    Some(false),
                );
                assert_eq!(row.noop, !changed);
                assert_eq!(row.prepared.delta["moves"].as_array().unwrap().len(), count);
                if changed {
                    let next = body.transition(&row.prepared.delta, false).unwrap();
                    assert_eq!(
                        next.transition(&row.prepared.delta, true).unwrap().encode(),
                        encode_program(&doc).unwrap(),
                    );
                }
            }
        }
    }
}

#[test]
fn unselected_megabytes_do_not_inflate_the_local_move_budget_or_actual_allocations() {
    let (asset, small, graph, nodes) = document(800);
    let selected = [0usize, 399, 799];
    let mut large = small.clone();
    for (index, node) in graph_mut(&mut large).nodes.iter_mut().enumerate() {
        if !selected.contains(&index) {
            node.property = NodeProperty::Text("x".repeat(4096));
        }
    }
    assert!(
        encode_program(&large).unwrap().len() > encode_program(&small).unwrap().len() + 3_000_000
    );
    let small_body = open(asset, &small);
    let large_body = open(asset, &large);
    for batch in [false, true] {
        let selection = if batch { &selected[..] } else { &selected[..1] };
        let ids: Vec<_> = selection.iter().map(|index| nodes[*index]).collect();
        let positions: Vec<_> = selection
            .iter()
            .map(|index| [*index as f64 + 50., 75.])
            .collect();
        let action = request(asset, graph, &ids, &positions, batch, 0);
        let a = observe(
            "unselected-small",
            &small_body,
            asset,
            0,
            &action,
            Some(true),
        );
        let b = observe(
            "unselected-3MiB",
            &large_body,
            asset,
            0,
            &action,
            Some(true),
        );
        assert_eq!(
            axes(a.upper),
            axes(b.upper),
            "unselected payload is not local move work"
        );
        assert_eq!(
            (a.peak, a.cumulative, a.retained),
            (b.peak, b.cumulative, b.retained)
        );
        assert_eq!(a.prepared.delta, b.prepared.delta);
        assert_eq!(a.prepared.diff, b.prepared.diff);
        assert_eq!(a.prepared.reverse_diff, b.prepared.reverse_diff);
    }
}

fn observed_transition(
    body: &Arc<dyn ProjectDomainWorkingState>,
    delta: &serde_json::Value,
    reverse: bool,
) -> Arc<dyn ProjectDomainWorkingState> {
    let wire = json_len(delta) as u64;
    let (budget, allocations) =
        measured(|| body.transition_budget_upper_bound(delta, reverse, wire));
    // The immutable-source query must not build an owning MoveBatch or clone nodes.
    assert_eq!(allocations, 0);
    let budget = budget.unwrap().unwrap();
    let retained_upper = budget.retained_resident_bytes.unwrap();
    let (result, peak, _, retained) =
        measured_peak_retained_bytes(|| body.transition(delta, reverse));
    println!("MOVE_TRANSITION reverse={reverse} peak={peak} retained={retained} budget={budget:?}");
    assert!(peak as u64 <= budget.peak.staged_bytes);
    assert!(retained as u64 <= retained_upper && retained_upper <= budget.peak.resident_bytes);
    result.unwrap()
}

#[test]
fn missing_presentation_mixed_dirty_tree_growth_and_signed_zero_fit_real_allocations() {
    let (asset, mut doc, graph, nodes) = document(800);
    graph_mut(&mut doc).presentation.nodes.remove(&nodes[31]);
    let body = open(asset, &doc);
    let absent = request(asset, graph, &[nodes[31]], &[[0., 0.]], false, 0);
    let row = observe(
        "single-absent-presentation",
        &body,
        asset,
        0,
        &absent,
        Some(true),
    );
    assert!(!row.noop && !row.prepared.diff.changes.is_empty());
    let seed_positions: Vec<_> = (0..31).map(|index| [index as f64 + 100., 18.]).collect();
    let seed = request(asset, graph, &nodes[..31], &seed_positions, true, 0);
    let seeded = body.prepare_action(asset, 0, &seed).unwrap().unwrap();
    let dirty = body.transition(&seeded.delta, false).unwrap();
    assert_eq!(
        dirty
            .as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap()
            .changed_nodes
            .len(),
        31
    );
    let before = dirty.encode();
    let mixed = request(
        asset,
        graph,
        &[nodes[0], nodes[31], nodes[32], nodes[33]],
        &[[0., 8.], [0., 0.], [132., 18.], [133., 18.]],
        true,
        1,
    );
    let row = observe(
        "dirty-31-remove-one-insert-three",
        &dirty,
        asset,
        1,
        &mixed,
        Some(true),
    );
    assert!(!row.noop);
    let next = observed_transition(&dirty, &row.prepared.delta, false);
    assert_eq!(
        next.as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap()
            .changed_nodes
            .len(),
        33
    );
    assert_eq!(
        observed_transition(&next, &row.prepared.delta, true).encode(),
        before
    );
    assert_eq!(
        dirty.encode(),
        before,
        "measuring prepare must preserve its borrowed source"
    );

    for (old, new) in [(0f32, -0f32), (-0f32, 0f32)] {
        let (asset, mut doc, graph, nodes) = document(800);
        graph_mut(&mut doc)
            .presentation
            .nodes
            .get_mut(&nodes[0])
            .unwrap()
            .position[0] = old;
        let baseline = encode_program(&doc).unwrap();
        let body = open(asset, &doc);
        let action = request(asset, graph, &nodes[..1], &[[f64::from(new), 8.]], true, 0);
        let row = observe("signed-zero", &body, asset, 0, &action, Some(true));
        assert!(!row.noop);
        assert!(
            row.prepared
                .diff
                .changes
                .iter()
                .any(|change| matches!(change,
            SemanticChange::PropertyChanged { property, .. }
                if property.as_str() == "blueprint.position_x"))
        );
        let next = body.transition(&row.prepared.delta, false).unwrap();
        assert_eq!(
            next.transition(&row.prepared.delta, true).unwrap().encode(),
            baseline
        );
    }
}

#[test]
fn selected_sdk_clones_and_large_original_base_comparisons_remain_metered() {
    const PAYLOAD: usize = 30 * 1024;
    let (asset, mut doc, graph, _) = document(799);
    let graph_id = doc.main_graph;
    let library = sdk_source::registered();
    let selected = crate::function_library::create_call(
        doc.attachment.inline_definition_mut().unwrap(),
        graph_id,
        crate::LibraryCatalogEntry {
            library: Arc::new(library.spec().clone()),
            reference: library.exact_ref("bounded").unwrap(),
            package_source: None,
        },
        [120., -0.],
    )
    .unwrap();
    graph_mut(&mut doc)
        .nodes
        .iter_mut()
        .find(|node| node.id == selected)
        .unwrap()
        .title = "x".repeat(PAYLOAD);
    let body = open(asset, &doc);
    for batch in [false, true] {
        for changed in [false, true] {
            let point = if changed { [121., 3.] } else { [120., -0.] };
            let action = request(asset, graph, &[selected], &[point], batch, 0);
            let row = observe("selected-SDK-30KiB", &body, asset, 0, &action, Some(true));
            assert_eq!(row.noop, batch && !changed);
            // node_view owns the long title in each sparse planner. Exact
            // batch no-op additionally repeats both planners for its proof.
            let copies = if row.noop { 4 } else { 2 };
            assert!(row.cumulative >= copies * PAYLOAD);
        }
    }

    let (asset, mut doc, graph, nodes) = document(32);
    graph_mut(&mut doc).nodes[1].property = NodeProperty::Text("x".repeat(PAYLOAD));
    let original = open(asset, &doc);
    let mut shrink = request(asset, graph, &nodes[1..2], &[[1., 8.]], false, 0);
    shrink.operation = name("blueprint.property_set");
    shrink.arguments = BTreeMap::from([
        (
            name("blueprint.property_name"),
            SemanticValue::Text("blueprint.value".into()),
        ),
        (
            name("blueprint.property_value"),
            SemanticValue::Text("short".into()),
        ),
    ]);
    let prepared = original.prepare_action(asset, 0, &shrink).unwrap().unwrap();
    let current = original.transition(&prepared.delta, false).unwrap();
    for batch in [false, true] {
        let action = request(asset, graph, &nodes[1..2], &[[1., 8.]], batch, 1);
        // NodeImage equality may serialize the large *original* record after
        // the current one has shrunk. The local proof explicitly declines this
        // shape; the retained generic budget still covers its real producer.
        let row = observe(
            "large-base-short-current",
            &current,
            asset,
            1,
            &action,
            Some(false),
        );
        assert_eq!(row.noop, batch);
        assert!(
            row.cumulative >= PAYLOAD,
            "the original record comparison was exercised"
        );
    }
}

#[test]
fn groups_keep_the_generic_budget_and_reversible_real_move_behavior() {
    let (asset, mut doc, graph, nodes) = document(16);
    let mut ids = SequenceIdGenerator::new(0x4d4f_5645_3000);
    let id = ids.generate();
    graph_mut(&mut doc).presentation.groups.insert(
        id,
        CollapsedGroup {
            id,
            title: "paired group".into(),
            members: nodes[..2].to_vec(),
            parent: None,
            position: [50., 60.],
            size: [240., 100.],
        },
    );
    let baseline = encode_program(&doc).unwrap();
    let body = open(asset, &doc);
    for batch in [false, true] {
        let (selection, positions) = if batch {
            (&nodes[..2], vec![[10., 18.], [11., 18.]])
        } else {
            (&nodes[..1], vec![[10., 18.]])
        };
        let action = request(asset, graph, selection, &positions, batch, 0);
        let row = observe("group-fallback", &body, asset, 0, &action, Some(false));
        assert!(!row.noop);
        if batch {
            assert!(!row.prepared.delta["groups"].as_array().unwrap().is_empty());
        }
        let next = body.transition(&row.prepared.delta, false).unwrap();
        assert_eq!(
            next.transition(&row.prepared.delta, true).unwrap().encode(),
            baseline
        );
    }
}

#[test]
fn invalid_move_inputs_still_reject_atomically_after_budget_queries() {
    let (asset, doc, graph, nodes) = document(32);
    let baseline = encode_program(&doc).unwrap();
    let body = open(asset, &doc);
    let adapter = BlueprintProjectAdapter::new();
    let mut cases = vec![
        request(
            asset,
            graph,
            &[nodes[0], nodes[0]],
            &[[1., 8.], [2., 8.]],
            true,
            0,
        ),
        request(asset, graph, &nodes[..1], &[[10_000_001., 8.]], false, 0),
        request(asset, graph, &nodes[..1], &[[10_000_001., 8.]], true, 0),
    ];
    let mut stale = request(asset, graph, &nodes[..1], &[[1., 8.]], true, 1);
    cases.push(stale.clone());
    stale.expected_revision = Some(0);
    stale.dry_run = true;
    cases.push(stale);
    let mut foreign = request(asset, graph, &nodes[..1], &[[1., 8.]], true, 0);
    let mut ids = SequenceIdGenerator::new(0x4d4f_5645_4000);
    let other: AssetId = ids.generate();
    foreign.arguments.insert(
        name("blueprint.nodes"),
        SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_semantic_ref(
            other.into_raw(),
            graph,
            nodes[0],
        )))]),
    );
    cases.push(foreign);
    for action in cases {
        // Eligibility is a cost proof, never permission to accept malformed
        // input. An error or a conservative budget may precede the old reducer.
        let _ = adapter.typed_action_upper_bound(
            asset,
            body.as_ref(),
            0,
            &action,
            json_len(&action) as u64,
        );
        assert!(body.prepare_action(asset, 0, &action).is_err());
        assert_eq!(body.encode(), baseline);
    }
}
