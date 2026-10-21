//! Typed declaration selection and atomic signature rebinding shared by GUI and Project adapters.
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticIdentity, SemanticValue};
fn failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
pub(crate) fn configure_node_in_candidate(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    property: NodeProperty,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let signatures = crate::program_compiler::host_signatures_for_definition(definition, specs)
        .map_err(|e| failure(e.to_string()))?;
    let original = definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == node))
        .ok_or_else(|| failure("node missing"))?;
    let mut next = original.clone();
    next.property = property;
    let expected = blueprint_definition::node_signature(definition, graph, &next, &signatures)
        .map_err(|e| failure(e.to_string()))?;
    if next.property == original.property && expected == original.dynamic_pins {
        return Ok(());
    }
    // A parameterless start uses its current static pin inventory.
    if original.template == NodeTemplate::BeginPlay
        && original.dynamic_pins.is_empty()
        && next.property == NodeProperty::None
        && !expected.iter().any(|pin| pin.port.is_some())
    {
        return Ok(());
    }
    let mut ids = Vec::new();
    let mut old_indices = std::collections::BTreeMap::new();
    for index in 0..original.pin_count() {
        let pin = original.pin(index).unwrap();
        old_indices.insert(
            (pin.direction, pin.id.clone(), pin.port),
            original.pins[index],
        );
    }
    for pin in &expected {
        ids.push(
            old_indices
                .get(&(pin.direction, pin.id.clone(), pin.port))
                .filter(|id| {
                    !matches!(
                        next.template,
                        NodeTemplate::FunctionEntry
                            | NodeTemplate::Return
                            | NodeTemplate::CallFunction
                    ) || original
                        .pin_index(**id)
                        .and_then(|index| original.pin(index))
                        .is_some_and(|old| old.data_type == pin.data_type)
                })
                .copied()
                .unwrap_or_else(|| SystemIdGenerator.generate()),
        );
    }
    let data = definition.graph(graph).unwrap();
    if data.connections.iter().any(|edge| {
        (edge.from_node == node && !ids.contains(&edge.from_pin))
            || (edge.to_node == node && !ids.contains(&edge.to_pin))
    }) && !matches!(
        next.template,
        NodeTemplate::FunctionEntry | NodeTemplate::Return | NodeTemplate::CallFunction
    ) {
        return Err(failure(
            "NeedsRebind: remove affected connections before changing the declaration signature",
        ));
    }
    next.dynamic_pins = expected;
    next.pins = ids;
    let rows = next
        .dynamic_pins
        .iter()
        .filter(|p| p.direction == PinDirection::Input)
        .count()
        .max(
            next.dynamic_pins
                .iter()
                .filter(|p| p.direction == PinDirection::Output)
                .count(),
        );
    let row_gap = if matches!(
        next.template,
        NodeTemplate::FunctionEntry | NodeTemplate::Return
    ) {
        28.
    } else {
        26.
    };
    let minimum_height = next.template.default_size_array()[1].max(70. + rows as f32 * row_gap);
    next.validate().map_err(|e| failure(e.to_string()))?;
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.connections.retain(|edge| {
        (edge.from_node != node || next.pins.contains(&edge.from_pin))
            && (edge.to_node != node || next.pins.contains(&edge.to_pin))
    });
    data.presentation
        .routes
        .retain(|_, route| data.connections.contains(&route.connection));
    let appearance = data
        .presentation
        .nodes
        .entry(node)
        .or_insert_with(|| NodePresentation::for_node(&next, [0., 0.]));
    appearance.size[1] = appearance.size[1].max(minimum_height);
    *data.nodes.iter_mut().find(|n| n.id == node).unwrap() = next;
    Ok(())
}
pub fn configure_node(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    property: NodeProperty,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    configure_nodes(definition, &[(graph, node, property)], specs)
}
pub fn configure_nodes(
    definition: &mut BlueprintDefinition,
    nodes: &[(GraphId, NodeId, NodeProperty)],
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let mut candidate = definition.clone();
    for (graph, node, property) in nodes {
        configure_node_in_candidate(&mut candidate, *graph, *node, property.clone(), specs)?;
    }
    candidate
        .validate(Default::default())
        .map_err(|e| failure(e.to_string()))?;
    *definition = candidate;
    Ok(())
}
pub fn apply_typed_node_property(
    document: cell_id::CellId,
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    name: &str,
    value: &SemanticValue,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    use crate::inspector_schema::{Field, InspectorContext, choices};
    let current = definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == node))
        .ok_or_else(|| failure("node missing"))?;
    if matches!(
        name,
        "blueprint.library_input" | "blueprint.library_parameter" | "blueprint.library_context"
    ) {
        let mut property = current.property.clone();
        if name == "blueprint.library_context" {
            crate::function_library::apply_context(definition, &mut property, value)?;
        } else {
            crate::function_library::apply_override(definition, &mut property, name, value)?;
        }
        definition
            .graphs
            .iter_mut()
            .find(|value| value.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|value| value.id == node)
            .unwrap()
            .property = property;
        return Ok(());
    }
    let editor = BlueprintEditor::from_graph_data(&GraphData {
        presentation: Default::default(),
        nodes: vec![current.clone()],
        connections: Vec::new(),
    })
    .map_err(|e| failure(e.to_string()))?;
    let field = match name {
        "blueprint.symbol" => Field::Symbol,
        "blueprint.receiver_event" => Field::ReceiverEvent,
        "blueprint.host_signature" => Field::HostOperation,
        "blueprint.conversion_type" => Field::ConversionType,
        "blueprint.comparison" => Field::Comparison,
        "blueprint.collection_type" => Field::CollectionType,
        "blueprint.collection_field" => Field::CollectionField,
        "blueprint.collection_variant" => Field::CollectionVariant,
        "blueprint.collection_body" => Field::CollectionBody,
        "blueprint.collection_count" => Field::CollectionCount,
        _ => return Err(failure("unsupported typed node property")),
    };
    let ctx = InspectorContext {
        document,
        graph: GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        definition: std::sync::Arc::new(definition.clone()),
        host_specs: specs.to_vec(),
        library_bindings: None,
    };
    if field != Field::CollectionCount
        && !choices(&editor.nodes[0], field, &ctx)
            .iter()
            .any(|c| &c.value == value)
    {
        return Err(failure(
            "typed selection is stale, unavailable or belongs to another owner",
        ));
    }
    let last = || -> Result<&str, ProjectCommandError> {
        let SemanticValue::Reference(reference) = value else {
            return Err(failure("typed reference required"));
        };
        let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
            return Err(failure("author document path required"));
        };
        path.as_str()
            .rsplit('/')
            .next()
            .ok_or_else(|| failure("invalid symbol path"))
    };
    if let NodeProperty::Collection(original) = &current.property {
        let mut p = original.clone();
        match field {
            Field::CollectionType => {
                p.ty = if matches!(value, SemanticValue::Null) {
                    None
                } else {
                    Some(crate::public_interface::parse_pin_type_semantic(value)?)
                };
                p.field = None;
                p.variant = None;
                p.body = None;
            }
            Field::CollectionField => {
                p.field = if matches!(value, SemanticValue::Null) {
                    None
                } else {
                    Some(last()?.parse().map_err(|_| failure("invalid field"))?)
                }
            }
            Field::CollectionVariant => {
                p.variant = if matches!(value, SemanticValue::Null) {
                    None
                } else {
                    Some(last()?.parse().map_err(|_| failure("invalid variant"))?)
                }
            }
            Field::CollectionBody => {
                p.body = if matches!(value, SemanticValue::Null) {
                    None
                } else {
                    Some(last()?.parse().map_err(|_| failure("invalid body"))?)
                }
            }
            Field::CollectionCount => {
                let SemanticValue::Integer(count) = value else {
                    return Err(failure("integer count required"));
                };
                if current.template != NodeTemplate::ArrayMake || !(0..=256).contains(count) {
                    return Err(failure("array count out of range"));
                }
                p.count = *count as u32;
            }
            _ => return Err(failure("unsupported collection property")),
        }
        return configure_node(definition, graph, node, NodeProperty::Collection(p), specs);
    }
    let property = if matches!(value, SemanticValue::Null) {
        match current.property {
            NodeProperty::PublicInterface(ref p) => {
                let mut p = p.clone();
                if field == Field::ReceiverEvent {
                    p.event = None;
                } else {
                    p.import = None;
                    p.event = None;
                }
                NodeProperty::PublicInterface(p)
            }
            NodeProperty::Variable(_) => NodeProperty::Variable(None),
            NodeProperty::Local(_) => NodeProperty::Local(None),
            NodeProperty::Event(_) => NodeProperty::Event(None),
            NodeProperty::Parameter(_) => NodeProperty::Parameter(None),
            NodeProperty::Binding(_) => NodeProperty::Binding(None),
            NodeProperty::Export(_) => NodeProperty::Export(None),
            NodeProperty::HostCall(_) => NodeProperty::HostCall(HostCallProperty::default()),
            _ => return Err(failure("this property cannot be cleared")),
        }
    } else {
        match (&current.property, field) {
            (NodeProperty::PublicInterface(p), Field::Symbol | Field::ReceiverEvent) => {
                let mut p = p.clone();
                if field == Field::ReceiverEvent {
                    p.event = Some(
                        last()?
                            .parse()
                            .map_err(|_| failure("invalid receiver event"))?,
                    );
                } else {
                    p.import = Some(
                        last()?
                            .parse()
                            .map_err(|_| failure("invalid import identity"))?,
                    );
                    p.event = None;
                }
                NodeProperty::PublicInterface(p)
            }
            (NodeProperty::Local(_), Field::Symbol) => NodeProperty::Local(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid local identity"))?,
            )),
            (NodeProperty::Variable(_), Field::Symbol) => NodeProperty::Variable(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid variable identity"))?,
            )),
            (NodeProperty::Event(_), Field::Symbol) => NodeProperty::Event(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid event identity"))?,
            )),
            (NodeProperty::Parameter(_), Field::Symbol) => NodeProperty::Parameter(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid parameter identity"))?,
            )),
            (NodeProperty::Binding(_), Field::Symbol) => NodeProperty::Binding(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid binding identity"))?,
            )),
            (NodeProperty::Export(_), Field::Symbol) => NodeProperty::Export(Some(
                last()?
                    .parse()
                    .map_err(|_| failure("invalid interface identity"))?,
            )),
            (_, Field::HostOperation) => {
                let SemanticValue::Object(object) = value else {
                    return Err(failure("host signature object required"));
                };
                let op = object
                    .get(&"blueprint.host_operation".parse().unwrap())
                    .and_then(|v| {
                        if let SemanticValue::Text(v) = v {
                            v.parse().ok()
                        } else {
                            None
                        }
                    })
                    .ok_or_else(|| failure("typed host operation required"))?;
                let version = object
                    .get(&"blueprint.host_version".parse().unwrap())
                    .and_then(|v| {
                        if let SemanticValue::Integer(v) = v {
                            u32::try_from(*v).ok()
                        } else {
                            None
                        }
                    })
                    .ok_or_else(|| failure("host signature version required"))?;
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(op),
                    version,
                })
            }
            (_, Field::ConversionType) => {
                let SemanticValue::Text(ty) = value else {
                    return Err(failure("conversion type required"));
                };
                NodeProperty::Type(crate::behavior::parse_data_type(ty)?)
            }
            (_, Field::Comparison) => {
                let SemanticValue::Text(mode) = value else {
                    return Err(failure("comparison mode required"));
                };
                NodeProperty::Comparison(
                    serde_json::from_value(serde_json::Value::String(mode.clone()))
                        .map_err(|_| failure("invalid comparison"))?,
                )
            }
            _ => return Err(failure("wrong property for template")),
        }
    };
    if current.template.has_dynamic_signature() {
        configure_node(definition, graph, node, property, specs)
    } else {
        let mut candidate = definition.clone();
        candidate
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
        candidate
            .validate(Default::default())
            .map_err(|e| failure(e.to_string()))?;
        *definition = candidate;
        Ok(())
    }
}
