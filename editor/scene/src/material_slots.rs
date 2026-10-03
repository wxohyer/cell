//! Bounded Inspector rows derived from the same immutable resources as the viewport.
use std::collections::BTreeMap;

use cell_3d::{asset::*, document::*, projection::*};
use cell_project::{ProjectSessionErrorCode as Code, ProjectSessionPortError as Error};

use crate::{SceneMaterialTarget, SceneMaterialValue, SceneResourceSnapshot};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneMaterialSlot {
    pub target: SceneMaterialTarget,
    pub label: String,
    pub binding: ResolvedMaterialBinding,
    pub value: SceneMaterialValue,
}

impl SceneResourceSnapshot {
    /// Includes inactive renderers and slots unused by primitives. Ordinals are labels only;
    /// edits retain the full stable target. The selected entity has its own cumulative budget.
    pub fn material_slots(
        &self,
        entity: SceneEntityId,
        max_slots: usize,
    ) -> Result<Vec<SceneMaterialSlot>, Error> {
        if !self.scene.entities.contains_key(&entity) {
            return Err(error(Code::InvalidTarget, "selected entity is absent"));
        }
        let mut rows = Vec::new();
        let scene_ordinals = renderer_ordinals(&self.scene);
        for component in self
            .scene
            .components
            .values()
            .filter(|c| c.entity == entity)
        {
            if let Some(surface) = crate::parametric_editing::surface(&component.kind) {
                if rows.len() >= max_slots {
                    return Err(error(Code::BudgetExceeded, "material slot budget exceeded"));
                }
                rows.push(SceneMaterialSlot {
                    target: SceneMaterialTarget::Generated {
                        entity,
                        component: component.id,
                    },
                    label: format!(
                        "{} · surface",
                        crate::parametric_editing::label(&component.kind).unwrap()
                    ),
                    binding: resolve_material_inheritance(surface.material, None, None),
                    value: surface
                        .material
                        .map_or(SceneMaterialValue::None, SceneMaterialValue::Material),
                });
            }
            match &component.kind {
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings,
                    ..
                } => {
                    let overrides: BTreeMap<_, _> = material_bindings
                        .iter()
                        .map(|b| ((b.model, &b.slot), b.material))
                        .collect();
                    for (index, slot) in self
                        .slots(*model, max_slots.saturating_sub(rows.len()))?
                        .into_iter()
                        .enumerate()
                    {
                        let local = overrides.get(&(*model, &slot.id)).copied();
                        rows.push(SceneMaterialSlot {
                            target: SceneMaterialTarget::Renderer {
                                entity,
                                component: component.id,
                                model: *model,
                                slot: slot.id.clone(),
                            },
                            label: format!(
                                "{} · Renderer {} · 槽 {}",
                                self.scene.entities[&entity].name,
                                scene_ordinals[&component.id],
                                index + 1
                            ),
                            binding: resolve_material_inheritance(slot.material, local, None),
                            value: SceneMaterialValue::from_override(local),
                        });
                    }
                }
                SceneComponentKind::PrefabInstance {
                    prefab,
                    material_bindings,
                    ..
                } => {
                    let definition = self
                        .resources
                        .prefabs
                        .get(prefab)
                        .ok_or_else(|| error(Code::NotFound, "saved Definition is absent"))?;
                    let definition_ordinals = renderer_ordinals(&definition.document.scene);
                    let instances: BTreeMap<_, _> = material_bindings
                        .iter()
                        .map(|b| {
                            (
                                (b.prefab, b.entity, b.component, b.model, &b.slot),
                                b.material,
                            )
                        })
                        .collect();
                    for renderer in definition.document.scene.components.values() {
                        let SceneComponentKind::MeshRenderer {
                            model,
                            material_bindings,
                            ..
                        } = &renderer.kind
                        else {
                            continue;
                        };
                        let overrides: BTreeMap<_, _> = material_bindings
                            .iter()
                            .map(|b| ((b.model, &b.slot), b.material))
                            .collect();
                        for (index, slot) in self
                            .slots(*model, max_slots.saturating_sub(rows.len()))?
                            .into_iter()
                            .enumerate()
                        {
                            let renderer_binding = overrides.get(&(*model, &slot.id)).copied();
                            let local = instances
                                .get(&(*prefab, renderer.entity, renderer.id, *model, &slot.id))
                                .copied();
                            rows.push(SceneMaterialSlot {
                                target: SceneMaterialTarget::Prefab {
                                    entity,
                                    component: component.id,
                                    prefab: *prefab,
                                    definition_entity: renderer.entity,
                                    definition_component: renderer.id,
                                    model: *model,
                                    slot: slot.id.clone(),
                                },
                                label: format!(
                                    "{} · Renderer {} · 槽 {}",
                                    definition.document.scene.entities[&renderer.entity].name,
                                    definition_ordinals[&renderer.id],
                                    index + 1
                                ),
                                binding: resolve_material_inheritance(
                                    slot.material,
                                    renderer_binding,
                                    local,
                                ),
                                value: SceneMaterialValue::from_override(local),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(rows)
    }

    fn slots(&self, model: db::AssetId, remaining: usize) -> Result<Vec<&MaterialSlot>, Error> {
        let model = self
            .resources
            .models
            .get(&model)
            .ok_or_else(|| error(Code::NotFound, "Model is absent"))?;
        if model.document.material_slots.len() > remaining {
            return Err(error(
                Code::BudgetExceeded,
                "selected entity material slot count",
            ));
        }
        let mut slots: Vec<_> = model.document.material_slots.iter().collect();
        slots.sort_by_key(|slot| &slot.id);
        Ok(slots)
    }
}

fn renderer_ordinals(scene: &SceneDocument) -> BTreeMap<SceneComponentId, usize> {
    let mut counts = BTreeMap::new();
    scene
        .components
        .values()
        .filter(|c| matches!(c.kind, SceneComponentKind::MeshRenderer { .. }))
        .map(|c| {
            let count = counts.entry(c.entity).or_insert(0);
            *count += 1;
            (c.id, *count)
        })
        .collect()
}
fn error(code: Code, message: &str) -> Error {
    Error::new(code, "Scene material slots", message)
}
