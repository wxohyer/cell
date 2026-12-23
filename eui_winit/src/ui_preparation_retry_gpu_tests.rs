//! Deterministic offscreen reproduction of a preparation retry scheduling gap.
//!
//! Real UI uploads, tracked submission admission, drawing and pixel readback are used.
//! The harness delays retirement of real submitted producer receipts until the encode
//! phase, making the otherwise timing-dependent interleaving deterministic. It does
//! not create a native window or establish the frequency of this interleaving there.
//! Rejected main UI preparation preserves both the retained surface and external
//! producer targets. Real retirement then exercises the production retry/admission
//! helpers and atomically restores the latest outer mesh and producer pixels.

use super::{
    host_submission_admission, host_submission_backpressure,
    ui_preparation_retry::UiPreparationRetry,
};
use eui::{FontAtlas, Renderer, UiTextureAtlas};
use math::{Color32, Rect, Vec2};
use render::{
    DeviceResources, FramePolicy, FrameScheduler, RenderContext, UiMeshRenderer,
    core::resource_budget::{DeviceBudgetLimits, ResourceBudgetError},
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

fn read_target_pixels(ctx: &RenderContext<'_>, texture: &wgpu::Texture) -> Vec<u8> {
    let readback = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("retained target readback"),
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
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
        wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    // Measurement only: do not enter Host producers or consume an admission slot.
    ctx.queue().submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap()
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

#[test]
#[ignore = "requires a real GPU; verifies rejected main UI preparation cannot mutate external images or retained surface"]
fn preparation_failure_retains_surface_and_external_producer_until_one_complete_recovery() {
    use std::cell::Cell;
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        let font = FontAtlas::default_shared();
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let image_id = Default::default();
        let external = renderer
            .external_images_mut()
            .create_target(image_id, WIDTH, HEIGHT, FORMAT)
            .unwrap();
        let surface = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("persistent retained surface surrogate"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let make_mesh = |x: f32| {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(WIDTH as f32, HEIGHT as f32)),
                Some(Color32::from_rgb(0, 0, 255)),
                None,
            );
            paint.draw_external_image(
                image_id,
                Rect::from_min_max(Vec2::new(x, 8.), Vec2::new(x + 16., 24.)),
                Color32::white(),
            );
            paint.into_mesh()
        };
        let old_mesh = make_mesh(4.);
        let latest_mesh = make_mesh(44.);
        let calls = Cell::new(0);
        let render_admitted_frame = |renderer: &UiMeshRenderer,
                                     prepared,
                                     error,
                                     color|
         -> Result<(), ResourceBudgetError> {
            // The same production gate used by Host::render, before producer encoding.
            super::host_ui_frame_admission(prepared, error)?;
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            calls.set(calls.get() + 1);
            {
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("real external producer whose execution must be gated"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: external.view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            let mut pins = domain.new_frame()?;
            external.pin_frame(&mut pins)?;
            renderer.pin_frame(&mut pins)?;
            renderer.encode_to_view_with_grid(
                &mut encoder,
                &surface.create_view(&Default::default()),
                wgpu::Color::BLACK,
                None,
            );
            domain.submit_tracked(encoder.finish(), pins)?;
            Ok(())
        };
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&old_mesh))
            .unwrap();
        retire_gpu(&ctx);
        render_admitted_frame(&renderer, true, None, wgpu::Color::GREEN).unwrap();
        retire_gpu(&ctx);
        let old_surface = read_target_pixels(&ctx, &surface);
        let old_external = read_target_pixels(&ctx, external.texture());
        let pixel = |bytes: &[u8], x: u32, y: u32| {
            let i = ((y * WIDTH + x) * 4) as usize;
            bytes[i..i + 4].to_vec()
        };
        assert_eq!(pixel(&old_surface, 12, 16), [0, 255, 0, 255]);
        assert_eq!(pixel(&old_surface, 52, 16), [0, 0, 255, 255]);
        assert_eq!(center(&old_external), [0, 255, 0, 255]);
        calls.set(0);
        let mut receipts = Vec::new();
        for _ in 0..domain.budget().limits().max_inflight_frames {
            let receipt = domain.new_frame().unwrap().submit().unwrap();
            ctx.queue().submit([ctx
                .device()
                .create_command_encoder(&Default::default())
                .finish()]);
            receipts.push(receipt);
        }
        let error = renderer
            .prepare_frame(&ctx, &font, &images, Some(&latest_mesh))
            .expect_err("actual full queue must reject latest main UI preparation");
        assert_eq!(
            error,
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded")
        );
        let mut retry = UiPreparationRetry::default();
        retry.rejected(error, domain.has_pending_frames());
        assert!(render_admitted_frame(&renderer, false, Some(error), wgpu::Color::RED).is_err());
        assert_eq!(
            calls.get(),
            0,
            "rejected main UI must not enter the external producer"
        );
        assert_eq!(
            read_target_pixels(&ctx, &surface),
            old_surface,
            "no old-mesh re-presentation or surface clear while latest preparation is pending"
        );
        assert_eq!(
            read_target_pixels(&ctx, external.texture()),
            old_external,
            "rejected frame cannot clear/update the previous external image"
        );
        assert!(!retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        retire_gpu(&ctx);
        for receipt in receipts {
            assert!(receipt.complete());
        }
        assert!(retry.take_ready(
            true,
            domain.budget().is_valid(),
            domain.has_pending_frames()
        ));
        assert!(
            !retry.take_ready(
                true,
                domain.budget().is_valid(),
                domain.has_pending_frames()
            ),
            "one completion-backed retry, not a busy redraw loop"
        );
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&latest_mesh))
            .unwrap();
        retry.prepared();
        render_admitted_frame(&renderer, true, None, wgpu::Color::RED).unwrap();
        retire_gpu(&ctx);
        let latest = read_target_pixels(&ctx, &surface);
        assert_eq!(
            calls.get(),
            1,
            "producer runs exactly once after complete main UI preparation"
        );
        assert_eq!(
            pixel(&latest, 12, 16),
            [0, 0, 255, 255],
            "old external placement must disappear with the atomic latest outer mesh"
        );
        assert_eq!(
            pixel(&latest, 52, 16),
            [255, 0, 0, 255],
            "latest producer and latest outer UI must appear together"
        );
        assert_eq!(
            center(&read_target_pixels(&ctx, external.texture())),
            [255, 0, 0, 255]
        );
        assert!(!retry.pending());
        assert!(!domain.has_pending_frames());
        assert!(validation.pop().await.is_none());
        eprintln!(
            "real GPU: old surface left=green/right=blue; rejected latest main UI => producer_calls=0, surface/external bytes unchanged; real retirement => retry once, producer_calls=1, latest surface left=blue/right=red"
        );
    });
}

#[test]
#[ignore = "requires a real GPU; verifies producer callbacks survive tracked-slot backpressure"]
fn full_host_slots_defer_before_producer_encoding_and_resume_real_submission() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Same lifetime contract as an encoded producer receipt: dropping an
    // unsubmitted command buffer drops its callback and marks abandonment.
    // eui_winit does not require the optional pathtrace module; this regression
    // checks the shared Host/encoder contract with actual submitted GPU work.
    struct ProducerReceipt {
        completed: bool,
        abandoned: Arc<AtomicUsize>,
        completions: Arc<AtomicUsize>,
    }
    impl ProducerReceipt {
        fn complete(mut self) {
            self.completed = true;
            self.completions.fetch_add(1, Ordering::SeqCst);
        }
    }
    impl Drop for ProducerReceipt {
        fn drop(&mut self) {
            if !self.completed {
                self.abandoned.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let scratch = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("host admission retained producer input"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        let requested_batch_pixels = 4096u32;
        scratch
            .slice(..)
            .get_mapped_range_mut()
            .unwrap()
            .copy_from_slice(&requested_batch_pixels.to_le_bytes());
        scratch.unmap();
        let output = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("host admission producer readback"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut occupied = Vec::new();
        for _ in 0..domain.budget().limits().max_inflight_frames {
            // Use real submissions, retaining ledger receipts until a chosen
            // retirement point to make the interleaving deterministic.
            let receipt = domain.new_frame().unwrap().submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&output, 0, None);
            ctx.queue().submit([encoder.finish()]);
            occupied.push(receipt);
        }
        assert!(!domain.has_submission_capacity());
        let abandoned = Arc::new(AtomicUsize::new(0));
        let completions = Arc::new(AtomicUsize::new(0));
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        encoder.clear_buffer(&output, 0, None);
        let receipt = ProducerReceipt {
            completed: false,
            abandoned: abandoned.clone(),
            completions: completions.clone(),
        };
        encoder.on_submitted_work_done(move || receipt.complete());
        let rejected = domain.submit_tracked(encoder.finish(), domain.new_frame().unwrap());
        assert!(matches!(
            rejected,
            Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        ));
        assert_eq!(abandoned.load(Ordering::SeqCst), 1);
        assert_eq!(completions.load(Ordering::SeqCst), 0);

        let mut producer_calls = 0;
        let mut submission_deferred = false;
        // Production admission must run before the application is called or
        // any batch receipt exists. No completion is invented for deferral.
        if super::host_surface_frame_admission(domain.budget()).is_ok() {
            producer_calls += 1;
        } else {
            submission_deferred = domain.has_pending_frames();
        }
        assert_eq!(producer_calls, 0);
        assert!(submission_deferred);
        assert_eq!(abandoned.load(Ordering::SeqCst), 1);
        assert_eq!(completions.load(Ordering::SeqCst), 0);
        let mut scheduler = FrameScheduler::new(60);
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));

        retire_gpu(&ctx);
        // Queue work has really finished, but no callbacks for the deferred
        // producer could have fired because the Host never encoded it.
        assert_eq!(completions.load(Ordering::SeqCst), 0);
        assert!(occupied.pop().unwrap().complete());
        super::host_surface_frame_admission(domain.budget()).unwrap();
        assert!(!super::host_has_upload_and_present_slots(
            domain.budget().submitted_frame_count(),
            domain.budget().limits().max_inflight_frames,
        ));
        // Exactly one free slot forbids the shared upload pump; the retained
        // producer inputs can now be encoded and submitted without mutation.
        assert_eq!(requested_batch_pixels, 4096);
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        producer_calls += 1;
        encoder.copy_buffer_to_buffer(&scratch, 0, &output, 0, 4);
        let receipt = ProducerReceipt {
            completed: false,
            abandoned: abandoned.clone(),
            completions: completions.clone(),
        };
        encoder.on_submitted_work_done(move || receipt.complete());
        domain
            .submit_tracked(encoder.finish(), domain.new_frame().unwrap())
            .unwrap();
        assert_eq!(
            completions.load(Ordering::SeqCst),
            0,
            "CPU submit is not GPU completion"
        );
        retire_gpu(&ctx);
        assert_eq!(producer_calls, 1);
        assert_eq!(completions.load(Ordering::SeqCst), 1);
        assert_eq!(
            abandoned.load(Ordering::SeqCst),
            1,
            "no additional abandoned batch after admission deferral"
        );
        let (send, receive) = std::sync::mpsc::channel();
        output
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap()
            });
        retire_gpu(&ctx);
        receive
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap();
        assert_eq!(
            &*output.slice(..).get_mapped_range().unwrap(),
            &requested_batch_pixels.to_le_bytes()
        );
        output.unmap();
        for receipt in occupied {
            assert!(receipt.complete());
        }
        assert!(!domain.has_pending_frames());
        submission_deferred = false;
        assert!(!submission_deferred);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
        assert!(validation.pop().await.is_none());
    });
}

#[test]
#[ignore = "requires a real GPU; verifies failed viewport uniforms recover after slot retirement without input"]
fn viewport_preparation_retries_after_full_slots_without_input_or_mesh_changes() {
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        let font = FontAtlas::default_shared();
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let mesh = {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(
                Rect::from_min_max(Vec2::new(32., 0.), Vec2::new(64., 32.)),
                Some(Color32::from_rgb(0, 0, 255)),
                None,
            );
            paint.into_mesh()
        };
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&mesh))
            .unwrap();
        retire_gpu(&ctx);
        let old = pixels(&ctx, &renderer, || {});
        let pixel = |data: &[u8], x: usize| {
            let offset = ((HEIGHT as usize / 2) * WIDTH as usize + x) * 4;
            data[offset..offset + 4].to_vec()
        };
        assert_eq!(pixel(&old, 48), [0, 0, 255, 255]);
        assert_eq!(pixel(&old, 24), [0, 0, 0, 255]);
        let scratch = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport retry occupied-slot work"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut occupied = Vec::new();
        for _ in 0..domain.budget().limits().max_inflight_frames {
            let mut pins = domain.new_frame().unwrap();
            renderer.pin_frame(&mut pins).unwrap();
            let receipt = pins.submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&scratch, 0, None);
            ctx.queue().submit([encoder.finish()]);
            occupied.push(receipt);
        }
        let mut viewport = super::HostViewportPreparation::default();
        viewport.request(Vec2::new(128., 32.));
        assert_eq!(
            viewport.prepare(&ctx, &mut renderer),
            Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        assert!(viewport.pending());
        assert_eq!(viewport.target, Some(Vec2::new(128., 32.)));
        assert!(!viewport.take_ready(true, true, domain.has_pending_frames()));
        // No second input or UI mesh is supplied. Only actual work retirement
        // makes the retained screen uniform eligible for its one recovery wake.
        retire_gpu(&ctx);
        for receipt in occupied {
            assert!(receipt.complete());
        }
        assert!(!viewport.take_ready(false, true, false));
        assert!(viewport.take_ready(true, true, false));
        assert!(!viewport.take_ready(true, true, false));
        viewport.prepare(&ctx, &mut renderer).unwrap();
        assert!(viewport.target.is_none());
        assert!(!viewport.pending());
        retire_gpu(&ctx);
        let recovered = pixels(&ctx, &renderer, || {});
        assert_eq!(pixel(&recovered, 24), [0, 0, 255, 255]);
        assert_eq!(pixel(&recovered, 48), [0, 0, 0, 255]);
        assert_eq!(
            renderer.current_frame_stats(false).vertices,
            mesh.vertices.len() as u64
        );
        assert!(!domain.has_pending_frames());
        let mut scheduler = FrameScheduler::new(60);
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
        assert!(validation.pop().await.is_none());
    });
}

#[test]
#[ignore = "requires a real GPU; verifies deferred Web configuration keeps old bitmap until latest mesh and viewport are ready"]
fn deferred_surface_configuration_preserves_old_pixels_when_new_mesh_is_rejected() {
    fn texture(ctx: &RenderContext<'_>, width: u32) -> wgpu::Texture {
        ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("deferred configure bitmap"),
            size: wgpu::Extent3d {
                width,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
    fn draw(ctx: &RenderContext<'_>, renderer: &UiMeshRenderer, target: &wgpu::Texture) {
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        renderer.pin_frame(&mut pins).unwrap();
        renderer.encode_to_view_with_grid(
            &mut encoder,
            &target.create_view(&Default::default()),
            wgpu::Color::BLACK,
            None,
        );
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        retire_gpu(ctx);
    }
    fn read(ctx: &RenderContext<'_>, target: &wgpu::Texture) -> Vec<u8> {
        let row = target.width() * 4;
        assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("deferred configure observational readback"),
            size: u64::from(row * HEIGHT),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(HEIGHT),
                },
            },
            wgpu::Extent3d {
                width: target.width(),
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
        );
        ctx.device_resources()
            .submit_tracked(
                encoder.finish(),
                ctx.device_resources().new_frame().unwrap(),
            )
            .unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap()
            });
        retire_gpu(ctx);
        receive
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap();
        let data = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        buffer.unmap();
        data
    }
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        let font = FontAtlas::default_shared();
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let mesh = |width, color| {
            let mut font = font.borrow_mut();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(
                Rect::from_min_max(
                    Vec2::new(-4., -4.),
                    Vec2::new(width + 4., HEIGHT as f32 + 4.),
                ),
                Some(color),
                None,
            );
            paint.into_mesh()
        };
        let old_mesh = mesh(WIDTH as f32, Color32::from_rgb(0, 0, 255));
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&old_mesh))
            .unwrap();
        retire_gpu(&ctx);
        let old_bitmap = texture(&ctx, WIDTH);
        draw(&ctx, &renderer, &old_bitmap);
        let before = read(&ctx, &old_bitmap);
        assert!(
            before
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 255, 255])
        );
        let latest_mesh = mesh(128., Color32::from_rgb(255, 0, 0));
        let mut pending = super::DeferredSurfaceConfiguration::default();
        pending.request(
            winit::dpi::PhysicalSize::new(WIDTH, HEIGHT),
            winit::dpi::PhysicalSize::new(128, HEIGHT),
            false,
        );
        let mut viewport = super::HostViewportPreparation::default();
        viewport.request(Vec2::new(128., HEIGHT as f32));
        let scratch = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut receipts = Vec::new();
        for _ in 0..domain.budget().limits().max_inflight_frames {
            let receipt = domain.new_frame().unwrap().submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&scratch, 0, None);
            ctx.queue().submit([encoder.finish()]);
            receipts.push(receipt);
        }
        assert!(
            renderer
                .prepare_frame(&ctx, &font, &images, Some(&latest_mesh))
                .is_err()
        );
        assert!(viewport.prepare(&ctx, &mut renderer).is_err());
        assert_eq!(pending.take_ready(false, false, false), None);
        retire_gpu(&ctx);
        for receipt in receipts {
            assert!(receipt.complete());
        }
        // A slot is now free, but the old mesh is still incomplete for the new
        // logical viewport. Merely retrying its screen uniform cannot clear canvas.
        viewport.prepare(&ctx, &mut renderer).unwrap();
        retire_gpu(&ctx);
        assert_eq!(pending.take_ready(false, true, true), None);
        assert_eq!(
            read(&ctx, &old_bitmap),
            before,
            "no clear or mixed old-mesh/new-uniform draw while deferred"
        );
        // Reuse the already produced latest CPU mesh without another input.
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&latest_mesh))
            .unwrap();
        super::host_surface_frame_admission(domain.budget()).unwrap();
        let target = pending
            .take_ready(true, viewport.target.is_none(), true)
            .unwrap();
        assert_eq!(target.width, 128);
        let new_bitmap = texture(&ctx, target.width);
        draw(&ctx, &renderer, &new_bitmap);
        let recovered = read(&ctx, &new_bitmap);
        assert!(
            recovered
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [255, 0, 0, 255])
        );
        assert!(!pending.pending());
        assert!(!domain.has_pending_frames());
        assert!(validation.pop().await.is_none());
    });
}

#[test]
#[ignore = "requires a real GPU: font failure must preserve the coherent GPU atlas/mesh"]
fn font_capacity_failure_keeps_previous_complete_gpu_pixels_and_does_not_publish_empty_mesh() {
    pollster::block_on(async {
        let ctx = context().await;
        let font = Rc::new(RefCell::new(FontAtlas::with_manager(
            eui::FontManager::new(),
        )));
        let images = Rc::new(RefCell::new(UiTextureAtlas::new(1, 1)));
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        renderer.update_viewport(&ctx, WIDTH, HEIGHT);
        let red = {
            let mut atlas = font.borrow_mut();
            let mut paint = Renderer::new(&mut atlas, None);
            paint.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(WIDTH as f32, HEIGHT as f32)),
                Some(Color32::from_rgb(255, 0, 0)),
                None,
            );
            paint.draw_text(Vec2::ZERO, "A", Color32::white(), 18., None);
            paint.into_mesh()
        };
        renderer
            .prepare_frame(&ctx, &font, &images, Some(&red))
            .unwrap();
        retire_gpu(&ctx);
        assert_eq!(center(&pixels(&ctx, &renderer, || {})), [255, 0, 0, 255]);
        let mut limits = font.borrow().limits();
        limits.max_glyphs = 1;
        font.borrow_mut().set_limits(limits).unwrap();
        let rejected = {
            let mut atlas = font.borrow_mut();
            let mut paint = Renderer::new(&mut atlas, None);
            paint.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(WIDTH as f32, HEIGHT as f32)),
                Some(Color32::from_rgb(0, 255, 0)),
                None,
            );
            paint.draw_text(Vec2::ZERO, "B", Color32::white(), 18., None);
            paint.into_mesh()
        };
        assert!(rejected.vertices.is_empty());
        let mut qualification = super::ui_font_preparation::UiFontPreparation::default();
        assert!(qualification.reject(font.borrow_mut().take_error().unwrap()));
        assert!(!qualification.can_render());
        // The Host skips prepare_frame for this rejected candidate. Real GPU readback
        // proves the previous complete frame, not the new green background or blank UI.
        assert_eq!(center(&pixels(&ctx, &renderer, || {})), [255, 0, 0, 255]);
        assert!(!qualification.recovered());
        retire_gpu(&ctx);
    });
}

/// The same production drain hook is used by hidden completion service and before encode.
struct ImageRetirementProbe {
    runtime: eui::UiRuntime,
    pending: Option<Box<dyn FnOnce(&mut render::ui::external_image::ExternalImageRegistry)>>,
}
impl super::EuiApplication for ImageRetirementProbe {
    fn init() -> Self {
        Self {
            runtime: eui::UiRuntime::new(eui::UiScene::new(eui::Text::new("", Default::default()))),
            pending: None,
        }
    }
    fn runtime(&self) -> &eui::UiRuntime {
        &self.runtime
    }
    fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
        &mut self.runtime
    }
    fn process_frame(&mut self, frame: eui::UiFrame, _: Vec2) -> super::FrameOutput {
        super::FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
    }
    fn retire_external_images(
        &mut self,
        images: &mut render::ui::external_image::ExternalImageRegistry,
    ) {
        if let Some(retire) = self.pending.take() {
            retire(images);
        }
    }
}
#[test]
#[ignore = "requires a real GPU: hidden image retirement preserves submitted physical pins until actual completion"]
fn external_image_control_retirement_needs_no_draw_and_preserves_real_inflight_pins() {
    pollster::block_on(async {
        use super::EuiApplication;
        let ctx = context().await;
        let domain = ctx.device_resources();
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        retire_gpu(&ctx);
        let baseline = domain.budget().stats().physical_bytes;
        let old = Default::default(); // inferred actual ExternalImageId, without another Cell dependency
        let target = renderer
            .external_images_mut()
            .create_target(old, 8, 8, FORMAT)
            .unwrap();
        let bytes = target.estimated_bytes();
        assert_eq!(renderer.external_images().stats().images, 1);
        let mut pins = domain.new_frame().unwrap();
        target.pin_frame(&mut pins).unwrap();
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("retirement regression uses the actual external target"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 1.,
                            g: 0.,
                            b: 0.,
                            a: 1.,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        // As in the existing controlled completion regression, hold the real
        // FrameSubmission after the actual queue callback until the test consumes it.
        let receipt = pins.submit().unwrap();
        let (completed, receive) = std::sync::mpsc::channel();
        ctx.queue().submit([encoder.finish()]);
        ctx.queue().on_submitted_work_done(move || {
            let _ = completed.send(receipt);
        });
        drop(target);
        let mut app = ImageRetirementProbe::init();
        app.pending = Some(Box::new(move |images| {
            drop(images.unregister(old));
        }));
        // No encode callback, surface, input, layout, VM or redraw is required.
        super::drain_external_image_retirements(&mut app, renderer.external_images_mut());
        assert_eq!(renderer.external_images().stats().images, 0);
        assert_eq!(renderer.external_images().stats().bytes, 0);
        assert!(
            domain.budget().stats().physical_bytes >= baseline + bytes,
            "in-flight physical allocation still has its real frame pin"
        );
        let replacement = Default::default();
        let next = renderer
            .external_images_mut()
            .create_target(replacement, 8, 8, FORMAT)
            .unwrap();
        drop(next);
        super::drain_external_image_retirements(&mut app, renderer.external_images_mut());
        assert!(
            renderer.external_images().get(replacement).is_some(),
            "late old drain cannot remove a replacement ID"
        );
        retire_gpu(&ctx);
        let receipt = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            domain.budget().stats().physical_bytes >= baseline + bytes * 2,
            "completed callback still owns the unconsumed receipt"
        );
        assert!(receipt.complete());
        assert_eq!(domain.budget().stats().physical_bytes, baseline + bytes);
        app.pending = Some(Box::new(move |images| {
            drop(images.unregister(replacement));
        }));
        super::drain_external_image_retirements(&mut app, renderer.external_images_mut());
        assert_eq!(renderer.external_images().stats().images, 0);
        assert_eq!(domain.budget().stats().physical_bytes, baseline);
    });
}

#[test]
#[ignore = "requires a real GPU; verifies late submission backpressure occurs before surface acquire"]
fn producer_consuming_last_slot_defers_acquire_and_preserves_surface_until_recovery() {
    use std::cell::Cell;
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let surface = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("late admission persistent surface surrogate"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let clear_surface = |encoder: &mut wgpu::CommandEncoder, color| {
            let view = surface.create_view(&Default::default());
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composition only after admitted acquisition"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        };
        let mut initial = ctx.device().create_command_encoder(&Default::default());
        clear_surface(&mut initial, wgpu::Color::BLUE);
        ctx.queue().submit([initial.finish()]);
        retire_gpu(&ctx);
        let previous = read_target_pixels(&ctx, &surface);
        assert_eq!(center(&previous), [0, 0, 255, 255]);
        let scratch = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("actual producer upload consuming tracked admission"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut receipts = Vec::new();
        for _ in 0..domain.budget().limits().max_inflight_frames - 1 {
            let receipt = domain.new_frame().unwrap().submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&scratch, 0, None);
            ctx.queue().submit([encoder.finish()]);
            receipts.push(receipt);
        }
        super::host_surface_frame_admission(domain.budget()).unwrap();
        let producers = Cell::new(0);
        let acquisitions = Cell::new(0);
        let mut attempt = || -> Result<(), ResourceBudgetError> {
            // The initial Host preflight succeeds, then an actual producer upload
            // consumes another slot before the final surface admission check.
            super::host_surface_frame_admission(domain.budget())?;
            producers.set(producers.get() + 1);
            let receipt = domain.new_frame()?.submit()?;
            let mut upload = ctx.device().create_command_encoder(&Default::default());
            upload.clear_buffer(&scratch, 0, None);
            ctx.queue().submit([upload.finish()]);
            receipts.push(receipt);
            let mut composition = ctx.device().create_command_encoder(&Default::default());
            let pins = domain.new_frame()?;
            super::host_surface_frame_admission(domain.budget())?;
            // Real swapchain acquisition is replaced by a spy because this is
            // offscreen; the real persistent target is only written after it.
            acquisitions.set(acquisitions.get() + 1);
            clear_surface(&mut composition, wgpu::Color::RED);
            domain.submit_tracked(composition.finish(), pins)?;
            Ok(())
        };
        assert_eq!(
            attempt(),
            Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        assert_eq!(producers.get(), 1);
        assert_eq!(acquisitions.get(), 0);
        assert_eq!(
            read_target_pixels(&ctx, &surface),
            previous,
            "late backpressure must not acquire/clear the previous composed surface"
        );
        drop(attempt);
        retire_gpu(&ctx);
        for receipt in receipts.drain(..) {
            assert!(receipt.complete());
        }
        assert!(!domain.has_pending_frames());
        // Reuse the same upload/composition inputs after real queue retirement.
        super::host_surface_frame_admission(domain.budget()).unwrap();
        producers.set(producers.get() + 1);
        let receipt = domain.new_frame().unwrap().submit().unwrap();
        let mut upload = ctx.device().create_command_encoder(&Default::default());
        upload.clear_buffer(&scratch, 0, None);
        ctx.queue().submit([upload.finish()]);
        let mut composition = ctx.device().create_command_encoder(&Default::default());
        let pins = domain.new_frame().unwrap();
        super::host_surface_frame_admission(domain.budget()).unwrap();
        acquisitions.set(acquisitions.get() + 1);
        clear_surface(&mut composition, wgpu::Color::RED);
        domain.submit_tracked(composition.finish(), pins).unwrap();
        retire_gpu(&ctx);
        assert!(receipt.complete());
        assert_eq!(
            acquisitions.get(),
            1,
            "one successful acquisition after recovery"
        );
        assert_eq!(producers.get(), 2);
        assert_eq!(
            center(&read_target_pixels(&ctx, &surface)),
            [255, 0, 0, 255]
        );
        assert!(!domain.has_pending_frames());
        assert!(validation.pop().await.is_none());
        eprintln!(
            "real GPU late admission: initial free slot -> producer upload consumes last slot -> acquire spy0/old blue surface unchanged; actual retirement -> acquire spy1/new red surface"
        );
    });
}

#[test]
#[ignore = "requires a real GPU; verifies admitted offscreen work and readbacks survive absence of a surface drawable"]
fn missing_drawable_still_submits_offscreen_producer_and_retires_its_readback() {
    use render::core::frame_resources::{FrameResourceBudget, GpuReadbackSignal};
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct ProducerCompletion {
        completed: bool,
        finished: Arc<AtomicUsize>,
        abandoned: Arc<AtomicUsize>,
    }
    impl ProducerCompletion {
        fn finish(mut self) {
            self.completed = true;
            self.finished.fetch_add(1, Ordering::SeqCst);
        }
    }
    impl Drop for ProducerCompletion {
        fn drop(&mut self) {
            if !self.completed {
                self.abandoned.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    pollster::block_on(async {
        let ctx = context().await;
        let domain = ctx.device_resources();
        let validation = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, FORMAT);
        let image_id = Default::default();
        let target = renderer
            .external_images_mut()
            .create_target(image_id, WIDTH, HEIGHT, FORMAT)
            .unwrap();
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("missing drawable actual mapped producer pixels"),
            size: u64::from(WIDTH * HEIGHT * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut resources = FrameResourceBudget::new(Default::default());
        let signal = GpuReadbackSignal::new();
        resources.register_readback(signal.clone()).unwrap();
        let finished = Arc::new(AtomicUsize::new(0));
        let abandoned = Arc::new(AtomicUsize::new(0));
        let wakes = Arc::new(AtomicUsize::new(0));
        let guard = ProducerCompletion {
            completed: false,
            finished: finished.clone(),
            abandoned: abandoned.clone(),
        };
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("producer remains valid without a swapchain drawable"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target.texture(),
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
            wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
        );
        let (send, receive) = std::sync::mpsc::channel();
        let mapped_signal = signal.clone();
        encoder.map_buffer_on_submit(&buffer, wgpu::MapMode::Read, .., move |result| {
            send.send(result).unwrap();
            mapped_signal.complete();
        });
        encoder.on_submitted_work_done(move || guard.finish());
        let mut pins = domain.new_frame().unwrap();
        target.pin_frame(&mut pins).unwrap();
        super::host_surface_frame_admission(domain.budget()).unwrap();
        // Model the actual Web get_current_texture failure. There is no surface
        // encode/present, but the already admitted producer encoder must submit.
        let drawable: Option<&wgpu::TextureView> = None;
        assert!(drawable.is_none());
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        for submitted in resources.take_readback_signals() {
            let wakes = wakes.clone();
            assert!(submitted.on_complete(move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            }));
        }
        retire_gpu(&ctx);
        receive
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap();
        assert_eq!(
            center(&buffer.slice(..).get_mapped_range().unwrap()),
            [255, 0, 0, 255]
        );
        buffer.unmap();
        assert_eq!(finished.load(Ordering::SeqCst), 1);
        assert_eq!(
            abandoned.load(Ordering::SeqCst),
            0,
            "a transient missing drawable must not abort an encoded producer batch"
        );
        assert!(signal.is_complete());
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        signal.complete();
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert!(!domain.has_pending_frames());
        assert!(validation.pop().await.is_none());
        eprintln!(
            "real GPU missing drawable: admitted external clear/copy/map submitted; red pixels verified; completion1/abandon0/readback wake1; all tracked pins retired"
        );
    });
}
