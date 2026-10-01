//! Import-local Prefab shell. Candidate resolution supplies real project asset identities.
use super::*;
use crate::asset::{AssetError, AssetRef, AssetResult};
use db::AssetId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PREFAB_MODEL_BINDING: &str = "model";
pub const PREFAB_ANIMATION_BINDING_PREFIX: &str = "animation/";
const MAX_DRAFT_BYTES: usize = 4096;
const MAX_ANIMATION_BINDINGS: u32 = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabImportDraft {
    pub schema_id: String,
    pub schema_version: u32,
    pub name: String,
    /// Numbered import bindings resolved in source animation order. V1 omits this field.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub animation_count: u32,
}
impl PrefabImportDraft {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_id: "cell.prefab_import".into(),
            schema_version: 1,
            name: name.into(),
            animation_count: 0,
        }
    }
    pub fn new_animated(name: impl Into<String>, animation_count: usize) -> AssetResult<Self> {
        let animation_count = u32::try_from(animation_count).map_err(|_| AssetError::Budget)?;
        let mut draft = Self {
            schema_id: "cell.prefab_import".into(),
            schema_version: 2,
            name: name.into(),
            animation_count,
        };
        if animation_count == 0 {
            draft.schema_version = 1;
        }
        draft.validate()?;
        Ok(draft)
    }
    pub fn animation_binding(index: usize) -> String {
        format!("{PREFAB_ANIMATION_BINDING_PREFIX}{index:04}")
    }
    pub fn validate(&self) -> AssetResult<()> {
        if self.schema_id != "cell.prefab_import" || !matches!(self.schema_version, 1 | 2) {
            return Err(AssetError::Unsupported);
        }
        if (self.schema_version == 1 && self.animation_count != 0)
            || (self.schema_version == 2
                && !(1..=MAX_ANIMATION_BINDINGS).contains(&self.animation_count))
        {
            return Err(AssetError::Invalid("Prefab draft animation bindings"));
        }
        if self.name.trim().is_empty()
            || self.name.len() > 256
            || self.name.chars().any(char::is_control)
        {
            return Err(AssetError::Invalid("Prefab draft name"));
        }
        Ok(())
    }
    pub fn decode(bytes: &[u8]) -> AssetResult<Self> {
        if bytes.len() > MAX_DRAFT_BYTES {
            return Err(AssetError::Budget);
        }
        let value: Self = serde_json::from_slice(bytes)?;
        value.validate()?;
        Ok(value)
    }
    pub fn encode(&self) -> AssetResult<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > MAX_DRAFT_BYTES {
            return Err(AssetError::Budget);
        }
        Ok(bytes)
    }
    pub fn resolve(
        &self,
        asset: AssetId,
        bindings: &BTreeMap<String, AssetRef>,
    ) -> AssetResult<PrefabDocument> {
        self.validate()?;
        if bindings.len() != self.animation_count as usize + 1 {
            return Err(AssetError::Invalid(if self.schema_version == 1 {
                "Prefab draft requires one Model binding"
            } else {
                "Prefab draft binding count"
            }));
        }
        let model = bindings
            .get(PREFAB_MODEL_BINDING)
            .ok_or(AssetError::Invalid("Prefab draft Model binding"))?;
        // Scene/Prefab stores AssetId references. Never silently discard an explicit revision pin.
        if model.revision.is_some() {
            return Err(AssetError::Invalid(if self.schema_version == 1 {
                "Prefab v1 cannot encode a pinned Model binding"
            } else {
                "Prefab cannot encode pinned bindings"
            }));
        }
        if model.asset == asset {
            return Err(AssetError::Invalid("Prefab cannot be its own Model"));
        }
        let mut clips = Vec::with_capacity(self.animation_count as usize);
        let mut referenced = std::collections::BTreeSet::from([model.asset]);
        for index in 0..self.animation_count as usize {
            let clip = bindings
                .get(&Self::animation_binding(index))
                .ok_or(AssetError::Invalid("Prefab draft Animation binding"))?;
            if clip.revision.is_some() {
                return Err(AssetError::Invalid("Prefab cannot encode pinned bindings"));
            }
            if clip.asset == asset || !referenced.insert(clip.asset) {
                return Err(AssetError::Invalid(
                    "Prefab draft bindings must reference distinct external assets",
                ));
            }
            clips.push(clip.asset);
        }
        let mut prefab = PrefabDocument::new(asset, &self.name);
        let ids = cell_id::NamespacedIdGenerator::new(*asset.as_raw());
        let renderer = ids.derive("prefab/root/mesh-renderer");
        prefab
            .scene
            .entities
            .get_mut(&prefab.root)
            .expect("fresh Prefab root")
            .components
            .push(renderer);
        if prefab
            .scene
            .components
            .insert(
                renderer,
                SceneComponent {
                    id: renderer,
                    entity: prefab.root,
                    kind: SceneComponentKind::MeshRenderer {
                        model: model.asset,
                        materials: Vec::new(),
                        material_bindings: Vec::new(),
                        cast_shadows: true,
                        receive_shadows: true,
                    },
                },
            )
            .is_some()
        {
            return Err(AssetError::Invalid("generated Prefab identity collision"));
        }
        if !clips.is_empty() {
            let animator = ids.derive("prefab/root/animator");
            prefab
                .scene
                .entities
                .get_mut(&prefab.root)
                .expect("fresh Prefab root")
                .components
                .push(animator);
            if prefab
                .scene
                .components
                .insert(
                    animator,
                    SceneComponent {
                        id: animator,
                        entity: prefab.root,
                        kind: SceneComponentKind::Animator {
                            controller: None,
                            clips,
                            autoplay: true,
                            speed: 1.0,
                        },
                    },
                )
                .is_some()
            {
                return Err(AssetError::Invalid("generated Prefab identity collision"));
            }
        }
        prefab
            .validate()
            .map_err(|_| AssetError::Invalid("generated Prefab document"))?;
        Ok(prefab)
    }
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}
