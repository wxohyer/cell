use crate::*;
use cell_id::NamespacedIdGenerator;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeData {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub title: String,
    pub enabled: bool,
    pub property: NodeProperty,
    pub format_text_arguments: usize,
    pub pins: Vec<BlueprintPinId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dynamic_pins: Vec<PinDefinition>,
}
impl NodeData {
    pub fn new(id: NodeId, template: NodeTemplate) -> Self {
        let ids = NamespacedIdGenerator::new(*id.as_raw());
        let mut node = Self {
            id,
            template,
            title: template.title().into(),
            enabled: true,
            property: NodeProperty::for_template(template),
            format_text_arguments: 1,
            dynamic_pins: Vec::new(),
            pins: (0..Self::pin_count_for(template, 1))
                .map(|index| {
                    ids.derive(format!("pin/{}", node_pin(template, 1, index).unwrap().id))
                })
                .collect(),
        };
        if template == NodeTemplate::Convert {
            node.dynamic_pins = node_signature(
                &BlueprintDefinition::new(DefinitionId::from_raw(*id.as_raw())),
                GraphId::from_raw(*id.as_raw()),
                &node,
                &[],
            )
            .expect("default conversion signature");
            node.pins = node
                .dynamic_pins
                .iter()
                .map(|p| ids.derive(format!("pin/{}", p.id)))
                .collect();
        }
        node
    }
    fn pin_count_for(template: NodeTemplate, arguments: usize) -> usize {
        if template == NodeTemplate::FormatText {
            arguments.min(8) + 2
        } else {
            template.pins().len()
        }
    }
    pub fn pin_count(&self) -> usize {
        if self.dynamic_pins.is_empty() {
            Self::pin_count_for(self.template, self.format_text_arguments)
        } else {
            self.dynamic_pins.len()
        }
    }
    pub fn pin(&self, index: usize) -> Option<&PinDefinition> {
        if self.dynamic_pins.is_empty() {
            node_pin(self.template, self.format_text_arguments, index)
        } else {
            self.dynamic_pins.get(index)
        }
    }
    pub fn pin_index(&self, id: BlueprintPinId) -> Option<usize> {
        self.pins.iter().position(|candidate| *candidate == id)
    }
    pub fn validate(&self) -> Result<(), DefinitionError> {
        if (self.template == NodeTemplate::FormatText
            && !(1..=8).contains(&self.format_text_arguments))
            || (self.template != NodeTemplate::FormatText && self.format_text_arguments != 1)
            || self.pins.len() != self.pin_count()
            || self.pins.iter().collect::<BTreeSet<_>>().len() != self.pins.len()
            || std::mem::discriminant(&self.property)
                != std::mem::discriminant(&NodeProperty::for_template(self.template))
        {
            return Err(DefinitionError::InvalidNode(self.id));
        }
        let max_dynamic_pins = if self.template == NodeTemplate::LibraryCall
            && matches!(&self.property, NodeProperty::LibraryCall(property)
                if property.error_mode == LibraryErrorMode::CaptureBusiness)
        {
            518
        } else {
            514
        };
        if self.dynamic_pins.len() > max_dynamic_pins
            || (!self.dynamic_pins.is_empty() && !self.template.has_dynamic_signature())
        {
            return Err(DefinitionError::InvalidNode(self.id));
        }
        let mut keys = BTreeSet::new();
        for pin in &self.dynamic_pins {
            if pin.id.is_empty()
                || pin.id.len() > 256
                || pin.label.len() > 1024
                || !keys.insert(pin.id.as_ref())
            {
                return Err(DefinitionError::InvalidNode(self.id));
            }
            if self.template == NodeTemplate::LibraryCall
                && pin.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN
                && (pin.direction != PinDirection::Input
                    || pin.data_type != PinType::Handle
                    || pin.port.is_some())
            {
                return Err(DefinitionError::InvalidNode(self.id));
            }
        }
        let finite = match &self.property {
            NodeProperty::Float(value) => value.is_finite(),
            NodeProperty::Duration(value) => std::time::Duration::try_from_secs_f64(*value).is_ok(),
            NodeProperty::PrintString(value) => {
                std::time::Duration::try_from_secs_f64(value.duration).is_ok()
            }
            NodeProperty::Color(values) => values.iter().all(|value| value.is_finite()),
            NodeProperty::Vector(values) => values.iter().all(|value| value.is_finite()),
            NodeProperty::Collection(p) => {
                p.count <= 256
                    && p.ty.is_none_or(|ty| {
                        matches!(
                            ty,
                            PinType::NamedType(_)
                                | PinType::ImportedType { .. }
                                | PinType::LibraryType { .. }
                                | PinType::ImportedLibraryType { .. }
                        )
                    })
            }
            NodeProperty::HostCall(call) => {
                call.version > 0
                    && call.operation.is_none_or(|operation| {
                        operation.kind()
                            == match self.template {
                                NodeTemplate::HostQuery => HostOperationKind::Query,
                                NodeTemplate::HostCommand => HostOperationKind::Command,
                                _ => HostOperationKind::Task,
                            }
                    })
                    && self.dynamic_pins.iter().all(|pin| pin.port.is_none())
            }
            NodeProperty::LibraryCall(call) => call.validate_local().is_ok(),
            _ => true,
        };
        if !finite {
            return Err(DefinitionError::InvalidNode(self.id));
        }
        Ok(())
    }
    pub(crate) fn text_bytes(&self) -> usize {
        self.title
            .len()
            .saturating_add(
                self.dynamic_pins
                    .iter()
                    .map(|pin| pin.id.len() + pin.label.len())
                    .sum::<usize>(),
            )
            .saturating_add(match &self.property {
                NodeProperty::Text(value) | NodeProperty::Object(value) => value.len(),
                NodeProperty::PrintString(value) => {
                    value.text.len().saturating_add(value.key.len())
                }
                NodeProperty::LibraryCall(call) => call.text_bytes(),
                _ => 0,
            })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionData {
    pub from_node: NodeId,
    pub from_pin: BlueprintPinId,
    pub to_node: NodeId,
    pub to_pin: BlueprintPinId,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphData {
    pub nodes: Vec<NodeData>,
    pub connections: Vec<ConnectionData>,
    #[serde(default)]
    pub presentation: GraphPresentation,
}

#[derive(Clone, Copy, Debug)]
pub struct DefinitionLimits {
    pub graphs: usize,
    pub nodes: usize,
    pub connections: usize,
    pub text_bytes: usize,
    pub declarations: usize,
    pub ports: usize,
}
impl Default for DefinitionLimits {
    fn default() -> Self {
        Self {
            graphs: 64,
            nodes: 4096,
            connections: 16384,
            text_bytes: 16 * 1024 * 1024,
            declarations: 4096,
            ports: 16384,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DefinitionError {
    Budget,
    DuplicateIdentity,
    InvalidNode(NodeId),
    InvalidConnection,
    InvalidDeclaration(String),
    InvalidValue,
    InvalidBinding,
}
impl std::fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Blueprint definition {self:?}")
    }
}
impl std::error::Error for DefinitionError {}

impl GraphData {
    pub fn push_node(&mut self, node: NodeData, position: [f32; 2]) {
        self.presentation
            .nodes
            .insert(node.id, NodePresentation::for_node(&node, position));
        self.nodes.push(node);
    }
    pub fn node_presentation(&self, node: &NodeData) -> NodePresentation {
        self.presentation
            .nodes
            .get(&node.id)
            .cloned()
            .unwrap_or_else(|| NodePresentation::for_node(node, [0., 0.]))
    }
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        self.validate_connections(limits, |target, source| target.accepts(source))
    }
    pub(crate) fn validate_for_owner(
        &self,
        limits: DefinitionLimits,
        owner: &BlueprintDefinition,
    ) -> Result<(), DefinitionError> {
        self.validate_connections(limits, |target, source| {
            owner.pin_types_compatible(target, source)
        })
    }
    fn validate_connections(
        &self,
        limits: DefinitionLimits,
        compatible: impl Fn(PinType, PinType) -> bool,
    ) -> Result<(), DefinitionError> {
        self.presentation.validate(self, limits)?;
        if self.nodes.len() > limits.nodes || self.connections.len() > limits.connections {
            return Err(DefinitionError::Budget);
        }
        let mut nodes = BTreeMap::new();
        let mut pins = BTreeSet::new();
        let mut bytes = 0usize;
        for node in &self.nodes {
            node.validate()?;
            bytes = bytes.saturating_add(node.text_bytes());
            if bytes > limits.text_bytes
                || pins.len().saturating_add(node.pins.len()) > limits.ports
            {
                return Err(DefinitionError::Budget);
            }
            if nodes.insert(node.id, node).is_some() || node.pins.iter().any(|id| !pins.insert(*id))
            {
                return Err(DefinitionError::DuplicateIdentity);
            }
        }
        let mut data_targets = BTreeSet::new();
        let mut flow_sources = BTreeSet::new();
        let mut edges = BTreeSet::new();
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
                || !compatible(target.data_type, source.data_type)
                || !edges.insert((edge.from_node, edge.from_pin, edge.to_node, edge.to_pin))
                || if source.data_type == PinType::Flow {
                    !flow_sources.insert((edge.from_node, edge.from_pin))
                } else {
                    !data_targets.insert((edge.to_node, edge.to_pin))
                }
            {
                return Err(DefinitionError::InvalidConnection);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphDefinition {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locals: Vec<LocalVariableDeclaration>,
    pub id: GraphId,
    pub name: String,
    pub data: GraphData,
}
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintDefinition {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<TypeDeclaration>,
    pub id: DefinitionId,
    pub graphs: Vec<GraphDefinition>,
    /// Unique event canvas. None is valid only when there are no handlers or retained host entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_event_graph: Option<GraphId>,
    #[serde(default)]
    pub variables: Vec<VariableDeclaration>,
    #[serde(default)]
    pub events: Vec<EventDeclaration>,
    #[serde(default)]
    pub interfaces: Vec<InterfaceDeclaration>,
    #[serde(default)]
    pub handlers: Vec<EventHandlerDeclaration>,
    #[serde(default)]
    pub bindings: Vec<BindingDeclaration>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<InterfaceImport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_imports: Vec<LibraryImport>,
}
impl Clone for BlueprintDefinition {
    fn clone(&self) -> Self {
        crate::work_observation::record_full_clone();
        Self {
            types: self.types.clone(),
            id: self.id,
            graphs: self.graphs.clone(),
            main_event_graph: self.main_event_graph,
            variables: self.variables.clone(),
            events: self.events.clone(),
            interfaces: self.interfaces.clone(),
            handlers: self.handlers.clone(),
            bindings: self.bindings.clone(),
            imports: self.imports.clone(),
            library_imports: self.library_imports.clone(),
        }
    }
}
impl BlueprintDefinition {
    pub fn new(id: DefinitionId) -> Self {
        Self {
            id,
            types: Vec::new(),
            graphs: Vec::new(),
            main_event_graph: None,
            variables: Vec::new(),
            events: Vec::new(),
            interfaces: Vec::new(),
            handlers: Vec::new(),
            bindings: Vec::new(),
            imports: Vec::new(),
            library_imports: Vec::new(),
        }
    }

    pub fn graph(&self, id: GraphId) -> Option<&GraphData> {
        self.graphs
            .iter()
            .find(|graph| graph.id == id)
            .map(|graph| &graph.data)
    }
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        crate::work_observation::record_full_validate();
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
            graph.data.validate_for_owner(limits, self)?;
            if graph.name.trim().is_empty() || graph.name.len() > 1024 {
                return Err(DefinitionError::InvalidDeclaration(
                    "invalid graph name".into(),
                ));
            }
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
                || pins.len() > limits.ports
                || edge_count > limits.connections
                || bytes > limits.text_bytes
            {
                return Err(DefinitionError::Budget);
            }
        }
        if self.main_event_graph.is_none()
            && (!self.handlers.is_empty()
                || self
                    .events
                    .iter()
                    .any(|e| e.host_event.is_some() || e.entry.is_some()))
        {
            return Err(DefinitionError::InvalidDeclaration(
                "event-bearing definitions require a main event graph".into(),
            ));
        }
        if let Some(main) = self.main_event_graph
            && (!graphs.contains(&main)
                || self.handlers.iter().any(|handler| handler.graph != main)
                || self.interfaces.iter().any(|interface| {
                    interface.graph == Some(main)
                        && matches!(
                            interface.kind,
                            InterfaceKind::Function | InterfaceKind::Task | InterfaceKind::Command
                        )
                }))
        {
            return Err(DefinitionError::InvalidDeclaration(
                    "main event graph must exist, own every handler and remain separate from callable graphs".into(),
                ));
        }
        validate_type_table(&self.types, limits)?;
        self.validate_declarations(limits, bytes)?;
        self.validate_imports(limits)?;
        self.validate_library_imports(limits)?;
        self.validate_all_type_references()?;
        for graph in &self.graphs {
            for node in &graph.data.nodes {
                if node.template.has_dynamic_signature()
                    && (node.template != NodeTemplate::BeginPlay || !node.dynamic_pins.is_empty())
                    && !matches!(node.property, NodeProperty::HostCall(_))
                    && node.dynamic_pins != node_signature(self, graph.id, node, &[])?
                {
                    return Err(DefinitionError::InvalidDeclaration(
                        "node signature NeedsRebind".into(),
                    ));
                }
            }
            if graph
                .data
                .nodes
                .iter()
                .any(|node| node.template == NodeTemplate::FunctionEntry)
            {
                let export = self
                    .interfaces
                    .iter()
                    .find(|export| {
                        export.kind == InterfaceKind::Function && export.graph == Some(graph.id)
                    })
                    .ok_or_else(|| {
                        DefinitionError::InvalidDeclaration(
                            "function entry requires its owning function".into(),
                        )
                    })?;
                let entries = graph
                    .data
                    .nodes
                    .iter()
                    .filter(|node| node.template == NodeTemplate::FunctionEntry)
                    .count();
                let returns = graph
                    .data
                    .nodes
                    .iter()
                    .filter(|node| node.template == NodeTemplate::Return)
                    .count();
                if entries != 1
                    || returns != 1
                    || graph.data.nodes.iter().any(|node| {
                        node.template == NodeTemplate::BeginPlay
                            || (matches!(
                                node.template,
                                NodeTemplate::FunctionEntry | NodeTemplate::Return
                            ) && (!node.enabled
                                || node.property != NodeProperty::Export(Some(export.id))))
                            || node.template == NodeTemplate::EventParameter
                    })
                {
                    return Err(DefinitionError::InvalidDeclaration("function graph requires exactly one enabled entry and return; parameters belong to its entry".into()));
                }
            }
        }
        Ok(())
    }
}

/// Author configuration only: the host retains its resource and local target types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(deserialize = "ResourceRef: Deserialize<'de>, LocalTarget: Deserialize<'de>")
)]
pub struct BehaviorSlot<ResourceRef, LocalTarget> {
    #[serde(default, deserialize_with = "deserialize_unique_map")]
    pub initial_values: BTreeMap<VariableId, AuthorValue>,
    #[serde(deserialize_with = "deserialize_unique_map")]
    pub resources: BTreeMap<BindingId, ResourceRef>,
    #[serde(deserialize_with = "deserialize_unique_map")]
    pub targets: BTreeMap<BindingId, LocalTarget>,
}
impl<R, L> Default for BehaviorSlot<R, L> {
    fn default() -> Self {
        Self {
            initial_values: BTreeMap::new(),
            resources: BTreeMap::new(),
            targets: BTreeMap::new(),
        }
    }
}

pub(crate) fn deserialize_unique_map<'de, D, K, V>(
    deserializer: D,
) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
{
    struct Unique<K, V>(std::marker::PhantomData<(K, V)>);
    impl<'de, K: Deserialize<'de> + Ord, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<K, V> {
        type Value = BTreeMap<K, V>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a behavior map without repeated keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut access: A,
        ) -> Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) = access.next_entry()? {
                if values.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate behavior slot key"));
                }
            }
            Ok(values)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}
