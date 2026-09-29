//! Author signatures derive from typed declarations. Host catalogs are data supplied by the host.
use crate::*;
use std::borrow::Cow;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSignature {
    pub operation: HostOperation,
    pub version: u32,
    pub inputs: Vec<PinDefinition>,
    pub outputs: Vec<PinDefinition>,
}
fn pin(
    id: impl Into<String>,
    label: impl Into<String>,
    ty: PinType,
    direction: PinDirection,
    port: Option<PortId>,
) -> PinDefinition {
    PinDefinition {
        id: Cow::Owned(id.into()),
        label: Cow::Owned(label.into()),
        data_type: ty,
        direction,
        port,
    }
}
fn exec() -> PinDefinition {
    pin("exec", "执行", PinType::Flow, PinDirection::Input, None)
}
fn then(key: &str) -> PinDefinition {
    pin(key, "继续", PinType::Flow, PinDirection::Output, None)
}
fn ports(values: &[PortDeclaration], direction: PinDirection) -> Vec<PinDefinition> {
    values
        .iter()
        .map(|p| {
            pin(
                p.id.to_string(),
                p.name.clone(),
                p.data_type,
                direction,
                Some(p.id),
            )
        })
        .collect()
}
fn missing() -> DefinitionError {
    DefinitionError::InvalidDeclaration(
        "node symbol is missing or belongs to another definition".into(),
    )
}
pub fn variable_type(
    definition: &BlueprintDefinition,
    variable: &VariableDeclaration,
) -> Result<PinType, DefinitionError> {
    if let AuthorValue::Binding(binding) = variable.default {
        let binding = definition
            .bindings
            .iter()
            .find(|b| b.id == binding)
            .ok_or_else(missing)?;
        return Ok(match binding.kind {
            BindingKind::Resource => PinType::Resource,
            BindingKind::LocalTarget => PinType::Handle,
        });
    }
    Ok(variable.data_type)
}
pub fn node_signature(
    definition: &BlueprintDefinition,
    graph: GraphId,
    node: &NodeData,
    host: &[HostSignature],
) -> Result<Vec<PinDefinition>, DefinitionError> {
    let mut result = Vec::new();
    match &node.property {
        NodeProperty::Variable(Some(id)) => {
            let variable = definition
                .variables
                .iter()
                .find(|v| v.id == *id)
                .ok_or_else(missing)?;
            let ty = variable_type(definition, variable)?;
            if node.template == NodeTemplate::SetVariable {
                result.push(exec());
                result.push(pin("value", "值", ty, PinDirection::Input, None));
                result.push(then("then"));
            }
            result.push(pin("out", "值", ty, PinDirection::Output, None));
        }
        NodeProperty::Binding(Some(id)) => {
            let binding = definition
                .bindings
                .iter()
                .find(|b| b.id == *id)
                .ok_or_else(missing)?;
            result.push(pin(
                "out",
                "绑定",
                match binding.kind {
                    BindingKind::Resource => PinType::Resource,
                    BindingKind::LocalTarget => PinType::Handle,
                },
                PinDirection::Output,
                None,
            ));
        }
        NodeProperty::Parameter(Some(id)) => {
            let port = definition
                .handlers
                .iter()
                .filter(|h| h.graph == graph)
                .flat_map(|h| definition.events.iter().filter(move |e| e.id == h.event))
                .flat_map(|e| &e.parameters)
                .chain(
                    definition
                        .interfaces
                        .iter()
                        .filter(|i| i.graph == Some(graph))
                        .flat_map(|i| &i.inputs),
                )
                .find(|p| p.id == *id)
                .ok_or_else(missing)?;
            result.push(pin(
                "out",
                port.name.clone(),
                port.data_type,
                PinDirection::Output,
                Some(port.id),
            ));
        }
        NodeProperty::Event(Some(id)) => {
            let event = definition
                .events
                .iter()
                .find(|e| e.id == *id)
                .ok_or_else(missing)?;
            result.push(exec());
            if node.template == NodeTemplate::EmitEvent {
                result.extend(ports(&event.parameters, PinDirection::Input));
                result.push(then("then"));
            } else {
                result.push(then("completed"));
                result.extend(ports(&event.parameters, PinDirection::Output));
            }
        }
        NodeProperty::Export(Some(id)) => {
            let export = definition
                .interfaces
                .iter()
                .find(|e| e.id == *id)
                .ok_or_else(missing)?;
            let expected = match node.template {
                NodeTemplate::CallFunction => {
                    if export.kind == InterfaceKind::Command {
                        InterfaceKind::Command
                    } else {
                        InterfaceKind::Function
                    }
                }
                NodeTemplate::CallTask => InterfaceKind::Task,
                NodeTemplate::Return => export.kind,
                _ => return Err(missing()),
            };
            if !matches!(
                export.kind,
                InterfaceKind::Function | InterfaceKind::Task | InterfaceKind::Command
            ) || expected != export.kind
                || (node.template == NodeTemplate::Return && export.graph != Some(graph))
            {
                return Err(missing());
            }
            result.push(exec());
            if node.template == NodeTemplate::Return {
                result.extend(ports(&export.outputs, PinDirection::Input));
            } else {
                result.extend(ports(&export.inputs, PinDirection::Input));
                result.push(then(if node.template == NodeTemplate::CallTask {
                    "completed"
                } else {
                    "then"
                }));
                result.extend(ports(&export.outputs, PinDirection::Output));
            }
        }
        NodeProperty::PublicInterface(property) => {
            if property.event.is_some()
                && (property.import.is_none()
                    || node.template != NodeTemplate::SubscribePublicSignal)
            {
                return Err(missing());
            }
            if let Some(id) = property.import {
                let import = definition
                    .imports
                    .iter()
                    .find(|i| i.id == id)
                    .ok_or_else(missing)?;
                let signature = &import.signature;
                signature.validate()?;
                let expected_kind = match node.template {
                    NodeTemplate::PublicCall => matches!(
                        signature.kind,
                        InterfaceKind::Command | InterfaceKind::Function
                    ),
                    NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
                        signature.kind == InterfaceKind::Property
                    }
                    NodeTemplate::SubscribePublicSignal => signature.kind == InterfaceKind::Event,
                    _ => false,
                };
                if !expected_kind {
                    return Err(missing());
                }
                if node.template != NodeTemplate::GetPublicProperty {
                    result.push(exec());
                }
                result.push(pin(
                    "target",
                    "公开实例",
                    PinType::Handle,
                    PinDirection::Input,
                    None,
                ));
                if node.template == NodeTemplate::SubscribePublicSignal {
                    if let Some(event) = property.event {
                        let event = definition
                            .events
                            .iter()
                            .find(|e| e.id == event)
                            .ok_or_else(missing)?;
                        if event.parameters.len() != signature.inputs.len()
                            || event
                                .parameters
                                .iter()
                                .zip(&signature.inputs)
                                .any(|(a, b)| a.name != b.name || a.data_type != b.data_type)
                        {
                            return Err(missing());
                        }
                    }
                    result.push(then("then"));
                } else {
                    if node.template != NodeTemplate::GetPublicProperty {
                        result.extend(ports(&signature.inputs, PinDirection::Input));
                        result.push(then("completed"));
                    }
                    if node.template != NodeTemplate::SetPublicProperty {
                        result.extend(ports(&signature.outputs, PinDirection::Output));
                    }
                    if node.template == NodeTemplate::SetPublicProperty
                        && signature.inputs.len() != 1
                    {
                        return Err(missing());
                    }
                }
            }
        }
        NodeProperty::Type(ty) => {
            if matches!(ty, PinType::Flow | PinType::Handle | PinType::Resource) {
                return Err(DefinitionError::InvalidValue);
            }
            result.push(pin("value", "值", PinType::Any, PinDirection::Input, None));
            result.push(pin("out", "结果", *ty, PinDirection::Output, None));
        }
        NodeProperty::HostCall(call) => {
            if let Some(operation) = call.operation {
                let spec = host
                    .iter()
                    .find(|s| s.operation == operation && s.version == call.version)
                    .ok_or_else(|| {
                        DefinitionError::InvalidDeclaration(
                            "host operation signature is unavailable".into(),
                        )
                    })?;
                let expected = match node.template {
                    NodeTemplate::HostQuery => HostOperationKind::Query,
                    NodeTemplate::HostCommand => HostOperationKind::Command,
                    NodeTemplate::HostTask => HostOperationKind::Task,
                    _ => return Err(missing()),
                };
                if operation.kind() != expected {
                    return Err(missing());
                }
                if expected != HostOperationKind::Query {
                    result.push(exec());
                }
                result.extend(spec.inputs.clone());
                if expected != HostOperationKind::Query {
                    result.push(then(if expected == HostOperationKind::Task {
                        "completed"
                    } else {
                        "then"
                    }));
                }
                result.extend(spec.outputs.clone());
            }
        }
        _ => {}
    }
    Ok(result)
}
/// Feature floor is based on author content, never runtime caches or header alone.
pub fn uses_program_features(definition: &BlueprintDefinition) -> bool {
    definition
        .graphs
        .iter()
        .flat_map(|g| &g.data.nodes)
        .any(|n| n.template.requires_definition_context() || !n.dynamic_pins.is_empty())
        || definition
            .variables
            .iter()
            .any(|v| matches!(v.data_type, PinType::Handle | PinType::Resource))
        || definition
            .events
            .iter()
            .flat_map(|e| &e.parameters)
            .chain(
                definition
                    .interfaces
                    .iter()
                    .flat_map(|e| e.inputs.iter().chain(&e.outputs)),
            )
            .any(|p| matches!(p.data_type, PinType::Handle | PinType::Resource))
        || definition
            .interfaces
            .iter()
            .any(|i| matches!(i.kind, InterfaceKind::Function | InterfaceKind::Task))
}
pub fn required_behavior_epoch(definition: &BlueprintDefinition) -> u32 {
    if uses_public_interface_features(definition) {
        10
    } else if uses_program_features(definition) {
        9
    } else {
        8
    }
}
