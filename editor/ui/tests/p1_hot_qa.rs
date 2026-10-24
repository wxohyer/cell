//! Independent P1 differential checks through the public Domain Adapter contract.
#![cfg(feature = "memory-first-authoring")]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainWorkingState};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{
    UiProjectAdapter,
    layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode},
    widget_ref,
};

fn fixture() -> (
    UiProjectAdapter,
    db::AssetId,
    LayoutDocument,
    ui_editor::NodeId,
) {
    let adapter = UiProjectAdapter::new();
    let asset = SequenceIdGenerator::new(981_100_000).generate();
    let mut doc = adapter
        .decode_layout(&adapter.create_layout_document(asset).unwrap())
        .unwrap();
    let registry = eui::declarative::WidgetFactoryRegistry::default();
    let mut node = UiLayoutNode::new("Label");
    node.name = "qa_label".into();
    let node = doc
        .add_node(
            doc.root,
            0,
            node,
            doc.default_slot(doc.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    (adapter, asset, doc, node)
}
fn text_action(
    asset: db::AssetId,
    node: ui_editor::NodeId,
    revision: u64,
    text: &str,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(981_200_000 + u128::from(revision)).generate(),
        target: widget_ref(asset, node),
        operation: "ui.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("text".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text(text.into()),
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn open(
    adapter: &UiProjectAdapter,
    asset: db::AssetId,
    bytes: &[u8],
) -> Arc<dyn ProjectDomainWorkingState> {
    adapter
        .open_working_state(asset, bytes)
        .unwrap()
        .expect("P1 owning UI root must open a UI with no Blueprint attachment")
}
#[test]
fn p1_independent_warm_mixed_sequence_uses_no_full_codec_materialization_or_layout_clone() {
    let (adapter, asset, mut doc, label) = fixture();
    let mut ids = SequenceIdGenerator::new(982_400_000);
    let mut behavior = blueprint_editor::behavior::deterministic_initial_behavior(*asset.as_raw());
    let moved = ids.generate();
    behavior.definition.graphs[0].data.push_node(
        blueprint_editor::NodeData::new(moved, blueprint_editor::NodeTemplate::Float),
        [0., 0.],
    );
    let graph = blueprint_editor::GraphTarget::Definition {
        definition: behavior.definition.id,
        graph: behavior.definition.graphs[0].id,
    };
    doc.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
        ids.generate(),
        behavior,
    ));
    let bytes = adapter.encode_layout(&doc).unwrap();
    let baseline = open(&adapter, asset, &bytes);
    let mut body = baseline.clone();
    ui_editor::owning_working::reset_author_work_stats();
    let definition_capture = blueprint_definition::DefinitionWorkCapture::start();
    let codec_capture = blueprint_editor::BlueprintCodecWorkCapture::start();
    let ui_capture = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let mut deltas = vec![];
    for revision in 0..3 {
        let request = if revision == 1 {
            SemanticActionRequest {
                request_id: ids.generate(),
                target: blueprint_editor::node_semantic_ref(asset.into_raw(), graph, moved),
                operation: "blueprint.node_move".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.position_x".parse().unwrap(),
                        SemanticValue::Number(64.),
                    ),
                    (
                        "blueprint.position_y".parse().unwrap(),
                        SemanticValue::Number(20.),
                    ),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            }
        } else {
            text_action(
                asset,
                label,
                revision,
                if revision == 0 { "first" } else { "second" },
            )
        };
        let edit = body
            .prepare_action(asset, revision, &request)
            .unwrap()
            .unwrap();
        body = body.transition(&edit.delta, false).unwrap();
        deltas.push(edit.delta);
    }
    for delta in deltas.iter().rev() {
        body = body.transition(delta, true).unwrap();
    }
    for delta in &deltas {
        body = body.transition(delta, false).unwrap();
    }
    let stats = ui_editor::owning_working::author_work_stats();
    definition_capture.stop();
    codec_capture.stop();
    ui_capture.stop();
    let definition_work = definition_capture.snapshot();
    let codec_work = codec_capture.snapshot();
    let ui_work = ui_capture.snapshot();
    assert_eq!(definition_work.full_clone_calls, 0, "{definition_work:?}");
    assert_eq!(
        definition_work.full_validate_calls, 0,
        "{definition_work:?}"
    );
    assert_eq!(
        codec_work.document_decodes
            + codec_work.document_encodes
            + codec_work.typed_decode_attempts
            + codec_work.typed_encode_attempts,
        0,
        "{codec_work:?}"
    );
    assert_eq!(
        ui_work.work.cold_opens
            + ui_work.work.full_decodes
            + ui_work.work.full_encodes
            + ui_work.work.full_encode_measurements
            + ui_work.work.materializations
            + ui_work.work.full_layout_clones,
        0,
        "{ui_work:?}"
    );
    println!(
        "{}",
        serde_json::json!({"definition":definition_work,"blueprint_codec":codec_work,"ui_author":ui_work})
    );
    assert_eq!(stats.cold_opens, 0, "{stats:?}");
    assert_eq!(stats.full_decodes, 0, "{stats:?}");
    assert_eq!(stats.full_encodes, 0, "{stats:?}");
    assert_eq!(stats.full_encode_measurements, 0, "{stats:?}");
    assert_eq!(stats.materializations, 0, "{stats:?}");
    assert_eq!(stats.full_layout_clones, 0, "{stats:?}");
    assert_eq!(stats.fallback_large_effect, 0);
    assert_eq!(stats.fallback_root_metadata, 0);
    assert_eq!(baseline.encode(), bytes, "old root remains self-consistent");
    let image = adapter.decode_layout(&body.encode()).unwrap();
    assert_eq!(image.nodes[&label].text, "second");
}
