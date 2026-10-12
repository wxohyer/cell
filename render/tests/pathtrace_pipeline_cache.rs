//! Real-device pipeline sharing contracts. Constructor timing is measured by
//! pathtrace_pipeline_timing; these tests measure correctness and pool ownership.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::{asset::DecodedPrimitive, render_recipe::RecipeDisplayProfile};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
        resource_budget::{DeviceBudgetLimits, ResourceClass},
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::{TraceImage, TraceResolveTarget, TraceSettings},
    },
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

static SERIAL: Mutex<()> = Mutex::new(());
const EDGE: u32 = 16;

fn domain() -> Arc<DeviceResources> {
    domain_with_limits(DeviceBudgetLimits::default())
}

fn domain_with_limits(limits: DeviceBudgetLimits) -> Arc<DeviceResources> {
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
        eprintln!("pipeline cache adapter: {:?}", adapter.get_info());
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 8,
                preferred_compute_storage_buffers: 8,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = 8;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, 8);
        DeviceResources::new(instance, device, queue, limits)
    })
}

fn scene(color: [f32; 3]) -> Arc<PreparedScene> {
    Arc::new(
        prepare::prepare(&TraceScene {
            meshes: vec![TraceMesh {
                name: "pipeline ownership quad".into(),
                geometry: DecodedPrimitive {
                    positions: vec![
                        [-1., -0.75, 0.],
                        [1., -0.75, 0.],
                        [1., 0.75, 0.],
                        [-1., 0.75, 0.],
                    ],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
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
            materials: vec![TraceMaterial {
                base_color: [color[0], color[1], color[2], 1.],
                roughness: 0.4,
                metallic: 0.25,
                emissive: color.map(|v| v * 0.1),
                ..Default::default()
            }],
            lights: vec![TraceLight::Point {
                position: [1., 2., 2.],
                intensity: [5., 4., 3.],
                range: None,
            }],
            environment: TraceEnvironment {
                width: 2,
                height: 2,
                pixels: vec![[0.1, 0.2, 0.3], [0.4, 0.1, 0.2], [0.05; 3], [0.2; 3]],
                intensity: 1.,
                rotation: 0.,
            },
            default_camera: TraceCamera {
                position: [0., 0.2, 3.],
                target: [0.; 3],
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap(),
    )
}

fn job(domain: &Arc<DeviceResources>, scene: &Arc<PreparedScene>, abi: TraceAbi) -> RenderJob {
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let result = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        EDGE,
        EDGE,
        4,
        abi,
    );
    domain.device().poll(wgpu::PollType::Poll).unwrap();
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "{abi:?} initialization: {error:?}");
    let mut job = result.unwrap();
    assert_eq!(job.actual_abi(), abi);
    job.settings = TraceSettings {
        seed: 173,
        max_bounces: 3,
        diffuse_bounces: 3,
        glossy_bounces: 3,
        roulette_start: 3,
        background_mode: 4,
        ..Default::default()
    };
    job.tile_pixels = EDGE * EDGE;
    job
}

fn tick(job: &mut RenderJob, admission: &GpuWorkClient) -> bool {
    job.domain.device().poll(wgpu::PollType::Poll).unwrap();
    job.retire_completed().unwrap();
    if !job.needs_encode() {
        admission.withdraw();
        return false;
    }
    if !job.domain.has_submission_capacity() {
        return false;
    }
    let Some(permit) = admission.try_acquire() else {
        return false;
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
        return false;
    };
    job.domain.submit_tracked(encoder.finish(), pins).unwrap();
    let complete = batch.into_completion();
    job.domain.queue().on_submitted_work_done(move || {
        complete();
        drop(permit);
    });
    true
}

fn finish(job: &mut RenderJob, admission: &GpuWorkClient) -> Arc<TraceImage> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "pipeline cache Job stalled: ABI={:?}, upload={:?}, spp={}",
            job.actual_abi(),
            job.tracer.preparation_progress(),
            job.completed_spp()
        );
        tick(job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert_eq!((image.width, image.height), (EDGE, EDGE));
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|n| *n == 4));
    assert!(image.pixels.iter().flatten().all(|v| v.is_finite()));
    assert!(image.pixels.iter().any(|p| p[3] > 0. && p[0] > 0.));
    image
}

fn bits<const N: usize>(a: &[[f32; N]], b: &[[f32; N]]) {
    assert_eq!(a.len(), b.len());
    for (pixel, (a, b)) in a.iter().zip(b).enumerate() {
        for channel in 0..N {
            assert_eq!(
                a[channel].to_bits(),
                b[channel].to_bits(),
                "pixel {pixel}, channel {channel}"
            );
        }
    }
}
fn images_equal(a: &TraceImage, b: &TraceImage) {
    assert_eq!(a.samples, b.samples);
    bits(&a.pixels, &b.pixels);
    bits(a.albedo.as_ref().unwrap(), b.albedo.as_ref().unwrap());
    bits(a.normals.as_ref().unwrap(), b.normals.as_ref().unwrap());
}
fn wait(domain: &DeviceResources) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .unwrap();
}

fn resolve(job: &mut RenderJob, format: wgpu::TextureFormat) -> Vec<[u8; 4]> {
    let domain = job.domain.clone();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let texture = domain.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("pipeline cache resolve"),
        size: wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let stride = (EDGE * 4).div_ceil(256) * 256;
    let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("resolve readback"),
        size: (stride * EDGE) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    let mut pins = domain.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    job.tracer
        .encode_resolve_profile(
            &mut encoder,
            &mut pins,
            &mut budget,
            TraceResolveTarget {
                view: &texture.create_view(&Default::default()),
                format,
                size: (EDGE, EDGE),
            },
            0.,
            RecipeDisplayProfile::LinearClamp,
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
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(EDGE),
            },
        },
        wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 1,
        },
    );
    domain.submit_tracked(encoder.finish(), pins).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
    wait(&domain);
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "resolve {format:?}: {error:?}");
    receiver.recv().unwrap().unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    let pixels = mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| {
            row[..(EDGE * 4) as usize]
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
        })
        .collect::<Vec<_>>();
    drop(mapped);
    buffer.unmap();
    assert!(pixels.iter().any(|p| p[3] > 0 && p[0] > 0));
    pixels
}

#[test]
#[ignore = "actual GPU; run --ignored --nocapture --test-threads=1"]
fn repeated_jobs_share_only_two_trace_and_one_display_bundles_without_output_changes() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let domain = domain();
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let scene = scene([0.6, 0.4, 0.2]);
    let digest = scene.render_input_digest();
    let mut reference: Option<Arc<TraceImage>> = None;
    let mut resolved: [Option<Vec<[u8; 4]>>; 2] = [None, None];
    let mut final_stats = None;
    for repeat in 0..3 {
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let mut job = job(&domain, &scene, abi);
            let image = finish(&mut job, &admission);
            if let Some(before) = &reference {
                images_equal(before, &image);
            } else {
                reference = Some(image);
            }
            for (index, format) in [
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ]
            .into_iter()
            .enumerate()
            {
                let output = resolve(&mut job, format);
                if let Some(before) = &resolved[index] {
                    assert_eq!(*before, output, "{abi:?} repeat {repeat}, {format:?}");
                } else {
                    resolved[index] = Some(output);
                }
            }
            // The actual format pipeline is per tracer; switching back must keep
            // the first format's exact output while reusing the display bundle.
            assert_eq!(
                resolve(&mut job, wgpu::TextureFormat::Rgba8Unorm),
                *resolved[0].as_ref().unwrap()
            );
            final_stats = Some(job.tracer.shared_pipeline_stats());
        }
    }
    let stats = final_stats.unwrap();
    assert_eq!((stats.trace.allocations, stats.trace.resources), (2, 2));
    assert_eq!((stats.display.allocations, stats.display.resources), (1, 1));
    assert!(stats.trace.hits >= 4 && stats.display.hits >= 5);
    assert_eq!(
        (stats.trace.bytes, stats.display.bytes),
        (0, 0),
        "opaque backend costs are unknown, not free GPU memory"
    );
    wait(&domain);
    let budget = domain.budget().stats();
    assert_eq!(budget.consumers, 0);
    assert_eq!(budget.reservations, 0);
    assert_eq!(budget.submitted_frames, 0);
    assert_eq!(
        budget.physical_resources, 3,
        "only bounded warm pipeline entries remain"
    );
    assert_eq!(budget.physical_bytes, 0);
    assert_eq!(
        budget.by_class.get(&ResourceClass::PipelineAuxiliary),
        Some(&0)
    );
    assert_eq!(scene.render_input_digest(), digest);
    assert!(pollster::block_on(scope.pop()).is_none());
    eprintln!(
        "PIPELINE_CACHE_STATS trace={:?}, display={:?}; two formats and exact beauty/guides passed",
        stats.trace, stats.display
    );
}

#[test]
#[ignore = "actual GPU; run --ignored --nocapture --test-threads=1"]
fn retired_inflight_jobs_and_new_devices_do_not_retain_scenes_or_share_foreign_pipelines() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let first = domain();
    let weak_domain = Arc::downgrade(&first);
    let scope = first
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = first
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let obsolete = scene([0.8, 0.1, 0.1]);
    let weak_scene = Arc::downgrade(&obsolete);
    let mut old = job(&first, &obsolete, TraceAbi::Compact4);
    finish(&mut old, &admission);
    wait(&first);
    let upload = old.tracer.preparation_progress();
    assert_eq!(upload.0, upload.1);
    assert!(!first.has_pending_frames());
    let permit = admission.try_acquire().expect("serial trace admission");
    let mut encoder = first.device().create_command_encoder(&Default::default());
    let mut pins = first.new_frame().unwrap();
    let mut budget = FrameResourceBudget::default();
    // This true result proves a real trace dispatch, not merely scene upload.
    // Submit it and retire the old owner BEFORE polling its completion.
    assert!(
        old.tracer
            .encode_batch(
                &mut encoder,
                &mut pins,
                &mut budget,
                old.camera,
                old.settings,
                render::pathtrace::tracer::TraceTile {
                    start: 0,
                    count: EDGE * EDGE
                },
            )
            .unwrap()
    );
    first.submit_tracked(encoder.finish(), pins).unwrap();
    first.queue().on_submitted_work_done(move || drop(permit));
    assert!(first.has_pending_frames());
    drop(old);
    drop(obsolete);
    let replacement = scene([0.1, 0.6, 0.8]);
    let mut current = job(&first, &replacement, TraceAbi::Extended8);
    let image = finish(&mut current, &admission);
    let weak_image = Arc::downgrade(&image);
    let expected_pixels = image.pixels.clone();
    let expected_albedo = image.albedo.clone().unwrap();
    let expected_normals = image.normals.clone().unwrap();
    let expected_resolve = resolve(&mut current, wgpu::TextureFormat::Rgba8UnormSrgb);
    assert_eq!(current.tracer.shared_pipeline_stats().trace.allocations, 2);
    drop(current);
    drop(image);
    drop(admission);
    wait(&first);
    assert!(
        weak_scene.upgrade().is_none(),
        "shared pipelines must not retain a scene"
    );
    assert!(
        weak_image.upgrade().is_none(),
        "shared pipelines must not retain an image"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
    drop(first);
    assert!(
        weak_domain.upgrade().is_none(),
        "pipeline cache must not capture DeviceResources"
    );

    let second = domain();
    let scope = second
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = second
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let mut fresh = job(&second, &replacement, TraceAbi::Extended8);
    let stats = fresh.tracer.shared_pipeline_stats();
    assert_eq!(
        (
            stats.trace.allocations,
            stats.trace.hits,
            stats.trace.resources
        ),
        (1, 0, 1)
    );
    assert_eq!(
        (
            stats.display.allocations,
            stats.display.hits,
            stats.display.resources
        ),
        (1, 0, 1)
    );
    let image = finish(&mut fresh, &admission);
    bits(&expected_pixels, &image.pixels);
    bits(&expected_albedo, image.albedo.as_ref().unwrap());
    bits(&expected_normals, image.normals.as_ref().unwrap());
    assert_eq!(
        expected_resolve,
        resolve(&mut fresh, wgpu::TextureFormat::Rgba8UnormSrgb)
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "actual GPU; run --ignored --nocapture --test-threads=1"]
fn display_pool_admission_failure_refunds_private_resources_and_keeps_only_bounded_trace_entry() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    // Compact4 needs six private scene/view buffers. Its trace auxiliary entry
    // is the seventh resource; the display auxiliary entry must be refused.
    let domain = domain_with_limits(DeviceBudgetLimits {
        max_resources: 7,
        ..Default::default()
    });
    let source = scene([0.6, 0.4, 0.2]);
    let before = domain.budget().stats();
    assert_eq!((before.physical_resources, before.consumers), (0, 0));
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    for attempt in 0..2 {
        let error = match RenderJob::new_with_abi(
            domain.clone(),
            source.clone(),
            source.default_camera(),
            EDGE,
            EDGE,
            4,
            TraceAbi::Compact4,
        ) {
            Ok(_) => panic!("display admission must fail at seven resources"),
            Err(error) => error,
        };
        assert_eq!(error, "device resource count exceeded");
        wait(&domain);
        let after = domain.budget().stats();
        assert!(after.valid);
        assert_eq!(
            after.consumers, 0,
            "candidate consumer leaked on attempt {attempt}"
        );
        assert_eq!(after.reservations, 0);
        assert_eq!(after.reserved_bytes, 0);
        assert_eq!(after.resident_bytes, 0);
        assert_eq!(
            after.physical_bytes, 0,
            "private buffers survived candidate failure"
        );
        assert_eq!(after.submitted_frames, 0);
        assert_eq!(
            after.physical_resources, 1,
            "only the intentional warm trace entry may survive"
        );
        assert_eq!(after.by_class.len(), 1);
        assert_eq!(
            after.by_class.get(&ResourceClass::PipelineAuxiliary),
            Some(&0)
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
