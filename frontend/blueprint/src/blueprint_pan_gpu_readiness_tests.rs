//! Cold glyph preparation under actual submission pressure; no window or VM.
use super::*;
use crate::blueprint_pan_cache::PanCache;
use blueprint_editor::{BlueprintEditor, NodeTemplate};
use eui::{FontAtlas, Renderer};
use math::Vec2;
use render::core::frame_resources::FrameResourceBudget;
use std::{sync::mpsc, time::Duration};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 320;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SIZE: Vec2 = Vec2::new(WIDTH as f32, HEIGHT as f32);

async fn context() -> render::RenderContext<'static> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .expect("real GPU adapter");
    eprintln!("P6 cold glyph adapter: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    let mut context = render::RenderContext::new(instance, device, queue, None, None);
    context.configure_surface(wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format: FORMAT,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: WIDTH,
        height: HEIGHT,
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Opaque,
        view_formats: vec![],
    });
    context
}

fn wait(ctx: &render::RenderContext<'_>) {
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
}

fn pressure(
    ctx: &render::RenderContext<'_>,
) -> mpsc::Receiver<render::core::resource_budget::FrameSubmission> {
    let (send, receive) = mpsc::channel();
    let domain = ctx.device_resources();
    for _ in 0..domain.budget().limits().max_inflight_frames {
        let receipt = domain.new_frame().unwrap().submit().unwrap();
        let encoder = ctx.device().create_command_encoder(&Default::default());
        ctx.queue().submit([encoder.finish()]);
        let send = send.clone();
        ctx.queue().on_submitted_work_done(move || {
            let _ = send.send(receipt);
        });
    }
    assert!(!domain.has_submission_capacity());
    receive
}

fn retire(
    ctx: &render::RenderContext<'_>,
    receive: mpsc::Receiver<render::core::resource_budget::FrameSubmission>,
) {
    wait(ctx);
    // Retirement is permitted only after the real queue callback delivers each receipt.
    for _ in 0..ctx.device_resources().budget().limits().max_inflight_frames {
        assert!(
            receive
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .complete()
        );
    }
    assert!(!ctx.device_resources().has_pending_frames());
}

fn prepare(
    gpu: &mut PanGpu,
    ctx: &render::RenderContext<'_>,
    font: &eui::SharedFontAtlas,
    images: &eui::SharedImageAtlas,
    source: &Arc<UiMesh>,
) -> RendererPreparationOutcome {
    let mut host = render::UiMeshRenderer::new_with_format(ctx, FORMAT);
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    let mut resources = FrameResourceBudget::default();
    let frame = eui_winit::UiGpuFrame {
        context: ctx,
        encoder: &mut encoder,
        pins: &mut pins,
        images: host.external_images_mut(),
        resources: &mut resources,
        logical_size: SIZE,
        physical_size: (WIDTH, HEIGHT),
        scale_factor: 1.,
    };
    gpu.prepare(&frame, font, images, source, SIZE, Vec2::ZERO)
        .unwrap()
}

fn pixels(ctx: &render::RenderContext<'_>, gpu: &render::UiMeshRenderer) -> Vec<u8> {
    let extent = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let target = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("P6 cold glyph pixels"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("P6 cold glyph readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    gpu.pin_frame(&mut pins).unwrap();
    gpu.encode_to_view_with_grid(
        &mut encoder,
        &target.create_view(&Default::default()),
        wgpu::Color::BLACK,
        None,
    );
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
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
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (send, receive) = mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    wait(ctx);
    receive
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let bytes = readback.slice(..).get_mapped_range().unwrap().to_vec();
    readback.unmap();
    bytes
}

#[test]
#[ignore = "requires actual GPU; cold atlas rejection and completion-backed recovery"]
fn cold_glyph_deferred_preparation_recovers_without_input_or_author_change() {
    pollster::block_on(async {
        let ctx = context().await;
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let font = FontAtlas::default_shared();
        let images = std::rc::Rc::new(std::cell::RefCell::new(eui::UiTextureAtlas::new(1, 1)));
        let mut document = BlueprintEditor::new();
        document.add_node(NodeTemplate::PrintString, Vec2::new(20., 20.));
        document.add_node(NodeTemplate::Delay, Vec2::new(380., 20.));
        let document = Arc::new(document);
        let author_before = document.to_graph_data().unwrap();
        let mut cache = PanCache::default();
        assert!(cache.prepare(
            &mut Renderer::new(&mut font.borrow_mut(), Some(&images.borrow())),
            &document,
            0,
            None,
            0.552
        ));
        let source = cache.mesh().clone();
        assert!(
            !source.glyphs.is_empty(),
            "actual Blueprint title, pin and literal glyphs"
        );

        // Reproduce the old production ordering. Font upload is rejected, but
        // later successful geometry upload erases its error and renders no labels.
        let normalized = {
            let mut font = font.borrow_mut();
            let images = images.borrow();
            let mut paint = Renderer::new(&mut font, Some(&images));
            paint.draw_mesh(&source).unwrap();
            paint.into_mesh()
        };
        let mut legacy = render::UiMeshRenderer::new_with_format(&ctx, FORMAT);
        assert!(legacy.update_viewport_translated(&ctx, SIZE, Vec2::ZERO));
        wait(&ctx);
        let receipts = pressure(&ctx);
        legacy.update_font_atlas(&ctx, &font);
        assert_eq!(
            legacy.resource_error(),
            Some(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        retire(&ctx, receipts);
        legacy.update_image_atlas(&ctx, &images);
        legacy.upload_mesh(&ctx, &normalized);
        assert_eq!(
            legacy.resource_error(),
            None,
            "geometry erased the rejected glyph upload"
        );
        wait(&ctx);
        let blank = pixels(&ctx, &legacy);

        let mut gpu = PanGpu::default();
        let receipts = pressure(&ctx);
        let rejected = prepare(&mut gpu, &ctx, &font, &images, &source);
        assert_eq!(
            rejected,
            RendererPreparationOutcome::Deferred(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        assert!(!gpu.ready_for(&source));
        assert_eq!(gpu.uploads, 0, "rejected preparation cannot publish a bake");
        let mut budget = FrameResourceBudget::default();
        budget.report_renderer_preparation(rejected);
        budget.report_renderer_preparation(RendererPreparationOutcome::Ready);
        assert_eq!(budget.renderer_preparation_outcome(), rejected);
        assert!(
            !budget.should_continue(Default::default(), false),
            "pending work alone cannot redraw"
        );
        let (wake_send, wake_receive) = mpsc::channel();
        ctx.queue().on_submitted_work_done(move || {
            let _ = wake_send.send(());
        });
        retire(&ctx, receipts);
        wake_receive.recv_timeout(Duration::from_secs(1)).unwrap();

        // One recovery evaluation after completion, with identical source and zoom.
        assert_eq!(
            prepare(&mut gpu, &ctx, &font, &images, &source),
            RendererPreparationOutcome::Ready
        );
        assert!(gpu.ready_for(&source));
        wait(&ctx);
        let recovered = pixels(&ctx, gpu.renderer());
        let mut reference = render::UiMeshRenderer::new_with_format(&ctx, FORMAT);
        reference
            .prepare_frame(&ctx, &font, &images, Some(&normalized))
            .unwrap();
        assert!(reference.update_viewport_translated(&ctx, SIZE, Vec2::ZERO));
        wait(&ctx);
        assert_eq!(recovered, pixels(&ctx, &reference));
        let changed = recovered
            .as_chunks::<4>()
            .0
            .iter()
            .zip(blank.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 100,
            "missing title/pin/literal pixels must recover: {changed}"
        );
        assert_eq!(cache.rebuilds, 1);
        assert!(Arc::ptr_eq(&source, cache.mesh()));
        assert_eq!(document.to_graph_data().unwrap(), author_before);
        assert_eq!(
            prepare(&mut gpu, &ctx, &font, &images, &source),
            RendererPreparationOutcome::Ready
        );
        assert_eq!(gpu.uploads, 1, "idle preparation reuses geometry");
        assert_eq!(
            gpu.renderer().current_frame_stats(false).mesh_upload_bytes,
            0
        );
        wait(&ctx);
        assert!(validation.pop().await.is_none());
        eprintln!(
            "P6 root proof: rejected atlas + successful mesh -> {changed} missing glyph pixels; real completion -> exact reference pixels, same CPU Arc/55.2%/author, one geometry upload"
        );
    });
}
