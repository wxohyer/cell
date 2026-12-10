//! 行为语义快照构建、节点规范化、端口投影与查询裁剪实现。

use super::*;

pub fn member_ref(
    document: CellId,
    definition: DefinitionId,
    group: &str,
    id: impl std::fmt::Display,
) -> SemanticRef {
    let kind = match group {
        "variables" => "blueprint.variable",
        "types" => "blueprint.type",
        "events" => "blueprint.event",
        "interfaces" => "blueprint.interface",
        "bindings" => "blueprint.binding",
        "handlers" => "blueprint.handler",
        "imports" => "blueprint.import",
        "library_imports" => "blueprint.library_import",
        _ => unreachable!(),
    };
    SemanticRef::document_path(
        name(kind),
        document,
        SemanticPath::new(format!("behavior/{definition}/{group}/{id}"))
            .expect("typed member path"),
    )
}
pub(super) fn property(value: SemanticValue) -> SemanticProperty {
    SemanticProperty {
        value,
        mutable: true,
        sensitive: false,
    }
}
pub(super) fn metadata<T: Serialize>(value: &T) -> Result<SemanticValue, ProjectCommandError> {
    let value = serde_json::to_string(value).map_err(|error| failure(error.to_string()))?;
    if value.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "behavior projection exceeds its byte budget",
        ));
    }
    Ok(SemanticValue::Text(value))
}
pub(super) fn contained(node: &mut SemanticNode, parent: SemanticRef) {
    node.relations.push(SemanticRelation {
        kind: name("semantic.contained_by"),
        source: node.reference.clone(),
        target: parent,
        label: None,
    });
}
pub(super) fn semantic_node(reference: SemanticRef, label: String, operations: &[&str]) -> SemanticNode {
    let schema = behavior_operation_schema_ref();
    SemanticNode {
        kind: reference.kind.clone(),
        reference,
        label,
        description: None,
        state: SemanticState {
            enabled: true,
            ..Default::default()
        },
        properties: BTreeMap::new(),
        relations: Vec::new(),
        origin: None,
        affordances: schema
            .operations
            .iter()
            .filter(|operation| operations.contains(&operation.action.operation.as_str()))
            .map(|operation| operation.action.clone())
            .collect(),
    }
}
/// One current variable row, shared by full projection and sparse structural Diff.
pub(crate) fn variable_snapshot_node(
    document: CellId,
    definition: DefinitionId,
    variable: &VariableDeclaration,
    initial_value: Option<&AuthorValue>,
) -> Result<SemanticNode, ProjectCommandError> {
    let mut node = semantic_node(
        member_ref(document, definition, "variables", variable.id),
        variable.name.clone(),
        VARIABLE_ACTIONS,
    );
    for (key, value) in [
        ("behavior.declaration", metadata(variable)?),
        ("behavior.id", SemanticValue::Text(variable.id.to_string())),
        ("behavior.name", SemanticValue::Text(variable.name.clone())),
        (
            "behavior.type",
            crate::public_interface::pin_type_semantic(variable.data_type),
        ),
        ("behavior.default", author_value_semantic(&variable.default)),
    ] {
        node.properties.insert(name(key), property(value));
    }
    if let Some(value) = initial_value {
        node.properties.insert(
            name("behavior.initial_value"),
            property(author_value_semantic(value)),
        );
        node.properties.insert(
            name("behavior.initial_value_record"),
            property(metadata(value)?),
        );
    }
    contained(&mut node, definition_ref(document, definition));
    Ok(node)
}

/// One current handler row, shared by full projection and sparse structural Diff.
pub(crate) fn handler_snapshot_node(
    document: CellId,
    definition: DefinitionId,
    handler: &EventHandlerDeclaration,
) -> Result<SemanticNode, ProjectCommandError> {
    let mut node = semantic_node(
        member_ref(document, definition, "handlers", handler.id),
        handler.host_event.clone(),
        HANDLER_ACTIONS,
    );
    node.properties
        .insert(name("behavior.declaration"), property(metadata(handler)?));
    node.properties.insert(
        name("blueprint.entry_graph"),
        property(SemanticValue::Reference(Box::new(graph_semantic_ref(
            document,
            GraphTarget::Definition {
                definition: definition,
                graph: handler.graph,
            },
        )))),
    );
    node.properties.insert(
        name("blueprint.entry_event"),
        property(SemanticValue::Reference(Box::new(member_ref(
            document,
            definition,
            "events",
            handler.event,
        )))),
    );
    contained(&mut node, definition_ref(document, definition));
    Ok(node)
}

pub(crate) fn event_snapshot_node(
    document: CellId,
    definition: DefinitionId,
    event: &EventDeclaration,
) -> Result<SemanticNode, ProjectCommandError> {
    let mut node = semantic_node(
        member_ref(document, definition, "events", event.id),
        event.name.clone(),
        EVENT_ACTIONS,
    );
    node.properties
        .insert(name("behavior.declaration"), property(metadata(event)?));
    node.properties.insert(
        name("behavior.id"),
        property(SemanticValue::Text(event.id.to_string())),
    );
    node.properties.insert(
        name("behavior.name"),
        property(SemanticValue::Text(event.name.clone())),
    );
    node.properties.insert(
        name("behavior.port_count"),
        property(SemanticValue::Integer(event.parameters.len() as i64)),
    );
    contained(&mut node, definition_ref(document, definition));
    Ok(node)
}

pub fn normalize_graph_node(node: &mut SemanticNode) {
    node.state.selected = false;
    node.state.status = None;
    node.affordances = node
        .affordances
        .iter()
        .filter_map(|action| crate::schema_environment::behavior_action(&action.operation).cloned())
        .collect();
}

/// 同一作者定义的完整与局部投影共用此规则。此处只修正语义描述，
/// 不决定存储算法或费用；函数参数、覆盖值与绑定等作者字段完整保留。
#[cfg(test)]
pub(crate) fn normalize_author_node_row(
    definition: &BlueprintDefinition,
    author: &NodeData,
    row: &mut SemanticNode,
) {
    normalize_graph_node(row);
    let eligible = crate::library_error_authoring::error_mode_eligible(definition, author);
    if !eligible {
        row.affordances
            .retain(|action| action.operation.as_str() != "blueprint.library_error_mode");
    }
    if let Some(property) = row
        .properties
        .get_mut(&name("blueprint.library_error_mode"))
    {
        property.mutable = eligible;
    }
}
/// Complete graph persistence record delta used by local Applied projections.
pub fn expected_graph_record_diff(
    document: CellId,
    graph: GraphTarget,
    before: &GraphData,
    after: &GraphData,
) -> Result<SemanticDiff, ProjectCommandError> {
    let before = metadata(before)?;
    let after = metadata(after)?;
    Ok(SemanticDiff {
        changes: if before == after {
            Vec::new()
        } else {
            vec![SemanticChange::PropertyChanged {
                target: graph_semantic_ref(document, graph),
                property: name("behavior.graph_record"),
                before: Some(before),
                after: Some(after),
            }]
        },
    })
}
/// Public query projection only. Complete internal snapshots/Diffs must never call this.
pub fn prune_behavior_snapshot_for_query(snapshot: &mut SemanticSnapshot) {
    fn value_bytes(value: &SemanticValue) -> usize {
        match value {
            SemanticValue::Text(value) => value.len(),
            SemanticValue::List(values) => values.iter().map(value_bytes).sum(),
            SemanticValue::Object(values) => values.values().map(value_bytes).sum(),
            _ => 0,
        }
    }
    for node in &mut snapshot.nodes {
        if !node.reference.kind.as_str().starts_with("behavior.")
            && !node.reference.kind.as_str().starts_with("blueprint.")
        {
            continue;
        }
        let mut omitted = Vec::new();
        for key in ["behavior.graph_record", "behavior.initial_value_record"] {
            if let Some(value) = node.properties.remove(&name(key)) {
                let bytes = value_bytes(&value.value);
                node.properties.insert(
                    name(if key == "behavior.graph_record" {
                        "behavior.graph_record_bytes"
                    } else {
                        "behavior.initial_value_record_bytes"
                    }),
                    SemanticProperty {
                        value: SemanticValue::Integer(bytes as i64),
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        for (key, property) in &mut node.properties {
            if key.as_str() != "behavior.node_order" && value_bytes(&property.value) > 16 * 1024 {
                omitted.push(SemanticValue::Object(
                    [
                        (name("behavior.field"), SemanticValue::Text(key.to_string())),
                        (
                            name("behavior.bytes"),
                            SemanticValue::Integer(value_bytes(&property.value) as i64),
                        ),
                    ]
                    .into(),
                ));
                property.value = SemanticValue::Null;
                property.mutable = false;
            }
        }
        if !omitted.is_empty() {
            node.properties.insert(
                name("behavior.omitted_large_values"),
                SemanticProperty {
                    value: SemanticValue::List(omitted),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        if node.label.len() > 1024 {
            node.label = node.label.chars().take(256).collect();
        }
    }
    snapshot.canonicalize();
}
pub(super) fn port_snapshot(
    document: CellId,
    definition: DefinitionId,
    group: &str,
    owner: String,
    port: &PortDeclaration,
) -> Result<SemanticNode, ProjectCommandError> {
    let parent = SemanticRef::document_path(
        name(if group == "events" {
            "blueprint.event"
        } else {
            "blueprint.interface"
        }),
        document,
        SemanticPath::new(format!("behavior/{definition}/{group}/{owner}")).unwrap(),
    );
    let reference = SemanticRef::document_path(
        name("blueprint.interface_port"),
        document,
        SemanticPath::new(format!(
            "behavior/{definition}/{group}/{owner}/ports/{}",
            port.id
        ))
        .unwrap(),
    );
    let mut node = semantic_node(reference, port.name.clone(), &[]);
    node.properties
        .insert(name("behavior.declaration"), property(metadata(port)?));
    node.properties.insert(
        name("behavior.id"),
        property(SemanticValue::Text(port.id.to_string())),
    );
    node.properties.insert(
        name("behavior.name"),
        property(SemanticValue::Text(port.name.clone())),
    );
    node.properties.insert(
        name("behavior.type"),
        property(crate::public_interface::pin_type_semantic(port.data_type)),
    );
    contained(&mut node, parent);
    Ok(node)
}
pub fn shared_behavior_snapshot<R: Serialize, L: Serialize>(
    document: CellId,
    revision: u64,
    current: Option<&EmbeddedBehavior<R, L>>,
    host: &impl BehaviorHost<R, L>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let mut snapshot = SemanticSnapshot::new(name("cell.blueprint"), revision);
    let mut root = semantic_node(
        behavior_owner_ref(document),
        "Behavior".into(),
        if current.is_some() {
            OWNER_ACTIONS_PRESENT
        } else {
            OWNER_ACTIONS_EMPTY
        },
    );
    root.properties.insert(
        name("behavior.present"),
        property(SemanticValue::Bool(current.is_some())),
    );
    root.properties.insert(
        name("behavior.host_operations"),
        property(SemanticValue::List(host_operation_inventory(
            &host.host_operation_specs(),
        )?)),
    );
    snapshot.nodes.push(root);
    if let Some(current) = current {
        validate_behavior(document, current, host)?;
        let definition = &current.definition;
        let mut root = semantic_node(
            definition_ref(document, definition.id),
            "Blueprint definition".into(),
            DEFINITION_ACTIONS,
        );
        root.properties.insert(
            name("behavior.definition_id"),
            property(SemanticValue::Text(definition.id.to_string())),
        );
        root.properties.insert(
            name("behavior.library_import_order"),
            property(SemanticValue::List(
                definition
                    .library_imports
                    .iter()
                    .map(|import| SemanticValue::Text(import.id.to_string()))
                    .collect(),
            )),
        );
        if let Some(graph) = definition.main_event_graph {
            root.properties.insert(
                name("blueprint.main_event_graph"),
                SemanticProperty {
                    value: SemanticValue::Reference(Box::new(graph_semantic_ref(
                        document,
                        GraphTarget::Definition {
                            definition: definition.id,
                            graph,
                        },
                    ))),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        contained(&mut root, behavior_owner_ref(document));
        snapshot.nodes.push(root);
        for graph in &definition.graphs {
            let editor = BlueprintEditor::from_graph_data(&graph.data)
                .map_err(|error| failure(error.to_string()))?;
            let registry = host
                .semantic_registry()
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| std::borrow::Cow::Owned(BlueprintNodeRegistry::new()));
            let target = GraphTarget::Definition {
                definition: definition.id,
                graph: graph.id,
            };
            let mut nodes = BlueprintSemanticAdapter::new_for_graph(
                document, target, revision, &editor, &registry,
            )
            .complete_author_snapshot_with_order(
                definition,
                &graph.data.nodes,
                host.defer_snapshot_node_order(),
            )
            .ok_or_else(|| failure("author and graph projection order differs"))?
            .nodes;
            for node in &mut nodes {
                if node.reference == graph_semantic_ref(document, target) {
                    node.label = graph.name.clone();
                    contained(node, definition_ref(document, definition.id));
                    node.properties.insert(
                        name("behavior.graph_name"),
                        property(SemanticValue::Text(graph.name.clone())),
                    );
                    node.properties.insert(
                        name("behavior.graph_record"),
                        property(metadata(&graph.data)?),
                    );
                    node.properties.insert(
                        name("behavior.node_order"),
                        SemanticProperty {
                            value: SemanticValue::List(
                                graph
                                    .data
                                    .nodes
                                    .iter()
                                    .map(|node| SemanticValue::Text(node.id.to_string()))
                                    .collect(),
                            ),
                            mutable: false,
                            sensitive: false,
                        },
                    );
                    node.affordances.extend(
                        behavior_operation_schema_ref()
                            .operations
                            .iter()
                            .filter(|op| {
                                GRAPH_BEHAVIOR_ACTIONS.contains(&op.action.operation.as_str())
                            })
                            .map(|op| op.action.clone()),
                    );
                }
            }
            snapshot.nodes.extend(nodes);
        }
        for variable in &definition.variables {
            snapshot.nodes.push(variable_snapshot_node(
                document,
                definition.id,
                variable,
                current.slot.initial_values.get(&variable.id),
            )?);
        }
        for event in &definition.events {
            snapshot.nodes.push(event_snapshot_node(document, definition.id, event)?);
            for port in &event.parameters {
                snapshot.nodes.push(port_snapshot(
                    document,
                    definition.id,
                    "events",
                    event.id.to_string(),
                    port,
                )?);
            }
        }
        for export in &definition.interfaces {
            let mut node = semantic_node(
                member_ref(document, definition.id, "interfaces", export.id),
                export.name.clone(),
                INTERFACE_ACTIONS,
            );
            node.properties
                .insert(name("behavior.declaration"), property(metadata(export)?));
            if let Some(graph) = export.graph {
                node.properties.insert(
                    name("blueprint.entry_graph"),
                    property(SemanticValue::Reference(Box::new(graph_semantic_ref(
                        document,
                        GraphTarget::Definition {
                            definition: definition.id,
                            graph,
                        },
                    )))),
                );
            }
            node.properties.insert(
                name("behavior.id"),
                property(SemanticValue::Text(export.id.to_string())),
            );
            node.properties.insert(
                name("behavior.name"),
                property(SemanticValue::Text(export.name.clone())),
            );
            node.properties.insert(
                name("behavior.kind"),
                property(SemanticValue::Text(
                    match export.kind {
                        InterfaceKind::Property => "property",
                        InterfaceKind::Command => "command",
                        InterfaceKind::Event => "event",
                        InterfaceKind::Function => "function",
                        InterfaceKind::Task => "task",
                    }
                    .into(),
                )),
            );
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
            for port in export.inputs.iter().chain(&export.outputs) {
                snapshot.nodes.push(port_snapshot(
                    document,
                    definition.id,
                    "interfaces",
                    export.id.to_string(),
                    port,
                )?);
            }
        }
        for import in &definition.library_imports {
            let mut node = semantic_node(
                member_ref(document, definition.id, "library_imports", import.id),
                import.library.name.clone(),
                &[],
            );
            node.properties
                .insert(name("behavior.declaration"), property(metadata(import)?));
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
        }
        for import in &definition.imports {
            let mut node = semantic_node(
                member_ref(document, definition.id, "imports", import.id),
                import.name.clone(),
                &["behavior.import_refresh", "behavior.import_remove"],
            );
            node.properties
                .insert(name("behavior.declaration"), property(metadata(import)?));
            node.properties.insert(
                name("behavior.signature"),
                property(crate::public_interface::signature_value(&import.signature)),
            );
            node.properties.insert(
                name("behavior.id"),
                property(SemanticValue::Text(import.id.to_string())),
            );
            node.properties.insert(
                name("behavior.name"),
                property(SemanticValue::Text(import.name.clone())),
            );
            node.properties.insert(
                name("behavior.binding"),
                property(SemanticValue::Reference(Box::new(member_ref(
                    document,
                    definition.id,
                    "bindings",
                    import.binding,
                )))),
            );
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
        }
        for binding in &definition.bindings {
            let mut node = semantic_node(
                member_ref(document, definition.id, "bindings", binding.id),
                binding.name.clone(),
                if binding.kind == BindingKind::Resource {
                    RESOURCE_BINDING_ACTIONS
                } else {
                    LOCAL_BINDING_ACTIONS
                },
            );
            node.properties
                .insert(name("behavior.declaration"), property(metadata(binding)?));
            node.properties.insert(
                name("behavior.id"),
                property(SemanticValue::Text(binding.id.to_string())),
            );
            node.properties.insert(
                name("behavior.name"),
                property(SemanticValue::Text(binding.name.clone())),
            );
            node.properties.insert(
                name("behavior.kind"),
                property(SemanticValue::Text(
                    if binding.kind == BindingKind::Resource {
                        "resource"
                    } else {
                        "local_target"
                    }
                    .into(),
                )),
            );
            if let Some(value) = current.slot.resources.get(&binding.id) {
                node.properties
                    .insert(name("behavior.resource"), property(metadata(value)?));
            }
            if let Some(value) = current.slot.targets.get(&binding.id) {
                node.properties
                    .insert(name("behavior.target"), property(metadata(value)?));
            }
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
        }
        for handler in &definition.handlers {
            snapshot
                .nodes
                .push(handler_snapshot_node(document, definition.id, handler)?);
        }
    }
    if let Some(current) = current {
        crate::local_authoring::append_snapshot(&mut snapshot, document, &current.definition)?;
        crate::type_authoring::append_snapshot(&mut snapshot, document, &current.definition)?;
    }
    if host.defer_snapshot_node_order() {
        snapshot.canonicalize_metadata();
    } else {
        snapshot.canonicalize();
    }
    Ok(snapshot)
}
