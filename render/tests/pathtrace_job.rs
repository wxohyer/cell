#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::DecodedPrimitive;
use render::{
    core::{
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{self, input::*, job::RenderJob, prepare},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("real GPU adapter");
        let profile =
            render::core::device_profile::for_adapter(&adapter, pathtrace::gpu_requirements(true))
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
fn scene_input() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "triangle".into(),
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
        materials: vec![TraceMaterial::default()],
        ..TraceScene::default()
    }
}
fn job(domain: Arc<DeviceResources>, spp: u32) -> RenderJob {
    let scene = scene_input();
    let scene = Arc::new(prepare::prepare(&scene).unwrap());
    let camera = scene.default_camera();
    let mut job = RenderJob::new(domain, scene, camera, 32, 32, spp).unwrap();
    job.tile_pixels = 128;
    job
}
/// Test host: no Window/Surface. Every command and budget is owned by this test host.
fn tick(job: &mut RenderJob, admission: &GpuWorkClient) {
    job.domain.device().poll(wgpu::PollType::Poll).unwrap();
    job.retire_completed().unwrap();
    if !job.needs_encode() {
        admission.withdraw();
        return;
    }
    let Some(permit) = admission.try_acquire() else {
        return;
    };
    let mut encoder = job
        .domain
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    if let Some(batch) = job
        .encode_next(&mut encoder, &mut pins, &mut budget)
        .unwrap()
    {
        job.domain.submit_tracked(encoder.finish(), pins).unwrap();
        let done = batch.into_completion();
        job.domain.queue().on_submitted_work_done(move || {
            done();
            drop(permit);
        });
    }
}
fn until(job: &mut RenderJob, admission: &GpuWorkClient, done: impl Fn(&RenderJob) -> bool) {
    let timeout = Instant::now() + Duration::from_secs(30);
    while !done(job) {
        assert!(Instant::now() < timeout, "job timed out");
        tick(job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn primary_orthographic_and_clip_planes_use_the_real_gpu_projection() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    let camera = TraceCamera {
        position: [0., 0., 3.],
        target: [0., 0., 0.],
        projection: TraceProjection::Orthographic { half_height: 2. },
        ..Default::default()
    };
    let settings = pathtrace::tracer::TraceSettings {
        background_mode: 4,
        ..Default::default()
    };
    job.set_view(camera, settings, (32, 32));
    until(&mut job, &admission, RenderJob::is_complete);
    let coverage = job
        .image
        .as_ref()
        .unwrap()
        .pixels
        .iter()
        .map(|p| p[3])
        .sum::<f32>();
    // Triangle area=2, orthographic field area=16: 1/8 of 1024 pixels.
    assert!(
        (coverage - 128.).abs() < 16.,
        "orthographic coverage {coverage}"
    );
    for camera in [
        TraceCamera {
            far: Some(2.),
            ..camera
        },
        TraceCamera {
            near: 3.5,
            ..camera
        },
    ] {
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        assert!(
            job.image
                .as_ref()
                .unwrap()
                .pixels
                .iter()
                .all(|p| p[3] == 0.)
        );
        assert!(
            job.image
                .as_ref()
                .unwrap()
                .normals
                .as_ref()
                .unwrap()
                .iter()
                .all(|n| *n == [0.; 3])
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
#[test]
fn no_surface_cancel_pause_resize_and_late_readback() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain.clone(), 2);
    job.tracer.set_host_view_tag(17);
    job.paused = true;
    for _ in 0..3 {
        tick(&mut job, &admission);
    }
    assert_eq!(job.completed_spp(), 0);
    job.paused = false;
    until(&mut job, &admission, RenderJob::is_complete);
    let old_epoch = job.image.as_ref().unwrap().epoch;
    let previous_view = job.tracer.presented_view().unwrap();
    assert_eq!(previous_view.camera.position, job.camera.position);
    assert_eq!(previous_view.settings, job.settings);
    assert_eq!(previous_view.host_view_tag, 17);
    let serial = job.snapshot_serial;
    job.snapshot();
    tick(&mut job, &admission);
    assert!(job.pending());
    let mut camera = job.camera;
    camera.position[0] += 0.25;
    job.set_view(camera, job.settings, (48, 24));
    job.tracer.set_host_view_tag(18);
    assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 17);
    assert_eq!(
        job.tracer.presented_view().unwrap().camera.position,
        previous_view.camera.position
    );
    until(&mut job, &admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap();
    assert_eq!((image.width, image.height), (48, 24));
    assert_ne!(image.epoch, old_epoch);
    assert_eq!(image.min_spp(), 2);
    let presented = job.tracer.presented_view().unwrap();
    assert_eq!(presented.camera.position, camera.position);
    assert_eq!(presented.size, (48, 24));
    assert_eq!(presented.host_view_tag, 18);
    assert_ne!(presented.epoch, previous_view.epoch);
    // Old-view readback retired without publication; only the new first/final snapshots count.
    assert_eq!(job.snapshot_serial, serial + 2);
    job.reset(job.camera, job.settings);
    tick(&mut job, &admission);
    job.cancel();
    until(&mut job, &admission, |job| {
        job.cancelled && !job.pending() && job.image.is_some()
    });
    let count = job.completed_spp();
    for _ in 0..4 {
        tick(&mut job, &admission);
    }
    assert_eq!(job.completed_spp(), count);
    assert!(pollster::block_on(scope.pop()).is_none());
}
#[test]
fn two_jobs_share_one_device_and_both_finish_with_fair_admission() {
    let domain = domain();
    let scheduler = domain.shared(GpuWorkScheduler::default);
    let a = scheduler.register(GpuWorkPriority::Interactive);
    let b = scheduler.register(GpuWorkPriority::Thumbnail);
    let mut first = job(domain.clone(), 3);
    let mut second = job(domain.clone(), 2);
    second.tile_pixels = 256;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !first.is_complete() || !second.is_complete() {
        assert!(Instant::now() < deadline);
        tick(&mut first, &a);
        tick(&mut second, &b);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(Arc::ptr_eq(&first.domain, &second.domain));
    assert_eq!(first.image.as_ref().unwrap().min_spp(), 3);
    assert_eq!(second.image.as_ref().unwrap().min_spp(), 2);
    assert_eq!(first.image.as_ref().unwrap().invalid_samples, 0);
    assert_eq!(second.image.as_ref().unwrap().invalid_samples, 0);
    drop((first, second));
    domain
        .device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    assert!(!domain.has_pending_frames());
}

#[test]
fn readback_admission_and_registration_failure_preserve_previous_image() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    until(&mut job, &admission, RenderJob::is_complete);
    let old = job.image.as_ref().unwrap().clone();
    let serial = job.snapshot_serial;
    for reject_allocation in [true, false] {
        job.snapshot();
        tick(&mut job, &admission);
        assert!(job.pending());
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut invoked = false;
        loop {
            assert!(Instant::now() < deadline);
            job.domain.device().poll(wgpu::PollType::Poll).unwrap();
            let result = job.retire_completed_with_image_admission(
                |bytes| {
                    invoked = true;
                    assert_eq!(
                        bytes,
                        render::pathtrace::tracer::TraceImage::readback_layout_bytes(32, 32, 0)
                            .unwrap()
                    );
                    if reject_allocation {
                        Err("allocation rejected".into())
                    } else {
                        Ok(())
                    }
                },
                |_, ()| Err("registration rejected".into()),
            );
            if let Err(error) = result {
                assert_eq!(
                    error,
                    if reject_allocation {
                        "allocation rejected"
                    } else {
                        "registration rejected"
                    }
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(invoked);
        assert!(Arc::ptr_eq(&old, job.image.as_ref().unwrap()));
        assert_eq!(job.snapshot_serial, serial);
        assert!(!job.pending());
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn denoised_chunk_rejection_keeps_pending_owner_and_can_retry() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut job = job(domain, 2);
    until(&mut job, &admission, RenderJob::is_complete);
    let old = job.image.as_ref().unwrap().clone();
    job.tracer.queue_denoised_image(old.clone()).unwrap();
    let mut encoder = job
        .domain
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    let result =
        job.encode_next_with_image_admission(&mut encoder, &mut pins, &mut budget, |bytes| {
            assert_eq!(bytes, 32 * 1024 + std::mem::size_of::<Vec<u8>>());
            Err::<(), _>("upload rejected".into())
        });
    assert!(matches!(result, Err(ref error) if error == "upload rejected"));
    drop((encoder, pins));
    assert!(job.tracer.has_pending_denoise());
    assert!(Arc::ptr_eq(&old, job.image.as_ref().unwrap()));
    until(&mut job, &admission, |job| {
        !job.tracer.has_pending_denoise()
    });
    assert!(Arc::ptr_eq(&old, job.image.as_ref().unwrap()));
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn invalidated_device_retires_job_without_retrying_or_claiming_completion() {
    let domain = domain();
    let mut job = job(domain.clone(), 1);
    domain.budget().invalidate();
    assert!(
        job.retire_completed()
            .unwrap_err()
            .contains("device was lost")
    );
    assert!(job.cancelled);
    assert!(!job.is_complete());
    assert!(!job.needs_encode());
    assert!(job.image.is_none());
}

#[test]
fn dropping_an_encoded_batch_without_submission_cannot_leave_job_pending() {
    let domain = domain();
    let mut job = job(domain.clone(), 1);
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let batch = job
        .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
        .unwrap()
        .unwrap();
    assert!(job.pending());
    drop(encoder);
    drop(pins);
    drop(batch);
    assert!(!job.pending());
    assert!(job.retire_completed().unwrap_err().contains("abandoned"));
    assert!(job.cancelled);
    assert_eq!(job.completed_spp(), 0);
}

#[test]
fn grounded_background_changes_only_primary_misses_and_retains_published_settings() {
    use cell_3d::render_recipe::GroundedBackground;
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut input = scene_input();
    input.environment = TraceEnvironment {
        width: 16,
        height: 8,
        pixels: (0..128)
            .map(|i| [i as f32 / 128., 1. - i as f32 / 256., 0.1])
            .collect(),
        intensity: 1.,
        rotation: 0.,
    };
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    let camera = TraceCamera {
        position: [3., 2., 5.],
        target: [0.; 3],
        ..Default::default()
    };
    for camera in [
        camera,
        TraceCamera {
            projection: TraceProjection::Orthographic { half_height: 2. },
            ..camera
        },
    ] {
        let mut job = RenderJob::new(domain.clone(), scene.clone(), camera, 32, 32, 4).unwrap();
        let settings = pathtrace::tracer::TraceSettings {
            seed: 41,
            background_mode: 4,
            ..Default::default()
        };
        job.set_view(camera, settings, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let ordinary = job.image.as_ref().unwrap().clone();
        let dome = GroundedBackground {
            capture_height: 2.,
            radius: 20.,
            ground_height: -1.,
            center: [0.; 2],
        };
        let grounded = pathtrace::tracer::TraceSettings {
            grounded_background: Some(dome),
            ..settings
        };
        job.set_view(camera, grounded, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert_eq!(
            image.pixels, ordinary.pixels,
            "hidden background cannot modify any beauty or coverage sample"
        );
        assert_eq!(image.albedo, ordinary.albedo);
        assert_eq!(image.normals, ordinary.normals);
        assert_eq!(image.invalid_samples, 0);
        let visible = pathtrace::tracer::TraceSettings {
            background_mode: 0,
            ..settings
        };
        job.set_view(camera, visible, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let ordinary = job.image.as_ref().unwrap().clone();
        let visible_grounded = pathtrace::tracer::TraceSettings {
            grounded_background: Some(dome),
            ..visible
        };
        job.set_view(camera, visible_grounded, (32, 32));
        until(&mut job, &admission, RenderJob::is_complete);
        let image = job.image.as_ref().unwrap();
        assert!(
            image
                .pixels
                .iter()
                .zip(&ordinary.pixels)
                .any(|(a, b)| a != b),
            "visible gradient environment must change"
        );
        assert_eq!(image.albedo, ordinary.albedo);
        assert_eq!(image.normals, ordinary.normals);
        assert_eq!(image.samples, ordinary.samples);
        assert_eq!(image.invalid_samples, 0);
        assert_eq!(
            job.tracer.presented_view().unwrap().settings,
            visible_grounded
        );
        // A working change must not relabel the already published full frame.
        job.set_view(camera, visible, (32, 32));
        assert_eq!(
            job.tracer.presented_view().unwrap().settings,
            visible_grounded
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
