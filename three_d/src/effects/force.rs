//! Independent force resources. Binding identities remain authoritative even when a
//! simulation and a particle emitter use the same local spelling.
use super::*;
use crate::asset::{AssetError, AssetResult, require, text_valid};
use std::collections::BTreeSet;

pub const MAX_EFFECT_FORCES: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectForce {
    pub object: FireObject,
    /// Empty means unbound. The embedded force's legacy targets must be absent.
    pub emitters: Vec<ForceEmitter>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ForceEmitter {
    Particle(LocalId),
    Fire { system: LocalId, object: LocalId },
}

impl EffectAsset {
    pub(super) fn validate_forces(&self) -> AssetResult<()> {
        if self.force_fields.len() > MAX_EFFECT_FORCES {
            return Err(AssetError::Budget);
        }
        let mut ids = BTreeSet::new();
        for field in &self.force_fields {
            let object = &field.object;
            require(
                ids.insert(&object.id) && text_valid(&object.name, 128),
                "独立力场名称无效或标识重复",
            )?;
            let FireObjectKind::Force(FireForce {
                field: kind,
                targets: None,
            }) = &object.kind
            else {
                return Err(AssetError::Invalid(
                    "独立力场仅允许力场类型，目标由 emitters 指定",
                ));
            };
            kind.validate()?;
            if field.emitters.len() > MAX_EFFECT_EMITTERS + MAX_FIRE_SYSTEMS * MAX_FIRE_OBJECTS {
                return Err(AssetError::Budget);
            }
            let mut seen = BTreeSet::new();
            for target in &field.emitters {
                require(seen.insert(target), "独立力场发射器重复")?;
                let valid = match target {
                    ForceEmitter::Particle(id) => self.emitters().any(|e| e.id == *id),
                    ForceEmitter::Fire { system, object } => self
                        .systems
                        .iter()
                        .find(|s| s.id == *system)
                        .and_then(EffectSystem::fire)
                        .is_some_and(|sim| {
                            sim.objects.iter().any(|o| {
                                o.id == *object
                                    && matches!(&o.kind,FireObjectKind::Emitter(e) if !e.burst_mode)
                            })
                        }),
                };
                require(valid, "力场引用不存在的发射器或烟火爆发源")?;
            }
        }
        Ok(())
    }

    /// Resolve an author system for stand-alone previews with the same force
    /// projection as EffectProgram, borrowing untouched definitions without a copy.
    pub fn projected_fire(
        &self,
        index: usize,
    ) -> Option<std::borrow::Cow<'_, FireSimulationDefinition>> {
        let system = self.systems.get(index)?;
        let source = system.fire()?;
        Some(match self.fire_with_forces(&system.id, source) {
            Some(settings) => std::borrow::Cow::Owned(settings),
            None => std::borrow::Cow::Borrowed(source),
        })
    }

    /// Compile only the targeted simulation. No transient objects enter the document.
    pub(super) fn fire_with_forces(
        &self,
        system: &LocalId,
        source: &FireSimulationDefinition,
    ) -> Option<FireSimulationDefinition> {
        let mut result = None;
        for force in self.force_fields.iter().filter(|f| f.object.enabled) {
            let targets: Vec<_> = force
                .emitters
                .iter()
                .filter_map(|target| match target {
                    ForceEmitter::Fire { system: id, object } if id == system => {
                        Some(object.clone())
                    }
                    _ => None,
                })
                .collect();
            if targets.is_empty() {
                continue;
            }
            let sim = result.get_or_insert_with(|| source.clone());
            let mut object = force.object.clone();
            if sim.objects.iter().any(|o| o.id == object.id) {
                object.id =
                    ops::next_unique_local_id("effect_force", sim.objects.iter().map(|o| &o.id));
            }
            if let FireObjectKind::Force(field) = &mut object.kind {
                field.targets = Some(targets);
                sim.objects.push(object);
            }
        }
        result
    }

    pub(super) fn copy_force_target(&mut self, old: &ForceEmitter, new: ForceEmitter) {
        for field in &mut self.force_fields {
            if field.emitters.contains(old) {
                field.emitters.push(new.clone());
            }
        }
    }

    pub(super) fn remove_force_target(&mut self, target: &ForceEmitter) {
        for field in &mut self.force_fields {
            field.emitters.retain(|entry| entry != target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        asset::{AssetData, AssetDocument},
        runtime::TimeSample,
    };
    fn wind(emitters: Vec<ForceEmitter>) -> EffectForce {
        EffectForce {
            object: FireObject::new(
                LocalId::new("wind").unwrap(),
                "风",
                FireObjectKind::Force(FireForce::default()),
            ),
            emitters,
        }
    }

    fn frame(asset: &EffectAsset) -> EffectFrame {
        asset
            .compile()
            .unwrap()
            .evaluate(
                TimeSample::from_ticks(60., 0).unwrap(),
                &EffectInstance::default(),
            )
            .unwrap()
    }

    #[test]
    fn independent_force_is_explicit_scoped_and_persistent() {
        let mut asset = ops::ParticlePreset::Fountain.build("force");
        let original = asset.clone();
        let before = frame(&asset);
        asset.force_fields.push(wind(vec![]));
        assert_eq!(frame(&asset), before);
        assert!(diff_effect_assets(&original, &asset).forces_changed);
        let target = ForceEmitter::Particle(asset.emitter(0).unwrap().id.clone());
        asset.force_fields[0].emitters.push(target.clone());
        let after = frame(&asset);
        assert!(after.fire.is_empty());
        assert!(
            after
                .particles
                .iter()
                .zip(&before.particles)
                .any(|(a, b)| a.position[0] > b.position[0])
        );
        let document = AssetDocument::new(AssetData::Effect(asset.clone()));
        assert_eq!(
            document,
            AssetDocument::decode(&document.encode().unwrap()).unwrap()
        );
        asset.force_fields[0].emitters.push(target);
        assert!(asset.validate().is_err());
        asset.force_fields[0].emitters.pop();
        let i = ops::duplicate_emitter(&mut asset, 0).unwrap();
        assert_eq!(asset.force_fields[0].emitters.len(), 2);
        ops::delete_emitter(&mut asset, i).unwrap();
        ops::delete_system(&mut asset, 0).unwrap();
        assert!(asset.force_fields[0].emitters.is_empty());
    }

    #[test]
    fn independent_force_scopes_duplicate_fire_ids_and_retires_burst_targets() {
        let mut asset = ops::ParticlePreset::Fountain.build("fire");
        let i = ops::add_system(&mut asset, ops::SystemTemplate::FireSimulation).unwrap();
        let j = ops::duplicate_system(&mut asset, i).unwrap();
        let object = asset.systems[i].fire().unwrap().objects[0].id.clone();
        let mut field = wind(vec![ForceEmitter::Fire {
            system: asset.systems[i].id.clone(),
            object: object.clone(),
        }]);
        field.object.id = object.clone();
        asset.force_fields.push(field);
        let drawn = frame(&asset);
        assert_eq!(drawn.fire.len(), 2);
        let sim = &drawn.fire[0].definition;
        assert_eq!(sim.objects.len(), 2);
        assert_ne!(sim.objects[1].id, object);
        assert!(
            matches!(&sim.objects[1].kind,FireObjectKind::Force(f) if f.targets.as_deref()==Some(std::slice::from_ref(&object)))
        );
        assert_eq!(
            drawn.fire[1].definition.objects.len(),
            asset.systems[j].fire().unwrap().objects.len()
        );
        let copy =
            fire_object_ops::duplicate_in_effect(&mut asset, i, 0, ops::new_local_id("source"))
                .unwrap();
        assert_eq!(asset.force_fields[0].emitters.len(), 2);
        fire_object_ops::delete_in_effect(&mut asset, i, copy).unwrap();
        fire_object_ops::set_burst_mode_in_effect(&mut asset, i, 0, true).unwrap();
        assert!(asset.force_fields[0].emitters.is_empty());
    }
}
