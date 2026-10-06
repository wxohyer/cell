//! Independent radiometric targets through the actual RenderJob pipeline.
//! No reference renderer, saved image, denoiser, shader copy or author asset IO.
//! These finite checks cover emission, display transfer, direct area lighting and
//! camera coverage. They do not establish a general shading-normal transport law.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{
    asset::DecodedPrimitive,
    render_recipe::{RecipeDisplayProfile, RecipeSampling, ShadowCatcher},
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

const PROFILES: [RecipeSampling; 2] = [RecipeSampling::CounterHash, RecipeSampling::Sobol4];
const SEEDS: [u32; 8] = [81, 82, 83, 84, 85, 86, 87, 88];

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("radiometry regression requires a real GPU adapter");
        eprintln!("pathtrace radiometry adapter: {:?}", adapter.get_info());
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

fn geometry(positions: Vec<[f32; 3]>, normal: [f32; 3]) -> DecodedPrimitive {
    let normals = Some(vec![normal; positions.len()]);
    DecodedPrimitive {
        positions,
        indices: vec![0, 1, 2, 0, 2, 3],
        normals,
        tangents: None,
        texcoords: vec![],
        colors: None,
        joints: None,
        weights: None,
    }
}

fn black_environment() -> TraceEnvironment {
    TraceEnvironment {
        width: 1,
        height: 1,
        pixels: vec![[0.; 3]],
        intensity: 1.,
        rotation: 0.,
    }
}

fn black_mirror(emission: [f32; 3]) -> TraceMaterial {
    TraceMaterial {
        base_color: [0., 0., 0., 1.],
        metallic: 1.,
        roughness: 0.,
        emissive: emission,
        ..Default::default()
    }
}

fn emission_plane(half_extent: f32, emission: [f32; 3]) -> TraceScene {
    let a = half_extent;
    TraceScene {
        meshes: vec![TraceMesh {
            name: "known emission plane".into(),
            geometry: geometry(
                vec![[-a, -a, 0.], [a, -a, 0.], [a, a, 0.], [-a, a, 0.]],
                [0., 0., 1.],
            ),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![black_mirror(emission)],
        default_camera: TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            up: [0., 1., 0.],
            projection: TraceProjection::Orthographic { half_height: 1. },
            ..Default::default()
        },
        environment: black_environment(),
        ..Default::default()
    }
}

fn job(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    size: u32,
    spp: u32,
    sampling: RecipeSampling,
) -> RenderJob {
    let mut job = RenderJob::new(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        size,
        size,
        spp,
    )
    .unwrap();
    job.tile_pixels = size * size;
    job.settings = TraceSettings {
        seed: SEEDS[0],
        sampling,
        max_bounces: 1,
        diffuse_bounces: 1,
        glossy_bounces: 1,
        roulette_start: 32,
        background_mode: 4,
        ..Default::default()
    };
    job
}

/// Formal host poll/retire/admit/encode/tracked-submit/completion sequence.
fn finish(job: &mut RenderJob, admission: &GpuWorkClient, size: u32, spp: u32) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "radiometry job timed out");
        job.domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if !job.needs_encode() {
            admission.withdraw();
        } else if job.domain.has_submission_capacity() {
            if let Some(permit) = admission.try_acquire() {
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
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (size, size));
    assert_eq!(image.pixels.len(), (size * size) as usize);
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|count| *count == spp));
    assert!(image.pixels.iter().flatten().all(|value| value.is_finite()));
    image
}

/// IEC sRGB transfer in f64, independently of render::display/math helpers.
/// The oracle starts at known radiance, rather than reusing a rendered pixel.
fn expected_srgb_byte(radiance: f32, ev: i32) -> u8 {
    let linear = (f64::from(radiance) * 2f64.powi(ev)).clamp(0., 1.);
    let encoded = if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1. / 2.4) - 0.055
    };
    (encoded * 255.).round() as u8
}

#[test]
fn known_primary_emission_is_exact_hdr_and_encodes_one_srgb_transfer() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    const SIZE: u32 = 8;
    const SPP: u32 = 16;
    // Nonzero binary-exact toe samples exercise EV -1/0/+1; 1/512 at
    // EV +1 also puts red above the sRGB knee while green/blue stay below it.
    for level in [
        0.,
        1. / 1024.,
        1. / 512.,
        1. / 32.,
        1. / 8.,
        0.5,
        1.,
        2.,
        16.,
    ] {
        // All inputs and sums are exactly representable in f32. At a primary
        // normal-incidence black mirror, max-depth=1 leaves emission alone.
        let emission = [level, level * 0.5, level * 0.25];
        let scene = Arc::new(prepare::prepare(&emission_plane(2., emission)).unwrap());
        for sampling in PROFILES {
            let mut job = job(&domain, &scene, SIZE, SPP, sampling);
            let image = finish(&mut job, &admission, SIZE, SPP);
            for (index, pixel) in image.pixels.iter().enumerate() {
                for (channel, expected) in emission.into_iter().chain([1.]).enumerate() {
                    assert_eq!(
                        pixel[channel].to_bits(),
                        expected.to_bits(),
                        "known emission level={level} sampling={sampling:?} pixel={index} channel={channel}"
                    );
                }
            }
            for ev in [-1, 0, 1] {
                let (rgba, ()) = image
                    .tone_mapped_rgba8_profile_admitted(
                        ev as f32,
                        RecipeDisplayProfile::LinearClamp,
                        |_| Ok(()),
                    )
                    .unwrap();
                let expected = [
                    expected_srgb_byte(emission[0], ev),
                    expected_srgb_byte(emission[1], ev),
                    expected_srgb_byte(emission[2], ev),
                    255,
                ];
                for pixel in rgba.chunks_exact(4) {
                    assert_eq!(
                        pixel, expected,
                        "level={level} EV={ev} sampling={sampling:?}"
                    );
                }
            }
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

const RECEIVER_HALF_EXTENT: f32 = 1. / 16384.;

fn area_light_scene(mesh_light: bool) -> TraceScene {
    // The required geometry is below the receiver and faces downward. Primary
    // camera rays see its culled back face; it cannot block upward light rays.
    let mut input = TraceScene {
        meshes: vec![TraceMesh {
            name: "culled geometry below receiver".into(),
            geometry: geometry(
                vec![
                    [-1., -1., -1.],
                    [1., -1., -1.],
                    [1., -1., 1.],
                    [-1., -1., 1.],
                ],
                [0., -1., 0.],
            ),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![black_mirror([0.; 3])],
        default_camera: TraceCamera {
            position: [0., 0.5, 0.],
            target: [0.; 3],
            up: [0., 0., -1.],
            projection: TraceProjection::Orthographic {
                half_height: RECEIVER_HALF_EXTENT,
            },
            ..Default::default()
        },
        environment: black_environment(),
        ..Default::default()
    };
    if mesh_light {
        input.meshes.push(TraceMesh {
            name: "two triangles of the known rectangle".into(),
            geometry: geometry(
                vec![[-1., 1., -1.], [1., 1., -1.], [1., 1., 1.], [-1., 1., 1.]],
                [0., -1., 0.],
            ),
        });
        input.materials.push(black_mirror([1.; 3]));
        input.instances.push(TraceInstance {
            mesh: 1,
            material: 1,
            world: IDENTITY,
        });
    } else {
        input.lights.push(TraceLight::Rectangle {
            corner: [-1., 1., -1.],
            u: [2., 0., 0.],
            v: [0., 0., 2.],
            radiance: [1.; 3],
        });
    }
    input
}

/// Closed form of integral h² / (h²+x²+z²)² dx dz over [-a,a]×[-b,b].
/// Parallel receiver/emitter normals, receiver at the rectangle's center axis.
fn rectangle_irradiance(a: f64, b: f64, h: f64) -> f64 {
    let ah = (a * a + h * h).sqrt();
    let bh = (b * b + h * h).sqrt();
    2. * (a / ah * (b / ah).atan() + b / bh * (a / bh).atan())
}

fn assert_seed_mean(label: &str, values: &[f64], expected: f64, deterministic_budget: f64) {
    assert_eq!(values.len(), SEEDS.len());
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance =
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (values.len() - 1) as f64;
    let sem = (variance / values.len() as f64).sqrt();
    let tolerance = deterministic_budget + 6. * sem;
    eprintln!(
        "radiometry {label}: n={} mean={mean:.10} SEM={sem:.10} expected={expected:.10} deterministic_budget={deterministic_budget:.10} tolerance={tolerance:.10} per_seed={values:?}",
        values.len()
    );
    assert!(mean.is_finite() && sem.is_finite());
    // Keep a broken/high-variance estimator from granting itself a loose oracle.
    assert!(sem < 0.002, "{label}: seed SEM too large: {sem}");
    assert!(
        (mean - expected).abs() <= tolerance,
        "{label}: {mean} differs from {expected}; SEM={sem}, tolerance={tolerance}"
    );
}

#[test]
fn rectangle_and_emissive_triangles_match_independent_lambert_integral() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    const SIZE: u32 = 16;
    const SPP: u32 = 256;
    let irradiance = rectangle_irradiance(1., 1., 1.);
    let expected = irradiance / std::f64::consts::PI;
    assert!((irradiance - 1.740839502734206).abs() < 1e-12);
    assert!((expected - 0.554126423979572).abs() < 1e-12);
    // For h=1, |grad_q (1+|r-q|²)^-2| <= max_r 4r/(1+r²)^3.
    // The maximum is at r=1/sqrt(5). Multiply by area 4, /pi for
    // Lambert, and the full camera displacement sqrt(2)*half_extent.
    // This conservative Lipschitz bound avoids treating the tiny image as an
    // exact point or estimating its error from the renderer under test.
    let r = 1. / 5f64.sqrt();
    let gradient_bound = 4. * r / (1. + r * r).powi(3);
    let footprint_budget =
        4. / std::f64::consts::PI * gradient_bound * 2f64.sqrt() * f64::from(RECEIVER_HALF_EXTENT);
    // A separate small allowance for f32 construction/accumulation/readback and
    // luminance coefficients; no BSDF LUT approximation or noisy reference here.
    let deterministic_budget = footprint_budget + 5e-5;
    for mesh_light in [false, true] {
        let scene = Arc::new(prepare::prepare(&area_light_scene(mesh_light)).unwrap());
        let mut job = job(&domain, &scene, SIZE, SPP, RecipeSampling::CounterHash);
        job.settings.shadow_catcher = Some(ShadowCatcher {
            ground_height: -scene.origin()[1] as f32,
        });
        let mut means = Vec::with_capacity(SEEDS.len());
        for seed in SEEDS {
            let settings = TraceSettings {
                seed,
                ..job.settings
            };
            job.set_view(job.camera, settings, (SIZE, SIZE));
            let image = finish(&mut job, &admission, SIZE, SPP);
            assert!(image.pixels.iter().flatten().all(|value| *value == 0.));
            let receiver = image.shadow_catcher.as_ref().unwrap();
            assert_eq!(receiver.len(), (SIZE * SIZE) as usize);
            let mut sum = 0.;
            for value in receiver {
                validate_catcher_mean(*value, 0.).unwrap();
                assert_eq!(value[1], 0., "the receiver must be unoccluded");
                assert_eq!(value[2], 1., "all primary misses reach the receiver");
                sum += f64::from(value[0]);
            }
            means.push(sum / receiver.len() as f64);
        }
        assert_seed_mean(
            if mesh_light {
                "two emissive triangles"
            } else {
                "analytic rectangle"
            },
            &means,
            expected,
            deterministic_budget,
        );
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn centered_orthographic_square_has_known_pixel_coverage_and_centroid() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    const SIZE: u32 = 64;
    const SPP: u32 = 8;
    // View spans [-1,1] in both axes. Square [-.5,.5] therefore occupies
    // pixels 16..48: 32² covered pixels, index-space centroid (31.5,31.5).
    // The oracle uses source geometry/projection, not another render's alpha.
    let scene = Arc::new(prepare::prepare(&emission_plane(0.5, [1.; 3])).unwrap());
    for sampling in PROFILES {
        let mut job = job(&domain, &scene, SIZE, SPP, sampling);
        let image = finish(&mut job, &admission, SIZE, SPP);
        let mut area = 0.;
        let mut moment = [0.; 2];
        for (index, pixel) in image.pixels.iter().enumerate() {
            let x = index as u32 % SIZE;
            let y = index as u32 / SIZE;
            let expected = if (16..48).contains(&x) && (16..48).contains(&y) {
                1.
            } else {
                0.
            };
            assert_eq!(
                pixel[3], expected,
                "alpha sampling={sampling:?} pixel=({x},{y})"
            );
            for channel in 0..3 {
                assert_eq!(
                    pixel[channel], expected,
                    "unit emission/coverage disagreement"
                );
            }
            area += f64::from(pixel[3]);
            moment[0] += f64::from(x) * f64::from(pixel[3]);
            moment[1] += f64::from(y) * f64::from(pixel[3]);
        }
        assert_eq!(area, 1024.);
        assert_eq!(moment.map(|v| v / area), [31.5; 2]);
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}
