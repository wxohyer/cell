#![cfg(not(target_arch = "wasm32"))]

use eui::{FontAtlas, Renderer, UiTextureAtlas};
use math::{Color32, Rect, Vec2};
use render::{RenderContext, UiMeshRenderer};
use std::{sync::Arc, time::Duration};

async fn context() -> RenderContext<'static> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("vector composition regression requires an offscreen adapter");
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    RenderContext::new(instance, device, queue, None, None)
}

fn pixels(ctx: &RenderContext, renderer: &UiMeshRenderer) -> Vec<u8> {
    let size = wgpu::Extent3d {
        width: 128,
        height: 64,
        depth_or_array_layers: 1,
    };
    let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("vector composition regression output"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    renderer.render_to_view(
        ctx,
        &texture.create_view(&Default::default()),
        wgpu::Color::BLACK,
    );
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 128 * 64 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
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
                bytes_per_row: Some(128 * 4),
                rows_per_image: Some(64),
            },
        },
        size,
    );
    ctx.queue().submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(1)).unwrap().unwrap();
    let pixels = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    pixels
}

#[test]
fn vector_composition_preserves_alpha_order_and_reuses_geometry() {
    let ctx = pollster::block_on(context());
    let font = FontAtlas::default_shared();
    let images = UiTextureAtlas::default_shared();
    let doc = cell_graphics::svg::SvgDocument::parse(br##"<svg viewBox="0 0 16 16"><path d="M0 0H16V16H0Z" fill="#ff0000" fill-opacity="0.5"/></svg>"##,65536).unwrap();
    let geometry = Arc::new(doc.tessellate(0.1, false).unwrap());
    let green: Arc<[u8]> = vec![0, 255, 0, 128].into();
    let mut gpu = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    gpu.update_viewport(&ctx, 128, 64);
    gpu.update_font_atlas(&ctx, &font);
    gpu.update_image_atlas(&ctx, &images);
    let mesh = {
        let mut font = font.borrow_mut();
        let images = images.borrow();
        let mut r = Renderer::new(&mut font, Some(&images));
        r.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(128., 64.)),
            Some(Color32::from_rgb(0, 0, 255)),
            None,
        );
        r.draw_vector(
            &geometry,
            Rect::from_min_max(Vec2::new(8., 8.), Vec2::new(40., 40.)),
            Color32::white(),
        );
        r.draw_raster(
            &green,
            1,
            1,
            Rect::from_min_max(Vec2::new(48., 8.), Vec2::new(80., 40.)),
            Color32::white(),
        );
        r.draw_vector(
            &geometry,
            Rect::from_min_max(Vec2::new(64., 8.), Vec2::new(96., 40.)),
            Color32::white(),
        );
        r.draw_raster(
            &green,
            1,
            1,
            Rect::from_min_max(Vec2::new(88., 8.), Vec2::new(120., 40.)),
            Color32::white(),
        );
        r.draw_rect(
            Rect::from_min_max(Vec2::new(24., 8.), Vec2::new(32., 40.)),
            Some(Color32::from_rgb(0, 255, 0)),
            None,
        );
        r.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh);
    assert!(gpu.vector_errors().is_empty(), "{:?}", gpu.vector_errors());
    let image = pixels(&ctx, &gpu);
    let at = |x: usize, y: usize| &image[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
    let mixed = at(16, 16);
    assert!((i32::from(mixed[0]) - 188).abs() < 4, "{mixed:?}");
    assert!(
        mixed[1] < 3 && (i32::from(mixed[2]) - 187).abs() < 4,
        "{mixed:?}"
    );
    assert_eq!(at(28, 16), [0, 255, 0, 255]);
    assert_pixel_near(at(56, 16), [0, 188, 187, 255]);
    assert_pixel_near(at(72, 16), [188, 137, 137, 255]);
    assert_pixel_near(at(92, 16), [137, 188, 137, 255]);
    let first = gpu.vector_stats();
    assert_eq!(
        first.vector_preparations, 1,
        "same vector source and size share resolve"
    );
    assert_eq!(
        first.raster_uploads, 1,
        "same raster source shares upload across ordered draws"
    );
    gpu.upload_mesh(&ctx, &mesh);
    let second = gpu.vector_stats();
    assert_eq!(first.vector_preparations, second.vector_preparations);
    assert_eq!(first.geometry_upload_bytes, second.geometry_upload_bytes);
    assert_eq!(first.raster_upload_bytes, second.raster_upload_bytes);
    assert_eq!(pixels(&ctx, &gpu), image);
    gpu.upload_mesh(&ctx, &cell_graphics::UiMesh::default());
    assert_eq!(gpu.vector_stats().vector_bytes, 0);
    assert_eq!(gpu.vector_stats().geometry_bytes, 0);
    assert_eq!(gpu.vector_stats().raster_bytes, 0);
    assert_eq!(gpu.vector_stats().retained_source_bytes, 0);
}

fn assert_pixel_near(actual: &[u8], expected: [u8; 4]) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(&a, e)| a.abs_diff(e) <= 4),
        "actual {actual:?}, expected {expected:?}"
    );
}

#[test]
fn transparent_raster_edges_filter_premultiplied_and_apply_tint_alpha_once() {
    let ctx = pollster::block_on(context());
    let font = FontAtlas::default_shared();
    let images = UiTextureAtlas::default_shared();
    // Transparent green is deliberately nonzero RGB. It must contribute no
    // green fringe while interpolating beside the opaque red texel.
    let source: Arc<[u8]> = vec![255, 0, 0, 255, 0, 255, 0, 0].into();
    let mut gpu = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    gpu.update_viewport(&ctx, 128, 64);
    gpu.update_font_atlas(&ctx, &font);
    gpu.update_image_atlas(&ctx, &images);
    let mesh = {
        let mut font = font.borrow_mut();
        let images = images.borrow();
        let mut r = Renderer::new(&mut font, Some(&images));
        r.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(128., 64.)),
            Some(Color32::from_rgb(0, 0, 255)),
            None,
        );
        r.draw_raster(
            &source,
            2,
            1,
            Rect::from_min_max(Vec2::new(8., 0.), Vec2::new(120., 32.)),
            Color32::white(),
        );
        r.draw_raster(
            &source,
            2,
            1,
            Rect::from_min_max(Vec2::new(8., 32.), Vec2::new(120., 64.)),
            Color32::from_rgba_unmultiplied(255, 255, 255, 128),
        );
        r.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh);
    assert!(gpu.vector_errors().is_empty(), "{:?}", gpu.vector_errors());
    let image = pixels(&ctx, &gpu);
    let at = |x: usize, y: usize| &image[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
    assert_pixel_near(at(16, 16), [255, 0, 0, 255]);
    assert_pixel_near(at(112, 16), [0, 0, 255, 255]);
    assert_pixel_near(at(63, 16), [189, 0, 186, 255]);
    assert_pixel_near(at(16, 48), [188, 0, 187, 255]);
    assert_pixel_near(at(63, 48), [138, 0, 224, 255]);
    assert!(
        image.as_chunks::<4>().0.iter().all(|pixel| pixel[1] <= 1),
        "fully transparent green must never contaminate the filtered image"
    );
    let first = gpu.vector_stats();
    assert_eq!(first.vector_preparations, 0);
    assert_eq!(first.raster_uploads, 1);
    gpu.upload_mesh(&ctx, &mesh);
    assert_eq!(
        gpu.vector_stats().raster_upload_bytes,
        first.raster_upload_bytes
    );
    assert_eq!(pixels(&ctx, &gpu), image);
}

#[test]
fn sdf_fusion_has_a_connected_smooth_min_neck_and_soft_edge() {
    let ctx = pollster::block_on(context());
    let font = FontAtlas::default_shared();
    let images = UiTextureAtlas::default_shared();
    let mut gpu = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    gpu.update_viewport(&ctx, 128, 64);
    gpu.update_font_atlas(&ctx, &font);
    gpu.update_image_atlas(&ctx, &images);
    let mesh = {
        let mut font = font.borrow_mut();
        let images = images.borrow();
        let mut r = Renderer::new(&mut font, Some(&images));
        r.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(128., 64.)),
            Some(Color32::from_rgb(8, 10, 16)),
            None,
        );
        r.draw_sdf_fusion(
            Vec2::new(48., 32.),
            Vec2::new(72., 32.),
            11.,
            11.,
            18.,
            Color32::white(),
        );
        r.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh);
    let image = pixels(&ctx, &gpu);
    let at = |x: usize, y: usize| &image[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
    assert!(
        at(60, 32)[0] > 180,
        "fusion neck should be filled: {:?}",
        at(64, 32)
    );
    assert!(
        at(64, 8)[0] < 20,
        "outside SDF should stay background: {:?}",
        at(64, 8)
    );
    assert!(
        at(60, 24)[0] > at(60, 18)[0],
        "SDF edge should transition smoothly: {:?} {:?}",
        at(60, 24),
        at(60, 18)
    );
}

#[test]
fn sdf_fusion_has_a_bright_rim_and_a_bounded_outer_glow() {
    let ctx = pollster::block_on(context());
    let font = FontAtlas::default_shared();
    let images = UiTextureAtlas::default_shared();
    let mut gpu = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    gpu.update_viewport(&ctx, 128, 64);
    gpu.update_font_atlas(&ctx, &font);
    gpu.update_image_atlas(&ctx, &images);
    let mesh = {
        let mut font = font.borrow_mut();
        let images = images.borrow();
        let mut r = Renderer::new(&mut font, Some(&images));
        r.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(128., 64.)),
            Some(Color32::from_rgb(8, 10, 16)),
            None,
        );
        r.draw_sdf_fusion(
            Vec2::new(48., 32.),
            Vec2::new(72., 32.),
            11.,
            11.,
            18.,
            Color32::from_rgb(43, 140, 238),
        );
        r.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh);
    let image = pixels(&ctx, &gpu);
    let red = |x: usize, y: usize| image[(y * 128 + x) * 4];
    let center = red(60, 32);
    let edge = (19..=26).map(|y| red(60, y)).max().unwrap();
    assert!(
        edge > center.saturating_add(30),
        "rim must be brighter than the blue interior: center={center}, edge={edge}"
    );
    assert!(
        red(60, 17) > red(60, 8),
        "outer glow must remain visible beyond the SDF edge"
    );
    assert!(
        red(60, 8) < 20,
        "glow must fall back to the background within its bounds"
    );
}
