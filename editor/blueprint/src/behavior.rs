//! Shared owner-document behavior authoring. Host adapters own publication and host-specific validation.
use crate::*;
use cell_id::{CellId, IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectDomainSchema, ProjectErrorCode};
use cell_semantics::*;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[cfg(test)]
#[path = "schema_cache_tests.rs"]
mod schema_cache_tests;

pub trait BehaviorHost<R, L> {
    /// Definition-only library hosts validate an abstract parameter, never a
    /// live Widget. Actual owner hosts keep the default missing-target error.
    fn abstract_binding_for_local(&self, _target: &L) -> Option<BindingId> {
        None
    }
    fn abstract_local(&self, _binding: BindingId) -> Result<Option<L>, ProjectCommandError> {
        Ok(None)
    }

    /// Owning endpoint policy for contextual library calls, independent of ordinary Host nodes.
    fn library_host_kind(&self) -> Option<blueprint_definition::LibraryHostKind> {
        None
    }

    /// Author resource contract only; this never resolves a runtime receiver.
    fn is_ui_resource_binding(&self, _binding: BindingId, _resource: Option<&R>) -> bool {
        false
    }

    fn host_operation_specs(&self) -> Vec<blueprint::HostOperationSpec> {
        blueprint::builtin_operation_specs()
    }
    fn local_from_reference(&self, reference: &SemanticRef) -> Result<L, ProjectCommandError>;
    fn local_matches_reference(
        &self,
        _local: &L,
        _reference: &SemanticRef,
    ) -> Result<bool, ProjectCommandError> {
        Err(failure("host local reference equality unavailable"))
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&L>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError>;
    /// Missing author-local targets stay saveable only when the host validates
    /// the retained event vocabulary and parameter shape without a live target.
    fn validate_unbound_event(
        &self,
        _event: &str,
        _parameters: &[PortDeclaration],
    ) -> Result<(), ProjectCommandError> {
        Err(failure("event target binding is missing"))
    }
    fn resource_from_value(&self, value: &SemanticValue) -> Result<R, ProjectCommandError>;
    fn validate_resource(&self, resource: &R) -> Result<(), ProjectCommandError>;
    fn validate_local(&self, target: &L) -> Result<(), ProjectCommandError>;
    fn validate_local_query(
        &self,
        _target: &L,
        _operation: blueprint::HostOperation,
    ) -> Result<(), ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "host local query capability unavailable",
        ))
    }
    fn local_object_kind(&self, _target: &L) -> Result<ObjectKind, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "host local category introspection unavailable",
        ))
    }
}
pub struct BehaviorApplyResult<R, L> {
    pub behavior: Option<EmbeddedBehavior<R, L>>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}
fn failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn definition_error(error: DefinitionError) -> ProjectCommandError {
    ProjectCommandError::new(
        if error == DefinitionError::Budget {
            ProjectErrorCode::BudgetExceeded
        } else {
            ProjectErrorCode::InvalidRequest
        },
        error.to_string(),
    )
}
fn name(value: &str) -> SemanticName {
    value.parse().expect("built-in behavior name")
}
pub fn behavior_owner_ref(document: CellId) -> SemanticRef {
    SemanticRef::document_path(
        name("behavior.owner"),
        document,
        SemanticPath::new("behavior").unwrap(),
    )
}
pub fn definition_ref(document: CellId, id: DefinitionId) -> SemanticRef {
    SemanticRef::document_path(
        name("blueprint.definition"),
        document,
        SemanticPath::new(format!("behavior/{id}")).unwrap(),
    )
}
pub fn validate_behavior<R, L>(
    _: CellId,
    behavior: &EmbeddedBehavior<R, L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    validate_behavior_content(behavior, host)
}
pub fn validate_behavior_content<R, L>(
    behavior: &EmbeddedBehavior<R, L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    validate_behavior_parts(&behavior.definition, &behavior.slot, host)
}
pub fn validate_behavior_parts<R, L>(
    definition: &BlueprintDefinition,
    slot: &BehaviorSlot<R, L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    blueprint_definition::validate_behavior_slot(definition, slot, Default::default())
        .map_err(definition_error)?;
    let specs = crate::program_compiler::host_signatures_for_definition(
        definition,
        &host.host_operation_specs(),
    )
    .map_err(|e| failure(e.to_string()))?;
    for graph in &definition.graphs {
        for node in &graph.data.nodes {
            if let NodeProperty::LibraryCall(call) = &node.property
                && !call.is_unselected()
            {
                let (_, spec, _) = definition
                    .library_callable(call)
                    .map_err(definition_error)?;
                if let Some(blueprint_definition::LibraryContextTarget::PublicInterface {
                    import,
                }) = call.context_target
                {
                    let declaration = definition
                        .imports
                        .iter()
                        .find(|candidate| candidate.id == import)
                        .ok_or_else(|| failure("public library context import missing"))?;
                    if !host.is_ui_resource_binding(
                        declaration.binding,
                        slot.resources.get(&declaration.binding),
                    ) {
                        return Err(failure(
                            "public library context requires a UI resource declaration",
                        ));
                    }
                }
                if let Some(expected) = spec
                    .host_context
                    .and_then(|context| context.bound_object_kind())
                {
                    if expected == ObjectKind::Animator
                        && host.library_host_kind()
                            != Some(blueprint_definition::LibraryHostKind::Scene)
                    {
                        return Err(failure(
                            "Animator library context requires a Scene endpoint",
                        ));
                    }
                    if let Some(blueprint_definition::LibraryContextTarget::Binding { binding }) =
                        call.context_target
                    {
                        let abstract_target = host.abstract_local(binding)?;
                        match slot.targets.get(&binding).or(abstract_target.as_ref()) {
                            Some(target) if host.local_object_kind(target)? != expected => {
                                return Err(failure(
                                    "library context target category differs from callable contract",
                                ));
                            }
                            None if expected == ObjectKind::Animator => {
                                return Err(failure(
                                    "Animator library context requires a bound owner-local Animator",
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
            if matches!(node.property, NodeProperty::HostCall(_)) {
                let signature =
                    blueprint_definition::node_signature(definition, graph.id, node, &specs)
                        .map_err(definition_error)?;
                if node.dynamic_pins != signature {
                    return Err(failure("host node signature NeedsRebind"));
                }
            }
        }
    }
    for resource in slot.resources.values() {
        host.validate_resource(resource)?;
    }
    for local in slot.targets.values() {
        host.validate_local(local)?;
    }
    for handler in &definition.handlers {
        if handler.host_event == "behavior.custom" {
            if handler.target.is_some() {
                return Err(failure("custom event cannot bind arbitrary host target"));
            }
            continue;
        }
        let abstract_target = handler
            .target
            .map(|id| host.abstract_local(id))
            .transpose()?
            .flatten();
        let target = handler
            .target
            .and_then(|id| slot.targets.get(&id).or(abstract_target.as_ref()));
        let event = definition
            .events
            .iter()
            .find(|event| event.id == handler.event)
            .ok_or_else(|| failure("handler event is missing"))?;
        if handler.target.is_some() && target.is_none() {
            host.validate_unbound_event(&handler.host_event, &event.parameters)?;
            continue;
        }
        let parameters = host.event_schema(&handler.host_event, target)?;
        if parameters.len() != event.parameters.len()
            || parameters
                .iter()
                .zip(&event.parameters)
                .any(|(expected, actual)| {
                    expected.name != actual.name || expected.data_type != actual.data_type
                })
        {
            return Err(failure(
                "host event signature is incompatible with the author declaration",
            ));
        }
    }
    Ok(())
}

pub fn parse_resource_reference(
    value: &SemanticValue,
) -> Result<cell_project::ProjectDomainAssetReference, ProjectCommandError> {
    let SemanticValue::Object(values) = value else {
        return Err(failure("resource must be an object"));
    };
    if values.keys().any(|key| {
        ![
            "behavior.asset",
            "behavior.expected_kind",
            "behavior.pinned_revision",
        ]
        .contains(&key.as_str())
    }) {
        return Err(failure("unknown resource reference field"));
    }
    let text = |key: &str| -> Result<Option<&str>, ProjectCommandError> {
        match values.get(&name(key)) {
            Some(SemanticValue::Text(value)) => Ok(Some(value)),
            None => Ok(None),
            _ => Err(failure("resource reference fields must be text")),
        }
    };
    let asset = text("behavior.asset")?
        .ok_or_else(|| failure("resource asset is required"))?
        .parse()
        .map_err(|_| failure("invalid typed resource asset"))?;
    let pinned_revision = text("behavior.pinned_revision")?
        .map(|value| {
            value
                .parse()
                .map_err(|_| failure("invalid typed resource revision"))
        })
        .transpose()?;
    let expected_kind = text("behavior.expected_kind")?
        .map(|kind| match kind {
            "binary" => Ok(db::AssetKind::Binary),
            "blueprint" => Ok(db::AssetKind::Blueprint),
            "ui" => Ok(db::AssetKind::Custom("ui".into())),
            "scene" => Ok(db::AssetKind::Scene),
            "prefab" => Ok(db::AssetKind::Prefab),
            "animation" => Ok(db::AssetKind::Animation),
            "audio" => Ok(db::AssetKind::Audio),
            "model" => Ok(db::AssetKind::Model),
            "material" => Ok(db::AssetKind::Material),
            "texture" => Ok(db::AssetKind::Texture),
            "cell.effect" => Ok(db::AssetKind::Custom("cell.effect".into())),
            "gaussian-splat" => Ok(db::AssetKind::Custom("gaussian-splat".into())),
            "blueprint_library" => Ok(db::AssetKind::Custom("blueprint_library".into())),
            _ => Err(failure("unsupported resource kind")),
        })
        .transpose()?;
    Ok(cell_project::ProjectDomainAssetReference {
        asset,
        expected_kind,
        pinned_revision,
    })
}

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
fn property(value: SemanticValue) -> SemanticProperty {
    SemanticProperty {
        value,
        mutable: true,
        sensitive: false,
    }
}
fn metadata<T: Serialize>(value: &T) -> Result<SemanticValue, ProjectCommandError> {
    let value = serde_json::to_string(value).map_err(|error| failure(error.to_string()))?;
    if value.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "behavior projection exceeds its byte budget",
        ));
    }
    Ok(SemanticValue::Text(value))
}
fn contained(node: &mut SemanticNode, parent: SemanticRef) {
    node.relations.push(SemanticRelation {
        kind: name("semantic.contained_by"),
        source: node.reference.clone(),
        target: parent,
        label: None,
    });
}
fn semantic_node(reference: SemanticRef, label: String, operations: &[&str]) -> SemanticNode {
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
pub fn normalize_graph_node(node: &mut SemanticNode) {
    node.state.selected = false;
    node.state.status = None;
    let catalog = behavior_operation_catalog();
    node.affordances = node
        .affordances
        .iter()
        .filter_map(|action| {
            catalog
                .action_index
                .get(&action.operation)
                .map(|index| catalog.schema.operations[*index].action.clone())
        })
        .collect();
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
fn port_snapshot(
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
            &[
                "behavior.ensure",
                "behavior.remove",
                "behavior.event_handler_ensure",
                "behavior.event_handler_bind",
            ]
        } else {
            &["behavior.ensure", "behavior.event_handler_ensure"]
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
            &[
                "behavior.graph_create",
                "behavior.function_create",
                "behavior.task_create",
                "behavior.variable_create",
                "behavior.event_create",
                "behavior.interface_create",
                "behavior.binding_create",
                "behavior.import_create",
            ],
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
            let registry = BlueprintNodeRegistry::new();
            let target = GraphTarget::Definition {
                definition: definition.id,
                graph: graph.id,
            };
            let mut nodes = BlueprintSemanticAdapter::new_for_graph(
                document, target, revision, &editor, &registry,
            )
            .complete_snapshot()
            .nodes;
            for node in &mut nodes {
                // Persistent diffs never carry transient editor selection or run status.
                normalize_graph_node(node);
                if let Some((_, _, id)) = crate::parse_node_target(&node.reference) {
                    if let Some(author) =
                        graph.data.nodes.iter().find(|candidate| candidate.id == id)
                    {
                        let eligible =
                            crate::library_error_authoring::error_mode_eligible(definition, author);
                        if !eligible {
                            node.affordances.retain(|action| {
                                action.operation.as_str() != "blueprint.library_error_mode"
                            });
                        }
                        if let Some(property) = node
                            .properties
                            .get_mut(&name("blueprint.library_error_mode"))
                        {
                            property.mutable = eligible;
                        }
                    }
                }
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
                                [
                                    "behavior.graph_delete",
                                    "behavior.graph_rename",
                                    "behavior.local_reference_create",
                                    "behavior.host_node_create",
                                    "blueprint.library_call_create",
                                ]
                                .contains(&op.action.operation.as_str())
                            })
                            .map(|op| op.action.clone()),
                    );
                }
            }
            snapshot.nodes.extend(nodes);
        }
        for variable in &definition.variables {
            let mut node = semantic_node(
                member_ref(document, definition.id, "variables", variable.id),
                variable.name.clone(),
                &[
                    "behavior.variable_set",
                    "behavior.variable_delete",
                    "behavior.slot_initial_set",
                    "behavior.slot_initial_remove",
                ],
            );
            node.properties
                .insert(name("behavior.declaration"), property(metadata(variable)?));
            node.properties.insert(
                name("behavior.id"),
                property(SemanticValue::Text(variable.id.to_string())),
            );
            node.properties.insert(
                name("behavior.name"),
                property(SemanticValue::Text(variable.name.clone())),
            );
            node.properties.insert(
                name("behavior.type"),
                property(crate::public_interface::pin_type_semantic(
                    variable.data_type,
                )),
            );
            node.properties.insert(
                name("behavior.default"),
                property(author_value_semantic(&variable.default)),
            );
            if let Some(value) = current.slot.initial_values.get(&variable.id) {
                node.properties.insert(
                    name("behavior.initial_value"),
                    property(author_value_semantic(value)),
                );
                node.properties.insert(
                    name("behavior.initial_value_record"),
                    property(metadata(value)?),
                );
            }
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
        }
        for event in &definition.events {
            let mut node = semantic_node(
                member_ref(document, definition.id, "events", event.id),
                event.name.clone(),
                &["behavior.event_set", "behavior.event_delete"],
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
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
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
                &["behavior.interface_set", "behavior.interface_delete"],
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
                    &["behavior.binding_remove", "behavior.resource_bind"]
                } else {
                    &["behavior.binding_remove", "behavior.local_bind"]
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
            let mut node = semantic_node(
                member_ref(document, definition.id, "handlers", handler.id),
                handler.host_event.clone(),
                &["behavior.handler_remove"],
            );
            node.properties
                .insert(name("behavior.declaration"), property(metadata(handler)?));
            node.properties.insert(
                name("blueprint.entry_graph"),
                property(SemanticValue::Reference(Box::new(graph_semantic_ref(
                    document,
                    GraphTarget::Definition {
                        definition: definition.id,
                        graph: handler.graph,
                    },
                )))),
            );
            node.properties.insert(
                name("blueprint.entry_event"),
                property(SemanticValue::Reference(Box::new(member_ref(
                    document,
                    definition.id,
                    "events",
                    handler.event,
                )))),
            );
            contained(&mut node, definition_ref(document, definition.id));
            snapshot.nodes.push(node);
        }
    }
    if let Some(current) = current {
        crate::local_authoring::append_snapshot(&mut snapshot, document, &current.definition)?;
        crate::type_authoring::append_snapshot(&mut snapshot, document, &current.definition)?;
    }
    snapshot.canonicalize();
    Ok(snapshot)
}

fn parameter(
    key: &str,
    kind: SemanticValueKind,
    required: bool,
    description: &str,
) -> SemanticParameter {
    SemanticParameter {
        name: name(key),
        label: key.into(),
        description: Some(description.into()),
        schema: SemanticValueSchema {
            kind: Some(kind),
            required,
            ..Default::default()
        },
    }
}
fn text_parameter(key: &str, required: bool) -> SemanticParameter {
    parameter(
        key,
        SemanticValueKind::Text,
        required,
        "Nonempty bounded UTF-8 text, max 1024 bytes",
    )
}
fn type_parameter(required: bool) -> SemanticParameter {
    let mut value = text_parameter("behavior.type", required);
    value.schema.kind = None;
    value.description=Some("Scalar protocol name, or exact named/imported type value from authorized query. One tagged type is authority; no separate type_ref.".into());
    value.schema.allowed = [
        "boolean", "integer", "number", "string", "text", "name", "color", "vector", "object",
        "handle", "resource", "any",
    ]
    .into_iter()
    .map(|value| SemanticValue::Text(value.into()))
    .collect();
    value.schema.allowed.clear();
    value
}
fn value_parameter(required: bool) -> SemanticParameter {
    parameter(
        "behavior.value",
        SemanticValueKind::Object,
        required,
        "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
    )
}
fn ports_parameter(key: &str) -> SemanticParameter {
    let mut p = parameter(
        key,
        SemanticValueKind::List,
        false,
        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
    );
    p.schema.item = Some(Box::new(SemanticValueSchema::of_kind(
        SemanticValueKind::Object,
    )));
    p
}
fn reference_parameter(key: &str) -> SemanticParameter {
    parameter(
        key,
        SemanticValueKind::Reference,
        false,
        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
    )
}
fn interface_parameters(required: bool) -> Vec<SemanticParameter> {
    let mut kind = text_parameter("behavior.kind", required);
    kind.schema.allowed = ["property", "command", "event", "function", "task"]
        .into_iter()
        .map(|kind| SemanticValue::Text(kind.into()))
        .collect();
    let mut mode = text_parameter("behavior.mode", false);
    mode.schema.allowed = [
        SemanticValue::Text("read_only".into()),
        SemanticValue::Text("read_write".into()),
    ]
    .into();
    mode.description=Some("Property only. read_only generates one value output; read_write generates distinct value input/output of the bound variable type. New create defaults read_write only when a real variable is linked and neither inputs nor outputs argument was supplied. Explicit interface_set mode repairs an empty Property; it never overwrites explicit ports.".into());
    kind.description=Some("Property: link behavior.variable, exactly one output and optional matching input; mode can generate canonical fresh PortIds. Command: graph, optional input, no public output. Function: graph, optional input/output and matching Return. Event: link behavior.event; inputs match declared parameters, outputs empty. Function/Task support up to 256 stable typed inputs/outputs. Read behavior.public_signature or behavior.public_reason from Project query; never guess PortIds.".into());
    let mut result = vec![
        text_parameter("behavior.name", required),
        parameter(
            "behavior.pure",
            SemanticValueKind::Bool,
            false,
            "Function only: data-demand call without external effects or suspension",
        ),
        text_parameter("behavior.visibility", false),
        mode,
        kind,
        ports_parameter("behavior.inputs"),
        ports_parameter("behavior.outputs"),
        reference_parameter("behavior.graph"),
        reference_parameter("behavior.variable"),
        reference_parameter("behavior.event"),
    ];
    for parameter in &mut result {
        if ["behavior.graph", "behavior.variable", "behavior.event"]
            .contains(&parameter.name.as_str())
        {
            parameter.schema.kind = None;
            parameter.description=Some("Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.".into());
        }
    }
    result
}
pub fn behavior_operation_schema() -> ProjectDomainSchema {
    // Owned protocol discovery callers may customize their copy. Warm projection and
    // validation borrow the immutable catalog instead of cloning this entire schema.
    behavior_operation_schema_ref().clone()
}

struct BehaviorOperationCatalog {
    schema: ProjectDomainSchema,
    action_index: BTreeMap<SemanticName, usize>,
}

fn behavior_operation_catalog() -> &'static BehaviorOperationCatalog {
    static CATALOG: OnceLock<BehaviorOperationCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut schema = behavior_operation_schema_base_ref().clone();
        schema.operations.extend(
            crate::local_authoring::schema_ref()
                .operations
                .iter()
                .cloned(),
        );
        schema.operations.extend(
            crate::type_authoring::schema_ref()
                .operations
                .iter()
                .cloned(),
        );
        let mut action_index = BTreeMap::new();
        for (index, operation) in schema.operations.iter().enumerate() {
            // Preserve the previous first-match normalization semantics.
            action_index
                .entry(operation.action.operation.clone())
                .or_insert(index);
        }
        BehaviorOperationCatalog {
            schema,
            action_index,
        }
    })
}

pub(crate) fn behavior_operation_schema_ref() -> &'static ProjectDomainSchema {
    &behavior_operation_catalog().schema
}

pub(crate) fn behavior_operation_schema_base_ref() -> &'static ProjectDomainSchema {
    // Only argument-free protocol descriptions live here. Host capabilities,
    // declaration identity and caller authorization remain request/context dependent.
    static SCHEMA: OnceLock<ProjectDomainSchema> = OnceLock::new();
    SCHEMA.get_or_init(build_behavior_operation_schema_base)
}

fn build_behavior_operation_schema_base() -> ProjectDomainSchema {
    let specifications: Vec<(&str, &str, Vec<SemanticParameter>)> = vec![
        (
            "behavior.host_node_create",
            "blueprint.graph",
            vec![
                text_parameter("behavior.operation", true),
                {
                    let mut parameter = text_parameter("behavior.transform_component", false);
                    parameter.schema.allowed = ["translation", "rotation_euler_degrees", "scale"]
                        .map(|value| SemanticValue::Text(value.into()))
                        .into();
                    parameter.description = Some("Only scene.set_transform: preserve the other runtime components using GetTransform; requires behavior.target owner-local Entity. Omit for a full transform node.".into());
                    parameter
                },
                reference_parameter("behavior.target"),
                reference_parameter("behavior.binding"),
                reference_parameter("behavior.source_node"),
                parameter(
                    "blueprint.position_x",
                    SemanticValueKind::Number,
                    false,
                    "Finite canvas X; supply together with Y, absolute value <= 1000000",
                ),
                parameter(
                    "blueprint.position_y",
                    SemanticValueKind::Number,
                    false,
                    "Finite canvas Y; supply together with X, absolute value <= 1000000",
                ),
            ],
        ),
        ("behavior.ensure", "behavior.owner", vec![]),
        (
            "behavior.function_create",
            "blueprint.definition",
            vec![
                text_parameter("behavior.name", true),
                ports_parameter("behavior.inputs"),
                ports_parameter("behavior.outputs"),
            ],
        ),
        (
            "behavior.task_create",
            "blueprint.definition",
            vec![
                text_parameter("behavior.name", true),
                ports_parameter("behavior.inputs"),
                ports_parameter("behavior.outputs"),
            ],
        ),
        ("behavior.remove", "behavior.owner", vec![]),
        (
            "behavior.local_reference_create",
            "blueprint.graph",
            vec![
                text_parameter("behavior.name", true),
                reference_parameter("behavior.target"),
                parameter(
                    "blueprint.position_x",
                    SemanticValueKind::Number,
                    true,
                    "Finite canvas X coordinate",
                ),
                parameter(
                    "blueprint.position_y",
                    SemanticValueKind::Number,
                    true,
                    "Finite canvas Y coordinate",
                ),
            ],
        ),
        (
            "behavior.import_create",
            "blueprint.definition",
            vec![
                text_parameter("behavior.name", true),
                reference_parameter("behavior.binding"),
                parameter(
                    "behavior.signature",
                    SemanticValueKind::Object,
                    true,
                    "Candidate signature: behavior.project/asset/definition/export typed Text IDs, behavior.kind property/command/function/event/task, behavior.inputs/outputs up to256 List of {behavior.id:PortId Text,behavior.name:Text,behavior.type:scalar Text or tagged nominal Object}, behavior.declaration_source optional complete project/asset/definition/pinned_revision, behavior.required_types trusted type contract List. Exact trusted source is validated at prepare/apply/save/reopen; this is not authority.",
                ),
            ],
        ),
        (
            "behavior.import_refresh",
            "blueprint.import",
            vec![parameter(
                "behavior.signature",
                SemanticValueKind::Object,
                true,
                "Exact candidate signature, verified against the currently authorized source; connected stale pins require removal before refresh.",
            )],
        ),
        ("behavior.import_remove", "blueprint.import", vec![]),
        (
            "behavior.event_handler_ensure",
            "behavior.owner",
            vec![
                text_parameter("behavior.host_event", false),
                reference_parameter("behavior.target"),
                reference_parameter("behavior.event"),
                text_parameter("behavior.name", false),
            ],
        ),
        (
            "behavior.event_handler_bind",
            "behavior.owner",
            vec![
                text_parameter("behavior.host_event", true),
                reference_parameter("behavior.target"),
                reference_parameter("behavior.handler"),
                reference_parameter("behavior.event"),
                reference_parameter("behavior.entry"),
            ],
        ),
        (
            "behavior.graph_create",
            "blueprint.definition",
            vec![text_parameter("behavior.name", true)],
        ),
        (
            "behavior.graph_rename",
            "blueprint.graph",
            vec![text_parameter("behavior.name", true)],
        ),
        ("behavior.graph_delete", "blueprint.graph", vec![]),
        (
            "behavior.variable_create",
            "blueprint.definition",
            vec![
                text_parameter("behavior.name", true),
                type_parameter(true),
                value_parameter(false),
            ],
        ),
        (
            "behavior.variable_set",
            "blueprint.variable",
            vec![
                text_parameter("behavior.name", false),
                type_parameter(false),
                value_parameter(false),
            ],
        ),
        ("behavior.variable_delete", "blueprint.variable", vec![]),
        (
            "behavior.slot_initial_set",
            "blueprint.variable",
            vec![value_parameter(true)],
        ),
        ("behavior.slot_initial_remove", "blueprint.variable", vec![]),
        (
            "behavior.event_create",
            "blueprint.definition",
            vec![
                text_parameter("behavior.name", true),
                ports_parameter("behavior.inputs"),
            ],
        ),
        (
            "behavior.event_set",
            "blueprint.event",
            vec![
                text_parameter("behavior.name", false),
                ports_parameter("behavior.inputs"),
            ],
        ),
        ("behavior.event_delete", "blueprint.event", vec![]),
        (
            "behavior.interface_create",
            "blueprint.definition",
            interface_parameters(true),
        ),
        (
            "behavior.interface_set",
            "blueprint.interface",
            interface_parameters(false),
        ),
        ("behavior.interface_delete", "blueprint.interface", vec![]),
        (
            "behavior.binding_create",
            "blueprint.definition",
            vec![
                text_parameter("behavior.name", true),
                text_parameter("behavior.kind", true),
            ],
        ),
        ("behavior.binding_remove", "blueprint.binding", vec![]),
        (
            "behavior.resource_bind",
            "blueprint.binding",
            vec![parameter(
                "behavior.resource",
                SemanticValueKind::Object,
                true,
                "Object {behavior.asset:typed AssetId Text,behavior.expected_kind:Text?,behavior.pinned_revision:typed AssetRevisionId Text?}; kinds binary/blueprint/ui/scene/prefab/animation/model/material/texture/cell.effect/gaussian-splat. Project verifies exact revision ownership and authorization.",
            )],
        ),
        (
            "behavior.local_bind",
            "blueprint.binding",
            vec![parameter(
                "behavior.target",
                SemanticValueKind::Reference,
                true,
                "Complete live owner-local SemanticRef validated by the registered host",
            )],
        ),
        ("behavior.handler_remove", "blueprint.handler", vec![]),
    ];
    let mut operations = crate::semantics::project_operation_schema().operations;
    operations.extend(specifications.into_iter().map(|(operation, kind, mut parameters)| {
        if matches!(operation, "behavior.function_create" | "behavior.task_create") { parameters.push(parameter("behavior.pure", SemanticValueKind::Bool, false, "Pure Function, forbidden for Task")); parameters.push(text_parameter("behavior.visibility", false)); }
        if operation == "behavior.binding_create" { parameters.iter_mut().find(|p| p.name.as_str() == "behavior.kind").unwrap().schema.allowed = [SemanticValue::Text("resource".into()), SemanticValue::Text("local_target".into())].into(); }
        cell_project::ProjectDomainOperation {
        target_kinds: [name(kind)].into(), action: SemanticActionDescriptor {
            operation: name(operation), label: operation.into(), description: Some(if operation == "behavior.host_node_create" { "UI getters optionally reuse behavior.binding (complete current local BindingRef) and behavior.source_node (complete same-graph GetBinding NodeRef; requires binding). A simultaneous behavior.target must identify exactly that binding target. Reuse adds only one query and edge; missing/foreign/private targets are rejected. Optional finite position_x/y must be supplied together. Original target-only and generic host node calls remain supported.".into() } else if operation == "behavior.event_handler_ensure" { "Exactly one of behavior.host_event Text or behavior.event complete declared Event Reference is required. Host-event targets are validated by actual host capabilities; custom event references forbid behavior.target. Ensures one handler atomically; existing matching handler retains identity.".into() } else if operation == "behavior.interface_create" || operation == "behavior.interface_set" { "Property example: kind=property, variable=<complete VariableRef>, mode=read_write; omit both ports to let the server assign stable value input/output. read_only has one output only. interface_set with an explicit mode completes an existing empty Property in one transaction; explicit ports are never silently rewritten. Query behavior.public_signature (full Project/OwnerAsset/Definition/Export/Port identity) or behavior.public_reason before import. Command/Event/Function shape rules are in behavior.kind description. Function outputs need a matching Return. Incomplete interfaces remain saveable, query reports NotReady.".into() } else { "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.".into() }), parameters,
            permission: Some(name("project.domain.edit")), risk: ActionRisk::Reversible, reversible: true,
        }
    }}));
    ProjectDomainSchema {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        domain: name("cell.blueprint"),
        operations,
    }
}

fn optional_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<Option<&'a str>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None => Ok(None),
        Some(SemanticValue::Text(value)) if !value.trim().is_empty() && value.len() <= 1024 => {
            Ok(Some(value))
        }
        _ => Err(failure(format!(
            "{key} must be nonempty text up to 1024 bytes"
        ))),
    }
}
fn required_text<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a str, ProjectCommandError> {
    optional_text(request, key)?.ok_or_else(|| failure(format!("{key} is required")))
}
fn argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<&'a SemanticValue, ProjectCommandError> {
    request
        .arguments
        .get(&name(key))
        .ok_or_else(|| failure(format!("{key} is required")))
}
pub fn parse_data_type(value: &str) -> Result<PinType, ProjectCommandError> {
    Ok(match value {
        "boolean" => PinType::Boolean,
        "integer" => PinType::Integer,
        "number" => PinType::Number,
        "string" => PinType::String,
        "text" => PinType::Text,
        "name" => PinType::Name,
        "color" => PinType::Color,
        "vector" => PinType::Vector,
        "object" => PinType::Object,
        "handle" => PinType::Handle,
        "resource" => PinType::Resource,
        "bytes" => PinType::Bytes,
        "any" => PinType::Any,
        _ => return Err(failure("invalid behavior data type")),
    })
}

pub fn data_type_name(ty: PinType) -> &'static str {
    match ty {
        PinType::Boolean => "boolean",
        PinType::Integer => "integer",
        PinType::Number => "number",
        PinType::String => "string",
        PinType::Text => "text",
        PinType::Name => "name",
        PinType::Color => "color",
        PinType::Vector => "vector",
        PinType::Object => "object",
        PinType::Handle => "handle",
        PinType::Resource => "resource",
        PinType::Bytes => "bytes",
        PinType::Any => "any",
        PinType::Flow => "flow",
        PinType::NamedType(_) => "named",
        PinType::ImportedType { .. } => "imported",
        PinType::LibraryType { .. } => "library",
        PinType::ImportedLibraryType { .. } => "imported_library",
    }
}
pub fn author_value_semantic(value: &AuthorValue) -> SemanticValue {
    let (kind, value) = match value {
        AuthorValue::Integer(v) => ("integer", SemanticValue::Integer(*v)),
        AuthorValue::Number(v) => ("number", SemanticValue::Number(*v)),
        AuthorValue::Boolean(v) => ("boolean", SemanticValue::Bool(*v)),
        AuthorValue::String(v) => ("string", SemanticValue::Text(v.clone())),
        AuthorValue::Text(v) => ("text", SemanticValue::Text(v.clone())),
        AuthorValue::Name(v) => ("name", SemanticValue::Text(v.clone())),
        AuthorValue::Color(v) => (
            "color",
            SemanticValue::List(
                v.iter()
                    .map(|v| SemanticValue::Number(f64::from(*v)))
                    .collect(),
            ),
        ),
        AuthorValue::Vector(v) => (
            "vector",
            SemanticValue::List(v.iter().copied().map(SemanticValue::Number).collect()),
        ),
        AuthorValue::Binding(v) => ("binding", SemanticValue::Text(v.to_string())),
        AuthorValue::None => ("none", SemanticValue::Null),
        AuthorValue::Array { ty, items } => (
            "array",
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(*ty),
                ),
                (
                    name("behavior.items"),
                    SemanticValue::List(items.iter().map(author_value_semantic).collect()),
                ),
            ])),
        ),
        AuthorValue::Struct { ty, fields } => (
            "struct",
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(*ty),
                ),
                (
                    name("behavior.fields"),
                    SemanticValue::List(
                        fields
                            .iter()
                            .map(|(id, value)| {
                                SemanticValue::Object(BTreeMap::from([
                                    (name("behavior.id"), SemanticValue::Text(id.to_string())),
                                    (name("behavior.value"), author_value_semantic(value)),
                                ]))
                            })
                            .collect(),
                    ),
                ),
            ])),
        ),
        AuthorValue::Enum { ty, variant } => (
            "enum",
            SemanticValue::Object(BTreeMap::from([
                (
                    name("behavior.type"),
                    crate::public_interface::pin_type_semantic(*ty),
                ),
                (
                    name("behavior.variant"),
                    SemanticValue::Text(variant.to_string()),
                ),
            ])),
        ),
    };
    SemanticValue::Object(
        [
            (name("behavior.kind"), SemanticValue::Text(kind.into())),
            (name("behavior.value"), value),
        ]
        .into(),
    )
}
pub fn parse_author_value(value: &SemanticValue) -> Result<AuthorValue, ProjectCommandError> {
    let mut budget = 0usize;
    parse_author_value_at(value, 0, &mut budget)
}
fn parse_author_value_at(
    value: &SemanticValue,
    depth: usize,
    budget: &mut usize,
) -> Result<AuthorValue, ProjectCommandError> {
    *budget = budget.saturating_add(1);
    if depth > 32 || *budget > 16384 {
        return Err(failure("author literal budget exceeded"));
    }
    let SemanticValue::Object(values) = value else {
        return Err(failure("author value must be an object"));
    };
    if values
        .keys()
        .any(|key| !["behavior.kind", "behavior.value"].contains(&key.as_str()))
    {
        return Err(failure("unknown author value field"));
    }
    let Some(SemanticValue::Text(kind)) = values.get(&name("behavior.kind")) else {
        return Err(failure("author value kind is required"));
    };
    let value = values
        .get(&name("behavior.value"))
        .unwrap_or(&SemanticValue::Null);
    if matches!(kind.as_str(), "array" | "struct" | "enum") {
        let SemanticValue::Object(body) = value else {
            return Err(failure("compound body must be typed object"));
        };
        let key = match kind.as_str() {
            "array" => "behavior.items",
            "struct" => "behavior.fields",
            _ => "behavior.variant",
        };
        if body.len() != 2
            || !body.contains_key(&name("behavior.type"))
            || !body.contains_key(&name(key))
        {
            return Err(failure("unknown or missing compound field"));
        }
        let ty = crate::public_interface::parse_pin_type_semantic(&body[&name("behavior.type")])?;
        if !matches!(
            ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        ) {
            return Err(failure("compound requires nominal type"));
        }
        return Ok(match kind.as_str() {
            "array" => {
                let SemanticValue::List(items) = &body[&name(key)] else {
                    return Err(failure("array items list required"));
                };
                if items.len() > 4096 {
                    return Err(failure("array item budget"));
                }
                AuthorValue::Array {
                    ty,
                    items: items
                        .iter()
                        .map(|v| parse_author_value_at(v, depth + 1, budget))
                        .collect::<Result<_, _>>()?,
                }
            }
            "struct" => {
                let SemanticValue::List(items) = &body[&name(key)] else {
                    return Err(failure("struct fields list required"));
                };
                if items.len() > 256 {
                    return Err(failure("struct field budget"));
                }
                let mut fields = BTreeMap::new();
                for item in items {
                    let SemanticValue::Object(field) = item else {
                        return Err(failure("field object required"));
                    };
                    if field.len() != 2 {
                        return Err(failure("field has unknown keys"));
                    }
                    let Some(SemanticValue::Text(id)) = field.get(&name("behavior.id")) else {
                        return Err(failure("typed FieldId required"));
                    };
                    let id = id
                        .parse::<FieldId>()
                        .map_err(|_| failure("invalid FieldId"))?;
                    let v = parse_author_value_at(
                        field
                            .get(&name("behavior.value"))
                            .ok_or_else(|| failure("field value required"))?,
                        depth + 1,
                        budget,
                    )?;
                    if fields.insert(id, v).is_some() {
                        return Err(failure("duplicate literal field"));
                    }
                }
                AuthorValue::Struct { ty, fields }
            }
            _ => {
                let SemanticValue::Text(id) = &body[&name(key)] else {
                    return Err(failure("typed VariantId required"));
                };
                AuthorValue::Enum {
                    ty,
                    variant: id.parse().map_err(|_| failure("invalid VariantId"))?,
                }
            }
        });
    }
    let array = |count: usize| -> Result<Vec<f64>, ProjectCommandError> {
        let SemanticValue::List(items) = value else {
            return Err(failure("color/vector must be a numeric list"));
        };
        if items.len() != count {
            return Err(failure("invalid color/vector length"));
        }
        items
            .iter()
            .map(|item| match item {
                SemanticValue::Number(v) if v.is_finite() => Ok(*v),
                _ => Err(failure("color/vector component is invalid")),
            })
            .collect()
    };
    Ok(match (kind.as_str(), value) {
        ("integer", SemanticValue::Integer(v)) => AuthorValue::Integer(*v),
        ("number", SemanticValue::Number(v)) if v.is_finite() => AuthorValue::Number(*v),
        ("boolean", SemanticValue::Bool(v)) => AuthorValue::Boolean(*v),
        ("string", SemanticValue::Text(v)) => AuthorValue::String(v.clone()),
        ("text", SemanticValue::Text(v)) => AuthorValue::Text(v.clone()),
        ("name", SemanticValue::Text(v)) => AuthorValue::Name(v.clone()),
        ("color", _) => {
            let a = array(4)?;
            let color = [a[0] as f32, a[1] as f32, a[2] as f32, a[3] as f32];
            if color.iter().any(|v| !v.is_finite()) {
                return Err(failure("color component exceeds finite f32 range"));
            }
            AuthorValue::Color(color)
        }
        ("vector", _) => {
            let a = array(3)?;
            AuthorValue::Vector([a[0], a[1], a[2]])
        }
        ("binding", SemanticValue::Text(v)) => {
            AuthorValue::Binding(v.parse().map_err(|_| failure("invalid typed BindingId"))?)
        }
        ("none", SemanticValue::Null) => AuthorValue::None,
        _ => return Err(failure("author value does not match its declared kind")),
    })
}
fn default_value(ty: PinType) -> AuthorValue {
    match ty {
        PinType::Boolean => AuthorValue::Boolean(false),
        PinType::Integer => AuthorValue::Integer(0),
        PinType::Number => AuthorValue::Number(0.),
        PinType::String => AuthorValue::String(String::new()),
        PinType::Text => AuthorValue::Text(String::new()),
        PinType::Name => AuthorValue::Name(String::new()),
        PinType::Color => AuthorValue::Color([0.; 4]),
        PinType::Vector => AuthorValue::Vector([0.; 3]),
        _ => AuthorValue::None,
    }
}
/// A type edit may carry an existing author literal only when its value is
/// represented exactly by the destination type. Project commands use this for
/// declaration defaults and instance overrides before touching any signatures.
pub(crate) fn convert_author_default(
    value: &AuthorValue,
    from: PinType,
    to: PinType,
) -> Result<AuthorValue, ProjectCommandError> {
    if from == to {
        return Ok(value.clone());
    }
    let converted = match (value, from, to) {
        (AuthorValue::Integer(value), PinType::Integer, PinType::Number) => {
            let number = *value as f64;
            (number as i128 == i128::from(*value)).then_some(AuthorValue::Number(number))
        }
        (AuthorValue::Number(value), PinType::Number, PinType::Integer)
            if value.is_finite()
                && value.fract() == 0.
                && *value >= i64::MIN as f64
                && *value < -(i64::MIN as f64) =>
        {
            Some(AuthorValue::Integer(*value as i64))
        }
        (
            AuthorValue::String(text) | AuthorValue::Text(text) | AuthorValue::Name(text),
            PinType::String | PinType::Text | PinType::Name,
            PinType::String | PinType::Text | PinType::Name,
        ) => Some(match to {
            PinType::String => AuthorValue::String(text.clone()),
            PinType::Text => AuthorValue::Text(text.clone()),
            PinType::Name => AuthorValue::Name(text.clone()),
            _ => unreachable!(),
        }),
        (
            AuthorValue::None,
            _,
            PinType::Any | PinType::Object | PinType::Handle | PinType::Resource,
        ) => Some(AuthorValue::None),
        _ => None,
    };
    converted.ok_or_else(|| failure("NeedsRebind: existing author value cannot be converted exactly to the requested type; declaration and overrides remain unchanged"))
}
fn ports(
    request: &SemanticActionRequest,
    key: &str,
    old: &[PortDeclaration],
) -> Result<Vec<PortDeclaration>, ProjectCommandError> {
    let Some(value) = request.arguments.get(&name(key)) else {
        return Ok(old.to_vec());
    };
    let SemanticValue::List(values) = value else {
        return Err(failure("ports must be a list"));
    };
    if values.len() > 256 {
        return Err(failure("port count exceeds 256"));
    }
    values
        .iter()
        .map(|value| {
            let SemanticValue::Object(fields) = value else {
                return Err(failure("port must be an object"));
            };
            if fields.keys().any(|key| {
                !["behavior.name", "behavior.type", "behavior.port"].contains(&key.as_str())
            }) {
                return Err(failure("unknown port field"));
            }
            let Some(SemanticValue::Text(port_name)) = fields.get(&name("behavior.name")) else {
                return Err(failure("port name required"));
            };
            if port_name.trim().is_empty() || port_name.len() > 1024 {
                return Err(failure("invalid port name"));
            }
            let ty = fields
                .get(&name("behavior.type"))
                .ok_or_else(|| failure("port type required"))?;
            let retained = if let Some(value) = fields.get(&name("behavior.port")) {
                let SemanticValue::Reference(reference) = value else {
                    return Err(failure("complete port Ref required"));
                };
                let SemanticIdentity::DocumentPath { document, path } = &request.target.identity
                else {
                    return Err(failure("port owner path required"));
                };
                let id = old
                    .iter()
                    .find(|port| {
                        **reference
                            == SemanticRef::document_path(
                                name("blueprint.interface_port"),
                                *document,
                                SemanticPath::new(format!("{}/ports/{}", path.as_str(), port.id))
                                    .unwrap(),
                            )
                    })
                    .map(|port| port.id)
                    .ok_or_else(|| failure("foreign/stale port"))?;
                Some(id)
            } else {
                None
            };
            Ok(PortDeclaration {
                id: retained.unwrap_or_else(|| {
                    old.iter()
                        .find(|port| port.name == *port_name)
                        .map(|port| port.id)
                        .unwrap_or_else(|| SystemIdGenerator.generate())
                }),
                name: port_name.clone(),
                data_type: crate::public_interface::parse_pin_type_semantic(ty)?,
            })
        })
        .collect()
}
fn member_id<T: std::str::FromStr + Copy + std::fmt::Display>(
    reference: &SemanticRef,
    document: CellId,
    definition: DefinitionId,
    group: &str,
) -> Result<T, ProjectCommandError> {
    let SemanticIdentity::DocumentPath {
        document: owner,
        path,
    } = &reference.identity
    else {
        return Err(failure("member must use a complete document path"));
    };
    let prefix = format!("behavior/{definition}/{group}/");
    let id = path
        .as_str()
        .strip_prefix(&prefix)
        .ok_or_else(|| failure("member belongs to another definition"))?
        .parse::<T>()
        .map_err(|_| failure("invalid typed declaration identity"))?;
    if *owner != document || member_ref(document, definition, group, id) != *reference {
        return Err(failure("member belongs to another owner or kind"));
    }
    Ok(id)
}
fn reference_argument<'a>(
    request: &'a SemanticActionRequest,
    key: &str,
) -> Result<Option<&'a SemanticRef>, ProjectCommandError> {
    match request.arguments.get(&name(key)) {
        None | Some(SemanticValue::Null) => Ok(None),
        Some(SemanticValue::Reference(reference)) => Ok(Some(reference)),
        _ => Err(failure("complete reference required")),
    }
}
pub fn deterministic_initial_behavior<R, L>(document: CellId) -> EmbeddedBehavior<R, L> {
    let ids = NamespacedIdGenerator::new(document);
    let id = ids.derive("behavior/definition");
    let graph = ids.derive("behavior/main");
    let mut definition = BlueprintDefinition::new(id);
    definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "main".into(),
        data: GraphData::default(),
    });
    definition.main_event_graph = Some(definition.graphs[0].id);
    EmbeddedBehavior {
        definition,
        slot: BehaviorSlot::default(),
    }
}
pub fn fresh_author_behavior<R, L>() -> EmbeddedBehavior<R, L> {
    let mut definition = BlueprintDefinition::new(SystemIdGenerator.generate());
    definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: SystemIdGenerator.generate(),
        name: "main".into(),
        data: GraphData::default(),
    });
    definition.main_event_graph = Some(definition.graphs[0].id);
    EmbeddedBehavior {
        definition,
        slot: BehaviorSlot::default(),
    }
}
pub fn apply_behavior_request<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    current_revision: u64,
    current: Option<&EmbeddedBehavior<R, L>>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<BehaviorApplyResult<R, L>, ProjectCommandError> {
    apply_behavior_request_with_sources(
        document,
        current_revision,
        current,
        request,
        host,
        &Default::default(),
    )
}
pub fn apply_behavior_request_with_sources<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    current_revision: u64,
    current: Option<&EmbeddedBehavior<R, L>>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<BehaviorApplyResult<R, L>, ProjectCommandError> {
    let normalized_request;
    let request = if request.operation.as_str() == "blueprint.fragment_paste" {
        let mut normalized = request.clone();
        if let Some(SemanticValue::Text(payload)) = normalized
            .arguments
            .get_mut(&"blueprint.payload".parse().unwrap())
        {
            *payload = crate::fragment::package_context_payload(payload, descriptors.project())?;
        }
        normalized_request = normalized;
        &normalized_request
    } else {
        request
    };
    crate::function_library::validate_request_source(request, descriptors)?;
    cell_project::validate_domain_request(behavior_operation_schema_ref(), request)?;
    if request.dry_run {
        return Err(failure(
            "behavior dry-run must use the Project prepare boundary",
        ));
    }
    if request.expected_revision != Some(current_revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "owner author revision changed",
        ));
    }
    let next_revision = current_revision.checked_add(1).ok_or_else(|| {
        ProjectCommandError::new(
            ProjectErrorCode::RevisionOverflow,
            "owner revision exhausted",
        )
    })?;
    let before = shared_behavior_snapshot(document, current_revision, current, host)?;
    let target = before
        .nodes
        .iter()
        .find(|node| node.reference == request.target)
        .ok_or_else(|| failure("behavior target is stale or belongs to another owner"))?;
    if !target
        .affordances
        .iter()
        .any(|action| action.operation == request.operation)
    {
        return Err(failure("behavior operation is unavailable for this target"));
    }
    let mut candidate = current.cloned();
    match request.operation.as_str() {
        "behavior.ensure" => {
            if candidate.is_none() {
                candidate = Some(fresh_author_behavior());
            }
        }
        "behavior.remove" => candidate = None,
        "blueprint.library_call_rebind" => {
            let behavior = candidate
                .as_mut()
                .ok_or_else(|| failure("behavior does not exist"))?;
            crate::function_library::rebind_from_request(
                &mut behavior.definition,
                request,
                descriptors,
            )?;
        }
        "behavior.event_handler_ensure" => {
            if candidate.is_none() {
                candidate = Some(fresh_author_behavior());
            }
            ensure_event_handler(document, candidate.as_mut().unwrap(), request, host)?;
        }
        "behavior.event_handler_bind" => {
            bind_event_handler(
                document,
                candidate
                    .as_mut()
                    .ok_or_else(|| failure("behavior does not exist"))?,
                request,
                host,
            )?;
        }
        _ => {
            let behavior = candidate
                .as_mut()
                .ok_or_else(|| failure("behavior does not exist"))?;
            apply_content_request(document, behavior, request, host)?;
        }
    }
    let after = shared_behavior_snapshot(document, next_revision, candidate.as_ref(), host)?;
    Ok(BehaviorApplyResult {
        behavior: candidate,
        diff: diff_complete_snapshots(&before, &after)
            .map_err(|error| failure(error.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before)
            .map_err(|error| failure(error.to_string()))?,
    })
}
fn bind_event_handler<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let host_event = required_text(request, "behavior.host_event")?;
    let original = if let Some(reference) = reference_argument(request, "behavior.handler")? {
        if reference_argument(request, "behavior.event")?.is_some()
            || reference_argument(request, "behavior.entry")?.is_some()
        {
            return Err(failure(
                "choose one existing handler or one retained event/entry pair",
            ));
        }
        let id = member_id(reference, document, behavior.definition.id, "handlers")?;
        let original = behavior
            .definition
            .handlers
            .iter()
            .find(|h| h.id == id)
            .cloned()
            .ok_or_else(|| failure("handler is stale"))?;
        if original.host_event != host_event {
            return Err(failure("host event contracts differ"));
        }
        original
    } else {
        let event_ref = reference_argument(request, "behavior.event")?
            .ok_or_else(|| failure("complete retained event reference required"))?;
        let entry_ref = reference_argument(request, "behavior.entry")?
            .ok_or_else(|| failure("complete retained entry reference required"))?;
        let event_id = member_id(event_ref, document, behavior.definition.id, "events")?;
        let event = behavior
            .definition
            .events
            .iter()
            .find(|e| e.id == event_id)
            .ok_or_else(|| failure("event is stale"))?;
        let Some((owner, GraphTarget::Definition { definition, graph }, entry)) =
            crate::parse_node_target(entry_ref)
        else {
            return Err(failure("complete entry identity required"));
        };
        if owner != document
            || definition != behavior.definition.id
            || behavior.definition.main_event_graph != Some(graph)
            || event.entry != Some(entry)
            || event.host_event.as_deref() != Some(host_event)
        {
            return Err(failure(
                "retained event/entry/host provenance does not match",
            ));
        }
        EventHandlerDeclaration {
            id: SystemIdGenerator.generate(),
            event: event_id,
            graph,
            entry,
            target: None,
            host_event: host_event.into(),
        }
    };
    if host_event == "behavior.custom" {
        return Err(failure("custom events use their declared handler contract"));
    }
    let local = reference_argument(request, "behavior.target")?
        .map(|r| host.local_from_reference(r))
        .transpose()?;
    let specs = host.event_schema(host_event, local.as_ref())?;
    let event = behavior
        .definition
        .events
        .iter()
        .find(|event| event.id == original.event)
        .ok_or_else(|| failure("event is missing"))?;
    if event.parameters.len() != specs.len()
        || event
            .parameters
            .iter()
            .zip(&specs)
            .any(|(port, spec)| port.name != spec.name || port.data_type != spec.data_type)
    {
        return Err(failure("event payload contract does not match the target"));
    }
    let abstract_binding = local
        .as_ref()
        .and_then(|local| host.abstract_binding_for_local(local));
    let duplicate = behavior.definition.handlers.iter().any(|handler| {
        if handler.host_event != host_event {
            return false;
        }
        if let Some(binding) = abstract_binding {
            return handler.target == Some(binding);
        }
        handler
            .target
            .and_then(|binding| behavior.slot.targets.get(&binding))
            .map(|target| serde_json::to_string(target).ok())
            == local
                .as_ref()
                .map(|target| serde_json::to_string(target).ok())
    });
    if duplicate {
        return Err(failure(
            "target already has a handler; unbind it explicitly first",
        ));
    }
    let target = if let Some(binding) = abstract_binding {
        Some(binding)
    } else if let Some(local) = local {
        let binding = SystemIdGenerator.generate();
        behavior.definition.bindings.push(BindingDeclaration {
            id: binding,
            name: format!("{} target", event.name),
            kind: BindingKind::LocalTarget,
        });
        behavior.slot.targets.insert(binding, local);
        Some(binding)
    } else {
        None
    };
    behavior.definition.handlers.push(EventHandlerDeclaration {
        id: SystemIdGenerator.generate(),
        target,
        ..original
    });
    Ok(())
}
fn ensure_event_handler<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let source = optional_text(request, "behavior.host_event")?;
    let custom = reference_argument(request, "behavior.event")?;
    if source.is_some() == custom.is_some() {
        return Err(failure(
            "exactly one host_event or declared event reference is required",
        ));
    }
    let target = reference_argument(request, "behavior.target")?
        .map(|reference| host.local_from_reference(reference))
        .transpose()?;
    if let Some(local) = &target {
        host.validate_local(local)?;
    }
    if custom.is_some() && target.is_some() {
        return Err(failure("custom events do not use arbitrary host targets"));
    }
    let (event_id, event_name, host_event, specs) = if let Some(custom) = custom {
        let id = member_id(custom, document, behavior.definition.id, "events")?;
        let event = behavior
            .definition
            .events
            .iter()
            .find(|event| event.id == id)
            .ok_or_else(|| failure("custom event does not exist"))?;
        (
            id,
            event.name.clone(),
            "behavior.custom".to_owned(),
            event
                .parameters
                .iter()
                .map(|port| EventParameterSpec {
                    name: port.name.clone(),
                    data_type: port.data_type,
                })
                .collect(),
        )
    } else {
        let source = source.unwrap();
        if source == "behavior.custom" {
            return Err(failure("custom event requires a typed event reference"));
        }
        let specs = host.event_schema(source, target.as_ref())?;
        (
            SystemIdGenerator.generate(),
            optional_text(request, "behavior.name")?
                .unwrap_or(source)
                .to_owned(),
            source.to_owned(),
            specs,
        )
    };
    let abstract_binding = target
        .as_ref()
        .and_then(|target| host.abstract_binding_for_local(target));
    if let Some(existing) = behavior.definition.handlers.iter().find(|handler| {
        handler.host_event == host_event
            && (custom.is_some() && handler.event == event_id
                || abstract_binding.is_some() && handler.target == abstract_binding
                || custom.is_none()
                    && abstract_binding.is_none()
                    && handler
                        .target
                        .and_then(|id| behavior.slot.targets.get(&id))
                        .map(|local| serde_json::to_string(local).ok())
                        == target
                            .as_ref()
                            .map(|local| serde_json::to_string(local).ok()))
    }) {
        if let Some(label) = optional_text(request, "behavior.name")? {
            let id = existing.event;
            let graph = existing.graph;
            behavior
                .definition
                .events
                .iter_mut()
                .find(|event| event.id == id)
                .unwrap()
                .name = label.into();
            if behavior.definition.main_event_graph != Some(graph) {
                behavior
                    .definition
                    .graphs
                    .iter_mut()
                    .find(|value| value.id == graph)
                    .unwrap()
                    .name = label.into();
            }
        }
        return Ok(());
    }
    let ids = NamespacedIdGenerator::new(*behavior.definition.id.as_raw());
    let handler_id: HandlerId = SystemIdGenerator.generate();
    let graph: GraphId = behavior
        .definition
        .main_event_graph
        .unwrap_or_else(|| SystemIdGenerator.generate());
    if behavior.definition.main_event_graph.is_none() {
        behavior.definition.graphs.push(GraphDefinition {
            id: graph,
            name: "主事件图".into(),
            locals: Vec::new(),
            data: GraphData::default(),
        });
        behavior.definition.main_event_graph = Some(graph);
    }
    let entry: NodeId = SystemIdGenerator.generate();
    if !behavior
        .definition
        .events
        .iter()
        .any(|event| event.id == event_id)
    {
        behavior.definition.events.push(EventDeclaration {
            host_event: behavior
                .definition
                .main_event_graph
                .and_then(|_| (host_event != "behavior.custom").then(|| host_event.clone())),
            entry: behavior.definition.main_event_graph.map(|_| entry),
            id: event_id,
            name: event_name.clone(),
            parameters: specs
                .into_iter()
                .map(|spec| PortDeclaration {
                    id: ids.derive(format!("event-port/{event_id}/{}", spec.name)),
                    name: spec.name,
                    data_type: spec.data_type,
                })
                .collect(),
        });
    }
    let binding = if let Some(binding) = abstract_binding {
        Some(binding)
    } else if let Some(target) = target {
        let id = SystemIdGenerator.generate();
        behavior.definition.bindings.push(BindingDeclaration {
            id,
            name: format!("{event_name} target"),
            kind: BindingKind::LocalTarget,
        });
        behavior.slot.targets.insert(id, target);
        Some(id)
    } else {
        None
    };
    let mut node = NodeData::new(entry, NodeTemplate::BeginPlay);
    node.title = event_name.clone();
    if let Some(main) = behavior.definition.main_event_graph {
        let data = &mut behavior
            .definition
            .graphs
            .iter_mut()
            .find(|value| value.id == main)
            .ok_or_else(|| failure("main event graph is missing"))?
            .data;
        // Keep independently created entries apart without moving authored nodes.
        let position = [
            0.,
            data.presentation
                .nodes
                .values()
                .map(|p| p.position[1] + p.size[1] + 80.)
                .fold(0_f32, f32::max),
        ];
        data.push_node(node, position);
    }
    behavior.definition.handlers.push(EventHandlerDeclaration {
        id: handler_id,
        event: event_id,
        graph,
        entry,
        target: binding,
        host_event,
    });
    if behavior
        .definition
        .events
        .iter()
        .any(|event| event.id == event_id && !event.parameters.is_empty())
    {
        crate::author_signature::configure_node(
            &mut behavior.definition,
            graph,
            entry,
            NodeProperty::None,
            &host.host_operation_specs(),
        )?;
    }
    Ok(())
}

/// Build ordinary author nodes. The two preserved values are read from the runtime
/// Entity immediately before Set, rather than copied from the saved author transform.
fn add_partial_transform<R, L>(
    behavior: &mut EmbeddedBehavior<R, L>,
    graph: GraphId,
    local: L,
    component: &str,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    use blueprint::HostOperation;
    let query = specs
        .iter()
        .find(|s| s.operation == HostOperation::SceneGetTransform)
        .ok_or_else(|| failure("scene.get_transform is unavailable for this owner"))?;
    let set = specs
        .iter()
        .find(|s| s.operation == HostOperation::SceneSetTransform)
        .ok_or_else(|| failure("scene.set_transform is unavailable for this owner"))?;
    let data = &mut behavior
        .definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .ok_or_else(|| failure("graph missing"))?
        .data;
    let y = data
        .presentation
        .nodes
        .values()
        .map(|n| n.position[1] + n.size[1] + 60.)
        .fold(0_f32, f32::max);
    let binding = SystemIdGenerator.generate();
    let target_id = SystemIdGenerator.generate();
    let query_id = SystemIdGenerator.generate();
    let value_id = SystemIdGenerator.generate();
    let set_id = SystemIdGenerator.generate();
    let mut target = NodeData::new(target_id, NodeTemplate::GetBinding);
    target.title = "获取实体".into();
    let mut value = NodeData::new(value_id, NodeTemplate::Vector);
    value.title = match component {
        "translation" => "新位置",
        "rotation_euler_degrees" => "新旋转（度）",
        _ => "新缩放",
    }
    .into();
    value.property = NodeProperty::Vector(if component == "scale" {
        [1.; 3]
    } else {
        [0.; 3]
    });
    data.push_node(target, [0., y]);
    data.push_node(NodeData::new(query_id, NodeTemplate::HostQuery), [280., y]);
    data.push_node(value, [280., y + 260.]);
    data.push_node(NodeData::new(set_id, NodeTemplate::HostCommand), [620., y]);
    behavior.definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "修改变换目标".into(),
        kind: BindingKind::LocalTarget,
    });
    behavior.slot.targets.insert(binding, local);
    for (id, property) in [
        (target_id, NodeProperty::Binding(Some(binding))),
        (
            query_id,
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(query.operation),
                version: query.version,
            }),
        ),
        (
            set_id,
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(set.operation),
                version: set.version,
            }),
        ),
    ] {
        crate::author_signature::configure_node(
            &mut behavior.definition,
            graph,
            id,
            property,
            specs,
        )?;
    }
    let data = &mut behavior
        .definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let pin = |id, name: &str, direction| -> Result<BlueprintPinId, ProjectCommandError> {
        let node = data
            .nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| failure("preset node missing"))?;
        (0..node.pin_count())
            .find(|&i| {
                node.pin(i)
                    .is_some_and(|p| p.id == name && p.direction == direction)
            })
            .map(|i| node.pins[i])
            .ok_or_else(|| failure("preset signature is unavailable"))
    };
    let mut connections = Vec::new();
    for (from_node, from_name, to_node, to_name) in [
        (target_id, "out", query_id, "target"),
        (target_id, "out", set_id, "target"),
        (value_id, "value", set_id, component),
    ]
    .into_iter()
    .chain(
        ["translation", "rotation_euler_degrees", "scale"]
            .into_iter()
            .filter(|name| *name != component)
            .map(|name| (query_id, name, set_id, name)),
    ) {
        connections.push(ConnectionData {
            from_node,
            from_pin: pin(from_node, from_name, PinDirection::Output)?,
            to_node,
            to_pin: pin(to_node, to_name, PinDirection::Input)?,
        });
    }
    data.connections.extend(connections);
    Ok(())
}

/// One formal candidate creates the reference, runtime query and connecting edge.
fn add_widget_getter<R, L>(
    behavior: &mut EmbeddedBehavior<R, L>,
    graph: GraphId,
    local: L,
    reuse: Option<(BindingId, NodeId)>,
    position: Option<[f32; 2]>,
    spec: &blueprint::HostOperationSpec,
    specs: &[blueprint::HostOperationSpec],
) -> Result<(), ProjectCommandError> {
    let data = &mut behavior
        .definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .ok_or_else(|| failure("graph missing"))?
        .data;
    let y = data
        .presentation
        .nodes
        .values()
        .map(|n| n.position[1] + n.size[1] + 60.)
        .fold(0_f32, f32::max);
    let (binding, target) =
        reuse.unwrap_or_else(|| (SystemIdGenerator.generate(), SystemIdGenerator.generate()));
    let query = SystemIdGenerator.generate();
    let mut getter = NodeData::new(query, NodeTemplate::HostQuery);
    getter.title = match spec.operation {
        blueprint::HostOperation::UiGetText => "获取文本",
        blueprint::HostOperation::UiPlotGetViewport => "获取绘图视图",
        _ => "获取值",
    }
    .into();
    data.push_node(getter, position.unwrap_or([280., y]));
    if reuse.is_none() {
        let mut reference = NodeData::new(target, NodeTemplate::GetBinding);
        reference.title = "获取控件".into();
        // Preserve the original target-only call's node ordering.
        data.presentation.nodes.insert(
            reference.id,
            NodePresentation::for_node(&reference, [0., y]),
        );
        data.nodes.insert(data.nodes.len() - 1, reference);
        behavior.definition.bindings.push(BindingDeclaration {
            id: binding,
            name: "宿主控件".into(),
            kind: BindingKind::LocalTarget,
        });
        behavior.slot.targets.insert(binding, local);
        crate::author_signature::configure_node(
            &mut behavior.definition,
            graph,
            target,
            NodeProperty::Binding(Some(binding)),
            specs,
        )?;
    }
    crate::author_signature::configure_node(
        &mut behavior.definition,
        graph,
        query,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(spec.operation),
            version: spec.version,
        }),
        specs,
    )?;
    let data = &mut behavior
        .definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let pin = |id, name: &str| -> Result<BlueprintPinId, ProjectCommandError> {
        let node = data.nodes.iter().find(|n| n.id == id).unwrap();
        (0..node.pin_count())
            .find(|&i| node.pin(i).is_some_and(|p| p.id == name))
            .map(|i| node.pins[i])
            .ok_or_else(|| failure("widget getter signature missing"))
    };
    let connection = ConnectionData {
        from_node: target,
        from_pin: pin(target, "out")?,
        to_node: query,
        to_pin: pin(query, "target")?,
    };
    data.connections.push(connection);
    Ok(())
}

fn optional_node_position(
    request: &SemanticActionRequest,
) -> Result<Option<[f32; 2]>, ProjectCommandError> {
    let x = request.arguments.get(&name("blueprint.position_x"));
    let y = request.arguments.get(&name("blueprint.position_y"));
    match (x, y) {
        (None, None) => Ok(None),
        (Some(SemanticValue::Number(x)), Some(SemanticValue::Number(y)))
            if x.is_finite() && y.is_finite() && x.abs() <= 1_000_000. && y.abs() <= 1_000_000. =>
        {
            Ok(Some([*x as f32, *y as f32]))
        }
        _ => Err(failure(
            "node position requires finite bounded numeric X and Y together",
        )),
    }
}

fn parse_visibility(
    request: &SemanticActionRequest,
) -> Result<Option<InterfaceVisibility>, ProjectCommandError> {
    optional_text(request, "behavior.visibility")?
        .map(|value| match value {
            "public" => Ok(InterfaceVisibility::Public),
            "private" => Ok(InterfaceVisibility::Private),
            "protected" => Err(failure("Protected requires a declared inheritance model")),
            _ => Err(failure("visibility must be public or private")),
        })
        .transpose()
}

fn apply_content_request<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let definition_id = behavior.definition.id;
    match request.operation.as_str() {
        "behavior.function_extract" => {
            let Some((owner, GraphTarget::Definition { definition, graph })) =
                parse_graph_target(&request.target)
            else {
                return Err(failure("complete extraction graph required"));
            };
            if owner != document || definition != definition_id {
                return Err(failure("foreign extraction graph"));
            }
            let SemanticValue::List(values) = argument(request, "behavior.nodes")? else {
                return Err(failure("node selection required"));
            };
            if values.is_empty() || values.len() > 4096 {
                return Err(failure("extraction selection exceeds budget"));
            }
            let mut nodes = Vec::with_capacity(values.len());
            for value in values {
                let SemanticValue::Reference(reference) = value else {
                    return Err(failure("complete node reference required"));
                };
                let Some((node_owner, target, node)) = crate::parse_node_target(reference) else {
                    return Err(failure("invalid extraction node"));
                };
                if node_owner != document
                    || target != (GraphTarget::Definition { definition, graph })
                {
                    return Err(failure("foreign extraction node"));
                }
                nodes.push(node);
            }
            let boolean = |key| match argument(request, key)? {
                SemanticValue::Bool(v) => Ok(*v),
                _ => Err(failure("boolean extraction option required")),
            };
            let request = crate::extraction::ExtractionRequest {
                graph,
                nodes,
                name: required_text(request, "behavior.name")?.into(),
                kind: if boolean("behavior.task")? {
                    InterfaceKind::Task
                } else {
                    InterfaceKind::Function
                },
                pure: boolean("behavior.pure")?,
            };
            let plan = crate::extraction::extract_function(
                &behavior.definition,
                &request,
                &host.host_operation_specs(),
            )
            .map_err(|e| failure(e.to_string()))?;
            behavior.definition = plan
                .into_candidate(&behavior.definition)
                .map_err(|e| failure(e.to_string()))?;
        }
        "behavior.host_node_create" => {
            let Some((owner, GraphTarget::Definition { definition, graph })) =
                parse_graph_target(&request.target)
            else {
                return Err(failure("complete graph reference required"));
            };
            if owner != document || definition != definition_id {
                return Err(failure("foreign graph"));
            }
            let operation = required_text(request, "behavior.operation")?;
            let specs = host.host_operation_specs();
            let spec = specs
                .iter()
                .find(|spec| spec.operation.identifier() == operation)
                .ok_or_else(|| failure("host operation is unavailable for this owner"))?;
            let position = optional_node_position(request)?;
            let binding_ref = reference_argument(request, "behavior.binding")?;
            let source_ref = reference_argument(request, "behavior.source_node")?;
            if source_ref.is_some() && binding_ref.is_none() {
                return Err(failure("behavior.source_node requires behavior.binding"));
            }
            if let Some(binding_ref) = binding_ref {
                if !matches!(
                    spec.operation,
                    blueprint::HostOperation::UiGetValue
                        | blueprint::HostOperation::UiGetText
                        | blueprint::HostOperation::UiPlotGetViewport
                ) || request
                    .arguments
                    .contains_key(&name("behavior.transform_component"))
                {
                    return Err(failure(
                        "existing binding reuse requires a UI widget getter",
                    ));
                }
                let binding =
                    member_id::<BindingId>(binding_ref, document, definition_id, "bindings")?;
                if !behavior.definition.bindings.iter().any(|declaration| {
                    declaration.id == binding && declaration.kind == BindingKind::LocalTarget
                }) {
                    return Err(failure("widget getter requires an existing local binding"));
                }
                let local = behavior.slot.targets.get(&binding).ok_or_else(|| {
                    failure("widget binding needs rebinding before adding a getter")
                })?;
                host.validate_local(local)?;
                if host.local_object_kind(local)? != ObjectKind::UiWidget {
                    return Err(failure("widget getter requires an owner-local Widget"));
                }
                if let Some(target) = reference_argument(request, "behavior.target")?
                    && !host.local_matches_reference(local, target)?
                {
                    return Err(failure(
                        "explicit Widget target differs from the reused binding",
                    ));
                }
                host.validate_local_query(local, spec.operation)?;
                let data = behavior
                    .definition
                    .graph(graph)
                    .ok_or_else(|| failure("graph missing"))?;
                let source = if let Some(reference) = source_ref {
                    let (owner, source_graph, node) = crate::parse_node_target(reference)
                        .ok_or_else(|| failure("complete GetBinding node reference required"))?;
                    if owner != document
                        || source_graph
                            != (GraphTarget::Definition {
                                definition: definition_id,
                                graph,
                            })
                    {
                        return Err(failure("foreign getter source graph or owner"));
                    }
                    data.nodes.iter().find(|value| value.id == node)
                } else {
                    data.nodes.iter().find(|value| {
                        value.template == NodeTemplate::GetBinding
                            && value.property == NodeProperty::Binding(Some(binding))
                    })
                }
                .ok_or_else(|| failure("matching GetBinding source node is missing"))?;
                if source.template != NodeTemplate::GetBinding
                    || source.property != NodeProperty::Binding(Some(binding))
                {
                    return Err(failure(
                        "getter source is not a GetBinding for this binding",
                    ));
                }
                let source_id = source.id;
                let local = local.clone();
                add_widget_getter(
                    behavior,
                    graph,
                    local,
                    Some((binding, source_id)),
                    position,
                    spec,
                    &specs,
                )?;
                return Ok(());
            }
            if request
                .arguments
                .contains_key(&name("behavior.transform_component"))
            {
                if spec.operation != blueprint::HostOperation::SceneSetTransform {
                    return Err(failure("transform component requires scene.set_transform"));
                }
                let component = required_text(request, "behavior.transform_component")?;
                if !matches!(
                    component,
                    "translation" | "rotation_euler_degrees" | "scale"
                ) {
                    return Err(failure("unknown transform component"));
                }
                let target = reference_argument(request, "behavior.target")?.ok_or_else(|| {
                    failure("select an owner-local Entity before adding a partial transform")
                })?;
                let local = host.local_from_reference(target)?;
                host.validate_local(&local)?;
                if host.local_object_kind(&local)? != ObjectKind::Entity {
                    return Err(failure("partial transform requires an Entity target"));
                }
                if position.is_some() {
                    return Err(failure(
                        "partial transform does not accept getter positioning",
                    ));
                }
                add_partial_transform(behavior, graph, local, component, &specs)?;
                return Ok(());
            }
            if let Some(target) = reference_argument(request, "behavior.target")? {
                if !matches!(
                    spec.operation,
                    blueprint::HostOperation::UiGetValue
                        | blueprint::HostOperation::UiGetText
                        | blueprint::HostOperation::UiPlotGetViewport
                ) {
                    return Err(failure(
                        "target requires a widget getter or an explicit transform component",
                    ));
                }
                let local = host.local_from_reference(target)?;
                host.validate_local(&local)?;
                if host.local_object_kind(&local)? != ObjectKind::UiWidget {
                    return Err(failure("widget getter requires an owner-local Widget"));
                }
                host.validate_local_query(&local, spec.operation)?;
                add_widget_getter(behavior, graph, local, None, position, spec, &specs)?;
                return Ok(());
            }
            let template = match spec.kind {
                blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
                blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
                blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
            };
            let id = SystemIdGenerator.generate();
            let data = &mut behavior
                .definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .ok_or_else(|| failure("graph missing"))?
                .data;
            let y = data
                .presentation
                .nodes
                .values()
                .map(|n| n.position[1] + n.size[1] + 60.)
                .fold(0_f32, f32::max);
            data.push_node(NodeData::new(id, template), position.unwrap_or([240., y]));
            crate::author_signature::configure_node(
                &mut behavior.definition,
                graph,
                id,
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(spec.operation),
                    version: spec.version,
                }),
                &specs,
            )?;
        }

        "behavior.local_reference_create" => {
            let Some((owner, GraphTarget::Definition { definition, graph })) =
                parse_graph_target(&request.target)
            else {
                return Err(failure("complete embedded graph target required"));
            };
            if owner != document || definition != definition_id {
                return Err(failure("foreign local-reference graph"));
            }
            let target = reference_argument(request, "behavior.target")?
                .ok_or_else(|| failure("complete local target required"))?;
            let local = host.local_from_reference(target)?;
            host.validate_local(&local)?;
            let position = |key: &str| -> Result<f32, ProjectCommandError> {
                let value = match argument(request, key)? {
                    SemanticValue::Number(v) => *v,
                    SemanticValue::Integer(v) => *v as f64,
                    _ => return Err(failure("numeric position required")),
                };
                if !value.is_finite() || value.abs() > 10_000_000. {
                    return Err(failure("position out of bounds"));
                }
                Ok(value as f32)
            };
            let label = required_text(request, "behavior.name")?.to_owned();
            let binding = SystemIdGenerator.generate();
            let node = SystemIdGenerator.generate();
            let node_position = [
                position("blueprint.position_x")?,
                position("blueprint.position_y")?,
            ];
            let mut data = NodeData::new(node, NodeTemplate::GetBinding);
            data.title = label.clone();
            behavior.definition.bindings.push(BindingDeclaration {
                id: binding,
                name: label,
                kind: BindingKind::LocalTarget,
            });
            behavior.slot.targets.insert(binding, local);
            behavior
                .definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .ok_or_else(|| failure("graph missing"))?
                .data
                .push_node(data, node_position);
            crate::author_signature::configure_node(
                &mut behavior.definition,
                graph,
                node,
                NodeProperty::Binding(Some(binding)),
                &host.host_operation_specs(),
            )?;
        }
        "behavior.function_create" | "behavior.task_create" => {
            if request.target != definition_ref(document, definition_id) {
                return Err(failure("foreign definition"));
            }
            let export = SystemIdGenerator.generate();
            let graph = SystemIdGenerator.generate();
            let name = required_text(request, "behavior.name")?.to_owned();
            let kind = if request.operation.as_str() == "behavior.task_create" {
                InterfaceKind::Task
            } else {
                InterfaceKind::Function
            };
            let inputs = ports(request, "behavior.inputs", &[])?;
            let outputs = ports(request, "behavior.outputs", &[])?;
            behavior.definition.interfaces.push(InterfaceDeclaration {
                id: export,
                name: name.clone(),
                kind,
                purity: if request
                    .arguments
                    .get(&SemanticName::new("behavior.pure").unwrap())
                    == Some(&SemanticValue::Bool(true))
                {
                    FunctionPurity::Pure
                } else {
                    FunctionPurity::Impure
                },
                visibility: parse_visibility(request)?.unwrap_or_default(),
                inputs,
                outputs,
                graph: Some(graph),
                variable: None,
                event: None,
            });
            if kind == InterfaceKind::Function {
                behavior.definition.graphs.push(GraphDefinition {
                    locals: vec![],
                    id: graph,
                    name,
                    data: GraphData::default(),
                });
                crate::function_layout::initialize_function(&mut behavior.definition, export)?;
            } else {
                let entry = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::BeginPlay);
                let ret = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Return);
                let entry_id = entry.id;
                let ret_id = ret.id;
                behavior.definition.graphs.push(GraphDefinition {
                    locals: Vec::new(),
                    id: graph,
                    name,
                    data: GraphData {
                        presentation: GraphPresentation {
                            nodes: [
                                (entry_id, NodePresentation::for_node(&entry, [0., 0.])),
                                (ret_id, NodePresentation::for_node(&ret, [400., 0.])),
                            ]
                            .into(),
                            ..Default::default()
                        },
                        nodes: vec![entry, ret],
                        connections: vec![],
                    },
                });
                crate::author_signature::configure_node(
                    &mut behavior.definition,
                    graph,
                    ret_id,
                    NodeProperty::Export(Some(export)),
                    &host.host_operation_specs(),
                )?;
                let data = &mut behavior
                    .definition
                    .graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .unwrap()
                    .data;
                let from = data.nodes.iter().find(|n| n.id == entry_id).unwrap().pins[0];
                let target = data.nodes.iter().find(|n| n.id == ret_id).unwrap();
                let to = target.pins[target
                    .dynamic_pins
                    .iter()
                    .position(|p| p.id == "exec")
                    .unwrap()];
                data.connections.push(ConnectionData {
                    from_node: entry_id,
                    from_pin: from,
                    to_node: ret_id,
                    to_pin: to,
                });
            }
        }
        "behavior.import_create" => {
            let reference = reference_argument(request, "behavior.binding")?
                .ok_or_else(|| failure("resource binding reference required"))?;
            let binding = member_id::<BindingId>(reference, document, definition_id, "bindings")?;
            let signature = crate::public_interface::parse_signature_value(argument(
                request,
                "behavior.signature",
            )?)?;
            behavior.definition.imports.push(InterfaceImport {
                id: SystemIdGenerator.generate(),
                name: required_text(request, "behavior.name")?.into(),
                binding,
                signature,
            });
        }
        "behavior.import_refresh" => {
            let id = member_id::<ImportId>(&request.target, document, definition_id, "imports")?;
            let signature = crate::public_interface::parse_signature_value(argument(
                request,
                "behavior.signature",
            )?)?;
            let import = behavior
                .definition
                .imports
                .iter_mut()
                .find(|i| i.id == id)
                .ok_or_else(|| failure("import missing"))?;
            if import.signature.qualified != signature.qualified {
                return Err(failure("refresh cannot replace qualified source identity"));
            }
            import.signature = signature;
            let users:Vec<_>=behavior.definition.graphs.iter().flat_map(|g|g.data.nodes.iter().filter(|n|matches!(&n.property,NodeProperty::PublicInterface(p) if p.import==Some(id))).map(move |n|(g.id,n.id,n.property.clone()))).collect();
            crate::author_signature::configure_nodes(
                &mut behavior.definition,
                &users,
                &host.host_operation_specs(),
            )?;
        }
        "behavior.import_remove" => {
            let id = member_id::<ImportId>(&request.target, document, definition_id, "imports")?;
            if behavior.definition.graphs.iter().flat_map(|g|&g.data.nodes).any(|n|matches!(&n.property,NodeProperty::PublicInterface(p) if p.import==Some(id))){return Err(failure("NeedsRebind: clear node imports before removing declaration"));}
            if !behavior.definition.imports.iter().any(|i| i.id == id) {
                return Err(failure("stale import reference"));
            }
            behavior.definition.imports.retain(|i| i.id != id);
        }
        "behavior.type_create" | "behavior.type_set" | "behavior.type_delete" => {
            crate::type_authoring::apply(document, &mut behavior.definition, request)?
        }
        "behavior.local_create" | "behavior.local_set" | "behavior.local_delete" => {
            crate::local_authoring::apply(document, &mut behavior.definition, request)?
        }
        "behavior.graph_create" => behavior.definition.graphs.push(GraphDefinition {
            locals: Vec::new(),
            id: SystemIdGenerator.generate(),
            name: required_text(request, "behavior.name")?.into(),
            data: GraphData::default(),
        }),
        "behavior.graph_rename" | "behavior.graph_delete" => {
            let (_, target) = parse_graph_target(&request.target)
                .ok_or_else(|| failure("graph reference required"))?;
            let GraphTarget::Definition { definition, graph } = target;
            if definition != definition_id {
                return Err(failure("foreign definition"));
            }
            if request.operation.as_str() == "behavior.graph_rename" {
                behavior
                    .definition
                    .graphs
                    .iter_mut()
                    .find(|value| value.id == graph)
                    .ok_or_else(|| failure("graph missing"))?
                    .name = required_text(request, "behavior.name")?.into();
            } else {
                if behavior.definition.main_event_graph == Some(graph) {
                    return Err(failure(
                        "the main event graph cannot be deleted; remove the owner behavior explicitly",
                    ));
                }
                behavior.definition.graphs.retain(|value| value.id != graph);
            }
        }
        "behavior.variable_create" => {
            let ty = crate::public_interface::parse_pin_type_semantic(argument(
                request,
                "behavior.type",
            )?)?;
            let mut default = request
                .arguments
                .get(&name("behavior.value"))
                .map(parse_author_value)
                .transpose()?
                .unwrap_or_else(|| default_value(ty));
            behavior
                .definition
                .normalize_author_value(&mut default, ty, Default::default())
                .map_err(definition_error)?;
            behavior.definition.variables.push(VariableDeclaration {
                id: SystemIdGenerator.generate(),
                name: required_text(request, "behavior.name")?.into(),
                data_type: ty,
                default,
            });
        }
        "behavior.variable_set"
        | "behavior.variable_delete"
        | "behavior.slot_initial_set"
        | "behavior.slot_initial_remove" => {
            let id =
                member_id::<VariableId>(&request.target, document, definition_id, "variables")?;
            if request.operation.as_str() == "behavior.variable_delete" {
                let users = behavior
                    .definition
                    .graphs
                    .iter()
                    .flat_map(|graph| &graph.data.nodes)
                    .filter(|node| matches!(&node.property, NodeProperty::Variable(Some(candidate)) if *candidate == id))
                    .count();
                let interfaces = behavior
                    .definition
                    .interfaces
                    .iter()
                    .filter(|interface| interface.variable == Some(id))
                    .count();
                if users != 0 || interfaces != 0 {
                    return Err(failure(format!(
                        "NeedsRebind: variable is referenced by {users} nodes and {interfaces} interfaces; clear or rebind them before deletion"
                    )));
                }
                behavior
                    .definition
                    .variables
                    .retain(|variable| variable.id != id);
                behavior.slot.initial_values.remove(&id);
            } else if request.operation.as_str() == "behavior.slot_initial_remove" {
                behavior.slot.initial_values.remove(&id);
            } else if request.operation.as_str() == "behavior.slot_initial_set" {
                let ty = behavior
                    .definition
                    .variables
                    .iter()
                    .find(|v| v.id == id)
                    .ok_or_else(|| failure("variable missing"))?
                    .data_type;
                let mut value = parse_author_value(argument(request, "behavior.value")?)?;
                behavior
                    .definition
                    .normalize_author_value(&mut value, ty, Default::default())
                    .map_err(definition_error)?;
                behavior.slot.initial_values.insert(id, value);
            } else {
                let before = behavior
                    .definition
                    .variables
                    .iter()
                    .find(|variable| variable.id == id)
                    .ok_or_else(|| failure("variable missing"))?
                    .clone();
                let before_pin_type =
                    blueprint_definition::variable_type(&behavior.definition, &before)
                        .map_err(definition_error)?;
                let next_type = request
                    .arguments
                    .get(&name("behavior.type"))
                    .map(crate::public_interface::parse_pin_type_semantic)
                    .transpose()?
                    .unwrap_or(before.data_type);
                let mut next_default = request
                    .arguments
                    .get(&name("behavior.value"))
                    .map(parse_author_value)
                    .transpose()?
                    .map(Ok)
                    .unwrap_or_else(|| {
                        convert_author_default(&before.default, before.data_type, next_type)
                    })?;
                if request.arguments.contains_key(&name("behavior.value"))
                    || next_type != before.data_type
                {
                    behavior
                        .definition
                        .normalize_author_value(&mut next_default, next_type, Default::default())
                        .map_err(definition_error)?;
                }
                next_default
                    .validate_type(next_type)
                    .map_err(|error| failure(format!(
                        "NeedsRebind: variable default does not match the requested type; original declaration remains unchanged ({error})"
                    )))?;
                if next_type != before.data_type
                    && let Some(override_value) = behavior.slot.initial_values.get_mut(&id)
                {
                    *override_value =
                        convert_author_default(override_value, before.data_type, next_type)?;
                }
                {
                    let variable = behavior
                        .definition
                        .variables
                        .iter_mut()
                        .find(|variable| variable.id == id)
                        .unwrap();
                    variable.data_type = next_type;
                    variable.default = next_default;
                    if let Some(value) = optional_text(request, "behavior.name")? {
                        variable.name = value.into();
                    }
                }
                let after = behavior
                    .definition
                    .variables
                    .iter()
                    .find(|variable| variable.id == id)
                    .unwrap();
                let after_pin_type =
                    blueprint_definition::variable_type(&behavior.definition, after)
                        .map_err(definition_error)?;
                if before_pin_type != after_pin_type {
                    let exported = behavior
                        .definition
                        .interfaces
                        .iter()
                        .filter(|interface| interface.variable == Some(id))
                        .count();
                    if exported != 0 {
                        return Err(failure(format!(
                            "NeedsRebind: variable type is used by {exported} exported properties; update their public ports in one explicit transaction"
                        )));
                    }
                    let users: Vec<_> = behavior.definition.graphs.iter().flat_map(|graph| {
                        graph.data.nodes.iter()
                            .filter(move |node| matches!(&node.property, NodeProperty::Variable(Some(candidate)) if *candidate == id))
                            .map(move |node| (graph.id, node.id, node.property.clone()))
                    }).collect();
                    let affected: std::collections::BTreeSet<_> = users
                        .iter()
                        .map(|(graph, node, _)| (*graph, *node))
                        .collect();
                    let links: usize = behavior
                        .definition
                        .graphs
                        .iter()
                        .map(|graph| {
                            graph
                                .data
                                .connections
                                .iter()
                                .filter(|edge| {
                                    affected.contains(&(graph.id, edge.from_node))
                                        || affected.contains(&(graph.id, edge.to_node))
                                })
                                .count()
                        })
                        .sum();
                    crate::author_signature::configure_nodes(
                        &mut behavior.definition,
                        &users,
                        &host.host_operation_specs(),
                    ).map_err(|error| failure(format!(
                        "NeedsRebind: variable type affects {} referenced nodes and {links} connections; {error}",
                        users.len()
                    )))?;
                }
            }
        }
        "behavior.event_create" => {
            let inputs = ports(request, "behavior.inputs", &[])?;
            behavior.definition.events.push(EventDeclaration {
                host_event: None,
                entry: None,
                id: SystemIdGenerator.generate(),
                name: required_text(request, "behavior.name")?.into(),
                parameters: inputs,
            });
        }
        "behavior.event_set" | "behavior.event_delete" => {
            let id = member_id::<EventId>(&request.target, document, definition_id, "events")?;
            if request.operation.as_str() == "behavior.event_delete" {
                behavior.definition.events.retain(|event| event.id != id);
            } else {
                let event = behavior
                    .definition
                    .events
                    .iter_mut()
                    .find(|event| event.id == id)
                    .ok_or_else(|| failure("event missing"))?;
                if let Some(value) = optional_text(request, "behavior.name")? {
                    event.name = value.into();
                }
                event.parameters = ports(request, "behavior.inputs", &event.parameters)?;
            }
        }
        "behavior.interface_create" | "behavior.interface_set" => {
            let mut export = if request.operation.as_str() == "behavior.interface_create" {
                InterfaceDeclaration {
                    id: SystemIdGenerator.generate(),
                    name: required_text(request, "behavior.name")?.into(),
                    kind: InterfaceKind::Command,
                    purity: FunctionPurity::Impure,
                    visibility: InterfaceVisibility::default(),
                    inputs: Vec::new(),
                    outputs: Vec::new(),
                    graph: None,
                    variable: None,
                    event: None,
                }
            } else {
                let id =
                    member_id::<ExportId>(&request.target, document, definition_id, "interfaces")?;
                behavior
                    .definition
                    .interfaces
                    .iter()
                    .find(|export| export.id == id)
                    .cloned()
                    .ok_or_else(|| failure("interface missing"))?
            };
            if let Some(value) = optional_text(request, "behavior.name")? {
                export.name = value.into();
            }
            if let Some(value) = optional_text(request, "behavior.kind")? {
                export.kind = match value {
                    "property" => InterfaceKind::Property,
                    "command" => InterfaceKind::Command,
                    "event" => InterfaceKind::Event,
                    "function" => InterfaceKind::Function,
                    "task" => InterfaceKind::Task,
                    _ => return Err(failure("invalid interface kind")),
                };
            }
            if let Some(value) = request.arguments.get(&name("behavior.pure")) {
                let SemanticValue::Bool(value) = value else {
                    return Err(failure("boolean purity required"));
                };
                if export.kind != InterfaceKind::Function {
                    return Err(failure("only functions can declare purity"));
                }
                export.purity = if *value {
                    FunctionPurity::Pure
                } else {
                    FunctionPurity::Impure
                };
            }
            if let Some(value) = parse_visibility(request)? {
                export.visibility = value;
            }
            export.inputs = ports(request, "behavior.inputs", &export.inputs)?;
            export.outputs = ports(request, "behavior.outputs", &export.outputs)?;
            if request.arguments.contains_key(&name("behavior.variable")) {
                export.variable = reference_argument(request, "behavior.variable")?
                    .map(|reference| member_id(reference, document, definition_id, "variables"))
                    .transpose()?;
            }
            if request.arguments.contains_key(&name("behavior.event")) {
                export.event = reference_argument(request, "behavior.event")?
                    .map(|reference| member_id(reference, document, definition_id, "events"))
                    .transpose()?;
            }
            if request.arguments.contains_key(&name("behavior.graph")) {
                export.graph = reference_argument(request, "behavior.graph")?
                    .map(|reference| {
                        let Some((owner, GraphTarget::Definition { definition, graph })) =
                            parse_graph_target(reference)
                        else {
                            return Err(failure("explicit graph reference required"));
                        };
                        if owner != document || definition != definition_id {
                            return Err(failure("interface graph belongs to another owner"));
                        }
                        Ok(graph)
                    })
                    .transpose()?;
            }
            let mode = optional_text(request, "behavior.mode")?;
            let explicit_ports = request.arguments.contains_key(&name("behavior.inputs"))
                || request.arguments.contains_key(&name("behavior.outputs"));
            let new_implicit = request.operation.as_str() == "behavior.interface_create"
                && export.kind == InterfaceKind::Property
                && export.variable.is_some()
                && !explicit_ports;
            if mode.is_some() || new_implicit {
                if export.kind != InterfaceKind::Property {
                    return Err(failure("behavior.mode is only valid for Property"));
                }
                if explicit_ports {
                    return Err(failure("choose behavior.mode or explicit ports, not both"));
                }
                if !export.inputs.is_empty() || !export.outputs.is_empty() {
                    return Err(failure(
                        "behavior.mode only completes empty Property ports; existing explicit ports require explicit edits",
                    ));
                }
                let variable = behavior
                    .definition
                    .variables
                    .iter()
                    .find(|v| Some(v.id) == export.variable)
                    .ok_or_else(|| failure("Property mode requires a bound typed variable"))?;
                let ty = blueprint_definition::variable_type(&behavior.definition, variable)
                    .map_err(definition_error)?;
                match mode.unwrap_or("read_write") {
                    "read_only" => {}
                    "read_write" => export.inputs.push(PortDeclaration {
                        id: SystemIdGenerator.generate(),
                        name: "value".into(),
                        data_type: ty,
                    }),
                    _ => return Err(failure("mode must be read_only or read_write")),
                }
                export.outputs.push(PortDeclaration {
                    id: SystemIdGenerator.generate(),
                    name: "value".into(),
                    data_type: ty,
                });
            }
            behavior
                .definition
                .interfaces
                .retain(|value| value.id != export.id);
            let export_id = export.id;
            behavior.definition.interfaces.push(export);
            if behavior.definition.interfaces.iter().any(|item| {
                item.id == export_id && item.kind == InterfaceKind::Function && item.graph.is_some()
            }) {
                crate::function_layout::rebind_function(
                    &mut behavior.definition,
                    export_id,
                    &host.host_operation_specs(),
                )?;
            }
            let users:Vec<_>=behavior.definition.graphs.iter().flat_map(|g|g.data.nodes.iter().filter(|n|matches!(n.property,NodeProperty::Export(Some(id)) if id==export_id)||matches!(n.property,NodeProperty::Parameter(Some(id)) if behavior.definition.interfaces.iter().find(|e|e.id==export_id).is_some_and(|e|e.inputs.iter().any(|p|p.id==id)))).map(move |n|(g.id,n.id,n.property.clone()))).collect();
            crate::author_signature::configure_nodes(
                &mut behavior.definition,
                &users,
                &host.host_operation_specs(),
            )?;
        }
        "behavior.interface_delete" => {
            let id = member_id::<ExportId>(&request.target, document, definition_id, "interfaces")?;
            behavior
                .definition
                .interfaces
                .retain(|value| value.id != id);
        }
        "behavior.binding_create" => {
            let kind = match required_text(request, "behavior.kind")? {
                "resource" => BindingKind::Resource,
                "local_target" => BindingKind::LocalTarget,
                _ => return Err(failure("binding kind must be resource or local_target")),
            };
            behavior.definition.bindings.push(BindingDeclaration {
                id: SystemIdGenerator.generate(),
                name: required_text(request, "behavior.name")?.into(),
                kind,
            });
        }
        "behavior.binding_remove" => {
            let id = member_id::<BindingId>(&request.target, document, definition_id, "bindings")?;
            behavior.definition.bindings.retain(|value| value.id != id);
            behavior.slot.resources.remove(&id);
            behavior.slot.targets.remove(&id);
        }
        "behavior.resource_bind" => {
            let id = member_id::<BindingId>(&request.target, document, definition_id, "bindings")?;
            let value = host.resource_from_value(argument(request, "behavior.resource")?)?;
            host.validate_resource(&value)?;
            behavior.slot.resources.insert(id, value);
        }
        "behavior.local_bind" => {
            let id = member_id::<BindingId>(&request.target, document, definition_id, "bindings")?;
            let reference = reference_argument(request, "behavior.target")?
                .ok_or_else(|| failure("local target reference required"))?;
            let value = host.local_from_reference(reference)?;
            host.validate_local(&value)?;
            behavior.slot.targets.insert(id, value);
        }
        "behavior.handler_remove" => {
            let id = member_id::<HandlerId>(&request.target, document, definition_id, "handlers")?;
            behavior
                .definition
                .handlers
                .retain(|handler| handler.id != id);
        }
        operation if operation.starts_with("blueprint.") => {
            let graph = crate::parse_graph_target(&request.target)
                .map(|(_, graph)| graph)
                .or_else(|| crate::parse_node_target(&request.target).map(|(_, graph, _)| graph))
                .or_else(|| crate::parse_pin_target(&request.target).map(|(_, graph, _, _)| graph))
                .ok_or_else(|| failure("explicit graph identity required"))?;
            let GraphTarget::Definition {
                definition,
                graph: graph_id,
            } = graph;
            if definition != definition_id {
                return Err(failure("foreign definition"));
            }
            if operation == "blueprint.library_call_create" {
                return crate::function_library::create_from_request(
                    &mut behavior.definition,
                    graph_id,
                    request,
                );
            }
            if operation == "blueprint.library_error_mode" {
                let (owner, actual_graph, node) = crate::parse_node_target(&request.target)
                    .ok_or_else(|| failure("complete library node target required"))?;
                if owner != document || actual_graph != graph {
                    return Err(failure("foreign library error mode target"));
                }
                return crate::library_error_authoring::set_error_mode(
                    &mut behavior.definition,
                    graph_id,
                    node,
                    crate::library_error_authoring::parse_error_mode(argument(
                        request,
                        "blueprint.error_mode",
                    )?)?,
                );
            }
            if matches!(
                operation,
                "blueprint.node_clone" | "blueprint.nodes_duplicate"
            ) {
                let number = |key| match argument(request, key)? {
                    SemanticValue::Number(value) => Ok(*value),
                    _ => Err(failure("duplicate position must be numeric")),
                };
                let data = behavior
                    .definition
                    .graph(graph_id)
                    .ok_or_else(|| failure("graph missing"))?;
                let (nodes, x, y) = if operation == "blueprint.node_clone" {
                    let (_, _, source) = crate::parse_node_target(&request.target)
                        .ok_or_else(|| failure("complete clone node required"))?;
                    let node = data
                        .nodes
                        .iter()
                        .find(|node| node.id == source)
                        .ok_or_else(|| failure("clone node is absent"))?;
                    let position = data
                        .presentation
                        .nodes
                        .get(&source)
                        .map(|value| value.position)
                        .unwrap_or([0., 0.]);
                    let x = number("blueprint.position_x")?;
                    let y = number("blueprint.position_y")?;
                    crate::fragment::validate_coordinate(x)?;
                    crate::fragment::validate_coordinate(y)?;
                    (
                        vec![node.id],
                        x - f64::from(position[0]),
                        y - f64::from(position[1]),
                    )
                } else {
                    let SemanticValue::List(values) = argument(request, "blueprint.nodes")? else {
                        return Err(failure("duplicate requires node references"));
                    };
                    if values.is_empty() || values.len() > crate::fragment::MAX_FRAGMENT_NODES {
                        return Err(failure("duplicate node selection exceeds budget"));
                    }
                    let mut nodes = std::collections::BTreeSet::new();
                    for value in values {
                        let SemanticValue::Reference(reference) = value else {
                            return Err(failure("complete duplicate node reference required"));
                        };
                        let (_, _, node) = crate::parse_node_target(reference)
                            .ok_or_else(|| failure("invalid duplicate node reference"))?;
                        if reference.as_ref() != &crate::node_semantic_ref(document, graph, node)
                            || !data.nodes.iter().any(|candidate| candidate.id == node)
                        {
                            return Err(failure("foreign or retired duplicate node"));
                        }
                        nodes.insert(node);
                    }
                    (
                        nodes.into_iter().collect(),
                        number("blueprint.offset_x")?,
                        number("blueprint.offset_y")?,
                    )
                };
                let payload = crate::fragment::copy_blueprint_fragment_for_definition(
                    &behavior.definition,
                    graph_id,
                    &nodes,
                )?;
                let inserted = crate::fragment::paste_blueprint_fragment_for_definition(
                    &mut behavior.definition,
                    graph_id,
                    &payload,
                    x,
                    y,
                )?;
                if operation == "blueprint.node_clone" {
                    let data = &mut behavior
                        .definition
                        .graphs
                        .iter_mut()
                        .find(|graph| graph.id == graph_id)
                        .unwrap()
                        .data;
                    if let Some(node) = inserted
                        .first()
                        .and_then(|id| data.nodes.iter_mut().find(|node| node.id == *id))
                    {
                        node.title.push_str(" Copy");
                    }
                }
                return Ok(());
            }
            if operation == "blueprint.fragment_paste" {
                // Fragment JSON has its own bounded decoder (1 MiB); the
                // declaration-label helper intentionally limits names to 1 KiB.
                let SemanticValue::Text(payload) = argument(request, "blueprint.payload")? else {
                    return Err(failure("fragment payload must be text"));
                };
                let number = |key| match argument(request, key)? {
                    SemanticValue::Number(value) => Ok(*value),
                    _ => Err(failure("fragment offset must be numeric")),
                };
                crate::fragment::paste_blueprint_fragment_for_definition(
                    &mut behavior.definition,
                    graph_id,
                    payload,
                    number("blueprint.offset_x")?,
                    number("blueprint.offset_y")?,
                )?;
                return Ok(());
            }
            if operation == "blueprint.property_set" {
                let property = required_text(request, "blueprint.property_name")?;
                if matches!(
                    property,
                    "blueprint.symbol"
                        | "blueprint.library_input"
                        | "blueprint.library_parameter"
                        | "blueprint.library_context"
                        | "blueprint.receiver_event"
                        | "blueprint.host_signature"
                        | "blueprint.conversion_type"
                        | "blueprint.comparison"
                        | "blueprint.collection_type"
                        | "blueprint.collection_field"
                        | "blueprint.collection_variant"
                        | "blueprint.collection_body"
                        | "blueprint.collection_count"
                ) {
                    let (_, _, node) = crate::parse_node_target(&request.target)
                        .ok_or_else(|| failure("typed node target required"))?;
                    let previous = behavior
                        .definition
                        .graph(graph_id)
                        .and_then(|data| data.nodes.iter().find(|current| current.id == node))
                        .ok_or_else(|| failure("node missing"))?
                        .pins
                        .clone();
                    crate::author_signature::apply_typed_node_property(
                        document,
                        &mut behavior.definition,
                        graph_id,
                        node,
                        property,
                        argument(request, "blueprint.property_value")?,
                        &host.host_operation_specs(),
                    )?;
                    let current = behavior
                        .definition
                        .graphs
                        .iter_mut()
                        .find(|data| data.id == graph_id)
                        .and_then(|data| {
                            data.data
                                .nodes
                                .iter_mut()
                                .find(|current| current.id == node)
                        })
                        .expect("typed property retains its node");
                    for (index, pin) in current.pins.iter_mut().enumerate() {
                        if !previous.contains(pin) {
                            *pin = crate::project_adapter::confirmed_property_pin(request, index);
                        }
                    }
                    return Ok(());
                }
            }
            let data = &mut behavior
                .definition
                .graphs
                .iter_mut()
                .find(|graph| graph.id == graph_id)
                .ok_or_else(|| failure("graph missing"))?
                .data;
            let before_nodes: std::collections::BTreeSet<_> =
                data.nodes.iter().map(|node| node.id).collect();
            let mut editor = BlueprintEditor::from_graph_data(data)
                .map_err(|error| failure(error.to_string()))?;
            apply_semantic_request_for_graph(
                &mut editor,
                &BlueprintNodeRegistry::new(),
                document,
                graph,
                request,
            )?;
            *data = editor
                .to_graph_data()
                .map_err(|error| failure(error.to_string()))?;
            let surviving: std::collections::BTreeSet<_> =
                data.nodes.iter().map(|node| node.id).collect();
            let deleted: std::collections::BTreeSet<_> =
                before_nodes.difference(&surviving).copied().collect();
            // Event metadata and graph deletion publish in the same owner transaction.
            // Retain the declaration/Port IDs and host provenance for explicit rebinding;
            // handlers cannot continue pointing at a retired author node.
            if !deleted.is_empty() {
                behavior.definition.handlers.retain(|handler| {
                    handler.graph != graph_id || !deleted.contains(&handler.entry)
                });
                for event in &mut behavior.definition.events {
                    if event.entry.is_some_and(|entry| deleted.contains(&entry)) {
                        event.entry = None;
                    }
                }
            }
        }
        _ => return Err(failure("unsupported behavior author operation")),
    }
    Ok(())
}

pub fn remap_embedded_behavior<R: Clone, L: Clone>(
    source: &EmbeddedBehavior<R, L>,
    map: &BehaviorIdentityMap,
    mut resource: impl FnMut(&R) -> Result<R, ProjectCommandError>,
    mut local: impl FnMut(&L) -> Result<L, ProjectCommandError>,
) -> Result<EmbeddedBehavior<R, L>, ProjectCommandError> {
    let mut target = map.apply(source).map_err(definition_error)?;
    for value in target.slot.resources.values_mut() {
        *value = resource(value)?;
    }
    for value in target.slot.targets.values_mut() {
        *value = local(value)?;
    }
    target
        .validate(Default::default())
        .map_err(definition_error)?;
    Ok(target)
}

/// Discoverable typed ABI inventory. Runtime registration separately checks implemented support.
pub fn host_operation_inventory(
    specs: &[blueprint::HostOperationSpec],
) -> Result<Vec<SemanticValue>, ProjectCommandError> {
    crate::program_compiler::validate_host_catalog(specs).map_err(|e| failure(e.to_string()))?;
    specs
        .iter()
        .map(|spec| {
            let ports =
                |ports: &[blueprint::HostParameter]| -> Result<SemanticValue, ProjectCommandError> {
                    Ok(SemanticValue::List(
                        ports
                            .iter()
                            .map(|p| {
                                let mut fields = BTreeMap::from([
                                    (name("behavior.name"), SemanticValue::Text(p.name.clone())),
                                    (
                                        name("behavior.type"),
                                        SemanticValue::Text(match &p.ty {
                                            blueprint::ValueType::Typed(key) => {
                                                format!("Nominal({})", key.id)
                                            }
                                            ty => data_type_name(
                                                crate::program_compiler::author_type(ty)
                                                    .map_err(|e| failure(e.to_string()))?,
                                            )
                                            .into(),
                                        }),
                                    ),
                                ]);
                                if let Some(kind) = p.object_kind {
                                    let kind = match kind {
                                        blueprint::ObjectKind::UiInstance => "ui_instance",
                                        blueprint::ObjectKind::UiWidget => "ui_widget",
                                        blueprint::ObjectKind::SceneInstance => "scene_instance",
                                        blueprint::ObjectKind::PrefabInstance => "prefab_instance",
                                        blueprint::ObjectKind::Entity => "entity",
                                        blueprint::ObjectKind::Component => "component",
                                        blueprint::ObjectKind::Animator => "animator",
                                        blueprint::ObjectKind::AudioSource => "audio_source",
                                    };
                                    fields.insert(
                                        name("blueprint.object_kind"),
                                        SemanticValue::Text(kind.into()),
                                    );
                                }
                                Ok(SemanticValue::Object(fields))
                            })
                            .collect::<Result<Vec<_>, ProjectCommandError>>()?,
                    ))
                };
            Ok(SemanticValue::Object(BTreeMap::from([
                (
                    name("blueprint.host_operation"),
                    SemanticValue::Text(spec.operation.identifier().into()),
                ),
                (
                    name("blueprint.host_version"),
                    SemanticValue::Integer(spec.version as i64),
                ),
                (
                    name("blueprint.host_kind"),
                    SemanticValue::Text(
                        match spec.kind {
                            HostOperationKind::Query => "query",
                            HostOperationKind::Command => "command",
                            HostOperationKind::Task => "task",
                        }
                        .into(),
                    ),
                ),
                (name("blueprint.inputs"), ports(&spec.inputs)?),
                (name("blueprint.outputs"), ports(&spec.outputs)?),
            ])))
        })
        .collect()
}

pub fn declaration_port_ref(
    document: CellId,
    definition: DefinitionId,
    group: &str,
    owner: impl std::fmt::Display,
    port: PortId,
) -> SemanticRef {
    SemanticRef::document_path(
        "blueprint.interface_port".parse().unwrap(),
        document,
        SemanticPath::new(format!(
            "behavior/{definition}/{group}/{owner}/ports/{port}"
        ))
        .unwrap(),
    )
}

pub fn resource_reference_semantic(
    resource: &cell_project::ProjectDomainAssetReference,
) -> Result<SemanticValue, ProjectCommandError> {
    let mut fields = BTreeMap::from([(
        name("behavior.asset"),
        SemanticValue::Text(resource.asset.to_string()),
    )]);
    if let Some(pin) = resource.pinned_revision {
        fields.insert(
            name("behavior.pinned_revision"),
            SemanticValue::Text(pin.to_string()),
        );
    }
    if let Some(kind) = &resource.expected_kind {
        let kind = match kind {
            db::AssetKind::Blueprint => "blueprint",
            db::AssetKind::Scene => "scene",
            db::AssetKind::Prefab => "prefab",
            db::AssetKind::Model => "model",
            db::AssetKind::Material => "material",
            db::AssetKind::Texture => "texture",
            db::AssetKind::Animation => "animation",
            db::AssetKind::Audio => "audio",
            db::AssetKind::Binary => "binary",
            db::AssetKind::Custom(name) => name.as_str(),
            _ => return Err(failure("unsupported resource category")),
        };
        fields.insert(
            name("behavior.expected_kind"),
            SemanticValue::Text(kind.into()),
        );
    }
    Ok(SemanticValue::Object(fields))
}

/// Source-aware Inline resource copy. The pure local map performs exactly one
/// owning namespace pass, followed by foreign declaration mapping from the
/// original import contracts; host object/resource maps remain callbacks.
pub fn remap_embedded_behavior_with_sources<R: Clone, L: Clone>(
    source: &EmbeddedBehavior<R, L>,
    map: &BehaviorIdentityMap,
    identities: &cell_project::ProjectDocumentIdentityMap,
    mut resource: impl FnMut(&R) -> Result<R, ProjectCommandError>,
    mut local: impl FnMut(&L) -> Result<L, ProjectCommandError>,
) -> Result<EmbeddedBehavior<R, L>, ProjectCommandError> {
    let mut target = map.apply(source).map_err(definition_error)?;
    for value in target.slot.resources.values_mut() {
        *value = resource(value)?;
    }
    for value in target.slot.targets.values_mut() {
        *value = local(value)?;
    }
    for value in target.slot.initial_values.values_mut() {
        crate::public_interface::remap_imported_literal(value, &target.definition, identities)?;
    }
    crate::public_interface::remap_interface_imports(&mut target.definition, identities)?;
    target
        .validate(Default::default())
        .map_err(definition_error)?;
    Ok(target)
}
