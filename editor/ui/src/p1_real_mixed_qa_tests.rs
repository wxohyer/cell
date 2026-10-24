//! Three independent move oracles: existing P0 embedded reducer, full bytes, exact whole-document replay and mirror proof.
use crate::{UiProjectAdapter, widget_ref};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticDiff, SemanticValue};
use std::collections::BTreeMap;
fn text(
    asset: db::AssetId,
    node: crate::NodeId,
    revision: u64,
    value: &str,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(983_700_000 + u128::from(revision)).generate(),
        target: widget_ref(asset, node),
        operation: "ui.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("text".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text(value.into()),
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn same_diff(a: &SemanticDiff, b: &SemanticDiff, message: &str) {
    assert!(
        a == b,
        "{message}: actual_changes={}, expected_changes={}",
        a.changes.len(),
        b.changes.len()
    );
}
fn mirror(
    key: &str,
    document: &crate::layout_document::LayoutDocument,
    asset: db::AssetId,
    graph: blueprint_editor::GraphTarget,
) -> (cell_semantics::SemanticRef, SemanticValue) {
    let attachment = document.attachment.as_ref().unwrap();
    match key {
        "ui.attachment" => (
            widget_ref(asset, document.root),
            crate::project_adapter::query_projection_value(
                serde_json::to_value(&document.attachment).unwrap(),
            )
            .unwrap(),
        ),
        "behavior.attachment_record" => (
            blueprint_editor::attachment_authoring::attachment_ref(
                asset.into_raw(),
                attachment.slot_id,
            ),
            SemanticValue::Text(serde_json::to_string(attachment).unwrap()),
        ),
        "behavior.graph_record" => {
            let blueprint_editor::GraphTarget::Definition { graph: id, .. } = graph;
            let data = &attachment
                .inline_definition()
                .unwrap()
                .graphs
                .iter()
                .find(|g| g.id == id)
                .unwrap()
                .data;
            (
                blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
                SemanticValue::Text(serde_json::to_string(data).unwrap()),
            )
        }
        _ => panic!("unproved mirror property {key}"),
    }
}
#[test]
#[ignore = "requires CELL_P1_QA_UI_FILE isolated real lesson fixture"]
fn real_lesson_mixed_operations_match_p0_sparse_full_body_and_proven_mirrors() {
    let file = std::env::var("CELL_P1_QA_UI_FILE").unwrap();
    assert!(file.starts_with("/Volumes/App/codex/cell-large-document-p1/"));
    let original = std::fs::read(file).unwrap();
    let adapter = UiProjectAdapter::new();
    let asset: db::AssetId = SequenceIdGenerator::new(981_600_000).generate();
    let document = adapter.decode_layout(&original).unwrap();
    let label = document
        .nodes
        .values()
        .find(|n| n.name == "课题")
        .unwrap()
        .id;
    let definition = document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = &definition.graphs[0];
    let node = graph.data.nodes[0].id;
    let graph_id = graph.id;
    let target = blueprint_editor::GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let movement = SemanticActionRequest {
        request_id: SequenceIdGenerator::new(983_800_000).generate(),
        target: blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
        operation: "blueprint.node_move".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.position_x".parse().unwrap(),
                SemanticValue::Number(713.5),
            ),
            (
                "blueprint.position_y".parse().unwrap(),
                SemanticValue::Number(-331.),
            ),
        ]),
        expected_revision: Some(1),
        dry_run: false,
    };
    let actions = [
        text(asset, label, 0, "P1-QA-ONE"),
        movement,
        text(asset, label, 2, "P1-QA-TWO中文😀\"\\\n"),
    ];
    let mut body = adapter
        .open_working_state(asset, &original)
        .unwrap()
        .unwrap();
    let mut bytes = original.clone();
    let mut deltas = vec![];
    for (revision, request) in actions.iter().enumerate() {
        let expected = adapter
            .apply_action(asset, &bytes, revision as u64, request)
            .unwrap();
        let before = adapter.decode_layout(&bytes).unwrap();
        let after = adapter.decode_layout(&expected.bytes).unwrap();
        let edit = body
            .prepare_action(asset, revision as u64, request)
            .unwrap()
            .expect("mixed warm operation remains typed");
        if revision == 1 {
            // This unchanged P0 entry is independent of the new owning overlay.
            let p0 = crate::blueprint_incremental::open(
                asset,
                &bytes,
                before.clone(),
                adapter.referenced_assets(&bytes).unwrap(),
            )
            .unwrap()
            .unwrap();
            let legacy = p0.prepare_action(asset, 1, request).unwrap().unwrap();
            same_diff(&edit.diff, &legacy.diff, "P0 sparse move forward");
            same_diff(
                &edit.reverse_diff,
                &legacy.reverse_diff,
                "P0 sparse move reverse",
            );
            let mut replay = before.clone();
            let inline = replay
                .attachment
                .as_mut()
                .unwrap()
                .inline_definition_mut()
                .unwrap();
            let graph = inline.graphs.iter_mut().find(|g| g.id == graph_id).unwrap();
            let before_presentation = graph.data.presentation.nodes.get(&node).cloned();
            let mut next = before_presentation
                .clone()
                .expect("fixture has exact Some presentation");
            next.position = [713.5, -331.];
            graph.data.presentation.nodes.insert(node, next.clone());
            assert!(
                replay == after,
                "full document replay changes only exact targeted NodePresentation, retaining size/option/IDs/all other fields"
            );
            assert!(
                adapter.encode_layout(&replay).unwrap() == expected.bytes,
                "complete replay canonical bytes"
            );
            let prove_mirrors =
                |full: &SemanticDiff,
                 sparse: &SemanticDiff,
                 from: &crate::layout_document::LayoutDocument,
                 to: &crate::layout_document::LayoutDocument| {
                    let mut mirrors = vec![];
                    for change in &full.changes {
                        if sparse.changes.contains(change) {
                            continue;
                        }
                        let SemanticChange::PropertyChanged {
                            target: reference,
                            property,
                            before: Some(old),
                            after: Some(new),
                        } = change
                        else {
                            panic!("unknown additional full oracle change kind");
                        };
                        let (expected_ref, old_value) =
                            mirror(property.as_str(), from, asset, target);
                        let (_, new_value) = mirror(property.as_str(), to, asset, target);
                        assert!(
                            *reference == expected_ref && *old == old_value && *new == new_value,
                            "mirror {} must exactly match complete before/after document subtree",
                            property.as_str()
                        );
                        mirrors.push(property.as_str().to_owned());
                    }
                    for change in &sparse.changes {
                        if full.changes.contains(change) {
                            continue;
                        }
                        let SemanticChange::PropertyChanged {
                            target: reference,
                            property,
                            before: old,
                            after: new,
                        } = change
                        else {
                            panic!("unknown sparse change kind outside full schema");
                        };
                        assert_eq!(
                            property.as_str(),
                            "behavior.node_presentation",
                            "unknown sparse extra property"
                        );
                        assert!(
                            *reference
                                == blueprint_editor::node_semantic_ref(
                                    asset.into_raw(),
                                    target,
                                    node
                                ),
                            "sparse presentation requires full exact NodeRef"
                        );
                        let value = |document: &crate::layout_document::LayoutDocument| {
                            document
                                .attachment
                                .as_ref()
                                .unwrap()
                                .inline_definition()
                                .unwrap()
                                .graphs
                                .iter()
                                .find(|g| g.id == graph_id)
                                .unwrap()
                                .data
                                .presentation
                                .nodes
                                .get(&node)
                                .map(|p| SemanticValue::Text(serde_json::to_string(p).unwrap()))
                        };
                        assert!(
                            *old == value(from) && *new == value(to),
                            "sparse presentation before/after must equal exact Option<NodePresentation> from complete bodies"
                        );
                    }
                    mirrors
                };
            let mirrors = prove_mirrors(&expected.diff, &legacy.diff, &before, &after);
            let reverse_mirrors = prove_mirrors(
                &expected.reverse_diff,
                &legacy.reverse_diff,
                &after,
                &before,
            );
            assert_eq!(
                mirrors, reverse_mirrors,
                "same exact mirror family in both directions"
            );
            let mut normalized = after.clone();
            let inline = normalized
                .attachment
                .as_mut()
                .unwrap()
                .inline_definition_mut()
                .unwrap();
            let graph = inline.graphs.iter_mut().find(|g| g.id == graph_id).unwrap();
            match before_presentation {
                Some(old) => {
                    graph.data.presentation.nodes.insert(node, old);
                }
                None => {
                    graph.data.presentation.nodes.remove(&node);
                }
            }
            assert!(
                normalized == before,
                "reversing precisely proven presentation restores every full author field"
            );
            println!(
                "proved BP mirrors={mirrors:?}; P0 sparse leaves={}; full oracle changes={}",
                legacy.diff.changes.len(),
                expected.diff.changes.len()
            );
        } else {
            same_diff(&edit.diff, &expected.diff, "UI forward full oracle");
            same_diff(
                &edit.reverse_diff,
                &expected.reverse_diff,
                "UI reverse full oracle",
            );
        }
        let next = body.transition(&edit.delta, false).unwrap();
        let actual = next.encode();
        assert!(
            actual == expected.bytes,
            "full canonical bytes differ at step {revision}; actual={},expected={}",
            actual.len(),
            expected.bytes.len()
        );
        body = next;
        bytes = expected.bytes;
        deltas.push(edit.delta);
    }
    let final_bytes = bytes;
    for delta in deltas.iter().rev() {
        body = body.transition(delta, true).unwrap();
    }
    assert!(body.encode() == original, "complete Undo exact baseline");
    for delta in &deltas {
        body = body.transition(delta, false).unwrap();
    }
    assert!(
        body.encode() == final_bytes,
        "complete Redo exact final image"
    );
    let mut cold = adapter
        .open_working_state(asset, &final_bytes)
        .unwrap()
        .unwrap();
    for delta in deltas.iter().rev() {
        cold = cold.transition(delta, true).unwrap();
    }
    assert!(
        cold.encode() == original,
        "cold opener replay retains exact delta semantics"
    );
}
