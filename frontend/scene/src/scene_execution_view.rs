//! Disposable runtime rendering, independent of authoring widgets and execution time advancement.
use crate::{
    scene_execution::{SceneExecutionSession, SceneRenderSource, SceneRunId},
    scene_preview::SnapshotSource,
};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2};
use render::three_d::SceneRenderSource as ResourceSource;
use render::{
    effects::{EffectCamera, EffectRenderer},
    gaussian::{GaussianCamera, GaussianRenderer},
    three_d::*,
};
use std::sync::Arc;

#[derive(Default)]
pub struct SceneExecutionView {
    gpu: Option<RuntimeGpu>,
    initialization_deferred: bool,
    camera_plan: Option<scene_view::scene_camera::RunCameraPlan>,
    camera_plan_origin: Option<CameraPlanOrigin>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CameraPlanOrigin {
    Explicit,
    Session(SceneRunId),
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
    sample_epoch: Option<u64>,
    gaussian_projection: Vec<cell_3d::projection::ProjectedGaussian>,
    residency: Option<u64>,
    source_epochs: Vec<SourceEpoch>,
    deferred_frame: bool,
    plan: ResolvedRenderPlan,
    rendered_target: std::sync::Weak<render::ui::external_image::ExternalImageTarget>,
    commit_rejection: Option<((Vec<SourceEpoch>, u64, u64), String)>,
    rendered: Option<(
        u64,
        Option<cell_3d::runtime::TimeSample>,
        u64,
        StaticCamera,
        (u32, u32),
    )>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceEpoch {
    project: db::ProjectId,
    scene: db::AssetId,
    project_revision: cell_project::ProjectRevision,
    author_revision: u64,
    residency: u64,
    provenance: Option<scene_editor::SceneSnapshotProvenance>,
}
struct CompositeResources<'a> {
    sources: Vec<&'a scene_editor::SceneResourceSnapshot>,
    adapters: Vec<SnapshotSource<'a>>,
}
impl<'a> CompositeResources<'a> {
    fn new(snapshot: &'a crate::scene_execution::SceneRenderSnapshot<'a>) -> Result<Self, String> {
        if snapshot.additional_sources.len() > 256 {
            return Err("运行场景资源层超过256个预算".into());
        }
        let mut sources = vec![snapshot.source.as_ref()];
        for source in &snapshot.additional_sources {
            if source.project != snapshot.source.project {
                return Err("运行场景资源层不属于同一冻结项目".into());
            }
            sources.push(source.as_ref());
        }
        let adapters = sources.iter().map(|s| SnapshotSource(*s)).collect();
        Ok(Self { sources, adapters })
    }
    fn epochs(&self) -> Vec<SourceEpoch> {
        self.sources
            .iter()
            .map(|s| SourceEpoch {
                project: s.project,
                scene: s.scene_asset,
                project_revision: s.project_revision,
                author_revision: s.author_revision,
                residency: s.residency_generation,
                provenance: s.provenance.clone(),
            })
            .collect()
    }
    fn resolve_exact(
        &self,
        reference: &cell_3d::asset::AssetRef,
    ) -> Result<Option<cell_3d::projection::ResourceVersion>, String> {
        if let Some(revision) = reference.revision {
            return Ok(Some(cell_3d::projection::ResourceVersion {
                asset: reference.asset,
                revision,
            }));
        }
        let mut resolved = None;
        for source in &self.sources {
            if let Some(&version) = source.current_versions.get(&reference.asset) {
                if resolved.is_some_and(|v| v != version) {
                    return Err(format!(
                        "运行资源 {} 在冻结层中有多个浮动版本，请使用精确引用",
                        reference.asset
                    ));
                }
                resolved = Some(version);
            }
        }
        Ok(resolved)
    }
    fn retain_ready_draws(
        &self,
        projection: &mut cell_3d::projection::SceneProjection,
    ) -> Result<(), String> {
        let mut materials = std::collections::BTreeSet::new();
        for draw in &projection.draws {
            if let Some(reference) = draw.material {
                if let Some(version) = self.resolve_exact(&reference)? {
                    materials.insert(version);
                }
            }
        }
        for version in materials {
            if let Some(material) = self.material(version) {
                for binding in &material.textures {
                    self.resolve_exact(&binding.texture)?;
                }
            }
        }
        projection.draws.retain(|draw| {
            if !self.sources.iter().any(|s| match &draw.geometry {
                cell_3d::projection::GeometrySourceKey::Model(key) => {
                    SnapshotSource(s).model(key.model).is_some() && s.resource_is_ready(key.model)
                }
                cell_3d::projection::GeometrySourceKey::Generated(key) => {
                    s.prepared.generated(key).is_some()
                }
            }) {
                return false;
            }
            let Some(reference) = draw.material else {
                return true;
            };
            let Some(version) = self.resolve(&reference) else {
                return false;
            };
            let Some(source) = self
                .sources
                .iter()
                .find(|s| s.materials.contains_key(&version))
            else {
                return false;
            };
            if !source.resource_is_ready(version) {
                return false;
            }
            let material = &source.materials[&version];
            material
                .textures
                .iter()
                .filter(|b| source.demand.needs_texture(material, b.usage))
                .all(|b| {
                    self.resolve(&b.texture).is_some_and(|v| {
                        self.sources
                            .iter()
                            .any(|s| s.textures.contains_key(&v) && s.resource_is_ready(v))
                    })
                })
        });
        projection.unique_primitives = projection
            .draws
            .iter()
            .map(|d| &d.geometry)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        Ok(())
    }
    fn gaussian_cloud(
        &self,
        projection: &cell_3d::projection::SceneProjection,
    ) -> Result<Option<Arc<cell_3d::gaussian::GaussianCloud>>, String> {
        if projection.gaussians.is_empty() {
            return Ok(None);
        }
        let mut splats = Vec::new();
        let mut degree = 0;
        for instance in &projection.gaussians {
            let Some(source) = self
                .sources
                .iter()
                .find(|s| s.gaussians.contains_key(&instance.source))
            else {
                return Err("运行高斯资源不属于冻结层".into());
            };
            if !source.resource_is_ready(instance.source) {
                continue;
            }
            let cloud = &source.gaussians[&instance.source];
            let total = splats
                .len()
                .checked_add(cloud.len())
                .ok_or("运行高斯数量溢出")?;
            if total > cell_3d::gaussian::MAX_GAUSSIANS {
                return Err("运行高斯数量超过预算".into());
            }
            degree = degree.max(cloud.sh_degree());
            let transformed = cloud
                .transformed(instance.world)
                .map_err(|e| e.to_string())?;
            splats.extend_from_slice(transformed.splats());
        }
        if splats.is_empty() {
            return Ok(None);
        }
        cell_3d::gaussian::GaussianCloud::new(splats, degree)
            .map(Arc::new)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}
impl render::three_d::SceneRenderSource for CompositeResources<'_> {
    fn model_owner(&self, v: cell_3d::projection::ResourceVersion) -> Option<SourceModelOwner> {
        self.adapters.iter().find_map(|s| s.model_owner(v))
    }
    fn decoded_primitive(
        &self,
        k: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<cell_3d::asset::VerifiedPrimitive>> {
        self.adapters.iter().find_map(|s| s.decoded_primitive(k))
    }
    fn generated_primitive(
        &self,
        key: &cell_3d::projection::GeneratedGeometryKey,
    ) -> Option<Arc<cell_3d::asset::VerifiedPrimitive>> {
        self.adapters
            .iter()
            .find_map(|source| source.generated_primitive(key))
    }
    fn decoded_mips(
        &self,
        v: cell_3d::projection::ResourceVersion,
    ) -> Option<Arc<cell_3d::asset::VerifiedTextureMips>> {
        self.adapters.iter().find_map(|s| s.decoded_mips(v))
    }
    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        self.sources
            .iter()
            .map(|s| s.demand)
            .reduce(|a, b| cell_3d::display::ResourceDemand {
                alpha_coverage: a.alpha_coverage && b.alpha_coverage,
                base_color: a.base_color && b.base_color,
                pbr_maps: a.pbr_maps && b.pbr_maps,
                matcap: a.matcap && b.matcap,
                studio_ibl: a.studio_ibl && b.studio_ibl,
            })
            .unwrap_or(cell_3d::display::ResourceDemand::FULL)
    }
    fn resolve(
        &self,
        r: &cell_3d::asset::AssetRef,
    ) -> Option<cell_3d::projection::ResourceVersion> {
        self.resolve_exact(r).ok().flatten()
    }
    fn model(
        &self,
        v: cell_3d::projection::ResourceVersion,
    ) -> Option<&cell_3d::asset::ModelAsset> {
        self.adapters.iter().find_map(|s| s.model(v))
    }
    fn material(
        &self,
        v: cell_3d::projection::ResourceVersion,
    ) -> Option<&cell_3d::asset::MaterialAsset> {
        self.adapters.iter().find_map(|s| s.material(v))
    }
    fn texture(
        &self,
        v: cell_3d::projection::ResourceVersion,
    ) -> Option<&cell_3d::asset::TextureAsset> {
        self.adapters.iter().find_map(|s| s.texture(v))
    }
    fn block(&self, b: &cell_3d::asset::DataBlock) -> Option<&[u8]> {
        self.adapters.iter().find_map(|s| s.block(b))
    }
}

impl SceneExecutionView {
    pub fn set_camera_plan(&mut self, plan: scene_view::scene_camera::RunCameraPlan) {
        self.camera_plan = Some(plan);
        self.camera_plan_origin = Some(CameraPlanOrigin::Explicit);
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
        }
    }
    pub fn camera_plan(&self) -> Option<scene_view::scene_camera::RunCameraPlan> {
        self.camera_plan
    }
    pub fn clear_camera_plan(&mut self) {
        self.camera_plan = None;
        self.camera_plan_origin = None;
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
        }
    }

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
    /// The latest mechanical frame and its effect resources have been submitted.
    /// An older retained image or deferred candidate is not a readiness receipt.
    pub fn complete_frame_ready(&self, runtime: &dyn SceneRenderSource, bounds: Rect) -> bool {
        if bounds.width() <= 0.
            || bounds.height() <= 0.
            || !bounds.width().is_finite()
            || !bounds.height().is_finite()
        {
            return false;
        }
        let Some(snapshot) = runtime.render_snapshot() else {
            return false;
        };
        let Ok(resources) = CompositeResources::new(&snapshot) else {
            return false;
        };
        self.gpu.as_ref().is_some_and(|gpu| {
            gpu.run == snapshot.run
                && gpu.sample_epoch == Some(snapshot.sample_epoch)
                && gpu.source_epochs == resources.epochs()
                && !gpu.deferred_frame
                && !gpu.renderer.streamed_status().pending
                && gpu.effects.pending_resources() == 0
                && gpu.rendered.is_some_and(|key| {
                    key.0 == gpu.renderer.stats().update_generation
                        && key.2 == gpu.sample_epoch.unwrap_or(0)
                })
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
        self.ensure_session_camera_plan(session, bounds.size())?;
        self.encode_source(frame, image, bounds, session, session.observer)
    }

    /// The public Session facade owns an automatic plan for exactly one Run.
    /// Device/target resets keep that frozen seed; an explicit Host plan has a separate owner.
    fn ensure_session_camera_plan(
        &mut self,
        session: &SceneExecutionSession,
        viewport: Vec2,
    ) -> Result<(), String> {
        if self.camera_plan_origin == Some(CameraPlanOrigin::Explicit) {
            return Ok(());
        }
        let Some(snapshot) = session.render_snapshot() else {
            self.clear_camera_plan();
            return Ok(());
        };
        if self.camera_plan.is_some()
            && self.camera_plan_origin == Some(CameraPlanOrigin::Session(snapshot.run))
        {
            return Ok(());
        }
        self.clear_camera_plan();
        // A hidden viewport waits for its first actual size; it cannot capture a valid frustum.
        if viewport.x <= 0. || viewport.y <= 0. {
            return Ok(());
        }
        let seed = scene_view::scene_camera::EditorViewSnapshot::from_observer(
            session.observer,
            viewport,
        )?;
        let plan = scene_view::scene_camera::RunCameraPlan::from_source(
            &snapshot.source.scene,
            snapshot.projection,
            Some(seed),
        )?;
        self.camera_plan = Some(plan);
        self.camera_plan_origin = Some(CameraPlanOrigin::Session(snapshot.run));
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
        }
        Ok(())
    }

    /// Encode only the supplied immutable runtime projection. Camera changes do
    /// not resample animation/FX or read author documents through a Session.
    pub fn encode_source(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        runtime: &dyn SceneRenderSource,
        observer: OrbitCamera,
    ) -> Result<(), String> {
        self.initialization_deferred = false;
        let Some(snapshot) = runtime.render_snapshot() else {
            self.clear();
            frame.images.unregister(image);
            return Ok(());
        };
        let source = snapshot.source;
        let projection = snapshot.projection;
        let run = snapshot.run;
        let sample = Some(snapshot.sample);
        let sample_epoch = snapshot.sample_epoch;
        let resources = CompositeResources::new(&snapshot)?;
        let source_epochs = resources.epochs();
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
            let gaussian_source = resources.gaussian_cloud(projection)?;
            self.gpu = Some(RuntimeGpu {
                domain: domain.clone(),
                run,
                renderer,
                view,
                effects,
                gaussian,
                gaussian_source,
                sample: None,
                sample_epoch: None,
                gaussian_projection: projection.gaussians.clone(),
                residency: None,
                source_epochs: Vec::new(),
                deferred_frame: true,
                plan,
                rendered: None,
                rendered_target: Default::default(),
                commit_rejection: None,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        let plan = runtime_plan(projection)?;
        if gpu.plan != plan {
            gpu.plan = plan;
            gpu.rendered = None;
            gpu.deferred_frame = true;
        }
        let failure_key = (
            source_epochs.clone(),
            frame.resources.limits().upload_bytes,
            sample_epoch,
        );
        if let Some((key, error)) = &gpu.commit_rejection {
            if *key == failure_key {
                return Err(error.clone());
            }
            gpu.commit_rejection = None;
        }
        if gpu.source_epochs != source_epochs {
            gpu.rendered = None;
        }
        if gpu.source_epochs != source_epochs || gpu.gaussian_projection != projection.gaussians {
            gpu.gaussian_source = resources.gaussian_cloud(projection)?;
            gpu.gaussian_projection = projection.gaussians.clone();
            gpu.gaussian.cancel_streamed();
        }
        if gpu.sample != sample
            || gpu.sample_epoch != Some(sample_epoch)
            || gpu.source_epochs != source_epochs
        {
            let mut ready_projection = projection.clone();
            resources.retain_ready_draws(&mut ready_projection)?;
            // While animation advances, replace only candidate metadata. The renderer retains
            // packing progress and joins the same immutable upload before retiring its old request.
            if gpu.renderer.streamed_status().pending {
                gpu.renderer
                    .update_streamed_projection(&ready_projection, &resources)
            } else {
                gpu.renderer
                    .begin_streamed_update(&ready_projection, &resources)
            }
            .map_err(|e| e.to_string())?;
            gpu.sample = sample;
            gpu.sample_epoch = Some(sample_epoch);
            gpu.residency = Some(source.residency_generation);
            gpu.source_epochs = source_epochs;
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
            gpu.sample_epoch = None;
            gpu.residency = None;
            gpu.source_epochs.clear();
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
        let plan = self.camera_plan.ok_or("运行视图未安装相机计划")?;
        let camera_pose = plan.resolve_pose(
            &source.scene,
            projection,
            observer,
            Vec2::new(width as f32, height as f32),
        )?;
        let camera = camera_pose.scene;
        let render_key = (
            gpu.renderer.stats().update_generation,
            sample,
            sample_epoch,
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
        let gaussian_prepared = if let Some(cloud) = &gpu.gaussian_source {
            let eye =
                std::array::from_fn(|axis| (camera_pose.eye[axis] - camera.origin[axis]) as f32);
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
                &snapshot.effect_inputs,
                EffectCamera {
                    scene: camera,
                    right: camera_pose.right,
                    up: camera_pose.up,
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

#[cfg(test)]
fn runtime_camera(
    scene: &cell_3d::document::SceneDocument,
    projection: &cell_3d::projection::SceneProjection,
    observer: OrbitCamera,
    viewport: Vec2,
) -> Result<scene_view::scene_camera::ViewCameraPose, String> {
    if let Some(authored) = scene_view::scene_camera::resolve_main_camera(scene, projection)? {
        scene_view::scene_camera::authored_pose(authored, viewport)
    } else {
        scene_view::scene_camera::orbit_pose(observer, viewport, 0.)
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
    if projection.lights.is_empty() && projection.area_lights.is_empty() {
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
