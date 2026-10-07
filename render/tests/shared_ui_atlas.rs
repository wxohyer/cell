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
        .expect("shared atlas GPU regression requires an offscreen adapter");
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
        label: Some("shared atlas regression output"),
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
fn two_gpu_renderers_receive_shared_font_and_image_updates() {
    let ctx = pollster::block_on(context());
    let font = FontAtlas::default_shared();
    let images = UiTextureAtlas::default_shared();
    font.borrow_mut().layout_text("A", 18.0, Vec2::ZERO, None);
    let mut first = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut second = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    for renderer in [&mut first, &mut second] {
        renderer.update_viewport(&ctx, 128, 64);
        renderer.update_font_atlas(&ctx, &font);
        renderer.update_image_atlas(&ctx, &images);
    }
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
    let dimensions = font.borrow().texture_dimensions();
    let handle = images.borrow_mut().insert_rgba8(1, 1, &[255, 0, 0, 255]);
    let mesh = {
        let mut font = font.borrow_mut();
        let images = images.borrow();
        let mut renderer = Renderer::new(&mut font, Some(&images));
        renderer.draw_text(Vec2::new(4.0, 4.0), "B中", Color32::white(), 18.0, None);
        let image = renderer.image_info(handle).unwrap();
        renderer.draw_image_quad(
            Rect::from_min_max(Vec2::new(80.0, 4.0), Vec2::new(112.0, 36.0)),
            image.uv_min,
            image.uv_max,
            Color32::white(),
        );
        renderer.into_mesh()
    };
    assert_eq!(
        font.borrow().texture_dimensions(),
        dimensions,
        "must exercise a pixel update without texture recreation"
    );
    let mut rendered = Vec::new();
    for renderer in [&mut first, &mut second] {
        renderer.begin_frame();
        renderer.update_font_atlas(&ctx, &font);
        renderer.update_image_atlas(&ctx, &images);
        renderer.upload_mesh(&ctx, &mesh);
        assert!(renderer.resource_error().is_none());
        // Readback retires this renderer's tracked upload/presentation frames before
        // the next consumer is prepared; a real host also advances the queue here.
        rendered.push(pixels(&ctx, renderer));
    }
    let first_pixels = &rendered[0];
    let second_pixels = &rendered[1];
    assert!(
        first_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 200 && p[1] > 200 && p[2] > 200),
        "text must be visible"
    );
    assert!(
        first_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 200 && p[1] < 20 && p[2] < 20),
        "image must be visible"
    );
    assert!(
        first_pixels == second_pixels,
        "shared atlas consumers rendered different pixels"
    );
    for renderer in [&mut first, &mut second] {
        renderer.begin_frame();
        renderer.update_font_atlas(&ctx, &font);
        renderer.update_image_atlas(&ctx, &images);
        renderer.render_to_view(
            &ctx,
            &ctx.device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: 128,
                        height: 64,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default()),
            wgpu::Color::BLACK,
        );
        assert_eq!(
            renderer.current_frame_stats(false).atlas_upload_bytes,
            0,
            "unchanged atlas must not upload again"
        );
    }
}
