//! Read and write owner-local fire properties through typed Blueprint pins.
use super::*;
use HostOperation::*;
use cell_3d::effects::{
    FireBrickSize, FireEmitterProperty, FireGridDivisor, FireReconstructionFilter, FireShape,
    FireSimulationProperty,
};

pub(super) fn command(
    record: &mut EffectOwnerRecord,
    target: RuntimeObjectHandle,
    operation: HostOperation,
    arguments: &HostValues,
) -> Result<(), String> {
    let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
    let float = || match arguments.get("value") {
        Some(Value::Float(value)) if value.is_finite() => Ok(*value as f32),
        _ => Err("烟火属性需要有限浮点数"),
    };
    let boolean = || match arguments.get("value") {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("烟火属性需要布尔值"),
    };
    if let Some(id) = record.fire_simulations.get(&target) {
        let property = match operation {
            EffectSetFireSimulationHeatRate => FireSimulationProperty::HeatRate(float()?),
            EffectSetFireSimulationOpacity => FireSimulationProperty::Opacity(float()?),
            EffectSetFireSimulationTemperature => FireSimulationProperty::Temperature(float()?),
            EffectSetFireSimulationSootGlow => FireSimulationProperty::SootGlow(float()?),
            EffectSetFireSimulationScattering => FireSimulationProperty::Scattering(float()?),
            EffectSetFireSimulationShadowDensity => FireSimulationProperty::ShadowDensity(float()?),
            EffectSetFireSimulationSmokeWeight => FireSimulationProperty::SmokeWeight(float()?),
            EffectSetFireSimulationDamping => FireSimulationProperty::Damping(float()?),
            EffectSetFireSimulationFuelEnabled => FireSimulationProperty::FuelEnabled(boolean()?),
            EffectSetFireSimulationIgnitionHeat => FireSimulationProperty::IgnitionHeat(float()?),
            EffectSetFireSimulationBurnRate => FireSimulationProperty::BurnRate(float()?),
            EffectSetFireSimulationIlluminateScene => {
                FireSimulationProperty::IlluminateScene(boolean()?)
            }
            _ => return Err("无效的烟火模拟属性".into()),
        };
        record
            .controls
            .set_fire_simulation_property(asset, id, property)
            .map_err(|e| e.to_string())
    } else {
        let (id, obj) = record
            .fire_emitters
            .get(&target)
            .ok_or("无效的烟火发射器")?;
        let property = match operation {
            EffectSetFireEmitterPosition => {
                FireEmitterProperty::Position(expect_vec3(arguments, "value")?.map(|v| v as f32))
            }
            EffectSetFireEmitterRotation => {
                FireEmitterProperty::Rotation(expect_vec3(arguments, "value")?.map(|v| v as f32))
            }
            EffectSetFireEmitterRadius => FireEmitterProperty::Radius(float()?),
            EffectSetFireEmitterSize => {
                FireEmitterProperty::Size(expect_vec3(arguments, "value")?.map(|v| v as f32))
            }
            EffectSetFireEmitterPathProgress => {
                let Some(Value::Float(value)) = arguments.get("value") else {
                    return Err("发射器路径进度需要浮点参数 value".into());
                };
                if !(0.0..=1.0).contains(value) {
                    return Err("发射器路径进度必须在 0 到 1 之间".into());
                }
                return record
                    .controls
                    .set_fire_emitter_path_progress(asset, id, obj, *value as f32)
                    .map_err(|e| e.to_string());
            }
            EffectSetFireEmitterFlameRate => FireEmitterProperty::FlameRate(float()?),
            _ => return Err("无效的烟火发射器属性".into()),
        };
        record
            .controls
            .set_fire_emitter_property(asset, id, obj, property)
            .map_err(|e| e.to_string())
    }
}

fn opaque([r, g, b]: [f32; 3]) -> Value {
    Value::Color([r, g, b, 1.])
}

fn divisor(v: FireGridDivisor) -> i64 {
    match v {
        FireGridDivisor::Full => 1,
        FireGridDivisor::Half => 2,
        FireGridDivisor::Quarter => 4,
    }
}

pub(super) fn query(
    record: &EffectOwnerRecord,
    target: RuntimeObjectHandle,
    operation: HostOperation,
) -> Result<HostValues, String> {
    let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
    let emitter = record.fire_emitters.get(&target);
    let id = record
        .fire_simulations
        .get(&target)
        .or_else(|| emitter.map(|(id, _)| id))
        .ok_or("无效的烟火目标")?;
    let (enabled, wind, d) = record
        .controls
        .fire_properties(asset, id, record.time()?)
        .map_err(|e| e.to_string())?;
    if let Some((_, object)) = emitter {
        let obj = d
            .objects
            .iter()
            .find(|o| &o.id == object)
            .ok_or("烟火发射器不存在")?;
        let FireObjectKind::Emitter(em) = &obj.kind else {
            return Err("不是烟火发射器".into());
        };
        match operation {
            EffectGetFireEmitterState => Ok(HostValues::from([
                ("name".into(), Value::Text(obj.name.clone())),
                ("enabled".into(), Value::Bool(obj.enabled)),
                (
                    "overridden".into(),
                    Value::Bool(record.controls.is_fire_emitter_overridden(id, object)),
                ),
                ("burst_mode".into(), Value::Bool(em.burst_mode)),
                (
                    "has_window".into(),
                    Value::Bool(em.emission_window.is_some()),
                ),
                (
                    "start_tick".into(),
                    Value::Int(i64::from(
                        em.emission_window.unwrap_or([0, asset.duration_ticks])[0],
                    )),
                ),
                (
                    "end_tick".into(),
                    Value::Int(i64::from(
                        em.emission_window.unwrap_or([0, asset.duration_ticks])[1],
                    )),
                ),
            ])),
            EffectGetFireEmitterShape => Ok(HostValues::from([
                (
                    "shape".into(),
                    Value::Text(
                        match em.shape {
                            FireShape::Sphere => "sphere",
                            FireShape::Box => "box",
                            FireShape::Disk => "disk",
                            FireShape::Torus => "torus",
                        }
                        .into(),
                    ),
                ),
                ("position".into(), Value::Vector(em.position.map(f64::from))),
                ("rotation".into(), Value::Vector(em.rotation.map(f64::from))),
                ("radius".into(), Value::Float(f64::from(em.radius))),
                ("size".into(), Value::Vector(em.size.map(f64::from))),
            ])),
            EffectGetFireEmitterEmission => Ok(HostValues::from([
                ("flame".into(), Value::Float(f64::from(em.emission.flame))),
                ("heat".into(), Value::Float(f64::from(em.emission.heat))),
                ("smoke".into(), Value::Float(f64::from(em.emission.smoke))),
                ("fuel".into(), Value::Float(f64::from(em.emission.fuel))),
                (
                    "velocity".into(),
                    Value::Vector(
                        em.velocity
                            .map_or([0.; 3], |v| v.direction.map(|x| x * v.speed))
                            .map(f64::from),
                    ),
                ),
            ])),
            EffectGetFireEmitterBurst => Ok(HostValues::from([
                ("radius".into(), Value::Float(f64::from(em.burst.radius))),
                (
                    "flame".into(),
                    Value::Float(f64::from(em.burst.charge.flame)),
                ),
                ("heat".into(), Value::Float(f64::from(em.burst.charge.heat))),
                (
                    "smoke".into(),
                    Value::Float(f64::from(em.burst.charge.smoke)),
                ),
                ("fuel".into(), Value::Float(f64::from(em.burst.charge.fuel))),
                (
                    "outward_speed".into(),
                    Value::Float(f64::from(em.burst.outward_speed)),
                ),
                (
                    "variation_period".into(),
                    Value::Float(f64::from(em.burst.variation_period)),
                ),
                (
                    "variation_strength".into(),
                    Value::Float(f64::from(em.burst.variation_strength)),
                ),
            ])),
            _ => Err("无效的烟火发射器查询".into()),
        }
    } else {
        match operation {
            EffectGetFireSimulationState => Ok(HostValues::from([
                (
                    "name".into(),
                    Value::Text(
                        asset
                            .systems
                            .iter()
                            .find(|s| &s.id == id)
                            .ok_or("烟火系统不存在")?
                            .name
                            .clone(),
                    ),
                ),
                ("enabled".into(), Value::Bool(enabled)),
                ("wind".into(), Value::Vector(wind.0.map(f64::from))),
                (
                    "overridden".into(),
                    Value::Bool(record.controls.is_fire_simulation_overridden(id)),
                ),
                (
                    "emitter_count".into(),
                    Value::Int(
                        d.objects
                            .iter()
                            .filter(|o| matches!(o.kind, FireObjectKind::Emitter(_)))
                            .count() as i64,
                    ),
                ),
            ])),
            EffectGetFireSimulationFlame => Ok(HostValues::from([
                ("color".into(), opaque(d.flame.color)),
                (
                    "brightness".into(),
                    Value::Float(f64::from(d.flame.brightness)),
                ),
                ("lifespan".into(), Value::Float(f64::from(d.flame.lifespan))),
                (
                    "heat_rate".into(),
                    Value::Float(f64::from(d.flame.heat_rate)),
                ),
                (
                    "smoke_rate".into(),
                    Value::Float(f64::from(d.flame.smoke_rate)),
                ),
                (
                    "expansion_rate".into(),
                    Value::Float(f64::from(d.flame.expansion_rate)),
                ),
                ("cooling".into(), Value::Float(f64::from(d.flame.cooling))),
                ("opacity".into(), Value::Float(f64::from(d.flame.opacity))),
                (
                    "temperature".into(),
                    Value::Float(f64::from(d.flame.temperature)),
                ),
                (
                    "soot_glow".into(),
                    Value::Float(f64::from(d.flame.soot_glow)),
                ),
            ])),
            EffectGetFireSimulationSmoke => Ok(HostValues::from([
                ("color".into(), opaque(d.smoke.color)),
                ("density".into(), Value::Float(f64::from(d.smoke.density))),
                (
                    "dissipation".into(),
                    Value::Float(f64::from(d.smoke.dissipation)),
                ),
                (
                    "scattering".into(),
                    Value::Float(f64::from(d.smoke.scattering)),
                ),
                (
                    "shadow_density".into(),
                    Value::Float(f64::from(d.smoke.shadow_density)),
                ),
            ])),
            EffectGetFireSimulationMotion => Ok(HostValues::from([
                (
                    "buoyancy".into(),
                    Value::Float(f64::from(d.motion.buoyancy)),
                ),
                (
                    "smoke_weight".into(),
                    Value::Float(f64::from(d.motion.smoke_weight)),
                ),
                ("damping".into(), Value::Float(f64::from(d.motion.damping))),
                (
                    "vorticity".into(),
                    Value::Float(f64::from(d.motion.vorticity)),
                ),
            ])),
            EffectGetFireSimulationFuel => Ok(HostValues::from([
                ("enabled".into(), Value::Bool(d.fuel.enabled)),
                (
                    "ignition_heat".into(),
                    Value::Float(f64::from(d.fuel.ignition_heat)),
                ),
                (
                    "burn_rate".into(),
                    Value::Float(f64::from(d.fuel.burn_rate)),
                ),
            ])),
            EffectGetFireSimulationLighting => Ok(HostValues::from([
                (
                    "illuminate_scene".into(),
                    Value::Bool(d.lighting.illuminate_scene),
                ),
                (
                    "intensity".into(),
                    Value::Float(f64::from(d.lighting.intensity)),
                ),
            ])),
            EffectGetFireSimulationGrid => Ok(HostValues::from([
                (
                    "voxel_size".into(),
                    Value::Float(f64::from(d.grid.voxel_size)),
                ),
                (
                    "brick_size".into(),
                    Value::Int(match d.grid.brick_size {
                        FireBrickSize::Eight => 8,
                        FireBrickSize::Sixteen => 16,
                        FireBrickSize::ThirtyTwo => 32,
                    }),
                ),
                (
                    "velocity_divisor".into(),
                    Value::Int(divisor(d.grid.velocity_divisor)),
                ),
                (
                    "smoke_divisor".into(),
                    Value::Int(divisor(d.grid.smoke_divisor)),
                ),
                (
                    "scalar_correction".into(),
                    Value::Bool(d.grid.scalar_correction),
                ),
                (
                    "max_voxels".into(),
                    Value::Int(i64::from(d.grid.max_voxels)),
                ),
                ("cutoff".into(), Value::Float(f64::from(d.grid.cutoff))),
                ("ground".into(), Value::Bool(d.grid.ground)),
            ])),
            EffectGetFireSimulationRendering => Ok(HostValues::from([
                (
                    "lighting_divisor".into(),
                    Value::Int(divisor(d.rendering.lighting_divisor)),
                ),
                (
                    "filter".into(),
                    Value::Text(
                        match d.rendering.filter {
                            FireReconstructionFilter::Trilinear => "trilinear",
                            FireReconstructionFilter::Quadratic => "quadratic",
                            FireReconstructionFilter::Cubic => "cubic",
                        }
                        .into(),
                    ),
                ),
                (
                    "ray_steps".into(),
                    Value::Int(i64::from(d.rendering.ray_steps)),
                ),
                (
                    "half_resolution".into(),
                    Value::Bool(d.rendering.half_resolution),
                ),
            ])),
            _ => Err("无效的烟火模拟查询".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::effects::ops::{ParticlePreset, SystemTemplate, add_system};
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn fire_color_pins_connect_to_color_tracks() {
        let specs = builtin_operation_specs();
        for op in [
            EffectSetFireSimulationFlameColor,
            EffectSetFireSimulationSmokeColor,
        ] {
            let spec = specs.iter().find(|s| s.operation == op).unwrap();
            assert_eq!(spec.inputs[1].ty, blueprint::ValueType::Color);
        }
        assert_eq!(opaque([0., 0.5, 1.]), Value::Color([0., 0.5, 1., 1.]));
    }

    fn fixture() -> (EffectOwnerRecord, RuntimeObjectHandle, RuntimeObjectHandle) {
        let mut ids = SequenceIdGenerator::new(177_000_000);
        let owner = OwnerHandle {
            run: ids.generate(),
            owner: ids.generate(),
            generation: 1,
        };
        let simulation = RuntimeObjectHandle {
            owner,
            kind: ObjectKind::EffectFireSimulation,
            object: ids.next_raw(),
            generation: 1,
        };
        let emitter = RuntimeObjectHandle {
            kind: ObjectKind::EffectFireEmitter,
            object: ids.next_raw(),
            ..simulation
        };
        let mut asset = ParticlePreset::Fountain.build("Test");
        let index = add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        let system = &asset.systems[index];
        let id = system.id.clone();
        let object = system
            .fire()
            .unwrap()
            .objects
            .iter()
            .find(|o| matches!(o.kind, FireObjectKind::Emitter(_)))
            .unwrap()
            .id
            .clone();
        let mut record = EffectOwnerRecord::default();
        record.fire_simulations.insert(simulation, id.clone());
        record.fire_emitters.insert(emitter, (id.clone(), object));
        record.effect = Some(Arc::new(asset));
        (record, simulation, emitter)
    }

    #[test]
    fn path_progress_requires_a_bound_emitter_and_checks_range_before_narrowing() {
        use cell_3d::effects::{FirePathMotion, ops::add_scene_path};
        let (mut record, simulation, emitter) = fixture();
        let set = |record: &mut EffectOwnerRecord, target, value| {
            command(
                record,
                target,
                EffectSetFireEmitterPathProgress,
                &HostValues::from([("value".into(), Value::Float(value))]),
            )
        };
        assert!(set(&mut record, simulation, 0.5).is_err());
        assert!(set(&mut record, emitter, 0.5).is_err());
        let (system, object) = record.fire_emitters[&emitter].clone();
        let asset = Arc::make_mut(record.effect.as_mut().unwrap());
        let index = add_scene_path(asset, false).unwrap();
        let motion = FirePathMotion {
            path: asset.paths[index].id.clone(),
            window: [0, asset.duration_ticks],
            progress: Vec::new(),
            end_scale: 1.,
        };
        let fire = asset
            .systems
            .iter_mut()
            .find(|s| s.id == system)
            .unwrap()
            .fire_mut()
            .unwrap();
        fire.objects
            .iter_mut()
            .find(|o| o.id == object)
            .unwrap()
            .motion = Some(motion);
        for value in [f64::NAN, f64::INFINITY, -0.01, 1. + f64::EPSILON] {
            assert!(set(&mut record, emitter, value).is_err());
        }
        assert!(!record.controls.is_fire_emitter_overridden(&system, &object));
        for value in [0., 0.5, 1.] {
            set(&mut record, emitter, value).unwrap();
            assert!(record.controls.is_fire_emitter_overridden(&system, &object));
        }
    }

    #[test]
    fn fire_queries_follow_live_controls_and_match_all_declared_outputs() {
        let (mut record, simulation, emitter) = fixture();
        let id = record.fire_simulations[&simulation].clone();
        let read = |record: &EffectOwnerRecord, target, op| query(record, target, op).unwrap();
        let write = |record: &mut EffectOwnerRecord, target, op, value| {
            command(
                record,
                target,
                op,
                &HostValues::from([("value".into(), value)]),
            )
        };
        let authored = read(&record, simulation, EffectGetFireSimulationFlame);
        write(
            &mut record,
            simulation,
            EffectSetFireSimulationTemperature,
            Value::Float(2700.),
        )
        .unwrap();
        assert!(
            write(
                &mut record,
                simulation,
                EffectSetFireSimulationTemperature,
                Value::Float(200.)
            )
            .is_err()
        );
        assert_eq!(
            read(&record, simulation, EffectGetFireSimulationFlame)["temperature"],
            Value::Float(2700.)
        );
        write(
            &mut record,
            emitter,
            EffectSetFireEmitterPosition,
            Value::Vector([2., 3., 4.]),
        )
        .unwrap();
        assert_eq!(
            read(&record, emitter, EffectGetFireEmitterShape)["position"],
            Value::Vector([2., 3., 4.])
        );
        assert!(query(&record, emitter, EffectGetFireSimulationFlame).is_err());
        assert!(query(&record, simulation, EffectGetFireEmitterShape).is_err());
        for spec in builtin_operation_specs()
            .into_iter()
            .filter(|s| s.kind == blueprint::HostOperationKind::Query)
        {
            let target = match spec.inputs.first().and_then(|p| p.object_kind) {
                Some(ObjectKind::EffectFireSimulation) => simulation,
                Some(ObjectKind::EffectFireEmitter) => emitter,
                _ => continue,
            };
            let values = read(&record, target, spec.operation);
            assert_eq!(values.len(), spec.outputs.len());
            for pin in spec.outputs {
                assert_eq!(
                    values[&pin.name].value_type(),
                    pin.ty,
                    "{:?}",
                    spec.operation
                );
            }
        }
        record
            .controls
            .clear_fire_simulation_overrides(record.effect.as_ref().unwrap(), &id)
            .unwrap();
        assert_eq!(
            read(&record, simulation, EffectGetFireSimulationFlame),
            authored
        );
    }
}
