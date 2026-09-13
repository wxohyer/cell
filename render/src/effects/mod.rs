//! Frozen analytical effect frames rendered into the scene's linear HDR overlay.
//!
//! No clock, simulation, asset lookup or file IO lives here. All positions are canonical world
//! coordinates. Texture bytes are decoded, top-left, straight-alpha sRGB RGBA8. Host snapshots
//! validate Model node/primitive ownership before supplying the corresponding decoded primitive.

use crate::three_d::StaticCamera;
use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, LocalId},
    effects::{
        AtlasFrame, BlendMode, CylinderPivot, EffectFrame, EvaluatedOutput, ParticleId,
        SurfaceGeometry, UvAddress,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use wgpu::util::DeviceExt;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EffectPrimitiveKey {
    pub model: LocalId,
    pub node: LocalId,
    pub primitive: LocalId,
}
/// One authorized and immutable resource namespace. Reuse the same Arcs across frames.
#[derive(Clone, Debug, Default)]
pub struct EffectRenderResources {
    pub textures: BTreeMap<LocalId, Arc<DecodedTextureMip>>,
    pub primitives: BTreeMap<EffectPrimitiveKey, Arc<DecodedPrimitive>>,
}
#[derive(Clone, Copy)]
pub struct EffectRenderInput<'a> {
    /// Stable runtime instance identity used only to break equal-depth sorting ties.
    pub instance_id: u64,
    pub frame: &'a EffectFrame,
    pub resources: &'a EffectRenderResources,
}
#[derive(Clone, Copy, Debug)]
pub struct EffectCamera {
    pub scene: StaticCamera,
    /// Unit, orthogonal world-space camera basis, including camera roll.
    pub right: [f64; 3],
    pub up: [f64; 3],
}
/// Logical resident allocations, including resources retained by older PreparedEffects.
/// Driver staging and in-flight destruction are not included. Each prepared frame additionally
/// owns bounded upload buffers; hosts normally retain the previous and next frame during replacement.
#[derive(Clone, Copy, Debug)]
pub struct EffectRenderLimits {
    pub max_instances: usize,
    pub max_particles: usize,
    pub max_surfaces: usize,
    pub max_textures: usize,
    pub max_texture_dimension: u32,
    pub max_texture_bytes: u64,
    pub max_geometry_bytes: u64,
    pub max_frame_bytes: u64,
}
impl Default for EffectRenderLimits {
    fn default() -> Self {
        Self {
            max_instances: 8,
            max_particles: 16_384,
            max_surfaces: 32,
            max_textures: 256,
            max_texture_dimension: 2048,
            max_texture_bytes: 128 * 1024 * 1024,
            max_geometry_bytes: 8 * 1024 * 1024,
            max_frame_bytes: 4 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectRenderStats {
    pub particles: usize,
    pub surfaces: usize,
    pub draw_calls: usize,
    pub texture_bytes: u64,
    pub geometry_bytes: u64,
    pub texture_upload_bytes: u64,
    pub geometry_upload_bytes: u64,
    pub frame_upload_bytes: u64,
}
#[derive(Debug, thiserror::Error)]
pub enum EffectRenderError {
    #[error("effect rendering budget exceeded: {0}")]
    Budget(&'static str),
    #[error("missing effect snapshot resource: {0}")]
    Missing(String),
    #[error("invalid frozen effect frame, camera or resource: {0}")]
    Invalid(&'static str),
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    uv: [f32; 2],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    transform: [[f32; 4]; 4],
    color: [f32; 4],
    scale_offset: [f32; 4],
    rotation_address: [f32; 4],
    atlas: [f32; 4],
}
struct Texture {
    // Retaining the Arc makes pointer-identity cache keys safe against address reuse.
    source: Arc<DecodedTextureMip>,
    _texture: wgpu::Texture,
    binding: wgpu::BindGroup,
    bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GeometryKey {
    Quad,
    Cylinder(u64, u64, u32, u8),
    Model(usize),
}
struct Geometry {
    _source: Option<Arc<DecodedPrimitive>>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    center: [f64; 3],
    bytes: u64,
}
struct Draw {
    texture: Arc<Texture>,
    geometry: Arc<Geometry>,
    blend: BlendMode,
    range: std::ops::Range<u32>,
}
/// GPU resources for a complete, immutable sample. A failed prepare leaves earlier frames usable.
/// Drop it when the view closes or a newer sample is committed.
pub struct PreparedEffects {
    camera: wgpu::BindGroup,
    _camera_buffer: wgpu::Buffer,
    instances: wgpu::Buffer,
    draws: Vec<Draw>,
    stats: EffectRenderStats,
}
impl PreparedEffects {
    pub fn stats(&self) -> EffectRenderStats {
        self.stats
    }
}

pub struct EffectRenderer {
    device: Arc<wgpu::Device>,
    limits: EffectRenderLimits,
    camera_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    alpha: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    textures: BTreeMap<usize, Arc<Texture>>,
    geometries: BTreeMap<GeometryKey, Arc<Geometry>>,
}
impl EffectRenderer {
    pub fn new(device: Arc<wgpu::Device>, limits: EffectRenderLimits) -> Self {
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects.camera.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects.texture.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("effects.linear.base-level"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("effects.billboard-and-proxy"),
            source: wgpu::ShaderSource::Wgsl(include_str!("effects.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("effects.pipeline.layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline = |blend| pipeline(&device, &layout, &shader, blend);
        let alpha = pipeline(BlendMode::Alpha);
        let additive = pipeline(BlendMode::Additive);
        Self {
            device,
            limits,
            camera_layout,
            texture_layout,
            sampler,
            alpha,
            additive,
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
        }
    }
    /// Releases only cache entries no prepared frame still uses. Live older frames remain counted.
    pub fn clear_unused(&mut self) {
        self.textures.retain(|_, v| Arc::strong_count(v) > 1);
        self.geometries.retain(|_, v| Arc::strong_count(v) > 1);
    }
    pub fn resident_bytes(&self) -> (u64, u64) {
        (
            self.textures.values().map(|v| v.bytes).sum(),
            self.geometries.values().map(|v| v.bytes).sum(),
        )
    }
    /// Preparation is fallible; complete it before entering encode_with_linear_overlay.
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
    ) -> Result<PreparedEffects, EffectRenderError> {
        validate_camera(camera)?;
        if inputs.len() > self.limits.max_instances {
            return Err(EffectRenderError::Budget("instances"));
        }
        let mut ids = BTreeSet::new();
        let mut particles = 0usize;
        let mut surfaces = 0usize;
        for input in inputs {
            if !ids.insert(input.instance_id) {
                return Err(EffectRenderError::Invalid("duplicate instance identity"));
            }
            particles = particles
                .checked_add(input.frame.particles.len())
                .ok_or(EffectRenderError::Budget("particles"))?;
            surfaces = surfaces
                .checked_add(input.frame.surfaces.len())
                .ok_or(EffectRenderError::Budget("surfaces"))?;
            let mut texture_keys = BTreeSet::new();
            let mut texture_bytes = 0u64;
            for output in input
                .frame
                .particles
                .iter()
                .map(|p| &p.output)
                .chain(input.frame.surfaces.iter().map(|s| &s.output))
            {
                if let Some(source) = input.resources.textures.get(&output.texture) {
                    if texture_keys.insert(Arc::as_ptr(source) as usize) {
                        let bytes = u64::from(source.width)
                            .checked_mul(u64::from(source.height))
                            .and_then(|n| n.checked_mul(4))
                            .ok_or(EffectRenderError::Budget("texture dimensions"))?;
                        texture_bytes = texture_bytes
                            .checked_add(bytes)
                            .ok_or(EffectRenderError::Budget("effect textures"))?;
                    }
                }
            }
            if texture_keys.len() > 32 || texture_bytes > 64 * 1024 * 1024 {
                return Err(EffectRenderError::Budget("per-effect textures"));
            }
            if input.frame.particles.len() > 4096 || input.frame.surfaces.len() > 4 {
                return Err(EffectRenderError::Budget(
                    "per-effect particles or surfaces",
                ));
            }
        }
        if particles > self.limits.max_particles || surfaces > self.limits.max_surfaces {
            return Err(EffectRenderError::Budget("scene particles or surfaces"));
        }
        let frame_bytes =
            ((particles + surfaces).max(1) * std::mem::size_of::<Instance>()) as u64 + 64;
        if frame_bytes > self.limits.max_frame_bytes
            || frame_bytes > self.device.limits().max_buffer_size
        {
            return Err(EffectRenderError::Budget("frame upload"));
        }
        // Do not evict resources held by any previously committed frame. Idle cache entries whose
        // source is not part of this snapshot can be removed before admitting replacement resources.
        let wanted: BTreeSet<usize> = inputs
            .iter()
            .flat_map(|i| {
                i.resources
                    .textures
                    .values()
                    .map(|a| Arc::as_ptr(a) as usize)
            })
            .collect();
        self.textures
            .retain(|key, v| wanted.contains(key) || Arc::strong_count(v) > 1);
        let model_keys: BTreeSet<usize> = inputs
            .iter()
            .flat_map(|i| {
                i.resources
                    .primitives
                    .values()
                    .map(|a| Arc::as_ptr(a) as usize)
            })
            .collect();
        self.geometries.retain(|key, v| {
            !matches!(key,GeometryKey::Model(p) if !model_keys.contains(p))
                || Arc::strong_count(v) > 1
        });
        let result = self.prepare_inner(queue, inputs, camera, particles, surfaces, frame_bytes);
        if result.is_err() {
            self.clear_unused();
        }
        result
    }
    fn prepare_inner(
        &mut self,
        queue: &wgpu::Queue,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
        particles: usize,
        surfaces: usize,
        frame_bytes: u64,
    ) -> Result<PreparedEffects, EffectRenderError> {
        let mut pending = Vec::with_capacity(particles + surfaces);
        let mut stats = EffectRenderStats {
            particles,
            surfaces,
            frame_upload_bytes: frame_bytes,
            ..Default::default()
        };
        for input in inputs {
            let mut particle_ids = BTreeSet::new();
            let mut surface_ids = BTreeSet::new();
            for particle in &input.frame.particles {
                if !particle_ids.insert(&particle.id) {
                    return Err(EffectRenderError::Invalid("duplicate particle identity"));
                }
                if !particle.size.is_finite() || particle.size < 0. {
                    return Err(EffectRenderError::Invalid("particle size"));
                }
                let mut matrix = identity();
                for axis in 0..3 {
                    matrix[0][axis] = camera.right[axis] * particle.size;
                    matrix[1][axis] = camera.up[axis] * particle.size;
                    matrix[2][axis] = -camera.scene.forward[axis] * particle.size;
                    matrix[3][axis] = particle.position[axis];
                }
                let texture = self.texture(queue, &particle.output, input.resources, &mut stats)?;
                let geometry = self.geometry(
                    &SurfaceGeometry::Quad { size: [1., 1.] },
                    input.resources,
                    &mut stats,
                )?;
                let instance = gpu_instance(
                    matrix,
                    particle.color,
                    &particle.output,
                    &texture.source,
                    camera.scene.origin,
                )?;
                pending.push(Pending {
                    depth: depth(matrix[3], camera.scene),
                    key: (input.instance_id, SortId::Particle(particle.id.clone())),
                    instance,
                    texture,
                    geometry,
                    blend: particle.output.blend,
                });
            }
            for surface in &input.frame.surfaces {
                if !surface_ids.insert(&surface.id) {
                    return Err(EffectRenderError::Invalid("duplicate surface identity"));
                }
                let texture = self.texture(queue, &surface.output, input.resources, &mut stats)?;
                let geometry = self.geometry(&surface.geometry, input.resources, &mut stats)?;
                let mut matrix = surface.transform;
                if let SurfaceGeometry::Quad { size } = surface.geometry {
                    for axis in 0..3 {
                        matrix[0][axis] *= size[0];
                        matrix[1][axis] *= size[1];
                    }
                }
                let instance = gpu_instance(
                    matrix,
                    surface.color,
                    &surface.output,
                    &texture.source,
                    camera.scene.origin,
                )?;
                pending.push(Pending {
                    depth: geometry_depth(matrix, geometry.center, camera.scene),
                    key: (input.instance_id, SortId::Surface(surface.id.clone())),
                    instance,
                    texture,
                    geometry,
                    blend: surface.output.blend,
                });
            }
        }
        pending.sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth).then(a.key.cmp(&b.key)));
        let mut instances = Vec::with_capacity(pending.len().max(1));
        let mut draws: Vec<Draw> = Vec::new();
        for (index, item) in pending.into_iter().enumerate() {
            instances.push(item.instance);
            if let Some(last) = draws.last_mut().filter(|last| {
                last.blend == item.blend
                    && Arc::ptr_eq(&last.texture, &item.texture)
                    && Arc::ptr_eq(&last.geometry, &item.geometry)
            }) {
                last.range.end = index as u32 + 1;
            } else {
                draws.push(Draw {
                    texture: item.texture,
                    geometry: item.geometry,
                    blend: item.blend,
                    range: index as u32..index as u32 + 1,
                });
            }
        }
        if instances.is_empty() {
            instances.push(bytemuck::Zeroable::zeroed());
        }
        let instances = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("effects.frozen.instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let camera_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("effects.frozen.camera"),
                contents: bytemuck::cast_slice(&camera.scene.view_projection),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let camera = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.frozen.camera.binding"),
            layout: &self.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        stats.draw_calls = draws.len();
        (stats.texture_bytes, stats.geometry_bytes) = self.resident_bytes();
        Ok(PreparedEffects {
            camera,
            _camera_buffer: camera_buffer,
            instances,
            draws,
            stats,
        })
    }
    /// Encodes exactly the prepared sample; never uploads, allocates, advances or submits.
    /// Pass must target Rgba16Float + readonly Depth32Float, single sample.
    pub fn encode(&self, prepared: &PreparedEffects, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &prepared.camera, &[]);
        pass.set_vertex_buffer(1, prepared.instances.slice(..));
        for draw in &prepared.draws {
            pass.set_pipeline(match draw.blend {
                BlendMode::Alpha => &self.alpha,
                BlendMode::Additive => &self.additive,
            });
            pass.set_bind_group(1, &draw.texture.binding, &[]);
            pass.set_vertex_buffer(0, draw.geometry.vertices.slice(..));
            pass.set_index_buffer(draw.geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..draw.geometry.count, 0, draw.range.clone());
        }
    }
    fn texture(
        &mut self,
        queue: &wgpu::Queue,
        output: &EvaluatedOutput,
        resources: &EffectRenderResources,
        stats: &mut EffectRenderStats,
    ) -> Result<Arc<Texture>, EffectRenderError> {
        let source = resources
            .textures
            .get(&output.texture)
            .ok_or_else(|| EffectRenderError::Missing(format!("texture {:?}", output.texture)))?;
        let key = Arc::as_ptr(source) as usize;
        atlas_bounds(output.frame.as_ref(), source.width, source.height)?;
        if let Some(found) = self.textures.get(&key) {
            return Ok(found.clone());
        }
        let bytes = u64::from(source.width)
            .checked_mul(u64::from(source.height))
            .and_then(|bytes| bytes.checked_mul(4))
            .ok_or(EffectRenderError::Budget("texture dimensions"))?;
        if source.width == 0 || source.height == 0 || bytes != source.rgba8.len() as u64 {
            return Err(EffectRenderError::Invalid("RGBA8 dimensions"));
        }
        if source.width.max(source.height)
            > self
                .limits
                .max_texture_dimension
                .min(self.device.limits().max_texture_dimension_2d)
            || self.textures.len() >= self.limits.max_textures
            || self
                .resident_bytes()
                .0
                .checked_add(bytes)
                .is_none_or(|v| v > self.limits.max_texture_bytes)
        {
            return Err(EffectRenderError::Budget("resident textures"));
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("effects.srgb-straight-alpha"),
            size: wgpu::Extent3d {
                width: source.width,
                height: source.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &source.rgba8,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(source.width * 4),
                rows_per_image: Some(source.height),
            },
            wgpu::Extent3d {
                width: source.width,
                height: source.height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&Default::default());
        let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.texture.binding"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let value = Arc::new(Texture {
            source: source.clone(),
            _texture: texture,
            binding,
            bytes,
        });
        self.textures.insert(key, value.clone());
        stats.texture_upload_bytes += bytes;
        Ok(value)
    }
    fn geometry(
        &mut self,
        shape: &SurfaceGeometry,
        resources: &EffectRenderResources,
        stats: &mut EffectRenderStats,
    ) -> Result<Arc<Geometry>, EffectRenderError> {
        let (key, source) = match shape {
            SurfaceGeometry::Quad { size } => {
                if !size.iter().all(|v| v.is_finite() && *v > 0. && *v <= 10.) {
                    return Err(EffectRenderError::Invalid("quad size"));
                }
                (GeometryKey::Quad, None)
            }
            SurfaceGeometry::CylinderShell {
                radius,
                height,
                segments,
                pivot,
            } => {
                if ![radius, height]
                    .iter()
                    .all(|v| v.is_finite() && **v > 0. && **v <= 10.)
                    || !(8..=64).contains(segments)
                {
                    return Err(EffectRenderError::Invalid("cylinder dimensions"));
                }
                (
                    GeometryKey::Cylinder(
                        radius.to_bits(),
                        height.to_bits(),
                        *segments,
                        match pivot {
                            CylinderPivot::Center => 0,
                            CylinderPivot::Top => 1,
                            CylinderPivot::Bottom => 2,
                        },
                    ),
                    None,
                )
            }
            SurfaceGeometry::ModelPrimitive {
                model,
                node,
                primitive,
            } => {
                let source = resources
                    .primitives
                    .get(&EffectPrimitiveKey {
                        model: model.clone(),
                        node: node.clone(),
                        primitive: primitive.clone(),
                    })
                    .ok_or_else(|| {
                        EffectRenderError::Missing(format!(
                            "model primitive {model:?}/{node:?}/{primitive:?}"
                        ))
                    })?;
                (
                    GeometryKey::Model(Arc::as_ptr(source) as usize),
                    Some(source.clone()),
                )
            }
        };
        if let Some(found) = self.geometries.get(&key) {
            return Ok(found.clone());
        }
        let (vertices, indices) = geometry_data(shape, source.as_deref())?;
        let bytes = (vertices.len() * std::mem::size_of::<Vertex>() + indices.len() * 4) as u64;
        if bytes > self.device.limits().max_buffer_size
            || self
                .resident_bytes()
                .1
                .checked_add(bytes)
                .is_none_or(|n| n > self.limits.max_geometry_bytes)
        {
            // Procedural shapes may change when a newly authored resource is loaded.
            self.geometries.retain(|_, v| Arc::strong_count(v) > 1);
            if bytes > self.device.limits().max_buffer_size
                || self
                    .resident_bytes()
                    .1
                    .checked_add(bytes)
                    .is_none_or(|n| n > self.limits.max_geometry_bytes)
            {
                return Err(EffectRenderError::Budget("resident proxy geometry"));
            }
        }
        let center = std::array::from_fn(|axis| {
            let lo = vertices
                .iter()
                .map(|v| v.position[axis])
                .fold(f32::INFINITY, f32::min);
            let hi = vertices
                .iter()
                .map(|v| v.position[axis])
                .fold(f32::NEG_INFINITY, f32::max);
            (lo as f64 + hi as f64) * 0.5
        });
        let value = Arc::new(Geometry {
            _source: source,
            vertices: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("effects.proxy.vertices"),
                    contents: bytemuck::cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            indices: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("effects.proxy.indices"),
                    contents: bytemuck::cast_slice(&indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
            count: indices.len() as u32,
            center,
            bytes,
        });
        self.geometries.insert(key, value.clone());
        stats.geometry_upload_bytes += bytes;
        Ok(value)
    }
}
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum SortId {
    Particle(ParticleId),
    Surface(LocalId),
}
struct Pending {
    depth: f64,
    key: (u64, SortId),
    instance: Instance,
    texture: Arc<Texture>,
    geometry: Arc<Geometry>,
    blend: BlendMode,
}
fn identity() -> [[f64; 4]; 4] {
    [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
fn depth(position: [f64; 4], camera: StaticCamera) -> f64 {
    (0..3)
        .map(|axis| (position[axis] - camera.origin[axis]) * camera.forward[axis])
        .sum()
}
fn geometry_depth(matrix: [[f64; 4]; 4], center: [f64; 3], camera: StaticCamera) -> f64 {
    (0..3)
        .map(|axis| {
            let relative = matrix[3][axis] - camera.origin[axis]
                + (0..3)
                    .map(|column| matrix[column][axis] * center[column])
                    .sum::<f64>();
            relative * camera.forward[axis]
        })
        .sum()
}

fn validate_camera(camera: EffectCamera) -> Result<(), EffectRenderError> {
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    if !camera
        .scene
        .view_projection
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        || !camera.scene.origin.iter().all(|v| v.is_finite())
        || ![camera.scene.forward, camera.right, camera.up]
            .iter()
            .all(|v| v.iter().all(|x| x.is_finite()) && (dot(*v, *v) - 1.).abs() < 1e-5)
        || dot(camera.right, camera.up).abs() > 1e-5
        || dot(camera.right, camera.scene.forward).abs() > 1e-5
        || dot(camera.up, camera.scene.forward).abs() > 1e-5
    {
        return Err(EffectRenderError::Invalid("camera basis"));
    }
    Ok(())
}
fn gpu_instance(
    matrix: [[f64; 4]; 4],
    color: [f32; 4],
    output: &EvaluatedOutput,
    texture: &DecodedTextureMip,
    origin: [f64; 3],
) -> Result<Instance, EffectRenderError> {
    if !matrix.iter().flatten().all(|v| v.is_finite())
        || matrix[0][3].abs() > 1e-9
        || matrix[1][3].abs() > 1e-9
        || matrix[2][3].abs() > 1e-9
        || (matrix[3][3] - 1.).abs() > 1e-9
        || !color.iter().all(|v| v.is_finite() && *v >= 0. && *v <= 1.)
        || !output.intensity.is_finite()
        || output.intensity < 0.
        || output.intensity > 256.
        || !output.time_seconds.is_finite()
        || output.time_seconds < 0.
        || output.time_seconds > 60.
    {
        return Err(EffectRenderError::Invalid("transform, color or output"));
    }
    let uv = output.uv;
    if !uv
        .scale
        .iter()
        .all(|v| v.is_finite() && *v > 0. && *v <= 64.)
        || !uv
            .offset
            .iter()
            .chain(uv.scroll_per_second.iter())
            .all(|v| v.is_finite() && v.abs() <= 64.)
        || !uv.rotation_degrees.is_finite()
        || uv.rotation_degrees.abs() > 360.
        || !uv.rotation_speed_degrees.is_finite()
        || uv.rotation_speed_degrees.abs() > 3600.
    {
        return Err(EffectRenderError::Invalid("UV transform"));
    }
    let mut transform = matrix.map(|column| column.map(|v| v as f32));
    for axis in 0..3 {
        transform[3][axis] = (matrix[3][axis] - origin[axis]) as f32;
    }
    if !transform
        .iter()
        .flatten()
        .all(|v| v.is_finite() && v.abs() <= 1e15)
    {
        return Err(EffectRenderError::Invalid("relative transform"));
    }
    let theta = (uv.rotation_degrees + uv.rotation_speed_degrees * output.time_seconds)
        .rem_euclid(360.)
        .to_radians();
    let offset = std::array::from_fn::<_, 2, _>(|axis| {
        uv.offset[axis] + uv.scroll_per_second[axis] * output.time_seconds
    });
    // Reduce repeated offsets before f32 upload, preserving precision on long-running playback.
    let offset = offset.map(|v| match uv.address {
        UvAddress::Repeat => v.rem_euclid(1.),
        UvAddress::Clamp => v.clamp(-1e6, 1e6),
    });
    let color = [
        color[0] * output.intensity,
        color[1] * output.intensity,
        color[2] * output.intensity,
        color[3],
    ];
    Ok(Instance {
        transform,
        color,
        scale_offset: [
            uv.scale[0] as f32,
            uv.scale[1] as f32,
            offset[0] as f32,
            offset[1] as f32,
        ],
        rotation_address: [
            theta.cos() as f32,
            theta.sin() as f32,
            if uv.address == UvAddress::Repeat {
                1.
            } else {
                0.
            },
            0.,
        ],
        atlas: atlas_bounds(output.frame.as_ref(), texture.width, texture.height)?,
    })
}
/// Current-frame content texel centers, without ever sampling a neighboring atlas frame.
fn atlas_bounds(
    frame: Option<&AtlasFrame>,
    width: u32,
    height: u32,
) -> Result<[f32; 4], EffectRenderError> {
    if width == 0 || height == 0 {
        return Err(EffectRenderError::Invalid("texture dimensions"));
    }
    let (columns, rows, index, padding) = frame.map_or((1, 1, 0, 0), |f| {
        (f.columns, f.rows, f.index, f.padding_pixels)
    });
    if columns == 0
        || rows == 0
        || columns > 32
        || rows > 32
        || index >= columns * rows
        || padding > 16
        || !width.is_multiple_of(columns)
        || !height.is_multiple_of(rows)
    {
        return Err(EffectRenderError::Invalid("atlas grid"));
    }
    let cell_width = width / columns;
    let cell_height = height / rows;
    if cell_width <= padding * 2 || cell_height <= padding * 2 {
        return Err(EffectRenderError::Invalid("atlas padding"));
    }
    let x = (index % columns) * cell_width;
    let y = (index / columns) * cell_height;
    Ok([
        (x as f32 + padding as f32 + 0.5) / width as f32,
        (y as f32 + padding as f32 + 0.5) / height as f32,
        ((x + cell_width - padding) as f32 - 0.5) / width as f32,
        ((y + cell_height - padding) as f32 - 0.5) / height as f32,
    ])
}
fn geometry_data(
    shape: &SurfaceGeometry,
    source: Option<&DecodedPrimitive>,
) -> Result<(Vec<Vertex>, Vec<u32>), EffectRenderError> {
    match shape {
        SurfaceGeometry::Quad { .. } => Ok((
            vec![
                Vertex {
                    position: [-0.5, 0.5, 0.],
                    uv: [0., 0.],
                },
                Vertex {
                    position: [0.5, 0.5, 0.],
                    uv: [1., 0.],
                },
                Vertex {
                    position: [-0.5, -0.5, 0.],
                    uv: [0., 1.],
                },
                Vertex {
                    position: [0.5, -0.5, 0.],
                    uv: [1., 1.],
                },
            ],
            vec![0, 2, 1, 1, 2, 3],
        )),
        SurfaceGeometry::CylinderShell {
            radius,
            height,
            segments,
            pivot,
        } => {
            let center = match pivot {
                CylinderPivot::Center => 0.,
                CylinderPivot::Top => -height / 2.,
                CylinderPivot::Bottom => height / 2.,
            };
            let mut vertices = Vec::with_capacity((*segments as usize + 1) * 2);
            let mut indices = Vec::with_capacity(*segments as usize * 6);
            for index in 0..=*segments {
                let u = index as f64 / *segments as f64;
                let theta = u * std::f64::consts::TAU;
                for (y, v) in [(center + height / 2., 0.), (center - height / 2., 1.)] {
                    vertices.push(Vertex {
                        position: [
                            (radius * theta.cos()) as f32,
                            y as f32,
                            (radius * theta.sin()) as f32,
                        ],
                        uv: [u as f32, v],
                    });
                }
                if index < *segments {
                    let a = index * 2;
                    indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
                }
            }
            Ok((vertices, indices))
        }
        SurfaceGeometry::ModelPrimitive { .. } => {
            let source = source.ok_or(EffectRenderError::Invalid("primitive source"))?;
            let uv = source
                .texcoords
                .first()
                .ok_or(EffectRenderError::Invalid("primitive requires UV0"))?;
            if source.positions.is_empty()
                || source.positions.len() > 60_000
                || source.indices.is_empty()
                || source.indices.len() > 60_000
                || !source.indices.len().is_multiple_of(3)
                || source.joints.is_some()
                || source.weights.is_some()
                || uv.len() != source.positions.len()
                || source
                    .indices
                    .iter()
                    .any(|i| *i as usize >= source.positions.len())
                || !source
                    .positions
                    .iter()
                    .flatten()
                    .chain(uv.iter().flatten())
                    .all(|v| v.is_finite() && v.abs() <= 1e10)
            {
                return Err(EffectRenderError::Invalid("static UV primitive geometry"));
            }
            Ok((
                source
                    .positions
                    .iter()
                    .zip(uv)
                    .map(|(position, uv)| Vertex {
                        position: *position,
                        uv: *uv,
                    })
                    .collect(),
                source.indices.clone(),
            ))
        }
    }
}
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    blend: BlendMode,
) -> wgpu::RenderPipeline {
    let vertices = wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x2];
    let instances = wgpu::vertex_attr_array![2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4,9=>Float32x4];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("effects.linear-premultiplied"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[
                wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vertices,
                },
                wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &instances,
                },
            ],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: match blend {
                            BlendMode::Alpha => wgpu::BlendFactor::OneMinusSrcAlpha,
                            BlendMode::Additive => wgpu::BlendFactor::One,
                        },
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: wgpu::ColorWrites::RED
                    | wgpu::ColorWrites::GREEN
                    | wgpu::ColorWrites::BLUE,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_centers_stay_inside_selected_cell_and_reject_bad_padding() {
        let frame = AtlasFrame {
            columns: 2,
            rows: 2,
            index: 3,
            padding_pixels: 1,
        };
        assert_eq!(
            atlas_bounds(Some(&frame), 16, 16).unwrap(),
            [9.5 / 16., 9.5 / 16., 14.5 / 16., 14.5 / 16.]
        );
        assert!(atlas_bounds(Some(&frame), 3, 4).is_err());
        assert!(atlas_bounds(Some(&frame), 4, 4).is_err());
        assert_eq!(atlas_bounds(None, 1, 1).unwrap(), [0.5; 4]);
    }
    #[test]
    fn cylinder_pivot_uv_seam_and_budgeted_topology() {
        for (pivot, lo, hi) in [
            (CylinderPivot::Center, -1., 1.),
            (CylinderPivot::Top, -2., 0.),
            (CylinderPivot::Bottom, 0., 2.),
        ] {
            let (vertices, indices) = geometry_data(
                &SurfaceGeometry::CylinderShell {
                    radius: 0.5,
                    height: 2.,
                    segments: 8,
                    pivot,
                },
                None,
            )
            .unwrap();
            assert_eq!(vertices.len(), 18);
            assert_eq!(indices.len(), 48);
            assert_eq!(vertices[0].position[1], hi);
            assert_eq!(vertices[1].position[1], lo);
            assert_eq!(vertices[0].uv, [0., 0.]);
            assert_eq!(vertices[16].uv, [1., 0.]);
            assert!((vertices[0].position[2] - vertices[16].position[2]).abs() < 1e-6);
        }
    }
}
