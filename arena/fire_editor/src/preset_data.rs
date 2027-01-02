//! 将随程序发布的 Fire Pro v11 文档转换为原生预览场景。

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use cell_fire::{
    engine::pool_layout::{BrickSize, GridDivisor},
    library::{
        fire_simulation::FireSimulation,
        handles::{
            AnalyticCollider, Collider, EmitterMesh, EmitterPreview, EmitterShape, ObjectId,
            RigidTransform,
        },
        options::{
            Emission, EmitterOptions, ExplosionOptions, ForceField, ForceOptions,
            ReconstructionFilter, SimulationGrid, SimulationOptions, Vec3, VelocityOptions, srgb,
        },
    },
};
use serde::Deserialize;

use crate::petrol::PetrolRole;

pub(crate) struct LoadedPreset {
    pub scene: FireSimulation,
    pub petrol_emitters: Vec<(ObjectId, PetrolRole)>,
    pub emitters: Vec<(ObjectId, String)>,
    pub forces: Vec<(ObjectId, String)>,
    pub colliders: Vec<(ObjectId, String)>,
    pub camera_eye: Vec3,
    pub camera_target: Vec3,
    pub recipe: String,
    pub sky: bool,
}

const FIREPLACE_COLLIDERS: [(Vec3, Vec3); 3] = [
    ([-1.42, 1.27, -0.55], [0.52, 2.1, 1.1]),
    ([1.42, 1.27, -0.55], [0.52, 2.1, 1.1]),
    ([0.0, 2.47, -0.55], [3.5, 0.3, 1.5]),
];

#[derive(Deserialize)]
struct Document {
    format: String,
    version: u32,
    id: String,
    name: String,
    scene: Scene,
    camera: Camera,
    simulation: Simulation,
    emitters: Vec<Emitter>,
    forces: Vec<Force>,
    colliders: Vec<ColliderDocument>,
}

#[derive(Deserialize)]
struct Scene {
    recipe: String,
    sky: bool,
}

#[derive(Deserialize)]
struct Camera {
    position: Vec3,
    target: Vec3,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Simulation {
    brick_size: Option<u32>,
    voxel_size: Option<f32>,
    velocity_divisor: Option<u32>,
    smoke_divisor: Option<u32>,
    scalar_mac_cormack: Option<bool>,
    seed: Option<u32>,
    grid: Grid,
    flame: Flame,
    smoke: Smoke,
    motion: Motion,
    fuel: Fuel,
    lighting: Lighting,
    rendering: Rendering,
}

// 文档可以只给出配置差异，未提供的字段沿用原生内核与源项目共有的默认值。
macro_rules! settings {
    ($name:ident { $($field:ident: $ty:ty),+ $(,)? }) => {
        #[derive(Deserialize, Default)]
        #[serde(default, rename_all = "camelCase")]
        struct $name { $($field: Option<$ty>),+ }
    };
}
settings!(Grid {
    max_voxels: u32,
    cutoff: f32,
    ground: bool
});
settings!(Flame {
    lifespan: f32,
    heat_rate: f32,
    smoke_rate: f32,
    expansion_rate: f32,
    cooling: f32,
    color: String,
    brightness: f32,
    opacity: f32,
    temperature: f32,
    soot_glow: f32
});
settings!(Smoke {
    dissipation: f32,
    color: String,
    density: f32,
    scattering: f32,
    shadow_density: f32
});
settings!(Motion {
    buoyancy: f32,
    smoke_weight: f32,
    damping: f32,
    vorticity: f32
});
settings!(Fuel {
    enabled: bool,
    ignition_heat: f32,
    burn_rate: f32
});
settings!(Lighting {
    illuminate_scene: bool,
    intensity: f32
});
settings!(Rendering {
    lighting_divisor: u32,
    filter: Filter,
    ray_steps: u32,
    half_resolution: bool
});
settings!(Variation {
    period: f32,
    strength: f32
});

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Filter {
    Trilinear,
    Quadratic,
    Cubic,
}

impl From<Filter> for ReconstructionFilter {
    fn from(value: Filter) -> Self {
        match value {
            Filter::Trilinear => Self::Trilinear,
            Filter::Quadratic => Self::Quadratic,
            Filter::Cubic => Self::Cubic,
        }
    }
}

#[derive(Deserialize)]
struct Emitter {
    id: String,
    #[serde(rename = "cycleRole")]
    cycle_role: Option<String>,
    name: String,
    mode: EmitterMode,
    shape: Shape,
    radius: f32,
    size: Vec3,
    position: Vec3,
    rotation: Vec3,
    options: EmitterSettings,
    burst: Burst,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum EmitterMode {
    Continuous,
    Burst,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Sphere,
    Box,
    Disk,
    Torus,
    Letters,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct EmitterSettings {
    active: Option<bool>,
    emission: SourceEmission,
    velocity: Option<Velocity>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SourceEmission {
    flame: f32,
    heat_rate: f32,
    smoke_rate: f32,
    fuel_rate: f32,
}

#[derive(Deserialize)]
struct Velocity {
    direction: Vec3,
    speed: f32,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Burst {
    radius: Option<f32>,
    outward_speed: Option<f32>,
    charge: Charge,
    variation: Variation,
}

settings!(Charge {
    flame: f32,
    heat: f32,
    smoke: f32,
    fuel: f32
});

#[derive(Deserialize)]
struct Force {
    id: String,
    name: String,
    options: ForceSettings,
    targets: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ForceSettings {
    active: Option<bool>,
    #[serde(flatten)]
    field: Field,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Field {
    Wind {
        strength: f32,
        direction: Vec3,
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

impl From<Field> for ForceField {
    fn from(value: Field) -> Self {
        match value {
            Field::Wind {
                strength,
                direction,
            } => Self::Wind {
                strength,
                direction,
            },
            Field::Turbulence { strength, scale } => Self::Turbulence { strength, scale },
            Field::Vortex {
                center,
                axis,
                strength,
                radius,
                lift,
                inward,
            } => Self::Vortex {
                center,
                axis,
                strength,
                radius,
                lift,
                inward,
            },
            Field::Radial {
                center,
                strength,
                radius,
            } => Self::Radial {
                center,
                strength,
                radius,
            },
        }
    }
}

#[derive(Deserialize)]
struct ColliderDocument {
    id: String,
    name: String,
    shape: ColliderShape,
    size: Vec3,
    radius: f32,
    position: Vec3,
    rotation: Vec3,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ColliderShape {
    Sphere,
    Box,
}

pub(crate) fn empty() -> Result<LoadedPreset> {
    // 网页的空白模拟使用内核默认参数和独立取景。
    Ok(LoadedPreset {
        scene: FireSimulation::new(SimulationGrid::default(), SimulationOptions::default())?,
        petrol_emitters: Vec::new(),
        emitters: Vec::new(),
        forces: Vec::new(),
        colliders: Vec::new(),
        camera_eye: [6.0, 4.5, 7.0],
        camera_target: [0.0, 1.7, 0.0],
        recipe: "empty".to_owned(),
        sky: false,
    })
}

pub(crate) fn load(id: &str) -> Result<LoadedPreset> {
    let asset = crate::preset_catalog::find(id).context("找不到内置火焰预设")?;
    let document: Document = serde_json::from_str(asset.json).context("解析 Fire Pro 预设")?;
    ensure!(document.id == id, "内置预设标识不匹配");
    resolve(document, Some(id))
}

pub(crate) fn imported(value: &serde_json::Value) -> Result<LoadedPreset> {
    resolve(
        serde_json::from_value(value.clone()).context("解析 Fire Pro 预设")?,
        None,
    )
}

fn resolve(document: Document, builtin: Option<&str>) -> Result<LoadedPreset> {
    ensure!(
        document.format == "fire-pro" && document.version == 11,
        "预设标识或文档版本不匹配"
    );
    ensure!(
        !document.name.trim().is_empty() && document.name.chars().count() <= 120,
        "预设名称须为 1 至 120 个字符"
    );
    crate::preset_catalog::stage_recipe(document.scene.recipe.as_str())?;
    ensure!(
        document.emitters.len() <= 32
            && document.forces.len() <= 32
            && document.colliders.len() <= 32,
        "预设对象数量超出预览预算"
    );
    let mut identities = HashSet::from([document.id.as_str()]);
    ensure!(!document.id.trim().is_empty(), "预设标识为空");
    for (id, name) in document
        .emitters
        .iter()
        .map(|item| (&item.id, &item.name))
        .chain(document.forces.iter().map(|item| (&item.id, &item.name)))
        .chain(document.colliders.iter().map(|item| (&item.id, &item.name)))
    {
        ensure!(
            !id.trim().is_empty() && identities.insert(id.as_str()),
            "对象标识为空或重复"
        );
        ensure!(
            !name.trim().is_empty() && name.chars().count() <= 120,
            "对象名称须为 1 至 120 个字符"
        );
    }
    let Camera {
        position: camera_eye,
        target: camera_target,
    } = document.camera;
    ensure!(
        camera_eye
            .into_iter()
            .chain(camera_target)
            .all(f32::is_finite)
            && camera_eye
                .iter()
                .zip(camera_target)
                .map(|(eye, target)| (eye - target).powi(2))
                .sum::<f32>()
                > 0.01_f32.powi(2),
        "预设相机位置无效"
    );

    let (mut grid, mut options) = document.simulation.resolve()?;
    match builtin.unwrap_or_default() {
        "small-flame" => {
            // 小火苗的光程只有数厘米，提高消光让火芯遮住背后的地面。
            // 消光也会增强自发光，因此单独校准亮度，保留火芯与边缘的层次。
            options.flame.opacity = 20.0;
            options.flame.brightness = 0.32;
        }
        crate::preset_catalog::CAMPFIRE => {
            // 沿用营火通过前台验收的网格，保留原预设的发射和渲染参数。
            grid.voxel_size = 0.08;
            grid.brick_size = BrickSize::Eight;
            grid.velocity_divisor = GridDivisor::Half;
            grid.smoke_divisor = GridDivisor::Full;
            grid.scalar_correction = true;
            options.grid.max_voxels = 262_144;
        }
        "fuel-fireball" => {
            // 爆发峰值容易挤满原来的细网格。保留爆发范围，限制每步需要处理的体素。
            grid.voxel_size = 0.075;
            grid.scalar_correction = false;
            options.grid.max_voxels = 1_048_576;
            // 粗网格在火团内部留有较厚的烟层。降低自遮蔽，让热烟保留暖色层次。
            options.smoke.density *= 0.80;
            options.smoke.shadow_density *= 0.73;
        }
        "delayed-ignition" => {
            // 延迟点火的长烟羽采用略粗的预览体素，发射和点火时序仍按原预设。
            grid.voxel_size = 0.075;
            options.grid.max_voxels = 393_216;
        }
        "fire-tornado" => {
            // 保留涡流和发射器参数，降低长火柱每步的求解规模。
            grid.voxel_size = 0.08;
            options.grid.max_voxels = 524_288;
        }
        "moving-emitter" => {
            // 略放宽移动源扫过区域的体素间距，减小帧耗时波动。
            grid.voxel_size *= 1.2;
        }
        _ => {}
    }
    if builtin.is_some() {
        // 统一 8^3 精细砖粒度以消除 16^3 巨砖 75%+ 空体素外扩浪费，同时采用全分辨率
        // 烟雾通道消除额外 3 个粗烟 Pass 与翻倍的渲染/光照 3D 采样。
        grid.brick_size = BrickSize::Eight;
        if grid.smoke_divisor == GridDivisor::Half {
            grid.smoke_divisor = GridDivisor::Full;
        }
        options.grid.max_voxels = options.grid.max_voxels.min(524_288);
    }
    let mut scene = FireSimulation::new(grid, options)?;
    let mut known_emitters = HashMap::new();
    let mut emitters = Vec::new();
    let mut petrol_emitters = Vec::new();
    for emitter in document.emitters {
        let preview = emitter.preview();
        let native_id = scene.add_emitter(
            preview.options,
            RigidTransform::translation(preview.position)?,
        )?;
        let mesh = if preview.shape != EmitterShape::Mesh {
            None
        } else if document.scene.recipe == "flaming-letters" {
            Some(EmitterMesh {
                triangles: crate::preset_catalog::STAGE_ASSETS.letter_triangles()?,
                collides: true,
            })
        } else {
            Some(cell_fire_lab::letter_mesh::default_emitter_mesh())
        };
        scene
            .configure_emitter_preview_with_mesh(native_id, preview, mesh)
            .with_context(|| format!("加载发射器 {}", emitter.name))?;
        if let Some(role) = emitter.cycle_role.as_deref() {
            ensure!(
                document.scene.recipe == crate::preset_catalog::PETROL,
                "四冲程发射角色需要发动机预设"
            );
            petrol_emitters.push((native_id, PetrolRole::try_from(role)?));
        }
        if !preview.burst_mode {
            known_emitters.insert(emitter.id, native_id);
        }
        emitters.push((native_id, emitter.name));
    }
    let mut forces = Vec::new();
    for force in document.forces {
        let targets = force
            .targets
            .map(|targets| {
                ensure!(
                    targets.len() <= 32
                        && targets.iter().collect::<HashSet<_>>().len() == targets.len(),
                    "力场目标数量超限或重复"
                );
                targets
                    .into_iter()
                    .map(|target| {
                        known_emitters
                            .get(&target)
                            .copied()
                            .context("未知的力场目标")
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?;
        let options = ForceOptions {
            field: force.options.field.into(),
            active: force.options.active.unwrap_or(true),
        };
        let native_id = scene
            .add_force(options, targets)
            .with_context(|| format!("加载力场 {}", force.name))?;
        forces.push((native_id, force.name));
    }
    let mut colliders = Vec::new();
    for collider in document.colliders {
        let shape = match collider.shape {
            ColliderShape::Sphere => AnalyticCollider::Sphere {
                radius: collider.radius,
            },
            ColliderShape::Box => AnalyticCollider::Box {
                size: collider.size,
            },
        };
        let collider_object = Collider::analytic(
            shape,
            RigidTransform::euler_xyz(collider.position, collider.rotation.map(f32::to_degrees))?,
        )
        .with_context(|| format!("加载碰撞体 {}", collider.name))?;
        colliders.push((scene.add_collider(collider_object)?, collider.name));
    }
    if document.scene.recipe == "fireplace" {
        // 网页运行时会把两侧炉柱和炉楣注册为实体盒。它们不在预设 JSON 的 colliders 里。
        for (center, size) in FIREPLACE_COLLIDERS {
            scene.add_collider(Collider::analytic(
                AnalyticCollider::Box { size },
                RigidTransform::translation(center)?,
            )?)?;
        }
    }
    Ok(LoadedPreset {
        scene,
        petrol_emitters,
        emitters,
        forces,
        colliders,
        camera_eye,
        camera_target,
        recipe: document.scene.recipe,
        sky: document.scene.sky,
    })
}

impl Emitter {
    fn preview(&self) -> EmitterPreview {
        let source = &self.options;
        let emission = &source.emission;
        let options = EmitterOptions {
            radius: self.radius,
            active: source.active.unwrap_or(true),
            emission: Emission {
                flame: emission.flame,
                heat: emission.heat_rate,
                smoke: emission.smoke_rate,
                fuel: emission.fuel_rate,
            },
            velocity: source.velocity.as_ref().map(|velocity| VelocityOptions {
                direction: velocity.direction,
                speed: velocity.speed,
            }),
        };
        EmitterPreview {
            options,
            position: self.position,
            rotation: self.rotation.map(f32::to_degrees),
            shape: match self.shape {
                Shape::Sphere => EmitterShape::Sphere,
                Shape::Box => EmitterShape::Box,
                Shape::Disk => EmitterShape::Disk,
                Shape::Torus => EmitterShape::Torus,
                Shape::Letters => EmitterShape::Mesh,
            },
            size: self.size,
            burst_mode: matches!(self.mode, EmitterMode::Burst),
            burst: self.burst.resolve(),
        }
    }
}

impl Burst {
    fn resolve(&self) -> ExplosionOptions {
        let defaults = ExplosionOptions::default();
        ExplosionOptions {
            radius: self.radius.unwrap_or(defaults.radius),
            outward_speed: self.outward_speed.unwrap_or(defaults.outward_speed),
            variation_period: self.variation.period.unwrap_or(defaults.variation_period),
            variation_strength: self
                .variation
                .strength
                .unwrap_or(defaults.variation_strength),
            charge: Emission {
                flame: self.charge.flame.unwrap_or(defaults.charge.flame),
                heat: self.charge.heat.unwrap_or(defaults.charge.heat),
                smoke: self.charge.smoke.unwrap_or(defaults.charge.smoke),
                fuel: self.charge.fuel.unwrap_or(defaults.charge.fuel),
            },
        }
    }
}

impl Simulation {
    fn resolve(self) -> Result<(SimulationGrid, SimulationOptions)> {
        let mut grid = SimulationGrid::default();
        if let Some(size) = self.brick_size {
            grid.brick_size = match size {
                8 => BrickSize::Eight,
                16 => BrickSize::Sixteen,
                32 => BrickSize::ThirtyTwo,
                _ => bail!("无效的砖块尺寸 {size}"),
            };
        }
        if let Some(value) = self.velocity_divisor {
            grid.velocity_divisor = divisor(value)?;
        }
        if let Some(value) = self.smoke_divisor {
            grid.smoke_divisor = divisor(value)?;
        }
        grid.voxel_size = self.voxel_size.unwrap_or(grid.voxel_size);
        grid.scalar_correction = self.scalar_mac_cormack.unwrap_or(grid.scalar_correction);
        grid.seed = self.seed.unwrap_or(grid.seed);
        let mut options = SimulationOptions::default();
        macro_rules! patch {
            ($group:ident: $($field:ident),+ $(,)?) => {
                $(if let Some(value) = self.$group.$field { options.$group.$field = value; })+
            };
        }
        patch!(grid: max_voxels, cutoff, ground);
        patch!(flame: lifespan, heat_rate, smoke_rate, expansion_rate, cooling, brightness, opacity, temperature, soot_glow);
        patch!(smoke: dissipation, density, scattering, shadow_density);
        patch!(motion: buoyancy, smoke_weight, damping, vorticity);
        patch!(fuel: enabled, ignition_heat, burn_rate);
        patch!(lighting: illuminate_scene, intensity);
        patch!(rendering: ray_steps, half_resolution);

        if let Some(value) = self.flame.color {
            options.flame.color = color(&value)?;
        }
        if let Some(value) = self.smoke.color {
            options.smoke.color = color(&value)?;
        }
        if let Some(value) = self.rendering.filter {
            options.rendering.filter = value.into();
        }
        if let Some(value) = self.rendering.lighting_divisor {
            options.rendering.lighting_divisor = divisor(value)?;
        }
        Ok((grid, options))
    }
}

fn color(value: &str) -> Result<Vec3> {
    let hex = value.strip_prefix('#').context("预设颜色必须以 # 开头")?;
    ensure!(hex.len() == 6, "预设颜色必须是 24 位 RGB");
    srgb(u32::from_str_radix(hex, 16).context("预设颜色格式错误")?)
}

fn divisor(value: u32) -> Result<GridDivisor> {
    Ok(match value {
        1 => GridDivisor::Full,
        2 => GridDivisor::Half,
        4 => GridDivisor::Quarter,
        _ => bail!("无效的网格分辨率除数 {value}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset_catalog::PRESETS;

    #[test]
    fn fireplace_registers_the_two_posts_and_mantel_as_solids() {
        use cell_fire::library::handles::ColliderFrame;
        let mut loaded = load("fireplace").unwrap();
        // 壁炉的源发射器和力场先注册；配方的炉体依次注册在二者之后。
        let last_source = loaded.forces[0].0;
        let voxel_size = loaded.scene.grid().voxel_size;
        for (index, (expected_center, expected_size)) in FIREPLACE_COLLIDERS.iter().enumerate() {
            let collider = loaded
                .scene
                .collider_mut(last_source + 1 + index as u64)
                .unwrap();
            let ColliderFrame::Box {
                center,
                half_extents,
                ..
            } = collider.frame(voxel_size).unwrap()
            else {
                panic!("炉体应使用解析盒");
            };
            assert_eq!(center, *expected_center);
            assert_eq!(half_extents, expected_size.map(|size| size * 0.5));
        }
    }

    #[test]
    fn every_embedded_document_loads_as_a_native_scene() {
        for preset in PRESETS {
            let loaded = load(preset.key)
                .unwrap_or_else(|error| panic!("预设 {} 无法加载：{error:#}", preset.key));
            assert!(
                loaded
                    .emitters
                    .iter()
                    .all(|(id, _)| loaded.scene.emitter_preview(*id).is_some())
            );
            assert!(
                loaded
                    .forces
                    .iter()
                    .all(|(id, _)| loaded.scene.force(*id).is_some())
            );
        }
        let campfire = load("campfire").unwrap();
        assert_eq!(campfire.scene.grid().brick_size, BrickSize::Eight);
        assert_eq!(campfire.scene.grid().voxel_size, 0.08);
        assert_eq!(campfire.scene.options().grid.max_voxels, 262_144);
        assert_eq!(campfire.forces.len(), 2);
        let smoke = load("industrial-smoke").unwrap();
        assert!(!smoke.scene.grid().scalar_correction);
        assert_eq!(smoke.scene.grid().velocity_divisor, GridDivisor::Full);
        assert_eq!(
            smoke
                .scene
                .emitter_preview(smoke.emitters[0].0)
                .unwrap()
                .options
                .emission
                .smoke,
            20.0
        );
        let tornado = load("fire-tornado").unwrap();
        assert_eq!(tornado.emitters.len(), 3);
        assert!(matches!(
            tornado
                .scene
                .force(tornado.forces[0].0)
                .unwrap()
                .options()
                .field,
            ForceField::Vortex { .. }
        ));
        let fireball = load("fuel-fireball").unwrap();
        let burst = fireball
            .scene
            .emitter_preview(fireball.emitters[0].0)
            .unwrap();
        assert!(burst.burst_mode);
        assert_eq!(burst.burst.charge.fuel, 0.62);
    }
}
