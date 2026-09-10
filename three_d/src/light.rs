//! Unit-bearing punctual lights shared by author documents and imported models.
use crate::asset::{AssetResult, LocalId, require};
use serde::{Deserialize, Serialize};

pub const MAX_PUNCTUAL_LIGHTS: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PunctualLight {
    Directional {
        color_linear: [f64; 3],
        illuminance_lux: f64,
    },
    Point {
        color_linear: [f64; 3],
        intensity_candela: f64,
        range_meters: Option<f64>,
    },
}
impl PunctualLight {
    pub fn validate(&self) -> AssetResult<()> {
        require(
            self.color()
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            "light linear color",
        )?;
        require(
            self.intensity().is_finite() && self.intensity() >= 0.,
            "light intensity",
        )?;
        if let Self::Point {
            range_meters: Some(range),
            ..
        } = self
        {
            require(range.is_finite() && *range > 0., "point light range")?;
        }
        Ok(())
    }
    pub fn color(&self) -> [f64; 3] {
        match self {
            Self::Directional { color_linear, .. } | Self::Point { color_linear, .. } => {
                *color_linear
            }
        }
    }
    pub fn intensity(&self) -> f64 {
        match self {
            Self::Directional {
                illuminance_lux, ..
            } => *illuminance_lux,
            Self::Point {
                intensity_candela, ..
            } => *intensity_candela,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelLight {
    pub id: LocalId,
    pub name: String,
    pub light: PunctualLight,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelLightBinding {
    pub node: LocalId,
    pub light: LocalId,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelLighting {
    pub lights: Vec<ModelLight>,
    pub bindings: Vec<ModelLightBinding>,
}
