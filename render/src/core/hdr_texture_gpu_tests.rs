//! Explicit native GPU regressions for canonical HDR texture upload and typed sharing.
//! These use production upload/pool/pin paths; shader output buffers are QA readback storage.
use super::*;
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{ConsumerKind, DeviceBudgetLimits, ResourceBudgetError, ResourceClass},
    upload_scheduler::{
        PreparedUpload, UploadError, UploadHandle, UploadPriority, UploadScheduler, UploadStatus,
    },
};
use cell_3d::asset::{
    BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip, VerifiedTextureMips,
};
use std::sync::Arc;
use wgpu::util::DeviceExt;

fn context(limits: DeviceBudgetLimits) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("HDR texture regression requires a real GPU adapter");
        eprintln!("HDR texture GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, limits)
    })
}

fn wait(domain: &DeviceResources) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
}

fn verified(format: PixelFormat, levels: &[(u32, u32, Vec<u8>)]) -> Arc<VerifiedTextureMips> {
    let mut bytes = Vec::new();
    let mips = levels
        .iter()
        .map(|(width, height, pixels)| {
            let offset = bytes.len() as u64;
            bytes.extend_from_slice(pixels);
            TextureMip {
                width: *width,
                height: *height,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset,
                    len: pixels.len() as u64,
                }],
            }
        })
        .collect();
    let asset = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        mips,
    };
    Arc::new(
        asset
            .decode_verified_mips(bytes.len() as u64, |_| Some(bytes.as_slice()))
            .unwrap(),
    )
}

fn hdr_pixels(width: u32, height: u32, salt: u16) -> Vec<u8> {
    (0..width * height)
        .flat_map(|index| {
            // Half subnormals become ordinary f32 values. Include HDR, negative and alpha channels.
            [
                0x4000 + ((index as u16 + salt) % 512),
                1 + ((index as u16 + salt) % 15),
                0xb800 + ((index as u16 + salt) % 128),
                0x3c00,
            ]
            .into_iter()
            .flat_map(u16::to_le_bytes)
        })
        .collect()
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = (bits >> 10) & 31;
    let fraction = bits & 1023;
    assert_ne!(exponent, 31, "fixture must contain finite half values");
    sign * if exponent == 0 {
        f32::from(fraction) * 2.0_f32.powi(-24)
    } else {
        (1.0 + f32::from(fraction) / 1024.0) * 2.0_f32.powi(i32::from(exponent) - 15)
    }
}

fn complete_upload(
    domain: &DeviceResources,
    scheduler: &UploadScheduler,
    handle: &UploadHandle,
    cap: u64,
) -> (u64, bool) {
    let mut total = 0;
    let mut padded = false;
    for _ in 0..2048 {
        let report = scheduler.pump(cap).unwrap();
        assert!(report.staging_bytes <= cap);
        total += report.payload_bytes;
        padded |= report.staging_bytes > report.payload_bytes;
        wait(domain);
        scheduler.collect_completed();
        if handle.ready().is_some() {
            return (total, padded);
        }
    }
    panic!("bounded HDR upload failed to finish: {:?}", handle.status());
}

const PROBE: &str = r#"
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;
@group(0) @binding(2) var<storage, read_write> results: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> params: vec4<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let size = textureDimensions(image, params.x);
    let index = invocation.x;
    if index >= size.x * size.y { return; }
    let xy = vec2<u32>(index % size.x, index / size.x);
    results[2u * index] = textureLoad(image, vec2<i32>(xy), i32(params.x));
    results[2u * index + 1u] = textureSampleLevel(image, nearest,
        (vec2<f32>(xy) + vec2<f32>(0.5)) / vec2<f32>(size), f32(params.x));
}
"#;

/// Return an unsubmitted encoder so one regression can abandon it with its FramePins.
fn encode_probe(
    domain: &DeviceResources,
    view: &wgpu::TextureView,
    level: u32,
    width: u32,
    height: u32,
) -> (wgpu::CommandEncoder, wgpu::Buffer) {
    let device = domain.device();
    let bytes = u64::from(width * height) * 32;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("HDR QA shader output"),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("HDR QA readback"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("HDR QA mip"),
        contents: bytemuck::cast_slice(&[level, 0, 0, 0]),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("HDR QA texture sampling"),
        source: wgpu::ShaderSource::Wgsl(PROBE.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("HDR QA probe"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("HDR QA sampling"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: params.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups((width * height).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
    (encoder, readback)
}

fn read_probe(domain: &DeviceResources, buffer: &wgpu::Buffer) -> Vec<[f32; 4]> {
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
    wait(domain);
    receiver.recv().unwrap().unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    let values = bytemuck::cast_slice::<u8, [f32; 4]>(&mapped).to_vec();
    drop(mapped);
    buffer.unmap();
    values
}

fn assert_hdr(
    domain: &DeviceResources,
    allocation: &TextureAllocation,
    lease: &crate::core::resource_budget::ResourceLease,
    levels: &[(u32, u32, Vec<u8>)],
) {
    assert_eq!(
        allocation._texture.format(),
        wgpu::TextureFormat::Rgba16Float
    );
    for (level, (width, height, expected)) in levels.iter().enumerate() {
        for view in [&allocation.view, &allocation.linear_view] {
            let (encoder, readback) = encode_probe(domain, view, level as u32, *width, *height);
            let mut pins = domain.new_frame().unwrap();
            pins.retain_resource(lease).unwrap();
            domain.submit_tracked(encoder.finish(), pins).unwrap();
            let actual = read_probe(domain, &readback);
            for (pixel, pair) in expected
                .as_chunks::<8>()
                .0
                .iter()
                .zip(actual.as_chunks::<2>().0.iter())
            {
                let expected: [f32; 4] = std::array::from_fn(|channel| {
                    half_to_f32(u16::from_le_bytes([
                        pixel[channel * 2],
                        pixel[channel * 2 + 1],
                    ]))
                });
                assert_eq!(
                    pair[0], expected,
                    "textureLoad must retain exact finite half values"
                );
                assert_eq!(
                    pair[1], expected,
                    "nearest sample must retain HDR and half subnormal values"
                );
            }
            assert_eq!(actual.len(), *width as usize * *height as usize * 2);
        }
    }
}

#[test]
#[ignore = "requires a native GPU; canonical RGBA16F upload and shader readback"]
fn hdr_odd_width_mips_obey_pixel_caps_and_sample_exact_half_values() {
    let domain = context(Default::default());
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let consumer = domain
        .budget()
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let pool = TexturePool::new(domain.budget().clone());
    for (salt, cap) in [(3, 12), (7, 20), (0, 64), (17, 2048)] {
        let levels = vec![
            (67, 5, hdr_pixels(67, 5, salt)),
            (33, 2, hdr_pixels(33, 2, salt + 1)),
            (16, 1, hdr_pixels(16, 1, salt + 2)),
        ];
        let proof = verified(PixelFormat::Rgba16Float, &levels);
        assert!(PreparedUpload::verified_rgba8_mips(proof.clone()).is_err());
        let source = PreparedUpload::verified_texture_mips(proof).unwrap();
        let bytes = levels
            .iter()
            .map(|(_, _, pixels)| pixels.len() as u64)
            .sum::<u64>();
        assert_eq!(source.info().bytes, bytes);
        let handle = scheduler
            .enqueue(
                &consumer,
                source.physical_key(),
                source,
                UploadPriority::Visible,
            )
            .unwrap();
        for tiny_cap in 4..8 {
            match scheduler.pump(tiny_cap) {
                Err(UploadError::BudgetTooSmall) => {}
                Ok(report) => {
                    assert_eq!(report.payload_bytes, 0);
                    assert_eq!(report.staging_bytes, 0);
                    assert!(
                        report.blocked.is_some(),
                        "a cap below one half-float pixel must explicitly defer"
                    );
                }
                other => panic!("unexpected tiny-cap result: {other:?}"),
            }
            assert_eq!(handle.status(), UploadStatus::Queued { total_bytes: bytes });
            assert!(handle.ready().is_none());
        }
        let (transferred, padded) = complete_upload(&domain, &scheduler, &handle, cap);
        assert_eq!(transferred, bytes);
        if cap == 2048 {
            assert!(
                padded,
                "wide multi-row copies must exercise 256-byte row padding"
            );
        }
        let ready = handle.ready().unwrap();
        let allocation = adopt_uploaded_texture(&pool, &ready).unwrap();
        assert_eq!(allocation.bytes, bytes);
        assert_eq!(allocation.mips, 3);
        assert_hdr(&domain, &allocation, &ready.lease, &levels);
        wait(&domain);
        scheduler.collect_completed();
        assert_eq!(
            domain
                .budget()
                .stats()
                .by_class
                .get(&ResourceClass::Upload)
                .copied()
                .unwrap_or(0),
            0
        );
    }
    for cap in [12, 20] {
        let hdr_levels = vec![(7, 3, hdr_pixels(7, 3, cap as u16))];
        let rgba_bytes: Vec<u8> = (0..21)
            .flat_map(|i| [i as u8 * 7 + cap as u8, 128, 64, 255])
            .collect();
        let rgba_levels = vec![(7, 3, rgba_bytes.clone())];
        let hdr =
            PreparedUpload::verified_texture_mips(verified(PixelFormat::Rgba16Float, &hdr_levels))
                .unwrap();
        let rgba =
            PreparedUpload::verified_rgba8_mips(verified(PixelFormat::Rgba8Unorm, &rgba_levels))
                .unwrap();
        let expected = hdr.info().bytes + rgba.info().bytes;
        // Higher priority half upload goes first; its 4-byte tail must still
        // serve the lower-priority RGBA8 job without dropping already planned HDR.
        let half_handle = scheduler
            .enqueue(&consumer, hdr.physical_key(), hdr, UploadPriority::Visible)
            .unwrap();
        let rgba_handle = scheduler
            .enqueue(
                &consumer,
                rgba.physical_key(),
                rgba,
                UploadPriority::Background,
            )
            .unwrap();
        let mut transferred = 0;
        for pump in 0..2048 {
            let report = scheduler.pump(cap).unwrap();
            assert!(report.staging_bytes <= cap);
            assert_eq!(
                report.staging_bytes, report.payload_bytes,
                "small mixed rows have no padding"
            );
            if pump == 0 {
                eprintln!("mixed cap={cap} first report={report:?}");
                assert_eq!(
                    report.jobs, 2,
                    "4-byte tail must serve eligible RGBA8, cap={cap}"
                );
                assert_eq!(report.payload_bytes, cap);
            }
            transferred += report.payload_bytes;
            wait(&domain);
            scheduler.collect_completed();
            if half_handle.ready().is_some() && rgba_handle.ready().is_some() {
                break;
            }
        }
        assert_eq!(
            transferred, expected,
            "mixed cursors must never repeat or lose bytes"
        );
        let ready = half_handle.ready().expect("half mixed upload must finish");
        let half = adopt_uploaded_texture(&pool, &ready).unwrap();
        assert_hdr(&domain, &half, &ready.lease, &hdr_levels);
        let ready = rgba_handle.ready().expect("RGBA8 mixed upload must finish");
        let rgba = adopt_uploaded_texture(&pool, &ready).unwrap();
        let (encoder, readback) = encode_probe(&domain, &rgba.linear_view, 0, 7, 3);
        let mut pins = domain.new_frame().unwrap();
        pins.retain_resource(&ready.lease).unwrap();
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        let values = read_probe(&domain, &readback);
        for (pixel, pair) in rgba_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .zip(values.as_chunks::<2>().0.iter())
        {
            for value in pair {
                for channel in 0..4 {
                    assert!((value[channel] - pixel[channel] as f32 / 255.).abs() < 2e-7);
                }
            }
        }
        scheduler.collect_completed();
        assert_eq!(
            domain
                .budget()
                .stats()
                .by_class
                .get(&ResourceClass::Upload)
                .copied()
                .unwrap_or(0),
            0
        );
    }
    wait(&domain);
    scheduler.collect_unused();
    pool.clear_unused();
    scheduler.collect_unused();
    assert_eq!(
        domain.budget().stats().physical_bytes,
        0,
        "completed mixed and single uploads refund after final owners/cache release"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a native GPU; HDR typed sharing and RGBA8 dual-view control"]
fn hdr_canonical_single_flight_adoption_and_direct_upload_share_typed_pool() {
    let domain = context(Default::default());
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let a = domain
        .budget()
        .register_consumer(ConsumerKind::Scene, Default::default())
        .unwrap();
    let b = domain
        .budget()
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let pool = TexturePool::new(domain.budget().clone());
    let levels = vec![(3, 3, hdr_pixels(3, 3, 31)), (1, 1, hdr_pixels(1, 1, 32))];
    let proof = verified(PixelFormat::Rgba16Float, &levels);
    let source = PreparedUpload::verified_texture_mips(proof.clone()).unwrap();
    let key = source.physical_key();
    assert_eq!(
        key,
        texture_key_from_format_fingerprint(
            PixelFormat::Rgba16Float,
            *proof.fingerprint().as_bytes()
        )
    );
    assert_ne!(
        key,
        texture_key_from_fingerprint(*proof.fingerprint().as_bytes())
    );
    let first = scheduler
        .enqueue(&a, key, source.clone(), UploadPriority::Visible)
        .unwrap();
    let second = scheduler
        .enqueue(&b, key, source.clone(), UploadPriority::Background)
        .unwrap();
    assert_eq!(domain.budget().stats().physical_bytes, source.info().bytes);
    assert_eq!(
        complete_upload(&domain, &scheduler, &first, 64).0,
        source.info().bytes
    );
    let first_ready = first.ready().unwrap();
    let second_ready = second.ready().unwrap();
    assert!(Arc::ptr_eq(&first_ready.resource, &second_ready.resource));
    let adopted = adopt_uploaded_texture(&pool, &first_ready).unwrap();
    assert!(Arc::ptr_eq(
        &adopted,
        &adopt_uploaded_texture(&pool, &second_ready).unwrap()
    ));
    let shared = pool
        .acquire::<ResourceBudgetError, _>(&b, key, source.info(), || {
            panic!("canonical adopted texture must not upload twice")
        })
        .unwrap();
    assert!(!shared.created);
    assert!(Arc::ptr_eq(&shared.resource, &adopted));
    assert_eq!(pool.stats().adoptions, 1);
    assert_eq!(pool.stats().allocations, 0);
    assert_eq!(scheduler.pump(2048).unwrap().payload_bytes, 0);
    assert_hdr(&domain, &shared.resource, &shared.lease, &levels);

    // The synchronous production factory must choose the same linear HDR format and key.
    let direct_levels = vec![(3, 1, hdr_pixels(3, 1, 73))];
    let direct_proof = verified(PixelFormat::Rgba16Float, &direct_levels);
    let direct_source = PreparedUpload::verified_texture_mips(direct_proof.clone()).unwrap();
    let direct = pool
        .acquire::<ResourceBudgetError, _>(
            &a,
            direct_source.physical_key(),
            direct_source.info(),
            || {
                Ok(upload_texture(
                    domain.device(),
                    domain.queue(),
                    direct_proof.iter().map(Arc::as_ref),
                ))
            },
        )
        .unwrap();
    assert!(direct.created);
    assert_hdr(&domain, &direct.resource, &direct.lease, &direct_levels);
    let reused = pool
        .acquire::<ResourceBudgetError, _>(
            &b,
            direct_source.physical_key(),
            direct_source.info(),
            || panic!("direct HDR cache hit must not rewrite pixels"),
        )
        .unwrap();
    assert!(!reused.created);
    assert!(Arc::ptr_eq(&direct.resource, &reused.resource));
    assert_eq!(pool.stats().allocations, 1);

    let rgba_levels = vec![(1, 1, vec![128, 64, 32, 255])];
    let rgba_proof = verified(PixelFormat::Rgba8Unorm, &rgba_levels);
    let strict = PreparedUpload::verified_rgba8_mips(rgba_proof.clone()).unwrap();
    let generic = PreparedUpload::verified_texture_mips(rgba_proof).unwrap();
    assert_eq!(strict.physical_key(), generic.physical_key());
    let rgba_handle = scheduler
        .enqueue(&a, strict.physical_key(), strict, UploadPriority::Visible)
        .unwrap();
    assert_eq!(complete_upload(&domain, &scheduler, &rgba_handle, 64).0, 4);
    let rgba_ready = rgba_handle.ready().unwrap();
    let rgba = adopt_uploaded_texture(&pool, &rgba_ready).unwrap();
    assert_eq!(rgba._texture.format(), wgpu::TextureFormat::Rgba8UnormSrgb);
    for (view, srgb) in [(&rgba.view, true), (&rgba.linear_view, false)] {
        let (encoder, readback) = encode_probe(&domain, view, 0, 1, 1);
        let mut pins = domain.new_frame().unwrap();
        rgba_ready.pin_frame(&mut pins).unwrap();
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        for actual in read_probe(&domain, &readback) {
            for (channel, byte) in [128, 64, 32, 255].into_iter().enumerate() {
                let v = byte as f32 / 255.0;
                let expected = if srgb && channel < 3 {
                    ((v + 0.055) / 1.055).powf(2.4)
                } else {
                    v
                };
                assert!(
                    (actual[channel] - expected).abs() < 0.002,
                    "RGBA8 dual-view control changed: {actual:?}"
                );
            }
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a native GPU; HDR deferral, cancellation and abandoned frame leases"]
fn hdr_deferred_upload_and_abandoned_sampling_frame_release_then_retry() {
    let domain = context(DeviceBudgetLimits {
        max_inflight_frames: 1,
        ..Default::default()
    });
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let consumer = domain
        .budget()
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let pool = TexturePool::new(domain.budget().clone());
    let levels = vec![(9, 3, hdr_pixels(9, 3, 101)), (4, 1, hdr_pixels(4, 1, 102))];
    let proof = verified(PixelFormat::Rgba16Float, &levels);
    let source = PreparedUpload::verified_texture_mips(proof).unwrap();
    let handle = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source.clone(),
            UploadPriority::Visible,
        )
        .unwrap();
    // A deterministic held frame slot avoids relying on callback timing for the defer gate.
    let blocker = domain.new_frame().unwrap().submit().unwrap();
    let deferred = scheduler.pump(64).unwrap();
    assert_eq!(deferred.payload_bytes, 0);
    assert!(deferred.blocked.is_some());
    assert!(matches!(handle.status(), UploadStatus::Queued { .. }));
    blocker.complete();
    assert_eq!(scheduler.pump(8).unwrap().payload_bytes, 8);
    assert!(
        handle.ready().is_none(),
        "partial texture must never become observable"
    );
    scheduler.cancel(&handle).unwrap();
    wait(&domain);
    scheduler.collect_unused();
    assert_eq!(consumer.stats().working_set_bytes, 0);
    assert_eq!(domain.budget().stats().physical_bytes, 0);

    let retry = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source.clone(),
            UploadPriority::Visible,
        )
        .unwrap();
    assert_eq!(
        complete_upload(&domain, &scheduler, &retry, 64).0,
        source.info().bytes
    );
    let ready = retry.ready().unwrap();
    let allocation = adopt_uploaded_texture(&pool, &ready).unwrap();
    let (encoder, readback) = encode_probe(&domain, &allocation.view, 0, 9, 3);
    let mut pins = domain.new_frame().unwrap();
    ready.pin_frame(&mut pins).unwrap();
    scheduler.cancel(&retry).unwrap();
    drop(ready);
    drop(allocation);
    scheduler.collect_unused();
    assert_eq!(
        consumer.stats().working_set_bytes,
        source.info().bytes,
        "unsubmitted FramePins must retain the consumer lease"
    );
    assert_eq!(
        pool.clear_unused(),
        0,
        "abandoned frame still owns the texture until pins are dropped"
    );
    // No submission is made: discard encoded sampling and its matching pins together.
    drop(encoder);
    drop(readback);
    drop(pins);
    assert_eq!(consumer.stats().working_set_bytes, 0);
    assert_eq!(pool.clear_unused(), 1);
    assert_eq!(domain.budget().stats().physical_bytes, 0);

    let final_retry = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source.clone(),
            UploadPriority::Visible,
        )
        .unwrap();
    assert_eq!(
        complete_upload(&domain, &scheduler, &final_retry, 64).0,
        source.info().bytes
    );
    let ready = final_retry.ready().unwrap();
    let allocation = adopt_uploaded_texture(&pool, &ready).unwrap();
    assert_hdr(&domain, &allocation, &ready.lease, &levels);
    wait(&domain);
    assert_eq!(domain.budget().stats().submitted_frames, 0);
    assert!(pollster::block_on(scope.pop()).is_none());
}
