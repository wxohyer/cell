//! Authorized Project descriptors supply Shared code. This module never reads a Widget or writes a source body.
use crate::*;
use cell_id::CellId;
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference, ProjectDomainDescriptors,
    ProjectDomainRelationCheck, ProjectErrorCode,
};
#[derive(Clone, Debug)]
pub struct ResolvedAttachment {
    pub document: CellId,
    pub definition: BlueprintDefinition,
    pub requirements: Option<LibraryRequirements<ProjectDomainAssetReference>>,
    pub declaration_source: Option<DeclarationSource>,
}
fn invalid(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}
pub fn attachment_source_requirements<R, L>(
    attachment: &BehaviorAttachment<R, L>,
    descriptors: &ProjectDomainDescriptors,
    reference: impl Fn(&R) -> ProjectDomainAssetReference,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let BehaviorSource::Shared { resource, .. } = &attachment.source else {
        return Ok(ProjectDomainRelationCheck::Complete);
    };
    let reference = reference(resource);
    if reference
        .expected_kind
        .as_ref()
        .is_some_and(|k| *k != crate::library_document::library_asset_kind())
    {
        return Err(invalid("Shared source must have blueprint_library kind"));
    }
    if let Some(pin) = reference.pinned_revision {
        if descriptors.get(reference.asset, Some(pin)).is_none() {
            return Ok(ProjectDomainRelationCheck::Require(vec![reference]));
        }
    } else if descriptors.get_author(reference.asset).is_none() {
        return Ok(ProjectDomainRelationCheck::RequireAuthor(vec![reference]));
    }
    resolve_attachment_definition(attachment, descriptors, reference_clone_fn(reference))?;
    Ok(ProjectDomainRelationCheck::Complete)
}
fn reference_clone_fn<R>(
    reference: ProjectDomainAssetReference,
) -> impl Fn(&R) -> ProjectDomainAssetReference {
    move |_| reference.clone()
}
pub fn resolve_attachment_definition<R, L>(
    attachment: &BehaviorAttachment<R, L>,
    descriptors: &ProjectDomainDescriptors,
    reference: impl Fn(&R) -> ProjectDomainAssetReference,
) -> Result<ResolvedAttachment, ProjectCommandError> {
    let BehaviorSource::Shared {
        resource,
        definition,
    } = &attachment.source
    else {
        return Err(invalid(
            "Inline definition does not require an external source resolver",
        ));
    };
    let reference = reference(resource);
    let project = descriptors
        .project()
        .ok_or_else(|| invalid("Project identity is required for Shared source"))?;
    let (kind, bytes) = if let Some(pin) = reference.pinned_revision {
        let descriptor = descriptors
            .get(reference.asset, Some(pin))
            .ok_or_else(|| invalid("exact Shared pin descriptor not loaded"))?;
        (&descriptor.kind, descriptor.bytes.as_ref())
    } else {
        let descriptor = descriptors.get_author(reference.asset).ok_or_else(|| {
            invalid("current-author Shared descriptor not loaded; no saved fallback")
        })?;
        if descriptor.project != project {
            return Err(invalid("Shared source Project mismatch"));
        }
        (&descriptor.kind, descriptor.bytes.as_ref())
    };
    if *kind != crate::library_document::library_asset_kind() {
        return Err(invalid("Shared source is not a Blueprint Library"));
    }
    let library = crate::library_document::decode_library(bytes)?;
    if library.definition.id != *definition {
        return Err(invalid("Shared source DefinitionId is stale"));
    }
    attachment
        .validate_resolved(&library.definition, Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(ResolvedAttachment {
        document: reference.asset.into_raw(),
        definition: library.definition,
        requirements: Some(library.requirements),
        declaration_source: Some(DeclarationSource {
            project: project.into_raw(),
            asset: reference.asset.into_raw(),
            definition: *definition,
            pinned_revision: reference.pinned_revision.map(|r| r.into_raw()),
        }),
    })
}

/// Host and declaration namespaces are separate: a UI-only copy never rewrites
/// foreign library symbols, while a copied Library remaps all references by its
/// own destination namespace. Concrete host targets remain caller-owned.
pub fn remap_shared_attachment<R: Clone, L: Clone>(
    source: &BehaviorAttachment<R, L>,
    host_destination: CellId,
    identities: &cell_project::ProjectDocumentIdentityMap,
    source_asset: impl Fn(&R) -> db::AssetId,
    map_resource: impl Fn(&R) -> Result<R, ProjectCommandError>,
    map_local: impl Fn(&L) -> Result<L, ProjectCommandError>,
) -> Result<BehaviorAttachment<R, L>, ProjectCommandError> {
    let BehaviorSource::Shared {
        resource,
        definition,
    } = &source.source
    else {
        return Err(invalid("shared attachment remap requires Shared source"));
    };
    let original = source_asset(resource);
    let namespace = identities.assets.get(&original).map(|a| a.into_raw());
    let remap_binding = |id: BindingId| {
        namespace
            .map(|n| blueprint_definition::copied_behavior_identity(n, "binding", id))
            .unwrap_or(id)
    };
    let mut result = BehaviorAttachment {
        slot_id: blueprint_definition::copied_behavior_identity(
            host_destination,
            "slot",
            source.slot_id,
        ),
        source: BehaviorSource::Shared {
            resource: map_resource(resource)?,
            definition: namespace
                .map(|n| {
                    blueprint_definition::copied_behavior_identity(n, "definition", *definition)
                })
                .unwrap_or(*definition),
        },
        slot: BehaviorSlot::default(),
    };
    for (binding, resource) in &source.slot.resources {
        result
            .slot
            .resources
            .insert(remap_binding(*binding), map_resource(resource)?);
    }
    for (binding, target) in &source.slot.targets {
        result
            .slot
            .targets
            .insert(remap_binding(*binding), map_local(target)?);
    }
    for (variable, value) in &source.slot.initial_values {
        let mut value = value.clone();
        if let Some(namespace) = namespace {
            blueprint_definition::remap_declaration_literal(&mut value, namespace)
                .map_err(|e| invalid(e.to_string()))?;
            result.slot.initial_values.insert(
                blueprint_definition::copied_behavior_identity(namespace, "variable", *variable),
                value,
            );
        } else {
            result.slot.initial_values.insert(*variable, value);
        }
    }
    blueprint_definition::validate_unresolved_attachment(&result, Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(result)
}

/// Source-aware copy remaps imported literals by their real declaration source.
/// The supplied definition must be the authorized original exact Library image;
/// callers keep the old helper's explicit rejection when this evidence is absent.
pub fn remap_shared_attachment_with_definition<R: Clone, L: Clone>(
    source: &BehaviorAttachment<R, L>,
    definition: &BlueprintDefinition,
    host_destination: CellId,
    identities: &cell_project::ProjectDocumentIdentityMap,
    source_asset: impl Fn(&R) -> db::AssetId,
    map_resource: impl Fn(&R) -> Result<R, ProjectCommandError>,
    map_local: impl Fn(&L) -> Result<L, ProjectCommandError>,
) -> Result<BehaviorAttachment<R, L>, ProjectCommandError> {
    let BehaviorSource::Shared {
        resource,
        definition: expected,
    } = &source.source
    else {
        return Err(invalid("Shared source required"));
    };
    if *expected != definition.id {
        return Err(invalid("resolved copy definition mismatch"));
    }
    source
        .validate_resolved(definition, Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    let namespace = identities
        .assets
        .get(&source_asset(resource))
        .map(|a| a.into_raw());
    let mut stripped = source.clone();
    stripped.slot.initial_values.clear();
    let mut result = remap_shared_attachment(
        &stripped,
        host_destination,
        identities,
        source_asset,
        map_resource,
        map_local,
    )?;
    for (id, original) in &source.slot.initial_values {
        let mut value = original.clone();
        if let Some(namespace) = namespace {
            remap_literal_with_sources(&mut value, definition, namespace, identities)?;
        }
        let id = namespace
            .map(|n| blueprint_definition::copied_behavior_identity(n, "variable", *id))
            .unwrap_or(*id);
        result.slot.initial_values.insert(id, value);
    }
    blueprint_definition::validate_unresolved_attachment(&result, Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(result)
}
pub fn remap_literal_with_sources(
    value: &mut AuthorValue,
    definition: &BlueprintDefinition,
    namespace: CellId,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let mut work = vec![value];
    let mut count = 0usize;
    while let Some(value) = work.pop() {
        count += 1;
        if count > 16384 {
            return Err(invalid("literal remap budget exceeded"));
        }
        let original = value.data_type();
        let type_namespace = match original {
            Some(PinType::ImportedType { import, type_id }) => {
                let signature = &definition
                    .imports
                    .iter()
                    .find(|i| i.id == import)
                    .ok_or_else(|| invalid("imported literal context missing"))?
                    .signature;
                let (source, _) =
                    crate::public_interface::definition_type_contract(signature, type_id)?;
                identities
                    .assets
                    .get(&db::AssetId::from_raw(source.asset))
                    .map(|a| a.into_raw())
            }
            Some(PinType::NamedType(_)) => Some(namespace),
            _ => None,
        };
        let remap_ty = |ty: &mut PinType| -> Result<(), ProjectCommandError> {
            match ty {
                PinType::NamedType(id) => {
                    *id = blueprint_definition::copied_behavior_identity(namespace, "type", *id)
                }
                PinType::ImportedType { import, type_id } => {
                    *import = blueprint_definition::copied_behavior_identity(
                        namespace, "import", *import,
                    );
                    if let Some(n) = type_namespace {
                        *type_id =
                            blueprint_definition::copied_behavior_identity(n, "type", *type_id);
                    }
                }
                PinType::LibraryType { import, .. } => {
                    *import = blueprint_definition::copied_behavior_identity(
                        namespace,
                        "library_import",
                        *import,
                    )
                }
                PinType::ImportedLibraryType {
                    import,
                    library,
                    type_id,
                } => {
                    let signature = &definition
                        .imports
                        .iter()
                        .find(|i| i.id == *import)
                        .ok_or_else(|| invalid("outer library copy context missing"))?
                        .signature;
                    *library = crate::public_interface::remap_public_library_id(
                        signature, *library, *type_id, identities,
                    )?;
                    *import = blueprint_definition::copied_behavior_identity(
                        namespace, "import", *import,
                    );
                }
                _ => {}
            }
            Ok(())
        };
        match value {
            AuthorValue::Array { ty, items } => {
                remap_ty(ty)?;
                work.extend(items.iter_mut());
            }
            AuthorValue::Struct { ty, fields } => {
                remap_ty(ty)?;
                if let Some(n) = type_namespace {
                    let old = std::mem::take(fields);
                    *fields = old
                        .into_iter()
                        .map(|(id, v)| {
                            (
                                blueprint_definition::copied_behavior_identity(n, "field", id),
                                v,
                            )
                        })
                        .collect();
                }
                work.extend(fields.values_mut());
            }
            AuthorValue::Enum { ty, variant } => {
                remap_ty(ty)?;
                if let Some(n) = type_namespace {
                    *variant =
                        blueprint_definition::copied_behavior_identity(n, "variant", *variant);
                }
            }
            AuthorValue::Binding(id) => {
                *id = blueprint_definition::copied_behavior_identity(namespace, "binding", *id)
            }
            _ => {}
        }
    }
    Ok(())
}
