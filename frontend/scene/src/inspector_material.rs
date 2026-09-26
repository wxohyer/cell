//! Material-slot presentation identities. The host supplies authorized choices and commits.
use std::sync::Arc;

use cell_3d::{asset::AssetRef, document::SceneEntityId, projection::ResolvedMaterialBinding};
use db::{AssetId, AssetRevisionId};
use scene_editor::SceneResourceSnapshot;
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

/// Transient material Inspector selection and presentation. Authorized choices
/// are supplied lazily by the Host; this state never owns a material asset.
#[derive(Default)]
pub struct MaterialEditState {
    owner: Option<(db::ProjectId, AssetId, Option<SceneEntityId>)>,
    selected_target: Option<SceneMaterialTarget>,
    cache: Option<MaterialCache>,
    presented: Option<Arc<MaterialPresentation>>,
    frame: Option<Arc<MaterialPresentation>>,
    generation: u64,
    gesture_blocked: bool,
}

impl MaterialEditState {
    pub fn block_preview(&mut self, pointer_down: bool) {
        self.presented = None;
        self.frame = None;
        self.gesture_blocked |= pointer_down;
    }

    pub fn context(
        &mut self,
        snapshot: Option<&SceneResourceSnapshot>,
        version: Option<SceneInspectorVersion>,
        entity: Option<SceneEntityId>,
        inspector_is_editor: bool,
        ready: bool,
        options: impl FnOnce() -> Result<Vec<MaterialOption>, String>,
    ) -> (Option<MaterialContext>, Option<String>) {
        let Some((snapshot, version)) = snapshot.zip(version).filter(|_| inspector_is_editor)
        else {
            return (None, None);
        };
        if self
            .cache
            .as_ref()
            .is_none_or(|cache| cache.version != version || cache.entity != entity)
        {
            let slots = match entity
                .map(|entity| snapshot.material_slots(entity, 1024))
                .transpose()
            {
                Ok(slots) => slots
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| MaterialSlot {
                        target: row.target,
                        label: row.label,
                        binding: row.binding,
                        value: row.value,
                    })
                    .collect::<Vec<_>>(),
                Err(error) => return (None, Some(error.to_string())),
            };
            let options = match options() {
                Ok(options) => options,
                Err(error) => return (None, Some(error)),
            };
            self.cache = Some(MaterialCache {
                version,
                entity,
                slots: slots.into(),
                options: options.into(),
            });
        }
        let cache = self.cache.as_ref().expect("validated material cache");
        let slots = cache.slots.clone();
        let owner = (version.0, version.1, entity);
        if self.owner != Some(owner) {
            self.selected_target = None;
            self.owner = Some(owner);
        }
        let selected = self
            .selected_target
            .as_ref()
            .and_then(|target| slots.iter().position(|slot| &slot.target == target))
            .or_else(|| (!slots.is_empty()).then_some(0));
        self.selected_target = selected.map(|index| slots[index].target.clone());
        (
            Some(MaterialContext {
                version,
                entity,
                slots,
                selected,
                options: cache.options.clone(),
                legacy: snapshot.scene.schema_version == 1,
                enabled: ready,
            }),
            None,
        )
    }

    pub fn accept_context(&mut self, context: Option<MaterialContext>, pointer_down: bool) -> bool {
        let mut previous = self.presented.as_ref().map(|p| p.context.clone());
        let availability_changed =
            previous.as_ref().map(|p| p.enabled) != context.as_ref().map(|p| p.enabled);
        if let Some(previous) = &mut previous {
            previous.enabled = context.as_ref().is_some_and(|p| p.enabled);
        }
        let changed = previous.as_ref() != context.as_ref();
        if changed || availability_changed {
            if changed {
                self.gesture_blocked |= pointer_down;
                self.generation = self
                    .generation
                    .checked_add(1)
                    .expect("material presentation generation exhausted");
            }
            self.presented = context.map(|context| {
                Arc::new(MaterialPresentation {
                    generation: self.generation,
                    context,
                })
            });
        }
        changed
    }

    pub fn presented(&self) -> Option<&MaterialPresentation> {
        self.presented.as_deref()
    }

    pub fn frame(&self) -> Option<&MaterialPresentation> {
        self.frame.as_deref()
    }

    pub fn gesture_blocked(&self) -> bool {
        self.gesture_blocked
    }

    pub fn begin_frame(
        &mut self,
        previously_down: bool,
        primary_down: bool,
        primary_released: bool,
        primary_pressed: bool,
        cancelled: bool,
    ) {
        self.frame = self.presented.clone();
        if !previously_down && !primary_down && !primary_released {
            self.gesture_blocked = false;
        }
        if primary_pressed {
            self.gesture_blocked = false;
        }
        if cancelled {
            self.frame = None;
            self.gesture_blocked = primary_down;
        }
    }

    pub fn select_target(&mut self, target: SceneMaterialTarget) {
        self.selected_target = Some(target);
        self.frame = None;
    }

    pub fn retire_frame(&mut self) {
        self.frame = None;
    }

    pub fn cancel_for_execution(&mut self) {
        self.frame = None;
        self.gesture_blocked = true;
    }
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

    #[test]
    fn presentation_change_invalidates_same_frame_material_action() {
        let mut ids = cell_id::SystemIdGenerator;
        let context = MaterialContext {
            version: (ids.generate(), ids.generate(), ProjectRevision::new(4), 3),
            entity: None,
            slots: Arc::from([]),
            selected: None,
            options: Arc::from([]),
            legacy: false,
            enabled: true,
        };
        let mut state = MaterialEditState::default();
        assert!(state.accept_context(Some(context.clone()), false));
        state.begin_frame(false, false, false, false, false);
        let old_generation = state.frame().unwrap().generation;
        assert!(!state.accept_context(
            Some(MaterialContext {
                enabled: false,
                ..context.clone()
            }),
            false
        ));
        assert_eq!(state.presented().unwrap().generation, old_generation);
        assert!(state.accept_context(
            Some(MaterialContext {
                legacy: true,
                enabled: false,
                ..context
            }),
            false
        ));
        assert_ne!(state.presented().unwrap().generation, old_generation);
        assert_eq!(state.frame().unwrap().generation, old_generation);
        state.cancel_for_execution();
        assert!(state.frame().is_none());
        assert!(state.gesture_blocked());
    }
}
