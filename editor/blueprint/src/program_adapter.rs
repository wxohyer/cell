//! Current Blueprint program adapter helpers; project_adapter selects no former codec.
use crate::*;
use cell_project::*;
use cell_semantics::*;
use db::AssetId;
#[path = "incremental_adapter.rs"]
pub(crate) mod incremental;
fn fail(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn resolve(
    document: &BlueprintProgramDocument,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Option<attachment_resolution::ResolvedAttachment>, ProjectCommandError> {
    if document.attachment.inline_definition().is_some() {
        Ok(None)
    } else {
        attachment_resolution::resolve_attachment_definition(
            &document.attachment,
            descriptors,
            Clone::clone,
        )
        .map(Some)
    }
}
#[cfg(test)]
pub fn snapshot(
    asset: AssetId,
    revision: u64,
    document: &BlueprintProgramDocument,
    source: Option<&attachment_resolution::ResolvedAttachment>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    snapshot_with_host(asset, revision, document, source, &StandaloneBehaviorHost)
}
pub(crate) fn snapshot_with_host(
    asset: AssetId,
    revision: u64,
    document: &BlueprintProgramDocument,
    source: Option<&attachment_resolution::ResolvedAttachment>,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let resolved = source.map(|s| attachment_authoring::ResolvedAttachmentDefinition {
        document: s.document,
        definition: &s.definition,
    });
    let mut snapshot = attachment_authoring::shared_attachment_snapshot(
        asset.into_raw(),
        revision,
        Some(&document.attachment),
        resolved,
        host,
    )?;
    for node in &mut snapshot.nodes {
        node.affordances
            .retain(|a| a.operation.as_str() != "behavior.remove");
    }
    if let Some(definition) = document.attachment.inline_definition() {
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: document.main_graph,
        };
        let events = definition
            .events
            .iter()
            .map(|event| (event.id, event))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut input_rows = std::collections::BTreeMap::<_, Vec<_>>::new();
        for handler in definition
            .handlers
            .iter()
            .filter(|handler| handler.graph == document.main_graph)
        {
            let event = events
                .get(&handler.event)
                .and_then(|event| BlueprintInputEvent::from_declarations(handler, event));
            input_rows.entry(handler.entry).or_default().push(event);
        }
        let input_nodes = definition
            .graph(document.main_graph)
            .into_iter()
            .flat_map(|graph| &graph.nodes)
            .filter_map(|node| {
                BlueprintInputEvent::from_entry_bindings(
                    node.template,
                    input_rows.remove(&node.id)?,
                )
                .map(|_| node.id)
            })
            .collect::<std::collections::BTreeSet<_>>();
        let graph_ref = graph_semantic_ref(asset.into_raw(), target);
        let can_create = !definition
            .interfaces
            .iter()
            .any(|interface| interface.graph == Some(document.main_graph));
        for row in &mut snapshot.nodes {
            if row.reference == graph_ref && can_create {
                add_program_input_affordance(row, INPUT_EVENT_CREATE_ACTION);
                add_program_input_affordance(row, "blueprint.key_event_create");
            } else if parse_node_target(&row.reference).is_some_and(|(owner, graph, node)| {
                owner == asset.into_raw() && graph == target && input_nodes.contains(&node)
            }) {
                add_program_input_rebind_affordances(row);
            }
        }
    }
    let root = snapshot
        .nodes
        .iter_mut()
        .find(|n| n.reference == behavior::behavior_owner_ref(asset.into_raw()))
        .unwrap();
    let readonly = |value| SemanticProperty {
        value,
        mutable: false,
        sensitive: false,
    };
    root.properties.insert(
        "blueprint.main_graph".parse().unwrap(),
        readonly(SemanticValue::Text(document.main_graph.to_string())),
    );
    snapshot.canonicalize();
    Ok(snapshot)
}

pub(crate) fn add_program_input_rebind_affordances(row: &mut SemanticNode) {
    add_program_input_affordance(row, "blueprint.key_event_set_input");
    add_program_input_affordance(row, KEY_EVENT_SET_MODIFIERS_ACTION);
}

fn add_program_input_affordance(row: &mut SemanticNode, operation: &str) {
    let schema = crate::schema_environment::schema(
        crate::action_schema_source::ActionSchemaFlavor::CurrentProject,
    );
    if let Some(entry) = schema
        .operations
        .iter()
        .find(|entry| entry.action.operation.as_str() == operation)
    {
        row.affordances.push(entry.action.clone());
    }
}
pub(crate) fn query_with_host(
    project: db::ProjectId,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    descriptors: &ProjectDomainDescriptors,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let document = crate::program_document::decode_program_with_host(bytes, host)?;
    query_document_with_host(project, asset, &document, revision, descriptors, host)
}

pub(crate) fn query_document_with_host(
    project: db::ProjectId,
    asset: AssetId,
    document: &BlueprintProgramDocument,
    revision: u64,
    descriptors: &ProjectDomainDescriptors,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let source = resolve(document, descriptors)?;
    let definition = source
        .as_ref()
        .map(|s| &s.definition)
        .or_else(|| document.attachment.inline_definition())
        .unwrap();
    let mut result = snapshot_with_host(asset, revision, document, source.as_ref(), host)?;
    public_interface::enrich_attachment_public_interface_query(
        &mut result,
        project.into_raw(),
        asset.into_raw(),
        &document.attachment,
        definition,
        source
            .as_ref()
            .and_then(|s| s.declaration_source)
            .unwrap_or(DeclarationSource {
                project: project.into_raw(),
                asset: asset.into_raw(),
                definition: definition.id,
                pinned_revision: None,
            }),
    );
    if let Some(source) = &source {
        if let Some(requirements) = &source.requirements {
            attachment_authoring::enrich_attachment_slot_requirements(
                &mut result,
                asset.into_raw(),
                document.attachment.slot_id,
                requirements,
            );
        }
    }
    behavior::prune_behavior_snapshot_for_query(&mut result);
    Ok(result)
}
pub fn apply(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    apply_with_pin_identity(
        asset,
        bytes,
        revision,
        request,
        descriptors,
        crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(None),
    )
}
pub(crate) fn apply_with_pin_identity(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: &ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    apply_with_host(
        asset,
        bytes,
        revision,
        request,
        descriptors,
        pin_identity,
        &StandaloneBehaviorHost,
    )
}
pub(crate) fn apply_with_host(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: &ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    if request.operation.as_str() == "behavior.remove" {
        return Err(fail("standalone program cannot remove its attachment"));
    }
    let mut document = crate::program_document::decode_program_with_host(bytes, host)?;
    // Exhaustive Program fields make additions an explicit no-op proof review.
    let BlueprintProgramDocument {
        schema_id,
        schema_version,
        attachment: _,
        main_graph,
    } = &document;
    let old_schema = schema_id == crate::program_document::BLUEPRINT_PROGRAM_SCHEMA_ID;
    let old_version = *schema_version;
    let old_main = *main_graph;
    let old_slot = document.attachment.slot_id;
    let oldsource = resolve(&document, descriptors)?;
    let before = snapshot_with_host(asset, revision, &document, oldsource.as_ref(), host)?;
    let result = attachment_authoring::apply_attachment_request_with_sources_and_pin_identity(
        asset.into_raw(),
        revision,
        Some(&document.attachment),
        request,
        descriptors,
        host,
        Clone::clone,
        pin_identity,
    )?;
    document.attachment = result
        .attachment
        .ok_or_else(|| fail("standalone attachment required"))?;
    let source = resolve(&document, descriptors)?;
    let definition = source
        .as_ref()
        .map(|s| &s.definition)
        .or_else(|| document.attachment.inline_definition())
        .unwrap();
    if let Some(main) = definition.main_event_graph {
        if document.main_graph != main
            && !matches!(request.operation.as_str(), "behavior.source_set")
        {
            return Err(fail(
                "program main graph differs from the definition event canvas; explicitly rebind the source",
            ));
        }
        document.main_graph = main;
    } else if definition.graph(document.main_graph).is_none() {
        document.main_graph = definition
            .graphs
            .first()
            .ok_or_else(|| fail("program requires main graph"))?
            .id;
    }
    let mut after = snapshot_with_host(
        asset,
        if pin_identity.defers_revision(request) {
            revision
        } else {
            revision
                .checked_add(1)
                .ok_or_else(|| fail("revision exhausted"))?
        },
        &document,
        source.as_ref(),
        host,
    )?;
    if pin_identity.defers_revision(request) {
        fn record(
            snapshot: &SemanticSnapshot,
            asset: AssetId,
            slot: crate::BehaviorSlotId,
        ) -> Result<&str, ProjectCommandError> {
            let target = crate::attachment_authoring::attachment_ref(asset.into_raw(), slot);
            let index = snapshot
                .nodes
                .binary_search_by(|node| node.reference.cmp(&target))
                .map_err(|_| fail("complete Program attachment identity missing"))?;
            if index
                .checked_sub(1)
                .is_some_and(|i| snapshot.nodes[i].reference == target)
                || snapshot
                    .nodes
                    .get(index + 1)
                    .is_some_and(|node| node.reference == target)
            {
                return Err(fail("duplicate Program attachment identity"));
            }
            let row = &snapshot.nodes[index];
            let value = row
                .properties
                .iter()
                .find(|(key, _)| key.as_str() == "behavior.attachment_record")
                .map(|(_, property)| &property.value);
            let Some(SemanticValue::Text(record)) = value else {
                return Err(fail("complete Program attachment record missing"));
            };
            Ok(record)
        }
        let BlueprintProgramDocument {
            schema_id,
            schema_version,
            attachment: _,
            main_graph,
        } = &document;
        let unchanged = old_schema
            && schema_id == crate::program_document::BLUEPRINT_PROGRAM_SCHEMA_ID
            && *schema_version == old_version
            && *main_graph == old_main
            && record(&before, asset, old_slot)?
                == record(&after, asset, document.attachment.slot_id)?;
        after.revision = if unchanged {
            revision
        } else {
            revision
                .checked_add(1)
                .ok_or_else(|| fail("revision exhausted"))?
        };
    }
    Ok(ProjectDomainApplyResult {
        bytes: crate::program_document::encode_program_with_host(&document, host)?,
        diff: diff_complete_snapshots(&before, &after).map_err(|e| fail(e.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before).map_err(|e| fail(e.to_string()))?,
    })
}
/// The resource route uses the same borrowed creation plan as NodeInsert.
/// Core supplies the original CID/cursor and atomically installs exact deps.
pub(crate) fn create_library_call_document(
    asset: AssetId,
    mut document: BlueprintProgramDocument,
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: &ProjectDomainDescriptors,
    context: &ProjectDomainPrepareContext,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<(BlueprintProgramDocument, SemanticDiff, SemanticDiff), ProjectCommandError> {
    cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
    let (owner, GraphTarget::Definition { definition, graph }) =
        crate::parse_graph_target(&request.target)
            .ok_or_else(|| fail("library creation requires complete graph identity"))?;
    if owner != asset.into_raw()
        || context.asset() != asset
        || request.expected_revision != Some(revision)
        || request.dry_run
    {
        return Err(fail("library creation owner/context/baseline differs"));
    }
    let current = document
        .attachment
        .inline_definition()
        .ok_or_else(|| fail("library creation requires Inline Program"))?;
    if current.id != definition || current.graph(graph).is_none() {
        return Err(fail("library creation definition/graph differs"));
    }
    crate::function_library::validate_request_source(request, descriptors)?;
    let before = snapshot_with_host(asset, revision, &document, None, host)?;
    let birth = incremental::node_insert::NodeCreateBirth::from_context(context);
    crate::function_library::create_confirmed(
        document.attachment.inline_definition_mut().unwrap(),
        graph,
        request,
        &birth,
    )?;
    let after = snapshot_with_host(
        asset,
        revision
            .checked_add(1)
            .ok_or_else(|| fail("revision exhausted"))?,
        &document,
        None,
        host,
    )?;
    let diff = diff_complete_snapshots(&before, &after).map_err(|e| fail(e.to_string()))?;
    let reverse_diff = diff_complete_snapshots(&after, &before).map_err(|e| fail(e.to_string()))?;
    Ok((document, diff, reverse_diff))
}

#[allow(dead_code)]
pub(crate) fn create_library_call(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: &ProjectDomainDescriptors,
    context: &ProjectDomainPrepareContext,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    let document = crate::program_document::decode_program_with_host(bytes, host)?;
    let (document, diff, reverse_diff) = create_library_call_document(
        asset,
        document,
        revision,
        request,
        descriptors,
        context,
        host,
    )?;
    Ok(ProjectDomainApplyResult {
        bytes: crate::program_document::encode_program_with_host(&document, host)?,
        diff,
        reverse_diff,
    })
}

pub(crate) fn source_requirements_with_host(
    bytes: &[u8],
    descriptors: &ProjectDomainDescriptors,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let document = crate::program_document::decode_program_with_host(bytes, host)?;
    attachment_resolution::attachment_source_requirements(
        &document.attachment,
        descriptors,
        Clone::clone,
    )
}
pub(crate) fn relations_with_host(
    bytes: &[u8],
    descriptors: &ProjectDomainDescriptors,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let document = crate::program_document::decode_program_with_host(bytes, host)?;
    let requirement = source_requirements_with_host(bytes, descriptors, host)?;
    if requirement != ProjectDomainRelationCheck::Complete {
        return Ok(requirement);
    }
    let source = resolve(&document, descriptors)?;
    let definition = source
        .as_ref()
        .map(|s| &s.definition)
        .or_else(|| document.attachment.inline_definition())
        .unwrap();
    behavior::validate_behavior_parts(definition, &document.attachment.slot, host)?;
    if definition.graph(document.main_graph).is_none() {
        return Err(fail("resolved main graph missing"));
    }
    if definition
        .main_event_graph
        .is_some_and(|main| main != document.main_graph)
    {
        return Err(fail(
            "resolved main graph differs from the definition event canvas",
        ));
    }
    if matches!(document.attachment.source, BehaviorSource::Shared { .. }) {
        public_interface::validate_interface_imports_template_parts(
            definition,
            &document.attachment.slot,
            descriptors,
            Clone::clone,
        )
    } else {
        public_interface::validate_interface_imports_parts(
            definition,
            &document.attachment.slot,
            descriptors,
            Clone::clone,
        )
    }
}
pub(crate) fn references_with_host(
    bytes: &[u8],
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
    let document = crate::program_document::decode_program_with_host(bytes, host)?;
    let mut references = document
        .attachment
        .inline_definition()
        .map(public_interface::definition_referenced_assets)
        .unwrap_or_default();
    references.extend(document.attachment.slot.resources.into_values());
    if let BehaviorSource::Shared { resource, .. } = document.attachment.source {
        references.push(resource);
    }
    Ok(references)
}
pub fn empty(asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
    empty_with_host(asset, &StandaloneBehaviorHost)
}
pub(crate) fn empty_with_host(
    asset: AssetId,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let ids = cell_id::NamespacedIdGenerator::new(asset.into_raw());
    let mut body = behavior::deterministic_initial_behavior(asset.into_raw());
    body.definition.types = crate::math_structs::initial_types(body.definition.id);
    let main = body.definition.graphs[0].id;
    body.definition.main_event_graph = Some(main);
    let event = ids.derive("behavior/ready-event");
    let entry = ids.derive("behavior/ready-entry");
    body.definition.events.push(EventDeclaration {
        id: event,
        name: "Blueprint ready".into(),
        parameters: Vec::new(),
        host_event: Some("blueprint.ready".into()),
        entry: Some(entry),
    });
    body.definition.graphs[0]
        .data
        .push_node(NodeData::new(entry, NodeTemplate::BeginPlay), [0., 0.]);
    body.definition.handlers.push(EventHandlerDeclaration {
        id: ids.derive("behavior/ready-handler"),
        event,
        graph: main,
        entry,
        target: None,
        host_event: "blueprint.ready".into(),
    });
    crate::program_document::encode_program_with_host(
        &BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(ids.derive("behavior/default-slot"), body),
            main,
        ),
        host,
    )
}
pub(crate) fn duplicate_with_host(
    destination: AssetId,
    bytes: &[u8],
    identities: &ProjectDocumentIdentityMap,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = crate::program_document::decode_program_with_host(bytes, host)?;
    let map_resource=|reference:&ProjectDomainAssetReference|->Result<ProjectDomainAssetReference,ProjectCommandError>{let identity=identities.remap(ImportAssetIdentity{asset:reference.asset,revision:reference.pinned_revision})?;Ok(ProjectDomainAssetReference{asset:identity.asset,pinned_revision:identity.revision,expected_kind:reference.expected_kind.clone()})};
    match &document.attachment.source {
        BehaviorSource::Inline { definition } => {
            let map = BehaviorIdentityMap::for_namespace(destination.into_raw(), definition)
                .map_err(|e| fail(e.to_string()))?;
            let body = EmbeddedBehavior {
                definition: definition.as_ref().clone(),
                slot: document.attachment.slot.clone(),
            };
            let mut result = behavior::remap_embedded_behavior(
                &body,
                &map,
                &map_resource,
                |local| match *local {},
            )?;
            for value in result.slot.initial_values.values_mut() {
                public_interface::remap_imported_literal(value, &result.definition, identities)?;
            }
            public_interface::remap_interface_imports(&mut result.definition, identities)?;
            document.main_graph = map.graphs[&document.main_graph];
            document.attachment = BehaviorAttachment::from_inline(
                blueprint_definition::copied_behavior_identity(
                    destination.into_raw(),
                    "slot",
                    document.attachment.slot_id,
                ),
                result,
            );
        }
        BehaviorSource::Shared { resource, .. } => {
            if let Some(dst) = identities.assets.get(&resource.asset) {
                document.main_graph = blueprint_definition::copied_behavior_identity(
                    dst.into_raw(),
                    "graph",
                    document.main_graph,
                );
            }
            document.attachment = attachment_resolution::remap_shared_attachment(
                &document.attachment,
                destination.into_raw(),
                identities,
                |r| r.asset,
                map_resource,
                |local| match *local {},
            )?;
        }
    }
    crate::program_document::encode_program_with_host(&document, host)
}

pub(crate) fn duplicate_with_sources_and_host(
    destination: AssetId,
    bytes: &[u8],
    identities: &ProjectDocumentIdentityMap,
    descriptors: &ProjectDomainDescriptors,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = crate::program_document::decode_program_with_host(bytes, host)?;
    let BehaviorSource::Shared { resource, .. } = &document.attachment.source else {
        return duplicate_with_host(destination, bytes, identities, host);
    };
    let source = attachment_resolution::resolve_attachment_definition(
        &document.attachment,
        descriptors,
        Clone::clone,
    )?;
    if let Some(target) = identities.assets.get(&resource.asset) {
        document.main_graph = blueprint_definition::copied_behavior_identity(
            target.into_raw(),
            "graph",
            document.main_graph,
        );
    }
    document.attachment = attachment_resolution::remap_shared_attachment_with_definition(
        &document.attachment,
        &source.definition,
        destination.into_raw(),
        identities,
        |r| r.asset,
        |resource| {
            let identity = identities.remap(ImportAssetIdentity {
                asset: resource.asset,
                revision: resource.pinned_revision,
            })?;
            Ok(ProjectDomainAssetReference {
                asset: identity.asset,
                pinned_revision: identity.revision,
                expected_kind: resource.expected_kind.clone(),
            })
        },
        |local| match *local {},
    )?;
    crate::program_document::encode_program_with_host(&document, host)
}
