#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Opt-in real-GPU negative qualification checks; no Window/Surface or output files.
use cell_3d::asset::DecodedPrimitive;
use render::{
    core::{
        device_profile::{GpuRequirements, for_adapter},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits, GpuReadbackSignal},
        resource_budget::{DeviceBudgetLimits, FrameSubmission},
    },
    pathtrace::{
        RendererManagedMissingBound, RendererManagedPlan, TraceAbi,
        input::{IDENTITY, TraceInstance, TraceMaterial, TraceMesh, TraceScene},
        job::{EncodedJobBatch, RenderJob},
        prepare::{self, PreparedScene},
        tracer::TraceTile,
    },
};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SIZE: u32 = 16;
const CASE_TIMEOUT: Duration = Duration::from_secs(15);
fn limits() -> DeviceBudgetLimits {
    DeviceBudgetLimits {
        max_physical_bytes: 512 * 1024 * 1024,
        max_resources: 1024,
        max_consumers: 8,
        max_inflight_frames: 1,
        max_frame_pins: 1024,
    }
}
fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                ..Default::default()
            })
            .await
            .expect("real GPU adapter");
        let slots = match abi {
            TraceAbi::Compact4 => 4,
            TraceAbi::Extended8 => 8,
        };
        let mut profile = for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        println!("NoWake negative adapter {abi:?}: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("NoWake qualification negative test"),
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, limits())
    })
}
fn prepared() -> Arc<PreparedScene> {
    Arc::new(
        prepare::prepare(&TraceScene {
            meshes: vec![TraceMesh {
                name: "NoWake triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial::default()],
            ..TraceScene::default()
        })
        .unwrap(),
    )
}
fn strict_job(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    abi: TraceAbi,
) -> RenderJob {
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        SIZE,
        SIZE,
        1,
        abi,
    )
    .unwrap();
    job.presentation_enabled = false;
    job.tile_pixels = SIZE * SIZE;
    job.qualify_static_recipe_profile_with_no_wake_frames(FrameResourceLimits::default())
        .unwrap();
    assert_eq!(job.actual_abi(), abi);
    let plan = job.qualified_renderer_managed_plan().unwrap();
    let RendererManagedPlan::Incomplete(_) = plan;
    assert_eq!(plan.missing().iter().count(), 11);
    assert!(
        !plan
            .missing()
            .contains(RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven)
    );
    assert_eq!(
        plan.known().fixed_no_wake_frame_limits(),
        Some(FrameResourceLimits::default())
    );
    job
}
#[derive(Default)]
struct ObservedPeak {
    physical_bytes: u64,
    resources: usize,
}
impl ObservedPeak {
    fn observe(&mut self, domain: &DeviceResources) {
        let usage = domain.budget().usage_summary();
        let metadata = domain.budget().cpu_metadata().unwrap();
        let cap = domain.budget().limits();
        assert!(usage.physical_bytes <= cap.max_physical_bytes);
        assert!(metadata.physical_records <= cap.max_resources);
        assert!(metadata.consumers <= cap.max_consumers);
        assert!(usage.submitted_frames <= cap.max_inflight_frames);
        self.physical_bytes = self.physical_bytes.max(usage.physical_bytes);
        self.resources = self.resources.max(metadata.physical_records);
    }
}
struct PendingReadback {
    submission: FrameSubmission,
    batch: EncodedJobBatch,
    signals: Vec<Arc<GpuReadbackSignal>>,
    submitted: usize,
}
fn before_deadline(deadline: Instant) {
    assert!(Instant::now() < deadline, "NoWake GPU case timed out");
}
fn prime_readback(
    job: &mut RenderJob,
    domain: &Arc<DeviceResources>,
    deadline: Instant,
    peak: &mut ObservedPeak,
) -> PendingReadback {
    let mut submitted = 0;
    loop {
        before_deadline(deadline);
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        assert!(job.image.is_none(), "stop before any readback CPU decode");
        let metadata = domain.budget().cpu_metadata().unwrap();
        if job.needs_encode()
            && domain.has_submission_capacity()
            && metadata.retiring.frames == 0
            && metadata.retiring.batches == 0
        {
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut frame = job.new_static_recipe_frame().unwrap();
            if let Some(batch) = job
                .encode_next(&mut encoder, &mut pins, &mut frame)
                .unwrap()
            {
                peak.observe(domain);
                let signals = frame.take_readback_signals();
                let command = encoder.finish();
                submitted += 1;
                if !signals.is_empty() {
                    assert_eq!(signals.len(), 1);
                    assert!(batch.sampling_tile().is_none());
                    assert!(
                        !signals[0].on_complete(|| panic!("actual strict signal accepted wake"))
                    );
                    // The test Host deliberately retains the real ledger receipt
                    // until after the negative probe. This makes pending ownership
                    // deterministic even if the GPU completes immediately. Complete
                    // is still installed on the original queue before retirement.
                    let submission = pins.submit().unwrap();
                    domain.queue().submit([command]);
                    assert_eq!(submission.generation(), domain.budget().generation());
                    assert!(job.pending());
                    assert_eq!(domain.budget().submitted_frame_count(), 1);
                    peak.observe(domain);
                    return PendingReadback {
                        submission,
                        batch,
                        signals,
                        submitted,
                    };
                }
                domain.submit_tracked(command, pins).unwrap();
                domain
                    .queue()
                    .on_submitted_work_done(batch.into_completion());
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[derive(Clone, Copy, Debug)]
enum InvalidFrame {
    OrdinaryCapOne,
    ForeignOwner,
    Sealed,
}

#[test]
#[ignore = "requires explicit real GPU validation on both trace ABIs"]
fn strict_no_wake_rejects_three_frame_origins_and_drains_original_readback() {
    let scene = prepared();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let errors: Arc<Mutex<Option<wgpu::Error>>> = Arc::new(Mutex::new(None));
        let captured = errors.clone();
        domain.device().on_uncaptured_error(Arc::new(move |error| {
            let mut first = captured.lock().unwrap();
            if first.is_none() {
                *first = Some(error);
            }
        }));
        let scopes = [
            domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation),
            domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Internal),
        ];
        for case in [
            InvalidFrame::OrdinaryCapOne,
            InvalidFrame::ForeignOwner,
            InvalidFrame::Sealed,
        ] {
            let deadline = Instant::now() + CASE_TIMEOUT;
            let mut peak = ObservedPeak::default();
            let mut job = strict_job(&domain, &scene, abi);
            peak.observe(&domain);
            let mut foreign_owner_bytes = None;
            let mut invalid = match case {
                InvalidFrame::OrdinaryCapOne => FrameResourceBudget::try_with_readback_capacity(
                    FrameResourceLimits::default(),
                    1,
                )
                .unwrap(),
                InvalidFrame::ForeignOwner => {
                    let mut foreign = strict_job(&domain, &scene, abi);
                    peak.observe(&domain);
                    foreign_owner_bytes = Some(domain.budget().usage_summary().physical_bytes);
                    let frame = foreign.new_static_recipe_frame().unwrap();
                    // Keep the actual qualifier while releasing the unused Job's
                    // GPU owners before priming the original Job's readback.
                    drop(foreign);
                    peak.observe(&domain);
                    frame
                }
                InvalidFrame::Sealed => {
                    let mut frame = job.new_static_recipe_frame().unwrap();
                    assert!(frame.take_readback_signals().is_empty());
                    frame
                }
            };
            let pending = prime_readback(&mut job, &domain, deadline, &mut peak);
            let receipt_id = pending.submission.id().get();
            let before_spp = job.completed_spp();
            assert_eq!(before_spp, 1);
            let before_serial = job.snapshot_serial;
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let before_ledger = domain.budget().cpu_metadata().unwrap();
            let before_usage = domain.budget().usage_summary();
            let before_pins = pins.cpu_metadata().unwrap();
            let before_frame = invalid.stats();
            let admissions = Cell::new(0usize);
            let error = match case {
                InvalidFrame::OrdinaryCapOne => match job.encode_next_with_image_admission(
                    &mut encoder,
                    &mut pins,
                    &mut invalid,
                    |_| {
                        admissions.set(admissions.get() + 1);
                        Ok(())
                    },
                ) {
                    Err(error) => error,
                    Ok(_) => panic!("ordinary cap1 frame was accepted by strict Job"),
                },
                InvalidFrame::ForeignOwner => {
                    let camera = job.camera;
                    let settings = job.settings;
                    match job.tracer.encode_batch(
                        &mut encoder,
                        &mut pins,
                        &mut invalid,
                        camera,
                        settings,
                        TraceTile {
                            start: 0,
                            count: SIZE * SIZE,
                        },
                    ) {
                        Err(error) => error,
                        Ok(_) => panic!("foreign frame was accepted by direct Tracer batch"),
                    }
                }
                InvalidFrame::Sealed => {
                    match job
                        .tracer
                        .encode_readback(&mut encoder, &mut pins, &mut invalid)
                    {
                        Err(error) => error,
                        Ok(_) => panic!("sealed frame was accepted by direct Tracer readback"),
                    }
                }
            };
            assert!(
                error.contains("static recipe profile"),
                "wrong refusal: {error}"
            );
            assert_eq!(admissions.get(), 0);
            assert_eq!(invalid.stats(), before_frame);
            assert_eq!(pins.cpu_metadata().unwrap(), before_pins);
            assert_eq!(domain.budget().cpu_metadata().unwrap(), before_ledger);
            assert_eq!(domain.budget().usage_summary(), before_usage);
            assert_eq!(job.completed_spp(), before_spp);
            assert_eq!(job.snapshot_serial, before_serial);
            assert!(job.image.is_none() && job.pending());
            assert!(Arc::ptr_eq(job.cleanup_device_resources(), &domain));
            assert!(
                job.qualified_renderer_managed_plan().is_err(),
                "refusal must latch drain"
            );
            assert!(job.new_static_recipe_frame().is_err());
            drop(encoder);
            drop(pins);
            // Retire the same receipts on the original queue, never recreate a
            // batch, invalidate a healthy device, or decode the cancelled image.
            let PendingReadback {
                submission,
                batch,
                signals,
                submitted,
            } = pending;
            let completed = batch.into_completion();
            domain.queue().on_submitted_work_done(move || {
                assert!(submission.complete());
                completed();
            });
            job.cancel();
            let decodes = Cell::new(0usize);
            loop {
                before_deadline(deadline);
                domain.device().poll(wgpu::PollType::Poll).unwrap();
                job.retire_completed_with_image_admission(
                    |_| {
                        admissions.set(admissions.get() + 1);
                        Ok(())
                    },
                    |image, ()| {
                        decodes.set(decodes.get() + 1);
                        Ok(Arc::new(image))
                    },
                )
                .unwrap();
                let metadata = domain.budget().cpu_metadata().unwrap();
                if !job.pending()
                    && !domain.has_pending_frames()
                    && metadata.retiring.frames == 0
                    && metadata.retiring.batches == 0
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(admissions.get(), 0);
            assert_eq!(decodes.get(), 0);
            assert!(signals.iter().all(|signal| signal.is_complete()));
            assert!(job.image.is_none());
            assert_eq!(job.snapshot_serial, before_serial);
            assert_eq!(job.completed_spp(), before_spp);
            assert!(!job.needs_encode());
            assert!(domain.budget().is_valid());
            peak.observe(&domain);
            assert!(errors.lock().unwrap().is_none());
            println!(
                "NoWake negative {abi:?}/{case:?}: original_receipt={receipt_id} submitted={submitted} before_spp={before_spp} admission=0 decode=0 pending=0 retiring=0 foreign_owner_bytes={foreign_owner_bytes:?} observed_peak_bytes={} observed_peak_resources={} error={error}",
                peak.physical_bytes, peak.resources
            );
        }
        for scope in scopes.into_iter().rev() {
            assert!(pollster::block_on(scope.pop()).is_none());
        }
        assert!(errors.lock().unwrap().is_none());
    }
}
