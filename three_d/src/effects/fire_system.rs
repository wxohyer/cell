//! 实时烟火的作者定义。时钟、种子归 Effect，求解器句柄和体素场不进入作品。
use crate::asset::LocalId;
use serde::{Deserialize, Serialize};

mod defaults;
mod presets;
pub use presets::FirePreset;
#[cfg(test)]
mod tests;
mod validate;

pub const MAX_FIRE_OBJECTS: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireSimulationDefinition {
    /// Stable identity in EffectAsset.anchors. The solver runs in this local space.
    pub anchor: LocalId,
    pub grid: FireGrid,
    pub flame: FireFlame,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_ramp: Option<FireColorRamp>,
    pub smoke: FireSmoke,
    pub motion: FireMotion,
    pub fuel: FireFuel,
    pub lighting: FireLighting,
    pub rendering: FireRendering,
    pub objects: Vec<FireObject>,
}

/// Whole-volume transition in linear light, expressed in effect ticks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireColorRamp {
    pub window: [u32; 2],
    pub color: [f32; 3],
    pub brightness: f32,
}

impl FireSimulationDefinition {
    /// Continuous sources share a live field. Bursts in that field are initial
    /// conditions; only burst-only systems replay them on every natural wrap.
    pub fn has_continuous_emitter(&self) -> bool {
        self.objects
            .iter()
            .any(|o| o.enabled && matches!(&o.kind, FireObjectKind::Emitter(e) if !e.burst_mode))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireGrid {
    pub voxel_size: f32,
    pub brick_size: FireBrickSize,
    pub velocity_divisor: FireGridDivisor,
    pub smoke_divisor: FireGridDivisor,
    pub scalar_correction: bool,
    pub max_voxels: u32,
    pub cutoff: f32,
    pub ground: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireBrickSize {
    Eight,
    Sixteen,
    ThirtyTwo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireGridDivisor {
    Full,
    Half,
    Quarter,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireFlame {
    pub lifespan: f32,
    pub heat_rate: f32,
    pub smoke_rate: f32,
    pub expansion_rate: f32,
    pub cooling: f32,
    /// 线性 RGB。
    pub color: [f32; 3],
    pub brightness: f32,
    pub opacity: f32,
    pub temperature: f32,
    pub soot_glow: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireSmoke {
    pub dissipation: f32,
    /// 线性 RGB。
    pub color: [f32; 3],
    pub density: f32,
    pub scattering: f32,
    pub shadow_density: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireMotion {
    pub buoyancy: f32,
    pub smoke_weight: f32,
    pub damping: f32,
    pub vorticity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireFuel {
    pub enabled: bool,
    pub ignition_heat: f32,
    pub burn_rate: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireLighting {
    pub illuminate_scene: bool,
    pub intensity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireRendering {
    pub lighting_divisor: FireGridDivisor,
    pub filter: FireReconstructionFilter,
    pub ray_steps: u32,
    pub half_resolution: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireReconstructionFilter {
    Trilinear,
    Quadratic,
    Cubic,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireObject {
    /// 在当前烟火模拟内唯一，力场关联不依赖对象顺序或显示名。
    pub id: LocalId,
    pub name: String,
    pub enabled: bool,
    pub kind: FireObjectKind,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub motion: Option<FirePathMotion>,
}

impl FireObject {
    pub fn new(id: LocalId, name: impl Into<String>, kind: FireObjectKind) -> Self {
        Self {
            id,
            name: name.into(),
            enabled: true,
            kind,
            motion: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FireObjectKind {
    Emitter(FireEmitter),
    Force(FireForce),
    Collider(FireCollider),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireEmitter {
    /// Half-open effect ticks for a stationary continuous source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_window: Option<[u32; 2]>,
    /// 烟火局部坐标，Y 向上。
    pub position: [f32; 3],
    /// XYZ 欧拉角，单位为度。
    pub rotation: [f32; 3],
    pub shape: FireShape,
    pub radius: f32,
    pub size: [f32; 3],
    pub emission: FireEmission,
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub velocity: Option<FireVelocity>,
    /// 切换模式时分别保留持续与爆发参数。爆发采用球形单次源。
    pub burst_mode: bool,
    pub burst: FireBurst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireShape {
    Sphere,
    Box,
    Disk,
    Torus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireEmission {
    pub flame: f32,
    pub heat: f32,
    pub smoke: f32,
    pub fuel: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireVelocity {
    pub direction: [f32; 3],
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireBurst {
    pub radius: f32,
    pub charge: FireEmission,
    pub outward_speed: f32,
    pub variation_period: f32,
    pub variation_strength: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireForce {
    pub field: FireForceField,
    /// 省略表示全局。空列表表示指定范围内没有目标，不能退化为全局。
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub targets: Option<Vec<LocalId>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FireForceField {
    Wind {
        direction: [f32; 3],
        strength: f32,
    },
    Turbulence {
        strength: f32,
        scale: f32,
    },
    Vortex {
        center: [f32; 3],
        axis: [f32; 3],
        strength: f32,
        radius: f32,
        lift: f32,
        inward: f32,
    },
    Radial {
        center: [f32; 3],
        strength: f32,
        radius: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireCollider {
    pub position: [f32; 3],
    /// XYZ 欧拉角，单位为度。
    pub rotation: [f32; 3],
    #[serde(
        default = "collider_unit_scale",
        skip_serializing_if = "is_unit_collider_scale"
    )]
    pub scale: [f32; 3],
    pub shape: FireColliderShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FireColliderShape {
    Sphere { radius: f32 },
    Ellipsoid { radii: [f32; 3] },
    Box { size: [f32; 3] },
}

fn collider_unit_scale() -> [f32; 3] {
    [1.; 3]
}
fn is_unit_collider_scale(scale: &[f32; 3]) -> bool {
    *scale == collider_unit_scale()
}

impl FireCollider {
    /// Bake scale into the analytic primitive once, before applying the rigid pose.
    pub fn effective_shape(&self) -> FireColliderShape {
        use FireColliderShape::*;
        let scaled = |v: [f32; 3]| std::array::from_fn(|i| v[i] * self.scale[i]);
        match self.shape {
            Sphere { radius } if self.scale == [self.scale[0]; 3] => Sphere {
                radius: radius * self.scale[0],
            },
            Sphere { radius } => Ellipsoid {
                radii: scaled([radius; 3]),
            },
            Ellipsoid { radii } => Ellipsoid {
                radii: scaled(radii),
            },
            Box { size } => Box { size: scaled(size) },
        }
    }
}

impl FireSimulationDefinition {
    /// 删除发射器或切换为爆发时，同步解除其局部力场关联。
    pub fn detach_emitter(&mut self, id: &LocalId) {
        for object in &mut self.objects {
            if let FireObjectKind::Force(force) = &mut object.kind
                && let Some(targets) = &mut force.targets
            {
                targets.retain(|target| target != id);
            }
        }
    }
}

/// 移动烟火发射器的开场拖尾初场配置（无需逐帧预跑即可在首帧呈现长拖尾）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireInitialTrail {
    pub duration_seconds: f32,
    pub spread_rate: f32,
    pub turbulence: f32,
    pub relax_steps: u32,
}

impl Default for FireInitialTrail {
    fn default() -> Self {
        Self {
            duration_seconds: 2.0,
            spread_rate: 0.35,
            turbulence: 0.6,
            relax_steps: 2,
        }
    }
}

/// Continuous sphere, disk or translating collider driven by a shared curve in the simulation's local frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirePathMotion {
    pub path: LocalId,
    pub window: [u32; 2],
    pub end_scale: f32,
    /// Uniform time samples of normalized arc distance, e.g. from a model clip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub progress: Vec<f32>,
    /// Optional pre-aged moving trail seeded at frame 0 / rewind.
    #[serde(
        default,
        deserialize_with = "crate::asset::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub initial_trail: Option<FireInitialTrail>,
}
