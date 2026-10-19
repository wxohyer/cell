//! Real GPU regressions for demand-created debug resources. Run explicitly; not CPU mocks.
use super::*;
use crate::core::{device_resources::DeviceResources, resource_budget::DeviceBudgetLimits};
use math::Rect;
use std::time::Duration;

const SIZE: u32 = 64;
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

async fn context(lines: bool) -> Option<RenderContext<'static>> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("debug lazy regression requires a real GPU adapter");
    if lines
        && !adapter
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE)
    {
        eprintln!(
            "POLYGON_MODE_LINE unavailable on {:?}; supported-line branch not tested",
            adapter.get_info()
        );
        return None;
    }
    eprintln!("debug lazy GPU {:?}, lines={lines}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_features: if lines {
                wgpu::Features::POLYGON_MODE_LINE
            } else {
                wgpu::Features::empty()
            },
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    let domain = DeviceResources::new(instance, device, queue, DeviceBudgetLimits::default());
    Some(RenderContext::from_device_resources(domain, None, None))
}

fn mesh() -> UiMesh {
    let mut font = eui::FontAtlas::with_manager(eui::FontManager::empty());
    let mut painter = eui::Renderer::new(&mut font, None);
    painter.draw_rect(
        Rect::from_min_max(Vec2::splat(8.), Vec2::splat(40.)),
        Some(Color32::from_rgb(255, 0, 0)),
        None,
    );
    painter.into_mesh()
}

fn drain(ctx: &RenderContext<'_>) {
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
}

async fn pixels(ctx: &RenderContext<'_>, gpu: &UiMeshRenderer) -> Vec<u8> {
    let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let extent = wgpu::Extent3d {
        width: SIZE,
        height: SIZE,
        depth_or_array_layers: 1,
    };
    let target = ctx.device().create_texture(&TextureDescriptor {
        label: Some("debug lazy pixels"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("debug lazy readback"),
        size: u64::from(SIZE * SIZE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    gpu.encode_to_view_with_grid(
        &mut encoder,
        &target.create_view(&Default::default()),
        Color::BLACK,
        None,
    );
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 4),
                rows_per_image: Some(SIZE),
            },
        },
        extent,
    );
    let mut pins = ctx.device_resources().new_frame().unwrap();
    gpu.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    drain(ctx);
    receive
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    let result = readback.slice(..).get_mapped_range().unwrap().to_vec();
    readback.unmap();
    assert!(validation.pop().await.is_none());
    result
}

fn pixel(bytes: &[u8], x: u32, y: u32) -> &[u8] {
    let start = ((y * SIZE + x) * 4) as usize;
    &bytes[start..start + 4]
}

fn bounds(bytes: &[u8]) -> (u32, u32, u32, u32) {
    let mut result = (SIZE, SIZE, 0, 0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            if pixel(bytes, x, y)[..3].iter().any(|value| *value != 0) {
                result.0 = result.0.min(x);
                result.1 = result.1.min(y);
                result.2 = result.2.max(x);
                result.3 = result.3.max(y);
            }
        }
    }
    assert!(
        result.0 <= result.2 && result.1 <= result.3,
        "no debug pixels were rendered"
    );
    result
}

#[test]
#[ignore = "requires GPU: actual Normal/Wireframe/Overlay pixels and first-use viewport"]
fn normal_ctor_defers_debug_and_mode_switches_reuse_pipelines_and_retained_mesh() {
    pollster::block_on(async {
        for lines in [false, true] {
            let Some(ctx) = context(lines).await else {
                continue;
            };
            let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
            let mut gpu = UiMeshRenderer::try_new_with_format(&ctx, FORMAT).unwrap();
            assert!(gpu.debug_wireframe.is_none() && gpu.debug_overlay.is_none());
            assert_eq!(gpu.debug_creations, (0, 0));
            assert!(gpu.update_viewport_translated(
                &ctx,
                Vec2::splat(SIZE as f32),
                Vec2::new(6., 4.)
            ));
            let source = mesh();
            gpu.try_upload_mesh(&ctx, &source).unwrap();
            let vertices = gpu.uploaded_vertices.clone();
            let indices = gpu.uploaded_indices.clone();
            let normal = pixels(&ctx, &gpu).await;
            assert_eq!(pixel(&normal, 20, 18), [255, 0, 0, 255]);
            assert_eq!(pixel(&normal, 9, 9), [0, 0, 0, 255]);
            assert_eq!(gpu.debug_creations, (0, 0));

            gpu.begin_frame();
            gpu.try_set_debug_mode(UiDebugMode::Wireframe).unwrap();
            assert_eq!(gpu.debug_creations, (1, 0));
            let wire = pixels(&ctx, &gpu).await;
            assert_ne!(wire, normal);
            let area = bounds(&wire);
            assert!(
                area.0 >= 13 && area.1 >= 11 && area.2 <= 46 && area.3 <= 44,
                "first debug use ignored latest viewport/translation: {area:?}"
            );
            assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
            gpu.try_set_debug_mode(UiDebugMode::Overlay).unwrap();
            let expected_creations = if lines { (1, 0) } else { (1, 1) };
            assert_eq!(gpu.debug_creations, expected_creations);
            let overlay = pixels(&ctx, &gpu).await;
            assert_ne!(overlay, normal);
            for (mode, expected) in [
                (UiDebugMode::Normal, &normal),
                (UiDebugMode::Wireframe, &wire),
                (UiDebugMode::Overlay, &overlay),
            ] {
                gpu.try_set_debug_mode(mode).unwrap();
                assert_eq!(&pixels(&ctx, &gpu).await, expected);
            }
            assert_eq!(gpu.debug_creations, expected_creations);
            assert!(gpu.uploaded_vertices == vertices && gpu.uploaded_indices == indices);

            assert!(gpu.update_viewport_translated(
                &ctx,
                Vec2::splat(SIZE as f32),
                Vec2::new(-3., 2.)
            ));
            gpu.try_set_debug_mode(UiDebugMode::Wireframe).unwrap();
            let moved = pixels(&ctx, &gpu).await;
            let area = bounds(&moved);
            assert!(
                area.0 >= 4 && area.1 >= 9 && area.2 <= 38 && area.3 <= 42,
                "reused debug uniforms did not follow viewport: {area:?}"
            );
            assert_eq!(gpu.debug_creations, expected_creations);
            assert!(validation.pop().await.is_none());
        }
    });
}

#[test]
#[ignore = "requires GPU: debug admission rejects atomically, retries, and isolates a rebuilt device"]
fn rejected_first_use_keeps_previous_mode_and_pixels_then_recovers_after_real_release() {
    pollster::block_on(async {
        let ctx = context(false).await.unwrap();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let consumer = ctx
            .device_resources()
            .budget()
            .register_consumer(
                ConsumerKind::Workbench,
                ConsumerBudgetLimits {
                    max_working_set_bytes: 4096,
                    ..Default::default()
                },
            )
            .unwrap();
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer.clone()).unwrap();
        let mut gpu = UiMeshRenderer::with_consumer(&ctx, FORMAT, consumer.clone()).unwrap();
        assert!(gpu.update_viewport_translated(&ctx, Vec2::splat(SIZE as f32), Vec2::ZERO));
        gpu.try_upload_mesh(&ctx, &mesh()).unwrap();
        let old = pixels(&ctx, &gpu).await;
        let blocked = scope
            .allocate(
                ResourceClass::Other,
                consumer.limits().max_working_set_bytes - consumer.stats().working_set_bytes,
            )
            .unwrap();
        assert_eq!(
            gpu.try_set_debug_mode(UiDebugMode::Wireframe),
            Err(ResourceBudgetError::ConsumerBudgetExceeded)
        );
        assert_eq!(gpu.debug_mode(), UiDebugMode::Normal);
        assert!(gpu.debug_wireframe.is_none() && gpu.debug_overlay.is_none());
        assert_eq!(gpu.debug_creations, (0, 0));
        assert_eq!(pixels(&ctx, &gpu).await, old);
        drop(blocked);
        gpu.try_set_debug_mode(UiDebugMode::Wireframe).unwrap();
        assert_ne!(pixels(&ctx, &gpu).await, old);
        assert_eq!(gpu.debug_creations, (1, 0));
        assert!(validation.pop().await.is_none());

        ctx.device_resources().budget().invalidate();
        assert_eq!(
            gpu.try_set_debug_mode(UiDebugMode::Overlay),
            Err(ResourceBudgetError::DeviceLost)
        );
        assert_eq!(gpu.debug_mode(), UiDebugMode::Wireframe);
        assert!(gpu.debug_overlay.is_none());
        let rebuilt = context(false).await.unwrap();
        let mut replacement = UiMeshRenderer::try_new_with_format(&rebuilt, FORMAT).unwrap();
        assert_eq!(replacement.debug_creations, (0, 0));
        replacement
            .try_set_debug_mode(UiDebugMode::Overlay)
            .unwrap();
        assert_eq!(replacement.debug_creations, (0, 1));
    });
}

#[test]
#[ignore = "requires GPU: first debug creation must not submit or prematurely retire busy frames"]
fn first_use_at_full_queue_creates_mapped_uniforms_without_an_extra_submission() {
    pollster::block_on(async {
        let ctx = context(false).await.unwrap();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let domain = ctx.device_resources();
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Workbench, Default::default())
            .unwrap();
        let scope = UiResourceScope::new(domain.clone(), consumer).unwrap();
        let lease = scope.allocate(ResourceClass::Geometry, 4).unwrap();
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("debug lazy held busy buffer"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (send, receive) = std::sync::mpsc::channel();
        let limit = domain.budget().limits().max_inflight_frames;
        for _ in 0..limit {
            let mut pins = domain.new_frame().unwrap();
            pins.retain_resource(&lease).unwrap();
            let receipt = pins.submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&buffer, 0, None);
            ctx.queue().submit([encoder.finish()]);
            let send = send.clone();
            ctx.queue().on_submitted_work_done(move || {
                let _ = send.send(receipt);
            });
        }
        drop(lease);
        assert_eq!(domain.budget().stats().physical_bytes, 4);
        let mut gpu = UiMeshRenderer::try_new_with_format(&ctx, FORMAT).unwrap();
        assert_eq!(gpu.debug_creations, (0, 0));
        gpu.try_set_debug_mode(UiDebugMode::Overlay).unwrap();
        assert_eq!(gpu.debug_creations, (0, 1));
        assert_eq!(domain.budget().stats().submitted_frames, limit);
        drop(gpu);
        assert_eq!(domain.budget().stats().physical_bytes, 4);
        drain(&ctx);
        assert_eq!(domain.budget().stats().submitted_frames, limit);
        for _ in 0..limit {
            assert!(
                receive
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .complete()
            );
        }
        assert_eq!(domain.budget().stats().physical_bytes, 0);
        assert_eq!(domain.budget().stats().submitted_frames, 0);
        assert!(validation.pop().await.is_none());
    });
}
