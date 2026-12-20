//! 窗口内的 Model/Gaussian 预览器，消费已授权的不可变数据，仅写入 GPU 显示目标。
//! 相机、灯光和动画采样均为可丢弃视图状态，不是作者状态。
use crate::material_preview::geometry;
mod lighting;
pub(crate) mod pose;
use crate::model_backdrop::{BackdropAnchor, BackdropMode, BackdropSettings};
use crate::model_lighting::ModelEnvironment;
use crate::model_stage::{SURFACE_ROUGHNESS, StageSurface, linear_surface_color};
#[cfg(any(test, feature = "gpu-acceptance"))]
#[allow(dead_code, unused_imports)]
mod tests;

use crate::model_data::GaussianPreviewResource;
use cell_3d::display::QualityProfile;
use cell_3d::{animation::AnimationClip, asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2};
use render::{
    gaussian::{GaussianCamera, GaussianRenderer},
    three_d::*,
};
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;

const MAX_EDGE: u32 = 2048;
const MAX_DRAWS: usize = 4096;
// The largest built-in stage has three parts, each with one primitive.
const MAX_STAGE_DRAWS: usize = 3;

#[derive(Clone, Copy)]
pub enum ModelPreviewSource<'a> {
    Mesh(&'a Arc<AssetResourceSnapshot>),
    Gaussian(&'a Arc<GaussianPreviewResource>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ModelPreviewShading {
    Wireframe,
    Clay,
    #[default]
    Material,
}

/// 显式启用的作者固定光栅设置；普通模型视图保留既有显示配置。
#[derive(Clone, Debug)]
pub struct ModelRecipeRaster {
    pub camera: cell_3d::render_recipe::RecipeCamera,
    pub environment: Arc<PreparedEnvironment>,
    pub environment_settings: StudioEnvironment,
    pub display: PreviewDisplay,
    pub exposure: f32,
    pub source_lights: bool,
}
/// 消费授权不可变模型/Gaussian 的共享 GPU 预览器，相机和灯光仅属于视图。
pub struct ModelPreview {
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    fit_selection: Option<LocalId>,
    pub(super) hidden_nodes: Arc<std::collections::BTreeSet<LocalId>>,
    ground: bool,
    stage: Option<StageSurface>,
    shading: ModelPreviewShading,
    raster_quality: QualityProfile,
    pub(super) viewport_palette: Option<ViewportPalette>,
    exposure: f32,
    light_intensity: f32,
    environment: Option<StudioEnvironment>,
    lighting_index: Option<usize>,
    studio_fill: f32,
    lighting_image: Option<Arc<ModelEnvironment>>,
    backdrop: BackdropSettings,
    gpu: Option<PreviewGpu>,
    deferred: bool,
    recipe: Option<ModelRecipeRaster>,
}
impl Default for ModelPreview {
    fn default() -> Self {
        Self {
            orbit: OrbitCamera::default(),
            fit_requested: true,
            fit_selection: None,
            hidden_nodes: Default::default(),
            ground: true,
            stage: None,
            shading: ModelPreviewShading::Material,
            raster_quality: QualityProfile::High,
            viewport_palette: None,
            exposure: 1.,
            light_intensity: 1.,
            environment: Some(StudioEnvironment {
                intensity: 1.,
                rotation_radians: 0.,
                background: true,
            }),
            lighting_index: None,
            studio_fill: 1.,
            lighting_image: None,
            backdrop: BackdropSettings::default(),
            gpu: None,
            deferred: false,
            recipe: None,
        }
    }
}
/// 模型/Gaussian 预览的设备域、渲染器、视图及已准备来源状态。
#[derive(PartialEq)]
struct MeshPicture {
    orbit: OrbitCamera,
    size: Vec2,
    quality: QualityProfile,
    palette: Option<ViewportPalette>,
    exposure: f32,
    intensity: f32,
    environment: Option<StudioEnvironment>,
    lighting: Option<usize>,
    panorama: Option<[u8; 32]>,
    backdrop: BackdropSettings,
    fill: f32,
}

struct PreviewGpu {
    picture: Option<(MeshPicture, render::ui::external_image::QueuedImage)>,
    device: Arc<wgpu::Device>,
    scope: (db::ProjectId, db::AssetId),
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    rig: Option<(lighting::RigKey, PreparedPreviewLights)>,
    prepared: Option<PreparedSource>,
    gaussian: Option<GaussianRenderer>,
    gaussian_camera: Option<(StaticCamera, (u32, u32))>,
    pose_key: Option<(usize, u64)>,
    wireframe_model: Option<ResourceVersion>,
    visibility_changed: bool,
    needs_resource_update: bool,
}
enum Subject {
    Mesh {
        snapshot: Arc<AssetResourceSnapshot>,
        model: Box<Versioned<ModelAsset>>,
        rest: ModelProjection,
    },
    Gaussian(Arc<GaussianPreviewResource>),
}
struct ProjectedStagePart {
    geometry: geometry::PreviewGeometry,
    projection: ModelProjection,
}
/// 模型展示台准备结果，组合主体、地面、当前姿态包围盒和资源投影。
struct PreparedSource {
    subject: Subject,
    stage_parts: Vec<ProjectedStagePart>,
    neutral: Versioned<MaterialAsset>,
    subject_bounds: Option<WorldBounds>,
    // 当前已接受姿态的包围盒，不含展示台地面。规范模型投影处理节点变换，
    // 不计算逐顶点蒙皮变形后的包围盒。
    current_subject_bounds: Option<WorldBounds>,
    ground: bool,
    stage: Option<StageSurface>,
}
impl PreparedSource {
    fn backdrop_anchor(&self) -> BackdropAnchor {
        let floor = self
            .stage_parts
            .iter()
            .filter_map(|part| part.projection.bounds.map(|b| b.min[1]))
            .min_by(f64::total_cmp);
        BackdropAnchor::from_bounds(self.subject_bounds, floor)
    }
}

impl ModelPreview {
    pub(super) fn request_fit(&mut self, selected: Option<LocalId>) {
        self.fit_requested = true;
        self.fit_selection = selected;
    }

    pub(crate) fn set_stage(&mut self, surface: StageSurface) {
        self.stage = Some(surface);
    }

    pub(crate) fn rest_bounds(&self) -> Option<WorldBounds> {
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.prepared.as_ref())
            .and_then(|p| p.subject_bounds)
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn minimum_far(&self) -> f64 {
        model_minimum_far(&self.orbit, self.rest_bounds())
    }
    #[cfg(all(any(test, feature = "gpu-acceptance"), not(target_arch = "wasm32")))]
    pub fn verify_loaded_on_gpu(data: &crate::model_data::ModelPreviewData) {
        tests::verify_loaded_on_gpu(data);
    }
    #[cfg(all(any(test, feature = "gpu-acceptance"), not(target_arch = "wasm32")))]
    pub fn benchmark_loaded_on_gpu(data: &crate::model_data::ModelPreviewData, round: usize) {
        tests::benchmark_loaded_on_gpu(data, round);
    }
    pub fn clear_resources(&mut self) {
        self.gpu = None;
    }
    pub(super) fn set_hidden_nodes(&mut self, hidden: std::collections::BTreeSet<LocalId>) {
        if *self.hidden_nodes != hidden {
            self.hidden_nodes = Arc::new(hidden);
            if let Some(gpu) = &mut self.gpu {
                gpu.visibility_changed = true;
            }
        }
    }
    pub(super) fn set_shading(&mut self, shading: ModelPreviewShading) {
        self.shading = shading;
    }
    /// Raster only. Does not change the original model, fixed recipe or trace settings.
    pub fn set_raster_quality(&mut self, quality: QualityProfile) {
        self.raster_quality = quality;
    }
    pub fn last_encoded_stats(&self) -> Option<StaticViewStats> {
        self.gpu.as_ref()?.view.last_encoded_stats()
    }
    pub fn set_ground(&mut self, value: bool) {
        self.ground = value;
    }
    pub fn set_exposure(&mut self, value: f32) {
        if value.is_finite() {
            self.exposure = value.clamp(0.0625, 16.);
        }
    }
    pub fn set_light_intensity(&mut self, value: f32) {
        if value.is_finite() {
            self.light_intensity = value.clamp(0., 16.);
        }
    }
    pub fn set_environment(&mut self, value: Option<StudioEnvironment>) {
        self.environment = value;
    }
    pub(crate) fn set_studio_fill(&mut self, fill: f32) {
        self.studio_fill = fill;
    }
    pub fn set_view_lighting(&mut self, index: usize, image: Option<Arc<ModelEnvironment>>) {
        self.lighting_index = Some(index);
        self.lighting_image = image;
    }
    pub(crate) fn set_backdrop(&mut self, value: BackdropSettings) {
        self.backdrop = value;
    }
    pub(crate) fn backdrop_anchor(&self) -> BackdropAnchor {
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.prepared.as_ref())
            .map_or_else(
                || BackdropAnchor::from_bounds(None, None),
                PreparedSource::backdrop_anchor,
            )
    }
    fn is_studio_lighting(&self) -> bool {
        self.lighting_index
            .is_none_or(|i| crate::model_lighting::studio_profile(i).is_some())
            || self.lighting_image.is_none()
    }

    fn raster_display(&self) -> (Option<ViewportPalette>, PreviewDisplay) {
        if let Some(recipe) = &self.recipe {
            return (None, recipe.display);
        }
        let studio = self.is_studio_lighting();
        let mut display = PreviewDisplay::default();
        match self.backdrop.effective_mode(studio) {
            BackdropMode::Transparent => {
                display.background = Some(PreviewBackground::Transparent);
            }
            BackdropMode::Color => {
                display.background = Some(PreviewBackground::Opaque(
                    self.backdrop.solid_color_linear(),
                ));
            }
            BackdropMode::Studio => {
                if let Some(palette) = self.viewport_palette {
                    let [r, g, b, _] = ViewportPalette::linear(palette.studio);
                    display.background = Some(PreviewBackground::Opaque([r, g, b]));
                }
            }
            BackdropMode::Infinite | BackdropMode::Grounded => {
                if self.lighting_image.is_none()
                    && let Some(palette) = self.viewport_palette
                {
                    let [r, g, b, _] = ViewportPalette::linear(palette.studio);
                    display.background = Some(PreviewBackground::Opaque([r, g, b]));
                }
            }
        }
        (self.viewport_palette, display)
    }
    pub fn set_recipe_raster(&mut self, value: Option<ModelRecipeRaster>) -> Result<(), String> {
        if let Some(r) = &value {
            let size = r.display.content_size.ok_or("配方预览缺输出比例")?;
            fixed_camera_from_recipe(&r.camera, Vec2::new(size.0 as f32, size.1 as f32))
                .map_err(|e| e.to_string())?;
            if !r.exposure.is_finite()
                || r.exposure <= 0.
                || r.exposure > render::display::MAX_EXPOSURE_GAIN
                || !r.environment_settings.intensity.is_finite()
                || !(0. ..=16.).contains(&r.environment_settings.intensity)
                || !r.environment_settings.rotation_radians.is_finite()
            {
                return Err("光栅配方参数超出支持范围".into());
            }
            self.ground = false;
            self.fit_requested = false;
        }
        self.recipe = value;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn resource_update_generation(&self) -> Option<u64> {
        self.gpu
            .as_ref()
            .map(|g| g.renderer.stats().update_generation)
    }
    pub fn output_ready(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| !g.needs_resource_update && !g.renderer.streamed_status().pending)
            && !self.budget_deferred()
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        source: Option<ModelPreviewSource<'_>>,
        animation: Option<(&AnimationClip, f64)>,
    ) -> Result<(), String> {
        let result = self.encode_inner(frame, Some(image), bounds, source, animation);
        if result.is_err() {
            frame.images.unregister(image);
            self.clear_resources();
        }
        result
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn prepare_trace_fit(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        bounds: Rect,
        source: ModelPreviewSource<'_>,
        animation: Option<(&AnimationClip, f64)>,
    ) -> Result<(), String> {
        self.encode_inner(frame, None, bounds, Some(source), animation)
    }

    pub fn suspend_gpu_preparation(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.cancel_streamed_update();
            if let Some(gaussian) = gpu.gaussian.as_mut() {
                gaussian.cancel_streamed();
            }
            gpu.needs_resource_update = true;
        }
        self.deferred = false;
    }
    pub fn cpu_preparation_pending(&self) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| {
            gpu.renderer.streamed_cpu_preparation_pending()
                || gpu
                    .gaussian
                    .as_ref()
                    .is_some_and(|g| g.cpu_preparation_pending())
        })
    }
    pub fn budget_deferred(&self) -> bool {
        self.deferred
            || self
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.gaussian.as_ref().is_some_and(|g| g.budget_deferred()))
    }
    fn encode_inner(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: Option<ExternalImageId>,
        bounds: Rect,
        source: Option<ModelPreviewSource<'_>>,
        animation: Option<(&AnimationClip, f64)>,
    ) -> Result<(), String> {
        self.deferred = false;
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            if let Some(image) = image {
                frame.images.unregister(image);
            }
            return Ok(());
        }
        let mut dimensions = target_size(
            size,
            frame.scale_factor,
            frame.context.device().limits().max_texture_dimension_2d,
        )?;
        let source = source.ok_or("模型资源尚未就绪")?;
        if self.recipe.is_some()
            && (!matches!(source, ModelPreviewSource::Mesh(_)) || animation.is_some())
        {
            return Err("固定配方预览仅接受冻结静态模型".into());
        }
        let device = frame.context.shared_device();
        let scope = match source {
            ModelPreviewSource::Mesh(snapshot) => (snapshot.project, snapshot.root.asset),
            ModelPreviewSource::Gaussian(source) => (source.project, source.version.asset),
        };
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device) || gpu.scope != scope)
        {
            let consumer = frame
                .context
                .device_resources()
                .budget()
                .register_consumer(
                    render::core::resource_budget::ConsumerKind::Asset,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let Some(renderer) = StaticSceneRenderer::with_consumer_and_frame_budget(
                frame.context,
                StaticSceneLimits {
                    max_draws: MAX_DRAWS + MAX_STAGE_DRAWS,
                    max_geometries: MAX_DRAWS + MAX_STAGE_DRAWS,
                    max_materials: 1025,
                    max_textures: 1024,
                    max_geometry_bytes: 128 * 1024 * 1024,
                    // 受支持的导入模型可包含多张独立 PBR 贴图。
                    // 完整精度预览仍须有界，但不套用缩略图预算。
                    max_texture_bytes: 512 * 1024 * 1024,
                    max_decode_bytes: 768 * 1024 * 1024,
                    max_skin_palette_bytes: 16 * 1024 * 1024,
                },
                consumer,
                frame.resources,
            )
            .map_err(|e| e.to_string())?
            else {
                self.deferred = true;
                return Ok(());
            };
            let view = StaticSceneView::try_new(
                &renderer,
                StaticViewLimits::for_preview(MAX_EDGE, 4 * 1024 * 1024)
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                picture: None,
                device,
                scope,
                renderer,
                view,
                rig: None,
                prepared: None,
                gaussian: None,
                gaussian_camera: None,
                pose_key: None,
                wireframe_model: None,
                visibility_changed: false,
                needs_resource_update: true,
            });
        }
        let studio = self.is_studio_lighting();
        let (palette, display) = self.raster_display();
        let gpu = self.gpu.as_mut().unwrap();
        let source_changed = gpu.prepared.as_ref().is_none_or(|p| !p.matches(source));
        if source_changed {
            if let Some(gaussian) = gpu.gaussian.as_mut() {
                gaussian.cancel_streamed();
            }
            gpu.prepared = Some(PreparedSource::new(source, self.ground, self.stage)?);
            gpu.visibility_changed = !self.hidden_nodes.is_empty();
            gpu.gaussian_camera = None;
            gpu.pose_key = None;
        }
        let prepared = gpu.prepared.as_mut().unwrap();
        let shading = match (&prepared.subject, self.shading, self.recipe.is_some()) {
            (Subject::Mesh { snapshot, .. }, ModelPreviewShading::Wireframe, false) => {
                Some((snapshot.root, MeshPreviewShading::Wireframe))
            }
            (Subject::Mesh { snapshot, .. }, ModelPreviewShading::Clay, false) => {
                Some((snapshot.root, MeshPreviewShading::Clay))
            }
            _ => None,
        };
        // Keep the prepared edge indices for this model after its first wireframe use.
        let wireframe_model = shading
            .filter(|(_, mode)| *mode == MeshPreviewShading::Wireframe)
            .map(|(model, _)| model)
            .or_else(|| (!source_changed).then_some(gpu.wireframe_model).flatten());
        if gpu.visibility_changed {
            prepared.set_hidden_nodes(&self.hidden_nodes)?;
            gpu.needs_resource_update = true;
            gpu.visibility_changed = false;
        }
        let effective_ground = self.ground
            && !(self.backdrop.ground_shadow && !self.backdrop.uses_environment_backdrop(studio));
        let ground_changed = prepared.ground != effective_ground;
        prepared.ground = effective_ground;
        if let Some(stage) = self.stage
            && prepared.stage != Some(stage)
        {
            prepared.update_stage(stage)?;
            gpu.needs_resource_update = true;
        }
        let pose_key =
            animation.map(|(clip, time)| (std::ptr::from_ref(clip) as usize, time.to_bits()));
        let resources_changed = source_changed
            || ground_changed
            || gpu.wireframe_model != wireframe_model
            || gpu.needs_resource_update;
        if resources_changed {
            gpu.view.release_model_cache();
        }
        if resources_changed || gpu.pose_key != pose_key {
            gpu.picture = None;
            let mut projections = Vec::with_capacity(1 + prepared.stage_parts.len());
            match &prepared.subject {
                Subject::Mesh { model, rest, .. } => projections.push(match animation {
                    Some((clip, time)) => {
                        pose::project_pose(model, clip, time, projection_limits())?
                    }
                    None => rest.clone(),
                }),
                Subject::Gaussian(_) => {
                    if animation.is_some() {
                        return Err("静态高斯资源不包含可播放的模型动画".into());
                    }
                }
            }
            let current_subject_bounds = match &prepared.subject {
                Subject::Mesh { .. } => {
                    projections.first().and_then(|projection| projection.bounds)
                }
                Subject::Gaussian(_) => prepared.subject_bounds,
            };
            if prepared.ground {
                projections.extend(
                    prepared
                        .stage_parts
                        .iter()
                        .map(|part| part.projection.clone()),
                );
            }
            // PreparedSource::matches requires the exact immutable snapshot. A pose
            // change cannot alter its resolved materials or geometry. Skins, pending
            // uploads and changes in zero-scale visibility take the full path.
            if resources_changed
                || !gpu
                    .renderer
                    .try_update_rigid_model_transforms(&projections)
                    .map_err(|error| error.to_string())?
            {
                gpu.renderer
                    .begin_streamed_models_with_wireframe(&projections, prepared, wireframe_model)
                    .map_err(|error| error.to_string())?;
            }
            prepared.current_subject_bounds = current_subject_bounds;
            gpu.pose_key = pose_key;
            gpu.wireframe_model = wireframe_model;
            gpu.needs_resource_update = false;
        }
        let preparation = crate::preview_resource_frame::prepare(&mut gpu.renderer, frame)?;
        self.deferred = preparation.budget_deferred;
        if !preparation.ready {
            return Ok(());
        }
        if self.fit_requested && self.recipe.is_none() {
            if prepared.current_subject_bounds.is_some() || self.hidden_nodes.is_empty() {
                let selected_bounds = match self.fit_selection.take() {
                    Some(node) => prepared.bounds_for_selection(node, animation)?,
                    None => None,
                };
                self.orbit
                    .fit(selected_bounds.or(prepared.current_subject_bounds), size)
                    .map_err(|error| error.to_string())?;
            }
            self.fit_selection = None;
            self.fit_requested = false;
        }
        let Some(image) = image else {
            return Ok(());
        };
        // Leave diagnostic overrides and point clouds on their original resolve.
        // Reapply on every encode so switching tabs/modes cannot leak filter state.
        let quality = if shading.is_none() && matches!(source, ModelPreviewSource::Mesh(_)) {
            self.raster_quality
        } else {
            QualityProfile::Low
        };
        // Only the regular mesh view owns this output exclusively. Pose and
        // resource updates above invalidate it even if the camera did not move.
        let picture = (shading.is_none()
            && self.recipe.is_none()
            && matches!(source, ModelPreviewSource::Mesh(_)))
        .then_some(MeshPicture {
            orbit: self.orbit,
            size,
            quality,
            palette,
            exposure: self.exposure,
            intensity: self.light_intensity,
            environment: self.environment,
            lighting: self.lighting_index,
            panorama: self
                .lighting_image
                .as_ref()
                .map(|map| map.prepared().digest()),
            fill: self.studio_fill,
            backdrop: self.backdrop,
        });
        if let (Some(key), Some((old, queued)), Some(target)) =
            (&picture, &gpu.picture, frame.images.get(image))
            && key == old
            && target.size() == dimensions
            && queued.matches(target)
        {
            return Ok(());
        }
        gpu.picture = None;
        gpu.view.set_raster_quality(quality);
        gpu.view.set_mesh_preview_shading(shading);
        gpu.view.set_viewport_palette(palette);
        gpu.view
            .set_preview_display(display)
            .map_err(|e| e.to_string())?;
        let mut camera = if let Some(r) = &self.recipe {
            gpu.view.set_shading(ShadingSettings {
                mode: ShadingMode::Scene,
                exposure: r.exposure,
                tone_mapping: true,
            });
            gpu.view
                .set_transient_lights(if r.source_lights { None } else { Some(vec![]) })
                .map_err(|e| e.to_string())?;
            if !gpu
                .renderer
                .set_environment_image_with_budget(
                    &mut gpu.view,
                    Some((&r.environment, r.environment_settings)),
                    frame.resources,
                )
                .map_err(|e| e.to_string())?
            {
                self.deferred = true;
                return Ok(());
            }
            let size = r
                .display
                .content_size
                .expect("validated recipe output ratio");
            fixed_camera_from_recipe(&r.camera, Vec2::new(size.0 as f32, size.1 as f32))
                .map_err(|e| e.to_string())?
        } else {
            let mut environment = self.environment;
            if (display.background.is_some() || !self.backdrop.uses_environment_backdrop(studio))
                && let Some(settings) = &mut environment
            {
                settings.background = false;
            }
            let mode = if let Some(index) = self.lighting_index {
                let studio = crate::model_lighting::studio_profile(index);
                let rig = match (studio, prepared.subject_bounds, environment) {
                    (Some(_), Some(bounds), Some(settings)) => Some(lighting::RigKey::new(
                        index,
                        bounds,
                        settings,
                        self.studio_fill,
                    )),
                    _ => None,
                };
                lighting::update_lights(&mut gpu.rig, &mut gpu.view, rig)?;
                if let (Some(profile), Some(settings)) = (studio, &mut environment) {
                    settings.intensity *= profile.raster_gain;
                }
                ShadingMode::Scene
            } else {
                gpu.view
                    .set_transient_lights(None)
                    .map_err(|e| e.to_string())?;
                ShadingMode::MaterialPreview
            };
            gpu.view.set_shading(ShadingSettings {
                mode,
                exposure: self.exposure,
                tone_mapping: true,
            });
            gpu.view
                .set_preview_light_intensity(self.light_intensity)
                .map_err(|e| e.to_string())?;
            let ready = match (self.lighting_image.as_ref(), environment) {
                (Some(map), Some(settings)) => gpu.renderer.set_environment_image_with_budget(
                    &mut gpu.view,
                    Some((map.prepared(), settings)),
                    frame.resources,
                ),
                _ => gpu.renderer.set_studio_environment_with_budget(
                    &mut gpu.view,
                    environment,
                    frame.resources,
                ),
            }
            .map_err(|e| e.to_string())?;
            if !ready {
                self.deferred = true;
                return Ok(());
            }
            self.orbit
                .camera_with_minimum_far(
                    size,
                    model_minimum_far(&self.orbit, prepared.subject_bounds),
                )
                .map_err(|error| error.to_string())?
        };
        if self.recipe.is_none() {
            let has_panorama =
                self.lighting_image.is_some() && self.backdrop.uses_environment_backdrop(studio);
            let mut display = display;
            if has_panorama && self.backdrop.effective_mode(studio) == BackdropMode::Grounded {
                display.grounded_environment = self
                    .backdrop
                    .dome(prepared.backdrop_anchor(), camera.origin);
            }
            gpu.view
                .set_preview_display(display)
                .map_err(|e| e.to_string())?;
            gpu.view
                .set_studio_backdrop_intensity(
                    has_panorama.then(|| 2_f32.powf(self.backdrop.exposure)),
                )
                .map_err(|e| e.to_string())?;
        } else {
            gpu.view
                .set_studio_backdrop_intensity(None)
                .map_err(|e| e.to_string())?;
        }
        if let Subject::Gaussian(cloud) = &prepared.subject {
            if gpu.gaussian.is_none() {
                gpu.gaussian = Some(
                    GaussianRenderer::with_consumer(
                        frame.context.device_resources().clone(),
                        wgpu::TextureFormat::Rgba16Float,
                        Some(wgpu::TextureFormat::Depth32Float),
                        gpu.renderer.consumer().clone(),
                    )
                    .map_err(|error| error.to_string())?,
                );
            }
            let gaussian = gpu.gaussian.as_mut().unwrap();
            let focus = self.orbit.focus();
            let back = self.orbit.basis().back;
            let eye = std::array::from_fn(|i| {
                (focus[i] + back[i] * self.orbit.distance() - camera.origin[i]) as f32
            });
            let Some(frozen) = gaussian
                .prepare_managed_with_budget(
                    cloud.cloud.clone(),
                    GaussianCamera {
                        view_projection: camera.view_projection,
                        origin: camera.origin,
                        eye,
                        forward: camera.forward.map(|v| v as f32),
                        viewport: [dimensions.0, dimensions.1],
                    },
                    frame.resources,
                )
                .map_err(|e| e.to_string())?
            else {
                return Ok(());
            };
            let frozen_camera = frozen.camera();
            camera = StaticCamera {
                view_projection: frozen_camera.view_projection,
                origin: frozen_camera.origin,
                forward: frozen_camera.forward.map(f64::from),
            };
            dimensions = (frozen_camera.viewport[0], frozen_camera.viewport[1]);
            gpu.gaussian_camera = Some((camera, dimensions));
        } else {
            gpu.gaussian = None;
            gpu.gaussian_camera = None;
        }
        let dynamic = gpu
            .renderer
            .estimated_dynamic_upload_bytes(&gpu.view, None, None)
            .map_err(|e| e.to_string())?;
        if !crate::preview_resource_frame::reserve_draw(frame, dynamic)? {
            self.deferred = true;
            return Ok(());
        }
        let target = match frame.images.get(image) {
            Some(target) if target.size() == dimensions => target.clone(),
            _ => frame
                .images
                .create_target(
                    image,
                    dimensions.0,
                    dimensions.1,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
                .map_err(|error| error.to_string())?,
        };
        let batch_model = gpu.gaussian.is_none() && shading.is_none() && self.recipe.is_none();
        // The batched entry pins the complete working set before encoding its first copy.
        if !batch_model {
            gpu.renderer
                .pin_frame(frame.pins)
                .map_err(|e| e.to_string())?;
        }
        // Display backgrounds are composed after tone mapping, so their HDR
        // inputs need zero alpha even for an opaque output.
        let clear = if display.background.is_some() {
            [0.; 4]
        } else if self.recipe.is_some() {
            [0., 0., 0., 1.]
        } else {
            [0.028, 0.033, 0.043, 1.]
        };
        let result = if let Some(gaussian) = &gpu.gaussian {
            gaussian.pin_frame(frame.pins).map_err(|e| e.to_string())?;
            gpu.renderer
                .encode_with_linear_overlay(
                    &mut gpu.view,
                    frame.encoder,
                    render::three_d::StaticSceneFrame {
                        target: &target,
                        camera,
                        clear,
                    },
                    None,
                    |pass| gaussian.encode_in_linear_pass(pass),
                )
                .map_err(|error| error.to_string())
        } else if batch_model {
            gpu.renderer
                .encode_batched_model(
                    &mut gpu.view,
                    frame.encoder,
                    render::three_d::StaticSceneFrame {
                        target: &target,
                        camera,
                        clear,
                    },
                    prepared,
                    frame.resources,
                    frame.pins,
                )
                .map_err(|error| error.to_string())
        } else {
            gpu.renderer
                .encode(&mut gpu.view, frame.encoder, &target, camera, clear)
                .map_err(|error| error.to_string())
        };
        if !batch_model {
            gpu.renderer
                .pin_frame(frame.pins)
                .map_err(|e| e.to_string())?;
            gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        }
        if result.is_ok() {
            gpu.picture = picture.map(|key| {
                (
                    key,
                    render::ui::external_image::QueuedImage::record(&target, frame.pins),
                )
            });
        }
        result
    }
}
fn projection_limits() -> ProjectionLimits {
    ProjectionLimits {
        max_draws: MAX_DRAWS,
        max_model_nodes: 16384,
        max_depth: 256,
        max_name_bytes: 1024 * 1024,
        ..Default::default()
    }
}
fn target_size(size: Vec2, scale: f32, device_max: u32) -> Result<(u32, u32), String> {
    if !size.x.is_finite()
        || !size.y.is_finite()
        || !scale.is_finite()
        || scale <= 0.
        || size.x <= 0.
        || size.y <= 0.
    {
        return Err("模型预览尺寸无效".into());
    }
    let max = f64::from(MAX_EDGE.min(device_max).max(1));
    let width = f64::from(size.x) * f64::from(scale);
    let height = f64::from(size.y) * f64::from(scale);
    let factor = (max / width.max(height)).min(1.);
    Ok((
        (width * factor).ceil().clamp(1., max) as u32,
        (height * factor).ceil().clamp(1., max) as u32,
    ))
}
fn model_minimum_far(orbit: &OrbitCamera, bounds: Option<WorldBounds>) -> f64 {
    let previous = orbit.distance() * 20.;
    let Some(bounds) = bounds else {
        return previous;
    };
    let extent = (0..3)
        .map(|i| bounds.max[i] - bounds.min[i])
        .fold(0.01_f64, f64::max);
    let anchor = [
        bounds.min[0].midpoint(bounds.max[0]),
        bounds.min[1],
        bounds.min[2].midpoint(bounds.max[2]),
    ];
    let [x, y, z] = std::array::from_fn(|i| anchor[i] - orbit.focus()[i]);
    // The swept studio's farthest corner is (16, 3, 2.5) model lengths from its anchor.
    previous.max(orbit.distance() + x.hypot(y).hypot(z) + extent * 17.)
}

impl PreparedSource {
    fn bounds_for_selection(
        &self,
        selected: LocalId,
        animation: Option<(&AnimationClip, f64)>,
    ) -> Result<Option<WorldBounds>, String> {
        let Subject::Mesh { model, .. } = &self.subject else {
            return Ok(None);
        };
        // 复用安全的模型投影，取当前姿态中选中节点及可见后代的范围。
        let descendants = crate::model_data::hidden_subtrees(
            &model.document,
            &std::collections::BTreeSet::from([selected]),
        );
        let mut isolated = model.clone();
        for node in &mut isolated.document.nodes {
            if !descendants.contains(&node.id) {
                node.mesh = None;
            }
        }
        let projection = match animation {
            Some((clip, time)) => pose::project_pose(&isolated, clip, time, projection_limits())?,
            None => project_static_model(&isolated, projection_limits(), &|| false)
                .map_err(|error| error.to_string())?,
        };
        Ok(projection.bounds)
    }

    fn matches(&self, source: ModelPreviewSource<'_>) -> bool {
        match (&self.subject, source) {
            (Subject::Mesh { snapshot, .. }, ModelPreviewSource::Mesh(other)) => {
                Arc::ptr_eq(snapshot, other)
            }
            (Subject::Gaussian(cloud), ModelPreviewSource::Gaussian(other)) => {
                Arc::ptr_eq(cloud, other)
            }
            _ => false,
        }
    }
    fn new(
        source: ModelPreviewSource<'_>,
        ground: bool,
        stage: Option<StageSurface>,
    ) -> Result<Self, String> {
        let (subject, bounds) = match source {
            ModelPreviewSource::Mesh(snapshot) => {
                if snapshot.kind != db::AssetKind::Model {
                    return Err("预览资源不是模型".into());
                }
                let model = Versioned {
                    version: snapshot.root,
                    document: snapshot
                        .models
                        .get(&snapshot.root)
                        .ok_or("模型快照缺少根版本")?
                        .as_ref()
                        .clone(),
                };
                let rest = project_static_model(&model, projection_limits(), &|| false)
                    .map_err(|error| error.to_string())?;
                let bounds = rest
                    .bounds
                    .filter(|_| !rest.draws.is_empty())
                    .ok_or("模型没有可预览的几何")?;
                (
                    Subject::Mesh {
                        snapshot: snapshot.clone(),
                        model: Box::new(model),
                        rest,
                    },
                    bounds,
                )
            }
            ModelPreviewSource::Gaussian(cloud) => {
                if cloud.is_empty() {
                    return Err("高斯资源没有可预览的数据".into());
                }
                (Subject::Gaussian(cloud.clone()), cloud.bounds)
            }
        };
        let color = stage
            .map(|s| linear_surface_color(s.color).map(f64::from))
            .unwrap_or([0.16, 0.18, 0.21]);
        let neutral = Versioned {
            version: geometry::version(),
            document: MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: [color[0], color[1], color[2], 1.],
                    metallic: 0.,
                    roughness: if stage.is_some() {
                        f64::from(SURFACE_ROUGHNESS)
                    } else {
                        0.85
                    },
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                    extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
                },
                alpha: AlphaMode::Opaque,
                double_sided: true,
                textures: Vec::new(),
            },
        };
        let geometry = match stage {
            Some(surface) => surface.geometry(bounds)?,
            None => vec![geometry::floor(
                bounds,
                &format!("model-floor-{}", neutral.version.asset),
            )?],
        };
        let mut parts = Self::project_stage(geometry)?;
        Self::bind_surface(&mut parts, neutral.version);
        Ok(Self {
            subject,
            stage_parts: parts,
            neutral,
            subject_bounds: Some(bounds),
            current_subject_bounds: Some(bounds),
            ground,
            stage,
        })
    }

    fn project_stage(
        geometry: Vec<geometry::PreviewGeometry>,
    ) -> Result<Vec<ProjectedStagePart>, String> {
        geometry
            .into_iter()
            .map(|geometry| {
                let projection =
                    project_static_model(&geometry.model, projection_limits(), &|| false)
                        .map_err(|error| error.to_string())?;
                Ok(ProjectedStagePart {
                    geometry,
                    projection,
                })
            })
            .collect()
    }

    fn bind_surface(parts: &mut [ProjectedStagePart], material: ResourceVersion) {
        for draw in parts.iter_mut().flat_map(|part| &mut part.projection.draws) {
            draw.material = Some(AssetRef {
                asset: material.asset,
                revision: Some(material.revision),
            });
        }
    }

    fn update_stage(&mut self, surface: StageSurface) -> Result<(), String> {
        if self
            .stage
            .is_none_or(|old| old.index != surface.index || old.parameters != surface.parameters)
        {
            let geometry = surface.geometry(self.subject_bounds.ok_or("缺少模型展台包围盒")?)?;
            self.stage_parts = Self::project_stage(geometry)?;
        }
        if self.stage.is_none_or(|old| old.color != surface.color) {
            let [r, g, b] = linear_surface_color(surface.color).map(f64::from);
            if let MaterialModel::Pbr {
                base_color,
                roughness,
                ..
            } = &mut self.neutral.document.model
            {
                *base_color = [r, g, b, 1.];
                *roughness = f64::from(SURFACE_ROUGHNESS);
            }
            self.neutral.version = geometry::version();
        }
        Self::bind_surface(&mut self.stage_parts, self.neutral.version);
        self.stage = Some(surface);
        Ok(())
    }
    fn set_hidden_nodes(
        &mut self,
        hidden: &std::collections::BTreeSet<LocalId>,
    ) -> Result<(), String> {
        if let Subject::Mesh {
            snapshot,
            model,
            rest,
        } = &mut self.subject
        {
            // Rebuild only the transient node attachments and draw list. Keep the original
            // floor, camera, buffers and material preparation while toggling visibility.
            let source = snapshot
                .models
                .get(&model.version)
                .ok_or("模型快照缺少根版本")?;
            crate::model_data::apply_model_visibility(&mut model.document, source, hidden);
            *rest = project_static_model(model, projection_limits(), &|| false)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn snapshot(&self) -> Option<&AssetResourceSnapshot> {
        match &self.subject {
            Subject::Mesh { snapshot, .. } => Some(snapshot),
            _ => None,
        }
    }
    fn stage_geometry(&self, version: ResourceVersion) -> Option<&geometry::PreviewGeometry> {
        self.stage_parts
            .iter()
            .map(|part| &part.geometry)
            .find(|geometry| geometry.model.version == version)
    }
}
impl SceneRenderSource for PreparedSource {
    fn model_owner(&self, version: ResourceVersion) -> Option<SourceModelOwner> {
        if self.stage_geometry(version).is_some() {
            return None;
        }
        self.snapshot()?
            .models
            .get(&version)
            .cloned()
            .map(SourceModelOwner::Plain)
    }
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        if let Some(geometry) = self.stage_geometry(key.model) {
            return geometry.verified.get(&key.primitive).cloned();
        }
        self.snapshot()?
            .prepared
            .primitive(key, self.model(key.model)?)
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.snapshot()?
            .prepared
            .mips(version, self.texture(version)?)
    }

    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        if reference.asset == self.neutral.version.asset
            && reference
                .revision
                .is_none_or(|v| v == self.neutral.version.revision)
        {
            return Some(self.neutral.version);
        }
        let snapshot = self.snapshot()?;
        let version = match reference.revision {
            Some(revision) => ResourceVersion {
                asset: reference.asset,
                revision,
            },
            None => *snapshot.current_versions.get(&reference.asset)?,
        };
        (snapshot.materials.contains_key(&version)
            || snapshot.textures.contains_key(&version)
            || snapshot.models.contains_key(&version))
        .then_some(version)
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        if let Some(geometry) = self.stage_geometry(version) {
            Some(&geometry.model.document)
        } else {
            self.snapshot()?.models.get(&version).map(AsRef::as_ref)
        }
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        if version == self.neutral.version {
            Some(&self.neutral.document)
        } else {
            self.snapshot()?.materials.get(&version).map(AsRef::as_ref)
        }
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.snapshot()?.textures.get(&version).map(AsRef::as_ref)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        if let Some(part) = self
            .stage_parts
            .iter()
            .find(|part| part.geometry.model.document.blocks.contains(block))
        {
            Some(&part.geometry.bytes)
        } else {
            self.snapshot()?
                .blocks
                .get(&block.blob)
                .filter(|bytes| bytes.len() as u64 == block.len)
                .map(AsRef::as_ref)
        }
    }
}
