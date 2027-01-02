use super::*;
use math::{Rect, Vec2};
use std::time::Duration;

#[test]
fn viewport_translation_requires_finite_positive_dimensions() {
    assert!(valid_viewport_translation(
        Vec2::new(128.5, 96.25),
        Vec2::new(-400., 0.25)
    ));
    for size in [
        Vec2::ZERO,
        Vec2::new(-1., 10.),
        Vec2::splat(f32::INFINITY),
        Vec2::splat(f32::NAN),
    ] {
        assert!(!valid_viewport_translation(size, Vec2::ZERO));
    }
    for translation in [Vec2::splat(f32::INFINITY), Vec2::splat(f32::NAN)] {
        assert!(!valid_viewport_translation(Vec2::splat(100.), translation));
    }
}

const WIDTH: u32 = 256;
const HEIGHT: u32 = 192;
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

async fn read_pixels(ctx: &RenderContext<'_>, gpu: &UiMeshRenderer) -> Vec<u8> {
    let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let extent = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let target = ctx.device().create_texture(&TextureDescriptor {
        label: Some("retained translation pixels"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("retained translation readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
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
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: Some(HEIGHT),
            },
        },
        extent,
    );
    ctx.queue().submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    let result = readback
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    readback.unmap();
    assert!(validation.pop().await.is_none());
    result
}

#[test]
#[ignore = "requires GPU: retained source geometry, clips and glyphs must match CPU translation"]
fn retained_gpu_translation_matches_cpu_without_reuploading_vertices() {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let ctx = RenderContext::new(instance, device, queue, None, None);
        let font = eui::FontAtlas::default_shared();
        font.borrow_mut().set_scale_factor(2.);
        let source = {
            let mut font = font.borrow_mut();
            eui::Renderer::new(&mut font, None).capture_unclipped(|r| {
                r.draw_rect(
                    Rect::from_min_max(Vec2::splat(20.), Vec2::splat(40.)),
                    Some(Color32::from_rgb(240, 90, 40)),
                    None,
                );
                r.push_clip(Rect::from_min_max(
                    Vec2::new(164., 16.),
                    Vec2::new(224., 80.),
                ));
                r.draw_rounded_rect_with_shadow(
                    Rect::from_min_max(Vec2::new(160., 20.), Vec2::new(228., 72.)),
                    6.,
                    Some(Color32::from_rgba_unmultiplied(40, 120, 210, 192)),
                    None,
                    Some(eui::Shadow {
                        offset: Vec2::new(0., 3.),
                        spread: 1.,
                        blur: 6.,
                        color: Color32::from_rgba_unmultiplied(100, 180, 240, 80),
                    }),
                );
                r.draw_text(Vec2::new(166., 32.), "Pan 200", Color32::white(), 12., None);
            })
        };
        assert!(!source.glyphs.is_empty());
        let mut retained = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        retained.update_font_atlas(&ctx, &font);
        retained.upload_mesh(&ctx, &source);
        let vertices = retained.uploaded_vertices.clone();
        let indices = retained.uploaded_indices.clone();
        let logical_size = Vec2::new(128., 96.);
        let viewport = Rect::from_min_max(Vec2::ZERO, logical_size);
        for delta in [Vec2::ZERO, Vec2::new(-144., 4.), Vec2::new(-200., -16.)] {
            assert!(retained.update_viewport_translated(&ctx, logical_size, delta));
            let expected_mesh = {
                let mut font = font.borrow_mut();
                let mut r = eui::Renderer::new(&mut font, None);
                r.draw_mesh_translated_clipped(&source, viewport, delta)
                    .unwrap();
                r.into_mesh()
            };
            let mut expected = UiMeshRenderer::new_with_format(&ctx, FORMAT);
            expected.update_viewport(&ctx, 128, 96);
            expected.update_font_atlas(&ctx, &font);
            expected.upload_mesh(&ctx, &expected_mesh);
            let actual_pixels = read_pixels(&ctx, &retained).await;
            let expected_pixels = read_pixels(&ctx, &expected).await;
            let differences = actual_pixels
                .iter()
                .zip(&expected_pixels)
                .filter(|(a, b)| a.abs_diff(**b) > 1)
                .count();
            assert!(
                differences < 20,
                "translation {delta:?}: {differences} differing channels"
            );
            assert!(
                actual_pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|rgba| rgba[0] > 20 || rgba[1] > 20),
                "empty pixel comparison"
            );
            assert!(
                retained.uploaded_vertices == vertices,
                "pan must not rewrite source vertices"
            );
            assert_eq!(retained.uploaded_indices, indices);
        }
        let previous_size = retained.logical_size;
        let previous_translation = retained.translation;
        assert!(!retained.update_viewport_translated(&ctx, Vec2::ZERO, Vec2::splat(f32::NAN)));
        assert_eq!(retained.logical_size, previous_size);
        assert_eq!(retained.translation, previous_translation);
        retained.update_viewport(&ctx, 128, 96);
        assert_eq!(
            retained.translation,
            Vec2::ZERO,
            "legacy viewport API must reset translation"
        );
    });
}

#[test]
#[ignore = "requires GPU: wireframe and overlay debug modes must render without validation errors"]
fn wireframe_and_overlay_debug_modes_render_without_validation_errors() {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let required_features = adapter.features() & wgpu::Features::POLYGON_MODE_LINE;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features,
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let ctx = RenderContext::new(instance, device, queue, None, None);
        let font = eui::FontAtlas::default_shared();
        let mesh = {
            let mut font = font.borrow_mut();
            let mut r = eui::Renderer::new(&mut font, None);
            r.draw_rect(
                Rect::from_min_max(Vec2::new(16.0, 16.0), Vec2::new(112.0, 80.0)),
                Some(Color32::from_rgb(64, 140, 220)),
                None,
            );
            r.into_mesh()
        };

        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        renderer.update_font_atlas(&ctx, &font);
        renderer.upload_mesh(&ctx, &mesh);

        // Test both Wireframe and Overlay on the active adapter capability (Line or Fill).
        for mode in [UiDebugMode::Wireframe, UiDebugMode::Overlay] {
            let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
            renderer
                .try_set_debug_mode(mode)
                .expect("debug mode resources should initialize");
            let pixels = read_pixels(&ctx, &renderer).await;
            assert!(
                validation.pop().await.is_none(),
                "GPU validation error in debug mode {mode:?}"
            );
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0),
                "expected visible pixels in debug mode {mode:?}"
            );
        }

        // Also explicitly exercise the fallback OverlayResources shader path (wireframe_supported = false).
        renderer.wireframe_supported = false;
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        renderer
            .try_set_debug_mode(UiDebugMode::Overlay)
            .expect("fallback overlay resources should initialize");
        let pixels = read_pixels(&ctx, &renderer).await;
        assert!(
            validation.pop().await.is_none(),
            "GPU validation error in fallback overlay mode"
        );
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0),
            "expected visible pixels in fallback overlay mode"
        );
    });
}
