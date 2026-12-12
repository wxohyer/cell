//! Graph lexical declarations use full graph ownership and the existing Project transaction.
use crate::*;
use cell_id::CellId;
use cell_project::{ProjectCommandError, ProjectDomainSchema, ProjectErrorCode};
use cell_semantics::*;
fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn fail(value: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value)
}
pub fn local_ref(
    document: CellId,
    definition: DefinitionId,
    graph: GraphId,
    local: LocalVariableId,
) -> SemanticRef {
    SemanticRef::document_path(
        name("blueprint.local"),
        document,
        SemanticPath::new(format!(
            "behavior/{definition}/graphs/{graph}/locals/{local}"
        ))
        .unwrap(),
    )
}
pub(crate) fn local_target(
    document: CellId,
    definition: DefinitionId,
    reference: &SemanticRef,
) -> Result<(GraphId, LocalVariableId), ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Err(fail("complete graph/local identity required"));
    };
    let (prefix, local) = path
        .as_str()
        .rsplit_once("/locals/")
        .ok_or_else(|| fail("graph/local path missing"))?;
    let (_, graph) = prefix
        .rsplit_once("/graphs/")
        .ok_or_else(|| fail("graph/local owner missing"))?;
    let graph = graph.parse().map_err(|_| fail("invalid graph identity"))?;
    let local = local.parse().map_err(|_| fail("invalid local identity"))?;
    if local_ref(document, definition, graph, local) != *reference {
        return Err(fail("foreign graph/local"));
    }
    Ok((graph, local))
}

pub fn schema() -> ProjectDomainSchema {
    schema_ref().clone()
}
pub(crate) fn schema_ref() -> &'static ProjectDomainSchema {
    crate::schema_environment::schema(crate::action_schema_source::ActionSchemaFlavor::Local)
}

pub fn append_snapshot(
    snapshot: &mut SemanticSnapshot,
    document: CellId,
    definition: &BlueprintDefinition,
) -> Result<(), ProjectCommandError> {
    let ops = &schema_ref().operations;
    for graph in &definition.graphs {
        let parent = graph_semantic_ref(
            document,
            GraphTarget::Definition {
                definition: definition.id,
                graph: graph.id,
            },
        );
        if let Some(root) = snapshot.nodes.iter_mut().find(|n| n.reference == parent) {
            root.affordances.extend(
                ops.iter()
                    .filter(|o| o.action.operation.as_str() == "behavior.local_create")
                    .map(|o| o.action.clone()),
            );
        }
        for local in &graph.locals {
            snapshot
                .nodes
                .push(snapshot_node(document, definition.id, graph.id, local)?);
        }
    }
    Ok(())
}

pub(crate) fn snapshot_node(
    document: CellId,
    definition: DefinitionId,
    graph: GraphId,
    local: &LocalVariableDeclaration,
) -> Result<SemanticNode, ProjectCommandError> {
    let reference = local_ref(document, definition, graph, local.id);
    let readonly = |value| SemanticProperty {
        value,
        mutable: false,
        sensitive: false,
    };
    Ok(SemanticNode {
        kind: reference.kind.clone(),
        reference: reference.clone(),
        label: local.name.clone(),
        description: None,
        state: SemanticState {
            enabled: true,
            ..Default::default()
        },
        origin: None,
        properties: std::collections::BTreeMap::from([
            (
                name("behavior.declaration"),
                readonly(SemanticValue::Text(
                    serde_json::to_string(local).map_err(|e| fail(e.to_string()))?,
                )),
            ),
            (
                name("behavior.name"),
                readonly(SemanticValue::Text(local.name.clone())),
            ),
            (
                name("behavior.type"),
                readonly(crate::public_interface::pin_type_semantic(local.data_type)),
            ),
        ]),
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by"),
            source: reference,
            target: graph_semantic_ref(document, GraphTarget::Definition { definition, graph }),
            label: None,
        }],
        affordances: schema_ref()
            .operations
            .iter()
            .filter(|o| o.action.operation.as_str() != "behavior.local_create")
            .map(|o| o.action.clone())
            .collect(),
    })
}
pub fn apply(
    document: CellId,
    definition: &mut BlueprintDefinition,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let operation = request.operation.as_str();
    let graph = if operation == "behavior.local_create" {
        let (
            owner,
            GraphTarget::Definition {
                definition: id,
                graph,
            },
        ) = parse_graph_target(&request.target).ok_or_else(|| fail("full graph required"))?;
        if owner != document || id != definition.id {
            return Err(fail("foreign graph"));
        }
        graph
    } else {
        definition
            .graphs
            .iter()
            .find(|g| {
                g.locals
                    .iter()
                    .any(|l| local_ref(document, definition.id, g.id, l.id) == request.target)
            })
            .map(|g| g.id)
            .ok_or_else(|| fail("stale graph-local reference"))?
    };
    let index = definition
        .graphs
        .iter()
        .position(|g| g.id == graph)
        .ok_or_else(|| fail("graph missing"))?;
    if operation == "behavior.local_create" {
        let fresh = local_value(definition, request, None)?;
        definition.graphs[index].locals.push(fresh);
    } else {
        let id = definition.graphs[index]
            .locals
            .iter()
            .find(|l| local_ref(document, definition.id, graph, l.id) == request.target)
            .unwrap()
            .id;
        if operation == "behavior.local_delete" {
            if definition.graphs[index]
                .data
                .nodes
                .iter()
                .any(|n| matches!(n.property,NodeProperty::Local(Some(candidate)) if candidate==id))
            {
                return Err(fail(
                    "NeedsRebind: clear local node references before deletion",
                ));
            }
            definition.graphs[index].locals.retain(|l| l.id != id);
        } else {
            let before = definition.graphs[index]
                .locals
                .iter()
                .find(|l| l.id == id)
                .unwrap()
                .clone();
            let next = local_value(definition, request, Some(&before))?;
            let next_type = next.data_type;
            *definition.graphs[index]
                .locals
                .iter_mut()
                .find(|l| l.id == id)
                .unwrap() = next;
            if before.data_type != next_type {
                let users: Vec<_> = definition.graphs[index].data.nodes.iter()
                    .filter(|node| matches!(&node.property, NodeProperty::Local(Some(candidate)) if *candidate == id))
                    .map(|node| (graph, node.id, node.property.clone()))
                    .collect();
                let affected: std::collections::BTreeSet<_> =
                    users.iter().map(|(_, node, _)| *node).collect();
                let links = definition.graphs[index]
                    .data
                    .connections
                    .iter()
                    .filter(|edge| {
                        affected.contains(&edge.from_node) || affected.contains(&edge.to_node)
                    })
                    .count();
                crate::author_signature::configure_nodes(definition, &users, &[])
                    .map_err(|error| fail(format!(
                        "NeedsRebind: local type affects {} referenced nodes and {links} connections; {error}",
                        users.len()
                    )))?;
            }
        }
    }
    // Connected signatures require an explicit rebind, rather than silently changing wires.
    definition
        .validate(Default::default())
        .map_err(|e| fail(e.to_string()))
}

pub(crate) fn local_value(
    definition: &BlueprintDefinition,
    request: &SemanticActionRequest,
    old: Option<&LocalVariableDeclaration>,
) -> Result<LocalVariableDeclaration, ProjectCommandError> {
    let get = |key: &str| request.arguments.get(&name(key));
    let text = |key: &str| -> Result<&str, ProjectCommandError> {
        match get(key) {
            Some(SemanticValue::Text(v)) if !v.trim().is_empty() && v.len() <= 1024 => Ok(v),
            _ => Err(fail(format!("{key} required"))),
        }
    };
    let Some(before) = old else {
        let ty = crate::public_interface::parse_pin_type_semantic(
            get("behavior.type").ok_or_else(|| fail("behavior.type required"))?,
        )?;
        let mut default = crate::behavior::parse_author_value(
            get("behavior.value").ok_or_else(|| fail("explicit literal default required"))?,
        )?;
        definition
            .normalize_author_value(&mut default, ty, Default::default())
            .map_err(|e| fail(e.to_string()))?;
        return Ok(LocalVariableDeclaration {
            id: crate::behavior::author_identity::fresh("local"),
            name: text("behavior.name")?.into(),
            data_type: ty,
            default,
        });
    };
    let next_type = get("behavior.type")
        .map(crate::public_interface::parse_pin_type_semantic)
        .transpose()?
        .unwrap_or(before.data_type);
    let mut next_default = get("behavior.value")
        .map(crate::behavior::parse_author_value)
        .transpose()?
        .map(Ok)
        .unwrap_or_else(|| {
            crate::behavior::convert_author_default(&before.default, before.data_type, next_type)
        })?;
    if get("behavior.value").is_some() || next_type != before.data_type {
        definition
            .normalize_author_value(&mut next_default, next_type, Default::default())
            .map_err(|e| fail(e.to_string()))?;
    }
    next_default
                .validate_type(next_type)
                .map_err(|error| fail(format!(
                    "NeedsRebind: local default does not match the requested type; original declaration remains unchanged ({error})"
                )))?;
    Ok(LocalVariableDeclaration {
        id: before.id,
        name: if get("behavior.name").is_some() {
            text("behavior.name")?.into()
        } else {
            before.name.clone()
        },
        data_type: next_type,
        default: next_default,
    })
}
