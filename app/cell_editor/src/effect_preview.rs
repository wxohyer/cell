//! Window-owned composition of immutable effect resources and a sampled frame.
use cell_3d::{
    asset::*,
    effects::*,
    projection::{ResourceVersion, WorldBounds},
    runtime::TimeSample,
};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2};
use render::{effects::*, three_d::*};
use scene_editor::AssetResourceSnapshot;
use std::{collections::BTreeMap, sync::Arc};

pub(crate) struct EffectPreview {
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    pub ground: bool,
    pub white_background: bool,
    pub guides: bool,
    source: Option<Arc<AssetResourceSnapshot>>,
    program: Option<EffectProgram>,
    resources: EffectRenderResources,
    frame: EffectFrame,
    guide_frame: EffectFrame,
    guide_resources: EffectRenderResources,
    bounds: Option<WorldBounds>,
    gpu: Option<PreviewGpu>,
    deferred: bool,
}
struct PreviewGpu {
    device: Arc<wgpu::Device>,
    scene: StaticSceneRenderer,
    view: StaticSceneView,
    effects: EffectRenderer,
}
impl Default for EffectPreview {
    fn default() -> Self {
        Self {
            orbit: Default::default(),
            fit_requested: true,
            ground: true,
            white_background: false,
            guides: false,
            source: None,
            program: None,
            resources: Default::default(),
            frame: Default::default(),
            guide_frame: Default::default(),
            guide_resources: Default::default(),
            bounds: None,
            gpu: None,
            deferred: false,
        }
    }
}
impl EffectPreview {
    pub fn clear_resources(&mut self) {
        self.source = None;
        self.program = None;
        self.resources = Default::default();
        self.frame = Default::default();
        self.guide_frame = Default::default();
        self.guide_resources = Default::default();
        self.gpu = None;
    }
    pub fn surface_count(&self) -> usize {
        self.frame.surfaces.len()
    }
    pub fn is_ready(&self) -> bool {
        self.program.is_some()
    }
    pub fn is_once(&self) -> bool {
        self.program
            .as_ref()
            .is_some_and(|p| p.asset().play_mode == PlayMode::Once)
    }
    pub fn name(&self) -> &str {
        self.program
            .as_ref()
            .map_or("特效", |p| p.asset().name.as_str())
    }
    pub fn mode_label(&self) -> &str {
        if self
            .program
            .as_ref()
            .is_some_and(|p| p.asset().play_mode == PlayMode::Periodic)
        {
            "周期预热 · 教学示意"
        } else {
            "有限播放 · 教学示意"
        }
    }
    pub fn set_source(
        &mut self,
        snapshot: Arc<AssetResourceSnapshot>,
    ) -> Result<(f64, bool), String> {
        if self
            .source
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, &snapshot))
        {
            let a = self.program.as_ref().ok_or("特效尚未编译")?.asset();
            return Ok((
                f64::from(a.duration_ticks) / 120.,
                a.play_mode == PlayMode::Periodic,
            ));
        }
        let asset = snapshot
            .effects
            .get(&snapshot.root)
            .ok_or("特效描述不在授权快照中")?;
        let program = asset.compile().map_err(|e| e.to_string())?;
        let resources = build_render_resources(
            asset,
            |r| resolve(r, &snapshot.current_versions),
            |v| snapshot.textures.get(&v).map(AsRef::as_ref),
            |v| snapshot.models.get(&v).map(AsRef::as_ref),
            |b| snapshot.blocks.get(&b.blob).map(AsRef::as_ref),
            &snapshot.prepared,
        )?;
        let bounds = program_bounds(&program, &resources)?;
        let (guide_frame, guide_resources) = path_guides(asset, bounds);
        let metadata = (
            f64::from(asset.duration_ticks) / 120.,
            asset.play_mode == PlayMode::Periodic,
        );
        if self.source.as_ref().map(|s| s.root) != Some(snapshot.root) {
            self.fit_requested = true;
        }
        self.source = Some(snapshot);
        self.program = Some(program);
        self.resources = resources;
        self.bounds = bounds;
        self.guide_frame = guide_frame;
        self.guide_resources = guide_resources;
        Ok(metadata)
    }
    pub fn sample(&mut self, time: TimeSample) -> Result<usize, String> {
        let program = self.program.as_ref().ok_or("特效尚未就绪")?;
        let frame = program
            .evaluate(time, &EffectInstance::default())
            .map_err(|e| e.to_string())?;
        let count = frame.particles.len();
        self.frame = frame;
        Ok(count)
    }
    pub(crate) fn suspend_gpu_preparation(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.effects.cancel_pending_uploads();
        }
        self.deferred = false;
    }
    pub(crate) fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        eui_winit::FrameDemand {
            cpu_preparation_pending: self
                .gpu
                .as_ref()
                .is_some_and(|gpu| gpu.effects.cpu_preparation_pending()),
            budget_deferred: self.deferred
                || self
                    .gpu
                    .as_ref()
                    .is_some_and(|gpu| gpu.effects.budget_deferred()),
            ..Default::default()
        }
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
    ) -> Result<(), String> {
        self.deferred = false;
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        if self.fit_requested {
            self.orbit
                .fit(self.bounds, size)
                .map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        let device = frame.context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|g| !Arc::ptr_eq(&g.device, &device))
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
            let Some(scene) = StaticSceneRenderer::with_consumer_and_frame_budget(
                frame.context,
                StaticSceneLimits::default(),
                consumer,
                frame.resources,
            )
            .map_err(|e| e.to_string())?
            else {
                self.deferred = true;
                return Ok(());
            };
            let view = StaticSceneView::try_new(&scene, StaticViewLimits::default())
                .map_err(|e| e.to_string())?;
            let effects = EffectRenderer::with_consumer(
                frame.context.device_resources().clone(),
                EffectRenderLimits::default(),
                scene.consumer().clone(),
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some(PreviewGpu {
                device,
                scene,
                view,
                effects,
            });
        }
        let gpu = self.gpu.as_mut().unwrap();
        let raw = size * frame.scale_factor;
        let down = (2048. / raw.x.max(raw.y).max(1.)).min(1.);
        let width = (raw.x * down).ceil().clamp(1., 2048.) as u32;
        let height = (raw.y * down).ceil().clamp(1., 2048.) as u32;
        let camera = self
            .orbit
            .camera(Vec2::new(width as f32, height as f32))
            .map_err(|e| e.to_string())?;
        let basis = self.orbit.basis();
        let mut inputs = vec![EffectRenderInput {
            instance_id: 0,
            frame: &self.frame,
            resources: &self.resources,
        }];
        if self.guides {
            inputs.push(EffectRenderInput {
                instance_id: u64::MAX,
                frame: &self.guide_frame,
                resources: &self.guide_resources,
            });
        }
        let environment = self.ground.then(|| {
            let mut e = StaticEnvironment::editor(size, self.orbit.distance());
            e.sky = false;
            e
        });
        let dynamic = gpu
            .scene
            .estimated_dynamic_upload_bytes(&gpu.view, environment.as_ref(), None)
            .map_err(|e| e.to_string())?;
        if !crate::preview_resource_frame::reserve_draw(frame, dynamic)? {
            self.deferred = true;
            return Ok(());
        }
        let Some(prepared) = gpu
            .effects
            .prepare_managed_with_budget(
                &inputs,
                EffectCamera {
                    scene: camera,
                    right: basis.right,
                    up: basis.up,
                },
                frame.resources,
            )
            .map_err(|e| e.to_string())?
        else {
            return Ok(());
        };
        let target = match frame.images.get(image) {
            Some(t) if t.size() == (width, height) => t.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };

        let clear = if self.white_background {
            [0.9, 0.9, 0.9, 1.]
        } else {
            [0.018, 0.021, 0.028, 1.]
        };
        prepared.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.scene.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        let result = gpu
            .scene
            .encode_with_linear_overlay(
                &mut gpu.view,
                frame.encoder,
                &target,
                camera,
                clear,
                environment.as_ref(),
                |pass| gpu.effects.encode(&prepared, pass),
            )
            .map_err(|e| e.to_string());
        gpu.scene.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        gpu.view.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        result
    }
}
pub(crate) fn resolve(
    reference: &AssetRef,
    current: &BTreeMap<db::AssetId, ResourceVersion>,
) -> Option<ResourceVersion> {
    reference
        .revision
        .map(|revision| ResourceVersion {
            asset: reference.asset,
            revision,
        })
        .or_else(|| current.get(&reference.asset).copied())
}
/// CPU decode only, using the already authorized snapshot; no runtime source paths or writes.
pub(crate) fn build_render_resources<'a>(
    asset: &EffectAsset,
    version: impl Fn(&AssetRef) -> Option<ResourceVersion>,
    texture: impl Fn(ResourceVersion) -> Option<&'a TextureAsset>,
    model: impl Fn(ResourceVersion) -> Option<&'a ModelAsset>,
    block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    prepared: &editor_resources::PreparedResources,
) -> Result<EffectRenderResources, String> {
    let mut result = EffectRenderResources::default();
    let mut decoded = BTreeMap::<ResourceVersion, Arc<DecodedTextureMip>>::new();
    let mut texture_bytes = 0u64;
    for resource in &asset.resources {
        let EffectResourceSource::Asset(reference) = &resource.source else {
            return Err("未解析的特效资源别名".into());
        };
        let v = version(reference).ok_or("特效依赖版本未解析")?;
        if resource.kind == ResourceKind::Texture {
            let value = if let Some(value) = decoded.get(&v) {
                value.clone()
            } else {
                let source = texture(v).ok_or("特效贴图缺失")?;
                let base = source.mips.first().ok_or("特效贴图没有像素")?;
                if base.width > 2048 || base.height > 2048 {
                    return Err("特效贴图边长超过2048".into());
                }
                let value = if let Some(shared) = prepared.mips(v, source) {
                    shared.first().ok_or("共享贴图没有mip")?.clone()
                } else {
                    Arc::new(
                        source
                            .decode_mip(0, 64 * 1024 * 1024 - texture_bytes, &block)
                            .map_err(|e| e.to_string())?,
                    )
                };
                if value.rgba8.len() as u64 > 64 * 1024 * 1024 - texture_bytes {
                    return Err("特效贴图超过CPU工作集预算".into());
                }
                texture_bytes += value.rgba8.len() as u64;
                decoded.insert(v, value.clone());
                value
            };
            if let Some(shared) = texture(v).and_then(|source| prepared.mips(v, source)) {
                result
                    .verified_textures
                    .insert(resource.id.clone(), shared.clone());
            }
            result.textures.insert(resource.id.clone(), value);
        }
    }
    let mut geometry_bytes = 0u64;
    let mut triangles = 0usize;
    for surface in &asset.surfaces {
        if let SurfaceGeometry::ModelPrimitive {
            model: model_id,
            node,
            primitive,
        } = &surface.geometry
        {
            let key = EffectPrimitiveKey {
                model: model_id.clone(),
                node: node.clone(),
                primitive: primitive.clone(),
            };
            if result.primitives.contains_key(&key) {
                continue;
            }
            let resource = asset
                .resources
                .iter()
                .find(|r| r.id == *model_id)
                .ok_or("特效代理模型未声明")?;
            let EffectResourceSource::Asset(reference) = &resource.source else {
                return Err("代理模型别名未解析".into());
            };
            let version = version(reference).ok_or("代理模型版本未解析")?;
            let source = model(version).ok_or("代理模型缺失")?;
            let owner = source
                .nodes
                .iter()
                .find(|n| n.id == *node)
                .ok_or("代理节点不属于该模型")?;
            let mesh = source
                .meshes
                .iter()
                .find(|m| Some(&m.id) == owner.mesh.as_ref())
                .ok_or("代理节点没有Mesh")?;
            if !mesh.primitives.iter().any(|p| p.id == *primitive) {
                return Err("代理Primitive不属于该节点".into());
            }
            let value = if let Some(shared) = prepared.primitive(
                &cell_3d::projection::PrimitiveKey {
                    model: version,
                    primitive: primitive.clone(),
                },
                source,
            ) {
                if source
                    .primitive_output_bytes(primitive)
                    .map_err(|e| e.to_string())?
                    > 8 * 1024 * 1024 - geometry_bytes
                {
                    return Err("特效几何超过CPU工作集预算".into());
                }
                result
                    .verified_primitives
                    .insert(key.clone(), shared.clone());
                shared.decoded_arc()
            } else {
                Arc::new(
                    source
                        .decode_primitive(primitive, 8 * 1024 * 1024 - geometry_bytes, &block)
                        .map_err(|e| e.to_string())?,
                )
            };
            if value.joints.is_some() || value.weights.is_some() || value.texcoords.is_empty() {
                return Err("特效代理仅支持有UV0的静态几何".into());
            }
            triangles += value.indices.len() / 3;
            if triangles > 20_000 {
                return Err("特效代理三角形超过20000".into());
            }
            geometry_bytes += value.positions.len() as u64 * 20 + value.indices.len() as u64 * 4;
            if geometry_bytes > 8 * 1024 * 1024 {
                return Err("特效代理超过8MiB".into());
            }
            result.primitives.insert(key, value);
        }
    }
    Ok(result)
}
fn include(bounds: &mut Option<WorldBounds>, p: [f64; 3], radius: f64) {
    let value = bounds.get_or_insert(WorldBounds { min: p, max: p });
    for i in 0..3 {
        value.min[i] = value.min[i].min(p[i] - radius);
        value.max[i] = value.max[i].max(p[i] + radius);
    }
}
pub(crate) fn program_bounds(
    program: &EffectProgram,
    resources: &EffectRenderResources,
) -> Result<Option<WorldBounds>, String> {
    program_bounds_instance(program, resources, &EffectInstance::default())
}
pub(crate) fn program_bounds_instance(
    program: &EffectProgram,
    resources: &EffectRenderResources,
    instance: &EffectInstance,
) -> Result<Option<WorldBounds>, String> {
    let a = program.asset();
    let mut times = Vec::new();
    for k in 0..=16 {
        times.push(f64::from(a.duration_ticks) * k as f64 / 16.);
    }
    for e in &a.emitters {
        times.push(f64::from(e.window[0]) + f64::from(e.lifetime_ticks[1]) / 2.);
        for b in &e.bursts {
            times.push(f64::from(b.tick) + 1.);
            times.push(f64::from(b.tick) + f64::from(e.lifetime_ticks[1]) / 2.);
        }
    }
    for s in &a.surfaces {
        times.push(f64::from(s.window[0]));
        times.push(f64::from(s.window[0]) + 0.5 * f64::from(s.window[1] - s.window[0]));
        for k in &s.scale_over_phase {
            times.push(f64::from(s.window[0]) + k.u * f64::from(s.window[1] - s.window[0]));
        }
    }
    let mut bounds = None;
    for t in times {
        let f = program
            .evaluate(
                TimeSample::from_ticks(t, 0).map_err(|e| e.to_string())?,
                instance,
            )
            .map_err(|e| e.to_string())?;
        for p in f.particles {
            include(&mut bounds, p.position, p.size * 0.5);
        }
        for s in f.surfaces {
            let points: Vec<[f64; 3]> = match &s.geometry {
                SurfaceGeometry::Quad { size } => vec![
                    [-size[0] / 2., -size[1] / 2., 0.],
                    [size[0] / 2., size[1] / 2., 0.],
                    [-size[0] / 2., size[1] / 2., 0.],
                    [size[0] / 2., -size[1] / 2., 0.],
                ],
                SurfaceGeometry::CylinderShell {
                    radius,
                    height,
                    pivot,
                    ..
                } => {
                    let top = match pivot {
                        CylinderPivot::Center => height / 2.,
                        CylinderPivot::Top => 0.,
                        CylinderPivot::Bottom => *height,
                    };
                    let mut p = Vec::new();
                    for x in [-*radius, *radius] {
                        for y in [top - height, top] {
                            for z in [-*radius, *radius] {
                                p.push([x, y, z]);
                            }
                        }
                    }
                    p
                }
                SurfaceGeometry::ModelPrimitive {
                    model,
                    node,
                    primitive,
                } => resources
                    .primitives
                    .get(&EffectPrimitiveKey {
                        model: model.clone(),
                        node: node.clone(),
                        primitive: primitive.clone(),
                    })
                    .map(|p| p.positions.iter().map(|p| p.map(f64::from)).collect())
                    .unwrap_or_default(),
            };
            for p in points {
                include(&mut bounds, transform_point(s.transform, p), 0.);
            }
        }
    }
    Ok(bounds)
}
fn path_guides(
    asset: &EffectAsset,
    bounds: Option<WorldBounds>,
) -> (EffectFrame, EffectRenderResources) {
    let id = LocalId::new("guide").unwrap();
    let mut resources = EffectRenderResources::default();
    resources.textures.insert(
        id.clone(),
        Arc::new(DecodedTextureMip {
            width: 1,
            height: 1,
            rgba8: vec![255; 4],
        }),
    );
    let size = bounds
        .map_or(0.001, |b| {
            ((0..3).map(|i| (b.max[i] - b.min[i]).powi(2)).sum::<f64>()).sqrt() * 0.003
        })
        .max(0.0001);
    let mut frame = EffectFrame::default();
    for e in &asset.emitters {
        if let Motion::Path { path, .. } = &e.motion {
            if let Some(p) = asset.paths.iter().find(|p| p.id == *path) {
                let anchor = asset.anchors.iter().find(|a| a.id == e.anchor).unwrap();
                let matrix = matrix_mul(anchor.preview_transform.matrix(), e.transform.matrix());
                for segment in &p.segments {
                    for k in 0..=8 {
                        let t = k as f64 / 8.;
                        let q = 1. - t;
                        let p = std::array::from_fn(|i| {
                            q * q * q * segment[0][i]
                                + 3. * q * q * t * segment[1][i]
                                + 3. * q * t * t * segment[2][i]
                                + t * t * t * segment[3][i]
                        });
                        frame.particles.push(ParticleDraw {
                            id: ParticleId {
                                emitter: id.clone(),
                                cycle: 0,
                                kind: 0,
                                index: frame.particles.len() as u32,
                            },
                            position: transform_point(matrix, p),
                            size,
                            color: [0.4, 0.9, 0.7, 0.75],
                            output: EvaluatedOutput {
                                texture: id.clone(),
                                blend: BlendMode::Alpha,
                                intensity: 1.,
                                uv: Default::default(),
                                time_seconds: 0.,
                                frame: None,
                            },
                        });
                    }
                }
            }
        }
    }
    (frame, resources)
}
#[cfg(test)]
#[path = "effect_preview_tests.rs"]
mod tests;
