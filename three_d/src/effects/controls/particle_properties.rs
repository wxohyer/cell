//! Sparse, instance-local overrides. Motion variants and referenced paths remain authored.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EmitterProperty {
    Position([f64; 3]),
    Rotation([f64; 4]),
    Scale([f64; 3]),
    Acceleration([f64; 3]),
    ConeDegrees(f64),
    PathRadius(f64),
    Friction(f64),
    Restitution(f64),
    CollisionResponse(CollisionResponse),
    Intensity(f64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ParticleOverrides {
    position: Option<[f64; 3]>,
    rotation: Option<[f64; 4]>,
    scale: Option<[f64; 3]>,
    acceleration: Option<[f64; 3]>,
    cone: Option<f64>,
    radius: Option<f64>,
    friction: Option<f64>,
    restitution: Option<f64>,
    response: Option<CollisionResponse>,
    intensity: Option<f64>,
}

impl EffectControls {
    pub fn set_emitter_property(
        &mut self,
        asset: &EffectAsset,
        id: &LocalId,
        property: EmitterProperty,
    ) -> AssetResult<()> {
        let e = asset
            .emitters()
            .find(|e| &e.id == id)
            .ok_or(AssetError::Invalid("unknown effect emitter"))?;
        let mut next = self
            .particle_properties
            .get(id)
            .cloned()
            .unwrap_or_default();
        match property {
            EmitterProperty::Position(v) => next.position = Some(v),
            EmitterProperty::Rotation(v) => next.rotation = Some(v),
            EmitterProperty::Scale(v) => next.scale = Some(v),
            EmitterProperty::Acceleration(v) => {
                require(
                    matches!(e.motion, Motion::Ballistic { .. })
                        && v.iter().all(|x| x.abs() <= 100.),
                    "particle ballistic acceleration",
                )?;
                next.acceleration = Some(v);
            }
            EmitterProperty::ConeDegrees(v) => {
                require(
                    matches!(e.motion, Motion::Ballistic { .. }) && (0.0..=180.).contains(&v),
                    "particle ballistic cone",
                )?;
                next.cone = Some(v);
            }
            EmitterProperty::PathRadius(v) => {
                require(
                    matches!(e.motion, Motion::Path { .. }) && (0.0..=1.).contains(&v),
                    "particle path radius",
                )?;
                next.radius = Some(v);
            }
            EmitterProperty::Friction(v) => {
                require((0.0..=1.).contains(&v), "particle friction")?;
                next.friction = Some(v);
            }
            EmitterProperty::Restitution(v) => {
                require((0.0..=1.).contains(&v), "particle restitution")?;
                next.restitution = Some(v);
            }
            EmitterProperty::CollisionResponse(v) => next.response = Some(v),
            EmitterProperty::Intensity(v) => {
                require((0.0..=16.).contains(&v), "particle output intensity")?;
                next.intensity = Some(v);
            }
        }
        next.transform(e).validate()?;
        self.particle_properties.insert(id.clone(), next);
        Ok(())
    }

    pub fn particle_system_control(&self, id: &LocalId) -> Option<&ParticleSystemControl> {
        self.particle_systems.get(id)
    }
    pub fn emitter_transform(&self, e: &Emitter) -> EffectTransform {
        self.particle_properties
            .get(&e.id)
            .map_or(e.transform, |p| p.transform(e))
    }
    pub fn emitter_collision(&self, e: &Emitter) -> ParticleCollision {
        let mut c = e.collision;
        if let Some(p) = self.particle_properties.get(&e.id) {
            c.friction = p.friction.unwrap_or(c.friction);
            c.restitution = p.restitution.unwrap_or(c.restitution);
            c.response = p.response.unwrap_or(c.response);
        }
        c
    }
    pub fn emitter_intensity(&self, e: &Emitter) -> f64 {
        self.particle_properties
            .get(&e.id)
            .and_then(|p| p.intensity)
            .unwrap_or(e.output.intensity)
    }
    pub fn emitter_motion(&self, e: &Emitter) -> Motion {
        let p = self.particle_properties.get(&e.id);
        match &e.motion {
            Motion::Ballistic {
                speed,
                cone_degrees,
                acceleration,
            } => Motion::Ballistic {
                speed: self.speeds.get(&e.id).map_or(*speed, |&v| [v, v]),
                cone_degrees: p.and_then(|p| p.cone).unwrap_or(*cone_degrees),
                acceleration: p.and_then(|p| p.acceleration).unwrap_or(*acceleration),
            },
            Motion::Path { path, radius } => Motion::Path {
                path: path.clone(),
                radius: p.and_then(|p| p.radius).unwrap_or(*radius),
            },
        }
    }
    pub fn emitter_velocity_override(&self, id: &LocalId) -> Option<[f64; 3]> {
        self.velocities.get(id).copied()
    }
    pub fn emitter_lifetime_ticks(&self, e: &Emitter) -> [u32; 2] {
        self.lifetimes
            .get(&e.id)
            .map_or(e.lifetime_ticks, |&v| [v, v])
    }
    pub fn emitter_size_multiplier(&self, id: &LocalId) -> f64 {
        self.sizes.get(id).copied().unwrap_or(1.)
    }
    pub fn emitter_tint(&self, id: &LocalId) -> [f32; 4] {
        self.tints.get(id).copied().unwrap_or([1.; 4])
    }
    pub fn emitter_size_value(&self, e: &Emitter) -> AssetResult<f64> {
        self.size_overrides
            .get(&e.id)
            .copied()
            .or_else(|| e.size_over_life.first().map(|key| key.value))
            .ok_or(AssetError::Invalid("missing particle size"))
    }
    /// Local appearance before instance tint and world scale.
    pub fn sample_emitter_appearance(
        &self,
        e: &Emitter,
        phase: f64,
    ) -> AssetResult<(f64, [f32; 4])> {
        require(
            (0.0..=1.).contains(&phase)
                && e.size_over_life.len() >= 2
                && e.color_over_life.len() >= 2,
            "particle appearance phase or curve",
        )?;
        let size = self
            .size_overrides
            .get(&e.id)
            .copied()
            .unwrap_or_else(|| evaluate::sample_scalar(&e.size_over_life, phase));
        let color = evaluate::sample_array(&e.color_over_life, phase);
        let tint = self.emitter_tint(&e.id);
        Ok((
            size * self.emitter_size_multiplier(&e.id),
            std::array::from_fn(|i| color[i] as f32 * tint[i]),
        ))
    }
}
impl ParticleOverrides {
    fn transform(&self, e: &Emitter) -> EffectTransform {
        EffectTransform {
            translation: self.position.unwrap_or(e.transform.translation),
            rotation: self.rotation.unwrap_or(e.transform.rotation),
            scale: self.scale.unwrap_or(e.transform.scale),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::ops::ParticlePreset;
    #[test]
    fn live_properties_are_atomic_and_clear_restores_the_same_births() {
        let mut asset = ParticlePreset::Fountain.build("particles");
        asset.systems[0]
            .particles_mut()
            .unwrap()
            .emitters
            .truncate(1);
        let emitter = asset.emitter_mut(0).unwrap();
        emitter.motion = Motion::Ballistic {
            speed: [1., 2.],
            cone_degrees: 30.,
            acceleration: [0.; 3],
        };
        emitter.transform = EffectTransform::default();
        emitter.bursts = vec![Burst { tick: 0, count: 1 }];
        emitter.window[0] = 0;
        let program = asset.compile().unwrap();
        let e = asset.emitter(0).unwrap();
        let t = TimeSample::from_ticks(1., 1).unwrap();
        let draw = |c: &EffectControls| {
            program
                .evaluate_controlled(t, &EffectInstance::default(), c)
                .unwrap()
                .particles
        };
        let mut c = EffectControls::default();
        let base = draw(&c);
        assert!(!base.is_empty());
        for change in [
            EmitterProperty::Intensity(3.),
            EmitterProperty::Position([2., 0., 0.]),
            EmitterProperty::Friction(0.75),
            EmitterProperty::CollisionResponse(CollisionResponse::Bounce),
        ] {
            c.set_emitter_property(&asset, &e.id, change).unwrap();
        }
        assert!(c.is_emitter_overridden(&e.id));
        assert_eq!(c.emitter_collision(e).friction, 0.75);
        assert_eq!(c.emitter_collision(e).response, CollisionResponse::Bounce);
        let changed = draw(&c);
        assert_eq!(changed[0].id, base[0].id);
        assert!((changed[0].position[0] - base[0].position[0] - 2.).abs() < 1e-8);
        assert_eq!(changed[0].output.intensity, 3.);
        let snapshot = c.clone();
        for invalid in [
            EmitterProperty::Scale([0.; 3]),
            EmitterProperty::Intensity(17.),
            EmitterProperty::Restitution(f64::NAN),
            EmitterProperty::PathRadius(0.2),
            EmitterProperty::ConeDegrees(181.),
            EmitterProperty::Acceleration([f64::INFINITY; 3]),
        ] {
            assert!(c.set_emitter_property(&asset, &e.id, invalid).is_err());
            assert_eq!(c, snapshot);
        }
        c.set_emitter_property(&asset, &e.id, EmitterProperty::Acceleration([10., 0., 0.]))
            .unwrap();
        assert_ne!(draw(&c)[0].position, changed[0].position);
        c.set_emitter_size_value(&asset, &e.id, 4.).unwrap();
        c.set_emitter_size(&asset, &e.id, 0.5).unwrap();
        assert_eq!(c.sample_emitter_appearance(e, 0.5).unwrap().0, 2.);
        assert!(c.sample_emitter_appearance(e, f64::NAN).is_err());
        c.clear_emitter_overrides(&asset, &e.id, t).unwrap();
        assert_eq!(draw(&c), base);
        assert!(!c.is_emitter_overridden(&e.id));
    }
}
