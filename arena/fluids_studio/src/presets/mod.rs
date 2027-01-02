//! 全部 13 个交互式物理预设（完整对齐 threejs-particle-fluids demo/presets）。

use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::sync::Arc;

use crate::gpu::camera::MAT4_IDENTITY;
use crate::gpu::viewport_renderer::{
    MeshUniform, SoftbodyDrawUniform, SoftbodyVertex, StageUniform, ViewportRenderer,
    default_mesh_uniform,
};
use crate::render::{
    fluid_surface::FluidAppearance, gas_volume::GasVolumeRenderer,
};
use crate::sim::{
    cloth::{ClothConfig, ClothGraph, ClothSystem},
    core::{
        accumulator::Accumulator,
        hash_grid::HashGrid,
        particles::{ParticleInit, ParticleRange, ParticleSystem},
        primitives::{IntegratorAndColliders, PrimitiveCollider, StepUniform},
    },
    fluid::{FluidConfig, FluidSolver},
    gas::{GasConfig, GasSystem},
    sdf::{
        SdfCollider, decode_rgba_asset, duck_albedo_rgba, duck_mr_rgba, duck_normal_rgba,
        elastic_colormap_rgba, load_softbody_asset, load_stanford_bunny_pair,
        make_beveled_box_mesh, make_box_mesh, make_curved_arch_mesh, make_cylinder_mesh,
        make_lathe_pedestal_mesh, make_rounded_rect_shell_mesh, make_sphere_mesh,
    },
    simulation::{ImpulsePass, Simulation},
    softbody::{ShapeMatchingMode, SoftbodyDef, SoftbodySystem, voxelize_mesh},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PresetId {
    WaveChamber,
    CrownImpact,
    DamBreak,
    LiquidMarble,
    HoneyBunny,
    Buoyancy,
    ElasticStudies,
    BunnyLineup,
    BananaBlender,
    SilkInMotion,
    VelvetDrape,
    TarpRunoff,
    VortexPlume,
}

impl PresetId {
    pub const ALL: &'static [PresetId] = &[
        Self::WaveChamber,
        Self::CrownImpact,
        Self::DamBreak,
        Self::LiquidMarble,
        Self::HoneyBunny,
        Self::Buoyancy,
        Self::ElasticStudies,
        Self::BunnyLineup,
        Self::BananaBlender,
        Self::SilkInMotion,
        Self::VelvetDrape,
        Self::TarpRunoff,
        Self::VortexPlume,
    ];

    pub fn from_slug(s: &str) -> Option<Self> {
        match s {
            "wave-chamber" => Some(Self::WaveChamber),
            "crown-impact" => Some(Self::CrownImpact),
            "dam-break" => Some(Self::DamBreak),
            "liquid-marble" => Some(Self::LiquidMarble),
            "viscous-pour" => Some(Self::HoneyBunny),
            "buoyancy" => Some(Self::Buoyancy),
            "elastic-studies" => Some(Self::ElasticStudies),
            "bunny-lineup" => Some(Self::BunnyLineup),
            "banana-blender" => Some(Self::BananaBlender),
            "silk-in-motion" => Some(Self::SilkInMotion),
            "velvet-drape" => Some(Self::VelvetDrape),
            "tarp-runoff" => Some(Self::TarpRunoff),
            "vortex-plume" => Some(Self::VortexPlume),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::WaveChamber => "wave-chamber",
            Self::CrownImpact => "crown-impact",
            Self::DamBreak => "dam-break",
            Self::LiquidMarble => "liquid-marble",
            Self::HoneyBunny => "viscous-pour",
            Self::Buoyancy => "buoyancy",
            Self::ElasticStudies => "elastic-studies",
            Self::BunnyLineup => "bunny-lineup",
            Self::BananaBlender => "banana-blender",
            Self::SilkInMotion => "silk-in-motion",
            Self::VelvetDrape => "velvet-drape",
            Self::TarpRunoff => "tarp-runoff",
            Self::VortexPlume => "vortex-plume",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ControlSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub default: f32,
    pub unit: &'static str,
    pub restart: bool,
}

#[derive(Clone, Debug)]
pub struct PresetSpec {
    #[allow(dead_code)]
    pub id: PresetId,
    pub number: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    pub camera_pos: [f32; 3],
    pub camera_target: [f32; 3],
    pub controls: Vec<ControlSpec>,
}

pub type ControlValues = BTreeMap<String, f32>;

fn ctrl(
    key: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    step: f32,
    default: f32,
    unit: &'static str,
    restart: bool,
) -> ControlSpec {
    ControlSpec {
        key,
        label,
        min,
        max,
        step,
        default,
        unit,
        restart,
    }
}

pub fn preset_spec(id: PresetId) -> PresetSpec {
    match id {
        PresetId::WaveChamber => PresetSpec {
            id,
            number: "01",
            name: "Wave Chamber",
            category: "FLUID DYNAMICS",
            group: "Liquids",
            description: "A sealed tank turns end over end, sending water over alternating baffles.",
            camera_pos: [1.55, 1.55, 3.25],
            camera_target: [0.0, 0.98, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 9.81, "m/s²", false),
                ctrl("viscosity", "Viscosity", 0.005, 0.3, 0.005, 0.06, "", false),
                ctrl("tension", "Surface Tension", 0.0, 0.28, 0.01, 0.12, "", false),
                ctrl("speed", "Rotation Speed", 0.0, 1.5, 0.05, 0.4, "rad/s", false),
            ],
        },
        PresetId::CrownImpact => PresetSpec {
            id,
            number: "02",
            name: "Water Drop",
            category: "SPLASH & COLLISION",
            group: "Liquids",
            description: "A falling water drop splashes into a shallow pool.",
            camera_pos: [1.85, 1.65, 2.5],
            camera_target: [0.0, 0.35, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 7.0, "m/s²", false),
                ctrl("viscosity", "Viscosity", 0.005, 0.3, 0.005, 0.035, "", false),
                ctrl("tension", "Surface Tension", 0.0, 0.28, 0.01, 0.16, "", false),
                ctrl("height", "Drop Height", 0.65, 1.4, 0.05, 1.1, "m", true),
            ],
        },
        PresetId::DamBreak => PresetSpec {
            id,
            number: "03",
            name: "Dam Break",
            category: "FLOOD & OBSTACLE",
            group: "Liquids",
            description: "A water column collapses and crashes into a Stanford bunny SDF obstacle.",
            camera_pos: [2.2, 1.7, 2.6],
            camera_target: [0.0, 0.3, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 9.81, "m/s²", false),
                ctrl("viscosity", "Viscosity", 0.005, 0.3, 0.005, 0.01, "", false),
                ctrl("tension", "Surface Tension", 0.0, 0.28, 0.01, 0.08, "", false),
                ctrl("height", "Water Height", 0.3, 0.9, 0.05, 0.8, "m", true),
            ],
        },
        PresetId::LiquidMarble => PresetSpec {
            id,
            number: "04",
            name: "Liquid Marble",
            category: "SURFACE TENSION",
            group: "Liquids",
            description: "Inward radial gravity holds a floating drop. Click to burst it from the center.",
            camera_pos: [1.25, 0.85, 1.65],
            camera_target: [0.0, 0.5, 0.0],
            controls: vec![
                ctrl("gravity", "Inward Gravity", 0.0, 8.0, 0.1, 2.5, "m/s²", false),
                ctrl("tension", "Surface Tension", 0.0, 0.28, 0.01, 0.12, "", false),
                ctrl("viscosity", "Viscosity", 0.005, 0.3, 0.005, 0.08, "", false),
            ],
        },
        PresetId::HoneyBunny => PresetSpec {
            id,
            number: "05",
            name: "Honey Bunny",
            category: "VISCOSITY",
            group: "Liquids",
            description: "A circling nozzle drizzles thick honey (implicit viscosity) over the Stanford bunny.",
            camera_pos: [1.05, 0.85, 1.55],
            camera_target: [0.0, 0.25, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 9.8, "m/s²", false),
                ctrl("viscosity", "Implicit Viscosity", 0.1, 30.0, 0.5, 20.0, "", false),
                ctrl("tension", "Surface Tension", 0.0, 0.28, 0.005, 0.015, "", false),
                ctrl("friction", "Bunny Friction", 0.0, 2.0, 0.05, 1.2, "", false),
            ],
        },
        PresetId::Buoyancy => PresetSpec {
            id,
            number: "06",
            name: "Buoyancy",
            category: "FLUID & SOLID",
            group: "Liquids",
            description: "Rubber ducks bob in clear water via Akinci two-way fluid-solid coupling.",
            camera_pos: [1.95, 1.5, 2.8],
            camera_target: [0.0, 0.35, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 5.0, "m/s²", false),
                ctrl("density", "Relative Density", 0.15, 2.0, 0.05, 0.4, "", true),
                ctrl("viscosity", "Viscosity", 0.005, 0.3, 0.005, 0.025, "", false),
                ctrl("tension", "Surface Tension", 0.0, 0.28, 0.005, 0.055, "", false),
            ],
        },
        PresetId::ElasticStudies => PresetSpec {
            id,
            number: "07",
            name: "Soft Body Squeeze",
            category: "SOFT BODIES",
            group: "Soft Body",
            description: "20 soft forms squeezed between moving plates (local shape matching).",
            camera_pos: [1.5, 2.2, 3.1],
            camera_target: [0.0, 0.35, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 6.0, "m/s²", false),
                ctrl("compression", "Compression", 0.0, 1.0, 0.05, 0.8, "", false),
                ctrl("softness", "Softness", 0.0, 1.0, 0.05, 0.9, "", true),
            ],
        },
        PresetId::BunnyLineup => PresetSpec {
            id,
            number: "08",
            name: "Bunny Lineup",
            category: "SOFT BODIES",
            group: "Soft Body",
            description: "Five jelly bunnies drop side by side, from firm rubber to loose jelly.",
            camera_pos: [0.0, 0.75, 3.3],
            camera_target: [0.0, 0.22, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 9.8, "m/s²", false),
                ctrl("height", "Drop Height", 0.05, 1.2, 0.05, 0.5, "m", true),
                ctrl("softness", "Softness", 0.1, 2.0, 0.05, 1.0, "", true),
            ],
        },
        PresetId::BananaBlender => PresetSpec {
            id,
            number: "09",
            name: "Banana Blender",
            category: "SOFT BODIES",
            group: "Soft Body",
            description: "Eight soft bananas swirl in liquid driven by a spinning paddle.",
            camera_pos: [1.7, 1.6, 2.3],
            camera_target: [0.0, 0.65, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 9.8, "m/s²", false),
                ctrl("viscosity", "Viscosity", 0.005, 0.3, 0.005, 0.06, "", false),
                ctrl("rpm", "Paddle Speed", 0.0, 240.0, 5.0, 60.0, "rpm", false),
                ctrl("softness", "Softness", 0.0, 1.0, 0.05, 0.6, "", true),
            ],
        },
        PresetId::SilkInMotion => PresetSpec {
            id,
            number: "10",
            name: "Velvet Curtain",
            category: "CLOTH & COLLISION",
            group: "Cloth",
            description: "A moving sphere pushes through red velvet with wind and grazing-angle sheen.",
            camera_pos: [1.9, 1.35, 2.7],
            camera_target: [0.0, 0.85, 0.0],
            controls: vec![
                ctrl("wind", "Wind Speed", 0.0, 6.0, 0.1, 0.3, "m/s", false),
                ctrl("speed", "Sphere Speed", 0.2, 2.0, 0.1, 0.8, "", false),
                ctrl("bend", "Drape Softness", 0.0, 1.0, 0.05, 0.75, "", false),
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 6.0, "m/s²", false),
            ],
        },
        PresetId::VelvetDrape => PresetSpec {
            id,
            number: "11",
            name: "Velvet Drape",
            category: "CLOTH & COLLISION",
            group: "Cloth",
            description: "A square of red velvet drops onto the Stanford bunny SDF and settles into folds.",
            camera_pos: [1.2, 0.95, 1.6],
            camera_target: [0.0, 0.2, 0.0],
            controls: vec![
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 6.0, "m/s²", false),
                ctrl("height", "Drop Height", 0.5, 1.2, 0.05, 0.7, "m", true),
                ctrl("bend", "Drape Softness", 0.0, 1.0, 0.05, 0.8, "", false),
                ctrl("friction", "Bunny Friction", 0.0, 1.5, 0.05, 1.0, "", false),
                ctrl("damping", "Damping", 0.0, 0.6, 0.02, 0.2, "", false),
            ],
        },
        PresetId::TarpRunoff => PresetSpec {
            id,
            number: "12",
            name: "Tarp Runoff",
            category: "CLOTH & FLUID",
            group: "Cloth",
            description: "Red liquid pours onto a sloped yellow canvas tarp pinned to four posts.",
            camera_pos: [1.75, 1.45, 2.05],
            camera_target: [0.0, 0.5, 0.0],
            controls: vec![
                ctrl("slope", "Tarp Slope", 0.1, 0.45, 0.05, 0.3, "m", true),
                ctrl("tension", "Surface Tension", 0.0, 0.2, 0.005, 0.03, "", false),
                ctrl("gravity", "Gravity", 0.0, 15.0, 0.1, 9.81, "m/s²", false),
            ],
        },
        PresetId::VortexPlume => PresetSpec {
            id,
            number: "13",
            name: "Vortex Plume",
            category: "GAS & ADVECTION",
            group: "Gases",
            description: "A heated vent and swirling vanes drive buoyant air and volumetric smoke.",
            camera_pos: [1.9, 1.4, 2.6],
            camera_target: [0.0, 0.8, 0.0],
            controls: vec![
                ctrl("heat", "Heat", 0.0, 8.0, 0.1, 3.0, "m/s²", false),
                ctrl("swirl", "Swirl", 0.0, 0.8, 0.05, 0.35, "m/s", false),
                ctrl("emission", "Emission Rate", 1000.0, 7000.0, 250.0, 4500.0, "/s", false),
                ctrl("density", "Smoke Density", 0.2, 3.0, 0.1, 0.7, "", false),
            ],
        },
    }
}

pub fn default_values(id: PresetId) -> ControlValues {
    preset_spec(id)
        .controls
        .into_iter()
        .map(|c| (c.key.to_string(), c.default))
        .collect()
}

fn val(values: &ControlValues, key: &str, fallback: f32) -> f32 {
    values.get(key).copied().unwrap_or(fallback)
}

/// 在给定长方体区域内按晶格间距生成粒子（带微弱确定性抖动防止晶格伪影）。
fn fill_box(
    min: [f32; 3],
    max: [f32; 3],
    spacing: f32,
    inv_mass: f32,
    max_count: usize,
) -> Vec<ParticleInit> {
    let mut out = Vec::new();
    let nx = (((max[0] - min[0]) / spacing).floor() as i32).max(1);
    let ny = (((max[1] - min[1]) / spacing).floor() as i32).max(1);
    let nz = (((max[2] - min[2]) / spacing).floor() as i32).max(1);
    let mut seed = 1337u32;
    let mut next_jitter = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let f = (seed >> 8) as f32 / (1u32 << 24) as f32;
        (f - 0.5) * spacing * 0.12
    };
    'outer: for iy in 0..ny {
        for iz in 0..nz {
            for ix in 0..nx {
                if out.len() >= max_count {
                    break 'outer;
                }
                let p = [
                    min[0] + (ix as f32 + 0.5) * spacing + next_jitter(),
                    min[1] + (iy as f32 + 0.5) * spacing + next_jitter(),
                    min[2] + (iz as f32 + 0.5) * spacing + next_jitter(),
                ];
                out.push(ParticleInit {
                    position: p,
                    velocity: [0.0; 3],
                    inv_mass,
                    collision_group: 0,
                });
            }
        }
    }
    out
}

fn fill_sphere(
    center: [f32; 3],
    radius: f32,
    spacing: f32,
    inv_mass: f32,
    max_count: usize,
) -> Vec<ParticleInit> {
    let mut out = Vec::new();
    let n = (radius / spacing).ceil() as i32;
    let r2 = radius * radius;
    'outer: for iy in -n..=n {
        for iz in -n..=n {
            for ix in -n..=n {
                let dx = ix as f32 * spacing;
                let dy = iy as f32 * spacing;
                let dz = iz as f32 * spacing;
                if dx * dx + dy * dy + dz * dz <= r2 {
                    if out.len() >= max_count {
                        break 'outer;
                    }
                    out.push(ParticleInit {
                        position: [center[0] + dx, center[1] + dy, center[2] + dz],
                        velocity: [0.0; 3],
                        inv_mass,
                        collision_group: 0,
                    });
                }
            }
        }
    }
    out
}

fn quat_from_axis_angle(axis: [f32; 3], angle: f32) -> [f32; 4] {
    let (s, c) = (0.5 * angle).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

fn mat4_from_trs(pos: [f32; 3], rot_y: f32, scale: f32) -> [[f32; 4]; 4] {
    let (s, c) = rot_y.sin_cos();
    [
        [c * scale, 0.0, -s * scale, 0.0],
        [0.0, scale, 0.0, 0.0],
        [s * scale, 0.0, c * scale, 0.0],
        [pos[0], pos[1], pos[2], 1.0],
    ]
}

fn make_base_sim(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    capacity: u32,
    particle_radius: f32,
    container: Option<([f32; 3], [f32; 3], bool)>,
    gravity: f32,
) -> Simulation {
    let particles = ParticleSystem::new(device.clone(), capacity, particle_radius);
    let cell_size = 4.0 * particle_radius;
    let grid = HashGrid::new(&particles, cell_size, [0.0, 0.0, 0.0]);
    let neighbors = grid.create_neighbor_list(&device, ParticleRange::new(0, capacity), cell_size);
    let integrator = IntegratorAndColliders::new(&particles);
    let reaction_accum = Accumulator::new(&device, capacity, 10.0, "sim.reaction");
    let reaction_bg = reaction_accum.create_bind_group(&device, &particles.predicted_positions);
    let impulse = ImpulsePass::new(&particles);
    let particle_bg =
        viewport.create_particle_bind_group(&particles.positions, &particles.velocities);

    let (cmin, cmax, enabled, closed_top) = match container {
        Some((mn, mx, top)) => (mn, mx, 1.0, if top { 1.0 } else { 0.0 }),
        None => ([-5.0, 0.0, -5.0], [5.0, 5.0, 5.0], 0.0, 0.0),
    };

    let step_uniform = StepUniform {
        count: capacity,
        collider_count: 0,
        dt: 1.0 / 120.0,
        particle_radius,
        gravity: [0.0, -gravity, 0.0, 0.0],
        radial_center: [0.0, 0.5, 0.0, 0.0],
        container_min: [cmin[0], cmin[1], cmin[2], enabled],
        container_max: [cmax[0], cmax[1], cmax[2], closed_top],
        container_friction: [0.08, 0.05, 16.0, 0.0],
    };

    let mut sim = Simulation {
        particles,
        grid,
        neighbors,
        integrator,
        reaction_accum,
        reaction_bg,
        impulse,
        fluid: None,
        softbody: None,
        cloth: None,
        gas: None,
        sdf_colliders: Vec::new(),
        colliders: Vec::new(),
        surface_field: None,
        fluid_surface: None,
        gas_volume: None,
        meshes: Vec::new(),
        softbody_meshes: Vec::new(),
        cloth_mesh_idx: None,
        cloth_mesh_bg: None,
        particle_bg,
        step_uniform,
        stage_uniform: StageUniform::default(),
        fluid_appearance: FluidAppearance::default(),
        fluid_color: [0.22, 0.62, 0.90, 1.0],
        softbody_color: [0.95, 0.78, 0.32, 1.0],
        substeps: 2,
        iterations: 3,
        sim_time: 0.0,
        step_count: 0,
        custom_phase: 0.0,
        container_wireframe: None,
    };
    let _ = queue;
    // 影棚地面置于底座垫脚底部下方（对齐 stage.ts floor.y = -0.15，避免与底座顶板 y=0 Z-fighting）
    sim.stage_uniform.floor_y = -0.118;
    sim
}

/// 根据预算和预设构建完整 Simulation。
pub fn build_preset(
    id: PresetId,
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let budget = budget.clamp(1500, 45000);
    match id {
        PresetId::WaveChamber => build_wave_chamber(device, queue, viewport, budget, values),
        PresetId::CrownImpact => build_crown_impact(device, queue, viewport, budget, values),
        PresetId::DamBreak => build_dam_break(device, queue, viewport, budget, values),
        PresetId::LiquidMarble => build_liquid_marble(device, queue, viewport, budget, values),
        PresetId::HoneyBunny => build_honey_bunny(device, queue, viewport, budget, values),
        PresetId::Buoyancy => build_buoyancy(device, queue, viewport, budget, values),
        PresetId::ElasticStudies => build_elastic_studies(device, queue, viewport, budget, values),
        PresetId::BunnyLineup => build_bunny_lineup(device, queue, viewport, budget, values),
        PresetId::BananaBlender => build_banana_blender(device, queue, viewport, budget, values),
        PresetId::SilkInMotion => build_silk_in_motion(device, queue, viewport, budget, values),
        PresetId::VelvetDrape => build_velvet_drape(device, queue, viewport, budget, values),
        PresetId::TarpRunoff => build_tarp_runoff(device, queue, viewport, budget, values),
        PresetId::VortexPlume => build_vortex_plume(device, queue, viewport, budget, values),
    }
}

const WAVE_HALF_X: f32 = 0.80;
const WAVE_HALF_Z: f32 = 0.55;
const WAVE_CEILING: f32 = 0.70;
const WAVE_PIVOT: f32 = 1.05;
const WAVE_LIFT: f32 = WAVE_PIVOT - WAVE_CEILING * 0.5;
const WAVE_WALL_HALF: f32 = 0.0325;
const WAVE_WALLS_X: [f32; 4] = [-0.48, -0.16, 0.16, 0.48];

fn rotate_z_vec(p: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

fn mat4_from_pivot_z(pivot_y: f32, angle: f32, local_pos: [f32; 3]) -> [[f32; 4]; 4] {
    let (s, c) = angle.sin_cos();
    let wp = rotate_z_vec(local_pos, angle);
    [
        [c, s, 0.0, 0.0],
        [-s, c, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [wp[0], wp[1] + pivot_y, wp[2], 1.0],
    ]
}

fn add_box_prop(
    sim: &mut Simulation,
    viewport: &ViewportRenderer,
    queue: &wgpu::Queue,
    center: [f32; 3],
    half: [f32; 3],
    color: [f32; 4],
    roughness: f32,
    metallic: f32,
    transparent: bool,
) -> usize {
    let m = if transparent {
        make_box_mesh(half[0], half[1], half[2])
    } else {
        let min_h = half[0].min(half[1]).min(half[2]);
        let bevel = (min_h * 0.28).clamp(0.002, 0.012);
        make_beveled_box_mesh(half[0], half[1], half[2], bevel)
    };
    let idx = sim.meshes.len();
    let u = MeshUniform {
        model: mat4_from_trs(center, 0.0, 1.0),
        ..default_mesh_uniform(color, roughness, metallic)
    };
    sim.meshes.push(if transparent {
        viewport.create_glass_mesh(queue, &m.to_mesh_vertices(), &m.indices, u)
    } else {
        viewport.create_mesh(queue, &m.to_mesh_vertices(), &m.indices, u, false)
    });
    idx
}

fn add_platform(
    sim: &mut Simulation,
    viewport: &ViewportRenderer,
    queue: &wgpu::Queue,
    width: f32,
    depth: f32,
    top_y: f32,
) {
    // 深石墨底座 + 亮金属内嵌顶板 + 四个垫脚（对齐 stage.ts platform）
    let body_h = 0.068;
    add_box_prop(
        sim,
        viewport,
        queue,
        [0.0, top_y - 0.015 - body_h * 0.5, 0.0],
        [width * 0.5, body_h * 0.5, depth * 0.5],
        [0.025, 0.042, 0.058, 1.0],
        0.34,
        0.52,
        false,
    );
    add_box_prop(
        sim,
        viewport,
        queue,
        [0.0, top_y - 0.008, 0.0],
        [width * 0.5 - 0.03, 0.008, depth * 0.5 - 0.03],
        [0.085, 0.125, 0.155, 1.0],
        0.48,
        0.18,
        false,
    );
    let foot_mesh = make_cylinder_mesh(0.045, 0.050, 0.044, 24);
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            sim.meshes.push(viewport.create_mesh(
                queue,
                &foot_mesh.to_mesh_vertices(),
                &foot_mesh.indices,
                MeshUniform {
                    model: mat4_from_trs(
                        [sx * (width * 0.5 - 0.14), top_y - 0.095, sz * (depth * 0.5 - 0.14)],
                        0.0,
                        1.0,
                    ),
                    ..default_mesh_uniform([0.008, 0.012, 0.018, 1.0], 0.80, 0.04)
                },
                false,
            ));
        }
    }
}

fn mat4_rot_x(pos: [f32; 3], angle_x: f32) -> [[f32; 4]; 4] {
    let (s, c) = angle_x.sin_cos();
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, c, s, 0.0],
        [0.0, -s, c, 0.0],
        [pos[0], pos[1], pos[2], 1.0],
    ]
}

fn add_basin(
    sim: &mut Simulation,
    viewport: &ViewportRenderer,
    queue: &wgpu::Queue,
    width: f32,
    depth: f32,
    glass_h: f32,
    glass_alpha: f32,
) {
    add_platform(sim, viewport, queue, width + 0.14, depth + 0.14, 0.0);
    // 圆角一体式金属水槽边框（无拼缝）
    let rim_h = 0.024;
    let rim_t = 0.036;
    let rim_col = [0.022, 0.036, 0.048, 1.0];
    let rim_mesh = make_rounded_rect_shell_mesh(
        width * 0.5 + rim_t,
        depth * 0.5 + rim_t,
        rim_t,
        rim_h,
        0.055,
        8,
    );
    sim.meshes.push(viewport.create_mesh(
        queue,
        &rim_mesh.to_mesh_vertices(),
        &rim_mesh.indices,
        MeshUniform {
            model: mat4_from_trs([0.0, rim_h * 0.5, 0.0], 0.0, 1.0),
            ..default_mesh_uniform(rim_col, 0.28, 0.72)
        },
        false,
    ));
    if glass_h > 0.0 {
        let gcol = [0.58, 0.78, 0.86, glass_alpha];
        let gt = 0.008;
        let cy = rim_h + glass_h * 0.5;
        // 4 面透明玻璃壁
        for sz in [-1.0f32, 1.0] {
            add_box_prop(
                sim,
                viewport,
                queue,
                [0.0, cy, sz * (depth * 0.5 + gt)],
                [width * 0.5 + gt, glass_h * 0.5, gt],
                gcol,
                0.06,
                0.0,
                true,
            );
        }
        for sx in [-1.0f32, 1.0] {
            add_box_prop(
                sim,
                viewport,
                queue,
                [sx * (width * 0.5 + gt), cy, 0.0],
                [gt, glass_h * 0.5, depth * 0.5],
                gcol,
                0.06,
                0.0,
                true,
            );
        }
        // 顶部一体式细金属玻璃包边（不投射硬黑细线阴影）
        let top_y = rim_h + glass_h;
        let cap_mesh = make_rounded_rect_shell_mesh(
            width * 0.5 + gt * 2.0,
            depth * 0.5 + gt * 2.0,
            0.016,
            0.010,
            0.036,
            6,
        );
        let mut cap = viewport.create_mesh(
            queue,
            &cap_mesh.to_mesh_vertices(),
            &cap_mesh.indices,
            MeshUniform {
                model: mat4_from_trs([0.0, top_y, 0.0], 0.0, 1.0),
                ..default_mesh_uniform([0.14, 0.22, 0.28, 1.0], 0.22, 0.58)
            },
            false,
        );
        cap.cast_shadow = false;
        sim.meshes.push(cap);
    }
}

fn add_pivot_stand(
    sim: &mut Simulation,
    viewport: &ViewportRenderer,
    queue: &wgpu::Queue,
    depth: f32,
    pivot_y: f32,
) {
    add_platform(sim, viewport, queue, 0.62, depth + 0.42, 0.0);
    let hub_mesh = make_cylinder_mesh(0.045, 0.045, 0.056, 32);
    for side in [-1.0f32, 1.0] {
        let z = side * (depth * 0.5 + 0.11);
        add_box_prop(
            sim,
            viewport,
            queue,
            [0.0, (pivot_y + 0.05) * 0.5, z],
            [0.045, (pivot_y + 0.05) * 0.5, 0.026],
            [0.022, 0.036, 0.052, 1.0],
            0.34,
            0.55,
            false,
        );
        // 车削圆柱转轴枢纽（轴线沿 Z）
        sim.meshes.push(viewport.create_mesh(
            queue,
            &hub_mesh.to_mesh_vertices(),
            &hub_mesh.indices,
            MeshUniform {
                model: mat4_rot_x([0.0, pivot_y, side * (depth * 0.5 + 0.055)], std::f32::consts::FRAC_PI_2),
                ..default_mesh_uniform([0.38, 0.44, 0.50, 1.0], 0.22, 0.86)
            },
            false,
        ));
    }
}

fn add_cloth_arch(sim: &mut Simulation, viewport: &ViewportRenderer, queue: &wgpu::Queue) {
    add_platform(sim, viewport, queue, 1.82, 0.78, 0.0);
    let post_col = [0.022, 0.036, 0.052, 1.0];
    let arch = make_curved_arch_mesh(0.78, 1.68, 0.056, 0.048, 0.13);
    sim.meshes.push(viewport.create_mesh(
        queue,
        &arch.to_mesh_vertices(),
        &arch.indices,
        MeshUniform {
            model: mat4_from_trs([0.0, 0.0, 0.0], 0.0, 1.0),
            ..default_mesh_uniform(post_col, 0.28, 0.68)
        },
        false,
    ));
    // 正面底座平头金属锚固铆钉（对齐 stage.ts clothStand）
    let rivet = make_cylinder_mesh(0.010, 0.010, 0.008, 24);
    for sx in [-0.752f32, 0.752] {
        sim.meshes.push(viewport.create_mesh(
            queue,
            &rivet.to_mesh_vertices(),
            &rivet.indices,
            MeshUniform {
                model: mat4_rot_x([sx, 0.055, 0.027], std::f32::consts::FRAC_PI_2),
                ..default_mesh_uniform([0.52, 0.58, 0.64, 1.0], 0.20, 0.90)
            },
            false,
        ));
    }
}

fn add_tarp_posts(
    sim: &mut Simulation,
    viewport: &ViewportRenderer,
    queue: &wgpu::Queue,
    slope: f32,
) {
    add_basin(sim, viewport, queue, 1.80, 1.80, 0.18, 0.05);
    let post_col = [0.10, 0.15, 0.19, 1.0];
    let corners = [
        (-0.55f32, -0.55f32, 0.45 + slope),
        (0.55, -0.55, 0.45 + slope),
        (-0.55, 0.55, 0.45),
        (0.55, 0.55, 0.45),
    ];
    for (x, z, h) in corners {
        let cyl = make_cylinder_mesh(0.016, 0.018, h, 24);
        sim.meshes.push(viewport.create_mesh(
            queue,
            &cyl.to_mesh_vertices(),
            &cyl.indices,
            MeshUniform {
                model: mat4_from_trs([x, h * 0.5, z], 0.0, 1.0),
                ..default_mesh_uniform(post_col, 0.26, 0.78)
            },
            false,
        ));
    }
}

fn add_metal_nozzle(sim: &mut Simulation, viewport: &ViewportRenderer, queue: &wgpu::Queue, pos: [f32; 3]) {
    let pipe = make_cylinder_mesh(0.036, 0.036, 0.24, 32);
    sim.meshes.push(viewport.create_mesh(
        queue,
        &pipe.to_mesh_vertices(),
        &pipe.indices,
        MeshUniform {
            model: mat4_from_trs([pos[0], pos[1] + 0.12, pos[2]], 0.0, 1.0),
            ..default_mesh_uniform([0.36, 0.42, 0.48, 1.0], 0.20, 0.88)
        },
        false,
    ));
    let flange = make_cylinder_mesh(0.054, 0.048, 0.026, 32);
    sim.meshes.push(viewport.create_mesh(
        queue,
        &flange.to_mesh_vertices(),
        &flange.indices,
        MeshUniform {
            model: mat4_from_trs([pos[0], pos[1], pos[2]], 0.0, 1.0),
            ..default_mesh_uniform([0.52, 0.58, 0.64, 1.0], 0.16, 0.92)
        },
        false,
    ));
}

fn wave_local_boxes() -> Vec<([f32; 3], [f32; 3])> {
    let t = 0.10f32;
    let h = WAVE_CEILING * 0.5;
    let mut boxes = vec![
        // 0: floor, 1: ceiling, 2: -X, 3: +X, 4: -Z, 5: +Z
        ([0.0, -h - t, 0.0], [WAVE_HALF_X + t, t, WAVE_HALF_Z + t]),
        ([0.0, h + t, 0.0], [WAVE_HALF_X + t, t, WAVE_HALF_Z + t]),
        ([-WAVE_HALF_X - t, 0.0, 0.0], [t, h + t, WAVE_HALF_Z + t]),
        ([WAVE_HALF_X + t, 0.0, 0.0], [t, h + t, WAVE_HALF_Z + t]),
        ([0.0, 0.0, -WAVE_HALF_Z - t], [WAVE_HALF_X + t, h + t, t]),
        ([0.0, 0.0, WAVE_HALF_Z + t], [WAVE_HALF_X + t, h + t, t]),
    ];
    // 6..10: 4 条交错隔板（底升、顶垂交替）
    for (i, &wx) in WAVE_WALLS_X.iter().enumerate() {
        let from_floor = i % 2 == 0;
        let bh = WAVE_CEILING * 0.25;
        let by = if from_floor { -h + bh } else { h - bh };
        boxes.push(([wx, by, 0.0], [WAVE_WALL_HALF, bh, WAVE_HALF_Z]));
    }
    boxes
}

/// 每帧推进预设动画（旋转容器、摆动碰撞球、搅拌桨、挤压板、蜂蜜喷嘴、烟雾发射）。
pub fn update_preset_frame(
    id: PresetId,
    sim: &mut Simulation,
    queue: &wgpu::Queue,
    dt: f32,
    values: &ControlValues,
) {
    let t = sim.sim_time;
    match id {
        PresetId::WaveChamber => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 9.81), 0.0, 0.0];
            let speed = val(values, "speed", 0.4);
            let angle = (sim.custom_phase + dt * speed).rem_euclid(std::f32::consts::TAU);
            let omega = speed;
            sim.custom_phase = angle;
            let q = quat_from_axis_angle([0.0, 0.0, 1.0], angle);
            let local = wave_local_boxes();
            for (i, &(lp, _)) in local.iter().enumerate() {
                if let Some(c) = sim.colliders.get_mut(i) {
                    let wp = rotate_z_vec(lp, angle);
                    c.p0 = [wp[0], wp[1] + WAVE_PIVOT, wp[2], 0.0];
                    c.quat = q;
                    c.ang_vel = [0.0, 0.0, omega, 0.0];
                }
            }
            // 前 4 个网格是交错隔板（index 0..4），随后 6 个是旋转玻璃壁（index 4..10）
            let baffle_col = [0.28, 0.38, 0.42, 1.0];
            let glass_col = [0.58, 0.78, 0.86, 0.045];
            for (bi, &wx) in WAVE_WALLS_X.iter().enumerate() {
                if let Some(mesh) = sim.meshes.get(bi) {
                    let from_floor = bi % 2 == 0;
                    let bh = WAVE_CEILING * 0.25;
                    let by = if from_floor { -WAVE_CEILING * 0.5 + bh } else { WAVE_CEILING * 0.5 - bh };
                    let u = MeshUniform {
                        model: mat4_from_pivot_z(WAVE_PIVOT, angle, [wx, by, 0.0]),
                        ..default_mesh_uniform(baffle_col, 0.42, 0.16)
                    };
                    queue.write_buffer(&mesh.uniform_buf, 0, bytemuck::bytes_of(&u));
                }
            }
            let h = WAVE_CEILING * 0.5;
            let glass_locals = [
                [0.0, -h, 0.0],
                [0.0, h, 0.0],
                [-WAVE_HALF_X, 0.0, 0.0],
                [WAVE_HALF_X, 0.0, 0.0],
                [0.0, 0.0, -WAVE_HALF_Z],
                [0.0, 0.0, WAVE_HALF_Z],
            ];
            for (gi, &gp) in glass_locals.iter().enumerate() {
                if let Some(mesh) = sim.meshes.get(4 + gi) {
                    let u = MeshUniform {
                        model: mat4_from_pivot_z(WAVE_PIVOT, angle, gp),
                        ..default_mesh_uniform(glass_col, 0.05, 0.0)
                    };
                    queue.write_buffer(&mesh.uniform_buf, 0, bytemuck::bytes_of(&u));
                }
            }
            if let Some(f) = &mut sim.fluid {
                f.config.xsph_viscosity = val(values, "viscosity", 0.06);
                f.config.surface_tension = val(values, "tension", 0.12);
            }
        }
        PresetId::CrownImpact | PresetId::DamBreak => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 9.81), 0.0, 0.0];
            if let Some(f) = &mut sim.fluid {
                f.config.xsph_viscosity = val(values, "viscosity", 0.035);
                f.config.surface_tension = val(values, "tension", 0.12);
            }
        }
        PresetId::LiquidMarble => {
            sim.step_uniform.gravity = [0.0, 0.0, 0.0, val(values, "gravity", 2.5)];
            if let Some(f) = &mut sim.fluid {
                f.config.xsph_viscosity = val(values, "viscosity", 0.08);
                f.config.surface_tension = val(values, "tension", 0.12);
            }
        }
        PresetId::HoneyBunny => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 9.8), 0.0, 0.0];
            if let Some(f) = &mut sim.fluid {
                f.config.implicit_viscosity = val(values, "viscosity", 20.0);
                f.config.surface_tension = val(values, "tension", 0.015);
            }
            let fric = val(values, "friction", 1.2);
            for sdf in &mut sim.sdf_colliders {
                sdf.mu_s = fric;
                sdf.mu_k = fric * 0.85;
            }
        }
        PresetId::Buoyancy => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 5.0), 0.0, 0.0];
            if let Some(f) = &mut sim.fluid {
                f.config.xsph_viscosity = val(values, "viscosity", 0.025);
                f.config.surface_tension = val(values, "tension", 0.055);
            }
        }
        PresetId::ElasticStudies => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 6.0), 0.0, 0.0];
            let comp = val(values, "compression", 0.8);
            let cycle = 0.5 - 0.5 * (t * 0.95).cos();
            let offset_x = 0.98 - comp * 0.60 * cycle;
            if sim.colliders.len() >= 2 {
                sim.colliders[0].p0[0] = -offset_x;
                sim.colliders[1].p0[0] = offset_x;
                if sim.meshes.len() >= 2 {
                    let u0 = MeshUniform {
                        model: mat4_from_trs([-offset_x, 0.45, 0.0], 0.0, 1.0),
                        ..default_mesh_uniform([0.045, 0.068, 0.095, 1.0], 0.28, 0.68)
                    };
                    let u1 = MeshUniform {
                        model: mat4_from_trs([offset_x, 0.45, 0.0], 0.0, 1.0),
                        ..default_mesh_uniform([0.045, 0.068, 0.095, 1.0], 0.28, 0.68)
                    };
                    queue.write_buffer(&sim.meshes[0].uniform_buf, 0, bytemuck::bytes_of(&u0));
                    queue.write_buffer(&sim.meshes[1].uniform_buf, 0, bytemuck::bytes_of(&u1));
                }
            }
        }
        PresetId::BunnyLineup => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 9.8), 0.0, 0.0];
        }
        PresetId::BananaBlender => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 9.8), 0.0, 0.0];
            if let Some(f) = &mut sim.fluid {
                f.config.xsph_viscosity = val(values, "viscosity", 0.06);
            }
            let rpm = val(values, "rpm", 60.0);
            let omega = rpm * 2.0 * PI / 60.0;
            let angle = t * omega;
            if let Some(paddle) = sim.colliders.first_mut() {
                paddle.quat = quat_from_axis_angle([0.0, 1.0, 0.0], angle);
                paddle.ang_vel = [0.0, omega, 0.0, 0.0];
            }
            if let Some(mesh) = sim.meshes.first() {
                let u = MeshUniform {
                    model: mat4_from_trs([0.0, 0.55, 0.0], angle, 1.0),
                    ..default_mesh_uniform([0.48, 0.54, 0.60, 1.0], 0.24, 0.85)
                };
                queue.write_buffer(&mesh.uniform_buf, 0, bytemuck::bytes_of(&u));
            }
        }
        PresetId::SilkInMotion => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 6.0), 0.0, 0.0];
            let speed = val(values, "speed", 0.8);
            let phase = t * speed * 1.25;
            let z = phase.cos() * 0.72;
            let vz = -phase.sin() * 0.72 * speed * 1.25;
            if let Some(sphere) = sim.colliders.first_mut() {
                sphere.p0[2] = z;
                sphere.vel_and_fric[2] = vz;
            }
            if let Some(mesh) = sim.meshes.first() {
                let u = MeshUniform {
                    model: mat4_from_trs([0.0, 0.72, z], 0.0, 1.0),
                    ..default_mesh_uniform([0.82, 0.85, 0.90, 1.0], 0.035, 1.0)
                };
                queue.write_buffer(&mesh.uniform_buf, 0, bytemuck::bytes_of(&u));
            }
            if let Some(cloth) = &mut sim.cloth {
                let w = val(values, "wind", 0.3);
                let gust = 1.0 + 0.35 * ((t * 1.3).sin() * 0.6 + (t * 2.7).sin() * 0.4);
                cloth.config.wind = [(t * 0.8).sin() * w * 0.55, 0.14, w * 1.15 * gust];
                let bend = val(values, "bend", 0.75);
                cloth.config.bend_compliance = 2e-5 * 10.0f32.powf(bend * 3.0);
            }
        }
        PresetId::VelvetDrape => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 6.0), 0.0, 0.0];
            let fric = val(values, "friction", 1.0);
            for sdf in &mut sim.sdf_colliders {
                sdf.mu_s = fric;
                sdf.mu_k = fric * 0.85;
            }
            if let Some(cloth) = &mut sim.cloth {
                let bend = val(values, "bend", 0.8);
                cloth.config.bend_compliance = 1e-6 * 10.0f32.powf(bend * 3.0);
                cloth.config.damping = val(values, "damping", 0.2);
            }
        }
        PresetId::TarpRunoff => {
            sim.step_uniform.gravity = [0.0, -val(values, "gravity", 9.81), 0.0, 0.0];
            if let Some(f) = &mut sim.fluid {
                f.config.surface_tension = val(values, "tension", 0.03);
            }
        }
        PresetId::VortexPlume => {
            let heat = val(values, "heat", 3.0);
            let swirl = val(values, "swirl", 0.35);
            let rate = val(values, "emission", 4500.0);
            let dens = val(values, "density", 0.7);
            if let Some(gas) = &mut sim.gas {
                gas.config.buoyancy = heat;
                gas.config.swirl = swirl;
                let emit_n = ((rate * dt).round() as usize).clamp(4, 180);
                let mut seed = (sim.step_count as u32).wrapping_mul(747796405).wrapping_add(2891336453);
                for _ in 0..emit_n {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let r = ((seed >> 8) as f32 / (1u32 << 24) as f32).sqrt() * 0.14;
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let th = ((seed >> 8) as f32 / (1u32 << 24) as f32) * 2.0 * PI;
                    gas.emit([r * th.cos(), 0.07, r * th.sin()]);
                }
            }
            if let Some(gv) = &mut sim.gas_volume {
                gv.density = dens;
            }
        }
    }
}

// ============================================================================
// 13 个具体预设构造器
// ============================================================================

fn build_wave_chamber(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let sweep = (WAVE_HALF_X * WAVE_HALF_X + (WAVE_CEILING * 0.5) * (WAVE_CEILING * 0.5)).sqrt() + 0.05;
    let min = [-sweep, WAVE_PIVOT - sweep, -WAVE_HALF_Z - 0.05];
    let max = [sweep, WAVE_PIVOT + sweep, WAVE_HALF_Z + 0.05];
    let vol = (WAVE_HALF_X * 2.0) * 0.25 * (WAVE_HALF_Z * 2.0);
    let spacing = (vol / budget as f32).cbrt().clamp(0.022, 0.055);
    let r = spacing * 0.5;
    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        budget,
        r,
        None,
        val(values, "gravity", 9.81),
    );
    sim.substeps = 3;
    sim.iterations = 2;
    sim.fluid_color = [0.06, 0.24, 0.85, 1.0];

    let mass = 1000.0 * spacing.powi(3);
    // 顶部液层（排除 4 条隔板内部），启动后随旋转箱体翻越与穿底
    let mut init = Vec::with_capacity(budget as usize);
    let raw = fill_box(
        [-WAVE_HALF_X + r, WAVE_LIFT + WAVE_CEILING - 0.30, -WAVE_HALF_Z + r],
        [WAVE_HALF_X - r, WAVE_LIFT + WAVE_CEILING - r, WAVE_HALF_Z - r],
        spacing,
        1.0 / mass,
        budget as usize,
    );
    for p in raw {
        let ly = p.position[1] - WAVE_LIFT;
        let in_baffle = WAVE_WALLS_X.iter().enumerate().any(|(i, &wx)| {
            let from_floor = i % 2 == 0;
            let bot = if from_floor { 0.0 } else { WAVE_CEILING * 0.5 };
            let top = if from_floor { WAVE_CEILING * 0.5 } else { WAVE_CEILING };
            (p.position[0] - wx).abs() < WAVE_WALL_HALF + r
                && ly > bot - r
                && ly < top + r
        });
        if !in_baffle {
            init.push(p);
        }
    }
    let n = init.len() as u32;
    sim.particles.upload_particles(queue, &init, 0);

    // 10 个随箱体刚体旋转的碰撞盒（6 面外墙 + 4 条交错隔板）
    let local_boxes = wave_local_boxes();
    for (lp, half) in local_boxes {
        sim.colliders.push(PrimitiveCollider::obb(
            [lp[0], lp[1] + WAVE_PIVOT, lp[2]],
            half,
            [0.0, 0.0, 0.0, 1.0],
            0.06,
        ));
    }

    // 索引 0..4：4 条交错隔板（随旋转更新）
    let baffle_col = [0.28, 0.38, 0.42, 1.0];
    for (bi, &wx) in WAVE_WALLS_X.iter().enumerate() {
        let from_floor = bi % 2 == 0;
        let bh = WAVE_CEILING * 0.25;
        let by = if from_floor { -WAVE_CEILING * 0.5 + bh } else { WAVE_CEILING * 0.5 - bh };
        add_box_prop(
            &mut sim,
            viewport,
            queue,
            [wx, by + WAVE_PIVOT, 0.0],
            [WAVE_WALL_HALF, bh, WAVE_HALF_Z],
            baffle_col,
            0.42,
            0.16,
            false,
        );
    }

    // 索引 4..10：6 面透明旋转玻璃壁（随旋转更新）
    let glass_col = [0.58, 0.78, 0.86, 0.045];
    let gt = 0.008;
    let h = WAVE_CEILING * 0.5;
    let glass_defs = [
        ([0.0, -h, 0.0], [WAVE_HALF_X, gt, WAVE_HALF_Z]),
        ([0.0, h, 0.0], [WAVE_HALF_X, gt, WAVE_HALF_Z]),
        ([-WAVE_HALF_X, 0.0, 0.0], [gt, h, WAVE_HALF_Z]),
        ([WAVE_HALF_X, 0.0, 0.0], [gt, h, WAVE_HALF_Z]),
        ([0.0, 0.0, -WAVE_HALF_Z], [WAVE_HALF_X, h, gt]),
        ([0.0, 0.0, WAVE_HALF_Z], [WAVE_HALF_X, h, gt]),
    ];
    for (gp, gh) in glass_defs {
        add_box_prop(
            &mut sim,
            viewport,
            queue,
            [gp[0], gp[1] + WAVE_PIVOT, gp[2]],
            gh,
            glass_col,
            0.05,
            0.0,
            true,
        );
    }

    // 静态双立柱转轴底座（对齐 pivotStand）
    add_pivot_stand(&mut sim, viewport, queue, WAVE_HALF_Z * 2.0 + 0.10, WAVE_PIVOT);

    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, n),
        ParticleRange::default(),
        FluidConfig {
            xsph_viscosity: val(values, "viscosity", 0.06),
            surface_tension: val(values, "tension", 0.12),
            vorticity: 0.025,
            ..Default::default()
        },
    ));
    sim.attach_surface_renderer_with_budget(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.071, 0.247, 0.561],
            attenuation: 0.18,
            scatter_tint: [0.10, 0.44, 0.96],
            scatter_strength: 0.16,
            ior: 1.333,
            roughness: 0.10,
            metallic: 0.0,
            refract_strength: 0.14,
            fresnel_boost: 1.0,
        },
        1.6,
    );
    sim
}

fn build_crown_impact(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-0.80, 0.0, -0.55];
    let max = [0.80, 1.45, 0.55];
    let spacing = (0.48 / budget as f32).cbrt().clamp(0.022, 0.052);
    let r = spacing * 0.5;
    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        budget,
        r,
        Some((min, max, false)),
        val(values, "gravity", 7.0),
    );
    sim.substeps = 3;
    sim.iterations = 2;
    let mass = 1000.0 * spacing.powi(3);
    let pool_cap = (budget as usize * 3) / 4;
    let mut init = fill_box([-0.76, 0.02, -0.51], [0.76, 0.22, 0.51], spacing, 1.0 / mass, pool_cap);
    let drop_h = val(values, "height", 1.1);
    let mut drop = fill_sphere([0.0, drop_h, 0.0], 0.22, spacing, 1.0 / mass, budget as usize - init.len());
    for p in &mut drop {
        p.velocity = [0.0, -1.0, 0.0];
    }
    init.extend(drop);
    let n = init.len() as u32;
    sim.particles.upload_particles(queue, &init, 0);

    add_basin(&mut sim, viewport, queue, 1.60, 1.10, 0.0, 0.0);

    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, n),
        ParticleRange::default(),
        FluidConfig {
            xsph_viscosity: val(values, "viscosity", 0.035),
            surface_tension: val(values, "tension", 0.16),
            vorticity: 0.025,
            ..Default::default()
        },
    ));
    sim.attach_surface_renderer(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.16, 0.62, 0.94],
            attenuation: 0.42,
            scatter_tint: [0.24, 0.72, 0.98],
            scatter_strength: 0.26,
            ior: 1.333,
            roughness: 0.07,
            metallic: 0.0,
            refract_strength: 0.14,
            fresnel_boost: 1.12,
        },
    );
    sim
}

fn vox_mean_center(pts: &[[f32; 3]]) -> [f32; 3] {
    if pts.is_empty() {
        return [0.0; 3];
    }
    let mut s = [0.0f32; 3];
    for p in pts {
        s[0] += p[0];
        s[1] += p[1];
        s[2] += p[2];
    }
    let inv = 1.0 / pts.len() as f32;
    [s[0] * inv, s[1] * inv, s[2] * inv]
}

#[allow(clippy::too_many_arguments)]
fn push_softbody_mesh(
    sim: &mut Simulation,
    viewport: &ViewportRenderer,
    queue: &wgpu::Queue,
    mesh: &crate::sim::sdf::TriMesh,
    uvs: &[[f32; 2]],
    vox_positions: &[[f32; 3]],
    body_index: u32,
    vox_com: [f32; 3],
    color: [f32; 4],
    roughness: f32,
    metallic: f32,
    clearcoat: f32,
    scale: f32,
    albedo_view: Option<&wgpu::TextureView>,
    normal_view: Option<&wgpu::TextureView>,
    mr_view: Option<&wgpu::TextureView>,
) {
    let Some(sb) = sim.softbody.as_ref() else {
        return;
    };
    let Some(body_def) = sb.bodies.get(body_index as usize) else {
        return;
    };
    let body_start = body_def.range.start;
    let min_dist = (sim.particles.particle_radius * 0.12).max(1e-4);
    let verts: Vec<SoftbodyVertex> = mesh
        .positions
        .iter()
        .zip(mesh.normals.iter())
        .enumerate()
        .map(|(i, (&pos, &normal))| {
            let px = pos[0] * scale;
            let py = pos[1] * scale;
            let pz = pos[2] * scale;
            let mut best_d2 = [f32::INFINITY; 4];
            let mut best_idx = [body_start; 4];
            for (vi, vp) in vox_positions.iter().enumerate() {
                let dx = vp[0] - px;
                let dy = vp[1] - py;
                let dz = vp[2] - pz;
                let d2 = dx * dx + dy * dy + dz * dz;
                let mut worst = 0usize;
                for k in 1..4 {
                    if best_d2[k] > best_d2[worst] {
                        worst = k;
                    }
                }
                if d2 < best_d2[worst] {
                    best_d2[worst] = d2;
                    best_idx[worst] = body_start + vi as u32;
                }
            }
            let mut w = [0.0f32; 4];
            let mut w_sum = 0.0f32;
            for k in 0..4 {
                if best_d2[k].is_finite() {
                    let wt = 1.0 / best_d2[k].sqrt().max(min_dist);
                    w[k] = wt;
                    w_sum += wt;
                }
            }
            if w_sum > 1e-6 {
                for wt in &mut w {
                    *wt /= w_sum;
                }
            } else {
                w[0] = 1.0;
            }
            SoftbodyVertex {
                pos,
                normal,
                uv: uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                influences: best_idx,
                weights: w,
            }
        })
        .collect();
    let has_maps = (if normal_view.is_some() { 1u32 } else { 0u32 })
        | (if mr_view.is_some() { 2u32 } else { 0u32 });
    let u = SoftbodyDrawUniform {
        base_color: color,
        material: [roughness, metallic, scale, clearcoat],
        local_offset: [-vox_com[0], -vox_com[1], -vox_com[2], 0.0],
        body_index,
        has_maps,
        _pad1: 0,
        _pad2: 0,
    };
    sim.softbody_meshes.push(viewport.create_softbody_mesh(
        queue,
        &verts,
        &mesh.indices,
        &sb.body_centers,
        &sb.body_rotations,
        &sim.particles.positions,
        &sb.rest_offsets,
        u,
        albedo_view,
        normal_view,
        mr_view,
    ));
}

fn build_dam_break(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-1.05, 0.0, -0.58];
    let max = [1.05, 1.25, 0.58];
    let h_col = val(values, "height", 0.8);
    let vol = 0.65 * h_col * 1.08;
    let spacing = (vol / budget as f32).cbrt().clamp(0.022, 0.06);
    let r = spacing * 0.5;
    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        budget,
        r,
        Some((min, max, false)),
        val(values, "gravity", 9.81),
    );
    sim.substeps = 3;
    sim.iterations = 2;
    let mass = 1000.0 * spacing.powi(3);
    let init = fill_box([-1.00, 0.06, -0.54], [-0.35, 0.06 + h_col, 0.54], spacing, 1.0 / mass, budget as usize);
    let n = init.len() as u32;
    sim.particles.upload_particles(queue, &init, 0);

    // 真实 Stanford Bunny + 预烘焙 48³ SDF 障碍物（缩放 1.62 → 0.68 m 高，mesh 与 SDF 同为 yaw=0 朝向 -X 迎浪）
    let (bunny, sdf) = load_stanford_bunny_pair();
    let bunny_scale = 0.68 / 0.42;
    let bunny_pos = [0.16, 0.0, 0.0];
    sim.sdf_colliders
        .push(SdfCollider::new(&sim.particles, queue, sdf, bunny_pos, bunny_scale, 0.0, 0.2, 0.15));
    sim.meshes.push(viewport.create_mesh(
        queue,
        &bunny.to_mesh_vertices(),
        &bunny.indices,
        MeshUniform {
            model: mat4_from_trs(bunny_pos, 0.0, bunny_scale),
            ..default_mesh_uniform([0.82, 0.80, 0.76, 1.0], 0.48, 0.02)
        },
        false,
    ));

    add_basin(&mut sim, viewport, queue, 2.10, 1.16, 1.10, 0.055);

    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, n),
        ParticleRange::default(),
        FluidConfig {
            xsph_viscosity: val(values, "viscosity", 0.01),
            surface_tension: val(values, "tension", 0.08),
            vorticity: 0.025,
            ..Default::default()
        },
    ));
    sim.attach_surface_renderer(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.03, 0.44, 0.16],
            attenuation: 0.24,
            scatter_tint: [0.06, 0.62, 0.24],
            scatter_strength: 0.14,
            ior: 1.333,
            roughness: 0.055,
            metallic: 0.0,
            refract_strength: 0.15,
            fresnel_boost: 1.25,
        },
    );
    sim
}

fn build_liquid_marble(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    // 开放空间：无隐形立方体侧壁与顶盖，仅保留 y=0 地面平面碰撞，水滴炸裂四溅不会贴在立方体壁上
    let sf_min = [-1.05, -0.02, -1.05];
    let sf_max = [1.05, 1.55, 1.05];
    let sphere_r: f32 = 0.30;
    let center_y: f32 = 0.51;
    let vol = (4.0 / 3.0) * PI * sphere_r.powi(3);
    let spacing = (vol / budget as f32).cbrt().clamp(0.016, 0.045);
    let r = spacing * 0.5;
    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        budget,
        r,
        None,
        0.0,
    );
    sim.substeps = 3;
    sim.iterations = 2;
    sim.step_uniform.gravity = [0.0, 0.0, 0.0, val(values, "gravity", 2.5)];
    sim.step_uniform.radial_center = [0.0, center_y, 0.0, 0.0];
    sim.container_wireframe = None;
    // 仅地面 y=0 防止极端下坠液滴穿透底座，四周与上方完全开放
    sim.colliders.push(PrimitiveCollider::plane([0.0, 1.0, 0.0], 0.0, 0.06));

    const MARBLE_SPIN: f32 = 0.5;
    let mass = 1000.0 * spacing.powi(3);
    let mut init = fill_sphere([0.0, center_y, 0.0], sphere_r, spacing, 1.0 / mass, budget as usize);
    for p in &mut init {
        p.velocity = [-p.position[2] * MARBLE_SPIN, 0.0, p.position[0] * MARBLE_SPIN];
    }
    let n = init.len() as u32;
    sim.particles.upload_particles(queue, &init, 0);

    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, n),
        ParticleRange::default(),
        FluidConfig {
            xsph_viscosity: val(values, "viscosity", 0.08),
            surface_tension: val(values, "tension", 0.12),
            vorticity: 0.0,
            ..Default::default()
        },
    ));
    // 圆形车削金属底座（对齐 stage.ts pedestal(0.62)）
    let ped = make_lathe_pedestal_mesh(0.62, 64);
    sim.meshes.push(viewport.create_mesh(
        queue,
        &ped.to_mesh_vertices(),
        &ped.indices,
        default_mesh_uniform([0.065, 0.105, 0.132, 1.0], 0.32, 0.50),
        false,
    ));
    sim.attach_surface_renderer_with_budget(
        &device,
        sf_min,
        sf_max,
        FluidAppearance {
            // 对齐 liquids.ts:202-208: color 0x7fc4d8, attenuationDistance 0.8, scattering 0.03, envIntensity 1.2, roughness 0.07
            tint: [0.498, 0.769, 0.847],
            attenuation: 0.80,
            scatter_tint: [0.55, 0.82, 0.92],
            scatter_strength: 0.10,
            ior: 1.333,
            roughness: 0.07,
            metallic: 0.0,
            refract_strength: 0.14,
            fresnel_boost: 1.30,
        },
        1.4,
    );
    sim
}

fn build_honey_bunny(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-0.55, 0.0, -0.55];
    let max = [0.55, 1.15, 0.55];
    let spacing = (0.16 / budget as f32).cbrt().clamp(0.015, 0.042);
    let r = spacing * 0.5;
    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        budget,
        r,
        Some((min, max, false)),
        val(values, "gravity", 9.8),
    );
    sim.fluid_color = [0.92, 0.66, 0.18, 1.0];

    let mass = 1350.0 * spacing.powi(3);
    // 顶部紧凑螺旋蜂蜜柱（无天花板压缩，避免铺平悬浮墙）
    let mut init = Vec::with_capacity(budget as usize);
    let mut k = 0usize;
    let stream_r = 0.075f32;
    let total_layers = 120usize;
    let per_layer = (budget as usize / total_layers).clamp(12, 48);
    'outer: for iy in 0..total_layers {
        let frac = iy as f32 / total_layers as f32;
        let y = 0.56 + frac * 0.62;
        let ang = frac * 6.0 * PI;
        let cx = ang.cos() * stream_r;
        let cz = ang.sin() * stream_r;
        let side = (per_layer as f32).sqrt().ceil() as i32;
        for iz in 0..side {
            for ix in 0..side {
                if k >= budget as usize {
                    break 'outer;
                }
                let jx = (ix as f32 - (side - 1) as f32 * 0.5) * spacing * 0.85;
                let jz = (iz as f32 - (side - 1) as f32 * 0.5) * spacing * 0.85;
                init.push(ParticleInit {
                    position: [cx + jx, y, cz + jz],
                    velocity: [0.0, -0.45, 0.0],
                    inv_mass: 1.0 / mass,
                    collision_group: 0,
                });
                k += 1;
            }
        }
    }
    let n = init.len() as u32;
    sim.particles.upload_particles(queue, &init, 0);

    // 真实 Stanford Bunny + 预烘焙 48³ SDF（缩放 1.31 → 0.55 m 高）
    let (bunny, sdf) = load_stanford_bunny_pair();
    let bunny_scale = 0.55 / 0.42;
    let fric = val(values, "friction", 1.2);
    sim.sdf_colliders.push(SdfCollider::new(
        &sim.particles,
        queue,
        sdf,
        [0.0, 0.0, 0.0],
        bunny_scale,
        0.0,
        fric,
        fric * 0.85,
    ));
    sim.meshes.push(viewport.create_mesh(
        queue,
        &bunny.to_mesh_vertices(),
        &bunny.indices,
        MeshUniform {
            model: mat4_from_trs([0.0, 0.0, 0.0], 0.0, bunny_scale),
            ..default_mesh_uniform([0.82, 0.80, 0.76, 1.0], 0.46, 0.02)
        },
        false,
    ));
    add_platform(&mut sim, viewport, queue, 1.24, 1.24, 0.0);
    // 顶部车削圆柱蜂蜜喷嘴
    add_metal_nozzle(&mut sim, viewport, queue, [0.0, 0.94, 0.0]);

    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, n),
        ParticleRange::default(),
        FluidConfig {
            rest_density: 1350.0,
            xsph_viscosity: 0.05,
            surface_tension: val(values, "tension", 0.015),
            implicit_viscosity: val(values, "viscosity", 20.0),
            viscosity_iterations: 16,
            ..Default::default()
        },
    ));
    sim.attach_surface_renderer(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.92, 0.46, 0.025],
            attenuation: 0.22,
            scatter_tint: [0.98, 0.56, 0.06],
            scatter_strength: 0.42,
            ior: 1.49,
            roughness: 0.055,
            ..Default::default()
        },
    );
    sim
}

fn build_buoyancy(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-0.85, 0.0, -0.60];
    let max = [0.85, 1.15, 0.60];
    let spacing = (0.70 / budget as f32).cbrt().clamp(0.025, 0.055);
    let r = spacing * 0.5;

    // 底部 1/3 配重 4 倍（对齐参考 buoyancy.ts 的 BASE_WEIGHT），确保小鸭始终正浮在水面不侧翻
    const BASE_WEIGHT: f32 = 4.0;
    let (duck_mesh, duck_uvs) = load_softbody_asset("duck", 0.34, false);
    let duck_vox = voxelize_mesh(&duck_mesh, r);
    let (mut y_min, mut y_max) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in &duck_vox.positions {
        y_min = y_min.min(p[1]);
        y_max = y_max.max(p[1]);
    }
    let base_cut = y_min + (y_max - y_min) / 3.0;
    let mut w_sum = 0.0f32;
    let mut com = [0.0f32; 3];
    for p in &duck_vox.positions {
        let w = if p[1] < base_cut { BASE_WEIGHT } else { 1.0 };
        com[0] += p[0] * w;
        com[1] += p[1] * w;
        com[2] += p[2] * w;
        w_sum += w;
    }
    let duck_com = [com[0] / w_sum.max(1e-6), com[1] / w_sum.max(1e-6), com[2] / w_sum.max(1e-6)];
    let duck_offsets = [[-0.44, 0.44, 0.06], [0.0, 0.48, -0.10], [0.44, 0.43, 0.06]];
    let duck_total = (duck_vox.positions.len() * duck_offsets.len()) as u32;
    let fluid_budget = budget.saturating_sub(duck_total).max(800);
    let total_cap = fluid_budget + duck_total;

    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        total_cap,
        r,
        Some((min, max, false)),
        val(values, "gravity", 5.0),
    );
    sim.softbody_color = [0.98, 0.80, 0.16, 1.0];

    let fluid_mass = 1000.0 * spacing.powi(3);
    let fluid_init = fill_box(
        [-0.81, 0.03, -0.56],
        [0.81, 0.48, 0.56],
        spacing,
        1.0 / fluid_mass,
        fluid_budget as usize,
    );
    let fluid_n = fluid_init.len() as u32;
    sim.particles.upload_particles(queue, &fluid_init, 0);

    let rel_density = val(values, "density", 0.4);
    let duck_mean_mass = fluid_mass * rel_density;
    let unit_mass = (duck_mean_mass * duck_vox.positions.len() as f32) / w_sum.max(1e-6);
    let mut cursor = fluid_n;
    let mut bodies = Vec::new();
    for off in duck_offsets {
        let items: Vec<ParticleInit> = duck_vox
            .positions
            .iter()
            .map(|p| {
                let m = if p[1] < base_cut {
                    unit_mass * BASE_WEIGHT
                } else {
                    unit_mass
                };
                ParticleInit {
                    position: [p[0] + off[0], p[1] + off[1], p[2] + off[2]],
                    velocity: [0.0; 3],
                    inv_mass: 1.0 / m,
                    collision_group: 0,
                }
            })
            .collect();
        let count = items.len() as u32;
        sim.particles.upload_particles(queue, &items, cursor);
        bodies.push(SoftbodyDef {
            range: ParticleRange::new(cursor, count),
            surface_count: duck_vox.surface_count as u32,
            compliance: 1e-6,
            edges: duck_vox.edges.clone(),
        });
        cursor += count;
    }

    let bnd_range = ParticleRange::new(fluid_n, cursor - fluid_n);
    sim.softbody = Some(SoftbodySystem::new(
        &mut sim.particles,
        queue,
        &sim.grid,
        &sim.neighbors,
        bodies,
        ShapeMatchingMode::Global,
        &[],
    ));
    let duck_tex = decode_rgba_asset(duck_albedo_rgba())
        .map(|(w, h, px)| viewport.create_rgba_texture(queue, w, h, px));
    let duck_nrm = decode_rgba_asset(duck_normal_rgba())
        .map(|(w, h, px)| viewport.create_linear_rgba_texture(queue, w, h, px));
    let duck_mr = decode_rgba_asset(duck_mr_rgba())
        .map(|(w, h, px)| viewport.create_linear_rgba_texture(queue, w, h, px));
    for b_idx in 0..duck_offsets.len() as u32 {
        push_softbody_mesh(
            &mut sim,
            viewport,
            queue,
            &duck_mesh,
            &duck_uvs,
            &duck_vox.positions,
            b_idx,
            duck_com,
            [1.0, 1.0, 1.0, 1.0],
            0.34,
            0.02,
            0.22,
            1.0,
            duck_tex.as_ref(),
            duck_nrm.as_ref(),
            duck_mr.as_ref(),
        );
    }
    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, fluid_n),
        bnd_range,
        FluidConfig {
            xsph_viscosity: val(values, "viscosity", 0.025),
            surface_tension: val(values, "tension", 0.055),
            ..Default::default()
        },
    ));
    add_basin(&mut sim, viewport, queue, 1.70, 1.20, 0.62, 0.05);
    sim.attach_surface_renderer(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.08, 0.50, 0.88],
            attenuation: 0.30,
            scatter_tint: [0.14, 0.62, 0.96],
            scatter_strength: 0.16,
            ior: 1.333,
            roughness: 0.055,
            ..Default::default()
        },
    );
    sim
}

fn build_elastic_studies(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-1.05, 0.0, -0.75];
    let max = [1.05, 1.35, 0.75];
    let r = (0.019 * (10000.0 / budget as f32).cbrt()).clamp(0.014, 0.024);

    let asset_names = ["donut", "banana", "croissant", "ginger-bread", "bunny"];
    let asset_sizes: [f32; 5] = [0.32, 0.40, 0.34, 0.32, 0.34];
    let loaded: Vec<_> = asset_names
        .iter()
        .zip(asset_sizes.iter())
        .map(|(&name, &sz)| load_softbody_asset(name, sz, false))
        .collect();
    let shapes: Vec<_> = loaded.iter().map(|(m, _)| voxelize_mesh(m, r)).collect();
    let shape_coms: Vec<_> = shapes.iter().map(|v| vox_mean_center(&v.positions)).collect();

    let mut placements = Vec::new();
    for row in 0..4 {
        for col in 0..5 {
            let idx = (row * 5 + col) % shapes.len();
            let x = -0.64 + col as f32 * 0.32;
            let z = -0.45 + row as f32 * 0.30;
            let y = 0.24 + ((row + col) % 2) as f32 * 0.22;
            placements.push((idx, [x, y, z]));
        }
    }
    let placement_shapes: Vec<usize> = placements.iter().map(|(i, _)| *i).collect();
    let total_particles: usize = placements.iter().map(|(i, _)| shapes[*i].positions.len()).sum();

    let mut sim = make_base_sim(
        device,
        queue,
        viewport,
        (total_particles as u32).max(64),
        r,
        Some((min, max, false)),
        val(values, "gravity", 6.0),
    );
    sim.softbody_color = [0.88, 0.56, 0.68, 1.0];

    let softness = val(values, "softness", 0.9);
    let mut cursor = 0u32;
    let mut bodies = Vec::new();
    for (shape_i, off) in placements {
        let vox = &shapes[shape_i];
        let count = vox.positions.len() as u32;
        let items: Vec<ParticleInit> = vox
            .positions
            .iter()
            .map(|p| ParticleInit {
                position: [p[0] + off[0], p[1] + off[1], p[2] + off[2]],
                velocity: [0.0; 3],
                inv_mass: 1.0,
                collision_group: 0,
            })
            .collect();
        sim.particles.upload_particles(queue, &items, cursor);
        let compliance = (2e-5 + softness * 1.4e-3) * (count as f32 / 140.0);
        bodies.push(SoftbodyDef {
            range: ParticleRange::new(cursor, count),
            surface_count: vox.surface_count as u32,
            compliance,
            edges: vox.edges.clone(),
        });
        cursor += count;
    }

    // 两侧深枪灰挤压板
    sim.colliders.push(PrimitiveCollider::obb([-0.98, 0.45, 0.0], [0.03, 0.45, 0.72], [0.0, 0.0, 0.0, 1.0], 0.35));
    sim.colliders.push(PrimitiveCollider::obb([0.98, 0.45, 0.0], [0.03, 0.45, 0.72], [0.0, 0.0, 0.0, 1.0], 0.35));
    let plate = make_box_mesh(0.03, 0.45, 0.72);
    for sx in [-0.98, 0.98] {
        sim.meshes.push(viewport.create_mesh(
            queue,
            &plate.to_mesh_vertices(),
            &plate.indices,
            MeshUniform {
                model: mat4_from_trs([sx, 0.45, 0.0], 0.0, 1.0),
                ..default_mesh_uniform([0.045, 0.068, 0.095, 1.0], 0.28, 0.68)
            },
            false,
        ));
    }
    add_platform(&mut sim, viewport, queue, 2.24, 1.64, 0.0);

    // 使用动量严格守恒的全局形状匹配 + 逐体柔顺度（避免无朝向局部匹配在落地后产生非零净推力炸飞）
    sim.softbody = Some(SoftbodySystem::new(
        &mut sim.particles,
        queue,
        &sim.grid,
        &sim.neighbors,
        bodies,
        ShapeMatchingMode::Global,
        &[],
    ));
    let colormap_tex = decode_rgba_asset(elastic_colormap_rgba())
        .map(|(w, h, px)| viewport.create_rgba_texture(queue, w, h, px));
    for (b_idx, &shape_i) in placement_shapes.iter().enumerate() {
        let is_bunny = shape_i == 4;
        let color = if is_bunny {
            [0.90, 0.87, 0.82, 1.0]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        let tex = if is_bunny { None } else { colormap_tex.as_ref() };
        push_softbody_mesh(
            &mut sim,
            viewport,
            queue,
            &loaded[shape_i].0,
            &loaded[shape_i].1,
            &shapes[shape_i].positions,
            b_idx as u32,
            shape_coms[shape_i],
            color,
            if is_bunny { 0.36 } else { 0.46 },
            0.02,
            if is_bunny { 0.25 } else { 0.14 },
            1.0,
            tex,
            None,
            None,
        );
    }
    sim
}

fn build_bunny_lineup(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-1.6, 0.0, -0.6];
    let max = [1.6, 1.6, 0.6];
    let r = (0.017 * (10000.0 / budget as f32).cbrt()).clamp(0.012, 0.022);
    let (bunny, bunny_uvs) = load_softbody_asset("bunny", 0.45, true);
    let vox = voxelize_mesh(&bunny, r);
    let bunny_com = vox_mean_center(&vox.positions);
    let count_each = vox.positions.len() as u32;
    let total = count_each * 5;

    let mut sim = make_base_sim(
        device,
        queue,
        viewport,
        total.max(64),
        r,
        Some((min, max, false)),
        val(values, "gravity", 9.8),
    );
    sim.substeps = 4;
    sim.iterations = 4;
    sim.container_wireframe = None;
    sim.softbody_color = [0.92, 0.48, 0.60, 1.0];

    let drop_h = val(values, "height", 0.5);
    let softness = val(values, "softness", 1.0);
    let mut bodies = Vec::new();
    for b in 0..5u32 {
        let x = -1.1 + b as f32 * 0.55;
        let items: Vec<ParticleInit> = vox
            .positions
            .iter()
            .map(|p| ParticleInit {
                position: [p[0] + x, p[1] + drop_h, p[2]],
                velocity: [0.0; 3],
                inv_mass: 1.0,
                collision_group: 0,
            })
            .collect();
        let start = b * count_each;
        sim.particles.upload_particles(queue, &items, start);
        // 由硬橡胶到超软果冻兔的明显弹性梯度（搭配 4 粒子 GPU 实时蒙皮可见明显压扁与回弹，同时不内外翻转）
        let compliance = (1.0e-7 * 4.0f32.powi(b as i32) * softness * (count_each as f32 / 200.0).max(0.5)).min(4.8e-5);
        bodies.push(SoftbodyDef {
            range: ParticleRange::new(start, count_each),
            surface_count: vox.surface_count as u32,
            compliance,
            edges: vox.edges.clone(),
        });
    }

    add_platform(&mut sim, viewport, queue, 3.0, 0.96, 0.0);
    sim.softbody = Some(SoftbodySystem::new(
        &mut sim.particles,
        queue,
        &sim.grid,
        &sim.neighbors,
        bodies,
        ShapeMatchingMode::Global,
        &[],
    ));
    let bunny_colors: [[f32; 4]; 5] = [
        [0.92, 0.56, 0.66, 1.0],
        [0.90, 0.44, 0.58, 1.0],
        [0.88, 0.34, 0.50, 1.0],
        [0.84, 0.25, 0.44, 1.0],
        [0.80, 0.18, 0.38, 1.0],
    ];
    for b_idx in 0..5u32 {
        push_softbody_mesh(
            &mut sim,
            viewport,
            queue,
            &bunny,
            &bunny_uvs,
            &vox.positions,
            b_idx,
            bunny_com,
            bunny_colors[b_idx as usize],
            0.16,
            0.02,
            0.88, // 光泽糖果果冻清漆高光
            1.0,
            None,
            None,
            None,
        );
    }
    sim
}

fn build_banana_blender(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-0.62, 0.0, -0.62];
    let max = [0.62, 1.35, 0.62];
    let spacing = (0.72 / budget as f32).cbrt().clamp(0.025, 0.052);
    let r = spacing * 0.5;

    let (banana, banana_uvs) = load_softbody_asset("banana", 0.42, false);
    let vox = voxelize_mesh(&banana, r);
    let banana_com = vox_mean_center(&vox.positions);
    let banana_n = 8usize;
    let sb_total = (vox.positions.len() * banana_n) as u32;
    let fluid_budget = budget.saturating_sub(sb_total).max(800);
    let total_cap = fluid_budget + sb_total;

    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        total_cap,
        r,
        Some((min, max, false)),
        val(values, "gravity", 9.8),
    );
    sim.softbody_color = [0.96, 0.84, 0.30, 1.0];

    let fluid_mass = 1000.0 * spacing.powi(3);
    let fluid_init = fill_box(
        [-0.58, 0.03, -0.58],
        [0.58, 0.72, 0.58],
        spacing,
        1.0 / fluid_mass,
        fluid_budget as usize,
    );
    let fluid_n = fluid_init.len() as u32;
    sim.particles.upload_particles(queue, &fluid_init, 0);

    let softness = val(values, "softness", 0.6);
    let mut cursor = fluid_n;
    let mut bodies = Vec::new();
    for k in 0..banana_n {
        let ang = (k as f32 / banana_n as f32) * 2.0 * PI;
        let off = [ang.cos() * 0.34, 0.45 + (k % 2) as f32 * 0.32, ang.sin() * 0.34];
        let items: Vec<ParticleInit> = vox
            .positions
            .iter()
            .map(|p| ParticleInit {
                position: [p[0] + off[0], p[1] + off[1], p[2] + off[2]],
                velocity: [0.0; 3],
                inv_mass: 1.0 / fluid_mass,
                collision_group: 0,
            })
            .collect();
        let count = items.len() as u32;
        sim.particles.upload_particles(queue, &items, cursor);
        bodies.push(SoftbodyDef {
            range: ParticleRange::new(cursor, count),
            surface_count: vox.surface_count as u32,
            compliance: (1e-5 + softness * 2e-4) * (count as f32 / 160.0),
            edges: vox.edges.clone(),
        });
        cursor += count;
    }

    // 中心细长旋转搅拌桨（不遮挡液体与香蕉）
    sim.colliders.push(PrimitiveCollider::obb([0.0, 0.55, 0.0], [0.38, 0.44, 0.015], [0.0, 0.0, 0.0, 1.0], 0.15));
    let paddle = make_box_mesh(0.38, 0.44, 0.015);
    sim.meshes.push(viewport.create_mesh(
        queue,
        &paddle.to_mesh_vertices(),
        &paddle.indices,
        MeshUniform {
            model: mat4_from_trs([0.0, 0.55, 0.0], 0.0, 1.0),
            ..default_mesh_uniform([0.48, 0.54, 0.60, 1.0], 0.24, 0.85)
        },
        false,
    ));
    add_box_prop(&mut sim, viewport, queue, [0.0, 0.60, 0.0], [0.026, 0.58, 0.026], [0.58, 0.64, 0.70, 1.0], 0.22, 0.88, false);
    add_basin(&mut sim, viewport, queue, 1.24, 1.24, 1.22, 0.045);

    let bnd_range = ParticleRange::new(fluid_n, cursor - fluid_n);
    sim.softbody = Some(SoftbodySystem::new(
        &mut sim.particles,
        queue,
        &sim.grid,
        &sim.neighbors,
        bodies,
        ShapeMatchingMode::Global,
        &[],
    ));
    let colormap_tex = decode_rgba_asset(elastic_colormap_rgba())
        .map(|(w, h, px)| viewport.create_rgba_texture(queue, w, h, px));
    for b_idx in 0..banana_n as u32 {
        push_softbody_mesh(
            &mut sim,
            viewport,
            queue,
            &banana,
            &banana_uvs,
            &vox.positions,
            b_idx,
            banana_com,
            [1.0, 1.0, 1.0, 1.0],
            0.30,
            0.02,
            0.28,
            1.0,
            colormap_tex.as_ref(),
            None,
            None,
        );
    }
    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, fluid_n),
        bnd_range,
        FluidConfig {
            xsph_viscosity: val(values, "viscosity", 0.06),
            surface_tension: 0.05,
            ..Default::default()
        },
    ));
    sim.attach_surface_renderer(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.16, 0.72, 0.78],
            attenuation: 0.42,
            scatter_tint: [0.22, 0.80, 0.86],
            scatter_strength: 0.26,
            ior: 1.333,
            roughness: 0.08,
            ..Default::default()
        },
    );
    sim
}

fn build_silk_in_motion(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let side = ((budget as f32).sqrt() as u32).clamp(28, 72);
    let cols = side;
    let rows = side;
    let count = cols * rows;
    let r = (1.3 / cols as f32) * 0.45;
    let mut sim = make_base_sim(
        device,
        queue,
        viewport,
        count,
        r,
        Some(([-1.5, 0.0, -1.5], [1.5, 2.2, 1.5], false)),
        val(values, "gravity", 6.0),
    );
    sim.container_wireframe = None;
    sim.iterations = 6;

    // 整条顶部下摆固定 + 柔和正弦垂褶初态（对齐 silk.ts，避免僵硬平板）
    let pinned: Vec<u32> = (0..cols).map(|c| (rows - 1) * cols + c).collect();
    let graph = ClothGraph::from_grid(cols, rows, 0.24, &pinned, 0.02, |_c, _r, u, v| {
        let x = (u - 0.5) * 1.40;
        let drape = 1.0 - v;
        let wave = (x * 16.0).sin() * 0.026 * drape;
        [x, 0.24 + v * 1.36, wave]
    });

    // 镜面铬合金往复碰撞球（对齐 silk.ts：metalness=1.0, roughness=0.035, 初始 z = +0.72）
    sim.colliders
        .push(PrimitiveCollider::sphere([0.0, 0.72, 0.72], 0.23, 0.35));
    let sphere_mesh = make_sphere_mesh(0.23, 32, 48);
    sim.meshes.push(viewport.create_mesh(
        queue,
        &sphere_mesh.to_mesh_vertices(),
        &sphere_mesh.indices,
        MeshUniform {
            model: mat4_from_trs([0.0, 0.72, 0.72], 0.0, 1.0),
            ..default_mesh_uniform([0.82, 0.85, 0.90, 1.0], 0.035, 1.0)
        },
        false,
    ));
    add_cloth_arch(&mut sim, viewport, queue);

    let bend = val(values, "bend", 0.75);
    let w = val(values, "wind", 0.3);
    let cloth = ClothSystem::new(
        &mut sim.particles,
        queue,
        &graph,
        0,
        ClothConfig {
            bend_compliance: 2e-5 * 10.0f32.powf(bend * 3.0),
            wind: [w * 0.35, 0.14, w * 1.2],
            damping: 0.05,
            ..Default::default()
        },
    );

    // 深酒红真实丝绒（#870b21 线性 + Charlie Sheen #d54b5c）
    let init_verts: Vec<_> = graph
        .positions
        .iter()
        .map(|&pos| crate::gpu::viewport_renderer::MeshVertex {
            pos,
            normal: [0.0, 0.0, 1.0],
        })
        .collect();
    let velvet_mesh = viewport.create_mesh(
        queue,
        &init_verts,
        &graph.indices,
        MeshUniform {
            model: MAT4_IDENTITY,
            base_color: [0.24, 0.004, 0.015, 1.0],
            material: [0.92, 0.0, 1.0, 1.0],
            sheen_color: [0.68, 0.070, 0.115, 1.0],
        },
        true,
    );
    let mesh_bg = cloth.create_mesh_update_bind_group(
        &sim.particles.device,
        &sim.particles,
        &velvet_mesh.vertex_buf,
    );
    sim.cloth_mesh_idx = Some(sim.meshes.len());
    sim.meshes.push(velvet_mesh);
    sim.cloth_mesh_bg = Some(mesh_bg);
    sim.cloth = Some(cloth);
    sim
}

fn build_velvet_drape(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let side = ((budget as f32).sqrt() as u32).clamp(52, 84);
    let count = side * side;
    let r = (1.05 / side as f32) * 0.55;
    let mut sim = make_base_sim(
        device,
        queue,
        viewport,
        count,
        r,
        Some(([-1.2, 0.0, -1.2], [1.2, 1.8, 1.2], false)),
        val(values, "gravity", 6.0),
    );
    sim.container_wireframe = None;
    sim.iterations = 6;

    let drop_h = val(values, "height", 0.7);
    let graph = ClothGraph::from_grid(side, side, 0.38, &[], 0.0, |_c, _r, u, v| {
        [(u - 0.5) * 1.05, drop_h, (v - 0.5) * 1.05]
    });

    // 真实 Stanford Bunny + 预烘焙 48³ SDF（缩放 1.31 → 0.55 m 高）
    let (bunny, sdf) = load_stanford_bunny_pair();
    let bunny_scale = 0.55 / 0.42;
    let fric = val(values, "friction", 1.0);
    sim.sdf_colliders.push(SdfCollider::new(
        &sim.particles,
        queue,
        sdf,
        [0.0, 0.0, 0.0],
        bunny_scale,
        r * 2.15,
        fric,
        fric * 0.85,
    ));
    sim.meshes.push(viewport.create_mesh(
        queue,
        &bunny.to_mesh_vertices(),
        &bunny.indices,
        MeshUniform {
            model: mat4_from_trs([0.0, 0.0, 0.0], 0.0, bunny_scale),
            ..default_mesh_uniform([0.82, 0.80, 0.76, 1.0], 0.45, 0.02)
        },
        false,
    ));
    add_platform(&mut sim, viewport, queue, 1.40, 1.40, 0.0);

    let bend = val(values, "bend", 0.8);
    let cloth = ClothSystem::new(
        &mut sim.particles,
        queue,
        &graph,
        0,
        ClothConfig {
            bend_compliance: 1e-6 * 10.0f32.powf(bend * 3.0),
            damping: val(values, "damping", 0.2),
            ..Default::default()
        },
    );

    let init_verts: Vec<_> = graph
        .positions
        .iter()
        .map(|&pos| crate::gpu::viewport_renderer::MeshVertex {
            pos,
            normal: [0.0, 1.0, 0.0],
        })
        .collect();
    let velvet_mesh = viewport.create_mesh(
        queue,
        &init_verts,
        &graph.indices,
        MeshUniform {
            model: MAT4_IDENTITY,
            base_color: [0.24, 0.004, 0.015, 1.0],
            material: [0.92, 0.0, 1.0, 1.0],
            sheen_color: [0.68, 0.070, 0.115, 1.0],
        },
        true,
    );
    let mesh_bg = cloth.create_mesh_update_bind_group(
        &sim.particles.device,
        &sim.particles,
        &velvet_mesh.vertex_buf,
    );
    sim.cloth_mesh_idx = Some(sim.meshes.len());
    sim.meshes.push(velvet_mesh);
    sim.cloth_mesh_bg = Some(mesh_bg);
    sim.cloth = Some(cloth);
    sim
}

fn build_tarp_runoff(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-0.90, 0.0, -0.90];
    let max = [0.90, 1.45, 0.90];
    let cols = 42u32;
    let rows = 42u32;
    let cloth_count = cols * rows;
    let fluid_budget = budget.saturating_sub(cloth_count).max(1200);
    let spacing = (0.28 / fluid_budget as f32).cbrt().clamp(0.022, 0.048);
    let r = spacing * 0.5;
    let total_cap = fluid_budget + cloth_count;

    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        total_cap,
        r,
        Some((min, max, false)),
        val(values, "gravity", 9.81),
    );
    sim.fluid_color = [0.86, 0.16, 0.22, 1.0];
    sim.substeps = 4;
    sim.iterations = 4;

    // 红色液体从顶部金属喷嘴轻柔倾泻到黄色倾斜篷布高处
    let fluid_mass = 1000.0 * spacing.powi(3);
    let fluid_init = fill_box(
        [-0.08, 0.72, -0.32],
        [0.08, 1.18, -0.14],
        spacing,
        1.0 / fluid_mass,
        fluid_budget as usize,
    );
    let fluid_n = fluid_init.len() as u32;
    sim.particles.upload_particles(queue, &fluid_init, 0);

    // 四个角固定在立柱上的高密度黄色倾斜篷布（匹配流体质量避免被水冲穿）
    let slope = val(values, "slope", 0.3);
    let pinned = [0, cols - 1, (rows - 1) * cols, rows * cols - 1];
    let graph = ClothGraph::from_grid(cols, rows, 4.5, &pinned, 0.01, |_c, _r, u, v| {
        let x = (u - 0.5) * 1.10;
        let z = (v - 0.5) * 1.10;
        let y = 0.45 + (1.0 - v) * slope;
        [x, y, z]
    });

    let cloth_offset = fluid_n;
    let cloth = ClothSystem::new(
        &mut sim.particles,
        queue,
        &graph,
        cloth_offset,
        ClothConfig {
            stretch_compliance: 0.0,
            bend_compliance: 2e-5,
            damping: 0.16,
            ..Default::default()
        },
    );

    // 用 SoftbodySystem 的 boundary_volume pass 为布料粒子计算动态边界体积（双向耦合）
    let cloth_range = cloth.range;
    sim.softbody = Some(SoftbodySystem::new(
        &mut sim.particles,
        queue,
        &sim.grid,
        &sim.neighbors,
        Vec::new(),
        ShapeMatchingMode::Global,
        &[cloth_range],
    ));
    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, fluid_n),
        cloth_range,
        FluidConfig {
            xsph_viscosity: 0.03,
            surface_tension: val(values, "tension", 0.03),
            ..Default::default()
        },
    ));

    // 黄色帆布网格（沉稳帆布黄，避免过曝柠檬黄）
    let init_verts: Vec<_> = graph
        .positions
        .iter()
        .map(|&pos| crate::gpu::viewport_renderer::MeshVertex {
            pos,
            normal: [0.0, 1.0, 0.0],
        })
        .collect();
    let tarp_mesh = viewport.create_mesh(
        queue,
        &init_verts,
        &graph.indices,
        MeshUniform {
            model: MAT4_IDENTITY,
            base_color: [0.52, 0.28, 0.012, 1.0],
            material: [0.72, 0.0, 0.35, 1.0],
            sheen_color: [0.85, 0.56, 0.12, 1.0],
        },
        true,
    );
    let mesh_bg = cloth.create_mesh_update_bind_group(
        &sim.particles.device,
        &sim.particles,
        &tarp_mesh.vertex_buf,
    );
    sim.cloth_mesh_idx = Some(sim.meshes.len());
    sim.meshes.push(tarp_mesh);
    sim.cloth_mesh_bg = Some(mesh_bg);
    sim.cloth = Some(cloth);

    add_tarp_posts(&mut sim, viewport, queue, slope);
    // 顶部车削圆柱倾倒喷嘴
    add_metal_nozzle(&mut sim, viewport, queue, [0.0, 1.12, -0.17]);
    sim.attach_surface_renderer(
        &device,
        min,
        max,
        FluidAppearance {
            tint: [0.58, 0.015, 0.02],
            attenuation: 0.22,
            scatter_tint: [0.78, 0.04, 0.05],
            scatter_strength: 0.32,
            ior: 1.333,
            roughness: 0.055,
            ..Default::default()
        },
    );
    sim
}

fn build_vortex_plume(
    device: Arc<wgpu::Device>,
    queue: &wgpu::Queue,
    viewport: &ViewportRenderer,
    budget: u32,
    values: &ControlValues,
) -> Simulation {
    let min = [-0.70, 0.0, -0.70];
    let max = [0.70, 1.80, 0.70];
    let air_budget = (budget / 2).clamp(2000, 10000);
    let vol = 1.32 * 1.68 * 1.32;
    let spacing = (vol / air_budget as f32).cbrt().clamp(0.055, 0.11);
    let r = spacing * 0.5;
    let mut sim = make_base_sim(
        device.clone(),
        queue,
        viewport,
        air_budget,
        r,
        Some((min, max, true)),
        0.9, // 轻微重力维持背景空气填充
    );
    sim.fluid_color = [0.65, 0.75, 0.85, 1.0];

    let air_mass = 1.2 * spacing.powi(3);
    let init = fill_box(
        [-0.66, 0.05, -0.66],
        [0.66, 1.72, 0.66],
        spacing,
        1.0 / air_mass,
        air_budget as usize,
    );
    let air_n = init.len() as u32;
    sim.particles.upload_particles(queue, &init, 0);

    sim.fluid = Some(FluidSolver::new(
        &sim.particles,
        &sim.grid,
        &sim.neighbors,
        &sim.reaction_accum,
        ParticleRange::new(0, air_n),
        ParticleRange::default(),
        FluidConfig {
            rest_density: 1.2,
            compliance: 2e-3,
            xsph_viscosity: 0.04,
            vorticity: 0.08,
            surface_tension: 0.0,
            ..Default::default()
        },
    ));

    let gas = GasSystem::new(
        &sim.particles,
        &sim.grid,
        ParticleRange::new(0, air_n),
        GasConfig {
            capacity: 12000,
            lifetime: 4.5,
            bounds_min: min,
            bounds_max: max,
            heat_center: [0.0, 0.08, 0.0],
            heat_radius: 0.24,
            buoyancy: val(values, "heat", 3.0),
            cooling: 0.75,
            swirl: val(values, "swirl", 0.35),
        },
    );
    let gv = GasVolumeRenderer::new(
        &device,
        &gas,
        min,
        max,
        [32, 56, 32],
        val(values, "density", 0.7),
    );
    sim.gas = Some(gas);
    sim.gas_volume = Some(gv);

    // 底部加热喷口基座（开放式烟柱，对齐 Vortex Plume 参考场景，无玻璃罩）
    add_platform(&mut sim, viewport, queue, 1.44, 1.44, 0.0);
    add_box_prop(&mut sim, viewport, queue, [0.0, 0.018, 0.0], [0.24, 0.018, 0.24], [0.10, 0.12, 0.15, 1.0], 0.65, 0.35, false);
    for gz in [-0.14f32, -0.07, 0.0, 0.07, 0.14] {
        add_box_prop(&mut sim, viewport, queue, [0.0, 0.038, gz], [0.19, 0.005, 0.014], [0.75, 0.34, 0.14, 1.0], 0.45, 0.25, false);
    }
    sim
}
