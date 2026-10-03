//! Typed reference rewriting for portable packages. Local model/slot IDs remain stable;
//! project asset and pinned revision identities are allocated by the import transaction.
use cell_3d::asset::AssetRef;
use cell_project::{ImportAssetIdentity, ProjectCommandError, ProjectErrorCode};
use db::AssetId;
use std::collections::BTreeMap;

pub(crate) fn reference(
    value: &mut AssetRef,
    assets: &BTreeMap<AssetId, AssetId>,
    identities: Option<&BTreeMap<AssetId, ImportAssetIdentity>>,
) -> Result<(), ProjectCommandError> {
    if let Some(destination) = assets.get(&value.asset) {
        if value.revision.is_some() {
            value.revision = Some(
                identities
                    .and_then(|map| map.get(&value.asset))
                    .filter(|identity| identity.asset == *destination)
                    .and_then(|identity| identity.revision)
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::Unsupported,
                            "copying a pinned resource requires an explicit revision mapping",
                        )
                    })?,
            );
        }
        value.asset = *destination;
    } else if identities.is_some() {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidTarget,
            "resource package is missing a referenced asset",
        ));
    }
    Ok(())
}

/// Pre-rewrite typed exact references before the established local identity copier.
/// Already rewritten destination references cannot be remapped a second time.
pub(crate) fn scene_exact_resources(
    scene: &mut cell_3d::document::SceneDocument,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let remap = |value: &mut AssetRef| -> Result<(), ProjectCommandError> {
        let mapped = identities.remap(ImportAssetIdentity {
            asset: value.asset,
            revision: value.revision,
        })?;
        value.asset = mapped.asset;
        value.revision = mapped.revision;
        Ok(())
    };
    if let Some(behavior) = &mut scene.behavior {
        for resource in behavior.slot.resources.values_mut() {
            let mapped = identities.remap(ImportAssetIdentity {
                asset: resource.asset,
                revision: resource.revision,
            })?;
            resource.asset = mapped.asset;
            resource.revision = mapped.revision;
        }
    }
    for component in scene.components.values_mut() {
        crate::parametric_editing::map_surface(&mut component.kind, |surface| {
            if let Some(value) = &mut surface.material {
                remap(value)?;
            }
            Ok(())
        })?;
        use cell_3d::document::SceneComponentKind as C;
        match &mut component.kind {
            C::MeshRenderer {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    if let Some(value) = &mut binding.material {
                        remap(value)?;
                    }
                }
            }
            C::PrefabInstance {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    if let Some(value) = &mut binding.material {
                        remap(value)?;
                    }
                }
            }
            C::Effect(effect) => {
                remap(&mut effect.effect)?;
                for map in &mut effect.clip_phase_maps {
                    remap(&mut map.clip)?;
                }
                let mut result = Ok(());
                effect.visit_targets_mut(|target| {
                    if let Some(node) = target.model_node_mut() {
                        if let Err(error) = remap(&mut node.model) {
                            result = Err(error);
                        }
                    }
                });
                result?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn asset_document_exact_resources(
    document: &mut cell_3d::asset::AssetDocument,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let remap = |reference: &mut AssetRef| -> Result<(), ProjectCommandError> {
        let mapped = identities.remap(ImportAssetIdentity {
            asset: reference.asset,
            revision: reference.revision,
        })?;
        reference.asset = mapped.asset;
        reference.revision = mapped.revision;
        Ok(())
    };
    match &mut document.data {
        cell_3d::asset::AssetData::Model(model) => {
            for slot in &mut model.material_slots {
                if let Some(reference) = &mut slot.material {
                    remap(reference)?;
                }
            }
        }
        cell_3d::asset::AssetData::Material(material) => {
            for binding in &mut material.textures {
                remap(&mut binding.texture)?;
            }
        }
        cell_3d::asset::AssetData::Effect(effect) => {
            for resource in &mut effect.resources {
                if let cell_3d::effects::EffectResourceSource::Asset(reference) =
                    &mut resource.source
                {
                    remap(reference)?;
                }
            }
        }
        cell_3d::asset::AssetData::Texture(_) | cell_3d::asset::AssetData::Animation(_) => {}
    }
    Ok(())
}

pub(crate) fn import_record_exact_resources(
    record: &mut cell_3d::import_record::ImportRecord,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let remap =
        |target: &mut cell_3d::provenance::SourceTarget| -> Result<(), ProjectCommandError> {
            let original = target.asset;
            let mapped = identities.remap(ImportAssetIdentity {
                asset: original,
                revision: target.baseline_revision,
            })?;
            target.asset = mapped.asset;
            target.baseline_revision = mapped.revision;
            if identities.assets.contains_key(&original) {
                if let Some(local) = &mut target.local_id {
                    let namespace = cell_id::NamespacedIdGenerator::new(*mapped.asset.as_raw());
                    if let Ok(id) = local.parse::<cell_3d::document::SceneEntityId>() {
                        *local = namespace
                            .derive::<cell_3d::document::SceneEntityId>(format!("entity/{id}"))
                            .to_string();
                    } else if let Ok(id) = local.parse::<cell_3d::document::SceneComponentId>() {
                        *local = namespace
                            .derive::<cell_3d::document::SceneComponentId>(format!(
                                "component/{id}"
                            ))
                            .to_string();
                    }
                }
            }
            Ok(())
        };
    for mapping in &mut record.source_map.mappings {
        remap(&mut mapping.target)?;
    }
    for outcome in &mut record.report.outcomes {
        if let Some(target) = &mut outcome.target {
            remap(target)?;
        }
    }
    Ok(())
}
