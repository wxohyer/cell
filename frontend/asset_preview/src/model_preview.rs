//! Window-owned Model/Gaussian viewer. It consumes authorized immutable data and writes only GPU
//! targets; camera, lighting and sampled animation are disposable view state, never author state.
use crate::material_preview::geometry;
mod pose;
#[cfg(any(test, feature = "gpu-acceptance"))]
#[allow(dead_code, unused_imports)]
mod tests;

use crate::model_data::GaussianPreviewResource;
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

#[derive(Clone, Copy)]
pub enum ModelPreviewSource<'a> {
    Mesh(&'a Arc<AssetResourceSnapshot>),
    Gaussian(&'a Arc<GaussianPreviewResource>),
}

/// Opt-in authored fixed Raster controls; ordinary Model views keep their existing profile.
#[derive(Clone, Debug)]
pub struct ModelRecipeRaster {
    pub camera: cell_3d::render_recipe::RecipeCamera,
    pub environment: Arc<PreparedEnvironment>,
    pub environment_settings: StudioEnvironment,
    pub display: PreviewDisplay,
    pub exposure: f32,
    pub source_lights: bool,
}
pub struct ModelPreview {
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    ground: bool,
    exposure: f32,
    light_intensity: f32,
    environment: Option<StudioEnvironment>,
    gpu: Option<PreviewGpu>,
    deferred: bool,
    recipe: Option<ModelRecipeRaster>,
}
impl Default for ModelPreview {
    fn default() -> Self {
        Self {
            orbit: OrbitCamera::default(),
            fit_requested: true,
            ground: true,
            exposure: 1.,
            light_intensity: 1.,
            environment: Some(StudioEnvironment {
                intensity: 1.,
                rotation_radians: 0.,
                background: true,
            }),
            gpu: None,
            deferred: false,
            recipe: None,
        }
    }
}
struct PreviewGpu {
    device: Arc<wgpu::Device>,
    scope: (db::ProjectId, db::AssetId),
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    prepared: Option<PreparedSource>,
    gaussian: Option<GaussianRenderer>,
    gaussian_camera: Option<(StaticCamera, (u32, u32))>,
    pose_key: Option<(usize, u64)>,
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
struct PreparedSource {
    subject: Subject,
    floor: geometry::PreviewGeometry,
    neutral: Versioned<MaterialAsset>,
    floor_projection: ModelProjection,
    subject_bounds: Option<WorldBounds>,
    // Current accepted pose bounds, excluding the studio floor. Canonical model projection
    // accounts for node transforms; it does not compute per-vertex deformed skin bounds.
    current_subject_bounds: Option<WorldBounds>,
    ground: bool,
}
impl ModelPreview {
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
        let result = self.encode_inner(frame, image, bounds, source, animation);
        if result.is_err() {
            frame.images.unregister(image);
            self.clear_resources();
        }
        result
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
        image: ExternalImageId,
        bounds: Rect,
        source: Option<ModelPreviewSource<'_>>,
        animation: Option<(&AnimationClip, f64)>,
    ) -> Result<(), String> {
        self.deferred = false;
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            frame.images.unregister(image);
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
                    max_draws: MAX_DRAWS + 1,
                    max_geometries: MAX_DRAWS + 1,
                    max_materials: 1025,
                    max_textures: 1024,
                    max_geometry_bytes: 128 * 1024 * 1024,
                    // A supported imported model can contain many independent PBR maps.
                    // Keep the full-fidelity preview bounded without imposing thumbnail budgets.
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
                StaticViewLimits {
                    max_instance_bytes: 4 * 1024 * 1024,
                    max_depth_bytes: u64::from(MAX_EDGE).pow(2) * 4,
                    max_hdr_bytes: u64::from(MAX_EDGE).pow(2) * 8,
                    max_dimension: MAX_EDGE,
                },
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                device,
                scope,
                renderer,
                view,
                prepared: None,
                gaussian: None,
                gaussian_camera: None,
                pose_key: None,
                needs_resource_update: true,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        let source_changed = gpu.prepared.as_ref().is_none_or(|p| !p.matches(source));
        if source_changed {
            if let Some(gaussian) = gpu.gaussian.as_mut() {
                gaussian.cancel_streamed();
            }
            gpu.prepared = Some(PreparedSource::new(source, self.ground)?);
            gpu.gaussian_camera = None;
            gpu.pose_key = None;
        }
        let prepared = gpu.prepared.as_mut().unwrap();
        let ground_changed = prepared.ground != self.ground;
        prepared.ground = self.ground;
        let pose_key =
            animation.map(|(clip, time)| (std::ptr::from_ref(clip) as usize, time.to_bits()));
        if source_changed || ground_changed || gpu.pose_key != pose_key || gpu.needs_resource_update
        {
            let mut projections = Vec::with_capacity(2);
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
                projections.push(prepared.floor_projection.clone());
            }
            gpu.renderer
                .begin_streamed_models(&projections, prepared)
                .map_err(|error| error.to_string())?;
            prepared.current_subject_bounds = current_subject_bounds;
            gpu.pose_key = pose_key;
            gpu.needs_resource_update = false;
        }
        let preparation = crate::preview_resource_frame::prepare(&mut gpu.renderer, frame)?;
        self.deferred = preparation.budget_deferred;
        if !preparation.ready {
            return Ok(());
        }
        if self.fit_requested && self.recipe.is_none() {
            self.orbit
                .fit(prepared.current_subject_bounds, size)
                .map_err(|error| error.to_string())?;
            self.fit_requested = false;
        }
        let mut camera = if let Some(r) = &self.recipe {
            gpu.view.set_shading(ShadingSettings {
                mode: ShadingMode::Scene,
                exposure: r.exposure,
                tone_mapping: true,
            });
            gpu.view
                .set_preview_display(r.display)
                .map_err(|e| e.to_string())?;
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
            gpu.view
                .set_preview_display(PreviewDisplay::default())
                .map_err(|e| e.to_string())?;
            gpu.view
                .set_transient_lights(None)
                .map_err(|e| e.to_string())?;
            gpu.view.set_shading(ShadingSettings {
                mode: ShadingMode::MaterialPreview,
                exposure: self.exposure,
                tone_mapping: true,
            });
            gpu.view
                .set_preview_light_intensity(self.light_intensity)
                .map_err(|error| error.to_string())?;
            if !gpu
                .renderer
                .set_studio_environment_with_budget(
                    &mut gpu.view,
                    self.environment,
                    frame.resources,
                )
                .map_err(|error| error.to_string())?
            {
                self.deferred = true;
                return Ok(());
            }
            let camera = self
                .orbit
                .camera_with_minimum_far(size, self.orbit.distance() * 20.)
                .map_err(|error| error.to_string())?;
            camera
        };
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
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        let clear = if self
            .recipe
            .as_ref()
            .is_some_and(|r| r.display.background == Some(PreviewBackground::Transparent))
        {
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
        } else {
            gpu.renderer
                .encode(&mut gpu.view, frame.encoder, &target, camera, clear)
                .map_err(|error| error.to_string())
        };
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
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
impl PreparedSource {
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
    fn new(source: ModelPreviewSource<'_>, ground: bool) -> Result<Self, String> {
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
        let neutral = Versioned {
            version: geometry::version(),
            document: MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: [0.16, 0.18, 0.21, 1.],
                    metallic: 0.,
                    roughness: 0.85,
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
        let floor = geometry::floor(bounds, &format!("model-floor-{}", neutral.version.asset))?;
        let mut floor_projection =
            project_static_model(&floor.model, projection_limits(), &|| false)
                .map_err(|error| error.to_string())?;
        for draw in &mut floor_projection.draws {
            draw.material = Some(AssetRef {
                asset: neutral.version.asset,
                revision: Some(neutral.version.revision),
            });
        }
        Ok(Self {
            subject,
            floor,
            neutral,
            floor_projection,
            subject_bounds: Some(bounds),
            current_subject_bounds: Some(bounds),
            ground,
        })
    }
    fn snapshot(&self) -> Option<&AssetResourceSnapshot> {
        match &self.subject {
            Subject::Mesh { snapshot, .. } => Some(snapshot),
            _ => None,
        }
    }
}
impl SceneRenderSource for PreparedSource {
    fn model_owner(&self, version: ResourceVersion) -> Option<SourceModelOwner> {
        if version == self.floor.model.version {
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
        if key.model == self.floor.model.version {
            return self.floor.verified.get(&key.primitive).cloned();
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
        if version == self.floor.model.version {
            Some(&self.floor.model.document)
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
        if self.floor.model.document.blocks.contains(block) {
            Some(&self.floor.bytes)
        } else {
            self.snapshot()?
                .blocks
                .get(&block.blob)
                .filter(|bytes| bytes.len() as u64 == block.len)
                .map(AsRef::as_ref)
        }
    }
}
