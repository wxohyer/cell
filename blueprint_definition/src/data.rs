use crate::*;
use cell_id::NamespacedIdGenerator;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeData {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub title: String,
    pub position: [f32; 2],
    pub size: [f32; 2],
    pub enabled: bool,
    pub property: NodeProperty,
    pub format_text_arguments: usize,
    pub pins: Vec<BlueprintPinId>,
}
impl NodeData {
    pub fn new(id: NodeId, template: NodeTemplate, position: [f32; 2]) -> Self {
        let ids = NamespacedIdGenerator::new(*id.as_raw());
        Self {
            id,
            template,
            title: template.title().into(),
            position,
            size: template.default_size_array(),
            enabled: true,
            property: NodeProperty::for_template(template),
            format_text_arguments: 1,
            pins: (0..Self::pin_count_for(template, 1))
                .map(|index| {
                    ids.derive(format!("pin/{}", node_pin(template, 1, index).unwrap().id))
                })
                .collect(),
        }
    }
    fn pin_count_for(template: NodeTemplate, arguments: usize) -> usize {
        if template == NodeTemplate::FormatText {
            arguments.min(8) + 2
        } else {
            template.pins().len()
        }
    }
    pub fn pin_count(&self) -> usize {
        Self::pin_count_for(self.template, self.format_text_arguments)
    }
    pub fn pin(&self, index: usize) -> Option<&'static PinDefinition> {
        node_pin(self.template, self.format_text_arguments, index)
    }
    pub fn pin_index(&self, id: BlueprintPinId) -> Option<usize> {
        self.pins.iter().position(|candidate| *candidate == id)
    }
    pub fn validate(&self) -> Result<(), DefinitionError> {
        for value in self.position.into_iter().chain(self.size) {
            if !value.is_finite() || value.abs() > 10_000_000. {
                return Err(DefinitionError::InvalidNode(self.id));
            }
        }
        if self.size.iter().any(|size| *size <= 0.)
            || (self.template == NodeTemplate::FormatText
                && !(1..=8).contains(&self.format_text_arguments))
            || (self.template != NodeTemplate::FormatText && self.format_text_arguments != 1)
            || self.pins.len() != self.pin_count()
            || self.pins.iter().collect::<BTreeSet<_>>().len() != self.pins.len()
            || std::mem::discriminant(&self.property)
                != std::mem::discriminant(&NodeProperty::for_template(self.template))
        {
            return Err(DefinitionError::InvalidNode(self.id));
        }
        let finite = match &self.property {
            NodeProperty::Float(value) => value.is_finite(),
            NodeProperty::Duration(value) => std::time::Duration::try_from_secs_f64(*value).is_ok(),
            NodeProperty::PrintString(value) => {
                std::time::Duration::try_from_secs_f64(value.duration).is_ok()
            }
            NodeProperty::Color(values) => values.iter().all(|value| value.is_finite()),
            NodeProperty::Vector(values) => values.iter().all(|value| value.is_finite()),
            _ => true,
        };
        if !finite {
            return Err(DefinitionError::InvalidNode(self.id));
        }
        Ok(())
    }
    fn text_bytes(&self) -> usize {
        self.title.len().saturating_add(match &self.property {
            NodeProperty::Text(value) | NodeProperty::Object(value) => value.len(),
            NodeProperty::PrintString(value) => value.text.len().saturating_add(value.key.len()),
            _ => 0,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ConnectionData {
    pub from_node: NodeId,
    pub from_pin: BlueprintPinId,
    pub to_node: NodeId,
    pub to_pin: BlueprintPinId,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GraphData {
    pub nodes: Vec<NodeData>,
    pub connections: Vec<ConnectionData>,
}

#[derive(Clone, Copy, Debug)]
pub struct DefinitionLimits {
    pub graphs: usize,
    pub nodes: usize,
    pub connections: usize,
    pub text_bytes: usize,
}
impl Default for DefinitionLimits {
    fn default() -> Self {
        Self {
            graphs: 64,
            nodes: 4096,
            connections: 16384,
            text_bytes: 16 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DefinitionError {
    Budget,
    DuplicateIdentity,
    InvalidNode(NodeId),
    InvalidConnection,
}
impl std::fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Blueprint definition {self:?}")
    }
}
impl std::error::Error for DefinitionError {}

impl GraphData {
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        if self.nodes.len() > limits.nodes || self.connections.len() > limits.connections {
            return Err(DefinitionError::Budget);
        }
        let mut nodes = BTreeMap::new();
        let mut pins = BTreeSet::new();
        let mut bytes = 0usize;
        for node in &self.nodes {
            node.validate()?;
            bytes = bytes.saturating_add(node.text_bytes());
            if bytes > limits.text_bytes {
                return Err(DefinitionError::Budget);
            }
            if nodes.insert(node.id, node).is_some() || node.pins.iter().any(|id| !pins.insert(*id))
            {
                return Err(DefinitionError::DuplicateIdentity);
            }
        }
        let mut targets = BTreeSet::new();
        for edge in &self.connections {
            let from = nodes
                .get(&edge.from_node)
                .ok_or(DefinitionError::InvalidConnection)?;
            let to = nodes
                .get(&edge.to_node)
                .ok_or(DefinitionError::InvalidConnection)?;
            let source = from
                .pin_index(edge.from_pin)
                .and_then(|index| from.pin(index))
                .ok_or(DefinitionError::InvalidConnection)?;
            let target = to
                .pin_index(edge.to_pin)
                .and_then(|index| to.pin(index))
                .ok_or(DefinitionError::InvalidConnection)?;
            if edge.from_node == edge.to_node
                || source.direction != PinDirection::Output
                || target.direction != PinDirection::Input
                || !target.data_type.accepts(source.data_type)
                || !targets.insert((edge.to_node, edge.to_pin))
            {
                return Err(DefinitionError::InvalidConnection);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphDefinition {
    pub id: GraphId,
    pub name: String,
    pub data: GraphData,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlueprintDefinition {
    pub id: DefinitionId,
    pub graphs: Vec<GraphDefinition>,
}
impl BlueprintDefinition {
    pub fn graph(&self, id: GraphId) -> Option<&GraphData> {
        self.graphs
            .iter()
            .find(|graph| graph.id == id)
            .map(|graph| &graph.data)
    }
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        if self.graphs.len() > limits.graphs {
            return Err(DefinitionError::Budget);
        }
        let mut graphs = BTreeSet::new();
        let mut nodes = BTreeSet::new();
        let mut pins = BTreeSet::new();
        let mut node_count = 0usize;
        let mut edge_count = 0usize;
        let mut bytes = 0usize;
        for graph in &self.graphs {
            graph.data.validate(limits)?;
            if !graphs.insert(graph.id) {
                return Err(DefinitionError::DuplicateIdentity);
            }
            node_count = node_count.saturating_add(graph.data.nodes.len());
            edge_count = edge_count.saturating_add(graph.data.connections.len());
            bytes = bytes.saturating_add(graph.name.len());
            for node in &graph.data.nodes {
                bytes = bytes.saturating_add(node.text_bytes());
                if !nodes.insert(node.id) || node.pins.iter().any(|id| !pins.insert(*id)) {
                    return Err(DefinitionError::DuplicateIdentity);
                }
            }
            if node_count > limits.nodes
                || edge_count > limits.connections
                || bytes > limits.text_bytes
            {
                return Err(DefinitionError::Budget);
            }
        }
        Ok(())
    }
}

/// Author configuration only: the host retains its resource and local target types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BehaviorSlot<ResourceRef, LocalTarget> {
    pub resources: BTreeMap<BindingId, ResourceRef>,
    pub targets: BTreeMap<BindingId, LocalTarget>,
}
impl<R, L> Default for BehaviorSlot<R, L> {
    fn default() -> Self {
        Self {
            resources: BTreeMap::new(),
            targets: BTreeMap::new(),
        }
    }
}
