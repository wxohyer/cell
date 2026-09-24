//! Material-slot presentation identities. The host supplies authorized choices and commits.
use std::sync::Arc;

use cell_3d::{asset::AssetRef, document::SceneEntityId, projection::ResolvedMaterialBinding};
use db::{AssetId, AssetRevisionId};
use scene_editor::{SceneMaterialTarget, SceneMaterialValue};

use crate::inspector_transform::SceneInspectorVersion;

pub type MaterialOption = (AssetId, String, AssetRevisionId);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialSlot {
    pub target: SceneMaterialTarget,
    pub label: String,
    pub binding: ResolvedMaterialBinding,
    pub value: SceneMaterialValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialContext {
    pub version: SceneInspectorVersion,
    pub entity: Option<SceneEntityId>,
    pub slots: Arc<[MaterialSlot]>,
    pub selected: Option<usize>,
    pub options: Arc<[MaterialOption]>,
    pub legacy: bool,
    pub enabled: bool,
}

pub struct MaterialCache {
    pub version: SceneInspectorVersion,
    pub entity: Option<SceneEntityId>,
    pub slots: Arc<[MaterialSlot]>,
    pub options: Arc<[MaterialOption]>,
}

pub struct MaterialPresentation {
    pub generation: u64,
    pub context: MaterialContext,
}

impl MaterialPresentation {
    pub fn key(&self, value: &str) -> String {
        format!("{}:{value}", self.generation)
    }

    pub fn slot_key(&self, slot: &MaterialSlot) -> String {
        self.key(&slot.target.selection_key())
    }

    pub fn selected(&self) -> Option<&MaterialSlot> {
        self.context
            .selected
            .and_then(|index| self.context.slots.get(index))
    }

    pub fn material_value(&self, key: &str) -> Option<SceneMaterialValue> {
        if key == self.key("inherit") {
            return Some(SceneMaterialValue::Inherit);
        }
        if key == self.key("none") {
            return Some(SceneMaterialValue::None);
        }
        let pinned = self.selected().is_some_and(|slot| {
            matches!(slot.value, SceneMaterialValue::Material(reference) if reference.revision.is_some())
        });
        self.context
            .options
            .iter()
            .find_map(|(asset, _, revision)| {
                (key == self.key(&asset.to_string())).then(|| {
                    if let Some(SceneMaterialValue::Material(reference)) =
                        self.selected().map(|slot| slot.value)
                        && reference.asset == *asset
                    {
                        return SceneMaterialValue::Material(reference);
                    }
                    SceneMaterialValue::Material(AssetRef {
                        asset: *asset,
                        revision: pinned.then_some(*revision),
                    })
                })
            })
    }

    pub fn pin_value(&self, checked: bool) -> Option<SceneMaterialValue> {
        let SceneMaterialValue::Material(reference) = self.selected()?.value else {
            return None;
        };
        if reference.revision.is_some() == checked {
            return Some(SceneMaterialValue::Material(reference));
        }
        let revision = if checked {
            Some(
                self.context
                    .options
                    .iter()
                    .find(|option| option.0 == reference.asset)?
                    .2,
            )
        } else {
            None
        };
        Some(SceneMaterialValue::Material(AssetRef {
            revision,
            ..reference
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{asset::LocalId, document::SceneComponentId, projection::MaterialBindingSource};
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectRevision;

    #[test]
    fn slot_keys_reject_old_generation_and_pin_toggles_preserve_asset() {
        let mut ids = cell_id::SystemIdGenerator;
        let material = ids.generate();
        let pinned_revision = ids.generate();
        let current_revision = ids.generate();
        let reference = AssetRef {
            asset: material,
            revision: Some(pinned_revision),
        };
        let row = MaterialSlot {
            target: SceneMaterialTarget::Renderer {
                entity: ids.generate(),
                component: ids.generate::<SceneComponentId>(),
                model: ids.generate(),
                slot: LocalId::new("surface").unwrap(),
            },
            label: "surface".into(),
            binding: ResolvedMaterialBinding {
                model_default: None,
                renderer_override: None,
                instance_override: None,
                effective: Some(reference),
                source: MaterialBindingSource::Renderer,
            },
            value: SceneMaterialValue::Material(reference),
        };
        let presentation = MaterialPresentation {
            generation: 7,
            context: MaterialContext {
                version: (ids.generate(), ids.generate(), ProjectRevision::new(1), 2),
                entity: Some(row.target.entity()),
                slots: vec![row].into(),
                selected: Some(0),
                options: vec![(material, "Material".into(), current_revision)].into(),
                legacy: false,
                enabled: true,
            },
        };
        let key = presentation.key(&material.to_string());
        assert_eq!(
            presentation.material_value(&key),
            Some(SceneMaterialValue::Material(reference))
        );
        assert_eq!(
            presentation.pin_value(false),
            Some(SceneMaterialValue::Material(AssetRef {
                revision: None,
                ..reference
            }))
        );
        assert_eq!(
            MaterialPresentation {
                generation: 8,
                context: presentation.context.clone(),
            }
            .material_value(&key),
            None
        );
    }
}
