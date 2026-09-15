//! Real queue-completion bridge for the R09 ledger. Other renderer allocations migrate in R10+.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use render::{DeviceResources, RenderContext, core::resource_budget::*};
use std::sync::Arc;

async fn domain() -> Arc<DeviceResources> {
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
        .unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("Device domain GPU: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .unwrap();
    DeviceResources::new(
        instance,
        device,
        queue,
        DeviceBudgetLimits {
            max_physical_bytes: 256,
            ..Default::default()
        },
    )
}
fn key() -> PhysicalKey {
    PhysicalKey {
        digest: [1; 32],
        representation: [2; 32],
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn shared_contexts_retire_accounted_buffer_after_their_submission() {
    let domain = domain().await;
    let a = RenderContext::from_device_resources(domain.clone(), None, None);
    let b = RenderContext::from_device_resources(domain.clone(), None, None);
    assert!(Arc::ptr_eq(a.device_resources(), b.device_resources()));
    assert!(Arc::ptr_eq(&a.shared_device(), &b.shared_device()));
    let budget = domain.budget();
    let ca = budget
        .register_consumer(ConsumerKind::Scene, Default::default())
        .unwrap();
    let cb = budget
        .register_consumer(ConsumerKind::Asset, Default::default())
        .unwrap();
    let info = ResourceInfo {
        class: ResourceClass::Geometry,
        bytes: 128,
    };
    let pa = budget.reserve(&ca, key(), info).unwrap();
    // The reservation precedes this actual, precisely sized engine-visible buffer allocation.
    let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("r09.accounted.probe"),
        size: info.bytes,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let ra = pa.commit().unwrap();
    let rb = budget.reserve(&cb, key(), info).unwrap().commit().unwrap();
    assert_eq!(budget.stats().physical_bytes, 128);
    let mut pins = domain.new_frame().unwrap();
    pins.retain_resource(&ra).unwrap();
    pins.retain_resource(&rb).unwrap();
    let mut encoder = domain.device().create_command_encoder(&Default::default());
    encoder.clear_buffer(&buffer, 0, None);
    // wgpu owns the encoded reference; the engine's pins must continue charging that work.
    drop(buffer);
    drop(ra);
    drop(rb);
    assert_eq!(budget.stats().physical_bytes, 128);
    let index = domain.submit_tracked(encoder.finish(), pins).unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    #[cfg(target_arch = "wasm32")]
    {
        let _ = index;
        let (tx, rx) = flume::bounded(1);
        domain.queue().on_submitted_work_done(move || {
            let _ = tx.try_send(());
        });
        rx.recv_async().await.unwrap();
    }
    assert_eq!(budget.stats().physical_bytes, 0);
    assert_eq!(budget.stats().submitted_frames, 0);
    assert!(!domain.has_pending_frames());
    assert_eq!(ca.stats().working_set_bytes, 0);
    assert_eq!(cb.stats().working_set_bytes, 0);
    // Reconfiguring a surface-less test context is not terminal device loss.
    assert!(budget.is_valid());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn tracked_submit_rejects_a_foreign_budget_even_with_the_same_generation() {
    let domain = domain().await;
    let foreign = DeviceBudget::new(domain.budget().generation(), Default::default());
    let pins = FramePins::new(&foreign).unwrap();
    let command = domain
        .device()
        .create_command_encoder(&Default::default())
        .finish();
    assert!(matches!(
        domain.submit_tracked(command, pins),
        Err(ResourceBudgetError::WrongDomain)
    ));
    assert_eq!(domain.budget().stats().submitted_frames, 0);
    assert_eq!(foreign.stats().submitted_frames, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shared_contexts_retire_accounted_buffer_after_their_submission_native() {
    pollster::block_on(shared_contexts_retire_accounted_buffer_after_their_submission());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn tracked_submit_rejects_a_foreign_budget_even_with_the_same_generation_native() {
    pollster::block_on(tracked_submit_rejects_a_foreign_budget_even_with_the_same_generation());
}
