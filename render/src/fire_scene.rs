//! 将已授权的烟火作者定义投影为求解器配置。运行时句柄只在当前场景内有效。
use cell_3d::asset::LocalId;
use cell_3d::effects::{
    EffectWind, FireBrickSize, FireColliderShape, FireEmission, FireEmitter, FireForceField,
    FireGridDivisor, FireObjectKind, FirePathSampler, FireReconstructionFilter, FireShape,
    FireSimulationDefinition,
};
use cell_fire::{
    engine::{
        fuel::FuelSettings,
        pool_layout::{BrickSize, GridDivisor},
    },
    library::{
        fire_simulation::{FIXED_DT, FireSimulation, SceneBoundary},
        handles::{
            AnalyticCollider, Collider, EmitterPreview, EmitterShape, ObjectId, RigidTransform,
        },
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
    build_scene_with_paths(definition, seed, emission_on, wind, &Default::default())
        .map(|(scene, _)| scene)
}

/// Handles belong to a particular solver configuration. Never infer them from
/// row indices: disabled objects, bursts and colliders change allocation order.
#[derive(Default)]
pub struct FirePathBindings {
    bursts: Vec<(LocalId, ObjectId)>,
    moving: Vec<(LocalId, ObjectId)>,
    only_moving: bool,
    solids: Vec<(LocalId, Collider, [f32; 3], [f32; 3])>,
    last_poses: std::cell::RefCell<BTreeMap<ObjectId, ([f32; 3], f32)>>,
}

impl FirePathBindings {
    /// Restoring a solver configuration discards pending impulses. Emit just
    /// newly enabled burst sources, preserving the field and existing sources.
    pub fn trigger_new_bursts(
        &self,
        previous: &Self,
        scene: &mut FireSimulation,
    ) -> Result<(), String> {
        for (source, handle) in &self.bursts {
            if !previous.bursts.iter().any(|(id, _)| id == source) {
                scene
                    .trigger_emitter_burst(*handle)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn only_moving(&self) -> bool {
        self.only_moving
    }

    pub fn clear_sweeps(&self, scene: &mut FireSimulation) {
        self.last_poses.borrow_mut().clear();
        scene.clear_emitter_sweeps();
    }

    /// 收集当前所有启用且配置了开场拖尾的移动发射器历史轨迹段。
    pub fn collect_initial_trail(
        &self,
        scene: &FireSimulation,
        sampler: &FirePathSampler,
        elapsed_steps: u64,
    ) -> (Vec<cell_fire::library::handles::TrailSegment>, u32) {
        let trailing_emitters: Vec<_> = self
            .moving
            .iter()
            .filter_map(|(object, id)| {
                let trail = sampler.initial_trail(object)?;
                let preview = scene.emitter_preview(*id)?;
                if preview.burst_mode {
                    return None;
                }
                Some((object, preview, trail))
            })
            .collect();
        if trailing_emitters.is_empty() {
            return (Vec::new(), 0);
        }
        let per_emitter_max = (cell_fire::library::handles::MAX_TRAIL_SEGMENTS
            / trailing_emitters.len())
        .max(4);
        let mut segments = Vec::new();
        let mut max_relax = 0_u32;
        for (object, preview, trail) in trailing_emitters {
            max_relax = max_relax.max(trail.relax_steps);
            let samples =
                sampler.sample_trail_history(object, elapsed_steps, trail, per_emitter_max);
            for sample in samples {
                segments.push(cell_fire::library::handles::TrailSegment {
                    start: sample.start,
                    end: sample.end,
                    start_radius: sample.start_radius,
                    end_radius: sample.end_radius,
                    start_age: sample.start_age,
                    end_age: sample.end_age,
                    emission: preview.options.emission,
                    velocity: sample.velocity,
                    spread_rate: trail.spread_rate,
                    turbulence: trail.turbulence,
                });
            }
        }
        (segments, max_relax)
    }

    /// Pass animated solids once, as kinematic boundaries, never as duplicate static masks.
    pub fn append_boundaries(
        &mut self,
        sampler: &FirePathSampler,
        elapsed: Option<u64>,
        grid: SimulationGrid,
        out: &mut Vec<SceneBoundary>,
    ) -> Result<(), String> {
        if out.len() + self.solids.len() > 32 {
            return Err("动态碰撞体超出烟火边界预算".into());
        }
        for (id, solid, base, rotation) in &mut self.solids {
            let point = |step| {
                sampler
                    .sample(id, step)
                    .map(|s| s.0)
                    .ok_or("烟火碰撞体缺少运动轨迹")
            };
            let step = elapsed.unwrap_or(0);
            let origin = point(0)?;
            let here = point(step)?;
            let next = point(if elapsed.is_some() {
                step.saturating_add(1)
            } else {
                step
            })?;
            let pos = std::array::from_fn(|i| base[i] + next[i] - origin[i]);
            let velocity = std::array::from_fn(|i| (next[i] - here[i]) / FIXED_DT as f32);
            solid.set_transform(
                RigidTransform::euler_xyz(pos, *rotation).map_err(|e| e.to_string())?,
            );
            out.push(
                SceneBoundary::new(solid, grid.voxel_size)
                    .and_then(|b| b.with_velocity(velocity, [0.; 3]))
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(())
    }

    /// Apply the left endpoint of one 60 Hz interval. None is pre-roll:
    /// stationary sources can warm the volume, moving sources stay off.
    pub fn configure_step(
        &self,
        scene: &mut FireSimulation,
        sampler: &FirePathSampler,
        elapsed: Option<u64>,
        ignition: bool,
    ) -> Result<(), String> {
        self.configure_between(scene, sampler, elapsed, ignition, None)
    }

    fn configure_between(
        &self,
        scene: &mut FireSimulation,
        sampler: &FirePathSampler,
        elapsed: Option<u64>,
        ignition: bool,
        previous: Option<(&FirePathSampler, f64)>,
    ) -> Result<(), String> {
        let step = elapsed.map_or(0, |step| step.saturating_add(1));
        if let Some((color, brightness)) = sampler.appearance(step) {
            let mut options = scene.options();
            options.flame.color = color;
            options.flame.brightness = brightness;
            scene.configure(options).map_err(|e| e.to_string())?;
        }
        for (object, id) in &self.moving {
            let at = elapsed.unwrap_or_default();
            let (position, radius, active) = match previous {
                Some((start, alpha)) => sampler.sample_between(start, object, at, alpha),
                None => sampler.sample(object, at),
            }
            .ok_or("烟火路径采样与当前发射器不匹配")?;
            // Keep the current effective emission and velocity, including Blueprint overrides.
            let mut source = scene.emitter_preview(*id).ok_or("烟火路径发射器不存在")?;
            let active_now = ignition && elapsed.is_some() && active;
            source.position = position;
            source.options.radius = radius;
            source.options.active = active_now;
            scene
                .configure_emitter_preview(*id, source)
                .map_err(|e| e.to_string())?;
            let mut last_poses = self.last_poses.borrow_mut();
            if active_now {
                let sweep = last_poses
                    .get(id)
                    .copied()
                    .filter(|&(prev_pos, prev_radius)| {
                        let dist = (0..3)
                            .map(|axis| (position[axis] - prev_pos[axis]).powi(2))
                            .sum::<f32>()
                            .sqrt();
                        let max_jump = (radius.max(prev_radius) * 16.0).max(6.0);
                        dist > 1e-4 && dist <= max_jump
                    });
                scene
                    .set_emitter_sweep_previous(*id, sweep)
                    .map_err(|e| e.to_string())?;
                last_poses.insert(*id, (position, radius));
            } else {
                last_poses.remove(id);
                scene
                    .set_emitter_sweep_previous(*id, None)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

pub fn build_scene_with_paths(
    definition: &FireSimulationDefinition,
    seed: u32,
    emission_on: bool,
    wind: EffectWind,
    sampler: &FirePathSampler,
) -> Result<(FireSimulation, FirePathBindings), String> {
    definition.validate().map_err(|e| e.to_string())?;
    let mut scene = FireSimulation::new(grid(definition, seed), options(definition))
        .map_err(|e| e.to_string())?;
    let mut emitters = BTreeMap::new();
    let mut paths = FirePathBindings::default();
    let mut has_stationary = false;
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
                    paths.bursts.push((object.id.clone(), id));
                    scene.trigger_emitter_burst(id).map_err(|e| e.to_string())?;
                }
                if !preview.burst_mode {
                    emitters.insert(&object.id, id);
                }
                if object.motion.is_some() || value.emission_window.is_some() {
                    paths.moving.push((object.id.clone(), id));
                } else {
                    has_stationary = true;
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
                if object.motion.is_some() {
                    paths.solids.push((
                        object.id.clone(),
                        collider,
                        value.position,
                        value.rotation,
                    ));
                } else {
                    scene.add_collider(collider).map_err(|e| e.to_string())?;
                }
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
    paths.only_moving = !has_stationary && !paths.moving.is_empty();
    paths.configure_step(&mut scene, sampler, Some(0), emission_on)?;
    Ok((scene, paths))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        asset::LocalId,
        effects::{FireCollider, FireForce, FireObject, FirePreset, FireVelocity},
    };

    #[test]
    fn moving_fire_source_follows_fixed_steps_and_keeps_live_emission() {
        use cell_3d::effects::{FirePathMotion, PlayMode, ops};

        let mut asset = ops::ParticlePreset::Fountain.build("moving");
        asset.duration_ticks = 480;
        asset.play_mode = PlayMode::Periodic;
        let path = ops::add_scene_path(&mut asset, false).unwrap();
        let mut definition = FireSimulationDefinition::default();
        definition.objects[0].kind = FireObjectKind::Emitter(FireEmitter {
            shape: FireShape::Sphere,
            radius: 0.3,
            ..Default::default()
        });
        definition.objects[0].motion = Some(FirePathMotion {
            path: asset.paths[path].id.clone(),
            window: [4, 12],
            progress: Vec::new(),
            end_scale: 0.5,
            initial_trail: None,
        });
        let mut disabled = definition.objects[0].clone();
        disabled.id = LocalId::new("disabled").unwrap();
        disabled.enabled = false;
        definition.objects.insert(0, disabled);
        definition.objects.insert(
            0,
            FireObject::new(
                LocalId::new("wall").unwrap(),
                "碰撞体",
                FireObjectKind::Collider(FireCollider::default()),
            ),
        );
        let sampler = FirePathSampler::new(&asset, &definition);
        let (mut scene, paths) =
            build_scene_with_paths(&definition, 1, true, EffectWind::default(), &sampler).unwrap();
        assert!(paths.only_moving());
        assert_eq!(paths.moving.len(), 1);
        assert!(!scene.emitter_preview(2).unwrap().options.active);
        let mut source = scene.emitter_preview(2).unwrap();
        source.options.emission.heat = 2.;
        scene.configure_emitter_preview(2, source).unwrap();
        let mut sample = |step, ignition| {
            paths
                .configure_step(&mut scene, &sampler, step, ignition)
                .unwrap();
            scene.emitter_preview(2).unwrap()
        };
        let start = sample(Some(2), true);
        assert!(start.options.active);
        assert_eq!(start.options.radius, 0.3);
        let mid = sample(Some(4), true);
        assert!(mid.options.active);
        assert_ne!(mid.position, start.position);
        assert!((mid.options.radius - 0.225).abs() < 1e-6);
        assert_eq!(mid.options.emission.heat, 2.);
        assert!(!sample(Some(6), true).options.active);
        assert!(!sample(Some(4), false).options.active);
        let wrapped = sample(Some(244), true);
        assert!(wrapped.options.active);
        assert_eq!(wrapped.position, mid.position);
        assert_eq!(wrapped.options.radius, mid.options.radius);
        assert_eq!(wrapped.shape, EmitterShape::Sphere);

        let mut disk = definition.objects[2].clone();
        disk.id = LocalId::new("disk").unwrap();
        let FireObjectKind::Emitter(source) = &mut disk.kind else {
            unreachable!()
        };
        source.shape = FireShape::Disk;
        definition.objects.push(disk);
        let sampler = FirePathSampler::new(&asset, &definition);
        let (mut scene, paths) =
            build_scene_with_paths(&definition, 1, true, EffectWind::default(), &sampler).unwrap();
        paths
            .configure_step(&mut scene, &sampler, Some(4), true)
            .unwrap();
        let disk = scene.emitter_preview(paths.moving[1].1).unwrap();
        assert_eq!(disk.shape, EmitterShape::Disk);
        assert_eq!(disk.position, mid.position);
        assert_eq!(disk.options.radius, mid.options.radius);
    }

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
pub use lighting::FirePreviewLighting;
mod runtime;
pub use runtime::{
    FireLayerStats, FireViewOptions, FireViewStats, MAX_SCENE_FIRE_SYSTEMS, ParticleProjection,
    SceneFireRenderer,
};
