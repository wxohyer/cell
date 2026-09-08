//! Import-local Prefab shell. Candidate resolution supplies real project asset identities.
use super::*;
use crate::asset::{AssetError, AssetRef, AssetResult};
use db::AssetId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PREFAB_MODEL_BINDING: &str = "model";
const MAX_DRAFT_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabImportDraft {
    pub schema_id: String,
    pub schema_version: u32,
    pub name: String,
}
impl PrefabImportDraft {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_id: "cell.prefab_import".into(),
            schema_version: 1,
            name: name.into(),
        }
    }
    pub fn validate(&self) -> AssetResult<()> {
        if self.schema_id != "cell.prefab_import" || self.schema_version != 1 {
            return Err(AssetError::Unsupported);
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
        let bytes = serde_json::to_vec(self)?;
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
        if bindings.len() != 1 {
            return Err(AssetError::Invalid(
                "Prefab draft requires one Model binding",
            ));
        }
        let model = bindings
            .get(PREFAB_MODEL_BINDING)
            .ok_or(AssetError::Invalid("Prefab draft Model binding"))?;
        // Scene/Prefab v1 has AssetId references. Never silently discard an explicit revision pin.
        if model.revision.is_some() {
            return Err(AssetError::Invalid(
                "Prefab v1 cannot encode a pinned Model binding",
            ));
        }
        if model.asset == asset {
            return Err(AssetError::Invalid("Prefab cannot be its own Model"));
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
        prefab
            .validate()
            .map_err(|_| AssetError::Invalid("generated Prefab document"))?;
        Ok(prefab)
    }
}
