//! Check executable paths, data dependencies, synchronous calls and return contracts.
use super::*;

pub(super) fn verify_program(
    definition: &BlueprintDefinition,
    program: &CompiledProgram,
) -> Result<(), ProgramCompileError> {
    validate_sync_entries(definition)?;
    let mut flow_work = call_outputs::Work::default();
    for entry in program.entries.values() {
        let graph = entry_graph(program, entry)?;
        let reachable = entry_data_closure(graph, entry, &program.sources, &mut flow_work)?;
        for id in reachable {
            let node = graph
                .nodes
                .get(id)
                .ok_or_else(|| error("entry references a missing node"))?;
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
    let mut consumed_calls = BTreeMap::new();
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
                consumed_calls.insert(
                    source.as_str(),
                    matches!(input.kind, NodeKind::CallTask { .. }),
                );
            }
            pending.push(source.as_str());
        }
    }
    for (call, is_task) in consumed_calls {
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
            message: if is_task {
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
        let data = definition
            .graph(entry.graph)
            .ok_or_else(|| ProgramCompileError {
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
        let graph = entry_graph(program, entry)?;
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

fn entry_graph<'a>(
    program: &'a CompiledProgram,
    entry: &CompiledEntry,
) -> Result<&'a Graph, ProgramCompileError> {
    program
        .graphs
        .get(&entry.graph)
        .map(AsRef::as_ref)
        .ok_or_else(|| ProgramCompileError {
            graph: Some(entry.graph),
            node: None,
            message: "entry references a missing runtime graph".into(),
        })
}
