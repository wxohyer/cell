//! Read-only FX instances expanded from authorized author documents and Prefab definitions.
use crate::{SceneResourceSnapshot, SceneSourceProvenance};
use cell_3d::{
    asset::{AssetRef, LocalId},
    document::*,
    projection::*,
};
use cell_project::{ProjectSessionErrorCode as Code, ProjectSessionPortError as Error};
use db::AssetId;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct SceneEffectInstance {
    pub entity: ProjectedEntityId,
    pub component: ProjectedComponentId,
    pub effect: ResourceVersion,
    pub binding: EffectComponent,
    pub anchors: BTreeMap<LocalId, SceneEffectAnchor>,
    pub animator: Option<ProjectedComponentId>,
}
#[derive(Clone, Debug)]
pub struct SceneEffectAnchor {
    pub entity: ProjectedEntityId,
    pub component: ProjectedComponentId,
    pub model_node: Option<EffectModelNode>,
    pub offset: SceneTransform,
}
fn invalid(s: impl Into<String>) -> Error {
    Error::new(Code::InvalidTarget, "resolve Scene effects", s)
}
fn projected(
    target: &EffectTarget,
    asset: AssetId,
    instance: Option<PrefabInstanceId>,
    standalone_prefab: bool,
) -> Result<(ProjectedEntityId, ProjectedComponentId), Error> {
    let path = match target {
        EffectTarget::PrefabLocal { .. } if standalone_prefab && instance.is_none() => None,
        EffectTarget::PrefabLocal { .. } => {
            Some(instance.ok_or_else(|| invalid("Prefab-local target outside instance"))?)
        }
        EffectTarget::Scene {
            scene,
            instance_path,
            ..
        } => {
            if *scene != asset || instance.is_some() {
                return Err(invalid("Effect target document mismatch"));
            }
            instance_path.first().copied()
        }
    };
    Ok(match path {
        Some(instance) => (
            ProjectedEntityId::Prefab {
                instance,
                entity: target.entity(),
            },
            ProjectedComponentId::Prefab {
                instance,
                component: target.component(),
            },
        ),
        None => (
            ProjectedEntityId::Author(target.entity()),
            ProjectedComponentId::Author(target.component()),
        ),
    })
}
impl SceneResourceSnapshot {
    /// Resolve a Model/Animation pin to this snapshot's current view only when the
    /// complete frozen closure proves that clean author bytes equal that exact saved
    /// revision. The returned version is a disposable view key, never an author pin.
    /// Historical/foreign pins, dirty author data and absent Published proofs fail.
    pub fn resolve_effect_current_version(
        &self,
        reference: AssetRef,
    ) -> Result<ResourceVersion, Error> {
        let current = *self
            .current_versions
            .get(&reference.asset)
            .filter(|version| version.asset == reference.asset)
            .ok_or_else(|| invalid("Effect current resource version missing"))?;
        let model = self.effect_models.contains_key(&current)
            || self
                .resources
                .models
                .get(&current.asset)
                .is_some_and(|model| model.version == current);
        let animation = self.animations.contains_key(&current);
        if model == animation {
            return Err(invalid(
                "Effect current Model/Animation descriptor missing or ambiguous",
            ));
        }
        let Some(pin) = reference.revision else {
            return Ok(current);
        };
        if pin == current.revision {
            return Ok(current);
        }
        let pinned = ResourceVersion {
            asset: reference.asset,
            revision: pin,
        };
        if (model && !self.effect_models.contains_key(&pinned))
            || (animation && !self.animations.contains_key(&pinned))
        {
            return Err(invalid(
                "Effect pinned Model/Animation descriptor missing from frozen closure",
            ));
        }
        let Some(SceneSourceProvenance::Author {
            project_revision,
            fingerprint,
            dirty: false,
            saved_revision: Some(saved),
            ..
        }) = self.resource_provenance(current)
        else {
            return Err(invalid(
                "Effect pin differs from current view without a clean Author proof",
            ));
        };
        let Some(SceneSourceProvenance::Published {
            revision,
            content_hash,
        }) = self.resource_provenance(pinned)
        else {
            return Err(invalid(
                "Effect pin has no exact Published proof in frozen closure",
            ));
        };
        if *project_revision != self.project_revision
            || *saved != pin
            || *revision != pin
            || fingerprint != content_hash
        {
            return Err(invalid(
                "Effect pin differs from the proven current author baseline",
            ));
        }
        Ok(current)
    }

    /// Complete per-instance identities; an unresolved/stale binding fails the whole query.
    pub fn effect_instances(&self) -> Result<Vec<SceneEffectInstance>, Error> {
        self.effect_instances_for_projection(&self.projection)
    }
    /// Resolve immutable author bindings against a caller's runtime projection.
    pub fn effect_instances_for_projection(
        &self,
        projection: &SceneProjection,
    ) -> Result<Vec<SceneEffectInstance>, Error> {
        self.effect_instances_for_runtime_projection(projection, &Default::default())
    }
    /// Runtime destruction removes outputs that belong to or depend on a retired
    /// instance. Author bindings remain present and strict default queries are unchanged.
    pub fn effect_instances_for_runtime_projection(
        &self,
        projection: &SceneProjection,
        retired: &std::collections::BTreeSet<PrefabInstanceId>,
    ) -> Result<Vec<SceneEffectInstance>, Error> {
        let mut result = vec![];
        self.append_effects(&self.scene, None, projection, retired, &mut result)?;
        for component in self.scene.components.values() {
            if let SceneComponentKind::PrefabInstance {
                prefab, instance, ..
            } = component.kind
            {
                let definition = self
                    .resources
                    .prefabs
                    .get(&prefab)
                    .ok_or_else(|| invalid("missing Effect Prefab definition"))?;
                if retired.contains(&instance) {
                    continue;
                }
                self.append_effects(
                    &definition.document.scene,
                    Some(instance),
                    projection,
                    retired,
                    &mut result,
                )?;
            }
        }
        let mut particles = 0usize;
        for instance in &result {
            let effect = &self.effects[&instance.effect];
            particles += effect
                .max_particle_candidates()
                .map_err(|e| invalid(e.to_string()))?;
        }
        let mut unique_textures = std::collections::BTreeSet::new();
        for instance in &result {
            for resource in &self.effects[&instance.effect].resources {
                if resource.kind != cell_3d::effects::ResourceKind::Texture {
                    continue;
                }
                let cell_3d::effects::EffectResourceSource::Asset(r) = resource.source else {
                    return Err(invalid("Effect alias unresolved"));
                };
                let version = r
                    .revision
                    .map(|revision| ResourceVersion {
                        asset: r.asset,
                        revision,
                    })
                    .or_else(|| self.current_versions.get(&r.asset).copied())
                    .ok_or_else(|| invalid("Effect texture version absent"))?;
                unique_textures.insert(version);
            }
        }
        let mut texture_bytes = 0u64;
        for version in unique_textures {
            let texture = self
                .textures
                .get(&version)
                .ok_or_else(|| invalid("Effect texture absent"))?;
            texture_bytes += texture
                .mips
                .iter()
                .map(|m| m.width as u64 * m.height as u64 * 4)
                .sum::<u64>();
        }
        if texture_bytes > 128 * 1024 * 1024 {
            return Err(invalid("Scene Effect texture residency exceeds 128 MiB"));
        }
        if particles > 16384 {
            return Err(invalid("Scene effect particle budget exceeds 16384"));
        }
        if result.len() > 8 {
            return Err(invalid("Scene effect instance budget exceeds 8"));
        }
        Ok(result)
    }
    fn append_effects(
        &self,
        scene: &SceneDocument,
        instance: Option<PrefabInstanceId>,
        projection: &SceneProjection,
        retired: &std::collections::BTreeSet<PrefabInstanceId>,
        out: &mut Vec<SceneEffectInstance>,
    ) -> Result<(), Error> {
        let standalone_prefab = instance.is_none()
            && self
                .provenance
                .as_ref()
                .is_some_and(|p| p.root_domain == "cell.prefab");
        for c in scene.components.values() {
            let SceneComponentKind::Effect(binding) = &c.kind else {
                continue;
            };
            let is_retired = |target: &EffectTarget| matches!(target,EffectTarget::Scene {instance_path,..} if instance_path.first().is_some_and(|i|retired.contains(i)));
            if binding.anchors.values().any(|a| is_retired(&a.target))
                || matches!(&binding.clock,EffectClockBinding::Animator {target} if is_retired(target))
            {
                continue;
            }
            let (entity, component) = match instance {
                Some(instance) => (
                    ProjectedEntityId::Prefab {
                        instance,
                        entity: c.entity,
                    },
                    ProjectedComponentId::Prefab {
                        instance,
                        component: c.id,
                    },
                ),
                None => (
                    ProjectedEntityId::Author(c.entity),
                    ProjectedComponentId::Author(c.id),
                ),
            };
            if !binding.enabled
                || !projection
                    .entities
                    .iter()
                    .any(|e| e.id == entity && e.active)
            {
                continue;
            }
            let effect = match binding.effect.revision {
                Some(revision) => ResourceVersion {
                    asset: binding.effect.asset,
                    revision,
                },
                None => *self
                    .current_versions
                    .get(&binding.effect.asset)
                    .ok_or_else(|| invalid("Effect revision missing"))?,
            };
            let resource = self
                .effects
                .get(&effect)
                .ok_or_else(|| invalid("Effect resource missing"))?;
            if resource.anchors.len() != binding.anchors.len() {
                return Err(invalid("Effect anchor count mismatch"));
            }
            let mut anchors = BTreeMap::new();
            for anchor in &resource.anchors {
                let bound = binding
                    .anchors
                    .get(&anchor.id)
                    .ok_or_else(|| invalid("Effect anchor missing"))?;
                let (entity, component) =
                    projected(&bound.target, self.scene_asset, instance, standalone_prefab)?;
                if !projection.entities.iter().any(|e| e.id == entity) {
                    return Err(invalid("Effect anchor entity missing"));
                }
                let model_node = bound
                    .target
                    .model_node()
                    .map(|node| {
                        let version = self.resolve_effect_current_version(node.model)?;
                        let model = self
                            .resources
                            .models
                            .get(&version.asset)
                            .filter(|model| model.version == version)
                            .ok_or_else(|| {
                                invalid("Effect anchor Model view differs from renderer")
                            })?;
                        if !model
                            .document
                            .nodes
                            .iter()
                            .any(|candidate| candidate.id == node.node)
                        {
                            return Err(invalid("Effect anchor Model node missing"));
                        }
                        // Only this derived instance uses the private projection key. The
                        // source Scene/Prefab binding and its persisted pin stay unchanged.
                        Ok::<EffectModelNode, Error>(EffectModelNode {
                            model: AssetRef {
                                asset: version.asset,
                                revision: Some(version.revision),
                            },
                            node: node.node.clone(),
                        })
                    })
                    .transpose()?;
                anchors.insert(
                    anchor.id.clone(),
                    SceneEffectAnchor {
                        entity,
                        component,
                        model_node,
                        offset: bound.offset,
                    },
                );
            }
            let animator = match &binding.clock {
                EffectClockBinding::Scene { .. } => None,
                EffectClockBinding::Animator { target } => {
                    Some(projected(target, self.scene_asset, instance, standalone_prefab)?.1)
                }
            };
            out.push(SceneEffectInstance {
                entity,
                component,
                effect,
                binding: binding.clone(),
                anchors,
                animator,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct SceneAnimatorRenderer {
    pub entity: ProjectedEntityId,
    pub component: ProjectedComponentId,
    pub model: ResourceVersion,
}
impl SceneResourceSnapshot {
    /// Resolve one Animator's explicit subtree, rejecting missing/ambiguous renderers and clips
    /// targeting foreign Model nodes. Matching an asset elsewhere in the Scene is never a fallback.
    pub fn resolve_animator_renderer(
        &self,
        animator: ProjectedComponentId,
        clip: cell_3d::asset::AssetRef,
    ) -> Result<SceneAnimatorRenderer, Error> {
        self.resolve_animator_renderer_for_projection(animator, clip, &self.projection)
    }
    /// Same strict identity checks, with runtime world/active state supplied by the caller.
    pub fn resolve_animator_renderer_for_projection(
        &self,
        animator: ProjectedComponentId,
        clip: cell_3d::asset::AssetRef,
        projection: &SceneProjection,
    ) -> Result<SceneAnimatorRenderer, Error> {
        let (document, id, instance) = match animator {
            ProjectedComponentId::Author(id) => (&self.scene, id, None),
            ProjectedComponentId::Prefab {
                instance,
                component,
            } => {
                let prefab = self
                    .scene
                    .components
                    .values()
                    .find_map(|c| match c.kind {
                        SceneComponentKind::PrefabInstance {
                            instance: i,
                            prefab,
                            ..
                        } if i == instance => Some(prefab),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("Animator Prefab instance missing"))?;
                (
                    &self
                        .resources
                        .prefabs
                        .get(&prefab)
                        .ok_or_else(|| invalid("Animator Prefab definition missing"))?
                        .document
                        .scene,
                    component,
                    Some(instance),
                )
            }
        };
        let component = document
            .components
            .get(&id)
            .ok_or_else(|| invalid("Animator component missing"))?;
        let SceneComponentKind::Animator { clips, .. } = &component.kind else {
            return Err(invalid("clock target is not Animator"));
        };
        if !clips.contains(&clip.asset) {
            return Err(invalid("clip does not belong to Animator"));
        }
        let version = self.resolve_effect_current_version(clip)?;
        let root = instance
            .map(|instance| ProjectedEntityId::Prefab {
                instance,
                entity: component.entity,
            })
            .unwrap_or(ProjectedEntityId::Author(component.entity));
        let parents: BTreeMap<_, _> = projection
            .entities
            .iter()
            .map(|e| (e.id, e.parent))
            .collect();
        let belongs = |mut entity: ProjectedEntityId| {
            for _ in 0..=parents.len() {
                if entity == root {
                    return true;
                }
                let Some(Some(parent)) = parents.get(&entity) else {
                    return false;
                };
                entity = *parent;
            }
            false
        };
        let mut renderers = BTreeMap::new();
        for draw in &projection.draws {
            if belongs(draw.entity) && draw.geometry.model().is_some() {
                renderers
                    .entry(draw.id.component)
                    .or_insert((draw.entity, draw.geometry.model().unwrap().model));
            }
        }
        if renderers.len() != 1 {
            return Err(invalid(
                "Animator subtree must contain exactly one renderer",
            ));
        }
        let (component, (entity, model)) = renderers.into_iter().next().unwrap();
        let clip = self
            .animations
            .get(&version)
            .ok_or_else(|| invalid("Animator clip data missing"))?;
        let model_data = self
            .resources
            .models
            .get(&model.asset)
            .filter(|m| m.version == model)
            .ok_or_else(|| invalid("Animator Model version missing"))?;
        if clip
            .clip
            .tracks
            .iter()
            .any(|t| !model_data.document.nodes.iter().any(|n| n.id == t.node))
        {
            return Err(invalid(
                "Animator clip contains nodes outside its renderer Model",
            ));
        }
        Ok(SceneAnimatorRenderer {
            entity,
            component,
            model,
        })
    }
}

impl SceneResourceSnapshot {
    /// Turn a selected projected component into a complete author binding. Display names are never
    /// interpreted as identities. Model-node targets pin the currently rendered Model revision.
    pub fn effect_target_for_component(
        &self,
        target: ProjectedComponentId,
        node: Option<LocalId>,
    ) -> Result<EffectTarget, Error> {
        let (component, instance_path) = match target {
            ProjectedComponentId::Author(id) => (
                self.scene
                    .components
                    .get(&id)
                    .ok_or_else(|| invalid("Effect target component absent"))?,
                vec![],
            ),
            ProjectedComponentId::Prefab {
                instance,
                component,
            } => {
                let prefab = self
                    .scene
                    .components
                    .values()
                    .find_map(|c| match c.kind {
                        SceneComponentKind::PrefabInstance {
                            instance: i,
                            prefab,
                            ..
                        } if i == instance => Some(prefab),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("Effect target Prefab instance absent"))?;
                let definition = self
                    .resources
                    .prefabs
                    .get(&prefab)
                    .ok_or_else(|| invalid("Effect target Prefab definition absent"))?;
                (
                    definition
                        .document
                        .scene
                        .components
                        .get(&component)
                        .ok_or_else(|| invalid("Effect target definition component absent"))?,
                    vec![instance],
                )
            }
        };
        if !matches!(
            component.kind,
            SceneComponentKind::Transform(_)
                | SceneComponentKind::MeshRenderer { .. }
                | SceneComponentKind::SkinnedMeshRenderer { .. }
                | SceneComponentKind::Animator { .. }
        ) {
            return Err(invalid(
                "Effect targets require Transform, renderer or Animator components",
            ));
        }
        let model_node = if let Some(node) = node {
            let model = match component.kind {
                SceneComponentKind::MeshRenderer { model, .. }
                | SceneComponentKind::SkinnedMeshRenderer { model, .. } => model,
                _ => return Err(invalid("Model-node target requires renderer component")),
            };
            let model = self
                .resources
                .models
                .get(&model)
                .ok_or_else(|| invalid("Effect target Model absent"))?;
            if !model.document.nodes.iter().any(|n| n.id == node) {
                return Err(invalid("Effect target Model node absent"));
            }
            Some(EffectModelNode {
                model: cell_3d::asset::AssetRef {
                    asset: model.version.asset,
                    revision: Some(model.version.revision),
                },
                node,
            })
        } else {
            None
        };
        Ok(EffectTarget::Scene {
            scene: self.scene_asset,
            entity: component.entity,
            component: component.id,
            instance_path,
            model_node,
        })
    }
    /// A hierarchy selection maps to its unique Transform, including expanded Prefab entities.
    pub fn effect_transform_target(
        &self,
        entity: ProjectedEntityId,
    ) -> Result<EffectTarget, Error> {
        let target = match entity {
            ProjectedEntityId::Author(entity) => {
                let component = self
                    .scene
                    .entities
                    .get(&entity)
                    .and_then(|e| {
                        e.components.iter().find(|id| {
                            matches!(
                                self.scene.components[*id].kind,
                                SceneComponentKind::Transform(_)
                            )
                        })
                    })
                    .ok_or_else(|| invalid("Effect target Transform absent"))?;
                ProjectedComponentId::Author(*component)
            }
            ProjectedEntityId::Prefab { instance, entity } => {
                let prefab = self
                    .scene
                    .components
                    .values()
                    .find_map(|c| match c.kind {
                        SceneComponentKind::PrefabInstance {
                            instance: i,
                            prefab,
                            ..
                        } if i == instance => Some(prefab),
                        _ => None,
                    })
                    .ok_or_else(|| invalid("Effect target instance absent"))?;
                let scene = &self
                    .resources
                    .prefabs
                    .get(&prefab)
                    .ok_or_else(|| invalid("Effect target definition absent"))?
                    .document
                    .scene;
                let component = scene
                    .entities
                    .get(&entity)
                    .and_then(|e| {
                        e.components.iter().find(|id| {
                            scene
                                .components
                                .get(*id)
                                .is_some_and(|c| matches!(c.kind, SceneComponentKind::Transform(_)))
                        })
                    })
                    .ok_or_else(|| invalid("Effect target Transform absent"))?;
                ProjectedComponentId::Prefab {
                    instance,
                    component: *component,
                }
            }
        };
        self.effect_target_for_component(target, None)
    }
}
