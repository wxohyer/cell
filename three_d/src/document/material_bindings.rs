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
                    materials,
                    material_bindings,
                    ..
                } => {
                    count = count.saturating_add(material_bindings.len());
                    if self.schema_version == 1 && !material_bindings.is_empty() {
                        return Err(invalid("bindings require Scene v2"));
                    }
                    if self.schema_version >= 2 && !materials.is_empty() {
                        return Err(invalid("v2 cannot contain positional materials"));
                    }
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
                    overrides,
                    material_bindings,
                    ..
                } => {
                    count = count.saturating_add(material_bindings.len());
                    if self.schema_version == 1 && !material_bindings.is_empty() {
                        return Err(invalid("bindings require Scene v2"));
                    }
                    if self.schema_version >= 2 && !overrides.is_empty() {
                        return Err(invalid("v2 cannot contain legacy property overrides"));
                    }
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
                // The new contract does not infer a stable mapping for skinned renderers.
                SceneComponentKind::SkinnedMeshRenderer { materials, .. }
                    if self.schema_version >= 2 && !materials.is_empty() =>
                {
                    return Err(invalid("v2 cannot contain positional skinned materials"));
                }
                _ => {}
            }
            if count > 16_384 {
                return Err(invalid("material binding budget exceeded"));
            }
        }
        Ok(())
    }

    /// Explicit, lossless upgrade only. Callers publish the result through Project migration.
    pub fn migrate_material_bindings(&self) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION {
            return Ok(None);
        }
        if self
            .components
            .values()
            .any(|component| match &component.kind {
                SceneComponentKind::MeshRenderer { materials, .. }
                | SceneComponentKind::SkinnedMeshRenderer { materials, .. } => {
                    !materials.is_empty()
                }
                SceneComponentKind::PrefabInstance { overrides, .. } => !overrides.is_empty(),
                _ => false,
            })
        {
            return Err(SceneDocumentError::LegacyMaterialMigration);
        }
        let mut upgraded = self.clone();
        upgraded.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }
}

impl PrefabDocument {
    pub fn migrate_material_bindings(&self) -> Result<Option<Self>, PrefabDocumentError> {
        self.validate()?;
        let Some(scene) = self.scene.migrate_material_bindings()? else {
            return Ok(None);
        };
        let mut upgraded = self.clone();
        upgraded.schema_version = scene.schema_version;
        upgraded.scene = scene;
        upgraded.validate()?;
        Ok(Some(upgraded))
    }
}
