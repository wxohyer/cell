use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Author profile identity. Rendering support is an independent capability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PbrTransmissionProfile {
    #[default]
    ThinSheet,
    /// Closed dielectric solid; optical path length is provided by geometry.
    Solid,
}
impl<'de> Deserialize<'de> for PbrTransmissionProfile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ProfileVisitor;
        impl serde::de::Visitor<'_> for ProfileVisitor {
            type Value = PbrTransmissionProfile;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("the transmission profile string thin_sheet or solid")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "thin_sheet" => Ok(PbrTransmissionProfile::ThinSheet),
                    "solid" => Ok(PbrTransmissionProfile::Solid),
                    _ => Err(E::custom("unknown PBR transmission profile")),
                }
            }
        }
        // Derived unit enums also accept {"thin_sheet":null}. The author wire
        // contract requires a string and must reject that map-shaped alias.
        deserializer.deserialize_str(ProfileVisitor)
    }
}

/// Scalar opaque/thin-sheet BSDF mixture; this is not alpha coverage or volume.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrTransmission {
    pub profile: PbrTransmissionProfile,
    pub factor: f64,
}
impl<'de> Deserialize<'de> for PbrTransmission {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            Profile,
            Factor,
        }
        struct TransmissionVisitor;
        impl<'de> serde::de::Visitor<'de> for TransmissionVisitor {
            type Value = PbrTransmission;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a PBR transmission object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let (mut profile, mut factor) = (None, None);
                while let Some(field) = map.next_key::<Field>()? {
                    match field {
                        Field::Profile => {
                            if profile.is_some() {
                                return Err(serde::de::Error::duplicate_field("profile"));
                            }
                            profile = Some(map.next_value()?);
                        }
                        Field::Factor => {
                            if factor.is_some() {
                                return Err(serde::de::Error::duplicate_field("factor"));
                            }
                            factor = Some(map.next_value()?);
                        }
                    }
                }
                Ok(PbrTransmission {
                    profile: profile.unwrap_or_default(),
                    factor: factor.unwrap_or(0.),
                })
            }
        }
        deserializer.deserialize_map(TransmissionVisitor)
    }
}
impl PbrTransmission {
    pub const NEUTRAL: Self = Self {
        profile: PbrTransmissionProfile::ThinSheet,
        factor: 0.,
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(unit(&[self.factor]), "PBR transmission factor range")
    }
}
impl Default for PbrTransmission {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// Homogeneous absorption authored in scene world units. White means no loss;
/// geometry determines distance traveled, including internal reflections.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrVolume {
    pub attenuation_color: [f64; 3],
    pub attenuation_distance: f64,
}
impl PbrVolume {
    pub const NEUTRAL: Self = Self {
        attenuation_color: [1.; 3],
        attenuation_distance: 1.,
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(
            unit(&self.attenuation_color),
            "PBR volume attenuation color range",
        )?;
        require(
            self.attenuation_distance.is_finite() && self.attenuation_distance > 0.,
            "PBR volume attenuation distance must be finite and positive",
        )
    }
}
impl Default for PbrVolume {
    fn default() -> Self {
        Self::NEUTRAL
    }
}
impl<'de> Deserialize<'de> for PbrVolume {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            AttenuationColor,
            AttenuationDistance,
        }
        struct VolumeVisitor;
        impl<'de> serde::de::Visitor<'de> for VolumeVisitor {
            type Value = PbrVolume;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a PBR volume object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = PbrVolume::NEUTRAL;
                let mut seen = [false; 2];
                while let Some(field) = map.next_key::<Field>()? {
                    let (i, name) = match field {
                        Field::AttenuationColor => (0, "attenuation_color"),
                        Field::AttenuationDistance => (1, "attenuation_distance"),
                    };
                    if std::mem::replace(&mut seen[i], true) {
                        return Err(serde::de::Error::duplicate_field(name));
                    }
                    match field {
                        Field::AttenuationColor => out.attenuation_color = map.next_value()?,
                        Field::AttenuationDistance => {
                            out.attenuation_distance = map.next_value()?
                        }
                    }
                }
                Ok(out)
            }
        }
        deserializer.deserialize_map(VolumeVisitor)
    }
}

/// Scalar coating author data. Rendering support is independently qualified;
/// no texture, normal, volume or medium semantics are implied by this block.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrClearcoat {
    pub weight: f64,
    pub roughness: f64,
    /// Zero retains the existing infinite-IOR author convention.
    pub ior: f64,
    /// Linear RGB filter; a disabled coat still retains these authored values.
    pub tint: [f64; 3],
}
impl PbrClearcoat {
    pub const NEUTRAL: Self = Self {
        weight: 0.,
        roughness: 0.,
        ior: 1.5,
        tint: [1.; 3],
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn is_enabled(&self) -> bool {
        self.weight != 0.
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(
            unit(&[self.weight, self.roughness]) && unit(&self.tint),
            "PBR clearcoat weight, roughness or tint range",
        )?;
        require(
            self.ior.is_finite() && (self.ior == 0. || self.ior >= 1.),
            "PBR clearcoat IOR range",
        )
    }
}
impl Default for PbrClearcoat {
    fn default() -> Self {
        Self::NEUTRAL
    }
}
impl<'de> Deserialize<'de> for PbrClearcoat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            Weight,
            Roughness,
            Ior,
            Tint,
        }
        struct ClearcoatVisitor;
        impl<'de> serde::de::Visitor<'de> for ClearcoatVisitor {
            type Value = PbrClearcoat;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a PBR clearcoat object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut value = PbrClearcoat::NEUTRAL;
                let mut seen = [false; 4];
                while let Some(field) = map.next_key::<Field>()? {
                    let (index, name) = match field {
                        Field::Weight => (0, "weight"),
                        Field::Roughness => (1, "roughness"),
                        Field::Ior => (2, "ior"),
                        Field::Tint => (3, "tint"),
                    };
                    if std::mem::replace(&mut seen[index], true) {
                        return Err(serde::de::Error::duplicate_field(name));
                    }
                    match field {
                        Field::Weight => value.weight = map.next_value()?,
                        Field::Roughness => value.roughness = map.next_value()?,
                        Field::Ior => value.ior = map.next_value()?,
                        Field::Tint => value.tint = map.next_value()?,
                    }
                }
                Ok(value)
            }
        }
        deserializer.deserialize_map(ClearcoatVisitor)
    }
}

/// Scalar anisotropic microfacet author data. The tangent orientation is measured
/// in radians; disabling the lobe retains its authored rotation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrAnisotropy {
    pub strength: f64,
    pub rotation: f64,
}
impl PbrAnisotropy {
    pub const NEUTRAL: Self = Self {
        strength: 0.,
        rotation: 0.,
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn is_enabled(&self) -> bool {
        self.strength != 0.
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(unit(&[self.strength]), "PBR anisotropy strength range")?;
        require(
            self.rotation.is_finite()
                && (-std::f64::consts::PI..=std::f64::consts::PI).contains(&self.rotation),
            "PBR anisotropy rotation must be finite radians from -PI to PI",
        )
    }
}
impl Default for PbrAnisotropy {
    fn default() -> Self {
        Self::NEUTRAL
    }
}
impl<'de> Deserialize<'de> for PbrAnisotropy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Clone, Copy, Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            Strength,
            Rotation,
        }
        struct AnisotropyVisitor;
        impl<'de> serde::de::Visitor<'de> for AnisotropyVisitor {
            type Value = PbrAnisotropy;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a PBR anisotropy object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut value = PbrAnisotropy::NEUTRAL;
                let mut seen = [false; 2];
                while let Some(field) = map.next_key::<Field>()? {
                    let (index, name) = match field {
                        Field::Strength => (0, "strength"),
                        Field::Rotation => (1, "rotation"),
                    };
                    if std::mem::replace(&mut seen[index], true) {
                        return Err(serde::de::Error::duplicate_field(name));
                    }
                    match field {
                        Field::Strength => value.strength = map.next_value()?,
                        Field::Rotation => value.rotation = map.next_value()?,
                    }
                }
                Ok(value)
            }
        }
        deserializer.deserialize_map(AnisotropyVisitor)
    }
}

/// A multiple-scattering microfiber surface layer. Scalar author values remain
/// available while disabled; this is not a volume or a second normal/texture set.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrSheen {
    pub weight: f64,
    pub roughness: f64,
    /// Linear RGB reflectance of the fibers.
    pub tint: [f64; 3],
}
impl PbrSheen {
    pub const NEUTRAL: Self = Self {
        weight: 0.,
        roughness: 0.5,
        tint: [1.; 3],
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn is_enabled(&self) -> bool {
        self.weight != 0. && self.tint != [0.; 3]
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(
            unit(&[self.weight, self.roughness]) && unit(&self.tint),
            "PBR sheen weight, roughness or tint range",
        )
    }
}
impl Default for PbrSheen {
    fn default() -> Self {
        Self::NEUTRAL
    }
}
impl<'de> Deserialize<'de> for PbrSheen {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            Weight,
            Roughness,
            Tint,
        }
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = PbrSheen;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a PBR sheen object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut value = PbrSheen::NEUTRAL;
                let mut seen = [false; 3];
                while let Some(field) = map.next_key::<Field>()? {
                    let (index, name) = match field {
                        Field::Weight => (0, "weight"),
                        Field::Roughness => (1, "roughness"),
                        Field::Tint => (2, "tint"),
                    };
                    if std::mem::replace(&mut seen[index], true) {
                        return Err(serde::de::Error::duplicate_field(name));
                    }
                    match field {
                        Field::Weight => value.weight = map.next_value()?,
                        Field::Roughness => value.roughness = map.next_value()?,
                        Field::Tint => value.tint = map.next_value()?,
                    }
                }
                Ok(value)
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

/// Author-side optical parameters. Neutral values retain the original PBR wire shape.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrExtensions {
    pub ior: f64,
    pub specular_weight: f64,
    pub specular_color: [f64; 3],
    #[serde(default, skip_serializing_if = "PbrTransmission::is_neutral")]
    pub transmission: PbrTransmission,
    #[serde(default, skip_serializing_if = "PbrClearcoat::is_neutral")]
    pub clearcoat: PbrClearcoat,
    #[serde(default, skip_serializing_if = "PbrVolume::is_neutral")]
    pub volume: PbrVolume,
    #[serde(default, skip_serializing_if = "PbrAnisotropy::is_neutral")]
    pub anisotropy: PbrAnisotropy,
    #[serde(default, skip_serializing_if = "PbrSheen::is_neutral")]
    pub sheen: PbrSheen,
    #[serde(default, skip_serializing_if = "PbrSubsurface::is_neutral")]
    pub subsurface: PbrSubsurface,
}
impl<'de> Deserialize<'de> for PbrExtensions {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Clone, Copy, Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            Ior,
            SpecularWeight,
            SpecularColor,
            Transmission,
            Clearcoat,
            Volume,
            Anisotropy,
            Sheen,
            Subsurface,
        }
        struct ExtensionsVisitor;
        impl<'de> serde::de::Visitor<'de> for ExtensionsVisitor {
            type Value = PbrExtensions;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a PBR extensions object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut value = PbrExtensions::NEUTRAL;
                let mut seen = [false; 9];
                while let Some(field) = map.next_key::<Field>()? {
                    let (index, name) = match field {
                        Field::Ior => (0, "ior"),
                        Field::SpecularWeight => (1, "specular_weight"),
                        Field::SpecularColor => (2, "specular_color"),
                        Field::Transmission => (3, "transmission"),
                        Field::Clearcoat => (4, "clearcoat"),
                        Field::Volume => (5, "volume"),
                        Field::Anisotropy => (6, "anisotropy"),
                        Field::Sheen => (7, "sheen"),
                        Field::Subsurface => (8, "subsurface"),
                    };
                    if std::mem::replace(&mut seen[index], true) {
                        return Err(serde::de::Error::duplicate_field(name));
                    }
                    match field {
                        Field::Ior => value.ior = map.next_value()?,
                        Field::SpecularWeight => value.specular_weight = map.next_value()?,
                        Field::SpecularColor => value.specular_color = map.next_value()?,
                        Field::Transmission => value.transmission = map.next_value()?,
                        Field::Clearcoat => value.clearcoat = map.next_value()?,
                        Field::Volume => value.volume = map.next_value()?,
                        Field::Anisotropy => value.anisotropy = map.next_value()?,
                        Field::Sheen => value.sheen = map.next_value()?,
                        Field::Subsurface => value.subsurface = map.next_value()?,
                    }
                }
                Ok(value)
            }
        }
        deserializer.deserialize_map(ExtensionsVisitor)
    }
}
impl PbrExtensions {
    pub const NEUTRAL: Self = Self {
        ior: 1.5,
        specular_weight: 1.,
        specular_color: [1.; 3],
        transmission: PbrTransmission::NEUTRAL,
        clearcoat: PbrClearcoat::NEUTRAL,
        volume: PbrVolume::NEUTRAL,
        anisotropy: PbrAnisotropy::NEUTRAL,
        sheen: PbrSheen::NEUTRAL,
        subsurface: PbrSubsurface::NEUTRAL,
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
        )?;
        self.transmission.validate()?;
        self.clearcoat.validate()?;
        self.volume.validate()?;
        self.anisotropy.validate()?;
        self.sheen.validate()?;
        self.subsurface.validate()
    }
    /// Storage neutrality is exact; inactive optical fields retain author values
    /// without requiring their renderer for the unchanged reflective base.
    pub fn requires_rendering_extensions(&self) -> bool {
        let rendering = Self {
            clearcoat: PbrClearcoat::NEUTRAL,
            anisotropy: PbrAnisotropy::NEUTRAL,
            sheen: PbrSheen::NEUTRAL,
            subsurface: PbrSubsurface::NEUTRAL,
            transmission: if self.transmission.factor == 0. {
                PbrTransmission::NEUTRAL
            } else {
                self.transmission
            },
            volume: if self.transmission.factor != 0.
                && self.transmission.profile == PbrTransmissionProfile::Solid
            {
                self.volume
            } else {
                PbrVolume::NEUTRAL
            },
            ..*self
        };
        !rendering.is_neutral()
            || self.clearcoat.is_enabled()
            || self.anisotropy.is_enabled()
            || self.sheen.is_enabled()
            || self.subsurface.is_enabled()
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
#[expect(
    clippy::large_enum_variant,
    reason = "The inline author layout is charged by MaterialAsset CPU budgets; boxing would add unaccounted allocations"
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
    Transmission,
    Clearcoat,
    ClearcoatRoughness,
    ClearcoatNormal,
    SheenColor,
    SheenRoughness,
    Anisotropy,
}
impl TextureUsage {
    pub const MAX_PBR_BINDINGS: usize = 14;

    pub const fn expected_color_and_channels(self) -> (ColorSpace, TextureChannels) {
        match self {
            Self::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
            Self::Emissive | Self::MatCap | Self::SpecularColor | Self::SheenColor => {
                (ColorSpace::Srgb, TextureChannels::Rgb)
            }
            Self::MetallicRoughness => (
                ColorSpace::Linear,
                TextureChannels::RoughnessGreenMetallicBlue,
            ),
            Self::Normal | Self::ClearcoatNormal => {
                (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY)
            }
            Self::SpecularWeight | Self::SheenRoughness => {
                (ColorSpace::Linear, TextureChannels::Alpha)
            }
            Self::Occlusion | Self::Transmission | Self::Clearcoat => {
                (ColorSpace::Linear, TextureChannels::Red)
            }
            Self::ClearcoatRoughness => (ColorSpace::Linear, TextureChannels::Green),
            Self::Anisotropy => (ColorSpace::Linear, TextureChannels::Rgb),
        }
    }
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
    Green,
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
        matches!(&self.model, MaterialModel::Pbr { extensions, .. } if extensions.requires_rendering_extensions())
            || self.textures.iter().any(|b| {
                matches!(
                    b.usage,
                    TextureUsage::SpecularWeight
                        | TextureUsage::SpecularColor
                        | TextureUsage::Transmission
                        | TextureUsage::Clearcoat
                        | TextureUsage::ClearcoatRoughness
                        | TextureUsage::ClearcoatNormal
                        | TextureUsage::SheenColor
                        | TextureUsage::SheenRoughness
                        | TextureUsage::Anisotropy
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
        if self.textures.len() > TextureUsage::MAX_PBR_BINDINGS {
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
            let (space, channels) = binding.usage.expected_color_and_channels();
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
