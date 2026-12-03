//! Optional primary Mask base-material sampling against the supplied texture's
//! declared spatial filter. This is not a claim about lost source detail or a
//! correction for bilinear transparent-edge RGB. GPU tests use actual Jobs.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode},
    render_recipe::{RecipeMaskFilter, RecipeSampling},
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
        prepare,
        tracer::{TraceImage, TraceSettings},
    },
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SIZE: u32 = 16;
const SPP: u32 = 64;
const SEEDS: [u32; 8] = [3, 17, 41, 83, 127, 251, 509, 1021];

// q=1/2 uses a checker, not a horizontal stripe. Each bilinear cell has
// alpha=x+y-2xy; q=1/4 and 3/4 have xy and 1-xy distributions respectively.
fn alpha_corners(opaque: usize) -> [f32; 4] {
    match opaque {
        0 => [0.; 4],
        1 => [1., 0., 0., 0.],
        2 => [1., 0., 0., 1.],
        3 => [0., 1., 1., 1.],
        4 => [1.; 4],
        _ => panic!("invalid opaque texel count"),
    }
}

fn product_cdf(t: f64) -> f64 {
    if t <= 0. {
        0.
    } else if t >= 1. {
        1.
    } else {
        t * (1. - t.ln())
    }
}

fn analytic_coverage(opaque: usize, filter: FilterMode, cutoff: f32, factor: f32) -> f64 {
    if filter == FilterMode::Nearest || opaque == 0 || opaque == 4 || factor == 0. {
        return alpha_corners(opaque)
            .into_iter()
            .filter(|alpha| factor * alpha >= cutoff)
            .count() as f64
            / 4.;
    }
    let threshold = f64::from(cutoff) / f64::from(factor);
    if threshold <= 0. {
        return 1.;
    }
    if threshold >= 1. {
        return 0.;
    }
    match opaque {
        1 => 1. - product_cdf(threshold),
        3 => product_cdf(1. - threshold),
        2 => {
            let tail = 0.5 * (1. - product_cdf((2. * threshold - 1.).abs()));
            if threshold >= 0.5 { tail } else { 1. - tail }
        }
        _ => unreachable!(),
    }
}

#[test]
fn f32_cutoff_grid_matches_f64_base_filter_integrals() {
    const GRID: usize = 512;
    for opaque in 0..=4 {
        for cutoff in [0.0f32, 0.4, 0.5, 0.6, 1.] {
            for factor in [0.0f32, 0.25, 0.5, 1.] {
                for filter in [FilterMode::Nearest, FilterMode::Linear] {
                    let a = alpha_corners(opaque);
                    let mut accepted = 0f64;
                    for y in 0..GRID {
                        let v = (y as f32 + 0.5) / GRID as f32;
                        for x in 0..GRID {
                            let u = (x as f32 + 0.5) / GRID as f32;
                            let alpha = if filter == FilterMode::Nearest {
                                a[usize::from(u >= 0.5) + 2 * usize::from(v >= 0.5)]
                            } else {
                                let low = a[0] * (1. - u) + a[1] * u;
                                let high = a[2] * (1. - u) + a[3] * u;
                                low * (1. - v) + high * v
                            };
                            // The cutoff operation remains f32, including factor=0,
                            // cutoff=0 equality. Only the integration sum uses f64.
                            accepted += f64::from(u8::from(factor * alpha >= cutoff));
                        }
                    }
                    let measured = accepted / (GRID * GRID) as f64;
                    let expected = analytic_coverage(opaque, filter, cutoff, factor);
                    assert!(
                        (measured - expected).abs() < 0.0025,
                        "q={} filter={filter:?} cutoff={cutoff} factor={factor}: {measured} != {expected}",
                        opaque as f64 / 4.
                    );
                }
            }
        }
    }
    for (cutoff, expected) in [(0.4, 0.76094379), (0.5, 0.5), (0.6, 0.23905621)] {
        assert!((analytic_coverage(2, FilterMode::Linear, cutoff, 1.) - expected).abs() < 1e-7);
    }
}

fn fixture(
    opaque: usize,
    filter: FilterMode,
    cutoff: f32,
    factor: f32,
    hidden_white: bool,
) -> TraceScene {
    let rgba8 = alpha_corners(opaque)
        .into_iter()
        .flat_map(|alpha| {
            if alpha == 1. {
                [255, 0, 0, 255]
            } else if hidden_white {
                [255, 255, 255, 0]
            } else {
                [0, 0, 0, 0]
            }
        })
        .collect();
    let mut material = TraceMaterial {
        base_color: [1., 1., 1., factor],
        emissive: [1.; 3],
        alpha_cutoff: Some(cutoff),
        ..Default::default()
    };
    material.maps[0] = Some(TraceTextureBinding {
        texture: 0,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: filter,
            mag: filter,
            mip: Some(FilterMode::Linear),
        },
    });
    TraceScene {
        meshes: vec![TraceMesh {
            name: "full-frame 2x2 Mask checker with two periods per pixel".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: Some(vec![[0., 0., 1.]; 4]),
                tangents: None,
                texcoords: vec![vec![[0., 0.], [32., 0.], [32., 32.], [0., 32.]]],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![material],
        textures: vec![TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 2,
                height: 2,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8),
            }],
        }],
        environment: TraceEnvironment {
            width: 1,
            height: 1,
            pixels: vec![[0.; 3]],
            intensity: 0.,
            rotation: 0.,
        },
        default_camera: TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            up: [0., 1., 0.],
            projection: TraceProjection::Orthographic { half_height: 1. },
            ..Default::default()
        },
        ..Default::default()
    }
}

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("Mask regression requires an actual GPU");
        eprintln!("Mask filter adapter: {:?}", adapter.get_info());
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

fn job(domain: &Arc<DeviceResources>, input: &TraceScene) -> RenderJob {
    let scene = Arc::new(prepare::prepare(input).unwrap());
    let mut job = RenderJob::new(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        SIZE,
        SIZE,
        SPP,
    )
    .unwrap();
    job.tile_pixels = SIZE * SIZE;
    job.settings = TraceSettings {
        sampling: RecipeSampling::CounterHash,
        max_bounces: 1,
        diffuse_bounces: 32,
        glossy_bounces: 32,
        roulette_start: 32,
        background_mode: 4,
        ..Default::default()
    };
    job
}

fn render(
    job: &mut RenderJob,
    admission: &GpuWorkClient,
    profile: RecipeMaskFilter,
    seed: u32,
) -> Arc<TraceImage> {
    job.set_view(
        job.camera,
        TraceSettings {
            mask_filter: profile,
            seed,
            ..job.settings
        },
        (SIZE, SIZE),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "Mask filter Job timed out");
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
    assert_eq!((image.width, image.height), (SIZE, SIZE));
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == SPP));
    assert!(image.shadow_catcher.is_none());
    let albedo = image.albedo.as_ref().unwrap();
    let normals = image.normals.as_ref().unwrap();
    for ((pixel, albedo), normal) in image.pixels.iter().zip(albedo).zip(normals) {
        assert!(
            pixel
                .iter()
                .chain(albedo)
                .chain(normal)
                .all(|v| v.is_finite())
        );
        assert!((0. ..=1.).contains(&pixel[3]));
        for channel in 0..3 {
            assert_eq!(
                pixel[channel].to_bits(),
                pixel[3].to_bits(),
                "unit emission is not multiplied by coverage twice"
            );
        }
        assert_eq!(normal[0].to_bits(), 0f32.to_bits());
        assert_eq!(normal[1].to_bits(), 0f32.to_bits());
        assert_eq!(
            normal[2].to_bits(),
            pixel[3].to_bits(),
            "guide shares actual accepted primary hit"
        );
    }
    image
}

fn mean<const N: usize>(values: &[[f32; N]], channel: usize) -> f64 {
    values.iter().map(|p| f64::from(p[channel])).sum::<f64>() / values.len() as f64
}

fn assert_mean(label: &str, values: &[f64], expected: f64) {
    assert_eq!(values.len(), SEEDS.len());
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance =
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (values.len() - 1) as f64;
    let sem = (variance / values.len() as f64).sqrt();
    let tolerance = 0.005 + 6. * sem;
    eprintln!(
        "Mask {label}: mean={mean:.9} expected={expected:.9} SEM={sem:.9} tolerance={tolerance:.9} seeds={values:?}"
    );
    assert!(
        (mean - expected).abs() <= tolerance,
        "{label}: {mean} != {expected} (+/- {tolerance})"
    );
}

fn bits_equal<const N: usize>(a: &[[f32; N]], b: &[[f32; N]]) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        for channel in 0..N {
            assert_eq!(a[channel].to_bits(), b[channel].to_bits());
        }
    }
}

fn same_image(a: &TraceImage, b: &TraceImage) {
    assert_eq!(a.samples, b.samples);
    bits_equal(&a.pixels, &b.pixels);
    bits_equal(a.albedo.as_ref().unwrap(), b.albedo.as_ref().unwrap());
    bits_equal(a.normals.as_ref().unwrap(), b.normals.as_ref().unwrap());
}

#[test]
fn primary_mask_base_filter_matches_coverage_and_joint_guide_means() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    for filter in [FilterMode::Nearest, FilterMode::Linear] {
        for cutoff in [0.4, 0.5, 0.6] {
            let input = fixture(2, filter, cutoff, 1., false);
            let mut black = job(&domain, &input);
            let mut coverage = vec![];
            let mut black_guides: [Vec<f64>; 3] = std::array::from_fn(|_| vec![]);
            let mut black_images = vec![];
            for seed in SEEDS {
                let image = render(&mut black, &admission, RecipeMaskFilter::PrimaryBase, seed);
                coverage.push(mean(&image.pixels, 3));
                for (c, values) in black_guides.iter_mut().enumerate() {
                    values.push(mean(image.albedo.as_ref().unwrap(), c));
                }
                black_images.push(image);
            }
            assert_mean(
                &format!("coverage {filter:?} cutoff={cutoff}"),
                &coverage,
                analytic_coverage(2, filter, cutoff, 1.),
            );
            if cutoff == 0.5 {
                let expected_black = if filter == FilterMode::Nearest {
                    [0.5, 0., 0.]
                } else {
                    [0.3125, 0., 0.]
                };
                let expected_white = if filter == FilterMode::Nearest {
                    [0.5, 0., 0.]
                } else {
                    [0.5, 0.1875, 0.1875]
                };
                for c in 0..3 {
                    assert_mean(
                        &format!("black-edge guide {filter:?} channel={c}"),
                        &black_guides[c],
                        expected_black[c],
                    );
                }
                let mut white = job(&domain, &fixture(2, filter, cutoff, 1., true));
                let mut white_guides: [Vec<f64>; 3] = std::array::from_fn(|_| vec![]);
                for (seed, black_image) in SEEDS.into_iter().zip(&black_images) {
                    let image = render(&mut white, &admission, RecipeMaskFilter::PrimaryBase, seed);
                    bits_equal(&image.pixels, &black_image.pixels);
                    if filter == FilterMode::Nearest {
                        same_image(&image, black_image);
                    }
                    for (c, values) in white_guides.iter_mut().enumerate() {
                        values.push(mean(image.albedo.as_ref().unwrap(), c));
                    }
                }
                for c in 0..3 {
                    assert_mean(
                        &format!("white-edge guide {filter:?} channel={c}"),
                        &white_guides[c],
                        expected_white[c],
                    );
                }
            } else {
                let coarse = render(
                    &mut black,
                    &admission,
                    RecipeMaskFilter::MipThreshold,
                    SEEDS[0],
                );
                let expected = if cutoff < 0.5 { 1f32 } else { 0f32 };
                assert!(
                    coarse
                        .pixels
                        .iter()
                        .all(|p| p[3].to_bits() == expected.to_bits()),
                    "legacy coarse mip remains a hard threshold"
                );
            }
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn primary_mask_endpoints_and_declared_query_fallbacks_are_exact() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    for (opaque, cutoff, factor, expected) in [
        (0, 0.5, 1., 0f32),
        (4, 1., 1., 1.),
        (2, 0., 0., 1.),
        (2, 0.5, 0., 0.),
        (0, 0., 1., 1.),
    ] {
        let mut job = job(
            &domain,
            &fixture(opaque, FilterMode::Nearest, cutoff, factor, false),
        );
        for profile in RecipeMaskFilter::ALL {
            let image = render(&mut job, &admission, *profile, SEEDS[0]);
            assert!(
                image
                    .pixels
                    .iter()
                    .all(|p| p[3].to_bits() == expected.to_bits()),
                "opaque={opaque} cutoff={cutoff} factor={factor} profile={profile:?}: expected {expected}, min={}, max={}",
                image
                    .pixels
                    .iter()
                    .map(|p| p[3])
                    .fold(f32::INFINITY, f32::min),
                image
                    .pixels
                    .iter()
                    .map(|p| p[3])
                    .fold(f32::NEG_INFINITY, f32::max),
            );
        }
    }
    for scenario in ["lod0", "mip-none", "opaque", "blend"] {
        let mut input = fixture(2, FilterMode::Nearest, 0.5, 1., true);
        match scenario {
            "lod0" => {
                for uv in &mut input.meshes[0].geometry.texcoords[0] {
                    for v in uv {
                        *v /= 256.;
                    }
                }
                // A forced query must retain primary magnification selection.
                input.materials[0].maps[0].as_mut().unwrap().sampler.mag = FilterMode::Linear;
            }
            "mip-none" => {
                input.materials[0].maps[0].as_mut().unwrap().sampler.mip = None;
            }
            "opaque" => {
                input.materials[0].alpha_cutoff = None;
            }
            "blend" => {
                input.materials[0].alpha_cutoff = None;
                input.materials[0].alpha_blend = true;
            }
            _ => unreachable!(),
        }
        let mut job = job(&domain, &input);
        let old = render(
            &mut job,
            &admission,
            RecipeMaskFilter::MipThreshold,
            SEEDS[1],
        );
        let base = render(
            &mut job,
            &admission,
            RecipeMaskFilter::PrimaryBase,
            SEEDS[1],
        );
        same_image(&old, &base);
    }
    // Explicit authored mip content is kept intact; opt-in sampling deliberately
    // chooses its supplied base level, even when the authored coarse alpha is 1.
    let mut input = fixture(2, FilterMode::Nearest, 0.5, 1., false);
    input.textures[0]
        .authored_mips_mut()
        .unwrap()
        .push(DecodedTextureMip {
            width: 1,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![0, 255, 0, 255]),
        });
    let mut job = job(&domain, &input);
    let old = render(
        &mut job,
        &admission,
        RecipeMaskFilter::MipThreshold,
        SEEDS[0],
    );
    assert!(old.pixels.iter().all(|p| p[3] == 1.));
    let mut means = vec![];
    for seed in SEEDS {
        let image = render(&mut job, &admission, RecipeMaskFilter::PrimaryBase, seed);
        means.push(mean(&image.pixels, 3));
    }
    assert_mean("explicit author mip base selection", &means, 0.5);
    assert_eq!(
        input.textures[0].authored_mips().unwrap()[1].bytes(),
        [0, 255, 0, 255]
    );
    assert!(pollster::block_on(errors.pop()).is_none());
}
