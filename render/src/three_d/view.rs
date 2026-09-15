use super::lighting::{CAMERA_BYTES, Instance, camera_uniform};
use super::scene::{SkinVertex, Vertex};
use super::*;
use cell_3d::projection::PrimitiveKey;
use std::{collections::BTreeMap, sync::Arc};
use wgpu::util::DeviceExt;

/// Column-major right-handed view/projection with WebGPU NDC depth 0..1. World positions are
/// made relative to `origin` in f64 before conversion. `forward` supplies transparent sort depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticCamera {
    pub view_projection: [[f32; 4]; 4],
    pub origin: [f64; 3],
    pub forward: [f64; 3],
}
impl StaticCamera {
    fn validate(self) -> Result<(), StaticRenderError> {
        let len2: f64 = self.forward.iter().map(|v| v * v).sum();
        if !self.view_projection.iter().flatten().all(|v| v.is_finite())
            || !self.origin.iter().all(|v| v.is_finite())
            || !len2.is_finite()
            || (len2 - 1.).abs() > 1e-6
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StaticViewLimits {
    pub max_instance_bytes: u64,
    pub max_depth_bytes: u64,
    pub max_hdr_bytes: u64,
    pub max_dimension: u32,
}
impl Default for StaticViewLimits {
    fn default() -> Self {
        Self {
            max_instance_bytes: 16 * 1024 * 1024,
            max_depth_bytes: 128 * 1024 * 1024,
            max_hdr_bytes: 256 * 1024 * 1024,
            max_dimension: 8192,
        }
    }
}
/// Submitted counts, not visibility or GPU timings. Color target is owned/charged by its registry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticViewStats {
    pub instances: usize,
    pub draw_calls: usize,
    pub triangles: u64,
    pub instance_bytes: u64,
    pub depth_bytes: u64,
    pub instance_upload_bytes: u64,
    pub camera_upload_bytes: u64,
    pub environment_draw_calls: usize,
    pub environment_upload_bytes: u64,
    pub gizmo_draw_calls: usize,
    pub gizmo_triangles: u64,
    pub gizmo_bytes: u64,
    pub gizmo_upload_bytes: u64,
    pub hdr_bytes: u64,
    pub display_draw_calls: usize,
    pub highlight_draw_calls: usize,
    pub highlight_bytes: u64,
}

pub struct StaticSceneView {
    device: Arc<wgpu::Device>,
    limits: StaticViewLimits,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    environment_uniform: wgpu::Buffer,
    environment_binding: wgpu::BindGroup,
    instances: Option<wgpu::Buffer>,
    instance_capacity: u64,
    gizmo_vertices: Option<wgpu::Buffer>,
    gizmo_capacity: u64,
    depth: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    hdr: Option<(
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::BindGroup,
        (u32, u32),
    )>,
    outline: Option<super::outline::OutlineTargets>,
    shading: ShadingSettings,
    pub(super) scene_lights_enabled: bool,
    studio: Option<StudioEnvironment>,
    preview_light_intensity: f32,
    stats: StaticViewStats,
}
impl StaticSceneView {
    pub fn new(renderer: &StaticSceneRenderer, limits: StaticViewLimits) -> Self {
        let device = Arc::clone(&renderer.device);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.three_d.view.camera"),
            size: CAMERA_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group =
            renderer
                .builtins
                .black_studio
                .binding(&device, &renderer.view_layout, &uniform);
        let environment_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.three_d.view.environment"),
            size: super::environment::UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let environment_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.view.environment-binding"),
            layout: &renderer.environment_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: environment_uniform.as_entire_binding(),
            }],
        });
        Self {
            device,
            limits,
            uniform,
            bind_group,
            environment_uniform,
            environment_binding,
            instances: None,
            instance_capacity: 0,
            gizmo_vertices: None,
            gizmo_capacity: 0,
            depth: None,
            hdr: None,
            outline: None,
            shading: ShadingSettings::default(),
            scene_lights_enabled: true,
            studio: None,
            preview_light_intensity: 1.,
            stats: StaticViewStats::default(),
        }
    }
    pub fn stats(&self) -> StaticViewStats {
        self.stats
    }
    pub fn set_shading(&mut self, settings: ShadingSettings) {
        self.shading = settings;
    }
    pub fn shading(&self) -> ShadingSettings {
        self.shading
    }
    pub fn studio_environment(&self) -> Option<StudioEnvironment> {
        self.studio
    }
    /// Scale only the MaterialPreview profile's fixed pair of lights; zero disables them.
    /// Scene-projected author lights remain unchanged.
    pub fn set_preview_light_intensity(&mut self, intensity: f32) -> Result<(), StaticRenderError> {
        if !intensity.is_finite() || !(0. ..=16.).contains(&intensity) {
            return Err(StaticRenderError::NonFinite);
        }
        self.preview_light_intensity = intensity;
        Ok(())
    }
    pub fn preview_light_intensity(&self) -> f32 {
        self.preview_light_intensity
    }
    /// Linear premultiplied Rgba16Float output before exposure/display, for diagnostics/readback.
    pub fn linear_color(&self) -> Option<&wgpu::Texture> {
        self.hdr.as_ref().map(|v| &v.0)
    }
    /// Release hidden-view targets and instances; the small camera binding remains reusable.
    pub fn release_targets(&mut self) {
        self.instances = None;
        self.instance_capacity = 0;
        self.gizmo_vertices = None;
        self.gizmo_capacity = 0;
        self.depth = None;
        self.hdr = None;
        self.outline = None;
        self.stats = StaticViewStats::default();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BatchKey {
    geometry: PrimitiveKey,
    material: Option<ResourceVersion>,
    pipeline: usize,
    skin: usize,
    highlight: Option<SceneHighlight>,
}
struct Batch {
    key: BatchKey,
    start: u32,
    count: u32,
}

impl StaticSceneRenderer {
    /// Explicitly opt a view into the built-in HDR studio. Validation precedes mutation; images
    /// are generated/uploaded once per device and shared by all its views. None restores the
    /// original ambient term and does not affect the separate editor grid/sky settings.
    pub fn set_studio_environment(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
    ) -> Result<(), StaticRenderError> {
        if !Arc::ptr_eq(&self.device, &view.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if let Some(settings) = settings {
            settings.validate()?;
        }
        if view.studio == settings {
            return Ok(());
        }
        if view.studio.is_some() != settings.is_some() {
            view.bind_group = if settings.is_some() {
                self.studio_textures()?
                    .binding(&self.device, &self.view_layout, &view.uniform)
            } else {
                self.builtins
                    .black_studio
                    .binding(&self.device, &self.view_layout, &view.uniform)
            };
        }
        view.studio = settings;
        Ok(())
    }
    /// Logical resident studio texels; excludes the always-bound 96-byte black fallback,
    /// driver allocation overhead and upload staging. CPU packed texels share one process cache.
    pub fn studio_environment_bytes(&self) -> u64 {
        if self.auxiliary.studio.stats().resources != 0 {
            super::studio_environment::IMAGE_BYTES
        } else {
            0
        }
    }
    /// Encodes preview production before UI composition. Each encoded call copies its camera and
    /// instances in encoder order, so two views (or two calls on one view) cannot overwrite an
    /// earlier pass through queue writes. The caller submits this encoder on the context queue.
    pub fn encode(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            target,
            camera,
            clear,
            None,
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
        )
    }

    /// Editor sky and guide grid. Sky precedes opaque/masked models; reference lines then
    /// depth-test without writing depth, followed by the existing sorted transparent draws.
    /// The grid does not hide underground objects. Intersecting blended objects retain the
    /// static preview's approximate transparency ordering; this is not an OIT renderer.
    pub fn encode_with_environment(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: &StaticEnvironment,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            target,
            camera,
            clear,
            Some(environment),
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
        )
    }

    /// Appends one host-owned linear-color pass after scene geometry and before display mapping.
    ///
    /// The callback receives a pass that loads the existing single-sample `Rgba16Float` color
    /// and reads, but cannot write, the existing `Depth32Float` depth. Its pipelines must match
    /// those formats and disable depth writes. Output is linear premultiplied color; transparent
    /// producers normally use premultiplied alpha blending and `LessEqual` depth comparison.
    /// Use the same camera and target size for producer preparation as this scene encoding.
    ///
    /// Finish fallible producer validation/preparation before calling this method. The callback
    /// runs exactly once after scene validation succeeds and must only encode prepared resources;
    /// it has no rollback contract. Existing blended meshes have already been drawn, so this
    /// supports opaque/masked mesh occlusion, not globally sorted intersecting transparency.
    /// Producer draws/resources are not included in `StaticViewStats` and remain host-owned.
    pub fn encode_with_linear_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: Option<&StaticEnvironment>,
        overlay: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            target,
            camera,
            clear,
            environment,
            None,
            Some(overlay),
        )
    }

    /// Editor interaction feedback and a prepared linear effect overlay in the same scene frame.
    /// The effect pass shares opaque/masked depth and precedes display mapping; the existing
    /// editor outline/gizmo stages retain their normal order. Preparation must finish first.
    pub fn encode_with_editor_and_linear_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: &StaticEnvironment,
        editor: &StaticEditorOverlay<'_>,
        overlay: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            target,
            camera,
            clear,
            Some(environment),
            Some(editor),
            Some(overlay),
        )
    }

    /// One-frame author-independent transform overrides and always-visible screen gizmos.
    /// Overrides affect model matrices, mirror winding and transparent sorting together.
    /// No resource snapshot/cache is changed; the next encode without overrides restores it.
    pub fn encode_with_editor_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: &StaticEnvironment,
        overlay: &StaticEditorOverlay<'_>,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            view,
            encoder,
            target,
            camera,
            clear,
            Some(environment),
            Some(overlay),
            None::<fn(&mut wgpu::RenderPass<'_>)>,
        )
    }

    fn encode_internal(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: Option<&StaticEnvironment>,
        overlay: Option<&StaticEditorOverlay<'_>>,
        linear_overlay: Option<impl FnOnce(&mut wgpu::RenderPass<'_>)>,
    ) -> Result<(), StaticRenderError> {
        if !Arc::ptr_eq(&self.device, &view.device) || !target.belongs_to(&self.device) {
            return Err(StaticRenderError::WrongDevice);
        }
        if target.format() != wgpu::TextureFormat::Rgba8UnormSrgb {
            return Err(StaticRenderError::TargetFormat);
        }
        let required = match view.shading.mode {
            ShadingMode::FlatColor => cell_3d::display::ResourceDemand::FLAT,
            ShadingMode::BaseColor => cell_3d::display::ResourceDemand {
                pbr_maps: false,
                ..cell_3d::display::ResourceDemand::FULL
            },
            _ => cell_3d::display::ResourceDemand::FULL,
        };
        if !self.prepared_demand.covers(required) {
            return Err(StaticRenderError::Missing(
                "view requires unprepared visual payloads",
            ));
        }
        camera.validate()?;
        let camera_data = camera_uniform(
            camera,
            view.shading,
            if view.scene_lights_enabled {
                &self.lights
            } else {
                &[]
            },
            view.studio,
            view.preview_light_intensity,
        )?;
        if !clear
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
        {
            return Err(StaticRenderError::NonFinite);
        }
        let (width, height) = target.size();
        let environment_data = environment
            .map(|settings| settings.prepare(camera, (width, height)))
            .transpose()?;
        let gizmo = overlay
            .and_then(|overlay| overlay.gizmo)
            .map(|mesh| {
                mesh.prepare(
                    environment
                        .expect("editor overlay requires environment")
                        .logical_size,
                )
            })
            .transpose()?
            .unwrap_or_default();
        let gizmo_bytes = gizmo.len() as u64 * std::mem::size_of::<GizmoVertex>() as u64;
        if gizmo_bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("gizmo buffer"));
        }
        if let Some(overlay) = overlay {
            if overlay.transforms.len() > self.draws.len() {
                return Err(StaticRenderError::Missing("editor transform draw identity"));
            }
            let mut remaining: std::collections::BTreeSet<_> = overlay.transforms.keys().collect();
            for (draw, _, _) in &self.draws {
                if let Some(id) = &draw.scene_id {
                    remaining.remove(id);
                }
            }
            if !remaining.is_empty() {
                return Err(StaticRenderError::Missing("editor transform draw identity"));
            }
            for world in overlay.transforms.values() {
                if !world.is_finite() || !world.determinant().is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
            }
        }
        let highlights = overlay.and_then(|o| o.highlights).filter(|h| !h.is_empty());
        if let Some(highlights) = highlights {
            if highlights.len() > self.draws.len() {
                return Err(StaticRenderError::Missing("highlight draw identity"));
            }
            let mut remaining: std::collections::BTreeSet<_> = highlights.keys().collect();
            for (draw, _, _) in &self.draws {
                if let Some(id) = &draw.scene_id {
                    remaining.remove(id);
                }
            }
            if !remaining.is_empty() {
                return Err(StaticRenderError::Missing("highlight draw identity"));
            }
        }
        let depth_bytes = u64::from(width) * u64::from(height) * 4;
        let instance_bytes = self.draws.len() as u64 * std::mem::size_of::<Instance>() as u64;
        if width > view.limits.max_dimension
            || height > view.limits.max_dimension
            || depth_bytes > view.limits.max_depth_bytes
            || u64::from(width) * u64::from(height) * if highlights.is_some() { 16 } else { 8 }
                > view.limits.max_hdr_bytes
        {
            return Err(StaticRenderError::Budget("view depth"));
        }
        if instance_bytes > view.limits.max_instance_bytes
            || instance_bytes > self.device.limits().max_buffer_size
        {
            return Err(StaticRenderError::Budget("view instances"));
        }
        let mut opaque: BTreeMap<BatchKey, Vec<Instance>> = BTreeMap::new();
        let mut transparent = Vec::new();
        let mut palettes = BTreeMap::<usize, &super::scene::SkinPalette>::new();
        let mut palette_ids = BTreeMap::<usize, usize>::new();
        palettes.insert(0, &self.identity_skin);
        for (draw, material_key, skin) in &self.draws {
            let material = &self.materials[material_key];
            let world = draw
                .scene_id
                .as_ref()
                .and_then(|id| overlay.and_then(|overlay| overlay.transforms.get(id)))
                .unwrap_or(&draw.world);
            let matrix = Instance::new(*world, camera.origin)?;
            let mirror = world.determinant() < 0.;
            let skin_id = if Arc::ptr_eq(skin, &self.identity_skin) {
                0
            } else {
                let next = palette_ids.len() + 1;
                let id = *palette_ids
                    .entry(Arc::as_ptr(skin) as usize)
                    .or_insert(next);
                palettes.entry(id).or_insert(skin.as_ref());
                id
            };
            let pipeline = pipeline_index(material.blend, material.double_sided, mirror);
            let key = BatchKey {
                geometry: draw.geometry.clone(),
                material: *material_key,
                pipeline,
                skin: skin_id,
                highlight: draw
                    .scene_id
                    .as_ref()
                    .and_then(|id| overlay.and_then(|o| o.highlights).and_then(|h| h.get(id)))
                    .copied(),
            };
            if material.blend {
                // Rebase translation before adding the local center, matching GPU conversion.
                // At a huge world origin, (translation + local) - origin loses local precision.
                let center = world.transform_vector(self.geometries[&draw.geometry].center);
                let translation = world.columns()[3];
                let depth: f64 = (0..3)
                    .map(|i| (center[i] + (translation[i] - camera.origin[i])) * camera.forward[i])
                    .sum();
                if !depth.is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
                transparent.push((depth, key, matrix));
            } else {
                opaque.entry(key).or_default().push(matrix);
            }
        }
        // Stable far-to-near order. Intersecting transparent geometry needs a later OIT profile.
        transparent.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut matrices = Vec::with_capacity(self.draws.len());
        let mut batches = Vec::new();
        for (key, instances) in opaque {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: instances.len() as u32,
            });
            matrices.extend(instances);
        }
        let opaque_batches = batches.len();
        for (_, key, matrix) in transparent {
            batches.push(Batch {
                key,
                start: matrices.len() as u32,
                count: 1,
            });
            matrices.push(matrix);
        }
        // A stale or culled selection does not need mask/filter/composition pipelines.
        let highlights =
            highlights.filter(|_| batches.iter().any(|batch| batch.key.highlight.is_some()));
        // All fallible input checks precede changes to view resources or encoder contents.
        let tonemap = self.auxiliary_pipeline(5, 0)?;
        let studio_background = view
            .studio
            .is_some_and(|v| v.background)
            .then(|| self.auxiliary_pipeline(7, 0))
            .transpose()?;
        let sky_pipeline = (studio_background.is_none() && environment.is_some_and(|v| v.sky))
            .then(|| self.auxiliary_pipeline(6, 0))
            .transpose()?;
        let grid_pipeline = environment
            .is_some_and(|v| v.grid)
            .then(|| self.auxiliary_pipeline(6, 1))
            .transpose()?;
        let gizmo_pipeline = (gizmo_bytes > 0)
            .then(|| self.auxiliary_pipeline(8, 0))
            .transpose()?;
        let outline_renderer = highlights
            .is_some()
            .then(|| self.outline_renderer())
            .transpose()?;
        let mut pipelines = std::collections::BTreeMap::new();
        for batch in &batches {
            let index = batch.key.pipeline;
            if let std::collections::btree_map::Entry::Vacant(slot) = pipelines.entry((2, index)) {
                slot.insert(self.auxiliary_pipeline(2, index)?);
            }
            if let Some(highlight) = batch.key.highlight {
                let family = match highlight {
                    SceneHighlight::Selected => 3,
                    SceneHighlight::Hovered => 4,
                };
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    pipelines.entry((family, index))
                {
                    slot.insert(self.auxiliary_pipeline(family, index)?);
                }
            }
        }
        if highlights.is_some() {
            if view
                .outline
                .as_ref()
                .is_none_or(|v| v.size != (width, height))
            {
                view.outline = Some(
                    outline_renderer
                        .as_ref()
                        .unwrap()
                        .targets(&self.device, (width, height)),
                );
            }
        } else if view
            .outline
            .as_ref()
            .is_some_and(|v| v.size != (width, height))
        {
            view.outline = None;
        }
        if view.hdr.as_ref().is_none_or(|v| v.3 != (width, height)) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.linear-hdr"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let hdr_view = texture.create_view(&Default::default());
            let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.three_d.hdr.binding"),
                layout: &self.hdr_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&hdr_view),
                }],
            });
            view.hdr = Some((texture, hdr_view, binding, (width, height)));
        }
        if gizmo_bytes > view.gizmo_capacity {
            view.gizmo_vertices = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.gizmo.vertices"),
                size: gizmo_bytes,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            view.gizmo_capacity = gizmo_bytes;
        }
        if view
            .depth
            .as_ref()
            .is_none_or(|(_, _, size)| *size != (width, height))
        {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.view.depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let depth_view = texture.create_view(&Default::default());
            view.depth = Some((texture, depth_view, (width, height)));
        }
        if instance_bytes > view.instance_capacity {
            view.instances = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.view.instances"),
                size: instance_bytes,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            view.instance_capacity = instance_bytes;
        }
        let camera_copy = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.camera.upload"),
                contents: bytemuck::bytes_of(&camera_data),
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        encoder.copy_buffer_to_buffer(&camera_copy, 0, &view.uniform, 0, CAMERA_BYTES);
        if gizmo_bytes > 0 {
            let upload = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("render.three_d.gizmo.upload"),
                    contents: bytemuck::cast_slice(&gizmo),
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            encoder.copy_buffer_to_buffer(
                &upload,
                0,
                view.gizmo_vertices.as_ref().unwrap(),
                0,
                gizmo_bytes,
            );
        }
        if let Some(data) = environment_data {
            let upload = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("render.three_d.environment.upload"),
                    contents: bytemuck::bytes_of(&data),
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            encoder.copy_buffer_to_buffer(
                &upload,
                0,
                &view.environment_uniform,
                0,
                super::environment::UNIFORM_BYTES,
            );
        }
        if instance_bytes > 0 {
            let instances_copy =
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("render.three_d.instances.upload"),
                        contents: bytemuck::cast_slice(&matrices),
                        usage: wgpu::BufferUsages::COPY_SRC,
                    });
            encoder.copy_buffer_to_buffer(
                &instances_copy,
                0,
                view.instances.as_ref().unwrap(),
                0,
                instance_bytes,
            );
        }
        let mut stats = StaticViewStats {
            instances: matrices.len(),
            draw_calls: batches.len(),
            instance_bytes: view.instance_capacity,
            depth_bytes,
            instance_upload_bytes: instance_bytes,
            camera_upload_bytes: CAMERA_BYTES,
            hdr_bytes: u64::from(width) * u64::from(height) * 8,
            display_draw_calls: 1,
            environment_upload_bytes: environment.map_or(0, |_| super::environment::UNIFORM_BYTES),
            gizmo_bytes: view.gizmo_capacity,
            gizmo_upload_bytes: gizmo_bytes,
            ..Default::default()
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render.three_d.linear-hdr-scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view.hdr.as_ref().unwrap().1,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear[0] * clear[3],
                        g: clear[1] * clear[3],
                        b: clear[2] * clear[3],
                        a: clear[3],
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &view.depth.as_ref().unwrap().1,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if view.studio.is_some_and(|settings| settings.background) {
            pass.set_pipeline(&studio_background.as_ref().unwrap().0);
            pass.set_bind_group(0, &view.bind_group, &[]);
            pass.draw(0..3, 0..1);
            stats.environment_draw_calls += 1;
        } else if environment.is_some_and(|settings| settings.sky) {
            pass.set_pipeline(&sky_pipeline.as_ref().unwrap().0);
            pass.set_bind_group(0, &view.environment_binding, &[]);
            pass.draw(0..3, 0..1);
            stats.environment_draw_calls += 1;
        }
        if !batches.is_empty() {
            pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
        }
        // Insert reference lines between opaque and transparent, including an empty scene.
        for index in 0..=batches.len() {
            if index == opaque_batches && environment.is_some_and(|settings| settings.grid) {
                pass.set_pipeline(&grid_pipeline.as_ref().unwrap().0);
                pass.set_bind_group(0, &view.environment_binding, &[]);
                pass.draw(0..3, 0..1);
                stats.environment_draw_calls += 1;
            }
            let Some(batch) = batches.get(index) else {
                break;
            };
            let geometry = &self.geometries[&batch.key.geometry];
            pass.set_pipeline(&pipelines[&(2, batch.key.pipeline)].0);
            pass.set_bind_group(0, &view.bind_group, &[]);
            pass.set_bind_group(1, &self.materials[&batch.key.material].bind_group, &[]);
            pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
            pass.set_vertex_buffer(0, geometry.vertices.slice(..));
            pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
            pass.draw_indexed(
                0..geometry.index_count,
                0,
                batch.start..batch.start + batch.count,
            );
            stats.triangles += u64::from(geometry.index_count / 3) * u64::from(batch.count);
        }
        drop(pass);
        if let Some(encode_overlay) = linear_overlay {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.three_d.external-linear-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view.hdr.as_ref().unwrap().1,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view.depth.as_ref().unwrap().1,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            encode_overlay(&mut pass);
        }
        if let Some(outline) = view.outline.as_ref().filter(|_| highlights.is_some()) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene.outline.geometry-mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &outline.mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view.depth.as_ref().unwrap().1,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_vertex_buffer(1, view.instances.as_ref().unwrap().slice(..));
            for batch in &batches {
                let family = match batch.key.highlight {
                    Some(SceneHighlight::Selected) => 3,
                    Some(SceneHighlight::Hovered) => 4,
                    None => continue,
                };
                let geometry = &self.geometries[&batch.key.geometry];
                pass.set_pipeline(&pipelines[&(family, batch.key.pipeline)].0);
                pass.set_bind_group(0, &view.bind_group, &[]);
                pass.set_bind_group(1, &self.materials[&batch.key.material].bind_group, &[]);
                pass.set_bind_group(2, &palettes[&batch.key.skin].bind_group, &[]);
                pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(
                    0..geometry.index_count,
                    0,
                    batch.start..batch.start + batch.count,
                );
                stats.highlight_draw_calls += 1;
            }
            drop(pass);
            outline_renderer.as_ref().unwrap().filter(
                &self.device,
                encoder,
                outline,
                environment.unwrap().logical_size,
            );
            stats.highlight_draw_calls += 2;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render.three_d.display-and-editor-overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&tonemap.0);
        pass.set_bind_group(0, &view.bind_group, &[]);
        pass.set_bind_group(1, &view.hdr.as_ref().unwrap().2, &[]);
        pass.draw(0..3, 0..1);
        if let Some(outline) = view.outline.as_ref().filter(|_| highlights.is_some()) {
            outline_renderer
                .as_ref()
                .unwrap()
                .composite(outline, &mut pass);
        }
        if !gizmo.is_empty() {
            pass.set_pipeline(&gizmo_pipeline.as_ref().unwrap().0);
            pass.set_vertex_buffer(
                0,
                view.gizmo_vertices.as_ref().unwrap().slice(..gizmo_bytes),
            );
            pass.draw(0..gizmo.len() as u32, 0..1);
            stats.gizmo_draw_calls = 1;
            stats.gizmo_triangles = gizmo.len() as u64 / 3;
        }
        drop(pass);
        stats.highlight_bytes = view
            .outline
            .as_ref()
            .map_or(0, |o| u64::from(o.size.0) * u64::from(o.size.1) * 8);
        view.stats = stats;
        Ok(())
    }
}
fn pipeline_index(blend: bool, double_sided: bool, mirror: bool) -> usize {
    usize::from(blend) * 4 + usize::from(double_sided) * 2 + usize::from(mirror)
}
pub(super) fn tonemap_pipeline(
    device: &wgpu::Device,
    camera: &wgpu::BindGroupLayout,
    hdr: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.tonemap.shader"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{}",
                include_str!("view_types.wgsl"),
                include_str!("tonemap.wgsl")
            )
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.tonemap.layout"),
        bind_group_layouts: &[Some(camera), Some(hdr)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.tonemap"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
pub(super) fn pipeline_for(
    device: &wgpu::Device,
    view: &wgpu::BindGroupLayout,
    material: &wgpu::BindGroupLayout,
    skin: &wgpu::BindGroupLayout,
    highlight: Option<SceneHighlight>,
    index: usize,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.static-preview.shader"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{}",
                include_str!("view_types.wgsl"),
                include_str!("static_preview.wgsl")
            )
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.static-preview.layout"),
        bind_group_layouts: &[Some(view), Some(material), Some(skin)],
        immediate_size: 0,
    });

    let blend = index & 4 != 0;
    let double_sided = index & 2 != 0;
    let mirror = index & 1 != 0;
    let buffers = [
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x2, 3 => Float32x2, 4 => Float32x2, 5 => Float32x2, 10 => Float32x3, 11 => Float32x4],
        },
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 12 => Float32x4, 13 => Float32x4, 14 => Float32x4],
        },
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![15 => Uint32x4],
        },
    ];
    let targets = [Some(wgpu::ColorTargetState {
        format: if highlight.is_some() {
            wgpu::TextureFormat::Rgba8Unorm
        } else {
            wgpu::TextureFormat::Rgba16Float
        },
        blend: if highlight.is_some() {
            let max = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            };
            Some(wgpu::BlendState {
                color: max,
                alpha: max,
            })
        } else {
            blend.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)
        },
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.static-preview.pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(match highlight {
                Some(SceneHighlight::Selected) => "fs_selected",
                Some(SceneHighlight::Hovered) => "fs_hovered",
                None => "fs_main",
            }),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: if mirror {
                wgpu::FrontFace::Cw
            } else {
                wgpu::FrontFace::Ccw
            },
            cull_mode: (!double_sided).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(highlight.is_none() && !blend),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
