use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum AuthorValue {
    Integer(i64),
    Number(f64),
    Boolean(bool),
    String(String),
    Text(String),
    Name(String),
    Color([f32; 4]),
    Vector([f64; 3]),
    Binding(BindingId),
    None,
    Array {
        ty: PinType,
        items: Vec<AuthorValue>,
    },
    Struct {
        ty: PinType,
        #[serde(deserialize_with = "crate::data::deserialize_unique_map")]
        fields: std::collections::BTreeMap<FieldId, AuthorValue>,
    },
    Enum {
        ty: PinType,
        variant: VariantId,
    },
}
impl AuthorValue {
    pub fn data_type(&self) -> Option<PinType> {
        Some(match self {
            Self::Integer(_) => PinType::Integer,
            Self::Number(_) => PinType::Number,
            Self::Boolean(_) => PinType::Boolean,
            Self::String(_) => PinType::String,
            Self::Text(_) => PinType::Text,
            Self::Name(_) => PinType::Name,
            Self::Color(_) => PinType::Color,
            Self::Vector(_) => PinType::Vector,
            Self::Binding(_) => PinType::Object,
            Self::Array { ty, .. } | Self::Struct { ty, .. } | Self::Enum { ty, .. } => *ty,
            Self::None => return None,
        })
    }
    pub fn validate_type(&self, ty: PinType) -> Result<(), DefinitionError> {
        if ty == PinType::Bytes {
            return Err(DefinitionError::InvalidValue);
        }
        if matches!(
            self,
            Self::Array { .. } | Self::Struct { .. } | Self::Enum { .. }
        ) && (!matches!(
            ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        ) || !matches!(
            self.data_type(),
            Some(
                PinType::NamedType(_)
                    | PinType::ImportedType { .. }
                    | PinType::LibraryType { .. }
                    | PinType::ImportedLibraryType { .. }
            )
        )) {
            return Err(DefinitionError::InvalidValue);
        }

        let valid = match self {
            Self::Number(v) => v.is_finite(),
            Self::Color(v) => v.iter().all(|v| v.is_finite()),
            Self::Vector(v) => v.iter().all(|v| v.is_finite()),
            _ => true,
        };
        if !valid
            || ty == PinType::Flow
            || (matches!(self, Self::None)
                && !matches!(
                    ty,
                    PinType::Object | PinType::Any | PinType::Handle | PinType::Resource
                ))
            || self.data_type().is_some_and(|actual| {
                actual != ty
                    && !(ty == PinType::Any
                        && !matches!(
                            actual,
                            PinType::NamedType(_)
                                | PinType::ImportedType { .. }
                                | PinType::LibraryType { .. }
                                | PinType::ImportedLibraryType { .. }
                        ))
                    && !(matches!(self, Self::Binding(_))
                        && matches!(ty, PinType::Handle | PinType::Resource))
            })
        {
            return Err(DefinitionError::InvalidValue);
        }
        Ok(())
    }
    pub fn text_bytes(&self) -> usize {
        let mut bytes = 0usize;
        let mut work = vec![self];
        while let Some(value) = work.pop() {
            match value {
                Self::String(v) | Self::Text(v) | Self::Name(v) => {
                    bytes = bytes.saturating_add(v.len())
                }
                Self::Array { items, .. } => work.extend(items),
                Self::Struct { fields, .. } => work.extend(fields.values()),
                _ => {}
            }
        }
        bytes
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariableDeclaration {
    pub id: VariableId,
    pub name: String,
    pub data_type: PinType,
    pub default: AuthorValue,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalVariableDeclaration {
    pub id: LocalVariableId,
    pub name: String,
    pub data_type: PinType,
    pub default: AuthorValue,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortDeclaration {
    pub id: PortId,
    pub name: String,
    pub data_type: PinType,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventParameterSpec {
    pub name: String,
    pub data_type: PinType,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventDeclaration {
    /// Host provenance and retained main-canvas entry for safe rebinding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<NodeId>,
    pub id: EventId,
    pub name: String,
    pub parameters: Vec<PortDeclaration>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceKind {
    Property,
    Command,
    Event,
    Function,
    Task,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceDeclaration {
    pub id: ExportId,
    pub name: String,
    pub kind: InterfaceKind,
    #[serde(default)]
    pub purity: FunctionPurity,
    #[serde(default)]
    pub visibility: InterfaceVisibility,
    pub inputs: Vec<PortDeclaration>,
    pub outputs: Vec<PortDeclaration>,
    pub graph: Option<GraphId>,
    pub variable: Option<VariableId>,
    pub event: Option<EventId>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingKind {
    Resource,
    LocalTarget,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindingDeclaration {
    pub id: BindingId,
    pub name: String,
    pub kind: BindingKind,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventHandlerDeclaration {
    pub id: HandlerId,
    pub event: EventId,
    pub graph: GraphId,
    pub entry: NodeId,
    pub target: Option<BindingId>,
    pub host_event: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmbeddedBehavior<R, L> {
    pub definition: BlueprintDefinition,
    pub slot: BehaviorSlot<R, L>,
}

impl BlueprintDefinition {
    fn validate_input_event_entries(&self) -> Result<(), DefinitionError> {
        let invalid = || {
            DefinitionError::InvalidDeclaration(
                "Input Event requires matching Pressed and Released bindings on the main event canvas"
                    .into(),
            )
        };
        let mut entries = BTreeMap::new();
        for graph in &self.graphs {
            for node in &graph.data.nodes {
                if node.template == NodeTemplate::InputEvent {
                    if self.main_event_graph != Some(graph.id) {
                        return Err(invalid());
                    }
                    entries.insert(node.id, (BTreeMap::new(), Vec::new()));
                }
            }
        }
        if entries.is_empty() {
            return Ok(());
        }
        for event in &self.events {
            if let Some((events, _)) = event.entry.and_then(|entry| entries.get_mut(&entry)) {
                events.insert(event.id, event);
                if events.len() > 2 {
                    return Err(invalid());
                }
            }
        }
        for handler in &self.handlers {
            if let Some((events, bindings)) = entries.get_mut(&handler.entry) {
                bindings.push(
                    events
                        .remove(&handler.event)
                        .and_then(|event| BlueprintInputEvent::from_declarations(handler, event)),
                );
                if bindings.len() > 2 {
                    return Err(invalid());
                }
            }
        }
        for (unbound_events, bindings) in entries.into_values() {
            if !unbound_events.is_empty()
                || BlueprintInputEvent::from_entry_bindings(NodeTemplate::InputEvent, bindings)
                    .is_none()
            {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub(crate) fn validate_declarations(
        &self,
        limits: DefinitionLimits,
        mut bytes: usize,
    ) -> Result<(), DefinitionError> {
        let total = self
            .variables
            .len()
            .saturating_add(self.events.len())
            .saturating_add(self.interfaces.len())
            .saturating_add(self.handlers.len())
            .saturating_add(self.bindings.len())
            .saturating_add(self.imports.len())
            .saturating_add(self.library_imports.len())
            .saturating_add(
                self.library_imports
                    .iter()
                    .map(|import| import.library.functions.len())
                    .sum::<usize>(),
            )
            .saturating_add(self.types.len())
            .saturating_add(self.graphs.iter().map(|g| g.locals.len()).sum::<usize>());
        if total > limits.declarations {
            return Err(DefinitionError::Budget);
        }
        let mut identities = BTreeSet::new();
        let mut ports = BTreeSet::new();
        // All declarations within one definition are distinct persistent objects.
        for graph in &self.graphs {
            if !identities.insert(*graph.id.as_raw()) {
                return Err(DefinitionError::DuplicateIdentity);
            }
            for node in &graph.data.nodes {
                if !identities.insert(*node.id.as_raw()) {
                    return Err(DefinitionError::DuplicateIdentity);
                }
                for pin in &node.pins {
                    if !identities.insert(*pin.as_raw()) {
                        return Err(DefinitionError::DuplicateIdentity);
                    }
                }
            }
        }
        if !identities.insert(*self.id.as_raw()) {
            return Err(DefinitionError::DuplicateIdentity);
        }
        macro_rules! identity {
            ($id:expr) => {
                if !identities.insert(*$id.as_raw()) {
                    return Err(DefinitionError::DuplicateIdentity);
                }
            };
        }
        for declaration in &self.types {
            identity!(declaration.id);
            match &declaration.body {
                TypeDeclarationKind::Struct { fields } => {
                    for f in fields {
                        identity!(f.id);
                    }
                }
                TypeDeclarationKind::Enum { variants } => {
                    for v in variants {
                        identity!(v.id);
                    }
                }
                _ => {}
            }
        }
        for graph in &self.graphs {
            let mut names = BTreeSet::new();
            for local in &graph.locals {
                identity!(local.id);
                self.validate_author_value(&local.default, local.data_type, limits)?;
                if matches!(local.default, AuthorValue::Binding(_))
                    || local.name.trim().is_empty()
                    || local.name.len() > 1024
                    || !names.insert(&local.name)
                {
                    return Err(DefinitionError::InvalidDeclaration(
                        "invalid graph-local declaration".into(),
                    ));
                }
                bytes = bytes
                    .saturating_add(local.name.len())
                    .saturating_add(local.default.text_bytes());
            }
        }
        let mut names = BTreeSet::new();
        for variable in &self.variables {
            identity!(variable.id);
            self.validate_author_value(&variable.default, variable.data_type, limits)?;
            if variable.name.trim().is_empty()
                || variable.name.len() > 1024
                || !names.insert(&variable.name)
            {
                return Err(DefinitionError::InvalidDeclaration(
                    "variable name is empty or repeated".into(),
                ));
            }
            bytes = bytes
                .saturating_add(variable.name.len())
                .saturating_add(variable.default.text_bytes());
        }
        let mut check_ports = |values: &[PortDeclaration]| -> Result<(), DefinitionError> {
            if values.len() > 256 {
                return Err(DefinitionError::Budget);
            }
            let mut names = BTreeSet::new();
            for port in values {
                if port.name.trim().is_empty()
                    || port.name.len() > 1024
                    || port.data_type == PinType::Flow
                    || !names.insert(&port.name)
                    || !ports.insert(port.id)
                {
                    return Err(DefinitionError::InvalidDeclaration(
                        "invalid interface/event port".into(),
                    ));
                }
                bytes = bytes.saturating_add(port.name.len());
            }
            Ok(())
        };
        for event in &self.events {
            identity!(event.id);
            check_ports(&event.parameters)?;
        }
        for export in &self.interfaces {
            identity!(export.id);
            check_ports(&export.inputs)?;
            check_ports(&export.outputs)?;
        }
        drop(check_ports);
        if ports.len() > limits.ports {
            return Err(DefinitionError::Budget);
        }
        for port in ports {
            identity!(port);
        }
        for event in &self.events {
            if event.name.trim().is_empty() || event.name.len() > 1024 {
                return Err(DefinitionError::InvalidDeclaration(
                    "empty event name".into(),
                ));
            }
            bytes = bytes
                .saturating_add(event.name.len())
                .saturating_add(event.host_event.as_ref().map_or(0, String::len));
        }
        let mut bindings = BTreeMap::new();
        for binding in &self.bindings {
            identity!(binding.id);
            bindings.insert(binding.id, binding.kind);
            if binding.name.trim().is_empty() || binding.name.len() > 1024 {
                return Err(DefinitionError::InvalidBinding);
            }
            bytes = bytes.saturating_add(binding.name.len());
        }
        for variable in &self.variables {
            if let AuthorValue::Binding(binding) = variable.default {
                let Some(kind) = bindings.get(&binding).copied() else {
                    return Err(DefinitionError::InvalidBinding);
                };
                let actual = match kind {
                    BindingKind::Resource => PinType::Resource,
                    BindingKind::LocalTarget => PinType::Handle,
                };
                if matches!(variable.data_type, PinType::Handle | PinType::Resource)
                    && variable.data_type != actual
                {
                    return Err(DefinitionError::InvalidBinding);
                }
            }
        }
        for import in &self.imports {
            identity!(import.id);
        }
        for import in &self.library_imports {
            identity!(import.id);
        }
        for event in &self.events {
            if event.host_event.as_ref().is_some_and(|host| {
                host.trim().is_empty() || host.len() > 128 || host == "behavior.custom"
            }) {
                return Err(DefinitionError::InvalidDeclaration(
                    "event host provenance is invalid".into(),
                ));
            }
            if let Some(entry) = event.entry
                && !self
                    .main_event_graph
                    .and_then(|graph| self.graph(graph))
                    .is_some_and(|graph| {
                        graph
                            .nodes
                            .iter()
                            .any(|node| node.id == entry && node.template.is_event_entry())
                    })
            {
                return Err(DefinitionError::InvalidDeclaration(
                    "retained event entry must belong to the main event canvas".into(),
                ));
            }
        }
        for handler in &self.handlers {
            identity!(handler.id);
            if self
                .events
                .iter()
                .find(|event| event.id == handler.event)
                .is_some_and(|event| {
                    event
                        .host_event
                        .as_ref()
                        .is_some_and(|host| *host != handler.host_event)
                        || event.entry.is_some_and(|entry| entry != handler.entry)
                })
            {
                return Err(DefinitionError::InvalidDeclaration(
                    "handler differs from retained event contract".into(),
                ));
            }
            let graph = self.graph(handler.graph).ok_or_else(|| {
                DefinitionError::InvalidDeclaration("handler graph is missing".into())
            })?;
            if !self.events.iter().any(|event| event.id == handler.event)
                || !graph
                    .nodes
                    .iter()
                    .any(|node| node.id == handler.entry && node.template.is_event_entry())
                || handler.target.is_some_and(|id| {
                    !self
                        .bindings
                        .iter()
                        .any(|binding| binding.id == id && binding.kind == BindingKind::LocalTarget)
                })
                || handler.host_event.trim().is_empty()
            {
                return Err(DefinitionError::InvalidDeclaration(
                    "invalid event handler references".into(),
                ));
            }
            bytes = bytes.saturating_add(handler.host_event.len());
        }
        self.validate_input_event_entries()?;
        let mut exports = BTreeSet::new();
        for export in &self.interfaces {
            if export.name.trim().is_empty()
                || (export.purity == FunctionPurity::Pure && export.kind != InterfaceKind::Function)
                || export.name.len() > 1024
                || !exports.insert(&export.name)
                || export
                    .graph
                    .is_some_and(|graph| self.graph(graph).is_none())
                || export
                    .variable
                    .is_some_and(|id| !self.variables.iter().any(|v| v.id == id))
                || export
                    .event
                    .is_some_and(|id| !self.events.iter().any(|v| v.id == id))
                || (export.kind == InterfaceKind::Property
                    && (export.graph.is_some() || export.event.is_some()))
                || (export.kind == InterfaceKind::Event
                    && (export.graph.is_some() || export.variable.is_some()))
                || (matches!(
                    export.kind,
                    InterfaceKind::Command | InterfaceKind::Function | InterfaceKind::Task
                ) && (export.variable.is_some() || export.event.is_some()))
            {
                return Err(DefinitionError::InvalidDeclaration(
                    "invalid exported interface".into(),
                ));
            }
            bytes = bytes.saturating_add(export.name.len());
        }
        if bytes > limits.text_bytes {
            return Err(DefinitionError::Budget);
        }
        Ok(())
    }
}
impl BlueprintDefinition {
    pub fn total_text_bytes(&self) -> usize {
        let mut bytes = self
            .imports
            .iter()
            .map(|i| i.name.len().saturating_add(i.signature.text_bytes()))
            .fold(0usize, usize::saturating_add);
        bytes = bytes.saturating_add(
            self.library_imports
                .iter()
                .map(LibraryImport::text_bytes)
                .fold(0usize, usize::saturating_add),
        );
        for declaration in &self.types {
            bytes = bytes.saturating_add(declaration.name.len());
            match &declaration.body {
                TypeDeclarationKind::Struct { fields } => {
                    for f in fields {
                        bytes = bytes.saturating_add(f.name.len());
                    }
                }
                TypeDeclarationKind::Enum { variants } => {
                    for v in variants {
                        bytes = bytes.saturating_add(v.name.len());
                    }
                }
                _ => {}
            }
        }
        for graph in &self.graphs {
            bytes = bytes.saturating_add(graph.name.len());
            for local in &graph.locals {
                bytes = bytes
                    .saturating_add(local.name.len())
                    .saturating_add(local.default.text_bytes());
            }
            for node in &graph.data.nodes {
                bytes = bytes.saturating_add(node.text_bytes());
            }
        }
        for variable in &self.variables {
            bytes = bytes
                .saturating_add(variable.name.len())
                .saturating_add(variable.default.text_bytes());
        }
        for event in &self.events {
            bytes = bytes.saturating_add(event.name.len());
            for port in &event.parameters {
                bytes = bytes.saturating_add(port.name.len());
            }
        }
        for export in &self.interfaces {
            bytes = bytes.saturating_add(export.name.len());
            for port in export.inputs.iter().chain(&export.outputs) {
                bytes = bytes.saturating_add(port.name.len());
            }
        }
        for binding in &self.bindings {
            bytes = bytes.saturating_add(binding.name.len());
        }
        for handler in &self.handlers {
            bytes = bytes.saturating_add(handler.host_event.len());
        }
        bytes
    }
}
impl<R, L> EmbeddedBehavior<R, L> {
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        validate_behavior_slot(&self.definition, &self.slot, limits)
    }
}
/// Shared by pure Definition/Slot bundles and resolved attachments. This validates symbols,
/// not resource authorization or concrete host object capabilities.
pub fn validate_behavior_slot<R, L>(
    definition: &BlueprintDefinition,
    slot: &BehaviorSlot<R, L>,
    limits: DefinitionLimits,
) -> Result<(), DefinitionError> {
    definition.validate(limits)?;
    if slot
        .resources
        .len()
        .saturating_add(slot.targets.len())
        .saturating_add(slot.initial_values.len())
        > limits.declarations
    {
        return Err(DefinitionError::Budget);
    }
    for id in slot.resources.keys() {
        if !definition
            .bindings
            .iter()
            .any(|binding| binding.id == *id && binding.kind == BindingKind::Resource)
        {
            return Err(DefinitionError::InvalidBinding);
        }
    }
    for id in slot.targets.keys() {
        if !definition
            .bindings
            .iter()
            .any(|binding| binding.id == *id && binding.kind == BindingKind::LocalTarget)
        {
            return Err(DefinitionError::InvalidBinding);
        }
    }
    let mut bytes = definition.total_text_bytes();
    for (id, value) in &slot.initial_values {
        let variable = definition
            .variables
            .iter()
            .find(|variable| variable.id == *id)
            .ok_or(DefinitionError::InvalidValue)?;
        definition.validate_author_value(value, variable.data_type, limits)?;
        if let AuthorValue::Binding(id) = value {
            let binding = definition
                .bindings
                .iter()
                .find(|binding| binding.id == *id)
                .ok_or(DefinitionError::InvalidBinding)?;
            let actual = match binding.kind {
                BindingKind::Resource => PinType::Resource,
                BindingKind::LocalTarget => PinType::Handle,
            };
            if matches!(variable.data_type, PinType::Handle | PinType::Resource)
                && variable.data_type != actual
            {
                return Err(DefinitionError::InvalidBinding);
            }
        }
        bytes = bytes.saturating_add(value.text_bytes());
    }
    if bytes > limits.text_bytes {
        return Err(DefinitionError::Budget);
    }
    Ok(())
}
