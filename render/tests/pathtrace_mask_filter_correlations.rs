#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Actual-job correlation checks for the supplied base-material query model.
//! Same-device bit comparisons are not a general unbiasedness/quality claim.
use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode},
    render_recipe::{RecipeMaskFilter, RecipeNormalFilter, ShadowCatcher},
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

const SIZE: u32 = 16;
const SPP: u32 = 64;

fn domain() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("real mask correlation GPU adapter");
        println!("mask correlations adapter: {:?}", adapter.get_info());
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
fn settings() -> TraceSettings {
    TraceSettings {
        mask_filter: RecipeMaskFilter::PrimaryBase,
        seed: 83,
        max_bounces: 1,
        diffuse_bounces: 0,
        glossy_bounces: 0,
        background_mode: 4,
        ..Default::default()
    }
}
fn run(
    domain: &Arc<DeviceResources>,
    admission: &GpuWorkClient,
    scene: &Arc<PreparedScene>,
    settings: TraceSettings,
) -> Arc<TraceImage> {
    let mut job = RenderJob::new(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        SIZE,
        SIZE,
        SPP,
    )
    .unwrap();
    job.settings = settings;
    job.tile_pixels = 73;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !job.is_complete() {
        assert!(Instant::now() < deadline, "mask correlation job timed out");
        tick(&mut job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == SPP));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    assert_eq!(image.albedo.as_ref().unwrap().len(), (SIZE * SIZE) as usize);
    assert_eq!(
        image.normals.as_ref().unwrap().len(),
        (SIZE * SIZE) as usize
    );
    image
}
fn bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}");
    for (index, (a, b)) in a.iter().zip(b).enumerate() {
        for channel in 0..N {
            assert_eq!(
                a[channel].to_bits(),
                b[channel].to_bits(),
                "{label}: pixel={index}, channel={channel}"
            );
        }
    }
}
fn same_beauty(a: &TraceImage, b: &TraceImage, label: &str) {
    assert_eq!(a.samples, b.samples);
    bits(&a.pixels, &b.pixels, label);
    bits(
        a.albedo.as_ref().unwrap(),
        b.albedo.as_ref().unwrap(),
        "albedo guides",
    );
    bits(
        a.normals.as_ref().unwrap(),
        b.normals.as_ref().unwrap(),
        "normal guides",
    );
}
fn coverage(image: &TraceImage) -> f64 {
    image.pixels.iter().map(|p| p[3] as f64).sum::<f64>() / image.pixels.len() as f64
}
fn binding(texture: usize, mip: Option<FilterMode>) -> TraceTextureBinding {
    TraceTextureBinding {
        texture,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::ClampToEdge,
            wrap_v: WrapMode::ClampToEdge,
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip,
        },
    }
}
fn texture(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> TraceTexture {
    let mut rgba8 = Vec::new();
    for y in 0..height {
        for x in 0..width {
            rgba8.extend_from_slice(&pixel(x, y));
        }
    }
    TraceTexture::Authored {
        mips: vec![DecodedTextureMip {
            width,
            height,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8),
        }],
    }
}
fn quad(z: f32, vertex_alpha_u: bool) -> DecodedPrimitive {
    DecodedPrimitive {
        positions: vec![[-1., -1., z], [1., -1., z], [1., 1., z], [-1., 1., z]],
        indices: vec![0, 1, 2, 0, 2, 3],
        normals: Some(vec![[0., 0., 1.]; 4]),
        tangents: Some(vec![[1., 0., 0., 1.]; 4]),
        texcoords: vec![vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]],
        colors: vertex_alpha_u.then(|| vec![[1., 1., 1., 0.], [1.; 4], [1.; 4], [1., 1., 1., 0.]]),
        joints: None,
        weights: None,
    }
}
fn scene() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "Mask correlation plane".into(),
            geometry: quad(0., false),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [0.25, 0.5, 0.75, 1.],
            alpha_cutoff: Some(0.5),
            ..Default::default()
        }],
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            intensity: 0.,
            ..Default::default()
        },
        default_camera: TraceCamera {
            position: [0., 0., 3.],
            target: [0.; 3],
            projection: TraceProjection::Orthographic { half_height: 1. },
            ..Default::default()
        },
        ..Default::default()
    }
}
fn no_mips(scene: &TraceScene) -> Arc<PreparedScene> {
    let mut reference = scene.clone();
    for material in &mut reference.materials {
        for binding in material.maps.iter_mut().flatten() {
            binding.sampler.mip = None;
        }
    }
    Arc::new(prepare::prepare(&reference).unwrap())
}

#[test]
fn varying_vertex_alpha_keeps_its_same_uv_texture_correlation() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut input = scene();
    input.meshes[0].geometry = quad(0., true);
    input.textures.push(texture(128, 128, |x, _| {
        [255, 255, 255, if x < 64 { 255 } else { 0 }]
    }));
    input.materials[0].maps[0] = Some(binding(0, Some(FilterMode::Linear)));
    let prepared = Arc::new(prepare::prepare(&input).unwrap());
    let rejected = run(&domain, &admission, &prepared, settings());
    // alpha=u and textureAlpha=1[u<.5]: their product never reaches cutoff .5.
    assert_eq!(coverage(&rejected), 0.);
    assert!(
        rejected
            .albedo
            .as_ref()
            .unwrap()
            .iter()
            .flatten()
            .all(|v| *v == 0.)
    );
    assert!(
        rejected
            .normals
            .as_ref()
            .unwrap()
            .iter()
            .flatten()
            .all(|v| *v == 0.)
    );
    let point = run(
        &domain,
        &admission,
        &no_mips(&input),
        TraceSettings {
            mask_filter: RecipeMaskFilter::MipThreshold,
            ..settings()
        },
    );
    same_beauty(&rejected, &point, "correlated vertex/texture rejection");
    input.textures[0] = texture(128, 128, |_, _| [255; 4]);
    let accepted = run(
        &domain,
        &admission,
        &Arc::new(prepare::prepare(&input).unwrap()),
        settings(),
    );
    // With texture alpha=1, the right half (u>=.5) is visible.
    assert!((coverage(&accepted) - 0.5).abs() < 1e-4);
    for (index, pixel) in accepted.pixels.iter().enumerate() {
        let alpha = if index as u32 % SIZE >= SIZE / 2 {
            1.
        } else {
            0.
        };
        assert!((pixel[3] - alpha).abs() <= 1. / SPP as f32);
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn aligned_double_masks_share_camera_positions_instead_of_independent_coverage() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut input = scene();
    input.materials[0].alpha_cutoff = Some(0.4);
    input.textures.push(texture(128, 128, |x, y| {
        [255, 255, 255, if (x + y) % 2 == 0 { 255 } else { 0 }]
    }));
    input.materials[0].maps[0] = Some(binding(0, Some(FilterMode::Linear)));
    let single = run(
        &domain,
        &admission,
        &Arc::new(prepare::prepare(&input).unwrap()),
        settings(),
    );
    input.meshes.push(TraceMesh {
        name: "aligned second layer".into(),
        geometry: quad(-0.125, false),
    });
    input.instances.push(TraceInstance {
        mesh: 1,
        material: 0,
        world: IDENTITY,
    });
    let prepared = Arc::new(prepare::prepare(&input).unwrap());
    let digest = prepared.render_input_digest();
    let bytes = prepared.retained_cpu_bytes().unwrap();
    let doubled = run(&domain, &admission, &prepared, settings());
    same_beauty(
        &single,
        &doubled,
        "aligned layers retain exactly the same holes",
    );
    assert!(
        (coverage(&doubled) - 0.5).abs() < 0.03,
        "q=.5, not independent-layer .75"
    );
    let point = run(
        &domain,
        &admission,
        &no_mips(&input),
        TraceSettings {
            mask_filter: RecipeMaskFilter::MipThreshold,
            ..settings()
        },
    );
    same_beauty(
        &doubled,
        &point,
        "aligned layers versus explicit no-mip source",
    );
    let coarse = run(
        &domain,
        &admission,
        &prepared,
        TraceSettings {
            mask_filter: RecipeMaskFilter::MipThreshold,
            ..settings()
        },
    );
    assert_eq!(coverage(&coarse), 1., "coarse alpha .5 passes cutoff .4");
    assert_eq!(prepared.render_input_digest(), digest);
    assert_eq!(prepared.retained_cpu_bytes().unwrap(), bytes);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn vertical_receiver_uses_the_same_mask_holes_and_preserves_beauty_domains() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut input = scene();
    let g = &mut input.meshes[0].geometry;
    g.positions = vec![[-1., 0., -1.], [-1., 0., 1.], [1., 0., 1.], [1., 0., -1.]];
    g.normals = Some(vec![[0., 1., 0.]; 4]);
    g.tangents = Some(vec![[1., 0., 0., 1.]; 4]);
    g.texcoords = vec![vec![[0., 0.], [0., 1.], [1., 1.], [1., 0.]]];
    input.default_camera.position = [0., 3., 0.];
    input.default_camera.up = [0., 0., -1.];
    input.materials[0].alpha_cutoff = Some(0.4);
    input.textures.push(texture(128, 128, |x, y| {
        [255, 255, 255, if (x + y) % 2 == 0 { 255 } else { 0 }]
    }));
    input.materials[0].maps[0] = Some(binding(0, Some(FilterMode::Linear)));
    input.lights.push(TraceLight::Directional {
        direction: [0., -1., 0.],
        radiance: [2.; 3],
    });
    let prepared = Arc::new(prepare::prepare(&input).unwrap());
    let on = TraceSettings {
        shadow_catcher: Some(ShadowCatcher { ground_height: -1. }),
        ..settings()
    };
    let received = run(&domain, &admission, &prepared, on);
    let ordinary = run(&domain, &admission, &prepared, settings());
    same_beauty(
        &received,
        &ordinary,
        "receiver must not perturb beauty/guides",
    );
    let point = run(
        &domain,
        &admission,
        &no_mips(&input),
        TraceSettings {
            mask_filter: RecipeMaskFilter::MipThreshold,
            ..on
        },
    );
    same_beauty(
        &received,
        &point,
        "receiver primary versus no-mip reference",
    );
    let stats = received.shadow_catcher.as_ref().unwrap();
    bits(
        stats,
        point.shadow_catcher.as_ref().unwrap(),
        "receiver U/D/C",
    );
    let mut total_u = 0f64;
    let mut total_c = 0f64;
    for (receiver, beauty) in stats.iter().zip(&received.pixels) {
        validate_catcher_mean(*receiver, beauty[3]).unwrap();
        assert_eq!(
            receiver[1], 0.,
            "vertical camera hole is also a vertical shadow hole"
        );
        assert!((receiver[2] - (1. - beauty[3])).abs() < 1e-6);
        total_u += receiver[0] as f64;
        total_c += receiver[2] as f64;
    }
    assert!(
        total_c > 10. && total_u > 1.,
        "actual receiver samples are required"
    );
    let expected = 2. / std::f64::consts::PI * total_c;
    assert!(
        (total_u - expected).abs() < expected * 2e-6,
        "analytic U=W*C, U={total_u} expected={expected}"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn all_mask_material_maps_use_base_queries_and_normal_aa_exits_at_actual_lod_zero() {
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut input = scene();
    input.materials[0].double_sided = true;
    // A noncentral cutoff distinguishes the tiny binding's mag-linear base
    // query from a shortcut that discards the primary min/mag decision.
    input.materials[0].alpha_cutoff = Some(0.4);
    input.materials[0].metallic = 0.75;
    input.materials[0].roughness = 0.6;
    input.materials[0].emissive = [1.5; 3];
    input.textures = vec![
        texture(2, 2, |x, y| [255, 255, 255, if x == y { 255 } else { 0 }]),
        texture(128, 128, |x, y| {
            if (x + y) % 2 == 0 {
                [218, 128, 218, 255]
            } else {
                [37, 128, 218, 255]
            }
        }),
        texture(128, 128, |x, y| {
            if (x + y) % 2 == 0 {
                [0, 64, 192, 255]
            } else {
                [0, 224, 32, 255]
            }
        }),
        texture(128, 128, |x, y| {
            if (x + y) % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        }),
    ];
    input.materials[0].maps[2] = Some(binding(1, Some(FilterMode::Linear)));
    input.materials[0].maps[1] = Some(binding(2, Some(FilterMode::Linear)));
    input.materials[0].maps[3] = Some(binding(3, Some(FilterMode::Linear)));
    input.environment = TraceEnvironment {
        pixels: vec![[0.15; 3]],
        ..Default::default()
    };
    // A diffuse receiver behind the two-sided emitter exercises real emitter NEE
    // and secondary hits as well as directly visible primary emission.
    input.meshes.push(TraceMesh {
        name: "opaque emitter receiver".into(),
        geometry: quad(-0.5, false),
    });
    input.materials.push(TraceMaterial {
        base_color: [0.6, 0.6, 0.6, 1.],
        ..Default::default()
    });
    input.instances.push(TraceInstance {
        mesh: 1,
        material: 1,
        world: IDENTITY,
    });
    let active = TraceSettings {
        max_bounces: 4,
        diffuse_bounces: 4,
        glossy_bounces: 4,
        roulette_start: 2,
        ..settings()
    };
    for base_mip in [None, Some(FilterMode::Linear)] {
        let mut base = binding(0, base_mip);
        base.sampler.mag = FilterMode::Linear;
        input.materials[0].maps[0] = Some(base);
        let prepared = Arc::new(prepare::prepare(&input).unwrap());
        assert_eq!(
            prepared.normal_filter_binding_counts(),
            (1, 1),
            "the source must be eligible before the runtime LOD0 exit"
        );
        let primary = run(&domain, &admission, &prepared, active);
        let point = run(
            &domain,
            &admission,
            &no_mips(&input),
            TraceSettings {
                mask_filter: RecipeMaskFilter::MipThreshold,
                ..active
            },
        );
        same_beauty(
            &primary,
            &point,
            "base originally no-mip/LOD0 cannot leave other maps coarse",
        );
        let normal_aa = run(
            &domain,
            &admission,
            &prepared,
            TraceSettings {
                normal_filter: RecipeNormalFilter::UnitMeanVmfGgx,
                ..active
            },
        );
        same_beauty(&primary, &normal_aa, "actual LOD0 exits normal mean AA");
        assert!(
            primary
                .pixels
                .iter()
                .any(|p| p[..3].iter().any(|v| *v > 0.1)),
            "real emissive/HDR contribution is required"
        );
        let coarse = run(
            &domain,
            &admission,
            &prepared,
            TraceSettings {
                mask_filter: RecipeMaskFilter::MipThreshold,
                ..active
            },
        );
        assert!(
            primary
                .pixels
                .iter()
                .zip(&coarse.pixels)
                .any(|(a, b)| a.iter().zip(b).any(|(a, b)| a.to_bits() != b.to_bits())),
            "fixture must expose actual cross-map coarse/base differences"
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
