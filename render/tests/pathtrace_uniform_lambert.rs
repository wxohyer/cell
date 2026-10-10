#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Real GPU regression for the constant-environment Lambert proposal choice.
use render::{
    core::{
        device_profile::{GpuRequirements, for_adapter},
        device_resources::DeviceResources,
    },
    pathtrace::{TraceAbi, input::*, job::RenderJob, prepare, tracer::TraceSettings},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

fn source(pixels: Vec<[f32; 3]>, height: u32) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "Lambert plane".into(),
            geometry: cell_3d::asset::DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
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
        materials: vec![TraceMaterial {
            base_color: [0.5, 0.5, 0.5, 1.],
            metallic: 0.,
            roughness: 0.5,
            extensions: cell_3d::asset::PbrExtensions {
                ior: 1.,
                specular_weight: 0.,
                ..Default::default()
            },
            ..Default::default()
        }],
        environment: TraceEnvironment {
            width: 1,
            height,
            pixels,
            intensity: 1.,
            rotation: 0.,
        },
        ..Default::default()
    }
}
fn wait(domain: &DeviceResources) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .unwrap();
}
#[test]
#[ignore = "actual GPU constant-environment sampling regression; explicit artifact directory required"]
fn lambert_uniform_environment_reduces_variance_without_losing_last_bounce_or_black() {
    let root = PathBuf::from(std::env::var_os("CELL_UNIFORM_ENV_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&root).unwrap();
    let mut compact = Vec::new();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            ..Default::default()
        }))
        .unwrap();
        let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
        let mut profile = for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: profile.limits,
            ..Default::default()
        }))
        .unwrap();
        let domain = DeviceResources::new(instance, device, queue, Default::default());
        let errors = Arc::new(AtomicU64::new(0));
        let observer = errors.clone();
        domain.device().on_uncaptured_error(Arc::new(move |_| {
            observer.fetch_add(1, Ordering::SeqCst);
        }));
        let validation = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Internal);
        let out = root.join(format!("{abi:?}"));
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("adapter.txt"), format!("{:?}", adapter.get_info())).unwrap();
        let cases = [
            ("uniform", 2, 3, vec![[1.; 3]], 1),
            ("last-bounce", 1, 3, vec![[1.; 3]], 1),
            ("black", 2, 3, vec![[0.; 3]], 1),
            ("nonuniform", 2, 3, vec![[2.; 3], [0.; 3]], 2),
            ("roulette", 2, 0, vec![[1.; 3]], 1),
        ];
        for (index, (name, depth, roulette, pixels, height)) in cases.into_iter().enumerate() {
            let scene = Arc::new(prepare::prepare(&source(pixels, height)).unwrap());
            let camera = TraceCamera {
                position: [0., 0., 2.],
                target: [0.; 3],
                projection: TraceProjection::Orthographic { half_height: 0.5 },
                near: 0.01,
                ..Default::default()
            };
            let mut job =
                RenderJob::new_with_abi(domain.clone(), scene, camera, 64, 64, 64, abi).unwrap();
            job.settings = TraceSettings {
                seed: 0,
                max_bounces: depth,
                diffuse_bounces: 1,
                glossy_bounces: 0,
                roulette_start: roulette,
                ..Default::default()
            };
            job.presentation_enabled = false;
            job.tile_pixels = 4096;
            let start = Instant::now();
            let mut samples = 0;
            while !job.is_complete() {
                assert!(start.elapsed() < Duration::from_secs(30));
                wait(&domain);
                job.retire_completed().unwrap();
                if job.is_complete() {
                    break;
                }
                let mut encoder = domain.device().create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                let mut budget = render::core::frame_resources::FrameResourceBudget::default();
                if let Some(batch) = job
                    .encode_next(&mut encoder, &mut pins, &mut budget)
                    .unwrap()
                {
                    samples += u32::from(batch.sampling_tile().is_some());
                    domain.submit_tracked(encoder.finish(), pins).unwrap();
                    domain
                        .queue()
                        .on_submitted_work_done(batch.into_completion());
                }
            }
            assert_eq!(samples, 64);
            assert_eq!(job.actual_abi(), abi);
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.invalid_samples, 0);
            assert!(image.samples.iter().all(|s| *s == 64));
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|p| p[3] == 1. && p.iter().all(|v| v.is_finite() && *v >= 0.))
            );
            let target = if name == "black" { 0. } else { 0.5 };
            let mean = image.pixels.iter().map(|p| f64::from(p[0])).sum::<f64>() / 4096.;
            let rmse = (image
                .pixels
                .iter()
                .map(|p| (f64::from(p[0]) - target).powi(2))
                .sum::<f64>()
                / 4096.)
                .sqrt();
            assert!((mean - target).abs() < 0.005, "{abi:?}/{name} mean{mean}");
            if name == "uniform" {
                assert!(rmse < 0.000001, "uniform variance {rmse}");
            }
            if name == "black" {
                assert!(image.pixels.iter().all(|p| p[..3] == [0.; 3]));
            }
            let bytes = bytemuck::cast_slice::<_, u8>(&image.pixels).to_vec();
            if abi == TraceAbi::Compact4 {
                compact.push(bytes.clone());
            } else {
                assert_eq!(bytes, compact[index], "{name} two ABI");
            }
            std::fs::write(out.join(format!("{name}-rgba.bin")), &bytes).unwrap();
            std::fs::write(
                out.join(format!("{name}-metrics.txt")),
                format!(
                    "mean={mean:.17} rmse={rmse:.17} target={target} actual_samples64 invalid0\n"
                ),
            )
            .unwrap();
            drop(job);
            wait(&domain);
            assert_eq!(domain.budget().submitted_frame_count(), 0);
        }
        let i = pollster::block_on(internal.pop());
        let o = pollster::block_on(oom.pop());
        let v = pollster::block_on(validation.pop());
        let n = errors.load(Ordering::SeqCst);
        std::fs::write(
            out.join("scopes.txt"),
            format!("internal={i:?} oom={o:?} validation={v:?} uncaptured={n}"),
        )
        .unwrap();
        assert!(i.is_none() && o.is_none() && v.is_none() && n == 0);
    }
}
