use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Author-side optical parameters. Neutral values retain the original PBR wire shape.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PbrExtensions {
    pub ior: f64,
    pub specular_weight: f64,
    pub specular_color: [f64; 3],
}
impl PbrExtensions {
    pub const NEUTRAL: Self = Self {
        ior: 1.5,
        specular_weight: 1.,
        specular_color: [1.; 3],
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(
            self.ior.is_finite() && (self.ior == 0. || self.ior >= 1.),
            "PBR IOR range",
        )?;
        require(unit(&[self.specular_weight]), "PBR specular weight range")?;
        require(
            finite(&self.specular_color) && self.specular_color.iter().all(|v| *v >= 0.),
            "PBR specular color range",
        )
    }
}
impl Default for PbrExtensions {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// Complete base parameter edit; extension state is owned by the author model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PbrBaseParameters {
    pub base_color: [f64; 4],
    pub metallic: f64,
    pub roughness: f64,
    pub emissive: [f64; 3],
    pub normal_scale: f64,
    pub occlusion_strength: f64,
}
impl PbrBaseParameters {
    pub fn validate(&self) -> AssetResult<()> {
        require(
            unit(&self.base_color)
                && unit(&[self.metallic, self.roughness, self.occlusion_strength]),
            "PBR parameter range",
        )?;
        require(
            finite(&self.emissive)
                && self.emissive.iter().all(|v| *v >= 0.)
                && self.normal_scale.is_finite()
                && self.normal_scale >= 0.,
            "PBR emissive or normal scale",
        )
    }
}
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
        #[serde(default, skip_serializing_if = "PbrExtensions::is_neutral")]
        extensions: PbrExtensions,
    },
    Unlit {
        color: [f64; 4],
    },
    MatCap {
        tint: [f64; 4],
    },
}
impl MaterialModel {
    pub fn base_parameters(&self) -> Option<PbrBaseParameters> {
        let Self::Pbr {
            base_color,
            metallic,
            roughness,
            emissive,
            normal_scale,
            occlusion_strength,
            ..
        } = self
        else {
            return None;
        };
        Some(PbrBaseParameters {
            base_color: *base_color,
            metallic: *metallic,
            roughness: *roughness,
            emissive: *emissive,
            normal_scale: *normal_scale,
            occlusion_strength: *occlusion_strength,
        })
    }
    pub fn apply_base_parameters(&mut self, parameters: PbrBaseParameters) -> AssetResult<bool> {
        parameters.validate()?;
        require(
            self.base_parameters().is_some(),
            "base PBR parameters require PBR model",
        )?;
        let before = self.base_parameters().expect("PBR model");
        let Self::Pbr {
            base_color,
            metallic,
            roughness,
            emissive,
            normal_scale,
            occlusion_strength,
            ..
        } = self
        else {
            unreachable!()
        };
        *base_color = parameters.base_color;
        *metallic = parameters.metallic;
        *roughness = parameters.roughness;
        *emissive = parameters.emissive;
        *normal_scale = parameters.normal_scale;
        *occlusion_strength = parameters.occlusion_strength;
        Ok(before != parameters)
    }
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
    SpecularWeight,
    SpecularColor,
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
    Alpha,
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
    /// Rendering must explicitly opt into these extensions, including map-only authorship.
    pub fn requires_pbr_extensions(&self) -> bool {
        matches!(&self.model, MaterialModel::Pbr { extensions, .. } if !extensions.is_neutral())
            || self.textures.iter().any(|b| {
                matches!(
                    b.usage,
                    TextureUsage::SpecularWeight | TextureUsage::SpecularColor
                )
            })
    }

    pub fn validate(&self) -> AssetResult<()> {
        match &self.model {
            MaterialModel::Pbr { extensions, .. } => {
                self.model
                    .base_parameters()
                    .expect("PBR model")
                    .validate()?;
                extensions.validate()?;
            }
            MaterialModel::Unlit { color } => require(unit(color), "unlit color")?,
            MaterialModel::MatCap { tint } => require(unit(tint), "MatCap tint")?,
        }
        if let AlphaMode::Mask { cutoff } = self.alpha {
            require(unit(&[cutoff]), "alpha cutoff")?;
        }
        if self.textures.len() > 7 {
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
                TextureUsage::Emissive | TextureUsage::MatCap | TextureUsage::SpecularColor => {
                    (ColorSpace::Srgb, TextureChannels::Rgb)
                }
                TextureUsage::MetallicRoughness => (
                    ColorSpace::Linear,
                    TextureChannels::RoughnessGreenMetallicBlue,
                ),
                TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
                TextureUsage::SpecularWeight => (ColorSpace::Linear, TextureChannels::Alpha),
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
