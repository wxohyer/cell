//! Immutable author fragments. The clipboard is a snapshot, never a source-document handle.

use std::collections::{BTreeMap, BTreeSet};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use math::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    BlueprintEditor, BlueprintNode, BlueprintPinId, CanvasView, NodeId, NodeProperty, NodeTemplate,
};

const FRAGMENT_DOMAIN: &str = "cell.blueprint";
const FRAGMENT_SCHEMA_VERSION: u32 = 1;
const MAX_FRAGMENT_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_FRAGMENT_NODES: usize = 4096;
const MAX_FRAGMENT_CONNECTIONS: usize = 16384;
const MAX_COORDINATE: f64 = 1e7;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlueprintFragment {
    domain: String,
    schema_version: u32,
    nodes: Vec<FragmentNode>,
    connections: Vec<FragmentConnection>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentNode {
    id: NodeId,
    template: NodeTemplate,
    title: String,
    position: [f32; 2],
    size: [f32; 2],
    enabled: bool,
    property: NodeProperty,
    format_text_arguments: usize,
    pins: Vec<BlueprintPinId>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentConnection {
    from_node: NodeId,
    from_pin: BlueprintPinId,
    to_node: NodeId,
    to_pin: BlueprintPinId,
}

/// Extract selected author nodes and their internal connections without changing the document.
/// The result can be pasted after the source nodes or the source document have changed.
pub fn copy_blueprint_fragment(
    document: &BlueprintEditor,
    nodes: &[NodeId],
) -> Result<String, ProjectCommandError> {
    if nodes.is_empty() || nodes.len() > MAX_FRAGMENT_NODES {
        return Err(invalid("Blueprint fragment must contain 1..=4096 nodes"));
    }
    crate::project_adapter::validate_identities(document)?;
    let mut selected = BTreeSet::new();
    let mut stored = Vec::new();
    let mut string_bytes = 0usize;
    for id in nodes {
        if !selected.insert(*id) {
            continue;
        }
        let node = document
            .node(*id)
            .ok_or_else(|| invalid("Blueprint selection contains a missing node"))?;
        validate_node(node)?;
        let property_bytes = match &node.property {
            NodeProperty::Text(text) | NodeProperty::Object(text) => text.len(),
            NodeProperty::PrintString(settings) => {
                settings.text.len().saturating_add(settings.key.len())
            }
            _ => 0,
        };
        string_bytes = string_bytes
            .saturating_add(node.title.len())
            .saturating_add(property_bytes);
        if string_bytes > MAX_FRAGMENT_BYTES {
            return Err(invalid("Blueprint fragment exceeds 1 MiB"));
        }
        stored.push(FragmentNode {
            id: node.id,
            template: node.template,
            title: node.title.clone(),
            position: [node.position.x, node.position.y],
            size: [node.size.x, node.size.y],
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pins: node.pin_ids.clone(),
        });
    }
    let mut connections = Vec::new();
    for edge in &document.connections {
        if !selected.contains(&edge.from_node) || !selected.contains(&edge.to_node) {
            continue;
        }
        if connections.len() >= MAX_FRAGMENT_CONNECTIONS {
            return Err(invalid("Blueprint fragment exceeds its connection budget"));
        }
        connections.push(FragmentConnection {
            from_node: edge.from_node,
            from_pin: document
                .node(edge.from_node)
                .and_then(|node| node.pin_id(edge.from_pin))
                .ok_or_else(|| invalid("Blueprint fragment has a missing source pin"))?,
            to_node: edge.to_node,
            to_pin: document
                .node(edge.to_node)
                .and_then(|node| node.pin_id(edge.to_pin))
                .ok_or_else(|| invalid("Blueprint fragment has a missing target pin"))?,
        });
    }
    let fragment = BlueprintFragment {
        domain: FRAGMENT_DOMAIN.into(),
        schema_version: FRAGMENT_SCHEMA_VERSION,
        nodes: stored,
        connections,
    };
    // A bounded writer avoids allocating an arbitrarily large encoded clipboard string.
    let mut output = BoundedBytes(Vec::new());
    serde_json::to_writer(&mut output, &fragment).map_err(|error| invalid(error.to_string()))?;
    let payload = String::from_utf8(output.0).map_err(|error| invalid(error.to_string()))?;
    // The same decoder validates extracted and external fragments, including topology.
    decode_fragment(&payload)?;
    Ok(payload)
}

struct BoundedBytes(Vec<u8>);

impl std::io::Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_FRAGMENT_BYTES {
            return Err(std::io::Error::other("Blueprint fragment exceeds 1 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn validate_coordinate(value: f64) -> Result<(), ProjectCommandError> {
    if !value.is_finite() || value.abs() > MAX_COORDINATE {
        return Err(invalid(
            "Blueprint coordinates must be finite and within +/-10000000",
        ));
    }
    Ok(())
}

fn validate_node(node: &BlueprintNode) -> Result<(), ProjectCommandError> {
    validate_coordinate(f64::from(node.position.x))?;
    validate_coordinate(f64::from(node.position.y))?;
    for size in [node.size.x, node.size.y] {
        validate_coordinate(f64::from(size))?;
        if size <= 0. {
            return Err(invalid("Blueprint node dimensions must be positive"));
        }
    }
    if (node.template == NodeTemplate::FormatText && !(1..=8).contains(&node.format_text_arguments))
        || (node.template != NodeTemplate::FormatText && node.format_text_arguments != 1)
    {
        return Err(invalid(
            "Blueprint fragment has an invalid dynamic pin count",
        ));
    }
    let default = BlueprintNode::new(node.id, node.template, Vec2::ZERO);
    if std::mem::discriminant(&default.property) != std::mem::discriminant(&node.property) {
        return Err(invalid(
            "Blueprint fragment property does not match its template",
        ));
    }
    let finite = match &node.property {
        NodeProperty::Float(value) => value.is_finite(),
        NodeProperty::Duration(value) => blueprint::execution::checked_duration(*value).is_ok(),
        NodeProperty::PrintString(settings) => {
            blueprint::execution::checked_duration(settings.duration).is_ok()
        }
        NodeProperty::Color(value) => value.iter().all(|component| component.is_finite()),
        NodeProperty::Vector(value) => value.iter().all(|component| component.is_finite()),
        _ => true,
    };
    if !finite {
        return Err(invalid(
            "Blueprint fragment contains an invalid numeric property",
        ));
    }
    Ok(())
}

fn decode_fragment(payload: &str) -> Result<BlueprintEditor, ProjectCommandError> {
    if payload.len() > MAX_FRAGMENT_BYTES {
        return Err(invalid("Blueprint fragment exceeds 1 MiB"));
    }
    let fragment: BlueprintFragment =
        serde_json::from_str(payload).map_err(|error| invalid(error.to_string()))?;
    if fragment.domain != FRAGMENT_DOMAIN || fragment.schema_version != FRAGMENT_SCHEMA_VERSION {
        return Err(invalid("Unsupported Blueprint fragment domain or schema"));
    }
    if fragment.nodes.is_empty()
        || fragment.nodes.len() > MAX_FRAGMENT_NODES
        || fragment.connections.len() > MAX_FRAGMENT_CONNECTIONS
    {
        return Err(invalid(
            "Blueprint fragment exceeds its node or connection budget",
        ));
    }
    let mut nodes = Vec::with_capacity(fragment.nodes.len());
    for stored in fragment.nodes {
        let node = BlueprintNode {
            id: stored.id,
            template: stored.template,
            title: stored.title,
            position: Vec2::new(stored.position[0], stored.position[1]),
            size: Vec2::new(stored.size[0], stored.size[1]),
            enabled: stored.enabled,
            property: stored.property,
            format_text_arguments: stored.format_text_arguments,
            pin_ids: stored.pins,
        };
        validate_node(&node)?;
        nodes.push(node);
    }
    let mut graph = BlueprintEditor::from_document_parts(CanvasView::default(), nodes, Vec::new());
    crate::project_adapter::validate_identities(&graph)?;
    let mut targets = BTreeSet::new();
    for edge in fragment.connections {
        // connect() replaces existing input edges; a fragment must instead reject ambiguity.
        if !targets.insert((edge.to_node, edge.to_pin)) {
            return Err(invalid(
                "Blueprint fragment contains duplicate input connections",
            ));
        }
        let from = graph
            .node(edge.from_node)
            .and_then(|node| node.pin_index(edge.from_pin))
            .ok_or_else(|| invalid("Blueprint fragment source pin is missing or external"))?;
        let to = graph
            .node(edge.to_node)
            .and_then(|node| node.pin_index(edge.to_pin))
            .ok_or_else(|| invalid("Blueprint fragment target pin is missing or external"))?;
        graph
            .connect(edge.from_node, from, edge.to_node, to)
            .map_err(|error| {
                invalid(format!("Invalid Blueprint fragment connection: {error:?}"))
            })?;
    }
    Ok(graph)
}

pub(crate) fn paste_blueprint_fragment(
    document: &mut BlueprintEditor,
    payload: &str,
    offset_x: f64,
    offset_y: f64,
) -> Result<Vec<NodeId>, ProjectCommandError> {
    validate_coordinate(offset_x)?;
    validate_coordinate(offset_y)?;
    let mut graph = decode_fragment(payload)?;
    if document.nodes.len().saturating_add(graph.nodes.len()) > MAX_FRAGMENT_NODES
        || document
            .connections
            .len()
            .saturating_add(graph.connections.len())
            > MAX_FRAGMENT_CONNECTIONS
    {
        return Err(invalid(
            "Pasted Blueprint exceeds the document node or connection budget",
        ));
    }
    let mut used_nodes = document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<BTreeSet<_>>();
    let mut used_pins = document
        .nodes
        .iter()
        .flat_map(|node| node.pin_ids.iter().copied())
        .collect::<BTreeSet<_>>();
    used_nodes.extend(graph.nodes.iter().map(|node| node.id));
    used_pins.extend(
        graph
            .nodes
            .iter()
            .flat_map(|node| node.pin_ids.iter().copied()),
    );
    let mut mapping = BTreeMap::new();
    let mut inserted = Vec::with_capacity(graph.nodes.len());
    for node in &mut graph.nodes {
        let x = f64::from(node.position.x) + offset_x;
        let y = f64::from(node.position.y) + offset_y;
        validate_coordinate(x)?;
        validate_coordinate(y)?;
        node.position = Vec2::new(x as f32, y as f32);
        let id = fresh_node_id(&mut used_nodes)?;
        mapping.insert(node.id, id);
        node.id = id;
        inserted.push(id);
        for pin in &mut node.pin_ids {
            *pin = fresh_pin_id(&mut used_pins)?;
        }
    }
    for edge in &mut graph.connections {
        edge.from_node = *mapping
            .get(&edge.from_node)
            .ok_or_else(|| invalid("Blueprint fragment source mapping is missing"))?;
        edge.to_node = *mapping
            .get(&edge.to_node)
            .ok_or_else(|| invalid("Blueprint fragment target mapping is missing"))?;
    }
    // All fallible work is confined to this local graph, so invalid payloads never partially paste.
    crate::project_adapter::validate_identities(&graph)?;
    document.nodes.extend(graph.nodes);
    document.connections.extend(graph.connections);
    document.selected_node = inserted.last().copied();
    Ok(inserted)
}

fn fresh_node_id(used: &mut BTreeSet<NodeId>) -> Result<NodeId, ProjectCommandError> {
    for _ in 0..16 {
        let id = SystemIdGenerator.generate();
        if used.insert(id) {
            return Ok(id);
        }
    }
    Err(invalid(
        "Unable to allocate a fresh Blueprint node identity",
    ))
}

fn fresh_pin_id(
    used: &mut BTreeSet<BlueprintPinId>,
) -> Result<BlueprintPinId, ProjectCommandError> {
    for _ in 0..16 {
        let id = SystemIdGenerator.generate();
        if used.insert(id) {
            return Ok(id);
        }
    }
    Err(invalid("Unable to allocate a fresh Blueprint pin identity"))
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlueprintProjectAdapter;

    #[test]
    fn fragment_capacity_and_late_position_failure_leave_destination_unchanged() {
        let adapter = BlueprintProjectAdapter::new();
        let mut source = BlueprintEditor::new();
        let first = source.add_node(NodeTemplate::Float, Vec2::ZERO);
        let payload = copy_blueprint_fragment(&source, &[first]).unwrap();
        let mut destination = BlueprintEditor::new();
        for _ in 0..MAX_FRAGMENT_NODES {
            destination.add_node(NodeTemplate::Float, Vec2::ZERO);
        }
        let before = adapter.encode(&destination).unwrap();
        let selected = destination.selected_node;
        assert!(paste_blueprint_fragment(&mut destination, &payload, 0., 0.).is_err());
        assert_eq!(destination.selected_node, selected);
        assert_eq!(adapter.encode(&destination).unwrap(), before);
        destination.nodes.pop();
        assert!(paste_blueprint_fragment(&mut destination, &payload, 0., 0.).is_ok());
        assert_eq!(destination.nodes.len(), MAX_FRAGMENT_NODES);

        let second = source.add_node(NodeTemplate::Float, Vec2::new(1e7, 0.));
        let payload = copy_blueprint_fragment(&source, &[first, second]).unwrap();
        let mut destination = BlueprintEditor::default();
        let before = adapter.encode(&destination).unwrap();
        let selected = destination.selected_node;
        assert!(paste_blueprint_fragment(&mut destination, &payload, 1., 0.).is_err());
        assert_eq!(destination.selected_node, selected);
        assert_eq!(adapter.encode(&destination).unwrap(), before);
    }

    #[test]
    fn fragment_copy_rejects_missing_empty_and_oversized_content() {
        let mut source = BlueprintEditor::new();
        let id = source.add_node(NodeTemplate::String, Vec2::ZERO);
        assert!(copy_blueprint_fragment(&source, &[]).is_err());
        assert!(copy_blueprint_fragment(&source, &[SystemIdGenerator.generate()]).is_err());
        source.node_mut(id).unwrap().property = NodeProperty::Text("x".repeat(MAX_FRAGMENT_BYTES));
        assert!(copy_blueprint_fragment(&source, &[id]).is_err());
    }

    #[test]
    fn fragment_connection_capacity_is_checked_before_insertion() {
        let mut destination = BlueprintEditor::new();
        let source = destination.add_node(NodeTemplate::String, Vec2::ZERO);
        while destination.connections.len() < MAX_FRAGMENT_CONNECTIONS {
            let target = destination.add_node(NodeTemplate::FormatText, Vec2::ZERO);
            destination.set_format_text_arguments(target, 8);
            for input in 0..=8 {
                if destination.connections.len() == MAX_FRAGMENT_CONNECTIONS {
                    break;
                }
                // The fixture has unique inputs and a valid String output; avoid O(E^2)
                // replacement scans while constructing a maximum-size graph.
                destination.connections.push(crate::BlueprintConnection {
                    from_node: source,
                    from_pin: 0,
                    to_node: target,
                    to_pin: input,
                    data_type: crate::PinType::String,
                });
            }
        }
        let mut fragment_source = BlueprintEditor::new();
        let text = fragment_source.add_node(NodeTemplate::String, Vec2::ZERO);
        let format = fragment_source.add_node(NodeTemplate::FormatText, Vec2::ZERO);
        fragment_source.connect(text, 0, format, 0).unwrap();
        let payload = copy_blueprint_fragment(&fragment_source, &[text, format]).unwrap();
        let before_nodes = destination.nodes.len();
        let selected = destination.selected_node;
        assert!(paste_blueprint_fragment(&mut destination, &payload, 0., 0.).is_err());
        assert_eq!(destination.nodes.len(), before_nodes);
        assert_eq!(destination.connections.len(), MAX_FRAGMENT_CONNECTIONS);
        assert_eq!(destination.selected_node, selected);
    }
}
