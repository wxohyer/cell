//! 节点属性真实 producer 的精确身份、历史和冷校验回归。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fixture(template: NodeTemplate) -> (AssetId, BlueprintProgramDocument, GraphTarget, NodeId) {
    let mut ids = SequenceIdGenerator::new(481_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        unreachable!()
    };
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let node = ids.generate();
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == document.main_graph)
        .unwrap()
        .data
        .push_node(NodeData::new(node, template), [24., 32.]);
    (asset, document, target, node)
}
fn request(
    asset: AssetId,
    graph: GraphTarget,
    node: NodeId,
    field: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), graph, node),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text(field.into()),
            ),
            (name("blueprint.property_value"), value),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    }
}

#[test]
fn format_parameters_replan_exact_pins_undo_and_cold_continue() {
    let (asset, document, graph, node) = fixture(NodeTemplate::FormatText);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        graph,
        node,
        "blueprint.arguments",
        SemanticValue::Number(4.),
    );
    let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
    assert_eq!(prepared.delta["topology"], "property_set");
    assert_eq!(
        prepared.delta,
        state
            .prepare_action(asset, 0, &action)
            .unwrap()
            .unwrap()
            .delta
    );
    validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
    let full =
        crate::program_adapter::apply(asset, &bytes, 0, &action, &Default::default()).unwrap();
    assert_eq!(prepared.diff, full.diff);
    assert_eq!(prepared.reverse_diff, full.reverse_diff);
    let next = state.transition(&prepared.delta, false).unwrap();
    assert_eq!(next.encode(), full.bytes);
    let undone = next.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), bytes);
    let redone = undone.transition(&prepared.delta, false).unwrap();
    assert_eq!(redone.encode(), next.encode());
    let old = &document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes[1];
    let new = decode_program(&next.encode()).unwrap();
    let new = &new
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes[1];
    assert_eq!(old.pins[0], new.pins[0]);
    assert_eq!(old.pins.last(), new.pins.last(), "output retains identity");
    assert!(old.pins.iter().all(|pin| new.pins.contains(pin)));
    // 既有折叠组暴露被删参数时，沿 owning GraphPresentation 规则清理旧接口，
    // 而不是让拓扑准入误把正式 reducer 的清理识别为无关变化。
    let mut grouped = decode_program(&next.encode()).unwrap();
    let BehaviorSource::Inline { definition } = &mut grouped.attachment.source else {
        unreachable!()
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == document.main_graph)
        .unwrap()
        .data;
    let group = cell_id::SystemIdGenerator.generate();
    let retired = data
        .nodes
        .iter()
        .find(|current| current.id == node)
        .unwrap()
        .pins[4];
    data.presentation.groups.insert(
        group,
        crate::CollapsedGroup {
            id: group,
            title: "既有组".into(),
            members: vec![node],
            parent: None,
            position: [0., 0.],
            size: [600., 400.],
        },
    );
    data.presentation
        .group_pins
        .insert(group, vec![crate::GroupPin { node, pin: retired }]);
    let grouped_bytes = encode_program(&grouped).unwrap();
    let cold = open_program(asset, &grouped_bytes).unwrap().unwrap();
    let mut shrink = request(
        asset,
        graph,
        node,
        "blueprint.arguments",
        SemanticValue::Number(1.),
    );
    shrink.expected_revision = Some(1);
    let reduced = cold.prepare_action(asset, 1, &shrink).unwrap().unwrap();
    let state = cold.transition(&reduced.delta, false).unwrap();
    let shrunk = decode_program(&state.encode()).unwrap();
    assert!(
        shrunk
            .attachment
            .inline_definition()
            .unwrap()
            .graph(document.main_graph)
            .unwrap()
            .presentation
            .group_pins
            .is_empty()
    );
    assert_eq!(
        state.transition(&reduced.delta, true).unwrap().encode(),
        grouped_bytes
    );
}

#[test]
fn property_topology_rejects_forged_unrelated_changes_and_request() {
    let (asset, document, graph, node) = fixture(NodeTemplate::FormatText);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        graph,
        node,
        "blueprint.arguments",
        SemanticValue::Number(4.),
    );
    let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
    let mut changed = prepared.delta.clone();
    changed["after"]["data"]["nodes"][0]["title"] = "forged".into();
    assert!(validate_persisted_blueprint_delta(asset, &changed).is_err());
    assert!(state.transition(&changed, false).is_err());
    let mut changed = prepared.delta.clone();
    changed["property"]["arguments"]["blueprint.property_value"] =
        serde_json::to_value(SemanticValue::Number(3.)).unwrap();
    assert!(
        state.transition(&changed, false).is_err(),
        "valid structure still requires exact owning reducer proof"
    );
    assert_eq!(state.encode(), bytes);
}

#[test]
fn print_settings_use_sparse_delta_and_exact_history() {
    let (asset, document, graph, node) = fixture(NodeTemplate::PrintString);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    for (field, value) in [
        ("blueprint.value", SemanticValue::Text("中文参数".into())),
        ("blueprint.print_to_screen", SemanticValue::Bool(false)),
        ("blueprint.print_to_log", SemanticValue::Bool(false)),
        ("blueprint.duration", SemanticValue::Number(1.25)),
        ("blueprint.text_color", SemanticValue::Text("red".into())),
        ("blueprint.key", SemanticValue::Text("status".into())),
    ] {
        let action = request(asset, graph, node, field, value);
        let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert!(prepared.delta.get("topology").is_none(), "{field}");
        validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
        let next = state.transition(&prepared.delta, false).unwrap();
        let undone = next.transition(&prepared.delta, true).unwrap();
        assert_eq!(undone.encode(), bytes, "{field}");
        let cold = open_program(asset, &next.encode()).unwrap().unwrap();
        assert_eq!(cold.encode(), next.encode());
    }
}

#[test]
fn unchanged_properties_validate_then_return_only_ephemeral_proof() {
    for (template, field, value) in [
        (
            NodeTemplate::Float,
            "blueprint.value",
            SemanticValue::Number(1.),
        ),
        (
            NodeTemplate::FormatText,
            "blueprint.arguments",
            SemanticValue::Number(1.),
        ),
    ] {
        let (asset, document, graph, node) = fixture(template);
        let bytes = encode_program(&document).unwrap();
        let state = open_program(asset, &bytes).unwrap().unwrap();
        let action = request(asset, graph, node, field, value);
        let proof = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert!(
            proof.delta.get("property_noop").is_some(),
            "{template:?} {field}: {:?}",
            proof.delta
        );
        assert!(state.is_noop_action(asset, 0, &action, &proof).unwrap());
        assert!(proof.diff.changes.is_empty());
        assert!(proof.reverse_diff.changes.is_empty());
        assert!(validate_persisted_blueprint_delta(asset, &proof.delta).is_err());
        assert!(state.transition(&proof.delta, false).is_err());
        let mut stale = action.clone();
        stale.expected_revision = Some(1);
        assert!(state.prepare_action(asset, 0, &stale).is_err());
        let mut forged = action.clone();
        forged.target.kind = name("blueprint.graph");
        assert!(state.prepare_action(asset, 0, &forged).is_err());
        assert_eq!(state.encode(), bytes);
    }
}

#[test]
fn scalar_negative_zero_is_real_author_change_and_invalid_values_are_atomic() {
    let (asset, mut document, graph, node) = fixture(NodeTemplate::Float);
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        unreachable!()
    };
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == document.main_graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|current| current.id == node)
        .unwrap()
        .property = NodeProperty::Float(0.);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let action = request(
        asset,
        graph,
        node,
        "blueprint.value",
        SemanticValue::Number(-0.),
    );
    let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
    assert!(prepared.delta.get("property_noop").is_none());
    assert!(!prepared.diff.changes.is_empty());
    let next = state.transition(&prepared.delta, false).unwrap();
    assert_ne!(next.encode(), bytes);
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    for value in [
        SemanticValue::Number(f64::NAN),
        SemanticValue::Number(f64::INFINITY),
        SemanticValue::Text("invalid".into()),
    ] {
        assert!(
            state
                .prepare_action(
                    asset,
                    0,
                    &request(asset, graph, node, "blueprint.value", value)
                )
                .is_err()
        );
    }
    assert_eq!(state.encode(), bytes);
}

#[test]
fn typed_parameter_choices_replay_same_signature_and_cold_history() {
    use crate::inspector_schema::{Field, InspectorContext, choices, field_value};
    for (template, field, property) in [
        (
            NodeTemplate::Convert,
            Field::ConversionType,
            "blueprint.conversion_type",
        ),
        (
            NodeTemplate::Compare,
            Field::Comparison,
            "blueprint.comparison",
        ),
        (
            NodeTemplate::HostQuery,
            Field::HostOperation,
            "blueprint.host_signature",
        ),
        (
            NodeTemplate::HostCommand,
            Field::HostOperation,
            "blueprint.host_signature",
        ),
    ] {
        let (asset, document, graph, node) = fixture(template);
        let bytes = encode_program(&document).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let context = InspectorContext {
            document: asset.into_raw(),
            graph,
            definition: Arc::new(definition.clone()),
            host_specs: blueprint::builtin_operation_specs(),
            library_bindings: None,
        };
        let editor =
            BlueprintEditor::from_graph_data(definition.graph(document.main_graph).unwrap())
                .unwrap();
        let view = editor.node(node).unwrap();
        let selected = field_value(view, field, &context);
        let value = choices(view, field, &context)
            .into_iter()
            .find(|choice| {
                Some(&choice.value) != selected.as_ref() && choice.value != SemanticValue::Null
            })
            .unwrap_or_else(|| panic!("{template:?} has an alternate formal choice"))
            .value;
        let state = open_program(asset, &bytes).unwrap().unwrap();
        let action = request(asset, graph, node, property, value);
        let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert_eq!(prepared.delta["topology"], "property_set");
        assert_eq!(
            prepared.delta,
            state
                .prepare_action(asset, 0, &action)
                .unwrap()
                .unwrap()
                .delta,
            "{template:?}"
        );
        validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
        let full =
            crate::program_adapter::apply(asset, &bytes, 0, &action, &Default::default()).unwrap();
        assert_eq!(prepared.diff, full.diff, "{template:?} full forward Diff");
        assert_eq!(
            prepared.reverse_diff, full.reverse_diff,
            "{template:?} full reverse Diff"
        );
        let next = state.transition(&prepared.delta, false).unwrap();
        assert_eq!(next.encode(), full.bytes);
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            bytes
        );
        let cold = open_program(asset, &next.encode()).unwrap().unwrap();
        assert_eq!(
            cold.transition(&prepared.delta, true).unwrap().encode(),
            bytes
        );
    }
}

#[test]
fn existing_library_scalar_same_value_keeps_its_original_delta_contract() {
    // 独立 Library 未开通本版一般属性 no-op producer，不能收到 Program 的临时证明。
    for template in [NodeTemplate::Float, NodeTemplate::PrintString] {
        let (asset, document, graph, node) = fixture(template);
        let definition = document.attachment.inline_definition().unwrap().clone();
        let title = definition
            .graph(document.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|current| current.id == node)
            .unwrap()
            .title
            .clone();
        let library = library_document::LibraryDocument::new(
            definition,
            blueprint_definition::LibraryRequirements {
                host_kind: blueprint_definition::LibraryHostKind::Blueprint,
                bindings: Default::default(),
            },
        );
        let bytes = library_document::encode_library(&library).unwrap();
        let state = open_library(asset, &bytes, Vec::new()).unwrap().unwrap();
        let (field, value) = if template == NodeTemplate::Float {
            ("blueprint.value", SemanticValue::Number(1.))
        } else {
            ("blueprint.title", SemanticValue::Text(title))
        };
        let action = request(asset, graph, node, field, value);
        let prepared = state.prepare_action(asset, 0, &action).unwrap().unwrap();
        assert!(prepared.delta.get("property_noop").is_none());
        validate_persisted_blueprint_delta(asset, &prepared.delta).unwrap();
        assert_eq!(
            state.transition(&prepared.delta, false).unwrap().encode(),
            bytes
        );
    }
}
