//! Pure author conversion. The caller reviews the map and publishes one owner
//! transaction; this module does not open projects or create history.
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct MainEventGraphPlan {
    pub definition: BlueprintDefinition,
    pub graph_map: BTreeMap<GraphId, GraphId>,
    /// Retained task graph -> (moved event entry, fresh task entry, fresh call node).
    pub task_wrappers: BTreeMap<GraphId, (NodeId, NodeId, NodeId)>,
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

/// The target is an explicit existing graph identity, never a name heuristic.
/// Preserve all node/pin/port/event/handler IDs. Callable graphs remain separate.
pub fn plan_main_event_graph(
    source: &BlueprintDefinition,
    main: GraphId,
) -> Result<MainEventGraphPlan, ProjectCommandError> {
    plan_main_event_graph_with_task_wrappers(source, main, false)
}

/// Explicit opt-in for a legacy zero-parameter event sharing a zero-port Task.
/// Keep the task body/graph and its public identity; move only the event entry
/// and create one visible CallTask. Other mixed scopes are rejected.
pub fn plan_main_event_graph_with_task_wrappers(
    source: &BlueprintDefinition,
    main: GraphId,
    wrap_tasks: bool,
) -> Result<MainEventGraphPlan, ProjectCommandError> {
    source
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    if source.graph(main).is_none() {
        return Err(invalid("main event graph target is missing"));
    }
    if source
        .main_event_graph
        .is_some_and(|current| current != main)
    {
        return Err(invalid(
            "an established main event graph cannot be silently replaced",
        ));
    }
    let mut event_graphs: BTreeSet<_> = source
        .handlers
        .iter()
        .map(|handler| handler.graph)
        .collect();
    event_graphs.insert(main);
    let callable: BTreeSet<_> = source
        .interfaces
        .iter()
        .filter(|i| {
            matches!(
                i.kind,
                InterfaceKind::Function | InterfaceKind::Task | InterfaceKind::Command
            )
        })
        .filter_map(|i| i.graph)
        .filter(|g| event_graphs.contains(g))
        .collect();
    if !callable.is_empty() && !wrap_tasks {
        return Err(invalid(
            "event graph is also a callable graph; review its execution scope before conversion",
        ));
    }
    if callable.contains(&main) {
        return Err(invalid(
            "select a main graph that is not a callable task graph",
        ));
    }
    if event_graphs.len() > 1
        && source
            .graphs
            .iter()
            .any(|graph| event_graphs.contains(&graph.id) && !graph.locals.is_empty())
    {
        return Err(invalid(
            "event graphs with lexical locals require an explicit scope conversion",
        ));
    }
    let mut candidate = source.clone();
    let mut data = source.graph(main).unwrap().clone();
    let mut task_wrappers = BTreeMap::new();
    let mut configure_calls = Vec::new();
    for graph in source
        .graphs
        .iter()
        .filter(|graph| graph.id != main && event_graphs.contains(&graph.id))
    {
        if callable.contains(&graph.id) {
            let interfaces: Vec<_> = source
                .interfaces
                .iter()
                .filter(|i| {
                    i.graph == Some(graph.id)
                        && matches!(
                            i.kind,
                            InterfaceKind::Function | InterfaceKind::Task | InterfaceKind::Command
                        )
                })
                .collect();
            let handlers: Vec<_> = source
                .handlers
                .iter()
                .filter(|h| h.graph == graph.id)
                .collect();
            if interfaces.len() != 1
                || interfaces[0].kind != InterfaceKind::Task
                || !interfaces[0].inputs.is_empty()
                || !interfaces[0].outputs.is_empty()
                || handlers.is_empty()
                || handlers.iter().any(|h| {
                    !source
                        .events
                        .iter()
                        .find(|e| e.id == h.event)
                        .unwrap()
                        .parameters
                        .is_empty()
                        || h.entry != handlers[0].entry
                })
                || graph
                    .data
                    .nodes
                    .iter()
                    .filter(|n| n.template == NodeTemplate::BeginPlay)
                    .count()
                    != 1
            {
                return Err(invalid(
                    "mixed callable/event scope needs separate parameter and entry design; cannot wrap automatically",
                ));
            }
            let original = graph
                .data
                .nodes
                .iter()
                .find(|n| n.id == handlers[0].entry)
                .unwrap();
            let task_entry = NodeData::new(
                SystemIdGenerator.generate(),
                NodeTemplate::BeginPlay,
                original.position,
            );
            let call_id = SystemIdGenerator.generate();
            let call = NodeData::new(
                call_id,
                NodeTemplate::CallTask,
                [original.position[0] + 240., original.position[1]],
            );
            let task = candidate
                .graphs
                .iter_mut()
                .find(|g| g.id == graph.id)
                .unwrap();
            *task
                .data
                .nodes
                .iter_mut()
                .find(|n| n.id == original.id)
                .unwrap() = task_entry.clone();
            for edge in &mut task.data.connections {
                if edge.from_node == original.id {
                    let index = original
                        .pins
                        .iter()
                        .position(|pin| *pin == edge.from_pin)
                        .ok_or_else(|| invalid("event entry pin missing"))?;
                    edge.from_node = task_entry.id;
                    edge.from_pin = task_entry.pins[index];
                }
                if edge.to_node == original.id {
                    return Err(invalid("event entry has an incoming edge"));
                }
            }
            let bottom = data
                .nodes
                .iter()
                .map(|n| n.position[1] + n.size[1])
                .fold(0_f32, f32::max);
            let mut entry = original.clone();
            entry.position[1] = bottom + 120.;
            let mut call = call;
            call.position = [entry.position[0] + 240., entry.position[1]];
            data.nodes.extend([entry, call]);
            configure_calls.push((original.id, call_id, interfaces[0].id));
            task_wrappers.insert(graph.id, (original.id, task_entry.id, call_id));
            continue;
        }
        let offset = if data.nodes.is_empty() || graph.data.nodes.is_empty() {
            0.
        } else {
            let bottom = data
                .nodes
                .iter()
                .map(|node| node.position[1] + node.size[1])
                .fold(f32::NEG_INFINITY, f32::max);
            let top = graph
                .data
                .nodes
                .iter()
                .map(|node| node.position[1])
                .fold(f32::INFINITY, f32::min);
            bottom + 120. - top
        };
        for original in &graph.data.nodes {
            let mut node = original.clone();
            node.position[1] += offset;
            data.nodes.push(node);
        }
        data.connections
            .extend(graph.data.connections.iter().cloned());
    }
    candidate.graphs.retain(|graph| {
        graph.id == main || callable.contains(&graph.id) || !event_graphs.contains(&graph.id)
    });
    candidate
        .graphs
        .iter_mut()
        .find(|graph| graph.id == main)
        .unwrap()
        .data = data;
    candidate.main_event_graph = Some(main);
    for handler in &mut candidate.handlers {
        handler.graph = main;
    }
    for event in &mut candidate.events {
        let handlers: Vec<_> = candidate
            .handlers
            .iter()
            .filter(|handler| handler.event == event.id)
            .collect();
        if let Some(first) = handlers.first() {
            if handlers.iter().all(|h| h.entry == first.entry) {
                event.entry = Some(first.entry);
            }
            if first.host_event != "behavior.custom"
                && handlers.iter().all(|h| h.host_event == first.host_event)
            {
                event.host_event = Some(first.host_event.clone());
            }
        }
    }
    for interface in &mut candidate.interfaces {
        if interface
            .graph
            .is_some_and(|graph| event_graphs.contains(&graph))
        {
            if !matches!(
                interface.kind,
                InterfaceKind::Function | InterfaceKind::Task | InterfaceKind::Command
            ) {
                interface.graph = Some(main);
            }
        }
    }
    for (entry, call, export) in configure_calls {
        crate::author_signature::configure_node(
            &mut candidate,
            main,
            call,
            NodeProperty::Export(Some(export)),
            &[],
        )?;
        let graph = candidate.graphs.iter_mut().find(|g| g.id == main).unwrap();
        let entry = graph.data.nodes.iter().find(|n| n.id == entry).unwrap();
        let call = graph.data.nodes.iter().find(|n| n.id == call).unwrap();
        graph.data.connections.push(ConnectionData {
            from_node: entry.id,
            from_pin: entry.pins[0],
            to_node: call.id,
            to_pin: call.pins[0],
        });
    }
    candidate
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(MainEventGraphPlan {
        definition: candidate,
        task_wrappers,
        graph_map: event_graphs
            .into_iter()
            .filter(|graph| !callable.contains(graph))
            .map(|graph| (graph, main))
            .collect(),
    })
}
