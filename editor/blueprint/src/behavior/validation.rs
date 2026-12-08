//! 嵌入行为（`EmbeddedBehavior`）与宿主/处理器/库节点目标的校验及资源引用解析。

use super::*;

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
    validate_behavior_host(definition, slot, host)
}

/// Complete authority and Slot validation precede this host-specific pass.
pub(crate) fn validate_behavior_host<R, L>(
    definition: &BlueprintDefinition,
    slot: &BehaviorSlot<R, L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    let specs = crate::program_compiler::host_signatures_for_definition(
        definition,
        &host.host_operation_specs(),
    )
    .map_err(|e| failure(e.to_string()))?;
    for graph in &definition.graphs {
        for node in &graph.data.nodes {
            validate_library_node_target(
                definition,
                node,
                |id| slot.resources.get(&id),
                |id| slot.targets.get(&id),
                host,
            )?;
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
        let event = definition
            .events
            .iter()
            .find(|event| event.id == handler.event)
            .ok_or_else(|| failure("handler event is missing"))?;
        validate_handler_host(event, handler, slot, host)?;
    }
    Ok(())
}

/// Immutable library/import declarations and one actual selected call are
/// enough to validate its current host binding; both ordinary and indexed
/// candidates consume this same rule.
pub(crate) fn validate_library_node_target<'a, R: 'a, L: 'a>(
    definition: &BlueprintDefinition,
    node: &NodeData,
    resource: impl Fn(BindingId) -> Option<&'a R>,
    local: impl Fn(BindingId) -> Option<&'a L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    if let NodeProperty::LibraryCall(call) = &node.property
        && !call.is_unselected()
    {
        let (_, spec, _) = definition
            .library_callable(call)
            .map_err(definition_error)?;
        if let Some(blueprint_definition::LibraryContextTarget::PublicInterface { import }) =
            call.context_target
        {
            let declaration = definition
                .imports
                .iter()
                .find(|candidate| candidate.id == import)
                .ok_or_else(|| failure("public library context import missing"))?;
            if !host.is_ui_resource_binding(declaration.binding, resource(declaration.binding)) {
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
                && host.library_host_kind() != Some(blueprint_definition::LibraryHostKind::Scene)
            {
                return Err(failure(
                    "Animator library context requires a Scene endpoint",
                ));
            }
            if let Some(blueprint_definition::LibraryContextTarget::Binding { binding }) =
                call.context_target
            {
                let abstract_target = host.abstract_local(binding)?;
                match local(binding).or(abstract_target.as_ref()) {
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
    Ok(())
}

/// The original target-only Host contract, shared with a local structural candidate.
pub(crate) fn validate_handler_host<R, L>(
    event: &EventDeclaration,
    handler: &EventHandlerDeclaration,
    slot: &BehaviorSlot<R, L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    validate_handler_target(
        event,
        handler,
        handler.target.and_then(|id| slot.targets.get(&id)),
        host,
    )
}
pub(crate) fn validate_handler_target<R, L>(
    event: &EventDeclaration,
    handler: &EventHandlerDeclaration,
    bound: Option<&L>,
    host: &impl BehaviorHost<R, L>,
) -> Result<(), ProjectCommandError> {
    if event.id != handler.event {
        return Err(failure("handler event is missing"));
    }
    if handler.host_event == "behavior.custom" {
        if handler.target.is_some() {
            return Err(failure("custom event cannot bind arbitrary host target"));
        }
        return Ok(());
    }
    let abstract_target = handler
        .target
        .map(|id| host.abstract_local(id))
        .transpose()?
        .flatten();
    let target = bound.or(abstract_target.as_ref());
    if handler.target.is_some() && target.is_none() {
        return host.validate_unbound_event(&handler.host_event, &event.parameters);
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

