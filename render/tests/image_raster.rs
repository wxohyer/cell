//! Real RGBA preview/thumbnail regressions; native and WebGPU run identical bodies.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_graphics::{UiMesh, svg::VectorGeometry};
use eui::{FontAtlas, Renderer, UiTextureAtlas};
use math::{Color32, Rect, Vec2};
use render::{
    RenderContext, UiMeshRenderer,
    ui::vector::{VectorGpuError, VectorRenderer},
};
use std::sync::Arc;

const WIDTH: u32 = 512;
const HEIGHT: u32 = 384;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

async fn context() -> RenderContext<'static> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("image-raster regression requires an actual GPU adapter");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("image-raster GPU: {:?}", adapter.get_info());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("image-raster GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("image-raster regression requires a real GPU device");
    RenderContext::new(instance, device, queue, None, None)
}

fn renderer(ctx: &RenderContext<'_>) -> UiMeshRenderer {
    let mut gpu = UiMeshRenderer::new_with_format(ctx, FORMAT);
    gpu.update_viewport(ctx, WIDTH, HEIGHT);
    gpu.update_font_atlas(ctx, &FontAtlas::default_shared());
    gpu.update_image_atlas(ctx, &UiTextureAtlas::default_shared());
    gpu
}

fn backend(ctx: &RenderContext<'_>) -> VectorRenderer {
    let layout = ctx
        .device()
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image-raster test image layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
    let sampler = ctx.device().create_sampler(&Default::default());
    VectorRenderer::new(ctx, &layout, &sampler)
}

fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
    Rect::from_min_max(Vec2::new(min[0], min[1]), Vec2::new(max[0], max[1]))
}
fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Arc<[u8]> {
    rgba.repeat((width * height) as usize).into()
}
async fn compose(ctx: &RenderContext<'_>, gpu: &UiMeshRenderer) -> Vec<u8> {
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("image-raster pixel readback"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(WIDTH) * u64::from(HEIGHT) * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    gpu.encode_to_view_with_grid(
        &mut encoder,
        &texture.create_view(&Default::default()),
        wgpu::Color::BLACK,
        None,
    );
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
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: Some(HEIGHT),
            },
        },
        size,
    );
    ctx.queue().submit(Some(encoder.finish()));
    let (tx, rx) = flume::bounded(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .expect("image-raster GPU readback timed out");
    rx.recv_async()
        .await
        .expect("GPU map callback was dropped")
        .expect("GPU readback failed");
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped")
        .to_vec();
    buffer.unmap();
    bytes
}
fn at(bytes: &[u8], x: usize, y: usize) -> &[u8] {
    let offset = (y * WIDTH as usize + x) * 4;
    &bytes[offset..offset + 4]
}
fn near(actual: &[u8], expected: [u8; 4]) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(&a, b)| a.abs_diff(b) <= 3),
        "actual {actual:?}, expected {expected:?}"
    );
}
async fn no_validation_errors(scope: wgpu::ErrorScopeGuard) {
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn identical_geometry_returns_after_an_empty_frame_without_reupload() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    let mesh = {
        let mut font = FontAtlas::default();
        Renderer::new(&mut font, None).capture_unclipped(|renderer| {
            renderer.draw_rect(
                rect([16., 16.], [96., 96.]),
                Some(Color32::from_rgb(255, 0, 0)),
                None,
            );
        })
    };
    gpu.try_upload_mesh(&ctx, &mesh).unwrap();
    let first = gpu.current_frame_stats(false);
    assert!(first.vertices > 0 && first.indices > 0);
    near(at(&compose(&ctx, &gpu).await, 32, 32), [255, 0, 0, 255]);

    gpu.try_upload_mesh(&ctx, &UiMesh::default()).unwrap();
    assert_eq!(gpu.current_frame_stats(false).submitted_triangles, 0);
    near(at(&compose(&ctx, &gpu).await, 32, 32), [0, 0, 0, 255]);

    gpu.try_upload_mesh(&ctx, &mesh).unwrap();
    let restored = gpu.current_frame_stats(false);
    assert_eq!(
        restored.mesh_upload_bytes, 0,
        "unchanged GPU buffers stay resident"
    );
    assert_eq!(restored.vertices, first.vertices);
    assert_eq!(restored.indices, first.indices);
    assert_eq!(restored.submitted_triangles, first.submitted_triangles);
    near(at(&compose(&ctx, &gpu).await, 32, 32), [255, 0, 0, 255]);
    no_validation_errors(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn identical_geometry_returns_after_an_empty_frame_without_reupload_native() {
    pollster::block_on(identical_geometry_returns_after_an_empty_frame_without_reupload());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn polygon_and_mixed_corner_shadow_pixels_obey_the_current_ancestor_clip() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    for mixed_corners in [false, true] {
        for outside in [false, true] {
            let mut font = FontAtlas::default();
            let mut paint = Renderer::new(&mut font, None);
            let clip = rect([64., 64.], [104., 104.]);
            paint.push_clip(clip);
            let origin = if outside {
                Vec2::splat(200.)
            } else {
                Vec2::splat(84.)
            };
            let shadow = Some(eui::Shadow {
                offset: Vec2::ZERO,
                spread: 2.,
                blur: 6.,
                color: Color32::white(),
            });
            if mixed_corners {
                paint.draw_rounded_rect_with_shadow(
                    Rect::from_min_max(origin, origin + Vec2::splat(40.)),
                    math::CornerRadii {
                        top_left: 1.,
                        top_right: 3.,
                        bottom_right: 5.,
                        bottom_left: 7.,
                    },
                    None,
                    None,
                    shadow,
                );
            } else {
                paint.draw_polygon_with_shadow(
                    &[
                        origin,
                        origin + Vec2::new(40., 0.),
                        origin + Vec2::new(20., 40.),
                    ],
                    None,
                    None,
                    shadow,
                );
            }
            paint.pop_clip();
            assert_eq!(paint.clip_rect(), None);
            let mesh = paint.into_mesh();
            assert_eq!(
                mesh.is_empty(),
                outside,
                "fully clipped shadow has no mesh; a partial shadow still renders"
            );
            assert!(
                mesh.vertices
                    .iter()
                    .all(|vertex| (vertex.clip_min, vertex.clip_max) == (clip.min, clip.max))
            );
            gpu.try_upload_mesh(&ctx, &mesh).unwrap();
            let pixels = compose(&ctx, &gpu).await;
            near(
                at(&pixels, 92, 92),
                if outside {
                    [0, 0, 0, 255]
                } else {
                    [255, 255, 255, 255]
                },
            );
            // This point is inside the shadow silhouette but outside the ancestor clip.
            near(at(&pixels, 120, 90), [0, 0, 0, 255]);
            near(at(&pixels, 208, 208), [0, 0, 0, 255]);
            if outside {
                assert_eq!(gpu.current_frame_stats(false).submitted_triangles, 0);
                assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
            }
        }
    }
    no_validation_errors(scope).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn polygon_and_mixed_corner_shadow_pixels_obey_the_current_ancestor_clip_native() {
    pollster::block_on(polygon_and_mixed_corner_shadow_pixels_obey_the_current_ancestor_clip());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn large_preview_and_24_thumbnails_render_with_alpha_rotation_clip_and_reuse() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    let mut source = vec![0; 1536 * 768 * 4];
    for y in 0..768 {
        for x in 0..1536 {
            let rgba = match (x < 768, y < 384) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 128],
                // Deliberate hidden RGB: alpha must remain authoritative.
                (true, false) => [255, 0, 255, 0],
                (false, false) => [0, 0, 255, 255],
            };
            source[(y * 1536 + x) * 4..(y * 1536 + x) * 4 + 4].copy_from_slice(&rgba);
        }
    }
    let source: Arc<[u8]> = source.into();
    let colors: Vec<_> = (0..24)
        .map(|i| [32 + i * 7, 220 - i * 5, 40 + i * 8, 255])
        .collect();
    let thumbnails: Vec<_> = colors.iter().map(|&rgba| solid(160, 160, rgba)).collect();
    let mesh = {
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        paint.push_clip(rect([0., 0.], [WIDTH as f32, HEIGHT as f32]));
        // A distinct hidden source must not create a GPU texture or draw batch.
        paint.draw_raster(
            &solid(2, 2, [255, 0, 255, 255]),
            2,
            2,
            rect([600., 0.], [620., 20.]),
            Color32::white(),
        );
        paint.pop_clip();
        paint.push_clip(rect([32., 24.], [256., 136.]));
        paint.draw_raster(
            &source,
            1536,
            768,
            rect([16., 16.], [272., 144.]),
            Color32::white(),
        );
        paint.pop_clip();
        paint.push_clip(rect([352., 16.], [416., 160.]));
        paint.draw_raster_rotated(
            &source,
            1536,
            768,
            rect([304., 48.], [464., 128.]),
            Color32::white(),
            std::f32::consts::FRAC_PI_2,
        );
        paint.pop_clip();
        paint.draw_rect(rect([112., 48.], [144., 72.]), Some(Color32::white()), None);
        for (i, thumbnail) in thumbnails.iter().enumerate() {
            let x = 16. + (i % 8) as f32 * 60.;
            let y = 184. + (i / 8) as f32 * 64.;
            paint.draw_raster(
                thumbnail,
                160,
                160,
                rect([x, y], [x + 48., y + 48.]),
                Color32::white(),
            );
        }
        paint.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh);
    assert!(gpu.vector_errors().is_empty(), "{:?}", gpu.vector_errors());
    let pixels = compose(&ctx, &gpu).await;
    near(at(&pixels, 64, 48), [255, 0, 0, 255]);
    near(at(&pixels, 224, 48), [0, 188, 0, 255]);
    near(at(&pixels, 64, 112), [0, 0, 0, 255]);
    near(at(&pixels, 224, 112), [0, 0, 255, 255]);
    near(at(&pixels, 24, 48), [0, 0, 0, 255]);
    near(at(&pixels, 128, 60), [255, 255, 255, 255]);
    near(at(&pixels, 400, 48), [255, 0, 0, 255]);
    near(at(&pixels, 400, 128), [0, 188, 0, 255]);
    near(at(&pixels, 368, 48), [0, 0, 0, 255]);
    near(at(&pixels, 368, 128), [0, 0, 255, 255]);
    near(at(&pixels, 348, 48), [0, 0, 0, 255]);
    for (i, &rgba) in colors.iter().enumerate() {
        near(at(&pixels, 40 + (i % 8) * 60, 208 + (i / 8) * 64), rgba);
    }
    let first = gpu.vector_stats();
    assert_eq!(
        first.raster_uploads, 25,
        "rotated and unrotated preview share one source upload"
    );
    assert_eq!(
        first.raster_upload_bytes,
        1536 * 768 * 4 + 24 * 160 * 160 * 4
    );
    assert_eq!(first.vector_preparations, 0);
    gpu.upload_mesh(&ctx, &mesh);
    assert!(gpu.vector_errors().is_empty(), "{:?}", gpu.vector_errors());
    assert_eq!(gpu.vector_stats().raster_uploads, first.raster_uploads);
    assert_eq!(
        gpu.vector_stats().raster_upload_bytes,
        first.raster_upload_bytes
    );
    assert_eq!(compose(&ctx, &gpu).await, pixels);
    gpu.upload_mesh(&ctx, &UiMesh::default());
    assert_eq!(gpu.vector_stats().raster_bytes, 0);
    assert_eq!(gpu.vector_stats().retained_source_bytes, 0);
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn large_preview_and_24_thumbnails_render_with_alpha_rotation_clip_and_reuse_native() {
    pollster::block_on(large_preview_and_24_thumbnails_render_with_alpha_rotation_clip_and_reuse());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn invalid_images_are_diagnosed_without_hiding_accepted_or_later_images() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    let red = solid(1, 1, [255, 0, 0, 255]);
    let green = solid(1, 1, [0, 255, 0, 255]);
    let mesh = |invalid: bool| {
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        paint.draw_raster(&red, 1, 1, rect([16., 16.], [80., 80.]), Color32::white());
        if invalid {
            for (i, (width, height)) in [(0, 1), (4097, 1), (u32::MAX, u32::MAX), (2, 1)]
                .into_iter()
                .enumerate()
            {
                let x = 96. + i as f32 * 80.;
                paint.draw_raster(
                    &red,
                    width,
                    height,
                    rect([x, 16.], [x + 64., 80.]),
                    Color32::white(),
                );
            }
        }
        paint.draw_raster(
            &green,
            1,
            1,
            rect([432., 16.], [496., 80.]),
            Color32::white(),
        );
        paint.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh(false));
    let before = compose(&ctx, &gpu).await;
    let accepted = gpu.vector_stats();
    gpu.upload_mesh(&ctx, &mesh(true));
    assert_eq!(gpu.vector_errors().len(), 4, "{:?}", gpu.vector_errors());
    assert!(
        gpu.vector_errors()
            .iter()
            .any(|error| error.contains("byte count"))
    );
    assert_eq!(gpu.vector_stats().raster_uploads, accepted.raster_uploads);
    assert_eq!(gpu.vector_stats().raster_bytes, accepted.raster_bytes);
    assert_eq!(gpu.vector_stats().evictions, accepted.evictions);
    let after = compose(&ctx, &gpu).await;
    near(at(&after, 32, 32), [255, 0, 0, 255]);
    near(at(&after, 464, 32), [0, 255, 0, 255]);
    assert_eq!(
        before, after,
        "rejected images cannot sample an unrelated atlas or replace accepted images"
    );
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn invalid_images_are_diagnosed_without_hiding_accepted_or_later_images_native() {
    pollster::block_on(invalid_images_are_diagnosed_without_hiding_accepted_or_later_images());
}

fn square() -> Arc<VectorGeometry> {
    let doc = cell_graphics::svg::SvgDocument::parse(
        br##"<svg viewBox="0 0 1 1"><path d="M0 0H1V1H0Z" fill="#ff0000"/></svg>"##,
        4096,
    )
    .unwrap();
    Arc::new(doc.tessellate(0.1, false).unwrap())
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn raster_and_svg_entry_limits_are_independent_and_reclaim_only_unpinned_lru() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = backend(&ctx);
    let mut raster = Vec::new();
    for _ in 0..256 {
        let source = solid(1, 1, [255, 0, 0, 255]);
        let prepared = gpu.upload_raster(&ctx, source.clone(), 1, 1).unwrap();
        raster.push((source, prepared));
    }
    let mut vectors = Vec::new();
    for _ in 0..16 {
        vectors.push(gpu.prepare(&ctx, square(), 1, 1).unwrap());
    }
    let before = gpu.stats();
    assert_eq!(before.raster_bytes, 256 * 4);
    assert_eq!(before.vector_bytes, 16 * 4);
    assert!(matches!(
        gpu.upload_raster(&ctx, solid(1, 1, [0, 255, 0, 255]), 1, 1),
        Err(VectorGpuError::EntriesPinned {
            resource: "raster",
            limit: 256
        })
    ));
    assert!(matches!(
        gpu.prepare(&ctx, square(), 1, 1),
        Err(VectorGpuError::EntriesPinned {
            resource: "vector resolve",
            limit: 16
        })
    ));
    assert_eq!(
        gpu.stats(),
        before,
        "both failures leave every accepted resource and counter intact"
    );
    let (old_source, old_image) = raster.remove(0);
    let old_weak = Arc::downgrade(&old_image);
    drop(old_image);
    let new_image = gpu
        .upload_raster(&ctx, solid(1, 1, [0, 255, 0, 255]), 1, 1)
        .unwrap();
    assert!(
        old_weak.upgrade().is_none(),
        "the one unpinned LRU image is reclaimed"
    );
    assert_eq!(gpu.stats().raster_bytes, 256 * 4);
    assert_eq!(gpu.stats().evictions, before.evictions + 1);
    let repeat = gpu.upload_raster(&ctx, raster[0].0.clone(), 1, 1).unwrap();
    assert!(Arc::ptr_eq(&repeat, &raster[0].1));
    drop((old_source, new_image, repeat, raster, vectors));
    gpu.clear_unused();
    assert_eq!(
        gpu.stats().raster_bytes + gpu.stats().vector_bytes + gpu.stats().retained_source_bytes,
        0
    );
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn raster_and_svg_entry_limits_are_independent_and_reclaim_only_unpinned_lru_native() {
    pollster::block_on(raster_and_svg_entry_limits_are_independent_and_reclaim_only_unpinned_lru());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn raster_byte_budget_rejection_preserves_unpinned_cache_and_live_images() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = backend(&ctx);
    // Exercise the production 128 MiB limit: 64 MiB + (64 MiB - 16 KiB),
    // plus an unpinned four-byte cache entry. The failed request needs more
    // than the remaining 16 KiB even after eviction, so nothing may be evicted.
    let first_source = solid(4096, 4096, [255, 0, 0, 255]);
    let first = gpu
        .upload_raster(&ctx, first_source.clone(), 4096, 4096)
        .unwrap();
    let second_source = solid(4096, 4095, [0, 0, 255, 255]);
    let second = gpu
        .upload_raster(&ctx, second_source.clone(), 4096, 4095)
        .unwrap();
    let small_source = solid(1, 1, [0, 255, 0, 255]);
    let small = gpu.upload_raster(&ctx, small_source.clone(), 1, 1).unwrap();
    let small_weak = Arc::downgrade(&small);
    drop(small);
    let before = gpu.stats();
    assert_eq!(before.raster_bytes, 128 * 1024 * 1024 - 16 * 1024 + 4);
    let requested = solid(64, 65, [255, 255, 255, 255]);
    assert!(matches!(
        gpu.upload_raster(&ctx, requested.clone(), 64, 65),
        Err(VectorGpuError::BudgetExceeded {
            resource: "raster",
            limit: 134_217_728,
            ..
        })
    ));
    assert_eq!(
        gpu.stats(),
        before,
        "failed reservation cannot evict the small accepted cache entry"
    );
    let recovered_small = gpu.upload_raster(&ctx, small_source, 1, 1).unwrap();
    assert!(Arc::ptr_eq(
        &recovered_small,
        &small_weak.upgrade().unwrap()
    ));
    let repeated_first = gpu.upload_raster(&ctx, first_source, 4096, 4096).unwrap();
    let repeated_second = gpu.upload_raster(&ctx, second_source, 4096, 4095).unwrap();
    assert!(Arc::ptr_eq(&first, &repeated_first));
    assert!(Arc::ptr_eq(&second, &repeated_second));
    assert_eq!(gpu.stats().raster_upload_bytes, before.raster_upload_bytes);
    drop((first, repeated_first));
    let accepted = gpu.upload_raster(&ctx, requested, 64, 65).unwrap();
    assert_eq!(gpu.stats().evictions, before.evictions + 1);
    assert!(gpu.stats().raster_bytes <= 128 * 1024 * 1024);
    drop((second, repeated_second, recovered_small, accepted));
    gpu.clear_unused();
    assert_eq!(gpu.stats().raster_bytes, 0);
    assert_eq!(gpu.stats().retained_source_bytes, 0);
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn raster_byte_budget_rejection_preserves_unpinned_cache_and_live_images_native() {
    pollster::block_on(raster_byte_budget_rejection_preserves_unpinned_cache_and_live_images());
}
