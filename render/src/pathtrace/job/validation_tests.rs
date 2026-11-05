//! Real Job receipts: every verified sweep retires, only requested images allocate.
use super::*;
use crate::core::device_profile;
use crate::pathtrace::{controlled_rough::tests as fixture, prepare};
use std::time::{Duration, Instant};

const EDGE: u32 = 64;
const PIXELS: u32 = EDGE * EDGE;
const MAX_POLLS: usize = 30_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ImageCalls {
    admitted: usize,
    frozen: usize,
}

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("P02 requires a real GPU adapter");
        let mut profile = device_profile::for_adapter(
            &adapter,
            crate::pathtrace::gpu_requirements(true),
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = 4;
        eprintln!("P02 Job validation adapter: {:?}", adapter.get_info());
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

fn job(domain: &Arc<DeviceResources>, scene: &Arc<PreparedScene>, spp: u32) -> RenderJob {
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        fixture::camera(),
        EDGE,
        EDGE,
        spp,
        TraceAbi::Compact4,
    )
    .unwrap();
    job.settings = fixture::settings();
    job.settings.diffuse_bounces = job.settings.max_bounces;
    job.tile_pixels = PIXELS;
    job.presentation_enabled = false;
    assert!(job.tracer.requires_verified_sweeps());
    assert!(job.static_profile.is_none());
    job
}

fn poll(domain: &DeviceResources, deadline: Instant) {
    assert!(Instant::now() < deadline, "P02 Job validation timed out");
    domain.device().poll(wgpu::PollType::Poll).unwrap();
}

fn retire(job: &mut RenderJob, calls: &mut ImageCalls) {
    let ImageCalls { admitted, frozen } = calls;
    job.retire_completed_with_image_admission(
        |bytes| {
            assert!(bytes > 0);
            *admitted += 1;
            Ok(())
        },
        |image, ()| {
            *frozen += 1;
            image.validate_diagnostics()?;
            Ok(Arc::new(image))
        },
    )
    .unwrap();
}

fn settle(job: &mut RenderJob, calls: &mut ImageCalls, deadline: Instant) {
    for _ in 0..MAX_POLLS {
        poll(&job.domain, deadline);
        retire(job, calls);
        if !job.pending() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("P02 receipt did not retire within the poll bound");
}

fn wait_without_retiring(job: &RenderJob, deadline: Instant) {
    for _ in 0..MAX_POLLS {
        poll(&job.domain, deadline);
        if job.ready.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("P02 submitted work did not complete within the poll bound");
}

fn submit(job: &mut RenderJob, deadline: Instant) -> EncodedJobWork {
    for _ in 0..MAX_POLLS {
        poll(&job.domain, deadline);
        if job.needs_encode() && job.domain.has_submission_capacity() {
            let mut encoder = job.domain.device().create_command_encoder(&Default::default());
            let mut pins = job.domain.new_frame().unwrap();
            let mut budget = FrameResourceBudget::default();
            let batch = job
                .encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
                .expect("a ready Job must encode its next finite work item");
            let work = batch.work_summary();
            assert!(!work.unclassified_work_path);
            assert_eq!(work.publication_copy_bytes, 0);
            job.domain.submit_tracked(encoder.finish(), pins).unwrap();
            // Completion owns no channel sender that can panic during timeout cleanup.
            job.domain
                .queue()
                .on_submitted_work_done(batch.into_completion());
            return work;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("P02 Job did not become encodable within the poll bound");
}

fn sample_sweep(job: &mut RenderJob, calls: &mut ImageCalls, spp: u32, deadline: Instant) {
    assert_eq!(job.completed_spp(), spp - 1);
    // Initial immutable-scene uploads may precede the first sampling dispatch.
    for _ in 0..64 {
        let work = submit(job, deadline);
        assert!(work.readback.is_none());
        settle(job, calls, deadline);
        if let Some(tile) = work.sampling_tile {
            assert_eq!(tile, TraceTile { start: 0, count: PIXELS });
            assert_eq!(job.completed_spp(), spp);
            assert_eq!(job.tracer.expected_validation_spp(), Some(spp));
            assert!(!job.tracer.thin_sampling_ready());
            return;
        }
        assert!(work.scene_upload_bytes > 0);
    }
    panic!("P02 preparation exceeded its bounded upload batches");
}

fn readback(job: &mut RenderJob, summary: bool, deadline: Instant) -> EncodedReadbackWork {
    let work = submit(job, deadline);
    assert!(work.sampling_tile.is_none(), "validation cannot sample the next sweep");
    let ticket = work.readback.expect("every completed sweep needs a validation ticket");
    assert!(ticket.requires_verified_sweep);
    assert_eq!((ticket.width, ticket.height), (EDGE, EDGE));
    assert_eq!(ticket.epoch, job.tracer.epoch());
    assert_eq!(job.readback.as_ref().unwrap().is_validation_summary(), summary);
    assert_eq!(
        ticket.raw_bytes,
        if summary {
            32
        } else {
            u64::from(PIXELS) * crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES as u64
        }
    );
    ticket
}

fn assert_waiting_for_validation(job: &mut RenderJob) {
    assert!(job.pending());
    assert!(!job.needs_encode());
    assert!(!job.tracer.thin_sampling_ready());
    let mut encoder = job.domain.device().create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    assert!(
        job.encode_next(&mut encoder, &mut pins, &mut budget)
            .unwrap()
            .is_none(),
        "the actual encoder must wait for CPU validation acceptance"
    );
}

fn assert_same_image(job: &RenderJob, previous: &Option<Arc<TraceImage>>) {
    match (&job.image, previous) {
        (Some(current), Some(previous)) => assert!(Arc::ptr_eq(current, previous)),
        (None, None) => {}
        _ => panic!("a summary replaced or removed the existing image"),
    }
}

fn verify_cadence(domain: &Arc<DeviceResources>, scene: &Arc<PreparedScene>, deadline: Instant) {
    let mut job = job(domain, scene, 65);
    let mut calls = ImageCalls::default();
    let mut full_spp = Vec::new();
    let mut summaries = 0;
    let mut validations = 0;
    let mut previous_generation = 0;
    for spp in 1..=65 {
        sample_sweep(&mut job, &mut calls, spp, deadline);
        let previous = job.image.clone();
        let serial = job.snapshot_serial;
        let before = calls;
        let summary = !matches!(spp, 1 | 64 | 65);
        let ticket = readback(&mut job, summary, deadline);
        assert!(ticket.ticket_generation > previous_generation);
        previous_generation = ticket.ticket_generation;
        validations += 1;
        assert_waiting_for_validation(&mut job);
        wait_without_retiring(&job, deadline);
        assert_waiting_for_validation(&mut job);
        assert!(
            !job.is_complete(),
            "completed GPU work still needs CPU acceptance of the final image"
        );
        assert_same_image(&job, &previous);
        assert_eq!(job.snapshot_serial, serial);
        settle(&mut job, &mut calls, deadline);
        assert!(job.tracer.verified_sweep_complete(spp, false));
        assert!(job.tracer.thin_sampling_ready());
        assert!(job.tracer.presented_view().is_none());
        if summary {
            summaries += 1;
            assert_eq!(calls, before, "summary retirement cannot admit or freeze images");
            assert_eq!(job.snapshot_serial, serial);
            assert_same_image(&job, &previous);
        } else {
            full_spp.push(spp);
            assert_eq!(calls.admitted, before.admitted + 1);
            assert_eq!(calls.frozen, before.frozen + 1);
            assert_eq!(job.snapshot_serial, serial + 1);
            let image = job.image.as_ref().unwrap();
            assert!(image.samples.iter().all(|&count| count == spp));
            if let Some(previous) = previous {
                assert!(!Arc::ptr_eq(image, &previous));
            }
        }
    }
    assert_eq!(validations, 65);
    assert_eq!(summaries, 62);
    assert_eq!(full_spp, [1, 64, 65]);
    assert_eq!(calls, ImageCalls { admitted: 3, frozen: 3 });
    assert_eq!(job.snapshot_serial, 3);
    assert!(job.is_complete());
    assert!(!job.needs_encode());
}

fn verify_snapshot(domain: &Arc<DeviceResources>, scene: &Arc<PreparedScene>, deadline: Instant) {
    let mut job = job(domain, scene, 3);
    let mut calls = ImageCalls::default();
    sample_sweep(&mut job, &mut calls, 1, deadline);
    readback(&mut job, false, deadline);
    settle(&mut job, &mut calls, deadline);
    let previous = job.image.clone();
    let serial = job.snapshot_serial;
    sample_sweep(&mut job, &mut calls, 2, deadline);
    readback(&mut job, true, deadline);
    let before = calls;
    assert_eq!(job.snapshot(), serial + 1, "a pending summary consumes no image serial");
    assert_waiting_for_validation(&mut job);
    settle(&mut job, &mut calls, deadline);
    assert_eq!(calls, before);
    assert_eq!(job.snapshot_serial, serial);
    assert_same_image(&job, &previous);
    // The explicit request replaces the next sampling dispatch with a full
    // readback of the same completed sweep, after the summary has retired.
    readback(&mut job, false, deadline);
    assert_eq!(job.completed_spp(), 2);
    wait_without_retiring(&job, deadline);
    assert_same_image(&job, &previous);
    assert_eq!(job.snapshot_serial, serial);
    settle(&mut job, &mut calls, deadline);
    assert_eq!(job.snapshot_serial, serial + 1);
    assert_eq!(calls.admitted, before.admitted + 1);
    assert_eq!(calls.frozen, before.frozen + 1);
    assert_eq!(job.image.as_ref().unwrap().min_spp(), 2);
    assert_eq!(previous.as_ref().unwrap().min_spp(), 1);
    assert!(!Arc::ptr_eq(job.image.as_ref().unwrap(), previous.as_ref().unwrap()));
    sample_sweep(&mut job, &mut calls, 3, deadline);
    readback(&mut job, false, deadline);
    settle(&mut job, &mut calls, deadline);
    assert!(job.is_complete());
}

fn verify_interruption(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    reset: bool,
    deadline: Instant,
) {
    let mut job = job(domain, scene, 3);
    let mut calls = ImageCalls::default();
    sample_sweep(&mut job, &mut calls, 1, deadline);
    readback(&mut job, false, deadline);
    settle(&mut job, &mut calls, deadline);
    let previous = job.image.as_ref().unwrap().clone();
    let first_pixel = previous.pixels[0];
    let serial = job.snapshot_serial;
    let epoch = job.tracer.epoch();
    sample_sweep(&mut job, &mut calls, 2, deadline);
    readback(&mut job, true, deadline);
    let before = calls;
    if reset {
        let mut settings = job.settings;
        settings.seed += 1;
        job.reset(job.camera, settings);
        assert!(job.reset_pending);
    } else {
        job.cancel();
        assert!(job.cancelled);
    }
    assert!(job.pending());
    assert!(job.image.is_none());
    assert!(!job.needs_encode());
    assert!(!job.is_complete());
    settle(&mut job, &mut calls, deadline);
    assert_eq!(calls, before, "discarded summary cannot decode or freeze a CPU image");
    assert_eq!(job.snapshot_serial, serial);
    assert!(job.image.is_none());
    assert!(job.readback.is_none());
    assert!(job.tracer.presented_view().is_none());
    assert!(!job.tracer.verified_sweep_complete(2, false));
    assert!(job.tracer.expected_validation_spp().is_none());
    assert_eq!(previous.epoch, epoch);
    assert_eq!(previous.min_spp(), 1);
    assert_eq!(previous.pixels[0], first_pixel);
    if reset {
        assert_eq!(job.tracer.epoch(), epoch + 1);
        assert_eq!(job.completed_spp(), 0);
        assert!(!job.reset_pending);
        for spp in 1..=3 {
            sample_sweep(&mut job, &mut calls, spp, deadline);
            readback(&mut job, spp == 2, deadline);
            settle(&mut job, &mut calls, deadline);
        }
        assert!(job.is_complete());
        assert_eq!(job.image.as_ref().unwrap().epoch, epoch + 1);
        assert!(!Arc::ptr_eq(job.image.as_ref().unwrap(), &previous));
    } else {
        assert!(!job.needs_encode());
        assert!(!job.active());
        assert!(!job.is_complete());
    }
}

#[test]
fn actual_verified_job_retires_every_sweep_without_per_sweep_images() {
    let domain = domain();
    let mut source = fixture::scene();
    // R1 only admits 1/2/16/64 SPP and has a static lifetime. A supported smooth
    // coat uses the same verified Job state machine with ordinary reset/snapshot.
    source.materials[0].extensions.clearcoat.roughness = 0.;
    let scene = Arc::new(prepare::prepare(&source).unwrap());
    assert!(scene.has_clearcoat());
    assert!(scene.controlled_r1.is_none());
    let deadline = Instant::now() + Duration::from_secs(60);
    verify_cadence(&domain, &scene, deadline);
    verify_snapshot(&domain, &scene, deadline);
    verify_interruption(&domain, &scene, false, deadline);
    verify_interruption(&domain, &scene, true, deadline);
    assert!(domain.budget().is_valid());
}
