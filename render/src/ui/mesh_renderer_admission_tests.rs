//! A real queue whose completion receipts are consumed at a controlled boundary.
//! No receipt is completed before its actual on_submitted_work_done callback.
use super::*;
use crate::core::{device_resources::DeviceResources, resource_budget::DeviceBudgetLimits};
use std::time::Duration;

#[test]
#[ignore = "requires a real GPU: constructor during bounded queue backpressure"]
fn construction_at_full_queue_keeps_busy_resources_until_real_completion() {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("constructor admission adapter: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let domain = DeviceResources::new(instance, device, queue, DeviceBudgetLimits::default());
        let ctx = RenderContext::from_device_resources(domain.clone(), None, None);
        let consumer = domain
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())
            .unwrap();
        let scope = UiResourceScope::new(domain.clone(), consumer).unwrap();
        let lease = scope.allocate(ResourceClass::Geometry, 4).unwrap();
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("constructor admission pinned producer"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (send, receive) = std::sync::mpsc::channel();
        let limit = domain.budget().limits().max_inflight_frames;
        for _ in 0..limit {
            let mut pins = domain.new_frame().unwrap();
            pins.retain_resource(&lease).unwrap();
            let receipt = pins.submit().unwrap();
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            encoder.clear_buffer(&buffer, 0, None);
            ctx.queue().submit([encoder.finish()]);
            let send = send.clone();
            ctx.queue().on_submitted_work_done(move || {
                let _ = send.send(receipt);
            });
        }
        drop(lease);
        assert_eq!(domain.budget().stats().physical_bytes, 4);
        assert!(!domain.has_submission_capacity());
        let mut renderer = UiMeshRenderer::new_with_format(&ctx, TextureFormat::Rgba8UnormSrgb);
        assert_eq!(renderer.logical_size, Vec2::splat(1.));
        assert_eq!(renderer.translation, Vec2::ZERO);
        assert_eq!(renderer.resource_error, None);
        assert_eq!(domain.budget().stats().submitted_frames, limit);
        assert!(!renderer.update_viewport_translated(&ctx, Vec2::splat(64.), Vec2::ZERO));
        assert_eq!(renderer.logical_size, Vec2::splat(1.));
        assert_eq!(
            renderer.resource_error,
            Some(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        drop(renderer);
        assert_eq!(domain.budget().stats().physical_bytes, 4);
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
            .unwrap();
        // GPU completion alone cannot drop a receipt held by its consumer.
        assert_eq!(domain.budget().stats().submitted_frames, limit);
        assert_eq!(domain.budget().stats().physical_bytes, 4);
        for _ in 0..limit {
            assert!(
                receive
                    .recv_timeout(Duration::from_secs(1))
                    .unwrap()
                    .complete()
            );
        }
        assert_eq!(domain.budget().stats().submitted_frames, 0);
        assert_eq!(domain.budget().stats().physical_bytes, 0);
        assert!(domain.has_submission_capacity());
        eprintln!(
            "full queue constructor succeeded without submission; busy lease retired only after actual queue callbacks"
        );
    });
}
