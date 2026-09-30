//! Schema 4 program adapter helpers. Old format dispatch remains in project_adapter.
use crate::*;
use cell_project::*;
use cell_semantics::*;
use db::AssetId;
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
pub fn snapshot(
    asset: AssetId,
    revision: u64,
    document: &BlueprintProgramDocument,
    source: Option<&attachment_resolution::ResolvedAttachment>,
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
        &StandaloneBehaviorHost,
    )?;
    for node in &mut snapshot.nodes {
        node.affordances
            .retain(|a| a.operation.as_str() != "behavior.remove");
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
    root.properties.insert(
        "blueprint.legacy_view".parse().unwrap(),
        readonly(SemanticValue::Text(
            serde_json::to_string(&document.legacy_view).map_err(|e| fail(e.to_string()))?,
        )),
    );
    snapshot.canonicalize();
    Ok(snapshot)
}
pub fn query(
    project: db::ProjectId,
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    descriptors: &ProjectDomainDescriptors,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let document = decode_program(bytes)?;
    let source = resolve(&document, descriptors)?;
    let definition = source
        .as_ref()
        .map(|s| &s.definition)
        .or_else(|| document.attachment.inline_definition())
        .unwrap();
    let mut result = snapshot(asset, revision, &document, source.as_ref())?;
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
        attachment_authoring::enrich_attachment_slot_types(
            &mut result,
            asset.into_raw(),
            document.attachment.slot_id,
            &source.definition,
        );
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
    if request.operation.as_str() == "behavior.remove" {
        return Err(fail("standalone program cannot remove its attachment"));
    }
    let mut document = decode_program(bytes)?;
    let oldsource = resolve(&document, descriptors)?;
    let before = snapshot(asset, revision, &document, oldsource.as_ref())?;
    if request.operation.as_str() == "behavior.main_event_graph_normalize"
        && let Some(definition) = document.attachment.inline_definition_mut()
        && !definition
            .handlers
            .iter()
            .any(|handler| handler.host_event == "blueprint.ready" && handler.target.is_none())
        && !definition
            .handlers
            .iter()
            .any(|handler| handler.graph == document.main_graph)
        && !definition
            .interfaces
            .iter()
            .any(|interface| interface.graph == Some(document.main_graph))
    {
        let entries: Vec<_> = definition
            .graph(document.main_graph)
            .unwrap()
            .nodes
            .iter()
            .filter(|node| node.enabled && node.template == NodeTemplate::BeginPlay)
            .map(|node| node.id)
            .collect();
        if let [entry] = entries.as_slice() {
            // Preserve the exact legacy startup rule before adding any handlers
            // to its graph. New declarations and the conversion publish together.
            use cell_id::IdGeneratorExt;
            let event = cell_id::SystemIdGenerator.generate();
            definition.events.push(EventDeclaration {
                host_event: None,
                entry: None,
                id: event,
                name: "Blueprint ready".into(),
                parameters: Vec::new(),
            });
            definition.handlers.push(EventHandlerDeclaration {
                id: cell_id::SystemIdGenerator.generate(),
                event,
                graph: document.main_graph,
                entry: *entry,
                target: None,
                host_event: "blueprint.ready".into(),
            });
        }
    }
    let result = attachment_authoring::apply_attachment_request_with_sources(
        asset.into_raw(),
        revision,
        Some(&document.attachment),
        request,
        descriptors,
        &StandaloneBehaviorHost,
        Clone::clone,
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
            && !matches!(
                request.operation.as_str(),
                "behavior.source_set" | "behavior.main_event_graph_normalize"
            )
        {
            return Err(fail(
                "program main graph differs from the definition event canvas; explicitly rebind the source",
            ));
        }
        if document.main_graph != main {
            document.legacy_view = None;
        }
        document.main_graph = main;
    } else if definition.graph(document.main_graph).is_none() {
        document.main_graph = definition
            .graphs
            .first()
            .ok_or_else(|| fail("program requires main graph"))?
            .id;
        document.legacy_view = None;
    }
    let after = snapshot(
        asset,
        revision
            .checked_add(1)
            .ok_or_else(|| fail("revision exhausted"))?,
        &document,
        source.as_ref(),
    )?;
    Ok(ProjectDomainApplyResult {
        bytes: encode_program(&document)?,
        diff: diff_complete_snapshots(&before, &after).map_err(|e| fail(e.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before).map_err(|e| fail(e.to_string()))?,
    })
}
pub fn source_requirements(
    bytes: &[u8],
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let document = decode_program(bytes)?;
    attachment_resolution::attachment_source_requirements(
        &document.attachment,
        descriptors,
        Clone::clone,
    )
}
pub fn relations(
    bytes: &[u8],
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let document = decode_program(bytes)?;
    let requirement = source_requirements(bytes, descriptors)?;
    if requirement != ProjectDomainRelationCheck::Complete {
        return Ok(requirement);
    }
    let source = resolve(&document, descriptors)?;
    let definition = source
        .as_ref()
        .map(|s| &s.definition)
        .or_else(|| document.attachment.inline_definition())
        .unwrap();
    behavior::validate_behavior_parts(
        definition,
        &document.attachment.slot,
        &StandaloneBehaviorHost,
    )?;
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
pub fn references(bytes: &[u8]) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
    let document = decode_program(bytes)?;
    let mut references: Vec<_> = document.attachment.slot.resources.into_values().collect();
    if let BehaviorSource::Shared { resource, .. } = document.attachment.source {
        references.push(resource);
    }
    Ok(references)
}
pub fn empty(asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
    encode_program(&BlueprintProgramDocument::from_legacy(
        definition_document::empty_definition(asset.into_raw()),
        cell_id::NamespacedIdGenerator::new(asset.into_raw())
            .derive("behavior/schema4/default-slot"),
    )?)
}
pub fn empty_in_main_event_mode(asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = BlueprintProgramDocument::from_legacy(
        definition_document::empty_definition(asset.into_raw()),
        cell_id::NamespacedIdGenerator::new(asset.into_raw())
            .derive("behavior/schema4/default-slot"),
    )?;
    document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .main_event_graph = Some(document.main_graph);
    encode_program(&document)
}
pub fn migrate(
    asset: AssetId,
    bytes: &[u8],
) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
    let schema: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| fail(e.to_string()))?;
    if schema["schema_version"] == 4 {
        decode_program(bytes)?;
        return Ok(None);
    }
    let old = if schema["schema_version"] == 3 {
        decode_definition(bytes)?
    } else {
        let step = BlueprintProjectAdapter::public_interface_authoring()
            .migrate_document(asset, bytes)?
            .ok_or_else(|| fail("migration unsupported"))?;
        return migrate(asset, &step.bytes).map(|result| {
            result.map(|mut r| {
                r.from_schema = step.from_schema;
                r.identity_map.extend(step.identity_map);
                r
            })
        });
    };
    let slot = cell_id::NamespacedIdGenerator::new(asset.into_raw())
        .derive("behavior/migration/schema4/slot");
    let program = BlueprintProgramDocument::from_legacy(old, slot)?;
    Ok(Some(ProjectDomainMigration {
        from_schema: 3,
        to_schema: 4,
        bytes: encode_program(&program)?,
        identity_map: Default::default(),
    }))
}
pub fn duplicate(
    destination: AssetId,
    bytes: &[u8],
    identities: &ProjectDocumentIdentityMap,
) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = decode_program(bytes)?;
    let map_resource=|reference:&ProjectDomainAssetReference|->Result<ProjectDomainAssetReference,ProjectCommandError>{let identity=identities.remap(ImportAssetIdentity{asset:reference.asset,revision:reference.pinned_revision})?;Ok(ProjectDomainAssetReference{asset:identity.asset,pinned_revision:identity.revision,expected_kind:reference.expected_kind.clone()})};
    match &document.attachment.source {
        BehaviorSource::Inline { definition } => {
            let map = BehaviorIdentityMap::for_namespace(destination.into_raw(), definition)
                .map_err(|e| fail(e.to_string()))?;
            let legacy = EmbeddedBehavior {
                definition: definition.clone(),
                slot: document.attachment.slot.clone(),
            };
            let mut result = behavior::remap_embedded_behavior(
                &legacy,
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
                &map_resource,
                |local| match *local {},
            )?;
        }
    }
    encode_program(&document)
}

pub fn duplicate_with_sources(
    destination: AssetId,
    bytes: &[u8],
    identities: &ProjectDocumentIdentityMap,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = decode_program(bytes)?;
    let BehaviorSource::Shared { resource, .. } = &document.attachment.source else {
        return duplicate(destination, bytes, identities);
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
    encode_program(&document)
}
