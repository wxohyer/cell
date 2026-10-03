//! Shared definitions are resolved from authorized descriptors; host targets remain author-local.
use crate::behavior::{SceneBehaviorHost, project_reference};
use blueprint_definition::{
    BehaviorSource, BindingRequirement, LibraryHostKind, ObjectKind, ResourceKind,
};
use cell_3d::document::{SceneBehaviorTarget, SceneComponentKind, SceneDocument};
use cell_project::{
    ProjectCommandError, ProjectDomainDescriptors, ProjectDomainRelationCheck, ProjectErrorCode,
};
use db::{AssetId, AssetKind};
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message)
}
pub(crate) fn source_requirements(
    scene: &SceneDocument,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    scene
        .attachment
        .as_ref()
        .map_or(Ok(ProjectDomainRelationCheck::Complete), |attachment| {
            blueprint_editor::attachment_resolution::attachment_source_requirements(
                attachment,
                descriptors,
                project_reference,
            )
        })
}
pub(crate) fn local_kind(
    scene: &SceneDocument,
    target: &SceneBehaviorTarget,
) -> Result<ObjectKind, ProjectCommandError> {
    scene
        .validate_behavior_target(target)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(match target {
        SceneBehaviorTarget::Entity { .. } => ObjectKind::Entity,
        SceneBehaviorTarget::Component { component, .. } => {
            if matches!(
                scene.components[component].kind,
                SceneComponentKind::Animator { .. }
            ) {
                ObjectKind::Animator
            } else {
                ObjectKind::Component
            }
        }
    })
}
pub(crate) fn resource_kind(kind: &AssetKind) -> Result<ResourceKind, ProjectCommandError> {
    Ok(match kind {
        AssetKind::Blueprint => ResourceKind::Blueprint,
        AssetKind::Scene => ResourceKind::Scene,
        AssetKind::Prefab => ResourceKind::Prefab,
        AssetKind::Model => ResourceKind::Model,
        AssetKind::Material => ResourceKind::Material,
        AssetKind::Texture => ResourceKind::Texture,
        AssetKind::Animation => ResourceKind::Animation,
        AssetKind::Custom(name) if name == "ui" => ResourceKind::Ui,
        AssetKind::Custom(name) if name == "blueprint_library" => ResourceKind::BlueprintLibrary,
        AssetKind::Custom(name) if name == "cell.effect" => ResourceKind::Effect,
        AssetKind::Custom(name) if name == "gaussian-splat" => ResourceKind::Gaussian,
        _ => return Err(invalid("unsupported behavior resource kind")),
    })
}
pub(crate) fn validate_resolved(
    asset: AssetId,
    scene: &SceneDocument,
    is_prefab: bool,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let Some(attachment) = &scene.attachment else {
        return Ok(ProjectDomainRelationCheck::Complete);
    };
    let requirement = source_requirements(scene, descriptors)?;
    if !matches!(requirement, ProjectDomainRelationCheck::Complete) {
        return Ok(requirement);
    }
    let imports = match &attachment.source {
        BehaviorSource::Inline { definition } => {
            blueprint_editor::behavior::validate_behavior_parts(
                definition,
                &attachment.slot,
                &SceneBehaviorHost {
                    asset: Some(asset),
                    scene,
                    is_prefab,
                },
            )?;
            blueprint_editor::public_interface::validate_interface_imports_parts(
                definition,
                &attachment.slot,
                descriptors,
                project_reference,
            )?
        }
        BehaviorSource::Shared { .. } => {
            let source = blueprint_editor::attachment_resolution::resolve_attachment_definition(
                attachment,
                descriptors,
                project_reference,
            )?;
            let requirements = source
                .requirements
                .as_ref()
                .ok_or_else(|| invalid("Shared source has no host requirements"))?;
            let binding_check =
                blueprint_editor::attachment_authoring::validate_attachment_binding_requirements(
                    attachment,
                    requirements,
                    descriptors,
                    &SceneBehaviorHost {
                        asset: Some(asset),
                        scene,
                        is_prefab,
                    },
                    project_reference,
                )?;
            if !matches!(binding_check, ProjectDomainRelationCheck::Complete) {
                return Ok(binding_check);
            }
            let expected = if is_prefab {
                LibraryHostKind::Prefab
            } else {
                LibraryHostKind::Scene
            };
            if requirements.host_kind != LibraryHostKind::Utility
                && requirements.host_kind != expected
            {
                return Err(invalid("Library host kind does not match the actual owner"));
            }
            for (id, requirement) in &requirements.bindings {
                match requirement {
                    BindingRequirement::Local { object_kind } => {
                        let target =
                            attachment.slot.targets.get(id).ok_or_else(|| {
                                invalid("required owner-local binding is missing")
                            })?;
                        if local_kind(scene, target)? != *object_kind {
                            return Err(invalid(
                                "owner-local target kind does not satisfy Library requirement",
                            ));
                        }
                    }
                    BindingRequirement::Resource {
                        resource_kind: expected,
                        default,
                    } => {
                        let kind = attachment
                            .slot
                            .resources
                            .get(id)
                            .map(|r| &r.kind)
                            .or_else(|| default.as_ref().and_then(|r| r.expected_kind.as_ref()))
                            .ok_or_else(|| {
                                invalid("required resource binding has no typed value or default")
                            })?;
                        if resource_kind(kind)? != *expected {
                            return Err(invalid(
                                "resource binding does not satisfy Library kind requirement",
                            ));
                        }
                    }
                }
            }
            let mut effective = attachment.slot.clone();
            for (id, requirement) in &requirements.bindings {
                if let BindingRequirement::Resource {
                    default: Some(resource),
                    ..
                } = requirement
                {
                    if let Some(kind) = resource.expected_kind.as_ref() {
                        effective.resources.entry(*id).or_insert(
                            cell_3d::document::SceneBehaviorResource {
                                asset: resource.asset,
                                revision: resource.pinned_revision,
                                kind: kind.clone(),
                            },
                        );
                    }
                }
            }
            blueprint_editor::behavior::validate_behavior_parts(
                &source.definition,
                &effective,
                &SceneBehaviorHost {
                    asset: Some(asset),
                    scene,
                    is_prefab,
                },
            )?;
            blueprint_editor::public_interface::validate_interface_imports_template_parts(
                &source.definition,
                &effective,
                descriptors,
                project_reference,
            )?
        }
    };
    Ok(imports)
}

pub(crate) fn resolved_source(
    scene: &SceneDocument,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Option<blueprint_editor::attachment_resolution::ResolvedAttachment>, ProjectCommandError>
{
    scene
        .attachment
        .as_ref()
        .filter(|a| matches!(a.source, BehaviorSource::Shared { .. }))
        .map(|a| {
            blueprint_editor::attachment_resolution::resolve_attachment_definition(
                a,
                descriptors,
                project_reference,
            )
        })
        .transpose()
}
pub(crate) fn borrowed_source(
    source: Option<&blueprint_editor::attachment_resolution::ResolvedAttachment>,
) -> Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>> {
    source.map(
        |s| blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
            document: s.document,
            definition: &s.definition,
        },
    )
}

pub(crate) fn enrich_query(
    snapshot: &mut cell_semantics::SemanticSnapshot,
    project: db::ProjectId,
    asset: AssetId,
    scene: &SceneDocument,
    source: Option<&blueprint_editor::attachment_resolution::ResolvedAttachment>,
) {
    if let Some(attachment) = &scene.attachment {
        let definition = attachment
            .inline_definition()
            .or_else(|| source.map(|s| &s.definition));
        if let Some(definition) = definition {
            blueprint_editor::attachment_authoring::enrich_attachment_slot_types(
                snapshot,
                asset.into_raw(),
                attachment.slot_id,
                definition,
            );
            if let Some(requirements) = source.and_then(|s| s.requirements.as_ref()) {
                blueprint_editor::attachment_authoring::enrich_attachment_slot_requirements(
                    snapshot,
                    asset.into_raw(),
                    attachment.slot_id,
                    requirements,
                );
            }
            let declaration = source.and_then(|s| s.declaration_source.clone()).unwrap_or(
                blueprint_definition::DeclarationSource {
                    project: project.into_raw(),
                    asset: asset.into_raw(),
                    definition: definition.id,
                    pinned_revision: None,
                },
            );
            blueprint_editor::public_interface::enrich_attachment_public_interface_query(
                snapshot,
                project.into_raw(),
                asset.into_raw(),
                attachment,
                definition,
                declaration,
            );
        }
    } else if let Some(behavior) = &scene.behavior {
        blueprint_editor::public_interface::enrich_public_interface_query(
            snapshot,
            project.into_raw(),
            asset.into_raw(),
            &behavior.definition,
        );
    }
    // The complete author image belongs in internal Diff, not a public paged query.
    for node in &mut snapshot.nodes {
        node.properties
            .retain(|key, _| !matches!(key.as_str(), "scene.attachment" | "prefab.attachment"));
    }
    blueprint_editor::behavior::prune_behavior_snapshot_for_query(snapshot);
    snapshot.canonicalize();
}

pub(crate) fn extract(
    context: &cell_project::ProjectDomainExtractionContext,
    request: &cell_semantics::SemanticActionRequest,
    scene: &mut SceneDocument,
    is_prefab: bool,
) -> Result<
    blueprint_definition::BlueprintLibraryDocument<cell_project::ProjectDomainAssetReference>,
    ProjectCommandError,
> {
    if scene.schema_version < cell_3d::document::SCENE_REUSE_SCHEMA_VERSION {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "NeedsMigration: shared behavior extraction requires Scene/Prefab schema 7",
        ));
    }
    let attachment = scene
        .attachment
        .as_ref()
        .ok_or_else(|| invalid("owner has no inline behavior"))?;
    if request.operation.as_str() != "behavior.extract_shared"
        || request.target
            != blueprint_editor::attachment_authoring::attachment_ref(
                context.owner.into_raw(),
                attachment.slot_id,
            )
        || request.expected_revision != Some(context.expected_owner_revision)
        || request.dry_run
        || !request.arguments.is_empty()
    {
        return Err(invalid(
            "extraction requires exact attachment, revision and empty arguments",
        ));
    }
    let definition = attachment
        .inline_definition()
        .ok_or_else(|| invalid("Shared source cannot be extracted again"))?;
    blueprint_editor::behavior::validate_behavior_parts(
        definition,
        &attachment.slot,
        &SceneBehaviorHost {
            asset: Some(context.owner),
            scene,
            is_prefab,
        },
    )?;
    let mut bindings = std::collections::BTreeMap::new();
    for binding in &definition.bindings {
        let requirement = match binding.kind {
            blueprint_definition::BindingKind::LocalTarget => {
                let target = attachment.slot.targets.get(&binding.id).ok_or_else(|| {
                    invalid("bind each local target before extracting its actual host kind")
                })?;
                BindingRequirement::Local {
                    object_kind: local_kind(scene, target)?,
                }
            }
            blueprint_definition::BindingKind::Resource => {
                let reference = attachment.slot.resources.get(&binding.id).ok_or_else(|| {
                    invalid("bind each resource before extracting its actual kind")
                })?;
                BindingRequirement::Resource {
                    resource_kind: resource_kind(&reference.kind)?,
                    default: None,
                }
            }
        };
        bindings.insert(binding.id, requirement);
    }
    let extracted = blueprint_definition::extract_inline_attachment(
        attachment,
        cell_3d::document::SceneBehaviorResource {
            asset: context.new_asset,
            revision: context.pin_new_reference.then_some(context.new_revision),
            kind: blueprint_editor::library_document::library_asset_kind(),
        },
        blueprint_definition::LibraryRequirements::<cell_project::ProjectDomainAssetReference> {
            host_kind: if is_prefab {
                LibraryHostKind::Prefab
            } else {
                LibraryHostKind::Scene
            },
            bindings,
        },
    )
    .map_err(|e| invalid(e.to_string()))?;
    scene.attachment = Some(extracted.owner);
    Ok(extracted.library)
}

pub(crate) fn extraction_result(
    context: &cell_project::ProjectDomainExtractionContext,
    input: cell_project::ProjectDomainExtractionInput<'_>,
    owner_current: Vec<u8>,
    library: &blueprint_definition::BlueprintLibraryDocument<
        cell_project::ProjectDomainAssetReference,
    >,
    before: &cell_semantics::SemanticSnapshot,
    after: &cell_semantics::SemanticSnapshot,
) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
    let library_bytes = blueprint_editor::library_document::encode_library(library)?;
    let mut semantic_mapping = std::collections::BTreeMap::new();
    for node in &before.nodes {
        if node.reference.kind.as_str().starts_with("blueprint.") {
            if let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                &node.reference.identity
            {
                if *document == context.owner.into_raw() {
                    semantic_mapping.insert(
                        node.reference.clone(),
                        cell_semantics::SemanticRef::document_path(
                            node.reference.kind.clone(),
                            context.new_asset.into_raw(),
                            path.clone(),
                        ),
                    );
                }
            }
        }
    }
    Ok(cell_project::ProjectDomainExtraction {
        owner_current,
        owner_saved: input.saved.map(ToOwned::to_owned),
        owner_diff: cell_semantics::diff_complete_snapshots(before, after)
            .map_err(|e| invalid(e.to_string()))?,
        owner_reverse_diff: cell_semantics::diff_complete_snapshots(after, before)
            .map_err(|e| invalid(e.to_string()))?,
        artifact: cell_project::ProjectDomainArtifact {
            asset: context.new_asset,
            kind: blueprint_editor::library_document::library_asset_kind(),
            domain: "cell.blueprint_library".into(),
            current: library_bytes.clone(),
            saved: Some(library_bytes),
        },
        references: vec![cell_project::ProjectDomainAssetReference {
            asset: context.new_asset,
            expected_kind: Some(blueprint_editor::library_document::library_asset_kind()),
            pinned_revision: context.pin_new_reference.then_some(context.new_revision),
        }],
        semantic_mapping,
    })
}

pub(crate) fn remap(
    source: &cell_3d::document::SceneBehaviorAttachment,
    destination: AssetId,
    identities: &cell_project::ProjectDocumentIdentityMap,
    map_resource: impl Fn(
        &cell_3d::document::SceneBehaviorResource,
    ) -> Result<cell_3d::document::SceneBehaviorResource, ProjectCommandError>,
) -> Result<cell_3d::document::SceneBehaviorAttachment, ProjectCommandError> {
    remap_with_definition(source, destination, identities, None, map_resource)
}
pub(crate) fn remap_with_definition(
    source: &cell_3d::document::SceneBehaviorAttachment,
    destination: AssetId,
    identities: &cell_project::ProjectDocumentIdentityMap,
    definition: Option<&blueprint_definition::BlueprintDefinition>,
    map_resource: impl Fn(
        &cell_3d::document::SceneBehaviorResource,
    ) -> Result<cell_3d::document::SceneBehaviorResource, ProjectCommandError>,
) -> Result<cell_3d::document::SceneBehaviorAttachment, ProjectCommandError> {
    let ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
    let map_local =
        |target: &SceneBehaviorTarget| -> Result<SceneBehaviorTarget, ProjectCommandError> {
            Ok(match target {
                SceneBehaviorTarget::Entity { entity } => SceneBehaviorTarget::Entity {
                    entity: ids.derive(format!("entity/{entity}")),
                },
                SceneBehaviorTarget::Component { entity, component } => {
                    SceneBehaviorTarget::Component {
                        entity: ids.derive(format!("entity/{entity}")),
                        component: ids.derive(format!("component/{component}")),
                    }
                }
            })
        };
    match &source.source {
        BehaviorSource::Shared { .. } => {
            if let Some(definition) = definition {
                blueprint_editor::attachment_resolution::remap_shared_attachment_with_definition(
                    source,
                    definition,
                    destination.into_raw(),
                    identities,
                    |r| r.asset,
                    map_resource,
                    map_local,
                )
            } else {
                blueprint_editor::attachment_resolution::remap_shared_attachment(
                    source,
                    destination.into_raw(),
                    identities,
                    |r| r.asset,
                    map_resource,
                    map_local,
                )
            }
        }
        BehaviorSource::Inline { definition } => {
            let mapping = blueprint_definition::BehaviorIdentityMap::for_namespace(
                destination.into_raw(),
                definition,
            )
            .map_err(|e| invalid(e.to_string()))?;
            let mapped = blueprint_editor::behavior::remap_embedded_behavior_with_sources(
                &blueprint_definition::EmbeddedBehavior {
                    definition: definition.clone(),
                    slot: source.slot.clone(),
                },
                &mapping,
                identities,
                map_resource,
                map_local,
            )?;
            Ok(blueprint_definition::BehaviorAttachment::from_inline(
                blueprint_definition::copied_behavior_identity(
                    destination.into_raw(),
                    "slot",
                    source.slot_id,
                ),
                mapped,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_definition::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn extraction_derives_entity_and_animator_contract_from_actual_local_objects() {
        let mut ids = SequenceIdGenerator::new(9812300);
        let owner = ids.generate();
        let mut scene = SceneDocument::new("actual host")
            .migrate_reuse(ids.generate())
            .unwrap()
            .unwrap();
        let entity = scene.create_entity(&mut ids, None, "host").unwrap();
        let animator = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::Animator {
                    controller: None,
                    clips: vec![],
                    autoplay: false,
                    speed: 1.,
                },
            )
            .unwrap();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let entity_binding = ids.generate();
        let animator_binding = ids.generate();
        for (id, name) in [(entity_binding, "entity"), (animator_binding, "animator")] {
            definition.bindings.push(BindingDeclaration {
                id,
                name: name.into(),
                kind: BindingKind::LocalTarget,
            });
        }
        let slot_id = ids.generate();
        scene.attachment = Some(BehaviorAttachment {
            slot_id,
            source: BehaviorSource::Inline { definition },
            slot: BehaviorSlot {
                targets: [
                    (entity_binding, SceneBehaviorTarget::Entity { entity }),
                    (
                        animator_binding,
                        SceneBehaviorTarget::Component {
                            entity,
                            component: animator,
                        },
                    ),
                ]
                .into(),
                ..Default::default()
            },
        });
        let context = cell_project::ProjectDomainExtractionContext {
            project: ids.generate(),
            owner,
            new_asset: ids.generate(),
            new_revision: ids.generate(),
            expected_project_revision: cell_project::ProjectRevision::new(0),
            expected_owner_revision: 5,
            pin_new_reference: true,
        };
        let request = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: blueprint_editor::attachment_authoring::attachment_ref(
                owner.into_raw(),
                slot_id,
            ),
            operation: "behavior.extract_shared".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(5),
            dry_run: false,
        };
        let library = extract(&context, &request, &mut scene, false).unwrap();
        assert_eq!(
            library.requirements.bindings[&entity_binding],
            BindingRequirement::Local {
                object_kind: ObjectKind::Entity
            }
        );
        assert_eq!(
            library.requirements.bindings[&animator_binding],
            BindingRequirement::Local {
                object_kind: ObjectKind::Animator
            }
        );
        assert!(matches!(
            scene.attachment.as_ref().unwrap().source,
            BehaviorSource::Shared { .. }
        ));
        let bad = SceneBehaviorTarget::Component {
            entity: ids.generate(),
            component: animator,
        };
        assert!(local_kind(&scene, &bad).is_err());
    }
}

pub(crate) fn remap_legacy(
    source: &cell_3d::document::SceneEmbeddedBehavior,
    destination: AssetId,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<cell_3d::document::SceneEmbeddedBehavior, ProjectCommandError> {
    let ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
    let map = blueprint_definition::BehaviorIdentityMap::for_namespace(
        destination.into_raw(),
        &source.definition,
    )
    .map_err(|e| invalid(e.to_string()))?;
    blueprint_editor::behavior::remap_embedded_behavior_with_sources(
        source,
        &map,
        identities,
        |resource| {
            let mapped = identities.remap(cell_project::ImportAssetIdentity {
                asset: resource.asset,
                revision: resource.revision,
            })?;
            Ok(cell_3d::document::SceneBehaviorResource {
                asset: mapped.asset,
                revision: mapped.revision,
                kind: resource.kind.clone(),
            })
        },
        |target| {
            Ok(match target {
                SceneBehaviorTarget::Entity { entity } => SceneBehaviorTarget::Entity {
                    entity: ids.derive(format!("entity/{entity}")),
                },
                SceneBehaviorTarget::Component { entity, component } => {
                    SceneBehaviorTarget::Component {
                        entity: ids.derive(format!("entity/{entity}")),
                        component: ids.derive(format!("component/{component}")),
                    }
                }
            })
        },
    )
}
