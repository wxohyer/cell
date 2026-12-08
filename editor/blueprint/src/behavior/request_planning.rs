//! 行为编辑请求入口、声明追加、事件处理器绑定与候选变更规划逻辑。

use super::*;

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
    apply_behavior_request_with_sources_and_pin_identity(
        document,
        current_revision,
        current,
        request,
        host,
        descriptors,
        crate::property_pin_birth::PinIdentitySource::Unconfirmed,
    )
}
pub(crate) fn apply_behavior_request_with_sources_and_pin_identity<
    R: Clone + Serialize,
    L: Clone + Serialize,
>(
    document: CellId,
    current_revision: u64,
    current: Option<&EmbeddedBehavior<R, L>>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<BehaviorApplyResult<R, L>, ProjectCommandError> {
    let normalized_request;
    let request = if request.operation.as_str() == "blueprint.fragment_paste" {
        let mut normalized = request.clone();
        if let Some(SemanticValue::Text(payload)) = normalized.arguments.get_mut(
            &"blueprint.payload"
                .parse::<cell_semantics::SemanticName>()
                .unwrap(),
        ) {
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
    let confirmed_birth = author_identity::current_context()
        .map(|context| {
            crate::property_pin_birth::PropertyPinBirth::from_context(
                db::AssetId::from_raw(document),
                &context,
            )
        })
        .transpose()?;
    let pin_identity = if let Some(birth) = &confirmed_birth {
        crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(Some(birth))
    } else {
        pin_identity
    };
    let next_revision = if pin_identity.defers_revision(request) {
        current_revision
    } else {
        current_revision.checked_add(1).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::RevisionOverflow,
                "owner revision exhausted",
            )
        })?
    };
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
    let candidate = mutate_behavior_candidate(
        document,
        current.map(|body| (&body.definition, &body.slot)),
        request,
        host,
        descriptors,
        pin_identity,
    )?;
    let after = shared_behavior_snapshot(document, next_revision, candidate.as_ref(), host)?;
    Ok(BehaviorApplyResult {
        behavior: candidate,
        diff: diff_complete_snapshots(&before, &after)
            .map_err(|error| failure(error.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before)
            .map_err(|error| failure(error.to_string()))?,
    })
}
/// Exact target availability without serializing unrelated author records. The
/// declaration lists below are the same slices used by shared_behavior_snapshot;
/// node/Pin availability uses its original single-node author row projection.
pub(super) fn target_operation_available<R: Serialize, L: Serialize>(
    document: CellId,
    revision: u64,
    current: Option<(&BlueprintDefinition, &BehaviorSlot<R, L>)>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<bool, ProjectCommandError> {
    let operation = request.operation.as_str();
    if request.target == behavior_owner_ref(document) {
        return Ok(if current.is_some() {
            OWNER_ACTIONS_PRESENT
        } else {
            OWNER_ACTIONS_EMPTY
        }
        .contains(&operation));
    }
    let Some((definition, _slot)) = current else {
        return Ok(false);
    };
    if request.target == definition_ref(document, definition.id) {
        return Ok(DEFINITION_ACTIONS.contains(&operation));
    }
    if let Ok(id) = member_id::<VariableId>(&request.target, document, definition.id, "variables") {
        return Ok(definition.variables.iter().any(|v| v.id == id)
            && VARIABLE_ACTIONS.contains(&operation));
    }
    if let Ok(id) = member_id::<EventId>(&request.target, document, definition.id, "events") {
        return Ok(
            definition.events.iter().any(|v| v.id == id) && EVENT_ACTIONS.contains(&operation)
        );
    }
    if let Ok(id) = member_id::<ExportId>(&request.target, document, definition.id, "interfaces") {
        return Ok(definition.interfaces.iter().any(|v| v.id == id)
            && INTERFACE_ACTIONS.contains(&operation));
    }
    if let Ok(id) = member_id::<HandlerId>(&request.target, document, definition.id, "handlers") {
        return Ok(
            definition.handlers.iter().any(|v| v.id == id) && HANDLER_ACTIONS.contains(&operation)
        );
    }
    if let Ok(id) = member_id::<BindingId>(&request.target, document, definition.id, "bindings") {
        return Ok(definition
            .bindings
            .iter()
            .find(|v| v.id == id)
            .is_some_and(|binding| {
                if binding.kind == BindingKind::Resource {
                    RESOURCE_BINDING_ACTIONS
                } else {
                    LOCAL_BINDING_ACTIONS
                }
                .contains(&operation)
            }));
    }
    for item in &definition.graphs {
        let graph = GraphTarget::Definition {
            definition: definition.id,
            graph: item.id,
        };
        for local in &item.locals {
            if request.target
                == crate::local_authoring::local_ref(document, definition.id, item.id, local.id)
            {
                return Ok(crate::local_authoring::schema_ref()
                    .operations
                    .iter()
                    .any(|op| {
                        op.target_kinds.contains(&request.target.kind)
                            && op.action.operation == request.operation
                    }));
            }
        }
        if request.target == graph_semantic_ref(document, graph) {
            if GRAPH_BEHAVIOR_ACTIONS.contains(&operation) {
                return Ok(true);
            }
            if crate::local_authoring::schema_ref()
                .operations
                .iter()
                .any(|op| {
                    op.target_kinds.contains(&request.target.kind)
                        && op.action.operation == request.operation
                })
            {
                return Ok(true);
            }
            let editor = BlueprintEditor::new();
            let registry = host
                .semantic_registry()
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| std::borrow::Cow::Owned(BlueprintNodeRegistry::new()));
            let row = BlueprintSemanticAdapter::new_for_graph(
                document, graph, revision, &editor, &registry,
            )
            .complete_snapshot();
            return Ok(row.nodes.iter().any(|n| {
                n.reference == request.target
                    && !n.state.read_only
                    && n.affordances
                        .iter()
                        .any(|a| a.operation == request.operation)
            }));
        }
        let node_id = parse_node_target(&request.target)
            .map(|(owner, target, id)| (owner, target, id))
            .or_else(|| {
                parse_pin_target(&request.target).map(|(owner, target, id, _)| (owner, target, id))
            });
        if let Some((owner, target, id)) = node_id {
            if owner != document || target != graph {
                continue;
            }
            let Some(author) = item.data.nodes.iter().find(|n| n.id == id) else {
                return Ok(false);
            };
            let editor = crate::author_signature::target_editor(
                author,
                item.data.presentation.nodes.get(&id),
            );
            let registry = host
                .semantic_registry()
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| std::borrow::Cow::Owned(BlueprintNodeRegistry::new()));
            let rows = BlueprintSemanticAdapter::new_for_graph(
                document, graph, revision, &editor, &registry,
            )
            .author_node_family_snapshot(definition, author)
            .ok_or_else(|| failure("target author row projection differs"))?;
            return Ok(rows.nodes.iter().any(|n| {
                n.reference == request.target
                    && !n.state.read_only
                    && n.affordances
                        .iter()
                        .any(|a| a.operation == request.operation)
            }));
        }
    }
    Ok(false)
}

/// Confirmed local author mutation. Current rich snapshot callers use the same
/// candidate kernel; this entry emits no document-wide query or Diff projection.
pub(crate) fn mutate_behavior_parts_with_sources<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    revision: u64,
    current: Option<(&BlueprintDefinition, &BehaviorSlot<R, L>)>,
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
    host: &impl BehaviorHost<R, L>,
) -> Result<Option<EmbeddedBehavior<R, L>>, ProjectCommandError> {
    let context = author_identity::current_context()
        .ok_or_else(|| failure("confirmed behavior mutation needs original Project source"))?;
    if context.asset().into_raw() != document
        || request.expected_revision != Some(revision)
        || request.dry_run
    {
        return Err(failure(
            "confirmed behavior mutation source owner/revision differs",
        ));
    }
    if matches!(
        request.operation.as_str(),
        "behavior.source_set"
            | "behavior.extract_shared"
            | "blueprint.fragment_paste"
            | "blueprint.nodes_duplicate"
            | "blueprint.node_clone"
            | "behavior.type_create"
            | "behavior.type_set"
            | "behavior.type_delete"
            | "behavior.import_create"
            | "behavior.import_refresh"
            | "behavior.import_remove"
            | "blueprint.library_call_rebind"
            | "behavior.resource_bind"
    ) {
        return Err(failure(
            "operation is outside the local confirmed behavior mutation profile",
        ));
    }
    cell_project::validate_domain_request(behavior_operation_schema_ref(), request)?;
    crate::function_library::validate_request_source(request, descriptors)?;
    if let Some((definition, slot)) = current {
        validate_behavior_parts(definition, slot, host)?;
    }
    if !target_operation_available(document, revision, current, request, host)? {
        return Err(failure(
            "behavior operation is unavailable for the complete current target",
        ));
    }
    let birth = crate::property_pin_birth::PropertyPinBirth::from_context(
        db::AssetId::from_raw(document),
        &context,
    )?;
    let candidate = mutate_behavior_candidate(
        document,
        current,
        request,
        host,
        descriptors,
        crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(Some(&birth)),
    )?;
    if let Some(candidate) = &candidate {
        validate_behavior(document, candidate, host)?;
    }
    Ok(candidate)
}

/// Bodies for append-only declaration commands. Both the original full
/// mutator and the indexed writer use this parser and identical birth order.
pub(crate) enum AppendedDeclaration {
    Graph(GraphId, String),
    Variable(VariableDeclaration),
    Event(EventDeclaration),
    Binding(BindingDeclaration),
}
pub(crate) fn appended_declaration(
    types: &BlueprintDefinition,
    request: &SemanticActionRequest,
) -> Result<AppendedDeclaration, ProjectCommandError> {
    let label = || required_text(request, "behavior.name").map(str::to_owned);
    Ok(match request.operation.as_str() {
        "behavior.graph_create" => {
            AppendedDeclaration::Graph(author_identity::fresh("behavior"), label()?)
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
            types
                .normalize_author_value(&mut default, ty, Default::default())
                .map_err(definition_error)?;
            AppendedDeclaration::Variable(VariableDeclaration {
                id: author_identity::fresh("behavior"),
                name: label()?,
                data_type: ty,
                default,
            })
        }
        "behavior.event_create" => {
            let parameters = ports(request, "behavior.inputs", &[])?;
            AppendedDeclaration::Event(EventDeclaration {
                host_event: None,
                entry: None,
                id: author_identity::fresh("behavior"),
                name: label()?,
                parameters,
            })
        }
        "behavior.binding_create" => {
            let kind = match required_text(request, "behavior.kind")? {
                "resource" => BindingKind::Resource,
                "local_target" => BindingKind::LocalTarget,
                _ => return Err(failure("binding kind must be resource or local_target")),
            };
            AppendedDeclaration::Binding(BindingDeclaration {
                id: author_identity::fresh("behavior"),
                name: label()?,
                kind,
            })
        }
        _ => return Err(failure("unknown append declaration operation")),
    })
}
pub(crate) fn fresh_callable(
    request: &SemanticActionRequest,
) -> Result<InterfaceDeclaration, ProjectCommandError> {
    let export = author_identity::fresh("behavior");
    let graph = author_identity::fresh("behavior");
    let name = required_text(request, "behavior.name")?.to_owned();
    let kind = if request.operation.as_str() == "behavior.task_create" {
        InterfaceKind::Task
    } else {
        InterfaceKind::Function
    };
    let inputs = ports(request, "behavior.inputs", &[])?;
    let outputs = ports(request, "behavior.outputs", &[])?;
    Ok(InterfaceDeclaration {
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
    })
}
pub(crate) fn interface_value<'a>(
    document: CellId,
    definition_id: DefinitionId,
    request: &SemanticActionRequest,
    get_interface: impl Fn(ExportId) -> Option<&'a InterfaceDeclaration>,
    variable_type: impl Fn(VariableId) -> Result<PinType, ProjectCommandError>,
) -> Result<InterfaceDeclaration, ProjectCommandError> {
    let mut export = if request.operation.as_str() == "behavior.interface_create" {
        InterfaceDeclaration {
            id: author_identity::fresh("behavior"),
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
        let id = member_id::<ExportId>(&request.target, document, definition_id, "interfaces")?;
        get_interface(id)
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
        let id = export
            .variable
            .ok_or_else(|| failure("Property mode requires a bound typed variable"))?;
        let ty = variable_type(id)?;
        match mode.unwrap_or("read_write") {
            "read_only" => {}
            "read_write" => export.inputs.push(PortDeclaration {
                id: author_identity::fresh("behavior"),
                name: "value".into(),
                data_type: ty,
            }),
            _ => return Err(failure("mode must be read_only or read_write")),
        }
        export.outputs.push(PortDeclaration {
            id: author_identity::fresh("behavior"),
            name: "value".into(),
            data_type: ty,
        });
    }
    Ok(export)
}
pub(crate) fn variable_value(
    definition: &BlueprintDefinition,
    request: &SemanticActionRequest,
    before: &VariableDeclaration,
) -> Result<VariableDeclaration, ProjectCommandError> {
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
        .unwrap_or_else(|| convert_author_default(&before.default, before.data_type, next_type))?;
    if request.arguments.contains_key(&name("behavior.value")) || next_type != before.data_type {
        definition
            .normalize_author_value(&mut next_default, next_type, Default::default())
            .map_err(definition_error)?;
    }
    next_default
                    .validate_type(next_type)
                    .map_err(|error| failure(format!(
                        "NeedsRebind: variable default does not match the requested type; original declaration remains unchanged ({error})"
                    )))?;
    Ok(VariableDeclaration {
        id: before.id,
        name: optional_text(request, "behavior.name")?
            .unwrap_or(&before.name)
            .into(),
        data_type: next_type,
        default: next_default,
    })
}
pub(super) fn mutate_behavior_candidate<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    current: Option<(&BlueprintDefinition, &BehaviorSlot<R, L>)>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<Option<EmbeddedBehavior<R, L>>, ProjectCommandError> {
    let mut candidate = current.map(|(definition, slot)| EmbeddedBehavior {
        definition: definition.clone(),
        slot: slot.clone(),
    });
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
            apply_content_request(document, behavior, request, host, descriptors, pin_identity)?;
        }
    }
    Ok(candidate)
}

pub(super) fn bind_event_handler<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let (extra, handler) = bind_event_plan(
        document,
        behavior.definition.id,
        behavior.definition.main_event_graph,
        request,
        host,
        behavior.definition.handlers.iter(),
        |id| behavior.definition.handlers.iter().find(|h| h.id == id),
        |id| behavior.definition.events.iter().find(|e| e.id == id),
        |id| behavior.slot.targets.get(&id),
    )?;
    if let Some((b, local)) = extra {
        behavior.slot.targets.insert(b.id, local);
        behavior.definition.bindings.push(b);
    }
    behavior.definition.handlers.push(handler);
    Ok(())
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn bind_event_plan<'a, R, L: Serialize + 'a>(
    document: CellId,
    definition_id: DefinitionId,
    main_graph: Option<GraphId>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    mut handlers: impl Iterator<Item = &'a EventHandlerDeclaration>,
    get_handler: impl Fn(HandlerId) -> Option<&'a EventHandlerDeclaration>,
    get_event: impl Fn(EventId) -> Option<&'a EventDeclaration>,
    get_target: impl Fn(BindingId) -> Option<&'a L>,
) -> Result<(Option<(BindingDeclaration, L)>, EventHandlerDeclaration), ProjectCommandError> {
    let host_event = required_text(request, "behavior.host_event")?;
    let original = if let Some(reference) = reference_argument(request, "behavior.handler")? {
        if reference_argument(request, "behavior.event")?.is_some()
            || reference_argument(request, "behavior.entry")?.is_some()
        {
            return Err(failure(
                "choose one existing handler or one retained event/entry pair",
            ));
        }
        let id = member_id(reference, document, definition_id, "handlers")?;
        let original = get_handler(id)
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
        let event_id = member_id(event_ref, document, definition_id, "events")?;
        let event = get_event(event_id).ok_or_else(|| failure("event is stale"))?;
        let Some((owner, GraphTarget::Definition { definition, graph }, entry)) =
            crate::parse_node_target(entry_ref)
        else {
            return Err(failure("complete entry identity required"));
        };
        if owner != document
            || definition != definition_id
            || main_graph != Some(graph)
            || event.entry != Some(entry)
            || event.host_event.as_deref() != Some(host_event)
        {
            return Err(failure(
                "retained event/entry/host provenance does not match",
            ));
        }
        EventHandlerDeclaration {
            id: author_identity::fresh("behavior"),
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
    let event = get_event(original.event).ok_or_else(|| failure("event is missing"))?;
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
    let duplicate = handlers.any(|handler| {
        if handler.host_event != host_event {
            return false;
        }
        if let Some(binding) = abstract_binding {
            return handler.target == Some(binding);
        }
        handler
            .target
            .and_then(&get_target)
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
    let mut extra = None;
    let target = if let Some(binding) = abstract_binding {
        Some(binding)
    } else if let Some(local) = local {
        let binding = author_identity::fresh("behavior");
        extra = Some((
            BindingDeclaration {
                id: binding,
                name: format!("{} target", event.name),
                kind: BindingKind::LocalTarget,
            },
            local,
        ));
        Some(binding)
    } else {
        None
    };
    Ok((
        extra,
        EventHandlerDeclaration {
            id: author_identity::fresh("behavior"),
            target,
            ..original
        },
    ))
}
pub(crate) struct EnsureEventInput<L> {
    pub(crate) event_id: EventId,
    pub(crate) event_name: String,
    pub(crate) host_event: String,
    pub(crate) specs: Vec<EventParameterSpec>,
    pub(crate) target: Option<L>,
    pub(crate) abstract_binding: Option<BindingId>,
    pub(crate) custom: bool,
}
pub(crate) fn ensure_input<'a, R, L>(
    document: CellId,
    definition_id: DefinitionId,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    event_lookup: impl Fn(EventId) -> Option<&'a EventDeclaration>,
) -> Result<EnsureEventInput<L>, ProjectCommandError> {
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
        let id = member_id(custom, document, definition_id, "events")?;
        let event = event_lookup(id).ok_or_else(|| failure("custom event does not exist"))?;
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
            author_identity::fresh("behavior"),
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
    Ok(EnsureEventInput {
        event_id,
        event_name,
        host_event,
        specs,
        target,
        abstract_binding,
        custom: custom.is_some(),
    })
}
pub(super) fn ensure_event_handler<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let EnsureEventInput {
        event_id,
        event_name,
        host_event,
        specs,
        target,
        abstract_binding,
        custom,
    } = ensure_input(document, behavior.definition.id, request, host, |id| {
        behavior.definition.events.iter().find(|e| e.id == id)
    })?;
    if let Some(existing) = behavior.definition.handlers.iter().find(|handler| {
        handler.host_event == host_event
            && (custom && handler.event == event_id
                || abstract_binding.is_some() && handler.target == abstract_binding
                || !custom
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
    let handler_id: HandlerId = author_identity::fresh("behavior");
    let graph: GraphId = behavior
        .definition
        .main_event_graph
        .unwrap_or_else(|| author_identity::fresh("behavior"));
    if behavior.definition.main_event_graph.is_none() {
        behavior.definition.graphs.push(GraphDefinition {
            id: graph,
            name: "主事件图".into(),
            locals: Vec::new(),
            data: GraphData::default(),
        });
        behavior.definition.main_event_graph = Some(graph);
    }
    let entry: NodeId = author_identity::fresh("behavior");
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
        let id = author_identity::fresh("behavior");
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
        crate::author_signature::configure_node_checked_in_candidate(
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
pub(super) fn add_partial_transform<R, L>(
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
    let binding = author_identity::fresh("behavior");
    let target_id = author_identity::fresh("behavior");
    let query_id = author_identity::fresh("behavior");
    let value_id = author_identity::fresh("behavior");
    let set_id = author_identity::fresh("behavior");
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
        crate::author_signature::configure_node_checked_in_candidate(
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
pub(super) fn add_widget_getter<R, L>(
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
    let (binding, target) = reuse.unwrap_or_else(|| {
        (
            author_identity::fresh("behavior"),
            author_identity::fresh("behavior"),
        )
    });
    let query = author_identity::fresh("behavior");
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
        crate::author_signature::configure_node_checked_in_candidate(
            &mut behavior.definition,
            graph,
            target,
            NodeProperty::Binding(Some(binding)),
            specs,
        )?;
    }
    crate::author_signature::configure_node_checked_in_candidate(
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

pub(crate) fn optional_node_position(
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

pub(super) fn parse_visibility(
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
