//! 可独立求解的烟火起始配置。只生成普通作者数据，不绑定舞台资源、相机或演示脚本。
//! 参数依据 Fire Pro 的同名预设及本机预览调校，统一受 Effect 的体素上限约束。
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirePreset {
    Campfire,
    SmallFlame,
    MagicalFire,
    IndustrialSmoke,
    Fireplace,
    FuelFireball,
    FireTornado,
}

impl FirePreset {
    pub const ALL: &'static [Self] = &[
        Self::Campfire,
        Self::SmallFlame,
        Self::MagicalFire,
        Self::IndustrialSmoke,
        Self::Fireplace,
        Self::FuelFireball,
        Self::FireTornado,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Campfire => "营火",
            Self::SmallFlame => "小火苗",
            Self::MagicalFire => "魔法火焰",
            Self::IndustrialSmoke => "工业烟雾",
            Self::Fireplace => "壁炉",
            Self::FuelFireball => "燃料火球",
            Self::FireTornado => "火龙卷",
        }
    }

    pub fn build(self) -> FireSimulationDefinition {
        let mut sim = FireSimulationDefinition::default();
        if self != Self::Campfire {
            sim.grid.voxel_size = 0.05;
            sim.grid.brick_size = FireBrickSize::Sixteen;
            sim.motion.buoyancy = 1.6;
            sim.smoke.dissipation = 0.35;
            sim.smoke.density = 2.5;
            sim.lighting.intensity = 2.0;
            sim.objects.clear();
        }
        match self {
            Self::Campfire => {
                sim.grid.smoke_divisor = FireGridDivisor::Full;
                sim.objects
                    .extend([wind(0.16), turbulence("turbulence", 0.8, 4.6)]);
            }
            Self::SmallFlame => {
                sim.grid.voxel_size = 0.005;
                sim.flame = FireFlame {
                    lifespan: 0.45,
                    heat_rate: 5.0,
                    smoke_rate: 0.08,
                    expansion_rate: 5.0,
                    cooling: 0.8,
                    brightness: 0.32,
                    opacity: 20.0,
                    temperature: 2500.0,
                    soot_glow: 0.2,
                    ..sim.flame
                };
                sim.smoke.dissipation = 0.8;
                sim.smoke.density = 1.5;
                sim.motion.buoyancy = 0.45;
                sim.motion.damping = 0.4;
                sim.motion.vorticity = 1.2;
                sim.lighting.intensity = 1.0;
                sim.objects.extend([
                    source(sphere(0.07, 0.06, 12.0, 0.15)),
                    turbulence("flicker", 0.3, 6.0),
                ]);
            }
            Self::MagicalFire => {
                sim.flame = FireFlame {
                    lifespan: 0.8,
                    heat_rate: 3.5,
                    smoke_rate: 0.15,
                    expansion_rate: 0.7,
                    color: [0.26225066, 0.1746474, 1.0],
                    brightness: 2.4,
                    temperature: 3600.0,
                    soot_glow: 0.8,
                    ..sim.flame
                };
                sim.smoke.color = [0.13013647, 0.116970666, 0.18782078];
                sim.smoke.density = 1.0;
                sim.objects.extend([
                    source(sphere(1.05, 0.35, 1.5, 1.4)),
                    turbulence("turbulence", 0.7, 5.2),
                ]);
            }
            Self::IndustrialSmoke => {
                sim.grid.brick_size = FireBrickSize::Eight;
                sim.grid.velocity_divisor = FireGridDivisor::Full;
                sim.grid.smoke_divisor = FireGridDivisor::Full;
                sim.grid.scalar_correction = false;
                sim.flame.lifespan = 1.2;
                sim.flame.heat_rate = 4.0;
                sim.flame.smoke_rate = 2.0;
                sim.flame.expansion_rate = 1.0;
                sim.flame.brightness = 1.4;
                sim.smoke.color = [0.5647115, 0.023153367, 0.013702083];
                sim.smoke.density = 6.0;
                sim.lighting = FireLighting {
                    illuminate_scene: false,
                    intensity: 1.0,
                };
                let mut emitter = sphere(2.58, 0.28, 3.0, 2.0);
                emitter.emission.flame = 0.0;
                emitter.emission.smoke = 20.0;
                sim.objects.extend([
                    source(emitter),
                    wind(0.24),
                    turbulence("turbulence", 0.5, 4.0),
                ]);
            }
            Self::Fireplace => {
                sim.flame.smoke_rate = 0.8;
                let mut emitter = sphere(0.6, 0.48, 3.0, 0.0);
                emitter.position[2] = -0.2;
                sim.objects
                    .extend([source(emitter), turbulence("turbulence", 0.6, 4.8)]);
                for (id, name, position, size) in [
                    ("left", "左炉柱", [-1.42, 1.27, -0.55], [0.52, 2.1, 1.1]),
                    ("right", "右炉柱", [1.42, 1.27, -0.55], [0.52, 2.1, 1.1]),
                    ("mantel", "炉楣", [0.0, 2.47, -0.55], [3.5, 0.3, 1.5]),
                ] {
                    sim.objects.push(object(
                        id,
                        name,
                        FireObjectKind::Collider(FireCollider {
                            position,
                            rotation: [0.0; 3],
                            scale: [1.; 3],
                            shape: FireColliderShape::Box { size },
                        }),
                    ));
                }
            }
            Self::FuelFireball => fireball(&mut sim),
            Self::FireTornado => tornado(&mut sim),
        }
        sim
    }
}

fn object(id: &str, name: &str, kind: FireObjectKind) -> FireObject {
    FireObject::new(LocalId::new(id).expect("内置烟火对象身份有效"), name, kind)
}

fn source(emitter: FireEmitter) -> FireObject {
    object("source", "发射器", FireObjectKind::Emitter(emitter))
}

fn sphere(y: f32, radius: f32, heat: f32, speed: f32) -> FireEmitter {
    FireEmitter {
        shape: FireShape::Sphere,
        position: [0.0, y, 0.0],
        radius,
        emission: FireEmission {
            flame: 1.0,
            heat,
            ..Default::default()
        },
        velocity: (speed > 0.0).then_some(FireVelocity {
            speed,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn force(id: &str, name: &str, field: FireForceField) -> FireObject {
    object(
        id,
        name,
        FireObjectKind::Force(FireForce {
            field,
            targets: None,
        }),
    )
}

fn wind(strength: f32) -> FireObject {
    force(
        "wind",
        "横风",
        FireForceField::Wind {
            direction: [1.0, 0.0, 0.0],
            strength,
        },
    )
}

fn turbulence(id: &str, strength: f32, scale: f32) -> FireObject {
    force(id, "湍流", FireForceField::Turbulence { strength, scale })
}

fn fireball(sim: &mut FireSimulationDefinition) {
    sim.grid.voxel_size = 0.075;
    sim.grid.scalar_correction = false;
    sim.flame = FireFlame {
        lifespan: 5.0,
        heat_rate: 0.78,
        smoke_rate: 5.0,
        expansion_rate: 6.23,
        cooling: 0.26,
        brightness: 15.0,
        temperature: 2630.0,
        soot_glow: 5.0,
        ..sim.flame
    };
    sim.smoke.dissipation = 0.97;
    sim.smoke.color = [0.029556835, 0.031896032, 0.03688945];
    sim.smoke.density = 4.5 * 0.80;
    sim.smoke.shadow_density = 5.24 * 0.73;
    sim.motion.buoyancy = 4.66;
    sim.motion.smoke_weight = 1.45;
    sim.motion.vorticity = 1.08;
    sim.fuel = FireFuel {
        enabled: true,
        ignition_heat: 0.4,
        burn_rate: 6.0,
    };
    sim.lighting.intensity = 1.2;
    let emitter = FireEmitter {
        burst_mode: true,
        emission: FireEmission::default(),
        burst: FireBurst {
            radius: 0.5,
            charge: FireEmission {
                flame: 0.0,
                heat: 3.5,
                smoke: 0.1,
                fuel: 0.62,
            },
            outward_speed: 7.0,
            variation_period: 0.4,
            variation_strength: 0.55,
        },
        ..sphere(1.55, 0.5, 0.0, 0.0)
    };
    sim.objects.extend([
        source(emitter),
        turbulence("large", 7.61, 9.01),
        turbulence("small", 2.0, 1.0),
    ]);
}

fn tornado(sim: &mut FireSimulationDefinition) {
    sim.grid.voxel_size = 0.08;
    sim.flame = FireFlame {
        lifespan: 2.8,
        heat_rate: 8.0,
        smoke_rate: 0.2,
        expansion_rate: 0.1,
        cooling: 0.3,
        brightness: 1.6,
        temperature: 2600.0,
        ..sim.flame
    };
    sim.smoke.density = 1.2;
    sim.motion.buoyancy = 1.8;
    sim.motion.damping = 0.12;
    sim.motion.vorticity = 4.2;
    for (id, name, x, z, dx, dz) in [
        ("source-1", "地火 1", 0.585, 0.0, 0.0, 1.0),
        ("source-2", "地火 2", -0.2925, 0.506625, -0.8660254, -0.5),
        ("source-3", "地火 3", -0.2925, -0.506625, 0.8660254, -0.5),
    ] {
        let mut emitter = sphere(0.45, 0.44, 22.0, 5.0);
        emitter.position = [x, 0.45, z];
        emitter.size = [2.1, 0.12, 2.1];
        emitter.emission.smoke = 0.02;
        emitter.velocity = Some(FireVelocity {
            direction: [dx, 0.65, dz],
            speed: 5.0,
        });
        sim.objects
            .push(object(id, name, FireObjectKind::Emitter(emitter)));
    }
    sim.objects.push(force(
        "vortex",
        "旋转上升气流",
        FireForceField::Vortex {
            center: [0.0, 0.45, 0.0],
            axis: [0.0, 1.0, 0.0],
            strength: 16.0,
            radius: 1.35,
            lift: 8.5,
            inward: 6.0,
        },
    ));
    sim.objects.push(turbulence("turbulence", 1.8, 2.4));
}
