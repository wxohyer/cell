#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Real RenderJob white-environment images, distinct from helper probes.
use cell_3d::asset::{DecodedPrimitive, PbrExtensions, PbrSheen};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
    },
    pathtrace::{TraceAbi, input::*, job::RenderJob, prepare, tracer::TraceSettings},
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
#[path = "support/sheen_reference.rs"]
#[expect(
    dead_code,
    reason = "this image oracle shares only table interpolation; PDF and sampling are exercised by cloth_sheen"
)]
mod reference;
fn source(roughness: f64, base: f32, tint: [f64; 3]) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "cloth plane".into(),
            geometry: DecodedPrimitive {
                positions: vec![
                    [-10., -10., 0.],
                    [10., -10., 0.],
                    [10., 10., 0.],
                    [-10., 10., 0.],
                ],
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
            base_color: [base, base, base, 1.],
            metallic: 0.,
            roughness: 0.5,
            extensions: PbrExtensions {
                ior: 1.,
                specular_weight: 0.,
                sheen: PbrSheen {
                    weight: 1.,
                    roughness,
                    tint,
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        environment: TraceEnvironment {
            pixels: vec![[1.; 3]],
            ..Default::default()
        },
        ..Default::default()
    }
}
#[test]
fn sheen_job_source_is_valid_and_author_factors_survive_preparation() {
    let s = source(0.5, 0.7, [0.2, 0.4, 0.8]);
    let before = format!("{s:?}");
    let p = prepare::prepare(&s).unwrap();
    assert!(p.input_profile().contains("microfiber-ltc"));
    assert_eq!(format!("{s:?}"), before);
}
#[test]
#[ignore = "real GPU RenderJobs; exclusive queue and fresh CELL_SHEEN_JOBS_OUTPUT required"]
fn sheen_white_environment_jobs_match_directional_albedo_both_abis() {
    let output = PathBuf::from(std::env::var_os("CELL_SHEEN_JOBS_OUTPUT").unwrap());
    assert!(output.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&output).unwrap();
    let table = reference::table();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = output.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        std::fs::write(
            path.join("adapter.txt"),
            format!("{:?}", adapter.get_info()),
        )
        .unwrap();
        let mut profile = device_profile::for_adapter(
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
        for (index, (roughness, mu, base, tint)) in [
            (0.25, 1., 0., [1.; 3]),
            (0.5, 0.5, 0., [0.2, 0.4, 0.8]),
            (1., 0.2, 0., [1.; 3]),
            (0.25, 0.2, 1., [1.; 3]),
            (0.5, 0.5, 0.7, [0.2, 0.4, 0.8]),
            (1., 1., 1., [1.; 3]),
        ]
        .into_iter()
        .enumerate()
        {
            let scene = source(roughness, base, tint);
            std::fs::write(
                path.join(format!("case{index}-source.txt")),
                format!("{scene:#?}"),
            )
            .unwrap();
            let prepared = Arc::new(prepare::prepare(&scene).unwrap());
            let origin = prepared.origin();
            let mu32 = mu as f32;
            let camera = TraceCamera {
                position: [
                    3. * (1. - mu32 * mu32).sqrt() - origin[0] as f32,
                    -origin[1] as f32,
                    3. * mu32 - origin[2] as f32,
                ],
                target: origin.map(|x| -x as f32),
                near: 0.01,
                projection: TraceProjection::Orthographic { half_height: 0.125 },
                ..Default::default()
            };
            let scope = domain
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let mut job =
                RenderJob::new_with_abi(domain.clone(), prepared, camera, 32, 32, 64, abi).unwrap();
            job.settings = TraceSettings {
                seed: 721,
                max_bounces: 2,
                diffuse_bounces: 2,
                glossy_bounces: 2,
                roulette_start: 8,
                sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                ..Default::default()
            };
            job.tile_pixels = 4096;
            let start = Instant::now();
            let mut submissions = 0;
            while !job.is_complete() {
                assert!(start.elapsed() < Duration::from_secs(180), "job timeout");
                domain.device().poll(wgpu::PollType::Poll).unwrap();
                job.retire_completed().unwrap();
                if job.is_complete() {
                    break;
                }
                let mut encoder = domain.device().create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                let mut budget = FrameResourceBudget::new(FrameResourceLimits {
                    cpu_prepare_bytes: 1024 * 1024,
                    upload_bytes: 1024 * 1024,
                });
                if let Some(batch) = job
                    .encode_next(&mut encoder, &mut pins, &mut budget)
                    .unwrap()
                {
                    domain.submit_tracked(encoder.finish(), pins).unwrap();
                    domain
                        .queue()
                        .on_submitted_work_done(batch.into_completion());
                    submissions += 1;
                    domain
                        .device()
                        .poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: Some(Duration::from_secs(30)),
                        })
                        .unwrap();
                }
            }
            let image = job.image.as_ref().unwrap();
            // Keep the actual image even when a fixed numerical gate fails.
            std::fs::write(
                path.join(format!("case{index}.rgba32f")),
                bytemuck::cast_slice(&image.pixels),
            )
            .unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.invalid_samples, 0);
            assert!(image.samples.iter().all(|n| *n == 64));
            let mean: [f64; 3] = std::array::from_fn(|c| {
                image.pixels.iter().map(|p| f64::from(p[c])).sum::<f64>()
                    / image.pixels.len() as f64
            });
            let c = reference::coefficients(&table, mu, roughness);
            let scale = 1. - tint.into_iter().fold(0., f64::max) * c[2];
            let expected = tint.map(|v| v * c[2] + f64::from(base) * scale);
            std::fs::write(path.join(format!("case{index}.txt")),format!("roughness={roughness} mu={mu} base={base} tint={tint:?}\nmean={mean:?}\nexpected={expected:?}\nsubmissions={submissions}\ninvalid={} spp=64\n",image.invalid_samples)).unwrap();
            for k in 0..3 {
                assert!(
                    (mean[k] - expected[k]).abs() < 0.0005 + 0.008 * expected[k],
                    "{abi:?} case{index} mean{mean:?} expected{expected:?}"
                );
            }
            assert!(
                image
                    .pixels
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && *v >= 0.)
            );
            let preview: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|p| {
                    p[..3]
                        .iter()
                        .map(|x| (x.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8)
                })
                .collect();
            image::save_buffer(
                path.join(format!("case{index}.png")),
                &preview,
                32,
                32,
                image::ColorType::Rgb8,
            )
            .unwrap();
            job.cancel();
            drop(job);
            domain
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(30)),
                })
                .unwrap();
            assert!(pollster::block_on(scope.pop()).is_none());
        }
    }
}
