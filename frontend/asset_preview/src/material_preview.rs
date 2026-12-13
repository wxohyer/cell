//! 窗口共享 GPU 上的可丢弃材质展示台，不写项目或存储。
pub mod geometry;
use crate::asset_thumbnail::sphere;
use crate::material_data::{MaterialPreviewInput, MaterialPreviewSource, MaterialTextureView};
use crate::material_overlay::{MaterialPreviewLease, MaterialPreviewOverlay};
#[cfg(all(test, not(target_arch = "wasm32")))]
mod author_gpu_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod draft_gpu_tests;
#[cfg(test)]
mod tests;

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2};
use render::three_d::*;
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;

const MAX_EDGE: u32 = 2048;
const MAX_DRAWS: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewShape {
    #[default]
    Sphere,
    Cylinder,
    Model,
}

/// 共享 GPU 上的材质展示台，保留轨道相机、几何缓存和精确显示来源。
pub struct MaterialPreview {
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    shape: PreviewShape,
    ground: bool,
    transparent_backdrop: bool,
    exposure: f32,
    gpu: Option<PreviewGpu>,
    #[cfg(feature = "pathtrace")]
    trace_enabled: bool,
    #[cfg(feature = "pathtrace")]
    trace: crate::trace_viewport::TraceViewport<(ResourceVersion, MaterialPreviewLease, u64)>,
    deferred: bool,
    studio: StudioCache,
    overlay: Option<MaterialPreviewOverlay>,
    overlay_lease: Option<MaterialPreviewLease>,
    overlay_error: Option<String>,
}
impl Default for MaterialPreview {
    fn default() -> Self {
        Self {
            orbit: OrbitCamera::default(),
            fit_requested: true,
            shape: PreviewShape::Sphere,
            ground: true,
            transparent_backdrop: false,
            exposure: 1.,
            gpu: None,
            #[cfg(feature = "pathtrace")]
            trace_enabled: false,
            #[cfg(feature = "pathtrace")]
            trace: Default::default(),
            deferred: false,
            studio: StudioCache::default(),
            overlay: None,
            overlay_lease: None,
            overlay_error: None,
        }
    }
}
/// 材质展示台的设备、渲染器及已准备/已提交材质槽状态。
struct PreviewGpu {
    device: Arc<wgpu::Device>,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    prepared: Option<Prepared>,
    committed: Option<CommittedMaterial>,
    needs_resource_update: bool,
}
/// 展示台完整准备阶段的来源、租约、几何和私有材质数据。
struct Prepared {
    source: MaterialPreviewSource,
    lease: Option<MaterialPreviewLease>,
    model: Option<Arc<AssetResourceSnapshot>>,
    shape: PreviewShape,
    ground: bool,
    subject_bounds: Option<WorldBounds>,
    overlay: Option<MaterialPreviewOverlay>,
    display_version: ResourceVersion,
    display_material: MaterialAsset,
    geometry: Arc<StudioGeometry>,
}
/// 渲染器实际提交的材质 owner/slot 与来源，供后续同几何局部更新。
struct CommittedMaterial {
    owner: PreparedMaterialOwner,
    slot: PreparedMaterialSlot,
    source: MaterialPreviewSource,
    lease: Option<MaterialPreviewLease>,
    material: MaterialAsset,
    geometry: Arc<StudioGeometry>,
}
impl MaterialPreview {
    /// Let ImageViewport composite its theme behind both raster and trace coverage.
    pub(crate) fn for_viewport() -> Self {
        Self {
            transparent_backdrop: true,
            ..Self::default()
        }
    }

    #[cfg(feature = "pathtrace")]
    pub fn set_trace_enabled(&mut self, value: bool) {
        if self.trace_enabled != value {
            self.trace.reset();
            self.trace_enabled = value;
        }
    }

    pub fn trace_status(&self) -> &str {
        #[cfg(feature = "pathtrace")]
        if self.trace_enabled {
            return self.trace.status();
        }
        ""
    }

    pub fn clear_resources(&mut self) {
        #[cfg(feature = "pathtrace")]
        self.trace.reset();
        self.gpu = None;
        self.studio = StudioCache::default();
    }
    pub fn set_material_overlay(
        &mut self,
        lease: MaterialPreviewLease,
        overlay: Option<MaterialPreviewOverlay>,
    ) -> Result<(), String> {
        if overlay.as_ref().is_some_and(|v| v.lease() != lease) {
            let error = "材质覆盖会话或视图租约不匹配".to_owned();
            self.overlay_error = Some(error.clone());
            self.suspend_gpu_preparation();
            return Err(error);
        }
        self.overlay_error = None;
        self.overlay_lease = Some(lease);
        self.overlay = overlay;
        Ok(())
    }
    pub fn geometry_build_count(&self) -> u64 {
        self.studio.builds
    }

    pub fn shape(&self) -> PreviewShape {
        self.shape
    }
    pub fn set_shape(&mut self, shape: PreviewShape) {
        if self.shape != shape {
            self.shape = shape;
            self.fit_requested = true;
        }
    }
    pub fn ground(&self) -> bool {
        self.ground
    }
    pub fn set_ground(&mut self, ground: bool) {
        self.ground = ground;
    }
    pub fn set_exposure(&mut self, exposure: f32) {
        if exposure.is_finite() {
            self.exposure = exposure.clamp(0.0625, 16.);
        }
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        material: Option<&Arc<AssetResourceSnapshot>>,
        model: Option<&Arc<AssetResourceSnapshot>>,
    ) -> Result<(), String> {
        let result = self.encode_inner(frame, image, bounds, material, model, None);
        if result.is_err() {
            // 保留的旧画面不能冒充新选择或读取失败的资源。
            frame.images.unregister(image);
            self.gpu = None;
        }
        result
    }
    pub(crate) fn encode_model_binding(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        snapshot: &Arc<AssetResourceSnapshot>,
        version: Option<ResourceVersion>,
    ) -> Result<(), String> {
        let source = MaterialPreviewSource::ModelBinding {
            snapshot: snapshot.clone(),
            version,
        };
        let result = self.encode_inner(frame, image, bounds, None, None, Some((&source, None)));
        if result.is_err() {
            frame.images.unregister(image);
            self.gpu = None;
        }
        result
    }
    /// 显式来源与 Host 的当前视图租约。已启用合格作者 overlay 时，
    /// 作者私有视图不能通过 Saved 编码包装入口混入。
    pub fn encode_source(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        input: &MaterialPreviewInput,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        let result = input.validate().and_then(|()| {
            if self.overlay_lease.is_some_and(|bound| bound != lease) {
                return Err("预览会话或视图已变化，请重新读取".into());
            }
            self.encode_inner(
                frame,
                image,
                bounds,
                input.source.snapshot_resources(),
                input.model.as_ref(),
                Some((&input.source, Some(lease))),
            )
        });
        if result.is_err() {
            frame.images.unregister(image);
            self.gpu = None;
            #[cfg(feature = "pathtrace")]
            self.trace.reset();
        }
        result
    }
    pub fn suspend_gpu_preparation(&mut self) {
        #[cfg(feature = "pathtrace")]
        self.trace.reset();
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.cancel_streamed_update();
            gpu.needs_resource_update = true;
        }
        self.deferred = false;
    }
    pub fn trace_frame_demand(&self) -> eui_winit::FrameDemand {
        #[cfg(feature = "pathtrace")]
        if self.trace_enabled {
            return self.trace.frame_demand();
        }
        Default::default()
    }
    pub fn cpu_preparation_pending(&self) -> bool {
        #[cfg(feature = "pathtrace")]
        if self.trace_enabled && self.trace.pending() {
            return true;
        }
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.renderer.streamed_cpu_preparation_pending())
    }
    pub fn budget_deferred(&self) -> bool {
        self.deferred
    }
    pub fn resources_pending(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.renderer.streamed_status().pending)
    }
    fn encode_inner(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        material: Option<&Arc<AssetResourceSnapshot>>,
        model: Option<&Arc<AssetResourceSnapshot>>,
        explicit_source: Option<(&MaterialPreviewSource, Option<MaterialPreviewLease>)>,
    ) -> Result<(), String> {
        self.deferred = false;
        if let Some(error) = &self.overlay_error {
            return Err(error.clone());
        }
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            frame.images.unregister(image);
            return Ok(());
        }
        let (width, height) = target_size(
            size,
            frame.scale_factor,
            frame.context.device().limits().max_texture_dimension_2d,
        )?;
        let source = match explicit_source {
            Some((source, _)) => source.clone(),
            None => MaterialPreviewSource::Saved(material.ok_or("材质资源尚未就绪")?.clone()),
        };
        validate_render_sources(&source, model, self.shape)?;
        let source_lease = explicit_source
            .and_then(|(_, lease)| lease)
            .or(self.overlay_lease);
        if let Some(overlay) = &self.overlay {
            overlay.validate_render_source(&source, source_lease.ok_or("材质覆盖没有当前租约")?)?;
        }
        let device = frame.context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device))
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
                    max_materials: 2,
                    max_textures: 16,
                    max_geometry_bytes: 64 * 1024 * 1024,
                    max_texture_bytes: 64 * 1024 * 1024,
                    max_decode_bytes: 128 * 1024 * 1024,
                    max_skin_palette_bytes: 4 * 1024 * 1024,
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
                StaticViewLimits::for_preview(MAX_EDGE, 1024 * 1024).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                device,
                renderer,
                view,
                prepared: None,
                committed: None,
                needs_resource_update: true,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        let model = (self.shape == PreviewShape::Model)
            .then_some(model)
            .flatten();
        if gpu
            .prepared
            .as_ref()
            .is_some_and(|old| !old.source.same_owner(&source) || old.lease != source_lease)
        {
            frame.images.unregister(image);
        }
        let unchanged = gpu.prepared.as_ref().is_some_and(|p| {
            p.source.same_owner(&source)
                && p.lease == source_lease
                && p.shape == self.shape
                && p.ground == self.ground
                && match (&p.overlay, &self.overlay) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.same_update(b),
                    _ => false,
                }
                && match (&p.model, model) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        if !unchanged || gpu.needs_resource_update {
            let studio = self.studio.prepare_source(
                &source,
                model.map(Arc::as_ref),
                self.shape,
                self.ground,
                self.overlay.as_ref(),
                source_lease,
            )?;
            if let Some(committed) = gpu.committed.as_ref().filter(|committed| {
                !gpu.needs_resource_update
                    && committed.source.same_owner(&source)
                    && committed.lease == source_lease
                    && Arc::ptr_eq(&committed.geometry, &studio.geometry)
            }) {
                let bindings = if committed.material.textures == studio.display_material.textures {
                    MaterialBindingUpdate::Retain
                } else {
                    MaterialBindingUpdate::Resolve
                };
                gpu.renderer
                    .begin_streamed_materials(
                        &committed.owner,
                        &[MaterialReplacement {
                            slot: committed.slot.clone(),
                            source: studio.display_version,
                            bindings,
                        }],
                        &studio,
                    )
                    .map_err(|e| e.to_string())?;
            } else {
                // 新来源/几何先建立渲染器的不透明槽位；
                // 只有后续同 owner 材质修改才走局部更新路径。
                let mut projection = studio.geometry.projection.clone();
                for draw in &mut projection.draws {
                    if draw.material.is_some_and(|reference| {
                        reference.asset == studio.geometry.subject_material.asset
                    }) {
                        draw.material = Some(AssetRef {
                            asset: studio.display_version.asset,
                            revision: Some(studio.display_version.revision),
                        });
                    }
                }
                gpu.renderer
                    .begin_streamed_models(std::slice::from_ref(&projection), &studio)
                    .map_err(|e| e.to_string())?;
            }
            if !gpu
                .renderer
                .diagnostics_for_shading(ShadingMode::MaterialPreview)
                .is_empty()
            {
                return Err("材质含当前预览不支持的特性".into());
            }
            gpu.needs_resource_update = false;
            gpu.prepared = Some(Prepared {
                source: source.clone(),
                lease: source_lease,
                model: model.cloned(),
                shape: self.shape,
                ground: self.ground,
                subject_bounds: studio.geometry.subject_bounds,
                overlay: self.overlay.clone(),
                display_version: studio.display_version,
                display_material: studio.display_material.clone(),
                geometry: studio.geometry.clone(),
            });
        }
        let preparation = crate::preview_resource_frame::prepare(&mut gpu.renderer, frame)?;
        self.deferred = preparation.budget_deferred;
        if !preparation.ready {
            return Ok(());
        }
        // 每次成功的完整/材质提交都会使旧不透明令牌失效；
        // 只能从渲染器实际提交的目标来源取得新令牌。
        let prepared = gpu.prepared.as_ref().ok_or("材质准备状态缺失")?;
        let owner = gpu
            .renderer
            .prepared_material_owner()
            .ok_or("材质尚未提交")?;
        let slot = gpu
            .renderer
            .prepared_material_slot(&owner, prepared.display_version)
            .map_err(|e| e.to_string())?;
        gpu.committed = Some(CommittedMaterial {
            owner,
            slot,
            source: prepared.source.clone(),
            lease: prepared.lease,
            material: prepared.display_material.clone(),
            geometry: prepared.geometry.clone(),
        });
        if self.fit_requested {
            let bounds = if matches!(source, MaterialPreviewSource::ModelBinding { .. })
                && self.shape == PreviewShape::Sphere
            {
                // The unit sphere needs less framing margin than the corners of its bounding box.
                Some(WorldBounds {
                    min: [-0.65; 3],
                    max: [0.65; 3],
                })
            } else {
                prepared.subject_bounds
            };
            self.orbit.fit(bounds, size).map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        gpu.view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            exposure: self.exposure,
            tone_mapping: true,
        });
        let camera = self
            .orbit
            .camera_with_minimum_far(size, self.orbit.distance() * 20.)
            .map_err(|e| e.to_string())?;
        let target = match frame.images.get(image) {
            Some(target) if target.size() == (width, height) => target.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };
        #[cfg(feature = "pathtrace")]
        let trace_source_eligible = source_lease.is_some()
            && matches!(
                source,
                MaterialPreviewSource::Saved(_)
                    | MaterialPreviewSource::Author(_)
                    | MaterialPreviewSource::Draft { .. }
            );
        #[cfg(feature = "pathtrace")]
        if self.trace_enabled && !trace_source_eligible {
            self.trace.reset();
        }
        #[cfg(feature = "pathtrace")]
        if self.trace_enabled
            && let Some(lease) = source_lease
            && trace_source_eligible
        {
            let geometry = &prepared.geometry;
            let trace_source = StudioSource {
                material: source.texture_view(),
                model_snapshot: model.map(Arc::as_ref),
                geometry: geometry.clone(),
                display_material: &prepared.display_material,
                display_version: prepared.display_version,
            };
            let trace_key = (prepared.display_version, lease, self.studio.builds);
            let origin = prepared.subject_bounds.map_or([0.; 3], |b| {
                std::array::from_fn(|i| b.min[i] + (b.max[i] - b.min[i]) * 0.5)
            });
            if self.trace.encode(
                frame,
                trace_key,
                origin,
                self.orbit,
                self.exposure.log2(),
                self.transparent_backdrop,
                &target,
                |origin| {
                    use render::pathtrace::{
                        input::{TraceEnvironment, TraceLight},
                        interactive_scene::{InteractiveDraw, ProjectedTraceScene},
                    };
                    let draws = geometry
                        .projection
                        .draws
                        .iter()
                        .map(|draw| InteractiveDraw {
                            geometry: draw.geometry.clone().into(),
                            world: draw.world,
                            material: draw.material.map(|reference| {
                                if reference.asset == geometry.subject_material.asset {
                                    AssetRef {
                                        asset: trace_source.display_version.asset,
                                        revision: Some(trace_source.display_version.revision),
                                    }
                                } else {
                                    reference
                                }
                            }),
                        });
                    let lights = vec![
                        TraceLight::Directional {
                            direction: [-0.48, -0.75, -0.45],
                            radiance: [2.3, 2.15, 2.],
                        },
                        TraceLight::Directional {
                            direction: [0.6, -0.55, 0.45],
                            radiance: [0.55, 0.62, 0.8],
                        },
                    ];
                    ProjectedTraceScene::from_draws(
                        draws,
                        &trace_source,
                        origin,
                        lights,
                        TraceEnvironment::default(),
                    )
                },
            ) {
                return Ok(());
            }
        }
        let dynamic = gpu
            .renderer
            .estimated_dynamic_upload_bytes(&gpu.view, None, None)
            .map_err(|e| e.to_string())?;
        if !crate::preview_resource_frame::reserve_draw(frame, dynamic)? {
            self.deferred = true;
            return Ok(());
        }
        // 中性不透明展示台背景；地面是真实写入深度的模型几何。
        // 灯光使用渲染器固定双光源配置，不是作者 Scene 或 IBL。
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        let result = gpu
            .renderer
            .encode(
                &mut gpu.view,
                frame.encoder,
                &target,
                camera,
                if self.transparent_backdrop {
                    [0.; 4]
                } else {
                    [0.028, 0.033, 0.043, 1.]
                },
            )
            .map_err(|e| e.to_string());
        gpu.renderer
            .pin_frame(frame.pins)
            .map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        result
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
        return Err("材质预览尺寸无效".into());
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
pub(crate) fn validate_render_sources(
    source: &MaterialPreviewSource,
    model: Option<&Arc<AssetResourceSnapshot>>,
    shape: PreviewShape,
) -> Result<(), String> {
    source.validate()?;
    if shape == PreviewShape::Model {
        let model = model.ok_or("请选择项目中的模型")?;
        if model.project != source.project()
            || model.project_revision != source.project_revision()
            || model.kind != db::AssetKind::Model
            || !model.models.contains_key(&model.root)
        {
            return Err("模型与材质必须来自同一项目的同一授权快照版本".into());
        }
    }
    Ok(())
}
#[cfg(test)]
pub(crate) fn validate_sources(
    material: &AssetResourceSnapshot,
    model: Option<&Arc<AssetResourceSnapshot>>,
    shape: PreviewShape,
) -> Result<(), String> {
    if material.kind != db::AssetKind::Material || !material.materials.contains_key(&material.root)
    {
        return Err("材质快照缺少对应的根版本".into());
    }
    if shape == PreviewShape::Model {
        let model = model.ok_or("请选择项目中的模型")?;
        if model.project != material.project || model.project_revision != material.project_revision
        {
            return Err("模型与材质必须来自同一项目的同一授权快照版本".into());
        }
        if model.kind != db::AssetKind::Model || !model.models.contains_key(&model.root) {
            return Err("模型快照缺少对应的根版本".into());
        }
    }
    Ok(())
}

/// 展示台主体、地面、中性材质及 Host 私有材质槽的共享几何集合。
struct StudioGeometry {
    geometry: geometry::PreviewGeometry,
    floor: Option<geometry::PreviewGeometry>,
    neutral: Versioned<MaterialAsset>,
    // Host 私有渲染槽，不通过 Project/Catalog 解析，
    // 也不冒充已保存根；不可变 GPU uniform 使用 PhysicalKey。
    subject_material: ResourceVersion,
    model_owner: Arc<ModelAsset>,
    projection: ModelProjection,
    subject_bounds: Option<WorldBounds>,
}
impl StudioGeometry {
    fn new(
        model: Option<&AssetResourceSnapshot>,
        shape: PreviewShape,
        ground: bool,
    ) -> Result<Self, String> {
        let mut geometry = match shape {
            PreviewShape::Sphere => {
                let sphere = sphere::PreviewSphere::new();
                geometry::PreviewGeometry {
                    verified: std::collections::BTreeMap::from([(
                        sphere.model.document.meshes[0].primitives[0].id.clone(),
                        sphere.verified,
                    )]),
                    model: sphere.model,
                    bytes: sphere.bytes,
                }
            }
            PreviewShape::Cylinder => geometry::cylinder(),
            PreviewShape::Model => {
                let snapshot = model.ok_or("请选择项目中的模型")?;
                let document = snapshot
                    .models
                    .get(&snapshot.root)
                    .ok_or("模型快照缺少根版本")?
                    .as_ref()
                    .clone();
                geometry::PreviewGeometry {
                    model: Versioned {
                        version: geometry::version(),
                        document,
                    },
                    bytes: Arc::from([]),
                    verified: Default::default(),
                }
            }
        };
        let subject_material = geometry::version();
        let limits = ProjectionLimits {
            max_draws: MAX_DRAWS,
            max_model_nodes: 16384,
            max_depth: 256,
            max_name_bytes: 1024 * 1024,
            ..Default::default()
        };
        let mut projection =
            project_static_model(&geometry.model, limits, &|| false).map_err(|e| e.to_string())?;
        let subject_bounds = projection.bounds;
        let bounds = subject_bounds
            .filter(|_| !projection.draws.is_empty())
            .ok_or("模型没有可预览的几何")?;
        for draw in &mut projection.draws {
            draw.material = Some(AssetRef {
                asset: subject_material.asset,
                revision: Some(subject_material.revision),
            });
        }
        let mut ids = SystemIdGenerator;
        let neutral = Versioned {
            version: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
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
        let floor = if ground {
            // 生成新的局部标识，避免与用户提供的节点/图元 ID 冲突。
            let prefix = studio_floor_prefix(&geometry.model.document);
            let mut floor = geometry::floor(bounds, &prefix)?;
            floor.model.version = geometry.model.version;
            let mut floor_projection =
                project_static_model(&floor.model, limits, &|| false).map_err(|e| e.to_string())?;
            for draw in &mut floor_projection.draws {
                draw.material = Some(AssetRef {
                    asset: neutral.version.asset,
                    revision: Some(neutral.version.revision),
                });
            }
            projection.draws.extend(floor_projection.draws);
            geometry
                .model
                .document
                .blocks
                .extend(floor.model.document.blocks.iter().cloned());
            geometry
                .model
                .document
                .nodes
                .extend(floor.model.document.nodes.iter().cloned());
            geometry
                .model
                .document
                .meshes
                .extend(floor.model.document.meshes.iter().cloned());
            Some(floor)
        } else {
            None
        };
        Ok(Self {
            model_owner: Arc::new(geometry.model.document.clone()),
            subject_material,
            geometry,
            floor,
            neutral,
            projection,
            subject_bounds,
        })
    }
}
/// 借用材质、模型快照与展示台几何的只读渲染资源源。
struct StudioSource<'a> {
    material: MaterialTextureView,
    model_snapshot: Option<&'a AssetResourceSnapshot>,
    geometry: Arc<StudioGeometry>,
    display_material: &'a MaterialAsset,
    display_version: ResourceVersion,
}
impl<'a> StudioSource<'a> {
    #[cfg(test)]
    fn new(
        material: &'a Arc<AssetResourceSnapshot>,
        model: Option<&'a AssetResourceSnapshot>,
        shape: PreviewShape,
        ground: bool,
    ) -> Result<Self, String> {
        let geometry = Arc::new(StudioGeometry::new(model, shape, ground)?);
        Ok(Self {
            display_version: geometry.subject_material,
            material: MaterialTextureView::Snapshot(material.clone()),
            model_snapshot: model,
            geometry,
            display_material: material
                .materials
                .get(&material.root)
                .ok_or("missing root material")?,
        })
    }
}
#[derive(Default)]
/// 复用展示台几何、模型身份和私有材质元数据，避免连续编辑重复准备。
struct StudioCache {
    geometry: Option<Arc<StudioGeometry>>,
    model_key: Option<(db::ProjectId, ResourceVersion, Arc<ModelAsset>)>,
    shape: PreviewShape,
    ground: bool,
    fixed_metadata: Option<Arc<MaterialAsset>>,
    material_slot: Option<MaterialAsset>,
    display_version: Option<ResourceVersion>,
    display_generation: u64,
    source_owner: Option<MaterialPreviewSource>,
    builds: u64,
}
impl StudioCache {
    #[cfg(test)]
    fn prepare<'a>(
        &'a mut self,
        material: &'a Arc<AssetResourceSnapshot>,
        model: Option<&'a AssetResourceSnapshot>,
        shape: PreviewShape,
        ground: bool,
        overlay: Option<&MaterialPreviewOverlay>,
        lease: Option<MaterialPreviewLease>,
    ) -> Result<StudioSource<'a>, String> {
        self.prepare_inner(material, model, shape, ground, overlay, lease, None)
    }
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn prepare_inner<'a>(
        &'a mut self,
        material: &'a Arc<AssetResourceSnapshot>,
        model: Option<&'a AssetResourceSnapshot>,
        shape: PreviewShape,
        ground: bool,
        overlay: Option<&MaterialPreviewOverlay>,
        lease: Option<MaterialPreviewLease>,
        source: Option<&MaterialPreviewSource>,
    ) -> Result<StudioSource<'a>, String> {
        let source = match source {
            Some(source) => {
                if source
                    .snapshot_resources()
                    .is_none_or(|snapshot| !Arc::ptr_eq(snapshot, material))
                {
                    return Err("材质描述与纹理数据不属于同一次读取".into());
                }
                source.clone()
            }
            None => MaterialPreviewSource::Saved(material.clone()),
        };
        self.prepare_source(&source, model, shape, ground, overlay, lease)
    }
    fn prepare_source<'a>(
        &'a mut self,
        source: &MaterialPreviewSource,
        model: Option<&'a AssetResourceSnapshot>,
        shape: PreviewShape,
        ground: bool,
        overlay: Option<&MaterialPreviewOverlay>,
        lease: Option<MaterialPreviewLease>,
    ) -> Result<StudioSource<'a>, String> {
        source.validate()?;
        if shape == PreviewShape::Model
            && model.is_none_or(|m| {
                m.kind != db::AssetKind::Model
                    || m.project != source.project()
                    || m.project_revision != source.project_revision()
                    || !m.models.contains_key(&m.root)
            })
        {
            return Err("模型与材质需要同项目、同读取版本的授权来源".into());
        }
        if let Some(overlay) = overlay {
            overlay.validate_render_source(source, lease.ok_or("材质覆盖没有当前租约")?)?;
        } else if matches!(source, MaterialPreviewSource::Draft { .. }) {
            return Err("Draft 来源缺少完整候选资格".into());
        }
        let model_key = if shape == PreviewShape::Model {
            let model = model.ok_or("请选择模型")?;
            Some((
                model.project,
                model.root,
                model.models.get(&model.root).ok_or("模型根缺失")?.clone(),
            ))
        } else {
            None
        };
        let same_model = match (&self.model_key, &model_key) {
            (None, None) => true,
            (Some(a), Some(b)) => a.0 == b.0 && a.1 == b.1 && Arc::ptr_eq(&a.2, &b.2),
            _ => false,
        };
        if self.geometry.is_none() || self.shape != shape || self.ground != ground || !same_model {
            self.geometry = Some(Arc::new(StudioGeometry::new(model, shape, ground)?));
            self.display_version = None;
            self.model_key = model_key;
            self.shape = shape;
            self.ground = ground;
            self.builds = self.builds.saturating_add(1);
        }
        let old_slot = self.material_slot.clone();
        let parameters_only = matches!(source, MaterialPreviewSource::AuthorParameters(_));
        let fixed = if let Some(overlay) = overlay {
            overlay.metadata()
        } else {
            source.baseline_metadata()?
        };
        if self
            .fixed_metadata
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, fixed))
            || self.source_owner.as_ref().is_none_or(|old| {
                matches!(old, MaterialPreviewSource::AuthorParameters(_)) != parameters_only
            })
        {
            self.material_slot = Some(if parameters_only {
                author_parameter_display(fixed)?
            } else {
                fixed.as_ref().clone()
            });
            self.fixed_metadata = Some(fixed.clone());
        }
        let slot = self.material_slot.as_mut().unwrap();
        if let Some(overlay) = overlay {
            slot.model
                .apply_base_parameters(*overlay.parameters())
                .map_err(|e| e.to_string())?;
        } else if !parameters_only {
            slot.model = fixed.model.clone();
        }
        if self.display_version.is_none()
            || old_slot.as_ref() != Some(slot)
            || self
                .source_owner
                .as_ref()
                .is_none_or(|old| !old.same_owner(source))
        {
            self.display_generation = self
                .display_generation
                .checked_add(1)
                .ok_or("材质显示版本耗尽")?;
            let asset = self.geometry.as_ref().unwrap().subject_material.asset;
            self.display_version = Some(ResourceVersion {
                asset,
                revision: NamespacedIdGenerator::new(asset.into_raw())
                    .derive(format!("material-display:{}", self.display_generation)),
            });
            self.source_owner = Some(source.clone());
        }
        Ok(StudioSource {
            display_version: self.display_version.unwrap(),
            material: source.texture_view(),
            model_snapshot: model,
            geometry: self.geometry.as_ref().unwrap().clone(),
            display_material: slot,
        })
    }
}
/// 独立的仅渲染槽，不是被修改的作者根或伪造 FULL 快照。
/// 高级参数组与项目纹理绑定仍完整保留在 anchor 上。
fn author_parameter_display(author: &MaterialAsset) -> Result<MaterialAsset, String> {
    let parameters = author
        .model
        .base_parameters()
        .ok_or("作者基础预览仅支持 PBR 材质")?;
    crate::material_overlay::validate_parameters(&parameters)?;
    Ok(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: parameters.base_color,
            metallic: parameters.metallic,
            roughness: parameters.roughness,
            emissive: parameters.emissive,
            normal_scale: parameters.normal_scale,
            occlusion_strength: parameters.occlusion_strength,
            extensions: PbrExtensions::NEUTRAL,
        },
        alpha: author.alpha.clone(),
        double_sided: author.double_sided,
        textures: Vec::new(),
    })
}
impl SceneRenderSource for StudioSource<'_> {
    fn model_owner(&self, version: ResourceVersion) -> Option<SourceModelOwner> {
        (version == self.geometry.geometry.model.version)
            .then(|| SourceModelOwner::Plain(self.geometry.model_owner.clone()))
    }
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        if let Some(value) = self
            .geometry
            .geometry
            .verified
            .get(&key.primitive)
            .or_else(|| {
                self.geometry
                    .floor
                    .as_ref()
                    .and_then(|floor| floor.verified.get(&key.primitive))
            })
            && self
                .geometry
                .model_owner
                .primitive_fingerprint(&key.primitive)
                .ok()
                == Some(value.fingerprint())
        {
            return Some(value.clone());
        }
        let snapshot = self.model_snapshot?;
        let canonical = cell_3d::projection::PrimitiveKey {
            model: snapshot.root,
            primitive: key.primitive.clone(),
        };
        snapshot
            .prepared
            .primitive(&canonical, self.model(key.model)?)
    }
    fn decoded_mips(&self, version: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.material.mips(version)
    }

    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        if reference.asset == self.geometry.neutral.version.asset
            && reference
                .revision
                .is_none_or(|v| v == self.geometry.neutral.version.revision)
        {
            return Some(self.geometry.neutral.version);
        }
        if reference.asset == self.geometry.subject_material.asset
            && reference.revision == Some(self.display_version.revision)
        {
            return Some(self.display_version);
        }
        self.material.resolve(*reference)
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        (version == self.geometry.geometry.model.version)
            .then_some(self.geometry.model_owner.as_ref())
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        if version == self.display_version {
            return Some(self.display_material);
        }
        if version == self.geometry.neutral.version {
            Some(&self.geometry.neutral.document)
        } else {
            None
        }
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.material.texture(version)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        if let Some(floor) = &self.geometry.floor
            && floor.model.document.blocks.contains(block)
        {
            return Some(&floor.bytes);
        }
        if !self.geometry.geometry.bytes.is_empty()
            && self.geometry.geometry.model.document.blocks.contains(block)
        {
            return Some(&self.geometry.geometry.bytes);
        }
        self.material.block(block).or_else(|| {
            self.model_snapshot
                .and_then(|s| s.blocks.get(&block.blob))
                .filter(|b| b.len() as u64 == block.len)
                .map(AsRef::as_ref)
        })
    }
}

fn studio_floor_prefix(model: &ModelAsset) -> String {
    let names: std::collections::BTreeSet<&str> = model
        .blocks
        .iter()
        .map(|b| b.role.as_str())
        .chain(model.nodes.iter().map(|n| n.id.as_str()))
        .chain(model.meshes.iter().map(|m| m.id.as_str()))
        .chain(
            model
                .meshes
                .iter()
                .flat_map(|m| m.primitives.iter().map(|p| p.id.as_str())),
        )
        .chain(model.material_slots.iter().map(|m| m.id.as_str()))
        .collect();
    for index in 0..=names.len() {
        let prefix = format!("cell-studio-floor-{index}");
        if ["", "-node", "-mesh", "-primitive"]
            .iter()
            .all(|suffix| !names.contains(format!("{prefix}{suffix}").as_str()))
        {
            return prefix;
        }
    }
    unreachable!("one more candidate than existing identifiers")
}
