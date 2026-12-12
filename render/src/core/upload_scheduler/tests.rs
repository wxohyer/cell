//! UploadScheduler 分块上传、预算背压与取消恢复单元测试。

use super::scheduler::{Copy, chunk};
use super::*;

fn pattern(len: usize) -> Arc<[u8]> {
    (0..len)
        .map(|i| (i.wrapping_mul(37) % 251) as u8)
        .collect::<Vec<_>>()
        .into()
}
#[test]
fn plain_decoded_base_retains_original_pixels_and_has_independent_dual_view_identity() {
    let mip = Arc::new(cell_3d::asset::DecodedTextureMip {
        width: 2,
        height: 1,
        pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
            20, 40, 60, 255, 80, 100, 120, 255,
        ]),
    });
    let prepared = PreparedUpload::decoded_rgba8_base(mip.clone()).unwrap();
    let ordinary = PreparedUpload::rgba8_mips(
        vec![Rgba8UploadMip {
            width: 2,
            height: 1,
            pixels: Arc::from(mip.bytes().to_vec()),
        }],
        true,
        wgpu::TextureUsages::TEXTURE_BINDING,
    )
    .unwrap();
    assert_eq!(prepared.physical_key(), ordinary.physical_key());
    assert_eq!(prepared.fingerprint(), ordinary.fingerprint());
    assert!(prepared.canonical_key.is_none());
    assert!(prepared._verified.is_none());
    let Source::Texture { mips, .. } = &prepared.source else {
        panic!()
    };
    let MipPixels::Decoded(retained) = &mips[0].pixels else {
        panic!()
    };
    assert!(Arc::ptr_eq(retained, &mip));
    assert!(
        PreparedUpload::decoded_rgba8_base(Arc::new(cell_3d::asset::DecodedTextureMip {
            width: 2,
            height: 2,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![0; 4])
        }))
        .is_err()
    );
}
#[test]
fn chunks_split_wide_rows_and_account_padded_multiline_copies() {
    for (width, height, cap) in [(131, 3, 128), (65, 7, 1024), (3, 3, 4)] {
        let pixels = pattern(width as usize * height as usize * 4);
        let source = PreparedUpload::rgba8_mips(
            vec![Rgba8UploadMip {
                width,
                height,
                pixels: pixels.clone(),
            }],
            false,
            wgpu::TextureUsages::COPY_SRC,
        )
        .unwrap();
        let mut cursor = Cursor::default();
        let mut rebuilt = vec![0; pixels.len()];
        let mut payload = 0;
        while !cursor.done {
            let next = chunk(&source, cursor, cap).unwrap();
            assert!(next.bytes.len() as u64 <= cap);
            assert_eq!(next.bytes.len() % 4, 0);
            let Copy::Texture {
                x,
                y,
                width: w,
                height: h,
                stride,
                ..
            } = next.copy
            else {
                panic!()
            };
            if let Some(stride) = stride {
                assert_eq!(stride % 256, 0);
            }
            let stride = stride.unwrap_or(w * 4) as usize;
            for line in 0..h {
                let dst = ((y + line) * width + x) as usize * 4;
                let src = line as usize * stride;
                rebuilt[dst..dst + w as usize * 4]
                    .copy_from_slice(&next.bytes[src..src + w as usize * 4]);
            }
            payload += next.payload;
            cursor = next.next;
        }
        assert_eq!(rebuilt.as_slice(), pixels.as_ref());
        assert_eq!(payload, pixels.len() as u64);
    }
}
#[test]
fn prepared_identity_covers_layout_content_and_validates_before_gpu() {
    let a = PreparedUpload::buffer(
        pattern(64),
        wgpu::BufferUsages::VERTEX,
        ResourceClass::Geometry,
    )
    .unwrap();
    let b = PreparedUpload::buffer(
        pattern(64),
        wgpu::BufferUsages::INDEX,
        ResourceClass::Geometry,
    )
    .unwrap();
    assert_ne!(a.fingerprint(), b.fingerprint());
    assert!(
        PreparedUpload::buffer(
            pattern(3),
            wgpu::BufferUsages::VERTEX,
            ResourceClass::Geometry
        )
        .is_err()
    );
    assert!(
        PreparedUpload::rgba8_mips(
            vec![Rgba8UploadMip {
                width: 4,
                height: 4,
                pixels: pattern(4)
            }],
            false,
            wgpu::TextureUsages::TEXTURE_BINDING
        )
        .is_err()
    );
    let last = chunk(
        &a,
        Cursor {
            byte: 60,
            ..Default::default()
        },
        127,
    )
    .unwrap();
    assert_eq!(last.bytes.len(), 4);
    assert!(last.next.done);
}
#[test]
fn verified_mips_retain_canonical_arcs_and_static_fx_physical_key() {
    use cell_3d::asset::{
        BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
    };
    let pixels = [19u8; 16];
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: db::BlobId::for_bytes(&pixels),
            len: 16,
        }],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: 16,
            }],
        }],
    };
    let verified = Arc::new(texture.decode_verified_mips(16, |_| Some(&pixels)).unwrap());
    let prepared = PreparedUpload::verified_rgba8_mips(verified.clone()).unwrap();
    assert_eq!(
        prepared.physical_key(),
        super::super::gpu_texture::texture_key_from_fingerprint(
            *verified.fingerprint().as_bytes()
        )
    );
    let Source::Texture {
        mips,
        format,
        usage,
    } = &prepared.source
    else {
        panic!()
    };
    let MipPixels::Decoded(mip) = &mips[0].pixels else {
        panic!()
    };
    assert!(Arc::ptr_eq(mip, &verified[0]));
    assert_eq!(*format, wgpu::TextureFormat::Rgba8UnormSrgb);
    assert_eq!(
        *usage,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST
    );
    let plain = PreparedUpload::rgba8_mips(
        vec![Rgba8UploadMip {
            width: 2,
            height: 2,
            pixels: pixels.to_vec().into(),
        }],
        true,
        *usage,
    )
    .unwrap();
    assert_ne!(plain.physical_key(), prepared.physical_key());
}
#[cfg(not(target_arch = "wasm32"))]
fn context(limits: super::super::resource_budget::DeviceBudgetLimits) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("upload scheduler GPU regression requires adapter");
        eprintln!("upload scheduler GPU: {:?}", adapter.get_info());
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
#[test]
fn shared_cpu_source_permits_charge_once_and_release_after_last_owner() {
    let budget = Arc::new(CpuSourceBudget {
        used: AtomicU64::new(0),
        limit: 100,
    });
    let first = budget.reserve(60).unwrap();
    let held = first.clone();
    assert_eq!(budget.used.load(Ordering::Acquire), 60);
    assert!(matches!(
        budget.reserve(41),
        Err(UploadError::CpuSourceBudget)
    ));
    assert_eq!(budget.used.load(Ordering::Acquire), 60);
    let second = budget.reserve(40).unwrap();
    assert_eq!(budget.used.load(Ordering::Acquire), 100);
    drop(first);
    assert_eq!(budget.used.load(Ordering::Acquire), 100);
    drop(held);
    assert_eq!(budget.used.load(Ordering::Acquire), 40);
    drop(second);
    assert_eq!(budget.used.load(Ordering::Acquire), 0);
    assert!(budget.reserve(u64::MAX).is_err());
    assert_eq!(budget.used.load(Ordering::Acquire), 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn shared_initialization_failure_is_retryable_and_service_does_not_own_domain() {
    let domain = context(super::super::resource_budget::DeviceBudgetLimits {
        max_consumers: 1,
        ..Default::default()
    });
    let blocker = domain
        .budget()
        .register_consumer(ConsumerKind::Other, Default::default())
        .unwrap();
    assert!(UploadScheduler::shared(&domain).is_err());
    drop(blocker);
    let first = UploadScheduler::shared(&domain).unwrap();
    let second = UploadScheduler::shared(&domain).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let weak = Arc::downgrade(&domain);
    drop(domain);
    assert!(weak.upgrade().is_none());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn completion_epoch_survives_another_producer_retiring_the_batch() {
    let domain = context(Default::default());
    let scheduler = UploadScheduler::shared(&domain).unwrap();
    let consumer = domain
        .budget()
        .register_consumer(ConsumerKind::Other, Default::default())
        .unwrap();
    let source = PreparedUpload::buffer(
        pattern(64),
        wgpu::BufferUsages::VERTEX,
        ResourceClass::Geometry,
    )
    .unwrap();
    let _handle = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source,
            UploadPriority::Visible,
        )
        .unwrap();
    let observed = scheduler.completion_generation();
    assert_eq!(scheduler.pump(16).unwrap().payload_bytes, 16);
    wait(&domain);
    let retired_by_other_view = scheduler.collect_unused();
    assert!(retired_by_other_view > 0);
    assert_eq!(
        scheduler.collect_completed(),
        0,
        "host's local count can be empty"
    );
    assert_eq!(
        scheduler.completion_generation(),
        observed + retired_by_other_view as u64
    );
    assert_ne!(
        scheduler.completion_generation(),
        observed,
        "non-consuming observation still sees the required readiness/progress wake"
    );
}
#[cfg(not(target_arch = "wasm32"))]
fn wait(domain: &DeviceResources) {
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
}
#[cfg(not(target_arch = "wasm32"))]
fn read_buffer(domain: &DeviceResources, source: &wgpu::Buffer, bytes: u64) -> Vec<u8> {
    let readback = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("upload test readback"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &readback, 0, bytes);
    domain.queue().submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap();
        });
    wait(domain);
    receiver.recv().unwrap().unwrap();
    let bytes = readback
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    readback.unmap();
    bytes
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn bounded_buffer_upload_single_flight_and_fence_publication() {
    let domain = context(Default::default());
    let scheduler = UploadScheduler::new(&domain, UploadLimits::default()).unwrap();
    let a = domain
        .budget()
        .register_consumer(ConsumerKind::Scene, Default::default())
        .unwrap();
    let b = domain
        .budget()
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let bytes = pattern(4096);
    let source = PreparedUpload::buffer(
        bytes.clone(),
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
        ResourceClass::Geometry,
    )
    .unwrap();
    let first = scheduler
        .enqueue(
            &a,
            source.physical_key(),
            source.clone(),
            UploadPriority::Visible,
        )
        .unwrap();
    let second = scheduler
        .enqueue(
            &b,
            source.physical_key(),
            source.clone(),
            UploadPriority::Background,
        )
        .unwrap();
    assert_eq!(domain.budget().stats().physical_bytes, 4096);
    assert_eq!(a.stats().working_set_bytes, 4096);
    assert_eq!(b.stats().working_set_bytes, 4096);
    let other = PreparedUpload::buffer(
        pattern(64),
        wgpu::BufferUsages::VERTEX,
        ResourceClass::Geometry,
    )
    .unwrap();
    assert!(matches!(
        scheduler.enqueue(&a, source.physical_key(), other, UploadPriority::Visible),
        Err(UploadError::KeyConflict)
    ));
    let mut total = 0;
    for index in 0..32 {
        let report = scheduler.pump(128).unwrap();
        assert!(report.staging_bytes <= 128);
        total += report.payload_bytes;
        if index < 31 {
            assert!(first.ready().is_none());
        }
        wait(&domain);
    }
    assert_eq!(total, 4096);
    scheduler.collect_completed();
    let first = first.ready().unwrap();
    let second = second.ready().unwrap();
    assert!(Arc::ptr_eq(&first.resource, &second.resource));
    assert_eq!(
        read_buffer(&domain, first.resource.buffer().unwrap(), 4096),
        bytes.as_ref()
    );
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
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn tiled_texture_upload_with_row_larger_than_pump_cap() {
    let domain = context(Default::default());
    let scheduler = UploadScheduler::new(&domain, Default::default()).unwrap();
    let consumer = domain
        .budget()
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let pixels = pattern(67 * 5 * 4);
    let tiny = pattern(33 * 2 * 4);
    let source = PreparedUpload::rgba8_mips(
        vec![
            Rgba8UploadMip {
                width: 67,
                height: 5,
                pixels: pixels.clone(),
            },
            Rgba8UploadMip {
                width: 33,
                height: 2,
                pixels: tiny.clone(),
            },
        ],
        true,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
    )
    .unwrap();
    let handle = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source,
            UploadPriority::Visible,
        )
        .unwrap();
    let mut transferred = 0;
    for _ in 0..64 {
        let report = scheduler.pump(64).unwrap();
        assert!(report.staging_bytes <= 64);
        transferred += report.payload_bytes;
        wait(&domain);
        if handle.ready().is_some() {
            break;
        }
    }
    assert_eq!(transferred, pixels.len() as u64 + tiny.len() as u64);
    let ready = handle.ready().unwrap();
    for (level, width, height, expected) in [(0, 67_u32, 5, pixels), (1, 33, 2, tiny)] {
        let stride = (width * 4).div_ceil(256) * 256;
        let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("tiled upload readback"),
            size: u64::from(stride * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: ready.resource.texture().unwrap(),
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        domain.queue().submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                sender.send(result).unwrap();
            });
        wait(&domain);
        receiver.recv().unwrap().unwrap();
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped");
        let actual: Vec<u8> = mapped
            .chunks_exact(stride as usize)
            .flat_map(|row| row[..width as usize * 4].iter().copied())
            .collect();
        assert_eq!(actual.as_slice(), expected.as_ref());
        drop(mapped);
        buffer.unmap();
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn cancellation_close_and_failed_destination_admission_release_exactly() {
    let domain = context(Default::default());
    let scheduler = UploadScheduler::new(&domain, Default::default()).unwrap();
    let consumer = domain
        .budget()
        .register_consumer(
            ConsumerKind::Scene,
            ConsumerBudgetLimits {
                max_working_set_bytes: 4096,
                max_resources: 8,
            },
        )
        .unwrap();
    let source = PreparedUpload::buffer(
        pattern(4096),
        wgpu::BufferUsages::COPY_SRC,
        ResourceClass::Geometry,
    )
    .unwrap();
    let handle = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source.clone(),
            UploadPriority::Visible,
        )
        .unwrap();
    let other = PreparedUpload::buffer(
        vec![255; 4096].into(),
        wgpu::BufferUsages::COPY_SRC,
        ResourceClass::Geometry,
    )
    .unwrap();
    assert!(matches!(
        scheduler.enqueue(
            &consumer,
            other.physical_key(),
            other,
            UploadPriority::Visible
        ),
        Err(UploadError::Resources(
            ResourceBudgetError::ConsumerBudgetExceeded
        ))
    ));
    assert_eq!(domain.budget().stats().physical_bytes, 4096);
    scheduler.pump(64).unwrap();
    let mut manual = domain.new_frame().unwrap();
    let lease = lock(&handle.request.state).as_ref().unwrap().lease.clone();
    manual.retain_resource(&lease).unwrap();
    drop(lease);
    let receipt = manual.submit().unwrap();
    scheduler.cancel(&handle).unwrap();
    assert_eq!(handle.status(), UploadStatus::Cancelled);
    wait(&domain);
    scheduler.collect_completed();
    assert_eq!(consumer.stats().working_set_bytes, 4096);
    assert_eq!(domain.budget().stats().physical_bytes, 4096);
    receipt.complete();
    assert_eq!(domain.budget().stats().physical_bytes, 0);
    assert_eq!(consumer.stats().working_set_bytes, 0);
    let queued = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source,
            UploadPriority::Background,
        )
        .unwrap();
    scheduler.close();
    assert_eq!(queued.status(), UploadStatus::Cancelled);
    assert_eq!(domain.budget().stats().physical_bytes, 0);
    assert!(matches!(scheduler.pump(64), Err(UploadError::Closed)));
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn aging_serves_background_under_continuous_critical_work() {
    let domain = context(Default::default());
    let scheduler = UploadScheduler::new(
        &domain,
        UploadLimits {
            max_chunks_per_pump: 1,
            aging_pumps: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let consumer = domain
        .budget()
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let source = PreparedUpload::buffer(
        pattern(4096),
        wgpu::BufferUsages::COPY_SRC,
        ResourceClass::Geometry,
    )
    .unwrap();
    let background = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source,
            UploadPriority::Background,
        )
        .unwrap();
    let mut critical = Vec::new();
    let mut served = false;
    for n in 0..24 {
        let source = PreparedUpload::buffer(
            vec![n as u8; 64].into(),
            wgpu::BufferUsages::COPY_SRC,
            ResourceClass::Geometry,
        )
        .unwrap();
        critical.push(
            scheduler
                .enqueue(
                    &consumer,
                    source.physical_key(),
                    source,
                    UploadPriority::Critical,
                )
                .unwrap(),
        );
        assert!(scheduler.pump(64).unwrap().staging_bytes <= 64);
        wait(&domain);
        if matches!(
            background.status(),
            UploadStatus::Uploading { .. } | UploadStatus::Ready
        ) {
            served = true;
            break;
        }
    }
    assert!(
        served,
        "background must acquire service even with critical requests every pump"
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a native GPU"]
fn staging_admission_denial_does_not_advance_or_publish_destination() {
    let domain = context(super::super::resource_budget::DeviceBudgetLimits {
        max_physical_bytes: 4096,
        ..Default::default()
    });
    let scheduler = UploadScheduler::new(&domain, Default::default()).unwrap();
    let consumer = domain
        .budget()
        .register_consumer(ConsumerKind::Scene, Default::default())
        .unwrap();
    let source = PreparedUpload::buffer(
        pattern(4096),
        wgpu::BufferUsages::COPY_SRC,
        ResourceClass::Geometry,
    )
    .unwrap();
    let handle = scheduler
        .enqueue(
            &consumer,
            source.physical_key(),
            source,
            UploadPriority::Visible,
        )
        .unwrap();
    let disabled = scheduler.pump(0).unwrap();
    assert_eq!(disabled.staging_bytes, 0);
    assert_eq!(disabled.pending_jobs, 1);
    let report = scheduler.pump(64).unwrap();
    assert_eq!(report.staging_bytes, 0);
    assert_eq!(report.chunks, 0);
    assert_eq!(
        report.blocked,
        Some(UploadError::Resources(
            ResourceBudgetError::DeviceBudgetExceeded
        ))
    );
    assert_eq!(handle.status(), UploadStatus::Queued { total_bytes: 4096 });
    assert!(handle.ready().is_none());
    assert_eq!(domain.budget().stats().physical_bytes, 4096);
    scheduler.close();
    assert_eq!(domain.budget().stats().physical_bytes, 0);
}
