//! 同一字段只声明一次读写路径。对象类型不匹配时不提供数值或写入目标。
use super::{EffectAsset, ParticleSelection};
use cell_3d::effects::{
    FireCollider, FireColliderShape as Shape, FireEmitter, FireForce, FireForceField::*,
    FireObjectKind::*, FireSimulationDefinition,
};

impl ParticleSelection {
    pub(super) fn fire_indices(&self) -> Option<(usize, Option<usize>)> {
        match *self {
            Self::System(i) => Some((i, None)),
            Self::FireObject(i, j) => Some((i, Some(j))),
            _ => None,
        }
    }
}

macro_rules! fire_fields {
    ($sim:ident, $a:ident;
        $( $system:ident => $value:expr, )*
        ; $( $object:ident : $kind:pat => $slot:expr, )*
    ) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum FireField { $( $system, )* $( $object, )* }

        impl FireField {
            pub(super) fn read(self, d: &EffectAsset, selection: &ParticleSelection, $a: usize) -> Option<f64> {
                match self {
                    $( Self::$system => {
                        let ParticleSelection::System(system) = *selection else {return None};
                        let $sim = d.systems.get(system)?.fire()?;
                        Some(f64::from($value))
                    }, )*
                    $( Self::$object => {
                        let kind = match *selection {
                            ParticleSelection::FireObject(system, object) => &d.systems.get(system)?.fire()?.objects.get(object)?.kind,
                            ParticleSelection::Collider(i) => &d.colliders.get(i)?.kind,
                            ParticleSelection::Force(i) => &d.force_fields.get(i)?.object.kind,
                            _ => return None,
                        };
                        let $kind = kind else { return None };
                        Some(f64::from($slot))
                    } )*
                }
            }

            fn assign(self, d: &mut EffectAsset, selection: &ParticleSelection, $a: usize, value: f64) -> Option<()> {
                match self {
                    $( Self::$system => {
                        let ParticleSelection::System(system) = *selection else {return None};
                        let $sim = d.systems.get_mut(system)?.fire_mut()?;
                        $value = value as _;
                    }, )*
                    $( Self::$object => {
                        let kind = match *selection {
                            ParticleSelection::FireObject(system, object) => &mut d.systems.get_mut(system)?.fire_mut()?.objects.get_mut(object)?.kind,
                            ParticleSelection::Collider(i) => &mut d.colliders.get_mut(i)?.kind,
                            ParticleSelection::Force(i) => &mut d.force_fields.get_mut(i)?.object.kind,
                            _ => return None,
                        };
                        let $kind = kind else { return None };
                        $slot = value as _;
                    } )*
                }
                Some(())
            }
        }
    };
}

fire_fields! { s, a;
    VoxelSize => s.grid.voxel_size,
    Budget => s.grid.max_voxels,
    Cutoff => s.grid.cutoff,
    Lifespan => s.flame.lifespan,
    HeatRate => s.flame.heat_rate,
    SmokeRate => s.flame.smoke_rate,
    Expansion => s.flame.expansion_rate,
    Cooling => s.flame.cooling,
    FlameColor => s.flame.color[a],
    Brightness => s.flame.brightness,
    Opacity => s.flame.opacity,
    Temperature => s.flame.temperature,
    SootGlow => s.flame.soot_glow,
    Dissipation => s.smoke.dissipation,
    SmokeColor => s.smoke.color[a],
    Density => s.smoke.density,
    Scattering => s.smoke.scattering,
    Shadow => s.smoke.shadow_density,
    Buoyancy => s.motion.buoyancy,
    Weight => s.motion.smoke_weight,
    Damping => s.motion.damping,
    Vorticity => s.motion.vorticity,
    Ignition => s.fuel.ignition_heat,
    BurnRate => s.fuel.burn_rate,
    Intensity => s.lighting.intensity,
    Steps => s.rendering.ray_steps,
    ;
    Position: Emitter(e) => e.position[a],
    Rotation: Emitter(e) => e.rotation[a],
    Size: Emitter(e) => e.size[a],
    Radius: Emitter(e) => e.radius,
    EmissionWindow: Emitter(FireEmitter { burst_mode: false, emission_window: Some(window), .. }) => window[a],
    Flame: Emitter(e) => e.emission.flame,
    Heat: Emitter(e) => e.emission.heat,
    Smoke: Emitter(e) => e.emission.smoke,
    Fuel: Emitter(e) => e.emission.fuel,
    Direction: Emitter(FireEmitter { velocity: Some(v), .. }) => v.direction[a],
    Speed: Emitter(FireEmitter { velocity: Some(v), .. }) => v.speed,
    BurstFlame: Emitter(e) => e.burst.charge.flame,
    BurstHeat: Emitter(e) => e.burst.charge.heat,
    BurstSmoke: Emitter(e) => e.burst.charge.smoke,
    BurstFuel: Emitter(e) => e.burst.charge.fuel,
    BurstRadius: Emitter(e) => e.burst.radius,
    Outward: Emitter(e) => e.burst.outward_speed,
    Period: Emitter(e) => e.burst.variation_period,
    Variation: Emitter(e) => e.burst.variation_strength,
    WindDirection: Force(FireForce { field: Wind { direction, .. }, .. }) => direction[a],
    WindStrength: Force(FireForce { field: Wind { strength, .. }, .. }) => *strength,
    TurbulenceStrength: Force(FireForce { field: Turbulence { strength, .. }, .. }) => *strength,
    Scale: Force(FireForce { field: Turbulence { scale, .. }, .. }) => *scale,
    Center: Force(FireForce { field: Vortex { center, .. } | Radial { center, .. }, .. }) => center[a],
    Strength: Force(FireForce { field: Vortex { strength, .. } | Radial { strength, .. }, .. }) => *strength,
    ForceRadius: Force(FireForce { field: Vortex { radius, .. } | Radial { radius, .. }, .. }) => *radius,
    Axis: Force(FireForce { field: Vortex { axis, .. }, .. }) => axis[a],
    Lift: Force(FireForce { field: Vortex { lift, .. }, .. }) => *lift,
    Inward: Force(FireForce { field: Vortex { inward, .. }, .. }) => *inward,
    ColliderRadii: Collider(FireCollider { shape: Shape::Ellipsoid { radii }, .. }) => radii[a],
    ColliderSize: Collider(FireCollider { shape: Shape::Box { size }, .. }) => size[a],
    ColliderRadius: Collider(FireCollider { shape: Shape::Sphere { radius }, .. }) => *radius,
}

pub(super) fn fire_mut(
    d: &mut EffectAsset,
    index: usize,
) -> Result<&mut FireSimulationDefinition, String> {
    d.systems
        .get_mut(index)
        .and_then(|s| s.fire_mut())
        .ok_or_else(|| "请先选择烟火模拟".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RampField {
    Start,
    End,
    Color(usize),
    Brightness,
}

impl RampField {
    pub(super) fn read(self, asset: &EffectAsset, selected: &ParticleSelection) -> Option<f64> {
        let ParticleSelection::System(i) = *selected else {
            return None;
        };
        let ramp = asset.systems.get(i)?.fire()?.color_ramp.as_ref()?;
        Some(match self {
            Self::Start => ramp.window[0].into(),
            Self::End => ramp.window[1].into(),
            Self::Color(axis) => ramp.color[axis].into(),
            Self::Brightness => ramp.brightness.into(),
        })
    }

    pub(super) fn write(
        self,
        asset: &mut EffectAsset,
        selected: &ParticleSelection,
        value: f64,
    ) -> Result<bool, String> {
        let ParticleSelection::System(i) = *selected else {
            return Ok(false);
        };
        let Some(ramp) = asset
            .systems
            .get_mut(i)
            .and_then(|s| s.fire_mut()?.color_ramp.as_mut())
        else {
            return Ok(false);
        };
        match self {
            Self::Start | Self::End => {
                return write_window(
                    &mut ramp.window,
                    usize::from(self == Self::End),
                    value,
                    asset.duration_ticks,
                );
            }
            Self::Color(axis) => ramp.color[axis] = value as f32,
            Self::Brightness => ramp.brightness = value as f32,
        }
        Ok(true)
    }
}

fn write_window(
    window: &mut [u32; 2],
    axis: usize,
    value: f64,
    duration_ticks: u32,
) -> Result<bool, String> {
    let mut next = *window;
    next[axis] = value as u32;
    if next[0] >= next[1] || next[1] > duration_ticks {
        return Err(format!(
            "起点须早于终点，时间不能超出 {duration_ticks} tick。"
        ));
    }
    let changed = *window != next;
    *window = next;
    Ok(changed)
}

impl FireField {
    pub(super) fn write(
        self,
        asset: &mut EffectAsset,
        selected: &ParticleSelection,
        axis: usize,
        value: f64,
    ) -> Result<bool, String> {
        if self == Self::EmissionWindow {
            let (Some(start), Some(end)) =
                (self.read(asset, selected, 0), self.read(asset, selected, 1))
            else {
                return Ok(false);
            };
            let mut window = [start as u32, end as u32];
            if !write_window(&mut window, axis, value, asset.duration_ticks)? {
                return Ok(false);
            }
        }
        if self == Self::Budget
            && let ParticleSelection::System(i) = *selected
            && let Some(fire) = asset.systems.get(i).and_then(|s| s.fire())
            && fire.grid.brick_size == cell_3d::effects::FireBrickSize::ThirtyTwo
            && (value as u32) < 32_768
        {
            return Err("砖块尺寸 32 需要至少 32768 体素预算。".into());
        }
        if matches!(self, Self::Direction | Self::WindDirection | Self::Axis) {
            let mut dir = [0.0_f64; 3];
            for (idx, slot) in dir.iter_mut().enumerate() {
                *slot = if idx == axis {
                    value
                } else {
                    self.read(asset, selected, idx).unwrap_or(0.0)
                };
            }
            if dir.iter().all(|v| v.abs() <= 1e-6) {
                return Err("方向向量不能为零。".into());
            }
        }
        if self == Self::Radius
            && let ParticleSelection::FireObject(i, j) = *selected
            && let Some(motion) = asset
                .systems
                .get(i)
                .and_then(|s| s.fire()?.objects.get(j))
                .and_then(|o| o.motion.as_ref())
        {
            let end_radius = value as f32 * motion.end_scale;
            if !(0.01..=16.0).contains(&end_radius) {
                return Err("末端半径（半径 × 末端扩散）须在 0.01 至 16 之间。".into());
            }
        }
        Ok(self.assign(asset, selected, axis, value).is_some())
    }
}
