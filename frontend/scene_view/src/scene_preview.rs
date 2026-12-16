//! 窗口持有的预览组合；作者状态与资源 I/O 仍由 ProjectSession 管理。
use cell_3d::{asset::*, gaussian::GaussianCloud, projection::ResourceVersion};
use cell_3d::{
    document::{SceneComponentId, SceneComponentKind, SceneEntityId},
    projection::{
        DrawIdentity, ProjectedComponentId, ProjectedEntityId, ProjectedLightId, SceneProjection,
    },
};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use math::Vec2;
use render::gaussian::{GaussianCamera, GaussianRenderer};
use render::three_d::{
    OrbitCamera, SceneRenderSource, StaticEnvironment, StaticSceneLimits, StaticSceneRenderer,
    StaticSceneView, StaticViewLimits,
};
use render::three_d::{SceneHighlight, StaticCamera, ViewportPalette};
use scene_editor::{SceneResourceSnapshot, SnapshotPickGeometry};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Default)]
/// 单视图预览协调器，保留观察相机、CPU/GPU 缓存、候选和拾取状态；不拥有项目写入。
pub struct ScenePreview {
    pub scene_evaluations: usize,
    gpu: Option<PreviewGpu>,
    particle_flow_weight: Option<f32>,
    fire_view: render::fire_scene::FireViewOptions,
    palette: ViewportPalette,
    display_request: Option<cell_3d::display::DisplayRequest>,
    fire_optics: render::three_d::FireOptics,
    pub selected: Option<SceneEntityId>,
    pub hover_probe: Option<(Vec2, Rect)>,
    hover_key: Option<(Vec2, Rect, StaticCamera)>,
    hovered: Option<SceneEntityId>,
    pub orbit: OrbitCamera,
    observing_camera: Option<cell_3d::document::SceneComponentId>,
    parameter_preview: Option<ParameterPreview>,
    parametric_preparation: crate::parametric_preparation::ParametricPreparation,
    pub fit_requested: bool,
    pub interaction: crate::scene_interaction::SceneInteraction,
    playback: Option<cell_3d::runtime::PlaybackGroup>,
    playback_clip: Option<ResourceVersion>,
    clock_source: Option<(
        db::ProjectId,
        db::AssetId,
        cell_project::ProjectRevision,
        u64,
        Option<ResourceVersion>,
    )>,
    picker: cell_3d::picking::PickService,
    picker_scope: Option<(db::ProjectId, db::AssetId)>,
    effects: cell_player::scene::scene_effects::SceneEffects,
    gpu_budget_deferred: bool,
    gpu_prepare_warning: Option<String>,
}
type SceneSourceKey = (
    db::ProjectId,
    db::AssetId,
    cell_project::ProjectRevision,
    u64,
);
#[derive(Clone, Debug, PartialEq)]
enum SceneEvaluationKey {
    Empty,
    Scene(Box<SceneEvaluation>),
}
#[derive(Clone, Debug, PartialEq)]
/// CPU 场景求值缓存键，记录来源、Clip、时间样本及临时变换/几何覆盖。
struct SceneEvaluation {
    source: SceneSourceKey,
    clip: Option<ResourceVersion>,
    sample: cell_3d::runtime::TimeSample,
    looping: bool,
    draft: Option<(SceneEntityId, cell_3d::document::SceneTransform)>,
    parametric: Option<(SceneComponentId, SceneComponentKind)>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
/// GPU 资源准备键，将 CPU 求值代际与驻留版本及显示需求分开。
struct GpuPreparationKey {
    evaluation_revision: u64,
    residency: Option<u64>,
    demand: Option<cell_3d::display::ResourceDemand>,
}
#[derive(Clone, PartialEq)]
/// 整帧提交失败的完整条件键，避免相同预算与来源下每帧重复失败。
struct CommitFailureKey {
    source: Option<SceneSourceKey>,
    residency: Option<u64>,
    demand: Option<cell_3d::display::ResourceDemand>,
    display: cell_3d::display::DisplayRequest,
    upload_limit: u64,
    clip: Option<ResourceVersion>,
    seek_generation: u64,
    parametric: Option<(SceneComponentId, SceneComponentKind)>,
}
fn reusable_commit_rejection(
    rejection: &mut Option<(CommitFailureKey, String)>,
    current: &CommitFailureKey,
) -> Option<String> {
    if let Some((key, message)) = rejection.as_ref()
        && key == current
    {
        return Some(message.clone());
    }
    *rejection = None;
    None
}
#[derive(Clone, Copy)]
/// 最后成功编码完整帧的相机、视口与编辑视角，供观察快照及坐标映射使用。
struct PresentedFrame {
    camera: StaticCamera,
    logical_size: Vec2,
    focus: [f64; 3],
    editor_view: cell_player::scene::camera::EditorViewSnapshot,
}
impl PresentedFrame {
    fn map_point(self, viewport: Vec2, point: Vec2) -> Result<Vec2, String> {
        if !viewport.x.is_finite()
            || !viewport.y.is_finite()
            || viewport.x <= 0.
            || viewport.y <= 0.
            || !point.x.is_finite()
            || !point.y.is_finite()
        {
            return Err("当前视口不能映射到已呈现帧".into());
        }
        Ok(Vec2::new(
            point.x * self.logical_size.x / viewport.x,
            point.y * self.logical_size.y / viewport.y,
        ))
    }
}
/// 等待 GPU 接受的完整候选投影、来源与特效帧，未完成前不替换已呈现状态。
struct PendingGpuScene {
    key: GpuPreparationKey,
    projection: SceneProjection,
    source: Option<Arc<SceneResourceSnapshot>>,
    effects: cell_player::scene::scene_effects::SceneEffectsFrame,
}
#[derive(PartialEq)]
struct ScenePicture {
    source: GpuPreparationKey,
    camera: StaticCamera,
    orbit: OrbitCamera,
    environment: StaticEnvironment,
    plan: render::three_d::ResolvedRenderPlan,
    palette: ViewportPalette,
    selected: Option<SceneEntityId>,
    hovered: Option<SceneEntityId>,
    helpers: render::three_d::GizmoMesh,
}

/// 视图持有的 renderer、GPU 准备/接受状态及资源缓存，借用 Host 设备编码而不提交队列。
struct PreviewGpu {
    picture: Option<(ScenePicture, render::ui::external_image::QueuedImage)>,
    scope: Option<(db::ProjectId, db::AssetId)>,
    device: Arc<wgpu::Device>,
    renderer: StaticSceneRenderer,
    effects_renderer: render::effects::EffectRenderer,
    fire: render::fire_scene::SceneFireRenderer,
    fluid: render::fluid_scene::SceneFluidRenderer,
    gaussian_renderer: GaussianRenderer,
    gaussian_source: Option<(cell_project::ProjectRevision, u64, u64, Arc<GaussianCloud>)>,
    view: StaticSceneView,
    projection: Arc<SceneProjection>,
    ready_projection: Arc<SceneProjection>,
    prepared_residency: Option<u64>,
    prepared_evaluation_revision: u64,
    evaluation_revision: u64,
    requested_gpu_key: Option<GpuPreparationKey>,
    pending_scene: Option<PendingGpuScene>,
    commit_rejection: Option<(CommitFailureKey, String)>,
    accepted_source: Option<Arc<SceneResourceSnapshot>>,
    presented_source: Option<Arc<SceneResourceSnapshot>>,
    presented_projection: Arc<SceneProjection>,
    presented_frame: Option<PresentedFrame>,
    accepted_effects: cell_player::scene::scene_effects::SceneEffectsFrame,
    evaluation: Option<SceneEvaluationKey>,
    prepared_demand: Option<cell_3d::display::ResourceDemand>,
    version: Option<(
        db::ProjectId,
        db::AssetId,
        cell_project::ProjectRevision,
        u64,
    )>,
}

impl PreviewGpu {
    fn stage_fire_colliders(&mut self) {
        if self
            .accepted_effects
            .inputs()
            .iter()
            .any(|i| !i.frame.fire.is_empty())
        {
            let bodies = self
                .accepted_source
                .as_ref()
                .map_or_else(Default::default, |s| {
                    cell_player::scene::scene_effects::freeze_fire_colliders(
                        &self.ready_projection,
                        &[s.runtime_snapshot().as_ref()],
                        |_| true,
                    )
                });
            self.fire.stage_colliders(bodies);
        }
    }
}

#[derive(Clone)]
/// 绑定精确作者身份的临时组件参数覆盖，只用于视图候选准备。
pub struct ParameterPreview {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub project_revision: cell_project::ProjectRevision,
    pub author_revision: u64,
    pub entity: SceneEntityId,
    pub component: SceneComponentId,
    pub kind: SceneComponentKind,
}
impl ScenePreview {
    /// View-local controls. No simulation, document or project state is changed.
    pub fn set_fire_view_options(&mut self, options: render::fire_scene::FireViewOptions) {
        if self.fire_view != options {
            self.fire_view = options;
            if let Some(gpu) = &mut self.gpu {
                gpu.fire.reset_history();
            }
        }
    }

    pub fn presented_fire_stats(&self) -> Option<&render::fire_scene::FireViewStats> {
        self.gpu.as_ref()?.fire.presented_stats()
    }

    /// 捕获最后成功编码的完整图像，不捕获待处理导航请求。
    pub fn capture_editor_view(
        &self,
    ) -> Result<cell_player::scene::camera::EditorViewSnapshot, String> {
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.presented_frame)
            .map(|frame| frame.editor_view)
            .ok_or_else(|| "场景尚未呈现有效编辑视角".into())
    }

    /// 将捕获绑定到所选文档身份，同时保留其最后呈现的修订。
    pub fn capture_editor_view_for(
        &self,
        source: &SceneResourceSnapshot,
    ) -> Result<cell_player::scene::camera::EditorViewSnapshot, String> {
        let presented = self
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.presented_source.as_ref())
            .ok_or("场景尚未呈现有效编辑视角")?;
        if presented.project != source.project || presented.scene_asset != source.scene_asset {
            return Err("已呈现编辑视角不属于当前场景".into());
        }
        self.capture_editor_view()
    }
    pub fn set_parameter_preview(&mut self, candidate: Option<ParameterPreview>) {
        self.parameter_preview = candidate;
    }
    pub fn parameter_preview(&self) -> Option<&ParameterPreview> {
        self.parameter_preview.as_ref()
    }
    pub fn view_from_camera(&mut self, component: cell_3d::document::SceneComponentId) {
        self.observing_camera = Some(component);
        self.interaction.cancel();
    }
    pub fn stop_camera_view(&mut self) {
        self.observing_camera = None;
    }
    pub fn observing_camera(&self) -> Option<cell_3d::document::SceneComponentId> {
        self.observing_camera
    }
    /// 隐藏编辑视图只释放未完成工作；已接受 GPU/呈现图像及 CPU 求值/时钟保持，
    /// Stop 后同一来源仍可重新开始准备。
    pub fn suspend_gpu_preparation(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.fluid.mark_encoded(false);
            gpu.renderer.cancel_streamed_update();
            gpu.effects_renderer.cancel_pending_uploads();
            gpu.gaussian_renderer.cancel_streamed();
            gpu.pending_scene = None;
            gpu.requested_gpu_key = None;
            gpu.commit_rejection = None;
        }
        self.parametric_preparation.cancel();
        self.gpu_budget_deferred = false;
        self.gpu_prepare_warning = None;
    }
    /// View-only comparison. The accepted frame and 60 Hz simulation are unchanged.
    pub fn set_particle_flow_weight(&mut self, weight: f32) {
        self.particle_flow_weight = Some(weight);
    }

    pub fn fire_needs_redraw(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.fire.needs_redraw() || g.fluid.needs_redraw())
    }
    pub fn gpu_frame_presented(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.fire.presented();
            gpu.fluid.presented();
        }
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        eui_winit::FrameDemand {
            cpu_preparation_pending: self.parametric_preparation.pending()
                || self.gpu.as_ref().is_some_and(|g| {
                    g.renderer.streamed_cpu_preparation_pending()
                        || g.effects_renderer.cpu_preparation_pending()
                        || g.gaussian_renderer.cpu_preparation_pending()
                }),
            budget_deferred: self.gpu_budget_deferred
                || self.gpu.as_ref().is_some_and(|g| {
                    g.effects_renderer.budget_deferred() || g.gaussian_renderer.budget_deferred()
                }),
            ..Default::default()
        }
    }
    pub fn gpu_resources_pending_for_test(&self) -> bool {
        self.gpu.as_ref().is_some_and(|g| {
            g.fire.pending()
                || g.fluid.pending()
                || g.renderer.streamed_status().pending
                || g.effects_renderer.pending_resources() > 0
        })
    }
    /// 只更新视口配色。显示方案、观察相机和动画时钟继续沿用当前状态。
    pub fn set_theme(&mut self, theme: &eui::Theme) -> bool {
        let palette = crate::viewport_palette(theme);
        if self.palette == palette {
            return false;
        }
        self.palette = palette;
        true
    }

    /// Runtime-only visual controls. Bloom enablement stays in DisplayRequest.
    pub fn set_fire_optics(&mut self, controls: render::three_d::FireOptics) {
        let controls = controls.bounded();
        if self.fire_optics != controls {
            self.fire_optics = controls;
            if let Some(gpu) = &mut self.gpu {
                gpu.commit_rejection = None;
            }
        }
    }

    pub fn set_display_request(
        &mut self,
        request: cell_3d::display::DisplayRequest,
    ) -> Result<(), String> {
        render::three_d::ResolvedRenderPlan::resolve(
            request,
            Default::default(),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
        self.display_request = Some(request);
        if let Some(gpu) = &mut self.gpu {
            gpu.commit_rejection = None;
        }
        Ok(())
    }
    /// Host quality preference. Preserve lighting, authored assets and the presentation clock.
    pub fn set_display_quality(&mut self, quality: cell_3d::display::QualityProfile) {
        let mut request = self.display_request();
        if request.quality != quality {
            request.quality = quality;
            self.display_request = Some(request);
            if let Some(gpu) = &mut self.gpu {
                gpu.commit_rejection = None;
            }
        }
    }

    pub fn display_request(&self) -> cell_3d::display::DisplayRequest {
        self.display_request
            .unwrap_or_else(Self::default_display_request)
    }
    pub fn default_display_request() -> cell_3d::display::DisplayRequest {
        use cell_3d::display::*;
        DisplayRequest {
            shading: ShadingMode::UnlitTextured,
            tone_mapping: false,
            lighting: LightingSource::None,
            shadows: false,
            studio_ibl: false,
            ..DisplayRequest::preset(DisplayPreset::EditPreview, ViewPurpose::SceneEdit)
        }
    }

    pub fn last_encoded_stats(&self) -> Option<render::three_d::StaticViewStats> {
        self.gpu.as_ref()?.view.last_encoded_stats()
    }
    pub fn display_shadow_status(&self) -> Option<render::three_d::DirectionalShadowStatus> {
        self.gpu.as_ref().map(|gpu| gpu.view.shadow_status())
    }
    pub fn display_preparing(&self) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| {
            gpu.pending_scene.is_some()
                || gpu.renderer.streamed_status().pending
                || self
                    .resolved_display_plan()
                    .ok()
                    .is_some_and(|plan| gpu.prepared_demand.is_some_and(|d| !d.covers(plan.demand)))
        })
    }
    pub fn resolved_display_plan(&self) -> Result<render::three_d::ResolvedRenderPlan, String> {
        let max_dimension = self
            .gpu
            .as_ref()
            .map_or(4096, |gpu| gpu.device.limits().max_texture_dimension_2d);
        self.display_plan_for_device(max_dimension)
    }
    fn display_plan_for_device(
        &self,
        max_dimension: u32,
    ) -> Result<render::three_d::ResolvedRenderPlan, String> {
        render::three_d::ResolvedRenderPlan::resolve(
            self.display_request(),
            render::three_d::RenderPolicyCapabilities {
                max_dimension,
                ..Default::default()
            },
            // Preserve the existing editor attachment budget, including HDR overlays.
            render::three_d::RenderPolicyBudget {
                max_dimension: 4096,
            },
        )
        .map_err(|e| e.to_string())
    }
    pub fn accept_snapshot(&mut self, snapshot: &SceneResourceSnapshot) {
        if self.parameter_preview.as_ref().is_some_and(|candidate| {
            (
                candidate.project,
                candidate.asset,
                candidate.project_revision,
                candidate.author_revision,
            ) != (
                snapshot.project,
                snapshot.scene_asset,
                snapshot.project_revision,
                snapshot.author_revision,
            )
        }) {
            self.parameter_preview = None;
        }
        if self
            .observing_camera
            .is_some_and(|id| !snapshot.scene.components.contains_key(&id))
        {
            self.observing_camera = None;
        }
        let scope = (snapshot.project, snapshot.scene_asset);
        if self.picker_scope != Some(scope) {
            self.picker.clear();
            self.picker_scope = Some(scope);
        }
        // 已接受图像仍在显示时，旧几何仍是合法拾取依赖；
        // 成功编码替换图像时才退役它，不能在更早的 CPU 描述批次中退役。
        if let Some(gpu) = self.gpu.as_ref().filter(|gpu| gpu.scope == Some(scope)) {
            let mut retained = snapshot.projection.clone();
            retained
                .draws
                .extend(gpu.presented_projection.draws.iter().cloned());
            self.picker.retain_for_projection(&retained);
        } else {
            self.picker.retain_for_projection(&snapshot.projection);
        }
    }
    pub fn resource_update_generation(&self) -> u64 {
        self.gpu
            .as_ref()
            .map_or(0, |g| g.renderer.stats().update_generation)
    }
    pub fn pick_cache_stats(&self) -> cell_3d::picking::PickStats {
        self.picker.stats()
    }

    pub fn hovered_for_test(&self) -> Option<SceneEntityId> {
        self.hovered
    }

    pub fn animation_time_for_test(&self) -> Option<f64> {
        self.playback
            .as_ref()
            .map(|playback| playback.time_seconds())
    }

    pub fn pick(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<cell_3d::picking::PickResult, String> {
        let Some(gpu) = &self.gpu else {
            return Ok(Default::default());
        };
        let Some(accepted) = &gpu.presented_source else {
            return Ok(Default::default());
        };
        if (accepted.project, accepted.scene_asset) != (snapshot.project, snapshot.scene_asset) {
            return Ok(Default::default());
        }
        let Some(frame) = gpu.presented_frame else {
            return Ok(Default::default());
        };
        let projection = Arc::clone(&gpu.presented_projection);
        let accepted = accepted.clone();
        let point = frame.map_point(viewport, point)?;
        self.pick_with_camera(
            &accepted,
            &projection,
            frame.camera,
            frame.logical_size,
            point,
        )
    }
    pub fn pick_helper(
        &self,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<Option<SceneEntityId>, String> {
        let Some(gpu) = &self.gpu else {
            return Ok(None);
        };
        let Some(snapshot) = &gpu.presented_source else {
            return Ok(None);
        };
        let Some(frame) = gpu.presented_frame else {
            return Ok(None);
        };
        let point = frame.map_point(viewport, point)?;
        Ok(crate::scene_helpers::ProjectedHelpers::new(
            &snapshot.scene,
            &gpu.presented_projection,
            frame.camera,
            frame.logical_size,
        )
        .hit(point))
    }

    /// 作者菜单使用的可丢弃放置候选，不修改 Scene。
    pub fn creation_transform(
        &self,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<cell_3d::document::SceneTransform, String> {
        let frozen = self.gpu.as_ref().and_then(|gpu| gpu.presented_frame);
        let (camera, viewport, point, focus) = if let Some(frame) = frozen {
            (
                frame.camera,
                frame.logical_size,
                frame.map_point(viewport, point)?,
                frame.focus,
            )
        } else {
            let fallback_projection;
            let projection = match &self.gpu {
                Some(gpu) => gpu.presented_projection.as_ref(),
                None => {
                    fallback_projection = SceneProjection::default();
                    &fallback_projection
                }
            };
            (
                preview_camera(self.observing_camera, self.orbit, projection, viewport, 0.)?,
                viewport,
                point,
                self.orbit.focus(),
            )
        };
        let ray = cell_3d::picking::PickService::ray_for_screen(&cell_3d::picking::PickRequest {
            viewport: [viewport.x, viewport.y],
            screen_point: [point.x, point.y],
            camera: cell_3d::picking::PickCamera {
                view_projection: camera.view_projection,
                origin: camera.origin,
            },
            backface: cell_3d::picking::PickBackfaceMode::IncludeBackFaces,
            max_hits: 1,
        })
        .map_err(|error| error.to_string())?;
        let distance = (0.0 - ray.origin[1]) / ray.direction[1];
        let translation = if ray.direction[1].abs() > 1e-8
            && distance.is_finite()
            && (0.0..=1e6).contains(&distance)
        {
            std::array::from_fn(|axis| ray.origin[axis] + ray.direction[axis] * distance)
        } else {
            focus
        };
        let transform = cell_3d::document::SceneTransform {
            translation,
            ..Default::default()
        };
        transform.validate().map_err(|error| error.to_string())?;
        Ok(transform)
    }
    fn pick_projection(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        projection: &SceneProjection,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<cell_3d::picking::PickResult, String> {
        let camera = preview_camera(self.observing_camera, self.orbit, projection, viewport, 0.)?;
        self.pick_with_camera(snapshot, projection, camera, viewport, point)
    }
    fn pick_with_camera(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        projection: &SceneProjection,
        camera: StaticCamera,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<cell_3d::picking::PickResult, String> {
        let request = cell_3d::picking::PickRequest {
            viewport: [viewport.x, viewport.y],
            screen_point: [point.x, point.y],
            camera: cell_3d::picking::PickCamera {
                view_projection: camera.view_projection,
                origin: camera.origin,
            },
            backface: cell_3d::picking::PickBackfaceMode::IncludeBackFaces,
            max_hits: 64,
        };
        self.picker
            .pick(projection, &request, &SnapshotPickGeometry::new(snapshot))
            .map_err(|error| error.to_string())
    }
    pub fn seed_picker_for_test(&mut self, snapshot: &SceneResourceSnapshot) {
        self.pick_projection(
            snapshot,
            &snapshot.ready_projection(),
            Vec2::splat(200.),
            Vec2::splat(100.),
        )
        .unwrap();
    }

    pub fn set_animation_clip(&mut self, clip: Option<ResourceVersion>) {
        self.playback_clip = clip;
        self.clock_source = None;
        let old = self.playback.take();
        self.playback = clip.and_then(|_| {
            let mut c = cell_3d::runtime::PlaybackGroup::new(1.).ok()?;
            if let Some(old) = old {
                c.speed = old.speed;
                c.looping = old.looping;
            }
            Some(c)
        });
    }
    pub fn play_animation(&mut self) {
        if let Some(playback) = &mut self.playback {
            if !playback.looping && playback.time_seconds() >= playback.last_frame_seconds() {
                playback.reset();
            }
            playback.playing = true;
        }
    }
    pub fn is_animation_playing(&self) -> bool {
        self.playback
            .as_ref()
            .is_some_and(|playback| playback.playing)
    }
    pub fn pause_animation(&mut self) {
        if let Some(playback) = &mut self.playback {
            playback.playing = false;
        }
    }
    pub fn ensure_first_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
    ) -> Result<(), String> {
        if snapshot.animations.is_empty() && !snapshot.effects.is_empty() {
            self.playback_clip = None;
            return self.configure_clock(snapshot);
        }
        if self
            .playback_clip
            .is_none_or(|clip| !snapshot.animations.contains_key(&clip))
        {
            let clip = available_animation_clips(snapshot)
                .first()
                .map(|(id, _)| *id)
                .ok_or("当前 Scene 没有 Animation 资源")?;
            self.set_animation_clip(Some(clip));
        }
        self.configure_clock(snapshot)
    }

    pub fn animation_name<'a>(&self, snapshot: &'a SceneResourceSnapshot) -> Option<&'a str> {
        self.playback_clip
            .and_then(|clip| snapshot.animations.get(&clip))
            .map(|animation| animation.clip.name.as_str())
            .or_else(|| (!snapshot.effects.is_empty()).then_some("特效周期"))
    }

    pub fn next_animation_clip(
        &mut self,
        snapshot: &SceneResourceSnapshot,
    ) -> Result<String, String> {
        let available = available_animation_clips(snapshot);
        if available.is_empty() && !snapshot.effects.is_empty() {
            self.ensure_first_animation(snapshot)?;
            return Ok("特效周期".into());
        }
        if available.is_empty() {
            return Err("当前 Scene 没有 Animation 资源".into());
        }
        let next = self
            .playback_clip
            .and_then(|current| available.iter().position(|(id, _)| *id == current))
            .map_or(0, |index| (index + 1) % available.len());
        let (clip, name) = &available[next];
        self.set_animation_clip(Some(*clip));
        self.configure_clock(snapshot)?;
        Ok(name.clone())
    }
    fn configure_clock(&mut self, snapshot: &SceneResourceSnapshot) -> Result<(), String> {
        let key = (
            snapshot.project,
            snapshot.scene_asset,
            snapshot.project_revision,
            snapshot.author_revision,
            self.playback_clip,
        );
        if self.clock_source == Some(key) && self.playback.is_some() {
            return Ok(());
        }
        let duration =
            cell_player::scene::scene_effects::group_duration(snapshot, self.playback_clip);
        if duration <= 0. {
            return Ok(());
        }
        if self
            .playback
            .as_ref()
            .is_none_or(|c| c.duration_seconds() != duration)
        {
            let old = self.playback.take();
            let mut clock =
                cell_3d::runtime::PlaybackGroup::new(duration).map_err(|e| e.to_string())?;
            if let Some(old) = old {
                clock.playing = old.playing;
                clock.looping = old.looping;
                clock.speed = old.speed;
                clock.seek(old.phase_seconds()).map_err(|e| e.to_string())?;
            }
            self.playback = Some(clock);
        }
        self.clock_source = Some(key);
        Ok(())
    }
    pub fn seek_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        time: f64,
    ) -> Result<(), String> {
        self.configure_clock(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.playing = false;
            c.seek(time).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn update_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        dt: f64,
    ) -> Result<(), String> {
        if self.playback.is_none() {
            return Ok(());
        }
        self.configure_clock(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.advance(dt).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn step_animation(&mut self, snapshot: &SceneResourceSnapshot) -> Result<(), String> {
        self.step_frame(snapshot, true)
    }
    pub fn step_frame(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        forward: bool,
    ) -> Result<(), String> {
        self.configure_clock(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.step_frame(forward);
        }
        Ok(())
    }
    pub fn playback_warning(&self) -> Option<&str> {
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.fire.warning().or_else(|| gpu.fluid.warning()))
            .or(self.effects.warning.as_deref())
    }
    pub fn feedback_pending(&self) -> bool {
        self.effects.warning_changed
    }
    pub fn acknowledge_feedback(&mut self) {
        self.effects.warning_changed = false;
    }
    pub fn playback_position(&self) -> (f64, f64) {
        self.playback
            .as_ref()
            .map_or((0., 0.), |c| (c.phase_seconds(), c.duration_seconds()))
    }
    pub fn set_looping(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        value: bool,
    ) -> Result<(), String> {
        self.ensure_first_animation(snapshot)?;
        if let Some(c) = &mut self.playback {
            let phase = c.phase_seconds();
            c.looping = value;
            c.seek(phase).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn set_speed(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        value: f64,
    ) -> Result<(), String> {
        if ![0.25, 0.5, 1., 2.].contains(&value) {
            return Err("无效播放速度".into());
        }
        self.ensure_first_animation(snapshot)?;
        if let Some(c) = &mut self.playback {
            c.speed = value;
        }
        Ok(())
    }
    pub fn stop_animation(&mut self) {
        if let Some(c) = &mut self.playback {
            c.playing = false;
            c.reset();
        }
    }
    /// 返回本次是否成功编码了一张新的视口画面。
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        snapshot: Option<&Arc<SceneResourceSnapshot>>,
    ) -> Result<bool, String> {
        if let Some(gpu) = &mut self.gpu {
            gpu.fire.abandon_candidate();
        }
        self.gpu_budget_deferred = false;
        if let Some(gpu) = &mut self.gpu {
            gpu.fluid.mark_encoded(false);
        }
        let gizmo_candidate = self.interaction.visual_component_edit();
        let parametric = snapshot.and_then(|source| {
            let preview = self
                .parameter_preview
                .as_ref()
                .filter(|p| {
                    (p.project, p.asset, p.project_revision, p.author_revision)
                        == (
                            source.project,
                            source.scene_asset,
                            source.project_revision,
                            source.author_revision,
                        )
                })
                .map(|p| (p.component, p.kind.clone()));
            gizmo_candidate.clone().or(preview).filter(|(_, kind)| {
                cell_3d::parametric::ParametricMesh::from_component(kind).is_some()
                    || cell_3d::parametric::ParametricCurve::from_component(kind).is_some()
            })
        });
        let transient =
            if let (Some(source), Some((component, kind))) = (snapshot, parametric.as_ref()) {
                self.parametric_preparation
                    .prepare(source, *component, kind)?
            } else {
                self.parametric_preparation.cancel();
                None
            };
        if parametric.is_some() && transient.is_none() && self.parametric_preparation.pending() {
            // 已接受外部图像、CPU 来源与拾取数据保持同一冻结代际。
            return Ok(false);
        }
        let snapshot = transient.as_ref().or(snapshot);
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            return Ok(false);
        }
        let device = frame.context.shared_device();
        let plan = self.display_plan_for_device(device.limits().max_texture_dimension_2d)?;
        let scope = snapshot.map(|s| (s.project, s.scene_asset));
        if self.picker_scope != scope {
            self.picker.clear();
            self.picker_scope = scope;
            self.hover_key = None;
            self.hovered = None;
        }
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device) || gpu.scope != scope)
        {
            if self
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.scope != scope || !Arc::ptr_eq(&gpu.device, &device))
            {
                self.gpu = None;
                frame.images.unregister(image);
            }
            let mut limits = StaticSceneLimits::default();
            if !cfg!(target_arch = "wasm32") {
                limits.max_texture_bytes = 768 * 1024 * 1024;
                limits.max_decode_bytes = 768 * 1024 * 1024;
            }
            let consumer = match scope {
                Some((project, scene)) => frame.context.device_resources().scoped_consumer(
                    &format!("scene:{project}:{scene}"),
                    render::core::resource_budget::ConsumerKind::Scene,
                    Default::default(),
                ),
                None => frame.context.device_resources().budget().register_consumer(
                    render::core::resource_budget::ConsumerKind::Other,
                    Default::default(),
                ),
            }
            .map_err(|e| e.to_string())?;
            let Some(renderer) = StaticSceneRenderer::with_consumer_and_frame_budget(
                frame.context,
                limits,
                consumer,
                frame.resources,
            )
            .map_err(|e| e.to_string())?
            else {
                self.gpu_budget_deferred = true;
                return Ok(false);
            };
            let view = StaticSceneView::try_new(&renderer, StaticViewLimits::default())
                .map_err(|e| e.to_string())?;
            let effects_renderer = render::effects::EffectRenderer::with_consumer(
                frame.context.device_resources().clone(),
                Default::default(),
                renderer.consumer().clone(),
            )
            .map_err(|e| e.to_string())?;
            let gaussian_renderer = GaussianRenderer::with_consumer(
                frame.context.device_resources().clone(),
                wgpu::TextureFormat::Rgba16Float,
                Some(wgpu::TextureFormat::Depth32Float),
                renderer.consumer().clone(),
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                picture: None,
                scope,
                device,
                effects_renderer,
                fire: Default::default(),
                fluid: Default::default(),
                gaussian_renderer,
                gaussian_source: None,
                renderer,
                view,
                projection: Default::default(),
                ready_projection: Default::default(),
                prepared_residency: None,
                prepared_evaluation_revision: 0,
                evaluation_revision: 0,
                requested_gpu_key: None,
                pending_scene: None,
                commit_rejection: None,
                accepted_source: None,
                presented_source: None,
                presented_projection: Default::default(),
                presented_frame: None,
                accepted_effects: Default::default(),
                evaluation: None,
                prepared_demand: None,
                version: None,
            });
            self.fit_requested = true;
        }
        let Some(gpu) = self.gpu.as_mut() else {
            return Err("场景 GPU 状态未初始化".into());
        };
        let version = snapshot.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        let draft = self.interaction.visual_edit();
        let sample = match self.playback.as_ref() {
            Some(c) => c.sample(),
            None => cell_3d::runtime::TimeSample::from_ticks(0., 0).map_err(|e| e.to_string())?,
        };
        let looping = self.playback.as_ref().is_none_or(|c| c.looping);
        let failure_key = CommitFailureKey {
            source: version,
            residency: snapshot.map(|s| s.residency_generation),
            demand: snapshot.map(|s| s.demand),
            display: plan.actual,
            upload_limit: frame.resources.limits().upload_bytes,
            clip: self.playback_clip,
            seek_generation: sample.request_generation,
            parametric: parametric.clone(),
        };
        if let Some(message) = reusable_commit_rejection(&mut gpu.commit_rejection, &failure_key) {
            return Err(message);
        }
        let requested = version.map_or(SceneEvaluationKey::Empty, |source| {
            SceneEvaluationKey::Scene(Box::new(SceneEvaluation {
                source,
                clip: self.playback_clip,
                sample,
                looping,
                draft,
                parametric: parametric.clone(),
            }))
        });
        // 相机/高亮变化仍走下方视图路径，但不重新采样冻结场景；
        // Fit 是一次性范围请求，不作为保存键中的布尔状态。
        if gpu.evaluation.as_ref() != Some(&requested) || self.fit_requested {
            if let Some(snapshot) = snapshot {
                {
                    self.scene_evaluations += 1;
                }
                let projection = self.effects.sample(
                    snapshot,
                    self.playback_clip,
                    sample,
                    looping,
                    self.fit_requested || gpu.version != version,
                    draft,
                )?;
                gpu.projection = Arc::new(projection);
            } else {
                self.effects = Default::default();
                gpu.projection = Arc::default();
            }
            gpu.evaluation_revision = gpu
                .evaluation_revision
                .checked_add(1)
                .ok_or("scene evaluation generation exhausted")?;
            if gpu.version.map(|v| (v.0, v.1)) != version.map(|v| (v.0, v.1)) {
                self.fit_requested = true;
            }
            gpu.version = version;
            gpu.evaluation = Some(requested);
            self.hover_key = None;
        }
        // CPU 求值与资源驻留使用独立键；GPU 接受是第三个边界，
        // 所有复制和提交成功前保留旧投影、来源和特效。
        if let Some(snapshot) = snapshot {
            self.effects.refresh_resources(snapshot)?;
        }
        let key = GpuPreparationKey {
            evaluation_revision: gpu.evaluation_revision,
            residency: snapshot.map(|s| s.residency_generation),
            demand: snapshot.map(|s| s.demand),
        };
        // 画质升级时，不能因新增贴图尚未到达就用不完整投影替换已接受模型；
        // 新资源需求准备完成前继续绘制原完整资源集。
        let waiting_for_maps = snapshot.is_some_and(|snapshot| {
            gpu.accepted_source.as_ref().is_some_and(|old| {
                old.project == snapshot.project
                    && old.scene_asset == snapshot.scene_asset
                    && old.project_revision == snapshot.project_revision
                    && old.author_revision == snapshot.author_revision
                    && !old.demand.covers(snapshot.demand)
            }) && snapshot
                .readiness
                .values()
                .any(|state| matches!(state, scene_editor::SceneResourceReadiness::Pending))
        });
        if gpu.requested_gpu_key != Some(key) && !waiting_for_maps {
            let mut ready_projection = (*gpu.projection).clone();
            if let Some(snapshot) = snapshot {
                snapshot.retain_ready_draws(&mut ready_projection);
            }
            let residency_only_unchanged = gpu.pending_scene.is_none()
                && gpu
                    .requested_gpu_key
                    .is_some_and(|old| old.evaluation_revision == key.evaluation_revision)
                && key.demand == gpu.prepared_demand
                && ready_projection == *gpu.ready_projection;
            if residency_only_unchanged {
                gpu.accepted_source = snapshot.cloned();
                gpu.accepted_effects = self.effects.freeze_frame();
                gpu.stage_fire_colliders();
                gpu.prepared_residency = key.residency;
                gpu.prepared_evaluation_revision = key.evaluation_revision;
                gpu.requested_gpu_key = Some(key);
            } else {
                let started = match snapshot {
                    Some(snapshot) => gpu
                        .renderer
                        .begin_streamed_update(&ready_projection, &SnapshotSource(snapshot)),
                    None => gpu
                        .renderer
                        .begin_streamed_update(&ready_projection, &EmptySource),
                };
                if let Err(error) = started {
                    gpu.renderer.cancel_streamed_update();
                    gpu.pending_scene = None;
                    return Err(error.to_string());
                }
                gpu.pending_scene = Some(PendingGpuScene {
                    key,
                    projection: ready_projection,
                    source: snapshot.cloned(),
                    effects: self.effects.freeze_frame(),
                });
                gpu.requested_gpu_key = Some(key);
            }
        }
        if gpu.pending_scene.is_some() {
            let remaining = frame.resources.cpu_prepare_remaining();
            let cap = if remaining < StaticSceneRenderer::minimum_cpu_prepare_bytes() {
                0
            } else {
                remaining
            };
            let report = gpu
                .renderer
                .prepare_streamed_uploads(cap)
                .map_err(|e| e.to_string())?;
            frame
                .resources
                .report_cpu_prepared(report.cpu_packed_bytes)
                .map_err(|e| e.to_string())?;
            if report.blocked != self.gpu_prepare_warning {
                if let Some(blocked) = &report.blocked {
                    eprintln!("Scene resource preparation deferred: {blocked}");
                }
                self.gpu_prepare_warning = report.blocked;
            }
            match gpu
                .renderer
                .finish_streamed_uploads_with_budget(frame.resources)
            {
                Ok(true) => {
                    let Some(mut accepted) = gpu.pending_scene.take() else {
                        return Err("待提交场景状态丢失".into());
                    };
                    // renderer 也会省略隐藏绘制，例如动画零缩放对象；
                    // 保留其精确接受身份，不复制可见性判定规则。
                    let identities: BTreeSet<_> =
                        gpu.renderer.scene_draw_identities().cloned().collect();
                    accepted
                        .projection
                        .draws
                        .retain(|draw| identities.contains(&draw.id));
                    accepted.projection.unique_primitives = accepted
                        .projection
                        .draws
                        .iter()
                        .map(|draw| &draw.geometry)
                        .collect::<BTreeSet<_>>()
                        .len();
                    gpu.ready_projection = Arc::new(accepted.projection);
                    gpu.prepared_demand = accepted.key.demand;
                    gpu.prepared_residency = accepted.key.residency;
                    gpu.prepared_evaluation_revision = accepted.key.evaluation_revision;
                    gpu.accepted_source = accepted.source;
                    gpu.accepted_effects = accepted.effects;
                    gpu.stage_fire_colliders();
                    self.hover_key = None;
                }
                Ok(false) => {}
                Err(render::three_d::StreamedResourceError::Frame(
                    render::core::frame_resources::FrameResourceError::UploadBudgetExceeded,
                )) => {
                    self.gpu_budget_deferred = true;
                }
                Err(
                    error @ render::three_d::StreamedResourceError::CommitBudgetExceeded { .. },
                ) => {
                    let message = error.to_string();
                    gpu.pending_scene = None;
                    gpu.commit_rejection = Some((failure_key, message.clone()));
                    return Err(message);
                }
                Err(error) => {
                    if !gpu.renderer.streamed_status().pending {
                        gpu.pending_scene = None;
                    }
                    return Err(error.to_string());
                }
            }
        }
        // 更丰富的模式不能采样仅 CPU 就绪或仍在上传的贴图；
        // GPU 接受前保留上次视图的着色设置。
        if (gpu.prepared_demand.is_some_and(|d| d.covers(plan.demand)) || snapshot.is_none())
            && !plan
                .apply_to_view_with_budget(&gpu.renderer, &mut gpu.view, frame.resources)
                .map_err(|e| e.to_string())?
        {
            self.gpu_budget_deferred = true;
            return Ok(false);
        }
        let inputs = gpu.accepted_effects.inputs();
        let particles = gpu
            .fire
            .particle_projection(&inputs, self.particle_flow_weight.unwrap_or(1.));
        if self.fit_requested {
            let bounds = self
                .effects
                .bounds
                .or_else(|| snapshot.and_then(|s| s.projection.bounds));
            self.orbit
                .fit(particles.extend_bounds(bounds), size)
                .map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        let mut environment = StaticEnvironment::editor(size, self.orbit.distance());
        gpu.view.set_viewport_palette(Some(self.palette));
        use render::three_d::{GridPlane, StandardView};
        environment.plane = match self.orbit.standard_view() {
            Some(StandardView::Front | StandardView::Back) => GridPlane::Xy,
            Some(StandardView::Left | StandardView::Right) => GridPlane::Yz,
            _ => GridPlane::Xz,
        };
        let parameter_preview = self.parameter_preview.as_ref().filter(|candidate| {
            gpu.accepted_source.as_ref().is_some_and(|source| {
                (
                    candidate.project,
                    candidate.asset,
                    candidate.project_revision,
                    candidate.author_revision,
                ) == (
                    source.project,
                    source.scene_asset,
                    source.project_revision,
                    source.author_revision,
                )
            })
        });
        let display_projection = match parameter_preview {
            Some(preview) => Arc::new(projected_parameter_candidate(
                &gpu.ready_projection,
                Some(preview),
            )),
            None => Arc::clone(&gpu.ready_projection),
        };
        let light_preview = parameter_preview.is_some_and(|candidate| {
            matches!(
                candidate.kind,
                SceneComponentKind::PointLight(_)
                    | SceneComponentKind::DirectionalLight(_)
                    | SceneComponentKind::SpotLight(_)
                    | SceneComponentKind::AreaLight(_)
            )
        });
        gpu.view
            .set_transient_lights(if light_preview {
                Some(
                    render::three_d::editor_projected_lights(&display_projection)
                        .map_err(|error| error.to_string())?,
                )
            } else {
                None
            })
            .map_err(|error| error.to_string())?;
        let camera_pose = preview_pose(
            self.observing_camera,
            self.orbit,
            &display_projection,
            size,
            (environment.fade_distance * 1.2).min(1e12),
        )?;
        let editor_view = cell_player::scene::camera::EditorViewSnapshot::from_presented(
            self.orbit,
            self.observing_camera,
            &display_projection,
            size,
            (environment.fade_distance * 1.2).min(1e12),
        )?;
        let camera = camera_pose.scene;
        let (width, height) = scene_target_size(size, frame.scale_factor, plan.max_dimension)?;
        let target = match frame.images.get(image) {
            Some(target) if target.size() == (width, height) => target.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };
        let colors = crate::scene_helpers::GuideColors::from(self.palette);
        self.interaction.prepare_with_colors(
            snapshot,
            camera,
            bounds,
            frame.scale_factor,
            &colors,
        )?;
        let probe = self
            .hover_probe
            .filter(|(_, b)| *b == bounds)
            .filter(|_| self.interaction.visual_transform().is_none())
            .filter(|(p, _)| !self.interaction.hovers_gizmo(*p));
        if let Some((point, bounds)) = probe {
            let key = (point, bounds, camera);
            if self.hover_key != Some(key) {
                self.hover_key = Some(key);
                self.hovered = gpu.accepted_source.as_ref().and_then(|snapshot| {
                    if let Some(helper) = crate::scene_helpers::ProjectedHelpers::new(
                        &snapshot.scene,
                        &display_projection,
                        camera,
                        size,
                    )
                    .hit(point)
                    {
                        return Some(helper);
                    }
                    let request = cell_3d::picking::PickRequest {
                        viewport: [size.x, size.y],
                        screen_point: [point.x, point.y],
                        camera: cell_3d::picking::PickCamera {
                            view_projection: camera.view_projection,
                            origin: camera.origin,
                        },
                        backface: cell_3d::picking::PickBackfaceMode::IncludeBackFaces,
                        max_hits: 1,
                    };
                    self.picker
                        .pick(
                            &gpu.ready_projection,
                            &request,
                            &SnapshotPickGeometry::new(snapshot),
                        )
                        .ok()
                        .and_then(|r| {
                            r.nearest()
                                .and_then(|hit| author_owner(&gpu.projection, hit.entity))
                        })
                });
            }
        } else {
            self.hovered = None;
            self.hover_key = None;
        }
        let highlights = highlight_draws(&gpu.ready_projection, self.selected, self.hovered);
        let no_overrides = Default::default();
        let mut helper_mesh = gpu.accepted_source.as_ref().map_or_else(
            render::three_d::GizmoMesh::default,
            |source| {
                let mut helpers = crate::scene_helpers::ProjectedHelpers::with_colors(
                    &source.scene,
                    &display_projection,
                    camera,
                    size,
                    colors,
                );
                helpers.add_selected_orbit_pivot(
                    &source.scene,
                    &display_projection,
                    camera,
                    size,
                    self.selected,
                );
                helpers.add_selected_audio_ranges(
                    &source.scene,
                    &display_projection,
                    camera,
                    size,
                    self.selected,
                );
                helpers.mesh
            },
        );
        helper_mesh
            .vertices
            .extend_from_slice(&self.interaction.mesh.vertices);
        // Hover picking and tool geometry must run even on an unchanged image.
        // Never skip simulation progression, a pending resource handoff or a draft.
        let picture = (inputs.is_empty()
            && display_projection.gaussians.is_empty()
            && parameter_preview.is_none()
            && gpu.pending_scene.is_none()
            && !waiting_for_maps
            && gpu.requested_gpu_key == Some(key)
            && gpu.prepared_evaluation_revision == key.evaluation_revision
            && gpu.prepared_demand.is_some_and(|d| d.covers(plan.demand)))
        .then(|| ScenePicture {
            source: key,
            camera,
            orbit: self.orbit,
            environment,
            plan: plan.clone(),
            palette: self.palette,
            selected: self.selected,
            hovered: self.hovered,
            helpers: helper_mesh.clone(),
        });
        if let (Some(current), Some((prior, queued))) = (&picture, &gpu.picture)
            && current == prior
            && queued.matches(&target)
            && Arc::ptr_eq(&gpu.presented_projection, &display_projection)
        {
            gpu.presented_frame = Some(PresentedFrame {
                camera,
                logical_size: size,
                focus: self.orbit.focus(),
                editor_view,
            });
            return Ok(true);
        }
        gpu.picture = None;
        let overlay = render::three_d::StaticEditorOverlay {
            highlights: Some(&highlights),
            transforms: &no_overrides,
            gizmo: Some(&helper_mesh),
        };
        let dynamic_bytes = gpu
            .renderer
            .estimated_dynamic_upload_bytes(&gpu.view, Some(&environment), Some(&overlay))
            .map_err(|e| e.to_string())?;
        if dynamic_bytes > frame.resources.limits().upload_bytes {
            return Err(format!(
                "scene view upload {dynamic_bytes} exceeds frame allowance {}",
                frame.resources.limits().upload_bytes
            ));
        }
        match frame.resources.reserve_dynamic_upload(dynamic_bytes) {
            Ok(()) => {}
            Err(render::core::frame_resources::FrameResourceError::UploadBudgetExceeded) => {
                self.gpu_budget_deferred = true;
                return Ok(false);
            }
            Err(error) => return Err(error.to_string()),
        }
        let gaussian_key = gpu.accepted_source.as_ref().map(|source| {
            (
                source.project_revision,
                source.author_revision,
                gpu.prepared_evaluation_revision,
            )
        });
        if gpu
            .gaussian_source
            .as_ref()
            .map(|value| (value.0, value.1, value.2))
            != gaussian_key
        {
            gpu.gaussian_source = match gpu.accepted_source.as_ref() {
                Some(source) => {
                    merged_gaussian_cloud(source, &gpu.ready_projection)?.map(|cloud| {
                        (
                            source.project_revision,
                            source.author_revision,
                            gpu.prepared_evaluation_revision,
                            cloud,
                        )
                    })
                }
                None => None,
            };
            gpu.gaussian_renderer.cancel_streamed();
        }
        let gaussian_prepared = if let Some((_, _, _, cloud)) = &gpu.gaussian_source {
            let eye =
                std::array::from_fn(|axis| (camera_pose.eye[axis] - camera.origin[axis]) as f32);
            gpu.gaussian_renderer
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
        let prepared = gpu
            .effects_renderer
            .prepare_managed_with_budget(
                &particles.inputs(),
                render::effects::EffectCamera {
                    scene: camera,
                    right: camera_pose.right,
                    up: camera_pose.up,
                },
                frame.resources,
            )
            .map_err(|e| e.to_string())?;
        let Some(prepared) = prepared else {
            return Ok(false);
        };
        prepared.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        if let Some(gaussian) = &gaussian_prepared {
            gaussian.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        }
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        let scene_frame = render::three_d::StaticSceneFrame {
            target: &target,
            camera,
            clear: ViewportPalette::linear(self.palette.background).map(f64::from),
        };
        gpu.fire.configure_history(
            frame.context,
            gpu.renderer.consumer(),
            self.fire_view,
            self.observing_camera,
            sample.request_generation,
        );
        let mut overlay_error = None;
        if gpu
            .fluid
            .prepare(
                frame.context,
                &inputs,
                camera,
                &mut gpu.view,
                frame.resources,
                frame.pins,
                gpu.renderer.consumer(),
            )?
            .is_none()
        {
            self.gpu_budget_deferred = true;
            return Ok(false);
        }
        gpu.view.set_fire_optics(self.fire_optics);
        let fire = gpu.fire.prepare(
            frame.context,
            &inputs,
            frame.encoder,
            camera,
            &mut gpu.view,
            plan.requested.quality,
        )?;
        let result = if prepared.has_volumes() || fire {
            gpu.renderer.encode_with_editor_and_linear_depth_overlay(
                &mut gpu.view,
                frame.encoder,
                scene_frame,
                &environment,
                &overlay,
                |encoder, hdr, depth| {
                    if gaussian_prepared.is_some() {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("scene.gaussian.volume-overlay"),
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
                        gpu.gaussian_renderer.encode_in_linear_pass(&mut pass);
                    }
                    if let Err(error) = gpu.fire.encode(encoder, camera, hdr, depth) {
                        overlay_error = Some(error);
                        return;
                    }
                    if let Err(error) = gpu
                        .effects_renderer
                        .encode_with_depth(&prepared, encoder, hdr, depth)
                    {
                        overlay_error = Some(error.to_string());
                    }
                },
            )
        } else {
            gpu.renderer.encode_with_editor_and_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                scene_frame,
                &environment,
                &overlay,
                |pass| {
                    if gaussian_prepared.is_some() {
                        gpu.gaussian_renderer.encode_in_linear_pass(pass);
                    }
                    gpu.effects_renderer.encode(&prepared, pass);
                },
            )
        }
        .map_err(|error| error.to_string())
        .and(match overlay_error {
            Some(error) => Err(error),
            None => Ok(()),
        });
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.fire.pin_history(frame.pins)?;
        gpu.fire.mark_encoded(result.is_ok());
        gpu.fluid.mark_encoded(result.is_ok());
        if result.is_ok() {
            gpu.picture = picture.map(|key| {
                (
                    key,
                    render::ui::external_image::QueuedImage::record(&target, frame.pins),
                )
            });
            gpu.presented_projection = display_projection;
            gpu.presented_source = gpu.accepted_source.clone();
            gpu.presented_frame = Some(PresentedFrame {
                camera,
                logical_size: size,
                focus: self.orbit.focus(),
                editor_view,
            });
            self.picker.retain_for_projection(&gpu.presented_projection);
        }
        result.map(|()| true)
    }
}

pub fn merged_gaussian_cloud(
    snapshot: &SceneResourceSnapshot,
    projection: &SceneProjection,
) -> Result<Option<Arc<GaussianCloud>>, String> {
    if projection.gaussians.is_empty() {
        return Ok(None);
    }
    let total = projection
        .gaussians
        .iter()
        .try_fold(0usize, |total, instance| {
            snapshot
                .gaussians
                .get(&instance.source)
                .and_then(|cloud| total.checked_add(cloud.len()))
        })
        .ok_or("场景高斯资源缺失或数量溢出")?;
    if total > cell_3d::gaussian::MAX_GAUSSIANS {
        return Err("场景高斯总数超过 500000 点预算".into());
    }
    let mut degree = 0;
    let mut splats = Vec::with_capacity(total);
    for instance in &projection.gaussians {
        let source = snapshot
            .gaussians
            .get(&instance.source)
            .ok_or("场景高斯资源未加载")?;
        degree = degree.max(source.sh_degree());
        let transformed = source
            .transformed(instance.world)
            .map_err(|error| error.to_string())?;
        splats.extend_from_slice(transformed.splats());
    }
    GaussianCloud::new(splats, degree)
        .map(Arc::new)
        .map(Some)
        .map_err(|error| error.to_string())
}

fn available_animation_clips(snapshot: &SceneResourceSnapshot) -> Vec<(ResourceVersion, String)> {
    let mut clips: Vec<_> = snapshot
        .animations
        .iter()
        .map(|(id, animation)| (*id, animation.clip.name.clone()))
        .collect();
    // 与资源选择器一致：先按作者可见名称，再按完整稳定版本身份排序；
    // 教学阶段顺序属于项目 Blueprint，不按 Clip 名约定。
    clips.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    clips
}

pub use cell_player::scene::render_source::SnapshotSource;
/// 无资源来源的 SceneRenderSource 实现，用于空预览而不触发项目读取。
struct EmptySource;
impl SceneRenderSource for EmptySource {
    fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
        None
    }
    fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
        None
    }
    fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
        None
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
}

fn projected_parameter_candidate(
    projection: &SceneProjection,
    preview: Option<&ParameterPreview>,
) -> SceneProjection {
    let mut candidate = projection.clone();
    let Some(preview) = preview else {
        return candidate;
    };
    let component = ProjectedComponentId::Author(preview.component);
    match &preview.kind {
        SceneComponentKind::PointLight(light) => {
            if let Some(target) = candidate
                .lights
                .iter_mut()
                .find(|light| light.id == ProjectedLightId::Author(component))
            {
                target.light = cell_3d::light::PunctualLight::from(light);
            }
        }
        SceneComponentKind::DirectionalLight(light) => {
            if let Some(target) = candidate
                .lights
                .iter_mut()
                .find(|light| light.id == ProjectedLightId::Author(component))
            {
                target.light = cell_3d::light::PunctualLight::from(light);
            }
        }
        SceneComponentKind::SpotLight(light) => {
            if let Some(target) = candidate
                .lights
                .iter_mut()
                .find(|light| light.id == ProjectedLightId::Author(component))
            {
                target.light = cell_3d::light::PunctualLight::from(light);
            }
        }
        SceneComponentKind::AreaLight(light) => {
            if let Some(target) = candidate
                .area_lights
                .iter_mut()
                .find(|area| area.component == component)
            {
                target.light = light.clone();
            }
        }
        SceneComponentKind::Camera {
            projection,
            field_of_view,
            orthographic_height,
            near,
            far,
        } => {
            if let Some(target) = candidate
                .cameras
                .iter_mut()
                .find(|camera| camera.component == component)
            {
                target.projection = *projection;
                target.field_of_view = *field_of_view;
                target.orthographic_height = *orthographic_height;
                target.near = *near;
                target.far = *far;
            }
        }
        _ => {}
    }
    candidate
}

fn preview_camera(
    observing: Option<cell_3d::document::SceneComponentId>,
    orbit: OrbitCamera,
    projection: &SceneProjection,
    viewport: Vec2,
    minimum_far: f64,
) -> Result<StaticCamera, String> {
    preview_pose(observing, orbit, projection, viewport, minimum_far).map(|pose| pose.scene)
}

fn preview_pose(
    observing: Option<cell_3d::document::SceneComponentId>,
    orbit: OrbitCamera,
    projection: &SceneProjection,
    viewport: Vec2,
    minimum_far: f64,
) -> Result<cell_player::scene::camera::ViewCameraPose, String> {
    if let Some(component) = observing
        && let Some(camera) = projection.cameras.iter().find(|camera| {
            camera.component == cell_3d::projection::ProjectedComponentId::Author(component)
        })
    {
        return cell_player::scene::camera::authored_pose(camera, viewport);
    }
    cell_player::scene::camera::orbit_pose(orbit, viewport, minimum_far)
}

// Reduce both dimensions together. The logical camera, hit regions and EUI
// scale stay independent of raster resolution, especially on Retina windows.
fn scene_target_size(size: Vec2, scale: f32, limit: u32) -> Result<(u32, u32), String> {
    let w = f64::from(size.x) * f64::from(scale);
    let h = f64::from(size.y) * f64::from(scale);
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. || scale <= 0. || limit == 0 {
        return Err("场景视口尺寸或缩放无效".into());
    }
    let cap = f64::from(limit);
    let reduction = (cap / w.max(h)).min(1.);
    Ok((
        (w * reduction).ceil().clamp(1., cap) as u32,
        (h * reduction).ceil().clamp(1., cap) as u32,
    ))
}

// 投影父链保留 Prefab 实例身份；几何共享不代表选择相同。
fn author_owner(
    projection: &SceneProjection,
    mut entity: ProjectedEntityId,
) -> Option<SceneEntityId> {
    for _ in 0..=projection.entities.len() {
        if let ProjectedEntityId::Author(id) = entity {
            return Some(id);
        }
        entity = projection
            .entities
            .iter()
            .find(|e| e.id == entity)?
            .parent?;
    }
    None
}
fn highlight_draws(
    projection: &SceneProjection,
    selected: Option<SceneEntityId>,
    hovered: Option<SceneEntityId>,
) -> BTreeMap<DrawIdentity, SceneHighlight> {
    if selected.is_none() && hovered.is_none() {
        return BTreeMap::new();
    }
    let mut children: BTreeMap<ProjectedEntityId, Vec<ProjectedEntityId>> = BTreeMap::new();
    for e in &projection.entities {
        if let Some(p) = e.parent {
            children.entry(p).or_default().push(e.id);
        }
    }
    let descendants = |root: Option<SceneEntityId>| {
        let mut found = BTreeSet::new();
        let mut pending: Vec<_> = root.map(ProjectedEntityId::Author).into_iter().collect();
        while let Some(e) = pending.pop() {
            if found.insert(e)
                && let Some(c) = children.get(&e)
            {
                pending.extend(c.iter().copied());
            }
        }
        found
    };
    let selected = descendants(selected);
    let hovered = descendants(hovered);
    projection
        .draws
        .iter()
        .map(|draw| (&draw.id, draw.entity))
        .chain(projection.lines.iter().map(|line| (&line.id, line.entity)))
        .filter_map(|(id, entity)| {
            if selected.contains(&entity) {
                Some((id.clone(), SceneHighlight::Selected))
            } else if hovered.contains(&entity) {
                Some((id.clone(), SceneHighlight::Hovered))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "scene_parameter_preview_tests.rs"]
mod parameter_tests;
#[cfg(test)]
#[path = "scene_highlight_tests.rs"]
mod tests;

#[cfg(test)]
mod display_preference_tests {
    use super::*;
    use cell_3d::display::*;

    #[test]
    fn resolved_tiers_fit_wide_retina_views_without_distorting_the_camera() {
        let mut preview = ScenePreview::default();
        for (quality, device_limit, expected) in [
            (QualityProfile::Low, 8192, (2048, 1024)),
            (QualityProfile::Balanced, 8192, (4096, 2048)),
            (QualityProfile::High, 8192, (4096, 2048)),
            (QualityProfile::High, 1536, (1536, 768)),
        ] {
            let request = DisplayRequest {
                quality,
                ..preview.display_request()
            };
            preview.set_display_request(request).unwrap();
            let plan = preview.display_plan_for_device(device_limit).unwrap();
            assert_eq!(plan.actual.quality, quality);
            assert_eq!(
                scene_target_size(Vec2::new(3000., 1500.), 2., plan.max_dimension).unwrap(),
                expected
            );
            assert_eq!(preview.display_request(), request);
            assert!(preview.last_encoded_stats().is_none());
        }
        assert!(scene_target_size(Vec2::splat(10.), f32::NAN, 1024).is_err());
    }

    #[test]
    fn theme_switch_keeps_studio_background_clock_and_other_view_independent() {
        let mut first = ScenePreview::default();
        let mut second = ScenePreview::default();
        let mut request =
            DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::SceneEdit);
        request.environment_background = true;
        first.set_display_request(request).unwrap();
        let mut clock = cell_3d::runtime::PlaybackGroup::new(2.).unwrap();
        clock.seek(0.75).unwrap();
        clock.playing = true;
        first.playback = Some(clock);
        let sample = first.playback.as_ref().unwrap().sample();
        let dark = eui::Theme::dark();
        let light = eui::Theme::light();
        first.set_theme(&dark);
        second.set_theme(&dark);
        assert!(first.set_theme(&light));
        assert!(!first.set_theme(&light));
        assert_eq!(first.palette, crate::viewport_palette(&light));
        assert_ne!(first.palette.background, second.palette.background);
        assert!(
            first
                .resolved_display_plan()
                .unwrap()
                .actual
                .environment_background
        );
        assert!(first.set_theme(&dark));
        assert_eq!(first.palette, second.palette);
        assert_eq!(first.display_request(), request);
        assert_eq!(first.playback.as_ref().unwrap().sample(), sample);
        assert!(first.playback.as_ref().unwrap().playing);
        assert_eq!(first.scene_evaluations, 0);
    }

    #[test]
    fn display_changes_preserve_clock_and_other_scene_view_preferences() {
        let mut first = ScenePreview::default();
        let second = ScenePreview::default();
        let mut clock = cell_3d::runtime::PlaybackGroup::new(2.).unwrap();
        clock.seek(0.75).unwrap();
        clock.playing = true;
        first.playback = Some(clock);
        let sample = first.playback.as_ref().unwrap().sample();
        let other = second.display_request();
        let mut request =
            DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::SceneEdit);
        request.exposure = 4.;
        request.environment_intensity = 0.5;
        request.environment_rotation_radians = 1.;
        first.set_display_request(request).unwrap();
        assert_eq!(first.playback.as_ref().unwrap().sample(), sample);
        assert!(first.playback.as_ref().unwrap().playing);
        assert_eq!(first.scene_evaluations, 0);
        assert_eq!(second.display_request(), other);
        first.playback.as_mut().unwrap().playing = false;
        first
            .set_display_request(DisplayRequest::preset(
                DisplayPreset::EditFast,
                ViewPurpose::SceneEdit,
            ))
            .unwrap();
        assert_eq!(first.playback.as_ref().unwrap().sample(), sample);
        assert!(!first.playback.as_ref().unwrap().playing);
        let accepted = first.display_request();
        let mut invalid = accepted;
        invalid.environment_intensity = f32::NAN;
        assert!(first.set_display_request(invalid).is_err());
        assert_eq!(first.display_request(), accepted);
    }
}

#[cfg(test)]
mod animation_clip_order_tests {
    use super::*;
    use cell_3d::animation::{AnimationAsset, AnimationClip};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn preview_clips_use_name_then_stable_identity_without_lesson_name_priority() {
        let mut snapshot = crate::scene_effects_tests::fixture(false, false).snapshot;
        snapshot.scene = cell_3d::document::SceneDocument::new("Clip ordering");
        snapshot.projection = Default::default();
        snapshot.effects.clear();
        snapshot.animations.clear();
        let mut ids = SequenceIdGenerator::new(841_271);
        let mut insert = |name: &str| {
            let version = ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            };
            snapshot.animations.insert(
                version,
                Arc::new(AnimationAsset {
                    clip: AnimationClip {
                        name: name.into(),
                        duration: 1.,
                        tracks: vec![],
                    },
                }),
            );
            version
        };
        let close = insert("Z_Close");
        let first_idle = insert("Idle");
        let legacy_label = insert("Cycle_720");
        let open = insert("A_Open");
        let second_idle = insert("Idle");
        let [low_idle, high_idle] = if first_idle < second_idle {
            [first_idle, second_idle]
        } else {
            [second_idle, first_idle]
        };
        let expected = vec![
            (open, "A_Open".into()),
            (legacy_label, "Cycle_720".into()),
            (low_idle, "Idle".into()),
            (high_idle, "Idle".into()),
            (close, "Z_Close".into()),
        ];
        assert_eq!(available_animation_clips(&snapshot), expected);
        let author = snapshot.scene.clone();
        let mut preview = ScenePreview::default();
        preview.ensure_first_animation(&snapshot).unwrap();
        assert_eq!(preview.playback_clip, Some(open));
        for (version, name) in expected.iter().skip(1).chain(expected.iter().take(1)) {
            assert_eq!(preview.next_animation_clip(&snapshot).unwrap(), *name);
            assert_eq!(preview.playback_clip, Some(*version));
        }
        assert_eq!(snapshot.scene, author);
    }
}
