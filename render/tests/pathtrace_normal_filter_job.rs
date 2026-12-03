//! Real Job coverage for optional generated-normal-mean filtering. No Window,
//! external assets or fake verified inputs. Run serially on an actual GPU.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode},
    render_recipe::{RecipeNormalFilter, RecipeSampling},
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
        tracer::{TraceImage, TraceSettings},
    },
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const SIZE: u32 = 16;
const SEED: u32 = 47;

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("normal filter regression requires an actual GPU");
        eprintln!("normal filter adapter: {:?}", adapter.get_info());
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

fn checker(a: [u8; 4], b: [u8; 4]) -> DecodedTextureMip {
    let rgba8 = (0..16 * 16)
        .flat_map(|i| if (i % 16 + i / 16) % 2 == 0 { a } else { b })
        .collect();
    DecodedTextureMip {
        width: 16,
        height: 16,
        pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8),
    }
}

fn fixture() -> TraceScene {
    // Quantized +/-X slopes near (+/-0.8, 0, 0.6). Alternating G=128/127
    // cancels the RGB8 zero offset in the coarse mean, keeping its direction
    // exactly +Z instead of silently testing a shading/geometric-normal mismatch.
    let normal = checker([230, 128, 204, 255], [25, 127, 204, 255]);
    let mut material = TraceMaterial {
        base_color: [1.; 4],
        metallic: 1.,
        roughness: 0.,
        ..Default::default()
    };
    material.maps[2] = Some(TraceTextureBinding {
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
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        },
    });
    // A cap inside the +Z hemisphere, not a uniformly bright hemisphere: a
    // mirror sees 4 while a broad lobe also samples the surrounding 0.1 values.
    let pixels = (0..8)
        .flat_map(|y| {
            (0..16).map(move |x| {
                let theta = (y as f32 + 0.5) * std::f32::consts::PI / 8.;
                let phi = ((x as f32 + 0.5) / 16. - 0.5) * std::f32::consts::TAU;
                [if theta.sin() * phi.sin() > 0.75 {
                    4.
                } else {
                    0.1
                }; 3]
            })
        })
        .collect();
    TraceScene {
        meshes: vec![TraceMesh {
            name: "full-frame certified normal checker".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-4., -4., 0.], [4., -4., 0.], [4., 4., 0.], [-4., 4., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: Some(vec![[0., 0., 1.]; 4]),
                tangents: Some(vec![[1., 0., 0., 1.]; 4]),
                texcoords: vec![vec![[0., 0.], [128., 0.], [128., 128.], [0., 128.]]],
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
        textures: vec![TraceTexture::Authored { mips: vec![normal] }],
        environment: TraceEnvironment {
            width: 16,
            height: 8,
            pixels,
            intensity: 1.,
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

fn job(domain: &Arc<DeviceResources>, scene: Arc<PreparedScene>, spp: u32) -> RenderJob {
    let camera = scene.default_camera();
    let mut job = RenderJob::new(domain.clone(), scene, camera, SIZE, SIZE, spp).unwrap();
    job.tile_pixels = SIZE * SIZE;
    job.settings = TraceSettings {
        sampling: RecipeSampling::CounterHash,
        seed: SEED,
        max_bounces: 2,
        diffuse_bounces: 32,
        glossy_bounces: 32,
        roulette_start: 32,
        background_mode: 4,
        ..Default::default()
    };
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

fn render(
    job: &mut RenderJob,
    admission: &GpuWorkClient,
    normal_filter: RecipeNormalFilter,
    seed: u32,
    diagnostic: u32,
) -> Arc<TraceImage> {
    job.set_view(
        job.camera,
        TraceSettings {
            normal_filter,
            seed,
            debug_mode: diagnostic,
            ..job.settings
        },
        (SIZE, SIZE),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "normal-filter Job timed out");
        tick(job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (SIZE, SIZE));
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == job.target_spp));
    assert!(
        image
            .pixels
            .iter()
            .all(|pixel| pixel.iter().all(|v| v.is_finite() && *v >= 0.) && pixel[3] == 1.)
    );
    assert!(image.shadow_catcher.is_none());
    if diagnostic == 0 {
        for guide in [
            image.albedo.as_ref().unwrap(),
            image.normals.as_ref().unwrap(),
        ] {
            assert_eq!(guide.len(), (SIZE * SIZE) as usize);
            assert!(guide.iter().flatten().all(|v| v.is_finite()));
        }
    }
    image
}

fn bits_equal<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}");
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        for channel in 0..N {
            assert_eq!(
                a[channel].to_bits(),
                b[channel].to_bits(),
                "{label}: pixel {index}, channel {channel}"
            );
        }
    }
}

fn same_surface(a: &TraceImage, b: &TraceImage) {
    assert_eq!(a.samples, b.samples);
    for (a, b) in a.pixels.iter().zip(&b.pixels) {
        assert_eq!(a[3].to_bits(), b[3].to_bits());
    }
    for (a, b) in [(&a.albedo, &b.albedo), (&a.normals, &b.normals)] {
        match (a, b) {
            (Some(a), Some(b)) => bits_equal(a, b, "unmodified raw guide"),
            (None, None) => {}
            _ => panic!("guide availability changed"),
        }
    }
}

fn mean_rgb(image: &TraceImage) -> [f64; 3] {
    std::array::from_fn(|c| {
        image.pixels.iter().map(|p| f64::from(p[c])).sum::<f64>() / image.pixels.len() as f64
    })
}

#[test]
fn certified_coarse_normal_mean_broadens_actual_mirror_without_changing_guides() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let scene = Arc::new(prepare::prepare(&fixture()).unwrap());
    let mut job = job(&domain, scene, 128);
    let original = render(
        &mut job,
        &admission,
        RecipeNormalFilter::Renormalize,
        SEED,
        0,
    );
    let filtered = render(
        &mut job,
        &admission,
        RecipeNormalFilter::UnitMeanVmfGgx,
        SEED,
        0,
    );
    same_surface(&original, &filtered);
    let before = mean_rgb(&original);
    let after = mean_rgb(&filtered);
    eprintln!("normal-filter peaked cap: original={before:?}, enabled={after:?}");
    assert!(
        before.iter().all(|v| *v > 3.5),
        "the unfiltered mirror must actually see the bright cap"
    );
    assert!(
        after.iter().zip(before).all(|(a, b)| *a < b - 0.05),
        "coarse normal spread must visibly broaden this peaked-environment reflection"
    );
    assert!(
        original
            .pixels
            .iter()
            .zip(&filtered.pixels)
            .any(|(a, b)| a[0].to_bits() != b[0].to_bits())
    );
    let original = render(
        &mut job,
        &admission,
        RecipeNormalFilter::Renormalize,
        SEED,
        1,
    );
    let filtered = render(
        &mut job,
        &admission,
        RecipeNormalFilter::UnitMeanVmfGgx,
        SEED,
        1,
    );
    bits_equal(
        &original.pixels,
        &filtered.pixels,
        "normal diagnostic does not display effective roughness",
    );
    same_surface(&original, &filtered);
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn uncertified_or_inapplicable_normal_filter_paths_preserve_exact_job_output() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut cases = Vec::new();
    let mut constant = fixture();
    constant.textures[0].authored_mips_mut().unwrap()[0] =
        checker([128, 128, 255, 255], [128, 128, 255, 255]);
    cases.push(("constant unit vector / quantization dead zone", constant));
    for scale in [0., 0.5, 2.] {
        let mut source = fixture();
        source.materials[0].normal_scale = scale;
        cases.push((
            match scale {
                0. => "scale zero",
                0.5 => "scale half",
                _ => "scale two",
            },
            source,
        ));
    }
    let mut authored = fixture();
    authored.textures[0]
        .authored_mips_mut()
        .unwrap()
        .push(DecodedTextureMip {
            width: 8,
            height: 8,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm([128, 128, 204, 255].repeat(64)),
        });
    cases.push((
        "explicit nonunit authored mip has no provenance certificate",
        authored,
    ));
    let mut no_mip = fixture();
    no_mip.materials[0].maps[2].as_mut().unwrap().sampler.mip = None;
    cases.push(("mip disabled", no_mip));
    let mut nonunit = fixture();
    nonunit.textures[0].authored_mips_mut().unwrap()[0] =
        checker([128, 128, 192, 255], [128, 128, 192, 255]);
    cases.push(("nonunit base", nonunit));
    let mut absent = fixture();
    absent.materials[0].maps[2] = None;
    cases.push(("normal map absent", absent));
    let mut cancelling = fixture();
    cancelling.textures[0].authored_mips_mut().unwrap()[0] =
        checker([255, 128, 128, 255], [0, 127, 128, 255]);
    cases.push(("near-zero certified mean", cancelling));
    let mut magnifying = fixture();
    magnifying.meshes[0].geometry.texcoords[0] =
        vec![[0., 0.], [0.125, 0.], [0.125, 0.125], [0., 0.125]];
    cases.push(("primary magnification uses level zero", magnifying));
    for (label, source) in cases {
        let scene = Arc::new(prepare::prepare(&source).unwrap());
        let mut job = job(&domain, scene, 64);
        let original = render(
            &mut job,
            &admission,
            RecipeNormalFilter::Renormalize,
            SEED,
            0,
        );
        let filtered = render(
            &mut job,
            &admission,
            RecipeNormalFilter::UnitMeanVmfGgx,
            SEED,
            0,
        );
        same_surface(&original, &filtered);
        bits_equal(&original.pixels, &filtered.pixels, label);
        eprintln!("normal-filter exact fallback: {label}");
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
fn enabled_symmetric_normal_mean_retains_white_furnace_energy_at_aligned_normal_incidence() {
    let domain = domain();
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    const SEEDS: [u32; 8] = [81, 82, 83, 84, 85, 86, 87, 88];
    for metallic in [0., 1.] {
        for roughness in [0., 0.35, 1.] {
            let mut source = fixture();
            source.environment.pixels.fill([1.; 3]);
            source.materials[0].metallic = metallic;
            source.materials[0].roughness = roughness;
            let scene = Arc::new(prepare::prepare(&source).unwrap());
            let mut job = job(&domain, scene, 128);
            let mut means = Vec::with_capacity(SEEDS.len());
            for seed in SEEDS {
                let image = render(
                    &mut job,
                    &admission,
                    RecipeNormalFilter::UnitMeanVmfGgx,
                    seed,
                    0,
                );
                assert!(
                    image
                        .normals
                        .as_ref()
                        .unwrap()
                        .iter()
                        .all(|n| n[0].abs() < 1e-6
                            && n[1].abs() < 1e-6
                            && (n[2] - 1.).abs() < 1e-6),
                    "symmetric filtered mean must align shading and geometric normals"
                );
                means.push(mean_rgb(&image));
            }
            for c in 0..3 {
                let mean = means.iter().map(|v| v[c]).sum::<f64>() / means.len() as f64;
                let variance = means.iter().map(|v| (v[c] - mean).powi(2)).sum::<f64>()
                    / (means.len() - 1) as f64;
                let sem = (variance / means.len() as f64).sqrt();
                let tolerance = 0.005 + 6. * sem;
                eprintln!(
                    "normal-filter analytic furnace metallic={metallic} roughness={roughness} channel={c} n=8 mean={mean:.9} SEM={sem:.9} tolerance={tolerance:.9} per_seed={means:?}"
                );
                assert!(
                    (mean - 1.).abs() <= tolerance,
                    "normal-filter furnace: {metallic}/{roughness}, channel {c}, mean {mean}, SEM {sem}"
                );
            }
        }
    }
    // This is a bounded unit-environment check for aligned normals. It does not
    // establish general normal-map energy conservation or exact GGX convolution.
    assert!(pollster::block_on(errors.pop()).is_none());
}
