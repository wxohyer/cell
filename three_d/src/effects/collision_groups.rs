//! One smoke grid can only have one solid mask. Keep distinct selections in
//! separate grids without changing the system IDs used by playback controls.
use super::*;
use crate::asset::{AssetError, AssetResult};
use math::core::{Affine3d, quaternion_from_euler_xyz_f64};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

impl FireSimulationDefinition {
    pub fn same_emitter_set(&self, other: &Self) -> bool {
        fn sources(sim: &FireSimulationDefinition) -> impl Iterator<Item = &LocalId> {
            sim.objects
                .iter()
                .filter(|o| matches!(o.kind, FireObjectKind::Emitter(_)))
                .map(|o| &o.id)
        }
        sources(self).count() == sources(other).count()
            && sources(self).all(|id| sources(other).any(|candidate| candidate == id))
    }
}

impl EffectAsset {
    pub(super) fn validate_collision_groups(&self) -> AssetResult<()> {
        let mut count = 0;
        for i in 0..self.systems.len() {
            let layers = self.projected_fire_groups(i);
            count += layers.len();
            if count > MAX_FIRE_SYSTEMS {
                return Err(AssetError::Invalid(
                    "烟火碰撞组合超出流场数量上限，请合并发射器的碰撞选择",
                ));
            }
            for layer in layers {
                if let Cow::Owned(sim) = layer {
                    sim.validate()?;
                }
            }
        }
        Ok(())
    }

    pub fn projected_fire_groups(&self, index: usize) -> Vec<Cow<'_, FireSimulationDefinition>> {
        let Some(source) = self.projected_fire(index) else {
            return vec![];
        };
        let system = &self.systems[index].id;
        let mut groups = BTreeMap::<Vec<usize>, Vec<&LocalId>>::new();
        for obj in &source.objects {
            if matches!(obj.kind, FireObjectKind::Emitter(_)) {
                let target = ForceEmitter::Fire {
                    system: system.clone(),
                    object: obj.id.clone(),
                };
                let selected = self
                    .colliders
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| {
                        (c.enabled && self.collider_selected(i, &target)).then_some(i)
                    })
                    .collect();
                groups.entry(selected).or_default().push(&obj.id);
            }
        }
        if groups.keys().all(Vec::is_empty) {
            return vec![source];
        }
        groups
            .into_iter()
            .map(|(selected, ids)| {
                let mut layer = source.as_ref().clone();
                layer.objects.retain_mut(|obj| match &mut obj.kind {
                    FireObjectKind::Emitter(_) => ids.contains(&&obj.id),
                    FireObjectKind::Force(FireForce {
                        targets: Some(targets),
                        ..
                    }) => {
                        targets.retain(|id| ids.contains(&id));
                        !targets.is_empty()
                    }
                    _ => true,
                });
                for i in selected {
                    let mut collider = self.colliders[i].clone();
                    if layer.objects.iter().any(|o| o.id == collider.id) {
                        collider.id = ops::next_unique_local_id(
                            "effect_collider",
                            layer.objects.iter().map(|o| &o.id),
                        );
                    }
                    layer.objects.push(collider);
                }
                Cow::Owned(layer)
            })
            .collect()
    }

    pub(super) fn particle_solids(&self) -> BTreeMap<LocalId, Arc<[Solid]>> {
        let mut result = BTreeMap::<LocalId, Vec<Solid>>::new();
        for binding in &self.collider_bindings {
            let Some(obj) = self
                .colliders
                .iter()
                .find(|o| o.enabled && o.id == binding.collider)
            else {
                continue;
            };
            let FireObjectKind::Collider(c) = obj.kind else {
                continue;
            };
            let solid = Solid::new(c);
            for target in &binding.emitters {
                if let ForceEmitter::Particle(id) = target {
                    result.entry(id.clone()).or_default().push(solid);
                }
            }
        }
        result.into_iter().map(|(id, v)| (id, v.into())).collect()
    }
}

// Transform to a unit sphere or [-1,1] box once per compiled binding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Solid {
    local: Affine3d,
    sphere: bool,
}

impl Solid {
    fn new(c: FireCollider) -> Self {
        let shape = c.effective_shape();
        let scale = match shape {
            FireColliderShape::Ellipsoid { radii } => radii.map(f64::from),
            FireColliderShape::Sphere { radius } => [radius as f64; 3],
            FireColliderShape::Box { size } => size.map(|v| v as f64 * 0.5),
        };
        let rotation =
            quaternion_from_euler_xyz_f64(c.rotation.map(|r| f64::from(r).to_radians())).unwrap();
        let pose =
            Affine3d::from_scale_rotation_translation(scale, rotation, c.position.map(f64::from));
        Self {
            local: pose.try_inverse().unwrap(),
            sphere: !matches!(shape, FireColliderShape::Box { .. }),
        }
    }

    // First entering fraction. A particle born inside may exit freely.
    fn entry(&self, start: [f64; 3], end: [f64; 3]) -> Option<f64> {
        let p = self.local.transform_point(start);
        let d = self
            .local
            .transform_vector(std::array::from_fn(|i| end[i] - start[i]));
        // The final, fractional lifetime step may end on a face to within a
        // few ulps. Bound the tolerance in unit space even for very fast rays.
        let speed = d.into_iter().map(f64::abs).fold(0., f64::max);
        if speed == 0. {
            return None;
        }
        let limit = 1. + 1e-12 / speed;
        if self.sphere {
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let b = dot(p, d);
            let c = dot(p, p) - 1.;
            let disc = b * b - dot(d, d) * c;
            if b >= 0. || c < 0. || disc < 0. {
                return None;
            }
            let t = c / (-b + disc.sqrt());
            return (t <= limit).then_some(t.min(1.));
        }
        let (mut near, mut far) = (f64::NEG_INFINITY, limit);
        for i in 0..3 {
            if d[i] == 0. {
                if p[i].abs() > 1. {
                    return None;
                }
                continue;
            }
            let a = (-1. - p[i]) / d[i];
            let b = (1. - p[i]) / d[i];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near > far {
                return None;
            }
        }
        (near >= 0.).then_some(near.min(1.))
    }
}

type Point = [f64; 3];

struct Contact {
    t: f64,
    point: Point,
    normal: Point,
}

fn contact(solids: &[Solid], start: Point, end: Point) -> Option<Contact> {
    let (t, solid) = solids
        .iter()
        .filter_map(|s| Some((s.entry(start, end)?, s)))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let point = std::array::from_fn(|i| start[i] + (end[i] - start[i]) * t);
    let mut local = solid.local.transform_point(point);
    if !solid.sphere {
        let axis = (0..3)
            .max_by(|&a, &b| local[a].abs().total_cmp(&local[b].abs()))
            .unwrap();
        let sign = local[axis].signum();
        local = [0.; 3];
        local[axis] = sign;
    }
    // Normals transform by the transpose of world-to-unit, including box aspect ratio.
    let columns = solid.local.columns();
    let n: Point = std::array::from_fn(|i| evaluate::dot(columns[i], local));
    let length = evaluate::dot(n, n).sqrt();
    Some(Contact {
        t,
        point,
        normal: n.map(|x| x / length),
    })
}

/// Reconstruct from fixed lifetime knots, so random seeks and trail samples
/// see exactly the same impulses. Velocity is displacement per knot interval.
pub(super) fn sample_motion(
    solids: &[Solid],
    settings: ParticleCollision,
    u: f64,
    free: impl Fn(f64) -> Point,
) -> Option<Point> {
    const STEPS: usize = 16;
    let mut base = free(0.);
    let mut position = base;
    let mut impulse = [0.; 3];
    let mut collided = false;
    let mut hits_left = 16;
    for step in 0..STEPS {
        let next = free((step + 1) as f64 / STEPS as f64);
        let delta: Point = std::array::from_fn(|i| next[i] - base[i]);
        let mut velocity: Point = std::array::from_fn(|i| delta[i] + impulse[i]);
        let span = (u * STEPS as f64 - step as f64).min(1.);
        let mut remaining = span;
        while remaining > 0. {
            let end = std::array::from_fn(|i| position[i] + velocity[i] * remaining);
            let Some(hit) = contact(solids, position, end) else {
                position = end;
                break;
            };
            match settings.response {
                CollisionResponse::Destroy => return None,
                CollisionResponse::Stick => return Some(hit.point),
                _ if hits_left == 0 => return Some(hit.point),
                _ => {}
            }
            hits_left -= 1;
            collided = true;
            let bounce = if settings.response == CollisionResponse::Bounce {
                settings.restitution
            } else {
                0.
            };
            let vn = evaluate::dot(velocity, hit.normal);
            velocity = std::array::from_fn(|i| {
                let normal = vn * hit.normal[i];
                (velocity[i] - normal) * (1. - settings.friction) - normal * bounce
            });
            impulse = std::array::from_fn(|i| velocity[i] - delta[i]);
            // Keep the next sweep outside, including grazing contacts on a rotated face.
            position = std::array::from_fn(|i| hit.point[i] + hit.normal[i] * 1e-9);
            remaining *= 1. - hit.t;
        }
        if span < 1. {
            break;
        }
        base = next;
        if !collided {
            position = base;
        }
    }
    Some(if collided { position } else { free(u) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::TimeSample;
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
    fn ellipsoid_contact_uses_rotated_local_radii_and_inverse_transpose_normal() {
        let mut c = FireCollider {
            position: [0.; 3],
            rotation: [0., 0., 90.],
            scale: [2., 1., 0.5],
            shape: FireColliderShape::Ellipsoid { radii: [1.; 3] },
        };
        let solid = Solid::new(c);
        let hit = contact(&[solid], [3., 1., 0.], [0., 1., 0.]).unwrap();
        assert!((hit.point[0] - 0.75_f64.sqrt()).abs() < 1e-8);
        assert!((hit.normal[1] / hit.normal[0] - 0.25 / hit.point[0]).abs() < 1e-8);
        assert!(contact(&[solid], [3., 0., 0.51], [-3., 0., 0.51]).is_none());
        c.shape = FireColliderShape::Sphere { radius: 1. };
        assert_eq!(solid, Solid::new(c));
        assert!(matches!(c.shape, FireColliderShape::Sphere { .. }));
    }

    #[test]
    fn ellipsoid_codec_validates_local_and_scaled_radii() {
        let mut c = FireCollider::default();
        let old = serde_json::to_value(c).unwrap();
        assert!(old.get("scale").is_none());
        assert_eq!(serde_json::from_value::<FireCollider>(old).unwrap(), c);
        c.shape = FireColliderShape::Ellipsoid {
            radii: [1., 2., 0.5],
        };
        c.scale = [2., 3., 1.];
        c.validate().unwrap();
        assert_eq!(
            serde_json::from_slice::<FireCollider>(&serde_json::to_vec(&c).unwrap()).unwrap(),
            c
        );
        for x in [0., -1., f32::NAN, 33.] {
            c.scale[0] = x;
            assert!(c.validate().is_err());
        }
        c.scale = [1.; 3];
        c.shape = FireColliderShape::Ellipsoid {
            radii: [0.5, 0., 1.],
        };
        assert!(c.validate().is_err());
    }

    #[test]
    fn rotated_thin_box_and_sphere_take_nearest_entry() {
        let thin = Solid::new(FireCollider {
            position: [2., 0., 0.],
            rotation: [0., 90., 0.],
            scale: [1.; 3],
            shape: FireColliderShape::Box {
                size: [4., 4., 0.02],
            },
        });
        let sphere = Solid::new(FireCollider {
            position: [5., 0., 0.],
            rotation: [0.; 3],
            scale: [1.; 3],
            shape: FireColliderShape::Sphere { radius: 1. },
        });
        for pair in [[sphere, thin], [thin, sphere]] {
            let p = contact(&pair, [0.; 3], [100., 0., 0.]).unwrap().point;
            assert!((p[0] - 1.99).abs() < 1e-6);
        }
        assert!(sphere.entry([5., 0., 0.], [7., 0., 0.]).is_none());
        assert!(sphere.entry([0., 2., 0.], [9., 2., 0.]).is_none());
        assert_eq!(sphere.entry([0.; 3], [8., 0., 0.]), Some(0.5));
    }

    #[test]
    fn selected_particles_stop_while_siblings_continue() {
        let mut a = ops::ParticlePreset::Fountain.build("particle");
        let e = a.emitter_mut(0).unwrap();
        e.transform = EffectTransform::default();
        e.lifetime_ticks = [120; 2];
        e.motion = Motion::Ballistic {
            speed: [10.; 2],
            cone_degrees: 0.,
            acceleration: [0.; 3],
        };
        let id = e.id.clone();
        ops::duplicate_emitter(&mut a, 0).unwrap();
        let before = frame(&a);
        for sphere in [false, true] {
            let i = ops::add_collider(
                &mut a,
                if sphere {
                    ops::ColliderPrimitive::Sphere
                } else {
                    ops::ColliderPrimitive::Box
                },
            )
            .unwrap();
            let FireObjectKind::Collider(c) = &mut a.colliders[i].kind else {
                unreachable!()
            };
            c.position = [0., 0., if sphere { 1.5 } else { 3.5 }];
            a.set_collider_selected(i, ForceEmitter::Particle(id.clone()), true)
                .unwrap();
        }
        let after = frame(&a);
        assert_eq!(after, frame(&a));
        assert!(
            after
                .particles
                .iter()
                .any(|p| p.id.emitter == id && (p.position[2] - 1.).abs() < 1e-6)
        );
        assert!(
            after
                .particles
                .iter()
                .any(|p| p.id.emitter != id && p.position[2] > 3.)
        );
        for c in &mut a.colliders {
            c.enabled = false
        }
        assert_eq!(frame(&a), before);
    }

    #[test]
    fn responses_preserve_the_remaining_time_and_change_only_the_expected_velocity() {
        let wall = Solid::new(FireCollider {
            position: [1.5, 0., 0.],
            rotation: [0.; 3],
            scale: [1.; 3],
            shape: FireColliderShape::Box {
                size: [1., 20., 20.],
            },
        });
        let sample = |response, restitution, friction, u| {
            sample_motion(
                &[wall],
                ParticleCollision {
                    response,
                    restitution,
                    friction,
                },
                u,
                |t| [4. * t, 2. * t, 0.],
            )
        };
        use CollisionResponse::*;
        for (mode, r, f, x, y) in [
            (Stick, 1., 0., 1., 0.5),
            (Slide, 1., 0., 1., 2.),
            (Slide, 0., 1., 1., 0.5),
            (Bounce, 0.5, 0.25, -0.5, 1.625),
            (Bounce, 1., 1., -2., 0.5),
            (Bounce, 0., 0., 1., 2.),
        ] {
            let p = sample(mode, r, f, 1.).unwrap();
            assert!(
                (p[0] - x).abs() < 1e-7 && (p[1] - y).abs() < 1e-7,
                "{mode:?} {p:?}"
            );
        }
        assert!(sample(Destroy, 0., 0., 0.25).is_none());
        assert_eq!(sample(Destroy, 0., 0., 0.125), Some([0.5, 0.25, 0.]));
    }

    #[test]
    fn bounce_can_reach_a_second_solid_within_the_same_step() {
        let ball = |x| {
            Solid::new(FireCollider {
                position: [x, 0., 0.],
                rotation: [0.; 3],
                scale: [1.; 3],
                shape: FireColliderShape::Sphere { radius: 0.5 },
            })
        };
        let settings = ParticleCollision {
            response: CollisionResponse::Bounce,
            restitution: 1.,
            friction: 0.,
        };
        let sample = |u| {
            sample_motion(&[ball(1.5), ball(-1.5)], settings, u, |t| [64. * t, 0., 0.]).unwrap()[0]
        };
        assert!(sample(0.0625).abs() < 1e-7);
        assert!((sample(0.03125)).abs() < 1e-7);
        assert!(sample(0.0625).abs() < 1e-7);
    }

    #[test]
    fn destroy_removes_draws_only_from_bound_emitter() {
        let mut a = ops::ParticlePreset::Fountain.build("destroy");
        let e = a.emitter_mut(0).unwrap();
        e.transform = EffectTransform::default();
        e.motion = Motion::Ballistic {
            speed: [10.; 2],
            cone_degrees: 0.,
            acceleration: [0.; 3],
        };
        e.collision.response = CollisionResponse::Destroy;
        let id = e.id.clone();
        ops::duplicate_emitter(&mut a, 0).unwrap();
        ops::add_collider(&mut a, ops::ColliderPrimitive::Sphere).unwrap();
        let FireObjectKind::Collider(c) = &mut a.colliders[0].kind else {
            unreachable!()
        };
        c.position = [0., 0., 1.5];
        let before = frame(&a);
        a.set_collider_selected(0, ForceEmitter::Particle(id.clone()), true)
            .unwrap();
        let after = frame(&a);
        assert!(after.particles.len() < before.particles.len());
        assert_eq!(
            after.particles,
            before
                .particles
                .into_iter()
                .filter(|p| p.id.emitter != id || p.position[2] < 1.)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn fire_split_respects_budget_and_recombines() {
        let mut a = ops::ParticlePreset::Fountain.build("fire");
        let i = ops::add_system(&mut a, ops::SystemTemplate::FireSimulation).unwrap();
        let id = LocalId::new("second").unwrap();
        fire_object_ops::duplicate_in_effect(&mut a, i, 0, id.clone()).unwrap();
        let target = ForceEmitter::Fire {
            system: a.systems[i].id.clone(),
            object: id,
        };
        let c = ops::add_collider(&mut a, ops::ColliderPrimitive::Box).unwrap();
        a.set_collider_selected(c, target.clone(), true).unwrap();
        let f = frame(&a);
        assert_eq!(f.fire.len(), 2);
        for layer in f.fire {
            let objects = &layer.definition.objects;
            assert_eq!(
                objects.len(),
                if objects[0].id.as_str() == "second" {
                    2
                } else {
                    1
                }
            );
        }
        a.set_collider_selected(c, target.clone(), false).unwrap();
        assert_eq!(frame(&a).fire.len(), 1);
        for _ in 1..MAX_FIRE_SYSTEMS {
            ops::add_system(&mut a, ops::SystemTemplate::FireSimulation).unwrap();
        }
        assert!(a.set_collider_selected(c, target, true).is_err());
        assert!(a.collider_bindings.is_empty());
    }
}
