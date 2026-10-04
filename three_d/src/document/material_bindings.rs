//! Stable material targets; resource membership is checked by the project domain adapter.
use super::*;
use crate::asset::{AssetRef, LocalId};
use db::AssetId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshMaterialBinding {
    pub model: AssetId,
    pub slot: LocalId,
    /// A present binding with no material means explicitly unmaterialed; absence means inherit.
    pub material: Option<AssetRef>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabMaterialBinding {
    pub prefab: AssetId,
    pub entity: SceneEntityId,
    pub component: SceneComponentId,
    pub model: AssetId,
    pub slot: LocalId,
    pub material: Option<AssetRef>,
}

impl SceneDocument {
    pub(crate) fn validate_material_bindings(&self) -> Result<(), SceneDocumentError> {
        let invalid = SceneDocumentError::InvalidMaterialBinding;
        let mut count = 0usize;
        for component in self.components.values() {
            match &component.kind {
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings,
                    ..
                } => {
                    count = count.saturating_add(material_bindings.len());
                    let mut targets = BTreeSet::new();
                    for binding in material_bindings {
                        if binding.model != *model
                            || !targets.insert((&binding.model, &binding.slot))
                        {
                            return Err(invalid("duplicate or foreign Model slot target"));
                        }
                    }
                }
                SceneComponentKind::PrefabInstance {
                    prefab,
                    material_bindings,
                    ..
                } => {
                    count = count.saturating_add(material_bindings.len());
                    let mut targets = BTreeSet::new();
                    for binding in material_bindings {
                        if binding.prefab != *prefab
                            || !targets.insert((
                                binding.prefab,
                                binding.entity,
                                binding.component,
                                binding.model,
                                &binding.slot,
                            ))
                        {
                            return Err(invalid("duplicate or foreign Definition target"));
                        }
                    }
                }
                _ => {}
            }
            if count > 16_384 {
                return Err(invalid("material binding budget exceeded"));
            }
        }
        Ok(())
    }
}
