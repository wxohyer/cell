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

            pub(super) fn write(self, d: &mut EffectAsset, selection: &ParticleSelection, $a: usize, value: f64) -> Option<()> {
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
    ColliderPosition: Collider(c) => c.position[a],
    ColliderRotation: Collider(c) => c.rotation[a],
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
