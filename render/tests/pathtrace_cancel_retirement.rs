//! Cancellation must consume real encoded publication receipts without presenting them.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::DecodedPrimitive;
use render::{
    core::{device_resources::DeviceResources, frame_resources::FrameResourceBudget},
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
        println!("GPU_ADAPTER {:?}", adapter.get_info());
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
        materials: vec![TraceMaterial {
            base_color: [0.3, 0.6, 0.9, 1.],
            metallic: 0.,
            roughness: 0.4,
            double_sided: true,
            extensions: cell_3d::asset::PbrExtensions {
                clearcoat: cell_3d::asset::PbrClearcoat {
                    weight: 1.,
                    roughness: 0.,
                    ior: 1.5,
                    tint: [1.; 3],
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        ..TraceScene::default()
    }
}

fn wait(domain: &DeviceResources) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(60)),
        })
        .unwrap();
}
fn fresh(domain: Arc<DeviceResources>) -> RenderJob {
    let prepared = Arc::new(prepare::prepare(&scene_input()).unwrap());
    let camera = prepared.default_camera();
    let mut job = RenderJob::new(domain, prepared, camera, 4, 4, 1).unwrap();
    println!(
        "JOB abi={:?} transport={:?} size=4x4 target_spp=1",
        job.actual_abi(),
        job.tracer.compiled_transport()
    );
    job.settings = pathtrace::tracer::TraceSettings {
        max_bounces: 2,
        diffuse_bounces: 2,
        glossy_bounces: 2,
        roulette_start: 2,
        ..Default::default()
    };
    job
}
/// Stop exactly after the production Job has encoded a publication copy. No
/// callbacks or poll may retire that receipt before the caller cancels it.
fn drive(job: &mut RenderJob, intercept: Option<(bool, bool)>) {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(Instant::now() < deadline, "Job drive timed out");
        job.domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if job.is_complete() {
            assert!(intercept.is_none(), "missed publication");
            return;
        }
        let mut encoder = job
            .domain
            .device()
            .create_command_encoder(&Default::default());
        let mut pins = job.domain.new_frame().unwrap();
        let batch = job
            .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
            .unwrap();
        let Some(batch) = batch else {
            std::thread::yield_now();
            continue;
        };
        let publication = batch.work_summary().publication_copy_bytes;
        if publication > 0 {
            if let Some((reset, abandon)) = intercept {
                assert!(
                    job.tracer.publication_pending(),
                    "real receipt must exist before cancel"
                );
                assert!(
                    !job.tracer.has_presentation(),
                    "first copy cannot already be front"
                );
                println!(
                    "INTERCEPT reset={reset} abandon={abandon} publication_bytes={publication} pending=true"
                );
                if reset {
                    job.reset(job.camera, job.settings);
                }
                job.cancel();
                assert!(job.cancelled);
                if abandon {
                    drop(batch);
                    drop(encoder);
                    drop(pins);
                } else {
                    job.domain.submit_tracked(encoder.finish(), pins).unwrap();
                    job.domain
                        .queue()
                        .on_submitted_work_done(batch.into_completion());
                    wait(&job.domain);
                }
                return;
            }
        }
        job.domain.submit_tracked(encoder.finish(), pins).unwrap();
        job.domain
            .queue()
            .on_submitted_work_done(batch.into_completion());
        wait(&job.domain);
    }
}
#[test]
#[ignore = "real GPU production CoatedJob publication cancellation and recovery"]
fn coated_publication_cancel_retires_completed_and_abandoned_copies() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut failures = vec![];
    for reset in [false, true] {
        for abandon in [false, true] {
            let mut job = fresh(domain.clone());
            drive(&mut job, Some((reset, abandon)));
            for _ in 0..8 {
                domain.device().poll(wgpu::PollType::Poll).unwrap();
                // Abandoned work may report an error; cleanup must still consume
                // the receipt and suppress image publication.
                let outcome = job.retire_completed();
                println!(
                    "RETIRE reset={reset} abandon={abandon} outcome={outcome:?} publication_pending={} job_pending={}",
                    job.tracer.publication_pending(),
                    job.pending()
                );
            }
            assert!(job.image.is_none());
            assert!(!job.tracer.has_presentation());
            if job.pending() || job.tracer.publication_pending() {
                failures.push(format!(
                    "reset={reset} abandon={abandon}: cancelled receipt still pending"
                ));
                continue;
            }
            job.reset(job.camera, job.settings);
            drive(&mut job, None);
            assert!(job.is_complete());
            assert!(job.tracer.has_presentation());
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(job.completed_spp(), 1);
            assert!(image.samples.iter().all(|count| *count == 1));
            assert_eq!(image.invalid_samples, 0);
            assert!(
                image.pixels.iter().any(|p| p[..3].iter().any(|c| *c > 0.)),
                "recovery must have actual radiance"
            );
            assert!(
                image
                    .normals
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|n| n.iter().any(|v| v.abs() > 0.)),
                "recovery must hit real geometry"
            );
            println!("RECOVERED reset={reset} abandon={abandon}");
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
    assert!(failures.is_empty(), "{}", failures.join("; "));
}
