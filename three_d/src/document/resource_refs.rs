//! Pure Scene/Prefab resource-reference discovery shared by Project and publication.
//! Behavior program references belong to the compiler/binding plan, not this geometry view.
use super::{SceneComponentKind as C, SceneDocument, SceneValue};
use crate::asset::AssetRef;
use db::{AssetId, AssetKind, AssetRevisionId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneResourceReference {
    pub asset: AssetId,
    pub pinned_revision: Option<AssetRevisionId>,
    pub expected_kind: Option<AssetKind>,
}
fn reference(value: AssetRef, kind: Option<AssetKind>) -> SceneResourceReference {
    SceneResourceReference {
        asset: value.asset,
        pinned_revision: value.revision,
        expected_kind: kind,
    }
}
fn current(asset: AssetId, kind: AssetKind) -> SceneResourceReference {
    reference(
        AssetRef {
            asset,
            revision: None,
        },
        Some(kind),
    )
}
pub fn scene_base_references(scene: &SceneDocument) -> Vec<SceneResourceReference> {
    let mut refs = Vec::new();
    for entity in scene.entities.values() {
        if let Some(source) = &entity.prefab_source {
            refs.push(current(source.prefab, AssetKind::Prefab));
        }
    }
    for component in scene.components.values() {
        match &component.kind {
            C::UiSurface(surface) => {
                if let Some(value) = surface.source {
                    refs.push(reference(value, Some(crate::ui_surface::ui_asset_kind())));
                }
            }
            C::MeshRenderer { model, .. } | C::SkinnedMeshRenderer { model, .. } => {
                refs.push(current(*model, AssetKind::Model))
            }
            C::Animator {
                controller, clips, ..
            } => {
                if let Some(id) = controller {
                    refs.push(current(*id, AssetKind::Animation));
                }
                refs.extend(clips.iter().map(|id| current(*id, AssetKind::Animation)));
            }
            C::GaussianRenderer { source } => {
                refs.push(current(*source, AssetKind::Custom("gaussian-splat".into())))
            }
            C::PrefabInstance { prefab, .. } => refs.push(current(*prefab, AssetKind::Prefab)),
            C::Custom { properties, .. } => {
                refs.extend(properties.values().filter_map(|v| match v {
                    SceneValue::Asset(asset) => Some(reference(
                        AssetRef {
                            asset: *asset,
                            revision: None,
                        },
                        None,
                    )),
                    _ => None,
                }));
            }
            C::Transform(_)
            | C::AudioSource(_)
            | C::AudioListener(_)
            | C::Effect(_)
            | C::PlaneMesh(_)
            | C::CubeMesh(_)
            | C::CircleMesh(_)
            | C::UvSphereMesh(_)
            | C::CylinderMesh(_)
            | C::ConeMesh(_)
            | C::TorusMesh(_)
            | C::GridMesh(_)
            | C::Curve(_)
            | C::Camera { .. }
            | C::OrbitCameraController(_)
            | C::PlanarMoveCameraController(_)
            | C::FlyCameraController(_)
            | C::PointLight(_)
            | C::DirectionalLight(_)
            | C::SpotLight(_)
            | C::AreaLight(_) => {}
        }
    }
    refs
}
pub fn scene_material_references(scene: &SceneDocument) -> Vec<SceneResourceReference> {
    let mut refs = Vec::new();
    for component in scene.components.values() {
        if let Some(surface) = crate::parametric::ParametricMesh::from_component(&component.kind)
            .map(|m| m.surface().clone())
            .or_else(|| {
                crate::parametric::ParametricCurve::from_component(&component.kind)
                    .map(|c| c.surface().clone())
            })
            && let Some(value) = surface.material
        {
            refs.push(reference(value, Some(AssetKind::Material)));
        }
        match &component.kind {
            C::MeshRenderer {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    refs.push(current(binding.model, AssetKind::Model));
                    if let Some(value) = binding.material {
                        refs.push(reference(value, Some(AssetKind::Material)));
                    }
                }
            }
            C::PrefabInstance {
                material_bindings, ..
            } => {
                for binding in material_bindings {
                    refs.push(current(binding.prefab, AssetKind::Prefab));
                    refs.push(current(binding.model, AssetKind::Model));
                    if let Some(value) = binding.material {
                        refs.push(reference(value, Some(AssetKind::Material)));
                    }
                }
            }
            C::Transform(_)
            | C::UiSurface(_)
            | C::AudioSource(_)
            | C::AudioListener(_)
            | C::Effect(_)
            | C::PlaneMesh(_)
            | C::CubeMesh(_)
            | C::CircleMesh(_)
            | C::UvSphereMesh(_)
            | C::CylinderMesh(_)
            | C::ConeMesh(_)
            | C::TorusMesh(_)
            | C::GridMesh(_)
            | C::Curve(_)
            | C::SkinnedMeshRenderer { .. }
            | C::GaussianRenderer { .. }
            | C::Animator { .. }
            | C::Camera { .. }
            | C::OrbitCameraController(_)
            | C::PlanarMoveCameraController(_)
            | C::FlyCameraController(_)
            | C::PointLight(_)
            | C::DirectionalLight(_)
            | C::SpotLight(_)
            | C::AreaLight(_)
            | C::Custom { .. } => {}
        }
    }
    refs
}
pub fn scene_effect_references(scene: &SceneDocument) -> Vec<SceneResourceReference> {
    let mut refs = Vec::new();
    for component in scene.components.values() {
        if let C::Effect(effect) = &component.kind {
            refs.push(reference(
                effect.effect,
                Some(AssetKind::Custom("cell.effect".into())),
            ));
            refs.extend(
                effect
                    .clip_phase_maps
                    .iter()
                    .map(|map| reference(map.clip, Some(AssetKind::Animation))),
            );
            for target in effect.targets() {
                if let Some(node) = target.model_node() {
                    refs.push(reference(node.model, Some(AssetKind::Model)));
                }
            }
        }
    }
    refs
}
pub fn scene_audio_references(scene: &SceneDocument) -> Vec<SceneResourceReference> {
    scene
        .components
        .values()
        .filter_map(|component| match &component.kind {
            C::AudioSource(source) => source
                .clip
                .map(|clip| reference(clip, Some(AssetKind::Audio))),
            _ => None,
        })
        .collect()
}
pub fn scene_runtime_references(scene: &SceneDocument) -> Vec<SceneResourceReference> {
    let mut refs = scene_base_references(scene);
    refs.extend(scene_material_references(scene));
    refs.extend(scene_effect_references(scene));
    refs.extend(scene_audio_references(scene));
    refs
}

/// Visits every exact `AssetRef` stored inside a `SceneComponentKind` exhaustively.
/// When a `UiSurface` source asset is rewritten to a different asset ID, its copied node ID
/// is remapped to stay bound to the destination UI document.
pub fn visit_component_exact_asset_refs_mut<E>(
    kind: &mut C,
    mut visit: impl FnMut(&mut AssetRef) -> Result<(), E>,
) -> Result<(), E> {
    match kind {
        C::PlaneMesh(_)
        | C::CubeMesh(_)
        | C::CircleMesh(_)
        | C::UvSphereMesh(_)
        | C::CylinderMesh(_)
        | C::ConeMesh(_)
        | C::TorusMesh(_)
        | C::GridMesh(_) => {
            if let Some(mut mesh) = crate::parametric::ParametricMesh::from_component(kind) {
                if let Some(material) = &mut mesh.surface_mut().material {
                    visit(material)?;
                }
                *kind = mesh.into_component();
            }
        }
        C::Curve(_) => {
            if let Some(mut curve) = crate::parametric::ParametricCurve::from_component(kind) {
                if let Some(material) = &mut curve.surface_mut().material {
                    visit(material)?;
                }
                *kind = curve.into_component();
            }
        }
        C::UiSurface(surface) => {
            if let Some(mut source) = surface.source {
                let source_asset = source.asset;
                visit(&mut source)?;
                surface.source = Some(source);
                if source_asset != source.asset {
                    surface.remap_copied_node(source.asset);
                }
            }
        }
        C::AudioSource(source) => {
            if let Some(clip) = &mut source.clip {
                visit(clip)?;
            }
        }
        C::MeshRenderer {
            material_bindings, ..
        } => {
            for binding in material_bindings {
                if let Some(material) = &mut binding.material {
                    visit(material)?;
                }
            }
        }
        C::PrefabInstance {
            material_bindings, ..
        } => {
            for binding in material_bindings {
                if let Some(material) = &mut binding.material {
                    visit(material)?;
                }
            }
        }
        C::Effect(effect) => {
            visit(&mut effect.effect)?;
            for map in &mut effect.clip_phase_maps {
                visit(&mut map.clip)?;
            }
            let mut result = Ok(());
            effect.visit_targets_mut(|target| {
                if result.is_ok()
                    && let Some(node) = target.model_node_mut()
                    && let Err(error) = visit(&mut node.model)
                {
                    result = Err(error);
                }
            });
            result?;
        }
        C::Transform(_)
        | C::AudioListener(_)
        | C::SkinnedMeshRenderer { .. }
        | C::GaussianRenderer { .. }
        | C::Animator { .. }
        | C::Camera { .. }
        | C::OrbitCameraController(_)
        | C::PlanarMoveCameraController(_)
        | C::FlyCameraController(_)
        | C::PointLight(_)
        | C::DirectionalLight(_)
        | C::SpotLight(_)
        | C::AreaLight(_)
        | C::Custom { .. } => {}
    }
    Ok(())
}
