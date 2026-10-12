//! Real small Metal lifecycle checks; Host alone submits/polls one shared device.
use super::*;
use math::Vec2;
use render::{
    RenderContext, core::frame_resources::FrameResourceBudget,
    ui::external_image::ExternalImageRegistry,
};
fn image_id() -> ExternalImageId {
    static ID: std::sync::OnceLock<ExternalImageId> = std::sync::OnceLock::new();
    *ID.get_or_init(ExternalImageId::new)
}
fn poll(context: &RenderContext<'_>) {
    context
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
}
fn retire(preview: &mut TraceRecipePreview, admitted: &mut usize) {
    preview
        .retire_with_image_admission(
            |bytes| {
                assert!(bytes <= 32 * 32 * 64);
                *admitted += bytes;
                Ok(bytes)
            },
            |image, bytes| {
                assert!(bytes > 0);
                Ok(Arc::new(image))
            },
        )
        .unwrap();
}
fn frame(
    context: &RenderContext<'_>,
    images: &mut ExternalImageRegistry,
    preview: &mut TraceRecipePreview,
    submit: bool,
    allowance: TraceRecipeAllowance,
) -> TraceRecipeFrameWork {
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    let mut resources = FrameResourceBudget::new(Default::default());
    let work = preview
        .encode(
            &mut UiGpuFrame {
                context,
                encoder: &mut encoder,
                pins: &mut pins,
                images,
                resources: &mut resources,
                logical_size: Vec2::splat(64.),
                physical_size: (64, 64),
                scale_factor: 1.,
            },
            image_id(),
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(64.)),
            allowance,
        )
        .unwrap();
    if submit {
        context
            .device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
    }
    work
}
fn pump_complete(
    context: &RenderContext<'_>,
    images: &mut ExternalImageRegistry,
    preview: &mut TraceRecipePreview,
    admitted: &mut usize,
) {
    for _ in 0..128 {
        poll(context);
        retire(preview, admitted);
        frame(
            context,
            images,
            preview,
            true,
            TraceRecipeAllowance {
                start_job: true,
                encode_batch: true,
            },
        );
        if preview.status().state == TraceRecipeState::Complete {
            return;
        }
    }
    panic!("Trace did not complete: {:?}", preview.status());
}
fn output_pixels(context: &RenderContext<'_>, images: &ExternalImageRegistry) -> Vec<u8> {
    let target = images.get(image_id()).unwrap();
    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("trace producer resolve evidence"),
        size: 64 * 64 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    target.pin_frame(&mut pins).unwrap();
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
                bytes_per_row: Some(256),
                rows_per_image: Some(64),
            },
        },
        wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
    );
    context
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |v| {
        tx.send(v).unwrap();
    });
    poll(context);
    rx.recv().unwrap().unwrap();
    let pixels = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    pixels
}
#[test]
#[ignore = "exclusive small Metal functional window required"]
fn trace_recipe_gpu_shared_frame_lifecycle() {
    let context = pollster::block_on(async {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::METAL;
        let instance = Arc::new(wgpu::Instance::new(descriptor));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("Trace Recipe test Host adapter: {:?}", adapter.get_info());
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        RenderContext::new(instance, device, queue, None, None)
    });
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut images = ui.external_images_mut();
    let base =
        Arc::new(TraceRecipePreviewData::new_from_host(tests::fixture(), Arc::new(())).unwrap());
    let mut preview = TraceRecipePreview::default();
    preview.set_data(Some(base.clone())).unwrap();
    let denied = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(denied.waiting_admission && !denied.encoded_batch);
    assert!(preview.active.is_none());
    let mut admitted = 0;
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    assert!(admitted > 0);
    assert_eq!(preview.status().completed_spp, 2);
    assert_eq!(preview.status().presented.unwrap().size, (32, 32));
    let before = output_pixels(&context, &images);
    assert!(
        before
            .chunks_exact(4)
            .any(|p| p[0] > 0 || p[1] > 0 || p[2] > 0)
    );
    let epoch = preview.status().working_epoch;
    let brighter = Arc::new(
        TraceRecipePreviewData::new_from_host(
            tests::changed(&base, |d| d.settings.output.exposure_ev = 2.),
            Arc::new(()),
        )
        .unwrap(),
    );
    preview.set_data(Some(brighter.clone())).unwrap();
    let work = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(work.resolved && !work.encoded_batch);
    assert_eq!(preview.status().working_epoch, epoch);
    assert_eq!(preview.status().completed_spp, 2);
    let after = output_pixels(&context, &images);
    assert_ne!(before, after);
    if let Ok(directory) = std::env::var("CELL_TRACE_RECIPE_EVIDENCE_DIR") {
        for (name, bytes) in [("ev0", &before), ("ev2", &after)] {
            image::save_buffer(
                std::path::Path::new(&directory).join(format!("{name}.png")),
                bytes,
                64,
                64,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    eprintln!(
        "exposure preserves epoch {:?}/SPP2; resolved pixels differ",
        epoch
    );
    let more = Arc::new(
        TraceRecipePreviewData::new_from_host(
            tests::changed(&brighter, |d| d.settings.output.samples_per_pixel = 4),
            Arc::new(()),
        )
        .unwrap(),
    );
    preview.set_data(Some(more.clone())).unwrap();
    preview.set_paused(true);
    let work = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        TraceRecipeAllowance {
            start_job: true,
            encode_batch: true,
        },
    );
    assert!(!work.encoded_batch);
    assert_eq!(preview.status().state, TraceRecipeState::Paused);
    preview.set_paused(false);
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    assert_eq!(preview.status().completed_spp, 4);
    assert_eq!(preview.status().working_epoch, epoch);
    let camera = Arc::new(
        TraceRecipePreviewData::new_from_host(
            tests::changed(&more, |d| d.settings.camera.position[0] += 0.5),
            Arc::new(()),
        )
        .unwrap(),
    );
    preview.set_data(Some(camera.clone())).unwrap();
    assert_eq!(preview.status().completed_spp, 0);
    poll(&context);
    retire(&mut preview, &mut admitted);
    assert_ne!(preview.status().working_epoch, epoch);
    // A is visible; publish B, then request C before retiring B's receipt.
    for _ in 0..64 {
        frame(
            &context,
            &mut images,
            &mut preview,
            true,
            TraceRecipeAllowance {
                start_job: true,
                encode_batch: true,
            },
        );
        if preview
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .publication_pending()
        {
            break;
        }
        poll(&context);
        retire(&mut preview, &mut admitted);
    }
    assert!(
        preview
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .publication_pending()
    );
    let b_key = camera.key().clone();
    let b_weak = Arc::downgrade(&camera);
    let c = Arc::new(
        TraceRecipePreviewData::new_from_host(
            tests::changed(&camera, |d| d.settings.camera.position[0] += 0.5),
            Arc::new(()),
        )
        .unwrap(),
    );
    preview.set_data(Some(c.clone())).unwrap();
    drop(camera);
    poll(&context);
    retire(&mut preview, &mut admitted);
    let state = preview.status();
    assert_eq!(state.presented_source.as_ref(), Some(&b_key));
    assert_eq!(state.desired.as_ref(), Some(c.key()));
    assert_eq!(state.completed_spp, 0);
    assert_ne!(state.working_epoch, state.presented.map(|view| view.epoch));
    assert!(
        preview
            .retained_inputs()
            .iter()
            .any(|data| std::sync::Weak::ptr_eq(&Arc::downgrade(data), &b_weak))
    );
    assert!(b_weak.upgrade().is_some());
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    assert_eq!(preview.status().presented_source.as_ref(), Some(c.key()));
    assert!(b_weak.upgrade().is_none());
    eprintln!(
        "A front -> B publication -> C reset keeps exact B key/DTO until C replaces front, then B Weak expires"
    );
    let next = Arc::new(
        TraceRecipePreviewData::new_from_host(
            tests::changed(&c, |d| d.settings.camera.position[0] += 0.25),
            Arc::new(()),
        )
        .unwrap(),
    );
    preview.set_data(Some(next)).unwrap();
    poll(&context);
    retire(&mut preview, &mut admitted);
    // Abandon a real encoded batch without submission. No receipt can claim completion.
    let work = frame(
        &context,
        &mut images,
        &mut preview,
        false,
        TraceRecipeAllowance {
            start_job: true,
            encode_batch: true,
        },
    );
    assert!(work.encoded_batch);
    assert!(
        preview
            .retire_with_image_admission(|_| Ok(()), |image, ()| Ok(Arc::new(image)))
            .unwrap_err()
            .contains("abandoned")
    );
    assert_eq!(preview.status().state, TraceRecipeState::Failed);
    for _ in 0..8 {
        poll(&context);
        retire(&mut preview, &mut admitted);
        if !preview.has_retiring_work() {
            break;
        }
    }
    assert!(!preview.has_retiring_work());
    // A cold source immediately clears display; late submitted work only retires.
    preview.set_data(None).unwrap();
    preview.set_data(Some(base.clone())).unwrap();
    frame(
        &context,
        &mut images,
        &mut preview,
        true,
        TraceRecipeAllowance {
            start_job: true,
            encode_batch: true,
        },
    );
    let mut cold_input = tests::changed(&base, |_| {});
    cold_input.key.lease.view_generation += 1;
    let cold = Arc::new(TraceRecipePreviewData::new_from_host(cold_input, Arc::new(())).unwrap());
    preview.set_data(Some(cold)).unwrap();
    assert!(preview.has_retiring_work());
    frame(
        &context,
        &mut images,
        &mut preview,
        true,
        TraceRecipeAllowance {
            start_job: true,
            encode_batch: true,
        },
    );
    assert!(preview.active.is_some() && preview.retiring.is_some());
    preview.cancel();
    frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(images.get(image_id()).is_none());
    let prior_admission = admitted;
    for _ in 0..16 {
        poll(&context);
        retire(&mut preview, &mut admitted);
        if !preview.has_retiring_work() {
            break;
        }
    }
    assert_eq!(preview.status().state, TraceRecipeState::Cancelled);
    assert!(!preview.has_retiring_work());
    assert_eq!(admitted, prior_admission);
    // Simulate terminal budget invalidation on this same Host. Finish actual GPU
    // work first, but deliberately leave its publication receipt unconsumed.
    // This is not a physical device-loss test and does not create another device.
    preview.set_data(None).unwrap();
    preview.set_data(Some(base.clone())).unwrap();
    for _ in 0..64 {
        poll(&context);
        retire(&mut preview, &mut admitted);
        frame(
            &context,
            &mut images,
            &mut preview,
            true,
            TraceRecipeAllowance {
                start_job: true,
                encode_batch: true,
            },
        );
        if preview
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .publication_pending()
        {
            break;
        }
    }
    poll(&context);
    assert!(
        preview
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .publication_pending()
    );
    let mut replacement = tests::changed(&base, |_| {});
    replacement.key.lease.view_generation += 10;
    preview
        .set_data(Some(Arc::new(
            TraceRecipePreviewData::new_from_host(replacement, Arc::new(())).unwrap(),
        )))
        .unwrap();
    assert!(
        preview
            .retiring
            .as_ref()
            .unwrap()
            .job
            .tracer
            .publication_pending()
    );
    frame(
        &context,
        &mut images,
        &mut preview,
        true,
        TraceRecipeAllowance {
            start_job: true,
            encode_batch: true,
        },
    );
    poll(&context);
    assert!(preview.active.is_some());
    let mut final_pins = context.device_resources().new_frame().unwrap();
    context.device_resources().budget().invalidate();
    assert!(!context.device_resources().budget().is_valid());
    assert!(
        preview
            .retire_with_image_admission(
                |_| Err::<(), _>("invalid domain must not allocate".into()),
                |_, ()| Err("invalid domain must not freeze".into()),
            )
            .unwrap_err()
            .contains("设备域已失效")
    );
    assert!(preview.retiring.is_none() && preview.active.is_none());
    assert!(!preview.has_retiring_work());
    assert_eq!(preview.status().state, TraceRecipeState::Failed);
    let mut replacement = tests::changed(&base, |_| {});
    replacement.key.lease.view_generation += 11;
    preview
        .set_data(Some(Arc::new(
            TraceRecipePreviewData::new_from_host(replacement, Arc::new(())).unwrap(),
        )))
        .unwrap();
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut resources = FrameResourceBudget::new(Default::default());
    let result = preview.encode(
        &mut UiGpuFrame {
            context: &context,
            encoder: &mut encoder,
            pins: &mut final_pins,
            images: &mut images,
            resources: &mut resources,
            logical_size: Vec2::splat(64.),
            physical_size: (64, 64),
            scale_factor: 1.,
        },
        image_id(),
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(64.)),
        TraceRecipeAllowance {
            start_job: true,
            encode_batch: true,
        },
    );
    assert!(result.unwrap_err().contains("同一设备域重新启动"));
    assert_eq!(preview.status().state, TraceRecipeState::Failed);
    assert!(preview.active.is_none() && preview.retiring.is_none());
    assert!(!preview.budget_deferred());
    eprintln!(
        "simulated terminal budget invalidation with pending publication clears old+active slots; same invalid domain rejects restart (not physical device loss)"
    );
    poll(&context);
    assert!(pollster::block_on(scope.pop()).is_none());
    eprintln!(
        "32x32 / 512-tile completion, pause/resume, hot reset, abandoned encoder, cancel retirement passed; CPU image bytes admitted={admitted}"
    );
}
