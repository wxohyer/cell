use super::*;
use cell_3d::{
    asset::{AssetData, AssetDocument},
    effects::{EffectInstance, EffectProgram, FireObjectKind, FireVelocity},
    runtime::TimeSample,
};

fn embers() -> EffectProgram {
    let AssetData::Effect(mut effect) = AssetDocument::decode(include_bytes!(
        "../../../../../examples/particles/07_campfire_sparks.fx"
    ))
    .unwrap()
    .data
    else {
        panic!("expected a mixed effect")
    };
    let fire = effect
        .systems
        .iter_mut()
        .find_map(|s| s.fire_mut())
        .unwrap();
    let FireObjectKind::Emitter(e) = &mut fire.objects[0].kind else {
        unreachable!()
    };
    e.velocity = Some(FireVelocity {
        direction: [0., 1., 0.],
        speed: 3.,
    });
    effect.compile().unwrap()
}

fn sample(program: &EffectProgram, step: u32) -> EffectFrame {
    program
        .evaluate(
            TimeSample::from_ticks(f64::from(step) * 2., 0).unwrap(),
            &EffectInstance::default(),
        )
        .unwrap()
}

#[test]
fn fire_run_wraps_without_rewind_but_manual_seek_and_late_instances_start_locally() {
    let program = embers();
    let first = sample(&program, 479);
    let run = FireRun::start(&first.fire[0]);
    let next = sample(&program, 480);
    let draw = &next.fire[0];
    assert_eq!((draw.cycle, draw.phase_ticks), (1, 0.));
    let target = run.target(draw, 479).unwrap();
    assert_eq!(target.step, 480);
    assert_eq!(step_interval(0.01, target.ticks, 480), Some((0., 0.01)));
    assert_eq!(FireRun::start(draw).target(draw, 0).unwrap().step, 0);

    // A deferred seek candidate cannot affect the running solver. When
    // accepted, seek/replay starts at the same target as a cold instance.
    let sought = program
        .evaluate(
            TimeSample::from_ticks(978., 1).unwrap(),
            &Default::default(),
        )
        .unwrap();
    let sought = &sought.fire[0];
    assert!(run.target(sought, 479).is_none());
    assert_eq!(run.target(draw, 479).unwrap().step, 480);
    let replay = FireRun::start(sought);
    assert_eq!(replay.target(sought, 0).unwrap().step, 9);
    assert!(replay.target(sought, 10).is_none());
    let later = sample(&program, 21_615);
    assert_eq!(run.target(&later.fire[0], 480).unwrap().step, 21_615);
}

#[test]
fn fire_run_quantizes_after_odd_wrap_and_rejects_bursts_and_overflow() {
    let mut draw = sample(&embers(), 0).fire.remove(0);
    draw.duration_ticks = 15;
    draw.cycle = -1;
    let run = FireRun::start(&draw);
    draw.cycle = 0;
    draw.phase_ticks = 1.;
    assert_eq!(run.target(&draw, 7).unwrap().step, 8);
    draw.cycle = i64::MAX;
    assert!(run.target(&draw, 7).is_none());
    draw.cycle = 1_000_000_000;
    assert!(run.target(&draw, 7).is_none());
    draw.cycle = 0;
    let fire = Arc::make_mut(&mut draw.definition);
    for object in &mut fire.objects {
        if let FireObjectKind::Emitter(e) = &mut object.kind {
            e.burst_mode = true;
        }
    }
    assert!(run.target(&draw, 7).is_none());
    assert_eq!(FireRun::start(&draw).target(&draw, 0).unwrap().step, 0);
}

#[test]
fn particle_flow_fractional_birth_and_grouped_steps() {
    // A particle born at 1.5 ticks traverses the same interval on a single
    // catch-up or individual presentations at 60 Hz.
    let trace = |group: u32, velocity: fn([f64; 3]) -> [f64; 3]| {
        let mut p = [1., 0., 0.];
        for step in 1_u32..=60 {
            let target = f64::from(step.div_ceil(group) * group * 2);
            let age = (target - 1.5) / 120.;
            let (_, dt) = step_interval(age, target, step).unwrap();
            let v = velocity(p);
            p = std::array::from_fn(|i| p[i] + v[i] * f64::from(dt));
        }
        p
    };
    assert_eq!(step_interval(0., 2., 1), None);
    assert_eq!(trace(2, |_| [0.; 3]), [1., 0., 0.]);
    let drift = trace(1, |_| [0., 2., 0.]);
    assert!((drift[1] - 1.975).abs() < 1e-6);
    let vortex = |p: [f64; 3]| [-p[1], p[0], 0.];
    assert_eq!(trace(1, vortex), trace(3, vortex));
    assert_eq!(trace(1, vortex), trace(60, vortex));
    assert!(trace(1, vortex)[0] < 0.6);
}

#[test]
fn particle_flow_mixes_fields_and_isolates_instances_cycles_and_originals() {
    let mut frame = sample(&embers(), 12);
    let mut other = frame.fire[0].clone();
    other.system = LocalId::new("another-field").unwrap();
    frame.fire.push(other);
    let resources = EffectRenderResources::default();
    let mut second = frame.clone();
    for draw in &mut second.fire {
        draw.local_to_world[3][0] += 30.;
    }
    for p in &mut second.particles {
        p.position[0] += 30.;
    }
    let mut pure = frame.clone();
    pure.fire.clear();
    let inputs = [&frame, &second, &pure].map(|frame| EffectRenderInput {
        instance_id: if std::ptr::eq(frame, &second) { 22 } else { 11 },
        frame,
        resources: &resources,
    });
    let first = &frame.particles[0];
    let key = Birth(
        frame.fire[0].particle_tracks[0].system.clone(),
        first.id.clone(),
    );
    let offsets = [
        BTreeMap::from([(key.clone(), [0., 3., 0., 0.])]),
        BTreeMap::from([(key, [0., 0., -2., 0.])]),
    ];
    let mut fields = [0usize, 1].map(|i| SampledField {
        instance: 11,
        draw: &frame.fire[i],
        run: FireRun::start(&frame.fire[i]),
        step: 12,
        offsets: &offsets[i],
    });
    let projected = project(&inputs, &fields, 1.);
    let mixed = projected.inputs();
    let mut expected = first.clone();
    expected.position[1] += 3.;
    expected.position[2] -= 2.;
    assert_eq!(mixed[0].frame.particles[0], expected);
    assert!(projected.extend_bounds(None).unwrap().max[1] > expected.position[1]);
    assert_eq!(mixed[1].frame, &second);
    assert_eq!(mixed[2].frame, &pure);
    assert_eq!(project(&inputs, &fields, 0.).inputs()[0].frame, &frame);
    fields[0].step += 1;
    fields[1].run.origin_cycle += 1;
    assert_eq!(project(&inputs, &fields, 1.).inputs()[0].frame, &frame);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires sparse fluid f16 support and asynchronous particle readback"]
fn particle_flow_uses_real_mac_velocity_and_replays_fixed_steps() {
    let (device, queue) = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        println!("particle flow adapter {:?}", adapter.get_info());
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: crate::fire_preview::OPTIONAL_FEATURES,
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap()
    });
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let program = embers();
    let target = sample(&program, 6);
    let fire = &target.fire[0];
    let mut scene = crate::fire_scene::build_scene_with_ignition(
        &fire.definition,
        fire.seed,
        true,
        fire.local_wind,
    )
    .unwrap();
    let mut preview = FirePreview::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba16Float,
        Default::default(),
    )
    .unwrap();
    let mut grouped = ParticleFlow::default();
    let mut frequent = ParticleFlow::default();
    grouped.stage(fire, &target.particles);
    // Grouped sampling sees only the final accepted draw. Frequent sampling
    // receives a distinct particle list every step, including births and deaths.
    for k in 1..=6 {
        let current = sample(&program, k);
        frequent.stage(&current.fire[0], &current.particles);
        preview.step(&mut scene).unwrap();
        grouped.step(&preview, fire, fire.phase_ticks, k);
        frequent.step(&preview, &current.fire[0], current.fire[0].phase_ticks, k);
        if k == 1 {
            assert!(frequent.capture(&preview));
        }
    }
    let mut outside = ParticleFlow::default();
    let mut distant = fire.clone();
    distant.local_to_world[3][0] += 50_000.;
    outside.stage(&distant, &target.particles);
    outside.step(&preview, &distant, distant.phase_ticks, 6);
    assert!(outside.capture(&preview));
    assert!(grouped.capture(&preview));
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    grouped.poll();
    outside.poll();
    let still = &outside.state.as_ref().unwrap().visible;
    assert!(!still.is_empty() && still.values().all(|v| v[..3] == [0.; 3]));
    frequent.poll();
    assert!(frequent.capture(&preview), "last sample must catch up");
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    frequent.poll();
    assert!(!frequent.pending() && !grouped.pending());
    let drift = &grouped.state.as_ref().unwrap().visible;
    let maximum = drift
        .values()
        .flatten()
        .map(|x| x.abs())
        .fold(0_f32, f32::max);
    println!(
        "step=6 seed={} live={} max_axis_metres={maximum}",
        fire.seed,
        drift.len()
    );
    assert!(
        maximum > 1e-5,
        "expected motion from the actual GPU velocity texture"
    );
    for (birth, a) in drift {
        let b = frequent.state.as_ref().unwrap().visible.get(birth).unwrap();
        assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-5));
    }
    // No extra integration on a redraw. Discard stale history on replay.
    assert!(!frequent.capture(&preview));
    frequent.reset_history();
    assert!(frequent.state.is_none());
    preview.reset(&mut scene).unwrap();
    scene = crate::fire_scene::build_scene_with_ignition(
        &fire.definition,
        fire.seed,
        true,
        fire.local_wind,
    )
    .unwrap();
    // Seek back to step three, then resume to six with two accepted draws.
    for end in [3, 6] {
        let current = sample(&program, end);
        frequent.stage(&current.fire[0], &current.particles);
        for k in end - 2..=end {
            preview.step(&mut scene).unwrap();
            frequent.step(&preview, &current.fire[0], current.fire[0].phase_ticks, k);
        }
    }
    assert!(frequent.capture(&preview));
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    frequent.poll();
    let replay = &frequent.state.as_ref().unwrap().visible;
    assert_eq!(drift.len(), replay.len());
    let error = drift
        .iter()
        .map(|(id, a)| {
            let b = replay.get(id).unwrap();
            (0..3).map(|i| (a[i] - b[i]).abs()).fold(0_f32, f32::max)
        })
        .fold(0_f32, f32::max);
    println!("replay_max_axis_error_metres={error}");
    assert!(error < 1e-4);
    assert!(pollster::block_on(validation.pop()).is_none());
}
