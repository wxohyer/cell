use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};

fn fixture() -> (
    AssetId,
    BlueprintProgramDocument,
    GraphTarget,
    Arc<dyn ProjectDomainWorkingState>,
) {
    let mut ids = SequenceIdGenerator::new(774_000_000);
    let asset = ids.generate();
    let doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let target = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    (asset, doc, target, body)
}
pub(in crate::program_adapter::incremental) struct Creation {
    pub(in crate::program_adapter::incremental) action: SemanticActionRequest,
    pub(in crate::program_adapter::incremental) context: cell_project::ProjectDomainPrepareContext,
}
impl std::ops::Deref for Creation {
    type Target = SemanticActionRequest;
    fn deref(&self) -> &Self::Target {
        &self.action
    }
}
impl std::ops::DerefMut for Creation {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.action
    }
}
pub(in crate::program_adapter::incremental) fn contextual(
    asset: AssetId,
    action: SemanticActionRequest,
) -> Creation {
    let project = cell_id::SystemIdGenerator.generate();
    let command = cell_id::SystemIdGenerator.generate();
    let cursor = cell_project::ProjectEditCursor {
        session: cell_id::SystemIdGenerator.generate(),
        seq: 0,
    };
    Creation {
        action,
        context: cell_project::ProjectDomainPrepareContext::new(project, asset, command, cursor),
    }
}
pub(in crate::program_adapter::incremental) fn prepare_creation(
    body: &Arc<dyn ProjectDomainWorkingState>,
    asset: AssetId,
    revision: u64,
    action: &Creation,
) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
    body.prepare_action_with_context(asset, revision, &action.action, Some(&action.context))
}
pub(in crate::program_adapter::incremental) fn full_creation(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    action: &Creation,
) -> Result<cell_project::ProjectDomainApplyResult, ProjectCommandError> {
    let before = decode_program(bytes)?;
    let before_snapshot = crate::program_adapter::snapshot(asset, revision, &before, None)?;
    let mut after = before.clone();
    let (_, target) =
        parse_graph_target(&action.target).ok_or_else(|| invalid("oracle graph Ref"))?;
    let GraphTarget::Definition { graph, .. } = target;
    let data = after
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .ok_or_else(|| invalid("oracle graph absent"))?;
    let mut editor =
        BlueprintEditor::from_graph_data(&data.data).map_err(|e| invalid(e.to_string()))?;
    crate::project_adapter::apply_semantic_request_for_graph_with_context(
        &mut editor,
        &BlueprintNodeRegistry::new(),
        asset.into_raw(),
        target,
        &action.action,
        &action.context,
    )?;
    data.data = editor.to_graph_data().map_err(|e| invalid(e.to_string()))?;
    let bytes = encode_program(&after)?;
    let after_snapshot = crate::program_adapter::snapshot(
        asset,
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("oracle revision"))?,
        &after,
        None,
    )?;
    Ok(cell_project::ProjectDomainApplyResult {
        bytes,
        diff: cell_semantics::diff_complete_snapshots(&before_snapshot, &after_snapshot)
            .map_err(|e| invalid(e.to_string()))?,
        reverse_diff: cell_semantics::diff_complete_snapshots(&after_snapshot, &before_snapshot)
            .map_err(|e| invalid(e.to_string()))?,
    })
}
fn create(asset: AssetId, target: GraphTarget, revision: u64, template: NodeTemplate) -> Creation {
    contextual(
        asset,
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), target),
            operation: name("blueprint.node_create"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text(
                        BlueprintNodeRegistry::new()
                            .definition(template)
                            .kind
                            .to_string(),
                    ),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(-0.)),
                (name("blueprint.position_y"), SemanticValue::Number(53.)),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        },
    )
}
fn state(body: &Arc<dyn ProjectDomainWorkingState>) -> &Working {
    body.as_any().unwrap().downcast_ref::<Working>().unwrap()
}

/// Independent author-record consumer for the new local Diff. It intentionally
/// does not call node_insert's reducer/transition or deserialize its delta.
pub(in crate::program_adapter::incremental) fn apply_records(
    bytes: &[u8],
    diff: &SemanticDiff,
) -> Vec<u8> {
    let mut doc = decode_program(bytes).unwrap();
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let mut records = BTreeMap::<NodeId, (GraphId, Option<NodeData>)>::new();
    let mut presentation = BTreeMap::<NodeId, Option<NodePresentation>>::new();
    let mut anchors = BTreeMap::<NodeId, Option<NodeId>>::new();
    for change in &diff.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            after,
            ..
        } = change
        else {
            continue;
        };
        if property.as_str() == "blueprint.node_count" {
            continue;
        }
        let (_, GraphTarget::Definition { graph, .. }, id) =
            parse_node_target(target).expect("local author record has complete node target");
        match property.as_str() {
            "behavior.node_record" => {
                let node = after.as_ref().map(|v| {
                    let SemanticValue::Text(text) = v else {
                        panic!("record text")
                    };
                    serde_json::from_str::<NodeData>(text).unwrap()
                });
                records.insert(id, (graph, node));
            }
            "behavior.node_presentation" => {
                let p = after.as_ref().and_then(|v| {
                    let SemanticValue::Text(text) = v else {
                        panic!("presentation text")
                    };
                    serde_json::from_str::<Option<NodePresentation>>(text).unwrap()
                });
                presentation.insert(id, p);
            }
            "behavior.node_order_anchor" => {
                if let Some(SemanticValue::Text(text)) = after {
                    let anchor: serde_json::Value = serde_json::from_str(text).unwrap();
                    assert!(anchor["next"].is_null());
                    anchors.insert(
                        id,
                        serde_json::from_value(anchor["previous"].clone()).unwrap(),
                    );
                }
            }
            property => panic!("unknown local author record {property}"),
        }
    }
    for (id, (graph, node)) in records {
        let data = &mut definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data;
        if let Some(node) = node {
            assert_eq!(data.nodes.last().map(|n| n.id), anchors[&id]);
            data.nodes.push(node);
            if let Some(p) = presentation.remove(&id).flatten() {
                data.presentation.nodes.insert(id, p);
            }
        } else {
            assert_eq!(data.nodes.last().map(|n| n.id), Some(id));
            data.nodes.pop();
            data.presentation.nodes.remove(&id);
        }
    }
    encode_program(&doc).unwrap()
}

#[test]
fn local_insert_records_reconstruct_complete_author_both_directions() {
    let (asset, doc, target, body) = fixture();
    let bytes = encode_program(&doc).unwrap();
    for template in [
        NodeTemplate::Float,
        NodeTemplate::Integer,
        NodeTemplate::Boolean,
        NodeTemplate::Text,
        NodeTemplate::String,
        NodeTemplate::FormatText,
        NodeTemplate::PrintString,
        NodeTemplate::SwitchOnInt,
        NodeTemplate::SwitchOnString,
        NodeTemplate::DoN,
        NodeTemplate::DoOnce,
        NodeTemplate::FlipFlop,
        NodeTemplate::ForLoop,
        NodeTemplate::ForLoopWithBreak,
        NodeTemplate::Gate,
        NodeTemplate::MultiGate,
        NodeTemplate::Sequence,
        NodeTemplate::WhileLoop,
    ] {
        let request = create(asset, target, 0, template);
        let official = full_creation(asset, &bytes, 0, &request).unwrap();
        super::super::COUNTS.with(|counts| counts.set((0, 0)));
        let prepared = prepare_creation(&body, asset, 0, &request)
            .unwrap()
            .unwrap();
        let next = body.transition(&prepared.delta, false).unwrap();
        assert_eq!(super::super::COUNTS.with(|counts| counts.get()), (0, 0));
        assert!(state(&next).collection_edit_stats.branch_nodes_created > 0);
        assert_eq!(next.encode(), official.bytes, "{template:?}");
        assert_eq!(apply_records(&bytes, &prepared.diff), official.bytes);
        assert_eq!(
            apply_records(&official.bytes, &prepared.reverse_diff),
            bytes
        );
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            bytes
        );
        for diff in [&prepared.diff, &prepared.reverse_diff] {
            let text = serde_json::to_string(diff).unwrap();
            assert!(
                !text.contains("behavior.graph_record")
                    && !text.contains("behavior.attachment_record")
                    && !text.contains("behavior.node_order\\\"")
            );
        }
        assert!(next.encoded_size_upper_bound() >= next.encode().len());
    }
}

#[test]
fn stable_anchors_and_byte_credit_survive_abandoned_slot_and_canonical_reopen() {
    let (asset, doc, target, body) = fixture();
    let original = encode_program(&doc).unwrap();
    let a_action = create(asset, target, 0, NodeTemplate::Float);
    let a = prepare_creation(&body, asset, 0, &a_action)
        .unwrap()
        .unwrap();
    let astate = body.transition(&a.delta, false).unwrap();
    let undone = astate.transition(&a.delta, true).unwrap();
    let b = prepare_creation(
        &undone,
        asset,
        0,
        &create(asset, target, 0, NodeTemplate::Text),
    )
    .unwrap()
    .unwrap();
    let bstate = undone.transition(&b.delta, false).unwrap();
    // Save/canonical cold open forgets resident retired slots and renumbers live
    // ordinals. The original accepted B patch must remain reversible.
    let cold = open_program(asset, &bstate.encode()).unwrap().unwrap();
    let cold_undo = cold.transition(&b.delta, true).unwrap();
    assert_eq!(cold_undo.encode(), original);
    assert!(cold_undo.encoded_size_upper_bound() >= cold_undo.encode().len());
    let cold_redo = cold_undo.transition(&b.delta, false).unwrap();
    assert_eq!(cold_redo.encode(), bstate.encode());
    assert!(cold_redo.encoded_size_upper_bound() >= cold_redo.encode().len());
    assert!(
        prepare_creation(&undone, asset, 0, &a_action).is_err(),
        "new prepare cannot restore retired identity"
    );
}

#[test]
fn inverse_rejects_signed_zero_and_foreign_pins_without_partial_state() {
    let (asset, _, target, body) = fixture();
    let request = create(asset, target, 0, NodeTemplate::Float);
    let prepared = prepare_creation(&body, asset, 0, &request)
        .unwrap()
        .unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    let mut old = prepared.delta.clone();
    old["schema_version"] = serde_json::json!(2);
    assert!(
        validate_persisted(asset, &old).is_err(),
        "old provisional schema has no compatibility reader"
    );
    let mut missing = prepared.delta.clone();
    missing["node_insert"]
        .as_object_mut()
        .unwrap()
        .remove("birth");
    assert!(
        validate_persisted(asset, &missing).is_err(),
        "birth is required, never inferred from semantic request ID"
    );
    assert!(
        body.prepare_action(asset, 0, &request).is_err(),
        "pure node create requires explicit context"
    );
    let mut forged = prepared.delta.clone();
    forged["node_insert"]["presentation"]["position"][0] = serde_json::json!(0.);
    assert!(next.transition(&forged, true).is_err());
    let mut forged = prepared.delta.clone();
    forged["node_insert"]["node"]["pins"][0] = serde_json::to_value(
        state(&body).base.document.definition().graphs[0].data.nodes[0].pins[0],
    )
    .unwrap();
    assert!(body.transition(&forged, false).is_err());
    assert_eq!(&body.encode(), state(&body).base.original.as_vec());
    assert!(
        super::super::embedded::validate_embedded_blueprint_delta(
            asset,
            state(&body).base.document.definition().id,
            &prepared.delta
        )
        .is_err()
    );
    assert!(
        validate_persisted_blueprint_delta(asset, &prepared.delta).is_err(),
        "generic/Library decoder cannot accept standalone insert"
    );
}

#[test]
fn actual_pretty_credit_matches_empty_and_nonempty_owning_containers() {
    for count in [0usize, 1, 5] {
        for layouts in [false, true] {
            let (asset, mut doc, target, _) = fixture();
            let definition = doc.attachment.inline_definition_mut().unwrap();
            let mut ids = SequenceIdGenerator::new(775_000_000);
            let data = &mut definition.graphs[0].data;
            data.nodes.clear();
            data.presentation.nodes.clear();
            for index in 0..count {
                let node = NodeData::new(ids.generate(), NodeTemplate::Float);
                if layouts {
                    data.presentation.nodes.insert(
                        node.id,
                        NodePresentation::for_node(&node, [index as f32, 2.]),
                    );
                }
                data.nodes.push(node);
            }
            definition.handlers.clear();
            for event in &mut definition.events {
                event.entry = None;
            }
            let before = encode_program(&doc).unwrap();
            let body = open_program(asset, &before).unwrap().unwrap();
            let request = create(asset, target, 0, NodeTemplate::PrintString);
            let prepared = prepare_creation(&body, asset, 0, &request)
                .unwrap()
                .unwrap();
            let next = body.transition(&prepared.delta, false).unwrap();
            assert_eq!(
                next.encoded_size_upper_bound(),
                next.encode().len(),
                "exact contribution count={count} layouts={layouts}"
            );
            let cold = open_program(asset, &next.encode()).unwrap().unwrap();
            let undone = cold.transition(&prepared.delta, true).unwrap();
            assert_eq!(undone.encode(), before);
            assert_eq!(
                state(&undone).encoded_upper_bound,
                before.len(),
                "canonical inverse counter count={count} layouts={layouts}"
            );
            assert_eq!(
                undone.encoded_size_upper_bound(),
                before.len(),
                "exact inverse count={count} layouts={layouts}"
            );
            let redone = undone.transition(&prepared.delta, false).unwrap();
            assert_eq!(redone.encoded_size_upper_bound(), redone.encode().len());
        }
    }
}

#[test]
fn insert_inverse_checks_real_attachment_references_and_exact_accepted_binding() {
    let (asset, _, target, body) = fixture();
    let prepared = prepare_creation(
        &body,
        asset,
        0,
        &create(asset, target, 0, NodeTemplate::Float),
    )
    .unwrap()
    .unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    let delta: NodeInsert = serde_json::from_value(prepared.delta.clone()).unwrap();
    let mut doc = decode_program(&next.encode()).unwrap();
    let mut ids = SequenceIdGenerator::new(776_000_000);
    let id = ids.generate();
    doc.attachment.inline_definition_mut().unwrap().graphs[0]
        .data
        .presentation
        .comments
        .insert(
            id,
            CommentBox {
                id,
                title: "Retains inserted node".into(),
                position: [0., 0.],
                size: [200., 100.],
                color: [0., 0., 0., 1.],
                members: vec![delta.node_insert.node.id],
            },
        );
    let with_reference = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    assert!(
        with_reference.transition(&prepared.delta, true).is_err(),
        "inverse cannot orphan a real comment membership"
    );
    let undone = next.transition(&prepared.delta, true).unwrap();
    let mut forged = prepared.delta.clone();
    forged["node_insert"]["request"]["arguments"]["blueprint.position_y"]["value"] =
        serde_json::json!(54.);
    forged["node_insert"]["presentation"]["position"][1] = serde_json::json!(54.);
    assert!(
        undone.transition(&forged, false).is_err(),
        "same NodeId is not authorization to restore a changed accepted patch"
    );
}

fn budgeted_transition(
    root: &Arc<dyn ProjectDomainWorkingState>,
    delta: &serde_json::Value,
    reverse: bool,
) -> Arc<dyn ProjectDomainWorkingState> {
    let budget = root
        .transition_budget_upper_bound(delta, reverse, json_len(delta) as u64)
        .unwrap()
        .unwrap();
    let retained_upper = budget.retained_resident_bytes.unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    let result = {
        use wire_patch::tests::noalloc_wire_hooks::measured_peak_retained_bytes;
        let (result, peak, _, retained) =
            measured_peak_retained_bytes(|| root.transition(delta, reverse));
        println!(
            "NODE_TRANSITION reverse={reverse} peak={peak} retained={retained} budget={budget:?}"
        );
        assert!(peak as u64 <= budget.peak.staged_bytes);
        assert!(retained as u64 <= retained_upper);
        result
    };
    #[cfg(target_arch = "wasm32")]
    let result = root.transition(delta, reverse);
    assert!(retained_upper <= budget.peak.resident_bytes);
    result.unwrap()
}

#[test]
fn fixed_insert_payload_and_index_paths_remain_local_at_100_and_700_nodes() {
    let mut samples = Vec::new();
    for count in [100usize, 700] {
        let (asset, mut doc, target, _) = fixture();
        let mut ids = SequenceIdGenerator::new(777_000_000);
        let graph = &mut doc.attachment.inline_definition_mut().unwrap().graphs[0].data;
        for index in graph.nodes.len()..count {
            graph.push_node(
                NodeData::new(ids.generate(), NodeTemplate::Float),
                [index as f32, 0.],
            );
        }
        let body = open_program(asset, &encode_program(&doc).unwrap())
            .unwrap()
            .unwrap();
        super::super::COUNTS.with(|counts| counts.set((0, 0)));
        let prepared = prepare_creation(
            &body,
            asset,
            0,
            &create(asset, target, 0, NodeTemplate::Float),
        )
        .unwrap()
        .unwrap();
        let delta: NodeInsert = serde_json::from_value(prepared.delta.clone()).unwrap();
        let GraphTarget::Definition { graph, .. } = target;
        let upper = state(&body)
            .node_insert_paths_upper(
                graph,
                delta.node_insert.node.pins.len(),
                delta.node_insert.presentation.is_some(),
                Some(delta.node_insert.node.id),
                false,
            )
            .unwrap();
        let next = budgeted_transition(&body, &prepared.delta, false);
        assert_eq!(super::super::COUNTS.with(|counts| counts.get()), (0, 0));
        assert_eq!(
            budgeted_transition(&next, &prepared.delta, true).encode(),
            body.encode()
        );
        let work = state(&next).collection_edit_stats;
        assert!(
            upper.branch_allocations >= work.branch_nodes_created,
            "per-tree owner upper must dominate all actual new COW branches"
        );
        println!(
            "INSERT_COLLECTION_UPPER nodes={count} declared_branches={} actual_branches={} shallow_bytes={} max_actual_path={}",
            upper.branch_allocations,
            work.branch_nodes_created,
            upper.retained_shallow_bytes,
            work.max_path
        );
        assert!(work.max_path <= 32, "balanced path bound: {work:?}");
        samples.push((
            json_len(&prepared.delta),
            json_len(&prepared.diff) + json_len(&prepared.reverse_diff),
            work,
        ));
    }
    assert!(
        samples[1].0.abs_diff(samples[0].0) <= 64,
        "fixed delta {samples:?}"
    );
    assert!(
        samples[1].1.abs_diff(samples[0].1) <= 64,
        "complete fixed paired Diff {samples:?}"
    );
}

#[test]
fn independent_transition_prepays_new_30k_text_and_cow_paths_as_resident() {
    let (asset, mut doc, target, _) = fixture();
    let mut ids = SequenceIdGenerator::new(778_000_000);
    let mut node = NodeData::new(ids.generate(), NodeTemplate::Text);
    node.property = NodeProperty::Text("0123456789".into());
    let id = node.id;
    doc.attachment.inline_definition_mut().unwrap().graphs[0]
        .data
        .push_node(node, [0., 0.]);
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let text = "x".repeat(30 * 1024);
    let action = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.value".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Text(text.clone()),
            ),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let prepared = body.prepare_action(asset, 0, &action).unwrap().unwrap();
    assert!(
        prepared.delta.get("edit").is_some() && prepared.delta.get("topology").is_none(),
        "real sparse property path"
    );
    let wire = serde_json::to_vec(&prepared.delta).unwrap().len() as u64;
    let upper = body
        .transition_upper_bound(&prepared.delta, false, wire)
        .unwrap()
        .unwrap();
    let next = budgeted_transition(&body, &prepared.delta, false);
    assert_eq!(
        budgeted_transition(&next, &prepared.delta, true).encode(),
        body.encode()
    );
    let GraphTarget::Definition { graph, .. } = target;
    let payload = state(&next).indexes().node_payload((graph, id)).unwrap();
    let cow = state(&next).collection_edit_stats.branch_nodes_created as u64 * 256;
    assert!(
        upper.resident_bytes >= payload + cow,
        "independent transition resident={} candidate_node={} new_cow={}",
        upper.resident_bytes,
        payload,
        cow
    );
    assert!(upper.resident_bytes >= text.len() as u64 + std::mem::size_of::<NodeData>() as u64);
}

mod sdk_creation {
    use super::*;
    use cell_blueprint_function::{
        LibraryTarget, NativeLibrary, blueprint_function, blueprint_library,
    };
    #[blueprint_function(
        id = "creation_probe",
        version = "1.0.0",
        name = "Unregistered SDK 创建探针",
        category = "QA",
        pure,
        call = "function",
        deterministic,
        inputs(value(id = "value")),
        outputs(result(id = "result"))
    )]
    fn probe(value: f64) -> f64 {
        value * 2.
    }
    blueprint_library! { id:"org.qa.g2.creation",namespace:"d46eb7a0-e3b1-489e-88e0-5a670bcbcd42",version:"1.0.0",name:"G2 creation SDK",functions:[probe] }
    fn entry() -> crate::LibraryCatalogEntry {
        let library: NativeLibrary = blueprint_library(
            "g2-creation-test",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .unwrap();
        crate::LibraryCatalogEntry {
            library: Arc::new(library.spec().clone()),
            reference: library.exact_ref("creation_probe").unwrap(),
            package_source: None,
        }
    }
    fn request(
        asset: AssetId,
        target: GraphTarget,
        revision: u64,
        entry: &crate::LibraryCatalogEntry,
    ) -> Creation {
        contextual(
            asset,
            SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: graph_semantic_ref(asset.into_raw(), target),
                operation: name("blueprint.library_call_create"),
                arguments: BTreeMap::from([
                    (
                        name("blueprint.library_spec"),
                        SemanticValue::Text(serde_json::to_string(entry.library.as_ref()).unwrap()),
                    ),
                    (
                        name("blueprint.callable_ref"),
                        SemanticValue::Text(serde_json::to_string(&entry.reference).unwrap()),
                    ),
                    (name("blueprint.position_x"), SemanticValue::Number(43.)),
                    (name("blueprint.position_y"), SemanticValue::Number(-0.)),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            },
        )
    }
    #[test]
    fn sdk_same_callable_is_local_and_source_tampering_cannot_replay() {
        let (asset, mut doc, target, empty) = fixture();
        let entry = entry();
        let req = request(asset, target, 0, &entry);
        assert!(
            prepare_creation(&empty, asset, 0, &req).unwrap().is_none(),
            "new import must use resource transaction"
        );
        let graph = doc.main_graph;
        crate::function_library::create_call(
            doc.attachment.inline_definition_mut().unwrap(),
            graph,
            entry.clone(),
            [0.; 2],
        )
        .unwrap();
        let original = encode_program(&doc).unwrap();
        let body = open_program(asset, &original).unwrap().unwrap();
        let req = request(asset, target, 1, &entry);
        super::super::super::COUNTS.with(|c| c.set((0, 0)));
        let applied = prepare_creation(&body, asset, 1, &req).unwrap().unwrap();
        let next = body.transition(&applied.delta, false).unwrap();
        let observed = super::super::super::COUNTS.with(|c| c.get());
        println!(
            "G2_CREATION_OBSERVED case=same_callable full_reconstructions={} full_encodes={}",
            observed.0, observed.1
        );
        assert_eq!(
            observed,
            (0, 0),
            "prepare/replay cannot materialize full author"
        );
        assert!(applied.delta.get("node_insert").is_some());
        assert_eq!(apply_records(&original, &applied.diff), next.encode());
        assert_eq!(
            apply_records(&next.encode(), &applied.reverse_diff),
            original
        );
        assert_eq!(
            next.transition(&applied.delta, true).unwrap().encode(),
            original
        );
        let mut forged = applied.delta.clone();
        forged["node_insert"]["node"]["dynamic_pins"][0]["label"] =
            serde_json::json!("forged source label");
        assert!(body.transition(&forged, false).is_err());
        let mut changed = entry.clone();
        let mut library = (*changed.library).clone();
        library.name.push_str(" changed");
        changed.library = Arc::new(library);
        assert!(prepare_creation(&body, asset, 1, &request(asset, target, 1, &changed)).is_err());
        assert_eq!(body.encode(), original);
    }
    #[test]
    fn sdk_creation_same_closure_at_100_and_700_is_bounded_by_actual_shape() {
        let entry = entry();
        let mut costs = Vec::new();
        for count in [100usize, 700] {
            let (asset, mut doc, target, _) = fixture();
            let graph = doc.main_graph;
            crate::function_library::create_call(
                doc.attachment.inline_definition_mut().unwrap(),
                graph,
                entry.clone(),
                [0.; 2],
            )
            .unwrap();
            let mut ids = SequenceIdGenerator::new(98_700_000);
            let data = &mut doc.attachment.inline_definition_mut().unwrap().graphs[0].data;
            while data.nodes.len() < count {
                let node = NodeData::new(ids.generate(), NodeTemplate::Float);
                data.push_node(node, [0.; 2]);
            }
            let before = encode_program(&doc).unwrap();
            let body = open_program(asset, &before).unwrap().unwrap();
            let req = request(asset, target, 1, &entry);
            let wire = json_len(&req.action) as u64;
            let upper = node_budget::prepare_for_source(asset, body.as_ref(), &req.action, wire)
                .unwrap()
                .unwrap();
            assert!(
                upper.work_units <= 256 << 20
                    && upper.staged_bytes <= 64 << 20
                    && upper.resident_bytes <= 64 << 20
            );
            super::super::super::COUNTS.with(|c| c.set((0, 0)));
            let applied = prepare_creation(&body, asset, 1, &req).unwrap().unwrap();
            let next = body.transition(&applied.delta, false).unwrap();
            let observed = super::super::super::COUNTS.with(|c| c.get());
            println!(
                "G2_CREATION_OBSERVED nodes={count} full_reconstructions={} full_encodes={}",
                observed.0, observed.1
            );
            assert_eq!(observed, (0, 0));
            let replay = body
                .transition_upper_bound(&applied.delta, false, json_len(&applied.delta) as u64)
                .unwrap()
                .unwrap();
            assert!(
                replay.work_units <= 256 << 20
                    && replay.staged_bytes <= 64 << 20
                    && replay.resident_bytes <= 64 << 20
            );
            assert_eq!(apply_records(&before, &applied.diff), next.encode());
            assert_eq!(apply_records(&next.encode(), &applied.reverse_diff), before);
            println!(
                "G2_CREATION_COST nodes={count} pins={} delta={} paired_diff={} prepare={upper:?} transition={replay:?}",
                applied.delta["node_insert"]["node"]["pins"]
                    .as_array()
                    .unwrap()
                    .len(),
                json_len(&applied.delta),
                json_len(&applied.diff) + json_len(&applied.reverse_diff)
            );
            costs.push(upper);
        }
        assert!(
            costs[1].work_units < costs[0].work_units * 2,
            "same local closure must not scale with whole graph"
        );
        assert!(costs[1].staged_bytes < costs[0].staged_bytes * 2);
    }
}
