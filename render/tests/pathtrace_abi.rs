//! Actual-device Compact4/Extended8 comparison on one canonical PreparedScene.
//! These are same-device bit contracts, not cross-backend or radiometric proofs.
//! Run explicitly with --ignored --test-threads=1. The mutex also prevents these
//! tests from overlapping if the caller accidentally uses multiple test threads.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode},
    render_recipe::{RecipeSampling, ShadowCatcher},
};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{
        self, TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::{TraceImage, TraceSettings, validate_catcher_mean},
    },
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(crate) static GPU_SERIAL: Mutex<()> = Mutex::new(());
const SIZE: (u32, u32) = (32, 32);
pub(crate) const SEED: u32 = 137;

pub(crate) fn domain(slots: u32) -> Arc<DeviceResources> {
    assert!(
        slots == 4 || slots == 8,
        "never request more than eight storage slots"
    );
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
            .expect("ABI regression requires an actual compute GPU");
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        eprintln!("pathtrace ABI EXACT{slots}: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("exact pathtrace ABI slot limit"),
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
        DeviceResources::new(instance, device, queue, Default::default())
    })
}

fn texture(pixels: [[u8; 4]; 4]) -> TraceTexture {
    TraceTexture::Authored {
        mips: vec![DecodedTextureMip {
            width: 2,
            height: 2,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(
                pixels.into_iter().flatten().collect(),
            ),
        }],
    }
}

fn binding(role: usize) -> TraceTextureBinding {
    TraceTextureBinding {
        texture: role,
        uv_set: role as u8,
        transform: TextureTransform {
            offset: [0.125, -0.0625],
            scale: [1.25, 0.75],
            rotation: 0.17,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        },
    }
}

fn fixture() -> Arc<PreparedScene> {
    fixture_materials(None, true)
}
pub(crate) fn fixture_with_metallic(metallic: Option<f32>) -> Arc<PreparedScene> {
    fixture_materials(metallic, false)
}
fn fixture_materials(metallic: Option<f32>, extended: bool) -> Arc<PreparedScene> {
    let uv = vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
    let geometry = DecodedPrimitive {
        positions: vec![
            [-0.36, 0., 0.],
            [0.36, 0., 0.],
            [0.36, 1.3, 0.],
            [-0.36, 1.3, 0.],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        normals: Some(vec![[0., 0., 1.]; 4]),
        tangents: Some(vec![[1., 0., 0., 1.]; 4]),
        colors: Some(vec![
            [1., 0.8, 0.6, 1.],
            [0.9, 1., 0.7, 0.7],
            [1., 0.7, 1., 0.9],
            [0.8, 1., 1., 0.5],
        ]),
        texcoords: vec![
            uv.clone(),
            uv.iter().map(|p| [p[0] * 2., p[1] + 0.25]).collect(),
            uv.iter().map(|p| [p[0] + 0.5, p[1] * 1.5]).collect(),
            uv.iter().map(|p| [p[0] * 0.75, 1. - p[1]]).collect(),
        ],
        joints: None,
        weights: None,
    };
    let opaque = TraceMaterial {
        base_color: [0.8, 0.65, 0.5, 1.],
        metallic: 0.35,
        roughness: 0.45,
        normal_scale: 0.8,
        double_sided: true,
        emissive: [0.12, 0.03, 0.01],
        maps: std::array::from_fn(|role| Some(binding(role))),
        ..Default::default()
    };
    let mask = TraceMaterial {
        alpha_cutoff: Some(0.4),
        emissive: [0.; 3],
        ..opaque.clone()
    };
    let blend = TraceMaterial {
        alpha_blend: true,
        base_color: [0.7, 0.8, 0.9, 0.7],
        emissive: [0.; 3],
        ..opaque.clone()
    };
    let instances = [-0.9, 0., 0.9]
        .into_iter()
        .enumerate()
        .map(|(material, x)| {
            let mut world = IDENTITY;
            world[3][0] = x;
            world[3][2] = material as f64 * 0.08;
            TraceInstance {
                mesh: 0,
                material,
                world,
            }
        })
        .collect();
    let mut source = TraceScene {
        name: "ABI mapped Opaque Mask Blend with emitter HDR and receiver".into(),
        meshes: vec![TraceMesh {
            name: "three instances of mapped quad".into(),
            geometry,
        }],
        instances,
        materials: vec![opaque, mask, blend],
        textures: vec![
            texture([
                [255, 128, 64, 255],
                [32, 128, 255, 0],
                [64, 255, 32, 255],
                [255, 64, 192, 0],
            ]),
            texture([
                [255, 96, 192, 255],
                [255, 220, 32, 255],
                [255, 160, 96, 255],
                [255, 64, 224, 255],
            ]),
            texture([
                [128, 128, 255, 255],
                [160, 128, 251, 255],
                [128, 160, 251, 255],
                [96, 128, 251, 255],
            ]),
            texture([
                [255, 128, 64, 255],
                [64, 96, 192, 255],
                [0, 0, 0, 255],
                [192, 255, 128, 255],
            ]),
        ],
        lights: vec![
            TraceLight::Point {
                position: [2.4, 3., 3.],
                intensity: [9., 7., 5.],
                range: None,
            },
            TraceLight::Rectangle {
                corner: [-1.4, 2.5, 0.5],
                u: [2.8, 0., 0.],
                v: [0., 0., 1.4],
                radiance: [1.5, 2., 2.5],
            },
        ],
        environment: TraceEnvironment {
            width: 8,
            height: 4,
            pixels: (0..32)
                .map(|i| {
                    if i == 10 {
                        [2., 0.7, 0.3]
                    } else {
                        [0.05, 0.1, 0.2]
                    }
                })
                .collect(),
            intensity: 1.,
            rotation: 0.3,
        },
        default_camera: TraceCamera {
            position: [0., 1.7, 4.4],
            target: [0., 0.5, 0.],
            up: [0., 1., 0.],
            fov_y: 45.,
            ..Default::default()
        },
        ..Default::default()
    };
    if let Some(metallic) = metallic {
        for material in &mut source.materials {
            material.metallic = metallic;
            material.maps[1] = None;
        }
    }
    if extended {
        source.textures.extend([
            texture([
                [255, 0, 64, 0],
                [0, 255, 32, 64],
                [128, 32, 255, 128],
                [64, 128, 0, 255],
            ]),
            texture([
                [0, 64, 128, 255],
                [64, 128, 255, 0],
                [128, 255, 0, 64],
                [255, 0, 64, 128],
            ]),
        ]);
        for (i, material) in source.materials.iter_mut().enumerate() {
            material.extensions = cell_3d::asset::PbrExtensions {
                ior: [0., 1.5, 2.5][i],
                specular_weight: [0.25, 0.75, 1.][i],
                specular_color: [[0.2, 1., 4.], [2.5, 0.3, 0.7], [0.6, 1.2, 0.1]][i],
                ..Default::default()
            };
            let mut weight = binding(4);
            weight.uv_set = 1;
            weight.sampler.wrap_v = WrapMode::ClampToEdge;
            let mut color = binding(5);
            color.uv_set = 3;
            color.transform.offset = [-0.375, 0.25];
            color.transform.rotation = -0.31;
            material.specular_maps = [Some(weight), Some(color)];
        }
    }
    assert!(source.materials[0].alpha_cutoff.is_none() && !source.materials[0].alpha_blend);
    assert!(source.materials[1].alpha_cutoff.is_some());
    assert!(source.materials[2].alpha_blend);
    let scene = Arc::new(prepare::prepare(&source).unwrap());
    assert_eq!(
        (
            scene.triangle_count(),
            scene.instance_count(),
            scene.blas_count()
        ),
        (2, 3, 1)
    );
    scene
}

pub(crate) fn settings(scene: &PreparedScene, sampling: RecipeSampling) -> TraceSettings {
    TraceSettings {
        sampling,
        seed: SEED,
        max_bounces: 4,
        diffuse_bounces: 4,
        glossy_bounces: 4,
        roulette_start: 3,
        background_mode: 4,
        shadow_catcher: Some(ShadowCatcher {
            ground_height: (-0.3 - scene.origin()[1]) as f32,
        }),
        ..Default::default()
    }
}

fn new_job(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    abi: TraceAbi,
    sampling: RecipeSampling,
    spp: u32,
) -> RenderJob {
    let mut job = initialize_job(domain, abi, || {
        RenderJob::new_with_abi(
            domain.clone(),
            scene.clone(),
            scene.default_camera(),
            SIZE.0,
            SIZE.1,
            spp,
            abi,
        )
    });
    job.settings = settings(scene, sampling);
    job.tile_pixels = 257;
    job
}

pub(crate) fn initialize_job(
    domain: &Arc<DeviceResources>,
    abi: TraceAbi,
    create: impl FnOnce() -> Result<RenderJob, String>,
) -> RenderJob {
    let initialization = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let candidate = create();
    domain.device().poll(wgpu::PollType::Poll).unwrap();
    let error = pollster::block_on(initialization.pop());
    assert!(
        error.is_none(),
        "{abi:?} shader/pipeline initialization: {error:?}"
    );
    let job = candidate.unwrap_or_else(|error| panic!("{abi:?} initialization failed: {error}"));
    assert_eq!(job.actual_abi(), abi);
    job
}

fn tick(job: &mut RenderJob, admission: &GpuWorkClient) {
    job.domain.device().poll(wgpu::PollType::Poll).unwrap();
    job.retire_completed().unwrap();
    if !job.needs_encode() {
        admission.withdraw();
        return;
    }
    if !job.domain.has_submission_capacity() {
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
    let Some(batch) = job
        .encode_next(&mut encoder, &mut pins, &mut budget)
        .unwrap()
    else {
        // Core returns Some for upload-only work too. None is a genuine
        // early no-encode outcome; it needs no empty tracked submission.
        return;
    };
    job.domain.submit_tracked(encoder.finish(), pins).unwrap();
    let complete = batch.into_completion();
    job.domain.queue().on_submitted_work_done(move || {
        complete();
        drop(permit);
    });
}

fn finish(
    job: &mut RenderJob,
    admission: &GpuWorkClient,
    size: (u32, u32),
    resident_upload: Option<(u64, u64)>,
) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "ABI Job timed out: abi={:?}, storage_slots={}, upload={:?}, completed_spp={}/{}, pending={}, active={}, current_size={:?}, expected_size={size:?}, epoch={}, image={:?}",
            job.actual_abi(),
            job.domain
                .device()
                .limits()
                .max_storage_buffers_per_shader_stage,
            job.tracer.preparation_progress(),
            job.completed_spp(),
            job.target_spp,
            job.pending(),
            job.active(),
            (job.width, job.height),
            job.tracer.epoch(),
            job.image.as_ref().map(|image| (
                image.width,
                image.height,
                image.min_spp(),
                image.epoch
            )),
        );
        tick(job, admission);
        if let Some(expected) = resident_upload {
            assert_eq!(
                job.tracer.preparation_progress(),
                expected,
                "view/patch changes must reuse the uploaded canonical geometry"
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), size);
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == job.target_spp));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    assert!(image.pixels.iter().any(|p| p[3] > 0.));
    assert!(image.pixels.iter().any(|p| p[..3].iter().any(|v| *v > 0.)));
    for guide in [
        image.albedo.as_ref().unwrap(),
        image.normals.as_ref().unwrap(),
    ] {
        assert_eq!(guide.len(), (size.0 * size.1) as usize);
        assert!(guide.iter().flatten().all(|v| v.is_finite()));
    }
    let catcher = image
        .shadow_catcher
        .as_ref()
        .expect("receiver path must execute");
    assert!(catcher.iter().any(|v| v[2] > 0.) && catcher.iter().any(|v| v[0] > 0.));
    for (statistics, pixel) in catcher.iter().zip(&image.pixels) {
        validate_catcher_mean(*statistics, pixel[3]).unwrap();
    }
    image
}

fn bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}");
    for (pixel, (a, b)) in a.iter().zip(b).enumerate() {
        for channel in 0..N {
            assert_eq!(
                a[channel].to_bits(),
                b[channel].to_bits(),
                "{label}: pixel {pixel} channel {channel}"
            );
        }
    }
}

fn equal_images(a: &TraceImage, b: &TraceImage, label: &str) {
    assert_eq!(
        (a.width, a.height, a.debug_mode, a.background_mode),
        (b.width, b.height, b.debug_mode, b.background_mode)
    );
    assert_eq!(a.samples, b.samples, "{label}: sample counts");
    assert_eq!((a.invalid_samples, b.invalid_samples), (0, 0));
    bits(&a.pixels, &b.pixels, label);
    bits(
        a.albedo.as_ref().unwrap(),
        b.albedo.as_ref().unwrap(),
        "albedo",
    );
    bits(
        a.normals.as_ref().unwrap(),
        b.normals.as_ref().unwrap(),
        "normal",
    );
    bits(
        a.shadow_catcher.as_ref().unwrap(),
        b.shadow_catcher.as_ref().unwrap(),
        "receiver",
    );
}

#[test]
#[ignore = "Actual GPU; run explicitly with --ignored --test-threads=1"]
fn exact_eight_slot_device_matches_full_scene_across_both_sampling_profiles() {
    let _serial = GPU_SERIAL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let compact = pathtrace::shader_sources_for_abi(TraceAbi::Compact4);
    let extended = pathtrace::shader_sources_for_abi(TraceAbi::Extended8);
    assert_eq!(
        compact[0]
            .1
            .lines()
            .filter(|line| line.contains("var<storage"))
            .count(),
        4
    );
    assert_eq!(
        extended[0]
            .1
            .lines()
            .filter(|line| line.contains("var<storage"))
            .count(),
        8
    );
    assert_ne!(compact[0].1, extended[0].1);
    let domain = domain(8);
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let scene = fixture();
    let digest = scene.render_input_digest();
    for sampling in [RecipeSampling::CounterHash, RecipeSampling::Sobol4] {
        let mut compact = new_job(&domain, &scene, TraceAbi::Compact4, sampling, 16);
        let mut extended = new_job(&domain, &scene, TraceAbi::Extended8, sampling, 16);
        let a = finish(&mut compact, &admission, SIZE, None);
        let b = finish(&mut extended, &admission, SIZE, None);
        equal_images(&a, &b, "same Prepared Arc and fixed sampler inputs");
        assert!(
            a.pixels.iter().any(|p| p[3] > 0. && p[3] < 1.),
            "Mask/Blend/AA coverage must be nontrivial"
        );
        let compact_upload = compact.tracer.preparation_progress();
        let extended_upload = extended.tracer.preparation_progress();
        assert_eq!(compact_upload.0, compact_upload.1);
        assert_eq!(extended_upload.0, extended_upload.1);
        assert_eq!(
            compact_upload.1, extended_upload.1,
            "Extended8 partitions the same canonical bytes; energy is not uploaded twice"
        );
    }
    assert_eq!(scene.render_input_digest(), digest);
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "Actual GPU; run explicitly with --ignored --test-threads=1"]
fn abi_material_patches_camera_reuse_and_resize_preserve_exact_contracts() {
    let _serial = GPU_SERIAL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let domain = domain(8);
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let scene = fixture();
    let digest = scene.render_input_digest();
    let mut compact = new_job(
        &domain,
        &scene,
        TraceAbi::Compact4,
        RecipeSampling::CounterHash,
        8,
    );
    let mut extended = new_job(
        &domain,
        &scene,
        TraceAbi::Extended8,
        RecipeSampling::CounterHash,
        8,
    );
    let original_camera = compact.camera;
    let original = finish(&mut compact, &admission, SIZE, None);
    equal_images(
        &original,
        &finish(&mut extended, &admission, SIZE, None),
        "initial",
    );
    let progress = [
        compact.tracer.preparation_progress(),
        extended.tracer.preparation_progress(),
    ];
    for job in [&mut compact, &mut extended] {
        job.set_material_factors_tagged(&[(0, 0.95, 0.15), (1, 0.1, 0.8), (2, 0.6, 0.3)], 73)
            .unwrap();
    }
    let patched = finish(&mut compact, &admission, SIZE, Some(progress[0]));
    equal_images(
        &patched,
        &finish(&mut extended, &admission, SIZE, Some(progress[1])),
        "material patch",
    );
    assert!(
        original
            .pixels
            .iter()
            .zip(&patched.pixels)
            .any(|(a, b)| (0..3).any(|channel| a[channel].to_bits() != b[channel].to_bits())),
        "patch must change actual shading"
    );
    for job in [&mut compact, &mut extended] {
        assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 73);
        let mut camera = original_camera;
        camera.position[0] += 0.25;
        camera.target[0] += 0.1;
        job.set_view(camera, job.settings, SIZE);
    }
    let moved = finish(&mut compact, &admission, SIZE, Some(progress[0]));
    equal_images(
        &moved,
        &finish(&mut extended, &admission, SIZE, Some(progress[1])),
        "camera reuse",
    );
    let resized = (40, 24);
    for job in [&mut compact, &mut extended] {
        job.set_view(job.camera, job.settings, resized);
    }
    equal_images(
        &finish(&mut compact, &admission, resized, Some(progress[0])),
        &finish(&mut extended, &admission, resized, Some(progress[1])),
        "resize",
    );
    for job in [&mut compact, &mut extended] {
        job.set_view(original_camera, job.settings, SIZE);
    }
    let restored = finish(&mut compact, &admission, SIZE, Some(progress[0]));
    equal_images(
        &restored,
        &finish(&mut extended, &admission, SIZE, Some(progress[1])),
        "restore view",
    );
    equal_images(
        &patched,
        &restored,
        "same camera/seed after resize preserves material patch and sample domain",
    );
    assert_eq!(
        scene.render_input_digest(),
        digest,
        "patches must not mutate shared canonical input"
    );
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "Actual GPU; run explicitly with --ignored --test-threads=1"]
fn exact_four_slot_device_rejects_extended_and_default_job_still_renders_compact() {
    let _serial = GPU_SERIAL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let domain = domain(4);
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let scene = fixture();
    let rejected = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        SIZE.0,
        SIZE.1,
        2,
        TraceAbi::Extended8,
    );
    let error = match rejected {
        Ok(_) => panic!("Extended8 must be explicitly rejected on an EXACT4 device"),
        Err(error) => error,
    };
    assert!(error.contains('8'), "clear eight-slot rejection: {error}");
    let mut default = initialize_job(&domain, TraceAbi::Compact4, || {
        RenderJob::new(
            domain.clone(),
            scene.clone(),
            scene.default_camera(),
            SIZE.0,
            SIZE.1,
            2,
        )
    });
    default.settings = settings(&scene, RecipeSampling::CounterHash);
    default.tile_pixels = 257;
    let mut explicit = new_job(
        &domain,
        &scene,
        TraceAbi::Compact4,
        RecipeSampling::CounterHash,
        2,
    );
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    equal_images(
        &finish(&mut default, &admission, SIZE, None),
        &finish(&mut explicit, &admission, SIZE, None),
        "default is usable Compact4 on an EXACT4 device",
    );
    assert!(
        pollster::block_on(errors.pop()).is_none(),
        "unsupported ABI must return before creating an invalid GPU pipeline"
    );
}

#[test]
#[ignore = "Actual GPU baseline capture; run serially with CELL_RT6_BASELINE_OUTPUT"]
fn capture_ior_specular_profile_neutral_endpoints_and_semimetal() {
    use sha2::{Digest, Sha256};
    let _serial = GPU_SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let domain = domain(8);
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let directory = std::env::var_os("CELL_RT6_BASELINE_OUTPUT").map(std::path::PathBuf::from);
    if let Some(path) = &directory {
        std::fs::create_dir_all(path).unwrap();
    }
    let mut report = format!(
        "prepared_profile={}\nshader_sha256={:x}\nseed={SEED}\nsize={}x{}\nspp=128\n",
        prepare::PREPARED_INPUT_PROFILE,
        Sha256::digest(pathtrace::shader_sources()[0].1.as_bytes()),
        SIZE.0,
        SIZE.1
    );
    for (label, metallic) in [("dielectric", 0.), ("semimetal", 0.5), ("metal", 1.)] {
        let scene = fixture_with_metallic(Some(metallic));
        let start = Instant::now();
        let mut job = new_job(
            &domain,
            &scene,
            TraceAbi::Compact4,
            RecipeSampling::CounterHash,
            128,
        );
        let image = finish(&mut job, &admission, SIZE, None);
        let elapsed = start.elapsed();
        let mean = std::array::from_fn::<_, 3, _>(|c| {
            image.pixels.iter().map(|p| f64::from(p[c])).sum::<f64>() / image.pixels.len() as f64
        });
        report += &format!(
            "{label}: mean={mean:?}, elapsed_ms={}, input_sha={:?}\n",
            elapsed.as_secs_f64() * 1000.,
            scene.render_input_digest()
        );
        if let Some(path) = &directory {
            std::fs::write(
                path.join(format!("{label}.rgba32le")),
                bytemuck::cast_slice(&image.pixels),
            )
            .unwrap();
            std::fs::write(
                path.join(format!("{label}.samples32le")),
                bytemuck::cast_slice(&image.samples),
            )
            .unwrap();
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
    if let Some(path) = directory {
        std::fs::write(path.join("capture.txt"), &report).unwrap();
    }
    eprintln!("{report}");
}
