//! Shared frame preparation for asset views. The window host alone pumps the device upload queue.
use eui_winit::UiGpuFrame;
use render::three_d::StaticSceneRenderer;
pub(crate) struct Preparation {
    pub ready: bool,
    pub budget_deferred: bool,
}
pub(crate) fn prepare(
    renderer: &mut StaticSceneRenderer,
    frame: &mut UiGpuFrame<'_>,
) -> Result<Preparation, String> {
    let remaining = frame.resources.cpu_prepare_remaining();
    let cap = if remaining < StaticSceneRenderer::minimum_cpu_prepare_bytes() {
        0
    } else {
        remaining
    };
    let report = renderer
        .prepare_streamed_uploads(cap)
        .map_err(|e| e.to_string())?;
    frame
        .resources
        .report_cpu_prepared(report.cpu_packed_bytes)
        .map_err(|e| e.to_string())?;
    match renderer.finish_streamed_uploads_with_budget(frame.resources) {
        Ok(_) => {}
        Err(render::three_d::StreamedResourceError::Frame(
            render::core::frame_resources::FrameResourceError::UploadBudgetExceeded,
        )) => {
            return Ok(Preparation {
                ready: false,
                budget_deferred: true,
            });
        }
        Err(error) => return Err(error.to_string()),
    }
    let status = renderer.streamed_status();
    Ok(Preparation {
        ready: !status.pending,
        budget_deferred: status.pending
            && !status.cpu_preparation_pending
            && status.ready_resources == status.total_resources,
    })
}
pub(crate) fn reserve_draw(frame: &mut UiGpuFrame<'_>, bytes: u64) -> Result<bool, String> {
    if bytes > frame.resources.limits().upload_bytes {
        return Err(format!("视图动态数据超过每帧上传预算（{bytes} 字节）"));
    }
    if bytes > frame.resources.upload_remaining() {
        return Ok(false);
    }
    frame
        .resources
        .reserve_dynamic_upload(bytes)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn settle(
    context: &render::RenderContext<'_>,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    mut encode: impl FnMut(&mut UiGpuFrame<'_>) -> Result<bool, String>,
) {
    let domain = context.device_resources();
    let uploads = render::core::upload_scheduler::UploadScheduler::shared(domain).unwrap();
    for _ in 0..4096 {
        domain
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            })
            .unwrap();
        uploads.collect_completed();
        uploads.collect_unused();
        let mut resources =
            render::core::frame_resources::FrameResourceBudget::new(Default::default());
        if uploads.work_status().queued_jobs > 0 {
            resources
                .protect_scheduler_upload(resources.limits().upload_bytes / 2)
                .unwrap();
        }
        let mut encoder = context.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().unwrap();
        let ready = encode(&mut UiGpuFrame {
            resources: &mut resources,
            context,
            encoder: &mut encoder,
            pins: &mut pins,
            images,
            logical_size: math::Vec2::splat(192.),
            physical_size: (192, 192),
            scale_factor: 1.,
        })
        .unwrap();
        let cap = resources.begin_upload_pump().unwrap();
        let report = uploads.pump(cap).unwrap();
        assert!(report.staging_bytes <= cap);
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        if ready {
            return;
        }
    }
    panic!("preview resources did not settle under host frame budget");
}
