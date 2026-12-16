//! Typed runtime changes and the common projection for drawing and property reads.
use super::*;
#[derive(Clone, Copy, Debug)]
pub enum FireSimulationProperty {
    HeatRate(f32),
    Opacity(f32),
    Temperature(f32),
    SootGlow(f32),
    Scattering(f32),
    ShadowDensity(f32),
    SmokeWeight(f32),
    Damping(f32),
    FuelEnabled(bool),
    IgnitionHeat(f32),
    BurnRate(f32),
    IlluminateScene(bool),
}
impl EffectControls {
    pub fn set_fire_simulation_property(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        property: FireSimulationProperty,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, system)?;
        let mut candidate = self
            .fire_simulations
            .get(system)
            .cloned()
            .unwrap_or_default();
        match property {
            FireSimulationProperty::HeatRate(value) => {
                require((0.0..=20.0).contains(&value), "fire heat_rate")?;
                candidate.heat_rate = Some(value);
            }
            FireSimulationProperty::Opacity(value) => {
                require((0.0..=20.0).contains(&value), "fire opacity")?;
                candidate.opacity = Some(value);
            }
            FireSimulationProperty::Temperature(value) => {
                require((800.0..=10000.0).contains(&value), "fire temperature")?;
                candidate.temperature = Some(value);
            }
            FireSimulationProperty::SootGlow(value) => {
                require((0.0..=5.0).contains(&value), "fire soot_glow")?;
                candidate.soot_glow = Some(value);
            }
            FireSimulationProperty::Scattering(value) => {
                require((-0.9..=0.9).contains(&value), "fire scattering")?;
                candidate.scattering = Some(value);
            }
            FireSimulationProperty::ShadowDensity(value) => {
                require((0.0..=20.0).contains(&value), "fire shadow_density")?;
                candidate.shadow_density = Some(value);
            }
            FireSimulationProperty::SmokeWeight(value) => {
                require((0.0..=20.0).contains(&value), "fire smoke_weight")?;
                candidate.smoke_weight = Some(value);
            }
            FireSimulationProperty::Damping(value) => {
                require((0.0..=20.0).contains(&value), "fire damping")?;
                candidate.damping = Some(value);
            }
            FireSimulationProperty::FuelEnabled(value) => {
                candidate.fuel_enabled = Some(value);
            }
            FireSimulationProperty::IgnitionHeat(value) => {
                require((0.0..=100.0).contains(&value), "fire ignition_heat")?;
                candidate.ignition_heat = Some(value);
            }
            FireSimulationProperty::BurnRate(value) => {
                require((0.0..=100.0).contains(&value), "fire burn_rate")?;
                candidate.burn_rate = Some(value);
            }
            FireSimulationProperty::IlluminateScene(value) => {
                candidate.illuminate_scene = Some(value);
            }
        }
        self.fire_simulations.insert(system.clone(), candidate);
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub enum FireEmitterProperty {
    Position([f32; 3]),
    Rotation([f32; 3]),
    Radius(f32),
    Size([f32; 3]),
    FlameRate(f32),
}
impl EffectControls {
    pub fn set_fire_emitter_property(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        property: FireEmitterProperty,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        let key = (system.clone(), object.clone());
        let mut candidate = self.fire_emitters.get(&key).cloned().unwrap_or_default();
        match property {
            FireEmitterProperty::Position(value) => {
                require(
                    value.iter().all(|v| (-100.0..=100.0).contains(v)),
                    "fire position",
                )?;
                candidate.position = Some(value);
            }
            FireEmitterProperty::Rotation(value) => {
                require(
                    value.iter().all(|v| (-360.0..=360.0).contains(v)),
                    "fire rotation",
                )?;
                candidate.rotation = Some(value);
            }
            FireEmitterProperty::Radius(value) => {
                require((0.01..=16.0).contains(&value), "fire radius")?;
                candidate.radius = Some(value);
            }
            FireEmitterProperty::Size(value) => {
                require(value.iter().all(|v| (0.01..=16.0).contains(v)), "fire size")?;
                candidate.size = Some(value);
            }
            FireEmitterProperty::FlameRate(value) => {
                require((0.0..=1.0).contains(&value), "fire flame_rate")?;
                candidate.flame_rate = Some(value);
            }
        }
        // Surface samples depend on size, enabled state and attached force targets.
        if matches!(
            property,
            FireEmitterProperty::Radius(_) | FireEmitterProperty::Size(_)
        ) {
            self.validate_emitter_candidate(asset, &key, &candidate)?;
        }
        self.fire_emitters.insert(key, candidate);
        Ok(())
    }

    pub(super) fn validate_emitter_candidate(
        &self,
        asset: &EffectAsset,
        key: &(LocalId, LocalId),
        candidate: &FireEmitterControl,
    ) -> AssetResult<()> {
        let mut definition = asset
            .systems
            .iter()
            .find(|s| s.id == key.0)
            .and_then(|s| s.fire())
            .ok_or(AssetError::Invalid("unknown fire simulation"))?
            .clone();
        for object in &mut definition.objects {
            let control = if object.id == key.1 {
                Some(candidate)
            } else {
                self.fire_emitters.get(&(key.0.clone(), object.id.clone()))
            };
            if let Some(c) = control
                && let FireObjectKind::Emitter(em) = &mut object.kind
            {
                object.enabled = c.enabled.unwrap_or(object.enabled);
                em.size = c.size.unwrap_or(em.size);
                em.radius = c.radius.unwrap_or(em.radius);
            }
        }
        definition.validate()
    }
}
impl EffectControls {
    pub fn fire_properties(
        &self,
        asset: &EffectAsset,
        system: &LocalId,
        time: TimeSample,
    ) -> AssetResult<(bool, EffectWind, FireSimulationDefinition)> {
        let owner = asset
            .systems
            .iter()
            .find(|s| &s.id == system)
            .ok_or(AssetError::Invalid("unknown fire simulation"))?;
        let mut definition = owner
            .fire()
            .ok_or(AssetError::Invalid("unknown fire simulation"))?
            .clone();
        self.apply_fire_overrides(system, &mut definition, time.ticks());
        let control = self.fire_simulations.get(system);
        Ok((
            control.and_then(|c| c.enabled).unwrap_or(owner.enabled),
            control.and_then(|c| c.wind).unwrap_or(asset.wind),
            definition,
        ))
    }

    pub(in crate::effects) fn apply_fire_overrides(
        &self,
        system: &LocalId,
        cloned: &mut FireSimulationDefinition,
        t: f64,
    ) {
        if let Some(fc) = self.fire_simulations.get(system) {
            if let Some(value) = fc.heat_rate {
                cloned.flame.heat_rate = value;
            }
            if let Some(value) = fc.opacity {
                cloned.flame.opacity = value;
            }
            if let Some(value) = fc.temperature {
                cloned.flame.temperature = value;
            }
            if let Some(value) = fc.soot_glow {
                cloned.flame.soot_glow = value;
            }
            if let Some(value) = fc.scattering {
                cloned.smoke.scattering = value;
            }
            if let Some(value) = fc.shadow_density {
                cloned.smoke.shadow_density = value;
            }
            if let Some(value) = fc.smoke_weight {
                cloned.motion.smoke_weight = value;
            }
            if let Some(value) = fc.damping {
                cloned.motion.damping = value;
            }

            if let Some(value) = fc.ignition_heat {
                cloned.fuel.ignition_heat = value;
            }
            if let Some(value) = fc.burn_rate {
                cloned.fuel.burn_rate = value;
            }
            if let Some(value) = fc.illuminate_scene {
                cloned.lighting.illuminate_scene = value;
            }
            if let Some(b) = fc.buoyancy {
                cloned.motion.buoyancy = b;
            }
            if let Some(v) = fc.vorticity {
                cloned.motion.vorticity = v;
            }
            if let Some(d) = fc.dissipation {
                cloned.smoke.dissipation = d;
            }
            if let Some(i) = fc.intensity {
                cloned.lighting.intensity = i;
            }
            if let Some(value) = fc.flame_color {
                cloned.flame.color = value;
            }
            if let Some(value) = fc.smoke_color {
                cloned.smoke.color = value;
            }
            // Legacy intensity drives both channels until brightness is set explicitly.
            if let Some(value) = fc.brightness.or(fc.intensity) {
                cloned.flame.brightness = value;
            }
            if let Some(value) = fc.lifespan {
                cloned.flame.lifespan = value;
            }
            if let Some(value) = fc.cooling {
                cloned.flame.cooling = value;
            }
            if let Some(value) = fc.expansion_rate {
                cloned.flame.expansion_rate = value;
            }
            if let Some(value) = fc.smoke_rate {
                cloned.flame.smoke_rate = value;
            }
            if let Some(value) = fc.smoke_density {
                cloned.smoke.density = value;
            }
        }
        for obj in &mut cloned.objects {
            if let Some(ec) = self.fire_emitters.get(&(system.clone(), obj.id.clone())) {
                if let Some(en) = ec.enabled {
                    obj.enabled = en;
                }
                if let FireObjectKind::Emitter(em) = &mut obj.kind {
                    if let Some(value) = ec.position {
                        em.position = value;
                    }
                    if let Some(value) = ec.rotation {
                        em.rotation = value;
                    }
                    if let Some(value) = ec.radius {
                        em.radius = value;
                    }
                    if let Some(value) = ec.size {
                        em.size = value;
                    }
                    if let Some(value) = ec.flame_rate {
                        em.emission.flame = value;
                    }
                    if let Some(temp) = ec.temperature {
                        em.emission.heat = temp;
                    }
                    if let Some(fuel) = ec.fuel_rate {
                        // The default campfire has combustion disabled. Activate the
                        // solver only on this evaluated copy for positive fuel input.
                        cloned.fuel.enabled |= fuel > 0.0;
                        em.emission.fuel = fuel;
                    }
                    if let Some(smoke) = ec.smoke_rate {
                        em.emission.smoke = smoke;
                    }
                    if let Some(vel) = ec.velocity {
                        let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
                        em.velocity = if speed > 1e-6 {
                            Some(FireVelocity {
                                direction: [vel[0] / speed, vel[1] / speed, vel[2] / speed],
                                speed,
                            })
                        } else {
                            None
                        };
                    }
                    const FIRE_BURST_PULSE_TICKS: f64 = 18.0;
                    if let Some(burst_tick) = ec.last_burst_tick
                        && ec.last_burst_amount > 0.0
                    {
                        let age = t - burst_tick;
                        if (0.0..FIRE_BURST_PULSE_TICKS).contains(&age) {
                            let decay = (1.0 - age / FIRE_BURST_PULSE_TICKS) as f32;
                            cloned.fuel.enabled = true;
                            em.emission.fuel += ec.last_burst_amount * decay;
                        }
                    }
                }
            }
        }

        // An explicit fuel switch takes precedence over automatic fuel activation.
        if let Some(enabled) = self
            .fire_simulations
            .get(system)
            .and_then(|c| c.fuel_enabled)
        {
            cloned.fuel.enabled = enabled;
        }
    }
}
