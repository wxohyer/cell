#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::{
    DecodedPrimitive, PbrExtensions, PbrTransmission, PbrTransmissionProfile, PbrVolume,
};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
    },
    pathtrace::{
        self, TraceAbi,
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
            base_color: [1.; 4],
            metallic: 0.,
            roughness: rough,
            double_sided: true,
            extensions: PbrExtensions {
                transmission: PbrTransmission {
                    profile: PbrTransmissionProfile::Solid,
                    factor: 1.,
                },
                volume: PbrVolume {
                    attenuation_color: color,
                    attenuation_distance: 1.,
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
#[test]
fn solid_author_prepare_keeps_original_and_rejects_open_or_partial_source() {
    let s = input(0.3, [0.8, 0.6, 0.4]);
    let before = format!("{s:?}");
    let p = prepare::prepare(&s).unwrap();
    assert!(p.input_profile().contains("solid-closed"));
    assert!(pathtrace::tracer::TraceTransportSpecialization::for_prepared(&p).is_solid());
    assert_eq!(before, format!("{s:?}"));
    let e = prepare::estimate_preparation(&s).unwrap();
    assert!(e.scratch_bytes >= 64 * 1024 * 1024);
    let mut bad = s.clone();
    bad.meshes[0].geometry.indices.truncate(33);
    assert!(prepare::prepare(&bad).is_err());
    let mut bad = s.clone();
    bad.materials[0].extensions.transmission.factor = 0.5;
    assert!(prepare::prepare(&bad).is_err());
    let mut bad = s.clone();
    bad.materials[0].extensions.volume.attenuation_color[0] = 0.;
    assert!(prepare::prepare(&bad).is_err());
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
    fn tick(&mut self, job: &mut RenderJob) -> Result<(), String> {
        self.tick_until(job, |_| false)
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
#[ignore = "actual closed-glass jobs; frozen analytic slab references and fresh output required"]
fn solid_closed_slab_jobs_two_abis_verified_samples_and_absorption() {
    let out = PathBuf::from(std::env::var_os("CELL_SOLID_JOBS_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    let colors = [[1.; 3], [0.8, 0.6, 0.4]];
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(slots, &path);
        for (case, color) in colors.into_iter().enumerate() {
            let scene = input(0., color);
            let before = format!("{scene:?}");
            let prepared = Arc::new(prepare::prepare(&scene).unwrap());
            assert_eq!(before, format!("{scene:?}"));
            for seed in 0..4 {
                let v = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
                let o = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                let i = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
                let mut job = RenderJob::new_with_abi(
                    d.clone(),
                    prepared.clone(),
                    camera(&prepared),
                    16,
                    16,
                    128,
                    abi,
                )
                .unwrap();
                job.settings = TraceSettings {
                    seed,
                    max_bounces: 32,
                    diffuse_bounces: 32,
                    glossy_bounces: 32,
                    roulette_start: 32,
                    sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                    ..Default::default()
                };
                job.tile_pixels = 4096;
                let mut pump = Pump::new();
                pump.until(&mut job, RenderJob::is_complete).unwrap();
                let image = job.image.as_ref().unwrap();
                image.validate_diagnostics().unwrap();
                assert_eq!(image.invalid_samples, 0);
                assert!(image.samples.iter().all(|n| *n == 128));
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.))
                );
                let label = format!("case{case}-seed{seed}");
                let mut bytes = bytemuck::cast_slice::<[f32; 4], u8>(&image.pixels).to_vec();
                bytes.extend(bytemuck::cast_slice::<u32, u8>(&image.samples));
                write(&path, &format!("{label}-raw.bin"), bytes);
                write(&path, &format!("{label}-pump.txt"), pump.log);
                job.cancel();
                drop(job);
                wait(&d).unwrap();
                let scopes = (
                    pollster::block_on(i.pop()),
                    pollster::block_on(o.pop()),
                    pollster::block_on(v.pop()),
                );
                write(&path, &format!("{label}-scopes.txt"), format!("{scopes:?}"));
                assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
            }
        }
    }
}

#[test]
#[ignore = "actual rough glass and nested-medium jobs, sealed Cycles comparison outputs"]
fn solid_rough_and_nested_jobs_two_abis() {
    let out = PathBuf::from(std::env::var_os("CELL_SOLID_JOBS_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(slots, &path);
        for rough in [0.0, 0.15, 0.3, 0.6] {
            for (case, color) in [[1.; 3], [0.8, 0.6, 0.4]].into_iter().enumerate() {
                let scene = input(rough, color);
                let prepared = Arc::new(prepare::prepare(&scene).unwrap());
                for seed in 0..4 {
                    let v = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
                    let o = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                    let i = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
                    let mut job = RenderJob::new_with_abi(
                        d.clone(),
                        prepared.clone(),
                        camera(&prepared),
                        16,
                        16,
                        128,
                        abi,
                    )
                    .unwrap();
                    job.settings = TraceSettings {
                        seed,
                        max_bounces: 32,
                        diffuse_bounces: 32,
                        glossy_bounces: 32,
                        roulette_start: 32,
                        sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                        ..Default::default()
                    };
                    let mut pump = Pump::new();
                    pump.until(&mut job, RenderJob::is_complete).unwrap();
                    let image = job.image.as_ref().unwrap();
                    image.validate_diagnostics().unwrap();
                    assert_eq!(image.invalid_samples, 0);
                    assert!(image.samples.iter().all(|n| *n == 128));
                    let label = format!("rough{rough}-case{case}-seed{seed}");
                    let mut bytes = bytemuck::cast_slice::<[f32; 4], u8>(&image.pixels).to_vec();
                    bytes.extend(bytemuck::cast_slice::<u32, u8>(&image.samples));
                    write(&path, &format!("{label}-raw.bin"), bytes);
                    write(&path, &format!("{label}-pump.txt"), pump.log);
                    job.cancel();
                    drop(job);
                    wait(&d).unwrap();
                    let scopes = (
                        pollster::block_on(i.pop()),
                        pollster::block_on(o.pop()),
                        pollster::block_on(v.pop()),
                    );
                    assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
                }
            }
        }
        for nested in [false, true] {
            for roulette in [4, 32] {
                let mut scene = input(0.3, [1.; 3]);
                if nested {
                    let mut inner = scene.instances[0].clone();
                    inner.world[0][0] = 0.5;
                    inner.world[1][1] = 0.5;
                    inner.world[2][2] = 0.5;
                    inner.material = 1;
                    scene.instances.push(inner);
                    let mut mat = scene.materials[0].clone();
                    mat.extensions.ior = 1.33;
                    scene.materials.push(mat);
                }
                let prepared = Arc::new(prepare::prepare(&scene).unwrap());
                let mut cam = camera(&prepared);
                cam.position = [3., 2., 4.];
                cam.projection = TraceProjection::Orthographic { half_height: 1.8 };
                let mut job =
                    RenderJob::new_with_abi(d.clone(), prepared.clone(), cam, 128, 128, 64, abi)
                        .unwrap();
                job.settings = TraceSettings {
                    seed: 0,
                    max_bounces: 32,
                    diffuse_bounces: 32,
                    glossy_bounces: 32,
                    roulette_start: roulette,
                    sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                    ..Default::default()
                };
                job.tile_pixels = 4096;
                let mut pump = Pump::new();
                pump.until(&mut job, RenderJob::is_complete).unwrap();
                let image = job.image.as_ref().unwrap();
                image.validate_diagnostics().unwrap();
                assert_eq!(image.invalid_samples, 0);
                assert!(image.samples.iter().all(|n| *n == 64));
                write(
                    &path,
                    &format!("oblique-nested{nested}-rr{roulette}-rgba.bin"),
                    bytemuck::cast_slice::<[f32; 4], u8>(&image.pixels),
                );
                write(
                    &path,
                    &format!("oblique-nested{nested}-rr{roulette}-pump.txt"),
                    pump.log,
                );
                job.cancel();
                drop(job);
                wait(&d).unwrap();
            }
        }
    }
}

#[test]
#[ignore = "actual rough glass and nested-medium jobs, sealed Cycles comparison outputs"]
fn solid_oblique_cycles_jobs_two_abis() {
    let out = PathBuf::from(std::env::var_os("CELL_SOLID_JOBS_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(slots, &path);
        for rough in [0.0, 0.3, 0.6] {
            for (case, color) in [[0.8, 0.6, 0.4]].into_iter().enumerate() {
                let mut scene = input(rough, color);
                scene.environment = TraceEnvironment {
                    width: 2,
                    height: 2,
                    pixels: vec![
                        [1., 0.125, 0.0625],
                        [0.0625, 0.5, 1.],
                        [0.0625; 3],
                        [0.25; 3],
                    ],
                    intensity: 1.,
                    rotation: 0.,
                };
                let prepared = Arc::new(prepare::prepare(&scene).unwrap());
                for seed in 0..4 {
                    let v = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
                    let o = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                    let i = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
                    let mut cam = camera(&prepared);
                    cam.position = [3., 2., 4.];
                    cam.projection = TraceProjection::Orthographic { half_height: 1.35 };
                    let mut job = RenderJob::new_with_abi(
                        d.clone(),
                        prepared.clone(),
                        cam,
                        128,
                        128,
                        128,
                        abi,
                    )
                    .unwrap();
                    job.settings = TraceSettings {
                        seed,
                        max_bounces: 32,
                        diffuse_bounces: 32,
                        glossy_bounces: 32,
                        roulette_start: 32,
                        sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                        ..Default::default()
                    };
                    let mut pump = Pump::new();
                    pump.until(&mut job, RenderJob::is_complete).unwrap();
                    let image = job.image.as_ref().unwrap();
                    image.validate_diagnostics().unwrap();
                    assert_eq!(image.invalid_samples, 0);
                    assert!(image.samples.iter().all(|n| *n == 128));
                    let label = format!("rough{rough}-case{case}-seed{seed}");
                    let mut bytes = bytemuck::cast_slice::<[f32; 4], u8>(&image.pixels).to_vec();
                    bytes.extend(bytemuck::cast_slice::<u32, u8>(&image.samples));
                    write(&path, &format!("{label}-raw.bin"), bytes);
                    write(&path, &format!("{label}-pump.txt"), pump.log);
                    job.cancel();
                    drop(job);
                    wait(&d).unwrap();
                    let scopes = (
                        pollster::block_on(i.pop()),
                        pollster::block_on(o.pop()),
                        pollster::block_on(v.pop()),
                    );
                    assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
                }
            }
        }
    }
}

// A thick open-mouth cup has a closed material boundary: bottom, outer wall,
// inner wall and rim. Its concavity exercises air/glass/air transitions that a
// convex cube cannot cover. Each exposed voxel quad is independently indexed;
// canonical preparation must weld positions and preserve shared-edge identity.
fn cup_scene(roughness: f32, color: [f64; 3]) -> TraceScene {
    use std::collections::BTreeSet;
    let mut cells = BTreeSet::new();
    for x in 0..3 {
        for y in 0..3 {
            for z in 0..3 {
                if x != 1 || y != 1 || z == 0 {
                    cells.insert([x, y, z]);
                }
            }
        }
    }
    let mut scene = input(roughness, color);
    scene.name = "closed thick cup".into();
    let geometry = &mut scene.meshes[0].geometry;
    geometry.positions.clear();
    geometry.indices.clear();
    for &[x, y, z] in &cells {
        let quads = [
            [
                [x + 1, y, z],
                [x + 1, y + 1, z],
                [x + 1, y + 1, z + 1],
                [x + 1, y, z + 1],
            ],
            [[x, y, z], [x, y, z + 1], [x, y + 1, z + 1], [x, y + 1, z]],
            [
                [x, y + 1, z],
                [x, y + 1, z + 1],
                [x + 1, y + 1, z + 1],
                [x + 1, y + 1, z],
            ],
            [[x, y, z], [x + 1, y, z], [x + 1, y, z + 1], [x, y, z + 1]],
            [
                [x, y, z + 1],
                [x + 1, y, z + 1],
                [x + 1, y + 1, z + 1],
                [x, y + 1, z + 1],
            ],
            [[x, y, z], [x, y + 1, z], [x + 1, y + 1, z], [x + 1, y, z]],
        ];
        for (face, [dx, dy, dz]) in [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ]
        .into_iter()
        .enumerate()
        {
            if cells.contains(&[x + dx, y + dy, z + dz]) {
                continue;
            }
            let first = geometry.positions.len() as u32;
            geometry
                .positions
                .extend(quads[face].map(|p| p.map(|v| v as f32 - 1.5)));
            geometry
                .indices
                .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
    scene
}

fn transformed_world(mirrored: bool) -> Matrix4 {
    // Rotation about Y composed with unequal local scales and translation.
    // Deliberately use a non-axis-aligned angle and non-power-of-two scales:
    // inverse/world round trips must not manufacture an extra medium crossing.
    let angle = 0.37_f64;
    let (s, c) = angle.sin_cos();
    let sx = if mirrored { -0.75 } else { 0.75 };
    [
        [c * sx, 0., -s * sx, 0.],
        [0., 1.25, 0., 0.],
        [s * 0.625, 0., c * 0.625, 0.],
        [0.125, -0.25, 0.375, 1.],
    ]
}

fn shell_regression_scenes() -> Vec<(&'static str, TraceScene)> {
    let cup = cup_scene(0.3, [0.8, 0.6, 0.4]);
    let mut rotated = input(0., [0.8, 0.6, 0.4]);
    rotated.instances[0].world = transformed_world(false);
    let mut mirrored = input(0.3, [0.8, 0.6, 0.4]);
    mirrored.instances[0].world = transformed_world(true);
    let mut invisible = cup_scene(0.6, [1.; 3]);
    invisible.instances[0].world = transformed_world(true);
    invisible.materials[0].extensions.ior = 1.;
    let mut nested = input(0., [1.; 3]);
    let mut inner = nested.instances[0].clone();
    for axis in 0..3 {
        inner.world[axis][axis] = 0.5;
    }
    nested.instances.push(inner);
    vec![
        ("cup-rough-color", cup),
        ("rotated-smooth-color", rotated),
        ("mirrored-rough-color", mirrored),
        ("mirrored-cup-ior-one", invisible),
        ("nested-same-ior", nested),
    ]
}

#[test]
fn solid_concave_transformed_and_nested_sources_prepare_without_author_mutation() {
    for (name, scene) in shell_regression_scenes() {
        let before = format!("{scene:?}");
        let prepared = prepare::prepare(&scene).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(prepared.input_profile().contains("solid-closed"));
        assert_eq!(before, format!("{scene:?}"), "{name}");
    }
}

#[test]
#[ignore = "actual closed-cup, transformed-boundary and same-IOR nested regression; fresh output required"]
fn solid_concave_transformed_and_nested_jobs_two_abis() {
    let out = PathBuf::from(std::env::var_os("CELL_SOLID_JOBS_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    let mut reference = std::collections::BTreeMap::new();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(slots, &path);
        for (name, scene) in shell_regression_scenes() {
            let before = format!("{scene:?}");
            let prepared = Arc::new(prepare::prepare(&scene).unwrap());
            assert_eq!(before, format!("{scene:?}"));
            let origin = prepared.origin();
            let camera = TraceCamera {
                position: [
                    4. - origin[0] as f32,
                    3. - origin[1] as f32,
                    5. - origin[2] as f32,
                ],
                target: origin.map(|v| -v as f32),
                near: 0.01,
                projection: TraceProjection::Orthographic { half_height: 2.25 },
                ..Default::default()
            };
            let v = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
            let o = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let i = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
            let mut job =
                RenderJob::new_with_abi(d.clone(), prepared, camera, 64, 64, 64, abi).unwrap();
            job.settings = TraceSettings {
                seed: 0,
                max_bounces: 32,
                diffuse_bounces: 32,
                glossy_bounces: 32,
                roulette_start: 32,
                sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                ..Default::default()
            };
            let mut pump = Pump::new();
            pump.until(&mut job, RenderJob::is_complete)
                .unwrap_or_else(|e| panic!("{abi:?}/{name}: {e}"));
            let image = job.image.as_ref().unwrap();
            image.validate_diagnostics().unwrap();
            assert_eq!(image.invalid_samples, 0, "{abi:?}/{name}");
            assert!(image.samples.iter().all(|n| *n == 64), "{abi:?}/{name}");
            assert!(
                image
                    .pixels
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && *v >= 0.),
                "{abi:?}/{name}"
            );
            // The eta=1 dielectric has neither Fresnel reflection nor absorption.
            // With a unit environment it must remain invisible through every
            // concave and transformed boundary, independently of roughness.
            if name == "mirrored-cup-ior-one" {
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p[..3].iter().all(|v| (*v - 1.).abs() <= 1e-5)),
                    "{abi:?}/{name}"
                );
            }
            if name.ends_with("color") {
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p[0] + 1e-6 >= p[1] && p[1] + 1e-6 >= p[2]),
                    "Beer color ordering: {abi:?}/{name}"
                );
            }
            let mut bytes = bytemuck::cast_slice::<[f32; 4], u8>(&image.pixels).to_vec();
            bytes.extend(bytemuck::cast_slice::<u32, u8>(&image.samples));
            write(&path, &format!("{name}-raw.bin"), &bytes);
            write(&path, &format!("{name}-pump.txt"), &pump.log);
            if abi == TraceAbi::Compact4 {
                reference.insert(name, bytes);
            } else {
                assert_eq!(reference.get(name).unwrap(), &bytes, "C4/E8: {name}");
            }
            job.cancel();
            drop(job);
            wait(&d).unwrap();
            let scopes = (
                pollster::block_on(i.pop()),
                pollster::block_on(o.pop()),
                pollster::block_on(v.pop()),
            );
            write(&path, &format!("{name}-scopes.txt"), format!("{scopes:?}"));
            assert!(
                scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
                "{abi:?}/{name}"
            );
        }
    }
}

#[test]
#[ignore = "actual Native 8-storage device profile with Compact4 Solid Job; fresh output and exclusive GPU required"]
fn solid_native_device_profile_compact4_pipeline_and_completion() {
    use std::io::Write;

    let root = PathBuf::from(std::env::var_os("CELL_SOLID_JOBS_OUTPUT").unwrap());
    assert!(root.starts_with("/Volumes/App/codex"));
    std::fs::create_dir_all(&root).unwrap();
    let out = root.join("native-profile-compact4");
    std::fs::create_dir(&out).expect("never overwrite Native-profile evidence");
    let start = Instant::now();
    let stamp = |stage: &str| {
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let line = format!(
            "native-profile stage={stage} unix_ms={unix_ms} elapsed_ms={}\n",
            start.elapsed().as_millis()
        );
        print!("{line}");
        std::io::stdout().flush().unwrap();
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(out.join("stages.txt"))
            .unwrap();
        log.write_all(line.as_bytes()).unwrap();
    };

    stamp("prepare-begin");
    let scene = input(0.3, [0.8, 0.6, 0.4]);
    let before = format!("{scene:?}");
    let prepared = Arc::new(prepare::prepare(&scene).unwrap());
    assert_eq!(before, format!("{scene:?}"));
    let specialization = pathtrace::tracer::TraceTransportSpecialization::for_prepared(&prepared);
    assert!(specialization.is_solid());
    // PreparedScene::has_solid is private. The public specialization reports
    // that exact prepared-derived fact without adding a diagnostic production API.
    let prepared_facts = format!(
        "prepared.has_solid_via_public_specialization={} specialization.is_solid={} \
         input_profile={} input_digest={:02x?}\n\
         expected_entry=trace_main expected_constants=THIN:0,COAT:0,SOLID:1\n\
         surface_difference=headless; no compatible window surface\n",
        specialization.is_solid(),
        specialization.is_solid(),
        prepared.input_profile(),
        prepared.render_input_digest()
    );
    print!("{prepared_facts}");
    std::io::stdout().flush().unwrap();
    write(&out, "prepared.txt", prepared_facts);
    stamp("prepare-complete-before-gpu");

    let domain = pollster::block_on(async {
        stamp("adapter-request-begin");
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .unwrap();
        stamp("adapter-request-complete");
        let profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 0,
                preferred_compute_storage_buffers: 8,
            },
        )
        .unwrap();
        assert_eq!(
            profile.limits.max_storage_buffers_per_shader_stage, 8,
            "this directed regression requires the Native preferred eight-storage profile"
        );
        let mut required_features = wgpu::Features::empty();
        if adapter
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE)
        {
            required_features |= wgpu::Features::POLYGON_MODE_LINE;
        }
        let adapter_facts = format!(
            "adapter={:?}\nrequested_features={required_features:?}\n\
             requested_limits={:?}\nreserved_compute_storage_buffers={}\n\
             surface_difference=no compatible surface; no fallback retry\n",
            adapter.get_info(),
            profile.limits,
            profile.reserved_compute_storage_buffers
        );
        print!("{adapter_facts}");
        std::io::stdout().flush().unwrap();
        write(&out, "adapter.txt", adapter_facts);
        stamp("device-request-begin");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Native-profile Solid regression"),
                required_features,
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        stamp("device-request-complete");
        let device_facts = format!(
            "actual_storage_slots={} actual_features={:?}\nactual_limits={:?}\n",
            device.limits().max_storage_buffers_per_shader_stage,
            device.features(),
            device.limits()
        );
        print!("{device_facts}");
        std::io::stdout().flush().unwrap();
        write(&out, "device.txt", device_facts);
        DeviceResources::new(instance, device, queue, Default::default())
    });

    let validation = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let oom = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Internal);
    let camera = camera(&prepared);
    stamp("pipeline-and-job-create-begin");
    // Native also selects Compact4 through RenderJob::new despite reserving
    // eight storage slots on its device. Keep that exact constructor path.
    let mut job = RenderJob::new(domain.clone(), prepared, camera, 16, 16, 4).unwrap();
    stamp("pipeline-and-job-create-complete");
    assert_eq!(job.tracer.actual_abi(), TraceAbi::Compact4);
    assert!(job.tracer.compiled_transport().is_solid());
    job.settings = TraceSettings {
        seed: 0,
        max_bounces: 32,
        diffuse_bounces: 32,
        glossy_bounces: 32,
        roulette_start: 32,
        sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
        ..Default::default()
    };
    let mut pump = Pump::new();
    stamp("sampling-begin");
    pump.until(&mut job, RenderJob::is_complete).unwrap();
    stamp("sampling-complete");
    let image = job.image.as_ref().unwrap();
    image.validate_diagnostics().unwrap();
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|count| *count == 4));
    assert!(
        image
            .pixels
            .iter()
            .flatten()
            .all(|value| value.is_finite() && *value >= 0.)
    );
    let mut bytes = bytemuck::cast_slice::<[f32; 4], u8>(&image.pixels).to_vec();
    bytes.extend(bytemuck::cast_slice::<u32, u8>(&image.samples));
    write(&out, "image-raw.bin", bytes);
    write(&out, "pump.txt", pump.log);
    job.cancel();
    drop(job);
    wait(&domain).unwrap();
    let scopes = (
        pollster::block_on(internal.pop()),
        pollster::block_on(oom.pop()),
        pollster::block_on(validation.pop()),
    );
    write(&out, "scopes.txt", format!("{scopes:?}"));
    assert!(scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none());
    stamp("scopes-and-drain-complete");
}
