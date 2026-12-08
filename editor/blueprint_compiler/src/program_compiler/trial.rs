//! A disposable entry closure for trial compilation, never an author mutation.
use super::*;

pub fn trial_definition(
    definition: &BlueprintDefinition,
    graph: GraphId,
    selected: Option<NodeId>,
) -> Result<BlueprintDefinition, ProgramCompileError> {
    entry_closure(definition, graph, selected, false)
}

pub fn graph_run_definition(
    definition: &BlueprintDefinition,
    graph: GraphId,
    selected: Option<NodeId>,
) -> Result<BlueprintDefinition, ProgramCompileError> {
    entry_closure(definition, graph, selected, true)
}

fn entry_closure(
    definition: &BlueprintDefinition,
    graph: GraphId,
    selected: Option<NodeId>,
    allow_input: bool,
) -> Result<BlueprintDefinition, ProgramCompileError> {
    // Preserve author identity, signature and budget checks, but leave executable
    // completeness to the entry closure rather than unrelated function drafts.
    definition
        .validate(DefinitionLimits::default())
        .map_err(|e| error(e.to_string()))?;
    let enabled = definition
        .graph(graph)
        .into_iter()
        .flat_map(|data| &data.nodes)
        .filter(|node| node.enabled)
        .map(|node| node.id)
        .collect::<BTreeSet<_>>();
    let interactive = allow_input
        && definition.handlers.iter().any(|handler| {
            handler.graph == graph
                && BlueprintInputEvent::from_host_event(&handler.host_event).is_some()
                && enabled.contains(&handler.entry)
        });
    let handlers: Vec<_> = definition
        .handlers
        .iter()
        .filter(|handler| handler.graph == graph)
        .filter(|handler| {
            if interactive {
                (handler.host_event == "blueprint.ready"
                    || BlueprintInputEvent::from_host_event(&handler.host_event).is_some())
                    && enabled.contains(&handler.entry)
            } else {
                selected.is_none_or(|node| handler.entry == node)
            }
        })
        .filter(|handler| {
            definition
                .events
                .iter()
                .find(|event| event.id == handler.event)
                .is_some_and(|event| event.parameters.is_empty())
        })
        .cloned()
        .collect();
    let entries = handlers
        .iter()
        .map(|handler| handler.entry)
        .collect::<BTreeSet<_>>();
    if !interactive && entries.len() != 1 {
        return Err(error(
            "请选择一个零参数事件入口进行试跑；带参数事件请通过实际界面交互触发",
        ));
    }
    let mut pending: Vec<_> = entries.into_iter().map(|node| (graph, node)).collect();
    let mut closures: BTreeMap<GraphId, BTreeSet<NodeId>> = BTreeMap::new();
    let mut exports = BTreeSet::new();
    while let Some((graph_id, entry)) = pending.pop() {
        let data = definition
            .graph(graph_id)
            .ok_or_else(|| ProgramCompileError {
                graph: Some(graph_id),
                node: Some(entry),
                message: "试跑入口所在图不存在".into(),
            })?;
        let nodes: BTreeMap<_, _> = data.nodes.iter().map(|node| (node.id, node)).collect();
        let mut execution: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        let mut dependencies: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for edge in &data.connections {
            let (Some(from), Some(to)) = (nodes.get(&edge.from_node), nodes.get(&edge.to_node))
            else {
                return Err(error("试跑连线引用的节点不存在"));
            };
            if !from.enabled || !to.enabled {
                continue;
            }
            let pin = from
                .pin_index(edge.from_pin)
                .and_then(|index| from.pin(index))
                .ok_or_else(|| error("试跑连线引用的引脚不存在"))?;
            if pin.data_type == PinType::Flow {
                execution.entry(from.id).or_default().push(to.id);
            } else {
                dependencies.entry(to.id).or_default().push(from.id);
            }
        }
        let mut executed = BTreeSet::new();
        let mut queue = vec![entry];
        while let Some(id) = queue.pop() {
            if !executed.insert(id) {
                continue;
            }
            let node = nodes.get(&id).ok_or_else(|| error("试跑入口节点不存在"))?;
            if !node.enabled {
                return Err(error("试跑入口节点已禁用"));
            }
            queue.extend(execution.get(&id).into_iter().flatten().copied());
        }
        let mut reachable = BTreeSet::new();
        queue.extend(executed);
        while let Some(id) = queue.pop() {
            if reachable.insert(id) {
                queue.extend(dependencies.get(&id).into_iter().flatten().copied());
            }
        }
        for id in &reachable {
            let node = nodes[id];
            let callable = match &node.property {
                NodeProperty::Export(id)
                    if matches!(
                        node.template,
                        NodeTemplate::CallFunction | NodeTemplate::CallTask
                    ) =>
                {
                    Some(id.ok_or_else(|| ProgramCompileError {
                        graph: Some(graph_id),
                        node: Some(node.id),
                        message: "尚未选择要调用的函数或任务".into(),
                    })?)
                }
                NodeProperty::Collection(property) if node.template == NodeTemplate::ForEach => {
                    property.body
                }
                _ => None,
            };
            if let Some(export_id) = callable {
                if !exports.insert(export_id) {
                    continue;
                }
                let export = definition
                    .interfaces
                    .iter()
                    .find(|export| export.id == export_id)
                    .ok_or_else(|| ProgramCompileError {
                        graph: Some(graph_id),
                        node: Some(node.id),
                        message: "调用的函数或任务声明不存在".into(),
                    })?;
                let called_graph = export
                    .graph
                    .ok_or_else(|| error("调用的函数尚未绑定函数体"))?;
                let data = definition
                    .graph(called_graph)
                    .ok_or_else(|| error("调用的函数体不存在"))?;
                let mut entry_nodes = data.nodes.iter().filter(|node| {
                    node.enabled
                        && node.template
                            == (if export.kind == InterfaceKind::Function {
                                NodeTemplate::FunctionEntry
                            } else {
                                NodeTemplate::BeginPlay
                            })
                });
                let entry_node = entry_nodes
                    .next()
                    .ok_or_else(|| error(format!("函数“{}”缺少入口节点", export.name)))?;
                if entry_nodes.next().is_some() {
                    return Err(error(format!("函数“{}”必须只有一个入口节点", export.name)));
                }
                pending.push((called_graph, entry_node.id));
            }
        }
        closures.entry(graph_id).or_default().extend(reachable);
    }
    let mut trial = definition.clone();
    trial
        .graphs
        .retain(|graph| closures.contains_key(&graph.id));
    for graph in &mut trial.graphs {
        let nodes = &closures[&graph.id];
        graph.data.nodes.retain(|node| nodes.contains(&node.id));
        graph
            .data
            .connections
            .retain(|edge| nodes.contains(&edge.from_node) && nodes.contains(&edge.to_node));
        // Presentation has no role in execution and may refer to omitted nodes.
        graph.data.presentation = Default::default();
    }
    trial.handlers = handlers;
    for event in &mut trial.events {
        if event
            .entry
            .is_some_and(|node| !closures.values().any(|nodes| nodes.contains(&node)))
        {
            event.entry = None;
        }
    }
    trial.interfaces.retain(|export| {
        !matches!(
            export.kind,
            InterfaceKind::Function | InterfaceKind::Task | InterfaceKind::Command
        ) || exports.contains(&export.id)
    });
    Ok(trial)
}
