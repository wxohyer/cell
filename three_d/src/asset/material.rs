use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum MaterialModel {
    Pbr {
        base_color: [f64; 4],
        metallic: f64,
        roughness: f64,
        emissive: [f64; 3],
        normal_scale: f64,
        occlusion_strength: f64,
    },
    Unlit {
        color: [f64; 4],
    },
    MatCap {
        tint: [f64; 4],
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum AlphaMode {
    Opaque,
    Mask { cutoff: f64 },
    Blend,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureUsage {
    BaseColor,
    MetallicRoughness,
    Normal,
    Occlusion,
    Emissive,
    MatCap,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    Srgb,
    Linear,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureChannels {
    Rgba,
    Rgb,
    Red,
    RoughnessGreenMetallicBlue,
    NormalRgbPositiveY,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WrapMode {
    Repeat,
    ClampToEdge,
    MirroredRepeat,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterMode {
    Nearest,
    Linear,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sampler {
    pub wrap_u: WrapMode,
    pub wrap_v: WrapMode,
    pub min: FilterMode,
    pub mag: FilterMode,
    pub mip: Option<FilterMode>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureTransform {
    pub offset: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureBinding {
    pub id: LocalId,
    pub texture: AssetRef,
    pub usage: TextureUsage,
    pub color_space: ColorSpace,
    pub channels: TextureChannels,
    /// MatCap uses view-space normal coordinates and requires zero here.
    pub uv_set: u8,
    pub transform: TextureTransform,
    pub sampler: Sampler,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialAsset {
    pub model: MaterialModel,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    pub textures: Vec<TextureBinding>,
}
fn unit(values: &[f64]) -> bool {
    finite(values) && values.iter().all(|v| (0. ..=1.).contains(v))
}
impl MaterialAsset {
    pub fn validate(&self) -> AssetResult<()> {
        match &self.model {
            MaterialModel::Pbr {
                base_color,
                metallic,
                roughness,
                emissive,
                normal_scale,
                occlusion_strength,
            } => {
                require(
                    unit(base_color) && unit(&[*metallic, *roughness, *occlusion_strength]),
                    "PBR parameter range",
                )?;
                require(
                    finite(emissive)
                        && emissive.iter().all(|v| *v >= 0.)
                        && normal_scale.is_finite()
                        && *normal_scale >= 0.,
                    "PBR emissive or normal scale",
                )?;
            }
            MaterialModel::Unlit { color } => require(unit(color), "unlit color")?,
            MaterialModel::MatCap { tint } => require(unit(tint), "MatCap tint")?,
        }
        if let AlphaMode::Mask { cutoff } = self.alpha {
            require(unit(&[cutoff]), "alpha cutoff")?;
        }
        if self.textures.len() > 6 {
            return Err(AssetError::Budget);
        }
        let mut ids = BTreeSet::new();
        let mut usages = BTreeSet::new();
        for binding in &self.textures {
            require(
                ids.insert(&binding.id) && usages.insert(binding.usage),
                "duplicate texture binding",
            )?;
            let allowed = match self.model {
                MaterialModel::Pbr { .. } => binding.usage != TextureUsage::MatCap,
                MaterialModel::Unlit { .. } => binding.usage == TextureUsage::BaseColor,
                MaterialModel::MatCap { .. } => binding.usage == TextureUsage::MatCap,
            };
            require(allowed, "texture usage incompatible with material")?;
            let (space, channels) = match binding.usage {
                TextureUsage::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
                TextureUsage::Emissive | TextureUsage::MatCap => {
                    (ColorSpace::Srgb, TextureChannels::Rgb)
                }
                TextureUsage::MetallicRoughness => (
                    ColorSpace::Linear,
                    TextureChannels::RoughnessGreenMetallicBlue,
                ),
                TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
                TextureUsage::Occlusion => (ColorSpace::Linear, TextureChannels::Red),
            };
            require(
                binding.color_space == space && binding.channels == channels,
                "texture color space or channels",
            )?;
            require(
                binding.uv_set < 4
                    && (binding.usage != TextureUsage::MatCap || binding.uv_set == 0),
                "texture UV set",
            )?;
            require(
                finite(&binding.transform.offset)
                    && finite(&binding.transform.scale)
                    && binding.transform.rotation.is_finite(),
                "texture transform",
            )?;
        }
        require(
            !matches!(self.model, MaterialModel::MatCap { .. })
                || usages.contains(&TextureUsage::MatCap),
            "MatCap requires texture",
        )
    }
}
