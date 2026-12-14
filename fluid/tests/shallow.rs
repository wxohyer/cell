use cell_fluid::{Cell, DT, Error, MAX_SUBSTEPS, Rect, Scene, Simulation, WIDTH};

fn advance(s: &mut Simulation, steps: usize) {
    for _ in 0..steps {
        s.step().unwrap();
        let stats = s.stats();
        assert!((1..=MAX_SUBSTEPS).contains(&stats.substeps));
        assert!(stats.max_speed.is_finite() && stats.max_wave_speed.is_finite());
        assert!(stats.min_depth >= 0. && stats.max_depth.is_finite());
        assert!(stats.error.abs() < 1e-3 * stats.volume.max(1.));
    }
}

#[test]
fn still_pool_remains_level_after_ten_seconds() {
    let mut s = Simulation::new(64, Scene::Still).unwrap();
    advance(&mut s, 600);
    assert_eq!(s.stats().step, 600);
    assert_eq!(s.stats().volume, 64.);
    assert_eq!(s.stats().max_speed, 0.);
    assert!(s.cells().iter().all(|c| (c.h - 1.).abs() < 1e-4));
}

#[test]
fn radial_wave_propagates_and_reflects_without_losing_water() {
    let mut s = Simulation::new(64, Scene::Ripples).unwrap();
    let initial = s.stats().volume;
    let probe = 64 * 32 + 54;
    let mut outgoing = 0_f32;
    let mut reflected = 0_f32;
    for i in 0..600 {
        advance(&mut s, 1);
        let speed = s.cells()[probe].u;
        if i < 90 {
            outgoing = outgoing.max(speed);
        } else {
            reflected = reflected.min(speed);
        }
    }
    assert!(
        outgoing > 0.02 && reflected < -0.01,
        "{outgoing} {reflected}"
    );
    assert!((s.stats().volume - initial).abs() < initial * 0.001);
    assert_eq!(s.stats().correction, 0.);
}

#[test]
fn dam_break_moves_water_towards_the_shallower_side() {
    let mut s = Simulation::new(64, Scene::Dam).unwrap();
    advance(&mut s, 40);
    let line = &s.cells()[32 * 64..33 * 64];
    assert!(line[20].h < 1. && line[26].h > 0.2);
    assert!(line[24].u > 0.7);
    assert!(line.iter().all(|c| c.v.abs() < 1e-5));
}

fn isolated_inlet(wall: Rect) -> Simulation {
    Simulation::with_baffles(64, Scene::Inlet, &[wall]).unwrap()
}

#[test]
fn a_closed_wall_is_watertight_and_an_open_end_allows_flow() {
    let wall = Rect {
        min: [3.6, 0.],
        max: [4.4, WIDTH],
    };
    let mut closed = isolated_inlet(wall);
    let mut open = isolated_inlet(Rect {
        min: [3.6, 2.],
        max: [4.4, 6.],
    });
    advance(&mut closed, 360);
    advance(&mut open, 360);
    for (i, cell) in closed.cells().iter().enumerate() {
        let x = (i % 64) as f32 * WIDTH / 64. + WIDTH / 128.;
        let z = (i / 64) as f32 * WIDTH / 64. + WIDTH / 128.;
        assert_eq!(cell.solid, closed.baffles()[0].contains(x, z));
        if cell.solid || x > 4.4 {
            assert_eq!((cell.h, cell.u, cell.v), (0., 0., 0.));
        }
    }
    assert!(open.cells().chunks(64).any(|r| r[44].h > 0.005));
    assert_eq!(closed.stats().outflow, 0.);
}

#[test]
fn inlet_fills_an_empty_domain_and_outlet_never_overdraws() {
    let mut s = Simulation::new(64, Scene::Inlet).unwrap();
    assert_eq!(s.stats().volume, 0.);
    s.controls.inflow = 0.;
    advance(&mut s, 2);
    assert_eq!(s.stats().outflow, 0.);
    s.controls.inflow = 1.;
    advance(&mut s, 360);
    assert!((s.stats().inflow - 6.).abs() < 1e-5);
    assert!(s.stats().outflow > 0.);
    let filled = s.stats().volume;
    s.controls.inflow = 0.;
    s.controls.outflow = 4.;
    advance(&mut s, 360);
    assert!(s.stats().volume < filled);
    assert!(s.stats().outflow <= s.stats().inflow + 1e-5);
}

#[test]
fn fully_exposed_outlet_draws_only_available_water_and_leaves_dry_cells() {
    let walls = [
        Rect {
            min: [0., 0.],
            max: [7., 8.],
        },
        Rect {
            min: [7.75, 0.],
            max: [8., 8.],
        },
        Rect {
            min: [7., 0.],
            max: [7.75, 3.],
        },
        Rect {
            min: [7., 5.],
            max: [7.75, 8.],
        },
    ];
    let mut s = Simulation::with_baffles(64, Scene::Still, &walls).unwrap();
    s.controls.inflow = 2.; // inlet completely covered
    s.controls.outflow = 4.;
    advance(&mut s, 60);
    assert_eq!(s.stats().volume, 0.);
    assert_eq!(s.stats().inflow, 0.);
    assert!((s.stats().outflow - 1.5).abs() < 1e-5);
    assert!(
        s.cells()
            .iter()
            .all(|c| c.h == 0. && c.u == 0. && c.v == 0.)
    );
}

#[test]
fn force_uses_seconds_and_damping_opposes_flow() {
    let mut s = Simulation::new(64, Scene::Still).unwrap();
    s.controls.force = [1., -2.];
    s.controls.damping = 0.;
    advance(&mut s, 1);
    let probe = 32 * 64 + 32;
    let Cell { u, v, .. } = s.cells()[probe];
    assert!((u - DT).abs() < 1e-6 && (v + 2. * DT).abs() < 1e-6);
    s.controls.force = [0., 0.];
    s.controls.damping = 1.;
    advance(&mut s, 1);
    assert!(s.cells()[probe].u < u && s.cells()[probe].u > 0.);
}

#[test]
fn queued_impulse_survives_rejection_and_is_applied_only_once() {
    let mut s = Simulation::new(64, Scene::Still).unwrap();
    let mut reference = Simulation::new(64, Scene::Still).unwrap();
    let cells = s.cells().to_vec();
    let stats = s.stats();
    s.disturb(4., 4., 1., 1.).unwrap();
    s.controls.inflow = f32::NAN;
    assert_eq!(s.step(), Err(Error::Controls));
    assert_eq!(cells, s.cells());
    assert_eq!(stats, s.stats());
    s.controls.inflow = 0.;
    reference.disturb(4., 4., 1., 1.).unwrap();
    for _ in 0..2 {
        advance(&mut s, 1);
        advance(&mut reference, 1);
        assert_eq!(s.cells(), reference.cells());
    }
    assert!(s.cells()[32 * 64 + 35].u > 0.1);
    assert!(s.cells()[32 * 64 + 28].u < -0.1);
    assert!(s.stats().max_speed < 1.);
}

#[test]
fn stability_failure_rolls_back_water_and_counters() {
    let mut s = Simulation::new(128, Scene::Baffle).unwrap();
    advance(&mut s, 1);
    let state = s.cells().to_vec();
    let stats = s.stats();
    for _ in 0..6 {
        s.disturb(1.5, 4., 1., 8.).unwrap();
    }
    assert_eq!(s.step(), Err(Error::Stability));
    assert_eq!(s.step(), Err(Error::Stability));
    assert_eq!(state, s.cells());
    assert_eq!(stats, s.stats());
}

#[test]
fn invalid_or_excessive_input_is_rejected() {
    for n in [0, 15, 257, usize::MAX] {
        assert!(matches!(
            Simulation::new(n, Scene::Still),
            Err(Error::Resolution)
        ));
    }
    for rect in [
        Rect {
            min: [0., 0.],
            max: [8., 8.],
        },
        Rect {
            min: [0., 0.],
            max: [f32::NAN, 8.],
        },
        Rect {
            min: [1., 3.],
            max: [1., 4.],
        },
        Rect {
            min: [0., 0.],
            max: [0.0001, 0.0001],
        },
    ] {
        assert!(matches!(
            Simulation::with_baffles(64, Scene::Still, &[rect]),
            Err(Error::Geometry)
        ));
    }
    let mut s = Simulation::new(64, Scene::Inlet).unwrap();
    assert_eq!(s.disturb(f32::INFINITY, 0., 1., 1.), Err(Error::Impulse));
    assert_eq!(s.disturb(0., 0., 0., 1.), Err(Error::Impulse));
    for _ in 0..32 {
        s.disturb(3., 3., 1., 1.).unwrap();
    }
    assert_eq!(s.disturb(3., 3., 1., 1.), Err(Error::Capacity));
    s.controls.force = [f32::NAN, 0.];
    assert_eq!(s.step(), Err(Error::Controls));
}

#[test]
fn replay_matches_every_completed_step_in_all_presets() {
    for scene in Scene::ALL {
        let mut a = Simulation::new(48, scene).unwrap();
        let mut b = Simulation::new(48, scene).unwrap();
        for step in 0..70 {
            if step == 12 {
                a.disturb(2., 3., 0.8, 1.2).unwrap();
                b.disturb(2., 3., 0.8, 1.2).unwrap();
            }
            advance(&mut a, 1);
            advance(&mut b, 1);
            assert_eq!(a.stats(), b.stats());
            assert_eq!(a.cells(), b.cells());
        }
    }
}
