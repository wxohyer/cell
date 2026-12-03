//! Actual-device refit lifecycle and same-device bit comparisons. The oracle is
//! the existing exclusive CPU refit of the SAME prepared base, not a new BVH.
//! This does not prove radiometric accuracy, cross-backend bits or Native UI.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode},
    render_recipe::{RecipeSampling, ShadowCatcher},
};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
        resource_budget::DeviceBudgetLimits,
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, InstanceRefitCandidate, PreparedScene},
        tracer::{TraceImage, TraceResolveTarget, TraceSettings, TraceTile},
    },
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

static GPU_SERIAL: Mutex<()> = Mutex::new(());
const SPP: u32 = 4;
const CHUNK: u64 = 128;
const LIGHTS: usize = 6; // Two analytic lights plus two faces each of Mask/Blend.

fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    domain_with_limits(abi, DeviceBudgetLimits::default())
}

fn domain_with_limits(abi: TraceAbi, limits: DeviceBudgetLimits) -> Arc<DeviceResources> {
    let slots = match abi {
        TraceAbi::Compact4 => 4,
        TraceAbi::Extended8 => 8,
    };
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
            .expect("refit regression requires an actual GPU");
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        eprintln!("refit EXACT{slots}: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
        DeviceResources::new(instance, device, queue, limits)
    })
}

fn binding(texture: usize) -> TraceTextureBinding {
    TraceTextureBinding {
        texture,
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
            mip: None,
        },
    }
}

fn fixture() -> TraceScene {
    let quad = DecodedPrimitive {
        positions: vec![
            [-0.35, 0., 0.],
            [0.35, 0., 0.],
            [0.35, 1.3, 0.],
            [-0.35, 1.3, 0.],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        normals: Some(vec![[0., 0., 1.]; 4]),
        tangents: Some(vec![[1., 0., 0., 1.]; 4]),
        texcoords: vec![vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]],
        colors: Some(vec![
            [1., 0.8, 0.6, 1.],
            [0.8, 1., 0.6, 0.8],
            [1., 0.7, 1., 0.9],
            [0.7, 1., 1., 0.7],
        ]),
        joints: None,
        weights: None,
    };
    let floor = DecodedPrimitive {
        positions: vec![
            [-2., -0.3, -2.],
            [-2., -0.3, 2.],
            [2., -0.3, 2.],
            [2., -0.3, -2.],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        normals: None,
        tangents: None,
        texcoords: vec![],
        colors: None,
        joints: None,
        weights: None,
    };
    let mut material = TraceMaterial {
        base_color: [0.8, 0.6, 0.4, 1.],
        metallic: 0.2,
        roughness: 0.4,
        double_sided: true,
        ..Default::default()
    };
    material.maps[0] = Some(binding(0));
    material.maps[2] = Some(binding(1));
    // Preserve nonneutral appended GPU30 material records and both new texture
    // purposes through candidate A/B/A, MR patches and fresh-Job comparisons.
    material.extensions = cell_3d::asset::PbrExtensions {
        ior: 2.5,
        specular_weight: 0.6,
        specular_color: [0.3, 1.2, 2.5],
        ..Default::default()
    };
    material.specular_maps = [Some(binding(0)), Some(binding(0))];
    let mut instances: Vec<_> = [-0.85, 0., 0.85]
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
    instances.push(TraceInstance {
        mesh: 1,
        material: 3,
        world: IDENTITY,
    });
    let mut shared = IDENTITY;
    shared[3][0] = -0.7;
    shared[3][2] = -0.6;
    instances.push(TraceInstance {
        mesh: 0,
        material: 0,
        world: shared,
    });
    TraceScene {
        name: "incremental refit shared BLAS mapped Mask Blend emitters HDR".into(),
        meshes: vec![
            TraceMesh {
                name: "shared mapped quad".into(),
                geometry: quad,
            },
            TraceMesh {
                name: "floor".into(),
                geometry: floor,
            },
        ],
        instances,
        materials: vec![
            material.clone(),
            TraceMaterial {
                alpha_cutoff: Some(0.4),
                emissive: [0.4, 0.2, 0.1],
                ..material.clone()
            },
            TraceMaterial {
                alpha_blend: true,
                base_color: [0.7, 0.8, 0.9, 0.7],
                emissive: [0.2, 0.4, 0.6],
                ..material
            },
            TraceMaterial {
                base_color: [0.55; 4],
                roughness: 0.7,
                double_sided: true,
                ..Default::default()
            },
        ],
        textures: vec![
            TraceTexture::Authored {
                mips: vec![DecodedTextureMip {
                    width: 2,
                    height: 2,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
                        255, 128, 64, 255, 64, 255, 128, 0, 128, 64, 255, 0, 255, 255, 255, 255,
                    ]),
                }],
            },
            TraceTexture::Authored {
                mips: vec![DecodedTextureMip {
                    width: 1,
                    height: 1,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![128, 128, 255, 255]),
                }],
            },
        ],
        lights: vec![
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
        ],
        environment: TraceEnvironment {
            width: 2,
            height: 2,
            pixels: vec![[0.08, 0.04, 0.02], [0.02, 0.06, 0.1], [0.03; 3], [0.12; 3]],
            intensity: 1.,
            rotation: 0.,
        },
        default_camera: TraceCamera {
            position: [0., 1., 4.5],
            target: [0., 0.45, 0.],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn worlds(source: &TraceScene, variant: u32) -> Vec<Matrix4> {
    let mut result: Vec<_> = source.instances.iter().map(|v| v.world).collect();
    if variant != 0 {
        let (c, s) = if variant == 1 {
            (4. / 5., 3. / 5.)
        } else {
            (12. / 13., -5. / 13.)
        };
        for (index, scale, translation) in [
            (0, [-0.9, 1.1, 0.7], [-0.95, 0.05, 0.25]),
            (1, [1.1, 0.8, 1.2], [0.1, 0.1, -0.15]),
            (2, [-0.8, 1.2, 0.6], [0.95, -0.05, 0.3]),
        ] {
            result[index] = [
                [c * scale[0], 0., -s * scale[0], 0.],
                [0., scale[1], 0., 0.],
                [s * scale[2], 0., c * scale[2], 0.],
                [
                    translation[0],
                    translation[1],
                    translation[2] + f64::from(variant - 1) * 0.15,
                    1.,
                ],
            ];
        }
    }
    result
}

fn candidate(base: &Arc<PreparedScene>, worlds: &[Matrix4]) -> Arc<InstanceRefitCandidate> {
    let estimate = base.estimate_instance_refit_candidate().unwrap();
    let value =
        PreparedScene::prepare_instance_refit(base, worlds, estimate.managed_peak_bytes, &|| false)
            .unwrap();
    assert!(Arc::ptr_eq(value.base_scene(), base));
    assert!(value.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    Arc::new(value)
}

fn exclusive(base: &Arc<PreparedScene>, worlds: &[Matrix4]) -> Arc<PreparedScene> {
    let mut value = (**base).clone();
    let estimate = value.estimate_instance_refit().unwrap();
    value
        .refit_instances_with_cancel(worlds, estimate.managed_peak_bytes, &|| false)
        .unwrap();
    Arc::new(value)
}

fn new_job(
    domain: &Arc<DeviceResources>,
    scene: &Arc<PreparedScene>,
    abi: TraceAbi,
    size: u32,
) -> RenderJob {
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        size,
        size,
        SPP,
        abi,
    )
    .unwrap();
    job.settings = TraceSettings {
        seed: 137,
        sampling: RecipeSampling::CounterHash,
        max_bounces: 4,
        diffuse_bounces: 4,
        glossy_bounces: 4,
        roulette_start: 3,
        background_mode: 4,
        shadow_catcher: Some(ShadowCatcher {
            ground_height: (-0.3 - scene.origin()[1]) as f32,
        }),
        ..Default::default()
    };
    job.tile_pixels = 257;
    job
}

fn poll(job: &mut RenderJob) {
    job.domain.device().poll(wgpu::PollType::Poll).unwrap();
    job.retire_completed().unwrap();
}

fn tick(job: &mut RenderJob) {
    poll(job);
    if !job.needs_encode() {
        return;
    }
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
        let complete = batch.into_completion();
        job.domain.queue().on_submitted_work_done(complete);
    }
}

fn until(job: &mut RenderJob, done: impl Fn(&RenderJob) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(job) {
        assert!(
            Instant::now() < deadline,
            "refit job watchdog, spp={}, needs_encode={}, pending={}, upload={:?}, refit={}, publication={}",
            job.completed_spp(),
            job.needs_encode(),
            job.pending(),
            job.tracer.preparation_progress(),
            job.tracer.instance_refit_pending(),
            job.tracer.publication_pending()
        );
        tick(job);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn finish(job: &mut RenderJob) -> Arc<TraceImage> {
    until(job, RenderJob::is_complete);
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|v| *v == SPP));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    assert!(image.albedo.is_some() && image.normals.is_some() && image.shadow_catcher.is_some());
    image
}

fn bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}");
    for (pixel, (a, b)) in a.iter().zip(b).enumerate() {
        assert_eq!(
            a.map(f32::to_bits),
            b.map(f32::to_bits),
            "{label} pixel {pixel}"
        );
    }
}
fn same_image(a: &TraceImage, b: &TraceImage) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert_eq!(a.samples, b.samples);
    assert_eq!(a.invalid_samples, b.invalid_samples);
    bits(&a.pixels, &b.pixels, "Raw");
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

/// Resolve only the completed front, then read the actual display pixels. This
/// is an offscreen display observation; queue completion is not a screen clock.
fn front_bytes(job: &mut RenderJob) -> Vec<u8> {
    let size = job.width;
    let domain = job.domain.clone();
    let texture = domain.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("refit old front probe"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let stride = (size * 4).div_ceil(256) * 256;
    let readback = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("refit front pixels"),
        size: u64::from(stride * size),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let view = texture.create_view(&Default::default());
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    job.tracer
        .encode_resolve(
            &mut encoder,
            &mut pins,
            &mut FrameResourceBudget::default(),
            TraceResolveTarget {
                view: &view,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                size: (size, size),
            },
            0.,
        )
        .unwrap();
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(size),
            },
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
    );
    domain.submit_tracked(encoder.finish(), pins).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    readback.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        send.send(v).unwrap();
    });
    wait_gpu(&domain);
    receive
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let result = mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..size as usize * 4].iter().copied())
        .collect();
    drop(mapped);
    readback.unmap();
    result
}

fn wait_gpu(domain: &Arc<DeviceResources>) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .unwrap();
}

fn copy_bytes(base: &Arc<PreparedScene>, candidate: &Arc<InstanceRefitCandidate>) -> u64 {
    (candidate.statistics().refitted_nodes * 48 + base.instance_count() * 160 + LIGHTS * 80) as u64
}

/// Raw encoder path intentionally isolates UploadGuard abandonment from the
/// stronger Job batch abandonment policy. No successful sample is thrown away.
fn patch_step(job: &mut RenderJob, submit: bool, cap: u64) -> u64 {
    let domain = job.domain.clone();
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::new(FrameResourceLimits {
        cpu_prepare_bytes: cap,
        upload_bytes: cap,
    });
    let sampled = job
        .tracer
        .encode_batch(
            &mut encoder,
            &mut pins,
            &mut budget,
            job.camera,
            job.settings,
            TraceTile { start: 0, count: 1 },
        )
        .unwrap();
    assert!(
        !sampled,
        "a patch or its first confirmed installation must not sample"
    );
    let stats = budget.stats();
    assert_eq!(
        stats.dynamic_upload_reserved_bytes,
        stats.cpu_prepared_bytes
    );
    assert!(stats.dynamic_upload_reserved_bytes <= cap.min(4 * 1024 * 1024));
    if job.tracer.instance_refit_pending() {
        assert!(!job.tracer.encode_publish(&mut encoder, &mut pins).unwrap());
        assert!(
            job.tracer
                .encode_readback(&mut encoder, &mut pins, &mut budget)
                .is_err()
        );
        assert!(budget.take_readback_signals().is_empty());
    }
    if submit {
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        wait_gpu(&domain);
    } else {
        drop(encoder);
        drop(pins);
    }
    stats.dynamic_upload_reserved_bytes
}

fn complete_patch(job: &mut RenderJob, old_tag: u64) -> u64 {
    let mut uploaded = 0;
    let deadline = Instant::now() + Duration::from_secs(30);
    while job.tracer.instance_refit_pending() {
        assert!(Instant::now() < deadline, "refit copy watchdog");
        uploaded += patch_step(job, true, CHUNK);
        assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, old_tag);
        assert_eq!(job.completed_spp(), 0);
    }
    uploaded
}

/// Pure request-state checks after GPU job construction: no encoder or render
/// is needed. Matching generations on two same-base jobs isolate exact owner
/// qualification from a rejection caused merely by differing generation values.
fn request_tickets(
    domain: &Arc<DeviceResources>,
    base: &Arc<PreparedScene>,
    abi: TraceAbi,
    a: &Arc<InstanceRefitCandidate>,
    restore: &Arc<InstanceRefitCandidate>,
    wrong: &Arc<InstanceRefitCandidate>,
) {
    let mut job = new_job(domain, base, abi, 32);
    let mut foreign = new_job(domain, base, abi, 32);
    let initial_epoch = job.tracer.epoch();
    let old = job.begin_instance_refit_request().unwrap();
    let current = job.begin_instance_refit_request().unwrap();
    foreign.begin_instance_refit_request().unwrap();
    foreign.begin_instance_refit_request().unwrap();
    assert!(
        job.apply_instance_refit_request(&old, a.clone(), 1)
            .is_err(),
        "newer request invalidates old ticket"
    );
    assert!(
        foreign
            .apply_instance_refit_request(&current, a.clone(), 1)
            .is_err(),
        "same base and generation cannot substitute a foreign job owner"
    );
    assert!(!foreign.tracer.instance_refit_pending());
    assert!(
        job.apply_instance_refit_request(&current, wrong.clone(), 1)
            .is_err()
    );
    assert_eq!(job.tracer.epoch(), initial_epoch);
    assert!(!job.tracer.instance_refit_pending());
    assert!(
        !job.apply_instance_refit_request(&current, restore.clone(), 1)
            .unwrap(),
        "wrong base refusal does not consume the valid ticket"
    );
    assert!(
        job.apply_instance_refit_request(&current, a.clone(), 1)
            .is_err(),
        "successful no-op consumes ticket"
    );

    let reset = job.begin_instance_refit_request().unwrap();
    job.reset(job.camera, job.settings);
    assert!(
        job.apply_instance_refit_request(&reset, a.clone(), 1)
            .is_err()
    );
    let cancelled = job.begin_instance_refit_request().unwrap();
    job.cancel();
    assert!(
        job.apply_instance_refit_request(&cancelled, a.clone(), 1)
            .is_err()
    );
    let synchronous = job.begin_instance_refit_request().unwrap();
    assert!(!job.set_instance_refit(restore.clone()).unwrap());
    assert!(
        job.apply_instance_refit_request(&synchronous, a.clone(), 1)
            .is_err(),
        "synchronous no-op invalidates an older preparation ticket"
    );
    let accepted = job.begin_instance_refit_request().unwrap();
    assert!(
        job.apply_instance_refit_request(&accepted, a.clone(), 23)
            .unwrap()
    );
    assert!(
        job.apply_instance_refit_request(&accepted, a.clone(), 23)
            .is_err(),
        "successful changed apply consumes ticket"
    );
    let pending_noop = job.begin_instance_refit_request().unwrap();
    assert!(
        !job.apply_instance_refit_request(&pending_noop, a.clone(), 99)
            .unwrap()
    );
    assert!(
        job.apply_instance_refit_request(&pending_noop, restore.clone(), 99)
            .is_err()
    );
}

/// Exactly one staging pin fits after the scene/pipeline/accumulation pins.
/// Initial upload's first span is encoded; pinning its second span fails. Keep
/// that encoder alive while queuing refit, then drop and retry whole spans.
fn initial_upload_later_span_refusal(abi: TraceAbi, source: &TraceScene) {
    let scene_pins = match abi {
        TraceAbi::Compact4 => 3,
        TraceAbi::Extended8 => 7,
    };
    let domain = domain_with_limits(
        abi,
        DeviceBudgetLimits {
            max_frame_pins: scene_pins + 3, // trace + accumulation + one staging
            ..Default::default()
        },
    );
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let base = Arc::new(prepare::prepare(source).unwrap());
    let a = candidate(&base, &worlds(source, 1));
    let mut job = new_job(&domain, &base, abi, 32);
    job.presentation_enabled = false; // Whole-sweep publish needs an additional pin.
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    let failure = job
        .tracer
        .encode_batch(
            &mut encoder,
            &mut pins,
            &mut budget,
            job.camera,
            job.settings,
            TraceTile { start: 0, count: 1 },
        )
        .unwrap_err();
    assert!(
        failure.contains("pin"),
        "fixture must reject a later span pin: {failure}"
    );
    let first_payload = job.tracer.scene_buffer_sizes(0).unwrap().0;
    assert!(
        budget.stats().dynamic_upload_reserved_bytes > first_payload,
        "first span encoded before second span admission fails"
    );
    let total = job.tracer.preparation_progress().1;
    assert_eq!(job.tracer.preparation_progress().0, 0);
    assert!(job.set_instance_refit(a.clone()).unwrap());
    poll(&mut job);
    assert_eq!(
        patch_step(&mut job, true, CHUNK),
        0,
        "retained initial encoder must block another upload and refit"
    );
    assert!(job.tracer.applied_instance_refit().is_none());
    drop(encoder);
    drop(pins);

    let mut submitted_bytes = 0;
    for index in 0..job.tracer.scene_buffer_count() {
        let payload = job.tracer.scene_buffer_sizes(index).unwrap().0;
        if payload != 0 {
            assert_eq!(
                patch_step(&mut job, true, payload),
                payload,
                "discarded upload retries a complete source span"
            );
            submitted_bytes += payload;
        }
    }
    assert_eq!(submitted_bytes, total);
    for payload in [
        a.statistics().refitted_nodes as u64 * 48,
        base.instance_count() as u64 * 160,
        LIGHTS as u64 * 80,
    ] {
        assert_eq!(patch_step(&mut job, true, payload), payload);
        submitted_bytes += payload;
    }
    assert_eq!(patch_step(&mut job, true, 0), 0); // Confirmation/install, no sample.
    assert!(!job.tracer.instance_refit_pending());
    assert_eq!(submitted_bytes, total + copy_bytes(&base, &a));
    let fresh = exclusive(&base, &worlds(source, 1));
    let mut reference = new_job(&domain, &fresh, abi, 32);
    reference.presentation_enabled = false;
    for index in 0..reference.tracer.scene_buffer_count() {
        let payload = reference.tracer.scene_buffer_sizes(index).unwrap().0;
        if payload != 0 {
            assert_eq!(patch_step(&mut reference, true, payload), payload);
        }
    }
    same_image(&finish(&mut job), &finish(&mut reference));
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn actual_refit_four_and_eight_match_exclusive_refit_and_restore_base() {
    let _serial = GPU_SERIAL.lock().unwrap();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let source = fixture();
        let base = Arc::new(prepare::prepare(&source).unwrap());
        let a = candidate(&base, &worlds(&source, 1));
        let restore = candidate(&base, &worlds(&source, 0));
        assert_eq!(restore.statistics().changed_instances, 0);
        let wrong_base = Arc::new((*base).clone());
        let wrong = candidate(&wrong_base, &worlds(&source, 1));
        let base_digest = base.render_input_digest();
        let a_digest = a.render_input_digest();
        assert_eq!(
            a_digest,
            exclusive(&base, &worlds(&source, 1)).render_input_digest()
        );
        assert_eq!(base.render_input_digest_with_refit(&a).unwrap(), a_digest);
        assert_eq!(restore.render_input_digest(), base_digest);
        assert_eq!(
            wrong_base.render_input_digest(),
            base_digest,
            "wrong owner has identical static bytes"
        );
        assert!(wrong_base.render_input_digest_with_refit(&a).is_err());
        assert!(base.render_input_digest_with_refit(&wrong).is_err());
        request_tickets(&domain, &base, abi, &a, &restore, &wrong);
        for size in [32, 64] {
            let mut job = new_job(&domain, &base, abi, size);
            assert!(
                job.tracer.applied_prepared_input_digest().is_err(),
                "unconfirmed base upload cannot qualify applied GPU input"
            );
            job.tracer.set_host_view_tag(17);
            let original = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                base_digest
            );
            job.tracer.qualify_static_recipe_base(&base).unwrap();
            assert!(
                job.tracer.qualify_static_recipe_base(&wrong_base).is_err(),
                "equal bytes do not qualify another Arc owner"
            );
            let previous_epoch = job.tracer.epoch();
            let serial = job.snapshot_serial;
            let old_front = front_bytes(&mut job);
            assert!(job.set_instance_refit_tagged(wrong.clone(), 999).is_err());
            assert!(!job.tracer.instance_refit_pending());
            assert!(job.tracer.applied_instance_refit().is_none());
            assert_eq!(job.tracer.epoch(), previous_epoch);
            assert_eq!(job.snapshot_serial, serial);
            assert!(Arc::ptr_eq(job.image.as_ref().unwrap(), &original));
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 17);
            assert_eq!(front_bytes(&mut job), old_front);
            assert!(job.set_instance_refit_tagged(a.clone(), 23).unwrap());
            assert!(job.tracer.applied_prepared_input_digest().is_err());
            assert!(job.tracer.qualify_static_recipe_base(&base).is_err());
            assert!(!job.set_instance_refit_tagged(a.clone(), 999).unwrap());
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 17);
            assert_eq!(front_bytes(&mut job), old_front);
            poll(&mut job);
            assert_eq!(patch_step(&mut job, true, CHUNK), CHUNK);
            assert!(job.tracer.instance_refit_pending());
            assert!(
                job.tracer.applied_prepared_input_digest().is_err(),
                "partly copied GPU input cannot qualify either endpoint"
            );
            assert!(job.tracer.qualify_static_recipe_base(&base).is_err());
            let actual = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                a_digest
            );
            assert!(
                job.tracer.qualify_static_recipe_base(&base).is_err(),
                "static recipe has no instance pose override"
            );
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 23);
            assert_eq!(
                job.tracer
                    .applied_instance_refit()
                    .unwrap()
                    .dynamic_digest(),
                a.dynamic_digest()
            );
            assert!(!job.set_instance_refit_tagged(a.clone(), 999).unwrap());
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 23);
            let fresh = exclusive(&base, &worlds(&source, 1));
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                fresh.render_input_digest()
            );
            let mut reference = new_job(&domain, &fresh, abi, size);
            same_image(&actual, &finish(&mut reference));
            assert!(
                actual
                    .pixels
                    .iter()
                    .zip(&original.pixels)
                    .any(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits))
            );
            assert!(
                job.set_instance_refit_tagged(restore.clone(), 31).unwrap(),
                "base changed0 is not a no-op over active A"
            );
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 23);
            same_image(&original, &finish(&mut job));
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                base_digest
            );
            job.tracer.qualify_static_recipe_base(&base).unwrap();
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 31);

            // Compact's three copies must not overwrite the intervening packed
            // materials; Extended's copies must leave its separate MR buffer.
            let before_mr = [(0, 0.75, 0.22), (1, 0.65, 0.31)];
            job.set_material_factors_tagged(&before_mr, 41).unwrap();
            let base_mr = finish(&mut job);
            // Canonical PreparedScene excludes temporary MR patches. Their
            // separately frozen recipe parameters still qualify final rendering.
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                base_digest
            );
            job.tracer.qualify_static_recipe_base(&base).unwrap();
            assert!(
                base_mr
                    .pixels
                    .iter()
                    .zip(&original.pixels)
                    .any(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits)),
                "MR fixture must change actual Raw output"
            );
            let mut base_reference = new_job(&domain, &base, abi, size);
            base_reference.set_material_factors(&before_mr).unwrap();
            same_image(&base_mr, &finish(&mut base_reference));
            assert!(job.set_instance_refit_tagged(a.clone(), 43).unwrap());
            let refit_mr = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                a_digest
            );
            assert!(job.tracer.qualify_static_recipe_base(&base).is_err());
            let mut refit_reference = new_job(&domain, &fresh, abi, size);
            refit_reference.set_material_factors(&before_mr).unwrap();
            same_image(&refit_mr, &finish(&mut refit_reference));
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 43);

            let after_mr = [(0, 0.35, 0.7), (1, 0.9, 0.2), (2, 0.6, 0.45)];
            job.set_material_factors_tagged(&after_mr, 45).unwrap();
            let updated_mr = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                a_digest
            );
            let mut updated_reference = new_job(&domain, &fresh, abi, size);
            updated_reference.set_material_factors(&after_mr).unwrap();
            same_image(&updated_mr, &finish(&mut updated_reference));
            assert!(job.set_instance_refit_tagged(restore.clone(), 47).unwrap());
            let restored_mr = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                base_digest
            );
            job.tracer.qualify_static_recipe_base(&base).unwrap();
            let mut restored_reference = new_job(&domain, &base, abi, size);
            restored_reference.set_material_factors(&after_mr).unwrap();
            same_image(&restored_mr, &finish(&mut restored_reference));
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 47);
        }

        // No analytic or emissive records: Extended still binds a full 80-byte
        // Light element, but neither initial upload nor refit copies that padding.
        // This deliberately does not use copy_bytes(), whose fixture has LIGHTS.
        let mut unlit_source = fixture();
        unlit_source.lights.clear();
        for material in &mut unlit_source.materials {
            material.emissive = [0.; 3];
        }
        let unlit_base = Arc::new(prepare::prepare(&unlit_source).unwrap());
        let unlit_a = candidate(&unlit_base, &worlds(&unlit_source, 1));
        let unlit_restore = candidate(&unlit_base, &worlds(&unlit_source, 0));
        assert_eq!(unlit_a.statistics().updated_emitters, 0);
        for size in [32, 64] {
            let mut job = new_job(&domain, &unlit_base, abi, size);
            if abi == TraceAbi::Extended8 {
                assert_eq!(job.tracer.scene_buffer_sizes(4), Some((0, 80)));
            }
            job.tracer.set_host_view_tag(51);
            let original = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                unlit_base.render_input_digest()
            );
            job.tracer.qualify_static_recipe_base(&unlit_base).unwrap();
            let initial_upload = job.tracer.preparation_progress();
            assert!(job.set_instance_refit_tagged(unlit_a.clone(), 53).unwrap());
            poll(&mut job);
            let uploaded = complete_patch(&mut job, 51);
            assert_eq!(
                uploaded,
                (unlit_a.statistics().refitted_nodes * 48 + unlit_base.instance_count() * 160)
                    as u64,
                "zero Light payload contributes no refit bytes"
            );
            assert_eq!(job.tracer.preparation_progress(), initial_upload);
            let actual = finish(&mut job);
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                unlit_a.render_input_digest()
            );
            assert!(job.tracer.qualify_static_recipe_base(&unlit_base).is_err());
            let fresh = exclusive(&unlit_base, &worlds(&unlit_source, 1));
            assert_eq!(unlit_a.render_input_digest(), fresh.render_input_digest());
            let mut reference = new_job(&domain, &fresh, abi, size);
            same_image(&actual, &finish(&mut reference));
            assert!(
                job.set_instance_refit_tagged(unlit_restore.clone(), 55)
                    .unwrap()
            );
            same_image(&original, &finish(&mut job));
            assert_eq!(
                job.tracer.applied_prepared_input_digest().unwrap(),
                unlit_base.render_input_digest()
            );
            job.tracer.qualify_static_recipe_base(&unlit_base).unwrap();
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 55);
            if abi == TraceAbi::Extended8 {
                assert_eq!(job.tracer.scene_buffer_sizes(4), Some((0, 80)));
            }
        }
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn actual_bounded_refit_drop_retry_and_partial_a_b_a_supersession() {
    let _serial = GPU_SERIAL.lock().unwrap();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let source = fixture();
        let base = Arc::new(prepare::prepare(&source).unwrap());
        let a = candidate(&base, &worlds(&source, 1));
        let b = candidate(&base, &worlds(&source, 2));
        let mut job = new_job(&domain, &base, abi, 32);
        job.tracer.set_host_view_tag(17);
        finish(&mut job);
        let old_front = front_bytes(&mut job);
        let initial_upload = job.tracer.preparation_progress();
        assert_eq!(initial_upload.0, initial_upload.1);
        assert!(job.set_instance_refit_tagged(a.clone(), 23).unwrap());
        poll(&mut job); // Deferred reset drains before raw copy testing.
        assert_eq!(patch_step(&mut job, false, CHUNK), CHUNK);
        assert!(job.tracer.applied_instance_refit().is_none());
        assert_eq!(front_bytes(&mut job), old_front);
        assert_eq!(
            patch_step(&mut job, true, CHUNK),
            CHUNK,
            "abandoned first span must retry"
        );
        assert!(job.set_instance_refit_tagged(b, 29).unwrap());
        poll(&mut job);
        assert_eq!(patch_step(&mut job, true, CHUNK), CHUNK);
        assert!(job.set_instance_refit_tagged(a.clone(), 37).unwrap());
        poll(&mut job);
        // Latest A begins at zero even though older A/B chunks already succeeded.
        let mut latest_bytes = patch_step(&mut job, true, CHUNK);
        assert_eq!(latest_bytes, CHUNK);
        assert_eq!(patch_step(&mut job, false, CHUNK), CHUNK);
        assert_eq!(front_bytes(&mut job), old_front);
        let snapshot_serial = job.snapshot_serial;
        for pause in [true, false] {
            if pause {
                job.paused = true;
            } else {
                job.cancel();
            }
            job.snapshot();
            for _ in 0..3 {
                poll(&mut job);
                assert!(!job.needs_encode());
                let mut encoder = domain.device().create_command_encoder(&Default::default());
                let mut pins = domain.new_frame().unwrap();
                let mut budget = FrameResourceBudget::default();
                assert!(
                    job.encode_next(&mut encoder, &mut pins, &mut budget)
                        .unwrap()
                        .is_none(),
                    "paused/cancelled snapshot must wait without gated-readback error"
                );
                assert_eq!(budget.stats().dynamic_upload_reserved_bytes, 0);
                assert!(budget.take_readback_signals().is_empty());
                assert!(job.tracer.instance_refit_pending());
                assert_eq!(job.snapshot_serial, snapshot_serial);
                assert!(job.image.is_none());
            }
            assert_eq!(front_bytes(&mut job), old_front);
            job.paused = false;
            job.cancelled = false;
        }
        latest_bytes += complete_patch(&mut job, 17);
        assert_eq!(
            latest_bytes,
            copy_bytes(&base, &a),
            "only TLAS/instances/lights may upload; no BLAS/geometry/texels"
        );
        assert_eq!(job.tracer.preparation_progress(), initial_upload);
        assert_eq!(
            front_bytes(&mut job),
            old_front,
            "copy completion cannot publish a partial/empty sweep"
        );
        tick(&mut job);
        wait_gpu(&domain);
        poll(&mut job);
        assert_eq!(job.completed_spp(), 0, "one tile is not a complete sweep");
        assert_eq!(
            job.snapshot_serial, snapshot_serial,
            "resumed partial sweep must not read back"
        );
        assert!(job.image.is_none());
        assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 17);
        assert_eq!(
            front_bytes(&mut job),
            old_front,
            "first new partial tile cannot replace old front"
        );
        let applied = job.tracer.applied_instance_refit().unwrap();
        assert_eq!(applied.dynamic_digest(), a.dynamic_digest());
        let fresh = exclusive(&base, &worlds(&source, 1));
        let mut reference = new_job(&domain, &fresh, abi, 32);
        let expected = finish(&mut reference);
        same_image(&finish(&mut job), &expected);
        assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 37);
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn actual_unsubmitted_raw_accumulation_uses_block_refit_until_encoder_drop() {
    let _serial = GPU_SERIAL.lock().unwrap();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let source = fixture();
        initial_upload_later_span_refusal(abi, &source);
        let base = Arc::new(prepare::prepare(&source).unwrap());
        let a = candidate(&base, &worlds(&source, 1));
        for kind in ["sample", "publication", "readback"] {
            let mut job = new_job(&domain, &base, abi, 32);
            job.tracer.set_host_view_tag(17);
            finish(&mut job);
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut budget = FrameResourceBudget::default();
            let mut ticket = None;
            match kind {
                "sample" => assert!(
                    job.tracer
                        .encode_batch(
                            &mut encoder,
                            &mut pins,
                            &mut budget,
                            job.camera,
                            job.settings,
                            TraceTile { start: 0, count: 1 }
                        )
                        .unwrap()
                ),
                "publication" => {
                    assert!(job.tracer.encode_publish(&mut encoder, &mut pins).unwrap())
                }
                "readback" => {
                    ticket = Some(
                        job.tracer
                            .encode_readback(&mut encoder, &mut pins, &mut budget)
                            .unwrap(),
                    )
                }
                _ => unreachable!(),
            }
            assert!(job.set_instance_refit_tagged(a.clone(), 23).unwrap());
            poll(&mut job);
            assert_eq!(
                patch_step(&mut job, true, CHUNK),
                0,
                "unsubmitted {kind} must fence scene copies"
            );
            assert!(job.tracer.applied_instance_refit().is_none());
            drop(encoder);
            drop(pins);
            if let Some(mut ticket) = ticket.take() {
                assert!(
                    ticket.retire_without_decode().unwrap().is_err(),
                    "discarded raw map must report abandonment"
                );
            }
            assert_eq!(complete_patch(&mut job, 17), copy_bytes(&base, &a));
            let mut reference = new_job(&domain, &exclusive(&base, &worlds(&source, 1)), abi, 32);
            same_image(&finish(&mut job), &finish(&mut reference));
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 23);
        }
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn actual_old_job_sample_and_readback_receipts_do_not_complete_new_refit_epoch() {
    let _serial = GPU_SERIAL.lock().unwrap();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let source = fixture();
        let base = Arc::new(prepare::prepare(&source).unwrap());
        let a = candidate(&base, &worlds(&source, 1));
        for readback in [false, true] {
            let mut job = new_job(&domain, &base, abi, 32);
            job.tracer.set_host_view_tag(17);
            finish(&mut job);
            if readback {
                job.snapshot();
            } else {
                job.target_spp = SPP + 1;
            }
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut budget = FrameResourceBudget::default();
            let batch = job
                .encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
                .unwrap();
            assert_eq!(batch.sampling_tile().is_none(), readback);
            assert!(job.set_instance_refit_tagged(a.clone(), 23).unwrap());
            job.target_spp = SPP;
            assert_eq!(job.completed_spp(), 0);
            assert!(job.pending());
            let mut blocked = domain.device().create_command_encoder(&Default::default());
            assert!(
                job.encode_next(
                    &mut blocked,
                    &mut domain.new_frame().unwrap(),
                    &mut FrameResourceBudget::default()
                )
                .unwrap()
                .is_none()
            );
            domain.submit_tracked(encoder.finish(), pins).unwrap();
            let complete = batch.into_completion();
            domain.queue().on_submitted_work_done(complete);
            wait_gpu(&domain);
            poll(&mut job);
            assert_eq!(
                job.completed_spp(),
                0,
                "old guard cannot advance a new reset"
            );
            assert!(!job.is_complete());
            assert!(
                job.image.is_none(),
                "old mapped image cannot be installed as refit epoch"
            );
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 17);
            assert_eq!(complete_patch(&mut job, 17), copy_bytes(&base, &a));
            let mut reference = new_job(&domain, &exclusive(&base, &worlds(&source, 1)), abi, 32);
            same_image(&finish(&mut job), &finish(&mut reference));
            assert_eq!(job.tracer.presented_view().unwrap().host_view_tag, 23);
        }
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a real four-storage-buffer GPU adapter"]
fn interactive_meshes_reuse_resident_ranges_across_refit_and_membership_change() {
    let _serial = GPU_SERIAL.lock().unwrap();
    let abi = TraceAbi::Compact4;
    let domain = domain(abi);
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut source = fixture();
    let prepared = Arc::new(prepare::prepare_interactive(&domain, &source, &|| false).unwrap());
    assert_eq!(prepared.reused_blas(), 0);
    let canonical = Arc::new(prepare::prepare(&source).unwrap());
    let mut initial = new_job(&domain, &prepared, abi, 24);
    let mut reference = new_job(&domain, &canonical, abi, 24);
    let validation = pollster::block_on(errors.pop());
    assert!(
        validation.is_none(),
        "{}",
        validation.map(|e| e.to_string()).unwrap_or_default()
    );
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    same_image(&finish(&mut initial), &finish(&mut reference));
    eprintln!("interactive refit");

    let moved = worlds(&source, 1);
    initial
        .set_instance_refit(candidate(&prepared, &moved))
        .unwrap();
    let oracle = exclusive(&canonical, &moved);
    same_image(
        &finish(&mut initial),
        &finish(&mut new_job(&domain, &oracle, abi, 24)),
    );

    eprintln!("interactive membership");
    source.meshes.swap(0, 1);
    for instance in &mut source.instances {
        instance.mesh = 1 - instance.mesh;
    }
    source.instances.pop();
    let rebuilt = Arc::new(prepare::prepare_interactive(&domain, &source, &|| false).unwrap());
    assert_eq!(rebuilt.reused_blas(), 2);
    let oracle = Arc::new(prepare::prepare(&source).unwrap());
    let mut current = new_job(&domain, &rebuilt, abi, 24);
    let mut uploaded = 0;
    let deadline = Instant::now() + Duration::from_secs(45);
    while !current.is_complete() {
        assert!(Instant::now() < deadline, "interactive trace watchdog");
        poll(&mut current);
        if current.needs_encode() {
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut budget = FrameResourceBudget::default();
            if let Some(batch) = current
                .encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
            {
                uploaded += batch.work_summary().scene_upload_bytes;
                encoder.on_submitted_work_done(batch.into_completion());
                domain.submit_tracked(encoder.finish(), pins).unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let expected = current.tracer.scene_buffer_sizes(1).unwrap().0
        + current.tracer.scene_buffer_sizes(2).unwrap().0;
    assert_eq!(
        uploaded, expected,
        "only scene records and texels should upload"
    );
    same_image(
        &finish(&mut current),
        &finish(&mut new_job(&domain, &oracle, abi, 24)),
    );
    source.meshes.clear();
    source.instances.clear();
    let empty = Arc::new(prepare::prepare_interactive(&domain, &source, &|| false).unwrap());
    let camera = empty.default_camera();
    let mut empty = RenderJob::new_viewport(domain, empty, camera, (16, 16), 2).unwrap();
    until(&mut empty, RenderJob::is_complete);
    assert_eq!(empty.completed_spp(), 2);
    assert!(empty.tracer.presented_view().is_some());
    assert!(empty.image.is_none(), "viewport output stays on the GPU");
    assert!(pollster::block_on(errors.pop()).is_none());
}
