//! 第一接口子门：真实SDK作者记录的公共字段投影与唯一metrics缓存。
//! 这里验证领域作者规则及working root；正式Reference包导入/运行/保存由G1b独立验收。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::SemanticChange;

mod sdk {
    use cell_blueprint_function::*;
    #[blueprint_function(
        id = "evaluate",
        version = "1.0.0",
        name = "SDK record",
        category = "QA",
        pure,
        call = "function",
        deterministic,
        inputs(a(id = "a"), b(id = "b"), c(id = "c")),
        parameters(gain(id = "gain", default = 1.0)),
        outputs(result(id = "result"))
    )]
    fn evaluate(a: f64, b: f64, c: f64, gain: f64) -> f64 {
        (a + b + c) * gain
    }
    blueprint_library! {id:"org.qa.record.metrics",namespace:"8e552066-dbbb-481e-90af-0c29bfec7b7d",version:"1.0.0",name:"Record metrics SDK",functions:[evaluate]}
    pub(super) fn registered() -> NativeLibrary {
        blueprint_library(
            "record-metrics-test",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .unwrap()
    }
}
fn fixture() -> (AssetId, BlueprintProgramDocument, GraphTarget, NodeId) {
    let mut ids = SequenceIdGenerator::new(933_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = document.main_graph;
    let library = sdk::registered();
    let entry = cell_blueprint_function::LibraryCatalogEntry {
        library: Arc::new(library.spec().clone()),
        reference: library.exact_ref("evaluate").unwrap(),
        package_source: None,
    };
    let definition = document.attachment.inline_definition_mut().unwrap();
    let node = crate::function_library::create_call(definition, graph, entry, [40., 30.]).unwrap();
    let namespace = library.spec().namespace;
    let input = blueprint_definition::function_library::derive_port_id(
        namespace,
        "evaluate",
        blueprint_definition::function_library::CallablePortRole::Input,
        "a",
    )
    .unwrap();
    let parameter =
        blueprint_definition::function_library::derive_parameter_id(namespace, "evaluate", "gain")
            .unwrap();
    let mut property = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap()
        .property
        .clone();
    for (field, id, value) in [
        ("blueprint.library_input", input.to_string(), 1.25),
        ("blueprint.library_parameter", parameter.to_string(), 2.5),
    ] {
        crate::function_library::apply_override(
            definition,
            &mut property,
            field,
            &crate::function_library::override_value(id, SemanticValue::Number(value)),
        )
        .unwrap();
    }
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == node)
        .unwrap()
        .property = property;
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    encode_program(&document).unwrap();
    (asset, document, target, node)
}
fn action(
    asset: AssetId,
    target: GraphTarget,
    node: NodeId,
    field: &str,
    value: SemanticValue,
    revision: u64,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text(field.into()),
            ),
            (name("blueprint.property_value"), value),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn row(
    asset: AssetId,
    doc: &BlueprintProgramDocument,
    reference: &SemanticRef,
    revision: u64,
) -> cell_semantics::SemanticNode {
    crate::program_adapter::snapshot(asset, revision, doc, None)
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| &n.reference == reference)
        .unwrap()
}
#[test]
fn sdk_title_full_row_matches_complete_projection_and_preserves_author_property() {
    let (asset, document, target, node) = fixture();
    let before = encode_program(&document).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    let request = action(
        asset,
        target,
        node,
        "blueprint.title",
        SemanticValue::Text("改名 SDK \"\n".into()),
        0,
    );
    let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    let after = decode_program(&next.encode()).unwrap();
    let old_row = row(asset, &document, &request.target, 0);
    let next_row = row(asset, &after, &request.target, 1);
    assert!(
        !next_row
            .affordances
            .iter()
            .any(|a| a.operation.as_str() == "blueprint.library_error_mode")
    );
    assert!(!next_row.properties[&name("blueprint.library_error_mode")].mutable);
    let changes = prepared
        .diff
        .changes
        .iter()
        .filter_map(|c| match c {
            SemanticChange::NodeUpdated { before, after } if before.reference == request.target => {
                Some((before, after))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].0.as_ref(), &old_row);
    assert_eq!(changes[0].1.as_ref(), &next_row);
    assert_eq!(
        old_row.properties[&name("blueprint.value")],
        next_row.properties[&name("blueprint.value")]
    );
    let SemanticValue::Text(record) = &next_row.properties[&name("blueprint.value")].value else {
        panic!("complete author property")
    };
    let NodeProperty::LibraryCall(call) = serde_json::from_str::<NodeProperty>(record).unwrap()
    else {
        panic!("SDK call")
    };
    assert_eq!(call.input_overrides.len(), 1);
    assert_eq!(call.parameter_overrides.len(), 1);
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        before
    );
}
#[test]
fn sdk_enabled_keeps_metadata_and_updates_exact_node_and_pin_states() {
    let (asset, document, target, node) = fixture();
    let before = encode_program(&document).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    let request = action(
        asset,
        target,
        node,
        "blueprint.enabled",
        SemanticValue::Bool(false),
        0,
    );
    let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    assert!(
        !prepared
            .diff
            .changes
            .iter()
            .any(|c| matches!(c, SemanticChange::NodeUpdated { .. }))
    );
    let author = document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap();
    let states = prepared
        .diff
        .changes
        .iter()
        .filter(|c| {
            matches!(
                c,
                SemanticChange::NodeEnabledChanged {
                    before: true,
                    after: false,
                    ..
                }
            )
        })
        .count();
    assert_eq!(states, 1 + author.pins.len());
    let next = body.transition(&prepared.delta, false).unwrap();
    let after = decode_program(&next.encode()).unwrap();
    assert!(!row(asset, &after, &request.target, 1).state.enabled);
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        before
    );
}
#[test]
fn sdk_record_metrics_are_generic_and_remain_valid_across_move_then_title() {
    let (asset, document, target, node) = fixture();
    let body = open_program(asset, &encode_program(&document).unwrap())
        .unwrap()
        .unwrap();
    let initial = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let key = (document.main_graph, node);
    let old_metrics = initial.indexes().payload_fee(key).unwrap();
    let old_record = initial
        .node_tables
        .get(&key.0)
        .unwrap()
        .get(&key.1)
        .unwrap();
    assert_eq!(
        old_metrics.compact_bytes.get() as u64,
        node_budget::compact_count(old_record.node.as_ref()).unwrap()
    );
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node),
        operation: name("blueprint.node_move"),
        arguments: BTreeMap::from([
            (name("blueprint.position_x"), SemanticValue::Number(-0.125)),
            (
                name("blueprint.position_y"),
                SemanticValue::Number(999999.25),
            ),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let movement = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let moved = body.transition(&movement.delta, false).unwrap();
    let current = moved.as_any().unwrap().downcast_ref::<Working>().unwrap();
    assert!(current.indexes().shares_payload_root(initial.indexes()));
    assert_eq!(current.indexes().payload_fee(key), Some(old_metrics));
    let title = action(
        asset,
        target,
        node,
        "blueprint.title",
        SemanticValue::Text("a longer SDK title".into()),
        1,
    );
    let prepared = moved.prepare_action(asset, 1, &title).unwrap().unwrap();
    let updated = moved.transition(&prepared.delta, false).unwrap();
    let after = updated.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let record = after.node_tables.get(&key.0).unwrap().get(&key.1).unwrap();
    assert_eq!(
        after
            .indexes()
            .payload_fee(key)
            .unwrap()
            .compact_bytes
            .get() as u64,
        node_budget::compact_count(record.node.as_ref()).unwrap()
    );
    let measured = super::super::node_projection_metrics::measure_body(
        asset,
        after.base.document.definition(),
        key.0,
        &record.node,
        &after.base.registry,
        after.indexes().node_compact_bytes(key).unwrap() as u64,
        after.base.environment.as_ref().unwrap().row_schema(),
        after.signature_metrics.as_ref().unwrap(),
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(
        after.indexes().payload_fee(key).unwrap().projection,
        measured,
        "public title cache substitution equals actual shared RowSource, including work and leaves"
    );
    let complete = decode_program(&updated.encode()).unwrap();
    let projected = row(asset, &complete, &title.target, 2);
    assert_eq!(
        projected.properties[&name("blueprint.position_x")].value,
        SemanticValue::Number(-0.125)
    );
    assert_eq!(
        projected.properties[&name("blueprint.position_y")].value,
        SemanticValue::Number(999999.25)
    );
}
