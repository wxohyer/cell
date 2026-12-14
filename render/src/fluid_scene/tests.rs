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

#[test]
fn published_water_uses_world_space_and_bounds_while_surface_height_is_queryable_from_above() {
    use cell_3d::effects::fields::FieldBindings;
    let view = SceneFluidRenderer::default();
    let mut draw = water(FluidPreset::Still, 2.);
    let def = Arc::make_mut(&mut draw.definition);
    def.damping = 0.;
    def.force = [3., 0.];
    draw.local_to_world = [
        [0., 0., -2., 0.],
        [0., 2., 0., 0.],
        [2., 0., 0., 0.],
        [8., 3., 5., 1.],
    ];
    let mut dry = water(FluidPreset::Inlet, 2.);
    dry.system = LocalId::new("inlet").unwrap();
    let mut wall = water(FluidPreset::Baffle, 2.);
    wall.system = LocalId::new("wall").unwrap();
    let draws = [(3, &draw), (3, &dry), (3, &wall)];
    let ticket = view
        .clock
        .0
        .lock()
        .unwrap()
        .stage(&draws)
        .unwrap()
        .ticket
        .clone();
    assert!(view.field(3, &draw.system).is_none());
    view.clock.0.lock().unwrap().accept(&ticket);
    assert!(view.field(9, &draw.system).is_none());
    let field = view.field(3, &draw.system).unwrap();
    let stamp = field.stamp();
    assert_eq!(stamp.step, 1);
    let point = [8., 4.5, 5.];
    let column = field.column(point).unwrap();
    assert_eq!(column.depth, 2.);
    assert_eq!(column.surface_y, 5.);
    assert_eq!(column.normal, [0., 1., 0.]);
    assert_eq!(column.immersion, 0.5);
    assert!((column.velocity[2] + 0.1).abs() < 1e-5);
    let measured = field.sample_world(stamp, point).unwrap().unwrap();
    assert_eq!(measured.velocity, Some(column.velocity));
    assert_eq!(measured.density, None);
    assert_eq!(measured.acceleration, None);
    assert_eq!(field.column([8., 6., 5.]).unwrap().immersion, 0.);
    for outside in [[8., 5.01, 5.], [8., 2.99, 5.], [17., 4., 5.]] {
        assert_eq!(field.sample_world(stamp, outside).unwrap(), None);
    }
    assert!(field.column([f64::NAN, 0., 0.]).is_none());
    let inlet = view.field(3, &dry.system).unwrap();
    let wall_field = view.field(3, &wall.system).unwrap();
    for other in [&inlet, &wall_field] {
        assert_eq!(other.column([0.; 3]), None);
        assert_eq!(other.sample_world(stamp, [0.; 3]).unwrap(), None);
    }
    let mut bindings = FieldBindings::new(stamp);
    field.bind(&mut bindings).unwrap();
    inlet.bind(&mut bindings).unwrap();
    wall_field.bind(&mut bindings).unwrap();
    assert_eq!(
        bindings.freeze().sample_world(stamp, point, None).unwrap(),
        Some(measured)
    );
}

#[test]
fn stamp_rejects_rewind_cycle_and_pose_changes_but_material_does_not_rebuild_a_field() {
    let view = SceneFluidRenderer::default();
    let mut draw = water(FluidPreset::Still, 4.);
    let sample = |d: &FluidDraw| {
        present(&mut view.clock.0.lock().unwrap(), &[(1, d)]);
        view.field(1, &d.system).unwrap()
    };
    let original = sample(&draw);
    let first = original.stamp();
    Arc::make_mut(&mut draw.definition).surface.opacity = 0.2;
    assert_eq!(first, sample(&draw).stamp());
    draw.phase_ticks = 0.;
    let previous = sample(&draw);
    assert!(previous.sample_world(first, [0.; 3]).is_err());
    draw.phase_ticks = 4.;
    let replay = sample(&draw).stamp();
    assert_ne!(first, replay);
    assert_eq!(first.step, replay.step);
    assert!(original.sample_world(replay, [0.; 3]).is_err());
    draw.local_to_world[3][0] = 10.;
    let moved = sample(&draw);
    assert!(moved.sample_world(replay, [0.; 3]).is_err());
    assert!(moved.column([0.; 3]).is_none());
    draw.cycle += 1;
    assert!(
        sample(&draw)
            .sample_world(moved.stamp(), [10., 0., 0.])
            .is_err()
    );
    present(&mut view.clock.0.lock().unwrap(), &[]);
    assert!(view.field(1, &draw.system).is_none());
}

#[test]
fn passive_markers_move_around_the_baffle_without_changing_the_solver() {
    let mut pool = Pool::default();
    let mut draw = water(FluidPreset::Baffle, 0.);
    let def = Arc::make_mut(&mut draw.definition);
    def.tracer_count = 128;
    def.force = [0.7, 0.];
    def.feedback = false;
    let mut reference = draw.clone();
    Arc::make_mut(&mut reference.definition).tracer_count = 0;
    let mut initial = Vec::new();
    let mut crossed = false;
    for step in 0..=145 {
        draw.phase_ticks = f64::from(step * 2);
        reference.phase_ticks = draw.phase_ticks;
        present(&mut pool, &[(1, &draw), (2, &reference)]);
        let layer = &pool.accepted[0];
        assert_eq!(layer.error, None);
        let points = layer.tracer_positions().collect::<Vec<_>>();
        assert_eq!(points.len(), 128);
        if step == 0 {
            initial = points.clone();
        }
        for (id, [x, y, z]) in points.iter().copied().enumerate() {
            assert!(y > 0. && x.abs() <= 4. && z.abs() <= 4.);
            assert!(!layer.sim.baffles()[0].contains(x + 4., z + 4.));
            if initial[id][0] < -0.6 && x > 0.6 {
                crossed = true;
            }
        }
    }
    assert!(crossed);
    assert_eq!(pool.accepted[0].sim.cells(), pool.accepted[1].sim.cells());
}

#[test]
fn feedback_affects_only_the_next_step_and_replays_after_a_dropped_frame() {
    let mut pool = Pool::default();
    let mut active = water(FluidPreset::Still, 2.);
    let def = Arc::make_mut(&mut active.definition);
    def.tracer_count = 96;
    def.feedback = true;
    def.force = [2., 0.];
    let mut passive = active.clone();
    Arc::make_mut(&mut passive.definition).feedback = false;
    present(&mut pool, &[(1, &active), (2, &passive)]);
    // Both start at rest, so the feedback impulse is zero for step one.
    assert_eq!(pool.accepted[0].sim.cells(), pool.accepted[1].sim.cells());
    active.phase_ticks = 4.;
    passive.phase_ticks = 4.;
    let inputs = [(1, &active), (2, &passive)];
    let dropped = pool.stage(&inputs).unwrap().ticket.clone();
    let retry = pool.stage(&inputs).unwrap();
    assert!(Arc::ptr_eq(&dropped, &retry.ticket));
    assert_eq!(pool.accepted[0].sim.stats().step, 1);
    pool.accept(&dropped);
    let cells = pool.accepted[0].sim.cells().to_vec();
    let markers = pool.accepted[0].tracer_positions().collect::<Vec<_>>();
    assert_ne!(cells, pool.accepted[1].sim.cells());
    for tick in [10., 0., 4.] {
        active.phase_ticks = tick;
        present(&mut pool, &[(1, &active)]);
    }
    assert_eq!(cells, pool.accepted[0].sim.cells());
    assert_eq!(
        markers,
        pool.accepted[0].tracer_positions().collect::<Vec<_>>()
    );
}
