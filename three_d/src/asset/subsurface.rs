//! Homogeneous subsurface author parameters; no geometry or renderer ownership.
use super::*;
use serde::{Deserialize, Serialize};

/// Scalar homogeneous random-walk material. `radius * scale` is RGB mean free
/// path in world units; PBR base RGB is single-scattering albedo. Positive g is
/// forward scattering along the incident travel direction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PbrSubsurface {
    pub weight: f64,
    pub radius: [f64; 3],
    pub scale: f64,
    pub anisotropy: f64,
}
impl PbrSubsurface {
    pub const NEUTRAL: Self = Self {
        weight: 0.,
        radius: [1.; 3],
        scale: 1.,
        anisotropy: 0.,
    };
    pub fn is_neutral(&self) -> bool {
        *self == Self::NEUTRAL
    }
    pub fn is_enabled(&self) -> bool {
        self.weight != 0.
    }
    pub fn validate(&self) -> AssetResult<()> {
        require(
            self.weight.is_finite() && (0. ..=1.).contains(&self.weight),
            "PBR subsurface weight range",
        )?;
        require(
            self.radius.iter().all(|r| r.is_finite() && *r > 0.)
                && self.scale.is_finite()
                && self.scale > 0.,
            "PBR subsurface radius and scale must be finite and positive",
        )?;
        require(
            self.anisotropy.is_finite() && (-0.9..=0.9).contains(&self.anisotropy),
            "PBR subsurface anisotropy range [-0.9,0.9]",
        )
    }
}
impl Default for PbrSubsurface {
    fn default() -> Self {
        Self::NEUTRAL
    }
}
impl<'de> Deserialize<'de> for PbrSubsurface {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "snake_case")]
        enum Field {
            Weight,
            Radius,
            Scale,
            Anisotropy,
        }
        struct SubsurfaceVisitor;
        impl<'de> serde::de::Visitor<'de> for SubsurfaceVisitor {
            type Value = PbrSubsurface;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a PBR subsurface object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = PbrSubsurface::NEUTRAL;
                let mut seen = [false; 4];
                while let Some(field) = map.next_key::<Field>()? {
                    let (i, name) = match field {
                        Field::Weight => (0, "weight"),
                        Field::Radius => (1, "radius"),
                        Field::Scale => (2, "scale"),
                        Field::Anisotropy => (3, "anisotropy"),
                    };
                    if std::mem::replace(&mut seen[i], true) {
                        return Err(serde::de::Error::duplicate_field(name));
                    }
                    match field {
                        Field::Weight => out.weight = map.next_value()?,
                        Field::Radius => out.radius = map.next_value()?,
                        Field::Scale => out.scale = map.next_value()?,
                        Field::Anisotropy => out.anisotropy = map.next_value()?,
                    }
                }
                Ok(out)
            }
        }
        deserializer.deserialize_map(SubsurfaceVisitor)
    }
}
