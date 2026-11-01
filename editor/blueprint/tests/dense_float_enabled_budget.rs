//! Opt-in dense current-codec seed: sparse common fields must fit the original
//! Hot limits. This is an Adapter regression, not NativeProvider acceptance or
//! proof that a 600-node graph can be constructed by sequential author commands.
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::{collections::BTreeMap, sync::Mutex};

// Both observers are process-wide; QA must run this target in isolation.
static WINDOW: Mutex<()> = Mutex::new(());
const HOT_WORK: u64 = 256 * 1024 * 1024;
const HOT_STAGE: u64 = 64 * 1024 * 1024;
const HOT_RESIDENT: u64 = 64 * 1024 * 1024;
const NODE_DELTA_BYTES: usize = 64 * 1024;
const PAIRED_DIFF_BYTES: usize = 128 * 1024;

fn dense_common_field(property: &str, value: SemanticValue, expected_field: &str, total: usize) {
    let _guard = WINDOW.lock().unwrap();
    let mut ids = SequenceIdGenerator::new(883_000_000);
    let asset: db::AssetId = ids.generate();
    let adapter = BlueprintProjectAdapter::new();
    let mut doc = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
    let graph_id = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: graph_id,
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|graph| graph.id == graph_id)
        .unwrap()
        .data;
    assert_eq!(data.nodes.len(), 1);
    assert_eq!(data.nodes[0].template, NodeTemplate::BeginPlay);
    let number = NodeData::new(ids.generate(), NodeTemplate::Float);
    let text = NodeData::new(ids.generate(), NodeTemplate::Text);
    let number_id = number.id;
    let number_pin = number.pins[0];
    assert!(number.enabled);
    let text_id = text.id;
    let text_pin = text.pins[0];
    data.push_node(number, [0., 0.]);
    data.push_node(text, [0., 180.]);
    // Exact scale and formal Pin derivation of wire_state_tests.rs's dense
    // Float fixture. Float -> String args is an existing accepted conversion;
    // Text feeds FormatText's format input. No new author capability is added.
    for index in 0..total - 3 {
        let mut node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
        node.format_text_arguments = 4;
        let namespace = NamespacedIdGenerator::new(*node.id.as_raw());
        node.pins = (0..node.format_text_arguments + 2)
            .map(|pin| {
                namespace.derive(format!(
                    "pin/{}",
                    blueprint_definition::node_pin(node.template, node.format_text_arguments, pin)
                        .unwrap()
                        .id
                ))
            })
            .collect();
        data.connections.push(ConnectionData {
            from_node: text_id,
            from_pin: text_pin,
            to_node: node.id,
            to_pin: node.pins[0],
        });
        for argument in 1..=4 {
            data.connections.push(ConnectionData {
                from_node: number_id,
                from_pin: number_pin,
                to_node: node.id,
                to_pin: node.pins[argument],
            });
        }
        data.push_node(
            node,
            [
                240. + (index % 25) as f32 * 240.,
                (index / 25) as f32 * 240.,
            ],
        );
    }
    let nodes = data.nodes.len();
    let pins = data.nodes.iter().map(|node| node.pins.len()).sum::<usize>();
    let edges = data.connections.len();
    assert_eq!(
        (nodes, pins, edges),
        (total, 6 * total - 15, 5 * total - 15)
    );
    assert!(pins < DefinitionLimits::default().ports);
    // Fixture and canonical oracle are outside both measured windows.
    let bytes = encode_program(&doc).expect("dense seed must pass the current owning codec");
    let validated = decode_program(&bytes).expect("dense seed must cold-decode as a valid Program");
    assert_eq!(encode_program(&validated).unwrap(), bytes);
    let body = adapter
        .open_working_state(asset, &bytes)
        .expect("public Adapter must open the valid dense seed")
        .expect("Program has a typed working root");
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, number_id),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text(property.into()),
            ),
            ("blueprint.property_value".parse().unwrap(), value.clone()),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let request_bytes = u64::try_from(serde_json::to_vec(&request).unwrap().len()).unwrap();

    // Public no-context scalar prepare is sufficient: these fields allocate no
    // persistent IDs and do not require a Project node-birth context.
    let codec = BlueprintCodecWorkCapture::start();
    let definition = blueprint_definition::start_definition_work_capture();
    let prepared = body.prepare_action(asset, 0, &request);
    codec.stop();
    definition.stop();
    let prepare_codec = codec.snapshot();
    let prepare_definition = definition.snapshot();
    let prepared = prepared
        .expect("common-field prepare must succeed before testing reservation")
        .expect("common field must have an actual typed producer");
    let delta_bytes = serde_json::to_vec(&prepared.delta).unwrap().len();
    let diff_bytes = serde_json::to_vec(&prepared.diff).unwrap().len();
    let reverse_diff_bytes = serde_json::to_vec(&prepared.reverse_diff).unwrap().len();
    let paired_diff_bytes = diff_bytes + reverse_diff_bytes;
    println!(
        "DENSE_COMMON_FIELD_PRODUCER {}",
        serde_json::json!({
            "nodes": nodes, "pins": pins, "edges": edges,
            "document_bytes": bytes.len(), "request_bytes": request_bytes,
            "request": &request, "actual_producer": "NodeDelta",
            "delta_bytes": delta_bytes, "diff_bytes": diff_bytes,
            "reverse_diff_bytes": reverse_diff_bytes, "paired_diff_bytes": paired_diff_bytes,
            "codec": prepare_codec, "definition": prepare_definition,
        })
    );
    assert_eq!(prepared.delta["edit"]["field"], expected_field);
    assert!(prepared.delta.get("topology").is_none());
    assert!(prepared.delta.get("node_insert").is_none());
    assert!(!prepared.diff.changes.is_empty());
    assert!(!prepared.reverse_diff.changes.is_empty());
    let SemanticValue::Bool(enabled) = value else {
        unreachable!("this regression covers only Float.enabled")
    };
    assert!(!enabled);
    assert_eq!(prepared.delta["edit"]["before"], true);
    assert_eq!(prepared.delta["edit"]["after"], false);
    assert_eq!(
        paired_diff_bytes, 3394,
        "complete node state/property and Pin state receipt is independent of degree"
    );
    assert_eq!(
        prepared
            .diff
            .changes
            .iter()
            .filter(|c| matches!(c, cell_semantics::SemanticChange::NodeEnabledChanged { .. }))
            .count(),
        2
    );
    assert!(
        !prepared
            .diff
            .changes
            .iter()
            .any(|c| matches!(c, cell_semantics::SemanticChange::NodeUpdated { .. }))
    );
    assert!(delta_bytes <= NODE_DELTA_BYTES);
    assert!(paired_diff_bytes <= PAIRED_DIFF_BYTES);
    assert_eq!(prepare_codec.document_decodes, 0);
    assert_eq!(prepare_codec.document_encodes, 0);
    assert_eq!(prepare_codec.typed_decode_attempts, 0);
    assert_eq!(prepare_codec.typed_encode_attempts, 0);

    // Upper-bound selection is observed independently; the sparse producer
    // above is evidence, never authorization to choose a cheaper producer.
    let codec = BlueprintCodecWorkCapture::start();
    let definition = blueprint_definition::start_definition_work_capture();
    let upper = adapter.typed_action_upper_bound(asset, body.as_ref(), 0, &request, request_bytes);
    codec.stop();
    definition.stop();
    let upper_codec = codec.snapshot();
    let upper_definition = definition.snapshot();
    let upper = upper
        .expect("valid common-field upper must not fail for an unrelated reason")
        .expect("typed common field must return its reservation upper");
    println!(
        "DENSE_COMMON_FIELD_HOT_GATE {}",
        serde_json::json!({
            "property": property, "nodes": nodes, "pins": pins, "edges": edges,
            "work_units": upper.work_units, "staged_bytes": upper.staged_bytes,
            "resident_bytes": upper.resident_bytes,
            "hot_work_units": HOT_WORK, "hot_staged_bytes": HOT_STAGE,
            "hot_resident_bytes": HOT_RESIDENT,
            "codec": upper_codec, "definition": upper_definition,
        })
    );
    assert_eq!(upper_codec.document_decodes, 0);
    assert_eq!(upper_codec.document_encodes, 0);
    assert_eq!(upper_codec.typed_decode_attempts, 0);
    assert_eq!(upper_codec.typed_encode_attempts, 0);
    assert!(
        upper.work_units <= HOT_WORK
            && upper.staged_bytes <= HOT_STAGE
            && upper.resident_bytes <= HOT_RESIDENT,
        "{property}: actual small NodeDelta must fit unchanged Hot work/stage/resident caps; upper={upper:?}"
    );
}

#[test]
#[ignore = "opt-in dense enabled reservation regression; isolated QA process required"]
fn dense_600_float_enabled_sparse_delta_fits_original_hot_budget() {
    dense_common_field(
        "blueprint.enabled",
        SemanticValue::Bool(false),
        "Enabled",
        600,
    );
}

#[test]
#[ignore = "opt-in dense title reservation regression; isolated QA process required"]
fn dense_100_float_enabled_sparse_delta_fits_original_hot_budget() {
    dense_common_field(
        "blueprint.enabled",
        SemanticValue::Bool(false),
        "Enabled",
        100,
    );
}
#[test]
#[ignore = "opt-in dense title reservation regression; isolated QA process required"]
fn dense_700_float_enabled_sparse_delta_fits_original_hot_budget() {
    dense_common_field(
        "blueprint.enabled",
        SemanticValue::Bool(false),
        "Enabled",
        700,
    );
}
