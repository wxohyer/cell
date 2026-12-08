//! UI 编排效果图表与数据绑定相关测试。

use super::*;
use blueprint_definition::{NodeTemplate, PinDirection, PinType};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn command(
    body: &Arc<dyn ProjectDomainWorkingState>,
    asset: AssetId,
    revision: u64,
    target: cell_semantics::SemanticRef,
    op: &str,
    args: Vec<(&str, SemanticValue)>,
) -> (Arc<dyn ProjectDomainWorkingState>, ProjectDomainDeltaResult) {
    let request = cell_semantics::SemanticActionRequest {
        request_id: SequenceIdGenerator::new(81_000 + u128::from(revision)).generate(),
        target,
        operation: op.parse().unwrap(),
        arguments: args
            .into_iter()
            .map(|(k, v)| (k.parse().unwrap(), v))
            .collect(),
        expected_revision: Some(revision),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        SequenceIdGenerator::new(81_500).generate(),
        asset,
        SequenceIdGenerator::new(82_000 + u128::from(revision)).generate(),
        ProjectEditCursor {
            session: SequenceIdGenerator::new(83_000).generate(),
            seq: revision,
        },
    );
    let prepared = body
        .prepare_action_with_context(asset, revision, &request, Some(&context))
        .unwrap()
        .unwrap();
    validate_persisted(asset, &prepared.delta).unwrap();
    let after = body.transition(&prepared.delta, false).unwrap();
    assert_eq!(
        after.transition(&prepared.delta, true).unwrap().encode(),
        body.encode()
    );
    (after, prepared)
}
#[test]
fn ordinary_numeric_function_connection_and_command_allocated_plot_series_roundtrip() {
    let asset = SequenceIdGenerator::new(80_000).generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let raw = adapter.create_document(asset).unwrap();
    let root = adapter.decode_layout(&raw).unwrap().root;
    let body = adapter.open_working_state(asset, &raw).unwrap().unwrap();
    let (body, _) = command(
        &body,
        asset,
        0,
        crate::widget_ref(asset, root),
        "ui.widget_create",
        vec![
            ("ui.widget_kind", SemanticValue::Text("Plot".into())),
            ("ui.name", SemanticValue::Text("Plot".into())),
        ],
    );
    let doc = adapter.decode_layout(&body.encode()).unwrap();
    let plot = doc.nodes.values().find(|n| n.tag == "Plot").unwrap().id;
    let (body, _) = command(
        &body,
        asset,
        1,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.ensure",
        vec![],
    );
    let doc = adapter.decode_layout(&body.encode()).unwrap();
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .id;
    let port = |name: &str| {
        SemanticValue::Object(BTreeMap::from([
            (
                "behavior.name".parse().unwrap(),
                SemanticValue::Text(name.into()),
            ),
            (
                "behavior.type".parse().unwrap(),
                blueprint_editor::public_interface::pin_type_semantic(PinType::Number),
            ),
        ]))
    };
    let (body, _) = command(
        &body,
        asset,
        2,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), definition),
        "behavior.function_create",
        vec![
            ("behavior.name", SemanticValue::Text("Identity".into())),
            ("behavior.inputs", SemanticValue::List(vec![port("x")])),
            ("behavior.outputs", SemanticValue::List(vec![port("y")])),
            ("behavior.pure", SemanticValue::Bool(true)),
        ],
    );
    let doc = adapter.decode_layout(&body.encode()).unwrap();
    let attachment = doc.attachment.as_ref().unwrap();
    let def = attachment.inline_definition().unwrap();
    let function = def
        .interfaces
        .iter()
        .find(|f| f.name == "Identity")
        .unwrap();
    let graph = function.graph.unwrap();
    let data = def.graph(graph).unwrap();
    let entry = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::FunctionEntry)
        .unwrap();
    let ret = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Return)
        .unwrap();
    let a = entry
        .dynamic_pins
        .iter()
        .position(|p| p.direction == PinDirection::Output && p.data_type == PinType::Number)
        .unwrap();
    let b = ret
        .dynamic_pins
        .iter()
        .position(|p| p.direction == PinDirection::Input && p.data_type == PinType::Number)
        .unwrap();
    let target = blueprint_editor::GraphTarget::Definition { definition, graph };
    let curve = cell_ui::plot::PlotCurveBinding {
        version: 1,
        id: SequenceIdGenerator::new(84_000).generate(),
        target: plot,
        behavior_slot: attachment.slot_id,
        definition,
        function: function.id,
        x: function.inputs[0].id,
        y: function.outputs[0].id,
        valid: None,
        parameters: BTreeMap::new(),
        label: "Identity".into(),
        color: [0.2, 0.6, 0.9, 1.0],
        domain: None,
    };
    let (body, _) = command(
        &body,
        asset,
        3,
        blueprint_editor::pin_semantic_ref(asset.into_raw(), target, entry.id, entry.pins[a]),
        "blueprint.pin_connect",
        vec![(
            "blueprint.target_pin",
            SemanticValue::Reference(Box::new(blueprint_editor::pin_semantic_ref(
                asset.into_raw(),
                target,
                ret.id,
                ret.pins[b],
            ))),
        )],
    );
    let SemanticValue::Object(mut value) =
        crate::UiProjectAdapter::plot_curve_value(&curve).unwrap()
    else {
        panic!("curve object")
    };
    value.remove("ui.id");
    let current = adapter.decode_layout(&body.encode()).unwrap();
    let snapshot = crate::UiProjectAdapter::owning_snapshot(asset, &current).unwrap();
    let plot_row = snapshot
        .nodes
        .iter()
        .find(|row| row.reference == crate::widget_ref(asset, plot))
        .unwrap();
    assert!(
        plot_row
            .affordances
            .iter()
            .any(|action| action.operation.as_str() == "ui.plot_curve_create")
    );
    assert!(
        !plot_row
            .affordances
            .iter()
            .any(|action| action.operation.as_str() == "ui.stylesheet_set")
    );
    let (body, prepared) = command(
        &body,
        asset,
        4,
        crate::widget_ref(asset, plot),
        "ui.plot_curve_create",
        vec![("ui.curve", SemanticValue::Object(value.clone()))],
    );
    let doc = adapter.decode_layout(&body.encode()).unwrap();
    assert_eq!(doc.plot_curves.len(), 1);
    assert_ne!(doc.plot_curves[0].id, curve.id);
    assert_eq!(doc.plot_curves[0].function, curve.function);
    assert!(serde_json::to_vec(&prepared.delta).unwrap().len() < 16_384);
    // No opaque runtime object or caller UUID has been stored as the new series identity.
    let id = doc.plot_curves[0].id;
    let (empty, _) = command(
        &body,
        asset,
        5,
        crate::widget_ref(asset, plot),
        "ui.plot_curve_remove",
        vec![("ui.series", SemanticValue::Text(id.to_string()))],
    );
    assert!(
        adapter
            .decode_layout(&empty.encode())
            .unwrap()
            .plot_curves
            .is_empty()
    );
    let (recreated, _) = command(
        &empty,
        asset,
        6,
        crate::widget_ref(asset, plot),
        "ui.plot_curve_create",
        vec![("ui.curve", SemanticValue::Object(value))],
    );
    assert_ne!(
        adapter
            .decode_layout(&recreated.encode())
            .unwrap()
            .plot_curves[0]
            .id,
        id
    );
}
