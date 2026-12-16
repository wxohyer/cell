//! Owner-local playback controls. No author mutation and no particle state in the VM.
use super::*;
use crate::{
    asset::{AssetError, AssetResult, require},
    runtime::TimeSample,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

mod fire;
mod particle_properties;
pub use fire::{FireEmitterProperty, FireSimulationProperty};
pub use particle_properties::EmitterProperty;

// 16 fractional bits, so a whole 60 s emitter window at 4096/s fits well
// within both u64 and the exact integer range of f64.
const ONE: u64 = 1 << 16;
const PERIOD: u64 = TICK_RATE as u64 * ONE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DynamicBurst {
    pub tick: i64,
    pub cycle: i64,
    pub count: u32,
    pub base_index: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleSystemControl {
    pub enabled: Option<bool>,
    pub time_scale: Option<f64>,
    pub wind: Option<EffectWind>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FireSimulationControl {
    pub heat_rate: Option<f32>,
    pub opacity: Option<f32>,
    pub temperature: Option<f32>,
    pub soot_glow: Option<f32>,
    pub scattering: Option<f32>,
    pub shadow_density: Option<f32>,
    pub smoke_weight: Option<f32>,
    pub damping: Option<f32>,
    pub fuel_enabled: Option<bool>,
    pub ignition_heat: Option<f32>,
    pub burn_rate: Option<f32>,
    pub illuminate_scene: Option<bool>,
    pub enabled: Option<bool>,
    pub wind: Option<EffectWind>,
    pub buoyancy: Option<f32>,
    pub vorticity: Option<f32>,
    pub flame_color: Option<[f32; 3]>,
    pub smoke_color: Option<[f32; 3]>,
    pub brightness: Option<f32>,
    pub lifespan: Option<f32>,
    pub cooling: Option<f32>,
    pub expansion_rate: Option<f32>,
    pub smoke_rate: Option<f32>,
    pub smoke_density: Option<f32>,
    pub dissipation: Option<f32>,
    pub intensity: Option<f32>,
    pub reset_generation: u64,
}

impl FireSimulationControl {
    pub(super) fn has_definition_overrides(&self) -> bool {
        self.buoyancy.is_some()
            || self.vorticity.is_some()
            || self.heat_rate.is_some()
            || self.opacity.is_some()
            || self.temperature.is_some()
            || self.soot_glow.is_some()
            || self.scattering.is_some()
            || self.shadow_density.is_some()
            || self.smoke_weight.is_some()
            || self.damping.is_some()
            || self.fuel_enabled.is_some()
            || self.ignition_heat.is_some()
            || self.burn_rate.is_some()
            || self.illuminate_scene.is_some()
            || self.dissipation.is_some()
            || self.intensity.is_some()
            || self.flame_color.is_some()
            || self.smoke_color.is_some()
            || self.brightness.is_some()
            || self.lifespan.is_some()
            || self.cooling.is_some()
            || self.expansion_rate.is_some()
            || self.smoke_rate.is_some()
            || self.smoke_density.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FireEmitterControl {
    /// Normalized arc distance. Independent of the source's velocity and time window.
    pub path_progress: Option<f32>,
    pub position: Option<[f32; 3]>,
    pub rotation: Option<[f32; 3]>,
    pub radius: Option<f32>,
    pub size: Option<[f32; 3]>,
    pub flame_rate: Option<f32>,
    pub enabled: Option<bool>,
    pub temperature: Option<f32>,
    pub fuel_rate: Option<f32>,
    pub smoke_rate: Option<f32>,
    pub velocity: Option<[f32; 3]>,
    pub burst_generation: u64,
    pub last_burst_amount: f32,
    pub last_burst_tick: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmitterOverrideFlags {
    pub enabled_or_rate: bool,
    pub size_multiplier: bool,
    pub size_value: bool,
    pub tint: bool,
    pub speed: bool,
    pub velocity: bool,
    pub lifetime: bool,
    pub properties: bool,
}

impl EmitterOverrideFlags {
    pub fn any(self) -> bool {
        self.enabled_or_rate
            || self.size_multiplier
            || self.size_value
            || self.tint
            || self.speed
            || self.velocity
            || self.lifetime
            || self.properties
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectControls {
    pub stopped: bool,
    particle_properties: BTreeMap<LocalId, particle_properties::ParticleOverrides>,
    anchors: BTreeMap<LocalId, EffectTransform>,
    pub(super) sizes: BTreeMap<LocalId, f64>,
    pub(super) size_overrides: BTreeMap<LocalId, f64>,
    pub(super) tints: BTreeMap<LocalId, [f32; 4]>,
    pub(super) speeds: BTreeMap<LocalId, f64>,
    pub(super) velocities: BTreeMap<LocalId, [f64; 3]>,
    pub(super) lifetimes: BTreeMap<LocalId, u32>,
    pub(super) dynamic_bursts: BTreeMap<LocalId, Vec<DynamicBurst>>,
    burst_seq: u32,
    pub(super) particle_systems: BTreeMap<LocalId, ParticleSystemControl>,
    pub(super) fire_simulations: BTreeMap<LocalId, FireSimulationControl>,
    pub(super) fire_emitters: BTreeMap<(LocalId, LocalId), FireEmitterControl>,
    pub(super) emitters: BTreeMap<LocalId, Arc<EmissionHistory>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    tick: i64,
    enabled: bool,
    rate: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct EmissionHistory {
    changes: VecDeque<Knot>,
    // Past births survive Clear, but no longer own the inspector.
    overridden: bool,
    // Conservative admission: never spend a still-alive emitter's capacity twice.
    peak: u32,
}

impl EffectControls {
    /// Relative to the bound Scene anchor, or replaces its standalone preview transform.
    pub fn set_anchor(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        transform: EffectTransform,
    ) -> AssetResult<()> {
        require(
            asset.anchors.iter().any(|a| &a.id == id),
            "unknown effect anchor",
        )?;
        transform.validate()?;
        self.anchors.insert(id.clone(), transform);
        Ok(())
    }

    /// Override only the anchor's translation while preserving rotation/scale.
    pub fn set_anchor_position(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        position: [f64; 3],
    ) -> AssetResult<()> {
        let authored = asset
            .anchors
            .iter()
            .find(|a| &a.id == id)
            .ok_or(AssetError::Invalid("unknown effect anchor"))?;
        require(
            position.iter().all(|v| v.is_finite() && v.abs() <= 1e6),
            "effect anchor position",
        )?;
        let mut transform = self
            .anchors
            .get(id)
            .cloned()
            .unwrap_or_else(|| authored.preview_transform.clone());
        transform.translation = position;
        transform.validate()?;
        self.anchors.insert(id.clone(), transform);
        Ok(())
    }

    pub fn clear_anchor_overrides(&mut self, asset: &EffectAsset, id: &LocalId) -> AssetResult<()> {
        require(
            asset.anchors.iter().any(|a| &a.id == id),
            "unknown effect anchor",
        )?;
        self.anchors.remove(id);
        Ok(())
    }

    pub fn set_emitter_size_value(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && value.is_finite() && (0.0..=100.0).contains(&value),
            "effect emitter size override",
        )?;
        self.size_overrides.insert(id.clone(), value);
        Ok(())
    }

    pub fn set_emitter_speed(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        speed: f64,
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && speed.is_finite() && (0.0..=1000.0).contains(&speed),
            "effect emitter speed override",
        )?;
        self.speeds.insert(id.clone(), speed);
        Ok(())
    }

    pub fn set_emitter_velocity(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        velocity: [f64; 3],
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id)
                && velocity.iter().all(|v| v.is_finite() && v.abs() <= 1000.0),
            "effect emitter velocity override",
        )?;
        self.velocities.insert(id.clone(), velocity);
        Ok(())
    }

    pub fn set_emitter_lifetime(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        seconds: f64,
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && seconds.is_finite() && (0.0..=60.0).contains(&seconds),
            "effect emitter lifetime override",
        )?;
        let ticks = ((seconds * f64::from(TICK_RATE)).round() as u32).clamp(1, 60 * TICK_RATE);
        self.lifetimes.insert(id.clone(), ticks);
        Ok(())
    }

    pub fn emitter_burst(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        time: TimeSample,
        count: u32,
    ) -> AssetResult<()> {
        require(
            (0.0..=1e12).contains(&time.ticks()),
            "effect control time",
        )?;
        let emitter = asset
            .emitters()
            .find(|e| &e.id == id)
            .ok_or(AssetError::Invalid("unknown effect emitter"))?;
        require(
            (1..=1024).contains(&count),
            "effect emitter burst count",
        )?;
        let tick = time.ticks().ceil() as i64;
        let max_life = i64::from(
            self.lifetimes
                .get(id)
                .copied()
                .unwrap_or(emitter.lifetime_ticks[1])
                .max(emitter.lifetime_ticks[1]),
        );
        let bursts = self.dynamic_bursts.entry(id.clone()).or_default();
        bursts.retain(|b| tick - b.tick < max_life);
        let active_count: u32 = bursts.iter().map(|b| b.count).sum();
        if active_count.saturating_add(count) > MAX_PARTICLES as u32 {
            return Err(AssetError::Budget);
        }
        let cycle = if asset.play_mode == PlayMode::Periodic {
            time.cycle(asset.duration_ticks)
        } else {
            0
        };
        let base_index = self.burst_seq;
        self.burst_seq = self.burst_seq.wrapping_add(count);
        bursts.push(DynamicBurst {
            tick,
            cycle,
            count,
            base_index,
        });
        Ok(())
    }

    pub fn clear_emitter_overrides(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        time: TimeSample,
    ) -> AssetResult<()> {
        let emitter = asset
            .emitters()
            .find(|e| &e.id == id)
            .ok_or(AssetError::Invalid("unknown effect emitter"))?;
        if self.emitters.contains_key(id) {
            self.set_emission(asset, id, time, true, f64::from(emitter.rate_per_second))?;
            if let Some(history) = self.emitters.get_mut(id) {
                Arc::make_mut(history).overridden = false;
            }
        }
        self.particle_properties.remove(id);
        self.sizes.remove(id);
        self.size_overrides.remove(id);
        self.tints.remove(id);
        self.speeds.remove(id);
        self.velocities.remove(id);
        self.lifetimes.remove(id);
        self.dynamic_bursts.remove(id);
        Ok(())
    }

    pub fn set_particle_system_enabled(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        enabled: bool,
    ) -> AssetResult<()> {
        require(
            asset
                .systems
                .iter()
                .any(|s| &s.id == id && s.particles().is_some()),
            "unknown particle system",
        )?;
        self.particle_systems.entry(id.clone()).or_default().enabled = Some(enabled);
        Ok(())
    }

    pub fn set_particle_system_time_scale(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        scale: f64,
    ) -> AssetResult<()> {
        require(
            asset
                .systems
                .iter()
                .any(|s| &s.id == id && s.particles().is_some())
                && scale.is_finite()
                && (0.0..=16.0).contains(&scale),
            "particle system time scale",
        )?;
        self.particle_systems
            .entry(id.clone())
            .or_default()
            .time_scale = Some(scale);
        Ok(())
    }

    pub fn set_particle_system_wind(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        wind: [f64; 3],
    ) -> AssetResult<()> {
        require(
            asset
                .systems
                .iter()
                .any(|s| &s.id == id && s.particles().is_some())
                && wind.iter().all(|v| v.is_finite() && v.abs() <= 100.0),
            "particle system wind",
        )?;
        let effect_wind = EffectWind([wind[0] as f32, wind[1] as f32, wind[2] as f32]);
        self.particle_systems.entry(id.clone()).or_default().wind = Some(effect_wind);
        Ok(())
    }

    pub fn clear_particle_system_overrides(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
    ) -> AssetResult<()> {
        require(
            asset
                .systems
                .iter()
                .any(|s| &s.id == id && s.particles().is_some()),
            "unknown particle system",
        )?;
        self.particle_systems.remove(id);
        Ok(())
    }

    pub fn is_anchor_overridden(&self, id: &LocalId) -> bool {
        self.anchors.contains_key(id)
    }

    pub fn is_particle_system_overridden(&self, id: &LocalId) -> bool {
        self.particle_systems
            .get(id)
            .is_some_and(|c| c.enabled.is_some() || c.time_scale.is_some() || c.wind.is_some())
    }

    pub fn emitter_override_flags(&self, id: &LocalId) -> EmitterOverrideFlags {
        EmitterOverrideFlags {
            enabled_or_rate: self.emitters.get(id).is_some_and(|h| h.overridden),
            size_multiplier: self.sizes.contains_key(id),
            size_value: self.size_overrides.contains_key(id),
            tint: self.tints.contains_key(id),
            speed: self.speeds.contains_key(id),
            velocity: self.velocities.contains_key(id),
            lifetime: self.lifetimes.contains_key(id),
            properties: self.particle_properties.contains_key(id),
        }
    }

    pub fn is_emitter_overridden(&self, id: &LocalId) -> bool {
        self.emitter_override_flags(id).any() || self.dynamic_bursts.contains_key(id)
    }

    fn require_fire_sim(asset: &EffectAsset, id: &LocalId) -> AssetResult<()> {
        require(
            asset.systems.iter().any(|s| &s.id == id && s.fire().is_some()),
            "unknown fire simulation",
        )
    }

    fn require_fire_emitter(
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
    ) -> AssetResult<()> {
        let exists = asset.systems.iter().any(|s| {
            &s.id == system
                && s.fire().is_some_and(|fire| {
                    fire.objects
                        .iter()
                        .any(|obj| &obj.id == object && matches!(obj.kind, FireObjectKind::Emitter(_)))
                })
        });
        require(exists, "unknown fire emitter")
    }

    pub fn set_fire_simulation_enabled(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        enabled: bool,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        self.fire_simulations.entry(id.clone()).or_default().enabled = Some(enabled);
        Ok(())
    }

    pub fn set_fire_simulation_wind(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        wind: [f64; 3],
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            wind.iter().all(|v| v.is_finite() && v.abs() <= 50.0),
            "fire simulation wind",
        )?;
        self.fire_simulations.entry(id.clone()).or_default().wind =
            Some(EffectWind([wind[0] as f32, wind[1] as f32, wind[2] as f32]));
        Ok(())
    }

    pub fn set_fire_simulation_buoyancy(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            value.is_finite() && (0.0..=50.0).contains(&value),
            "fire simulation buoyancy",
        )?;
        self.fire_simulations.entry(id.clone()).or_default().buoyancy = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_vorticity(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            value.is_finite() && (0.0..=20.0).contains(&value),
            "fire simulation vorticity",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .vorticity = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_flame_color(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: [f64; 3],
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            value.iter().all(|v| (0.0..=1.0).contains(v)),
            "fire simulation flame color",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .flame_color = Some(value.map(|v| v as f32));
        Ok(())
    }

    pub fn set_fire_simulation_smoke_color(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: [f64; 3],
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            value.iter().all(|v| (0.0..=1.0).contains(v)),
            "fire simulation smoke color",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .smoke_color = Some(value.map(|v| v as f32));
        Ok(())
    }

    pub fn set_fire_simulation_brightness(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require((0.0..=20.0).contains(&value), "fire simulation brightness")?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .brightness = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_lifespan(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require((0.01..=5.0).contains(&value), "fire simulation lifespan")?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .lifespan = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_cooling(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require((0.0..=20.0).contains(&value), "fire simulation cooling")?;
        self.fire_simulations.entry(id.clone()).or_default().cooling = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_expansion_rate(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            (0.0..=20.0).contains(&value),
            "fire simulation expansion rate",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .expansion_rate = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_smoke_rate(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require((0.0..=20.0).contains(&value), "fire simulation smoke rate")?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .smoke_rate = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_smoke_density(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            (0.0..=20.0).contains(&value),
            "fire simulation smoke density",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .smoke_density = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_dissipation(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            value.is_finite() && (0.0..=10.0).contains(&value),
            "fire simulation dissipation",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .dissipation = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_simulation_intensity(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        require(
            value.is_finite() && (0.0..=32.0).contains(&value),
            "fire simulation intensity",
        )?;
        self.fire_simulations
            .entry(id.clone())
            .or_default()
            .intensity = Some(value as f32);
        Ok(())
    }

    pub fn reset_fire_simulation(&mut self, asset: &EffectAsset, id: &LocalId) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        let entry = self.fire_simulations.entry(id.clone()).or_default();
        entry.reset_generation = entry.reset_generation.wrapping_add(1);
        Ok(())
    }

    pub fn clear_fire_simulation_overrides(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
    ) -> AssetResult<()> {
        Self::require_fire_sim(asset, id)?;
        self.fire_simulations.remove(id);
        Ok(())
    }

    pub fn set_fire_emitter_enabled(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        enabled: bool,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        let key = (system.clone(), object.clone());
        let mut candidate = self.fire_emitters.get(&key).cloned().unwrap_or_default();
        candidate.enabled = Some(enabled);
        if enabled {
            self.validate_emitter_candidate(asset, &key, &candidate)?;
        }
        self.fire_emitters.insert(key, candidate);
        Ok(())
    }

    pub fn set_fire_emitter_temperature(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        require(
            value.is_finite() && (0.0..=50.0).contains(&value),
            "fire emitter temperature",
        )?;
        self.fire_emitters
            .entry((system.clone(), object.clone()))
            .or_default()
            .temperature = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_emitter_fuel_rate(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        require(
            value.is_finite() && (0.0..=50.0).contains(&value),
            "fire emitter fuel rate",
        )?;
        self.fire_emitters
            .entry((system.clone(), object.clone()))
            .or_default()
            .fuel_rate = Some(value as f32);
        Ok(())
    }

    pub fn set_fire_emitter_smoke_rate(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        value: f64,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        require(
            value.is_finite() && (0.0..=50.0).contains(&value),
            "fire emitter smoke rate",
        )?;
        self.fire_emitters
            .entry((system.clone(), object.clone()))
            .or_default()
            .smoke_rate = Some(value as f32);
        Ok(())
    }

    /// Override the path pose without changing the author curve or emission gate.
    pub fn set_fire_emitter_path_progress(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        value: f32,
    ) -> AssetResult<()> {
        require((0.0..=1.0).contains(&value), "fire emitter path progress")?;
        let source = asset
            .systems
            .iter()
            .find(|s| &s.id == system)
            .and_then(|s| s.fire())
            .and_then(|fire| fire.objects.iter().find(|o| &o.id == object))
            .filter(|o| matches!(o.kind, FireObjectKind::Emitter(_)))
            .ok_or(AssetError::Invalid("unknown fire emitter"))?;
        require(source.motion.is_some(), "发射器未绑定运动路径")?;
        self.fire_emitters
            .entry((system.clone(), object.clone()))
            .or_default()
            .path_progress = Some(value);
        Ok(())
    }

    pub fn set_fire_emitter_velocity(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        velocity: [f64; 3],
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        require(
            velocity.iter().all(|v| v.is_finite() && v.abs() <= 100.0),
            "fire emitter velocity",
        )?;
        self.fire_emitters
            .entry((system.clone(), object.clone()))
            .or_default()
            .velocity = Some([velocity[0] as f32, velocity[1] as f32, velocity[2] as f32]);
        Ok(())
    }

    pub fn ignite_fire_emitter(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
    ) -> AssetResult<()> {
        self.set_fire_emitter_enabled(asset, system, object, true)
    }

    pub fn extinguish_fire_emitter(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
    ) -> AssetResult<()> {
        self.set_fire_emitter_enabled(asset, system, object, false)
    }

    pub fn burst_fire_emitter_fuel(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
        time: TimeSample,
        amount: f64,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        require(
            (0.0..=1e12).contains(&time.ticks()),
            "effect control time",
        )?;
        require(
            amount.is_finite() && (0.01..=100.0).contains(&amount),
            "fire emitter burst fuel amount",
        )?;
        let entry = self
            .fire_emitters
            .entry((system.clone(), object.clone()))
            .or_default();
        entry.burst_generation = entry.burst_generation.wrapping_add(1);
        entry.last_burst_amount = amount as f32;
        entry.last_burst_tick = Some(time.ticks());
        Ok(())
    }

    pub fn clear_fire_emitter_overrides(
        &mut self,
        asset: &EffectAsset,
        system: &LocalId,
        object: &LocalId,
    ) -> AssetResult<()> {
        Self::require_fire_emitter(asset, system, object)?;
        let key = (system.clone(), object.clone());
        self.validate_emitter_candidate(asset, &key, &FireEmitterControl::default())?;
        self.fire_emitters.remove(&key);
        Ok(())
    }

    pub fn is_fire_simulation_overridden(&self, id: &LocalId) -> bool {
        self.fire_simulations.get(id).is_some_and(|c| {
            c.enabled.is_some() || c.wind.is_some() || c.has_definition_overrides()
        })
    }

    pub fn is_fire_emitter_overridden(&self, system: &LocalId, object: &LocalId) -> bool {
        self.fire_emitters
            .get(&(system.clone(), object.clone()))
            .is_some_and(|c| {
                c.enabled.is_some()
                    || c.temperature.is_some()
                    || c.position.is_some()
                    || c.rotation.is_some()
                    || c.radius.is_some()
                    || c.size.is_some()
                    || c.flame_rate.is_some()
                    || c.fuel_rate.is_some()
                    || c.smoke_rate.is_some()
                    || c.velocity.is_some()
                    || c.path_progress.is_some()
                    || c.burst_generation > 0
            })
    }

    /// Post-multiply lifetime curves for all current and future particles.
    pub fn set_emitter_size(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        multiplier: f64,
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && (0.0..=16.0).contains(&multiplier),
            "effect emitter size multiplier",
        )?;
        self.sizes.insert(id.clone(), multiplier);
        Ok(())
    }

    pub fn set_emitter_tint(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        tint: [f32; 4],
    ) -> AssetResult<()> {
        require(
            asset.emitters().any(|e| &e.id == id) && tint.iter().all(|v| (0.0..=1.0).contains(v)),
            "effect emitter linear tint",
        )?;
        self.tints.insert(id.clone(), tint);
        Ok(())
    }

    /// Resolve one typed VM write at the first 120 Hz tick not preceding the
    /// command. The last write at that tick wins. The immutable definition and
    /// earlier particle IDs/birth times are not rewritten.
    pub fn set_emission(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        time: TimeSample,
        enabled: bool,
        rate: f64,
    ) -> AssetResult<()> {
        require(
            rate.is_finite() && (0.0..=4096.0).contains(&rate),
            "effect emission rate",
        )?;
        require((0.0..=1e12).contains(&time.ticks()), "effect control time")?;
        let emitter = asset
            .emitters()
            .find(|e| &e.id == id)
            .ok_or(AssetError::Invalid("unknown effect emitter"))?;
        let tick = time.ticks().ceil() as i64;
        let rate = (rate * ONE as f64).round() as u64;
        let history = self.emitters.get(id);
        let previous = history
            .and_then(|h| h.changes.back())
            .copied()
            .unwrap_or(Knot {
                tick: 0,
                enabled: true,
                rate: u64::from(emitter.rate_per_second) * ONE,
            });
        require(
            tick >= previous.tick,
            "effect controls require monotonic time",
        )?;
        if previous.enabled == enabled && previous.rate == rate {
            if !history.is_some_and(|h| h.overridden) {
                let h = Arc::make_mut(self.emitters.entry(id.clone()).or_default());
                h.peak = h.peak.max(emitter.rate_per_second);
                h.overridden = true;
            }
            return Ok(());
        }
        let peak = rate.div_ceil(ONE) as u32;
        if peak > history.map_or(emitter.rate_per_second, |h| h.peak) {
            let mut total = 0;
            for e in asset.emitters() {
                let highest = self
                    .emitters
                    .get(&e.id)
                    .map_or(e.rate_per_second, |h| h.peak)
                    .max(if &e.id == id { peak } else { 0 });
                total += validate::particle_bound_at_rate(
                    e,
                    asset.duration_ticks,
                    asset.play_mode,
                    highest,
                );
            }
            if total > MAX_PARTICLES {
                return Err(AssetError::Budget);
            }
        }
        let h = Arc::make_mut(self.emitters.entry(id.clone()).or_default());
        h.peak = h.peak.max(emitter.rate_per_second).max(peak);
        let next = Knot {
            tick,
            enabled,
            rate,
        };
        if h.changes.back().is_some_and(|k| k.tick == tick) {
            h.changes.pop_back();
        }
        // Preserve the carry-in value for the preceding cycle. Life <= one
        // cycle; retaining more cannot affect any future birth or draw.
        let duration = i64::from(asset.duration_ticks.max(1));
        let keep = (tick.div_euclid(duration) - 1) * duration;
        while h.changes.get(1).is_some_and(|k| k.tick <= keep) {
            h.changes.pop_front();
        }
        h.overridden = true;
        h.changes.push_back(next);
        Ok(())
    }

    pub(super) fn bind(
        &self,
        asset: &EffectAsset,
        instance: &EffectInstance,
    ) -> AssetResult<EffectInstance> {
        let mut bound = instance.clone();
        bound.enabled &= !self.stopped;
        if self.anchors.is_empty() {
            return Ok(bound);
        }
        if instance.anchors.is_empty() {
            for a in &asset.anchors {
                bound
                    .anchors
                    .insert(a.id.clone(), a.preview_transform.matrix());
            }
        }
        for (id, transform) in &self.anchors {
            let anchor = bound
                .anchors
                .get_mut(id)
                .ok_or(AssetError::Invalid("missing controlled anchor"))?;
            *anchor = if instance.anchors.is_empty() {
                transform.matrix()
            } else {
                matrix_mul(*anchor, transform.matrix())
            };
        }
        Ok(bound)
    }
}

impl EmissionHistory {
    fn at(&self, e: &Emitter, tick: i64) -> Knot {
        // Tick zero also defines the implicit pre-roll of a periodic effect.
        let index = self.changes.partition_point(|k| k.tick <= tick.max(0));
        if index == 0 {
            Knot {
                tick: 0,
                enabled: true,
                rate: u64::from(e.rate_per_second) * ONE,
            }
        } else {
            self.changes[index - 1]
        }
    }

    pub(super) fn enabled_at(&self, e: &Emitter, tick: i64) -> bool {
        self.at(e, tick).enabled
    }

    pub(super) fn births(
        &self,
        e: &Emitter,
        cycle_start: i64,
        local: f64,
        max_lifetime: u32,
        time_scale: f64,
        mut emit: impl FnMut(u32, f64),
    ) -> AssetResult<()> {
        let life_window = f64::from(max_lifetime) / time_scale;
        let mut a = i64::from(e.window[0]);
        let end = i64::from(e.window[1]);
        let mut state = self.at(e, cycle_start + a);
        let mut phase = 0_u64;
        let first = self.changes.partition_point(|k| k.tick <= cycle_start + a);
        let mut knots = self.changes.range(first..);
        let mut candidates = 0_u64;
        while a < end && a as f64 <= local {
            let next = knots.next();
            let b = next.map_or(end, |k| (k.tick - cycle_start).min(end));
            if state.enabled && state.rate > 0 {
                let rate = if time_scale == 1.0 {
                    state.rate
                } else {
                    (state.rate as f64 * time_scale)
                        .round()
                        .clamp(ONE as f64, (4096 * ONE) as f64) as u64
                };
                let after = phase + (b - a) as u64 * rate;
                let upto = |t: f64| {
                    (((phase as f64 + (t - a as f64) * rate as f64) / PERIOD as f64).floor() + 1.)
                        .max(0.) as u64
                };
                let lo = phase.div_ceil(PERIOD).max(upto(local - life_window));
                let hi = after.div_ceil(PERIOD).min(upto(local));
                candidates += hi.saturating_sub(lo);
                if candidates > MAX_PARTICLES as u64 {
                    return Err(AssetError::Budget);
                }
                for index in lo..hi {
                    let age = ((local - a as f64) * rate as f64 - (index * PERIOD - phase) as f64)
                        / rate as f64;
                    emit(index as u32, age);
                }
                phase = after;
            }
            a = b;
            if let Some(k) = next {
                state = *k;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ops::ParticlePreset;

    fn sample(t: f64) -> TimeSample {
        TimeSample::from_ticks(t, 1).unwrap()
    }
    fn periodic() -> EffectAsset {
        let mut asset = ParticlePreset::Fountain.build("FX bridge");
        asset.play_mode = PlayMode::Periodic;
        asset.duration_ticks = 120;
        asset.systems[0]
            .particles_mut()
            .unwrap()
            .emitters
            .truncate(1);
        let e = asset.emitter_mut(0).unwrap();
        e.rate_per_second = 12;
        e.window = [0, 120];
        e.lifetime_ticks = [30, 30];
        e.bursts = vec![Burst { tick: 25, count: 2 }];
        asset
    }

    #[test]
    fn controlled_births_use_live_lifetime_and_clear_releases_ownership() {
        let mut a = periodic();
        a.emitter_mut(0).unwrap().bursts.clear();
        let p = a.compile().unwrap();
        let id = &a.emitter(0).unwrap().id;
        let mut c = EffectControls::default();
        c.set_emission(&a, id, sample(0.), true, 24.).unwrap();
        c.set_emitter_lifetime(&a, id, 0.5).unwrap();
        let draw = |t, c: &EffectControls| {
            p.evaluate_controlled(sample(t), &EffectInstance::default(), c)
                .unwrap()
                .particles
        };
        assert_eq!(draw(36., &c).len(), 12);
        let system = &a.systems[0].id;
        c.set_particle_system_time_scale(&a, system, 2.).unwrap();
        assert_eq!(draw(36., &c).len(), 12);
        c.clear_particle_system_overrides(&a, system).unwrap();
        c.clear_emitter_overrides(&a, id, sample(40.)).unwrap();
        assert!(!c.is_emitter_overridden(id));
        assert_eq!(draw(40., &c).len(), 6);
        assert_eq!(draw(90., &c).len(), 3);
        c.set_emission(&a, id, sample(90.), true, 12.).unwrap();
        assert!(c.is_emitter_overridden(id));
    }

    #[test]
    fn controls_preserve_birth_identity_through_rate_stop_reenable_and_wrap() {
        let a = periodic();
        let p = a.compile().unwrap();
        let id = &a.emitter(0).unwrap().id;
        let instance = EffectInstance::default();
        let mut controls = EffectControls::default();
        let draw = |t, c: &EffectControls| {
            p.evaluate_controlled(sample(t), &instance, c)
                .unwrap()
                .particles
        };
        let baseline = |t| p.evaluate(sample(t), &instance).unwrap().particles;
        assert_eq!(draw(10., &controls), baseline(10.));
        controls
            .set_emission(&a, id, sample(15.), true, 24.)
            .unwrap();
        assert_eq!(draw(14., &controls), baseline(14.));
        let original = baseline(20.);
        let faster = draw(20., &controls);
        assert_eq!(faster.len(), 3);
        assert_eq!(&faster[..2], &original[..2]);
        assert_eq!(faster[2].id.index, 2);
        assert_ne!(faster[2].position, original[2].position);
        controls
            .set_emission(&a, id, sample(21.), false, 24.)
            .unwrap();
        assert_eq!(draw(25., &controls).len(), 3); // queued authored burst gated
        assert!(draw(51., &controls).is_empty());
        controls
            .set_emission(&a, id, sample(110.), true, 24.)
            .unwrap();
        let before = draw(119., &controls);
        assert!(!before.is_empty());
        controls
            .set_emission(&a, id, sample(120.), false, 24.)
            .unwrap();
        let after = draw(121., &controls);
        assert_eq!(
            after.iter().map(|p| &p.id).collect::<Vec<_>>(),
            before.iter().map(|p| &p.id).collect::<Vec<_>>()
        );
        assert!(draw(150., &controls).is_empty());
        assert_eq!(draw(25., &EffectControls::default()), baseline(25.)); // second instance
    }

    #[test]
    fn controls_are_bounded_coalesced_and_reject_invalid_values_atomically() {
        let a = periodic();
        let id = &a.emitter(0).unwrap().id;
        let mut c = EffectControls::default();
        for tick in 0..5000 {
            c.set_emission(&a, id, sample(tick as f64), true, 13.)
                .unwrap();
            c.set_emission(&a, id, sample(tick as f64), false, 14.)
                .unwrap();
        }
        assert!(c.emitters[id].changes.len() <= 241);
        let snapshot = c.clone();
        for rate in [f64::NAN, f64::INFINITY, -1., 4097.] {
            assert!(c.set_emission(&a, id, sample(5001.), true, rate).is_err());
        }
        assert!(c.set_emission(&a, id, sample(10.), true, 1.).is_err());
        assert_eq!(c, snapshot);
        let mut a = periodic();
        a.emitter_mut(0).unwrap().lifetime_ticks = [120; 2];
        assert!(matches!(
            c.set_emission(&a, id, sample(5001.), true, 4096.),
            Err(AssetError::Budget)
        ));
        assert_eq!(c, snapshot);
    }

    #[test]
    fn appearance_uses_live_post_multipliers_without_touching_birth_history() {
        let a = periodic();
        let p = a.compile().unwrap();
        let mut c = EffectControls::default();
        let id = &a.emitter(0).unwrap().id;
        let instance = EffectInstance::default();
        let base = p.evaluate(sample(25.), &instance).unwrap();
        c.set_emitter_size(&a, id, 3.).unwrap();
        c.set_emitter_tint(&a, id, [0.5, 0.25, 1., 0.1]).unwrap();
        assert!(c.set_emitter_size(&a, id, 16.1).is_err());
        assert!(c.set_emitter_tint(&a, id, [0., 0., f32::NAN, 1.]).is_err());
        let changed = p.evaluate_controlled(sample(25.), &instance, &c).unwrap();
        assert_eq!(changed.particles.len(), base.particles.len());
        for (draw, old) in changed.particles.iter().zip(base.particles) {
            assert_eq!(draw.id, old.id);
            assert_eq!(draw.position, old.position);
            assert_eq!(draw.size, old.size * 3.);
            assert_eq!(
                draw.color,
                std::array::from_fn(|i| old.color[i] * [0.5, 0.25, 1., 0.1][i])
            );
        }
    }

    #[test]
    fn zero_tick_disables_preroll_and_anchor_overrides_follow_instance_space() {
        let a = periodic();
        let p = a.compile().unwrap();
        let mut c = EffectControls::default();
        let e = a.emitter(0).unwrap();
        c.set_emission(&a, &e.id, sample(0.), false, 12.).unwrap();
        let instance = EffectInstance::default();
        assert!(
            p.evaluate_controlled(sample(0.), &instance, &c)
                .unwrap()
                .particles
                .is_empty()
        );
        c.set_emission(&a, &e.id, sample(0.), true, 12.).unwrap();
        let base = p.evaluate(sample(5.), &instance).unwrap();
        assert_eq!(
            p.evaluate_controlled(sample(5.), &instance, &c).unwrap(),
            base
        );
        let mut moved = a
            .anchors
            .iter()
            .find(|a| a.id == e.anchor)
            .unwrap()
            .preview_transform
            .clone();
        moved.translation[0] += 7.;
        c.set_anchor(&a, &e.anchor, moved).unwrap();
        let frame = p.evaluate_controlled(sample(5.), &instance, &c).unwrap();
        assert!((frame.particles[0].position[0] - base.particles[0].position[0] - 7.).abs() < 1e-8);
        assert_eq!(p.evaluate(sample(5.), &instance).unwrap(), base);
    }

    #[test]
    fn blueprint_overrides_take_priority_over_particle_asset_and_clear_restores() {
        let a = periodic();
        let p = a.compile().unwrap();
        let ps_id = a.systems[0].id.clone();
        let e = a.emitter(0).unwrap();
        let e_id = e.id.clone();
        let anchor_id = e.anchor.clone();
        let instance = EffectInstance::default();
        let base = p.evaluate(sample(20.), &instance).unwrap();
        assert!(!base.particles.is_empty());

        let mut c = EffectControls::default();
        // Size absolute override takes priority over size_over_life curve
        c.set_emitter_size_value(&a, &e_id, 2.5).unwrap();
        let sized = p.evaluate_controlled(sample(20.), &instance, &c).unwrap();
        assert!(sized.particles.iter().all(|pt| (pt.size - 2.5).abs() < 1e-6));

        // Velocity override takes priority over speed & authored ballistic cone
        c.set_emitter_speed(&a, &e_id, 1.0).unwrap();
        c.set_emitter_velocity(&a, &e_id, [10.0, 0.0, 0.0]).unwrap();
        let vel_frame = p.evaluate_controlled(sample(20.), &instance, &c).unwrap();
        assert_ne!(vel_frame.particles[0].position, base.particles[0].position);

        // Dynamic burst spawns extra particles at the exact tick
        c.emitter_burst(&a, &e_id, sample(20.), 5).unwrap();
        let burst_frame = p.evaluate_controlled(sample(20.), &instance, &c).unwrap();
        assert_eq!(burst_frame.particles.len(), base.particles.len() + 5);

        // ParticleSystem enabled=false suppresses all emitters in that system
        c.set_particle_system_enabled(&a, &ps_id, false).unwrap();
        assert!(p.evaluate_controlled(sample(20.), &instance, &c).unwrap().particles.is_empty());
        c.set_particle_system_enabled(&a, &ps_id, true).unwrap();

        // Anchor position override shifts particles without touching rotation/scale
        c.set_anchor_position(&a, &anchor_id, [0.0, 5.0, 0.0]).unwrap();
        assert!(c.is_anchor_overridden(&anchor_id));
        assert!(c.is_emitter_overridden(&e_id));
        assert!(c.is_particle_system_overridden(&ps_id));

        // Clear overrides restores authored baseline
        c.clear_emitter_overrides(&a, &e_id, sample(20.)).unwrap();
        c.clear_particle_system_overrides(&a, &ps_id).unwrap();
        c.clear_anchor_overrides(&a, &anchor_id).unwrap();
        assert!(!c.is_anchor_overridden(&anchor_id));
        assert!(!c.is_particle_system_overridden(&ps_id));
        assert_eq!(p.evaluate_controlled(sample(20.), &instance, &c).unwrap(), base);
    }

    #[test]
    fn fuel_controls_activate_default_campfire_only_while_supplying_fuel() {
        use crate::effects::ops::{SystemTemplate, add_system};
        let mut a = periodic();
        let i = add_system(&mut a, SystemTemplate::FireSimulation).unwrap();
        let system = &a.systems[i].id;
        let fire = a.systems[i].fire().unwrap();
        let emitter = &fire.objects[0].id;
        let p = a.compile().unwrap();
        let active = |c: &EffectControls, t| {
            p.evaluate_controlled(sample(t), &EffectInstance::default(), c)
                .unwrap()
                .fire[0]
                .definition
                .fuel
                .enabled
        };
        let mut c = EffectControls::default();
        assert!(!active(&c, 0.));
        c.burst_fire_emitter_fuel(&a, system, emitter, sample(10.), 5.)
            .unwrap();
        assert!(active(&c, 10.));
        assert!(active(&c, 27.));
        assert!(!active(&c, 28.));
        c.set_fire_emitter_fuel_rate(&a, system, emitter, 2.)
            .unwrap();
        assert!(active(&c, 30.));
        c.clear_fire_emitter_overrides(&a, system, emitter).unwrap();
        assert!(!active(&c, 30.));
        assert!(!fire.fuel.enabled);
    }

    #[test]
    fn fire_shading_and_motion_controls_are_independent_and_reversible() {
        use crate::effects::ops::{SystemTemplate, add_system};
        let mut asset = periodic();
        let index = add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        let id = &asset.systems[index].id;
        let program = asset.compile().unwrap();
        let instance = EffectInstance::default();
        let evaluate = |controls: &EffectControls| {
            program
                .evaluate_controlled(sample(10.), &instance, controls)
                .unwrap()
                .fire[0]
                .definition
                .clone()
        };
        let mut c = EffectControls::default();
        let base = evaluate(&c);
        assert!(
            c.set_fire_simulation_flame_color(&asset, id, [0., f64::NAN, 0.])
                .is_err()
        );
        assert!(
            c.set_fire_simulation_smoke_color(&asset, id, [0., 1.01, 0.])
                .is_err()
        );
        assert!(c.set_fire_simulation_lifespan(&asset, id, 0.).is_err());
        assert!(
            c.set_fire_simulation_smoke_density(&asset, id, 20.01)
                .is_err()
        );
        assert!(!c.is_fire_simulation_overridden(id));

        c.set_fire_simulation_flame_color(&asset, id, [0., 0.5, 1.])
            .unwrap();
        assert!(c.is_fire_simulation_overridden(id));
        assert_eq!(evaluate(&c).flame.color, [0., 0.5, 1.]);
        c.set_fire_simulation_smoke_color(&asset, id, [1., 0., 0.5])
            .unwrap();
        c.set_fire_simulation_brightness(&asset, id, 7.).unwrap();
        c.set_fire_simulation_intensity(&asset, id, 3.).unwrap();
        c.set_fire_simulation_cooling(&asset, id, 4.).unwrap();
        c.set_fire_simulation_lifespan(&asset, id, 5.).unwrap();
        c.set_fire_simulation_smoke_density(&asset, id, 20.)
            .unwrap();
        c.set_fire_simulation_expansion_rate(&asset, id, 2.)
            .unwrap();
        c.set_fire_simulation_smoke_rate(&asset, id, 6.).unwrap();
        let live = evaluate(&c);
        assert_eq!(live.smoke.color, [1., 0., 0.5]);
        assert_eq!(live.flame.brightness, 7.);
        assert_eq!(live.lighting.intensity, 3.);
        assert_eq!(live.flame.cooling, 4.);
        assert_eq!(live.flame.lifespan, 5.);
        assert_eq!(live.smoke.density, 20.);
        assert_eq!(live.flame.expansion_rate, 2.);
        assert_eq!(live.flame.smoke_rate, 6.);
        c.clear_fire_simulation_overrides(&asset, id).unwrap();
        assert_eq!(evaluate(&c), base);
    }

    #[test]
    fn fire_simulation_and_emitter_overrides_update_fire_draw_without_mutating_grid() {
        use crate::effects::ops::{SystemTemplate, add_system};
        let mut a = periodic();
        let fire_idx = add_system(&mut a, SystemTemplate::FireSimulation).unwrap();
        let fire_id = a.systems[fire_idx].id.clone();
        let emitter_id = a.systems[fire_idx].fire().unwrap().objects[0].id.clone();
        let p = a.compile().unwrap();
        let instance = EffectInstance::default();

        let base = p.evaluate(sample(10.), &instance).unwrap();
        assert_eq!(base.fire.len(), 1);
        let base_grid = base.fire[0].definition.grid;

        let mut c = EffectControls::default();
        c.set_fire_simulation_buoyancy(&a, &fire_id, 9.5).unwrap();
        c.set_fire_simulation_vorticity(&a, &fire_id, 4.2).unwrap();
        c.set_fire_simulation_dissipation(&a, &fire_id, 0.8).unwrap();
        c.set_fire_simulation_intensity(&a, &fire_id, 3.0).unwrap();
        c.set_fire_simulation_wind(&a, &fire_id, [4.0, 0.0, -2.0]).unwrap();
        c.set_fire_emitter_temperature(&a, &fire_id, &emitter_id, 12.0).unwrap();
        c.set_fire_emitter_fuel_rate(&a, &fire_id, &emitter_id, 6.5).unwrap();
        c.set_fire_emitter_smoke_rate(&a, &fire_id, &emitter_id, 2.25).unwrap();
        c.set_fire_emitter_velocity(&a, &fire_id, &emitter_id, [0.0, 8.0, 0.0]).unwrap();
        c.burst_fire_emitter_fuel(&a, &fire_id, &emitter_id, sample(10.), 5.0).unwrap();
        assert!(c.is_fire_simulation_overridden(&fire_id));
        assert!(c.is_fire_emitter_overridden(&fire_id, &emitter_id));

        let live = p.evaluate_controlled(sample(10.), &instance, &c).unwrap();
        assert_eq!(live.fire.len(), 1);
        let draw = &live.fire[0];
        assert_eq!(draw.definition.grid, base_grid);
        assert!((draw.definition.motion.buoyancy - 9.5).abs() < 1e-5);
        assert!((draw.definition.motion.vorticity - 4.2).abs() < 1e-5);
        assert!((draw.definition.smoke.dissipation - 0.8).abs() < 1e-5);
        assert!((draw.definition.flame.brightness - 3.0).abs() < 1e-5);
        assert_ne!(draw.local_wind, base.fire[0].local_wind);
        let FireObjectKind::Emitter(em) = &draw.definition.objects[0].kind else {
            panic!("expected fire emitter");
        };
        assert!((em.emission.heat - 12.0).abs() < 1e-5);
        assert!((em.emission.fuel - 11.5).abs() < 1e-5); // 6.5 + 5.0 burst
        assert!((em.emission.smoke - 2.25).abs() < 1e-5);
        assert!(em.velocity.is_some());

        // Extinguish disables the fire emitter while keeping the simulation alive
        c.extinguish_fire_emitter(&a, &fire_id, &emitter_id).unwrap();
        let extinguished = p.evaluate_controlled(sample(10.), &instance, &c).unwrap();
        assert!(!extinguished.fire[0].definition.objects[0].enabled);

        // Ignite re-enables the fire emitter
        c.ignite_fire_emitter(&a, &fire_id, &emitter_id).unwrap();
        let ignited = p.evaluate_controlled(sample(10.), &instance, &c).unwrap();
        assert!(ignited.fire[0].definition.objects[0].enabled);

        // Reset bumps request_generation
        c.reset_fire_simulation(&a, &fire_id).unwrap();
        let reset = p.evaluate_controlled(sample(10.), &instance, &c).unwrap();
        assert_eq!(reset.fire[0].request_generation, base.fire[0].request_generation.wrapping_add(1));

        // BurstFuel decays smoothly over 18 ticks and returns to base fuel_rate after the pulse window
        let mid_pulse = p.evaluate_controlled(sample(19.), &instance, &c).unwrap();
        let FireObjectKind::Emitter(em_mid) = &mid_pulse.fire[0].definition.objects[0].kind else {
            panic!("expected fire emitter");
        };
        assert!((em_mid.emission.fuel - 9.0).abs() < 1e-4); // 6.5 + 5.0 * 0.5
        let after_pulse = p.evaluate_controlled(sample(30.), &instance, &c).unwrap();
        let FireObjectKind::Emitter(em_after) = &after_pulse.fire[0].definition.objects[0].kind else {
            panic!("expected fire emitter");
        };
        assert!((em_after.emission.fuel - 6.5).abs() < 1e-5);

        // Disabling simulation suppresses FireDraw completely
        c.set_fire_simulation_enabled(&a, &fire_id, false).unwrap();
        assert!(p.evaluate_controlled(sample(10.), &instance, &c).unwrap().fire.is_empty());

        // Clear overrides restores FireSimulation and FireEmitter to authored defaults
        c.clear_fire_simulation_overrides(&a, &fire_id).unwrap();
        c.clear_fire_emitter_overrides(&a, &fire_id, &emitter_id).unwrap();
        assert!(!c.is_fire_simulation_overridden(&fire_id));
        assert!(!c.is_fire_emitter_overridden(&fire_id, &emitter_id));
        let restored = p.evaluate_controlled(sample(10.), &instance, &c).unwrap();
        assert_eq!(restored.fire.len(), 1);
        assert_eq!(restored.fire[0].definition, base.fire[0].definition);
    }

    #[test]
    fn particle_time_scale_scales_lifetime_and_dynamic_burst_preserves_cycle_across_loop_seam() {
        let a = periodic();
        let p = a.compile().unwrap();
        let ps_id = a.systems[0].id.clone();
        let e_id = a.emitter(0).unwrap().id.clone();
        let instance = EffectInstance::default();
        let d = f64::from(a.duration_ticks);

        // Burst near the end of cycle 0 and verify it stays alive with stable ParticleId.cycle in cycle 1
        let mut c = EffectControls::default();
        c.set_emitter_lifetime(&a, &e_id, 0.5).unwrap(); // 60 ticks
        let burst_tick = d - 5.0;
        c.emitter_burst(&a, &e_id, sample(burst_tick), 4).unwrap();
        let before_seam = p.evaluate_controlled(sample(burst_tick + 2.0), &instance, &c).unwrap();
        let after_seam = p.evaluate_controlled(sample(d + 10.0), &instance, &c).unwrap();
        let burst_before: Vec<_> = before_seam.particles.iter().filter(|pt| pt.id.kind == 2).collect();
        let burst_after: Vec<_> = after_seam.particles.iter().filter(|pt| pt.id.kind == 2).collect();
        assert_eq!(burst_before.len(), 4);
        assert_eq!(burst_after.len(), 4);
        assert!(burst_before.iter().all(|pt| pt.id.cycle == 0));
        assert!(burst_after.iter().all(|pt| pt.id.cycle == 0));

        // With time_scale = 2.0, 60-tick lifetime finishes in 30 wall ticks (alive at +20, dead at +35)
        c.set_particle_system_time_scale(&a, &ps_id, 2.0).unwrap();
        let fast_alive = p.evaluate_controlled(sample(burst_tick + 20.0), &instance, &c).unwrap();
        let fast_dead = p.evaluate_controlled(sample(burst_tick + 35.0), &instance, &c).unwrap();
        assert_eq!(fast_alive.particles.iter().filter(|pt| pt.id.kind == 2).count(), 4);
        assert_eq!(fast_dead.particles.iter().filter(|pt| pt.id.kind == 2).count(), 0);
    }
}
