use super::*;
use crate::effects::EffectRenderResources;
use cell_3d::effects::{EffectFrame, EffectTransform, FluidDraw, FluidPreset};

fn water(preset: FluidPreset, tick: f64) -> FluidDraw {
    let mut definition = preset.build();
    definition.resolution = 64;
    FluidDraw {
        system: LocalId::new("water").unwrap(),
        definition: Arc::new(definition),
        local_to_world: EffectTransform::default().matrix(),
        local_wind: Default::default(),
        seed: 42,
        tint: [1.; 4],
        phase_ticks: tick,
        cycle: 0,
    }
}

fn present(pool: &mut Pool, requests: &[simulation::Request<'_>]) {
    let ticket = pool.stage(requests).unwrap().ticket.clone();
    pool.accept(&ticket);
}

#[test]
fn receipts_share_stereo_work_and_ignore_dropped_frames() {
    let mut pool = Pool::default();
    let mut draw = water(FluidPreset::Ripples, 16.);
    let left = pool.stage(&[(1, &draw)]).unwrap().ticket.clone();
    let right = pool.stage(&[(1, &draw)]).unwrap().ticket.clone();
    assert!(Arc::ptr_eq(&left, &right));
    assert!(pool.accepted.is_empty());
    draw.phase_ticks = 20.;
    let fresh = pool.stage(&[(1, &draw)]).unwrap().ticket.clone();
    pool.accept(&left);
    assert!(pool.accepted.is_empty());
    pool.accept(&fresh);
    assert_eq!(pool.accepted[0].sim.stats().step, 4);
    let accepted = pool.accepted[0].sim.clone();
    let next = pool.stage(&[(1, &draw)]).unwrap();
    assert_eq!(next.layers[0].sim.stats().step, 8);
    assert_ne!(next.layers[0].sim.cells(), accepted.cells());
    pool.accept(&fresh);
    assert!(Arc::ptr_eq(&accepted, &pool.accepted[0].sim));
    present(&mut pool, &[(1, &draw)]);
    present(&mut pool, &[(1, &draw)]);
    assert_eq!(pool.accepted[0].sim.stats().step, 10);
    draw.phase_ticks = 8.;
    present(&mut pool, &[(1, &draw)]);
    assert_eq!(pool.accepted[0].sim.cells(), accepted.cells());
    draw.phase_ticks = 16.;
    draw.cycle += 1;
    present(&mut pool, &[(1, &draw)]);
    assert_eq!(pool.accepted[0].sim.cells(), accepted.cells());
}

#[test]
fn independent_instances_pose_changes_reconfiguration_and_retirement() {
    let mut a = water(FluidPreset::Still, 4.);
    let mut b = a.clone();
    let d = Arc::make_mut(&mut b.definition);
    d.initial_depth = 0.5;
    d.baffle_enabled = true;
    d.baffle_center = [-1., 2.];
    d.baffle_size = [1., 1.];
    d.force = [4., -3.];
    b.local_wind.0 = [7., 5., -2.];
    let mut pool = Pool::default();
    present(&mut pool, &[(1, &a), (2, &b)]);
    let sim = pool.accepted[0].sim.clone();
    assert_eq!(sim.stats().volume, 64.);
    let second = &pool.accepted[1].sim;
    assert_eq!(second.controls.force, [8., -5.]);
    assert_eq!(second.baffles()[0].min, [2.5, 5.5]);
    assert!((second.stats().volume - 31.5).abs() < 1e-4);
    a.local_to_world[3][0] += 5.;
    a.tint[1] = 0.7;
    present(&mut pool, &[(1, &a)]);
    assert_eq!(pool.accepted.len(), 1);
    assert!(Arc::ptr_eq(&sim, &pool.accepted[0].sim));
    Arc::make_mut(&mut a.definition).initial_depth = 2.;
    present(&mut pool, &[(1, &a)]);
    assert_eq!(pool.accepted[0].sim.stats().volume, 128.);
}

#[test]
fn prewarm_excludes_pulses_and_odd_tick_crossing_fires_once() {
    let mut pool = Pool::default();
    let mut draw = water(FluidPreset::Still, 12.);
    let def = Arc::make_mut(&mut draw.definition);
    def.prewarm_steps = 9;
    def.pulse_interval_ticks = 13;
    for _ in 0..4 {
        present(&mut pool, &[(1, &draw)]);
    }
    assert_eq!(pool.accepted[0].sim.stats().step, 15);
    assert_eq!(pool.accepted[0].sim.stats().max_speed, 0.);
    draw.phase_ticks = 14.;
    present(&mut pool, &[(1, &draw)]);
    let sim = pool.accepted[0].sim.clone();
    assert!(sim.stats().max_speed > 0.);
    present(&mut pool, &[(1, &draw)]);
    assert!(Arc::ptr_eq(&sim, &pool.accepted[0].sim));
}

#[test]
fn rejects_duplicate_identity_invalid_time_and_excess_layers() {
    let resources = EffectRenderResources::default();
    let mut frame = EffectFrame::default();
    frame.fluid.push(water(FluidPreset::Still, 0.));
    let input = |instance_id| EffectRenderInput {
        instance_id,
        frame: &frame,
        resources: &resources,
    };
    assert!(simulation::requests(&[input(1), input(1)]).is_err());
    let many: Vec<_> = (0..=MAX_SCENE_FLUID_SYSTEMS as u64).map(input).collect();
    assert!(simulation::requests(&many).is_err());
    assert!(simulation::requests(&many[1..]).is_ok());
    frame.fluid[0].phase_ticks = f64::NAN;
    assert!(
        simulation::requests(&[EffectRenderInput {
            instance_id: 1,
            frame: &frame,
            resources: &resources
        }])
        .is_err()
    );
}

#[test]
fn shared_clock_retires_the_last_system_only_after_presentation() {
    let mut view = SceneFluidRenderer::default();
    let mut other = SceneFluidRenderer::with_clock(view.clock());
    let draw = water(FluidPreset::Inlet, 2.);
    let ticket = {
        let mut pool = view.clock.0.lock().unwrap();
        present(&mut pool, &[(2, &draw)]);
        pool.stage(&[]).unwrap().ticket.clone()
    };
    view.ticket = Some(ticket.clone());
    view.mark_encoded(true);
    assert!(view.awaiting_present());
    view.mark_encoded(false);
    view.presented();
    assert!(other.diagnostics(2, &draw.system).is_some());
    other.ticket = Some(ticket);
    other.mark_encoded(true);
    other.set_clock(view.clock());
    assert!(other.awaiting_present());
    other.presented();
    assert!(!other.awaiting_present());
    assert!(view.diagnostics(2, &draw.system).is_none());
}

#[test]
fn every_preset_matches_the_standalone_solver_and_rejects_invalid_water_levels() {
    use cell_fluid::{Scene, Simulation};
    for (preset, scene) in [
        (FluidPreset::Dam, Scene::Dam),
        (FluidPreset::Baffle, Scene::Baffle),
        (FluidPreset::Inlet, Scene::Inlet),
        (FluidPreset::Still, Scene::Still),
        (FluidPreset::Ripples, Scene::Ripples),
    ] {
        let draw = water(preset, 8.);
        let mut lab = Simulation::new(64, scene).unwrap();
        for _ in 0..4 {
            lab.step().unwrap();
        }
        let mut pool = Pool::default();
        present(&mut pool, &[(2, &draw)]);
        assert_eq!(pool.accepted[0].sim.cells(), lab.cells(), "{preset:?}");
    }
    for invalid in [-1., 2.001, f32::NAN, f32::INFINITY] {
        assert!(Simulation::with_depth(64, Scene::Still, invalid, &[]).is_err());
    }
}
