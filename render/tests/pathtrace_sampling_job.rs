//! Real-device sampler/job invariants. These compare exact bytes on the same
//! device/backend, not Monte Carlo accuracy or cross-backend floating-point bits.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{
    asset::DecodedPrimitive,
    render_recipe::{RecipeSampling, ShadowCatcher},
};
use render::{
    core::{
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{
        self,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::{TraceImage, TraceSettings, validate_catcher_mean},
    },
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SIZE: u32 = 32;
const SEED: u32 = 83;
const PROFILES: [RecipeSampling; 2] = [RecipeSampling::CounterHash, RecipeSampling::Sobol4];

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("sampling regression requires a real GPU adapter");
        eprintln!("pathtrace sampling adapter: {:?}", adapter.get_info());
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

fn geometry(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> DecodedPrimitive {
    DecodedPrimitive {
        positions,
        indices,
        normals: None,
        tangents: None,
        texcoords: vec![],
        colors: None,
        joints: None,
        weights: None,
    }
}

fn triangle_scene() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "sampling triangle".into(),
            geometry: geometry(
                vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                vec![0, 1, 2],
            ),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        default_camera: TraceCamera {
            position: [0., 2., 5.],
            target: [0.; 3],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A tiny scene still exercises different NEE branches, mixed BSDF lobes and RR.
/// The floor permits more than one real surface event; no external asset IO.
fn sampling_scene() -> Arc<PreparedScene> {
    let mut input = triangle_scene();
    input.materials[0].base_color = [0.6, 0.3, 0.15, 1.];
    input.materials[0].metallic = 0.35;
    input.materials[0].roughness = 0.3;
    input.materials[0].double_sided = true;
    input.meshes.push(TraceMesh {
        name: "sampling floor".into(),
        geometry: geometry(
            vec![
                [-2., -1.5, -2.],
                [-2., -1.5, 2.],
                [2., -1.5, 2.],
                [2., -1.5, -2.],
            ],
            vec![0, 1, 2, 0, 2, 3],
        ),
    });
    input.materials.push(TraceMaterial {
        base_color: [0.6, 0.6, 0.6, 1.],
        roughness: 0.7,
        double_sided: true,
        ..Default::default()
    });
    input.instances.push(TraceInstance {
        mesh: 1,
        material: 1,
        world: IDENTITY,
    });
    input.lights = vec![
        TraceLight::Point {
            position: [-1.5, 2., 2.5],
            intensity: [4., 3., 2.],
            range: None,
        },
        TraceLight::Rectangle {
            corner: [-1.2, 2.4, 0.4],
            u: [2.4, 0., 0.],
            v: [0., 0., 1.5],
            radiance: [1.5, 2., 2.5],
        },
    ];
    input.environment = TraceEnvironment {
        width: 2,
        height: 2,
        pixels: vec![[0.08, 0.04, 0.02], [0.02, 0.06, 0.1], [0.03; 3], [0.12; 3]],
        intensity: 1.,
        rotation: 0.,
    };
    Arc::new(prepare::prepare(&input).unwrap())
}

fn new_job(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    profile: RecipeSampling,
    spp: u32,
    tile_pixels: u32,
) -> RenderJob {
    let mut job = RenderJob::new(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        SIZE,
        SIZE,
        spp,
    )
    .unwrap();
    job.settings = TraceSettings {
        sampling: profile,
        seed: SEED,
        max_bounces: 4,
        diffuse_bounces: 4,
        glossy_bounces: 4,
        roulette_start: 1,
        background_mode: 4,
        ..Default::default()
    };
    job.tile_pixels = tile_pixels;
    job
}

/// Exactly the formal host sequence: poll, retire, admit, encode, tracked submit,
/// completion. There is no Window, Surface, private queue or manual sample count.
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
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(job) {
        assert!(Instant::now() < deadline, "sampling job timed out");
        tick(job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn finish(job: &mut RenderJob, admission: &GpuWorkClient, spp: u32) -> Arc<TraceImage> {
    until(job, admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (SIZE, SIZE));
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|count| *count == spp));
    assert!(image.pixels.iter().flatten().all(|value| value.is_finite()));
    assert_eq!(image.albedo.as_ref().unwrap().len(), (SIZE * SIZE) as usize);
    assert_eq!(
        image.normals.as_ref().unwrap().len(),
        (SIZE * SIZE) as usize
    );
    assert!(image.pixels.iter().any(|pixel| pixel[3] > 0.));
    image
}

fn assert_float_bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len(), "{label} length");
    for (pixel, (a, b)) in a.iter().zip(b).enumerate() {
        for channel in 0..N {
            assert_eq!(
                a[channel].to_bits(),
                b[channel].to_bits(),
                "{label}, pixel {pixel}, channel {channel}"
            );
        }
    }
}

/// Epoch and catcher presence may legitimately differ; beauty/coverage/guides may not.
fn assert_beauty_bits(a: &TraceImage, b: &TraceImage, label: &str) {
    assert_eq!(
        (a.width, a.height, a.debug_mode, a.background_mode),
        (b.width, b.height, b.debug_mode, b.background_mode)
    );
    assert_eq!(a.invalid_samples, 0, "{label}");
    assert_eq!(b.invalid_samples, 0, "{label}");
    assert_eq!(a.samples, b.samples, "{label} per-pixel SPP");
    assert_float_bits(&a.pixels, &b.pixels, label);
    assert_float_bits(
        a.albedo.as_ref().unwrap(),
        b.albedo.as_ref().unwrap(),
        "albedo guide",
    );
    assert_float_bits(
        a.normals.as_ref().unwrap(),
        b.normals.as_ref().unwrap(),
        "normal guide",
    );
}

#[test]
fn both_sampling_profiles_preserve_16_to_64_prefix_and_repeat_exactly() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let scene = sampling_scene();
    for profile in PROFILES {
        let mut progressive = new_job(&domain, &scene, profile, 16, 127);
        let prefix = finish(&mut progressive, &admission, 16);
        let epoch = progressive.tracer.epoch();
        assert!(prefix.pixels.iter().any(|p| p[..3].iter().any(|v| *v > 0.)));
        progressive.target_spp = 64; // Deliberately no reset/set_view.
        assert!(!progressive.is_complete());
        let increased = finish(&mut progressive, &admission, 64);
        assert_eq!(
            progressive.tracer.epoch(),
            epoch,
            "target SPP must not reset a prefix"
        );
        assert!(
            prefix.samples.iter().all(|n| *n == 16),
            "retained prefix owner changed"
        );
        let mut direct = new_job(&domain, &scene, profile, 64, 1024);
        let direct_image = finish(&mut direct, &admission, 64);
        assert_beauty_bits(&increased, &direct_image, "16->64 versus direct64");
        let mut repeated = new_job(&domain, &scene, profile, 64, 1024);
        let repeated_image = finish(&mut repeated, &admission, 64);
        assert_beauty_bits(&direct_image, &repeated_image, "same seed direct64 replay");
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn both_sampling_profiles_pause_mid_sweep_and_change_tile_quantum_without_changing_bytes() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let scene = sampling_scene();
    for profile in PROFILES {
        let mut paused = new_job(&domain, &scene, profile, 64, 127);
        until(&mut paused, &admission, |job| job.completed_spp() >= 3);
        paused.paused = true;
        until(&mut paused, &admission, |job| !job.pending());
        let epoch = paused.tracer.epoch();
        let first_serial = paused.snapshot();
        until(&mut paused, &admission, |job| {
            job.snapshot_serial >= first_serial && !job.pending()
        });
        let prefix = paused.image.as_ref().unwrap().clone();
        let min = *prefix.samples.iter().min().unwrap();
        let max = *prefix.samples.iter().max().unwrap();
        assert!(min >= 3 && max < 64 && max - min <= 1);
        assert!(
            max > min,
            "pause fixture must retain a partial sweep, not just a completed target"
        );
        let completed_spp = paused.completed_spp();
        for _ in 0..4 {
            tick(&mut paused, &admission);
        }
        let second_serial = paused.snapshot();
        until(&mut paused, &admission, |job| {
            job.snapshot_serial >= second_serial && !job.pending()
        });
        assert_beauty_bits(
            &prefix,
            paused.image.as_ref().unwrap(),
            "paused prefix readback",
        );
        assert_eq!(paused.completed_spp(), completed_spp);
        assert_eq!(paused.tracer.epoch(), epoch);
        paused.tile_pixels = 509; // Different tail sizes while preserving linear pixel order.
        paused.paused = false;
        let resumed = finish(&mut paused, &admission, 64);
        assert_eq!(paused.tracer.epoch(), epoch);
        let mut uninterrupted = new_job(&domain, &scene, profile, 64, 1024);
        let uninterrupted = finish(&mut uninterrupted, &admission, 64);
        assert_beauty_bits(
            &resumed,
            &uninterrupted,
            "paused/tile127->509 versus tile1024",
        );
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn both_sampling_profiles_isolate_receiver_from_beauty_and_guides_for_gray_and_transparent() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    // Same bounded blocker/receiver setup as the existing receiver GPU acceptance.
    let mut input = triangle_scene();
    input.environment.intensity = 0.;
    input.materials[0].base_color[3] = 0.5;
    input.materials[0].alpha_blend = true;
    input.lights = vec![TraceLight::Directional {
        direction: [0., -1., 1.],
        radiance: [2.; 3],
    }];
    let scene = Arc::new(prepare::prepare(&input).unwrap());
    for profile in PROFILES {
        for background_mode in [2, 4] {
            for projection in [
                TraceProjection::Perspective,
                TraceProjection::Orthographic { half_height: 2. },
            ] {
                let camera = TraceCamera {
                    position: [0., 2., 5.],
                    target: [0.; 3],
                    projection,
                    ..Default::default()
                };
                let mut job = new_job(&domain, &scene, profile, 16, 251);
                let off = TraceSettings {
                    seed: 47,
                    background_mode,
                    ..job.settings
                };
                job.set_view(camera, off, (SIZE, SIZE));
                let ordinary = finish(&mut job, &admission, 16);
                assert!(ordinary.shadow_catcher.is_none());
                let on = TraceSettings {
                    shadow_catcher: Some(ShadowCatcher {
                        ground_height: -1.5,
                    }),
                    ..off
                };
                job.set_view(camera, on, (SIZE, SIZE));
                let received = finish(&mut job, &admission, 16);
                assert_beauty_bits(
                    &ordinary,
                    &received,
                    "receiver on cannot perturb beauty/alpha/guide domains",
                );
                let stats = received.shadow_catcher.as_ref().unwrap();
                assert_eq!(stats.len(), (SIZE * SIZE) as usize);
                let mut blocked = 0f64;
                let mut open = 0f64;
                for (receiver, beauty) in stats.iter().zip(&received.pixels) {
                    validate_catcher_mean(*receiver, beauty[3]).unwrap();
                    blocked += receiver[1] as f64;
                    open += (receiver[0] - receiver[1]) as f64;
                }
                assert!(
                    blocked > 1. && open > 1.,
                    "receiver fixture must exercise actual blocked/open light: {profile:?}, background={background_mode}, {projection:?}, blocked={blocked}, open={open}"
                );
                job.set_view(camera, off, (SIZE, SIZE));
                let restored = finish(&mut job, &admission, 16);
                assert!(restored.shadow_catcher.is_none());
                assert_beauty_bits(
                    &ordinary,
                    &restored,
                    "receiver off repeat excludes epoch from sampler key",
                );
            }
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

// Analytic targets below are independent of an image rendered by either sampler.
// Their SEM is calculated across eight image means, never by treating pixels as
// independent replicates. The 0.005 allowance covers the existing approximate
// reciprocal multiple-scattering/LUT model and float integration, not a reference
// image's noise. Passing these finite checks is not a general proof of no bias.
const ANALYTIC_SIZE: u32 = 16;
const ANALYTIC_SEEDS: [u32; 8] = [81, 82, 83, 84, 85, 86, 87, 88];

fn analytic_plane_scene() -> TraceScene {
    let mut plane = geometry(
        vec![[-8., -8., 0.], [8., -8., 0.], [8., 8., 0.], [-8., 8., 0.]],
        vec![0, 1, 2, 0, 2, 3],
    );
    // Match geometric and shading normals exactly. The orthographic camera's
    // whole jittered footprint is inside this plane, avoiding silhouette bias.
    plane.normals = Some(vec![[0., 0., 1.]; 4]);
    TraceScene {
        meshes: vec![TraceMesh {
            name: "analytic full-image plane".into(),
            geometry: plane,
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [1.; 4],
            ..Default::default()
        }],
        default_camera: TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            up: [0., 1., 0.],
            projection: TraceProjection::Orthographic { half_height: 1. },
            ..Default::default()
        },
        environment: TraceEnvironment {
            width: 3,
            height: 2,
            pixels: vec![[1.; 3]; 6],
            intensity: 1.,
            rotation: 0.,
        },
        ..Default::default()
    }
}

fn analytic_job(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    profile: RecipeSampling,
    spp: u32,
    max_bounces: u32,
) -> RenderJob {
    let mut job = RenderJob::new(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        ANALYTIC_SIZE,
        ANALYTIC_SIZE,
        spp,
    )
    .unwrap();
    job.tile_pixels = ANALYTIC_SIZE * ANALYTIC_SIZE;
    job.settings = TraceSettings {
        sampling: profile,
        max_bounces,
        diffuse_bounces: 32,
        glossy_bounces: 32,
        roulette_start: 32, // Disabled throughout these one/two-bounce fixtures.
        background_mode: 4,
        ..Default::default()
    };
    job
}

fn analytic_image(
    job: &mut RenderJob,
    admission: &GpuWorkClient,
    seed: u32,
    spp: u32,
) -> Arc<TraceImage> {
    let settings = TraceSettings {
        seed,
        ..job.settings
    };
    job.set_view(job.camera, settings, (ANALYTIC_SIZE, ANALYTIC_SIZE));
    until(job, admission, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (ANALYTIC_SIZE, ANALYTIC_SIZE));
    assert_eq!(image.pixels.len(), (ANALYTIC_SIZE * ANALYTIC_SIZE) as usize);
    assert_eq!(image.invalid_samples, 0, "analytic fixture seed {seed}");
    assert!(image.samples.iter().all(|count| *count == spp));
    assert!(image.pixels.iter().all(|pixel| {
        pixel.iter().all(|value| value.is_finite() && *value >= 0.) && pixel[3] <= 1.
    }));
    assert!(image.shadow_catcher.is_none());
    image
}

fn image_means(image: &TraceImage) -> [f64; 4] {
    let mut sum = [0.; 4];
    for pixel in &image.pixels {
        for channel in 0..4 {
            sum[channel] += f64::from(pixel[channel]);
        }
    }
    sum.map(|value| value / image.pixels.len() as f64)
}

fn assert_analytic_mean(label: &str, values: &[f64], expected: f64) {
    assert_eq!(values.len(), ANALYTIC_SEEDS.len());
    assert!(values.iter().all(|value| value.is_finite()));
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance = values
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / (values.len() - 1) as f64;
    let sem = (variance / values.len() as f64).sqrt();
    let tolerance = 0.005 + 6. * sem;
    eprintln!(
        "sampling-analytic {label}: n={} mean={mean:.9} SEM={sem:.9} expected={expected:.9} tolerance={tolerance:.9} per_seed={values:?}",
        values.len()
    );
    assert!(
        (mean - expected).abs() <= tolerance,
        "{label}: mean={mean}, SEM={sem}, expected={expected}, tolerance={tolerance}"
    );
}

#[test]
fn both_sampling_profiles_white_furnace_mean_matches_unit_environment_across_roughness() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    const SPP: u32 = 64;
    // Values 0.031 and 0.032 bracket the production alpha=roughness^2<0.001
    // discrete-mirror boundary. Both sides keep the full reflection estimator.
    for metallic in [0., 1.] {
        for roughness in [0., 0.031, 0.032, 0.1, 0.3, 0.6, 1.] {
            let mut input = analytic_plane_scene();
            input.materials[0].metallic = metallic;
            input.materials[0].roughness = roughness;
            let forecast = prepare::estimate_preparation(&input).unwrap();
            assert!(forecast.texels >= prepare::BSDF_ENERGY_TEXELS + 6);
            let scene = Arc::new(prepare::prepare(&input).unwrap());
            for profile in PROFILES {
                let mut job = analytic_job(&domain, &scene, profile, SPP, 2);
                let mut means = Vec::with_capacity(ANALYTIC_SEEDS.len());
                for seed in ANALYTIC_SEEDS {
                    let image = analytic_image(&mut job, &admission, seed, SPP);
                    assert!(
                        image
                            .pixels
                            .iter()
                            .all(|pixel| pixel[3].to_bits() == 1f32.to_bits()),
                        "white furnace must cover every jittered camera sample"
                    );
                    assert!(
                        image
                            .albedo
                            .as_ref()
                            .unwrap()
                            .iter()
                            .all(|v| { v.iter().all(|channel| (*channel - 1.).abs() <= 1e-6) })
                    );
                    assert!(image.normals.as_ref().unwrap().iter().all(|v| {
                        v[0].abs() <= 1e-6 && v[1].abs() <= 1e-6 && (v[2] - 1.).abs() <= 1e-6
                    }));
                    means.push(image_means(&image));
                }
                for channel in 0..3 {
                    let values: Vec<_> = means.iter().map(|mean| mean[channel]).collect();
                    assert_analytic_mean(
                        &format!(
                            "white-furnace profile={profile:?} metallic={metallic} roughness={roughness} spp={SPP} channel={channel}"
                        ),
                        &values,
                        1.,
                    );
                }
            }
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn both_sampling_profiles_blend_layers_match_analytic_coverage_without_alpha_squared() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    const SPP: u32 = 128;
    for alpha in [0.25f32, 0.5, 0.75] {
        for layers in [1u32, 2] {
            let mut input = analytic_plane_scene();
            input.environment.pixels.fill([0.; 3]);
            input.environment.intensity = 0.;
            input.materials[0] = TraceMaterial {
                name: "white emissive stochastic coverage".into(),
                base_color: [0., 0., 0., alpha],
                metallic: 1.,
                roughness: 1.,
                emissive: [1.; 3],
                alpha_blend: true,
                ..Default::default()
            };
            if layers == 2 {
                let mut world = IDENTITY;
                world[3][2] = -0.5;
                input.instances.push(TraceInstance {
                    mesh: 0,
                    material: 0,
                    world,
                });
            }
            // Parallel +Z emitters do not illuminate each other's front faces;
            // black environment and one bounce isolate accepted primary emission.
            let expected = 1. - (1. - f64::from(alpha)).powi(layers as i32);
            let scene = Arc::new(prepare::prepare(&input).unwrap());
            for profile in PROFILES {
                let mut job = analytic_job(&domain, &scene, profile, SPP, 1);
                let mut coverage = Vec::with_capacity(ANALYTIC_SEEDS.len());
                let mut radiance = Vec::with_capacity(ANALYTIC_SEEDS.len());
                for seed in ANALYTIC_SEEDS {
                    let image = analytic_image(&mut job, &admission, seed, SPP);
                    for pixel in &image.pixels {
                        for channel in 0..3 {
                            assert_eq!(
                                pixel[channel].to_bits(),
                                pixel[3].to_bits(),
                                "accepted emission is one; never multiply stochastic alpha twice"
                            );
                        }
                    }
                    let means = image_means(&image);
                    coverage.push(means[3]);
                    radiance.push(means[0]);
                }
                let label =
                    format!("blend profile={profile:?} alpha={alpha} layers={layers} spp={SPP}");
                assert_analytic_mean(&format!("{label} coverage"), &coverage, expected);
                assert_analytic_mean(&format!("{label} raw-radiance"), &radiance, expected);
            }
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}
