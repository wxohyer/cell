//! Actual graph execution/target accounting acceptance, shared by native and WebGPU.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use cell_graphics::paint_image::ExternalImageId;
use render::{RenderContext, UiMeshRenderer, core::resource_budget::*, three_d::*};
use std::sync::Arc;
async fn context() -> RenderContext<'static> {
    context_with_features(wgpu::Features::empty()).await
}
async fn context_with_features(required_features: wgpu::Features) -> RenderContext<'static> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance.request_adapter(&Default::default()).await.unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("View graph GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_features,
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .unwrap();
    RenderContext::new(instance, device, queue, None, None)
}
fn camera() -> StaticCamera {
    StaticCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0.; 3],
        forward: [0., 0., 1.],
    }
}
async fn wait(ctx: &RenderContext<'_>) {
    let (tx, rx) = flume::bounded(1);
    ctx.queue().on_submitted_work_done(move || {
        let _ = tx.send(());
    });
    #[cfg(not(target_arch = "wasm32"))]
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    rx.recv_async().await.unwrap();
}
fn view_bytes(ctx: &RenderContext<'_>) -> u64 {
    ctx.device_resources()
        .budget()
        .stats()
        .by_class
        .get(&ResourceClass::ViewTarget)
        .copied()
        .unwrap_or(0)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn compiled_stages_drive_overlay_and_target_submission_lifetime() {
    let ctx = context().await;
    let renderer = StaticSceneRenderer::try_new(&ctx, Default::default()).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let output = ui
        .external_images_mut()
        .create_target(
            ExternalImageId::new(),
            64,
            64,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )
        .unwrap();
    let baseline = view_bytes(&ctx);
    let mut commands = ctx.device().create_command_encoder(&Default::default());
    let calls = std::cell::Cell::new(0);
    renderer
        .encode_with_linear_overlay(
            &mut view,
            &mut commands,
            render::three_d::StaticSceneFrame {
                target: &output,
                camera: camera(),
                clear: [0.1, 0.2, 0.3, 0.5],
            },
            None,
            |_| calls.set(calls.get() + 1),
        )
        .unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(
        view.graph_pass_names(),
        ["Clear", "LinearOverlay", "Display"]
    );
    assert_eq!(view_bytes(&ctx) - baseline, 64 * 64 * 12);
    let signature = view.graph_signature();
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(commands.finish(), pins)
        .unwrap();
    view.release_targets();
    // Scene ownership has gone, but queue completion still owns its target accounting.
    assert_eq!(view_bytes(&ctx) - baseline, 64 * 64 * 12);
    wait(&ctx).await;
    assert_eq!(view_bytes(&ctx), baseline);
    let mut commands = ctx.device().create_command_encoder(&Default::default());
    renderer
        .encode(&mut view, &mut commands, &output, camera(), [0.; 4])
        .unwrap();
    assert_eq!(view.graph_pass_names(), ["Clear", "Display"]);
    assert_ne!(view.graph_signature(), signature);
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(commands.finish(), pins)
        .unwrap();
    wait(&ctx).await;
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn failed_resize_keeps_accepted_graph_targets_and_consumer_charge() {
    let ctx = context().await;
    let consumer = ctx
        .device_resources()
        .budget()
        .register_consumer(
            ConsumerKind::Scene,
            ConsumerBudgetLimits {
                max_working_set_bytes: 120 * 1024,
                ..Default::default()
            },
        )
        .unwrap();
    let renderer =
        StaticSceneRenderer::with_consumer(&ctx, Default::default(), consumer.clone()).unwrap();
    let mut view = StaticSceneView::new(&renderer, Default::default());
    view.set_raster_quality(cell_3d::display::QualityProfile::High);
    let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let small = ui
        .external_images_mut()
        .create_target(
            ExternalImageId::new(),
            64,
            64,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )
        .unwrap();
    let larger = ui
        .external_images_mut()
        .create_target(
            ExternalImageId::new(),
            96,
            96,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )
        .unwrap();
    let mut commands = ctx.device().create_command_encoder(&Default::default());
    renderer
        .encode(&mut view, &mut commands, &small, camera(), [0.; 4])
        .unwrap();
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(commands.finish(), pins)
        .unwrap();
    wait(&ctx).await;
    let signature = view.graph_signature();
    let stats = view.stats();
    // The consumer can admit the base frame but not another 32 KiB of AA.
    assert!(stats.filters.edge_antialiasing);
    assert_eq!(stats.aa_bytes, 0);
    assert_eq!(stats.display_draw_calls, 1);
    let charge = consumer.stats();
    let physical = view_bytes(&ctx);
    let texture_id = view.linear_color().unwrap().clone();
    let mut commands = ctx.device().create_command_encoder(&Default::default());
    assert!(matches!(
        renderer.encode(&mut view, &mut commands, &larger, camera(), [0.; 4]),
        Err(StaticRenderError::ResourceBudget(
            ResourceBudgetError::ConsumerBudgetExceeded
        ))
    ));
    assert_eq!(view.graph_signature(), signature);
    assert_eq!(view.stats(), stats);
    assert_eq!(consumer.stats(), charge);
    assert_eq!(view_bytes(&ctx), physical);
    assert_eq!(view.linear_color().unwrap().clone(), texture_id);
    assert_eq!(ctx.device_resources().budget().stats().reservations, 0);
    // Accepted output remains usable after failed admission.
    renderer
        .encode(&mut view, &mut commands, &small, camera(), [0.; 4])
        .unwrap();
    let mut pins = ctx.device_resources().new_frame().unwrap();
    renderer.pin_frame(&mut pins).unwrap();
    view.pin_frame(&mut pins).unwrap();
    ctx.device_resources()
        .submit_tracked(commands.finish(), pins)
        .unwrap();
    wait(&ctx).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn compiled_stages_drive_overlay_and_target_submission_lifetime_native() {
    pollster::block_on(compiled_stages_drive_overlay_and_target_submission_lifetime());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn failed_resize_keeps_accepted_graph_targets_and_consumer_charge_native() {
    pollster::block_on(failed_resize_keeps_accepted_graph_targets_and_consumer_charge());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires CELL_GPU_TIMING=1 and an adapter supporting timestamp queries"]
fn timing_and_high_aa_survive_view_release_until_submission_completes() {
    assert!(std::env::var_os("CELL_GPU_TIMING").is_some());
    pollster::block_on(async {
        let ctx = context_with_features(wgpu::Features::TIMESTAMP_QUERY).await;
        let renderer = StaticSceneRenderer::try_new(&ctx, Default::default()).unwrap();
        let mut view = StaticSceneView::new(&renderer, Default::default());
        view.set_raster_quality(cell_3d::display::QualityProfile::High);
        let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
        let output = ui
            .external_images_mut()
            .create_target(
                ExternalImageId::new(),
                64,
                64,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            )
            .unwrap();
        let readback = || {
            ctx.device_resources()
                .budget()
                .stats()
                .by_class
                .get(&ResourceClass::Readback)
                .copied()
                .unwrap_or(0)
        };
        let before = (view_bytes(&ctx), readback());
        let mut commands = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        // Three sample opportunities before any GPU work can finish. Only two
        // pairs of readback and resolve buffers may be allocated.
        for frame in 0..61 {
            renderer
                .encode(&mut view, &mut commands, &output, camera(), [0.; 4])
                .unwrap();
            view.pin_frame(&mut pins).unwrap();
            assert_eq!(readback() - before.1, if frame < 30 { 256 } else { 512 });
        }
        assert_eq!(view.graph_pass_names(), ["Clear", "Tonemap", "Display"]);
        view.release_targets();
        assert_eq!(view_bytes(&ctx) - before.0, 64 * 64 * 20);
        assert_eq!(readback() - before.1, 512);
        ctx.device_resources()
            .submit_tracked(commands.finish(), pins)
            .unwrap();
        wait(&ctx).await;
        assert_eq!((view_bytes(&ctx), readback()), before);
    });
}
