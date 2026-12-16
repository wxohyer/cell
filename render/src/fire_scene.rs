//! 将已授权的烟火作者定义投影为求解器配置。运行时句柄只在当前场景内有效。
use cell_3d::effects::{
    EffectWind, FireBrickSize, FireColliderShape, FireEmission, FireEmitter, FireForceField,
    FireGridDivisor, FireObjectKind, FireReconstructionFilter, FireShape, FireSimulationDefinition,
};
use cell_fire::{
    engine::{
        fuel::FuelSettings,
        pool_layout::{BrickSize, GridDivisor},
    },
    library::{
        fire_simulation::FireSimulation,
        handles::{AnalyticCollider, Collider, EmitterPreview, EmitterShape, RigidTransform},
        options::{
            Emission, EmitterOptions, ExplosionOptions, FlameOptions, ForceField, ForceOptions,
            GridOptions, LightingOptions, MotionOptions, ReconstructionFilter, RenderingOptions,
            SimulationGrid, SimulationOptions, SmokeOptions, VelocityOptions,
        },
    },
};
use std::collections::BTreeMap;

fn divisor(value: FireGridDivisor) -> GridDivisor {
    match value {
        FireGridDivisor::Full => GridDivisor::Full,
        FireGridDivisor::Half => GridDivisor::Half,
        FireGridDivisor::Quarter => GridDivisor::Quarter,
    }
}

pub fn grid(definition: &FireSimulationDefinition, seed: u32) -> SimulationGrid {
    let grid = definition.grid;
    SimulationGrid {
        voxel_size: grid.voxel_size,
        brick_size: match grid.brick_size {
            FireBrickSize::Eight => BrickSize::Eight,
            FireBrickSize::Sixteen => BrickSize::Sixteen,
            FireBrickSize::ThirtyTwo => BrickSize::ThirtyTwo,
        },
        velocity_divisor: divisor(grid.velocity_divisor),
        smoke_divisor: divisor(grid.smoke_divisor),
        scalar_correction: grid.scalar_correction,
        seed,
    }
}

pub fn options(definition: &FireSimulationDefinition) -> SimulationOptions {
    let FireSimulationDefinition {
        grid,
        flame,
        smoke,
        motion,
        fuel,
        lighting,
        rendering,
        ..
    } = definition;
    SimulationOptions {
        grid: GridOptions {
            max_voxels: grid.max_voxels,
            cutoff: grid.cutoff,
            ground: grid.ground,
        },
        flame: FlameOptions {
            lifespan: flame.lifespan,
            heat_rate: flame.heat_rate,
            smoke_rate: flame.smoke_rate,
            expansion_rate: flame.expansion_rate,
            cooling: flame.cooling,
            color: flame.color,
            brightness: flame.brightness,
            opacity: flame.opacity,
            temperature: flame.temperature,
            soot_glow: flame.soot_glow,
        },
        smoke: SmokeOptions {
            dissipation: smoke.dissipation,
            color: smoke.color,
            density: smoke.density,
            scattering: smoke.scattering,
            shadow_density: smoke.shadow_density,
        },
        motion: MotionOptions {
            buoyancy: motion.buoyancy,
            smoke_weight: motion.smoke_weight,
            damping: motion.damping,
            vorticity: motion.vorticity,
        },
        fuel: FuelSettings {
            enabled: fuel.enabled,
            ignition_heat: fuel.ignition_heat,
            burn_rate: fuel.burn_rate,
        },
        lighting: LightingOptions {
            illuminate_scene: lighting.illuminate_scene,
            intensity: lighting.intensity,
        },
        rendering: RenderingOptions {
            lighting_divisor: divisor(rendering.lighting_divisor),
            filter: match rendering.filter {
                FireReconstructionFilter::Trilinear => ReconstructionFilter::Trilinear,
                FireReconstructionFilter::Quadratic => ReconstructionFilter::Quadratic,
                FireReconstructionFilter::Cubic => ReconstructionFilter::Cubic,
            },
            ray_steps: rendering.ray_steps,
            half_resolution: rendering.half_resolution,
        },
    }
}

fn emission(value: FireEmission) -> Emission {
    let FireEmission {
        flame,
        heat,
        smoke,
        fuel,
    } = value;
    Emission {
        flame,
        heat,
        smoke,
        fuel,
    }
}

fn emitter(value: &FireEmitter) -> EmitterPreview {
    EmitterPreview {
        position: value.position,
        rotation: value.rotation,
        shape: match value.shape {
            FireShape::Sphere => EmitterShape::Sphere,
            FireShape::Box => EmitterShape::Box,
            FireShape::Disk => EmitterShape::Disk,
            FireShape::Torus => EmitterShape::Torus,
        },
        size: value.size,
        options: EmitterOptions {
            active: true,
            radius: value.radius,
            emission: emission(value.emission),
            velocity: value.velocity.map(|v| VelocityOptions {
                direction: v.direction,
                speed: v.speed,
            }),
        },
        burst_mode: value.burst_mode,
        burst: ExplosionOptions {
            radius: value.burst.radius,
            charge: emission(value.burst.charge),
            outward_speed: value.burst.outward_speed,
            variation_period: value.burst.variation_period,
            variation_strength: value.burst.variation_strength,
        },
    }
}

fn field(value: FireForceField) -> ForceField {
    match value {
        FireForceField::Wind {
            direction,
            strength,
        } => ForceField::Wind {
            direction,
            strength,
        },
        FireForceField::Turbulence { strength, scale } => {
            ForceField::Turbulence { strength, scale }
        }
        FireForceField::Vortex {
            center,
            axis,
            strength,
            radius,
            lift,
            inward,
        } => ForceField::Vortex {
            center,
            axis,
            strength,
            radius,
            lift,
            inward,
        },
        FireForceField::Radial {
            center,
            strength,
            radius,
        } => ForceField::Radial {
            center,
            strength,
            radius,
        },
    }
}

#[cfg(test)]
fn build_scene(definition: &FireSimulationDefinition, seed: u32) -> Result<FireSimulation, String> {
    build_scene_with_ignition(definition, seed, true, EffectWind::default())
}

/// 预览熄火只停止后续发射。保留发射区域及局部力场的目标，便于已有烟雾继续流动。
pub fn build_scene_with_ignition(
    definition: &FireSimulationDefinition,
    seed: u32,
    emission_on: bool,
    wind: EffectWind,
) -> Result<FireSimulation, String> {
    definition.validate().map_err(|e| e.to_string())?;
    let mut scene = FireSimulation::new(grid(definition, seed), options(definition))
        .map_err(|e| e.to_string())?;
    let mut emitters = BTreeMap::new();
    // 先记录所有启用的发射器句柄，确保局部力场可向后引用。
    let enabled = || definition.objects.iter().filter(|object| object.enabled);
    for object in enabled() {
        match &object.kind {
            FireObjectKind::Emitter(value) => {
                let preview = emitter(value);
                let transform = RigidTransform::euler_xyz(value.position, value.rotation)
                    .map_err(|e| e.to_string())?;
                let id = scene
                    .add_emitter(preview.options, transform)
                    .map_err(|e| e.to_string())?;
                scene
                    .configure_emitter_preview(id, preview)
                    .map_err(|e| e.to_string())?;
                if !emission_on {
                    scene.emitter_mut(id).ok_or("烟火发射器不存在")?.stop();
                } else if preview.burst_mode {
                    scene.trigger_emitter_burst(id).map_err(|e| e.to_string())?;
                }
                if !preview.burst_mode {
                    emitters.insert(&object.id, id);
                }
            }
            FireObjectKind::Collider(value) => {
                let shape = match value.effective_shape() {
                    FireColliderShape::Ellipsoid { radii } => AnalyticCollider::Ellipsoid { radii },
                    FireColliderShape::Box { size } => AnalyticCollider::Box { size },
                    FireColliderShape::Sphere { radius } => AnalyticCollider::Sphere { radius },
                };
                let transform = RigidTransform::euler_xyz(value.position, value.rotation)
                    .map_err(|e| e.to_string())?;
                let collider = Collider::analytic(shape, transform).map_err(|e| e.to_string())?;
                scene.add_collider(collider).map_err(|e| e.to_string())?;
            }
            FireObjectKind::Force(_) => {}
        }
    }
    for object in enabled() {
        let FireObjectKind::Force(value) = &object.kind else {
            continue;
        };
        // 定义已完整校验，故仅禁用的目标没有运行时句柄。空列表仍限定范围。
        let targets = value.targets.as_ref().map(|ids| {
            ids.iter()
                .filter_map(|id| emitters.get(id).copied())
                .collect()
        });
        let options = ForceOptions {
            active: true,
            field: field(value.field),
        };
        scene
            .add_force(options, targets)
            .map_err(|e| e.to_string())?;
    }
    if !wind.is_calm() {
        let [x, y, z] = wind.0;
        let strength = x.hypot(y).hypot(z);
        let field = ForceField::Wind {
            direction: wind.0.map(|component| component / strength),
            strength,
        };
        scene
            .add_force(
                ForceOptions {
                    active: true,
                    field,
                },
                None,
            )
            .map_err(|e| e.to_string())?;
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        asset::LocalId,
        effects::{FireCollider, FireForce, FireObject, FirePreset, FireVelocity},
    };

    #[test]
    fn all_presets_create_solver_scenes_without_stage_or_device() {
        for &preset in FirePreset::ALL {
            let definition = preset.build();
            let scene = build_scene(&definition, 77).unwrap();
            assert_eq!(scene.grid().seed, 77);
            assert_eq!(scene.options().rendering.ray_steps, 128);
            assert_eq!(scene.options().grid.max_voxels, 262_144);
            match preset {
                FirePreset::Fireplace => {
                    assert_eq!(
                        scene.collider(2).unwrap().analytic_shape(),
                        Some(AnalyticCollider::Box {
                            size: [0.52, 2.1, 1.1]
                        })
                    );
                    assert_eq!(scene.object_pose(4).unwrap().position, [0.0, 2.47, -0.55]);
                }
                FirePreset::FireTornado => {
                    assert_eq!(
                        scene.emitter_preview(3).unwrap().options.emission.heat,
                        22.0
                    );
                    assert!(matches!(
                        scene.force(4).unwrap().options().field,
                        ForceField::Vortex { lift: 8.5, .. }
                    ));
                }
                FirePreset::FuelFireball => {
                    let preview = scene.emitter_preview(1).unwrap();
                    assert!(preview.burst_mode);
                    assert_eq!(preview.burst.charge.fuel, 0.62);
                    assert!(scene.emitter(1).unwrap().source(false).is_none());
                }
                FirePreset::IndustrialSmoke => {
                    assert_eq!(scene.grid().velocity_divisor, GridDivisor::Full);
                    assert_eq!(
                        scene.emitter_preview(1).unwrap().options.emission.smoke,
                        20.0
                    );
                    assert!(!scene.options().lighting.illuminate_scene);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn forward_targets_skip_disabled_objects_without_global_fallback() {
        let mut definition = FireSimulationDefinition::default();
        let id = definition.objects[0].id.clone();
        let force = FireForce {
            field: FireForceField::Radial {
                center: [1.0, 0.0, 2.0],
                radius: 2.0,
                strength: -1.0,
            },
            targets: Some(vec![id]),
        };
        definition.objects.insert(
            0,
            FireObject::new(
                LocalId::new("force").unwrap(),
                "力场",
                FireObjectKind::Force(force),
            ),
        );
        let scene = build_scene(&definition, 1).unwrap();
        assert_eq!(scene.force_targets(2), Some([1].as_slice()));
        let stopped =
            build_scene_with_ignition(&definition, 1, false, EffectWind::default()).unwrap();
        assert_eq!(stopped.force_targets(2), Some([1].as_slice()));
        assert!(stopped.emitter(1).unwrap().source(false).is_none());
        assert!(stopped.emitter(1).unwrap().source(true).is_some());
        assert!(definition.objects[1].enabled);
        definition.objects[1].enabled = false;
        let scene = build_scene(&definition, 1).unwrap();
        assert_eq!(scene.force_targets(1), Some([].as_slice()));
        definition.objects.pop();
        assert!(build_scene(&definition, 1).is_err());
    }

    #[test]
    fn scaled_ellipsoid_retains_rotation_and_emitter_binding() {
        let mut definition = FireSimulationDefinition::default();
        let emitter = definition.objects[0].id.clone();
        definition.objects.push(FireObject::new(
            LocalId::new("ellipsoid").unwrap(),
            "椭球碰撞体",
            FireObjectKind::Collider(FireCollider {
                shape: FireColliderShape::Ellipsoid {
                    radii: [0.25, 0.5, 1.],
                },
                scale: [2., 0.5, 1.5],
                position: [1., 2., 3.],
                rotation: [0., 0., 90.],
            }),
        ));
        definition.objects.push(FireObject::new(
            LocalId::new("force").unwrap(),
            "局部力场",
            FireObjectKind::Force(FireForce {
                field: FireForceField::Radial {
                    center: [0.; 3],
                    radius: 2.,
                    strength: 1.,
                },
                targets: Some(vec![emitter]),
            }),
        ));
        let scene = build_scene(&definition, 42).unwrap();
        assert_eq!(scene.force_targets(3), Some([1].as_slice()));
        assert_eq!(
            scene.collider(2).unwrap().analytic_shape(),
            Some(AnalyticCollider::Ellipsoid {
                radii: [0.5, 0.25, 1.5]
            })
        );
        let pose = scene.object_pose(2).unwrap();
        assert_eq!(pose.position, [1., 2., 3.]);
        assert!((pose.rotation.unwrap()[2] - 90.).abs() < 1e-5);
    }

    #[test]
    fn rotated_emission_uses_local_velocity_and_collider_pose_is_preserved() {
        let mut definition = FireSimulationDefinition::default();
        definition.objects[0].kind = FireObjectKind::Emitter(FireEmitter {
            shape: FireShape::Torus,
            velocity: Some(FireVelocity::default()),
            rotation: [0.0, 0.0, 90.0],
            ..Default::default()
        });
        definition.objects.push(FireObject::new(
            LocalId::new("ball").unwrap(),
            "碰撞球",
            FireObjectKind::Collider(FireCollider {
                shape: FireColliderShape::Sphere { radius: 0.5 },
                position: [1.0, 2.0, 3.0],
                rotation: [0.0, 45.0, 0.0],
                ..Default::default()
            }),
        ));
        let scene = build_scene(&definition, 42).unwrap();
        assert_eq!(scene.emitter_preview(1).unwrap().shape, EmitterShape::Torus);
        let velocity = scene.emitter(1).unwrap().source(false).unwrap().velocity;
        assert!((velocity[0] + 1.0).abs() < 1e-5 && velocity[1].abs() < 1e-5);
        let pose = scene.object_pose(2).unwrap();
        assert_eq!(pose.position, [1.0, 2.0, 3.0]);
        assert!((pose.rotation.unwrap()[1] - 45.0).abs() < 1e-5);
    }
}

mod collisions;
pub use collisions::{
    MAX_COLLISION_TRIANGLES, MAX_SCENE_BODIES, SceneBodies, SceneBody, SceneShape,
};
mod lighting;
mod runtime;
pub use runtime::{
    FireLayerStats, FireViewOptions, FireViewStats, MAX_SCENE_FIRE_SYSTEMS, ParticleProjection,
    SceneFireRenderer,
};
