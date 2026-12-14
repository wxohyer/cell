//! Effect owns shared resources and the clock. Each system owns its simulation
//! data. Flattened emitter indices exist only for the current UI projection.
use super::{EffectAsset, Emitter, FireSimulationDefinition, FluidSystemDefinition};
use crate::asset::LocalId;
use serde::{Deserialize, Serialize};

/// Wind acceleration in m/s². Per-axis limits also keep the vector within
/// the 50 m/s² maximum accepted by the smoke solver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffectWind(pub [f32; 3]);

impl EffectWind {
    /// Convert world acceleration to solver units, respecting the solver's force limit
    /// even for very small instance scales.
    pub fn in_local_space(self, matrix: [[f64; 4]; 4]) -> crate::asset::AssetResult<Self> {
        super::fields::FieldSpace::new(matrix)?
            .to_local(self.into())?
            .fire_wind()
    }

    pub fn is_calm(&self) -> bool {
        self.0 == [0.; 3]
    }
}

pub const MAX_EFFECT_SYSTEMS: usize = 12;
pub const MAX_FIRE_SYSTEMS: usize = 4;
pub const MAX_EFFECT_EMITTERS: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSystem {
    pub id: LocalId,
    pub name: String,
    pub enabled: bool,
    pub kind: EffectSystemKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "definition",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum EffectSystemKind {
    ParticleSystem(ParticleSystemDefinition),
    FireSimulation(FireSimulationDefinition),
    FluidSystem(FluidSystemDefinition),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleSystemDefinition {
    pub emitters: Vec<Emitter>,
}

impl EffectSystem {
    /// Deterministic root for authored presets and the project creation command.
    pub fn initial_particles(emitters: Vec<Emitter>) -> Self {
        Self {
            id: LocalId::new("particles").expect("valid preset identity"),
            name: "ParticleSystem".into(),
            enabled: true,
            kind: EffectSystemKind::ParticleSystem(ParticleSystemDefinition { emitters }),
        }
    }

    pub fn particles(&self) -> Option<&ParticleSystemDefinition> {
        match &self.kind {
            EffectSystemKind::ParticleSystem(value) => Some(value),
            _ => None,
        }
    }

    pub fn particles_mut(&mut self) -> Option<&mut ParticleSystemDefinition> {
        match &mut self.kind {
            EffectSystemKind::ParticleSystem(value) => Some(value),
            _ => None,
        }
    }

    pub fn fluid(&self) -> Option<&FluidSystemDefinition> {
        match &self.kind {
            EffectSystemKind::FluidSystem(value) => Some(value),
            _ => None,
        }
    }

    pub fn fluid_mut(&mut self) -> Option<&mut FluidSystemDefinition> {
        match &mut self.kind {
            EffectSystemKind::FluidSystem(value) => Some(value),
            _ => None,
        }
    }

    pub fn fire(&self) -> Option<&FireSimulationDefinition> {
        match &self.kind {
            EffectSystemKind::FireSimulation(value) => Some(value),
            _ => None,
        }
    }

    pub fn fire_mut(&mut self) -> Option<&mut FireSimulationDefinition> {
        match &mut self.kind {
            EffectSystemKind::FireSimulation(value) => Some(value),
            _ => None,
        }
    }
}

impl EffectAsset {
    pub fn has_fluid(&self) -> bool {
        self.systems.iter().any(|s| s.fluid().is_some())
    }

    pub fn fluid_count(&self) -> usize {
        self.systems.iter().filter_map(EffectSystem::fluid).count()
    }

    pub fn has_fire(&self) -> bool {
        self.systems.iter().any(|s| s.fire().is_some())
    }

    pub fn fire_count(&self) -> usize {
        self.systems.iter().filter_map(EffectSystem::fire).count()
    }

    /// All emitters, including disabled systems, for identity, validation and binding.
    pub fn emitters(&self) -> impl DoubleEndedIterator<Item = &Emitter> {
        self.systems
            .iter()
            .filter_map(EffectSystem::particles)
            .flat_map(|p| &p.emitters)
    }

    pub fn emitters_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Emitter> {
        self.systems
            .iter_mut()
            .filter_map(EffectSystem::particles_mut)
            .flat_map(|p| &mut p.emitters)
    }

    pub fn emitter_count(&self) -> usize {
        self.emitters().count()
    }

    pub fn emitter(&self, index: usize) -> Option<&Emitter> {
        self.emitters().nth(index)
    }

    pub fn emitter_mut(&mut self, index: usize) -> Option<&mut Emitter> {
        self.emitters_mut().nth(index)
    }

    pub fn emitter_system(&self, index: usize) -> Option<usize> {
        self.emitter_location(index).map(|(system, _)| system)
    }

    pub(super) fn emitter_location(&self, mut index: usize) -> Option<(usize, usize)> {
        for (system, item) in self.systems.iter().enumerate() {
            if let Some(p) = item.particles() {
                if index < p.emitters.len() {
                    return Some((system, index));
                }
                index -= p.emitters.len();
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        effects::{EffectInstance, ops::*},
        runtime::TimeSample,
    };

    #[test]
    fn mixed_system_identity_and_enabled_state_are_independent() {
        let mut asset = ParticlePreset::Fountain.build("mixed");
        let fire = add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        let copy = duplicate_system(&mut asset, 0).unwrap();
        assert_ne!(asset.systems[0].id, asset.systems[copy].id);
        assert_ne!(asset.emitter(0).unwrap().id, asset.emitter(1).unwrap().id);
        assert_eq!(asset.emitter_system(1), Some(copy));
        let sample = |asset: &EffectAsset| {
            asset
                .compile()
                .unwrap()
                .evaluate(
                    TimeSample::from_ticks(30., 0).unwrap(),
                    &EffectInstance::default(),
                )
                .unwrap()
                .particles
        };
        assert!(!sample(&asset).is_empty());
        asset.systems[0].enabled = false;
        let remaining = sample(&asset);
        assert!(!remaining.is_empty());
        assert!(
            remaining
                .iter()
                .all(|p| p.id.emitter == asset.emitter(1).unwrap().id)
        );
        asset.systems[copy].enabled = false;
        assert!(sample(&asset).is_empty());
        let removed = asset.systems[fire].id.clone();
        delete_system(&mut asset, fire).unwrap();
        let next = add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
        assert_ne!(asset.systems[next].id, removed);
        let bytes = serde_json::to_vec(&asset).unwrap();
        assert_eq!(
            serde_json::from_slice::<EffectAsset>(&bytes).unwrap(),
            asset
        );
    }

    #[test]
    fn empty_container_and_budget_failures_preserve_valid_data() {
        let mut asset = ParticlePreset::Fountain.build("empty");
        delete_system(&mut asset, 0).unwrap();
        asset.resources.clear();
        asset.validate_committed().unwrap();
        for _ in 0..MAX_FIRE_SYSTEMS {
            let i = add_system(&mut asset, SystemTemplate::FireSimulation).unwrap();
            asset.systems[i].enabled = false;
        }
        let before = asset.clone();
        assert!(add_system(&mut asset, SystemTemplate::FireSimulation).is_err());
        assert!(duplicate_system(&mut asset, 0).is_err());
        assert_eq!(asset, before);
        let particles = add_system(&mut asset, SystemTemplate::ParticleSystem).unwrap();
        assert_eq!(asset.emitter_system(0), Some(particles));
        asset.validate_committed().unwrap();
        asset.systems[particles].id = asset.systems[0].id.clone();
        assert!(asset.validate().is_err());
    }

    #[test]
    fn only_typed_systems_are_accepted() {
        let mut json = serde_json::to_value(ParticlePreset::Fountain.build("typed")).unwrap();
        for key in ["emitters", "fire"] {
            json[key] = serde_json::Value::Null;
            assert!(serde_json::from_value::<EffectAsset>(json.clone()).is_err());
            json.as_object_mut().unwrap().remove(key);
        }
        json["systems"][0]["kind"]["type"] = "unregistered".into();
        assert!(serde_json::from_value::<EffectAsset>(json).is_err());
    }

    #[test]
    fn world_wind_displaces_ballistic_particles_without_changing_the_emitter() {
        let mut asset = ParticlePreset::Fountain.build("wind");
        let sample = |a: &EffectAsset| {
            let frame = a
                .compile()
                .unwrap()
                .evaluate(
                    TimeSample::from_ticks(60., 0).unwrap(),
                    &EffectInstance::default(),
                )
                .unwrap();
            frame
                .particles
                .into_iter()
                .find(|p| p.id.cycle == 0 && p.id.index == 0)
                .unwrap()
        };
        let initial = sample(&asset);
        asset.wind = EffectWind([2., 0., 0.]);
        let blown = sample(&asset);
        assert_eq!(initial.id, blown.id);
        assert!((blown.position[0] - initial.position[0] - 0.25).abs() < 1e-9);
        assert_eq!(blown.position[1..], initial.position[1..]);
        asset.wind.0[0] = f32::NAN;
        assert!(asset.validate().is_err());
    }
}
