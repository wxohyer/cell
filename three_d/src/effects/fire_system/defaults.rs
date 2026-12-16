use super::*;

impl Default for FireSimulationDefinition {
    fn default() -> Self {
        Self {
            anchor: LocalId::new("root").unwrap(),
            grid: FireGrid {
                voxel_size: 0.08,
                brick_size: FireBrickSize::Eight,
                velocity_divisor: FireGridDivisor::Half,
                smoke_divisor: FireGridDivisor::Half,
                scalar_correction: true,
                max_voxels: 262_144,
                cutoff: 0.05,
                ground: true,
            },
            color_ramp: None,
            stages: Vec::new(),
            cue: None,
            flame: FireFlame {
                lifespan: 0.65,
                heat_rate: 3.0,
                smoke_rate: 1.2,
                expansion_rate: 0.3,
                cooling: 0.62,
                color: [1.0; 3],
                brightness: 0.9,
                opacity: 1.0,
                temperature: 3200.0,
                soot_glow: 1.0,
            },
            smoke: FireSmoke {
                dissipation: 0.94,
                // sRGB #25292e 的线性分量。
                color: [0.01850022, 0.022173885, 0.027320892],
                density: 7.11,
                scattering: 0.38,
                shadow_density: 3.5,
            },
            motion: FireMotion {
                buoyancy: 4.7,
                smoke_weight: 0.12,
                damping: 0.1,
                vorticity: 3.2,
            },
            fuel: FireFuel {
                enabled: false,
                ignition_heat: 0.5,
                burn_rate: 4.0,
            },
            lighting: FireLighting {
                illuminate_scene: true,
                intensity: 12.27,
            },
            rendering: FireRendering {
                lighting_divisor: FireGridDivisor::Quarter,
                filter: FireReconstructionFilter::Quadratic,
                ray_steps: 128,
                half_resolution: true,
            },
            objects: vec![FireObject::new(
                LocalId::new("campfire").expect("内置营火发射器身份有效"),
                "营火发射器",
                FireObjectKind::Emitter(FireEmitter::default()),
            )],
        }
    }
}

impl Default for FireEmitter {
    fn default() -> Self {
        Self {
            emission_window: None,
            position: [0.0, 0.27, 0.0],
            rotation: [0.0; 3],
            shape: FireShape::Disk,
            radius: 0.8,
            size: [1.0; 3],
            emission: FireEmission {
                flame: 1.0,
                heat: 10.0,
                ..Default::default()
            },
            velocity: None,
            burst_mode: false,
            burst: FireBurst::default(),
        }
    }
}

impl Default for FireVelocity {
    fn default() -> Self {
        Self {
            direction: [0.0, 1.0, 0.0],
            speed: 1.0,
        }
    }
}

impl Default for FireBurst {
    fn default() -> Self {
        Self {
            radius: 0.5,
            charge: FireEmission {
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

impl Default for FireForce {
    fn default() -> Self {
        Self {
            field: FireForceField::Wind {
                direction: [1.0, 0.0, 0.0],
                strength: 0.16,
            },
            targets: None,
        }
    }
}

impl Default for FireCollider {
    fn default() -> Self {
        Self {
            position: [0.0, 1.5, 0.0],
            rotation: [0.0; 3],
            scale: [1.; 3],
            shape: FireColliderShape::Box { size: [1.0; 3] },
        }
    }
}
