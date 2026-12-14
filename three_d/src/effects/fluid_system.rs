//! Authoring inputs for a horizontal, flat-bed 8 m × 8 m tank.
//! The solver, checkpoints and uploaded grids live exclusively in the host.
use super::{EffectWind, fields::FieldSpace};
use crate::asset::{AssetResult, LocalId, require};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_FLUID_SYSTEMS: usize = 4;
pub const MAX_FLUID_TRACERS: u32 = 1024;

/// Linear RGB and absorption per metre. The remaining parameters are normalized.
/// This material only affects drawing, never the simulated water state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidSurface {
    pub color: [f32; 3],
    pub absorption: [f32; 3],
    pub roughness: f32,
    pub opacity: f32,
    pub refraction: f32,
}

impl Default for FluidSurface {
    fn default() -> Self {
        Self {
            color: [0.025, 0.32, 0.44],
            absorption: [1.3, 0.45, 0.22],
            roughness: 0.18,
            opacity: 0.45,
            refraction: 0.45,
        }
    }
}

impl FluidSurface {
    pub fn validate(&self) -> AssetResult<()> {
        require(
            self.color
                .into_iter()
                .chain([self.roughness, self.opacity, self.refraction])
                .all(|x| (0.0..=1.).contains(&x))
                && self.absorption.iter().all(|x| (0.0..=10.).contains(x)),
            "fluid surface",
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidPreset {
    Still,
    Ripples,
    Dam,
    Baffle,
    Inlet,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidSystemDefinition {
    pub anchor: LocalId,
    pub preset: FluidPreset,
    pub resolution: u32,
    /// Base depth in m. The selected profile supplies the initial height above this level.
    pub initial_depth: f32,
    /// Requested inflow and maximum outflow in m³/s.
    pub inflow: f32,
    pub outflow: f32,
    /// Local acceleration along X and Z, in m/s².
    pub force: [f32; 2],
    pub damping: f32,
    pub baffle_enabled: bool,
    /// Local XZ coordinates, centred on the anchor.
    pub baffle_center: [f32; 2],
    pub baffle_size: [f32; 2],
    /// Zero disables periodic disturbances. Time is expressed in 120 Hz asset ticks.
    pub pulse_interval_ticks: u32,
    /// Initial 60 Hz solver steps, independent of the asset clock.
    pub prewarm_steps: u32,
    #[serde(default)]
    pub surface: FluidSurface,
    /// Number of dedicated particles transported by this system, zero disables tracing.
    #[serde(default)]
    pub tracer_count: u32,
    /// Allow tracer impulses to affect the next fixed step.
    #[serde(default)]
    pub feedback: bool,
}

impl FluidPreset {
    pub const ALL: &'static [Self] = &[
        Self::Still,
        Self::Ripples,
        Self::Dam,
        Self::Baffle,
        Self::Inlet,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Still => "静水池",
            Self::Ripples => "水面波纹",
            Self::Dam => "水坝开闸",
            Self::Baffle => "挡板绕流",
            Self::Inlet => "注水与排水",
        }
    }

    pub fn build(self) -> FluidSystemDefinition {
        let (initial_depth, inflow, outflow) = match self {
            Self::Still => (1., 0., 0.),
            Self::Ripples => (0.6, 0., 0.),
            Self::Dam => (0.08, 0., 0.),
            Self::Baffle => (0.32, 1.2, 1.2),
            Self::Inlet => (0., 1.4, 0.55),
        };
        FluidSystemDefinition {
            anchor: LocalId::new("root").unwrap(),
            preset: self,
            resolution: 128,
            initial_depth,
            inflow,
            outflow,
            force: [0.; 2],
            damping: 0.12,
            baffle_enabled: self == Self::Baffle,
            baffle_center: [0.; 2],
            baffle_size: [0.8, 4.],
            pulse_interval_ticks: if self == Self::Ripples { 240 } else { 0 },
            prewarm_steps: 0,
            surface: FluidSurface::default(),
            tracer_count: if self == Self::Baffle { 256 } else { 0 },
            feedback: false,
        }
    }
}

impl Default for FluidSystemDefinition {
    fn default() -> Self {
        FluidPreset::Ripples.build()
    }
}

impl FluidSystemDefinition {
    pub fn validate(&self) -> AssetResult<()> {
        self.surface.validate()?;
        require(
            self.tracer_count <= MAX_FLUID_TRACERS,
            "fluid tracer budget",
        )?;
        require(
            matches!(self.resolution, 64 | 128 | 256),
            "fluid resolution",
        )?;
        require(
            (0.0..=2.).contains(&self.initial_depth)
                && (0.0..=4.).contains(&self.inflow)
                && (0.0..=4.).contains(&self.outflow)
                && (0.0..=10.).contains(&self.damping)
                && self.force.iter().all(|v| (-8.0..=8.).contains(v)),
            "fluid controls",
        )?;
        require(
            self.baffle_center
                .iter()
                .zip(self.baffle_size)
                .all(|(p, s)| (0.125..=7.75).contains(&s) && p.abs() + s * 0.5 <= 4.),
            "fluid baffle bounds",
        )?;
        require(
            self.prewarm_steps <= 600 && matches!(self.pulse_interval_ticks, 0 | 12..=7200),
            "fluid timing",
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FluidDraw {
    pub system: LocalId,
    pub definition: Arc<FluidSystemDefinition>,
    pub local_to_world: [[f64; 4]; 4],
    pub local_wind: EffectWind,
    pub seed: u32,
    pub tint: [f32; 4],
    pub phase_ticks: f64,
    pub cycle: i64,
}

impl FluidDraw {
    /// The shallow-water model requires an upright tank with uniform positive scale.
    pub fn validate_anchor(m: [[f64; 4]; 4]) -> AssetResult<()> {
        Self::anchor_space(m).map(|_| ())
    }

    pub(super) fn anchor_space(m: [[f64; 4]; 4]) -> AssetResult<FieldSpace> {
        let [x, y, z, _] = m;
        let scale = y[1];
        let eps = scale * 1e-5;
        require(
            scale > 0.
                && x[1].abs() <= eps
                && z[1].abs() <= eps
                && y[0].abs() <= eps
                && y[2].abs() <= eps
                && (x[0] - z[2]).abs() <= eps
                && (x[2] + z[0]).abs() <= eps
                && (x[0].hypot(x[2]) - scale).abs() <= eps,
            "fluid anchor must be upright with uniform positive scale",
        )?;
        FieldSpace::new(m)
    }
}

#[cfg(test)]
mod tests;
