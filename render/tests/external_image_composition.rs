//! Real pixel regressions for late-bound host images; native and Chrome execute the same bodies.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_graphics::{UiMesh, paint_image::ExternalImageId};
use eui::{FontAtlas, Renderer, UiTextureAtlas};
use math::{Color32, Rect, Vec2};
use render::{
    RenderContext, UiMeshRenderer,
    ui::external_image::{ExternalImageError, ExternalImageLimits, ExternalImageRegistry},
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

const WIDTH: u32 = 128;
const HEIGHT: u32 = 64;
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
        .expect("external-image pixel regression requires an actual offscreen GPU adapter");
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("external-image GPU: {:?}", adapter.get_info());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("external-image GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("external-image pixel regression requires a real GPU device");
    RenderContext::new(instance, device, queue, None, None)
}

fn renderer(ctx: &RenderContext<'_>) -> UiMeshRenderer {
    let mut gpu = UiMeshRenderer::new_with_format(ctx, FORMAT);
    gpu.update_viewport(ctx, WIDTH, HEIGHT);
    gpu.update_font_atlas(ctx, &FontAtlas::default_shared());
    // Missing external images must skip their draw, even when every atlas texel is opaque yellow.
    let mut atlas = UiTextureAtlas::new(1, 1);
    atlas.insert_rgba8(1, 1, &[255, 255, 0, 255]);
    gpu.update_image_atlas(ctx, &Rc::new(RefCell::new(atlas)));
    gpu
}
fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
    Rect::from_min_max(Vec2::new(min[0], min[1]), Vec2::new(max[0], max[1]))
}
fn retained_mesh(id: ExternalImageId) -> UiMesh {
    let mut font = FontAtlas::default();
    let mut paint = Renderer::new(&mut font, None);
    paint.draw_rect(
        rect([0., 0.], [128., 64.]),
        Some(Color32::from_rgb(0, 0, 255)),
        None,
    );
    paint.draw_external_image(id, rect([16., 8.], [112., 56.]), Color32::white());
    paint.draw_rect(
        rect([56., 20.], [72., 44.]),
        Some(Color32::from_rgb(0, 255, 0)),
        None,
    );
    paint.into_mesh()
}

/// Producer passes, UI composition, and readback copy are encoded in that order and submitted once.
async fn compose(
    ctx: &RenderContext<'_>,
    gpu: &UiMeshRenderer,
    producers: &[(&wgpu::TextureView, wgpu::Color)],
) -> Vec<u8> {
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("external-image regression output"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("external-image regression readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("external producer, ordered UI, and readback in one encoder"),
        });
    for (view, color) in producers {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("external-image regression producer"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(*color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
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
    let mut pins = ctx.device_resources().new_frame().unwrap();
    gpu.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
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
        .expect("GPU readback timed out");
    rx.recv_async()
        .await
        .expect("GPU map callback was dropped")
        .expect("GPU readback mapping failed");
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
            .all(|(&a, b)| a.abs_diff(b) <= 4),
        "actual {actual:?}, expected {expected:?}"
    );
}
async fn no_validation_errors(scope: wgpu::ErrorScopeGuard) {
    let error = scope.pop().await;
    assert!(error.is_none(), "GPU validation error: {error:?}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn late_registration_composes_premultiplied_color_tint_clip_and_painter_order() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    let id = ExternalImageId::new();
    let missing = ExternalImageId::new();
    // A host containing only an image awaiting its first binding still presents a valid frame.
    // The Web startup path must not mistake these zero submitted draws for a rendering failure.
    let only_external = {
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        paint.draw_external_image(id, rect([0., 0.], [128., 64.]), Color32::white());
        paint.into_mesh()
    };
    gpu.upload_mesh(&ctx, &only_external);
    let waiting = compose(&ctx, &gpu, &[]).await;
    assert!(
        waiting
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0, 0, 0, 255])
    );
    assert_eq!(gpu.current_frame_stats(false).draw_calls, 0);
    assert_eq!(gpu.current_frame_stats(false).indices, 6);
    assert_eq!(gpu.current_frame_stats(false).submitted_triangles, 0);
    let mesh = {
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        paint.draw_rect(
            rect([0., 0.], [128., 64.]),
            Some(Color32::from_rgb(0, 0, 255)),
            None,
        );
        paint.push_clip(rect([16., 16.], [48., 48.]));
        paint.draw_external_image(id, rect([8., 8.], [56., 56.]), Color32::white());
        paint.pop_clip();
        paint.draw_external_image(
            id,
            rect([64., 8.], [112., 56.]),
            Color32::from_rgba_unmultiplied(128, 255, 255, 128),
        );
        paint.draw_rect(
            rect([24., 20.], [32., 44.]),
            Some(Color32::from_rgb(0, 255, 0)),
            None,
        );
        paint.draw_external_image(missing, rect([112., 0.], [128., 64.]), Color32::white());
        paint.into_mesh()
    };
    gpu.upload_mesh(&ctx, &mesh);
    assert!(gpu.vector_errors().is_empty(), "{:?}", gpu.vector_errors());
    let before = compose(&ctx, &gpu, &[]).await;
    assert_eq!(at(&before, 20, 20), [0, 0, 255, 255]);
    assert_eq!(at(&before, 80, 20), [0, 0, 255, 255]);
    assert_eq!(at(&before, 120, 20), [0, 0, 255, 255]);
    assert_eq!(at(&before, 28, 24), [0, 255, 0, 255]);
    assert_eq!(gpu.current_frame_stats(false).submitted_triangles, 4);
    // The mesh was uploaded with no binding. Registration must become visible at draw time.
    let target = gpu
        .external_images_mut()
        .create_target(id, 8, 8, FORMAT)
        .unwrap();
    gpu.begin_frame();
    // The producer writes linear premultiplied red: RGB=.5 and alpha=.5, stored in an sRGB target.
    let pixels = compose(
        &ctx,
        &gpu,
        &[(
            target.view(),
            wgpu::Color {
                r: 0.5,
                g: 0.0,
                b: 0.0,
                a: 0.5,
            },
        )],
    )
    .await;
    near(at(&pixels, 20, 20), [188, 0, 187, 255]);
    assert_eq!(at(&pixels, 12, 20), [0, 0, 255, 255], "outside x clip");
    assert_eq!(at(&pixels, 20, 12), [0, 0, 255, 255], "outside y clip");
    assert_eq!(
        at(&pixels, 28, 24),
        [0, 255, 0, 255],
        "later shape must cover the host image"
    );
    // Linear tint RGB and alpha each apply once: red ~= .5 * srgb_to_linear(128/255) * 128/255.
    near(at(&pixels, 80, 20), [66, 0, 224, 255]);
    assert_eq!(
        at(&pixels, 120, 20),
        [0, 0, 255, 255],
        "missing ID must never sample the yellow atlas"
    );
    let stats = gpu.current_frame_stats(false);
    assert_eq!(stats.mesh_upload_bytes, 0);
    assert_eq!(stats.atlas_upload_bytes, 0);
    assert_eq!(stats.submitted_triangles, 8);
    assert_eq!(gpu.vector_stats().raster_uploads, 0);
    assert_eq!(gpu.vector_stats().vector_preparations, 0);
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn late_registration_composes_premultiplied_color_tint_clip_and_painter_order_native() {
    pollster::block_on(
        late_registration_composes_premultiplied_color_tint_clip_and_painter_order(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn resize_rebind_and_unregister_update_pixels_without_uploading_retained_mesh() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    let id = ExternalImageId::new();
    gpu.upload_mesh(&ctx, &retained_mesh(id));
    let old = gpu
        .external_images_mut()
        .create_target(id, 2, 2, FORMAT)
        .unwrap();
    let red = compose(&ctx, &gpu, &[(old.view(), wgpu::Color::RED)]).await;
    assert_eq!(at(&red, 32, 24), [255, 0, 0, 255]);
    assert_eq!(at(&red, 64, 24), [0, 255, 0, 255]);
    let target = gpu
        .external_images_mut()
        .create_target(id, 9, 5, FORMAT)
        .unwrap();
    assert!(!Arc::ptr_eq(&old, &target));
    assert_eq!(gpu.external_images().stats().images, 1);
    assert_eq!(gpu.external_images().stats().bytes, 9 * 5 * 4);
    gpu.begin_frame();
    let green = compose(&ctx, &gpu, &[(target.view(), wgpu::Color::GREEN)]).await;
    assert_eq!(at(&green, 32, 24), [0, 255, 0, 255]);
    assert_eq!(at(&green, 8, 24), [0, 0, 255, 255]);
    assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
    assert_eq!(gpu.current_frame_stats(false).atlas_upload_bytes, 0);
    assert_eq!(gpu.current_frame_stats(false).submitted_triangles, 6);
    let removed = gpu.external_images_mut().unregister(id).unwrap();
    assert!(Arc::ptr_eq(&removed, &target));
    assert!(gpu.external_images().get(id).is_none());
    gpu.begin_frame();
    let absent = compose(&ctx, &gpu, &[]).await;
    assert_eq!(at(&absent, 32, 24), [0, 0, 255, 255]);
    assert_eq!(at(&absent, 64, 24), [0, 255, 0, 255]);
    assert_eq!(gpu.current_frame_stats(false).submitted_triangles, 4);
    assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
    // The caller's old target remains usable; re-registering its ID restores its old red pixels.
    gpu.external_images_mut().register(id, old.clone()).unwrap();
    gpu.begin_frame();
    let restored = compose(&ctx, &gpu, &[]).await;
    assert_eq!(restored, red);
    assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
    assert_eq!(gpu.external_images().stats().bytes, 16);
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn resize_rebind_and_unregister_update_pixels_without_uploading_retained_mesh_native() {
    pollster::block_on(
        resize_rebind_and_unregister_update_pixels_without_uploading_retained_mesh(),
    );
}

fn registry(ctx: &RenderContext, limits: ExternalImageLimits) -> ExternalImageRegistry {
    let device = ctx.shared_device();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("external-image regression compatible binding layout"),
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
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("external-image regression sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(
            render::core::resource_budget::ConsumerKind::Workbench,
            Default::default(),
        )
        .unwrap();
    ExternalImageRegistry::with_consumer(
        ctx.device_resources().clone(),
        consumer,
        &layout,
        &sampler,
        limits,
    )
    .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn rejected_budget_and_wrong_device_replacements_leave_registered_pixels_alive() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let id = ExternalImageId::new();
    let mut limited = registry(
        &ctx,
        ExternalImageLimits {
            max_images: 1,
            max_bytes: 16,
            max_dimension: 8,
        },
    );
    let old = limited.create_target(id, 2, 2, FORMAT).unwrap();
    let stats = limited.stats();
    assert!(matches!(
        limited.create_target(id, 3, 2, FORMAT),
        Err(ExternalImageError::ByteLimit { .. })
    ));
    assert_eq!(limited.stats(), stats);
    assert!(Arc::ptr_eq(limited.get(id).unwrap(), &old));
    let mut gpu = renderer(&ctx);
    gpu.upload_mesh(&ctx, &retained_mesh(id));
    gpu.external_images_mut().register(id, old.clone()).unwrap();
    let before = compose(&ctx, &gpu, &[(old.view(), wgpu::Color::RED)]).await;
    assert_eq!(at(&before, 32, 24), [255, 0, 0, 255]);
    let foreign = context().await;
    let foreign_scope = foreign
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut foreign_registry = registry(
        &foreign,
        ExternalImageLimits {
            max_images: 1,
            max_bytes: 16,
            max_dimension: 8,
        },
    );
    let foreign_target = foreign_registry.create_target(id, 2, 2, FORMAT).unwrap();
    assert!(matches!(
        gpu.external_images_mut().register(id, foreign_target),
        Err(ExternalImageError::WrongDevice)
    ));
    assert!(Arc::ptr_eq(gpu.external_images().get(id).unwrap(), &old));
    assert_eq!(gpu.external_images().stats().bytes, 16);
    gpu.begin_frame();
    assert_eq!(compose(&ctx, &gpu, &[]).await, before);
    assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
    no_validation_errors(scope).await;
    no_validation_errors(foreign_scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn rejected_budget_and_wrong_device_replacements_leave_registered_pixels_alive_native() {
    pollster::block_on(
        rejected_budget_and_wrong_device_replacements_leave_registered_pixels_alive(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn glyphs_before_external_images_are_covered_and_glyphs_after_remain_visible() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut gpu = renderer(&ctx);
    let id = ExternalImageId::new();
    let font = FontAtlas::default_shared();
    let mesh = {
        let mut atlas = font.borrow_mut();
        let mut paint = Renderer::new(&mut atlas, None);
        paint.draw_rect(
            rect([0., 0.], [128., 64.]),
            Some(Color32::from_rgb(0, 0, 255)),
            None,
        );
        // Identical real glyphs in disjoint regions; only their painter order differs.
        paint.draw_text(Vec2::new(8., 16.), "MM", Color32::white(), 20.0, None);
        paint.draw_external_image(id, rect([4., 8.], [60., 56.]), Color32::white());
        paint.draw_external_image(id, rect([68., 8.], [124., 56.]), Color32::white());
        paint.draw_text(Vec2::new(72., 16.), "MM", Color32::white(), 20.0, None);
        paint.into_mesh()
    };
    assert_eq!(
        mesh.glyphs.len(),
        4,
        "the actual font atlas must prepare both text runs"
    );
    // Text preparation can grow/change the atlas, so upload its final state before submitting.
    gpu.update_font_atlas(&ctx, &font);
    gpu.upload_mesh(&ctx, &mesh);
    let target = gpu
        .external_images_mut()
        .create_target(id, 4, 4, FORMAT)
        .unwrap();
    let pixels = compose(&ctx, &gpu, &[(target.view(), wgpu::Color::RED)]).await;
    let white_coverage = |left: usize| {
        (10..54)
            .flat_map(|y| (left..left + 52).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let pixel = at(&pixels, x, y);
                pixel[0] > 200 && pixel[1] > 80 && pixel[2] > 80
            })
            .count()
    };
    assert_eq!(
        white_coverage(6),
        0,
        "the later opaque image must cover every earlier glyph pixel"
    );
    assert!(
        white_coverage(70) > 30,
        "the later glyph run must remain visibly white over the red image"
    );
    for y in 10..54 {
        for x in 6..58 {
            assert_eq!(at(&pixels, x, y), [255, 0, 0, 255]);
        }
    }
    assert_eq!(
        at(&pixels, 64, 24),
        [0, 0, 255, 255],
        "neither run may leak across its image region"
    );
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn glyphs_before_external_images_are_covered_and_glyphs_after_remain_visible_native() {
    pollster::block_on(glyphs_before_external_images_are_covered_and_glyphs_after_remain_visible());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn managed_targets_share_physical_charge_and_retain_replaced_inflight_targets() {
    use render::core::resource_budget::{ConsumerBudgetLimits, ConsumerKind};
    let ctx = context().await;
    let mut first = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let mut second = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    let baseline = ctx.device_resources().budget().stats().physical_bytes;
    let id = ExternalImageId::new();
    let target = first
        .external_images_mut()
        .create_target(id, 4, 4, FORMAT)
        .unwrap();
    assert_eq!(
        ctx.device_resources().budget().stats().physical_bytes,
        baseline + 64
    );
    let second_before = second.consumer().stats().working_set_bytes;
    second
        .external_images_mut()
        .register(id, target.clone())
        .unwrap();
    assert_eq!(
        ctx.device_resources().budget().stats().physical_bytes,
        baseline + 64
    );
    assert_eq!(
        second.consumer().stats().working_set_bytes,
        second_before + 64
    );
    let producer = ctx
        .device_resources()
        .budget()
        .register_consumer(ConsumerKind::Asset, ConsumerBudgetLimits::default())
        .unwrap();
    let binding = target
        .bind_consumer(ctx.device_resources(), &producer)
        .unwrap();
    assert_eq!(producer.stats().working_set_bytes, 64);
    assert_eq!(
        ctx.device_resources().budget().stats().physical_bytes,
        baseline + 64
    );
    let mut pins = ctx.device_resources().new_frame().unwrap();
    pins.retain_resource(&binding).unwrap();
    target.pin_frame(&mut pins).unwrap();
    // Direct receipt controls retirement deterministically; pixel tests cover real queue submit.
    let receipt = pins.submit().unwrap();
    let replacement = first
        .external_images_mut()
        .create_target(id, 8, 4, FORMAT)
        .unwrap();
    second.external_images_mut().unregister(id);
    drop(target);
    drop(binding);
    assert_eq!(
        ctx.device_resources().budget().stats().physical_bytes,
        baseline + 64 + 128
    );
    assert_eq!(producer.stats().working_set_bytes, 64);
    assert!(receipt.complete());
    assert_eq!(
        ctx.device_resources().budget().stats().physical_bytes,
        baseline + 128
    );
    assert_eq!(producer.stats().working_set_bytes, 0);
    first.external_images_mut().unregister(id);
    drop(replacement);
    assert_eq!(
        ctx.device_resources().budget().stats().physical_bytes,
        baseline
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn managed_targets_share_physical_charge_and_retain_replaced_inflight_targets_native() {
    pollster::block_on(
        managed_targets_share_physical_charge_and_retain_replaced_inflight_targets(),
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn aggregate_ui_budget_failure_keeps_previous_atlas_and_painter_plan() {
    use render::core::resource_budget::{
        PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo,
    };
    let ctx = context().await;
    let mut gpu = UiMeshRenderer::new_with_format(&ctx, FORMAT);
    gpu.update_viewport(&ctx, WIDTH, HEIGHT);
    let font = FontAtlas::default_shared();
    let images = Rc::new(RefCell::new(UiTextureAtlas::new(2, 2)));
    let mesh = {
        let mut font = font.borrow_mut();
        let mut paint = Renderer::new(&mut font, None);
        paint.draw_rect(
            rect([0., 0.], [128., 64.]),
            Some(Color32::from_rgb(0, 0, 255)),
            None,
        );
        paint.draw_text(Vec2::new(8., 8.), "Old", Color32::white(), 14., None);
        paint.into_mesh()
    };
    gpu.prepare_frame(&ctx, &font, &images, Some(&mesh))
        .unwrap();
    let before = compose(&ctx, &gpu, &[]).await;
    let original_draws = gpu.current_frame_stats(false).draw_calls;
    let candidate = {
        let mut font = font.borrow_mut();
        let mut paint = Renderer::new(&mut font, None);
        paint.draw_rect(
            rect([0., 0.], [128., 64.]),
            Some(Color32::from_rgb(255, 0, 0)),
            None,
        );
        paint.draw_text(
            Vec2::new(8., 8.),
            "New glyphs XYZ",
            Color32::white(),
            14.,
            None,
        );
        paint.into_mesh()
    };
    let font_size = font.borrow().texture_dimensions();
    let spare = u64::from(font_size.0) * u64::from(font_size.1) + 128 * 1024;
    let obstruction = ctx
        .device_resources()
        .budget()
        .reserve(
            gpu.consumer(),
            PhysicalKey {
                digest: [0xfd; 32],
                representation: [0xfe; 32],
            },
            ResourceInfo {
                class: ResourceClass::Texture,
                bytes: gpu.consumer().limits().max_working_set_bytes
                    - gpu.consumer().stats().working_set_bytes
                    - spare,
            },
        )
        .unwrap();
    let larger_images = Rc::new(RefCell::new(UiTextureAtlas::new(1024, 1024)));
    assert_eq!(
        gpu.prepare_frame(&ctx, &font, &larger_images, Some(&candidate)),
        Err(ResourceBudgetError::ConsumerBudgetExceeded)
    );
    assert_eq!(gpu.current_frame_stats(false).draw_calls, original_draws);
    let after = compose(&ctx, &gpu, &[]).await;
    assert_eq!(
        before, after,
        "failed later atlas admission must preserve old glyph sampling and old mesh"
    );
    drop(obstruction);
    gpu.prepare_frame(&ctx, &font, &larger_images, Some(&candidate))
        .unwrap();
    let recovered = compose(&ctx, &gpu, &[]).await;
    assert_ne!(before, recovered);
    assert_eq!(at(&recovered, 127, 63), [255, 0, 0, 255]);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn aggregate_ui_budget_failure_keeps_previous_atlas_and_painter_plan_native() {
    pollster::block_on(aggregate_ui_budget_failure_keeps_previous_atlas_and_painter_plan());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn tagged_opaque_unorm_targets_decode_once_and_follow_live_replacement() {
    pollster::block_on(async {
        use render::ui::external_image::ExternalImageEncoding;
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut gpu = renderer(&ctx);
        let encoded = ExternalImageId::new();
        let linear = ExternalImageId::new();
        let font = FontAtlas::default_shared();
        let mesh = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_external_image(encoded, rect([0., 0.], [64., 64.]), Color32::white());
            paint.draw_external_image(linear, rect([64., 0.], [128., 64.]), Color32::white());
            paint.into_mesh()
        };
        gpu.upload_mesh(&ctx, &mesh);
        let tagged = gpu
            .external_images_mut()
            .create_target_with_encoding(
                encoded,
                4,
                4,
                wgpu::TextureFormat::Rgba8Unorm,
                ExternalImageEncoding::SrgbEncodedOpaque,
            )
            .unwrap();
        let ordinary = gpu
            .external_images_mut()
            .create_target(linear, 4, 4, FORMAT)
            .unwrap();
        let display = wgpu::Color {
            r: 25. / 255.,
            g: 111. / 255.,
            b: 201. / 255.,
            a: 1.,
        };
        let linear_color = wgpu::Color {
            r: f64::from(math::linear_f32_from_gamma_u8(25)),
            g: f64::from(math::linear_f32_from_gamma_u8(111)),
            b: f64::from(math::linear_f32_from_gamma_u8(201)),
            a: 1.,
        };
        let pixels = compose(
            &ctx,
            &gpu,
            &[(tagged.view(), display), (ordinary.view(), linear_color)],
        )
        .await;
        near(at(&pixels, 24, 24), [25, 111, 201, 255]);
        near(at(&pixels, 88, 24), [25, 111, 201, 255]);
        // Invalid tags fail before allocation and cannot discard the live target.
        assert!(
            gpu.external_images_mut()
                .create_target_with_encoding(
                    encoded,
                    4,
                    4,
                    FORMAT,
                    ExternalImageEncoding::SrgbEncodedOpaque
                )
                .is_err()
        );
        assert!(Arc::ptr_eq(
            gpu.external_images().get(encoded).unwrap(),
            &tagged
        ));
        gpu.begin_frame();
        let replacement = gpu
            .external_images_mut()
            .create_target(encoded, 4, 4, FORMAT)
            .unwrap();
        let pixels = compose(&ctx, &gpu, &[(replacement.view(), linear_color)]).await;
        near(at(&pixels, 24, 24), [25, 111, 201, 255]);
        near(at(&pixels, 88, 24), [25, 111, 201, 255]);
        assert_eq!(gpu.current_frame_stats(false).mesh_upload_bytes, 0);
        assert_eq!(gpu.external_images().stats().images, 2);
        no_validation_errors(scope).await;
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn detached_candidates_and_atomic_pair_keep_old_registrations_on_failure() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut images = registry(
        &ctx,
        ExternalImageLimits {
            max_images: 2,
            max_bytes: 64,
            max_dimension: 8,
        },
    );
    let left = ExternalImageId::new();
    let right = ExternalImageId::new();
    let old_left = images.create_target(left, 2, 4, FORMAT).unwrap();
    let old_right = images.create_target(right, 2, 4, FORMAT).unwrap();
    let initial = images.stats();
    let bigger = images.create_target_candidate(3, 4, FORMAT).unwrap();
    let smaller = images.create_target_candidate(1, 4, FORMAT).unwrap();
    assert_eq!(images.stats(), initial);
    assert!(Arc::ptr_eq(images.get(left).unwrap(), &old_left));
    assert!(Arc::ptr_eq(images.get(right).unwrap(), &old_right));
    // A growth is admitted together with the other view's shrink, without
    // transient logical capacity or count rejecting a valid paired replacement.
    assert!(matches!(
        images.register(left, bigger.clone()),
        Err(ExternalImageError::ByteLimit { .. })
    ));
    images
        .register_pair((left, bigger.clone()), (right, smaller.clone()))
        .unwrap();
    assert_eq!(images.stats(), initial);
    assert!(Arc::ptr_eq(images.get(left).unwrap(), &bigger));
    assert!(Arc::ptr_eq(images.get(right).unwrap(), &smaller));
    let candidate = images.create_target_candidate(2, 4, FORMAT).unwrap();
    // The second candidate is too large. Neither identity changes, even though
    // the first replacement alone would have succeeded.
    let oversized = images.create_target_candidate(8, 8, FORMAT).unwrap();
    assert!(matches!(
        images.register_pair((left, candidate.clone()), (right, oversized)),
        Err(ExternalImageError::ByteLimit { .. })
    ));
    assert!(Arc::ptr_eq(images.get(left).unwrap(), &bigger));
    assert!(Arc::ptr_eq(images.get(right).unwrap(), &smaller));
    assert_eq!(images.stats(), initial);
    assert!(matches!(
        images.register_pair((left, candidate.clone()), (left, candidate)),
        Err(ExternalImageError::DuplicateIdentity)
    ));
    assert!(Arc::ptr_eq(images.get(left).unwrap(), &bigger));
    assert!(Arc::ptr_eq(images.get(right).unwrap(), &smaller));
    no_validation_errors(scope).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn detached_candidates_and_atomic_pair_keep_old_registrations_on_failure_native() {
    pollster::block_on(detached_candidates_and_atomic_pair_keep_old_registrations_on_failure());
}
