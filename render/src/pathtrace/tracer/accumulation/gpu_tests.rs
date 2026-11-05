//! Small real-device regressions for page boundaries; the 1080p Job gate is separate.
use super::*;
use crate::{
    core::device_profile::{self, GpuRequirements},
    pathtrace::{input::*, prepare::prepare},
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("accumulation pages adapter: {:?}", adapter.get_info());
        let profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 8,
                preferred_compute_storage_buffers: 8,
            },
        )
        .unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    })
}

fn submit(domain: &DeviceResources, mut encoder: wgpu::CommandEncoder, pins: FramePins) {
    let done = Arc::new(AtomicBool::new(false));
    let completed = done.clone();
    encoder.on_submitted_work_done(move || completed.store(true, Ordering::Release));
    domain.submit_tracked(encoder.finish(), pins).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done.load(Ordering::Acquire) || domain.has_pending_frames() {
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        assert!(Instant::now() < deadline, "paged accumulation GPU watchdog");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn scene() -> Arc<PreparedScene> {
    let mut material = TraceMaterial::default();
    material.roughness = 0.;
    material.extensions.clearcoat.weight = 0.5;
    Arc::new(
        prepare(&TraceScene {
            meshes: vec![TraceMesh {
                name: "page boundary triangle".into(),
                geometry: cell_3d::asset::DecodedPrimitive {
                    positions: vec![[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0., 0.5, 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    colors: None,
                    texcoords: vec![],
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![material],
            environment: TraceEnvironment {
                width: 8,
                height: 4,
                pixels: (0..32)
                    .map(|i| [0.1 + i as f32 / 32., 0.2, 0.4])
                    .collect(),
                intensity: 1.,
                rotation: 0.,
            },
            default_camera: TraceCamera {
                position: [0., 0., 3.],
                target: [0.; 3],
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap(),
    )
}

fn sample(tracer: &mut PathTracer, settings: TraceSettings, spp: u32) {
    let domain = tracer.domain.clone();
    let camera = tracer.scene.default_camera();
    let pixels = tracer.width * tracer.height;
    for _ in 0..spp {
        for start in (0..pixels).step_by(53) {
            let tile = TraceTile {
                start,
                count: (pixels - start).min(53),
            };
            let mut completed = false;
            for _ in 0..32 {
                let mut encoder = domain
                    .device()
                    .create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                let mut budget = FrameResourceBudget::default();
                completed = tracer
                    .encode_batch(&mut encoder, &mut pins, &mut budget, camera, settings, tile)
                    .unwrap();
                submit(&domain, encoder, pins);
                if completed {
                    break;
                }
            }
            assert!(
                completed,
                "scene preparation did not reach the sampling tile"
            );
        }
    }
}

fn raw(tracer: &PathTracer) -> Vec<u8> {
    let domain = &tracer.domain;
    let pixels = tracer.width * tracer.height;
    let destination = allocate_buffer(
        domain,
        &tracer.consumer,
        pixels as u64 * ACCUMULATION_PIXEL_BYTES as u64,
        wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        ResourceClass::Readback,
        "small page regression raw readback",
    )
    .unwrap();
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    pins.retain_resource(&destination.lease).unwrap();
    let mut first = 0;
    while first < pixels {
        let chunk = tracer.accumulation_slice(first, pixels - first).unwrap();
        pins.retain_resource(chunk.lease).unwrap();
        encoder.copy_buffer_to_buffer(
            chunk.buffer,
            chunk.local_pixel as u64 * ACCUMULATION_PIXEL_BYTES as u64,
            &destination.buffer,
            chunk.first_pixel as u64 * ACCUMULATION_PIXEL_BYTES as u64,
            chunk.pixel_count as u64 * ACCUMULATION_PIXEL_BYTES as u64,
        );
        first += chunk.pixel_count;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    encoder.map_buffer_on_submit(
        &destination.buffer,
        wgpu::MapMode::Read,
        ..,
        move |result| {
            let _ = sender.send(result);
        },
    );
    submit(domain, encoder, pins);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        if let Ok(result) = receiver.try_recv() {
            result.unwrap();
            break;
        }
        assert!(
            Instant::now() < deadline,
            "paged accumulation raw map watchdog"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let mapped = destination.buffer.slice(..).get_mapped_range().unwrap();
    let output = mapped.to_vec();
    drop(mapped);
    destination.buffer.unmap();
    output
}

fn validate(tracer: &mut PathTracer, spp: u32) -> Result<VerifiedSweepProof, String> {
    let domain = tracer.domain.clone();
    tracer.request_sweep_validation(spp).unwrap();
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    let mut ticket = tracer
        .encode_validation_summary(&mut encoder, &mut pins, &mut budget)
        .unwrap();
    submit(&domain, encoder, pins);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        if let Some(result) = ticket.poll_validation_summary(spp) {
            return result;
        }
        assert!(Instant::now() < deadline, "paged validation map watchdog");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn paged_trace_keeps_complete_raw96_prefix_and_validates_every_page_two_abis() {
    use cell_3d::render_recipe::RecipeSampling;
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let scene = scene();
    assert!(
        scene.has_clearcoat(),
        "fixture must exercise the qualified summary path"
    );
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        for sampling in [RecipeSampling::CounterHash, RecipeSampling::Sobol4] {
            let mut reference =
                PathTracer::new_with_abi(domain.clone(), scene.clone(), 17, 9, abi).unwrap();
            let mut paged =
                PathTracer::new_with_abi(domain.clone(), scene.clone(), 17, 9, abi).unwrap();
            let mut pages = AccumulationPages::plan(&domain.device().limits(), 153).unwrap();
            // Odd page/tile/row lengths force splits without changing production shape policy.
            pages.pixels_per_page = 37;
            pages.ensure_capacity(&domain, &paged.consumer, 153).unwrap();
            paged.accumulation = pages;
            assert_eq!(paged.accumulation.active(153).count(), 5);
            let end = paged.accumulation_slice(36, 53).unwrap();
            assert_eq!(
                (end.first_pixel, end.local_pixel, end.pixel_count),
                (36, 36, 1)
            );
            let next = paged.accumulation_slice(37, 53).unwrap();
            assert_eq!(
                (next.first_pixel, next.local_pixel, next.pixel_count),
                (37, 0, 37)
            );
            assert_eq!(paged.accumulation_slice(152, 53).unwrap().pixel_count, 1);
            assert!(paged.accumulation_slice(153, 53).is_err());
            let settings = TraceSettings {
                sampling,
                max_bounces: 1,
                diffuse_bounces: 1,
                glossy_bounces: 1,
                roulette_start: 1,
                seed: 137,
                ..Default::default()
            };
            sample(&mut reference, settings, 2);
            sample(&mut paged, settings, 2);
            let prefix = raw(&reference);
            assert_eq!(prefix, raw(&paged), "two-sample prefix {abi:?}/{sampling:?}");
            let reds = prefix
                .chunks_exact(ACCUMULATION_PIXEL_BYTES)
                .map(|bytes| bytemuck::pod_read_unaligned::<Pixel>(bytes).sum[0].to_bits())
                .collect::<std::collections::BTreeSet<_>>();
            assert!(
                reds.len() > 1,
                "the environment must reveal global-coordinate errors"
            );
            sample(&mut reference, settings, 2);
            sample(&mut paged, settings, 2);
            assert_eq!(
                raw(&reference),
                raw(&paged),
                "continued prefix {abi:?}/{sampling:?}"
            );
            for tracer in [&mut reference, &mut paged] {
                let proof = validate(tracer, 4).unwrap();
                tracer.accept_verified_sweep(proof).unwrap();
                let mut encoder = domain.device().create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                assert!(tracer.encode_publish(&mut encoder, &mut pins).unwrap());
                submit(&domain, encoder, pins);
                assert!(tracer.poll_publication());
                assert_eq!(
                    tracer.presentation_front.buffer.size(),
                    153 * PRESENTATION_PIXEL_BYTES as u64
                );
            }
            // A wrong SPP on the last short page must invalidate the whole summary.
            let last = paged.accumulation_slice(152, 1).unwrap();
            domain.queue().write_buffer(
                last.buffer,
                last.local_pixel as u64 * ACCUMULATION_PIXEL_BYTES as u64 + 16,
                bytemuck::cast_slice(&[3u32, paged.epoch, 0, 0]),
            );
            assert!(
                validate(&mut paged, 4)
                    .err()
                    .expect("last page SPP mismatch must fail")
                    .contains("whole sweep")
            );
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn page_growth_refusal_keeps_old_pages_and_snapshot_lock_blocks_writes() {
    let domain = domain();
    let consumer = domain
        .budget()
        .register_consumer(
            ConsumerKind::Other,
            ConsumerBudgetLimits {
                max_working_set_bytes: 10_000,
                max_resources: 16,
            },
        )
        .unwrap();
    let mut pages = AccumulationPages::plan(&domain.device().limits(), 31).unwrap();
    pages.pixels_per_page = 37;
    pages.ensure_capacity(&domain, &consumer, 31).unwrap();
    let before = domain.budget().stats().physical_bytes;
    assert!(pages.ensure_capacity(&domain, &consumer, 75).is_err());
    assert_eq!(pages.capacity, 31);
    assert_eq!(pages.len, 1);
    assert_eq!(
        pages.page(0).storage.buffer.size(),
        31 * ACCUMULATION_PIXEL_BYTES as u64
    );
    assert_eq!(domain.budget().stats().physical_bytes, before);

    let scene = scene();
    let mut tracer = PathTracer::new(domain.clone(), scene, 17, 9).unwrap();
    tracer.snapshot_locked.store(true, Ordering::Release);
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    let remaining = budget.upload_remaining();
    assert!(
        tracer
            .encode_batch(
                &mut encoder,
                &mut pins,
                &mut budget,
                TraceCamera::default(),
                TraceSettings::default(),
                TraceTile { start: 0, count: 1 },
            )
            .unwrap_err()
            .contains("snapshot")
    );
    assert_eq!(budget.upload_remaining(), remaining);
    assert!(tracer.configuration.is_none());
    assert!(tracer.resize(17, 9).unwrap_err().contains("snapshot"));
    tracer.reset();
    assert!(tracer.snapshot_locked.load(Ordering::Acquire));
    tracer.snapshot_locked.store(false, Ordering::Release);
}
