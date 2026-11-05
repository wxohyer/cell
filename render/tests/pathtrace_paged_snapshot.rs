#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Opt-in real-GPU regressions for bounded staging and whole-image CPU ownership.
use cell_3d::asset::DecodedPrimitive;
use render::{
    core::{
        device_profile::{GpuRequirements, for_adapter},
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        resource_budget::DeviceBudgetLimits,
    },
    pathtrace::{
        input::{IDENTITY, TraceInstance, TraceMaterial, TraceMesh, TraceScene},
        job::{EncodedJobWork, RenderJob},
        prepare,
        tracer::TraceImage,
    },
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const STORAGE_LIMIT: u64 = 128 * 1024 * 1024;
const STAGING_LIMIT: u64 = 8 * 1024 * 1024;
const RAW_PIXEL_BYTES: u64 = 96;
const PRESENTATION_PIXEL_BYTES: u64 = 32;

fn domain() -> Result<Arc<DeviceResources>, String> {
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
            .map_err(|error| format!("paged snapshot adapter: {error}"))?;
        println!("PAGED_SNAPSHOT_ADAPTER {:?}", adapter.get_info());
        if adapter.limits().max_storage_buffer_binding_size < STORAGE_LIMIT {
            return Err("Paged snapshot test requires a 128 MiB storage binding".into());
        }
        let mut profile = for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 4,
                preferred_compute_storage_buffers: 4,
            },
        )?;
        profile.limits.max_storage_buffer_binding_size = STORAGE_LIMIT;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("paged snapshot integration test"),
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .map_err(|error| format!("paged snapshot device: {error}"))?;
        assert_eq!(
            device.limits().max_storage_buffer_binding_size,
            STORAGE_LIMIT
        );
        Ok(DeviceResources::new(
            instance,
            device,
            queue,
            DeviceBudgetLimits {
                max_physical_bytes: 512 * 1024 * 1024,
                max_resources: 1024,
                max_consumers: 8,
                max_inflight_frames: 1,
                max_frame_pins: 1024,
            },
        ))
    })
}

fn new_job(domain: Arc<DeviceResources>, size: (u32, u32), spp: u32) -> Result<RenderJob, String> {
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "paged opaque triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [0.5, 0.5, 0.5, 1.],
            metallic: 0.,
            roughness: 1.,
            double_sided: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let scene = Arc::new(prepare::prepare(&scene)?);
    let camera = scene.default_camera();
    let mut job = RenderJob::new(domain, scene, camera, size.0, size.1, spp)?;
    job.settings.max_bounces = 2;
    job.settings.diffuse_bounces = 2;
    job.settings.glossy_bounces = 2;
    job.settings.roulette_start = 2;
    Ok(job)
}

#[derive(Default)]
struct GuardCounts {
    admitted: AtomicUsize,
    frozen: AtomicUsize,
    dropped: AtomicUsize,
    live: AtomicUsize,
    partial_observations: AtomicUsize,
}

struct ImageGuard {
    counts: Arc<GuardCounts>,
    size: (u32, u32),
    completed_spp: u32,
    admitted_bytes: usize,
}
impl Drop for ImageGuard {
    fn drop(&mut self) {
        // Drop 不能再次 panic；断言由正常测试流程在释放后检查。
        self.counts.live.fetch_sub(1, Ordering::SeqCst);
        self.counts.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

fn assert_image(image: &TraceImage, size: (u32, u32), spp: u32) {
    let pixels = size.0 as usize * size.1 as usize;
    assert_eq!((image.width, image.height), size);
    assert_eq!(image.pixels.len(), pixels);
    assert_eq!(image.samples.len(), pixels);
    assert!(image.samples.iter().all(|value| *value == spp));
    assert!(image.pixels.iter().flatten().all(|value| value.is_finite()));
    for guide in [&image.albedo, &image.normals] {
        let guide = guide.as_ref().expect("beauty snapshot retains guides");
        assert_eq!(guide.len(), pixels);
        assert!(guide.iter().flatten().all(|value| value.is_finite()));
    }
    assert_eq!(image.invalid_samples, 0);
    assert_eq!(image.diagnostics.bits(), 0);
    assert!(image.validate_diagnostics().is_ok());
}

fn retire(job: &mut RenderJob, counts: &Arc<GuardCounts>) -> Result<(), String> {
    let size = (job.width, job.height);
    let completed_spp = job.completed_spp();
    let serial = job.snapshot_serial;
    let previous = job.image.clone();
    let frozen = counts.frozen.load(Ordering::SeqCst);
    job.retire_completed_with_owned_image_admission(
        |bytes| {
            // 两个用例的每张图都超过 staging 上限，只准入一次完整图像。
            assert_eq!(
                bytes,
                TraceImage::readback_layout_bytes(size.0, size.1, 0)?
                    + std::mem::size_of::<ImageGuard>()
            );
            assert_eq!(counts.live.fetch_add(1, Ordering::SeqCst), 0);
            counts.admitted.fetch_add(1, Ordering::SeqCst);
            Ok(ImageGuard {
                counts: counts.clone(),
                size,
                completed_spp,
                admitted_bytes: bytes,
            })
        },
        |image, guard| {
            assert_eq!(guard.counts.live.load(Ordering::SeqCst), 1);
            assert_image(&image, guard.size, guard.completed_spp);
            assert!(image.retained_layout_bytes()? <= guard.admitted_bytes);
            counts.frozen.fetch_add(1, Ordering::SeqCst);
            let image = Arc::new(image);
            drop(guard);
            Ok(image)
        },
    )?;
    if counts.live.load(Ordering::SeqCst) != 0 {
        counts.partial_observations.fetch_add(1, Ordering::SeqCst);
        assert_eq!(counts.live.load(Ordering::SeqCst), 1);
        assert_eq!(counts.frozen.load(Ordering::SeqCst), frozen);
        assert_eq!(job.snapshot_serial, serial);
        match (&previous, &job.image) {
            (Some(before), Some(after)) => assert!(Arc::ptr_eq(before, after)),
            (None, None) => {}
            _ => panic!("partial snapshot replaced the published image"),
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct WorkCounts {
    sample_batches: u64,
    sample_pixels: u64,
    readback_chunks: u64,
    raw_bytes: u64,
    publications: u64,
    publication_bytes: u64,
}
impl WorkCounts {
    fn record(&mut self, work: EncodedJobWork, job: &RenderJob) {
        if let Some(tile) = work.sampling_tile {
            self.sample_batches += 1;
            self.sample_pixels += u64::from(tile.count);
        }
        if let Some(readback) = work.readback {
            assert_eq!((readback.width, readback.height), (job.width, job.height));
            assert_eq!(readback.epoch, job.tracer.epoch());
            assert!(!readback.requires_verified_sweep);
            assert!(readback.raw_bytes > 0 && readback.raw_bytes <= STAGING_LIMIT);
            assert_eq!(readback.raw_bytes % RAW_PIXEL_BYTES, 0);
            self.readback_chunks += 1;
            self.raw_bytes += readback.raw_bytes;
        }
        if work.publication_copy_bytes != 0 {
            assert_eq!(
                work.publication_copy_bytes,
                u64::from(job.width) * u64::from(job.height) * PRESENTATION_PIXEL_BYTES
            );
            self.publications += 1;
            self.publication_bytes += work.publication_copy_bytes;
        }
    }
}

fn submit_next(job: &mut RenderJob, work: &mut WorkCounts) -> Result<bool, String> {
    if !job.needs_encode() || !job.domain.has_submission_capacity() {
        return Ok(false);
    }
    let mut encoder = job
        .domain
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().map_err(|error| error.to_string())?;
    let mut budget = FrameResourceBudget::default();
    let Some(batch) = job.encode_next(&mut encoder, &mut pins, &mut budget)? else {
        return Ok(false);
    };
    work.record(batch.work_summary(), job);
    job.domain
        .submit_tracked(encoder.finish(), pins)
        .map_err(|error| error.to_string())?;
    job.domain
        .queue()
        .on_submitted_work_done(batch.into_completion());
    Ok(true)
}

fn before_deadline(job: &RenderJob, deadline: Instant) -> Result<(), String> {
    if Instant::now() >= deadline {
        return Err(format!(
            "Paged snapshot deadline: size={}x{}, spp={}, serial={}, pending={}, needs_encode={}",
            job.width,
            job.height,
            job.completed_spp(),
            job.snapshot_serial,
            job.pending(),
            job.needs_encode()
        ));
    }
    Ok(())
}

fn drive_until(
    job: &mut RenderJob,
    counts: &Arc<GuardCounts>,
    work: &mut WorkCounts,
    deadline: Instant,
    done: impl Fn(&RenderJob) -> bool,
) -> Result<(), String> {
    loop {
        before_deadline(job, deadline)?;
        job.domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|error| error.to_string())?;
        retire(job, counts)?;
        if done(job) {
            return Ok(());
        }
        submit_next(job, work)?;
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn finish_device(domain: &DeviceResources, deadline: Instant) -> Result<(), String> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or("GPU deadline")?;
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(remaining.min(Duration::from_secs(30))),
        })
        .map_err(|error| format!("paged snapshot final retirement: {error}"))?;
    assert!(!domain.has_pending_frames());
    assert!(domain.budget().is_valid());
    Ok(())
}

#[test]
#[ignore = "real GPU: 1080p, 16 SPP, 128 MiB storage bindings; explicit CI target"]
fn full_hd_snapshot_is_paged_and_keeps_whole_image_admission() -> Result<(), String> {
    let domain = domain()?;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut job = new_job(domain.clone(), (1920, 1080), 16)?;
    let counts = Arc::new(GuardCounts::default());
    let mut work = WorkCounts::default();

    // 低层 API 必须在创建读回 signal、pin 或 staging 前拒绝大图。
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().map_err(|error| error.to_string())?;
    let mut budget = FrameResourceBudget::default();
    let frame_before = budget.stats();
    let pins_before = pins.cpu_metadata().map_err(|error| error.to_string())?;
    let ledger_before = domain
        .budget()
        .cpu_metadata()
        .map_err(|error| error.to_string())?;
    let usage_before = domain.budget().usage_summary();
    let error = match job
        .tracer
        .encode_readback(&mut encoder, &mut pins, &mut budget)
    {
        Err(error) => error,
        Ok(_) => panic!("low-level whole-image readback accepted more than 8 MiB"),
    };
    assert!(error.contains("8 MiB"), "{error}");
    assert_eq!(budget.stats(), frame_before);
    assert_eq!(
        pins.cpu_metadata().map_err(|error| error.to_string())?,
        pins_before
    );
    assert_eq!(
        domain
            .budget()
            .cpu_metadata()
            .map_err(|error| error.to_string())?,
        ledger_before
    );
    assert_eq!(domain.budget().usage_summary(), usage_before);
    drop((encoder, pins));

    drive_until(&mut job, &counts, &mut work, deadline, RenderJob::is_complete)?;
    let pixels = 1920_u64 * 1080;
    assert_eq!(work.sample_pixels, pixels * 16);
    assert!(work.publications >= 2);
    assert!(work.publication_bytes >= 2 * pixels * PRESENTATION_PIXEL_BYTES);
    assert_eq!(work.raw_bytes, 2 * pixels * RAW_PIXEL_BYTES);
    // 页尾可以额外切块，不能把 ceil(total / staging) 当成固定块数。
    assert!(work.readback_chunks >= 2 * (pixels * RAW_PIXEL_BYTES).div_ceil(STAGING_LIMIT));
    assert_eq!(job.snapshot_serial, 2);
    assert_eq!(counts.admitted.load(Ordering::SeqCst), 2);
    assert_eq!(counts.frozen.load(Ordering::SeqCst), 2);
    assert_eq!(counts.dropped.load(Ordering::SeqCst), 2);
    assert_eq!(counts.live.load(Ordering::SeqCst), 0);
    assert!(counts.partial_observations.load(Ordering::SeqCst) >= 2);
    assert_image(job.image.as_ref().unwrap(), (1920, 1080), 16);
    assert_eq!(job.tracer.presented_view().unwrap().size, (1920, 1080));
    finish_device(&domain, deadline)?;
    assert!(pollster::block_on(scope.pop()).is_none());
    println!(
        "PAGED_SNAPSHOT_1080P raw_bytes={} chunks={} presentation_bytes={} publications={} snapshots={}",
        work.raw_bytes,
        work.readback_chunks,
        work.publication_bytes,
        work.publications,
        job.snapshot_serial
    );
    Ok(())
}

#[test]
#[ignore = "real GPU: two-chunk ownership, reset, cancellation and failed submission"]
fn partial_snapshot_rejection_resize_and_cancel_preserve_ownership() -> Result<(), String> {
    let domain = domain()?;
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut job = new_job(domain.clone(), (512, 256), 1)?;
    let counts = Arc::new(GuardCounts::default());
    let mut work = WorkCounts::default();
    drive_until(&mut job, &counts, &mut work, deadline, RenderJob::is_complete)?;
    let previous = job.image.as_ref().unwrap().clone();
    let serial = job.snapshot_serial;
    let epoch = previous.epoch;

    job.snapshot();
    drive_until(&mut job, &counts, &mut work, deadline, |_| {
        counts.live.load(Ordering::SeqCst) == 1
    })?;
    assert!(Arc::ptr_eq(&previous, job.image.as_ref().unwrap()));
    assert_eq!(job.snapshot_serial, serial);
    assert!(job.needs_encode() && !job.pending());
    assert!(submit_next(&mut job, &mut work)?);
    // 第二块更换 G 必须拒绝；不得再准入或 freeze 半张图。
    let error = loop {
        before_deadline(&job, deadline)?;
        domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|error| error.to_string())?;
        let result = job.retire_completed_with_owned_image_admission(
            |_| -> Result<(), String> { panic!("guard type change called admission again") },
            |_, ()| -> Result<Arc<TraceImage>, String> {
                panic!("guard type change froze an image")
            },
        );
        if let Err(error) = result {
            break error;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(error.contains("guard type changed"), "{error}");
    assert_eq!(counts.admitted.load(Ordering::SeqCst), 2);
    assert_eq!(counts.frozen.load(Ordering::SeqCst), 1);
    assert_eq!(counts.dropped.load(Ordering::SeqCst), 2);
    assert_eq!(counts.live.load(Ordering::SeqCst), 0);
    assert_eq!(job.snapshot_serial, serial);
    assert!(Arc::ptr_eq(&previous, job.image.as_ref().unwrap()));
    assert!(!job.pending());

    job.snapshot();
    drive_until(&mut job, &counts, &mut work, deadline, |_| {
        counts.live.load(Ordering::SeqCst) == 1
    })?;
    assert!(Arc::ptr_eq(&previous, job.image.as_ref().unwrap()));
    job.set_view(job.camera, job.settings, (256, 512));
    assert!(job.image.is_none(), "reset withdraws the old CPU view");
    assert!(job.pending(), "reset must still retire the partial ticket");
    assert_eq!(counts.live.load(Ordering::SeqCst), 1);
    retire(&mut job, &counts)?;
    assert_eq!(counts.live.load(Ordering::SeqCst), 0);
    assert_eq!(counts.dropped.load(Ordering::SeqCst), 3);
    assert_eq!(counts.frozen.load(Ordering::SeqCst), 1);
    assert_eq!(job.snapshot_serial, serial);
    assert_eq!((job.width, job.height), (256, 512));
    assert_eq!(job.completed_spp(), 0);
    assert!(job.image.is_none());
    assert_ne!(job.tracer.epoch(), epoch);
    drive_until(&mut job, &counts, &mut work, deadline, RenderJob::is_complete)?;
    assert_eq!(job.snapshot_serial, serial + 1);
    assert_image(job.image.as_ref().unwrap(), (256, 512), 1);
    assert_ne!(job.image.as_ref().unwrap().epoch, epoch);
    assert_image(&previous, (512, 256), 1);

    // Opaque 取消保留已请求快照的收尾语义，guard 直到完整 freeze 才释放。
    job.target_spp = 16;
    job.snapshot();
    drive_until(&mut job, &counts, &mut work, deadline, |_| {
        counts.live.load(Ordering::SeqCst) == 1
    })?;
    let samples_before_cancel = work.sample_batches;
    let freezes_before_cancel = counts.frozen.load(Ordering::SeqCst);
    job.cancel();
    assert_eq!(counts.live.load(Ordering::SeqCst), 1);
    drive_until(&mut job, &counts, &mut work, deadline, |job| {
        !job.pending() && !job.needs_encode()
    })?;
    assert_eq!(work.sample_batches, samples_before_cancel);
    assert_eq!(job.completed_spp(), 1);
    assert!(counts.frozen.load(Ordering::SeqCst) > freezes_before_cancel);
    assert_eq!(counts.live.load(Ordering::SeqCst), 0);
    assert_eq!(
        counts.admitted.load(Ordering::SeqCst),
        counts.dropped.load(Ordering::SeqCst)
    );
    assert_image(job.image.as_ref().unwrap(), (256, 512), 1);

    job.snapshot();
    drive_until(&mut job, &counts, &mut work, deadline, |_| {
        counts.live.load(Ordering::SeqCst) == 1
    })?;
    let previous = job.image.as_ref().unwrap().clone();
    let serial = job.snapshot_serial;
    let frozen = counts.frozen.load(Ordering::SeqCst);
    assert!(submit_next(&mut job, &mut work)?);
    let submitted_work = work;
    // 模拟 Host 无法确认已送入队列的提交结果：只退休真实 receipt，不接受图像。
    job.submission_failed();
    assert!(job.pending());
    assert!(!job.needs_encode());
    assert_eq!(counts.live.load(Ordering::SeqCst), 1);
    drive_until(&mut job, &counts, &mut work, deadline, |job| {
        !job.pending() && !job.needs_encode()
    })?;
    assert_eq!(work, submitted_work, "failed submission encoded more work");
    assert_eq!(counts.frozen.load(Ordering::SeqCst), frozen);
    assert_eq!(counts.live.load(Ordering::SeqCst), 0);
    assert_eq!(
        counts.admitted.load(Ordering::SeqCst),
        counts.dropped.load(Ordering::SeqCst)
    );
    assert_eq!(job.snapshot_serial, serial);
    assert!(Arc::ptr_eq(&previous, job.image.as_ref().unwrap()));
    assert!(!job.active());

    // 首次采样前取消仍可取回全零快照，不以缺少配置为由破坏旧入口语义。
    let mut cancelled = new_job(domain.clone(), (512, 256), 1)?;
    let zero_counts = Arc::new(GuardCounts::default());
    let mut zero_work = WorkCounts::default();
    cancelled.cancel();
    drive_until(
        &mut cancelled,
        &zero_counts,
        &mut zero_work,
        deadline,
        |job| !job.pending() && !job.needs_encode(),
    )?;
    assert_eq!(cancelled.completed_spp(), 0);
    assert_eq!(cancelled.snapshot_serial, 1);
    assert_eq!(zero_work.sample_batches, 0);
    assert_eq!(zero_work.publications, 0);
    assert_eq!(zero_work.raw_bytes, 512 * 256 * RAW_PIXEL_BYTES);
    assert_eq!(zero_counts.admitted.load(Ordering::SeqCst), 1);
    assert_eq!(zero_counts.frozen.load(Ordering::SeqCst), 1);
    assert_eq!(zero_counts.dropped.load(Ordering::SeqCst), 1);
    assert_eq!(zero_counts.live.load(Ordering::SeqCst), 0);
    let image = cancelled.image.as_ref().unwrap();
    assert_image(image, (512, 256), 0);
    assert!(image.pixels.iter().flatten().all(|value| *value == 0.));
    finish_device(&domain, deadline)?;
    assert!(pollster::block_on(scope.pop()).is_none());
    Ok(())
}
