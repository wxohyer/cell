//! Import-local descriptions. They are resolved once by the project adapter, never stored as assets.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureBindingDraft {
    pub id: LocalId,
    pub usage: TextureUsage,
    pub color_space: ColorSpace,
    pub channels: TextureChannels,
    pub uv_set: u8,
    pub transform: TextureTransform,
    pub sampler: Sampler,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDraft {
    pub model: MaterialModel,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    pub textures: Vec<TextureBindingDraft>,
}
impl MaterialDraft {
    pub fn resolve(&self, bindings: &BTreeMap<String, AssetRef>) -> AssetResult<MaterialAsset> {
        require(
            bindings.len() == self.textures.len(),
            "material draft binding count",
        )?;
        let textures = self
            .textures
            .iter()
            .map(|draft| {
                let texture = *bindings
                    .get(draft.id.as_str())
                    .ok_or(AssetError::Invalid("missing texture draft binding"))?;
                Ok(TextureBinding {
                    id: draft.id.clone(),
                    texture,
                    usage: draft.usage,
                    color_space: draft.color_space,
                    channels: draft.channels,
                    uv_set: draft.uv_set,
                    transform: draft.transform,
                    sampler: draft.sampler,
                })
            })
            .collect::<AssetResult<Vec<_>>>()?;
        let material = MaterialAsset {
            model: self.model.clone(),
            alpha: self.alpha.clone(),
            double_sided: self.double_sided,
            textures,
        };
        material.validate()?;
        Ok(material)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ResourceDraftData {
    Model(ModelAsset),
    Material(MaterialDraft),
    Texture(TextureAsset),
    Animation(crate::animation::AnimationAsset),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceImportDraft {
    pub schema_id: String,
    pub schema_version: u32,
    pub data: ResourceDraftData,
}
impl ResourceImportDraft {
    pub fn new(data: ResourceDraftData) -> Self {
        let version = match &data {
            ResourceDraftData::Model(model) if model.skinning.is_some() => 3,
            ResourceDraftData::Model(model) if model.lighting.is_some() => 2,
            _ => 1,
        };
        Self {
            schema_id: "cell.resource_import".into(),
            schema_version: version,
            data,
        }
    }
    pub fn decode(bytes: &[u8]) -> AssetResult<Self> {
        if bytes.len() > MAX_ANIMATION_DESCRIPTOR_BYTES {
            return Err(AssetError::Budget);
        }
        let draft: Self = serde_json::from_slice(bytes)?;
        if bytes.len() > draft.descriptor_budget() {
            return Err(AssetError::Budget);
        }
        draft.validate_profile()?;
        Ok(draft)
    }
    pub fn encode(&self) -> AssetResult<Vec<u8>> {
        self.validate_profile()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > self.descriptor_budget() {
            return Err(AssetError::Budget);
        }
        Ok(bytes)
    }
    fn descriptor_budget(&self) -> usize {
        if matches!(self.data, ResourceDraftData::Animation(_)) {
            MAX_ANIMATION_DESCRIPTOR_BYTES
        } else {
            MAX_DESCRIPTOR_BYTES
        }
    }
    pub fn resolve(&self, bindings: &BTreeMap<String, AssetRef>) -> AssetResult<AssetDocument> {
        self.validate_profile()?;
        let mut document = match &self.data {
            ResourceDraftData::Model(model) => AssetDocument::new(AssetData::Model(model.clone())),
            ResourceDraftData::Material(material) => {
                return Ok(AssetDocument::new(AssetData::Material(
                    material.resolve(bindings)?,
                )));
            }
            ResourceDraftData::Texture(texture) => {
                AssetDocument::new(AssetData::Texture(texture.clone()))
            }
            ResourceDraftData::Animation(animation) => {
                AssetDocument::new(AssetData::Animation(animation.clone()))
            }
        };
        for (slot, target) in bindings {
            document.bind(slot, *target)?;
        }
        document.validate()?;
        Ok(document)
    }
    fn validate_profile(&self) -> AssetResult<()> {
        let version = match &self.data {
            ResourceDraftData::Model(model) if model.skinning.is_some() => 3,
            ResourceDraftData::Model(model) if model.lighting.is_some() => 2,
            _ => 1,
        };
        if self.schema_id != "cell.resource_import" || self.schema_version != version {
            return Err(AssetError::Unsupported);
        }
        Ok(())
    }
}
