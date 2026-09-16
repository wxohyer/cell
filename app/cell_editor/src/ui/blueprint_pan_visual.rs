//! Explicit whole-editor pixel validation of CPU/GPU Blueprint layer transitions.
use super::*;
use math::Rect;
use std::{sync::Arc, time::Duration};

const WIDTH: u32 = 1600;
const HEIGHT: u32 = 1000;
const SIZE: Vec2 = Vec2::new(WIDTH as f32, HEIGHT as f32);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Capture {
    pixels: Vec<u8>,
    vertices: usize,
    image_count: usize,
}

async fn capture(
    app: &mut CellEditor,
    ctx: &render::RenderContext<'_>,
    renderer: &mut render::UiMeshRenderer,
    input: &eui::UiInputFrame,
) -> Capture {
    let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let frame = app.update(input, SIZE);
    let output = app.process_frame(frame, SIZE);
    renderer.update_viewport(ctx, WIDTH, HEIGHT);
    renderer.update_font_atlas(ctx, &app.declarative.runtime().scene().font_atlas());
    renderer.update_image_atlas(ctx, &app.declarative.runtime().scene().image_atlas());
    renderer.upload_mesh(ctx, &output.mesh);
    let extent = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let target = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("Blueprint whole-editor layer validation"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row_bytes = (WIDTH * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("Blueprint layer transition readback"),
        size: u64::from(row_bytes) * u64::from(HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    app.encode_gpu_frame(&mut eui_winit::UiGpuFrame {
        resources: &mut render::core::frame_resources::FrameResourceBudget::new(Default::default()),
        context: ctx,
        encoder: &mut encoder,
        pins: &mut pins,
        images: renderer.external_images_mut(),
        logical_size: SIZE,
        physical_size: (WIDTH, HEIGHT),
        scale_factor: 1.,
    });
    assert!(
        app.preview_error.is_none(),
        "layer encoding failed: {:?}",
        app.preview_error
    );
    renderer.encode_to_view_with_grid(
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
                bytes_per_row: Some(row_bytes),
                rows_per_image: Some(HEIGHT),
            },
        },
        extent,
    );
    let submission = ctx
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    let pixels = readback
        .slice(..)
        .get_mapped_range()
        .chunks_exact(row_bytes as usize)
        .flat_map(|row| row[..(WIDTH * 4) as usize].iter().copied())
        .collect();
    readback.unmap();
    assert!(validation.pop().await.is_none(), "GPU validation failed");
    Capture {
        pixels,
        vertices: output.mesh.vertices.len(),
        image_count: renderer.external_images().stats().images,
    }
}

fn repaint(app: &mut CellEditor, pan: Vec2, zoom: f32) {
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let point = (geometry.bounds.min + geometry.bounds.max) * 0.5;
    assert!(app.blueprint_views.navigate_canvas(
        app.declarative.runtime_mut().scene_mut(),
        point,
        pan,
        zoom,
        true,
    ));
}

fn compare(cpu: &Capture, gpu: &Capture, bounds: Rect, name: &str) {
    assert_eq!(
        cpu.image_count, gpu.image_count,
        "retained layers must reuse the existing viewport target"
    );
    let mut inner = 0usize;
    let mut outer = 0usize;
    let mut area = 0usize;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let index = ((y * WIDTH + x) * 4) as usize;
            let changed = cpu.pixels[index..index + 4]
                .iter()
                .zip(&gpu.pixels[index..index + 4])
                .any(|(a, b)| a.abs_diff(*b) > 4);
            let inside = x as f32 >= bounds.min.x
                && (x as f32) < bounds.max.x
                && y as f32 >= bounds.min.y
                && (y as f32) < bounds.max.y;
            if inside {
                area += 1;
                inner += usize::from(changed);
            } else {
                outer += usize::from(changed);
            }
        }
    }
    // Render-target quantization can move a few antialiased edge pixels; whole
    // missing nodes, duplicate alpha or a shifted layer must fail this comparison.
    if inner > (area / 1000).max(100) || outer > 20 {
        for (label, capture) in [("cpu", cpu), ("gpu", gpu)] {
            image::save_buffer(
                format!("/tmp/blueprint-layer-{name}-{label}.png"),
                &capture.pixels,
                WIDTH,
                HEIGHT,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    assert!(
        inner <= (area / 1000).max(100),
        "{name}: {inner} viewport pixels differ in area {area}"
    );
    assert!(
        outer <= 20,
        "{name}: layer transition changed {outer} pixels outside the canvas"
    );
}

async fn compare_transition(
    app: &mut CellEditor,
    ctx: &render::RenderContext<'_>,
    renderer: &mut render::UiMeshRenderer,
    name: &str,
) {
    app.blueprint_views
        .reset_pan_gpu_for_test(app.declarative.runtime_mut().scene_mut());
    let cpu = capture(app, ctx, renderer, &Default::default()).await;
    repaint(app, Vec2::ZERO, 1.);
    let gpu = capture(app, ctx, renderer, &Default::default()).await;
    assert!(
        gpu.vertices < cpu.vertices,
        "{name}: GPU layer must remove graph vertices from the Workbench mesh"
    );
    compare(
        &cpu,
        &gpu,
        app.blueprint_views.canvas_geometry().unwrap().bounds,
        name,
    );
}

#[test]
#[ignore = "requires GPU: whole-editor CPU/GPU layer transitions and dynamic fallback"]
fn blueprint_pan_layer_transitions_match_cpu_pixels() {
    let (_temporary, mut app) = super::blueprint_pan_perf::fixture();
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
        let ctx = render::RenderContext::new(
            instance,
            device,
            queue,
            None,
            Some(wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: FORMAT,
                width: WIDTH,
                height: HEIGHT,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: vec![],
            }),
        );
        let mut renderer = render::UiMeshRenderer::new_with_format(&ctx, FORMAT);
        compare_transition(&mut app, &ctx, &mut renderer, "initial").await;
        let images = renderer.external_images().stats().images;
        for (name, pan, zoom) in [
            ("pan", Vec2::new(23., -11.), 1.),
            ("zoom", Vec2::ZERO, 1.25),
            ("fractional-pan", Vec2::new(-17.25, 9.5), 1.),
        ] {
            repaint(&mut app, pan, zoom);
            compare_transition(&mut app, &ctx, &mut renderer, name).await;
            assert_eq!(renderer.external_images().stats().images, images);
        }

        let geometry = app.blueprint_views.canvas_geometry().unwrap();
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let revision = snapshot.document_revision;
        let (node, position, point) = snapshot
            .document
            .nodes
            .iter()
            .find_map(|node| {
                let point =
                    geometry.origin + (node.position + Vec2::new(45., 14.)) * geometry.scale;
                (point.x > geometry.bounds.min.x + 60.
                    && point.x < geometry.bounds.max.x - 60.
                    && point.y > geometry.bounds.min.y + 90.
                    && point.y < geometry.bounds.max.y - 60.)
                    .then_some((node.id, node.position, point))
            })
            .expect("fixture must expose a node header away from toolbar overlays");
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(point);
        input.primary_pressed();
        let pressed = capture(
            &mut app,
            &ctx,
            &mut renderer,
            &input.next_frame_with_delta(None, 0.),
        )
        .await;
        input.pointer_moved(point + Vec2::new(18., 12.));
        let moved = capture(
            &mut app,
            &ctx,
            &mut renderer,
            &input.next_frame_with_delta(None, 0.),
        )
        .await;
        assert_ne!(
            pressed.pixels, moved.pixels,
            "dynamic node Draft must move onscreen"
        );
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, revision);
        assert_eq!(snapshot.document.node(node).unwrap().position, position);
        input.key_input(input::UiInputKey::Escape, true, false);
        capture(
            &mut app,
            &ctx,
            &mut renderer,
            &input.next_frame_with_delta(None, 0.),
        )
        .await;
        input.primary_released();
        capture(
            &mut app,
            &ctx,
            &mut renderer,
            &input.next_frame_with_delta(None, 0.),
        )
        .await;
        compare_transition(&mut app, &ctx, &mut renderer, "cancel-draft").await;
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision,
            revision
        );
        assert_eq!(
            renderer.external_images().stats().images,
            images,
            "dynamic fallback must not leak viewport targets"
        );
    });
}
