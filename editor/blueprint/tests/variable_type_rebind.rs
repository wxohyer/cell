#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use std::collections::BTreeMap;

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}

fn request(
    ids: &mut SequenceIdGenerator,
    target: cell_semantics::SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
    revision: u64,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: ids.generate(),
        target,
        operation: name(operation),
        arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}

fn typed_nodes(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    symbol: NodeProperty,
    ids: &mut SequenceIdGenerator,
    local: bool,
) -> (NodeId, NodeId, ConnectionData, [BlueprintPinId; 2]) {
    let getter = ids.generate();
    let setter = ids.generate();
    let source = ids.generate();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.nodes.push(NodeData::new(
        getter,
        if local {
            NodeTemplate::GetLocal
        } else {
            NodeTemplate::GetVariable
        },
    ));
    data.nodes.push(NodeData::new(
        setter,
        if local {
            NodeTemplate::SetLocal
        } else {
            NodeTemplate::SetVariable
        },
    ));
    data.nodes
        .push(NodeData::new(source, NodeTemplate::Integer));
    author_signature::configure_nodes(
        definition,
        &[(graph, getter, symbol.clone()), (graph, setter, symbol)],
        &blueprint::builtin_operation_specs(),
    )
    .unwrap();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let setter_node = data.nodes.iter().find(|node| node.id == setter).unwrap();
    let value_pin = setter_node.pins[setter_node
        .dynamic_pins
        .iter()
        .position(|pin| pin.id == "value")
        .unwrap()];
    let getter_pin = data
        .nodes
        .iter()
        .find(|node| node.id == getter)
        .unwrap()
        .pins[0];
    let source_pin = data
        .nodes
        .iter()
        .find(|node| node.id == source)
        .unwrap()
        .pins[0];
    let edge = ConnectionData {
        from_node: source,
        from_pin: source_pin,
        to_node: setter,
        to_pin: value_pin,
    };
    data.connections.push(edge.clone());
    (getter, setter, edge, [getter_pin, value_pin])
}

#[test]
fn instance_variable_integer_to_number_rebinds_get_set_without_losing_pins_or_wires() {
    let adapter = format_environment::prepared_adapter();
    let mut ids = SequenceIdGenerator::new(99_300_000);
    let asset = ids.generate();
    let mut document = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
    let definition_id = document.attachment.source.definition_id();
    let graph = document.main_graph;
    let variable = ids.generate();
    let definition = document.attachment.inline_definition_mut().unwrap();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "count".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(37),
    });
    let (getter, setter, edge, pins) = typed_nodes(
        definition,
        graph,
        NodeProperty::Variable(Some(variable)),
        &mut ids,
        false,
    );
    document
        .attachment
        .slot
        .initial_values
        .insert(variable, AuthorValue::Integer(91));
    let bytes = encode_program(&document).unwrap();
    let target = behavior::member_ref(asset.into_raw(), definition_id, "variables", variable);
    let changed = adapter
        .apply_action(
            asset,
            &bytes,
            0,
            &request(
                &mut ids,
                target.clone(),
                "behavior.variable_set",
                BTreeMap::from([(name("behavior.type"), SemanticValue::Text("number".into()))]),
                0,
            ),
        )
        .unwrap();
    let mut updated = decode_program(&changed.bytes).unwrap();
    let definition = updated.attachment.inline_definition().unwrap();
    assert_eq!(definition.variables[0].default, AuthorValue::Number(37.));
    assert_eq!(
        updated.attachment.slot.initial_values[&variable],
        AuthorValue::Number(91.)
    );
    let data = &definition
        .graphs
        .iter()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    assert_eq!(data.connections, vec![edge]);
    assert_eq!(
        data.nodes
            .iter()
            .find(|node| node.id == getter)
            .unwrap()
            .pins[0],
        pins[0]
    );
    let setter_node = data.nodes.iter().find(|node| node.id == setter).unwrap();
    assert_eq!(
        setter_node.pins[setter_node
            .dynamic_pins
            .iter()
            .position(|pin| pin.id == "value")
            .unwrap()],
        pins[1]
    );
    assert_eq!(
        setter_node
            .dynamic_pins
            .iter()
            .find(|pin| pin.id == "value")
            .unwrap()
            .data_type,
        PinType::Number
    );

    updated.attachment.slot.initial_values.remove(&variable);
    let without_override = encode_program(&updated).unwrap();
    let incompatible = adapter.apply_action(
        asset,
        &without_override,
        1,
        &request(
            &mut ids,
            target,
            "behavior.variable_set",
            BTreeMap::from([
                (name("behavior.type"), SemanticValue::Text("boolean".into())),
                (
                    name("behavior.value"),
                    behavior::author_value_semantic(&AuthorValue::Boolean(true)),
                ),
            ]),
            1,
        ),
    );
    assert!(incompatible.unwrap_err().message.contains("NeedsRebind"));
    assert_eq!(decode_program(&without_override).unwrap(), updated);
}

#[test]
fn graph_local_integer_to_number_rebinds_get_set_and_rejects_connected_boolean() {
    let adapter = format_environment::prepared_adapter();
    let mut ids = SequenceIdGenerator::new(99_400_000);
    let asset = ids.generate();
    let mut document = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
    let definition_id = document.attachment.source.definition_id();
    let graph = document.main_graph;
    let local = ids.generate();
    let definition = document.attachment.inline_definition_mut().unwrap();
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .locals
        .push(LocalVariableDeclaration {
            id: local,
            name: "step".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(29),
        });
    let (getter, setter, edge, pins) = typed_nodes(
        definition,
        graph,
        NodeProperty::Local(Some(local)),
        &mut ids,
        true,
    );
    let bytes = encode_program(&document).unwrap();
    let target = local_authoring::local_ref(asset.into_raw(), definition_id, graph, local);
    let changed = adapter
        .apply_action(
            asset,
            &bytes,
            0,
            &request(
                &mut ids,
                target.clone(),
                "behavior.local_set",
                BTreeMap::from([(name("behavior.type"), SemanticValue::Text("number".into()))]),
                0,
            ),
        )
        .unwrap();
    let updated = decode_program(&changed.bytes).unwrap();
    let definition = updated.attachment.inline_definition().unwrap();
    let graph_data = definition.graphs.iter().find(|g| g.id == graph).unwrap();
    assert_eq!(graph_data.locals[0].default, AuthorValue::Number(29.));
    assert_eq!(graph_data.data.connections, vec![edge]);
    assert_eq!(
        graph_data
            .data
            .nodes
            .iter()
            .find(|node| node.id == getter)
            .unwrap()
            .pins[0],
        pins[0]
    );
    let setter_node = graph_data
        .data
        .nodes
        .iter()
        .find(|node| node.id == setter)
        .unwrap();
    assert_eq!(
        setter_node.pins[setter_node
            .dynamic_pins
            .iter()
            .position(|pin| pin.id == "value")
            .unwrap()],
        pins[1]
    );
    assert_eq!(
        setter_node
            .dynamic_pins
            .iter()
            .find(|pin| pin.id == "value")
            .unwrap()
            .data_type,
        PinType::Number
    );

    let incompatible = adapter.apply_action(
        asset,
        &changed.bytes,
        1,
        &request(
            &mut ids,
            target,
            "behavior.local_set",
            BTreeMap::from([
                (name("behavior.type"), SemanticValue::Text("boolean".into())),
                (
                    name("behavior.value"),
                    behavior::author_value_semantic(&AuthorValue::Boolean(true)),
                ),
            ]),
            1,
        ),
    );
    assert!(incompatible.unwrap_err().message.contains("NeedsRebind"));
    assert_eq!(decode_program(&changed.bytes).unwrap(), updated);
}
