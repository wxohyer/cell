//! Typed reference rewriting for portable packages. Local model/slot IDs remain stable;
//! project asset and pinned revision identities are allocated by the import transaction.
use cell_3d::asset::AssetRef;
use cell_project::{ImportAssetIdentity, ProjectCommandError};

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

    for component in scene.components.values_mut() {
        crate::parametric_editing::map_surface(&mut component.kind, |surface| {
            if let Some(value) = &mut surface.material {
                remap(value)?;
            }
            Ok(())
        })?;
        use cell_3d::document::SceneComponentKind as C;
        match &mut component.kind {
            C::UiSurface(surface) => {
                if let Some(mut source) = surface.source {
                    let source_asset = source.asset;
                    remap(&mut source)?;
                    surface.source = Some(source);
                    if source_asset != source.asset {
                        surface.remap_copied_node(source.asset);
                    }
                }
            }
            C::AudioSource(source) => {
                if let Some(clip) = &mut source.clip {
                    remap(clip)?;
                }
            }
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
                    if let Some(node) = target.model_node_mut()
                        && let Err(error) = remap(&mut node.model)
                    {
                        result = Err(error);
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
            if identities.assets.contains_key(&original)
                && let Some(local) = &mut target.local_id
            {
                let namespace = cell_id::NamespacedIdGenerator::new(*mapped.asset.as_raw());
                if let Ok(id) = local.parse::<cell_3d::document::SceneEntityId>() {
                    *local = namespace
                        .derive::<cell_3d::document::SceneEntityId>(format!("entity/{id}"))
                        .to_string();
                } else if let Ok(id) = local.parse::<cell_3d::document::SceneComponentId>() {
                    *local = namespace
                        .derive::<cell_3d::document::SceneComponentId>(format!("component/{id}"))
                        .to_string();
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

/// Recipe references preserve external pins; internal pins require exact owner/revision maps.
pub(crate) fn render_recipe_exact_resources(
    recipe: &mut cell_3d::render_recipe::RenderRecipeAsset,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<(), ProjectCommandError> {
    let remap = |r: AssetRef| -> Result<AssetRef, ProjectCommandError> {
        let mapped = identities.remap(ImportAssetIdentity {
            asset: r.asset,
            revision: r.revision,
        })?;
        Ok(AssetRef {
            asset: mapped.asset,
            revision: mapped.revision,
        })
    };
    // Resolve the complete small reference set before changing either field.
    // A late missing pin may not leave a partially rewritten candidate.
    let model = match recipe.source {
        cell_3d::render_recipe::RecipeSource::Model { model } => Some(remap(model)?),
        _ => None,
    };
    let texture = match recipe.environment {
        cell_3d::render_recipe::RecipeEnvironment::Texture { texture, .. } => Some(remap(texture)?),
        _ => None,
    };
    if let (Some(mapped), cell_3d::render_recipe::RecipeSource::Model { model }) =
        (model, &mut recipe.source)
    {
        *model = mapped;
    }
    if let (Some(mapped), cell_3d::render_recipe::RecipeEnvironment::Texture { texture, .. }) =
        (texture, &mut recipe.environment)
    {
        *texture = mapped;
    }
    Ok(())
}
