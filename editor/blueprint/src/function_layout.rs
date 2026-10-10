//! Atomic author migration to the unique function entry/return interface.
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use std::collections::{BTreeMap, BTreeSet};

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

pub fn normalize_function(
    definition: &mut BlueprintDefinition,
    export: ExportId,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let mut candidate = definition.clone();
    let declaration = candidate
        .interfaces
        .iter()
        .find(|item| item.id == export)
        .cloned()
        .ok_or_else(|| invalid("函数声明不存在"))?;
    if declaration.kind != InterfaceKind::Function {
        return Err(invalid("只能升级函数子图"));
    }
    let graph = declaration
        .graph
        .ok_or_else(|| invalid("函数尚未绑定子图"))?;
    let data = &mut candidate
        .graphs
        .iter_mut()
        .find(|item| item.id == graph)
        .ok_or_else(|| invalid("函数子图不存在"))?
        .data;
    let entry_ids: Vec<_> = data
        .nodes
        .iter()
        .filter(|node| {
            matches!(
                node.template,
                NodeTemplate::BeginPlay | NodeTemplate::FunctionEntry
            )
        })
        .map(|node| node.id)
        .collect();
    let return_ids: Vec<_> = data
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::Return)
        .map(|node| node.id)
        .collect();
    if entry_ids.len() > 1 || return_ids.len() > 1 {
        return Err(invalid(
            "函数子图存在多个入口或返回节点，请先明确合并其控制流；原图保持不变",
        ));
    }
    let entry = entry_ids.first().copied().unwrap_or_else(|| {
        let node = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::FunctionEntry);
        let id = node.id;
        data.push_node(node, [0., 0.]);
        id
    });
    let returned = return_ids.first().copied().unwrap_or_else(|| {
        let node = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Return);
        let id = node.id;
        data.push_node(node, [400., 0.]);
        id
    });
    for (id, template, title) in [
        (
            entry,
            NodeTemplate::FunctionEntry,
            format!("函数入口：{}", declaration.name),
        ),
        (
            returned,
            NodeTemplate::Return,
            format!("函数返回：{}", declaration.name),
        ),
    ] {
        let node = data.nodes.iter_mut().find(|node| node.id == id).unwrap();
        node.template = template;
        node.enabled = true;
        node.title = title;
    }
    for id in [entry, returned] {
        crate::author_signature::configure_node_in_candidate(
            &mut candidate,
            graph,
            id,
            NodeProperty::Export(Some(export)),
            specs,
        )?;
    }
    let data = &mut candidate
        .graphs
        .iter_mut()
        .find(|item| item.id == graph)
        .unwrap()
        .data;
    let entry_node = data.nodes.iter().find(|node| node.id == entry).unwrap();
    let parameters: BTreeMap<_, _> = data
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::EventParameter)
        .map(|node| {
            let destination = match node.property {
                NodeProperty::Parameter(Some(port)) => (0..entry_node.pin_count())
                    .find(|index| {
                        entry_node
                            .pin(*index)
                            .is_some_and(|pin| pin.port == Some(port))
                    })
                    .map(|index| (entry, entry_node.pins[index])),
                _ => None,
            };
            (node.id, destination)
        })
        .collect();
    let remap = |edge: &mut ConnectionData| -> bool {
        if let Some(target) = parameters.get(&edge.from_node) {
            let Some((node, pin)) = target else {
                return false;
            };
            edge.from_node = *node;
            edge.from_pin = *pin;
        }
        !parameters.contains_key(&edge.to_node)
    };
    data.connections.retain_mut(remap);
    data.presentation.routes.retain(|_, route| {
        remap(&mut route.connection) && data.connections.contains(&route.connection)
    });
    data.nodes.retain(|node| !parameters.contains_key(&node.id));
    data.presentation
        .nodes
        .retain(|id, _| !parameters.contains_key(id));
    let members = |members: &mut Vec<NodeId>| {
        let mut seen = BTreeSet::new();
        for member in members.iter_mut() {
            if parameters.contains_key(member) {
                *member = entry;
            }
        }
        members.retain(|id| seen.insert(*id));
    };
    for comment in data.presentation.comments.values_mut() {
        members(&mut comment.members);
    }
    for group in data.presentation.groups.values_mut() {
        members(&mut group.members);
    }
    if return_ids.is_empty() && !data.connections.iter().any(|edge| edge.from_node == entry) {
        let start = data.nodes.iter().find(|node| node.id == entry).unwrap();
        let end = data.nodes.iter().find(|node| node.id == returned).unwrap();
        let from_pin = (0..start.pin_count())
            .find(|index| start.pin(*index).unwrap().data_type == PinType::Flow)
            .unwrap();
        let to_pin = (0..end.pin_count())
            .find(|index| end.pin(*index).unwrap().data_type == PinType::Flow)
            .unwrap();
        data.connections.push(ConnectionData {
            from_node: entry,
            from_pin: start.pins[from_pin],
            to_node: returned,
            to_pin: end.pins[to_pin],
        });
    }
    let callers: Vec<_> = candidate
        .graphs
        .iter()
        .flat_map(|graph| {
            graph
                .data
                .nodes
                .iter()
                .filter(move |node| {
                    node.template == NodeTemplate::CallFunction
                        && node.property == NodeProperty::Export(Some(export))
                })
                .map(move |node| (graph.id, node.id))
        })
        .collect();
    for (graph, node) in callers {
        crate::author_signature::configure_node_in_candidate(
            &mut candidate,
            graph,
            node,
            NodeProperty::Export(Some(export)),
            specs,
        )?;
    }
    candidate
        .validate(Default::default())
        .map_err(|error| invalid(error.to_string()))?;
    *definition = candidate;
    Ok(())
}

#[cfg(test)]
mod tests;
