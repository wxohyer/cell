//! Definition-to-program compiler. No Project, storage, Widget or live host reads.
use crate::*;
use blueprint::{
    CompiledEntry, CompiledHandler, CompiledProgram, CompiledPublicImplementation,
    CompiledPublicInterface, DebugSourceKind, EntryKey, EntryPort, Graph, HostOperationSpec, Node,
    NodeKind, SourceLocation, SourceMap, SourceOwner, Value, ValueType,
};
use blueprint_definition::{FunctionPurity, InterfaceVisibility};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
mod call_outputs;
mod host_signature_types;
mod trial;
pub use host_signature_types::{
    host_signature_for_operation, host_signatures_for_definition, host_signatures_with_context,
};
pub use trial::{graph_run_definition, trial_definition};
struct HostEventParameterRule {
    name: &'static str,
    data_type: PinType,
}
struct HostEventRule {
    host_event: &'static str,
    requires_scene_or_prefab: bool,
    required_target_kind: Option<blueprint::ObjectKind>,
    parameters: &'static [HostEventParameterRule],
}
const HOST_EVENT_RULES: &[HostEventRule] = &[HostEventRule {
    host_event: "audio.ended",
    requires_scene_or_prefab: true,
    required_target_kind: Some(blueprint::ObjectKind::AudioSource),
    parameters: &[
        HostEventParameterRule {
            name: "serial",
            data_type: PinType::Integer,
        },
        HostEventParameterRule {
            name: "reason",
            data_type: PinType::Text,
        },
    ],
}];

fn validate_host_event_rule(
    module: CompileModuleKind,
    handler: &EventHandlerDeclaration,
    event: &EventDeclaration,
    required_bindings: &BTreeMap<BindingId, blueprint::CompiledBindingRequirement>,
) -> Result<(), ProgramCompileError> {
    if handler
        .host_event
        .starts_with(blueprint_definition::BlueprintInputEvent::HOST_PREFIX)
    {
        if !matches!(module, CompileModuleKind::Blueprint { .. })
            || blueprint_definition::BlueprintInputEvent::from_host_event(&handler.host_event)
                .is_none()
            || handler.target.is_some()
            || !event.parameters.is_empty()
        {
            return Err(error("invalid standalone Blueprint input event contract"));
        }
        return Ok(());
    }
    let Some(rule) = HOST_EVENT_RULES
        .iter()
        .find(|rule| rule.host_event == handler.host_event)
    else {
        return Ok(());
    };
    if rule.requires_scene_or_prefab
        && !matches!(module, CompileModuleKind::Scene | CompileModuleKind::Prefab)
    {
        return Err(error(format!(
            "{} requires a Scene or Prefab host",
            rule.host_event
        )));
    }
    if let Some(expected_kind) = rule.required_target_kind {
        let target = handler.target.ok_or_else(|| {
            error(format!(
                "{} requires a {:?} target",
                rule.host_event, expected_kind
            ))
        })?;
        let actual_kind = match required_bindings.get(&target) {
            Some(blueprint::CompiledBindingRequirement::Local { object_kind }) => {
                Some(*object_kind)
            }
            _ => None,
        };
        if actual_kind != Some(expected_kind) {
            return Err(error(format!(
                "{} requires a {:?} target",
                rule.host_event, expected_kind
            )));
        }
    }
    if event.parameters.len() != rule.parameters.len()
        || event
            .parameters
            .iter()
            .zip(rule.parameters)
            .any(|(actual, expected)| {
                actual.name != expected.name || actual.data_type != expected.data_type
            })
    {
        return Err(error(format!(
            "{} has mismatched host event parameter signature",
            rule.host_event
        )));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub enum CompileModuleKind {
    Blueprint { main_graph: GraphId },
    Ui,
    Scene,
    Prefab,
    Effect,
    Utility,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramCompileError {
    pub graph: Option<GraphId>,
    pub node: Option<NodeId>,
    pub message: String,
}
impl std::fmt::Display for ProgramCompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} (graph {:?}, node {:?})",
            self.message, self.graph, self.node
        )
    }
}
impl std::error::Error for ProgramCompileError {}
impl ProgramCompileError {
    /// User-facing names resolved from the same frozen definition as compilation.
    pub fn describe(&self, definition: &BlueprintDefinition) -> String {
        let Some(graph) = self
            .graph
            .and_then(|id| definition.graphs.iter().find(|g| g.id == id))
        else {
            return self.message.clone();
        };
        let callable = definition
            .interfaces
            .iter()
            .find(|export| export.graph == Some(graph.id));
        let scope = callable.map_or_else(
            || format!("图“{}”", graph.name),
            |export| match export.kind {
                InterfaceKind::Task => format!("异步任务“{}”", export.name),
                InterfaceKind::Command => format!("命令“{}”", export.name),
                _ => format!("函数“{}”", export.name),
            },
        );
        match self
            .node
            .and_then(|id| graph.data.nodes.iter().find(|node| node.id == id))
        {
            Some(node) => format!("{scope} → 节点“{}”：{}", node.title, self.message),
            None => format!("{scope}：{}", self.message),
        }
    }
}
fn error(message: impl Into<String>) -> ProgramCompileError {
    ProgramCompileError {
        graph: None,
        node: None,
        message: message.into(),
    }
}
fn node_error(graph: GraphId, node: NodeId, message: impl Into<String>) -> ProgramCompileError {
    ProgramCompileError {
        graph: Some(graph),
        node: Some(node),
        message: message.into(),
    }
}
pub fn runtime_type(ty: PinType) -> Result<ValueType, ProgramCompileError> {
    Ok(match ty {
        PinType::Boolean => ValueType::Bool,
        PinType::Integer => ValueType::Int,
        PinType::Number => ValueType::Float,
        PinType::String => ValueType::Str,
        PinType::Text => ValueType::Text,
        PinType::Name => ValueType::Name,
        PinType::Color => ValueType::Color,
        PinType::Vector => ValueType::Vector,
        PinType::Object => ValueType::Object,
        PinType::Handle => ValueType::Handle,
        PinType::Resource => ValueType::Resource,
        PinType::Bytes => ValueType::Bytes,
        PinType::Any => ValueType::Any,
        PinType::NamedType(_)
        | PinType::ImportedType { .. }
        | PinType::LibraryType { .. }
        | PinType::ImportedLibraryType { .. } => {
            return Err(error(
                "nominal runtime type requires exact definition source context",
            ));
        }
        PinType::Flow => return Err(error("execution pin cannot be a runtime value")),
    })
}
pub fn author_type(ty: &ValueType) -> Result<PinType, ProgramCompileError> {
    Ok(match ty {
        ValueType::Bool => PinType::Boolean,
        ValueType::Int => PinType::Integer,
        ValueType::Float => PinType::Number,
        ValueType::Str => PinType::String,
        ValueType::Text => PinType::Text,
        ValueType::Name => PinType::Name,
        ValueType::Color => PinType::Color,
        ValueType::Vector => PinType::Vector,
        ValueType::Object => PinType::Object,
        ValueType::Handle => PinType::Handle,
        ValueType::Resource => PinType::Resource,
        ValueType::Bytes => PinType::Bytes,
        ValueType::Any => PinType::Any,
        ValueType::Typed(_) => {
            return Err(error(
                "typed host type requires a definition-qualified contract",
            ));
        }
        ValueType::None => return Err(error("nil cannot define a host port")),
    })
}
/// Validate the complete catalog without erasing nominal type contracts.
pub fn validate_host_catalog(specs: &[HostOperationSpec]) -> Result<(), ProgramCompileError> {
    let mut seen = BTreeSet::new();
    if specs.len() > HostOperation::ALL.len() {
        return Err(error("host catalog exceeds operation budget"));
    }
    for spec in specs {
        spec.validate().map_err(error)?;
        let mut names = BTreeSet::new();
        if !seen.insert(spec.operation) {
            return Err(error("ambiguous host operation catalog"));
        }
        if spec.inputs.len() > 256
            || spec.outputs.len() > 256
            || spec.inputs.iter().chain(&spec.outputs).any(|p| {
                p.name.len() > 256
                    || matches!(p.name.as_str(), "exec" | "then" | "completed")
                    || !names.insert(&p.name)
            })
        {
            return Err(error("host port identity or budget is invalid"));
        }
    }
    Ok(())
}
/// Compatibility inventory for scalar Host ports. Nominal operations require
/// `host_signatures_for_definition` or the exact frozen context variant.
pub fn host_signatures(
    specs: &[HostOperationSpec],
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    validate_host_catalog(specs)?;
    let scalar = specs
        .iter()
        .filter(|s| {
            !s.inputs
                .iter()
                .chain(&s.outputs)
                .any(|p| matches!(p.ty, ValueType::Typed(_)))
        })
        .cloned()
        .collect::<Vec<_>>();
    host_signatures_using(&scalar, &author_type)
}
fn host_signatures_using(
    specs: &[HostOperationSpec],
    resolve: &impl Fn(&ValueType) -> Result<PinType, ProgramCompileError>,
) -> Result<Vec<HostSignature>, ProgramCompileError> {
    validate_host_catalog(specs)?;
    specs
        .iter()
        .map(|s| {
            let convert = |p: &blueprint::HostParameter, d| {
                Ok(PinDefinition {
                    id: p.name.clone().into(),
                    label: p.name.clone().into(),
                    data_type: resolve(&p.ty)?,
                    direction: d,
                    port: None,
                })
            };
            Ok(HostSignature {
                operation: s.operation,
                version: s.version,
                inputs: s
                    .inputs
                    .iter()
                    .map(|p| convert(p, PinDirection::Input))
                    .collect::<Result<_, ProgramCompileError>>()?,
                outputs: s
                    .outputs
                    .iter()
                    .map(|p| convert(p, PinDirection::Output))
                    .collect::<Result<_, ProgramCompileError>>()?,
            })
        })
        .collect()
}
fn entry_ports(
    ports: &[PortDeclaration],
    resolver: &impl Fn(PinType) -> Result<ValueType, ProgramCompileError>,
) -> Result<Vec<EntryPort>, ProgramCompileError> {
    ports
        .iter()
        .map(|p| {
            Ok(EntryPort {
                id: p.id,
                name: p.name.clone(),
                ty: resolver(p.data_type)?,
            })
        })
        .collect()
}
fn runtime_id(id: NodeId) -> String {
    format!("editor_{id}")
}
fn input_event_entry_id(id: NodeId, phase: BlueprintInputPhase) -> String {
    match phase {
        BlueprintInputPhase::Pressed => runtime_id(id),
        BlueprintInputPhase::Released => format!("{}_released", runtime_id(id)),
    }
}
fn input_event_output(
    id: NodeId,
    pin: &str,
) -> Result<(String, &'static str), ProgramCompileError> {
    Ok(match pin {
        "pressed" => (
            input_event_entry_id(id, BlueprintInputPhase::Pressed),
            "then",
        ),
        "released" => (
            input_event_entry_id(id, BlueprintInputPhase::Released),
            "then",
        ),
        "key" => (format!("{}_key", runtime_id(id)), "out"),
        _ => return Err(error("unrecognized Input Event output")),
    })
}
fn location(
    owner: SourceOwner,
    graph: GraphId,
    node: &NodeData,
    index: Option<usize>,
) -> SourceLocation {
    SourceLocation {
        owner,
        graph,
        node: Some(node.id),
        pin: index.and_then(|i| node.pins.get(i).copied()),
        port: if matches!(node.property, NodeProperty::PublicInterface(_)) {
            None
        } else {
            index.and_then(|i| node.pin(i)).and_then(|p| p.port)
        },
    }
}

fn lower_input_event(
    runtime: &mut Graph,
    sources: &mut SourceMap,
    owner: SourceOwner,
    graph: GraphId,
    node: &NodeData,
    input: BlueprintInput,
) -> Result<(), ProgramCompileError> {
    for index in 0..node.pin_count() {
        let pin = node
            .pin(index)
            .ok_or_else(|| node_error(graph, node.id, "node pin index out of bounds"))?;
        let (id, port) = input_event_output(node.id, &pin.id)?;
        let (kind, debug_source, source_pin) = if pin.data_type == PinType::Flow {
            (NodeKind::BeginPlay, DebugSourceKind::Authored, None)
        } else {
            // Both phases match the same concrete key, so they share an implicit
            // parameter while preserving the existing parameterless host ABI.
            (
                NodeKind::Const {
                    value: Value::Name(input.id().into()),
                },
                DebugSourceKind::ParameterBinding,
                Some(index),
            )
        };
        let mut compiled = Node::new(&id, kind);
        compiled.label = Some(node.title.clone());
        runtime.add_node(compiled);
        sources
            .debug_sources
            .insert((graph, id.clone()), debug_source);
        sources.nodes.insert(
            (graph, id.clone()),
            location(owner, graph, node, source_pin),
        );
        sources.pins.insert(
            (graph, id, port.into()),
            location(owner, graph, node, Some(index)),
        );
    }
    Ok(())
}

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
fn lower(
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
fn runtime_port(
    graph: GraphId,
    node: &NodeData,
    index: usize,
) -> Result<String, ProgramCompileError> {
    let pin = node
        .pin(index)
        .ok_or_else(|| node_error(graph, node.id, "node pin index out of bounds"))?;
    let name = pin.id.as_ref();
    Ok(match (node.template, name, pin.direction) {
        (
            NodeTemplate::Add
            | NodeTemplate::Multiply
            | NodeTemplate::Subtract
            | NodeTemplate::Divide
            | NodeTemplate::Compare,
            "a",
            _,
        ) => "lhs".into(),
        (
            NodeTemplate::Add
            | NodeTemplate::Multiply
            | NodeTemplate::Subtract
            | NodeTemplate::Divide
            | NodeTemplate::Compare,
            "b",
            _,
        ) => "rhs".into(),
        (NodeTemplate::Add, "result", _) => "sum".into(),
        (NodeTemplate::Multiply, "result", _) => "prod".into(),
        (NodeTemplate::Subtract | NodeTemplate::Divide | NodeTemplate::Compare, "result", _) => {
            "out".into()
        }
        (
            NodeTemplate::Not | NodeTemplate::Convert | NodeTemplate::PrintString,
            "value",
            PinDirection::Input,
        ) => "in".into(),
        (_, "value", PinDirection::Output) if !node.template.requires_definition_context() => {
            "out".into()
        }
        _ => name.into(),
    })
}
pub struct CompileDefinitionInput<'a> {
    pub owner: SourceOwner,
    pub source: blueprint::DefinitionSourceKey,
    pub definition: &'a BlueprintDefinition,
    pub required_bindings: &'a BTreeMap<BindingId, blueprint::CompiledBindingRequirement>,
    pub host_specs: &'a [HostOperationSpec],
    pub library_catalog: &'a [crate::LibraryCatalogEntry],
    pub imports: &'a BTreeMap<ImportId, blueprint::CompiledPublicSignature>,
    pub module: CompileModuleKind,
}
pub fn compile_definition(
    input: CompileDefinitionInput<'_>,
) -> Result<CompiledProgram, ProgramCompileError> {
    compile_definition_with_types(input, &BTreeMap::new())
}
pub fn compile_definition_with_types(
    input: CompileDefinitionInput<'_>,
    types: &blueprint::TypeTable,
) -> Result<CompiledProgram, ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        host_specs,
        library_catalog,
        module,
        ..
    } = input;
    if owner.definition != definition.id {
        return Err(error("source owner definition mismatch"));
    }
    definition
        .validate(Default::default())
        .map_err(|e| error(e.to_string()))?;
    if let CompileModuleKind::Blueprint { main_graph } = module
        && (definition.graph(main_graph).is_none()
            || definition
                .main_event_graph
                .is_some_and(|main| main != main_graph))
    {
        return Err(error(
            "Blueprint main graph must match its actual current event canvas",
        ));
    }
    let library_sources =
        crate::function_library::resolve_frozen_library_types(definition, library_catalog)
            .map_err(error)?;
    let context = crate::typed_compiler::ResolvedTypeContext {
        definition: input.source,
        public_imports: input.imports,
        library_imports: &library_sources,
    };
    let signatures = host_signatures_with_context(definition, host_specs, &context)?;

    // Stage 1: resolve bindings, type tables, variables, locals, and events.
    let mut program = stage1_resolve_declarations(&input, types, &library_sources, &context)?;
    // Stage 2: lower each author graph's nodes, defaults, and connections.
    stage2_lower_graphs(
        &input,
        &context,
        &library_sources,
        &signatures,
        &mut program,
    )?;
    // Stage 3: register event handlers, callable entries, and public interfaces.
    stage3_register_entries_and_public_interfaces(
        &input,
        &context,
        &library_sources,
        &mut program,
    )?;
    // Stage 4: verify sync call cycles, entry data closures, returns, and program invariants.
    stage4_verify_program(definition, &program)?;
    Ok(program)
}

fn stage1_resolve_declarations(
    input: &CompileDefinitionInput<'_>,
    types: &blueprint::TypeTable,
    library_sources: &BTreeMap<crate::LibraryImportId, Arc<blueprint::LibraryTypeSource>>,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
) -> Result<CompiledProgram, ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        library_catalog,
        ..
    } = *input;
    let resolver = |ty: PinType| -> Result<ValueType, ProgramCompileError> {
        crate::typed_compiler::resolve_author_type_with_context(context, ty)
    };
    let mut program = CompiledProgram::new_with_source(owner, input.source).map_err(error)?;
    program.required_bindings = input.required_bindings.clone();
    if program.required_bindings.len() != definition.bindings.len() {
        return Err(error(
            "static required binding set differs from declaration",
        ));
    }
    for binding in &definition.bindings {
        let contract = program
            .required_bindings
            .get(&binding.id)
            .ok_or_else(|| error("static binding contract missing"))?;
        if !matches!(
            (binding.kind, contract),
            (
                BindingKind::Resource,
                blueprint::CompiledBindingRequirement::Resource { .. }
            ) | (
                BindingKind::LocalTarget,
                blueprint::CompiledBindingRequirement::Local { .. }
            )
        ) {
            return Err(error("static binding contract kind mismatch"));
        }
    }
    program.library_type_sources = library_sources.clone();
    program.types = crate::typed_compiler::compile_type_table(input.source, &definition.types)?;
    let references = crate::function_library::library_type_references(definition).map_err(error)?;
    let mut library_roots: BTreeMap<crate::LibraryImportId, BTreeSet<crate::TypeId>> =
        BTreeMap::new();
    for &ty in &references {
        if let PinType::LibraryType { import, type_id } = ty {
            library_roots.entry(import).or_default().insert(type_id);
        }
    }
    for (id, roots) in library_roots {
        let retained = definition
            .library_imports
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| error("library type import missing"))?;
        let (_, library) =
            crate::function_library::resolve_library_type_source(retained, library_catalog)
                .map_err(error)?;
        let declarations =
            crate::function_library::reachable_library_type_declarations(&library, &roots)
                .map_err(error)?;
        merge_type_table(
            &mut program.types,
            blueprint::compile_library_type_table(&library_sources[&id], &declarations)
                .map_err(error)?,
        )?;
    }
    for (outer, signature) in input.imports {
        for retained in &signature.declaration.required_library_types {
            let (source, library) =
                crate::function_library::resolve_library_type_source(retained, library_catalog)
                    .map_err(error)?;
            let frozen = signature
                .library_type_sources
                .get(&retained.id)
                .ok_or_else(|| error("frozen public library type source missing"))?;
            if frozen != &source {
                return Err(error(
                    "frozen public library type provenance differs from actual catalog",
                ));
            }
            let mut roots = BTreeSet::new();
            for port in signature
                .declaration
                .inputs
                .iter()
                .chain(&signature.declaration.outputs)
            {
                match port.data_type {
                    PinType::LibraryType { import, type_id } if import == retained.id => {
                        roots.insert(type_id);
                    }
                    PinType::ImportedLibraryType {
                        library, type_id, ..
                    } if library == retained.id => {
                        roots.insert(type_id);
                    }
                    _ => {}
                }
            }
            for ty in &references {
                if let PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id,
                } = *ty
                    && import == *outer
                    && library == retained.id
                {
                    roots.insert(type_id);
                }
            }
            let declarations =
                crate::function_library::reachable_library_type_declarations(&library, &roots)
                    .map_err(error)?;
            merge_type_table(
                &mut program.types,
                blueprint::compile_library_type_table(frozen, &declarations).map_err(error)?,
            )?;
        }
    }
    program.import_signatures = input
        .imports
        .iter()
        .map(|(id, s)| Ok((*id, normalize_compiled_signature(s)?)))
        .collect::<Result<_, ProgramCompileError>>()?;
    for signature in input.imports.values() {
        let table = crate::typed_compiler::compile_type_table(
            signature.definition_source,
            &signature.declaration.required_types,
        )?;
        for (key, value) in table {
            if let Some(prior) = program.types.insert(key, value.clone())
                && prior != value
            {
                return Err(error("conflicting frozen type contract"));
            }
        }
    }

    {
        let mut pending: Vec<_> = program.types.keys().cloned().collect();
        for signature in program.import_signatures.values() {
            pending.extend(
                signature
                    .inputs
                    .iter()
                    .chain(&signature.outputs)
                    .filter_map(|p| {
                        if let ValueType::Typed(key) = &p.ty {
                            Some(key.clone())
                        } else {
                            None
                        }
                    }),
            );
        }
        let mut visited = BTreeSet::new();
        while let Some(key) = pending.pop() {
            if !visited.insert(key.clone()) {
                continue;
            }
            let value = types
                .get(&key)
                .or_else(|| program.types.get(&key))
                .ok_or_else(|| error("exact imported type table missing"))?
                .clone();
            match &value {
                blueprint::CompiledTypeDeclaration::Array {
                    element: ValueType::Typed(key),
                    ..
                } => pending.push(key.clone()),
                blueprint::CompiledTypeDeclaration::Struct { fields } => {
                    pending.extend(fields.values().filter_map(|f| {
                        if let ValueType::Typed(key) = &f.data_type {
                            Some(key.clone())
                        } else {
                            None
                        }
                    }))
                }
                _ => {}
            }
            if let Some(prior) = program.types.insert(key, value.clone())
                && prior != value
            {
                return Err(error("conflicting exact frozen type source"));
            }
        }
        blueprint::validate_type_table(&program.types).map_err(error)?;
    }
    for import in &definition.imports {
        let resolved = input
            .imports
            .get(&import.id)
            .ok_or_else(|| error("resolved code import contract missing"))?;
        let normalized = normalize_compiled_signature(resolved)?;
        let mut author = import.signature.clone();
        normalize_declaration_signature(&mut author, resolved.definition_source)?;
        if normalized.declaration != author {
            return Err(error(
                "resolved import signature differs from author projection",
            ));
        }
        if !matches!(
            program.required_bindings.get(&import.binding),
            Some(blueprint::CompiledBindingRequirement::Resource { .. })
        ) {
            return Err(error("import requires resource binding contract"));
        }
        program.import_templates.insert(
            import.id,
            blueprint::CompiledInterfaceImportTemplate {
                binding: import.binding,
                signature: normalized.declaration,
            },
        );
    }
    for graph in &definition.graphs {
        let mut locals = BTreeMap::new();
        for local in &graph.locals {
            let default = crate::typed_compiler::compile_author_value_with_context(
                definition,
                context,
                &program.types,
                &local.default,
                local.data_type,
            )?;
            locals.insert(
                local.id,
                blueprint::CompiledLocalVariable {
                    id: local.id,
                    name: local.name.clone(),
                    data_type: resolver(local.data_type)?,
                    default,
                },
            );
        }
        if !locals.is_empty() {
            program.locals.insert(graph.id, locals);
        }
    }
    for variable in &definition.variables {
        let value = &variable.default;
        value
            .validate_type(variable.data_type)
            .map_err(|e| error(e.to_string()))?;
        let ty = resolver(
            blueprint_definition::variable_type(definition, variable)
                .map_err(|e| error(e.to_string()))?,
        )?;
        if let AuthorValue::Binding(id) = value {
            let actual = match program
                .required_bindings
                .get(id)
                .ok_or_else(|| error("variable binding is unresolved"))?
            {
                blueprint::CompiledBindingRequirement::Local { .. } => ValueType::Handle,
                blueprint::CompiledBindingRequirement::Resource { .. } => ValueType::Resource,
            };

            if !ty.can_cast_from(&actual) {
                return Err(error(
                    "initial binding changes the declared variable signature",
                ));
            }
            program.variable_bindings.insert(variable.id, *id);
        }
        program.variables.insert(
            variable.id,
            (
                ty,
                crate::typed_compiler::compile_author_value_with_context(
                    definition,
                    context,
                    &program.types,
                    value,
                    variable.data_type,
                )?,
            ),
        );
    }
    for event in &definition.events {
        program
            .event_schemas
            .insert(event.id, entry_ports(&event.parameters, &resolver)?);
    }
    for interface in &definition.interfaces {
        if interface.kind == InterfaceKind::Event
            && interface.visibility == InterfaceVisibility::Public
            && let Some(event) = interface.event
        {
            program.public_events.insert(event);
        }
    }
    Ok(program)
}

fn stage2_lower_graphs(
    input: &CompileDefinitionInput<'_>,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
    library_sources: &BTreeMap<crate::LibraryImportId, Arc<blueprint::LibraryTypeSource>>,
    signatures: &[HostSignature],
    program: &mut CompiledProgram,
) -> Result<(), ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        host_specs,
        library_catalog,
        module,
        ..
    } = *input;
    let resolver = |ty: PinType| -> Result<ValueType, ProgramCompileError> {
        crate::typed_compiler::resolve_author_type_with_context(context, ty)
    };
    // Definition validation requires the two phases of each Input Event to share one chord.
    let input_keys = definition
        .handlers
        .iter()
        .filter_map(|handler| {
            let binding = BlueprintInputEvent::from_host_event(&handler.host_event)?;
            (binding.phase == BlueprintInputPhase::Pressed)
                .then_some(((handler.graph, handler.entry), binding.input))
        })
        .collect::<BTreeMap<_, _>>();
    for graph in &definition.graphs {
        let mut runtime = Graph::new();
        let nodes: BTreeMap<_, _> = graph.data.nodes.iter().map(|n| (n.id, n)).collect();
        let mut connections = Vec::with_capacity(graph.data.connections.len());
        for edge in &graph.data.connections {
            let from = *nodes
                .get(&edge.from_node)
                .ok_or_else(|| ProgramCompileError {
                    graph: Some(graph.id),
                    node: Some(edge.from_node),
                    message: "connection references missing source node".into(),
                })?;
            let to = *nodes
                .get(&edge.to_node)
                .ok_or_else(|| ProgramCompileError {
                    graph: Some(graph.id),
                    node: Some(edge.to_node),
                    message: "connection references missing target node".into(),
                })?;
            if from.enabled && to.enabled {
                connections.push((edge, from, to));
            }
        }
        let connected_inputs: BTreeSet<_> = connections
            .iter()
            .map(|(edge, _, _)| (edge.to_node, edge.to_pin))
            .collect();
        for node in graph.data.nodes.iter().filter(|n| n.enabled) {
            if node.template == NodeTemplate::InputEvent {
                let key =
                    input_keys
                        .get(&(graph.id, node.id))
                        .ok_or_else(|| ProgramCompileError {
                            graph: Some(graph.id),
                            node: Some(node.id),
                            message: "Input Event lacks a valid Pressed binding".into(),
                        })?;
                lower_input_event(
                    &mut runtime,
                    &mut program.sources,
                    owner,
                    graph.id,
                    node,
                    *key,
                )?;
                continue;
            }
            if matches!(node.property,NodeProperty::Binding(Some(id)) if !program.required_bindings.contains_key(&id))
            {
                return Err(node_error(graph.id, node.id, "node binding is unresolved"));
            }
            if node.template.has_dynamic_signature()
                && (node.template != NodeTemplate::BeginPlay || !node.dynamic_pins.is_empty())
            {
                let expected = node_signature(definition, graph.id, node, signatures)
                    .map_err(|e| node_error(graph.id, node.id, e.to_string()))?;
                if node.dynamic_pins != expected {
                    return Err(node_error(graph.id, node.id, "node signature NeedsRebind"));
                }
            }
            let library_call = if node.template == NodeTemplate::LibraryCall {
                if let NodeProperty::LibraryCall(property) = &node.property
                    && let Ok((_, spec, _)) = definition.library_callable(property)
                    && spec.host_context.is_some_and(|context| {
                        context.bound_object_kind() == Some(blueprint::ObjectKind::Animator)
                    })
                    && !matches!(module, CompileModuleKind::Scene)
                {
                    return Err(ProgramCompileError {
                        graph: Some(graph.id),
                        node: Some(node.id),
                        message: "Animator 函数对象上下文首版仅支持 Scene 端点".into(),
                    });
                }
                Some(
                    crate::function_library::resolve_call(
                        definition,
                        node,
                        library_catalog,
                        library_sources,
                    )
                    .map_err(|message| ProgramCompileError {
                        graph: Some(graph.id),
                        node: Some(node.id),
                        message,
                    })?,
                )
            } else {
                None
            };
            let kind = if let Some(call) = &library_call {
                if let Some(expected) = call
                    .spec()
                    .host_context
                    .and_then(|context| context.bound_object_kind())
                {
                    if let Some(binding) = call.context_target()
                        && program.required_bindings.get(&binding)
                            != Some(&blueprint::CompiledBindingRequirement::Local {
                                object_kind: expected,
                            })
                    {
                        return Err(ProgramCompileError {
                            graph: Some(graph.id),
                            node: Some(node.id),
                            message: format!("函数对象绑定需要当前实例的 {expected:?} LocalTarget"),
                        });
                    }
                }
                if let Some(import_id) = call.public_context_import() {
                    let import = definition
                        .imports
                        .iter()
                        .find(|import| import.id == import_id)
                        .ok_or_else(|| error("公开属性 import 不属于当前定义"))?;
                    if !matches!(
                        program.required_bindings.get(&import.binding),
                        Some(blueprint::CompiledBindingRequirement::Resource {
                            resource_kind: blueprint::ResourceKind::Ui
                        })
                    ) {
                        return Err(error("公开属性上下文需要 UI Resource import"));
                    }
                    // The actual endpoint is the UI Resource binding above. Shared
                    // behavior may keep its code in a BlueprintLibrary source.
                    // The existing import loop normalized and checked the whole
                    // frozen CompiledPublicSignature against the author projection.
                    if !input.imports.contains_key(&import_id) {
                        return Err(error("公开属性缺少完整冻结接口合同"));
                    }
                }
                program.required_library_calls.push(call.clone());
                Ok(if call.is_task() {
                    NodeKind::LibraryTask { call: call.clone() }
                } else {
                    NodeKind::LibraryFunction { call: call.clone() }
                })
            } else {
                lower(graph.id, node, definition, &resolver)
            }
            .map_err(|mut e| {
                e.graph = Some(graph.id);
                e.node = Some(node.id);
                e
            })?;
            let id = runtime_id(node.id);
            let mut compiled = Node::new(&id, kind);
            compiled.label = Some(node.title.clone());
            runtime.add_node(compiled);
            program
                .sources
                .debug_sources
                .insert((graph.id, id.clone()), blueprint::DebugSourceKind::Authored);
            program.sources.nodes.insert(
                (graph.id, id.clone()),
                location(owner, graph.id, node, None),
            );
            for i in 0..node.pin_count() {
                // Event data ports belong to the synthesized invocation Input below.
                if matches!(
                    node.template,
                    NodeTemplate::BeginPlay | NodeTemplate::FunctionEntry
                ) && node.pin(i).is_some_and(|pin| pin.port.is_some())
                {
                    continue;
                }
                let port_name = runtime_port(graph.id, node, i)?;
                program.sources.pins.insert(
                    (graph.id, id.clone(), port_name.clone()),
                    location(owner, graph.id, node, Some(i)),
                );
                if let NodeProperty::PublicInterface(p) = &node.property
                    && let (Some(import), Some(port)) =
                        (p.import, node.pin(i).and_then(|pin| pin.port))
                {
                    let q = definition
                        .imports
                        .iter()
                        .find(|v| v.id == import)
                        .ok_or_else(|| node_error(graph.id, node.id, "public import missing"))?
                        .signature
                        .qualified;
                    program
                        .sources
                        .public_ports
                        .insert((graph.id, id.clone(), port_name), (q, port));
                }
            }
            if matches!(
                node.template,
                NodeTemplate::BeginPlay | NodeTemplate::FunctionEntry
            ) {
                for index in 0..node.pin_count() {
                    let pin = node.pin(index).ok_or_else(|| {
                        node_error(graph.id, node.id, "node pin index out of bounds")
                    })?;
                    let Some(port) = pin.port else {
                        continue;
                    };
                    let input_id = format!("{id}_event_{port}");
                    runtime.add_node(Node::new(
                        &input_id,
                        NodeKind::Input {
                            name: port.to_string(),
                            ty: resolver(pin.data_type)?,
                        },
                    ));
                    let source = location(owner, graph.id, node, Some(index));
                    program.sources.debug_sources.insert(
                        (graph.id, input_id.clone()),
                        blueprint::DebugSourceKind::ParameterBinding,
                    );
                    program
                        .sources
                        .nodes
                        .insert((graph.id, input_id.clone()), source.clone());
                    program
                        .sources
                        .pins
                        .insert((graph.id, input_id, "out".into()), source);
                }
            }
            if let NodeProperty::HostCall(call) = &node.property
                && let Some(operation) = call.operation
            {
                let spec = host_specs
                    .iter()
                    .find(|s| s.operation == operation && s.version == call.version)
                    .ok_or_else(|| error("host spec unavailable"))?;
                if !program.required_specs.contains(spec) {
                    program.required_specs.push(spec.clone());
                }
            }
            let mut defaults: Vec<(String, Value)> = match (&node.template, &node.property) {
                (NodeTemplate::LibraryCall, NodeProperty::LibraryCall(property)) => {
                    let call = library_call.as_ref().ok_or_else(|| {
                        node_error(graph.id, node.id, "library binding unresolved")
                    })?;
                    let import = property.import.ok_or_else(|| {
                        node_error(graph.id, node.id, "library import unselected")
                    })?;
                    let mut defaults = Vec::new();
                    for (id, field) in call.inputs() {
                        let value = if let Some(value) = property.input_overrides.get(id) {
                            Some(
                                definition
                                    .library_call_value_local(
                                        import,
                                        field.value_type,
                                        &field.constraints,
                                        value,
                                    )
                                    .map_err(|e| error(e.to_string()))?,
                            )
                        } else {
                            None
                        };
                        if let Some(value) = value.as_ref().or(field.default.as_ref()) {
                            defaults.push((
                                id.to_string(),
                                call.project_input_default(
                                    &program.types,
                                    id,
                                    value,
                                    Default::default(),
                                )
                                .map_err(|e| error(e.to_string()))?,
                            ));
                        }
                    }
                    defaults
                }
                (NodeTemplate::Branch, NodeProperty::Boolean(v)) => {
                    vec![("condition".into(), Value::Bool(*v))]
                }
                (NodeTemplate::Delay, NodeProperty::Duration(v)) => {
                    vec![("duration".into(), Value::Float(*v))]
                }
                (NodeTemplate::PrintString, NodeProperty::PrintString(v)) => vec![
                    ("in".into(), Value::Str(v.text.clone())),
                    ("print_to_screen".into(), Value::Bool(v.print_to_screen)),
                    ("print_to_log".into(), Value::Bool(v.print_to_log)),
                    ("text_color".into(), Value::Color(v.color.rgba())),
                    ("duration".into(), Value::Float(v.duration)),
                    ("key".into(), Value::Name(v.key.clone())),
                ],
                (NodeTemplate::FormatText, NodeProperty::Text(v)) => {
                    std::iter::once(("format".into(), Value::Str(v.clone())))
                        .chain(
                            (0..node.format_text_arguments)
                                .map(|i| (format!("arg{i}"), Value::Str(String::new()))),
                        )
                        .collect()
                }
                (NodeTemplate::Timeline, _) => vec![("new_time".into(), Value::Float(0.0))],
                (NodeTemplate::MathExpression, NodeProperty::Text(source)) => {
                    let parsed = blueprint_definition::MathExpression::parse(source)
                        .map_err(error)?;
                    parsed
                        .inputs()
                        .iter()
                        .map(|input| {
                            let default_val = match input.data_type {
                                blueprint_definition::MathExprType::Number => Value::Float(0.0),
                                blueprint_definition::MathExprType::Boolean => Value::Bool(false),
                                blueprint_definition::MathExprType::Vector => {
                                    Value::Vector([0.0, 0.0, 0.0])
                                }
                            };
                            (input.name.clone(), default_val)
                        })
                        .collect()
                }
                (NodeTemplate::Append, _) => vec![
                    ("a".into(), Value::Str(String::new())),
                    ("b".into(), Value::Str(String::new())),
                ],
                _ => {
                    let mut defaults = Vec::new();
                    for index in 0..node.pin_count() {
                        let pin = node.pin(index).ok_or_else(|| {
                            node_error(graph.id, node.id, "node pin index out of bounds")
                        })?;
                        if pin.direction == PinDirection::Input
                            && let Some(value) = node.template.flow_input_default(&pin.id)
                        {
                            let value = crate::typed_compiler::compile_author_value_with_context(
                                definition, context, &program.types, &value, pin.data_type,
                            )?;
                            defaults.push((pin.id.to_string(), value));
                        }
                    }
                    defaults
                }
            };
            for (key, value) in defaults.drain(..) {
                let pin_index = (0..node.pin_count())
                    .find(|i| runtime_port(graph.id, node, *i).ok().as_deref() == Some(key.as_str()));
                if pin_index.is_some_and(|i| connected_inputs.contains(&(node.id, node.pins[i]))) {
                    continue;
                }
                let default_id = format!("{id}_{key}_default");
                program.sources.debug_sources.insert(
                    (graph.id, default_id.clone()),
                    blueprint::DebugSourceKind::GeneratedDefault,
                );
                runtime.add_node(Node::new(&default_id, NodeKind::Const { value }));
                runtime
                    .connect(&default_id, "out", &id, &key)
                    .map_err(error)?;
                let loc = location(owner, graph.id, node, pin_index);
                program
                    .sources
                    .nodes
                    .insert((graph.id, default_id.clone()), loc.clone());
                program
                    .sources
                    .pins
                    .insert((graph.id, default_id, "out".into()), loc);
            }
        }
        let mut flow_sources = BTreeSet::new();
        for (edge, from, to) in connections {
            let fi = from.pin_index(edge.from_pin).ok_or_else(|| {
                node_error(graph.id, from.id, "connection references missing source pin")
            })?;
            let ti = to.pin_index(edge.to_pin).ok_or_else(|| {
                node_error(graph.id, to.id, "connection references missing target pin")
            })?;
            let from_pin = from
                .pin(fi)
                .ok_or_else(|| node_error(graph.id, from.id, "source pin index out of bounds"))?;
            let to_pin = to
                .pin(ti)
                .ok_or_else(|| node_error(graph.id, to.id, "target pin index out of bounds"))?;
            if to.template == NodeTemplate::LibraryCall && from_pin.data_type != to_pin.data_type {
                return Err(ProgramCompileError {
                    graph: Some(graph.id),
                    node: Some(to.id),
                    message: format!(
                        "函数库输入引脚“{}”要求精确类型，请使用显式转换节点",
                        to_pin.label
                    ),
                });
            }
            let is_flow = from_pin.data_type == PinType::Flow;
            let (from_id, from_port) = if from.template == NodeTemplate::InputEvent {
                let (id, port) = input_event_output(from.id, &from_pin.id)?;
                (id, port.to_owned())
            } else if !is_flow
                && matches!(
                    from.template,
                    NodeTemplate::BeginPlay | NodeTemplate::FunctionEntry
                )
            {
                let port = from_pin
                    .port
                    .ok_or_else(|| error("event output lacks a declared port"))?;
                (
                    format!("{}_event_{port}", runtime_id(from.id)),
                    "out".into(),
                )
            } else {
                (runtime_id(from.id), runtime_port(graph.id, from, fi)?)
            };
            if is_flow {
                if !flow_sources.insert((from.id, edge.from_pin)) {
                    return Err(error("execution output has multiple targets"));
                }
                let target_id = runtime_id(to.id);
                // 原有节点只有一个执行入口；多入口指令需要保留目标角色。
                let target_role = if matches!(
                    runtime.nodes[&target_id].kind,
                    NodeKind::FlowControl(_) | NodeKind::Timeline(_)
                ) {
                    to_pin.id.as_ref()
                } else {
                    "exec"
                };
                runtime
                    .connect_execution_pin(&from_id, &from_port, &target_id, target_role)
                    .map_err(error)?;
            } else {
                runtime
                    .connect(
                        &from_id,
                        &from_port,
                        &runtime_id(to.id),
                        &runtime_port(graph.id, to, ti)?,
                    )
                    .map_err(error)?;
            }
        }
        for node in graph
            .data
            .nodes
            .iter()
            .filter(|n| n.enabled && n.template.requires_definition_context())
        {
            let compiled = &runtime.nodes[&runtime_id(node.id)];
            if let Some(key) = compiled
                .input_types
                .keys()
                .find(|key| !compiled.inputs.contains_key(*key))
            {
                let label = (0..node.pin_count())
                    .find(|index| runtime_port(graph.id, node, *index).ok().as_deref() == Some(key.as_str()))
                    .and_then(|index| node.pin(index))
                    .map(|pin| pin.label.to_string())
                    .unwrap_or_else(|| key.clone());
                return Err(ProgramCompileError {
                    graph: Some(graph.id),
                    node: Some(node.id),
                    message: format!("必需的数据输入引脚“{label}”未连接"),
                });
            }
        }
        program.graphs.insert(graph.id, Arc::new(runtime));
    }
    Ok(())
}

fn stage3_register_entries_and_public_interfaces(
    input: &CompileDefinitionInput<'_>,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
    library_sources: &BTreeMap<crate::LibraryImportId, Arc<blueprint::LibraryTypeSource>>,
    program: &mut CompiledProgram,
) -> Result<(), ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        module,
        ..
    } = *input;
    let resolver = |ty: PinType| -> Result<ValueType, ProgramCompileError> {
        crate::typed_compiler::resolve_author_type_with_context(context, ty)
    };
    for (order, handler) in definition.handlers.iter().enumerate() {
        if let Some(id) = handler.target {
            let Some(blueprint::CompiledBindingRequirement::Local { object_kind }) =
                program.required_bindings.get(&id)
            else {
                return Err(error("handler target binding is unresolved"));
            };
            if matches!(module, CompileModuleKind::Ui)
                && *object_kind != blueprint::ObjectKind::UiWidget
            {
                return Err(error("handler target binding category mismatch"));
            }
        }
        let graph = definition
            .graph(handler.graph)
            .ok_or_else(|| error("handler references a missing graph"))?;
        let node = graph
            .nodes
            .iter()
            .find(|n| n.id == handler.entry)
            .ok_or_else(|| error("event entry is missing"))?;
        let event = definition
            .events
            .iter()
            .find(|e| e.id == handler.event)
            .ok_or_else(|| error("handler references an undeclared event"))?;
        validate_host_event_rule(module, handler, event, &program.required_bindings)?;
        let input_binding = BlueprintInputEvent::from_host_event(&handler.host_event);
        if !node.enabled {
            if input_binding.is_some() {
                continue;
            }
            return Err(error("event entry is disabled"));
        }
        let node_id = if node.template == NodeTemplate::InputEvent {
            let binding = input_binding.ok_or_else(|| error("invalid Input Event binding"))?;
            input_event_entry_id(node.id, binding.phase)
        } else {
            runtime_id(node.id)
        };
        let key = EntryKey::Handler(handler.id);
        program.entries.insert(
            key,
            CompiledEntry {
                graph: handler.graph,
                node: node_id,
                inputs: entry_ports(&event.parameters, &resolver)?,
                outputs: Vec::new(),
            },
        );
        program.handlers.push(CompiledHandler {
            event: handler.event,
            entry: key,
            order: order as u32,
            host_event: handler.host_event.clone(),
            target: handler.target,
        });
        let startup = match module {
            CompileModuleKind::Blueprint { .. } => "blueprint.ready",
            CompileModuleKind::Ui => "ui.mount",
            CompileModuleKind::Scene => "scene.ready",
            CompileModuleKind::Prefab => "prefab.ready",
            CompileModuleKind::Effect => "effect.ready",
            CompileModuleKind::Utility => "",
        };
        if handler.host_event == startup && handler.target.is_none() {
            program.startup.push(key);
        }
    }
    for export in &definition.interfaces {
        if matches!(
            export.kind,
            InterfaceKind::Function | InterfaceKind::Command | InterfaceKind::Task
        ) {
            let gid = export
                .graph
                .ok_or_else(|| error("interface graph is unselected"))?;
            let graph = definition
                .graph(gid)
                .ok_or_else(|| error("interface references a missing graph"))?;
            let entries: Vec<_> = graph
                .nodes
                .iter()
                .filter(|n| {
                    n.enabled
                        && n.template
                            == (if export.kind == InterfaceKind::Function {
                                NodeTemplate::FunctionEntry
                            } else {
                                NodeTemplate::BeginPlay
                            })
                })
                .collect();
            if entries.len() != 1 {
                return Err(ProgramCompileError {
                    graph: Some(gid),
                    node: None,
                    message: "函数子图必须包含唯一的函数入口；旧事件入口不受支持，请重新创建函数"
                        .into(),
                });
            }
            let key = if export.kind == InterfaceKind::Task {
                EntryKey::Task(export.id)
            } else {
                EntryKey::Function(export.id)
            };
            if matches!(key, EntryKey::Function(_)) {
                program.function_purities.insert(export.id, export.purity);
            }
            program.entries.insert(
                key,
                CompiledEntry {
                    graph: gid,
                    node: runtime_id(entries[0].id),
                    inputs: entry_ports(&export.inputs, &resolver)?,
                    outputs: entry_ports(&export.outputs, &resolver)?,
                },
            );
        }
    }
    for export in &definition.interfaces {
        if export.visibility != InterfaceVisibility::Public {
            continue;
        }
        let qualified = QualifiedInterface {
            project: owner.project,
            owner_asset: owner.resource,
            definition: definition.id,
            export: export.id,
        };
        // Incomplete or non-public callables stay local. Every exposed interface carries
        // its resolved type signature and exact definition source.
        let declaration_source = DeclarationSource {
            project: owner.project,
            asset: owner.resource,
            definition: definition.id,
            pinned_revision: match input.source.resource.version {
                blueprint::ResourceVersion::Published { revision } => Some(revision),
                _ => None,
            },
        };
        if let Ok(mut signature) =
            public_interface_signature_with_source(definition, qualified, declaration_source)
        {
            signature.declaration_source = Some(declaration_source);
            program.public_signatures.insert(
                export.id,
                blueprint::CompiledPublicSignature {
                    declaration: signature.clone(),
                    definition_source: input.source,
                    inputs: entry_ports(&signature.inputs, &resolver)?,
                    outputs: entry_ports(&signature.outputs, &resolver)?,
                    type_sources: compiled_import_sources(input.imports)?,
                    library_type_sources: compiled_library_sources(library_sources, input.imports)?,
                },
            );
            let implementation = match export.kind {
                InterfaceKind::Property => CompiledPublicImplementation::Property {
                    variable: export
                        .variable
                        .ok_or_else(|| error("public property variable is unselected"))?,
                },
                InterfaceKind::Command | InterfaceKind::Function => {
                    CompiledPublicImplementation::Entry {
                        entry: EntryKey::Function(export.id),
                    }
                }
                InterfaceKind::Event => {
                    let event = definition
                        .events
                        .iter()
                        .find(|e| Some(e.id) == export.event)
                        .ok_or_else(|| error("public event references a missing event"))?;
                    CompiledPublicImplementation::Event {
                        event: event.id,
                        port_map: signature
                            .inputs
                            .iter()
                            .zip(&event.parameters)
                            .map(|(a, b)| (a.id, b.id))
                            .collect(),
                    }
                }
                InterfaceKind::Task => CompiledPublicImplementation::Entry {
                    entry: EntryKey::Task(export.id),
                },
            };
            program.public_interfaces.insert(
                export.id,
                CompiledPublicInterface {
                    signature,
                    implementation,
                },
            );
        }
    }
    Ok(())
}

fn stage4_verify_program(
    definition: &BlueprintDefinition,
    program: &CompiledProgram,
) -> Result<(), ProgramCompileError> {
    validate_sync_entries(definition)?;
    let mut flow_work = call_outputs::Work::default();
    for entry in program.entries.values() {
        let graph = &program.graphs[&entry.graph];
        let reachable = entry_data_closure(graph, entry, &program.sources, &mut flow_work)?;
        for id in reachable {
            let node = &graph.nodes[id];
            if let NodeKind::Input { name, .. } = &node.kind
                && !entry.inputs.iter().any(|p| p.id.to_string() == *name)
            {
                return Err(ProgramCompileError {
                    graph: Some(entry.graph),
                    node: program
                        .sources
                        .nodes
                        .get(&(entry.graph, node.id.clone()))
                        .and_then(|source| source.node),
                    message: "parameter is not declared by this execution entry".into(),
                });
            }
        }
    }

    validate_entry_returns(program, definition)?;
    program.validate().map_err(error)?;
    for graph in program.graphs.values() {
        graph.validate().map_err(error)?;
    }
    Ok(())
}

/// Execution follows only flow edges. Each executed node may additionally read
/// a transitive data dependency, whose flow successors are not executed by that
/// read. Keep the two walks separate so another handler's unrelated parameters
/// do not leak into this entry's parameter contract.
fn entry_data_closure<'a>(
    graph: &'a Graph,
    entry: &'a CompiledEntry,
    sources: &SourceMap,
    work: &mut call_outputs::Work,
) -> Result<BTreeSet<&'a str>, ProgramCompileError> {
    let mut executed = BTreeSet::new();
    let mut pending = vec![entry.node.as_str()];
    while let Some(id) = pending.pop() {
        if !executed.insert(id) {
            continue;
        }
        let node = graph
            .nodes
            .get(id)
            .ok_or_else(|| error("execution entry references a missing node"))?;
        pending.extend(node.execution_outputs.values().map(String::as_str));
    }
    let mut reachable = BTreeSet::new();
    let mut consumed_calls = BTreeSet::new();
    pending.extend(executed.iter().copied());
    while let Some(id) = pending.pop() {
        if !reachable.insert(id) {
            continue;
        }
        let node = graph
            .nodes
            .get(id)
            .ok_or_else(|| error("entry data dependency references a missing node"))?;
        for (source, _) in node.inputs.values() {
            let input = graph
                .nodes
                .get(source)
                .ok_or_else(|| error("entry data dependency references a missing node"))?;
            if matches!(
                input.kind,
                NodeKind::CallFunction {
                    purity: FunctionPurity::Impure,
                    ..
                } | NodeKind::CallTask { .. }
            ) {
                consumed_calls.insert(source.as_str());
            }
            pending.push(source.as_str());
        }
    }
    for call in consumed_calls {
        if !call_outputs::read_before_call(graph, &entry.node, call, executed.contains(call), work)?
        {
            continue;
        }
        return Err(ProgramCompileError {
            graph: Some(entry.graph),
            node: sources
                .nodes
                .get(&(entry.graph, call.to_owned()))
                .and_then(|source| source.node),
            message: if matches!(graph.nodes[call].kind, NodeKind::CallTask { .. }) {
                "存在未执行此任务就读取返回值的路径，请检查执行流和分支顺序".into()
            } else {
                "存在未执行此非纯函数就读取返回值的路径，请检查执行流和分支顺序".into()
            },
        });
    }
    Ok(reachable)
}

#[doc(hidden)]
pub fn validate_sync_entries(definition: &BlueprintDefinition) -> Result<(), ProgramCompileError> {
    let def = definition;
    let interfaces: BTreeMap<_, _> = def.interfaces.iter().map(|item| (item.id, item)).collect();
    let graphs: BTreeMap<_, _> = def
        .graphs
        .iter()
        .map(|item| (item.id, &item.data))
        .collect();
    let mut calls = blueprint_definition::SyncCallGraph::default();
    for export in &def.interfaces {
        if !matches!(
            export.kind,
            InterfaceKind::Function | InterfaceKind::Command
        ) {
            continue;
        }
        let graph = export
            .graph
            .ok_or_else(|| error("function graph is missing"))?;
        let data = graphs
            .get(&graph)
            .ok_or_else(|| error("function graph missing"))?;
        for node in data.nodes.iter().filter(|node| node.enabled) {
            let child = match &node.property {
                NodeProperty::Export(Some(id)) if node.template == NodeTemplate::CallFunction => {
                    Some(*id)
                }
                NodeProperty::Collection(p) if node.template == NodeTemplate::ForEach => p.body,
                _ => None,
            };
            if export.purity == FunctionPurity::Pure {
                if matches!(&node.property, NodeProperty::LibraryCall(call)
                    if call.error_mode == blueprint_definition::LibraryErrorMode::CaptureBusiness)
                {
                    return Err(ProgramCompileError {
                        graph: export.graph,
                        node: Some(node.id),
                        message: "pure function cannot contain explicit business capture flow"
                            .into(),
                    });
                }
                if child.is_some_and(|id| {
                    interfaces.get(&id).is_none_or(|i| {
                        i.kind != InterfaceKind::Function || i.purity != FunctionPurity::Pure
                    })
                }) {
                    return Err(ProgramCompileError {
                        graph: export.graph,
                        node: Some(node.id),
                        message: "pure function cannot call an impure function or task".into(),
                    });
                }
                // Preserve the specific call-chain diagnostic before classifying
                // generic writes (including library implementations) as effects.
                if blueprint_definition::node_semantics(def, node)
                    .map_err(|e| error(e.to_string()))?
                    .has_external_effect
                {
                    return Err(ProgramCompileError {
                        graph: export.graph,
                        node: Some(node.id),
                        message: "pure function cannot produce external effects".into(),
                    });
                }
            }
            if blueprint_definition::node_semantics(def, node)
                .map_err(|e| node_error(graph, node.id, e.to_string()))?
                .may_suspend
                || node.template == NodeTemplate::SubscribePublicSignal
            {
                return Err(ProgramCompileError {
                    graph: export.graph,
                    node: Some(node.id),
                    message: "synchronous function cannot suspend or start a task".into(),
                });
            }
            if let Some(child) = child {
                let target = interfaces
                    .get(&child)
                    .ok_or_else(|| error("function is missing"))?;
                calls.record(export, node, target);
            }
        }
    }
    if let Some((export, node, target)) = calls.restricted_cycle() {
        return Err(ProgramCompileError {
            graph: export.graph,
            node: Some(node),
            message: format!(
                "recursive synchronous function cycle through command or ForEach: {} → {}",
                export.name, target.name
            ),
        });
    }
    Ok(())
}

fn validate_entry_returns(
    program: &CompiledProgram,
    definition: &BlueprintDefinition,
) -> Result<(), ProgramCompileError> {
    let mut fallthrough = BTreeMap::new();
    for (key, entry) in &program.entries {
        let data = definition.graph(entry.graph).ok_or_else(|| ProgramCompileError {
            graph: Some(entry.graph),
            node: None,
            message: "exported entry references a missing graph".into(),
        })?;
        for node in data.nodes.iter().filter(|n| n.enabled) {
            if let NodeProperty::Export(Some(export)) = node.property
                && node.template == NodeTemplate::Return
                && !matches!(key,EntryKey::Function(id)|EntryKey::Task(id) if *id==export)
            {
                return Err(node_error(
                    entry.graph,
                    node.id,
                    "return belongs to a different exported entry",
                ));
            }
        }
        if entry.outputs.is_empty() {
            continue;
        }
        let graph = &program.graphs[&entry.graph];
        if fallthrough
            .entry(entry.graph)
            .or_insert_with(|| blueprint::graph::nodes_with_implicit_exit(graph))
            .contains(entry.node.as_str())
        {
            return Err(ProgramCompileError {
                graph: Some(entry.graph),
                node: program
                    .sources
                    .nodes
                    .get(&(entry.graph, entry.node.clone()))
                    .and_then(|source| source.node),
                message: "exported output path ends without a typed Return".into(),
            });
        }
    }
    Ok(())
}

fn normalize_declaration_signature(
    signature: &mut PublicInterfaceSignature,
    source: blueprint::DefinitionSourceKey,
) -> Result<(), ProgramCompileError> {
    let declaration = signature.declaration_source.unwrap_or(DeclarationSource {
        project: source.resource.project,
        asset: source.resource.resource,
        definition: source.definition,
        pinned_revision: match source.resource.version {
            blueprint::ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
    });
    signature.declaration_source = Some(DeclarationSource {
        pinned_revision: match source.resource.version {
            blueprint::ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
        ..declaration
    });
    let actual_pin = match source.resource.version {
        blueprint::ResourceVersion::Published { revision } => Some(revision),
        _ => None,
    };
    for library in &mut signature.required_library_types {
        if let Some(owner) = &mut library.reference_owner
            && owner.project == source.resource.project
            && owner.asset == source.resource.resource
            && owner.definition == source.definition
        {
            if owner.pinned_revision.is_some() && owner.pinned_revision != actual_pin {
                return Err(error(
                    "library reference owner pin differs from exact frozen code source",
                ));
            }
            owner.pinned_revision = actual_pin;
        }
    }
    if declaration.project != source.resource.project
        || declaration.asset != source.resource.resource
        || declaration.definition != source.definition
    {
        return Err(error(
            "cached declaration source differs from exact frozen code source",
        ));
    }
    if let Some(pin) = declaration.pinned_revision
        && source.resource.version != (blueprint::ResourceVersion::Published { revision: pin })
    {
        return Err(error("cached pin differs from exact code source"));
    }
    if signature.qualified.definition != source.definition {
        return Err(error("public definition/source mismatch"));
    }
    signature.qualified.project = source.resource.project;
    signature.qualified.owner_asset = source.resource.resource;
    Ok(())
}
/// Derived Library template identity; does not mutate persistent endpoint caches.
pub fn normalize_compiled_signature(
    signature: &blueprint::CompiledPublicSignature,
) -> Result<blueprint::CompiledPublicSignature, ProgramCompileError> {
    let mut result = signature.clone();
    normalize_declaration_signature(&mut result.declaration, result.definition_source)?;
    Ok(result)
}

pub fn compiled_import_sources(
    imports: &BTreeMap<ImportId, blueprint::CompiledPublicSignature>,
) -> Result<BTreeMap<ImportId, blueprint::DefinitionSourceKey>, ProgramCompileError> {
    let mut sources = BTreeMap::new();
    for (id, signature) in imports {
        if let Some(old) = sources.insert(*id, signature.definition_source)
            && old != signature.definition_source
        {
            return Err(error("Ambiguous imported type context"));
        }
        for (id, source) in &signature.type_sources {
            if let Some(old) = sources.insert(*id, *source)
                && old != *source
            {
                return Err(error("Ambiguous nested imported type context"));
            }
        }
    }
    Ok(sources)
}

fn merge_type_table(
    target: &mut blueprint::TypeTable,
    incoming: blueprint::TypeTable,
) -> Result<(), ProgramCompileError> {
    for (key, value) in incoming {
        if let Some(prior) = target.insert(key, value.clone())
            && prior != value
        {
            return Err(error("conflicting library type declaration"));
        }
        if target.len() > 64 {
            return Err(error("combined program type table exceeds 64"));
        }
    }
    Ok(())
}
pub fn compiled_library_sources(
    direct: &BTreeMap<crate::LibraryImportId, std::sync::Arc<blueprint::LibraryTypeSource>>,
    imports: &BTreeMap<ImportId, blueprint::CompiledPublicSignature>,
) -> Result<
    BTreeMap<crate::LibraryImportId, std::sync::Arc<blueprint::LibraryTypeSource>>,
    ProgramCompileError,
> {
    let mut sources = direct.clone();
    for signature in imports.values() {
        for (id, source) in &signature.library_type_sources {
            if let Some(prior) = sources.insert(*id, source.clone())
                && prior != *source
            {
                return Err(error("ambiguous forwarded library type source"));
            }
        }
    }
    Ok(sources)
}
