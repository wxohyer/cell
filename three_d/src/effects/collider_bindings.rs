//! Sparse author bindings. Absent rows mean no collision, including on legacy assets.
use super::*;
use crate::asset::{AssetError, AssetResult, require};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColliderBinding {
    pub collider: LocalId,
    pub emitters: Vec<ForceEmitter>,
}

impl EffectAsset {
    fn collision_target_exists(&self, target: &ForceEmitter) -> bool {
        match target {
            ForceEmitter::Particle(id) => self.emitters().any(|e| e.id == *id),
            ForceEmitter::Fire { system, object } => self
                .systems
                .iter()
                .find(|s| s.id == *system)
                .and_then(EffectSystem::fire)
                .is_some_and(|sim| {
                    sim.objects
                        .iter()
                        .any(|o| o.id == *object && matches!(&o.kind, FireObjectKind::Emitter(_)))
                }),
        }
    }

    pub(super) fn validate_collider_bindings(&self) -> AssetResult<()> {
        if self.collider_bindings.len() > MAX_EFFECT_COLLIDERS {
            return Err(AssetError::Budget);
        }
        let mut seen = BTreeSet::new();
        for row in &self.collider_bindings {
            require(
                seen.insert(&row.collider) && self.colliders.iter().any(|o| o.id == row.collider),
                "碰撞体绑定重复或资源不存在",
            )?;
            if row.emitters.len() > MAX_EFFECT_EMITTERS + MAX_FIRE_SYSTEMS * MAX_FIRE_OBJECTS {
                return Err(AssetError::Budget);
            }
            require(!row.emitters.is_empty(), "碰撞体绑定不能为空")?;
            let mut targets = BTreeSet::new();
            for target in &row.emitters {
                require(
                    targets.insert(target) && self.collision_target_exists(target),
                    "碰撞体发射器重复或不存在",
                )?;
            }
        }
        Ok(())
    }

    pub fn collider_selected(&self, index: usize, target: &ForceEmitter) -> bool {
        self.colliders.get(index).is_some_and(|o| {
            self.collider_bindings
                .iter()
                .any(|b| b.collider == o.id && b.emitters.contains(target))
        })
    }

    pub fn set_collider_selected(
        &mut self,
        index: usize,
        target: ForceEmitter,
        checked: bool,
    ) -> Result<(), String> {
        let collider = self.colliders.get(index).ok_or("碰撞体不存在")?.id.clone();
        if !self.collision_target_exists(&target) {
            return Err("碰撞体目标发射器不存在".into());
        }
        if self.collider_selected(index, &target) == checked {
            return Ok(());
        }
        // Adding or removing a target may split a fire group and exceed the simulation budget.
        let mut draft = self.clone();
        if let Some(row) = draft
            .collider_bindings
            .iter_mut()
            .find(|b| b.collider == collider)
        {
            if checked {
                row.emitters.push(target);
            } else {
                row.emitters.retain(|e| e != &target);
                draft.collider_bindings.retain(|b| !b.emitters.is_empty());
            }
        } else {
            draft.collider_bindings.push(ColliderBinding {
                collider,
                emitters: vec![target],
            });
        }
        draft.validate().map_err(|e| e.to_string())?;
        self.collider_bindings = draft.collider_bindings;
        Ok(())
    }

    pub(super) fn emitter_lists_mut(&mut self) -> impl Iterator<Item = &mut Vec<ForceEmitter>> {
        self.force_fields
            .iter_mut()
            .map(|f| &mut f.emitters)
            .chain(self.collider_bindings.iter_mut().map(|b| &mut b.emitters))
    }

    pub(super) fn remove_emitter_target(&mut self, target: &ForceEmitter) {
        for targets in self.emitter_lists_mut() {
            targets.retain(|entry| entry != target);
        }
        self.collider_bindings.retain(|b| !b.emitters.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::{AssetData, AssetDocument};

    fn fixture() -> (EffectAsset, ForceEmitter) {
        let mut a = ops::ParticlePreset::Fountain.build("collider");
        ops::add_collider(&mut a, ops::ColliderPrimitive::Sphere).unwrap();
        let target = ForceEmitter::Particle(a.emitter(0).unwrap().id.clone());
        (a, target)
    }

    #[test]
    fn collider_bindings_round_trip_diff_and_copy_by_identity() {
        let (mut a, target) = fixture();
        let before = a.clone();
        assert!(
            serde_json::to_value(&a)
                .unwrap()
                .get("collider_bindings")
                .is_none()
        );
        a.set_collider_selected(0, target.clone(), true).unwrap();
        a.set_collider_selected(0, target.clone(), true).unwrap();
        assert_eq!(a.collider_bindings[0].emitters.len(), 1);
        let diff = diff_effect_assets(&before, &a);
        assert!(diff.colliders_changed && !diff.systems_changed && !diff.is_empty());
        let doc = AssetDocument::new(AssetData::Effect(a.clone()));
        assert_eq!(doc, AssetDocument::decode(&doc.encode().unwrap()).unwrap());
        a.set_collider_selected(0, target.clone(), false).unwrap();
        assert_eq!(before, a);
        a.set_collider_selected(0, target.clone(), true).unwrap();
        let other = ops::duplicate_collider(&mut a, 0).unwrap();
        assert!(!a.collider_selected(other, &target));
        let copy = ops::duplicate_emitter(&mut a, 0).unwrap();
        let copy_target = ForceEmitter::Particle(a.emitter(copy).unwrap().id.clone());
        assert!(a.collider_selected(0, &copy_target));
        ops::delete_emitter(&mut a, copy).unwrap();
        assert_eq!(a.collider_bindings[0].emitters, vec![target]);
        ops::delete_collider(&mut a, 0).unwrap();
        assert!(a.collider_bindings.is_empty());
    }

    #[test]
    fn collider_bindings_follow_scoped_fire_targets_including_bursts() {
        let (mut a, _) = fixture();
        let i = ops::add_system(&mut a, ops::SystemTemplate::FireSimulation).unwrap();
        let object = a.systems[i].fire().unwrap().objects[0].id.clone();
        let target = ForceEmitter::Fire {
            system: a.systems[i].id.clone(),
            object: object.clone(),
        };
        a.set_collider_selected(0, target.clone(), true).unwrap();
        fire_object_ops::set_burst_mode_in_effect(&mut a, i, 0, true).unwrap();
        assert!(a.collider_selected(0, &target));
        let copy = fire_object_ops::duplicate_in_effect(&mut a, i, 0, ops::new_local_id("source"))
            .unwrap();
        assert_eq!(a.collider_bindings[0].emitters.len(), 2);
        fire_object_ops::delete_in_effect(&mut a, i, copy).unwrap();
        let j = ops::duplicate_system(&mut a, i).unwrap();
        let other = ForceEmitter::Fire {
            system: a.systems[j].id.clone(),
            object,
        };
        assert!(a.collider_selected(0, &other));
        ops::delete_system(&mut a, i).unwrap();
        assert_eq!(a.collider_bindings[0].emitters, vec![other]);
        ops::delete_system(&mut a, i).unwrap();
        assert!(a.collider_bindings.is_empty());
    }

    #[test]
    fn collider_bindings_reject_dangling_duplicate_and_empty_rows() {
        let (mut a, target) = fixture();
        let before = a.clone();
        let invalid = ForceEmitter::Fire {
            system: a.systems[0].id.clone(),
            object: a.emitter(0).unwrap().id.clone(),
        };
        assert!(a.set_collider_selected(0, invalid.clone(), true).is_err());
        assert_eq!(a, before);
        a.set_collider_selected(0, target.clone(), true).unwrap();
        a.collider_bindings.push(a.collider_bindings[0].clone());
        assert!(a.validate().is_err());
        a.collider_bindings.pop();
        for targets in [vec![], vec![invalid], vec![target.clone(), target.clone()]] {
            a.collider_bindings[0].emitters = targets;
            assert!(a.validate().is_err());
        }
        a.collider_bindings[0].emitters = vec![target];
        a.collider_bindings[0].collider = ops::new_local_id("missing");
        assert!(a.validate().is_err());
    }
}
