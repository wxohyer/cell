//! Deterministic local identity mapping. Resource and target mapping remain host-owned.
use crate::*;
use cell_id::{CellId, NamespacedIdGenerator};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct BehaviorIdentityMap {
    pub types: BTreeMap<TypeId, TypeId>,
    pub fields: BTreeMap<FieldId, FieldId>,
    pub variants: BTreeMap<VariantId, VariantId>,
    pub node_graphs: BTreeMap<NodeId, GraphId>,
    pub pin_nodes: BTreeMap<BlueprintPinId, NodeId>,
    pub port_owners: BTreeMap<PortId, PortOwner>,
    pub definitions: BTreeMap<DefinitionId, DefinitionId>,
    pub graphs: BTreeMap<GraphId, GraphId>,
    pub nodes: BTreeMap<NodeId, NodeId>,
    pub pins: BTreeMap<BlueprintPinId, BlueprintPinId>,
    pub variables: BTreeMap<VariableId, VariableId>,
    pub locals: BTreeMap<LocalVariableId, LocalVariableId>,
    pub events: BTreeMap<EventId, EventId>,
    pub exports: BTreeMap<ExportId, ExportId>,
    pub ports: BTreeMap<PortId, PortId>,
    pub bindings: BTreeMap<BindingId, BindingId>,
    pub imports: BTreeMap<ImportId, ImportId>,
    pub library_imports: BTreeMap<LibraryImportId, LibraryImportId>,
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
            locals: map!(
                definition
                    .graphs
                    .iter()
                    .flat_map(|g| g.locals.iter())
                    .map(|v| v.id),
                "local"
            ),
            types: map!(definition.types.iter().map(|t| t.id), "type"),
            fields: map!(
                definition.types.iter().flat_map(|t| match &t.body {
                    TypeDeclarationKind::Struct { fields } =>
                        fields.iter().map(|f| f.id).collect::<Vec<_>>(),
                    _ => vec![],
                }),
                "field"
            ),
            variants: map!(
                definition.types.iter().flat_map(|t| match &t.body {
                    TypeDeclarationKind::Enum { variants } =>
                        variants.iter().map(|v| v.id).collect::<Vec<_>>(),
                    _ => vec![],
                }),
                "variant"
            ),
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
            library_imports: map!(
                definition.library_imports.iter().map(|value| value.id),
                "library_import"
            ),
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
        target.definition.main_event_graph = source
            .definition
            .main_event_graph
            .map(|graph| mapped(&self.graphs, graph))
            .transpose()?;
        for import in &mut target.definition.imports {
            import.id = mapped(&self.imports, import.id)?;
            import.binding = mapped(&self.bindings, import.binding)?;
        }
        for import in &mut target.definition.library_imports {
            import.id = mapped(&self.library_imports, import.id)?;
        }
        for declaration in &mut target.definition.types {
            declaration.id = mapped(&self.types, declaration.id)?;
            match &mut declaration.body {
                TypeDeclarationKind::Array { element, .. } => {
                    *element = self.remap_type(*element)?
                }
                TypeDeclarationKind::Struct { fields } => {
                    for f in fields {
                        f.id = mapped(&self.fields, f.id)?;
                        f.data_type = self.remap_type(f.data_type)?;
                    }
                }
                TypeDeclarationKind::Enum { variants } => {
                    for v in variants {
                        v.id = mapped(&self.variants, v.id)?;
                    }
                }
            }
        }
        for graph in &mut target.definition.graphs {
            graph.id = mapped(&self.graphs, graph.id)?;
            for local in &mut graph.locals {
                local.id = mapped(&self.locals, local.id)?;
                local.data_type = self.remap_type(local.data_type)?;
                self.remap_value(&mut local.default)?;
            }
            for node in &mut graph.data.nodes {
                node.id = mapped(&self.nodes, node.id)?;
                match &mut node.property {
                    NodeProperty::LibraryCall(property) => {
                        if let Some(id) = property.import {
                            property.import = Some(mapped(&self.library_imports, id)?);
                        }
                        if let Some(LibraryContextTarget::Binding { binding }) =
                            &mut property.context_target
                        {
                            *binding = mapped(&self.bindings, *binding)?;
                        }
                        if let Some(LibraryContextTarget::PublicInterface { import }) =
                            &mut property.context_target
                        {
                            *import = mapped(&self.imports, *import)?;
                        }
                        for value in property
                            .input_overrides
                            .values_mut()
                            .chain(property.parameter_overrides.values_mut())
                        {
                            self.remap_value(value)?;
                        }
                    }
                    NodeProperty::PublicInterface(p) => {
                        if let Some(id) = p.import {
                            p.import = Some(mapped(&self.imports, id)?);
                        }
                        if let Some(id) = p.event {
                            p.event = Some(mapped(&self.events, id)?);
                        }
                    }
                    NodeProperty::Type(ty) => *ty = self.remap_type(*ty)?,
                    NodeProperty::Collection(p) => {
                        if let Some(ty) = p.ty {
                            p.ty = Some(self.remap_type(ty)?);
                        }
                        if matches!(p.ty, Some(PinType::NamedType(_))) {
                            if let Some(id) = p.field {
                                p.field = Some(mapped(&self.fields, id)?);
                            }
                            if let Some(id) = p.variant {
                                p.variant = Some(mapped(&self.variants, id)?);
                            }
                        }
                        if let Some(id) = p.body {
                            p.body = Some(mapped(&self.exports, id)?);
                        }
                    }
                    NodeProperty::Local(Some(id)) => *id = mapped(&self.locals, *id)?,
                    NodeProperty::Variable(Some(id)) => *id = mapped(&self.variables, *id)?,
                    NodeProperty::Event(Some(id)) => *id = mapped(&self.events, *id)?,
                    NodeProperty::Parameter(Some(id)) => *id = mapped(&self.ports, *id)?,
                    NodeProperty::Binding(Some(id)) => *id = mapped(&self.bindings, *id)?,
                    NodeProperty::Export(Some(id)) => *id = mapped(&self.exports, *id)?,
                    _ => {}
                }
                for pin in &mut node.dynamic_pins {
                    if !matches!(node.property, NodeProperty::PublicInterface(_))
                        || matches!(
                            pin.data_type,
                            PinType::ImportedType { .. }
                                | PinType::LibraryType { .. }
                                | PinType::ImportedLibraryType { .. }
                        )
                    {
                        pin.data_type = self.remap_type(pin.data_type)?;
                    }
                    if let Some(id) = pin.port.filter(|_| {
                        !matches!(
                            node.property,
                            NodeProperty::PublicInterface(_) | NodeProperty::LibraryCall(_)
                        )
                    }) {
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
            let mut presentation = std::mem::take(&mut graph.data.presentation);
            presentation.nodes = presentation
                .nodes
                .into_iter()
                .map(|(id, value)| Ok((mapped(&self.nodes, id)?, value)))
                .collect::<Result<_, DefinitionError>>()?;
            let mut presentation_ids = std::collections::BTreeMap::new();
            let generator = cell_id::NamespacedIdGenerator::new(*target.definition.id.as_raw());
            for id in presentation
                .comments
                .keys()
                .chain(presentation.groups.keys())
                .chain(presentation.routes.keys())
            {
                presentation_ids.insert(*id, generator.derive(format!("presentation/{id}")));
            }
            for comment in presentation.comments.values_mut() {
                comment.id = presentation_ids[&comment.id];
                for member in &mut comment.members {
                    *member = mapped(&self.nodes, *member)?;
                }
            }
            presentation.comments = presentation
                .comments
                .into_values()
                .map(|c| (c.id, c))
                .collect();
            for group in presentation.groups.values_mut() {
                group.id = presentation_ids[&group.id];
                group.parent = group.parent.map(|id| presentation_ids[&id]);
                for member in &mut group.members {
                    *member = mapped(&self.nodes, *member)?;
                }
            }
            presentation.groups = presentation
                .groups
                .into_values()
                .map(|g| (g.id, g))
                .collect();
            presentation.group_pins = presentation
                .group_pins
                .into_iter()
                .map(|(id, mut pins)| {
                    for pin in &mut pins {
                        pin.node = mapped(&self.nodes, pin.node)?;
                        pin.pin = mapped(&self.pins, pin.pin)?;
                    }
                    Ok((presentation_ids[&id], pins))
                })
                .collect::<Result<_, DefinitionError>>()?;
            for route in presentation.routes.values_mut() {
                route.id = presentation_ids[&route.id];
                route.connection.from_node = mapped(&self.nodes, route.connection.from_node)?;
                route.connection.to_node = mapped(&self.nodes, route.connection.to_node)?;
                route.connection.from_pin = mapped(&self.pins, route.connection.from_pin)?;
                route.connection.to_pin = mapped(&self.pins, route.connection.to_pin)?;
            }
            presentation.routes = presentation
                .routes
                .into_values()
                .map(|r| (r.id, r))
                .collect();
            graph.data.presentation = presentation;
            for edge in &mut graph.data.connections {
                edge.from_node = mapped(&self.nodes, edge.from_node)?;
                edge.to_node = mapped(&self.nodes, edge.to_node)?;
                edge.from_pin = mapped(&self.pins, edge.from_pin)?;
                edge.to_pin = mapped(&self.pins, edge.to_pin)?;
            }
        }
        let remap_value = |value: &mut AuthorValue| self.remap_value(value);
        for variable in &mut target.definition.variables {
            variable.id = mapped(&self.variables, variable.id)?;
            variable.data_type = self.remap_type(variable.data_type)?;
            remap_value(&mut variable.default)?;
        }
        for event in &mut target.definition.events {
            event.entry = event.entry.map(|id| mapped(&self.nodes, id)).transpose()?;
            event.id = mapped(&self.events, event.id)?;
            for port in &mut event.parameters {
                port.id = mapped(&self.ports, port.id)?;
                port.data_type = self.remap_type(port.data_type)?;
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
                port.data_type = self.remap_type(port.data_type)?;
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
            for (id, mapped) in &self.library_imports {
                result.insert(
                    format!("behavior/{old}/library_imports/{id}"),
                    format!("behavior/{new}/library_imports/{mapped}"),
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

impl BehaviorIdentityMap {
    pub fn remap_type(&self, ty: PinType) -> Result<PinType, DefinitionError> {
        Ok(match ty {
            PinType::NamedType(id) => {
                PinType::NamedType(*self.types.get(&id).ok_or(DefinitionError::InvalidValue)?)
            }
            PinType::ImportedType { import, type_id } => PinType::ImportedType {
                import: *self
                    .imports
                    .get(&import)
                    .ok_or(DefinitionError::InvalidValue)?,
                type_id,
            },
            PinType::LibraryType { import, type_id } => PinType::LibraryType {
                import: *self
                    .library_imports
                    .get(&import)
                    .ok_or(DefinitionError::InvalidValue)?,
                type_id,
            },
            PinType::ImportedLibraryType {
                import,
                library,
                type_id,
            } => PinType::ImportedLibraryType {
                import: *self
                    .imports
                    .get(&import)
                    .ok_or(DefinitionError::InvalidValue)?,
                library,
                type_id,
            },
            _ => ty,
        })
    }
    pub fn remap_value(&self, value: &mut AuthorValue) -> Result<(), DefinitionError> {
        let mut work = vec![value];
        while let Some(value) = work.pop() {
            match value {
                AuthorValue::Binding(id) => {
                    *id = *self
                        .bindings
                        .get(id)
                        .ok_or(DefinitionError::InvalidBinding)?
                }
                AuthorValue::Array { ty, items } => {
                    *ty = self.remap_type(*ty)?;
                    work.extend(items.iter_mut());
                }
                AuthorValue::Struct { ty, fields } => {
                    let local = matches!(ty, PinType::NamedType(_));
                    *ty = self.remap_type(*ty)?;
                    if local {
                        let mut mapped = BTreeMap::new();
                        for (id, value) in std::mem::take(fields) {
                            mapped.insert(
                                *self.fields.get(&id).ok_or(DefinitionError::InvalidValue)?,
                                value,
                            );
                        }
                        *fields = mapped;
                    }
                    work.extend(fields.values_mut());
                }
                AuthorValue::Enum { ty, variant } => {
                    let local = matches!(ty, PinType::NamedType(_));
                    *ty = self.remap_type(*ty)?;
                    if local {
                        *variant = *self
                            .variants
                            .get(variant)
                            .ok_or(DefinitionError::InvalidValue)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Declaration IDs are derived by the same role keys as the complete identity map.
/// This does not construct a fake definition/signature just to remap slot values.
pub fn remap_declaration_literal(
    value: &mut AuthorValue,
    namespace: CellId,
) -> Result<(), DefinitionError> {
    let remap_type = |ty| match ty {
        PinType::NamedType(id) => Ok(PinType::NamedType(copied_behavior_identity(
            namespace, "type", id,
        ))),
        PinType::ImportedType { .. } | PinType::ImportedLibraryType { .. } => {
            Err(DefinitionError::InvalidDeclaration(
                "imported literal needs its foreign declaration source map".into(),
            ))
        }
        PinType::LibraryType { import, type_id } => Ok(PinType::LibraryType {
            import: copied_behavior_identity(namespace, "library_import", import),
            type_id,
        }),
        _ => Ok(ty),
    };
    let mut work = vec![value];
    while let Some(value) = work.pop() {
        match value {
            AuthorValue::Binding(id) => *id = copied_behavior_identity(namespace, "binding", *id),
            AuthorValue::Array { ty, items } => {
                *ty = remap_type(*ty)?;
                work.extend(items.iter_mut());
            }
            AuthorValue::Struct { ty, fields } => {
                let local = matches!(ty, PinType::NamedType(_));
                *ty = remap_type(*ty)?;
                if local {
                    let mut mapped = BTreeMap::new();
                    for (id, value) in std::mem::take(fields) {
                        mapped.insert(copied_behavior_identity(namespace, "field", id), value);
                    }
                    *fields = mapped;
                }
                work.extend(fields.values_mut());
            }
            AuthorValue::Enum { ty, variant } => {
                let local = matches!(ty, PinType::NamedType(_));
                *ty = remap_type(*ty)?;
                if local {
                    *variant = copied_behavior_identity(namespace, "variant", *variant);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
