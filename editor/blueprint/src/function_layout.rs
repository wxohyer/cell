//! New function bodies and signature rebinding. No legacy conversion path.
use crate::*;
#[cfg(test)]
use cell_id::IdGeneratorExt;

use cell_project::{ProjectCommandError, ProjectErrorCode};

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn declaration(
    definition: &BlueprintDefinition,
    export: ExportId,
) -> Result<InterfaceDeclaration, ProjectCommandError> {
    let declaration = definition
        .interfaces
        .iter()
        .find(|item| item.id == export)
        .cloned()
        .ok_or_else(|| invalid("函数声明不存在"))?;
    if declaration.kind != InterfaceKind::Function || declaration.graph.is_none() {
        return Err(invalid("必须选择具有独立子图的函数声明"));
    }
    Ok(declaration)
}

pub fn initialize_function(
    definition: &mut BlueprintDefinition,
    export: ExportId,
) -> Result<(), ProjectCommandError> {
    let mut candidate = definition.clone();
    let declaration = declaration(&candidate, export)?;
    let graph = declaration.graph.unwrap();
    if candidate
        .graph(graph)
        .is_none_or(|data| !data.nodes.is_empty())
    {
        return Err(invalid(
            "新函数接口只能在空子图中创建，不转换或覆盖已有蓝图",
        ));
    }
    let (nodes, edge) = new_function_body(&declaration, |node| {
        blueprint_definition::node_signature(&candidate, graph, node, &[])
            .map_err(|e| invalid(e.to_string()))
    })?;
    let data = &mut candidate
        .graphs
        .iter_mut()
        .find(|item| item.id == graph)
        .unwrap()
        .data;
    for (node, appearance) in nodes {
        data.presentation.nodes.insert(node.id, appearance);
        data.nodes.push(node);
    }
    data.connections.push(edge);
    candidate
        .validate(Default::default())
        .map_err(|error| invalid(error.to_string()))?;
    *definition = candidate;
    Ok(())
}

/// Create the two new endpoints using the caller's actual declaration lookup.
pub(crate) fn new_function_body(
    declaration: &InterfaceDeclaration,
    mut signature: impl FnMut(&NodeData) -> Result<Vec<PinDefinition>, ProjectCommandError>,
) -> Result<(Vec<(NodeData, NodePresentation)>, ConnectionData), ProjectCommandError> {
    let mut nodes = Vec::new();
    for (template, label, position) in [
        (NodeTemplate::FunctionEntry, "函数入口", [0., 0.]),
        (NodeTemplate::Return, "函数返回", [400., 0.]),
    ] {
        let mut node = NodeData::new(
            crate::behavior::author_identity::fresh("function"),
            template,
        );
        node.property = NodeProperty::Export(Some(declaration.id));
        node.title = format!("{label}：{}", declaration.name);
        node.dynamic_pins = signature(&node)?;
        node.pins = node
            .dynamic_pins
            .iter()
            .map(|_| crate::behavior::author_identity::fresh("function"))
            .collect();
        let mut appearance = NodePresentation::for_node(&node, position);
        appearance.size[1] = appearance.size[1].max(70. + node.pin_count() as f32 * 28.);
        nodes.push((node, appearance));
    }
    let edge = ConnectionData {
        from_node: nodes[0].0.id,
        from_pin: nodes[0].0.pins[0],
        to_node: nodes[1].0.id,
        to_pin: nodes[1].0.pins[0],
    };
    Ok((nodes, edge))
}

pub fn rebind_function(
    definition: &mut BlueprintDefinition,
    export: ExportId,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let mut candidate = definition.clone();
    let declaration = declaration(&candidate, export)?;
    let graph = declaration.graph.unwrap();
    let data = candidate
        .graph(graph)
        .ok_or_else(|| invalid("函数子图不存在"))?;
    let entries: Vec<_> = data
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::FunctionEntry)
        .map(|node| node.id)
        .collect();
    let returns: Vec<_> = data
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::Return)
        .map(|node| node.id)
        .collect();
    if entries.len() != 1
        || returns.len() != 1
        || data.nodes.iter().any(|node| {
            matches!(
                node.template,
                NodeTemplate::BeginPlay | NodeTemplate::EventParameter
            )
        })
    {
        return Err(invalid(
            "函数子图必须使用唯一的函数入口和返回节点；旧蓝图不受支持，请重新创建",
        ));
    }
    for (id, label) in [(entries[0], "函数入口"), (returns[0], "函数返回")] {
        candidate
            .graphs
            .iter_mut()
            .find(|item| item.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == id)
            .unwrap()
            .title = format!("{label}：{}", declaration.name);
    }
    let users: Vec<_> = candidate
        .graphs
        .iter()
        .flat_map(|graph| {
            graph
                .data
                .nodes
                .iter()
                .filter(move |node| node.property == NodeProperty::Export(Some(export)))
                .map(move |node| (graph.id, node.id))
        })
        .collect();
    for (graph, node) in users {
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
