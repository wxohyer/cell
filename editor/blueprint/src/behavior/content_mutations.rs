//! 行为内容变更分派（`apply_content_request`）、标识重映射与宿主操作清单。

use super::*;

fn default_extraction_name(definition: &BlueprintDefinition) -> String {
    let names: std::collections::BTreeSet<&str> = definition
        .graphs
        .iter()
        .map(|graph| graph.name.as_str())
        .chain(
            definition
                .interfaces
                .iter()
                .map(|interface| interface.name.as_str()),
        )
        .collect();
    let mut name = String::from("新函数");
    let mut suffix = 2;
    while names.contains(name.as_str()) {
        name = format!("新函数 {suffix}");
        suffix += 1;
    }
    name
}

pub(super) fn apply_content_request<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<(), ProjectCommandError> {
    let definition_id = behavior.definition.id;
    match request.operation.as_str() {
        "behavior.graph_actions" => {
            return graph_actions::apply(
                document,
                behavior,
                request,
                host,
                descriptors,
                pin_identity,
            );
        }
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
            let extraction_name = optional_text(request, "behavior.name")?
                .map(str::to_owned)
                .unwrap_or_else(|| default_extraction_name(&behavior.definition));
            let request = crate::extraction::ExtractionRequest {
                graph,
                nodes,
                name: extraction_name,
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
            let id = author_identity::fresh("behavior");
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
            crate::author_signature::configure_node_checked_in_candidate(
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
            let node_position = [
                position("blueprint.position_x")?,
                position("blueprint.position_y")?,
            ];
            let existing = behavior.definition.bindings.iter().find(|decl| {
                decl.kind == BindingKind::LocalTarget
                    && behavior
                        .slot
                        .targets
                        .get(&decl.id)
                        .is_some_and(|target| host.share_local_reference(target, &local))
            });
            let binding = if let Some(decl) = existing {
                decl.id
            } else {
                let id = author_identity::fresh("behavior");
                behavior.definition.bindings.push(BindingDeclaration {
                    id,
                    name: label.clone(),
                    kind: BindingKind::LocalTarget,
                });
                behavior.slot.targets.insert(id, local);
                id
            };
            let node = author_identity::fresh("behavior");
            let mut data = NodeData::new(node, NodeTemplate::GetBinding);
            data.title = label;
            behavior
                .definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .ok_or_else(|| failure("graph missing"))?
                .data
                .push_node(data, node_position);
            crate::author_signature::configure_node_checked_in_candidate(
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
            let declaration = fresh_callable(request)?;
            let export = declaration.id;
            let graph = declaration.graph.expect("new callable owns graph");
            let kind = declaration.kind;
            let name = declaration.name.clone();
            behavior.definition.interfaces.push(declaration);
            if kind == InterfaceKind::Function {
                behavior.definition.graphs.push(GraphDefinition {
                    locals: vec![],
                    id: graph,
                    name,
                    data: GraphData::default(),
                });
                crate::function_layout::initialize_function(&mut behavior.definition, export)?;
            } else {
                let entry =
                    NodeData::new(author_identity::fresh("behavior"), NodeTemplate::BeginPlay);
                let ret = NodeData::new(author_identity::fresh("behavior"), NodeTemplate::Return);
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
                crate::author_signature::configure_node_checked_in_candidate(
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
                id: author_identity::fresh("behavior"),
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
            crate::author_signature::configure_nodes_in_candidate(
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
        "behavior.graph_create"
        | "behavior.variable_create"
        | "behavior.event_create"
        | "behavior.binding_create" => match appended_declaration(&behavior.definition, request)? {
            AppendedDeclaration::Graph(id, name) => {
                behavior.definition.graphs.push(GraphDefinition {
                    id,
                    name,
                    locals: vec![],
                    data: GraphData::default(),
                })
            }
            AppendedDeclaration::Variable(row) => behavior.definition.variables.push(row),
            AppendedDeclaration::Event(row) => behavior.definition.events.push(row),
            AppendedDeclaration::Binding(row) => behavior.definition.bindings.push(row),
        },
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
                let next = variable_value(&behavior.definition, request, &before)?;
                let next_type = next.data_type;
                if next_type != before.data_type
                    && let Some(override_value) = behavior.slot.initial_values.get_mut(&id)
                {
                    *override_value =
                        convert_author_default(override_value, before.data_type, next_type)?;
                }
                *behavior
                    .definition
                    .variables
                    .iter_mut()
                    .find(|v| v.id == id)
                    .unwrap() = next;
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
                    crate::author_signature::configure_nodes_in_candidate(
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
            let export = interface_value(
                document,
                definition_id,
                request,
                |id| behavior.definition.interfaces.iter().find(|e| e.id == id),
                |id| {
                    let v = behavior
                        .definition
                        .variables
                        .iter()
                        .find(|v| v.id == id)
                        .ok_or_else(|| failure("Property mode requires a bound typed variable"))?;
                    blueprint_definition::variable_type(&behavior.definition, v)
                        .map_err(definition_error)
                },
            )?;
            let export_id = export.id;
            if let Some(old) = behavior
                .definition
                .interfaces
                .iter_mut()
                .find(|e| e.id == export_id)
            {
                *old = export;
            } else {
                behavior.definition.interfaces.push(export);
            }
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
            crate::author_signature::configure_nodes_in_candidate(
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
                return if let Some(context) = author_identity::current_context() {
                    let birth = crate::program_adapter::incremental::node_insert::NodeCreateBirth::from_context(&context);
                    crate::function_library::create_confirmed_in_candidate(
                        &mut behavior.definition,
                        graph_id,
                        request,
                        &birth,
                    )
                } else {
                    crate::function_library::create_from_request(
                        &mut behavior.definition,
                        graph_id,
                        request,
                    )
                };
            }
            if operation == "blueprint.library_error_mode" {
                let (owner, actual_graph, node) = crate::parse_node_target(&request.target)
                    .ok_or_else(|| failure("complete library node target required"))?;
                if owner != document || actual_graph != graph {
                    return Err(failure("foreign library error mode target"));
                }
                return crate::library_error_authoring::set_error_mode_with_identity(
                    &mut behavior.definition,
                    graph_id,
                    node,
                    crate::library_error_authoring::parse_error_mode(argument(
                        request,
                        "blueprint.error_mode",
                    )?)?,
                    request,
                    pin_identity,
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
                if let Some(axis) = crate::project_adapter::node_dimension(property) {
                    let (_, _, id) = crate::parse_node_target(&request.target)
                        .ok_or_else(|| failure("complete property node target required"))?;
                    let data = &mut behavior
                        .definition
                        .graphs
                        .iter_mut()
                        .find(|graph| graph.id == graph_id)
                        .ok_or_else(|| failure("graph missing"))?
                        .data;
                    let node = data
                        .nodes
                        .iter()
                        .find(|node| node.id == id)
                        .ok_or_else(|| failure("node missing"))?;
                    let mut layout = data.node_presentation(node);
                    if crate::project_adapter::resize_node(
                        &mut layout.size,
                        axis,
                        argument(request, "blueprint.property_value")?,
                    )? {
                        data.presentation.nodes.insert(id, layout);
                    }
                    return Ok(());
                }
                if property == "blueprint.arguments" {
                    let (_, _, node) = crate::parse_node_target(&request.target)
                        .ok_or_else(|| failure("complete property node target required"))?;
                    let count = crate::author_signature::format_arguments(argument(
                        request,
                        "blueprint.property_value",
                    )?)?;
                    return crate::author_signature::configure_format_in_candidate(
                        &mut behavior.definition,
                        graph_id,
                        node,
                        count,
                        &mut |index| pin_identity.fresh_pin(request, index),
                    );
                }
                if crate::author_signature::signature_preserving_property(property)
                    && !matches!(
                        property,
                        "blueprint.library_input"
                            | "blueprint.library_parameter"
                            | "blueprint.library_context"
                    )
                {
                    let (_, _, node) = crate::parse_node_target(&request.target)
                        .ok_or_else(|| failure("complete property node target required"))?;
                    let data = behavior
                        .definition
                        .graph(graph_id)
                        .ok_or_else(|| failure("graph missing"))?;
                    let current = data
                        .nodes
                        .iter()
                        .find(|n| n.id == node)
                        .ok_or_else(|| failure("node missing"))?;
                    let (next, _) = crate::author_signature::configured_scalar_target(
                        current,
                        data.presentation.nodes.get(&node),
                        document,
                        graph,
                        request,
                        &BlueprintNodeRegistry::new(),
                    )?;
                    *behavior
                        .definition
                        .graphs
                        .iter_mut()
                        .find(|g| g.id == graph_id)
                        .unwrap()
                        .data
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == node)
                        .unwrap() = next;
                    return Ok(());
                }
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
                        | "blueprint.flow_outputs"
                        | "blueprint.math_expression"
                        | "blueprint.timeline"
                ) {
                    let (_, _, node) = crate::parse_node_target(&request.target)
                        .ok_or_else(|| failure("typed node target required"))?;
                    let previous = pin_identity.previous_pins(
                        &behavior
                            .definition
                            .graph(graph_id)
                            .and_then(|data| data.nodes.iter().find(|current| current.id == node))
                            .ok_or_else(|| failure("node missing"))?
                            .pins,
                    );
                    crate::author_signature::apply_typed_node_property_in_candidate(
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
                            *pin = crate::project_adapter::confirmed_property_pin(
                                request,
                                index,
                                pin_identity,
                            )?;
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
            if let Some(context) = author_identity::current_context() {
                crate::project_adapter::apply_semantic_request_for_graph_with_context(
                    &mut editor,
                    &BlueprintNodeRegistry::new(),
                    document,
                    graph,
                    request,
                    &context,
                )?;
            } else {
                crate::project_adapter::apply_semantic_request_for_graph_with_pin_identity(
                    &mut editor,
                    &BlueprintNodeRegistry::new(),
                    document,
                    graph,
                    request,
                    pin_identity,
                )?;
            }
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
                                        blueprint::ObjectKind::EffectInstance => "effect_instance",
                                        blueprint::ObjectKind::EffectAnchor => "effect_anchor",
                                        blueprint::ObjectKind::EffectEmitter => "effect_emitter",
                                        blueprint::ObjectKind::EffectParticleSystem => {
                                            "effect_particle_system"
                                        }
                                        blueprint::ObjectKind::EffectFireSimulation => {
                                            "effect_fire_simulation"
                                        }
                                        blueprint::ObjectKind::EffectFireEmitter => {
                                            "effect_fire_emitter"
                                        }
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

/// Exact schema family used by the owner row in a full read-only projection.
pub(crate) fn query_owner_actions(present: bool) -> &'static [&'static str] {
    if present {
        OWNER_ACTIONS_PRESENT
    } else {
        OWNER_ACTIONS_EMPTY
    }
}
