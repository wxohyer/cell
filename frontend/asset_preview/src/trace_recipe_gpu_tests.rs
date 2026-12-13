//! 真实小尺寸 Metal 生命周期检查；只有 Host 提交/轮询一个共享设备。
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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(150);
    while std::time::Instant::now() < deadline {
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
        match preview.status().state {
            TraceRecipeState::Complete => return,
            TraceRecipeState::Preparing => std::thread::sleep(std::time::Duration::from_millis(5)),
            _ => {}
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
fn metal_context() -> RenderContext<'static> {
    pollster::block_on(async {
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
    })
}

#[test]
#[ignore = "requires a real Metal device"]
fn model_bounce_edits_only_restart_sampling_on_actual_changes() {
    let context = metal_context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut images = ui.external_images_mut();
    let mut input = tests::fixture();
    input.key.version.asset = input.key.model.asset;
    let data = Arc::new(TraceRecipePreviewData::new_from_host(input, Arc::new(())).unwrap());
    let mut preview = TraceRecipePreview::default();
    let mut controls = crate::model_controls::ModelControlState::default();
    preview.set_model_sampling(&controls);
    preview.set_data(Some(data.clone())).unwrap();
    preview.set_model_camera(data.camera());
    let mut admitted = 0;
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    let original = output_pixels(&context, &images);
    let mut front = preview.status().presented.unwrap();
    let uploaded = preview
        .active
        .as_ref()
        .unwrap()
        .job
        .tracer
        .preparation_progress();
    for depth in [3, 6] {
        controls.trace_bounces = depth;
        preview.set_model_sampling(&controls);
        assert_eq!(preview.status().completed_spp, 0);
        assert!(preview.status().presented.is_none());
        assert!(preview.retiring.is_none());
        let job = &preview.active.as_ref().unwrap().job;
        assert_eq!(job.tracer.preparation_progress(), uploaded);
        assert_eq!(job.settings.max_bounces, u32::from(depth));
        assert_eq!(job.settings.diffuse_bounces, u32::from(depth));
        assert_eq!(job.settings.glossy_bounces, u32::from(depth));
        assert_eq!(job.settings.roulette_start, if depth == 3 { 3 } else { 2 });
        assert_eq!(job.settings.conservative_roulette, depth > 3);
        pump_complete(&context, &mut images, &mut preview, &mut admitted);
        let next = preview.status().presented.unwrap();
        assert!(next.epoch > front.epoch);
        assert_eq!(next.host_view_tag, front.host_view_tag + 1);
        assert!(Arc::ptr_eq(preview.retained_inputs()[0], &data));
        preview.set_model_sampling(&controls);
        assert_eq!(preview.status().working_epoch, Some(next.epoch));
        assert_eq!(preview.status().completed_spp, 2);
        front = next;
    }
    assert_eq!(output_pixels(&context, &images), original);
    for target in [4, 2] {
        preview.set_model_target(target);
        pump_complete(&context, &mut images, &mut preview, &mut admitted);
        assert_eq!(preview.status().target_spp, target);
        assert_eq!(preview.status().completed_spp, target);
        assert!(Arc::ptr_eq(preview.retained_inputs()[0], &data));
        assert_eq!(
            preview
                .active
                .as_ref()
                .unwrap()
                .job
                .tracer
                .preparation_progress(),
            uploaded
        );
    }
}

#[test]
#[ignore = "requires a real Metal device"]
fn model_camera_reuses_uploaded_scene_and_exposure_only_resolves() {
    let context = metal_context();
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut images = ui.external_images_mut();
    let data =
        Arc::new(TraceRecipePreviewData::new_from_host(tests::fixture(), Arc::new(())).unwrap());
    let mut preview = TraceRecipePreview::default();
    preview.set_data(Some(data.clone())).unwrap();
    preview.set_model_camera(data.camera());
    preview.set_model_exposure(0.);
    let mut admitted = 0;
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    let original = preview.status().presented.unwrap();
    let raw = output_pixels(&context, &images);
    let prepared = preview
        .active
        .as_ref()
        .unwrap()
        .job
        .tracer
        .preparation_progress();
    assert_eq!(prepared.0, prepared.1);

    preview.set_model_exposure(2.);
    let work = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(work.resolved && !work.encoded_batch);
    assert_eq!(preview.status().completed_spp, 2);
    assert_eq!(preview.status().working_epoch, Some(original.epoch));
    let before_move = output_pixels(&context, &images);
    assert_ne!(before_move, raw);

    let mut switch = |profile| {
        preview.set_model_display_profile(profile);
        let work = frame(
            &context,
            &mut images,
            &mut preview,
            true,
            Default::default(),
        );
        assert!(work.resolved && !work.encoded_batch);
        assert_eq!(preview.status().completed_spp, 2);
        assert_eq!(preview.status().working_epoch, Some(original.epoch));
        output_pixels(&context, &images)
    };
    let filmic = switch(Some(TraceDisplayProfile::Filmic));
    assert_ne!(filmic, before_move);
    let linear = switch(Some(
        cell_3d::render_recipe::RecipeDisplayProfile::LinearClamp.into(),
    ));
    assert_ne!(filmic, linear);
    assert_eq!(switch(None), before_move);
    let before_move = switch(Some(TraceDisplayProfile::Filmic));
    assert_eq!(before_move, filmic);
    let cached = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(!cached.resolved && !cached.encoded_batch);

    // A paused orbit edit holds the last Trace image and starts no new sample.
    preview.set_paused(true);

    for x in [0.1, 0.2, 0.3] {
        let mut camera = data.camera();
        camera.position[0] += x;
        preview.set_model_camera(camera);
    }
    assert!(preview.status().presented.is_none());
    assert_eq!(preview.status().completed_spp, 0);
    assert!(preview.retiring.is_none());
    assert_eq!(
        preview
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .preparation_progress(),
        prepared
    );
    let work = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(!work.resolved && work.sampling_pixels.is_none());
    assert_eq!(output_pixels(&context, &images), before_move);

    preview.set_paused(false);
    let work = frame(
        &context,
        &mut images,
        &mut preview,
        true,
        Default::default(),
    );
    assert!(!work.resolved && !work.encoded_batch);
    assert_eq!(output_pixels(&context, &images), before_move);
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    let latest = preview.status().presented.unwrap();
    assert!(latest.epoch > original.epoch);
    assert!(latest.host_view_tag > original.host_view_tag);
    assert!((latest.camera.position[0] - data.camera().position[0] - 0.3).abs() < 1e-6);
    assert_eq!(preview.status().completed_spp, 2);
    assert_eq!(
        preview
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .preparation_progress(),
        prepared
    );
    assert!(Arc::ptr_eq(
        preview.active.as_ref().unwrap().data.prepared(),
        data.prepared()
    ));
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "exclusive small Metal functional window required"]
fn trace_recipe_gpu_shared_frame_lifecycle() {
    let context = metal_context();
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
    // A 正在显示；发布 B，再于消费 B 回执前请求 C。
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
    // 放弃已真实编码但未提交的批次，任何回执都不能声称完成。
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
    // 冷来源立即清空显示；迟到的已提交工作只允许退休。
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
    // 在同一 Host 模拟预算终止失效。先完成真实 GPU 工作，
    // 有意保留未消费发布回执；这不是真实设备丢失测试，也不创建另一设备。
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

#[test]
#[ignore = "requires a real Metal device"]
fn model_drag_keeps_complete_pixels_until_the_next_sweep() {
    let context = metal_context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut images = ui.external_images_mut();
    let data =
        Arc::new(TraceRecipePreviewData::new_from_host(tests::fixture(), Arc::new(())).unwrap());
    let mut preview = TraceRecipePreview::default();
    preview.set_data(Some(data.clone())).unwrap();
    preview.set_model_camera(data.camera());
    preview.set_model_exposure(0.);
    preview.set_model_denoise(render::pathtrace::GpuDenoiseMode::Standard);
    let mut admitted = 0;
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    let old = output_pixels(&context, &images);
    let mut camera = data.camera();
    camera.position[0] += 0.3;
    preview.set_model_camera(camera);
    let allowance = TraceRecipeAllowance {
        start_job: true,
        encode_batch: true,
    };
    // 32 x 32 pixels in two batches, like a full-size model viewport.
    for _ in 0..2 {
        poll(&context);
        retire(&mut preview, &mut admitted);
        let work = frame(&context, &mut images, &mut preview, true, allowance);
        assert_eq!(work.sampling_pixels, Some(512));
        let pixels = output_pixels(&context, &images);
        let changed = pixels.iter().zip(&old).filter(|(a, b)| a != b).count();
        assert_eq!(
            changed, 0,
            "unpublished camera overwrote the displayed image"
        );
        assert!(!work.resolved);
        camera.position[0] += 0.1;
        preview.set_model_camera(camera);
    }
    poll(&context);
    retire(&mut preview, &mut admitted);
    let work = frame(&context, &mut images, &mut preview, true, allowance);
    assert!(work.resolved && !work.encoded_batch);
    assert!(output_pixels(&context, &images) != old);
    assert_eq!(preview.active.as_ref().unwrap().job.camera, camera);
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    assert_eq!(preview.status().presented.unwrap().camera, camera);
    assert!(output_pixels(&context, &images) != old);
}

#[test]
#[ignore = "requires a real Metal device"]
fn model_interactive_resize_preserves_complete_front_and_restarts_at_physical_size() {
    let context = metal_context();
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut images = ui.external_images_mut();
    let data =
        Arc::new(TraceRecipePreviewData::new_from_host(tests::fixture(), Arc::new(())).unwrap());
    let mut preview = TraceRecipePreview::default();
    preview.set_data(Some(data.clone())).unwrap();
    let mut camera = data.camera();
    preview.set_model_camera(camera);
    preview.set_model_exposure(0.);
    preview.set_model_denoise(render::pathtrace::GpuDenoiseMode::Standard);
    let viewport = |moving: bool| {
        ModelViewport::new(Vec2::splat(32.), 2., 8192, 1., moving.then_some(262_144)).unwrap()
    };
    let allowance = TraceRecipeAllowance {
        start_job: true,
        encode_batch: true,
    };
    let mut admitted = 0;
    preview.set_model_viewport(viewport(false));
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    assert_eq!(preview.status().presented.unwrap().size, (64, 64));
    let original = output_pixels(&context, &images);

    for step in 0..2 {
        camera.position[0] += 0.2;
        assert!(preview.set_model_camera(camera));
        preview.set_model_viewport(viewport(true));
        pump_complete(&context, &mut images, &mut preview, &mut admitted);
        let moving = preview.status().presented.unwrap();
        assert_eq!(moving.size, (32, 32));
        assert_eq!(moving.camera, camera);
        let front = output_pixels(&context, &images);
        assert_ne!(front, original);
        assert!(front.chunks_exact(4).any(|p| p[..3] != [0; 3]));
        preview.set_model_viewport(viewport(false));
        poll(&context);
        retire(&mut preview, &mut admitted);
        // Interrupt the first return to full size with an in-flight tile.
        let work = frame(&context, &mut images, &mut preview, true, allowance);
        assert_eq!(work.sampling_pixels, Some(512));
        assert!(!work.resolved);
        if step == 1 {
            assert_eq!(output_pixels(&context, &images), front);
        }
    }
    pump_complete(&context, &mut images, &mut preview, &mut admitted);
    let restored = preview.status().presented.unwrap();
    assert_eq!(restored.size, (64, 64));
    assert_eq!(restored.camera, camera);
    assert_eq!(admitted, 0);
    assert!(Arc::ptr_eq(
        preview.active.as_ref().unwrap().data.prepared(),
        data.prepared()
    ));
    poll(&context);
    assert!(!frame(&context, &mut images, &mut preview, true, allowance).resolved);
    preview.set_model_exposure(1.);
    assert!(frame(&context, &mut images, &mut preview, false, allowance).resolved);
    assert!(frame(&context, &mut images, &mut preview, true, allowance).resolved);
    poll(&context);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[cfg(feature = "pathtrace-denoise-oidn")]
#[test]
#[ignore = "requires Metal and CELL_OIDN_LIBRARY pointing to a trusted OIDN 2 library"]
fn model_final_oidn_preserves_sampling_and_rejects_late_frames() {
    exercise_model_final_oidn(false);
}

#[cfg(feature = "pathtrace-denoise-oidn")]
#[test]
#[ignore = "requires Apple Silicon and CELL_OIDN_LIBRARY with Metal and CPU plugins"]
fn model_final_oidn_metal_reuses_warm_filter_and_falls_back_when_busy() {
    exercise_model_final_oidn(true);
}

#[cfg(feature = "pathtrace-denoise-oidn")]
fn exercise_model_final_oidn(require_metal: bool) {
    use crate::render_recipe_document::RecipeTraceView;
    use render::core::gpu_work::{GpuWorkPriority, GpuWorkScheduler};
    use render::pathtrace::GpuDenoiseMode;
    use std::sync::atomic::AtomicUsize;

    configure_model_oidn(
        std::env::var_os("CELL_OIDN_LIBRARY")
            .expect("OIDN library")
            .into(),
    );
    assert!(model_oidn_available());
    let context = metal_context();
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut images = ui.external_images_mut();
    let mut view = RecipeTraceView::new();
    view.enabled = true;
    view.qualified = true;
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    view.set_host_waker(Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));
    let data =
        Arc::new(TraceRecipePreviewData::new_from_host(tests::fixture(), Arc::new(())).unwrap());
    view.producer.set_data(Some(data.clone())).unwrap();
    let mut camera = data.camera();
    view.producer.set_model_camera(camera);
    // The Host authorizes 32² but the display and readback are 64².
    view.producer
        .set_model_viewport(ModelViewport::new(Vec2::splat(32.), 2., 8192, 1., None).unwrap());
    view.producer.set_model_denoise(GpuDenoiseMode::Standard);
    view.producer.set_model_exposure(0.);
    let blocked_upload = std::cell::Cell::new(false);
    let block_filter = std::cell::Cell::new(false);
    let held = std::cell::Cell::new(None);
    let tick = |v: &mut RecipeTraceView, images: &mut ExternalImageRegistry| {
        poll(&context);
        v.retire_after_host_poll().unwrap();
        if block_filter.get()
            && v.producer
                .active
                .as_ref()
                .is_some_and(|a| a.reading_final() && a.job.image.is_some())
        {
            let client = context
                .device_resources()
                .shared(GpuWorkScheduler::default)
                .register(GpuWorkPriority::Interactive);
            held.set(Some(client.try_acquire().expect("other viewport owns GPU")));
            block_filter.set(false);
        }
        let mut encoder = context.device().create_command_encoder(&Default::default());
        let mut pins = context.device_resources().new_frame().unwrap();
        let mut resources = FrameResourceBudget::new(Default::default());
        let block = !blocked_upload.get()
            && v.producer
                .active
                .as_ref()
                .is_some_and(|a| a.job.pending_denoised_cpu_bytes() != 0);
        if block {
            resources
                .reserve_dynamic_upload(resources.upload_remaining())
                .unwrap();
        }
        let resolved = v
            .encode(
                &mut UiGpuFrame {
                    context: &context,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images,
                    resources: &mut resources,
                    logical_size: Vec2::splat(32.),
                    physical_size: (64, 64),
                    scale_factor: 2.,
                },
                image_id(),
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(32.)),
                true,
            )
            .unwrap();
        if block {
            assert!(!resolved && !v.producer.last_encode_had_batch());
            assert!(resources.should_continue(v.frame_demand(true), false));
            blocked_upload.set(true);
        }
        context
            .device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        for signal in resources.take_readback_signals() {
            let wake = v.wake.clone().unwrap();
            signal.on_complete(move || wake());
        }
        resolved
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let until =
        |v: &mut RecipeTraceView, images: &mut ExternalImageRegistry, done: fn(&Active) -> bool| {
            loop {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{:?} {}",
                    v.producer.status(),
                    v.producer.final_status()
                );
                let resolved = tick(v, images);
                if v.producer.active.as_ref().is_some_and(done) {
                    return resolved;
                }
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
        };
    until(&mut view, &mut images, |a| a.job.is_complete());
    let raw = output_pixels(&context, &images);
    let original = view.producer.status().presented.unwrap();
    // A denied optional operation must keep the live frame and avoid retries.
    view.producer.set_final_denoise(true, false);
    view.producer.prepare_final(0);
    assert!(view.producer.final_status().contains("预算"));
    assert!(!tick(&mut view, &mut images));
    assert_eq!(output_pixels(&context, &images), raw);
    view.producer.set_final_denoise(false, false);
    view.producer.set_final_denoise(true, false);
    until(&mut view, &mut images, |a| !a.worker_idle());
    assert!(!view.frame_demand(true).cpu_preparation_pending);
    assert_eq!(output_pixels(&context, &images), raw);
    // Move before consuming the result, including when it is already queued.
    camera.position[0] += 0.4;
    view.producer.set_model_camera(camera);
    view.producer.set_final_denoise(false, false);
    until(&mut view, &mut images, |a| {
        a.job.is_complete() && a.worker_idle()
    });
    assert_eq!(view.producer.status().presented.unwrap().camera, camera);
    assert_ne!(view.producer.status().working_epoch, Some(original.epoch));
    let gpu = output_pixels(&context, &images);
    assert_ne!(gpu, raw);
    assert!(
        !view
            .producer
            .active
            .as_ref()
            .unwrap()
            .job
            .tracer
            .has_denoised_image()
    );
    let epoch = view.producer.status().working_epoch;
    poll(&context);
    view.producer.set_final_denoise(true, false);
    if require_metal {
        // Control the cold-start race independently of sample count, then
        // check that the same-size session survives a navigation gesture.
        view.producer.prepare_metal();
        while !view.producer.active.as_ref().unwrap().metal_ready() {
            assert!(std::time::Instant::now() < deadline, "Metal did not warm");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        view.producer.set_final_denoise(true, true);
        assert!(view.producer.active.as_ref().unwrap().metal_ready());
        view.producer.set_final_denoise(true, false);
    }
    until(&mut view, &mut images, |a| !a.worker_idle());
    assert!(until(&mut view, &mut images, |a| a
        .job
        .tracer
        .has_denoised_image()));
    assert_eq!(view.producer.status().working_epoch, epoch);
    assert_eq!(view.producer.status().completed_spp, 2);
    assert!(blocked_upload.get());
    assert_ne!(output_pixels(&context, &images), gpu);
    assert_eq!(view.producer.retained_image_cpu_bytes().unwrap(), 0);
    assert!(!tick(&mut view, &mut images));
    assert!(!view.producer.needs_encode());
    eprintln!("First displayed frame: {}", view.producer.final_status());
    if require_metal {
        assert!(view.producer.final_status().ends_with("Metal"));
        view.producer.set_final_denoise(true, true);
        assert!(tick(&mut view, &mut images));
        view.producer.set_final_denoise(true, false);
        block_filter.set(true);
        until(&mut view, &mut images, |a| !a.worker_idle());
        assert!(!block_filter.get());
        until(&mut view, &mut images, |a| a.worker_idle());
        drop(held.take().expect("keep GPU busy through CPU retry"));
        until(&mut view, &mut images, |a| {
            a.job.tracer.has_denoised_image()
        });
        assert!(view.producer.final_status().ends_with("CPU"));
        assert_eq!(view.producer.status().completed_spp, 2);
        assert!(view.producer.active.as_ref().unwrap().metal_ready());
    }
    view.producer.set_final_denoise(false, false);
    assert!(!view.producer.active.as_ref().unwrap().metal_ready());
    assert!(tick(&mut view, &mut images));
    assert_eq!(output_pixels(&context, &images), gpu);
    assert_eq!(view.producer.status().working_epoch, epoch);
    assert_eq!(
        view.producer.active.as_ref().unwrap().job.snapshot_serial,
        if require_metal { 3 } else { 2 }
    );
    assert!(wakes.load(Ordering::Relaxed) > 0);
    assert!(pollster::block_on(scope.pop()).is_none());
}
