//! Cross-resource FX identity checks owned by the Scene/Prefab domain.
use cell_3d::{
    asset::{AssetData, AssetDocument, AssetRef},
    document::*,
};
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference as Ref, ProjectDomainDescriptors,
    ProjectDomainRelationCheck as Check, ProjectErrorCode,
};
use db::{AssetId, AssetKind};
fn invalid(s: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, s.to_string())
}
fn r(a: AssetRef, k: AssetKind) -> Ref {
    Ref {
        asset: a.asset,
        pinned_revision: a.revision,
        expected_kind: Some(k),
    }
}
pub(crate) fn references(scene: &SceneDocument) -> Vec<Ref> {
    let mut refs = vec![];
    for c in scene.components.values() {
        if let SceneComponentKind::Effect(fx) = &c.kind {
            refs.push(r(fx.effect, crate::effect_asset_kind()));
            for map in &fx.clip_phase_maps {
                refs.push(r(map.clip, AssetKind::Animation));
            }
            for t in fx.targets() {
                if let Some(n) = t.model_node() {
                    refs.push(r(n.model, AssetKind::Model));
                }
            }
        }
    }
    refs
}
fn component_for_target(
    asset: AssetId,
    scene: &SceneDocument,
    is_prefab: bool,
    target: &EffectTarget,
    descriptors: &ProjectDomainDescriptors,
    missing: &mut Vec<Ref>,
) -> Result<Option<SceneComponent>, ProjectCommandError> {
    let mut definition = None;
    match target {
        EffectTarget::PrefabLocal { .. } if !is_prefab => {
            return Err(invalid(
                "prefab_local target is only valid in a Prefab definition",
            ));
        }
        EffectTarget::Scene {
            scene: owner,
            instance_path,
            ..
        } => {
            if is_prefab || *owner != asset {
                return Err(invalid("Effect target belongs to another author document"));
            }
            if let Some(instance) = instance_path.first() {
                let prefab = scene
                    .components
                    .values()
                    .find_map(|c| match c.kind {
                        SceneComponentKind::PrefabInstance {
                            instance: i,
                            prefab,
                            ..
                        } if i == *instance => Some(prefab),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("Effect target Prefab instance is absent"))?;
                if let Some(d) = descriptors.get(prefab, None) {
                    let p: PrefabDocument = serde_json::from_slice(&d.bytes).map_err(invalid)?;
                    p.validate().map_err(invalid)?;
                    definition = Some(p);
                } else {
                    missing.push(r(
                        AssetRef {
                            asset: prefab,
                            revision: None,
                        },
                        AssetKind::Prefab,
                    ));
                    return Ok(None);
                }
            }
        }
        _ => {}
    }
    let owner = definition.as_ref().map(|p| &p.scene).unwrap_or(scene);
    let entity = owner
        .entities
        .get(&target.entity())
        .ok_or_else(|| invalid("Effect target entity missing"))?;
    let component = owner
        .components
        .get(&target.component())
        .filter(|c| c.entity == entity.id && entity.components.contains(&c.id))
        .ok_or_else(|| invalid("Effect target component owner mismatch"))?;
    if let Some(n) = target.model_node() {
        let renderer_model = match component.kind {
            SceneComponentKind::MeshRenderer { model, .. }
            | SceneComponentKind::SkinnedMeshRenderer { model, .. } => model,
            _ => {
                return Err(invalid(
                    "Model node anchor must identify its renderer component",
                ));
            }
        };
        if renderer_model != n.model.asset {
            return Err(invalid("Effect anchor Model does not belong to renderer"));
        }
        if let Some(pin) = n.model.revision {
            if let Some(current) = descriptors.get(n.model.asset, None) {
                if current.revision != pin {
                    return Err(invalid(
                        "Effect anchor pin differs from renderer's current Model revision",
                    ));
                }
            } else {
                missing.push(r(
                    AssetRef {
                        asset: n.model.asset,
                        revision: None,
                    },
                    AssetKind::Model,
                ));
            }
        }
        if let Some(d) = descriptors.get(n.model.asset, n.model.revision) {
            let AssetData::Model(model) = AssetDocument::decode(&d.bytes).map_err(invalid)?.data
            else {
                return Err(invalid("anchor Model kind mismatch"));
            };
            if !model.nodes.iter().any(|node| node.id == n.node) {
                return Err(invalid("Effect Model node is absent"));
            }
        } else {
            missing.push(r(n.model, AssetKind::Model));
        }
    }
    Ok(Some(component.clone()))
}
pub(crate) fn validate(
    asset: AssetId,
    scene: &SceneDocument,
    is_prefab: bool,
    descriptors: &ProjectDomainDescriptors,
) -> Result<Check, ProjectCommandError> {
    let mut missing = vec![];
    for c in scene.components.values() {
        let SceneComponentKind::Effect(fx) = &c.kind else {
            continue;
        };
        let Some(d) = descriptors.get(fx.effect.asset, fx.effect.revision) else {
            missing.push(r(fx.effect, crate::effect_asset_kind()));
            continue;
        };
        if d.kind != crate::effect_asset_kind() {
            return Err(invalid("Effect reference kind mismatch"));
        }
        let AssetData::Effect(effect) = AssetDocument::decode(&d.bytes).map_err(invalid)?.data
        else {
            return Err(invalid("Effect descriptor kind mismatch"));
        };
        effect.validate_committed().map_err(invalid)?;
        if fx.anchors.len() != effect.anchors.len()
            || effect
                .anchors
                .iter()
                .any(|a| !fx.anchors.contains_key(&a.id))
            || fx.phase_offset_ticks.unsigned_abs() > effect.duration_ticks as u64
        {
            return Err(invalid(
                "Effect anchors or phase offset do not match resource",
            ));
        }
        for anchor in fx.anchors.values() {
            if let Some(c) = component_for_target(
                asset,
                scene,
                is_prefab,
                &anchor.target,
                descriptors,
                &mut missing,
            )? {
                if !matches!(
                    c.kind,
                    SceneComponentKind::Transform(_)
                        | SceneComponentKind::MeshRenderer { .. }
                        | SceneComponentKind::SkinnedMeshRenderer { .. }
                ) {
                    return Err(invalid("Effect anchor requires Transform or renderer"));
                }
            }
        }
        for map in &fx.clip_phase_maps {
            if map.phase_end_tick > effect.duration_ticks {
                return Err(invalid("Effect clip phase exceeds period"));
            }
            let c = component_for_target(
                asset,
                scene,
                is_prefab,
                &map.target,
                descriptors,
                &mut missing,
            )?;
            if let Some(c) = c {
                let SceneComponentKind::Animator { clips, .. } = c.kind else {
                    return Err(invalid("Effect clock target is not Animator"));
                };
                if !clips.contains(&map.clip.asset) {
                    return Err(invalid("Effect clock clip is absent from target Animator"));
                }
            }
            if let Some(pin) = map.clip.revision {
                if let Some(current) = descriptors.get(map.clip.asset, None) {
                    if current.revision != pin {
                        return Err(invalid(
                            "Effect phase clip pin differs from Animator's current clip revision",
                        ));
                    }
                } else {
                    missing.push(r(
                        AssetRef {
                            asset: map.clip.asset,
                            revision: None,
                        },
                        AssetKind::Animation,
                    ));
                }
            }
            if let Some(d) = descriptors.get(map.clip.asset, map.clip.revision) {
                let AssetData::Animation(a) =
                    AssetDocument::decode(&d.bytes).map_err(invalid)?.data
                else {
                    return Err(invalid("Effect mapped clip is not Animation"));
                };
                if a.clip.duration <= 0.0 {
                    return Err(invalid("Effect mapped clip duration must be positive"));
                }
            } else {
                missing.push(r(map.clip, AssetKind::Animation));
            }
        }
    }
    let mut unique = std::collections::BTreeSet::new();
    missing
        .retain(|r| unique.insert((r.asset, r.pinned_revision, format!("{:?}", r.expected_kind))));
    Ok(if missing.is_empty() {
        Check::Complete
    } else {
        Check::Require(missing)
    })
}
/// Copy resources only when the revision mapping can remain correct; exact pins are never floated.
pub(crate) fn remap_resources(
    fx: &mut EffectComponent,
    assets: &std::collections::BTreeMap<AssetId, AssetId>,
) -> Result<(), ProjectCommandError> {
    fn remap(
        r: &mut AssetRef,
        assets: &std::collections::BTreeMap<AssetId, AssetId>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(a) = assets.get(&r.asset) {
            if r.revision.is_some() {
                return Err(invalid(
                    "copying pinned Effect references requires an explicit revision mapping",
                ));
            }
            r.asset = *a;
        }
        Ok(())
    }
    remap(&mut fx.effect, assets)?;
    for m in &mut fx.clip_phase_maps {
        remap(&mut m.clip, assets)?;
    }
    let mut result = Ok(());
    fx.visit_targets_mut(|t| {
        if let Some(n) = t.model_node_mut() {
            if let Err(e) = remap(&mut n.model, assets) {
                result = Err(e);
            }
        }
    });
    result
}
