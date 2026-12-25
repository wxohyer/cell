//! Lower definition-aware nodes and delegate ordinary nodes to the shared lowering rules.
use super::*;

type RuntimePortTypes = BTreeMap<String, ValueType>;

fn port_maps(
    graph: GraphId,
    node: &NodeData,
    resolver: &impl Fn(PinType) -> Result<ValueType, ProgramCompileError>,
) -> Result<(RuntimePortTypes, RuntimePortTypes), ProgramCompileError> {
    let mut input = BTreeMap::new();
    let mut output = BTreeMap::new();
    for i in 0..node.pin_count() {
        let pin = node
            .pin(i)
            .ok_or_else(|| node_error(graph, node.id, "node pin index out of bounds"))?;
        if pin.data_type != PinType::Flow {
            let map = if pin.direction == PinDirection::Input {
                &mut input
            } else {
                &mut output
            };
            map.insert(pin.id.to_string(), resolver(pin.data_type)?);
        }
    }
    Ok((input, output))
}
pub(super) fn lower(
    graph: GraphId,
    node: &NodeData,
    definition: &BlueprintDefinition,
    resolver: &impl Fn(PinType) -> Result<ValueType, ProgramCompileError>,
) -> Result<NodeKind, ProgramCompileError> {
    let (inputs, outputs) = port_maps(graph, node, resolver)?;
    Ok(match (&node.template, &node.property) {
        (NodeTemplate::FunctionEntry, NodeProperty::Export(Some(_))) => NodeKind::BeginPlay,
        (template, NodeProperty::Collection(p)) => {
            let author_ty = p.ty.ok_or_else(|| error("collection type unselected"))?;
            let ValueType::Typed(ty) = resolver(author_ty)? else {
                return Err(error("collection requires exact source type"));
            };
            let declaration = definition
                .type_declaration(author_ty)
                .map_err(|e| error(e.to_string()))?;
            let qualify = |child| blueprint_definition::qualify_child(child, author_ty);
            match (template, &declaration.body) {
                (
                    NodeTemplate::ArrayMake | NodeTemplate::ArrayGet | NodeTemplate::ArraySet,
                    TypeDeclarationKind::Array { element, .. },
                ) => {
                    let element = resolver(qualify(*element))?;
                    match template {
                        NodeTemplate::ArrayMake => NodeKind::ArrayMake {
                            ty,
                            element,
                            count: p.count,
                        },
                        NodeTemplate::ArrayGet => NodeKind::ArrayGet { ty, element },
                        _ => NodeKind::ArraySet { ty, element },
                    }
                }
                (NodeTemplate::StructMake, TypeDeclarationKind::Struct { fields }) => {
                    NodeKind::StructMake {
                        ty,
                        fields: fields
                            .iter()
                            .map(|f| Ok((f.id, resolver(qualify(f.data_type))?)))
                            .collect::<Result<_, ProgramCompileError>>()?,
                    }
                }
                (
                    NodeTemplate::StructGet | NodeTemplate::StructSet,
                    TypeDeclarationKind::Struct { fields },
                ) => {
                    let field = p.field.ok_or_else(|| error("struct field unselected"))?;
                    let field_type = resolver(qualify(
                        fields
                            .iter()
                            .find(|f| f.id == field)
                            .ok_or_else(|| error("struct field missing"))?
                            .data_type,
                    ))?;
                    if *template == NodeTemplate::StructGet {
                        NodeKind::StructGet {
                            ty,
                            field,
                            field_type,
                        }
                    } else {
                        NodeKind::StructSet {
                            ty,
                            field,
                            field_type,
                        }
                    }
                }
                (
                    NodeTemplate::EnumConst | NodeTemplate::EnumIs,
                    TypeDeclarationKind::Enum { .. },
                ) => {
                    let variant = p.variant.ok_or_else(|| error("enum variant unselected"))?;
                    if *template == NodeTemplate::EnumConst {
                        NodeKind::EnumConst { ty, variant }
                    } else {
                        NodeKind::EnumIs { ty, variant }
                    }
                }
                (NodeTemplate::ForEach, TypeDeclarationKind::Array { .. }) => {
                    let id = p.body.ok_or_else(|| error("foreach body unselected"))?;
                    let body = definition
                        .interfaces
                        .iter()
                        .find(|e| e.id == id)
                        .ok_or_else(|| error("foreach body missing"))?;
                    NodeKind::ForEach {
                        ty,
                        body: if body.kind == InterfaceKind::Task {
                            EntryKey::Task(id)
                        } else {
                            EntryKey::Function(id)
                        },
                    }
                }
                _ => return Err(error("collection type/template mismatch")),
            }
        }
        (NodeTemplate::GetLocal, NodeProperty::Local(Some(variable)))
        | (NodeTemplate::SetLocal, NodeProperty::Local(Some(variable))) => {
            let local = definition
                .graphs
                .iter()
                .find(|g| g.id == graph)
                .and_then(|g| g.locals.iter().find(|v| v.id == *variable))
                .ok_or_else(|| error("graph-local symbol missing"))?;
            if node.template == NodeTemplate::GetLocal {
                NodeKind::GetLocal {
                    variable: *variable,
                    ty: resolver(local.data_type)?,
                }
            } else {
                NodeKind::SetLocal {
                    variable: *variable,
                    ty: resolver(local.data_type)?,
                }
            }
        }
        (NodeTemplate::GetVariable, NodeProperty::Variable(Some(variable))) => {
            NodeKind::GetVariable {
                variable: *variable,
                ty: outputs
                    .get("out")
                    .ok_or_else(|| error("missing variable signature"))?
                    .clone(),
            }
        }
        (NodeTemplate::SetVariable, NodeProperty::Variable(Some(variable))) => {
            if !definition.variables.iter().any(|v| v.id == *variable) {
                return Err(error("missing variable"));
            }
            NodeKind::SetVariable {
                variable: *variable,
                ty: inputs
                    .get("value")
                    .ok_or_else(|| error("missing variable signature"))?
                    .clone(),
            }
        }
        (NodeTemplate::GetBinding, NodeProperty::Binding(Some(binding))) => NodeKind::GetBinding {
            binding: *binding,
            ty: outputs
                .get("out")
                .ok_or_else(|| error("missing binding signature"))?
                .clone(),
        },
        (NodeTemplate::EventParameter, NodeProperty::Parameter(Some(port))) => NodeKind::Input {
            name: port.to_string(),
            ty: outputs
                .get("out")
                .ok_or_else(|| error("missing parameter signature"))?
                .clone(),
        },
        (NodeTemplate::SelfValue, _) => NodeKind::SelfValue,
        (NodeTemplate::OwnerValue, _) => NodeKind::OwnerValue,
        (NodeTemplate::Convert, NodeProperty::Type(ty)) => NodeKind::Cast { ty: resolver(*ty)? },
        (NodeTemplate::Subtract, _) => NodeKind::Subtract,
        (NodeTemplate::Divide, _) => NodeKind::Divide,
        (NodeTemplate::Not, _) => NodeKind::Not,
        (NodeTemplate::And, _) => NodeKind::And,
        (NodeTemplate::Or, _) => NodeKind::Or,
        (NodeTemplate::NearlyEqual, _) => NodeKind::NearlyEqual,
        (NodeTemplate::Clamp, _) => NodeKind::Clamp,
        (NodeTemplate::Select, _) => NodeKind::Select,
        (NodeTemplate::SelectInt, _) => NodeKind::SelectInt,
        (NodeTemplate::Compare, NodeProperty::Comparison(mode)) => {
            NodeKind::Compare { mode: *mode }
        }
        (NodeTemplate::EmitEvent, NodeProperty::Event(Some(event))) => NodeKind::EmitEvent {
            event: *event,
            inputs,
        },
        (NodeTemplate::WaitEvent, NodeProperty::Event(Some(event))) => NodeKind::WaitEvent {
            event: *event,
            outputs,
        },
        (NodeTemplate::Yield, _) => NodeKind::Yield,
        (NodeTemplate::HostQuery, NodeProperty::HostCall(call)) => NodeKind::HostQuery {
            operation: call
                .operation
                .ok_or_else(|| error("host operation is unselected"))?,
            inputs,
            outputs,
        },
        (NodeTemplate::HostCommand, NodeProperty::HostCall(call)) => NodeKind::HostCommand {
            operation: call
                .operation
                .ok_or_else(|| error("host operation is unselected"))?,
            inputs,
            outputs,
        },
        (NodeTemplate::HostTask, NodeProperty::HostCall(call)) => NodeKind::HostTask {
            operation: call
                .operation
                .ok_or_else(|| error("host operation is unselected"))?,
            inputs,
            outputs,
        },
        (NodeTemplate::CallFunction, NodeProperty::Export(Some(export))) => {
            NodeKind::CallFunction {
                export: *export,
                purity: definition
                    .interfaces
                    .iter()
                    .find(|i| i.id == *export)
                    .ok_or_else(|| error("called function is missing"))?
                    .purity,
                inputs,
                outputs,
            }
        }
        (NodeTemplate::CallTask, NodeProperty::Export(Some(export))) => NodeKind::CallTask {
            export: *export,
            inputs,
            outputs,
        },
        (template, NodeProperty::PublicInterface(property)) => {
            let import = property
                .import
                .ok_or_else(|| error("public import unselected"))?;
            let declaration = definition
                .imports
                .iter()
                .find(|i| i.id == import)
                .ok_or_else(|| error("public import missing"))?;
            match template {
                NodeTemplate::PublicCall | NodeTemplate::SetPublicProperty => {
                    NodeKind::PublicCall {
                        import,
                        inputs,
                        outputs,
                    }
                }
                NodeTemplate::GetPublicProperty => {
                    let p = declaration
                        .signature
                        .outputs
                        .first()
                        .ok_or_else(|| error("public property output missing"))?;
                    NodeKind::GetPublicProperty {
                        import,
                        port: p.id,
                        ty: outputs
                            .get(&p.id.to_string())
                            .ok_or_else(|| error("public property output signature missing"))?
                            .clone(),
                    }
                }
                NodeTemplate::SubscribePublicSignal => NodeKind::SubscribePublicSignal {
                    import,
                    event: property
                        .event
                        .ok_or_else(|| error("public signal receiver unselected"))?,
                },
                _ => return Err(error("invalid public node kind")),
            }
        }
        (NodeTemplate::Return, NodeProperty::Export(Some(_))) => {
            NodeKind::Return { outputs: inputs }
        }
        _ if !node.template.requires_definition_context() => {
            crate::node_lowering::runtime_kind_for_node(node)
                .map_err(|e| error(format!("{e:?}")))?
        }
        _ => return Err(error("node has no selected typed declaration")),
    })
}
