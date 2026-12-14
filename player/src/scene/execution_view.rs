//! Disposable runtime rendering, independent of authoring widgets and execution time advancement.
use crate::scene::{
    execution::{SceneRenderSource, SceneRunId},
    render_source::SnapshotSource,
};
use cell_3d::display::QualityProfile;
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
    particle_flow_weight: Option<f32>,
    fire_view: render::fire_scene::FireViewOptions,
    initialization_deferred: bool,
    fire_optics: FireOptics,
    bloom: bool,
    quality_override: Option<QualityProfile>,
    #[cfg(test)]
    test_display_override: Option<cell_3d::display::DisplayRequest>,
    camera_plan: Option<crate::scene::camera::RunCameraPlan>,
}
/// Each eye owns its render target and camera. Both consume the exact same
/// immutable surface outputs produced earlier in this frame.
#[derive(Default)]
pub struct StereoSceneExecutionView {
    pub eyes: [SceneExecutionView; 2],
}
#[derive(Clone, Copy)]
pub struct StereoEye {
    pub image: ExternalImageId,
    pub bounds: Rect,
    pub pose: crate::scene::camera::ViewCameraPose,
}
impl StereoSceneExecutionView {
    pub fn set_raster_quality(&mut self, quality: QualityProfile) {
        for view in &mut self.eyes {
            view.set_raster_quality(quality);
        }
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        runtime: &dyn SceneRenderSource,
        eyes: [StereoEye; 2],
        textures: &WorldTextures,
    ) -> Result<(), String> {
        if eyes[0].image == eyes[1].image {
            return Err("stereo eyes require distinct target images".into());
        }
        // A stereo pair has one simulation but independent view uniforms and depth targets.
        let mut shared = None;
        for (view, eye) in self.eyes.iter_mut().zip(eyes) {
            view.encode_camera(
                frame,
                eye.image,
                eye.bounds,
                runtime,
                ViewCameraSource::Eye(eye.pose, shared.take()),
                textures,
            )?;
            shared = view.gpu.as_ref().map(|gpu| (gpu.run, gpu.fluid.clock()));
        }
        Ok(())
    }
}
enum ViewCameraSource {
    Observer(OrbitCamera),
    Eye(
        crate::scene::camera::ViewCameraPose,
        Option<(SceneRunId, render::fluid_scene::FluidClock)>,
    ),
}

pub type WorldTextures = std::collections::BTreeMap<
    cell_3d::projection::ProjectedComponentId,
    (
        blueprint::OwnerHandle,
        eui::UiSurfaceOutput,
        Arc<render::ui::external_image::ExternalImageTarget>,
    ),
>;
pub fn resolve_world_textures(
    frame: &mut eui_winit::UiSurfaceGpuFrame<'_>,
    outputs: super::world_ui::WorldUiOutputs,
) -> Result<WorldTextures, String> {
    let mut textures = WorldTextures::new();
    for (id, (owner, output)) in outputs {
        if let Some(target) = frame
            .ui_surface(output.image, output.generation)
            .map_err(|e| e.to_string())?
        {
            textures.insert(id, (owner, output, target));
        }
    }
    Ok(textures)
}

type CommitRejectionKey = (Vec<SourceEpoch>, u64, u64);
type RenderedFrameKey = (
    u64,
    Option<cell_3d::runtime::TimeSample>,
    u64,
    StaticCamera,
    (u32, u32),
);
struct RuntimeGpu {
    domain: Arc<render::DeviceResources>,
    run: SceneRunId,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    effects: EffectRenderer,
    fire: render::fire_scene::SceneFireRenderer,
    fluid: render::fluid_scene::SceneFluidRenderer,
    colliders_pending: bool,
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
    commit_rejection: Option<(CommitRejectionKey, String)>,
    rendered: Option<RenderedFrameKey>,
    awaiting_world_present: bool,
    world_renderer: Option<render::three_d::ui_surface::UiWorldRenderer>,
    world_keys: Vec<(
        cell_3d::projection::ProjectedComponentId,
        blueprint::OwnerHandle,
        eui::UiSurfaceOutput,
    )>,
    world_input: Option<Arc<super::world_ui::WorldUiPresentation>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceEpoch {
    project: db::ProjectId,
    scene: db::AssetId,
    residency: u64,
    identity: Option<cell_resources::scene::SceneSourceIdentity>,
}
struct CompositeResources<'a> {
    sources: Vec<&'a cell_resources::scene::SceneRuntimeSnapshot>,
    adapters: Vec<SnapshotSource<'a>>,
}
impl<'a> CompositeResources<'a> {
    fn new(snapshot: &'a crate::scene::execution::SceneRenderSnapshot<'a>) -> Result<Self, String> {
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
        let adapters = sources.iter().map(|s| SnapshotSource(s)).collect();
        Ok(Self { sources, adapters })
    }
    fn epochs(&self) -> Vec<SourceEpoch> {
        self.sources
            .iter()
            .map(|s| SourceEpoch {
                project: s.project,
                scene: s.scene_asset,
                residency: s.residency_generation,
                identity: s.source_identity,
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
            if let Some(reference) = draw.material
                && let Some(version) = self.resolve_exact(&reference)?
            {
                materials.insert(version);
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
    fn material_owner(
        &self,
        v: cell_3d::projection::ResourceVersion,
    ) -> Option<render::three_d::SourceMaterialOwner> {
        self.adapters.iter().find_map(|s| s.material_owner(v))
    }
    fn texture_owner(
        &self,
        v: cell_3d::projection::ResourceVersion,
    ) -> Option<render::three_d::SourceTextureOwner> {
        self.adapters.iter().find_map(|s| s.texture_owner(v))
    }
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
    /// Blend between analytic and advected particles without changing playback.
    pub fn set_particle_flow_weight(&mut self, weight: f32) {
        self.particle_flow_weight = Some(weight);
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
            gpu.deferred_frame = true;
        }
    }

    /// View-local controls. No simulation, document or project state is changed.
    pub fn set_fire_view_options(&mut self, options: render::fire_scene::FireViewOptions) {
        if self.fire_view != options {
            self.fire_view = options;
            if let Some(gpu) = &mut self.gpu {
                gpu.fire.reset_history();
                gpu.rendered = None;
                gpu.deferred_frame = true;
            }
        }
    }

    pub fn presented_fire_stats(&self) -> Option<&render::fire_scene::FireViewStats> {
        self.gpu.as_ref()?.fire.presented_stats()
    }

    /// Host-only preference. Invalidate the picture, not the accepted simulation
    /// sample, upload progress, shared geometry or already presented interaction.
    pub fn set_raster_quality(&mut self, quality: QualityProfile) {
        if self.raster_quality() == quality {
            return;
        }
        self.quality_override = Some(quality);
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
            gpu.deferred_frame = true;
        }
    }
    pub fn raster_quality(&self) -> QualityProfile {
        self.quality_override.unwrap_or(QualityProfile::High)
    }
    /// Visual settings are scoped to this eye and survive disposable GPU rebuilds.
    pub fn set_fire_optics(&mut self, controls: FireOptics, bloom: bool) {
        let controls = controls.bounded();
        if self.fire_optics == controls && self.bloom == bloom {
            return;
        }
        self.fire_optics = controls;
        self.bloom = bloom;
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
            gpu.deferred_frame = true;
        }
    }
    pub fn last_encoded_stats(&self) -> Option<StaticViewStats> {
        self.gpu.as_ref()?.view.last_encoded_stats()
    }
    pub fn set_camera_plan(&mut self, plan: crate::scene::camera::RunCameraPlan) {
        self.camera_plan = Some(plan);
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
        }
    }
    pub fn camera_plan(&self) -> Option<&crate::scene::camera::RunCameraPlan> {
        self.camera_plan.as_ref()
    }
    pub fn clear_camera_plan(&mut self) {
        self.camera_plan = None;
        if let Some(gpu) = &mut self.gpu {
            gpu.rendered = None;
        }
    }

    pub fn clear(&mut self) {
        self.gpu = None;
        self.initialization_deferred = false;
    }
    /// A paused seek can still need simulation steps after the next present.
    pub fn fire_needs_redraw(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.fire.needs_redraw() || gpu.fluid.needs_redraw())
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
                && !gpu.fire.pending()
                && !gpu.fluid.pending()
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
        self.encode_with_world_ui(
            frame,
            image,
            bounds,
            runtime,
            observer,
            &WorldTextures::new(),
        )
    }
    /// Confirm that the window (or XR swapchain) presented the encoded view.
    /// Without this receipt the next encoder must retry an abandoned scene draw.
    pub fn world_view_presented(&mut self) -> Option<Arc<super::world_ui::WorldUiPresentation>> {
        let gpu = self.gpu.as_mut()?;
        gpu.fire.presented();
        gpu.fluid.presented();
        gpu.awaiting_world_present = false;
        gpu.world_input.clone()
    }
    pub fn world_ui_presentation(&self) -> Option<Arc<super::world_ui::WorldUiPresentation>> {
        self.gpu.as_ref()?.world_input.clone()
    }
    pub fn encode_with_world_ui(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        runtime: &dyn SceneRenderSource,
        observer: OrbitCamera,
        textures: &WorldTextures,
    ) -> Result<(), String> {
        self.encode_camera(
            frame,
            image,
            bounds,
            runtime,
            ViewCameraSource::Observer(observer),
            textures,
        )
    }
    fn encode_camera(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        runtime: &dyn SceneRenderSource,
        view_camera: ViewCameraSource,
        textures: &WorldTextures,
    ) -> Result<(), String> {
        if let Some(gpu) = &mut self.gpu {
            gpu.fire.abandon_candidate();
        }
        self.initialization_deferred = false;
        if let Some(gpu) = &mut self.gpu {
            gpu.fluid.mark_encoded(false);
        }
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
        let max_dimension = frame.context.device().limits().max_texture_dimension_2d;
        let plan =
            runtime_plan_with_bloom(projection, self.raster_quality(), max_dimension, self.bloom)?;
        #[cfg(test)]
        let plan = match self.test_display_override {
            Some(request) => ResolvedRenderPlan::resolve(
                request,
                RenderPolicyCapabilities {
                    max_dimension,
                    ..Default::default()
                },
                RenderPolicyBudget::default(),
            )
            .map_err(|e| e.to_string())?,
            None => plan,
        };
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.domain, domain) || gpu.run != run)
        {
            // A new Run owns no old camera targets or transient particle buffers. Static pools
            // retain shared geometry/textures; outstanding submissions retain their own pins.
            self.clear();
            let consumer = domain
                .scoped_consumer(
                    &format!("scene:{}:{}", source.project, source.scene_asset),
                    render::core::resource_budget::ConsumerKind::Scene,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let limits = StaticSceneLimits {
                max_texture_bytes: 768 * 1024 * 1024,
                max_decode_bytes: 768 * 1024 * 1024,
                ..Default::default()
            };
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
                fire: Default::default(),
                fluid: Default::default(),
                colliders_pending: false,
                gaussian,
                gaussian_source,
                sample: None,
                sample_epoch: None,
                gaussian_projection: projection.gaussians.clone(),
                residency: None,
                source_epochs: Vec::new(),
                deferred_frame: true,
                plan: plan.clone(),
                rendered: None,
                awaiting_world_present: false,
                world_renderer: None,
                world_keys: Vec::new(),
                world_input: None,
                rendered_target: Default::default(),
                commit_rejection: None,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        if let ViewCameraSource::Eye(_, Some((left_run, clock))) = &view_camera
            && *left_run == run
        {
            gpu.fluid.set_clock(clock.clone());
        }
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
            gpu.colliders_pending = true;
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
        if std::mem::take(&mut gpu.colliders_pending)
            && snapshot
                .effect_inputs
                .iter()
                .any(|i| !i.frame.fire.is_empty())
        {
            let accepted = gpu
                .renderer
                .scene_draw_identities()
                .collect::<std::collections::BTreeSet<_>>();
            gpu.fire
                .stage_colliders(super::scene_effects::freeze_fire_colliders(
                    projection,
                    &resources.sources,
                    |id| accepted.contains(id),
                ));
        }
        let (width, height) = target_size(
            size,
            frame.scale_factor,
            gpu.plan.max_dimension,
            StaticViewLimits::default(),
        )?;
        let camera_pose = match view_camera {
            ViewCameraSource::Eye(pose, _) => pose,
            ViewCameraSource::Observer(observer) => self
                .camera_plan
                .as_ref()
                .ok_or("运行视图未安装相机计划")?
                .resolve_pose(
                    &source.scene,
                    projection,
                    observer,
                    Vec2::new(width as f32, height as f32),
                )?,
        };
        let camera = camera_pose.scene;
        let render_key = (
            gpu.renderer.stats().update_generation,
            sample,
            sample_epoch,
            camera,
            (width, height),
        );
        let world_keys = textures
            .iter()
            .map(|(id, (owner, out, _))| (*id, *owner, *out))
            .collect::<Vec<_>>();
        if !gpu.awaiting_world_present
            && gpu.world_keys == world_keys
            && gpu
                .world_input
                .as_ref()
                .is_none_or(|p| p.viewport == bounds)
            && gpu.rendered == Some(render_key)
            && !gpu.fire.pending()
            && !gpu.fluid.pending()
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
        let particles = gpu.fire.particle_projection(
            &snapshot.effect_inputs,
            self.particle_flow_weight.unwrap_or(1.),
        );
        let Some(effects) = gpu
            .effects
            .prepare_managed_with_budget(
                &particles.inputs(),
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
        let scene_frame = StaticSceneFrame {
            target: &target,
            camera,
            clear: [0.018, 0.021, 0.028, 1.],
        };
        let mut panels = Vec::new();
        let mut model_ui_overrides = Vec::new();
        let mut input_panels = Vec::new();
        for panel in &projection.ui_surfaces {
            if let Some((owner, out, texture)) = textures.get(&panel.component) {
                if let Some((slot, primitive_index)) = panel.surface.model_material_binding() {
                    model_ui_overrides.push(render::three_d::DynamicUiMaterialOverride {
                        entity: panel.entity,
                        primitive_index,
                        slot,
                        texture: texture.clone(),
                    });
                    input_panels.push(super::world_ui::WorldUiPanel {
                        owner: *owner,
                        placement: panel.clone(),
                        geometry: super::world_ui::WorldUiPanelGeometry::ModelMesh {
                            entity: panel.entity,
                            primitive_index,
                        },
                        logical: out.rect,
                        generation: out.generation,
                        hit_revision: out.hit_revision,
                    });
                } else {
                    panels.push((panel, texture.clone()));
                    input_panels.push(super::world_ui::WorldUiPanel {
                        owner: *owner,
                        placement: panel.clone(),
                        geometry: super::world_ui::WorldUiPanelGeometry::Surface(
                            panel.surface.geometry().map_err(|e| e.to_string())?,
                        ),
                        logical: out.rect,
                        generation: out.generation,
                        hit_revision: out.hit_revision,
                    });
                }
            }
        }
        gpu.renderer
            .set_dynamic_ui_materials(&model_ui_overrides, frame.pins)
            .map_err(|e| e.to_string())?;
        let world_draw = if !panels.is_empty() {
            gpu.world_renderer
                .get_or_insert_with(|| {
                    render::three_d::ui_surface::UiWorldRenderer::new(frame.context.device())
                })
                .prepare(
                    frame.context,
                    gpu.renderer.consumer(),
                    camera,
                    &panels,
                    frame.resources,
                    frame.pins,
                )?
        } else {
            None
        };
        gpu.fire.configure_history(
            frame.context,
            gpu.renderer.consumer(),
            self.fire_view,
            match self.camera_plan.as_ref() {
                Some(crate::scene::camera::RunCameraPlan::Authored(id)) => Some(*id),
                _ => None,
            },
            snapshot.sample.request_generation,
        );
        let mut overlay_error = None;
        let Some(_) = gpu.fluid.prepare(
            frame.context,
            &snapshot.effect_inputs,
            camera,
            &mut gpu.view,
            frame.resources,
            frame.pins,
            gpu.renderer.consumer(),
        )?
        else {
            gpu.deferred_frame = true;
            return Ok(());
        };
        gpu.view.set_fire_optics(self.fire_optics);
        let fire = gpu.fire.prepare(
            frame.context,
            &snapshot.effect_inputs,
            frame.encoder,
            camera,
            &mut gpu.view,
            gpu.plan.requested.quality,
        )?;
        let result = if effects.has_volumes() || world_draw.is_some() || fire {
            gpu.renderer.encode_with_linear_depth_overlay(
                &mut gpu.view,
                frame.encoder,
                scene_frame,
                None,
                |encoder, hdr, depth| {
                    if gaussian_prepared.is_some() || world_draw.is_some() {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("run.depth-tested-overlays"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: hdr,
                                resolve_target: None,
                                depth_slice: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: depth,
                                    depth_ops: None,
                                    stencil_ops: None,
                                },
                            ),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        if let Some(world) = &world_draw {
                            gpu.world_renderer
                                .as_ref()
                                .unwrap()
                                .encode(&mut pass, world);
                        }
                        if gaussian_prepared.is_some() {
                            gpu.gaussian.encode_in_linear_pass(&mut pass);
                        }
                    }
                    if let Err(error) = gpu.fire.encode(encoder, camera, hdr, depth) {
                        overlay_error = Some(error);
                        return;
                    }
                    if let Err(error) = gpu.effects.encode_with_depth(&effects, encoder, hdr, depth)
                    {
                        overlay_error = Some(error.to_string());
                    }
                },
            )
        } else {
            gpu.renderer.encode_with_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                scene_frame,
                None,
                |pass| {
                    if gaussian_prepared.is_some() {
                        gpu.gaussian.encode_in_linear_pass(pass);
                    }
                    gpu.effects.encode(&effects, pass);
                },
            )
        }
        .map_err(|e| e.to_string())
        .and_then(|()| overlay_error.map_or(Ok(()), Err));
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.fire.pin_history(frame.pins)?;
        gpu.fire.mark_encoded(result.is_ok());
        gpu.fluid.mark_encoded(result.is_ok());
        if result.is_ok() {
            gpu.rendered = Some(render_key);
            gpu.awaiting_world_present = fire
                || gpu.fluid.awaiting_present()
                || !world_keys.is_empty()
                || !gpu.world_keys.is_empty();
            gpu.world_keys = world_keys;
            gpu.world_input = (!input_panels.is_empty()).then(|| {
                Arc::new(super::world_ui::WorldUiPresentation {
                    viewport: bounds,
                    camera: cell_3d::picking::PickCamera {
                        origin: camera.origin,
                        view_projection: camera.view_projection,
                    },
                    panels: input_panels,
                    projection: projection.clone(),
                    sources: std::iter::once(snapshot.source.clone())
                        .chain(snapshot.additional_sources.iter().map(|s| Arc::clone(s)))
                        .collect(),
                })
            });
            gpu.rendered_target = Arc::downgrade(&target);
            gpu.deferred_frame = false;
        }
        result
    }
}

#[cfg(test)]
fn runtime_plan(
    projection: &cell_3d::projection::SceneProjection,
    quality: QualityProfile,
    max_dimension: u32,
) -> Result<ResolvedRenderPlan, String> {
    runtime_plan_with_bloom(projection, quality, max_dimension, false)
}

fn runtime_plan_with_bloom(
    projection: &cell_3d::projection::SceneProjection,
    quality: QualityProfile,
    max_dimension: u32,
    bloom: bool,
) -> Result<ResolvedRenderPlan, String> {
    use cell_3d::display::{DisplayPreset, DisplayRequest, LightingSource, ViewPurpose};
    let mut request =
        DisplayRequest::preset(DisplayPreset::RuntimeQuality, ViewPurpose::RunPreview);
    request.quality = quality;
    request.bloom = bloom;
    // Imported/static teaching scenes often have no authored light. Studio defaults belong only
    // to this observation view; even a Point-only authored rig retains its original lighting.
    if projection.lights.is_empty() && projection.area_lights.is_empty() {
        request.lighting = LightingSource::StudioLights;
        request.studio_ibl = true;
    }
    ResolvedRenderPlan::resolve(
        request,
        RenderPolicyCapabilities {
            max_dimension,
            ..Default::default()
        },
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
#[path = "execution_view_tests.rs"]
mod tests;
