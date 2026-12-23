//! Author signatures derive from typed declarations. Host catalogs are data supplied by the host.
use crate::signature_recipe::*;
use crate::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSignature {
    pub operation: HostOperation,
    pub version: u32,
    pub inputs: Vec<PinDefinition>,
    pub outputs: Vec<PinDefinition>,
}
/// Borrowed signature of an exactly resolved library call. Creation and existing
/// author nodes share these rules; this does not resolve or authorize a source.
pub fn library_call_recipe<'a>(
    import: &'a LibraryImport,
    spec: &'a function_library::CallableSpec,
    reference: &'a function_library::ExactCallableRef,
    property: &'a LibraryCallProperty,
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    library_call_recipe_with_mode(import, spec, reference, property, property.error_mode)
}
/// Borrow the exact same property/spec/contract while projecting only its mode.
/// This is the original recipe, not a candidate node or override-map copy.
pub fn library_call_recipe_with_mode<'a>(
    import: &'a LibraryImport,
    spec: &'a function_library::CallableSpec,
    reference: &'a function_library::ExactCallableRef,
    property: &'a LibraryCallProperty,
    mode: LibraryErrorMode,
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    let mut result = library_pin_layout_recipe(import, spec, reference, mode)?;
    result.validate_library(property);
    Ok(result)
}
/// Pure layout from the exact immutable callable source. Predecode readers can
/// borrow its real key and mode without constructing an author property/tree.
pub fn library_pin_layout_recipe<'a>(
    import: &'a LibraryImport,
    spec: &'a function_library::CallableSpec,
    reference: &'a function_library::ExactCallableRef,
    mode: LibraryErrorMode,
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    let mut result = SignatureRecipe::new();
    LibraryCallProperty::validate_error_mode_value(mode, spec, reference)?;
    let has_flow = spec.effect == function_library::CallableEffect::Write
        || spec.call_kind == function_library::CallableKind::Task
        || mode == LibraryErrorMode::CaptureBusiness;
    if has_flow {
        result.push(recipe_exec());
    }
    if spec.host_context == Some(HostContextSpec::UiPublicPropertyNumber) {
        result.push(recipe_pin(
            LIBRARY_PUBLIC_TARGET_PIN,
            "公开属性目标",
            PinType::Handle,
            PinDirection::Input,
            None,
        ));
    }
    result.extend(SignatureFragment::Callable {
        values: &spec.inputs,
        import,
        callable: spec,
        direction: PinDirection::Input,
    });
    if has_flow {
        result.push(recipe_then(
            if spec.call_kind == function_library::CallableKind::Task {
                "completed"
            } else {
                "then"
            },
        ));
    }
    result.extend(SignatureFragment::Callable {
        values: &spec.outputs,
        import,
        callable: spec,
        direction: PinDirection::Output,
    });
    if mode == LibraryErrorMode::CaptureBusiness {
        result.extend(SignatureFragment::LibraryErrors);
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
        let mut recipe = SignatureRecipe::new();
        recipe.push(recipe_pin(
            id,
            "real callable output",
            PinType::String,
            PinDirection::Output,
            Some(id),
        ));
        recipe.extend(SignatureFragment::LibraryErrors);
        assert!(recipe.emit().is_err());
        let mut ordinary = SignatureRecipe::new();
        ordinary.extend(SignatureFragment::LibraryErrors);
        assert_eq!(ordinary.emit().unwrap().len(), 4);
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn reserved_public_receiver_rejects_even_a_port_backed_collision() {
        let mut recipe = SignatureRecipe::new();
        recipe.push(recipe_pin(
            LIBRARY_PUBLIC_TARGET_PIN,
            "公开属性目标",
            PinType::Handle,
            PinDirection::Input,
            None,
        ));
        let pins = recipe.emit().unwrap();
        assert_eq!(pins[0].port, None);
        assert_eq!(pins[0].data_type, PinType::Handle);
        assert_eq!(pins[0].direction, PinDirection::Input);
        recipe.push(recipe_pin(
            LIBRARY_PUBLIC_TARGET_PIN,
            "Business",
            PinType::Number,
            PinDirection::Input,
            Some(library_error_port_id("code").unwrap()),
        ));
        assert!(recipe.emit().is_err());
    }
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
/// Owning compatibility entry point; generation has exactly one recipe implementation.
pub fn node_signature(
    definition: &BlueprintDefinition,
    graph: GraphId,
    node: &NodeData,
    host: &[HostSignature],
) -> Result<Vec<PinDefinition>, DefinitionError> {
    node_signature_recipe(definition, graph, node.into(), host)?.emit()
}

/// Full effective layout, including static/bounded template ports.
/// Dynamic declaration semantics remain identical to `node_signature`.
pub fn node_pin_layout_recipe<'a>(
    definition: &'a BlueprintDefinition,
    graph: GraphId,
    node: SignatureNodeView<'a>,
    host: &'a (impl HostSignatureSource + ?Sized),
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    node_pin_layout_recipe_from_resolved(definition, graph, node, host)
}

pub fn node_pin_layout_recipe_from_resolved<'a>(
    lookup: &'a (impl SignatureLookup + ?Sized),
    graph: GraphId,
    node: SignatureNodeView<'a>,
    host: &'a (impl HostSignatureSource + ?Sized),
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    if node.template.has_dynamic_signature() {
        return node_signature_recipe_from_resolved(lookup, graph, node, host);
    }
    declared_pin_layout_recipe(node.template, node.format_text_arguments, node.id)
}
pub fn declared_pin_layout_recipe(
    template: NodeTemplate,
    arguments: usize,
    node_id: NodeId,
) -> Result<SignatureRecipe<'static>, DefinitionError> {
    declared_pin_layout(template, arguments, || {
        DefinitionError::InvalidNode(node_id)
    })
}
fn declared_pin_layout(
    template: NodeTemplate,
    arguments: usize,
    invalid: impl FnOnce() -> DefinitionError,
) -> Result<SignatureRecipe<'static>, DefinitionError> {
    let mut recipe = SignatureRecipe::new();
    let pins = template.pins();
    if template == NodeTemplate::FormatText {
        if !(1..=8).contains(&arguments) {
            return Err(invalid());
        }
        recipe.extend(SignatureFragment::Pins(&pins[..=arguments]));
        recipe.extend(SignatureFragment::Pins(&pins[pins.len() - 1..]));
    } else {
        recipe.extend(SignatureFragment::Pins(pins));
    }
    Ok(recipe)
}

/// 已预付语义准备入口。此 wrapper 的 Definition lookup 会扫描声明；预检使用 from_resolved。
pub fn node_signature_recipe<'a>(
    definition: &'a BlueprintDefinition,
    graph: GraphId,
    node: SignatureNodeView<'a>,
    host: &'a (impl HostSignatureSource + ?Sized),
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    node_signature_recipe_from_resolved(definition, graph, node, host)
}

pub fn node_signature_recipe_from_resolved<'a>(
    lookup: &'a (impl SignatureLookup + ?Sized),
    graph: GraphId,
    node: SignatureNodeView<'a>,
    host: &'a (impl HostSignatureSource + ?Sized),
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    let entry = if node.template == NodeTemplate::BeginPlay {
        lookup.entry_parameters(graph, node.id)?
    } else {
        None
    };
    signature_fields(
        lookup,
        graph,
        SignatureFields {
            template: node.template,
            property: node.property,
        },
        host,
        entry,
    )
}
struct SignatureFields<'a> {
    template: NodeTemplate,
    property: &'a NodeProperty,
}
/// A proposed node has no persistent identity and cannot already own a
/// handler. All other port/host/type choices resolve the same actual sources.
pub fn newborn_pin_layout_recipe<'a>(
    lookup: &'a (impl SignatureLookup + ?Sized),
    graph: GraphId,
    template: NodeTemplate,
    property: &'a NodeProperty,
    arguments: usize,
    host: &'a (impl HostSignatureSource + ?Sized),
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    if !template.has_dynamic_signature() {
        return declared_pin_layout(template, arguments, || {
            DefinitionError::InvalidDeclaration("invalid prospective Format Text arity".into())
        });
    }
    signature_fields(
        lookup,
        graph,
        SignatureFields { template, property },
        host,
        None,
    )
}
fn signature_fields<'a>(
    lookup: &'a (impl SignatureLookup + ?Sized),
    graph: GraphId,
    node: SignatureFields<'a>,
    host: &'a (impl HostSignatureSource + ?Sized),
    entry: Option<&'a [PortDeclaration]>,
) -> Result<SignatureRecipe<'a>, DefinitionError> {
    if node.template == NodeTemplate::BeginPlay {
        let mut pins = SignatureRecipe::new();
        pins.push(recipe_then("then"));
        if let Some(parameters) = entry {
            pins.extend(SignatureFragment::Ports {
                values: parameters,
                direction: PinDirection::Output,
                event_value_label: true,
            });
        }
        return Ok(pins);
    }
    if node.template == NodeTemplate::FunctionEntry {
        let NodeProperty::Export(Some(id)) = node.property else {
            return Err(missing());
        };
        let export = lookup.interface(*id).ok_or_else(missing)?;
        if export.kind != InterfaceKind::Function || export.graph != Some(graph) {
            return Err(missing());
        }
        let mut result = SignatureRecipe::new();
        result.push(recipe_then("then"));
        result.extend(SignatureFragment::Ports {
            values: &export.inputs,
            direction: PinDirection::Output,
            event_value_label: false,
        });
        return Ok(result);
    }
    let mut result = SignatureRecipe::new();
    match node.property {
        NodeProperty::FlowOutputs(layout) => return flow_output_signature(node.template, layout),
        NodeProperty::Text(source) if node.template == NodeTemplate::MathExpression => {
            return math_expression_signature(source);
        }
        NodeProperty::Text(source) if node.template == NodeTemplate::Timeline => {
            return timeline_signature(source);
        }
        NodeProperty::LibraryCall(property) => {
            result.validate_library(property);
            if property.is_unselected() {
                return Ok(result);
            }
            let (import, spec, reference) = lookup.library_callable(property)?;
            return library_call_recipe(import, spec, reference, property);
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
            let declaration = lookup.type_declaration(ty)?;
            let qualify = |child| crate::qualify_child(child, ty);
            let input = |id: &'static str, t| recipe_pin(id, id, t, PinDirection::Input, None);
            let output = |id: &'static str, t| recipe_pin(id, id, t, PinDirection::Output, None);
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
                    result.extend(SignatureFragment::Repeat {
                        prefix: "item",
                        count: p.count,
                        ty: qualify(*element),
                        direction: PinDirection::Input,
                    });
                    result.push(output("out", ty));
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
                        "out",
                        if node.template == NodeTemplate::ArraySet {
                            ty
                        } else {
                            qualify(*element)
                        },
                    ));
                }
                (NodeTemplate::StructMake, TypeDeclarationKind::Struct { fields }) => {
                    result.extend(SignatureFragment::Fields {
                        values: fields,
                        parent: ty,
                    });
                    result.push(output("out", ty));
                }
                (
                    NodeTemplate::StructGet | NodeTemplate::StructSet,
                    TypeDeclarationKind::Struct { fields: _ },
                ) => {
                    let Some(field) = p.field else {
                        return Ok(SignatureRecipe::new());
                    };
                    let field = lookup.struct_field(ty, field)?;
                    result.push(input("struct", ty));
                    if node.template == NodeTemplate::StructSet {
                        result.push(input("value", qualify(field.data_type)));
                    }
                    result.push(output(
                        "out",
                        if node.template == NodeTemplate::StructSet {
                            ty
                        } else {
                            qualify(field.data_type)
                        },
                    ));
                }
                (
                    NodeTemplate::EnumConst | NodeTemplate::EnumIs,
                    TypeDeclarationKind::Enum { variants: _ },
                ) => {
                    let Some(variant) = p.variant else {
                        return Ok(SignatureRecipe::new());
                    };
                    if !lookup.has_enum_variant(ty, variant)? {
                        return Err(missing());
                    }
                    if node.template == NodeTemplate::EnumIs {
                        result.push(input("in", ty));
                    }
                    result.push(output(
                        "out",
                        if node.template == NodeTemplate::EnumIs {
                            PinType::Boolean
                        } else {
                            ty
                        },
                    ));
                }
                (NodeTemplate::ForEach, TypeDeclarationKind::Array { element, .. }) => {
                    let Some(body) = p.body else {
                        return Ok(SignatureRecipe::new());
                    };
                    let entry = lookup.interface(body).ok_or_else(missing)?;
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
                    result.push(recipe_exec());
                    result.push(input("array", ty));
                    result.push(recipe_then("completed"));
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
            let local = lookup.local(graph, *id).ok_or_else(missing)?;
            if node.template == NodeTemplate::SetLocal {
                result.push(recipe_exec());
                result.push(recipe_pin(
                    "value",
                    "值",
                    local.data_type,
                    PinDirection::Input,
                    None,
                ));
                result.push(recipe_then("then"));
            }
            result.push(recipe_pin(
                "out",
                "输出值",
                local.data_type,
                PinDirection::Output,
                None,
            ));
        }
        NodeProperty::Variable(Some(id)) => {
            let variable = lookup.variable(*id).ok_or_else(missing)?;
            let ty = lookup.variable_type(variable)?;
            if node.template == NodeTemplate::SetVariable {
                result.push(recipe_exec());
                result.push(recipe_pin("value", "值", ty, PinDirection::Input, None));
                result.push(recipe_then("then"));
            }
            result.push(recipe_pin("out", "输出值", ty, PinDirection::Output, None));
        }
        NodeProperty::Binding(Some(id)) => {
            let binding = lookup.binding(*id).ok_or_else(missing)?;
            result.push(recipe_pin(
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
            let port = lookup.parameter(graph, *id).ok_or_else(missing)?;
            result.push(recipe_pin(
                "out",
                port.name.as_str(),
                port.data_type,
                PinDirection::Output,
                Some(port.id),
            ));
        }
        NodeProperty::Event(Some(id)) => {
            let event = lookup.event(*id).ok_or_else(missing)?;
            result.push(recipe_exec());
            if node.template == NodeTemplate::EmitEvent {
                result.extend(SignatureFragment::Ports {
                    values: &event.parameters,
                    direction: PinDirection::Input,
                    event_value_label: false,
                });
                result.push(recipe_then("then"));
            } else {
                result.push(recipe_then("completed"));
                result.extend(SignatureFragment::Ports {
                    values: &event.parameters,
                    direction: PinDirection::Output,
                    event_value_label: false,
                });
            }
        }
        NodeProperty::Export(Some(id)) => {
            let export = lookup.interface(*id).ok_or_else(missing)?;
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
                result.push(recipe_exec());
            }
            if node.template == NodeTemplate::Return {
                result.extend(SignatureFragment::Ports {
                    values: &export.outputs,
                    direction: PinDirection::Input,
                    event_value_label: false,
                });
            } else {
                result.extend(SignatureFragment::Ports {
                    values: &export.inputs,
                    direction: PinDirection::Input,
                    event_value_label: false,
                });
                if !pure_call {
                    result.push(recipe_then(if node.template == NodeTemplate::CallTask {
                        "completed"
                    } else {
                        "then"
                    }));
                }
                result.extend(SignatureFragment::Ports {
                    values: &export.outputs,
                    direction: PinDirection::Output,
                    event_value_label: false,
                });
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
                let import = lookup.public_import(id).ok_or_else(missing)?;
                let signature = &import.signature;
                result.validate_interface(signature);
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
                    result.push(recipe_exec());
                }
                result.push(recipe_pin(
                    "target",
                    "公开实例",
                    PinType::Handle,
                    PinDirection::Input,
                    None,
                ));
                if node.template == NodeTemplate::SubscribePublicSignal {
                    if let Some(event) = property.event {
                        let event = lookup.event(event).ok_or_else(missing)?;
                        result.validate_receiver(&event.parameters, &signature.inputs, id);
                    }
                    result.push(recipe_then("then"));
                } else {
                    if node.template != NodeTemplate::GetPublicProperty {
                        result.extend(SignatureFragment::Ports {
                            values: &signature.inputs,
                            direction: PinDirection::Input,
                            event_value_label: false,
                        });
                        result.push(recipe_then("completed"));
                    }
                    if node.template != NodeTemplate::SetPublicProperty {
                        result.extend(SignatureFragment::Ports {
                            values: &signature.outputs,
                            direction: PinDirection::Output,
                            event_value_label: false,
                        });
                    }
                    if node.template == NodeTemplate::SetPublicProperty
                        && signature.inputs.len() != 1
                    {
                        return Err(missing());
                    }
                }
                result.import_types(id);
            }
        }
        NodeProperty::Type(ty) => return conversion_signature_recipe(*ty),
        NodeProperty::HostCall(call) => {
            if let Some(operation) = call.operation {
                let spec = host.signature(operation, call.version).ok_or_else(|| {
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
                    result.push(recipe_exec());
                }
                result.extend(SignatureFragment::Pins(spec.inputs));
                if expected != HostOperationKind::Query {
                    result.push(recipe_then(if expected == HostOperationKind::Task {
                        "completed"
                    } else {
                        "then"
                    }));
                }
                result.extend(SignatureFragment::Pins(spec.outputs));
            }
        }
        _ => {}
    }
    Ok(result)
}
/// 控制流的固定输入与可编辑输出共享一份签名。生成引脚时校验标签、键和预算。
pub fn flow_output_signature(
    template: NodeTemplate,
    layout: &FlowOutputLayout,
) -> Result<SignatureRecipe<'_>, DefinitionError> {
    if !template.has_editable_flow_outputs() {
        return Err(DefinitionError::InvalidDeclaration(
            "node template does not support editable flow outputs".into(),
        ));
    }
    let mut recipe = SignatureRecipe::new();
    recipe.extend(SignatureFragment::FlowOutputs { template, layout });
    Ok(recipe)
}

/// 数学表达式的动态输入与输出签名。生成引脚时同步解析并做类型检查。
pub fn math_expression_signature(source: &str) -> Result<SignatureRecipe<'_>, DefinitionError> {
    let mut recipe = SignatureRecipe::new();
    recipe.extend(SignatureFragment::MathExpression { source });
    Ok(recipe)
}

/// 时间轴节点的固定控制引脚与多轨道动态输出签名。
pub fn timeline_signature(source: &str) -> Result<SignatureRecipe<'_>, DefinitionError> {
    let mut recipe = SignatureRecipe::new();
    recipe.extend(SignatureFragment::Timeline { source });
    Ok(recipe)
}

pub(crate) fn conversion_signature_recipe(
    ty: PinType,
) -> Result<SignatureRecipe<'static>, DefinitionError> {
    if matches!(ty, PinType::Flow | PinType::Handle | PinType::Resource) {
        return Err(DefinitionError::InvalidValue);
    }
    let mut result = SignatureRecipe::new();
    result.push(recipe_pin(
        "value",
        "值",
        PinType::Any,
        PinDirection::Input,
        None,
    ));
    result.push(recipe_pin("out", "结果", ty, PinDirection::Output, None));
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
