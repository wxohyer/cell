use super::*;
use crate::{
    asset::{AssetData, AssetDocument},
    effects::{EffectInstance, MAX_PARTICLES},
    runtime::TimeSample,
};

const STAMP: FieldStamp = FieldStamp {
    instance: 41,
    generation: 2,
    cycle: 1,
    step: 17,
};
const ANCHOR: [[f64; 4]; 4] = [
    [0., 2., 0., 0.],
    [-3., 0., 0., 0.],
    [0., 0., -4., 0.],
    [10., 20., 30., 1.],
];

struct Constant(FieldSample);
impl FieldProvider for Constant {
    fn sample_local(&self, _: Vector) -> Option<FieldSample> {
        Some(self.0)
    }
}

fn plane(distance: f64, normal: Vector) -> FieldContact {
    FieldContact {
        distance,
        normal,
        boundary_velocity: [1., 2., 3.],
    }
}

#[test]
fn vectors_planes_and_uniform_wind_follow_their_own_units() {
    let space = FieldSpace::new(ANCHOR).unwrap();
    let sample = FieldSample {
        velocity: Some([1., 2., 3.]),
        acceleration: Some([1., 0., 0.]),
        density: Some(0.6),
        contact: Some(plane(-1., [0.6, 0.8, 0.])),
    };
    let world = space.to_world(sample).unwrap();
    assert_eq!(world.velocity, Some([-6., 2., -12.]));
    assert_eq!(world.acceleration, Some([0., 2., 0.]));
    assert_eq!(world.density, Some(0.6));
    let c = world.contact.unwrap();
    assert_eq!(c.boundary_velocity, [-6., 2., -12.]);
    let norm = (0.8_f64 / 3.).hypot(0.3);
    assert!((c.distance + 1. / norm).abs() < 1e-12);
    assert!((c.normal[0] + 0.8 / 3. / norm).abs() < 1e-12);
    assert!((c.normal[1] - 0.3 / norm).abs() < 1e-12);
    let restored = space.to_local(world).unwrap();
    assert_eq!(restored.velocity, sample.velocity);
    assert!((restored.contact.unwrap().distance + 1.).abs() < 1e-12);
    let wind = EffectWind([2., 0., 0.]);
    assert_eq!(wind.in_local_space(ANCHOR).unwrap().0, [0., -2. / 3., 0.]);
    let mut small = ANCHOR;
    small[1][0] = -0.001;
    assert_eq!(wind.in_local_space(small).unwrap().0, [0., -49.999, 0.]);
    let mut point = [1.; 3];
    FieldSample::from(wind).apply_uniform_acceleration(&mut point, 2.);
    assert_eq!(point, [5., 1., 1.]);
}

#[test]
fn fluid_grid_interpolates_cell_centres_and_has_half_open_bounds() {
    let cells: [_; 8] = std::array::from_fn(|i| FluidCell {
        velocity: [i & 1, (i >> 1) & 1, i >> 2].map(|v| v as f32),
        density: i as f32,
    });
    let grid = FluidGrid::new([-1., 2., 0.], [2., 1., 0.5], [2; 3], &cells).unwrap();
    let centre = grid.sample_local([1., 3., 0.5]).unwrap();
    assert_eq!(centre.velocity, Some([0.5; 3]));
    assert_eq!(centre.density, Some(3.5));
    assert_eq!(grid.sample_local([-1., 2., 0.]).unwrap().density, Some(0.));
    assert_eq!(
        grid.sample_local([2.99, 2.5, 0.75]).unwrap().density,
        Some(5.)
    );
    for p in [[3., 2., 0.], [0., 1.99, 0.], [0., 2., 1.], [f64::NAN; 3]] {
        assert_eq!(grid.sample_local(p), None);
    }
}

#[test]
fn grid_rejects_invalid_geometry_budgets_and_nonphysical_data() {
    let cell = [FluidCell::default()];
    for size in [
        [0, 1, 1],
        [2; 3],
        [usize::MAX; 3],
        [FluidGrid::MAX_CELLS + 1, 1, 1],
    ] {
        assert!(FluidGrid::new([0.; 3], [1.; 3], size, &cell).is_err());
    }
    for spacing in [0., -1., f64::INFINITY, f64::EPSILON / 2.] {
        assert!(FluidGrid::new([1.; 3], [spacing; 3], [1; 3], &cell).is_err());
    }
    for invalid in [
        FluidCell {
            density: -1.,
            ..Default::default()
        },
        FluidCell {
            velocity: [f32::NAN; 3],
            ..Default::default()
        },
    ] {
        assert!(FluidGrid::new([0.; 3], [1.; 3], [1; 3], &[invalid]).is_err());
    }
}

#[test]
fn mixed_frame_uses_completed_step_and_excludes_the_fire_solvers_own_field() {
    let AssetData::Effect(a) = AssetDocument::decode(include_bytes!(
        "../../../../examples/particles/07_campfire_sparks.fx"
    ))
    .unwrap()
    .data
    else {
        unreachable!()
    };
    let mut instance = EffectInstance::default();
    instance.anchors.insert(a.anchors[0].id.clone(), ANCHOR);
    let frame = a
        .compile()
        .unwrap()
        .evaluate(TimeSample::from_ticks(1080.5, 33).unwrap(), &instance)
        .unwrap();
    let fire = &frame.fire[0];
    assert_eq!(fire.phase_ticks, 120.5);
    assert_eq!(fire.local_to_world, ANCHOR);
    let smoke = Constant(FieldSample {
        velocity: Some([1., 0., 0.]),
        ..Default::default()
    });
    let mut snapshot = FieldBindings::new(STAMP);
    snapshot.bind_fire(STAMP, fire, 1., &smoke).unwrap();
    let snapshot = snapshot.freeze();
    let particle = &frame.particles[0];
    assert_eq!(
        snapshot
            .sample_particle(STAMP, particle)
            .unwrap()
            .unwrap()
            .velocity,
        Some([0., 2., 0.])
    );
    assert!(
        snapshot
            .sample_particle(FieldStamp { step: 60, ..STAMP }, particle)
            .is_err()
    );
    assert_eq!(snapshot.sample_fire(STAMP, fire, [0.; 3]).unwrap(), None);
    let fluid = LocalId::new("fluid").unwrap();
    let cells = [FluidCell {
        velocity: [3., 2., 4.],
        density: 1.,
    }];
    let grid = FluidGrid::new([9.5, 19.5, 29.5], [1.; 3], [1; 3], &cells).unwrap();
    let mut snapshot = FieldBindings::new(STAMP);
    snapshot.bind_fire(STAMP, fire, 1., &smoke).unwrap();
    snapshot
        .bind(STAMP, &fluid, FieldSpace::WORLD, 1., &grid)
        .unwrap();
    let snapshot = snapshot.freeze();
    let at_origin = snapshot.sample_fire(STAMP, fire, [0.; 3]).unwrap().unwrap();
    assert_eq!(at_origin.velocity, Some([1., -1., -1.]));
    assert_eq!(at_origin.density, Some(1.));
    assert_eq!(at_origin.acceleration, None);
    assert_eq!(snapshot.sample_fire(STAMP, fire, [1.; 3]).unwrap(), None);
    let cycle = FieldStamp { cycle: 2, ..STAMP };
    let mut next = FieldBindings::new(cycle);
    assert!(next.bind_fire(cycle, fire, 1., &smoke).is_err());
    assert!(next.freeze().sample_fire(cycle, fire, [0.; 3]).is_err());
}

#[test]
fn stable_mixing_distinguishes_missing_and_zero_and_preserves_contact_geometry() {
    let ids = ["a", "b", "c"].map(|s| LocalId::new(s).unwrap());
    let sources = [
        Constant(FieldSample {
            velocity: Some([3.; 3]),
            acceleration: Some([2.; 3]),
            density: Some(2.),
            contact: Some(plane(-1., [1., 0., 0.])),
        }),
        Constant(FieldSample {
            velocity: Some([0.; 3]),
            acceleration: Some([1.; 3]),
            density: Some(1.),
            contact: Some(plane(-1., [0., 1., 0.])),
        }),
        Constant(FieldSample {
            contact: Some(plane(0., [0., 0., 1.])),
            ..Default::default()
        }),
    ];
    for order in [[0, 1, 2], [2, 1, 0]] {
        let mut snapshot = FieldBindings::new(STAMP);
        for i in order {
            snapshot
                .bind(
                    STAMP,
                    &ids[i],
                    FieldSpace::WORLD,
                    [0.5, 1., 1.][i],
                    &sources[i],
                )
                .unwrap();
        }
        let snapshot = snapshot.freeze();
        let result = snapshot
            .sample_world(STAMP, [0.; 3], None)
            .unwrap()
            .unwrap();
        assert_eq!(result.velocity, Some([1.; 3]));
        assert_eq!(result.acceleration, Some([2.; 3]));
        assert_eq!(result.density, Some(2.));
        assert_eq!(result.contact, sources[0].0.contact);
        assert_eq!(
            snapshot
                .sample_world(STAMP, [0.; 3], Some(&ids[0]))
                .unwrap()
                .unwrap()
                .velocity,
            Some([0.; 3])
        );
    }
}

#[test]
fn stale_fields_do_not_survive_rebuilds_or_cross_instances() {
    let id = LocalId::new("wind").unwrap();
    let src = Constant(EffectWind([2., 0., 0.]).into());
    let mut snapshot = FieldBindings::new(STAMP);
    snapshot
        .bind(STAMP, &id, FieldSpace::WORLD, 1., &src)
        .unwrap();
    let snapshot = snapshot.freeze();
    for stamp in [
        FieldStamp {
            instance: 42,
            ..STAMP
        },
        FieldStamp {
            generation: 3,
            ..STAMP
        },
        FieldStamp { cycle: -1, ..STAMP },
        FieldStamp { step: 16, ..STAMP },
    ] {
        assert!(snapshot.sample_world(stamp, [0.; 3], None).is_err());
        assert!(snapshot.feedback(stamp, &id).is_err());
        let mut rebuilt = FieldBindings::new(stamp);
        assert!(
            rebuilt
                .bind(STAMP, &id, FieldSpace::WORLD, 1., &src)
                .is_err()
        );
        assert_eq!(
            rebuilt.freeze().sample_world(stamp, [0.; 3], None).unwrap(),
            None
        );
        let mut rebuilt = FieldBindings::new(stamp);
        rebuilt
            .bind(stamp, &id, FieldSpace::WORLD, 1., &src)
            .unwrap();
        assert_eq!(
            rebuilt.freeze().sample_world(stamp, [0.; 3], None).unwrap(),
            Some(src.0)
        );
    }
}

#[test]
fn invalid_anchors_samples_bindings_and_overflows_fail_closed() {
    for (i, j, x) in [(0, 1, 0.), (3, 0, f64::NAN), (2, 3, 1.)] {
        let mut matrix = ANCHOR;
        matrix[i][j] = x;
        assert!(FieldSpace::new(matrix).is_err());
    }
    for sample in [
        FieldSample {
            density: Some(-1.),
            ..Default::default()
        },
        FieldSample {
            contact: Some(plane(1., [0.; 3])),
            ..Default::default()
        },
        FieldSample {
            velocity: Some([f64::INFINITY; 3]),
            ..Default::default()
        },
    ] {
        assert!(FieldSpace::WORLD.to_world(sample).is_err());
    }
    let ids: Vec<_> = (0..=MAX_EFFECT_SYSTEMS)
        .map(|i| LocalId::new(format!("sys{i}")).unwrap())
        .collect();
    let src = Constant(FieldSample {
        density: Some(f64::MAX),
        ..Default::default()
    });
    let mut snapshot = FieldBindings::new(STAMP);
    for w in [f64::NAN, -1., 1.1] {
        assert!(
            snapshot
                .bind(STAMP, &ids[0], FieldSpace::WORLD, w, &src)
                .is_err()
        );
    }
    snapshot
        .bind(STAMP, &ids[0], FieldSpace::WORLD, 1., &src)
        .unwrap();
    assert!(
        snapshot
            .bind(STAMP, &ids[0], FieldSpace::WORLD, 1., &src)
            .is_err()
    );
    for id in &ids[1..MAX_EFFECT_SYSTEMS] {
        snapshot
            .bind(STAMP, id, FieldSpace::WORLD, 1., &src)
            .unwrap();
    }
    assert!(matches!(
        snapshot.bind(STAMP, &ids[MAX_EFFECT_SYSTEMS], FieldSpace::WORLD, 1., &src),
        Err(AssetError::Budget)
    ));
    let snapshot = snapshot.freeze();
    assert!(snapshot.sample_world(STAMP, [f64::NAN; 3], None).is_err());
    assert!(snapshot.sample_world(STAMP, [0.; 3], None).is_err());
}

#[test]
fn feedback_is_bounded_and_consumed_by_the_target_only_on_the_next_step() {
    let mut snapshot = FieldBindings::new(STAMP);
    let id = LocalId::new("target").unwrap();
    let other = LocalId::new("off").unwrap();
    let src = Constant(FieldSample {
        density: Some(1.),
        ..Default::default()
    });
    snapshot
        .bind(STAMP, &id, FieldSpace::WORLD, 1., &src)
        .unwrap();
    snapshot
        .bind(STAMP, &other, FieldSpace::WORLD, 0., &src)
        .unwrap();
    let snapshot = snapshot.freeze();
    assert!(snapshot.feedback(STAMP, &other).is_err());
    let impulse = FieldImpulse {
        point: [1.; 3],
        impulse: [2.; 3],
    };
    let batch = || {
        let mut q = snapshot.feedback(STAMP, &id).unwrap();
        q.push(impulse).unwrap();
        q
    };
    let next = FieldStamp { step: 18, ..STAMP };
    for stale in [
        STAMP,
        FieldStamp {
            generation: 3,
            ..next
        },
        FieldStamp { step: 19, ..next },
    ] {
        assert!(batch().into_next_step(stale, &id).is_err());
    }
    assert!(batch().into_next_step(next, &other).is_err());
    let mut q = batch();
    assert!(
        q.push(FieldImpulse {
            point: [f64::NAN; 3],
            ..impulse
        })
        .is_err()
    );
    for _ in 1..MAX_PARTICLES {
        q.push(impulse).unwrap();
    }
    assert!(matches!(q.push(impulse), Err(AssetError::Budget)));
    assert_eq!(
        snapshot.sample_world(STAMP, [0.; 3], None).unwrap(),
        Some(src.0)
    );
    assert_eq!(
        q.into_next_step(next, &id).unwrap(),
        vec![impulse; MAX_PARTICLES]
    );
    let end = FieldStamp {
        step: u32::MAX,
        ..STAMP
    };
    let mut last = FieldBindings::new(end);
    last.bind(end, &id, FieldSpace::WORLD, 1., &src).unwrap();
    assert!(matches!(
        last.freeze().feedback(end, &id),
        Err(AssetError::Budget)
    ));
}
