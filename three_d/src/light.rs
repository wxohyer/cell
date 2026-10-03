//! Unit-bearing punctual lights shared by author documents and imported models.
use crate::asset::{AssetResult, LocalId, require};
use serde::{Deserialize, Serialize};

pub const MAX_PUNCTUAL_LIGHTS: usize = 32;
pub const MAX_AREA_LIGHTS: usize = 4;

/// Parameters owned by a Scene PointLight component. Imported Model lights use
/// the same validation through `PunctualLight` without acquiring an author ID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointLight {
    pub color_linear: [f64; 3],
    pub intensity_candela: f64,
    pub range_meters: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectionalLight {
    pub color_linear: [f64; 3],
    pub illuminance_lux: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpotLight {
    pub color_linear: [f64; 3],
    pub intensity_candela: f64,
    pub range_meters: Option<f64>,
    /// From the local -Z axis, in radians. The Inspector displays full degrees.
    pub inner_cone_angle_rad: f64,
    pub outer_cone_angle_rad: f64,
}

/// A uniform, single-sided Lambert emitter in its local XY plane, facing -Z.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaLight {
    pub color_linear: [f64; 3],
    pub luminous_flux_lm: f64,
    pub width_meters: f64,
    pub height_meters: f64,
}

impl AreaLight {
    pub fn validate(&self) -> AssetResult<()> {
        validate_color(self.color_linear)?;
        require(
            self.luminous_flux_lm.is_finite()
                && (0.0..=f32::MAX as f64).contains(&self.luminous_flux_lm),
            "area light flux",
        )?;
        require(
            self.width_meters.is_finite()
                && self.width_meters > 0.0
                && self.width_meters <= f32::MAX as f64
                && self.height_meters.is_finite()
                && self.height_meters > 0.0
                && self.height_meters <= f32::MAX as f64,
            "area light dimensions",
        )
    }
}

impl From<&PointLight> for PunctualLight {
    fn from(light: &PointLight) -> Self {
        Self::Point {
            color_linear: light.color_linear,
            intensity_candela: light.intensity_candela,
            range_meters: light.range_meters,
        }
    }
}
impl From<&DirectionalLight> for PunctualLight {
    fn from(light: &DirectionalLight) -> Self {
        Self::Directional {
            color_linear: light.color_linear,
            illuminance_lux: light.illuminance_lux,
        }
    }
}
impl From<&SpotLight> for PunctualLight {
    fn from(light: &SpotLight) -> Self {
        Self::Spot {
            color_linear: light.color_linear,
            intensity_candela: light.intensity_candela,
            range_meters: light.range_meters,
            inner_cone_angle_rad: light.inner_cone_angle_rad,
            outer_cone_angle_rad: light.outer_cone_angle_rad,
        }
    }
}

impl PointLight {
    pub fn validate(&self) -> AssetResult<()> {
        PunctualLight::from(self).validate()
    }
}
impl DirectionalLight {
    pub fn validate(&self) -> AssetResult<()> {
        PunctualLight::from(self).validate()
    }
}
impl SpotLight {
    pub fn validate(&self) -> AssetResult<()> {
        PunctualLight::from(self).validate()
    }
}

fn validate_color(color: [f64; 3]) -> AssetResult<()> {
    require(
        color
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
        "light linear color",
    )
}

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
    Spot {
        color_linear: [f64; 3],
        intensity_candela: f64,
        range_meters: Option<f64>,
        inner_cone_angle_rad: f64,
        outer_cone_angle_rad: f64,
    },
}
impl PunctualLight {
    pub fn validate(&self) -> AssetResult<()> {
        validate_color(self.color())?;
        require(
            self.intensity().is_finite() && (0.0..=f32::MAX as f64).contains(&self.intensity()),
            "light intensity",
        )?;
        if let Self::Point {
            range_meters: Some(range),
            ..
        }
        | Self::Spot {
            range_meters: Some(range),
            ..
        } = self
        {
            require(
                range.is_finite() && *range > 0. && *range <= f32::MAX as f64,
                "point or spot light range",
            )?;
        }
        if let Self::Spot {
            inner_cone_angle_rad: inner,
            outer_cone_angle_rad: outer,
            ..
        } = self
        {
            require(
                inner.is_finite()
                    && outer.is_finite()
                    && *inner >= 0.0
                    && *inner < *outer
                    && *outer <= std::f64::consts::FRAC_PI_2,
                "spot light cone angles",
            )?;
        }
        Ok(())
    }
    pub fn color(&self) -> [f64; 3] {
        match self {
            Self::Directional { color_linear, .. }
            | Self::Point { color_linear, .. }
            | Self::Spot { color_linear, .. } => *color_linear,
        }
    }
    pub fn intensity(&self) -> f64 {
        match self {
            Self::Directional {
                illuminance_lux, ..
            } => *illuminance_lux,
            Self::Point {
                intensity_candela, ..
            }
            | Self::Spot {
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
