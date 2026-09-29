use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
            Self::None => return None,
        })
    }
    pub fn validate_type(&self, ty: PinType) -> Result<(), DefinitionError> {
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
                    && ty != PinType::Any
                    && !(matches!(self, Self::Binding(_))
                        && matches!(ty, PinType::Handle | PinType::Resource))
            })
        {
            return Err(DefinitionError::InvalidValue);
        }
        Ok(())
    }
    pub fn text_bytes(&self) -> usize {
        match self {
            Self::String(v) | Self::Text(v) | Self::Name(v) => v.len(),
            _ => 0,
        }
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
            .saturating_add(self.imports.len());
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
        let mut names = BTreeSet::new();
        for variable in &self.variables {
            identity!(variable.id);
            variable.default.validate_type(variable.data_type)?;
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
            bytes = bytes.saturating_add(event.name.len());
        }
        let mut bindings = BTreeSet::new();
        for binding in &self.bindings {
            identity!(binding.id);
            bindings.insert(binding.id);
            if binding.name.trim().is_empty() || binding.name.len() > 1024 {
                return Err(DefinitionError::InvalidBinding);
            }
            bytes = bytes.saturating_add(binding.name.len());
        }
        for variable in &self.variables {
            if let AuthorValue::Binding(binding) = variable.default {
                if !bindings.contains(&binding) {
                    return Err(DefinitionError::InvalidBinding);
                }
                let actual = match self.bindings.iter().find(|b| b.id == binding).unwrap().kind {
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
        for handler in &self.handlers {
            identity!(handler.id);
            let graph = self.graph(handler.graph).ok_or_else(|| {
                DefinitionError::InvalidDeclaration("handler graph is missing".into())
            })?;
            if !self.events.iter().any(|event| event.id == handler.event)
                || !graph.nodes.iter().any(|node| {
                    node.id == handler.entry && node.template == NodeTemplate::BeginPlay
                })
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
        let mut exports = BTreeSet::new();
        for export in &self.interfaces {
            if export.name.trim().is_empty()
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
        for graph in &self.graphs {
            bytes = bytes.saturating_add(graph.name.len());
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
        self.definition.validate(limits)?;
        if self
            .slot
            .resources
            .len()
            .saturating_add(self.slot.targets.len())
            .saturating_add(self.slot.initial_values.len())
            > limits.declarations
        {
            return Err(DefinitionError::Budget);
        }
        for id in self.slot.resources.keys() {
            if !self
                .definition
                .bindings
                .iter()
                .any(|binding| binding.id == *id && binding.kind == BindingKind::Resource)
            {
                return Err(DefinitionError::InvalidBinding);
            }
        }
        for id in self.slot.targets.keys() {
            if !self
                .definition
                .bindings
                .iter()
                .any(|binding| binding.id == *id && binding.kind == BindingKind::LocalTarget)
            {
                return Err(DefinitionError::InvalidBinding);
            }
        }
        let mut bytes = self.definition.total_text_bytes();
        for (id, value) in &self.slot.initial_values {
            let variable = self
                .definition
                .variables
                .iter()
                .find(|variable| variable.id == *id)
                .ok_or(DefinitionError::InvalidValue)?;
            value.validate_type(variable.data_type)?;
            if let AuthorValue::Binding(id) = value {
                let binding = self
                    .definition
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
}
