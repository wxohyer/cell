//! Runtime-only particle properties. Resolve the exact registered handle before reading controls.
use super::*;
use HostOperation::*;
use cell_3d::effects::{CollisionResponse, EmitterProperty, Motion};

fn number(args: &HostValues, key: &str) -> Result<f64, String> {
    match args.get(key) {
        Some(Value::Float(v)) if v.is_finite() => Ok(*v),
        _ => Err(format!("粒子操作需要有限浮点参数 {key}")),
    }
}
fn integer(args: &HostValues, key: &str) -> Result<i64, String> {
    match args.get(key) {
        Some(Value::Int(v)) => Ok(*v),
        _ => Err(format!("粒子操作需要整数参数 {key}")),
    }
}
fn seconds(tick: u32) -> f64 {
    f64::from(tick) / f64::from(TICK_RATE)
}
fn range([min, max]: [f64; 2]) -> HostValues {
    HostValues::from([
        ("min".into(), Value::Float(min)),
        ("max".into(), Value::Float(max)),
    ])
}
fn single(v: Value) -> HostValues {
    HostValues::from([("value".into(), v)])
}
const RESPONSES: [CollisionResponse; 4] = [
    CollisionResponse::Stick,
    CollisionResponse::Bounce,
    CollisionResponse::Slide,
    CollisionResponse::Destroy,
];

pub(super) fn query(
    record: &EffectOwnerRecord,
    target: RuntimeObjectHandle,
    operation: HostOperation,
    arguments: &HostValues,
) -> Result<HostValues, String> {
    let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
    let c = &record.controls;
    if target.kind == ObjectKind::EffectParticleSystem {
        let id = record
            .particle_systems
            .get(&target)
            .ok_or("粒子系统句柄无效")?;
        let system = asset
            .systems
            .iter()
            .find(|s| &s.id == id)
            .ok_or("找不到粒子系统")?;
        let particles = system.particles().ok_or("目标不是粒子系统")?;
        let ctrl = c.particle_system_control(id);
        return Ok(single(match operation {
            EffectGetParticleSystemName => Value::Text(system.name.clone()),
            EffectGetParticleSystemEnabled => {
                Value::Bool(ctrl.and_then(|p| p.enabled).unwrap_or(system.enabled))
            }
            EffectGetParticleSystemTimeScale => {
                Value::Float(ctrl.and_then(|p| p.time_scale).unwrap_or(1.))
            }
            EffectGetParticleSystemWind => Value::Vector(
                ctrl.and_then(|p| p.wind)
                    .unwrap_or(asset.wind)
                    .0
                    .map(f64::from),
            ),
            EffectGetParticleSystemEmitterCount => Value::Int(particles.emitters.len() as i64),
            EffectGetParticleSystemOverridden => Value::Bool(c.is_particle_system_overridden(id)),
            _ => return Err("无效的粒子系统查询".into()),
        }));
    }
    let id = record.emitters.get(&target).ok_or("粒子发射器句柄无效")?;
    let e = asset
        .emitters()
        .find(|e| &e.id == id)
        .ok_or("找不到粒子发射器")?;
    let value = match operation {
        EffectGetEmitterName => Value::Text(
            e.display_name
                .clone()
                .unwrap_or_else(|| id.as_str().to_owned()),
        ),
        EffectGetEmitterEnabled => Value::Bool(
            record
                .playback
                .emitter_enabled
                .get(id)
                .copied()
                .unwrap_or(true),
        ),
        EffectGetEmitterRate => Value::Float(
            record
                .playback
                .emitter_rates
                .get(id)
                .copied()
                .unwrap_or(f64::from(e.rate_per_second)),
        ),
        EffectGetEmitterSize => Value::Float(c.emitter_size_multiplier(id)),
        EffectGetEmitterSizeValue => {
            Value::Float(c.emitter_size_value(e).map_err(|e| e.to_string())?)
        }
        EffectGetEmitterTint => Value::Color(c.emitter_tint(id)),
        EffectGetEmitterIntensity => Value::Float(c.emitter_intensity(e)),
        EffectGetEmitterVelocity => {
            Value::Vector(c.emitter_velocity_override(id).unwrap_or([0.; 3]))
        }
        EffectGetEmitterOverridden => Value::Bool(c.is_emitter_overridden(id)),
        EffectGetEmitterPosition => Value::Vector(c.emitter_transform(e).translation),
        EffectGetEmitterScale => Value::Vector(c.emitter_transform(e).scale),
        EffectGetEmitterRotation => Value::Vector(
            math::core::quaternion_to_euler_xyz_f64(c.emitter_transform(e).rotation)
                .ok_or("粒子旋转无效")?
                .map(f64::to_degrees),
        ),
        EffectGetEmitterIsPath => Value::Bool(matches!(e.motion, Motion::Path { .. })),
        EffectGetEmitterSpeed => {
            if let Some(v) = c.emitter_velocity_override(id) {
                return Ok(range([v[0].hypot(v[1]).hypot(v[2]); 2]));
            }
            let Motion::Ballistic { speed, .. } = c.emitter_motion(e) else {
                return Err("路径运动没有弹道初速".into());
            };
            return Ok(range(speed));
        }
        EffectGetEmitterAcceleration => {
            let Motion::Ballistic { acceleration, .. } = c.emitter_motion(e) else {
                return Err("路径运动没有弹道加速度".into());
            };
            Value::Vector(acceleration)
        }
        EffectGetEmitterConeDegrees => {
            let Motion::Ballistic { cone_degrees, .. } = c.emitter_motion(e) else {
                return Err("路径运动没有发射锥角".into());
            };
            Value::Float(cone_degrees)
        }
        EffectGetEmitterPathRadius => {
            let Motion::Path { radius, .. } = c.emitter_motion(e) else {
                return Err("弹道运动没有路径半径".into());
            };
            Value::Float(radius)
        }
        EffectGetEmitterFriction => Value::Float(c.emitter_collision(e).friction),
        EffectGetEmitterRestitution => Value::Float(c.emitter_collision(e).restitution),
        EffectGetEmitterCollisionResponse => Value::Int(
            RESPONSES
                .iter()
                .position(|r| *r == c.emitter_collision(e).response)
                .ok_or("未知碰撞响应")? as i64,
        ),
        EffectGetEmitterLifetime => return Ok(range(c.emitter_lifetime_ticks(e).map(seconds))),
        EffectGetEmitterWindow => {
            return Ok(HostValues::from([
                ("start".into(), Value::Float(seconds(e.window[0]))),
                ("end".into(), Value::Float(seconds(e.window[1]))),
            ]));
        }
        EffectGetEmitterBurstCount => Value::Int(e.bursts.len() as i64),
        EffectGetEmitterBurst => {
            let i = usize::try_from(integer(arguments, "index")?).map_err(|_| "爆发索引无效")?;
            let burst = e.bursts.get(i).ok_or("爆发索引越界")?;
            return Ok(HostValues::from([
                ("seconds".into(), Value::Float(seconds(burst.tick))),
                ("count".into(), Value::Int(i64::from(burst.count))),
            ]));
        }
        EffectSampleEmitterAppearance => {
            let (size, color) = c
                .sample_emitter_appearance(e, number(arguments, "phase")?)
                .map_err(|e| e.to_string())?;
            return Ok(HostValues::from([
                ("size".into(), Value::Float(size)),
                ("color".into(), Value::Color(color)),
            ]));
        }
        _ => return Err("无效的粒子发射器查询".into()),
    };
    Ok(single(value))
}

pub(super) fn command(
    record: &mut EffectOwnerRecord,
    target: RuntimeObjectHandle,
    operation: HostOperation,
    arguments: &HostValues,
) -> Result<(), String> {
    let id = record.emitters.get(&target).ok_or("粒子发射器句柄无效")?;
    let asset = record.effect.as_ref().ok_or("特效资源未准备")?;
    let scalar = || number(arguments, "value");
    let vector = || expect_vec3(arguments, "value");
    let property = match operation {
        EffectSetEmitterPosition => EmitterProperty::Position(vector()?),
        EffectSetEmitterRotation => EmitterProperty::Rotation(
            math::core::quaternion_from_euler_xyz_f64(vector()?.map(f64::to_radians))
                .ok_or("粒子旋转无效")?,
        ),
        EffectSetEmitterScale => EmitterProperty::Scale(vector()?),
        EffectSetEmitterAcceleration => EmitterProperty::Acceleration(vector()?),
        EffectSetEmitterConeDegrees => EmitterProperty::ConeDegrees(scalar()?),
        EffectSetEmitterPathRadius => EmitterProperty::PathRadius(scalar()?),
        EffectSetEmitterFriction => EmitterProperty::Friction(scalar()?),
        EffectSetEmitterRestitution => EmitterProperty::Restitution(scalar()?),
        EffectSetEmitterIntensity => EmitterProperty::Intensity(scalar()?),
        EffectSetEmitterCollisionResponse => {
            let i = usize::try_from(integer(arguments, "value")?).map_err(|_| "碰撞响应无效")?;
            EmitterProperty::CollisionResponse(
                *RESPONSES.get(i).ok_or("碰撞响应必须在 0 到 3 之间")?,
            )
        }
        _ => return Err("无效的粒子发射器命令".into()),
    };
    record
        .controls
        .set_emitter_property(asset, id, property)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::effects::{Burst, ops::ParticlePreset};
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

    fn fixture(
        preset: ParticlePreset,
    ) -> (EffectOwnerRecord, RuntimeObjectHandle, RuntimeObjectHandle) {
        let mut ids = SequenceIdGenerator::new(301);
        let owner = OwnerHandle {
            run: ids.generate(),
            owner: ids.generate(),
            generation: 1,
        };
        let emitter = RuntimeObjectHandle {
            owner,
            kind: ObjectKind::EffectEmitter,
            object: ids.next_raw(),
            generation: 2,
        };
        let system = RuntimeObjectHandle {
            owner,
            kind: ObjectKind::EffectParticleSystem,
            object: ids.next_raw(),
            generation: 2,
        };
        let mut asset = preset.build("properties");
        asset.emitter_mut(0).unwrap().bursts = vec![Burst { tick: 6, count: 9 }];
        let mut r = EffectOwnerRecord::default();
        r.emitters
            .insert(emitter, asset.emitter(0).unwrap().id.clone());
        r.particle_systems
            .insert(system, asset.systems[0].id.clone());
        r.effect = Some(Arc::new(asset));
        r.reset();
        (r, emitter, system)
    }
    #[test]
    fn typed_queries_follow_changes_and_reject_stale_targets() {
        let (mut r, e, s) = fixture(ParticlePreset::Fountain);
        let empty = HostValues::new();
        for (set, get, v) in [
            (
                EffectSetEmitterPosition,
                EffectGetEmitterPosition,
                Value::Vector([1., 2., 3.]),
            ),
            (
                EffectSetEmitterScale,
                EffectGetEmitterScale,
                Value::Vector([3., 2., 1.]),
            ),
            (
                EffectSetEmitterAcceleration,
                EffectGetEmitterAcceleration,
                Value::Vector([0., -7., 0.]),
            ),
            (
                EffectSetEmitterConeDegrees,
                EffectGetEmitterConeDegrees,
                Value::Float(12.),
            ),
            (
                EffectSetEmitterRestitution,
                EffectGetEmitterRestitution,
                Value::Float(0.75),
            ),
            (
                EffectSetEmitterFriction,
                EffectGetEmitterFriction,
                Value::Float(0.25),
            ),
            (
                EffectSetEmitterCollisionResponse,
                EffectGetEmitterCollisionResponse,
                Value::Int(2),
            ),
            (
                EffectSetEmitterIntensity,
                EffectGetEmitterIntensity,
                Value::Float(5.),
            ),
        ] {
            command(&mut r, e, set, &single(v.clone())).unwrap();
            assert_eq!(query(&r, e, get, &empty).unwrap(), single(v));
        }
        command(
            &mut r,
            e,
            EffectSetEmitterRotation,
            &single(Value::Vector([15., 25., 30.])),
        )
        .unwrap();
        let Value::Vector(rot) = query(&r, e, EffectGetEmitterRotation, &empty).unwrap()["value"]
        else {
            panic!()
        };
        assert!(
            rot.into_iter()
                .zip([15., 25., 30.])
                .all(|(a, b)| (a - b).abs() < 1e-8)
        );
        assert!(
            command(
                &mut r,
                e,
                EffectSetEmitterCollisionResponse,
                &single(Value::Int(4))
            )
            .is_err()
        );
        let stale = RuntimeObjectHandle { generation: 1, ..e };
        assert!(
            command(
                &mut r,
                stale,
                EffectSetEmitterIntensity,
                &single(Value::Float(0.))
            )
            .is_err()
        );
        assert!(query(&r, stale, EffectGetEmitterEnabled, &empty).is_err());
        assert!(query(&r, s, EffectGetEmitterEnabled, &empty).is_err());
        let asset = r.effect.as_ref().unwrap();
        let id = &asset.systems[0].id;
        r.controls
            .set_particle_system_wind(asset, id, [1., 2., 3.])
            .unwrap();
        assert_eq!(
            query(&r, s, EffectGetParticleSystemWind, &empty).unwrap(),
            single(Value::Vector([1., 2., 3.]))
        );
        r.controls
            .set_particle_system_time_scale(asset, id, 2.)
            .unwrap();
        assert_eq!(
            query(&r, s, EffectGetParticleSystemTimeScale, &empty).unwrap(),
            single(Value::Float(2.))
        );
        r.reset();
        assert_eq!(
            query(&r, e, EffectGetEmitterOverridden, &empty).unwrap(),
            single(Value::Bool(false))
        );
        assert_eq!(
            query(&r, s, EffectGetParticleSystemOverridden, &empty).unwrap(),
            single(Value::Bool(false))
        );
    }
    #[test]
    fn path_and_indexed_queries_are_bounded() {
        let (mut r, e, _) = fixture(ParticlePreset::MagicOrbit);
        command(
            &mut r,
            e,
            EffectSetEmitterPathRadius,
            &single(Value::Float(0.3)),
        )
        .unwrap();
        assert_eq!(
            query(&r, e, EffectGetEmitterPathRadius, &HostValues::new()).unwrap(),
            single(Value::Float(0.3))
        );
        let burst = |index| {
            query(
                &r,
                e,
                EffectGetEmitterBurst,
                &HostValues::from([("index".into(), Value::Int(index))]),
            )
        };
        assert_eq!(burst(0).unwrap()["count"], Value::Int(9));
        assert_eq!(burst(0).unwrap()["seconds"], Value::Float(0.05));
        for i in [-1, 1, i64::MAX] {
            assert!(burst(i).is_err())
        }
        let appearance = |phase| {
            query(
                &r,
                e,
                EffectSampleEmitterAppearance,
                &HostValues::from([("phase".into(), Value::Float(phase))]),
            )
        };
        assert!(matches!(appearance(0.5).unwrap()["color"], Value::Color(_)));
        assert!(appearance(2.).is_err());
    }
}
