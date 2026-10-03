//! Scene/Prefab-owned interpretation of stable material targets.
use cell_3d::{
    asset::{AssetData, AssetDocument, AssetRef, LocalId},
    document::{PrefabDocument, SceneComponentKind as C, SceneDocument},
};
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference as Reference, ProjectDomainDescriptors,
    ProjectDomainRelationCheck as Check, ProjectErrorCode,
};
use db::{AssetId, AssetKind};
use std::collections::{BTreeMap, BTreeSet};

fn invalid(message: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message.to_string())
}
fn reference(asset: AssetId, kind: AssetKind) -> Reference {
    Reference {
        asset,
        expected_kind: Some(kind),
        pinned_revision: None,
    }
}
fn material_reference(value: AssetRef) -> Reference {
    Reference {
        asset: value.asset,
        expected_kind: Some(AssetKind::Material),
        pinned_revision: value.revision,
    }
}

pub(crate) fn references(scene: &SceneDocument) -> Vec<Reference> {
    let mut refs = Vec::new();
    for component in scene.components.values() {
        if let Some(surface) = crate::parametric_editing::surface(&component.kind) {
            if let Some(value) = surface.material {
                refs.push(material_reference(value));
            }
        }
        match &component.kind {
            C::MeshRenderer {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    refs.push(reference(binding.model, AssetKind::Model));
                    if let Some(value) = binding.material {
                        refs.push(material_reference(value));
                    }
                }
            }
            C::PrefabInstance {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    refs.push(reference(binding.prefab, AssetKind::Prefab));
                    refs.push(reference(binding.model, AssetKind::Model));
                    if let Some(value) = binding.material {
                        refs.push(material_reference(value));
                    }
                }
            }
            _ => {}
        }
    }
    refs
}

fn validate_material(
    value: Option<AssetRef>,
    descriptors: &ProjectDomainDescriptors,
    missing: &mut Vec<Reference>,
    checked: &mut BTreeSet<(AssetId, Option<db::AssetRevisionId>)>,
) -> Result<(), ProjectCommandError> {
    if let Some(value) = value {
        if checked.contains(&(value.asset, value.revision)) {
            return Ok(());
        }
        if let Some(descriptor) = descriptors.get(value.asset, value.revision) {
            if descriptor.kind != AssetKind::Material
                || !matches!(
                    AssetDocument::decode(&descriptor.bytes)
                        .map_err(invalid)?
                        .data,
                    AssetData::Material(_)
                )
            {
                return Err(invalid("binding value is not a Material descriptor"));
            }
            checked.insert((value.asset, value.revision));
        } else {
            missing.push(material_reference(value));
        }
    }
    Ok(())
}

fn validate_slot(
    model: AssetId,
    slot: &LocalId,
    descriptors: &ProjectDomainDescriptors,
    missing: &mut Vec<Reference>,
    models: &mut BTreeMap<AssetId, BTreeSet<LocalId>>,
) -> Result<(), ProjectCommandError> {
    if !models.contains_key(&model) {
        let Some(descriptor) = descriptors.get(model, None) else {
            missing.push(reference(model, AssetKind::Model));
            return Ok(());
        };
        if descriptor.kind != AssetKind::Model {
            return Err(invalid("binding target is not a Model"));
        }
        let AssetData::Model(document) = AssetDocument::decode(&descriptor.bytes)
            .map_err(invalid)?
            .data
        else {
            return Err(invalid("binding target has a non-Model descriptor"));
        };
        models.insert(
            model,
            document
                .material_slots
                .into_iter()
                .map(|slot| slot.id)
                .collect(),
        );
    }
    if !models[&model].contains(slot) {
        return Err(invalid(
            "binding material slot does not belong to the saved Model",
        ));
    }
    Ok(())
}

pub(crate) fn validate(
    scene: &SceneDocument,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Check, ProjectCommandError> {
    // The old author format keeps its established single-document interpretation.
    if scene.schema_version == 1 {
        return Ok(Check::Complete);
    }
    let mut missing = Vec::new();
    // Parse each verified descriptor once per callback, even when thousands of bindings
    // share it. Project already bounds the aggregate descriptor bytes across callbacks.
    let mut models = BTreeMap::new();
    let mut definitions = BTreeMap::<AssetId, PrefabDocument>::new();
    let mut materials = BTreeSet::new();
    for component in scene.components.values() {
        if let Some(surface) = crate::parametric_editing::surface(&component.kind) {
            validate_material(surface.material, descriptors, &mut missing, &mut materials)?;
        }
        match &component.kind {
            C::MeshRenderer {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    validate_slot(
                        binding.model,
                        &binding.slot,
                        descriptors,
                        &mut missing,
                        &mut models,
                    )?;
                    validate_material(binding.material, descriptors, &mut missing, &mut materials)?;
                }
            }
            C::PrefabInstance {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    if let Some(descriptor) = descriptors.get(binding.prefab, None) {
                        if descriptor.kind != AssetKind::Prefab {
                            return Err(invalid("binding Definition kind"));
                        }
                        if let std::collections::btree_map::Entry::Vacant(entry) =
                            definitions.entry(binding.prefab)
                        {
                            let definition: PrefabDocument =
                                serde_json::from_slice(&descriptor.bytes).map_err(invalid)?;
                            definition.validate().map_err(invalid)?;
                            entry.insert(definition);
                        }
                        let definition = &definitions[&binding.prefab];
                        let entity = definition
                            .scene
                            .entities
                            .get(&binding.entity)
                            .ok_or_else(|| invalid("binding Definition entity is absent"))?;
                        let target = definition
                            .scene
                            .components
                            .get(&binding.component)
                            .filter(|target| {
                                target.entity == binding.entity
                                    && entity.components.contains(&target.id)
                            })
                            .ok_or_else(|| {
                                invalid("binding component does not belong to Definition entity")
                            })?;
                        if !matches!(target.kind, C::MeshRenderer { model, .. } if model == binding.model)
                        {
                            return Err(invalid(
                                "binding component is not the specified Model renderer",
                            ));
                        }
                        validate_slot(
                            binding.model,
                            &binding.slot,
                            descriptors,
                            &mut missing,
                            &mut models,
                        )?;
                    } else {
                        missing.push(reference(binding.prefab, AssetKind::Prefab));
                    }
                    validate_material(binding.material, descriptors, &mut missing, &mut materials)?;
                }
            }
            _ => {}
        }
    }
    // Count descriptor requirements, not every binding that shares one. Keep kind and
    // exact pin in the key so conflicting kinds or distinct revisions are never hidden.
    let mut requested = BTreeSet::new();
    missing.retain(|request| {
        let kind = match request.expected_kind {
            Some(AssetKind::Model) => 0,
            Some(AssetKind::Prefab) => 1,
            Some(AssetKind::Material) => 2,
            _ => unreachable!("material binding requirements have a fixed asset kind"),
        };
        requested.insert((request.asset, kind, request.pinned_revision))
    });
    // Only missing descriptors are requested, so each round makes progress.
    if missing.is_empty() {
        Ok(Check::Complete)
    } else {
        Ok(Check::Require(missing))
    }
}

fn remap_material(
    value: &mut Option<AssetRef>,
    assets: &BTreeMap<AssetId, AssetId>,
    identities: Option<&BTreeMap<AssetId, cell_project::ImportAssetIdentity>>,
) -> Result<(), ProjectCommandError> {
    if let Some(value) = value {
        crate::package_remap::reference(value, assets, identities)?;
    }
    Ok(())
}

pub(crate) fn remap(
    scene: &mut SceneDocument,
    assets: &BTreeMap<AssetId, AssetId>,
    identities: Option<&BTreeMap<AssetId, cell_project::ImportAssetIdentity>>,
) -> Result<(), ProjectCommandError> {
    for component in scene.components.values_mut() {
        crate::parametric_editing::map_surface(&mut component.kind, |surface| {
            remap_material(&mut surface.material, assets, identities)
        })?;
        match &mut component.kind {
            C::MeshRenderer {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    binding.model = assets.get(&binding.model).copied().unwrap_or(binding.model);
                    remap_material(&mut binding.material, assets, identities)?;
                }
            }
            C::PrefabInstance {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    // Definition-local identities only move with their Definition, never with
                    // this Scene's local entities or an independently copied external Model.
                    if let Some(&definition) = assets.get(&binding.prefab) {
                        let namespace = cell_id::NamespacedIdGenerator::new(*definition.as_raw());
                        binding.prefab = definition;
                        binding.entity = namespace.derive(format!("entity/{}", binding.entity));
                        binding.component =
                            namespace.derive(format!("component/{}", binding.component));
                        binding.model =
                            assets.get(&binding.model).copied().unwrap_or(binding.model);
                    }
                    remap_material(&mut binding.material, assets, identities)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn identity_map(scene: &SceneDocument) -> BTreeMap<String, String> {
    let mut identities: Vec<String> = scene
        .entities
        .keys()
        .map(ToString::to_string)
        .chain(scene.components.keys().map(ToString::to_string))
        .collect();
    for component in scene.components.values() {
        if let Some(curve) = cell_3d::parametric::ParametricCurve::from_component(&component.kind) {
            identities.extend(curve.point_ids().into_iter().map(|id| id.to_string()));
        }
        if let C::PrefabInstance { instance, .. } = component.kind {
            identities.push(instance.to_string());
        }
    }
    identities.into_iter().map(|id| (id.clone(), id)).collect()
}
