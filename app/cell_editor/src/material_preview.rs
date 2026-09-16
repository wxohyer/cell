//! Disposable material studio on the window's shared GPU. No project or storage writes.
mod geometry;
#[path = "asset_thumbnail/sphere.rs"]
mod sphere;
#[cfg(test)]
mod tests;

use cell_3d::{asset::*, projection::*};
use cell_graphics::paint_image::ExternalImageId;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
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

pub struct MaterialPreview {
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    shape: PreviewShape,
    ground: bool,
    exposure: f32,
    gpu: Option<PreviewGpu>,
    deferred: bool,
}
impl Default for MaterialPreview {
    fn default() -> Self {
        Self {
            orbit: OrbitCamera::default(),
            fit_requested: true,
            shape: PreviewShape::Sphere,
            ground: true,
            exposure: 1.,
            gpu: None,
            deferred: false,
        }
    }
}
struct PreviewGpu {
    device: Arc<wgpu::Device>,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    prepared: Option<Prepared>,
    needs_resource_update: bool,
}
struct Prepared {
    material: Arc<AssetResourceSnapshot>,
    model: Option<Arc<AssetResourceSnapshot>>,
    shape: PreviewShape,
    ground: bool,
    subject_bounds: Option<WorldBounds>,
}
impl MaterialPreview {
    pub fn clear_resources(&mut self) {
        self.gpu = None;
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
        let result = self.encode_inner(frame, image, bounds, material, model);
        if result.is_err() {
            // A retained old render must never impersonate a newly selected/failed resource.
            frame.images.unregister(image);
            self.gpu = None;
        }
        result
    }
    pub(crate) fn suspend_gpu_preparation(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.cancel_streamed_update();
            gpu.needs_resource_update = true;
        }
        self.deferred = false;
    }
    pub(crate) fn cpu_preparation_pending(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.renderer.streamed_cpu_preparation_pending())
    }
    pub(crate) fn budget_deferred(&self) -> bool {
        self.deferred
    }
    fn encode_inner(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        material: Option<&Arc<AssetResourceSnapshot>>,
        model: Option<&Arc<AssetResourceSnapshot>>,
    ) -> Result<(), String> {
        self.deferred = false;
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
        let material = material.ok_or("材质资源尚未就绪")?;
        validate_sources(material, model, self.shape)?;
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
                StaticViewLimits {
                    max_instance_bytes: 1024 * 1024,
                    max_depth_bytes: u64::from(MAX_EDGE).pow(2) * 4,
                    max_hdr_bytes: u64::from(MAX_EDGE).pow(2) * 8,
                    max_dimension: MAX_EDGE,
                },
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                device,
                renderer,
                view,
                prepared: None,
                needs_resource_update: true,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        let model = (self.shape == PreviewShape::Model)
            .then_some(model)
            .flatten();
        let unchanged = gpu.prepared.as_ref().is_some_and(|p| {
            Arc::ptr_eq(&p.material, material)
                && p.shape == self.shape
                && p.ground == self.ground
                && match (&p.model, model) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    _ => false,
                }
        });
        if !unchanged || gpu.needs_resource_update {
            let studio =
                StudioSource::new(material, model.map(Arc::as_ref), self.shape, self.ground)?;
            gpu.renderer
                .begin_streamed_models(&[studio.projection.clone()], &studio)
                .map_err(|e| e.to_string())?;
            if !gpu
                .renderer
                .diagnostics_for_shading(ShadingMode::MaterialPreview)
                .is_empty()
            {
                return Err("材质含当前预览不支持的特性".into());
            }
            gpu.needs_resource_update = false;
            gpu.prepared = Some(Prepared {
                material: material.clone(),
                model: model.cloned(),
                shape: self.shape,
                ground: self.ground,
                subject_bounds: studio.subject_bounds,
            });
        }
        let preparation = crate::preview_resource_frame::prepare(&mut gpu.renderer, frame)?;
        self.deferred = preparation.budget_deferred;
        if !preparation.ready {
            return Ok(());
        }
        if self.fit_requested {
            self.orbit
                .fit(gpu.prepared.as_ref().unwrap().subject_bounds, size)
                .map_err(|e| e.to_string())?;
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
        let dynamic = gpu
            .renderer
            .estimated_dynamic_upload_bytes(&gpu.view, None, None)
            .map_err(|e| e.to_string())?;
        if !crate::preview_resource_frame::reserve_draw(frame, dynamic)? {
            self.deferred = true;
            return Ok(());
        }
        let target = match frame.images.get(image) {
            Some(target) if target.size() == (width, height) => target.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };
        // Neutral opaque studio background. The floor is actual depth-writing model geometry;
        // lighting is the renderer's fixed two-light profile, not an author Scene or IBL.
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
                [0.028, 0.033, 0.043, 1.],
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
fn validate_sources(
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

struct StudioSource<'a> {
    material: &'a AssetResourceSnapshot,
    model_snapshot: Option<&'a AssetResourceSnapshot>,
    geometry: geometry::PreviewGeometry,
    floor: Option<geometry::PreviewGeometry>,
    neutral: Versioned<MaterialAsset>,
    projection: ModelProjection,
    subject_bounds: Option<WorldBounds>,
}
impl<'a> StudioSource<'a> {
    fn new(
        material: &'a AssetResourceSnapshot,
        model: Option<&'a AssetResourceSnapshot>,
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
                asset: material.root.asset,
                revision: Some(material.root.revision),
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
                },
                alpha: AlphaMode::Opaque,
                double_sided: true,
                textures: Vec::new(),
            },
        };
        let floor = if ground {
            // A fresh local identifier avoids collisions with user supplied node/primitive IDs.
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
            material,
            model_snapshot: model,
            geometry,
            floor,
            neutral,
            projection,
            subject_bounds,
        })
    }
}
impl SceneRenderSource for StudioSource<'_> {
    fn decoded_primitive(
        &self,
        key: &cell_3d::projection::PrimitiveKey,
    ) -> Option<Arc<VerifiedPrimitive>> {
        if let Some(value) = self.geometry.verified.get(&key.primitive).or_else(|| {
            self.floor
                .as_ref()
                .and_then(|floor| floor.verified.get(&key.primitive))
        }) {
            if self
                .geometry
                .model
                .document
                .primitive_fingerprint(&key.primitive)
                .ok()
                == Some(value.fingerprint())
            {
                return Some(value.clone());
            }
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
        self.material.prepared.mips(version, self.texture(version)?)
    }

    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        if reference.asset == self.neutral.version.asset
            && reference
                .revision
                .is_none_or(|v| v == self.neutral.version.revision)
        {
            return Some(self.neutral.version);
        }
        let version = match reference.revision {
            Some(revision) => ResourceVersion {
                asset: reference.asset,
                revision,
            },
            None => *self.material.current_versions.get(&reference.asset)?,
        };
        (self.material.materials.contains_key(&version)
            || self.material.textures.contains_key(&version))
        .then_some(version)
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        (version == self.geometry.model.version).then_some(&self.geometry.model.document)
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        if version == self.neutral.version {
            Some(&self.neutral.document)
        } else {
            self.material.materials.get(&version).map(AsRef::as_ref)
        }
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.material.textures.get(&version).map(AsRef::as_ref)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        if let Some(floor) = &self.floor {
            if floor.model.document.blocks.contains(block) {
                return Some(&floor.bytes);
            }
        }
        if !self.geometry.bytes.is_empty() && self.geometry.model.document.blocks.contains(block) {
            return Some(&self.geometry.bytes);
        }
        self.material
            .blocks
            .get(&block.blob)
            .or_else(|| self.model_snapshot.and_then(|s| s.blocks.get(&block.blob)))
            .filter(|b| b.len() as u64 == block.len)
            .map(AsRef::as_ref)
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
