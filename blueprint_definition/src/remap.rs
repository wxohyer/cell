//! Deterministic local identity mapping. Resource and target mapping remain host-owned.
use crate::*;
use cell_id::{CellId, NamespacedIdGenerator};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct BehaviorIdentityMap {
    pub node_graphs: BTreeMap<NodeId, GraphId>,
    pub pin_nodes: BTreeMap<BlueprintPinId, NodeId>,
    pub port_owners: BTreeMap<PortId, PortOwner>,
    pub definitions: BTreeMap<DefinitionId, DefinitionId>,
    pub graphs: BTreeMap<GraphId, GraphId>,
    pub nodes: BTreeMap<NodeId, NodeId>,
    pub pins: BTreeMap<BlueprintPinId, BlueprintPinId>,
    pub variables: BTreeMap<VariableId, VariableId>,
    pub events: BTreeMap<EventId, EventId>,
    pub exports: BTreeMap<ExportId, ExportId>,
    pub ports: BTreeMap<PortId, PortId>,
    pub bindings: BTreeMap<BindingId, BindingId>,
    pub imports: BTreeMap<ImportId, ImportId>,
    pub handlers: BTreeMap<HandlerId, HandlerId>,
}
#[derive(Clone, Copy, Debug)]
pub enum PortOwner {
    Event(EventId),
    Interface(ExportId),
}
impl BehaviorIdentityMap {
    pub fn for_namespace(
        namespace: CellId,
        definition: &BlueprintDefinition,
    ) -> Result<Self, DefinitionError> {
        definition.validate(Default::default())?;
        let ids = NamespacedIdGenerator::new(namespace);
        macro_rules! map {
            ($items:expr,$name:expr) => {
                $items
                    .map(|id| (id, ids.derive(format!("behavior/copy/{}/{id}", $name))))
                    .collect()
            };
        }
        Ok(Self {
            node_graphs: definition
                .graphs
                .iter()
                .flat_map(|graph| graph.data.nodes.iter().map(move |node| (node.id, graph.id)))
                .collect(),
            pin_nodes: definition
                .graphs
                .iter()
                .flat_map(|graph| graph.data.nodes.iter())
                .flat_map(|node| node.pins.iter().map(move |pin| (*pin, node.id)))
                .collect(),
            port_owners: definition
                .events
                .iter()
                .flat_map(|event| {
                    event
                        .parameters
                        .iter()
                        .map(move |port| (port.id, PortOwner::Event(event.id)))
                })
                .chain(definition.interfaces.iter().flat_map(|export| {
                    export
                        .inputs
                        .iter()
                        .chain(&export.outputs)
                        .map(move |port| (port.id, PortOwner::Interface(export.id)))
                }))
                .collect(),
            definitions: map!(std::iter::once(definition.id), "definition"),
            graphs: map!(definition.graphs.iter().map(|graph| graph.id), "graph"),
            nodes: map!(
                definition
                    .graphs
                    .iter()
                    .flat_map(|graph| graph.data.nodes.iter())
                    .map(|node| node.id),
                "node"
            ),
            pins: map!(
                definition
                    .graphs
                    .iter()
                    .flat_map(|graph| graph.data.nodes.iter())
                    .flat_map(|node| node.pins.iter().copied()),
                "pin"
            ),
            variables: map!(
                definition.variables.iter().map(|value| value.id),
                "variable"
            ),
            events: map!(definition.events.iter().map(|value| value.id), "event"),
            exports: map!(definition.interfaces.iter().map(|value| value.id), "export"),
            ports: map!(
                definition
                    .events
                    .iter()
                    .flat_map(|value| value.parameters.iter())
                    .chain(
                        definition
                            .interfaces
                            .iter()
                            .flat_map(|value| value.inputs.iter().chain(&value.outputs))
                    )
                    .map(|value| value.id),
                "port"
            ),
            bindings: map!(definition.bindings.iter().map(|value| value.id), "binding"),
            imports: map!(definition.imports.iter().map(|value| value.id), "import"),
            handlers: map!(definition.handlers.iter().map(|value| value.id), "handler"),
        })
    }
    pub fn apply<R: Clone, L: Clone>(
        &self,
        source: &EmbeddedBehavior<R, L>,
    ) -> Result<EmbeddedBehavior<R, L>, DefinitionError> {
        source.validate(Default::default())?;
        fn mapped<K: Ord + Copy>(map: &BTreeMap<K, K>, id: K) -> Result<K, DefinitionError> {
            map.get(&id).copied().ok_or(DefinitionError::InvalidBinding)
        }
        let mut target = source.clone();
        target.definition.id = mapped(&self.definitions, source.definition.id)?;
        for import in &mut target.definition.imports {
            import.id = mapped(&self.imports, import.id)?;
            import.binding = mapped(&self.bindings, import.binding)?;
        }
        for graph in &mut target.definition.graphs {
            graph.id = mapped(&self.graphs, graph.id)?;
            for node in &mut graph.data.nodes {
                node.id = mapped(&self.nodes, node.id)?;
                match &mut node.property {
                    NodeProperty::PublicInterface(p) => {
                        if let Some(id) = p.import {
                            p.import = Some(mapped(&self.imports, id)?);
                        }
                        if let Some(id) = p.event {
                            p.event = Some(mapped(&self.events, id)?);
                        }
                    }
                    NodeProperty::Variable(Some(id)) => *id = mapped(&self.variables, *id)?,
                    NodeProperty::Event(Some(id)) => *id = mapped(&self.events, *id)?,
                    NodeProperty::Parameter(Some(id)) => *id = mapped(&self.ports, *id)?,
                    NodeProperty::Binding(Some(id)) => *id = mapped(&self.bindings, *id)?,
                    NodeProperty::Export(Some(id)) => *id = mapped(&self.exports, *id)?,
                    _ => {}
                }
                for pin in &mut node.dynamic_pins {
                    if let Some(id) = pin
                        .port
                        .filter(|_| !matches!(node.property, NodeProperty::PublicInterface(_)))
                    {
                        let next = mapped(&self.ports, id)?;
                        if pin.id.as_ref() == id.to_string() {
                            pin.id = next.to_string().into();
                        }
                        pin.port = Some(next);
                    }
                }

                for pin in &mut node.pins {
                    *pin = mapped(&self.pins, *pin)?;
                }
            }
            for edge in &mut graph.data.connections {
                edge.from_node = mapped(&self.nodes, edge.from_node)?;
                edge.to_node = mapped(&self.nodes, edge.to_node)?;
                edge.from_pin = mapped(&self.pins, edge.from_pin)?;
                edge.to_pin = mapped(&self.pins, edge.to_pin)?;
            }
        }
        let remap_value = |value: &mut AuthorValue| -> Result<(), DefinitionError> {
            if let AuthorValue::Binding(id) = value {
                *id = mapped(&self.bindings, *id)?;
            }
            Ok(())
        };
        for variable in &mut target.definition.variables {
            variable.id = mapped(&self.variables, variable.id)?;
            remap_value(&mut variable.default)?;
        }
        for event in &mut target.definition.events {
            event.id = mapped(&self.events, event.id)?;
            for port in &mut event.parameters {
                port.id = mapped(&self.ports, port.id)?;
            }
        }
        for export in &mut target.definition.interfaces {
            export.id = mapped(&self.exports, export.id)?;
            export.graph = export
                .graph
                .map(|id| mapped(&self.graphs, id))
                .transpose()?;
            export.variable = export
                .variable
                .map(|id| mapped(&self.variables, id))
                .transpose()?;
            export.event = export
                .event
                .map(|id| mapped(&self.events, id))
                .transpose()?;
            for port in export.inputs.iter_mut().chain(&mut export.outputs) {
                port.id = mapped(&self.ports, port.id)?;
            }
        }
        for handler in &mut target.definition.handlers {
            handler.id = mapped(&self.handlers, handler.id)?;
            handler.event = mapped(&self.events, handler.event)?;
            handler.graph = mapped(&self.graphs, handler.graph)?;
            handler.entry = mapped(&self.nodes, handler.entry)?;
            handler.target = handler
                .target
                .map(|id| mapped(&self.bindings, id))
                .transpose()?;
        }
        for binding in &mut target.definition.bindings {
            binding.id = mapped(&self.bindings, binding.id)?;
        }
        target.slot.resources = source
            .slot
            .resources
            .iter()
            .map(|(id, value)| Ok((mapped(&self.bindings, *id)?, value.clone())))
            .collect::<Result<_, DefinitionError>>()?;
        target.slot.targets = source
            .slot
            .targets
            .iter()
            .map(|(id, value)| Ok((mapped(&self.bindings, *id)?, value.clone())))
            .collect::<Result<_, DefinitionError>>()?;
        target.slot.initial_values = source
            .slot
            .initial_values
            .iter()
            .map(|(id, value)| {
                let mut value = value.clone();
                remap_value(&mut value)?;
                Ok((mapped(&self.variables, *id)?, value))
            })
            .collect::<Result<_, DefinitionError>>()?;
        target.validate(Default::default())?;
        Ok(target)
    }
    pub fn semantic_paths(&self) -> BTreeMap<String, String> {
        let mut result = BTreeMap::new();
        for (old, new) in &self.definitions {
            result.insert(format!("behavior/{old}"), format!("behavior/{new}"));
            for (graph, mapped) in &self.graphs {
                let source = GraphTarget::Definition {
                    definition: *old,
                    graph: *graph,
                };
                let destination = GraphTarget::Definition {
                    definition: *new,
                    graph: *mapped,
                };
                result.insert(source.graph_path(), destination.graph_path());
                for (node, node_graph) in &self.node_graphs {
                    if node_graph == graph {
                        let mapped_node = self.nodes[node];
                        result.insert(source.node_path(*node), destination.node_path(mapped_node));
                        for (pin, pin_node) in &self.pin_nodes {
                            if pin_node == node {
                                result.insert(
                                    source.pin_path(*node, *pin),
                                    destination.pin_path(mapped_node, self.pins[pin]),
                                );
                            }
                        }
                    }
                }
            }
            for (port, owner) in &self.port_owners {
                let (group, source_id, target_id) = match owner {
                    PortOwner::Event(id) => ("events", id.to_string(), self.events[id].to_string()),
                    PortOwner::Interface(id) => {
                        ("interfaces", id.to_string(), self.exports[id].to_string())
                    }
                };
                result.insert(
                    format!("behavior/{old}/{group}/{source_id}/ports/{port}"),
                    format!(
                        "behavior/{new}/{group}/{target_id}/ports/{}",
                        self.ports[port]
                    ),
                );
            }
            for (id, mapped) in &self.variables {
                result.insert(
                    format!("behavior/{old}/variables/{id}"),
                    format!("behavior/{new}/variables/{mapped}"),
                );
            }
            for (id, mapped) in &self.events {
                result.insert(
                    format!("behavior/{old}/events/{id}"),
                    format!("behavior/{new}/events/{mapped}"),
                );
            }
            for (id, mapped) in &self.exports {
                result.insert(
                    format!("behavior/{old}/interfaces/{id}"),
                    format!("behavior/{new}/interfaces/{mapped}"),
                );
            }
            for (id, mapped) in &self.bindings {
                result.insert(
                    format!("behavior/{old}/bindings/{id}"),
                    format!("behavior/{new}/bindings/{mapped}"),
                );
            }
            for (id, mapped) in &self.imports {
                result.insert(
                    format!("behavior/{old}/imports/{id}"),
                    format!("behavior/{new}/imports/{mapped}"),
                );
            }
            for (id, mapped) in &self.handlers {
                result.insert(
                    format!("behavior/{old}/handlers/{id}"),
                    format!("behavior/{new}/handlers/{mapped}"),
                );
            }
        }
        result
    }
}
