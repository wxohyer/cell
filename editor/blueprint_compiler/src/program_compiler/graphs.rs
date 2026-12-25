//! Lower enabled nodes and their defaults, then wire the graph using stable pin IDs.
use super::*;

mod defaults;
mod node_kind;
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
            | NodeTemplate::Compare
            | NodeTemplate::And
            | NodeTemplate::Or
            | NodeTemplate::NearlyEqual,
            "a",
            _,
        ) => "lhs".into(),
        (
            NodeTemplate::Add
            | NodeTemplate::Multiply
            | NodeTemplate::Subtract
            | NodeTemplate::Divide
            | NodeTemplate::Compare
            | NodeTemplate::And
            | NodeTemplate::Or
            | NodeTemplate::NearlyEqual,
            "b",
            _,
        ) => "rhs".into(),
        (NodeTemplate::Add, "result", _) => "sum".into(),
        (NodeTemplate::Multiply, "result", _) => "prod".into(),
        (
            NodeTemplate::Subtract
            | NodeTemplate::Divide
            | NodeTemplate::Compare
            | NodeTemplate::And
            | NodeTemplate::Or
            | NodeTemplate::NearlyEqual
            | NodeTemplate::Clamp
            | NodeTemplate::Select
            | NodeTemplate::SelectInt,
            "result",
            _,
        ) => "out".into(),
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

fn resolve_library_call(
    input: &CompileDefinitionInput<'_>,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
    graph: GraphId,
    node: &NodeData,
    program: &CompiledProgram,
) -> Result<Option<Arc<blueprint::CompiledLibraryCall>>, ProgramCompileError> {
    if node.template != NodeTemplate::LibraryCall {
        return Ok(None);
    }
    let definition = input.definition;
    let invalid = |message: &str| node_error(graph, node.id, message);
    if let NodeProperty::LibraryCall(property) = &node.property
        && let Ok((_, spec, _)) = definition.library_callable(property)
        && spec.host_context.is_some_and(|context| {
            context.bound_object_kind() == Some(blueprint::ObjectKind::Animator)
        })
        && !matches!(input.module, CompileModuleKind::Scene)
    {
        return Err(invalid("Animator 函数对象上下文首版仅支持 Scene 端点"));
    }
    let call = crate::function_library::resolve_call(
        definition,
        node,
        input.library_catalog,
        context.library_imports,
    )
    .map_err(|message| node_error(graph, node.id, message))?;
    if let Some(expected) = call
        .spec()
        .host_context
        .and_then(|context| context.bound_object_kind())
        && let Some(binding) = call.context_target()
        && program.required_bindings.get(&binding)
            != Some(&blueprint::CompiledBindingRequirement::Local {
                object_kind: expected,
            })
    {
        return Err(node_error(
            graph,
            node.id,
            format!("函数对象绑定需要当前实例的 {expected:?} LocalTarget"),
        ));
    }
    if let Some(import_id) = call.public_context_import() {
        let import = definition
            .imports
            .iter()
            .find(|import| import.id == import_id)
            .ok_or_else(|| invalid("公开属性 import 不属于当前定义"))?;
        if !matches!(
            program.required_bindings.get(&import.binding),
            Some(blueprint::CompiledBindingRequirement::Resource {
                resource_kind: blueprint::ResourceKind::Ui
            })
        ) {
            return Err(invalid("公开属性上下文需要 UI Resource import"));
        }
        // The actual endpoint is the UI Resource binding above. Shared
        // behavior may keep its code in a BlueprintLibrary source.
        // The existing import loop normalized and checked the whole
        // frozen CompiledPublicSignature against the author projection.
        if !input.imports.contains_key(&import_id) {
            return Err(invalid("公开属性缺少完整冻结接口合同"));
        }
    }

    Ok(Some(call))
}

pub(super) fn lower_graphs(
    input: &CompileDefinitionInput<'_>,
    context: &crate::typed_compiler::ResolvedTypeContext<'_>,
    signatures: &[HostSignature],
    program: &mut CompiledProgram,
) -> Result<(), ProgramCompileError> {
    let CompileDefinitionInput {
        owner,
        definition,
        host_specs,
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
            let library_call = resolve_library_call(input, context, graph.id, node, program)?;
            let kind = if let Some(call) = &library_call {
                program.required_library_calls.push(call.clone());
                if call.is_task() {
                    NodeKind::LibraryTask { call: call.clone() }
                } else {
                    NodeKind::LibraryFunction { call: call.clone() }
                }
            } else {
                node_kind::lower(graph.id, node, definition, &resolver)
                    .map_err(|e| node_error(graph.id, node.id, e.message))?
            };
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
            let defaults = defaults::input_defaults(
                graph,
                node,
                definition,
                context,
                &program.types,
                library_call.as_deref(),
            )?;
            for (key, value) in defaults {
                let pin_index = (0..node.pin_count()).find(|i| {
                    runtime_port(graph.id, node, *i).ok().as_deref() == Some(key.as_str())
                });
                if let Some(i) = pin_index {
                    let pin = node.pins.get(i).ok_or_else(|| {
                        node_error(graph.id, node.id, "default pin index out of bounds")
                    })?;
                    if connected_inputs.contains(&(node.id, *pin)) {
                        continue;
                    }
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
        connect_graph(graph, &mut runtime, connections)?;
        program.graphs.insert(graph.id, Arc::new(runtime));
    }
    Ok(())
}

fn connect_graph(
    graph: &GraphDefinition,
    runtime: &mut Graph,
    connections: Vec<(&ConnectionData, &NodeData, &NodeData)>,
) -> Result<(), ProgramCompileError> {
    let mut flow_sources = BTreeSet::new();
    for (edge, from, to) in connections {
        let fi = from.pin_index(edge.from_pin).ok_or_else(|| {
            node_error(
                graph.id,
                from.id,
                "connection references missing source pin",
            )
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
                runtime
                    .nodes
                    .get(&target_id)
                    .ok_or_else(|| node_error(graph.id, to.id, "missing execution target"))?
                    .kind,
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
        let compiled = runtime
            .nodes
            .get(&runtime_id(node.id))
            .ok_or_else(|| node_error(graph.id, node.id, "missing lowered node"))?;
        if let Some(key) = compiled
            .input_types
            .keys()
            .find(|key| !compiled.inputs.contains_key(*key))
        {
            let label = (0..node.pin_count())
                .find(|index| {
                    runtime_port(graph.id, node, *index).ok().as_deref() == Some(key.as_str())
                })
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
    Ok(())
}
