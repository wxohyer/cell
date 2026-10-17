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
fn library_public_target_pin(
    callable_pins: &[PinDefinition],
) -> Result<PinDefinition, DefinitionError> {
    if callable_pins
        .iter()
        .any(|pin| pin.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
    {
        return Err(DefinitionError::InvalidDeclaration(
            "reserved public library receiver role collides with a callable pin".into(),
        ));
    }
    Ok(pin(
        LIBRARY_PUBLIC_TARGET_PIN,
        "公开属性目标",
        PinType::Handle,
        PinDirection::Input,
        None,
    ))
}
fn library_error_pins(
    callable_pins: &[PinDefinition],
) -> Result<Vec<PinDefinition>, DefinitionError> {
    let mut result = Vec::with_capacity(3);
    for (key, label) in [
        ("code", "错误代码"),
        ("message", "错误消息"),
        ("field", "错误字段"),
    ] {
        let id = library_error_port_id(key)?;
        if callable_pins.iter().any(|pin| pin.port == Some(id)) {
            return Err(DefinitionError::InvalidDeclaration(
                "reserved library error output identity collides with a callable data port".into(),
            ));
        }
        result.push(pin(
            id.to_string(),
            label,
            PinType::String,
            PinDirection::Output,
            Some(id),
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod library_error_identity_tests {
    use super::*;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn reserved_error_outputs_reject_colliding_callable_port_identity() {
        let id = library_error_port_id("message").unwrap();
        let success = pin(
            id.to_string(),
            "real callable output",
            PinType::String,
            PinDirection::Output,
            Some(id),
        );
        assert!(library_error_pins(&[success]).is_err());
        assert_eq!(library_error_pins(&[]).unwrap().len(), 3);
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn reserved_public_receiver_rejects_even_a_port_backed_collision() {
        let receiver = library_public_target_pin(&[]).unwrap();
        assert_eq!(receiver.port, None);
        assert_eq!(receiver.data_type, PinType::Handle);
        assert_eq!(receiver.direction, PinDirection::Input);
        let fake = pin(
            LIBRARY_PUBLIC_TARGET_PIN,
            "Business",
            PinType::Number,
            PinDirection::Input,
            Some(library_error_port_id("code").unwrap()),
        );
        assert!(library_public_target_pin(&[fake]).is_err());
    }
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
    if node.template == NodeTemplate::BeginPlay {
        let mut events = definition.events.iter().filter(|event| {
            event.entry == Some(node.id)
                || definition.handlers.iter().any(|handler| {
                    handler.graph == graph && handler.entry == node.id && handler.event == event.id
                })
        });
        let first = events.next();
        if events.any(|event| Some(&event.parameters) != first.map(|e| &e.parameters)) {
            return Err(DefinitionError::InvalidDeclaration(
                "event entry has incompatible parameter contracts".into(),
            ));
        }
        let mut pins = vec![then("then")];
        if let Some(event) = first {
            pins.extend(ports(&event.parameters, PinDirection::Output));
            for pin in &mut pins {
                if pin.port.is_some() && pin.label == "value" {
                    pin.label = Cow::Borrowed("Value");
                }
            }
        }
        return Ok(pins);
    }
    if node.template == NodeTemplate::FunctionEntry {
        let NodeProperty::Export(Some(id)) = node.property else {
            return Err(missing());
        };
        let export = definition
            .interfaces
            .iter()
            .find(|export| export.id == id)
            .ok_or_else(missing)?;
        if export.kind != InterfaceKind::Function || export.graph != Some(graph) {
            return Err(missing());
        }
        let mut result = vec![then("then")];
        result.extend(ports(&export.inputs, PinDirection::Output));
        return Ok(result);
    }
    let mut result = Vec::new();
    match &node.property {
        NodeProperty::LibraryCall(property) => {
            property.validate_local()?;
            if property.is_unselected() {
                return Ok(Vec::new());
            }
            let (import, spec, reference) = definition.library_callable(property)?;
            property.validate_error_mode(spec, reference)?;
            let has_flow = spec.effect == function_library::CallableEffect::Write
                || spec.call_kind == function_library::CallableKind::Task
                || property.error_mode == LibraryErrorMode::CaptureBusiness;
            if has_flow {
                result.push(exec());
            }
            for input in &spec.inputs {
                let id = function_library::derive_port_id(
                    import.library.namespace,
                    &spec.id,
                    function_library::CallablePortRole::Input,
                    &input.key,
                )
                .map_err(|error| DefinitionError::InvalidDeclaration(error.to_string()))?;
                result.push(pin(
                    id.to_string(),
                    input.name.clone(),
                    library_field_pin_type(import.id, input.value_type),
                    PinDirection::Input,
                    Some(id),
                ));
            }
            if has_flow {
                result.push(then(
                    if spec.call_kind == function_library::CallableKind::Task {
                        "completed"
                    } else {
                        "then"
                    },
                ));
            }
            for output in &spec.outputs {
                let id = function_library::derive_port_id(
                    import.library.namespace,
                    &spec.id,
                    function_library::CallablePortRole::Output,
                    &output.key,
                )
                .map_err(|error| DefinitionError::InvalidDeclaration(error.to_string()))?;
                result.push(pin(
                    id.to_string(),
                    output.name.clone(),
                    library_field_pin_type(import.id, output.value_type),
                    PinDirection::Output,
                    Some(id),
                ));
            }
            if property.error_mode == LibraryErrorMode::CaptureBusiness {
                let error_pins = library_error_pins(&result)?;
                result.push(pin(
                    "failed",
                    "业务失败",
                    PinType::Flow,
                    PinDirection::Output,
                    None,
                ));
                result.extend(error_pins);
            }
            if spec.host_context == Some(HostContextSpec::UiPublicPropertyNumber) {
                let receiver = library_public_target_pin(&result)?;
                result.insert(usize::from(has_flow), receiver);
            }
        }
        NodeProperty::Collection(p) => {
            let Some(ty) = p.ty else {
                return Ok(result);
            };
            if !matches!(
                ty,
                PinType::NamedType(_)
                    | PinType::ImportedType { .. }
                    | PinType::LibraryType { .. }
                    | PinType::ImportedLibraryType { .. }
            ) {
                return Err(missing());
            }
            let declaration = definition.type_declaration(ty)?;
            let qualify = |child| crate::qualify_child(child, ty);
            let input = |id: &str, t| pin(id, id, t, PinDirection::Input, None);
            let output = |id: String, t| pin(id.clone(), id, t, PinDirection::Output, None);
            match (&node.template, &declaration.body) {
                (
                    NodeTemplate::ArrayMake,
                    TypeDeclarationKind::Array {
                        element, max_items, ..
                    },
                ) => {
                    if p.count > 256 || p.count > *max_items {
                        return Err(DefinitionError::Budget);
                    }
                    for i in 0..p.count {
                        result.push(input(&format!("item{i}"), qualify(*element)));
                    }
                    result.push(output("out".into(), ty));
                }
                (
                    NodeTemplate::ArrayGet | NodeTemplate::ArraySet,
                    TypeDeclarationKind::Array { element, .. },
                ) => {
                    result.push(input("array", ty));
                    result.push(input("index", PinType::Integer));
                    if node.template == NodeTemplate::ArraySet {
                        result.push(input("value", qualify(*element)));
                    }
                    result.push(output(
                        "out".into(),
                        if node.template == NodeTemplate::ArraySet {
                            ty
                        } else {
                            qualify(*element)
                        },
                    ));
                }
                (NodeTemplate::StructMake, TypeDeclarationKind::Struct { fields }) => {
                    for f in fields {
                        result.push(input(&f.id.to_string(), qualify(f.data_type)));
                    }
                    result.push(output("out".into(), ty));
                }
                (
                    NodeTemplate::StructGet | NodeTemplate::StructSet,
                    TypeDeclarationKind::Struct { fields },
                ) => {
                    let Some(field) = p.field else {
                        return Ok(vec![]);
                    };
                    let field = fields.iter().find(|f| f.id == field).ok_or_else(missing)?;
                    result.push(input("struct", ty));
                    if node.template == NodeTemplate::StructSet {
                        result.push(input("value", qualify(field.data_type)));
                    }
                    result.push(output(
                        "out".into(),
                        if node.template == NodeTemplate::StructSet {
                            ty
                        } else {
                            qualify(field.data_type)
                        },
                    ));
                }
                (
                    NodeTemplate::EnumConst | NodeTemplate::EnumIs,
                    TypeDeclarationKind::Enum { variants },
                ) => {
                    let Some(variant) = p.variant else {
                        return Ok(vec![]);
                    };
                    if !variants.iter().any(|v| v.id == variant) {
                        return Err(missing());
                    }
                    if node.template == NodeTemplate::EnumIs {
                        result.push(input("in", ty));
                    }
                    result.push(output(
                        "out".into(),
                        if node.template == NodeTemplate::EnumIs {
                            PinType::Boolean
                        } else {
                            ty
                        },
                    ));
                }
                (NodeTemplate::ForEach, TypeDeclarationKind::Array { element, .. }) => {
                    let Some(body) = p.body else {
                        return Ok(vec![]);
                    };
                    let entry = definition
                        .interfaces
                        .iter()
                        .find(|i| i.id == body)
                        .ok_or_else(missing)?;
                    if !matches!(entry.kind, InterfaceKind::Function | InterfaceKind::Task)
                        || entry.inputs.len() != 2
                        || !entry.outputs.is_empty()
                        || entry.inputs[0].name != "item"
                        || entry.inputs[0].data_type != qualify(*element)
                        || entry.inputs[1].name != "index"
                        || entry.inputs[1].data_type != PinType::Integer
                    {
                        return Err(missing());
                    }
                    result.push(exec());
                    result.push(input("array", ty));
                    result.push(then("completed"));
                    result.push(output("count".into(), PinType::Integer));
                }
                _ => return Err(missing()),
            }
            if (p.field.is_some()
                && !matches!(
                    node.template,
                    NodeTemplate::StructGet | NodeTemplate::StructSet
                ))
                || (p.variant.is_some()
                    && !matches!(
                        node.template,
                        NodeTemplate::EnumConst | NodeTemplate::EnumIs
                    ))
                || (p.body.is_some() && node.template != NodeTemplate::ForEach)
                || (p.count != 0 && node.template != NodeTemplate::ArrayMake)
            {
                return Err(missing());
            }
        }
        NodeProperty::Local(Some(id)) => {
            let local = definition
                .graphs
                .iter()
                .find(|g| g.id == graph)
                .and_then(|g| g.locals.iter().find(|v| v.id == *id))
                .ok_or_else(missing)?;
            if node.template == NodeTemplate::SetLocal {
                result.push(exec());
                result.push(pin(
                    "value",
                    "值",
                    local.data_type,
                    PinDirection::Input,
                    None,
                ));
                result.push(then("then"));
            }
            result.push(pin(
                "out",
                "值",
                local.data_type,
                PinDirection::Output,
                None,
            ));
        }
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
            let pure_call = node.template == NodeTemplate::CallFunction
                && export.kind == InterfaceKind::Function
                && export.purity == FunctionPurity::Pure;
            if !pure_call {
                result.push(exec());
            }
            if node.template == NodeTemplate::Return {
                result.extend(ports(&export.outputs, PinDirection::Input));
            } else {
                result.extend(ports(&export.inputs, PinDirection::Input));
                if !pure_call {
                    result.push(then(if node.template == NodeTemplate::CallTask {
                        "completed"
                    } else {
                        "then"
                    }));
                }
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
                let imported = |ty| match ty {
                    PinType::NamedType(type_id) | PinType::ImportedType { type_id, .. } => {
                        PinType::ImportedType {
                            import: id,
                            type_id,
                        }
                    }
                    PinType::LibraryType {
                        import: library,
                        type_id,
                    }
                    | PinType::ImportedLibraryType {
                        library, type_id, ..
                    } => PinType::ImportedLibraryType {
                        import: id,
                        library,
                        type_id,
                    },
                    _ => ty,
                };
                signature.validate()?;
                let expected_kind = match node.template {
                    NodeTemplate::PublicCall => matches!(
                        signature.kind,
                        InterfaceKind::Command | InterfaceKind::Function | InterfaceKind::Task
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
                                .any(|(a, b)| {
                                    a.name != b.name || a.data_type != imported(b.data_type)
                                })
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
                for pin in &mut result {
                    pin.data_type = imported(pin.data_type);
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

/// Detect compound declarations and cross-owner reuse facts for current capability reporting.
pub fn uses_reuse_features(definition: &BlueprintDefinition) -> bool {
    if definition.graphs.iter().any(|graph| {
        graph
            .data
            .nodes
            .iter()
            .any(|node| node.template == NodeTemplate::BeginPlay && !node.dynamic_pins.is_empty())
    }) {
        return true;
    }
    if definition.main_event_graph.is_some()
        || definition
            .events
            .iter()
            .any(|e| e.host_event.is_some() || e.entry.is_some())
    {
        return true;
    }
    if definition.graphs.iter().any(|g| {
        !g.locals.is_empty()
            || g.data.nodes.iter().any(|n| {
                matches!(
                    n.property,
                    NodeProperty::Collection(_) | NodeProperty::Local(_)
                ) || matches!(&n.property,NodeProperty::HostCall(p) if matches!(p.operation,Some(HostOperation::UiGetSlot|HostOperation::UiGetResourceInstance)))
            })
    }) {
        return true;
    }
    let nominal = |ty| {
        matches!(
            ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        )
    };
    !definition.types.is_empty()
        || definition.variables.iter().any(|v| {
            nominal(v.data_type)
                || matches!(
                    v.default,
                    AuthorValue::Array { .. }
                        | AuthorValue::Struct { .. }
                        | AuthorValue::Enum { .. }
                )
        })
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
            .any(|p| nominal(p.data_type))
        || definition
            .graphs
            .iter()
            .flat_map(|g| &g.data.nodes)
            .flat_map(|n| &n.dynamic_pins)
            .any(|p| nominal(p.data_type))
        || definition.imports.iter().any(|i| {
            i.signature.declaration_source.is_some()
                || !i.signature.required_types.is_empty()
                || !i.signature.required_import_types.is_empty()
                || i.signature.kind == InterfaceKind::Task
                || i.signature.inputs.len() > 1
                || i.signature.outputs.len() > 1
                || i.signature
                    .inputs
                    .iter()
                    .chain(&i.signature.outputs)
                    .any(|p| nominal(p.data_type))
        })
}
