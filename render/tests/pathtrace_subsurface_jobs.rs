#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::{DecodedPrimitive, PbrExtensions};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::TraceSettings,
    },
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
const UPLOAD: u64 = 32 * 1024;
fn write(p: &Path, n: &str, b: impl AsRef<[u8]>) {
    std::fs::write(p.join(n), b).unwrap();
}
fn input(rough: f32, color: [f64; 3]) -> TraceScene {
    let g = DecodedPrimitive {
        positions: vec![
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5,
            4, 3, 7, 6, 3, 6, 2,
        ],
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    };
    TraceScene {
        name: "closed world-unit glass cube".into(),
        meshes: vec![TraceMesh {
            name: "cube".into(),
            geometry: g,
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        environment: TraceEnvironment {
            pixels: vec![[1.; 3]],
            ..Default::default()
        },
        materials: vec![TraceMaterial {
            base_color: [color[0] as f32, color[1] as f32, color[2] as f32, 1.],
            metallic: 0.,
            roughness: rough,
            double_sided: true,
            extensions: PbrExtensions {
                ior: 1.,
                subsurface: cell_3d::asset::PbrSubsurface {
                    weight: 1.,
                    radius: [1.; 3],
                    scale: 1.,
                    anisotropy: 0.,
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    }
}
fn camera(s: &PreparedScene) -> TraceCamera {
    let o = s.origin();
    TraceCamera {
        position: [-o[0] as f32, -o[1] as f32, (4. - o[2]) as f32],
        target: [-o[0] as f32, -o[1] as f32, -o[2] as f32],
        near: 0.01,
        projection: TraceProjection::Orthographic { half_height: 0.125 },
        ..Default::default()
    }
}
fn domain(slots: u32, path: &Path) -> Arc<DeviceResources> {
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
            .unwrap();
        write(
            path,
            &format!("adapter-{slots}.txt"),
            format!("{:?}\n{:?}", adapter.get_info(), adapter.limits()),
        );
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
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
fn wait(domain: &DeviceResources) -> Result<(), String> {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}
fn budget() -> FrameResourceBudget {
    FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: UPLOAD,
        upload_bytes: UPLOAD,
    })
}
struct Pump {
    log: String,
    submissions: u32,
    sampling: u32,
}
impl Pump {
    fn new() -> Self {
        Self {
            log: String::new(),
            submissions: 0,
            sampling: 0,
        }
    }
    fn tick_until(
        &mut self,
        job: &mut RenderJob,
        stop: impl Fn(&RenderJob) -> bool,
    ) -> Result<(), String> {
        job.domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| format!("{e:?}"))?;
        job.retire_completed()?;
        // Closed-glass publication uses the immutable prepared-derived
        // transport, not the caller's kind or a self-reported capability bit.
        if let Some(view) = job.tracer.presented_view() {
            if job.tracer.compiled_transport().is_solid() {
                let image = job
                    .image
                    .as_ref()
                    .ok_or("glass front without qualified CPU snapshot")?;
                if view.epoch != image.epoch {
                    return Err("glass front/image epoch mismatch".into());
                }
                image.validate_diagnostics()?;
            }
        }
        if stop(job) || job.is_complete() {
            return Ok(());
        }
        let mut encoder = job
            .domain
            .device()
            .create_command_encoder(&Default::default());
        let mut pins = job.domain.new_frame().map_err(|e| format!("{e:?}"))?;
        let mut allowance = budget();
        if let Some(batch) = job.encode_next(&mut encoder, &mut pins, &mut allowance)? {
            let tile = batch.sampling_tile();
            if tile.is_some() {
                self.sampling += 1;
            }
            if allowance.stats().dynamic_upload_reserved_bytes > UPLOAD {
                return Err("upload frame exceeds declared cap".into());
            }
            job.domain
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| format!("{e:?}"))?;
            let completed = batch.into_completion();
            job.domain.queue().on_submitted_work_done(completed);
            self.submissions += 1;
            wait(&job.domain)?;
        }
        self.log += &format!(
            "submit={} sampling={} spp={} image_spp={:?} front={} paused={} cancelled={} pending={}\n",
            self.submissions,
            self.sampling,
            job.completed_spp(),
            job.image.as_ref().map(|i| i.min_spp()),
            job.tracer.has_presentation(),
            job.paused,
            job.cancelled,
            job.pending()
        );
        Ok(())
    }
    fn until(
        &mut self,
        job: &mut RenderJob,
        condition: impl Fn(&RenderJob) -> bool,
    ) -> Result<(), String> {
        let start = Instant::now();
        while !condition(job) {
            if start.elapsed() > Duration::from_secs(30) {
                return Err("actual Job pump timeout".into());
            }
            // Stop at the newly retired validated front before another sample
            // dispatch is encoded; pause then cannot race an already-queued SPP2.
            self.tick_until(job, &condition)?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "actual subsurface GPU jobs, coordinate with the shared GPU queue"]
fn subsurface_white_furnace_absorption_and_weight_jobs_two_abis() {
    let out = PathBuf::from(std::env::var_os("CELL_SUBSURFACE_JOBS_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(slots, &path);
        let errors = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = errors.clone();
        d.device().on_uncaptured_error(Arc::new(move |e| {
            captured.lock().unwrap().push(e.to_string());
        }));
        let validation = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
        for (case, albedo, radius, weight, anisotropy) in [
            ("white", [1.; 3], [1.; 3], 1., 0.),
            ("absorb", [0.; 3], [1., 2., 4.], 1., 0.),
            ("scatter", [0.9, 0.7, 0.4], [1.; 3], 1., 0.),
            ("forward", [0.9, 0.7, 0.4], [1.; 3], 1., 0.7),
            ("backward", [0.9, 0.7, 0.4], [1.; 3], 1., -0.7),
            ("mixed", [0.9, 0.7, 0.4], [1.; 3], 0.5, 0.),
        ] {
            let mut scene = input(0., albedo);
            scene.materials[0].extensions.subsurface.radius = radius;
            scene.materials[0].extensions.subsurface.weight = weight;
            scene.materials[0].extensions.subsurface.anisotropy = anisotropy;
            let prepared = Arc::new(prepare::prepare(&scene).unwrap());
            let mut job = RenderJob::new_with_abi(
                d.clone(),
                prepared.clone(),
                camera(&prepared),
                16,
                16,
                256,
                abi,
            )
            .unwrap();
            job.settings = TraceSettings {
                max_bounces: 32,
                diffuse_bounces: 32,
                glossy_bounces: 32,
                roulette_start: 32,
                sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                ..Default::default()
            };
            job.tile_pixels = 4096;
            let mut pump = Pump::new();
            let outcome = pump.until(&mut job, RenderJob::is_complete);
            write(&path, &format!("{case}-pump.txt"), &pump.log);
            outcome.unwrap();
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            write(
                &path,
                &format!("{case}-diagnostics.txt"),
                format!(
                    "invalid={} completed_spp={} sample_min={:?} sample_max={:?} max_bounces=32 diffuse_bounces=32 glossy_bounces=32 roulette_start=32\n",
                    image.invalid_samples,
                    job.completed_spp(),
                    image.samples.iter().min(),
                    image.samples.iter().max()
                ),
            );
            assert_eq!(image.invalid_samples, 0);
            assert!(image.samples.iter().all(|n| *n == 256));
            let rgb = image
                .pixels
                .iter()
                .fold([0.; 3], |mut sum, p| {
                    for c in 0..3 {
                        sum[c] += f64::from(p[c]);
                    }
                    sum
                })
                .map(|v| v / image.pixels.len() as f64);
            write(&path, &format!("{case}-mean.txt"), format!("{rgb:?}"));
            write(
                &path,
                &format!("{case}.rgba32le"),
                bytemuck::cast_slice(&image.pixels),
            );
            assert!(rgb.iter().all(|v| v.is_finite() && *v >= 0. && *v <= 1.02));
            if case == "white" {
                assert!(
                    rgb.iter().all(|v| (*v - 1.).abs() < 0.015),
                    "white furnace {rgb:?}"
                );
            }
            if case != "white" && case != "absorb" {
                let reference = match case {
                    "scatter" => [0.81152, 0.55256, 0.31162],
                    "forward" => [0.81116, 0.54321, 0.29773],
                    "backward" => [0.8144, 0.56487, 0.33659],
                    _ => [0.85576, 0.62628, 0.35581],
                };
                for c in 0..3 {
                    assert!(
                        (rgb[c] - reference[c]).abs() < 0.012,
                        "independent analog walk {case} channel {c}: {} vs {}",
                        rgb[c],
                        reference[c]
                    );
                }
            }
            if case == "absorb" {
                for c in 0..3 {
                    let expected = (-2. / radius[c]).exp();
                    assert!(
                        (rgb[c] - expected).abs() < 0.012,
                        "Beer channel {c}: {} vs {expected}",
                        rgb[c]
                    );
                }
            }
        }
        let scopes = pollster::block_on(async {
            (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            )
        });
        write(
            &path,
            "scopes.txt",
            format!("{scopes:?}; uncaptured={:?}", errors.lock().unwrap()),
        );
        assert!(
            scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
            "{scopes:?}"
        );
        assert!(errors.lock().unwrap().is_empty());
    }
}
