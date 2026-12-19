//! Canonical CPU preparation from checked release descriptors, never a Project catalog.
use crate::{
    PreparedResources, ResourceError, ResourceErrorCode,
    read_port::ResourceSourceKey,
    resource_cache::ResourceCache,
    scene::{SceneResourceReadiness, SceneRootKind, SceneRuntimeSnapshot},
};
use cell_3d::{
    asset::*,
    projection::*,
    runtime::scene_data::{PrefabRuntimeData, SceneRuntimeData, SceneRuntimeLimits},
};
use cell_storage::OperationContext;
use db::{AssetKind, BlobId, BlobReference};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// The caller pins each descriptor and auxiliary block to an already checked
/// release ResourceRecord. Payload admission still rechecks canonical blob facts.
#[derive(Clone)]
pub struct SceneReleaseAsset {
    pub source: ResourceSourceKey,
    pub kind: AssetKind,
    pub format: Option<String>,
    pub descriptor: Arc<[u8]>,
    pub blocks: BTreeMap<BlobId, Arc<[u8]>>,
}
fn invalid(cause: impl std::fmt::Display) -> ResourceError {
    ResourceError::new(
        ResourceErrorCode::InvalidRequest,
        "prepare released Scene",
        cause.to_string(),
    )
}
/// The same pure Scene DTO and asset/geometry decoders serve native and Web.
/// Nothing in this function is execution authorization or an author mutation.
pub async fn prepare_release_scene(
    root: &SceneReleaseAsset,
    assets: &[SceneReleaseAsset],
    content_id: BlobId,
    context: &OperationContext,
) -> Result<SceneRuntimeSnapshot, ResourceError> {
    prepare_release_scene_with_cache(
        root,
        assets,
        content_id,
        context,
        Arc::new(ResourceCache::new(Default::default())),
    )
    .await
}
/// Prepare one exact Scene closure while sharing canonical CPU payloads with
/// sibling released scenes. The caller owns aggregate source/cache admission.
pub async fn prepare_release_scene_with_cache(
    root: &SceneReleaseAsset,
    assets: &[SceneReleaseAsset],
    content_id: BlobId,
    context: &OperationContext,
    cache: Arc<ResourceCache>,
) -> Result<SceneRuntimeSnapshot, ResourceError> {
    context.check(0).map_err(invalid)?;
    let (scene, root_kind, current) = match root.kind {
        AssetKind::Scene => {
            let data = SceneRuntimeData::decode(&root.descriptor, SceneRuntimeLimits::default())
                .map_err(invalid)?;
            validate_dependencies(&data, root.source.project, assets)?;
            (
                data.to_scene().map_err(invalid)?,
                SceneRootKind::Scene,
                data.current_version_map().map_err(invalid)?,
            )
        }
        AssetKind::Prefab => {
            let data = PrefabRuntimeData::decode(&root.descriptor, SceneRuntimeLimits::default())
                .map_err(invalid)?;
            validate_dependencies(&data.scene, root.source.project, assets)?;
            (
                data.to_prefab().map_err(invalid)?.scene,
                SceneRootKind::Prefab,
                data.scene.current_version_map().map_err(invalid)?,
            )
        }
        _ => return Err(invalid("root must be a released Scene or Prefab")),
    };
    let (current, required) = collect_exact_scene_closure(root, assets, current, context)?;
    let mut snapshot = SceneRuntimeSnapshot::from_scene_document(
        root.source.project,
        root.source.asset,
        root_kind,
        scene,
    )?;
    snapshot.current_versions = current;
    let mut models = BTreeMap::new();
    let mut total = 0u64;
    let mut seen = BTreeSet::new();
    for input in assets {
        context.check(0).map_err(invalid)?;
        if input.source.project != root.source.project {
            return Err(invalid("foreign Scene resource project"));
        }
        if !seen.insert(input.source) {
            return Err(invalid("duplicate Scene release resource identity"));
        }
        total = total
            .checked_add(input.descriptor.len() as u64)
            .ok_or_else(|| invalid("resource byte overflow"))?;
        for bytes in input.blocks.values() {
            total = total
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| invalid("resource byte overflow"))?;
        }
        if total > 512 * 1024 * 1024 {
            return Err(invalid("Scene release CPU source budget exceeded"));
        }
        context.check(total).map_err(invalid)?;
        let version = ResourceVersion {
            asset: input.source.asset,
            revision: input.source.revision,
        };
        if !required.contains(&input.source) {
            // Keep the existing malformed-header rejection without preparing or
            // retaining an unrelated root's payloads or selected Model/Prefab.
            if matches!(
                input.kind,
                AssetKind::Model
                    | AssetKind::Material
                    | AssetKind::Texture
                    | AssetKind::Animation
                    | AssetKind::Effect
            ) || matches!(&input.kind, AssetKind::Custom(kind) if kind == "cell.effect")
            {
                let descriptor = AssetDocument::decode(&input.descriptor).map_err(invalid)?;
                if !asset_kinds_compatible(&input.kind, &descriptor.kind()) {
                    return Err(invalid(
                        "release kind differs from canonical asset document",
                    ));
                }
            }
            continue;
        }
        match &input.kind {
            AssetKind::Model
            | AssetKind::Material
            | AssetKind::Texture
            | AssetKind::Animation
            | AssetKind::Effect => {
                admit_asset(&mut snapshot, &mut models, input, version, assets)?;
            }
            AssetKind::Custom(kind) if kind == "cell.effect" => {
                admit_asset(&mut snapshot, &mut models, input, version, assets)?
            }
            AssetKind::Prefab => {
                let data = PrefabRuntimeData::decode(&input.descriptor, Default::default())
                    .map_err(invalid)?;
                validate_dependencies(&data.scene, input.source.project, assets)?;
                let prefab = data.to_prefab().map_err(invalid)?;
                if chosen(&snapshot, version) {
                    snapshot.resources.prefabs.insert(
                        version.asset,
                        Arc::new(Versioned {
                            version,
                            document: prefab,
                        }),
                    );
                }
            }
            AssetKind::Audio => {
                if input.descriptor.is_empty() {
                    return Err(invalid("empty released audio"));
                }
                snapshot.audios.insert(version, input.descriptor.clone());
            }
            AssetKind::Custom(kind) if kind == "gaussian-splat" => {
                let format = input
                    .format
                    .as_deref()
                    .and_then(cell_3d::gaussian_decode::GaussianFormat::from_extension)
                    .ok_or_else(|| invalid("release Gaussian format must be explicit"))?;
                let limits = cell_3d::gaussian_decode::GaussianDecodeLimits::default();
                let capacity = cell_3d::gaussian_decode::gaussian_splat_capacity(
                    &input.descriptor,
                    format,
                    limits,
                )
                .map_err(invalid)?;
                let cache_format = match format {
                    cell_3d::gaussian_decode::GaussianFormat::Splat => {
                        crate::resource_cache::GaussianSourceFormat::Splat
                    }
                    cell_3d::gaussian_decode::GaussianFormat::Ply => {
                        crate::resource_cache::GaussianSourceFormat::Ply
                    }
                    cell_3d::gaussian_decode::GaussianFormat::Ksplat => {
                        crate::resource_cache::GaussianSourceFormat::Ksplat
                    }
                };
                let proof =
                    VerifiedBlob::verify(&input.descriptor, BlobId::for_bytes(&input.descriptor))
                        .map_err(invalid)?;
                let cloud = cache
                    .get_or_prepare_gaussian(
                        input.descriptor.clone(),
                        proof,
                        cache_format,
                        capacity,
                        context.clone(),
                        move |bytes, context| async move {
                            context.check(0).map_err(invalid)?;
                            cell_3d::gaussian_decode::decode_gaussian(&bytes, format, limits)
                                .map_err(invalid)
                        },
                    )
                    .await?;
                if chosen(&snapshot, version) {
                    snapshot.resources.gaussians.insert(version.asset, version);
                }
                snapshot.gaussians.insert(version, cloud);
            }
            _ => continue,
        }
        snapshot
            .readiness
            .insert(version, SceneResourceReadiness::Ready);
    }
    snapshot.effect_models = models.clone();
    snapshot.projection = project_static_scene(
        &snapshot.scene,
        &snapshot.resources,
        ProjectionLimits::default(),
        &|| context.cancellation.is_cancelled(),
    )
    .map_err(invalid)?;
    crate::scene::extend_gaussian_bounds(&mut snapshot.projection, &snapshot.gaussians)?;
    let requested = snapshot.textures.keys().copied().collect();
    snapshot.prepared = PreparedResources::prepare(
        Some(cache),
        &models,
        &snapshot.textures,
        &requested,
        &snapshot.blocks,
        context,
    )
    .await?;
    snapshot
        .prepared
        .prepare_generated_cached(&snapshot.projection, context)
        .await?;
    context.check(0).map_err(invalid)?;
    snapshot.with_published_source(root.source, BlobId::for_bytes(&root.descriptor), content_id)
}
/// A render source owns one exact closure, not every resource in its package.
/// Prefab-local floating selections must remain frozen alongside the root's.
fn collect_exact_scene_closure(
    root: &SceneReleaseAsset,
    assets: &[SceneReleaseAsset],
    mut selected: BTreeMap<db::AssetId, ResourceVersion>,
    context: &OperationContext,
) -> Result<
    (
        BTreeMap<db::AssetId, ResourceVersion>,
        BTreeSet<ResourceSourceKey>,
    ),
    ResourceError,
> {
    let mut index = BTreeMap::new();
    let mut source_bytes = 0u64;
    for asset in assets {
        context.check(0).map_err(invalid)?;
        source_bytes = source_bytes
            .checked_add(asset.descriptor.len() as u64)
            .ok_or_else(|| invalid("resource byte overflow"))?;
        for bytes in asset.blocks.values() {
            source_bytes = source_bytes
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| invalid("resource byte overflow"))?;
        }
        if source_bytes > 512 * 1024 * 1024 {
            return Err(invalid("Scene release CPU source budget exceeded"));
        }
        context.check(source_bytes).map_err(invalid)?;
        if asset.source.project != root.source.project {
            return Err(invalid("foreign Scene resource project"));
        }
        if index.insert(asset.source, asset).is_some() {
            return Err(invalid("duplicate Scene release resource identity"));
        }
    }
    let actual_root = index
        .get(&root.source)
        .ok_or_else(|| invalid("release root resource is absent from exact closure"))?;
    if actual_root.kind != root.kind || actual_root.descriptor != root.descriptor {
        return Err(invalid(
            "release root descriptor differs from its exact resource record",
        ));
    }
    let mut required = BTreeSet::new();
    let mut pending = vec![root.source];
    while let Some(key) = pending.pop() {
        context.check(0).map_err(invalid)?;
        if !required.insert(key) {
            continue;
        }
        let input = *index
            .get(&key)
            .ok_or_else(|| invalid("release exact transitive dependency missing"))?;
        let scene_data = match input.kind {
            AssetKind::Scene if key == root.source => Some(
                SceneRuntimeData::decode(&input.descriptor, Default::default()).map_err(invalid)?,
            ),
            AssetKind::Prefab => Some(
                PrefabRuntimeData::decode(&input.descriptor, Default::default())
                    .map_err(invalid)?
                    .scene,
            ),
            _ => None,
        };
        if let Some(data) = scene_data {
            validate_dependencies(&data, root.source.project, assets)?;
            for (asset, version) in data.current_version_map().map_err(invalid)? {
                if let Some(previous) = selected.insert(asset, version)
                    && previous != version
                {
                    return Err(ResourceError::new(
                        ResourceErrorCode::Unsupported,
                        "prepare released Scene",
                        "one Scene/Prefab render closure selects conflicting versions of the same asset",
                    ));
                }
            }
            for dependency in &data.dependencies {
                let key = ResourceSourceKey {
                    project: root.source.project,
                    asset: dependency.resource.asset,
                    revision: dependency.resource.revision,
                };
                let actual = index
                    .get(&key)
                    .ok_or_else(|| invalid("release Scene exact dependency missing"))?;
                // A DTO can refer to an indexed render source through an exact
                // pin without a floating current entry. Preserve that choice.
                // Audio/Material/Texture/Animation pins remain version-keyed.
                merge_indexed_dependency(&mut selected, key, &actual.kind)?;
                pending.push(key);
            }
        } else if matches!(
            input.kind,
            AssetKind::Model
                | AssetKind::Material
                | AssetKind::Texture
                | AssetKind::Animation
                | AssetKind::Effect
        ) || matches!(&input.kind, AssetKind::Custom(kind) if kind == "cell.effect")
        {
            let document = AssetDocument::decode(&input.descriptor).map_err(invalid)?;
            if !asset_kinds_compatible(&input.kind, &document.kind()) {
                return Err(invalid(
                    "release kind differs from canonical asset document",
                ));
            }
            for (reference, kind) in document.references() {
                let revision = reference
                    .revision
                    .ok_or_else(|| invalid("release static reference must be pinned"))?;
                let key = ResourceSourceKey {
                    project: root.source.project,
                    asset: reference.asset,
                    revision,
                };
                let actual = index
                    .get(&key)
                    .ok_or_else(|| invalid("release static dependency missing"))?;
                if actual.kind != kind {
                    return Err(invalid("release static dependency kind mismatch"));
                }
                pending.push(key);
            }
        }
    }
    Ok((selected, required))
}

/// Only these projection maps are keyed by AssetId. Exact VFX proxy Model
/// references are loaded through the static-asset branch and stay in effect_models.
fn merge_indexed_dependency(
    selected: &mut BTreeMap<db::AssetId, ResourceVersion>,
    key: ResourceSourceKey,
    kind: &AssetKind,
) -> Result<(), ResourceError> {
    if !matches!(kind, AssetKind::Model | AssetKind::Prefab)
        && !matches!(kind, AssetKind::Custom(name) if name == "gaussian-splat")
    {
        return Ok(());
    }
    let version = ResourceVersion {
        asset: key.asset,
        revision: key.revision,
    };
    if selected.get(&key.asset).is_some_and(|old| *old != version) {
        return Err(ResourceError::new(
            ResourceErrorCode::Unsupported,
            "prepare released Scene",
            "one Scene/Prefab render closure selects conflicting versions of the same indexed asset",
        ));
    }
    selected.insert(key.asset, version);
    Ok(())
}

fn validate_dependencies(
    data: &SceneRuntimeData,
    project: db::ProjectId,
    assets: &[SceneReleaseAsset],
) -> Result<(), ResourceError> {
    for dependency in &data.dependencies {
        let actual = assets
            .iter()
            .find(|a| {
                a.source.project == project
                    && a.source.asset == dependency.resource.asset
                    && a.source.revision == dependency.resource.revision
            })
            .ok_or_else(|| invalid("release Scene exact dependency missing"))?;
        if dependency
            .expected_kind
            .as_ref()
            .is_some_and(|kind| !asset_kinds_compatible(kind, &actual.kind))
        {
            return Err(invalid("release Scene dependency kind mismatch"));
        }
    }
    Ok(())
}
fn is_effect_kind(kind: &AssetKind) -> bool {
    matches!(kind, AssetKind::Effect)
        || matches!(kind, AssetKind::Custom(name) if name == "cell.effect")
}
fn asset_kinds_compatible(expected: &AssetKind, actual: &AssetKind) -> bool {
    expected == actual || (is_effect_kind(expected) && is_effect_kind(actual))
}
fn chosen(snapshot: &SceneRuntimeSnapshot, version: ResourceVersion) -> bool {
    snapshot
        .current_versions
        .get(&version.asset)
        .is_some_and(|current| *current == version)
}
fn admit_asset(
    snapshot: &mut SceneRuntimeSnapshot,
    models: &mut BTreeMap<ResourceVersion, Arc<ModelAsset>>,
    input: &SceneReleaseAsset,
    version: ResourceVersion,
    assets: &[SceneReleaseAsset],
) -> Result<(), ResourceError> {
    let document = AssetDocument::decode(&input.descriptor).map_err(invalid)?;
    if !asset_kinds_compatible(&input.kind, &document.kind()) {
        return Err(invalid(
            "release kind differs from canonical asset document",
        ));
    }
    for (reference, expected) in document.references() {
        let revision = reference
            .revision
            .ok_or_else(|| invalid("release static reference must be pinned"))?;
        let actual = assets
            .iter()
            .find(|a| {
                a.source.project == input.source.project
                    && a.source.asset == reference.asset
                    && a.source.revision == revision
            })
            .ok_or_else(|| invalid("release static dependency missing"))?;
        if actual.kind != expected {
            return Err(invalid("release static dependency kind mismatch"));
        }
    }
    let validated = document.validated().map_err(invalid)?;
    let manifest = document
        .blobs()
        .iter()
        .map(|b| BlobReference {
            role: b.role.clone(),
            blob: b.blob,
            len: b.len,
        })
        .collect::<Vec<_>>();
    validated
        .validate_blob_manifest(&manifest)
        .map_err(invalid)?;
    if input.blocks.len()
        != manifest
            .iter()
            .map(|b| b.blob)
            .collect::<BTreeSet<_>>()
            .len()
    {
        return Err(invalid(
            "release auxiliary block set differs from descriptor",
        ));
    }
    for reference in &manifest {
        let bytes = input
            .blocks
            .get(&reference.blob)
            .ok_or_else(|| invalid("missing exact release auxiliary blob"))?;
        if bytes.len() as u64 != reference.len {
            return Err(invalid("release blob length mismatch"));
        }
        VerifiedBlob::verify(bytes, reference.blob).map_err(invalid)?;
        validated
            .validate_blob(&reference.role, bytes)
            .map_err(invalid)?;
        snapshot.blocks.insert(reference.blob, bytes.clone());
    }
    match document.data {
        AssetData::Model(model) => {
            if chosen(snapshot, version) {
                snapshot.resources.models.insert(
                    version.asset,
                    Arc::new(Versioned {
                        version,
                        document: model.clone(),
                    }),
                );
            }
            models.insert(version, Arc::new(model));
        }
        AssetData::Material(value) => {
            snapshot.materials.insert(version, Arc::new(value));
        }
        AssetData::Texture(value) => {
            snapshot.textures.insert(version, Arc::new(value));
        }
        AssetData::Animation(value) => {
            snapshot.animations.insert(version, Arc::new(value));
        }
        AssetData::Effect(value) => {
            snapshot.effects.insert(version, Arc::new(value));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use db::{AssetId, AssetRevisionId, ProjectId};
    fn source(byte: u8) -> ResourceSourceKey {
        ResourceSourceKey {
            project: ProjectId::from_bytes([1; 16]).unwrap(),
            asset: AssetId::from_bytes([byte; 16]).unwrap(),
            revision: AssetRevisionId::from_bytes([byte + 1; 16]).unwrap(),
        }
    }
    fn root() -> SceneReleaseAsset {
        let scene = cell_3d::document::SceneDocument::new("Released Scene");
        let data = SceneRuntimeData::from_scene(&scene, &BTreeMap::new()).unwrap();
        SceneReleaseAsset {
            source: source(2),
            kind: AssetKind::Scene,
            format: None,
            descriptor: Arc::from(data.encode(Default::default()).unwrap()),
            blocks: BTreeMap::new(),
        }
    }
    #[test]
    fn released_scene_uses_published_identity_without_author_attachment() {
        pollster::block_on(async {
            let root = root();
            let content_id = BlobId::for_bytes(b"logical release");
            let snapshot = prepare_release_scene(
                &root,
                &[root.clone()],
                content_id,
                &OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(snapshot.source_identity.unwrap().root, Some(root.source));
            assert_eq!(snapshot.source_identity.unwrap().source_stamp, content_id);
            assert!(snapshot.scene.attachment.is_none());
        });
    }
    #[test]
    fn corrupt_or_foreign_asset_never_becomes_an_empty_successful_scene() {
        pollster::block_on(async {
            let root = root();
            let bad = SceneReleaseAsset {
                source: source(4),
                kind: AssetKind::Model,
                format: None,
                descriptor: Arc::from(&b"{}"[..]),
                blocks: BTreeMap::new(),
            };
            assert!(
                prepare_release_scene(
                    &root,
                    &[root.clone(), bad],
                    BlobId::for_bytes(b"release"),
                    &OperationContext::default()
                )
                .await
                .is_err()
            );
            let mut wrong = root.clone();
            wrong.source.project = ProjectId::from_bytes([9; 16]).unwrap();
            assert!(
                prepare_release_scene(
                    &root,
                    &[wrong],
                    BlobId::for_bytes(b"release"),
                    &OperationContext::default()
                )
                .await
                .is_err()
            );
        });
    }
    fn exact_prefab_fixture() -> (
        SceneReleaseAsset,
        SceneReleaseAsset,
        SceneReleaseAsset,
        SceneReleaseAsset,
        SceneReleaseAsset,
    ) {
        use cell_3d::document::*;
        let root_key = source(2);
        let prefab_key = source(4);
        let old_key = source(6);
        let new_key = ResourceSourceKey {
            revision: AssetRevisionId::from_bytes([77; 16]).unwrap(),
            ..old_key
        };
        let old_version = ResourceVersion {
            asset: old_key.asset,
            revision: old_key.revision,
        };
        let new_version = ResourceVersion {
            asset: new_key.asset,
            revision: new_key.revision,
        };
        let old_document =
            AssetDocument::decode(include_bytes!("../../three_d/tests/fixtures/model-v1.json"))
                .unwrap();
        let mut new_document = old_document.clone();
        let AssetData::Model(model) = &mut new_document.data else {
            unreachable!()
        };
        model.nodes[0].transform.translation[0] = 20.;
        let geometry: Arc<[u8]> =
            Arc::from(include_bytes!("../../three_d/tests/fixtures/triangle-v1.bin").as_slice());
        let blocks = BTreeMap::from([(BlobId::for_bytes(&geometry), geometry)]);
        let old = SceneReleaseAsset {
            source: old_key,
            kind: AssetKind::Model,
            format: None,
            descriptor: Arc::from(old_document.encode().unwrap()),
            blocks: blocks.clone(),
        };
        let new = SceneReleaseAsset {
            source: new_key,
            kind: AssetKind::Model,
            format: None,
            descriptor: Arc::from(new_document.encode().unwrap()),
            blocks,
        };
        let mut prefab = PrefabDocument::new(prefab_key.asset, "Exact historical Model");
        let renderer = SceneComponentId::from_bytes([81; 16]).unwrap();
        prefab
            .scene
            .entities
            .get_mut(&prefab.root)
            .unwrap()
            .components
            .push(renderer);
        prefab.scene.components.insert(
            renderer,
            SceneComponent {
                id: renderer,
                entity: prefab.root,
                kind: SceneComponentKind::MeshRenderer {
                    model: old_key.asset,
                    material_bindings: Vec::new(),
                    cast_shadows: false,
                    receive_shadows: false,
                },
            },
        );
        let prefab = SceneReleaseAsset {
            source: prefab_key,
            kind: AssetKind::Prefab,
            format: None,
            descriptor: Arc::from(
                PrefabRuntimeData::from_prefab(
                    &prefab,
                    &BTreeMap::from([(old_key.asset, old_version)]),
                )
                .unwrap()
                .encode(Default::default())
                .unwrap(),
            ),
            blocks: BTreeMap::new(),
        };
        let mut scene = PrefabDocument::new(root_key.asset, "Parent Scene").scene;
        let entity = scene.roots[0];
        let instance = PrefabInstanceId::from_bytes([82; 16]).unwrap();
        let component = SceneComponentId::from_bytes([83; 16]).unwrap();
        let owner = scene.entities.get_mut(&entity).unwrap();
        owner.prefab_source = Some(PrefabSource {
            prefab: prefab_key.asset,
            instance,
            local_key: "root".into(),
        });
        owner.components.push(component);
        scene.components.insert(
            component,
            SceneComponent {
                id: component,
                entity,
                kind: SceneComponentKind::PrefabInstance {
                    prefab: prefab_key.asset,
                    instance,
                    local_to_entity: BTreeMap::from([("root".into(), entity)]),
                    material_bindings: Vec::new(),
                },
            },
        );
        let root = SceneReleaseAsset {
            source: root_key,
            kind: AssetKind::Scene,
            format: None,
            descriptor: Arc::from(
                SceneRuntimeData::from_scene(
                    &scene,
                    &BTreeMap::from([(
                        prefab_key.asset,
                        ResourceVersion {
                            asset: prefab_key.asset,
                            revision: prefab_key.revision,
                        },
                    )]),
                )
                .unwrap()
                .encode(Default::default())
                .unwrap(),
            ),
            blocks: BTreeMap::new(),
        };
        let extra_key = source(10);
        let mut extra_scene =
            PrefabDocument::new(extra_key.asset, "Another Scene with the new Model").scene;
        let extra_entity = extra_scene.roots[0];
        extra_scene
            .entities
            .get_mut(&extra_entity)
            .unwrap()
            .components
            .push(renderer);
        extra_scene.components.insert(
            renderer,
            SceneComponent {
                id: renderer,
                entity: extra_entity,
                kind: SceneComponentKind::MeshRenderer {
                    model: new_key.asset,
                    material_bindings: Vec::new(),
                    cast_shadows: false,
                    receive_shadows: false,
                },
            },
        );
        let extra = SceneReleaseAsset {
            source: extra_key,
            kind: AssetKind::Scene,
            format: None,
            descriptor: Arc::from(
                SceneRuntimeData::from_scene(
                    &extra_scene,
                    &BTreeMap::from([(new_key.asset, new_version)]),
                )
                .unwrap()
                .encode(Default::default())
                .unwrap(),
            ),
            blocks: BTreeMap::new(),
        };
        (root, prefab, old, new, extra)
    }
    #[test]
    fn prefab_exact_old_model_is_not_shadowed_by_other_scene_or_package_order() {
        pollster::block_on(async {
            let (root, prefab, old, new, extra) = exact_prefab_fixture();
            let old_version = ResourceVersion {
                asset: old.source.asset,
                revision: old.source.revision,
            };
            let new_version = ResourceVersion {
                asset: new.source.asset,
                revision: new.source.revision,
            };
            for assets in [
                vec![
                    root.clone(),
                    prefab.clone(),
                    old.clone(),
                    new.clone(),
                    extra.clone(),
                ],
                vec![
                    new.clone(),
                    extra.clone(),
                    prefab.clone(),
                    root.clone(),
                    old.clone(),
                ],
            ] {
                let snapshot = prepare_release_scene(
                    &root,
                    &assets,
                    BlobId::for_bytes(b"same exact closure"),
                    &OperationContext::default(),
                )
                .await
                .unwrap();
                assert_eq!(snapshot.current_versions[&old.source.asset], old_version);
                assert_eq!(
                    snapshot.resources.models[&old.source.asset].version,
                    old_version
                );
                assert_eq!(snapshot.projection.draws.len(), 1);
                assert_eq!(
                    snapshot.projection.draws[0].geometry.model().unwrap().model,
                    old_version
                );
                assert_eq!(
                    snapshot.projection.draws[0].world.transform_point([0.; 3])[0],
                    0.
                );
                assert!(snapshot.effect_models.contains_key(&old_version));
                assert!(!snapshot.effect_models.contains_key(&new_version));
            }
        });
    }
    #[test]
    fn one_render_closure_rejects_conflicting_model_selections_instead_of_overwriting() {
        use cell_3d::document::*;
        pollster::block_on(async {
            let (mut root, prefab, old, new, extra) = exact_prefab_fixture();
            let data = SceneRuntimeData::decode(&root.descriptor, Default::default()).unwrap();
            let mut current = data.current_version_map().unwrap();
            current.insert(
                new.source.asset,
                ResourceVersion {
                    asset: new.source.asset,
                    revision: new.source.revision,
                },
            );
            let mut scene = data.to_scene().unwrap();
            let entity = scene.roots[0];
            let renderer = SceneComponentId::from_bytes([84; 16]).unwrap();
            scene
                .entities
                .get_mut(&entity)
                .unwrap()
                .components
                .push(renderer);
            scene.components.insert(
                renderer,
                SceneComponent {
                    id: renderer,
                    entity,
                    kind: SceneComponentKind::MeshRenderer {
                        model: new.source.asset,
                        material_bindings: Vec::new(),
                        cast_shadows: false,
                        receive_shadows: false,
                    },
                },
            );
            root.descriptor = Arc::from(
                SceneRuntimeData::from_scene(&scene, &current)
                    .unwrap()
                    .encode(Default::default())
                    .unwrap(),
            );
            let error = prepare_release_scene(
                &root,
                &[root.clone(), prefab, old, new, extra],
                BlobId::for_bytes(b"conflict"),
                &OperationContext::default(),
            )
            .await
            .unwrap_err();
            assert_eq!(error.code(), ResourceErrorCode::Unsupported);
            assert!(error.provider_message().contains("conflicting versions"));
        });
    }

    #[test]
    fn explicit_model_and_prefab_dependency_pins_establish_indexed_selections() {
        // Exact descriptor-dependency records have no ambient/current lookup.
        // Exercise the same selector called by every decoded Scene/Prefab DTO.
        let model = source(20);
        let prefab = source(22);
        let mut selected = BTreeMap::new();
        merge_indexed_dependency(&mut selected, model, &AssetKind::Model).unwrap();
        merge_indexed_dependency(&mut selected, prefab, &AssetKind::Prefab).unwrap();
        assert_eq!(selected[&model.asset].revision, model.revision);
        assert_eq!(selected[&prefab.asset].revision, prefab.revision);
        let conflicting = ResourceSourceKey {
            revision: AssetRevisionId::from_bytes([99; 16]).unwrap(),
            ..model
        };
        assert_eq!(
            merge_indexed_dependency(&mut selected, conflicting, &AssetKind::Model)
                .unwrap_err()
                .code(),
            ResourceErrorCode::Unsupported
        );
        assert_eq!(selected[&model.asset].revision, model.revision);
        for kind in [
            AssetKind::Audio,
            AssetKind::Material,
            AssetKind::Texture,
            AssetKind::Animation,
        ] {
            merge_indexed_dependency(&mut selected, conflicting, &kind).unwrap();
            assert_eq!(selected[&model.asset].revision, model.revision);
        }
    }
    #[test]
    fn explicit_prefab_root_pin_ignores_newer_prefab_in_the_same_package() {
        pollster::block_on(async {
            let (root, prefab, old, new, extra) = exact_prefab_fixture();
            let mut newer_prefab = prefab.clone();
            newer_prefab.source.revision = AssetRevisionId::from_bytes([98; 16]).unwrap();
            let original =
                PrefabRuntimeData::decode(&prefab.descriptor, Default::default()).unwrap();
            newer_prefab.descriptor = Arc::from(
                PrefabRuntimeData::from_prefab(
                    &original.to_prefab().unwrap(),
                    &BTreeMap::from([(
                        new.source.asset,
                        ResourceVersion {
                            asset: new.source.asset,
                            revision: new.source.revision,
                        },
                    )]),
                )
                .unwrap()
                .encode(Default::default())
                .unwrap(),
            );
            let old_version = ResourceVersion {
                asset: old.source.asset,
                revision: old.source.revision,
            };
            let snapshot = prepare_release_scene(
                &prefab,
                &[root, newer_prefab, old.clone(), prefab.clone(), new, extra],
                BlobId::for_bytes(b"explicit Prefab root pin"),
                &OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(snapshot.source_identity.unwrap().root, Some(prefab.source));
            assert_eq!(
                snapshot.resources.models[&old.source.asset].version,
                old_version
            );
            assert_eq!(
                snapshot.projection.draws[0].geometry.model().unwrap().model,
                old_version
            );
            assert_eq!(
                snapshot.projection.draws[0].world.transform_point([0.; 3])[0],
                0.
            );
        });
    }
    #[test]
    fn explicit_audio_versions_coexist_without_becoming_one_current_selection() {
        use cell_3d::document::*;
        pollster::block_on(async {
            let mut root = root();
            let first = source(30);
            let second = ResourceSourceKey {
                revision: AssetRevisionId::from_bytes([97; 16]).unwrap(),
                ..first
            };
            let mut scene = PrefabDocument::new(root.source.asset, "Two explicit audio pins").scene;
            let entity = scene.roots[0];
            for (ordinal, key) in [first, second].into_iter().enumerate() {
                let component = SceneComponentId::from_bytes([100 + ordinal as u8; 16]).unwrap();
                scene
                    .entities
                    .get_mut(&entity)
                    .unwrap()
                    .components
                    .push(component);
                scene.components.insert(
                    component,
                    SceneComponent {
                        id: component,
                        entity,
                        kind: SceneComponentKind::AudioSource(cell_3d::audio::AudioSource {
                            clip: Some(AssetRef {
                                asset: key.asset,
                                revision: Some(key.revision),
                            }),
                            ..Default::default()
                        }),
                    },
                );
            }
            let data = SceneRuntimeData::from_scene(&scene, &BTreeMap::new()).unwrap();
            assert!(data.current_versions.is_empty());
            root.descriptor = Arc::from(data.encode(Default::default()).unwrap());
            // Valid minimal PCM WAVs; decoder/device activation is a separate Host gate.
            let wav = |sample: i16| {
                let mut bytes = b"RIFF".to_vec();
                bytes.extend(38u32.to_le_bytes());
                bytes.extend(b"WAVEfmt ");
                bytes.extend(16u32.to_le_bytes());
                bytes.extend(1u16.to_le_bytes());
                bytes.extend(1u16.to_le_bytes());
                bytes.extend(8000u32.to_le_bytes());
                bytes.extend(16000u32.to_le_bytes());
                bytes.extend(2u16.to_le_bytes());
                bytes.extend(16u16.to_le_bytes());
                bytes.extend(b"data");
                bytes.extend(2u32.to_le_bytes());
                bytes.extend(sample.to_le_bytes());
                bytes
            };
            let one = SceneReleaseAsset {
                source: first,
                kind: AssetKind::Audio,
                format: Some("wav".into()),
                descriptor: Arc::from(wav(0)),
                blocks: BTreeMap::new(),
            };
            let two = SceneReleaseAsset {
                source: second,
                kind: AssetKind::Audio,
                format: Some("wav".into()),
                descriptor: Arc::from(wav(1)),
                blocks: BTreeMap::new(),
            };
            let snapshot = prepare_release_scene(
                &root,
                &[root.clone(), one.clone(), two.clone()],
                BlobId::for_bytes(b"two audio versions"),
                &OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(snapshot.audios.len(), 2);
            assert!(!snapshot.current_versions.contains_key(&first.asset));
            assert_eq!(
                snapshot.audios[&ResourceVersion {
                    asset: first.asset,
                    revision: first.revision
                }],
                one.descriptor
            );
            assert_eq!(
                snapshot.audios[&ResourceVersion {
                    asset: second.asset,
                    revision: second.revision
                }],
                two.descriptor
            );
        });
    }

    #[test]
    fn sibling_scenes_reuse_canonical_geometry_and_gaussian_with_one_cache_budget() {
        use cell_3d::document::*;
        pollster::block_on(async {
            let (mut root, prefab, old, new, extra) = exact_prefab_fixture();
            let gaussian_key = source(17);
            let gaussian_version = ResourceVersion {
                asset: gaussian_key.asset,
                revision: gaussian_key.revision,
            };
            let data = SceneRuntimeData::decode(&root.descriptor, Default::default()).unwrap();
            let mut current = data.current_version_map().unwrap();
            current.insert(gaussian_key.asset, gaussian_version);
            let mut scene = data.to_scene().unwrap();
            let entity = scene.roots[0];
            let component = SceneComponentId::from_bytes([112; 16]).unwrap();
            scene
                .entities
                .get_mut(&entity)
                .unwrap()
                .components
                .push(component);
            scene.components.insert(
                component,
                SceneComponent {
                    id: component,
                    entity,
                    kind: SceneComponentKind::GaussianRenderer {
                        source: gaussian_key.asset,
                    },
                },
            );
            root.descriptor = Arc::from(
                SceneRuntimeData::from_scene(&scene, &current)
                    .unwrap()
                    .encode(Default::default())
                    .unwrap(),
            );
            let mut splat = vec![0u8; 32];
            for i in 3..6 {
                splat[i * 4..i * 4 + 4].copy_from_slice(&1f32.to_le_bytes());
            }
            splat[24..28].copy_from_slice(&[255, 0, 128, 255]);
            splat[28..].copy_from_slice(&[255, 128, 128, 128]);
            let gaussian = SceneReleaseAsset {
                source: gaussian_key,
                kind: AssetKind::Custom("gaussian-splat".into()),
                format: Some("splat".into()),
                descriptor: Arc::from(splat),
                blocks: BTreeMap::new(),
            };
            let mut sibling = root.clone();
            sibling.source = source(15);
            let assets = vec![
                root.clone(),
                sibling.clone(),
                prefab,
                old,
                new,
                extra,
                gaussian,
            ];
            let cache = Arc::new(ResourceCache::new(Default::default()));
            let context = OperationContext::default();
            let first = prepare_release_scene_with_cache(
                &root,
                &assets,
                BlobId::for_bytes(b"shared cache"),
                &context,
                cache.clone(),
            )
            .await
            .unwrap();
            let preparations = cache.stats().preparations;
            assert!(preparations > 0);
            let second = prepare_release_scene_with_cache(
                &sibling,
                &assets,
                BlobId::for_bytes(b"shared cache"),
                &context,
                cache.clone(),
            )
            .await
            .unwrap();
            assert_eq!(cache.stats().preparations, preparations);
            assert!(Arc::ptr_eq(
                &first.gaussians[&gaussian_version],
                &second.gaussians[&gaussian_version]
            ));
            let first_ref = first.projection.draws[0].geometry.model().unwrap();
            let model = &first.effect_models[&first_ref.model];
            let key = PrimitiveKey {
                model: first_ref.model,
                primitive: first_ref.primitive.clone(),
            };
            assert!(Arc::ptr_eq(
                &first.prepared.primitive(&key, model).unwrap(),
                &second.prepared.primitive(&key, model).unwrap()
            ));
            let mut budget = crate::scene_budget::SceneSourceBudget::default();
            budget.cache(&cache).unwrap();
            let once = budget.retained_bytes();
            budget.cache(&cache).unwrap();
            assert_eq!(budget.retained_bytes(), once);
            let first = Arc::new(first);
            let second = Arc::new(second);
            budget.source(&first).unwrap();
            budget.source(&second).unwrap();
            assert_eq!(budget.source_count(), 2);
        });
    }
}
