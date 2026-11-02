//! One author reducer for library business-error capture and signature changes.
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::SemanticValue;
use std::collections::BTreeMap;

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
pub fn error_mode_name(mode: LibraryErrorMode) -> &'static str {
    match mode {
        LibraryErrorMode::Propagate => "propagate",
        LibraryErrorMode::CaptureBusiness => "capture_business",
    }
}
pub fn parse_error_mode(value: &SemanticValue) -> Result<LibraryErrorMode, ProjectCommandError> {
    match value {
        SemanticValue::Text(value) if value == "propagate" => Ok(LibraryErrorMode::Propagate),
        SemanticValue::Text(value) if value == "capture_business" => {
            Ok(LibraryErrorMode::CaptureBusiness)
        }
        _ => Err(invalid(
            "library error mode must be propagate or capture_business",
        )),
    }
}
pub fn capture_business_eligible(
    spec: &function_library_contract::CallableSpec,
    reference: &function_library_contract::ExactCallableRef,
) -> bool {
    blueprint_definition::library_call_can_capture_business_errors(spec, reference)
}
pub fn error_mode_eligible(definition: &BlueprintDefinition, node: &NodeData) -> bool {
    if node.template != NodeTemplate::LibraryCall {
        return false;
    }
    let NodeProperty::LibraryCall(call) = &node.property else {
        return false;
    };
    definition
        .library_callable(call)
        .is_ok_and(|(_, spec, reference)| capture_business_eligible(spec, reference))
}

pub(crate) fn validate_mode_target(
    definition: &BlueprintDefinition,
    graph: GraphId,
    current: &NodeData,
) -> Result<Vec<PinDefinition>, ProjectCommandError> {
    if !error_mode_eligible(definition, current) {
        return Err(invalid(
            "business error mode requires a declared-error compute Task or sync Number error Function",
        ));
    }
    definition
        .graph(graph)
        .ok_or_else(|| invalid("graph missing"))?;
    let signature = blueprint_definition::node_signature(definition, graph, current, &[])
        .map_err(|error| invalid(error.to_string()))?;
    if signature != current.dynamic_pins || current.pins.len() != signature.len() {
        return Err(invalid("library error mode target has a stale signature"));
    }
    Ok(signature)
}

/// Only the touched node is copied. `assigned_pins` is the exact persistent
/// inventory retained in a prepared delta, never a second allocation on replay.
pub(crate) fn mode_candidate(
    definition: &BlueprintDefinition,
    graph: GraphId,
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    mode: LibraryErrorMode,
    assigned_pins: Option<&[BlueprintPinId]>,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    let graph_data = definition
        .graph(graph)
        .ok_or_else(|| invalid("graph missing"))?;
    mode_candidate_with_connections(
        definition,
        graph,
        current,
        presentation,
        mode,
        assigned_pins,
        &|node, pin| {
            graph_data.connections.iter().any(|edge| {
                (edge.from_node == node && edge.from_pin == pin)
                    || (edge.to_node == node && edge.to_pin == pin)
            })
        },
    )
}

pub(crate) fn mode_candidate_with_connections(
    definition: &BlueprintDefinition,
    graph: GraphId,
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    mode: LibraryErrorMode,
    assigned_pins: Option<&[BlueprintPinId]>,
    has_connection: &dyn Fn(NodeId, BlueprintPinId) -> bool,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    mode_candidate_with_allocator(
        definition,
        graph,
        current,
        presentation,
        mode,
        assigned_pins,
        has_connection,
        &mut |_| Ok(SystemIdGenerator.generate()),
    )
}
pub(crate) fn mode_candidate_with_allocator(
    definition: &BlueprintDefinition,
    graph: GraphId,
    current: &NodeData,
    presentation: Option<&NodePresentation>,
    mode: LibraryErrorMode,
    assigned_pins: Option<&[BlueprintPinId]>,
    has_connection: &dyn Fn(NodeId, BlueprintPinId) -> bool,
    fresh_pin: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
    let old_signature = validate_mode_target(definition, graph, current)?;
    let NodeProperty::LibraryCall(call) = &current.property else {
        unreachable!()
    };
    if call.error_mode == mode {
        if assigned_pins.is_some_and(|pins| pins != current.pins.as_slice()) {
            return Err(invalid(
                "unchanged library error mode cannot replace Pin identity",
            ));
        }
        return Ok((current.clone(), presentation.cloned()));
    }
    let mut next = current.clone();
    let NodeProperty::LibraryCall(call) = &mut next.property else {
        unreachable!()
    };
    call.error_mode = mode;
    let signature = blueprint_definition::node_signature(definition, graph, &next, &[])
        .map_err(|error| invalid(error.to_string()))?;
    if assigned_pins.is_some_and(|pins| pins.len() != signature.len()) {
        return Err(invalid("library error mode Pin inventory differs"));
    }
    let old: BTreeMap<_, _> = old_signature
        .iter()
        .zip(&current.pins)
        .map(|(pin, id)| ((pin.direction, pin.id.clone(), pin.port), *id))
        .collect();
    next.pins = signature
        .iter()
        .enumerate()
        .map(|(index, pin)| {
            let retained = old.get(&(pin.direction, pin.id.clone(), pin.port)).copied();
            match (retained, assigned_pins) {
                (Some(id), Some(pins)) if pins[index] != id => Err(invalid(
                    "library error mode must retain existing Pin identity",
                )),
                (Some(id), _) => Ok(id),
                (None, Some(pins)) => Ok(pins[index]),
                (None, None) => fresh_pin(index),
            }
        })
        .collect::<Result<_, _>>()?;
    if current
        .pins
        .iter()
        .any(|pin| !next.pins.contains(pin) && has_connection(current.id, *pin))
    {
        return Err(invalid(
            "NeedsRebind: disconnect failed/error output wires before disabling business error capture",
        ));
    }
    next.dynamic_pins = signature;
    next.validate()
        .map_err(|error| invalid(error.to_string()))?;
    let rows = next
        .dynamic_pins
        .iter()
        .filter(|pin| pin.direction == PinDirection::Input)
        .count()
        .max(
            next.dynamic_pins
                .iter()
                .filter(|pin| pin.direction == PinDirection::Output)
                .count(),
        );
    let mut appearance = presentation
        .cloned()
        .unwrap_or_else(|| NodePresentation::for_node(current, [0., 0.]));
    appearance.size[1] =
        appearance.size[1].max(next.template.default_size_array()[1].max(70. + rows as f32 * 26.));
    Ok((next, Some(appearance)))
}

/// Exclusive mutable access keeps this candidate installation unobservable.
/// Any global identity/port/text/connection failure restores the exact old image.
pub fn set_error_mode(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    mode: LibraryErrorMode,
) -> Result<(), ProjectCommandError> {
    set_error_mode_with_allocator(definition, graph, node, mode, &mut |_| {
        Ok(SystemIdGenerator.generate())
    })
}
pub(crate) fn set_error_mode_with_identity(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    mode: LibraryErrorMode,
    request: &cell_semantics::SemanticActionRequest,
    identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<(), ProjectCommandError> {
    set_error_mode_with_allocator(definition, graph, node, mode, &mut |index| match identity {
        crate::property_pin_birth::PinIdentitySource::Unconfirmed => {
            Ok(SystemIdGenerator.generate())
        }
        _ => identity.fresh_pin(request, index),
    })
}
fn set_error_mode_with_allocator(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    mode: LibraryErrorMode,
    fresh_pin: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let graph_index = definition
        .graphs
        .iter()
        .position(|g| g.id == graph)
        .ok_or_else(|| invalid("graph missing"))?;
    let node_index = definition.graphs[graph_index]
        .data
        .nodes
        .iter()
        .position(|n| n.id == node)
        .ok_or_else(|| invalid("node missing"))?;
    let data = &definition.graphs[graph_index].data;
    let original = &data.nodes[node_index];
    let (next, presentation) = mode_candidate_with_allocator(
        definition,
        graph,
        original,
        data.presentation.nodes.get(&node),
        mode,
        None,
        &|node, pin| {
            data.connections.iter().any(|e| {
                (e.from_node == node && e.from_pin == pin) || (e.to_node == node && e.to_pin == pin)
            })
        },
        fresh_pin,
    )?;
    if &next == original && presentation.as_ref() == data.presentation.nodes.get(&node) {
        return Ok(());
    }
    let data = &mut definition.graphs[graph_index].data;
    let mut group_rows = Vec::new();
    crate::author_signature::cleanup_retired_group_pins(data, node, &next.pins, &mut |id, pins| {
        group_rows.push((id, pins.to_vec()))
    });
    let old = std::mem::replace(&mut data.nodes[node_index], next);
    let previous_presentation = match presentation {
        Some(presentation) => data.presentation.nodes.insert(node, presentation),
        None => data.presentation.nodes.remove(&node),
    };
    if let Err(error) = definition.validate(Default::default()) {
        let data = &mut definition.graphs[graph_index].data;
        data.nodes[node_index] = old;
        for (id, pins) in group_rows {
            data.presentation.group_pins.insert(id, pins);
        }
        match previous_presentation {
            Some(presentation) => {
                data.presentation.nodes.insert(node, presentation);
            }
            None => {
                data.presentation.nodes.remove(&node);
            }
        }
        return Err(invalid(error.to_string()));
    }
    Ok(())
}
