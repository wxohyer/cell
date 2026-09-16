//! Disposable runtime rendering, independent of authoring widgets and execution time advancement.
use crate::{
    scene_execution::{SceneExecutionSession, SceneRunId},
    scene_preview::{SnapshotSource, merged_gaussian_cloud},
};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2};
use render::{
    effects::{EffectCamera, EffectRenderer},
    gaussian::{GaussianCamera, GaussianRenderer},
    three_d::*,
};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct SceneExecutionView {
    gpu: Option<RuntimeGpu>,
    initialization_deferred: bool,
}
struct RuntimeGpu {
    domain: Arc<render::DeviceResources>,
    run: SceneRunId,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    effects: EffectRenderer,
    gaussian: GaussianRenderer,
    gaussian_source: Option<Arc<cell_3d::gaussian::GaussianCloud>>,
    sample: Option<cell_3d::runtime::TimeSample>,
    residency: Option<u64>,
    deferred_frame: bool,
    plan: ResolvedRenderPlan,
    rendered_target: std::sync::Weak<render::ui::external_image::ExternalImageTarget>,
    commit_rejection: Option<((u64, u64, Option<u64>), String)>,
    rendered: Option<(
        u64,
        Option<cell_3d::runtime::TimeSample>,
        StaticCamera,
        (u32, u32),
    )>,
}
impl SceneExecutionView {
    pub fn clear(&mut self) {
        self.gpu = None;
        self.initialization_deferred = false;
    }
    /// CPU preparation only; GPU waits are woken by Host completion polling.
    pub fn cpu_preparation_pending(&self) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| {
            gpu.renderer.streamed_cpu_preparation_pending()
                || gpu.effects.cpu_preparation_pending()
                || gpu.gaussian.cpu_preparation_pending()
        })
    }
    /// A ready candidate or redraw needs a fresh frame allowance. The Host resumes it only
    /// after actual shared resource progress, so impossible budgets never become a redraw loop.
    pub fn budget_deferred(&self) -> bool {
        self.initialization_deferred
            || self.gpu.as_ref().is_some_and(|gpu| {
                let status = gpu.renderer.streamed_status();
                gpu.effects.budget_deferred()
                    || gpu.gaussian.budget_deferred()
                    || (gpu.deferred_frame
                        && (!status.pending || status.ready_resources == status.total_resources))
            })
    }
    pub fn resolved_plan(&self) -> Option<&ResolvedRenderPlan> {
        self.gpu.as_ref().map(|gpu| &gpu.plan)
    }
    /// View-only fallback; callers can disclose it without implying an authored Scene light.
    pub fn lighting_diagnostic(&self) -> Option<&'static str> {
        self.resolved_plan()
            .filter(|p| p.actual.lighting == cell_3d::display::LightingSource::StudioLights)
            .map(|_| "预览灯光（场景未配置灯光）")
    }
    /// Actual directional-shadow result, rather than the requested quality flag. In particular,
    /// a Point-only authored rig reports NoDirectionalLight, never an active point-light shadow.
    pub fn shadow_status(&self) -> Option<DirectionalShadowStatus> {
        self.gpu.as_ref().map(|gpu| gpu.view.shadow_status())
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        session: &SceneExecutionSession,
    ) -> Result<(), String> {
        self.initialization_deferred = false;
        let Some(source) = session.source() else {
            self.clear();
            frame.images.unregister(image);
            return Ok(());
        };
        let Some(projection) = session.projection() else {
            return Ok(());
        };
        let Some(run) = session.run_id() else {
            return Ok(());
        };
        let size = bounds.size();
        if !size.x.is_finite()
            || !size.y.is_finite()
            || !frame.scale_factor.is_finite()
            || frame.scale_factor <= 0.
        {
            return Err("运行视口尺寸或缩放无效".into());
        }
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        let domain = frame.context.device_resources();
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.domain, domain) || gpu.run != run)
        {
            // A new Run owns no old camera targets or transient particle buffers. Static pools
            // retain shared geometry/textures; outstanding submissions retain their own pins.
            self.clear();
            let plan = runtime_plan(projection)?;
            let consumer = domain
                .scoped_consumer(
                    &format!("scene:{}:{}", source.project, source.scene_asset),
                    render::core::resource_budget::ConsumerKind::Scene,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let mut limits = StaticSceneLimits::default();
            limits.max_texture_bytes = 768 * 1024 * 1024;
            limits.max_decode_bytes = 768 * 1024 * 1024;
            let Some(mut renderer) = StaticSceneRenderer::with_consumer_and_frame_budget(
                frame.context,
                limits,
                consumer.clone(),
                frame.resources,
            )
            .map_err(|e| e.to_string())?
            else {
                self.initialization_deferred = true;
                return Ok(());
            };
            renderer.set_streamed_upload_priority(
                render::core::upload_scheduler::UploadPriority::Critical,
            );
            let view = StaticSceneView::try_new(&renderer, StaticViewLimits::default())
                .map_err(|error| error.to_string())?;
            let effects =
                EffectRenderer::with_consumer(domain.clone(), Default::default(), consumer.clone())
                    .map_err(|e| e.to_string())?;
            let gaussian = GaussianRenderer::with_consumer(
                domain.clone(),
                wgpu::TextureFormat::Rgba16Float,
                Some(wgpu::TextureFormat::Depth32Float),
                consumer,
            )
            .map_err(|e| e.to_string())?;
            let gaussian_source = merged_gaussian_cloud(source, projection)?;
            self.gpu = Some(RuntimeGpu {
                domain: domain.clone(),
                run,
                renderer,
                view,
                effects,
                gaussian,
                gaussian_source,
                sample: None,
                residency: None,
                deferred_frame: true,
                plan,
                rendered: None,
                rendered_target: Default::default(),
                commit_rejection: None,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        let failure_key = (
            source.residency_generation,
            frame.resources.limits().upload_bytes,
            session.sample().map(|sample| sample.request_generation),
        );
        if let Some((key, error)) = &gpu.commit_rejection {
            if *key == failure_key {
                return Err(error.clone());
            }
            gpu.commit_rejection = None;
        }
        if gpu.residency != Some(source.residency_generation) {
            gpu.gaussian_source = merged_gaussian_cloud(source, projection)?;
            gpu.gaussian.cancel_streamed();
        }
        if gpu.sample != session.sample() || gpu.residency != Some(source.residency_generation) {
            let mut ready_projection = projection.clone();
            source.retain_ready_draws(&mut ready_projection);
            // While animation advances, replace only candidate metadata. The renderer retains
            // packing progress and joins the same immutable upload before retiring its old request.
            if gpu.renderer.streamed_status().pending {
                gpu.renderer
                    .update_streamed_projection(&ready_projection, &SnapshotSource(source))
            } else {
                gpu.renderer
                    .begin_streamed_update(&ready_projection, &SnapshotSource(source))
            }
            .map_err(|e| e.to_string())?;
            gpu.sample = session.sample();
            gpu.residency = Some(source.residency_generation);
            gpu.deferred_frame = true;
        }
        let remaining = frame.resources.cpu_prepare_remaining();
        let cap = if remaining < StaticSceneRenderer::minimum_cpu_prepare_bytes() {
            0
        } else {
            remaining
        };
        let prepared = gpu
            .renderer
            .prepare_streamed_uploads(cap)
            .map_err(|error| error.to_string())?;
        frame
            .resources
            .report_cpu_prepared(prepared.cpu_packed_bytes)
            .map_err(|error| error.to_string())?;
        if let Err(error) = gpu
            .renderer
            .finish_streamed_uploads_with_budget(frame.resources)
        {
            if matches!(
                error,
                StreamedResourceError::Frame(
                    render::core::frame_resources::FrameResourceError::UploadBudgetExceeded,
                )
            ) {
                gpu.deferred_frame = true;
                return Ok(());
            }
            // A rejected commit may cancel its candidate. Never treat that requested key as an
            // accepted render state on a later external retry (for example a budget change).
            if matches!(error, StreamedResourceError::CommitBudgetExceeded { .. }) {
                gpu.commit_rejection = Some((failure_key, error.to_string()));
            }
            gpu.sample = None;
            gpu.residency = None;
            gpu.deferred_frame = false;
            return Err(error.to_string());
        }
        if gpu.renderer.streamed_status().pending {
            // Keep the previous complete image. Mixing the new FX sample with an old mechanical
            // pose would desynchronize the teaching scene. Only the Host pumps the device queue.
            return Ok(());
        }
        let (width, height) = target_size(
            size,
            frame.scale_factor,
            gpu.plan
                .max_dimension
                .min(frame.context.device().limits().max_texture_dimension_2d),
            StaticViewLimits::default(),
        )?;
        let camera = session
            .observer
            .camera(Vec2::new(width as f32, height as f32))
            .map_err(|e| e.to_string())?;
        let render_key = (
            gpu.renderer.stats().update_generation,
            session.sample(),
            camera,
            (width, height),
        );
        if gpu.rendered == Some(render_key)
            && gpu.effects.pending_resources() == 0
            && !gpu.gaussian.cpu_preparation_pending()
            && frame.images.get(image).is_some_and(|target| {
                gpu.rendered_target
                    .upgrade()
                    .is_some_and(|previous| Arc::ptr_eq(&previous, target))
                    && target.size() == (width, height)
                    && target.format() == wgpu::TextureFormat::Rgba8UnormSrgb
            })
        {
            gpu.deferred_frame = false;
            return Ok(());
        }
        if !gpu
            .plan
            .apply_to_view_with_budget(&gpu.renderer, &mut gpu.view, frame.resources)
            .map_err(|e| e.to_string())?
        {
            gpu.deferred_frame = true;
            return Ok(());
        }
        let dynamic = gpu
            .renderer
            .estimated_dynamic_upload_bytes(&gpu.view, None, None)
            .map_err(|error| error.to_string())?;
        if dynamic > frame.resources.limits().upload_bytes {
            return Err("运行视图的动态上传超过单帧预算".into());
        }
        if frame.resources.reserve_dynamic_upload(dynamic).is_err() {
            gpu.deferred_frame = true;
            return Ok(());
        }
        let basis = session.observer.basis();
        let gaussian_prepared = if let Some(cloud) = &gpu.gaussian_source {
            let focus = session.observer.focus();
            let back = basis.back;
            let eye = std::array::from_fn(|axis| {
                (focus[axis] + back[axis] * session.observer.distance() - camera.origin[axis])
                    as f32
            });
            gpu.gaussian
                .prepare_managed_with_budget(
                    cloud.clone(),
                    GaussianCamera {
                        view_projection: camera.view_projection,
                        origin: camera.origin,
                        eye,
                        forward: camera.forward.map(|value| value as f32),
                        viewport: [width, height],
                    },
                    frame.resources,
                )
                .map_err(|error| error.to_string())?
        } else {
            None
        };
        let Some(effects) = gpu
            .effects
            .prepare_managed_with_budget(
                &session.effect_inputs(),
                EffectCamera {
                    scene: camera,
                    right: basis.right,
                    up: basis.up,
                },
                frame.resources,
            )
            .map_err(|e| e.to_string())?
        else {
            gpu.deferred_frame = true;
            return Ok(());
        };
        let target = match frame.images.get(image) {
            Some(target)
                if target.size() == (width, height)
                    && target.format() == wgpu::TextureFormat::Rgba8UnormSrgb =>
            {
                target.clone()
            }
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };

        effects.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        if let Some(gaussian) = &gaussian_prepared {
            gaussian.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        }
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        let result = gpu
            .renderer
            .encode_with_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                &target,
                camera,
                [0.018, 0.021, 0.028, 1.],
                None,
                |pass| {
                    if gaussian_prepared.is_some() {
                        gpu.gaussian.encode_in_linear_pass(pass);
                    }
                    gpu.effects.encode(&effects, pass);
                },
            )
            .map_err(|e| e.to_string());
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        if result.is_ok() {
            gpu.rendered = Some(render_key);
            gpu.rendered_target = Arc::downgrade(&target);
            gpu.deferred_frame = false;
        }
        result
    }
}

fn runtime_plan(
    projection: &cell_3d::projection::SceneProjection,
) -> Result<ResolvedRenderPlan, String> {
    use cell_3d::display::{DisplayPreset, DisplayRequest, LightingSource, ViewPurpose};
    let mut request =
        DisplayRequest::preset(DisplayPreset::RuntimeQuality, ViewPurpose::RunPreview);
    // Imported/static teaching scenes often have no authored light. Studio defaults belong only
    // to this observation view; even a Point-only authored rig retains its original lighting.
    if projection.lights.is_empty() {
        request.lighting = LightingSource::StudioLights;
        request.studio_ibl = true;
    }
    ResolvedRenderPlan::resolve(
        request,
        RenderPolicyCapabilities::default(),
        RenderPolicyBudget::default(),
    )
    .map_err(|e| e.to_string())
}
/// Preserve aspect ratio within actual HDR/depth and dimension budgets, including Retina sizes.
fn target_size(
    size: Vec2,
    scale: f32,
    max_dimension: u32,
    limits: StaticViewLimits,
) -> Result<(u32, u32), String> {
    let width = f64::from(size.x) * f64::from(scale);
    let height = f64::from(size.y) * f64::from(scale);
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.
        || height <= 0.
        || max_dimension == 0
    {
        return Err("运行视口尺寸无效".into());
    }
    let max_dimension = max_dimension.min(limits.max_dimension);
    let max_pixels = (limits.max_hdr_bytes / 8).min(limits.max_depth_bytes / 4);
    if max_pixels == 0 || max_dimension == 0 {
        return Err("运行视口预算不足".into());
    }
    let reduction = (f64::from(max_dimension) / width.max(height))
        .min((max_pixels as f64 / (width * height)).sqrt())
        .min(1.);
    // Floor, not ceil: rounding must not exceed the already-admitted pixel budget.
    let mut w = (width * reduction).floor().max(1.) as u32;
    let mut h = (height * reduction).floor().max(1.) as u32;
    // Extremely thin views still need one pixel on their short axis.
    if u64::from(w) * u64::from(h) > max_pixels {
        if w >= h {
            w = (max_pixels / u64::from(h)).max(1) as u32;
        } else {
            h = (max_pixels / u64::from(w)).max(1) as u32;
        }
    }
    Ok((w, h))
}
#[cfg(test)]
#[path = "scene_execution_view/tests.rs"]
mod tests;
