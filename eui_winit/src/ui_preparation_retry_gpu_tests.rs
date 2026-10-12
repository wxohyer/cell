//! Deterministic offscreen reproduction of a preparation retry scheduling gap.
//!
//! Real UI uploads, tracked submission admission, drawing and pixel readback are used.
//! The harness delays retirement of real submitted producer receipts until the encode
//! phase, making the otherwise timing-dependent interleaving deterministic. It does
//! not create a native window or establish the frequency of this interleaving there.
//! The baseline scheduler assertions retain the original gap proof. The same
//! rejection then exercises the production retry helper and restores the latest mesh.

use super::{
    completion_control_flow, host_submission_admission, host_submission_backpressure,
    resource_completion_epoch_progress, resource_completion_redraw,
    ui_preparation_retry::UiPreparationRetry,
};
use eui::{FontAtlas, Renderer, UiTextureAtlas};
use math::{Color32, Rect, Vec2};
use render::{
    DeviceResources, FramePolicy, FrameScheduler, RenderContext, UiMeshRenderer,
    core::{
        resource_budget::{DeviceBudgetLimits, ResourceBudgetError},
        upload_scheduler::{UploadLimits, UploadScheduler},
    },
};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 32;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

#[test]
fn only_backed_transient_submission_errors_request_a_retry() {
    for error in [
        ResourceBudgetError::Busy,
        ResourceBudgetError::LimitExceeded("submitted frame count exceeded"),
    ] {
        assert!(host_submission_backpressure(error, true));
        assert!(!host_submission_backpressure(error, false));
    }
    for error in [
        ResourceBudgetError::DeviceLost,
        ResourceBudgetError::WrongDomain,
        ResourceBudgetError::DeviceBudgetExceeded,
        ResourceBudgetError::ConsumerBudgetExceeded,
        ResourceBudgetError::LimitExceeded("frame resource pin count exceeded"),
    ] {
        assert!(!host_submission_backpressure(error, true));
    }
}

#[test]
#[ignore = "requires a real GPU: full queue admission and completion-backed frame recovery"]
fn full_queue_constructor_and_host_retry_recover_initialized_pixels() {
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let (send, receive) = std::sync::mpsc::channel();
        let limit = domain.budget().limits().max_inflight_frames;
        for _ in 0..limit {
            let receipt = domain.new_frame().unwrap().submit().unwrap();
            let encoder = ctx.device().create_command_encoder(&Default::default());
            ctx.queue().submit([encoder.finish()]);
            let send = send.clone();
            ctx.queue().on_submitted_work_done(move || {
                let _ = send.send(receipt);
            });
        }
        let error = host_submission_admission(domain).unwrap();
        assert_eq!(
            error,
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
        );
        assert!(host_submission_backpressure(
            error,
            domain.has_pending_frames()
        ));
        let mut retry = UiPreparationRetry::default();
        retry.rejected(error, domain.has_pending_frames());
        let wake = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let completed = wake.clone();
        ctx.queue().on_submitted_work_done(move || {
            completed.fetch_add(1, std::sync::atomic::Ordering::Release);
        });
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        assert_eq!(domain.budget().stats().submitted_frames, limit);
        assert!(!retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        retire_gpu(&ctx);
        assert_eq!(wake.load(std::sync::atomic::Ordering::Acquire), 1);
        // Receipts are consumed only after their real queue callback delivers them.
        for _ in 0..limit {
            assert!(
                receive
                    .recv_timeout(Duration::from_secs(1))
                    .unwrap()
                    .complete()
            );
        }
        assert_eq!(host_submission_admission(domain), None);
        assert!(retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        assert!(!retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        let font = FontAtlas::default_shared();
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let mesh = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(1.)),
                Some(Color32::from_rgb(255, 0, 0)),
                None,
            );
            paint.into_mesh()
        };
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&mesh))
            .unwrap();
        retry.prepared();
        retire_gpu(&ctx);
        // No viewport update: actual pixels exercise mapped constructor uniforms.
        let initialized = pixels(&ctx, &renderer, || {});
        assert_eq!(center(&initialized), [255, 0, 0, 255]);
        assert!(!domain.has_pending_frames());
        assert!(!retry.pending());
        domain.budget().invalidate();
        assert_eq!(
            host_submission_admission(domain),
            Some(ResourceBudgetError::DeviceLost)
        );
        eprintln!(
            "real full queue -> completion wake once -> admission restored -> initialized red pixels -> no pending retry"
        );
    });
}

async fn context() -> RenderContext<'static> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("UI preparation reproduction requires an actual offscreen GPU adapter");
    eprintln!(
        "UI preparation reproduction adapter: {:?}",
        adapter.get_info()
    );
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("UI preparation reproduction requires a real GPU device");
    // Keep the normal eight-frame domain. The experiment fills its actual slots,
    // rather than giving the renderer an artificial one-slot initialization budget.
    let resources = DeviceResources::new(instance, device, queue, DeviceBudgetLimits::default());
    RenderContext::from_device_resources(resources, None, None)
}

fn retire_gpu(ctx: &RenderContext<'_>) {
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .expect("UI preparation reproduction GPU wait failed");
}

/// Execute a producer-phase hook before composing the retained UI, as in Host::render.
/// Composition uses the production pin/encode/submit path. Successful submission is
/// evidence that the Host's submit-error-only deferred flag would remain false.
fn pixels(
    ctx: &RenderContext<'_>,
    renderer: &UiMeshRenderer,
    during_producer_encode: impl FnOnce(),
) -> Vec<u8> {
    let extent = wgpu::Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let target = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("UI preparation reproduction output"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("UI preparation reproduction pixels"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    during_producer_encode();
    renderer.pin_frame(&mut pins).unwrap();
    renderer.encode_to_view_with_grid(
        &mut encoder,
        &target.create_view(&Default::default()),
        wgpu::Color::BLACK,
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
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .expect("old coherent UI must submit successfully after producer retirement");
    let (send, receive) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    retire_gpu(ctx);
    receive
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let bytes = readback.slice(..).get_mapped_range().unwrap().to_vec();
    readback.unmap();
    bytes
}

fn center(bytes: &[u8]) -> &[u8] {
    let offset = ((HEIGHT / 2 * WIDTH + WIDTH / 2) * 4) as usize;
    &bytes[offset..offset + 4]
}

#[test]
#[ignore = "requires a real GPU; run serially as a controlled Host retry reproduction"]
fn preparation_failure_can_sleep_after_successful_old_frame() {
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let uploads = UploadScheduler::new(domain, UploadLimits::default()).unwrap();
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        let font = FontAtlas::default_shared();
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(WIDTH as f32, HEIGHT as f32));
        let old_mesh = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(rect, Some(Color32::from_rgb(0, 0, 255)), None);
            paint.into_mesh()
        };
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&old_mesh))
            .unwrap();
        retire_gpu(&ctx);
        let old_pixels = pixels(&ctx, &renderer, || {});
        assert_eq!(center(&old_pixels), [0, 0, 255, 255]);
        assert!(!domain.has_pending_frames());

        // CPU redraw has already produced this mesh. It differs only in vertex
        // color, so there is no atlas revision or geometry growth fallback here.
        let latest_cpu_mesh = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(rect, Some(Color32::from_rgb(255, 0, 0)), None);
            paint.into_mesh()
        };
        let producer_buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("controlled real producer submission"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut producer_receipts = Vec::new();
        for _ in 0..domain.budget().limits().max_inflight_frames {
            let mut pins = domain.new_frame().unwrap();
            renderer.pin_frame(&mut pins).unwrap();
            // Same public receipt/queue sequence as submit_tracked. Retirement
            // is controlled instead of being bound to its automatic callback.
            let receipt = pins.submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&producer_buffer, 0, None);
            ctx.queue().submit([encoder.finish()]);
            producer_receipts.push(receipt);
        }
        assert_eq!(
            domain.budget().stats().submitted_frames,
            producer_receipts.len()
        );
        let before_upload_generation = uploads.completion_generation();
        let had_pending_frames = domain.has_pending_frames();
        let error = renderer
            .prepare_frame(&ctx, &font, &images, Some(&latest_cpu_mesh))
            .expect_err("the real in-flight budget must reject preparation");
        assert_eq!(
            error,
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
        );
        let mut ui_retry = UiPreparationRetry::default();
        // Capture the same pre-prepare state and actual error as Host::update_ui.
        ui_retry.rejected(error, had_pending_frames);
        assert!(ui_retry.pending());
        assert!(!ui_retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        // The renderer still preserves this condition. Before the retry helper,
        // it had no corresponding demand after CPU dirtiness was consumed.
        let has_uploaded_mesh = false;
        assert_eq!(
            renderer.current_frame_stats(false).vertices,
            old_mesh.vertices.len() as u64
        );
        let retained_pixels = pixels(&ctx, &renderer, || {
            retire_gpu(&ctx);
            for receipt in producer_receipts {
                assert!(receipt.complete());
            }
            assert!(!domain.has_pending_frames());
        });
        assert_eq!(
            retained_pixels, old_pixels,
            "failed prepare must preserve coherent old pixels"
        );
        assert_eq!(center(&retained_pixels), [0, 0, 255, 255]);
        assert!(
            ui_retry.pending(),
            "successful old-frame submission must not erase UI retry demand"
        );
        // pixels() submitted successfully; the production submit-error-only
        // retry flag has no reason to become true in this interleaving.
        assert!(!domain.has_pending_frames());
        let completed = uploads
            .collect_completed()
            .saturating_add(uploads.collect_unused());
        assert_eq!(completed, 0);
        assert_eq!(uploads.completion_generation(), before_upload_generation);
        assert_eq!(uploads.work_status().queued_jobs, 0);
        let mut resource_ready_pending = false;
        assert!(!resource_completion_redraw(
            true,
            completed > 0
                || resource_completion_epoch_progress(
                    before_upload_generation,
                    before_upload_generation,
                    uploads.completion_generation(),
                ),
            &mut resource_ready_pending,
        ));
        let mut scheduler = FrameScheduler::new(60);
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            completion_control_flow(
                scheduler.control_flow(),
                domain.has_pending_frames(),
                std::time::Instant::now()
            ),
            winit::event_loop::ControlFlow::Wait
        ));
        eprintln!(
            "reproduction: latest CPU=red, retained GPU=blue, preparation pending={}, old submission=Ok, shared completion unchanged, Dirty=Wait",
            !has_uploaded_mesh
        );

        // The new independent demand now gives exactly one wake, even though the
        // old frame succeeded and neither input nor shared uploads changed.
        assert!(ui_retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        assert!(!ui_retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        // Reuse the same already-consumed CPU mesh: no second input/invalidation
        // is needed to retry production preparation and recover actual pixels.
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&latest_cpu_mesh))
            .unwrap();
        ui_retry.prepared();
        assert!(!ui_retry.pending());
        retire_gpu(&ctx);
        let recovered = pixels(&ctx, &renderer, || {});
        assert_eq!(center(&recovered), [255, 0, 0, 255]);
        assert_ne!(recovered, retained_pixels);
        assert!(!domain.has_pending_frames());
        assert!(!ui_retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
        eprintln!(
            "recovery: production retry gave one wake, same CPU mesh prepared, actual GPU=red, successful preparation cleared demand, Dirty=Wait"
        );
    });
}
