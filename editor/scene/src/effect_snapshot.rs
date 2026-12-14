//! Author proof and author-target adapters to the shared Scene Effect expansion.
use crate::{SceneResourceSnapshot, SceneSourceProvenance};
use cell_3d::{
    asset::{AssetRef, LocalId},
    document::*,
    projection::*,
};
use cell_project::{ProjectSessionErrorCode as Code, ProjectSessionPortError as Error};
use editor_resources::scene_effects::SceneEffectView;
pub use editor_resources::scene_effects::{
    SceneAnimatorRenderer, SceneEffectAnchor, SceneEffectInstance,
};
fn invalid(s: impl Into<String>) -> Error {
    Error::new(Code::InvalidTarget, "resolve Scene effects", s)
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

    pub fn effect_instances(&self) -> Result<Vec<SceneEffectInstance>, Error> {
        SceneEffectView::new(self)
            .effect_instances()
            .map_err(editor_resources::into_project_error)
    }
    pub fn effect_instances_for_projection(
        &self,
        projection: &SceneProjection,
    ) -> Result<Vec<SceneEffectInstance>, Error> {
        SceneEffectView::new(self)
            .effect_instances_for_projection(projection)
            .map_err(editor_resources::into_project_error)
    }
    pub fn effect_instances_for_runtime_projection(
        &self,
        projection: &SceneProjection,
        retired: &std::collections::BTreeSet<PrefabInstanceId>,
    ) -> Result<Vec<SceneEffectInstance>, Error> {
        SceneEffectView::new(self)
            .effect_instances_for_runtime_projection(projection, retired)
            .map_err(editor_resources::into_project_error)
    }
    pub fn resolve_animator_renderer(
        &self,
        animator: ProjectedComponentId,
        clip: AssetRef,
    ) -> Result<SceneAnimatorRenderer, Error> {
        SceneEffectView::new(self)
            .resolve_animator_renderer(animator, clip)
            .map_err(editor_resources::into_project_error)
    }
    pub fn resolve_animator_renderer_for_projection(
        &self,
        animator: ProjectedComponentId,
        clip: AssetRef,
        projection: &SceneProjection,
    ) -> Result<SceneAnimatorRenderer, Error> {
        SceneEffectView::new(self)
            .resolve_animator_renderer_for_projection(animator, clip, projection)
            .map_err(editor_resources::into_project_error)
    }
}

impl SceneResourceSnapshot {
    /// Turn a selected projected component into a complete author binding. Display names are never
    /// interpreted as identities. Only published Model revisions can become author pins.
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
                    revision: match self.resource_provenance(model.version) {
                        Some(SceneSourceProvenance::Published { revision, .. }) => Some(*revision),
                        Some(SceneSourceProvenance::Author { .. }) | None => None,
                    },
                },
                node,
            })
        } else {
            None
        };
        if editor_resources::scene_effects::SceneSnapshotView::scene_root_kind(self)
            == crate::SceneRootKind::Prefab
        {
            if !instance_path.is_empty() {
                return Err(invalid(
                    "A Prefab definition requires a local Effect target",
                ));
            }
            return Ok(EffectTarget::PrefabLocal {
                entity: component.entity,
                component: component.id,
                model_node,
            });
        }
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

impl editor_resources::scene_effects::SceneSnapshotView for SceneResourceSnapshot {
    fn scene_snapshot(&self) -> &editor_resources::scene::SceneRuntimeSnapshot {
        &self.runtime
    }
    fn scene_root_kind(&self) -> editor_resources::scene::SceneRootKind {
        if self
            .provenance
            .as_ref()
            .is_some_and(|p| p.root_domain == "cell.prefab")
        {
            editor_resources::scene::SceneRootKind::Prefab
        } else {
            self.runtime.root_kind
        }
    }
    fn scene_source_identity(&self) -> Option<editor_resources::scene::SceneSourceIdentity> {
        self.runtime_source_identity().ok()
    }
    fn resolve_effect_version(
        &self,
        reference: AssetRef,
    ) -> Result<ResourceVersion, editor_resources::ResourceError> {
        self.resolve_effect_current_version(reference)
            .map_err(editor_resources::from_project_error)
    }
}
