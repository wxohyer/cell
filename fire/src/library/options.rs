//! 烟火配置与参数边界。Rust 类型区分结构参数、可热更新参数和对象种类。

use crate::engine::{
    fuel::FuelSettings,
    pool_layout::{BrickSize, GridDivisor},
};
use anyhow::{Result, ensure};

pub type Vec3 = [f32; 3];

pub(crate) fn number(value: f32, name: &str, min: f32, max: f32) -> Result<f32> {
    ensure!(
        (min..=max).contains(&value),
        "{name} 必须在 {min} 到 {max} 之间"
    );
    Ok(value)
}

pub(crate) fn vector(value: Vec3, name: &str, min: f32, max: f32) -> Result<Vec3> {
    for component in value {
        number(component, name, min, max)?;
    }
    Ok(value)
}

/// 颜色以线性 RGB 表达；十六进制颜色先从 sRGB 转换。
pub fn srgb(rgb: u32) -> Result<Vec3> {
    ensure!(rgb <= 0xff_ffff, "颜色须为 24 位 RGB");
    Ok([16, 8, 0].map(|shift| {
        let value = ((rgb >> shift) & 255) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }))
}

pub(crate) fn direction(value: Vec3, name: &str) -> Result<Vec3> {
    vector(value, name, -1e6, 1e6)?;
    let length = value.iter().map(|x| x * x).sum::<f32>().sqrt();
    ensure!(length > 0.0, "{name} 不能为零向量");
    Ok(value.map(|x| x / length))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ReconstructionFilter {
    Trilinear = 0,
    Quadratic = 1,
    Cubic = 2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DebugField {
    #[default]
    Beauty,
    Lifetime,
    Heat,
    Smoke,
    Velocity,
    Flame,
    Fuel,
    Vorticity,
    Expansion,
    Pressure,
    Divergence,
    IncidentLight,
    SmokeShadow,
}

impl DebugField {
    /// 调试色带的范围、是否有符号及单位。
    pub fn scale(self) -> (f32, bool, &'static str) {
        match self {
            Self::Beauty
            | Self::Lifetime
            | Self::Smoke
            | Self::Flame
            | Self::IncidentLight
            | Self::SmokeShadow => (1.0, false, ""),
            Self::Heat => (4.0, false, ""),
            Self::Velocity => (4.0, false, "m/s"),
            Self::Fuel => (2.0, false, ""),
            Self::Vorticity => (50.0, false, "1/s"),
            Self::Expansion => (5.0, false, "1/s"),
            Self::Pressure => (0.5, true, ""),
            Self::Divergence => (10.0, true, "1/s"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimulationGrid {
    pub voxel_size: f32,
    pub brick_size: BrickSize,
    pub velocity_divisor: GridDivisor,
    pub smoke_divisor: GridDivisor,
    pub scalar_correction: bool,
    pub seed: u32,
}

impl Default for SimulationGrid {
    fn default() -> Self {
        Self {
            voxel_size: 0.02,
            brick_size: BrickSize::Sixteen,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Full,
            scalar_correction: true,
            seed: 1,
        }
    }
}

impl SimulationGrid {
    pub fn validate(self) -> Result<Self> {
        number(self.voxel_size, "体素尺寸", 0.002, 4.0)?;
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridOptions {
    pub max_voxels: u32,
    pub cutoff: f32,
    pub ground: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlameOptions {
    pub lifespan: f32,
    pub heat_rate: f32,
    pub smoke_rate: f32,
    pub expansion_rate: f32,
    pub cooling: f32,
    pub color: Vec3,
    pub brightness: f32,
    pub opacity: f32,
    pub temperature: f32,
    pub soot_glow: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmokeOptions {
    pub dissipation: f32,
    pub color: Vec3,
    pub density: f32,
    pub scattering: f32,
    pub shadow_density: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionOptions {
    pub buoyancy: f32,
    pub smoke_weight: f32,
    pub damping: f32,
    pub vorticity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightingOptions {
    pub illuminate_scene: bool,
    pub intensity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderingOptions {
    pub lighting_divisor: GridDivisor,
    pub filter: ReconstructionFilter,
    pub ray_steps: u32,
    pub half_resolution: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimulationOptions {
    pub grid: GridOptions,
    pub flame: FlameOptions,
    pub smoke: SmokeOptions,
    pub motion: MotionOptions,
    pub fuel: FuelSettings,
    pub lighting: LightingOptions,
    pub rendering: RenderingOptions,
}

impl Default for SimulationOptions {
    fn default() -> Self {
        Self {
            grid: GridOptions {
                max_voxels: 8_000_000,
                cutoff: 0.05,
                ground: true,
            },
            flame: FlameOptions {
                lifespan: 1.2,
                heat_rate: 4.0,
                smoke_rate: 2.0,
                expansion_rate: 1.0,
                cooling: 0.62,
                color: [1.0; 3],
                brightness: 1.4,
                opacity: 0.55,
                temperature: 3200.0,
                soot_glow: 1.0,
            },
            smoke: SmokeOptions {
                dissipation: 0.35,
                color: srgb(0x25292e).expect("有效的默认烟雾颜色"),
                density: 2.5,
                scattering: 0.38,
                shadow_density: 3.5,
            },
            motion: MotionOptions {
                buoyancy: 1.6,
                smoke_weight: 0.12,
                damping: 0.1,
                vorticity: 3.2,
            },
            fuel: FuelSettings::default(),
            lighting: LightingOptions {
                illuminate_scene: true,
                intensity: 1.0,
            },
            rendering: RenderingOptions {
                lighting_divisor: GridDivisor::Quarter,
                filter: ReconstructionFilter::Cubic,
                ray_steps: 256,
                half_resolution: true,
            },
        }
    }
}

impl SimulationOptions {
    /// 在替换当前配置前校验全部参数，非法值不会被提交给 GPU。
    pub fn validate(self) -> Result<Self> {
        ensure!(
            (4096..=268_435_456).contains(&self.grid.max_voxels),
            "体素预算越界"
        );
        ensure!(
            (8..=1024).contains(&self.rendering.ray_steps),
            "光线步数越界"
        );
        number(self.grid.cutoff, "体素截止值", 0.0, 1.0)?;
        number(self.flame.lifespan, "火焰寿命", 0.01, 5.0)?;
        number(self.flame.temperature, "火焰最高温度", 800.0, 10000.0)?;
        number(self.flame.soot_glow, "烟尘发光", 0.0, 5.0)?;
        number(self.smoke.scattering, "烟雾散射", -0.9, 0.9)?;
        number(self.fuel.ignition_heat, "燃料点火温度", 0.0, 100.0)?;
        number(self.fuel.burn_rate, "燃料燃烧速率", 0.0, 100.0)?;
        vector(self.flame.color, "火焰颜色", 0.0, 1.0)?;
        vector(self.smoke.color, "烟雾颜色", 0.0, 1.0)?;
        for (value, name) in [
            (self.flame.heat_rate, "热量生成速率"),
            (self.flame.smoke_rate, "烟雾生成速率"),
            (self.flame.expansion_rate, "火焰膨胀率"),
            (self.flame.cooling, "火焰冷却率"),
            (self.flame.brightness, "火焰亮度"),
            (self.flame.opacity, "火焰消光"),
            (self.smoke.dissipation, "烟雾消散率"),
            (self.smoke.density, "烟雾密度"),
            (self.smoke.shadow_density, "烟雾阴影密度"),
            (self.motion.buoyancy, "浮力"),
            (self.motion.smoke_weight, "烟雾重量"),
            (self.motion.damping, "速度阻尼"),
            (self.motion.vorticity, "涡量约束"),
            (self.lighting.intensity, "场景照明强度"),
        ] {
            number(value, name, 0.0, 20.0)?;
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Emission {
    pub flame: f32,
    pub heat: f32,
    pub smoke: f32,
    pub fuel: f32,
}

impl Emission {
    pub(crate) fn validate(self) -> Result<Self> {
        number(self.flame, "火焰归一化寿命", 0.0, 1.0)?;
        for rate in [self.heat, self.smoke, self.fuel] {
            number(rate, "发射量", 0.0, 100.0)?;
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VelocityOptions {
    pub direction: Vec3,
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmitterKind {
    Fire,
    Jet,
    Smoke,
    Emitter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmitterOptions {
    pub radius: f32,
    pub active: bool,
    pub emission: Emission,
    pub velocity: Option<VelocityOptions>,
}

impl EmitterOptions {
    pub fn preset(kind: EmitterKind) -> Self {
        let (radius, flame, heat, smoke, speed) = match kind {
            EmitterKind::Fire => (0.38, 1.0, 1.5, 0.0, 1.4),
            EmitterKind::Jet => (0.22, 1.0, 2.5, 0.0, 10.0),
            EmitterKind::Smoke => (0.4, 0.0, 0.85, 4.0, 1.2),
            EmitterKind::Emitter => (0.3, 0.0, 0.0, 0.0, 0.0),
        };
        Self {
            radius,
            active: true,
            emission: Emission {
                flame,
                heat,
                smoke,
                fuel: 0.0,
            },
            velocity: (kind != EmitterKind::Emitter).then_some(VelocityOptions {
                direction: [0.0, 1.0, 0.0],
                speed,
            }),
        }
    }

    pub fn validate(mut self) -> Result<Self> {
        number(self.radius, "发射器半径", 0.01, 16.0)?;
        self.emission.validate()?;
        if let Some(velocity) = &mut self.velocity {
            velocity.direction = direction(velocity.direction, "发射方向")?;
            number(velocity.speed, "发射速度", 0.0, 50.0)?;
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExplosionOptions {
    pub radius: f32,
    pub charge: Emission,
    pub outward_speed: f32,
    pub variation_period: f32,
    pub variation_strength: f32,
}

impl Default for ExplosionOptions {
    fn default() -> Self {
        Self {
            radius: 0.5,
            charge: Emission {
                flame: 1.0,
                heat: 2.0,
                ..Default::default()
            },
            outward_speed: 8.0,
            variation_period: 0.5,
            variation_strength: 0.0,
        }
    }
}

impl ExplosionOptions {
    pub fn validate(self) -> Result<Self> {
        self.charge.validate()?;
        number(self.radius, "爆炸半径", 0.01, 16.0)?;
        number(self.outward_speed, "爆炸扩张速度", 0.0, 50.0)?;
        number(self.variation_period, "爆炸扰动尺度", 0.01, 32.0)?;
        number(self.variation_strength, "爆炸扰动强度", 0.0, 1.0)?;
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ForceField {
    Wind {
        direction: Vec3,
        strength: f32,
    },
    Turbulence {
        strength: f32,
        scale: f32,
    },
    Vortex {
        center: Vec3,
        axis: Vec3,
        strength: f32,
        radius: f32,
        lift: f32,
        inward: f32,
    },
    Radial {
        center: Vec3,
        strength: f32,
        radius: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForceOptions {
    pub field: ForceField,
    pub active: bool,
}

impl ForceOptions {
    pub fn validate(mut self) -> Result<Self> {
        match &mut self.field {
            ForceField::Wind {
                direction: axis,
                strength,
            } => {
                *axis = direction(*axis, "风向")?;
                number(*strength, "风强度", 0.0, 50.0)?;
            }
            ForceField::Turbulence { strength, scale } => {
                number(*strength, "湍流强度", 0.0, 50.0)?;
                number(*scale, "湍流尺度", 0.01, 32.0)?;
            }
            ForceField::Vortex {
                center,
                axis,
                strength,
                radius,
                lift,
                inward,
            } => {
                vector(*center, "涡旋中心", -1e6, 1e6)?;
                *axis = direction(*axis, "涡旋轴向")?;
                number(*strength, "涡旋强度", -50.0, 50.0)?;
                number(*radius, "涡旋半径", 0.01, 32.0)?;
                number(*lift, "涡旋升力", -50.0, 50.0)?;
                number(*inward, "涡旋向内吸力", 0.0, 50.0)?;
            }
            ForceField::Radial {
                center,
                strength,
                radius,
            } => {
                vector(*center, "径向力中心", -1e6, 1e6)?;
                number(*strength, "径向力强度", -50.0, 50.0)?;
                number(*radius, "径向力半径", 0.01, 32.0)?;
            }
        }
        Ok(self)
    }
}
