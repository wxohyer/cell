fn trace_doc_poll(context: &render::RenderContext<'_>) {
    context
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
}
fn trace_doc_encoder(
    context: &render::RenderContext<'_>,
    ui: &mut DeclarativeUi,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    view: &mut RenderRecipeDocument,
) -> (
    wgpu::CommandEncoder,
    render::core::resource_budget::FramePins,
    render::core::frame_resources::FrameResourceBudget,
) {
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(900., 650.), eui::UiInput::default());
    let bounds = ui
        .runtime()
        .scene()
        .with_widget(view.viewport, |w| w.bounds())
        .unwrap();
    assert!(
        bounds.size().x > 0. && bounds.size().y > 0.,
        "document must occupy a real Host slot: {bounds:?}"
    );
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let mut pins = context.device_resources().new_frame().unwrap();
    let mut resources = render::core::frame_resources::FrameResourceBudget::new(Default::default());
    view.encode(
        ui,
        &mut eui_winit::UiGpuFrame {
            context,
            encoder: &mut encoder,
            pins: &mut pins,
            resources: &mut resources,
            images,
            logical_size: Vec2::new(900., 650.),
            physical_size: (900, 650),
            scale_factor: 1.,
        },
    );
    (encoder, pins, resources)
}
fn trace_doc_frame(
    context: &render::RenderContext<'_>,
    ui: &mut DeclarativeUi,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    view: &mut RenderRecipeDocument,
) {
    let (encoder, pins, mut resources) = trace_doc_encoder(context, ui, images, view);
    context
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    for signal in resources.take_readback_signals() {
        let wake = view.trace.wake.clone();
        signal.on_complete(move || {
            if let Some(wake) = wake {
                wake();
            }
        });
    }
}
fn trace_doc_complete(
    context: &render::RenderContext<'_>,
    ui: &mut DeclarativeUi,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    view: &mut RenderRecipeDocument,
    wakes: &std::sync::atomic::AtomicUsize,
) -> Vec<u32> {
    use std::sync::atomic::Ordering;
    let mut tiles = vec![];
    let mut seen = wakes.load(Ordering::Relaxed);
    let mut render_event = true; // the real Resume Widget action is the initial event
    let mut partial_events = 0;
    for _ in 0..128 {
        if render_event {
            trace_doc_frame(context, ui, images, view);
            if let Some(tile) = view.trace.actual_batch {
                tiles.push(tile);
            }
            render_event = false;
        }
        let before_spp = view.trace.producer.status().completed_spp;
        trace_doc_poll(context);
        let now = wakes.load(Ordering::Relaxed);
        let notified = now != seen;
        seen = now;
        let changed = view.retire_trace_after_host_poll().unwrap();
        let state = view.trace.producer.status();
        assert_ne!(
            state.state,
            crate::trace_recipe_preview::TraceRecipeState::Failed,
            "{}",
            view.status_text()
        );
        if changed && state.completed_spp == before_spp && view.trace.producer.needs_encode() {
            partial_events += 1;
            assert!(
                !view.retire_trace_after_host_poll().unwrap(),
                "one completed partial receipt must not repeatedly wake work"
            );
        }
        if state.state == crate::trace_recipe_preview::TraceRecipeState::Complete {
            assert!(
                partial_events > 0,
                "exercise a partial tile needing one-shot continuation"
            );
            assert!(
                changed && notified,
                "final completion arrives through an actual Host wake"
            );
            trace_doc_frame(context, ui, images, view); // resolve the completed front once
            eprintln!(
                "event-driven continuation: {partial_events} partial/preparation receipts; next encodes require real Host wake + changed, no forced frame loop"
            );
            return tiles;
        }
        if notified && view.trace.producer.needs_encode() {
            assert!(
                changed,
                "ApplicationWork must advance after a completed partial batch"
            );
        }
        if notified && changed {
            render_event = true;
        }
    }
    panic!("event-driven Trace stalled: {}", view.status_text());
}
fn trace_doc_assert_idle(
    context: &render::RenderContext<'_>,
    ui: &mut DeclarativeUi,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    view: &mut RenderRecipeDocument,
) {
    view.flush_feedback(ui);
    for _ in 0..3 {
        trace_doc_frame(context, ui, images, view);
        assert!(
            !view.feedback_pending(),
            "stable encode cannot sustain feedback redraw: {}",
            view.status_text()
        );
        trace_doc_poll(context);
        view.retire_trace_after_host_poll().unwrap();
        assert!(
            !view.feedback_pending(),
            "unchanged retirement must stay idle"
        );
        assert_eq!(view.gpu_frame_demand(), eui_winit::FrameDemand::default());
        view.flush_feedback(ui);
    }
}
fn trace_doc_pixels(
    context: &render::RenderContext<'_>,
    images: &render::ui::external_image::ExternalImageRegistry,
    image: ExternalImageId,
    name: &str,
) -> Vec<u8> {
    let target = images
        .get(image)
        .expect("completed document resolve target");
    let (w, h) = target.size();
    let stride = (w * 4).div_ceil(256) * 256;
    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("Recipe Document GPU evidence"),
        size: u64::from(stride) * u64::from(h),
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
                bytes_per_row: Some(stride),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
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
    trace_doc_poll(context);
    rx.recv().unwrap().unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    let bytes = mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..(w * 4) as usize].iter().copied())
        .collect::<Vec<_>>();
    drop(mapped);
    buffer.unmap();
    if let Ok(directory) = std::env::var("CELL_TRACE_RECIPE_DOCUMENT_EVIDENCE") {
        image::save_buffer(
            std::path::Path::new(&directory).join(format!("{name}.png")),
            &bytes,
            w,
            h,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    bytes
}
fn trace_doc_draft(
    ui: &mut DeclarativeUi,
    view: &mut RenderRecipeDocument,
    port: &mut Port,
    previous: &crate::trace_recipe_data::TraceRecipePreviewData,
    change: impl FnOnce(&mut AuthorRecipeDefinition),
) -> Arc<crate::trace_recipe_data::TraceRecipePreviewData> {
    let mut input = crate::trace_recipe_preview::tests::changed(previous, change);
    input.key.kind = RecipeCandidateKind::Draft;
    let data = Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(input, Arc::new(()))
            .unwrap(),
    );
    let key = data.key();
    assert!(view.set_candidate(
        ui,
        &RecipePreviewCandidate {
            version: key.version,
            lease: key.lease,
            generation: key.candidate_generation,
            kind: key.kind,
            definition: data.definition()
        }
    ));
    port.trace_data = Some(data.clone());
    view.sync(ui, port, port.author.asset, true);
    assert!(view.trace.qualified);
    data
}
#[test]
#[ignore = "exclusive actual Metal Document integration window required"]
fn trace_document_metal_shared_host_toolbar_budget_permit_pixels_and_retirement() {
    use render::core::gpu_work::{GpuWorkPriority, GpuWorkScheduler};
    let context = pollster::block_on(async {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::METAL;
        let instance = Arc::new(wgpu::Instance::new(descriptor));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("Recipe Document test Host: {:?}", adapter.get_info());
        assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        render::RenderContext::new(instance, device, queue, None, None)
    });
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = renderer.external_images_mut();
    let (mut ui, mut view, mut port) = trace_document_fixture_with_output([513, 512], 2, 1_048_576);
    let asset = port.author.asset;
    let source = port.trace_data.as_ref().unwrap().clone();
    let author_bytes = port.author.document.bytes.clone();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = wakes.clone();
    view.set_host_waker(Arc::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    view.sync(&mut ui, &mut port, asset, true);
    let [raster, trace, pause, cancel] = view.trace.buttons;
    activate_trace_widget(&mut ui, &mut view, &mut port, trace);
    let scheduler = context.device_resources().shared(GpuWorkScheduler::default);
    let competitor = scheduler.register(GpuWorkPriority::Thumbnail);
    view.set_trace_other_document_cpu_upper_bytes(TRACE_CPU_CAP);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    assert_eq!(view.trace.producer.retained_job_count(), 0);
    assert!(view.status_text().contains("512 MiB"));
    assert!(competitor.try_acquire().is_some());
    view.set_trace_other_document_cpu_upper_bytes(0);
    activate_trace_widget(&mut ui, &mut view, &mut port, trace);
    let (encoder, pins, mut frame_resources) =
        trace_doc_encoder(&context, &mut ui, images, &mut view);
    assert!(view.trace.producer.last_encode_had_batch());
    assert!(
        competitor.try_acquire().is_none(),
        "unsubmitted actual batch retains permit"
    );
    context
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    for signal in frame_resources.take_readback_signals() {
        let wake = view.trace.wake.clone();
        signal.on_complete(move || {
            if let Some(wake) = wake {
                wake();
            }
        });
    }
    trace_doc_poll(&context);
    view.retire_trace_after_host_poll().unwrap();
    assert!(
        competitor.try_acquire().is_some(),
        "completion releases actual batch permit"
    );
    for _ in 0..64 {
        trace_doc_frame(&context, &mut ui, images, &mut view);
        trace_doc_poll(&context);
        view.retire_trace_after_host_poll().unwrap();
        if view.trace.actual_batch.is_some() {
            break;
        }
    }
    assert_eq!(view.trace.actual_batch, Some(262_144));
    let before_pause = view.trace.producer.status().completed_spp;
    activate_trace_widget(&mut ui, &mut view, &mut port, pause);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    trace_doc_poll(&context);
    view.retire_trace_after_host_poll().unwrap();
    assert_eq!(view.trace.producer.status().completed_spp, before_pause);
    assert!(
        !view.trace.producer.last_encode_had_batch(),
        "paused partial sweep adds no new sample"
    );
    trace_doc_assert_idle(&context, &mut ui, images, &mut view);
    activate_trace_widget(&mut ui, &mut view, &mut port, pause);
    let tiles = trace_doc_complete(&context, &mut ui, images, &mut view, &wakes);
    assert!(tiles.iter().all(|tile| *tile <= 262_144));
    assert!(tiles.contains(&512));
    assert_eq!(view.trace.producer.status().completed_spp, 2);
    assert_eq!(source.output().batch_pixels, 1_048_576);
    assert!(view.trace_external_cpu_upper_bytes() <= TRACE_CPU_CAP);
    trace_doc_assert_idle(&context, &mut ui, images, &mut view);
    let epoch = view.trace.producer.status().working_epoch;
    let initial = trace_doc_pixels(&context, images, view.image(), "document-ev0-fit");
    assert!(
        initial
            .chunks_exact(4)
            .any(|p| p[0] > 0 || p[1] > 0 || p[2] > 0)
    );
    let brighter = trace_doc_draft(&mut ui, &mut view, &mut port, &source, |d| {
        d.settings.output.exposure_ev = 2.
    });
    trace_doc_frame(&context, &mut ui, images, &mut view);
    assert!(!view.trace.producer.last_encode_had_batch());
    assert_eq!(view.trace.producer.status().working_epoch, epoch);
    assert_eq!(view.trace.producer.status().completed_spp, 2);
    assert_eq!(
        view.trace.producer.status().presented_source.as_ref(),
        Some(source.key())
    );
    let bright = trace_doc_pixels(&context, images, view.image(), "document-ev2-fit");
    assert_ne!(initial, bright);
    let linear = trace_doc_draft(&mut ui, &mut view, &mut port, &brighter, |d| {
        d.settings.output.display_profile = RecipeDisplayProfile::LinearClamp
    });
    trace_doc_frame(&context, &mut ui, images, &mut view);
    let linear_pixels = trace_doc_pixels(&context, images, view.image(), "document-ev2-linear");
    assert_ne!(bright, linear_pixels);
    assert_eq!(view.trace.producer.status().working_epoch, epoch);
    assert_eq!(view.trace.producer.status().completed_spp, 2);
    activate_trace_widget(&mut ui, &mut view, &mut port, raster);
    trace_doc_poll(&context);
    view.retire_trace_after_host_poll().unwrap();
    trace_doc_frame(&context, &mut ui, images, &mut view);
    assert!(!view.trace.enabled);
    assert!(images.get(view.image()).is_none());
    assert!(competitor.try_acquire().is_some());
    port.trace_data = Some(linear.clone());
    activate_trace_widget(&mut ui, &mut view, &mut port, trace);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    activate_trace_widget(&mut ui, &mut view, &mut port, cancel);
    for _ in 0..8 {
        trace_doc_poll(&context);
        view.retire_trace_after_host_poll().unwrap();
        if !view.trace.producer.has_retiring_work() {
            break;
        }
    }
    trace_doc_assert_idle(&context, &mut ui, images, &mut view);
    port.trace_data = Some(linear);
    activate_trace_widget(&mut ui, &mut view, &mut port, trace);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    view.sync(&mut ui, &mut port, asset, false);
    assert!(!view.trace.qualified);
    for _ in 0..8 {
        trace_doc_poll(&context);
        view.retire_trace_after_host_poll().unwrap();
        if !view.trace.producer.has_retiring_work() {
            break;
        }
    }
    assert_eq!(view.trace.producer.retained_job_count(), 0);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    assert!(images.get(view.image()).is_none());
    port.trace_data = Some(source.clone());
    view.sync(&mut ui, &mut port, asset, true);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    port.unavailable = true;
    view.sync(&mut ui, &mut port, asset, true);
    trace_doc_frame(&context, &mut ui, images, &mut view);
    assert!(images.get(view.image()).is_none());
    for _ in 0..8 {
        trace_doc_poll(&context);
        view.retire_trace_after_host_poll().unwrap();
        if !view.trace.producer.has_retiring_work() {
            break;
        }
    }
    assert!(view.trace.producer.retained_inputs().is_empty());
    assert!(competitor.try_acquire().is_some());
    port.unavailable = false;
    port.trace_data = Some(source);
    view.sync(&mut ui, &mut port, asset, true);
    let (encoder, pins, abandoned_resources) =
        trace_doc_encoder(&context, &mut ui, images, &mut view);
    assert!(view.trace.producer.last_encode_had_batch());
    assert!(competitor.try_acquire().is_none());
    drop(encoder);
    drop(pins);
    drop(abandoned_resources);
    assert!(
        competitor.try_acquire().is_some(),
        "abandoned encoder releases permit"
    );
    assert!(
        view.retire_trace_after_host_poll()
            .unwrap_err()
            .contains("abandoned")
    );
    view.retire_trace_after_host_poll().unwrap();
    assert!(!view.trace.producer.has_retiring_work());
    assert_eq!(port.author.document.bytes, author_bytes);
    assert!(wakes.load(std::sync::atomic::Ordering::Relaxed) > 0);
    trace_doc_poll(&context);
    assert!(pollster::block_on(scope.pop()).is_none());
    eprintln!(
        "513x512/2SPP request1048576 -> actual262144+512; mounted toolbar -> qualified DTO -> shared frame; peers512Mi denied start; real permit completion/abandon; pause/resume; EV/profile pixels with unchanged epoch/SPP; stable Complete/Paused/Cancelled encode+flush has no feedback/FrameDemand; Raster/hide/revoke retire passed (trusted Host fixture, not Project/App acceptance)"
    );
}
