//! Frozen analytical effect frames rendered into the scene's linear HDR overlay.
//!
//! No clock, simulation, asset lookup or file IO lives here. All positions are canonical world
//! coordinates. Texture bytes are decoded, top-left, straight-alpha sRGB RGBA8. Host snapshots
//! validate Model node/primitive ownership before supplying the corresponding decoded primitive.

mod auxiliary;
mod streamed;
mod volume;
pub use auxiliary::EffectAuxiliaryStats;
pub use streamed::EffectResourceWarning;
pub use volume::PreparedVolumeDepth;

use crate::core::{
    device_resources::DeviceResources,
    gpu_texture::{TextureAllocation, TexturePool, upload_texture},
    resource_budget::{
        ConsumerLease, DeviceBudget, FramePins, PhysicalKey, Reservation, ResourceBudgetError,
        ResourceClass, ResourceInfo, ResourceLease,
    },
    shared_gpu_pool::{SharedGpuPool, SharedGpuPoolStats, SharedGpuResource},
    upload_scheduler::{PreparedUpload, UploadError},
};
use crate::three_d::StaticCamera;
use cell_3d::{
    asset::{DecodedPrimitive, DecodedTextureMip, LocalId, VerifiedPrimitive, VerifiedTextureMips},
    effects::{
        AtlasFrame, BlendMode, CylinderPivot, EffectFrame, EvaluatedOutput, ParticleId,
        SurfaceGeometry, UvAddress,
    },
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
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
    /// Optional canonical proofs. Each plain Arc must be the corresponding verified child Arc.
    pub verified_textures: BTreeMap<LocalId, Arc<VerifiedTextureMips>>,
    pub verified_primitives: BTreeMap<EffectPrimitiveKey, Arc<VerifiedPrimitive>>,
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
    pub max_volumes: usize,
    /// Sum of frozen ray step counts across all volumes in one scene sample.
    pub max_volume_ray_steps: u32,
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
            max_volumes: 8,
            max_volume_ray_steps: 512,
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
    pub volumes: usize,
    pub draw_calls: usize,
    pub texture_bytes: u64,
    pub geometry_bytes: u64,
    pub texture_upload_bytes: u64,
    pub geometry_upload_bytes: u64,
    pub frame_upload_bytes: u64,
}
#[derive(Debug, thiserror::Error)]
pub enum EffectRenderError {
    #[error(transparent)]
    Upload(#[from] UploadError),
    #[error(transparent)]
    FrameBudget(#[from] crate::core::frame_resources::FrameResourceError),
    #[error("effect resource admission failed: {0}")]
    ResourceBudget(#[from] ResourceBudgetError),
    #[error("effect rendering budget exceeded: {0}")]
    Budget(&'static str),
    #[error("missing effect snapshot resource: {0}")]
    Missing(String),
    #[error("unsupported effect texture: {0}")]
    UnsupportedTexture(String),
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
    vertex_range: std::ops::Range<u64>,
    indices: wgpu::Buffer,
    index_range: std::ops::Range<u64>,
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
    managed: Option<ManagedFrame>,
}
impl PreparedEffects {
    pub fn stats(&self) -> EffectRenderStats {
        self.stats
    }
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), EffectRenderError> {
        let managed = self.managed.as_ref().ok_or(EffectRenderError::Invalid(
            "legacy effect frames are not device-budget tracked",
        ))?;
        if !pins.belongs_to(&managed.budget) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        for lease in &managed.leases {
            pins.retain_resource(lease)?;
        }
        Ok(())
    }
}

struct LegacyPipelines {
    alpha: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    support: auxiliary::Support,
}

pub struct EffectRenderer {
    device: Arc<wgpu::Device>,
    limits: EffectRenderLimits,
    legacy: Option<LegacyPipelines>,
    textures: BTreeMap<usize, Arc<Texture>>,
    geometries: BTreeMap<GeometryKey, Arc<Geometry>>,
    managed: Option<ManagedRenderer>,
}
impl Drop for EffectRenderer {
    fn drop(&mut self) {
        self.cancel_pending_uploads();
        self.textures.clear();
        self.geometries.clear();
        if let Some(managed) = &mut self.managed {
            managed.bindings.clear();
            managed.textures.clear_unused();
            managed.geometries.clear_unused();
            managed.auxiliary.clear_unused();
        }
    }
}
impl EffectRenderer {
    pub fn new(device: Arc<wgpu::Device>, limits: EffectRenderLimits) -> Self {
        let support = auxiliary::Support::new(&device);
        let alpha = pipeline(&device, &support.layout, &support.shader, BlendMode::Alpha);
        let additive = pipeline(
            &device,
            &support.layout,
            &support.shader,
            BlendMode::Additive,
        );
        Self {
            device,
            limits,
            legacy: Some(LegacyPipelines {
                alpha,
                additive,
                support,
            }),
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
            managed: None,
        }
    }
    /// Managed production entry: constructor creates no GPU objects. Preparation lazily creates
    /// only used blend variants after whole-candidate admission and uses the domain's own queue.
    /// The device-only constructor is eager compatibility and does not share/charge a domain.
    pub fn with_consumer(
        resources: Arc<DeviceResources>,
        limits: EffectRenderLimits,
        consumer: ConsumerLease,
    ) -> Result<Self, EffectRenderError> {
        if !resources.budget().owns_consumer(&consumer) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        if !consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        let textures = resources.shared(|| TexturePool::new(resources.budget().clone()));
        let geometries =
            resources.shared(|| SharedGpuPool::<Geometry>::new(resources.budget().clone()));
        let auxiliary = resources.shared(|| auxiliary::Auxiliary::new(resources.budget().clone()));
        let streamed = streamed::StreamedEffects::new(&resources)?;
        Ok(Self {
            device: resources.shared_device(),
            limits,
            legacy: None,
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
            managed: Some(ManagedRenderer {
                resources,
                consumer,
                textures,
                geometries,
                auxiliary,
                streamed,
                bindings: BTreeMap::new(),
            }),
        })
    }
    pub fn shared_auxiliary_stats(&self) -> Option<EffectAuxiliaryStats> {
        self.managed.as_ref().map(|managed| {
            let support = managed.auxiliary.support.stats().allocations;
            let volumes = managed.auxiliary.volumes.stats().allocations;
            EffectAuxiliaryStats {
                pipeline_creations: managed.auxiliary.pipelines.stats().allocations + volumes,
                layout_creations: (support + volumes) * 3,
                sampler_creations: support + volumes,
                shader_creations: support + volumes,
            }
        })
    }
    pub fn shared_pool_stats(&self) -> Option<(SharedGpuPoolStats, SharedGpuPoolStats)> {
        self.managed
            .as_ref()
            .map(|m| (m.geometries.stats(), m.textures.stats()))
    }
    /// Releases only cache entries no prepared frame still uses. Live older frames remain counted.
    pub fn clear_unused(&mut self) {
        if let Some(managed) = &mut self.managed {
            managed.bindings.retain(|_, v| Arc::strong_count(v) > 1);
            managed.textures.clear_unused();
            managed.geometries.clear_unused();
            managed.auxiliary.clear_unused();
        }
        self.textures.retain(|_, v| Arc::strong_count(v) > 1);
        self.geometries.retain(|_, v| Arc::strong_count(v) > 1);
    }
    /// Texture/proxy pool residency. For managed renderers this is device-wide shared residency
    /// (including compatible Static textures), not this consumer's working set or private buffers.
    /// Use PreparedEffects::stats for this sample and ConsumerLease::stats for consumer admission.
    pub fn resident_bytes(&self) -> (u64, u64) {
        if let Some(managed) = &self.managed {
            return (
                managed.textures.stats().bytes,
                managed.geometries.stats().bytes,
            );
        }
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
        if inputs.iter().any(|i| !i.frame.volumes.is_empty()) {
            return Err(EffectRenderError::Invalid(
                "volume effects require frame-budgeted preparation",
            ));
        }
        if self.managed.is_some() {
            return self.prepare_managed(inputs, camera);
        }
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
                if let Some(source) = input.resources.textures.get(&output.texture)
                    && texture_keys.insert(Arc::as_ptr(source) as usize)
                {
                    let bytes = u64::from(source.width)
                        .checked_mul(u64::from(source.height))
                        .and_then(|n| n.checked_mul(4))
                        .ok_or(EffectRenderError::Budget("texture dimensions"))?;
                    texture_bytes = texture_bytes
                        .checked_add(bytes)
                        .ok_or(EffectRenderError::Budget("effect textures"))?;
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
                matrix[0][..3].copy_from_slice(&camera.right.map(|v| v * particle.size));
                matrix[1][..3].copy_from_slice(&camera.up.map(|v| v * particle.size));
                matrix[2][..3].copy_from_slice(&camera.scene.forward.map(|v| -v * particle.size));
                matrix[3][..3].copy_from_slice(&particle.position);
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
                    for (row, scale) in matrix[..2].iter_mut().zip(size) {
                        for value in &mut row[..3] {
                            *value *= scale;
                        }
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
            layout: &self.legacy.as_ref().unwrap().support.camera_layout,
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
            managed: None,
        })
    }
    /// Encodes exactly the prepared sample; never uploads, allocates, advances or submits.
    /// Pass must target Rgba16Float + readonly Depth32Float, single sample.
    pub fn encode(&self, prepared: &PreparedEffects, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &prepared.camera, &[]);
        pass.set_vertex_buffer(1, prepared.instances.slice(..));
        if let Some(managed) = &prepared.managed {
            for draw in &managed.draws {
                pass.set_pipeline(&managed.pipelines[&auxiliary::variant(draw.blend)].pipeline);
                pass.set_bind_group(1, &draw.texture.binding, &[]);
                pass.set_vertex_buffer(
                    0,
                    draw.geometry
                        .vertices
                        .slice(draw.geometry.vertex_range.clone()),
                );
                pass.set_index_buffer(
                    draw.geometry
                        .indices
                        .slice(draw.geometry.index_range.clone()),
                    wgpu::IndexFormat::Uint32,
                );
                pass.draw_indexed(0..draw.geometry.count, 0, draw.range.clone());
            }
            return;
        }
        for draw in &prepared.draws {
            pass.set_pipeline(match draw.blend {
                BlendMode::Alpha => &self.legacy.as_ref().unwrap().alpha,
                BlendMode::Additive => &self.legacy.as_ref().unwrap().additive,
            });
            pass.set_bind_group(1, &draw.texture.binding, &[]);
            pass.set_vertex_buffer(
                0,
                draw.geometry
                    .vertices
                    .slice(draw.geometry.vertex_range.clone()),
            );
            pass.set_index_buffer(
                draw.geometry
                    .indices
                    .slice(draw.geometry.index_range.clone()),
                wgpu::IndexFormat::Uint32,
            );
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
        if source.format() != cell_3d::asset::PixelFormat::Rgba8Unorm {
            return Err(EffectRenderError::UnsupportedTexture(format!(
                "{:?}: RGBA16F is outside the effect color/alpha profile",
                output.texture
            )));
        }
        atlas_bounds(output.frame.as_ref(), source.width, source.height)?;
        if let Some(found) = self.textures.get(&key) {
            return Ok(found.clone());
        }
        let bytes = u64::from(source.width)
            .checked_mul(u64::from(source.height))
            .and_then(|bytes| bytes.checked_mul(4))
            .ok_or(EffectRenderError::Budget("texture dimensions"))?;
        if source.width == 0 || source.height == 0 || bytes != source.bytes().len() as u64 {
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
            source.bytes(),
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
            layout: &self.legacy.as_ref().unwrap().support.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(
                        &self.legacy.as_ref().unwrap().support.sampler,
                    ),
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
            vertex_range: 0..vertices.len() as u64 * std::mem::size_of::<Vertex>() as u64,
            index_range: 0..indices.len() as u64 * 4,
            count: indices.len() as u32,
            center,
            bytes,
        });
        self.geometries.insert(key, value.clone());
        stats.geometry_upload_bytes += bytes;
        Ok(value)
    }
}
struct ManagedRenderer {
    resources: Arc<DeviceResources>,
    consumer: ConsumerLease,
    textures: Arc<TexturePool>,
    geometries: Arc<SharedGpuPool<Geometry>>,
    auxiliary: Arc<auxiliary::Auxiliary>,
    streamed: streamed::StreamedEffects,
    bindings: BTreeMap<PhysicalKey, Arc<ManagedTexture>>,
}
struct ManagedTexture {
    // Bindings retain the texture internally, so destroy them before its final physical lease.
    binding: wgpu::BindGroup,
    _source: Arc<DecodedTextureMip>,
    _verified: Option<Arc<VerifiedTextureMips>>,
    _allocation: Arc<SharedGpuResource<TextureAllocation>>,
    _support: Arc<SharedGpuResource<auxiliary::Support>>,
}
struct ManagedDraw {
    texture: Arc<ManagedTexture>,
    geometry: Arc<SharedGpuResource<Geometry>>,
    blend: BlendMode,
    range: std::ops::Range<u32>,
}
struct ManagedFrame {
    budget: DeviceBudget,
    draws: Vec<ManagedDraw>,
    pipelines: BTreeMap<u8, Arc<SharedGpuResource<auxiliary::Pipeline>>>,
    volumes: Vec<volume::PreparedVolume>,
    volume_support: Option<Arc<SharedGpuResource<volume::Support>>>,
    _support: Arc<SharedGpuResource<auxiliary::Support>>,
    leases: Vec<ResourceLease>,
}
struct TexturePlan {
    upload: Arc<PreparedUpload>,
    base: Arc<DecodedTextureMip>,
    verified: Option<Arc<VerifiedTextureMips>>,
    bytes: u64,
}
struct GeometryPlan {
    shape: SurfaceGeometry,
    source: Option<Arc<DecodedPrimitive>>,
    // Keeps a cached allocation alive through full-candidate validation/admission.
    cached: Option<Arc<SharedGpuResource<Geometry>>>,
    data: Option<(Vec<Vertex>, Vec<u32>)>,
    center: [f64; 3],
    bytes: u64,
}
struct CpuDraw {
    texture: PhysicalKey,
    geometry: PhysicalKey,
    instance: Instance,
    depth: f64,
    id: (u64, SortId),
    blend: BlendMode,
}
struct CpuDrawContext<'a> {
    resources: &'a EffectRenderResources,
    camera: EffectCamera,
    limits: EffectRenderLimits,
    managed: &'a ManagedRenderer,
}

struct CpuFrame {
    defer_geometry: bool,
    textures: BTreeMap<PhysicalKey, TexturePlan>,
    geometries: BTreeMap<PhysicalKey, GeometryPlan>,
    texture_memo: BTreeMap<(usize, Option<[u8; 32]>), PhysicalKey>,
    geometry_memo: BTreeMap<(GeometryKey, Option<[u8; 32]>), PhysicalKey>,
    draws: Vec<CpuDraw>,
    volumes: Vec<volume::CpuVolume>,
    texture_bytes: u64,
    geometry_bytes: u64,
}
fn physical_key(tag: &[u8], digest: [u8; 32]) -> PhysicalKey {
    let mut representation = [0; 32];
    representation[..tag.len()].copy_from_slice(tag);
    PhysicalKey {
        digest,
        representation,
    }
}
fn private_frame_key(tag: &[u8]) -> Result<PhysicalKey, EffectRenderError> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let serial = NEXT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| EffectRenderError::Budget("frame identity"))?;
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&serial.to_le_bytes());
    Ok(physical_key(tag, digest))
}
impl CpuFrame {
    fn new(defer_geometry: bool) -> Self {
        Self {
            defer_geometry,
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
            texture_memo: BTreeMap::new(),
            geometry_memo: BTreeMap::new(),
            draws: Vec::new(),
            volumes: Vec::new(),
            texture_bytes: 0,
            geometry_bytes: 0,
        }
    }
    fn texture(
        &mut self,
        resources: &EffectRenderResources,
        texture: &LocalId,
        limits: EffectRenderLimits,
        device: &wgpu::Device,
    ) -> Result<PhysicalKey, EffectRenderError> {
        let source = resources
            .textures
            .get(texture)
            .ok_or_else(|| EffectRenderError::Missing(format!("texture {:?}", texture)))?;
        let verified = resources.verified_textures.get(texture);
        if source.format() != cell_3d::asset::PixelFormat::Rgba8Unorm {
            return Err(EffectRenderError::UnsupportedTexture(format!(
                "{:?}: RGBA16F is outside the effect color/alpha profile",
                texture
            )));
        }
        if verified.is_some_and(|v| v.first().is_none_or(|base| !Arc::ptr_eq(base, source))) {
            return Err(EffectRenderError::Invalid(
                "verified texture must retain its canonical base mip Arc",
            ));
        }
        let identity = (
            Arc::as_ptr(source) as usize,
            verified.map(|v| *v.fingerprint().as_bytes()),
        );
        if let Some(key) = self.texture_memo.get(&identity) {
            return Ok(*key);
        }
        let base_bytes = u64::from(source.width)
            .checked_mul(u64::from(source.height))
            .and_then(|n| n.checked_mul(4))
            .ok_or(EffectRenderError::Budget("texture dimensions"))?;
        if source.width == 0 || source.height == 0 || base_bytes != source.bytes().len() as u64 {
            return Err(EffectRenderError::Invalid("RGBA8 dimensions"));
        }
        if source.width.max(source.height)
            > limits
                .max_texture_dimension
                .min(device.limits().max_texture_dimension_2d)
        {
            return Err(EffectRenderError::Budget("texture dimensions"));
        }
        let upload = if let Some(verified) = verified {
            PreparedUpload::verified_rgba8_mips(verified.clone())?
        } else {
            PreparedUpload::decoded_rgba8_base(source.clone())?
        };
        let key = upload.physical_key();
        let bytes = upload.info().bytes;
        if !self.textures.contains_key(&key) {
            self.texture_bytes = self
                .texture_bytes
                .checked_add(bytes)
                .ok_or(EffectRenderError::Budget("textures"))?;
            if self.texture_bytes > limits.max_texture_bytes
                || self.textures.len() >= limits.max_textures
            {
                return Err(EffectRenderError::Budget("texture working set"));
            }
            self.textures.insert(
                key,
                TexturePlan {
                    upload,
                    base: source.clone(),
                    verified: verified.cloned(),
                    bytes,
                },
            );
        }
        self.texture_memo.insert(identity, key);
        Ok(key)
    }
    fn geometry(
        &mut self,
        shape: &SurfaceGeometry,
        resources: &EffectRenderResources,
        limits: EffectRenderLimits,
        managed: &ManagedRenderer,
    ) -> Result<PhysicalKey, EffectRenderError> {
        let mut hash = Sha256::new();
        let (identity, source, verified) = match shape {
            SurfaceGeometry::Quad { size } => {
                if !size.iter().all(|v| v.is_finite() && *v > 0. && *v <= 10.) {
                    return Err(EffectRenderError::Invalid("quad size"));
                }
                hash.update(b"cell.fx.unit-quad.v1");
                (GeometryKey::Quad, None, None)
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
                let pivot = match pivot {
                    CylinderPivot::Center => 0,
                    CylinderPivot::Top => 1,
                    CylinderPivot::Bottom => 2,
                };
                hash.update(b"cell.fx.cylinder.v1");
                hash.update(radius.to_le_bytes());
                hash.update(height.to_le_bytes());
                hash.update(segments.to_le_bytes());
                hash.update([pivot]);
                (
                    GeometryKey::Cylinder(radius.to_bits(), height.to_bits(), *segments, pivot),
                    None,
                    None,
                )
            }
            SurfaceGeometry::ModelPrimitive {
                model,
                node,
                primitive,
            } => {
                let id = EffectPrimitiveKey {
                    model: model.clone(),
                    node: node.clone(),
                    primitive: primitive.clone(),
                };
                let source = resources
                    .primitives
                    .get(&id)
                    .ok_or_else(|| EffectRenderError::Missing(format!("primitive {id:?}")))?;
                let verified = resources.verified_primitives.get(&id);
                if verified.is_some_and(|v| !Arc::ptr_eq(&v.decoded_arc(), source)) {
                    return Err(EffectRenderError::Invalid(
                        "verified primitive must retain its canonical decoded Arc",
                    ));
                }
                (
                    GeometryKey::Model(Arc::as_ptr(source) as usize),
                    Some(source.clone()),
                    verified.cloned(),
                )
            }
        };
        let memo = (
            identity.clone(),
            verified.as_ref().map(|v| *v.fingerprint().as_bytes()),
        );
        if let Some(key) = self.geometry_memo.get(&memo) {
            return Ok(*key);
        }
        if let Some(source) = &source {
            let uv = validated_model_uv(source)?;
            if let Some(verified) = &verified {
                hash.update(verified.fingerprint().as_bytes());
            } else {
                hash.update(b"cell.fx.position-uv-index.v1");
                hash.update((source.positions.len() as u64).to_le_bytes());
                for value in source.positions.iter().flatten().chain(uv.iter().flatten()) {
                    hash.update(value.to_le_bytes());
                }
                hash.update((source.indices.len() as u64).to_le_bytes());
                for value in &source.indices {
                    hash.update(value.to_le_bytes());
                }
            }
        }
        let key = physical_key(
            if verified.is_some() {
                b"cell.fx.verified-proxy.v1"
            } else {
                b"cell.fx.proxy.v1"
            },
            hash.finalize().into(),
        );
        if !self.geometries.contains_key(&key) {
            let cached = managed.geometries.peek(key);
            let (bytes, data, center) = if let Some(cached) = &cached {
                (cached.bytes, None, cached.center)
            } else {
                let expected = match &identity {
                    GeometryKey::Quad => 4 * std::mem::size_of::<Vertex>() as u64 + 6 * 4,
                    GeometryKey::Cylinder(_, _, segments, _) => {
                        (u64::from(*segments) + 1) * 2 * std::mem::size_of::<Vertex>() as u64
                            + u64::from(*segments) * 6 * 4
                    }
                    GeometryKey::Model(_) => {
                        let s = source.as_ref().unwrap();
                        s.positions.len() as u64 * std::mem::size_of::<Vertex>() as u64
                            + s.indices.len() as u64 * 4
                    }
                };
                if expected
                    > limits
                        .max_geometry_bytes
                        .saturating_sub(self.geometry_bytes)
                    || expected > managed.resources.device().limits().max_buffer_size
                {
                    return Err(EffectRenderError::Budget("proxy geometry working set"));
                }
                if self.defer_geometry {
                    (
                        expected,
                        None,
                        streamed::geometry_center(shape, source.as_deref()),
                    )
                } else {
                    let (vertices, indices) = geometry_data(shape, source.as_deref())?;
                    let center = geometry_center(&vertices);
                    (expected, Some((vertices, indices)), center)
                }
            };
            self.geometry_bytes = self
                .geometry_bytes
                .checked_add(bytes)
                .ok_or(EffectRenderError::Budget("proxy geometry"))?;
            if self.geometry_bytes > limits.max_geometry_bytes {
                return Err(EffectRenderError::Budget("proxy geometry working set"));
            }
            self.geometries.insert(
                key,
                GeometryPlan {
                    shape: shape.clone(),
                    source,
                    cached,
                    data,
                    center,
                    bytes,
                },
            );
        }
        self.geometry_memo.insert(memo, key);
        Ok(key)
    }
    fn push(
        &mut self,
        shape: &SurfaceGeometry,
        output: &EvaluatedOutput,
        mut matrix: [[f64; 4]; 4],
        color: [f32; 4],
        id: (u64, SortId),
        context: CpuDrawContext<'_>,
    ) -> Result<PhysicalKey, EffectRenderError> {
        let CpuDrawContext {
            resources,
            camera,
            limits,
            managed,
        } = context;
        let texture = self.texture(
            resources,
            &output.texture,
            limits,
            managed.resources.device(),
        )?;
        let geometry = self.geometry(shape, resources, limits, managed)?;
        if let SurfaceGeometry::Quad { size } = shape {
            for (row, scale) in matrix[..2].iter_mut().zip(size) {
                for value in &mut row[..3] {
                    *value *= scale;
                }
            }
        }
        let instance = gpu_instance(
            matrix,
            color,
            output,
            &self.textures[&texture].base,
            camera.scene.origin,
        )?;
        self.draws.push(CpuDraw {
            texture,
            geometry,
            instance,
            depth: geometry_depth(matrix, self.geometries[&geometry].center, camera.scene),
            id,
            blend: output.blend,
        });
        Ok(texture)
    }
}
fn geometry_center(vertices: &[Vertex]) -> [f64; 3] {
    std::array::from_fn(|axis| {
        let lo = vertices
            .iter()
            .map(|v| v.position[axis])
            .fold(f32::INFINITY, f32::min);
        let hi = vertices
            .iter()
            .map(|v| v.position[axis])
            .fold(f32::NEG_INFINITY, f32::max);
        (lo as f64 + hi as f64) * 0.5
    })
}

impl EffectRenderer {
    /// Synchronous compatibility preparation; source uploads are immediate and do not consume
    /// a host frame allowance. Formal hosts use prepare_managed_with_budget instead.
    /// Camera/order/instances remain frozen and private; immutable texture/proxy data share.
    pub fn prepare_managed(
        &mut self,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
    ) -> Result<PreparedEffects, EffectRenderError> {
        if inputs.iter().any(|i| !i.frame.volumes.is_empty()) {
            return Err(EffectRenderError::Invalid(
                "volume effects require frame-budgeted preparation",
            ));
        }
        let (cpu, particles, surfaces) = self.collect_cpu_frame(inputs, camera, false)?;
        self.prepare_cpu_frame(cpu, particles, surfaces, camera)
    }
    fn collect_cpu_frame(
        &self,
        inputs: &[EffectRenderInput<'_>],
        camera: EffectCamera,
        defer_geometry: bool,
    ) -> Result<(CpuFrame, usize, usize), EffectRenderError> {
        validate_camera(camera)?;
        let managed = self.managed.as_ref().ok_or(EffectRenderError::Invalid(
            "managed prepare requires a device resource domain",
        ))?;
        if !managed.consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost.into());
        }
        if inputs.len() > self.limits.max_instances {
            return Err(EffectRenderError::Budget("instances"));
        }
        let mut instance_ids = BTreeSet::new();
        let mut particles = 0usize;
        let mut surfaces = 0usize;
        let mut volumes = 0usize;
        let mut volume_steps = 0u32;
        for input in inputs {
            if !instance_ids.insert(input.instance_id) {
                return Err(EffectRenderError::Invalid("duplicate instance identity"));
            }
            if input.frame.particles.len() > 4096
                || input.frame.surfaces.len() > 4
                || input.frame.volumes.len() > cell_3d::effects::MAX_VOLUMES
            {
                return Err(EffectRenderError::Budget(
                    "per-effect particles or surfaces",
                ));
            }
            volumes = volumes
                .checked_add(input.frame.volumes.len())
                .ok_or(EffectRenderError::Budget("volumes"))?;
            for volume in &input.frame.volumes {
                volume_steps = volume_steps
                    .checked_add(volume.ray_steps)
                    .ok_or(EffectRenderError::Budget("volume ray steps"))?;
            }
            particles = particles
                .checked_add(input.frame.particles.len())
                .ok_or(EffectRenderError::Budget("particles"))?;
            surfaces = surfaces
                .checked_add(input.frame.surfaces.len())
                .ok_or(EffectRenderError::Budget("surfaces"))?;
        }
        if particles > self.limits.max_particles || surfaces > self.limits.max_surfaces {
            return Err(EffectRenderError::Budget("scene particles or surfaces"));
        }
        if volumes > self.limits.max_volumes || volume_steps > self.limits.max_volume_ray_steps {
            return Err(EffectRenderError::Budget(
                "scene volumes or total volume ray steps",
            ));
        }
        if volumes != 0
            && volume::UNIFORM_BYTES > self.device.limits().max_uniform_buffer_binding_size
        {
            return Err(EffectRenderError::Budget("volume uniform size"));
        }
        let instance_bytes =
            (particles + surfaces).max(1) as u64 * std::mem::size_of::<Instance>() as u64;
        let frame_bytes = instance_bytes
            .checked_add(64 + volumes as u64 * volume::UNIFORM_BYTES)
            .ok_or(EffectRenderError::Budget("frame upload"))?;
        if frame_bytes > self.limits.max_frame_bytes
            || instance_bytes > self.device.limits().max_buffer_size
        {
            return Err(EffectRenderError::Budget("frame upload"));
        }
        let mut cpu = CpuFrame::new(defer_geometry);
        for input in inputs {
            let mut texture_keys = BTreeSet::new();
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
                matrix[0][..3].copy_from_slice(&camera.right.map(|v| v * particle.size));
                matrix[1][..3].copy_from_slice(&camera.up.map(|v| v * particle.size));
                matrix[2][..3].copy_from_slice(&camera.scene.forward.map(|v| -v * particle.size));
                matrix[3][..3].copy_from_slice(&particle.position);
                texture_keys.insert(cpu.push(
                    &SurfaceGeometry::Quad { size: [1., 1.] },
                    &particle.output,
                    matrix,
                    particle.color,
                    (input.instance_id, SortId::Particle(particle.id.clone())),
                    CpuDrawContext {
                        resources: input.resources,
                        camera,
                        limits: self.limits,
                        managed,
                    },
                )?);
            }
            for surface in &input.frame.surfaces {
                if !surface_ids.insert(&surface.id) {
                    return Err(EffectRenderError::Invalid("duplicate surface identity"));
                }
                texture_keys.insert(cpu.push(
                    &surface.geometry,
                    &surface.output,
                    surface.transform,
                    surface.color,
                    (input.instance_id, SortId::Surface(surface.id.clone())),
                    CpuDrawContext {
                        resources: input.resources,
                        camera,
                        limits: self.limits,
                        managed,
                    },
                )?);
            }
            let mut volume_ids = BTreeSet::new();
            for draw in &input.frame.volumes {
                if !volume_ids.insert(&draw.id) {
                    return Err(EffectRenderError::Invalid("duplicate volume identity"));
                }
                let texture = cpu.texture(
                    input.resources,
                    &draw.mask.texture,
                    self.limits,
                    &self.device,
                )?;
                let volume = volume::collect(
                    draw,
                    texture,
                    input.instance_id,
                    camera,
                    &cpu.textures[&texture],
                )?;
                texture_keys.insert(texture);
                cpu.volumes.push(volume);
            }
            let bytes = texture_keys
                .iter()
                .map(|key| cpu.textures[key].bytes)
                .sum::<u64>();
            if texture_keys.len() > 32 || bytes > 64 * 1024 * 1024 {
                return Err(EffectRenderError::Budget("per-effect full mip textures"));
            }
        }
        cpu.draws
            .sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth).then(a.id.cmp(&b.id)));
        cpu.volumes
            .sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth).then(a.id.cmp(&b.id)));
        Ok((cpu, particles, surfaces))
    }
    fn prepare_cpu_frame(
        &mut self,
        cpu: CpuFrame,
        particles: usize,
        surfaces: usize,
        camera: EffectCamera,
    ) -> Result<PreparedEffects, EffectRenderError> {
        let managed = self
            .managed
            .as_ref()
            .ok_or(EffectRenderError::Invalid("managed resource domain"))?;
        let instance_bytes =
            (particles + surfaces).max(1) as u64 * std::mem::size_of::<Instance>() as u64;
        let frame_bytes = instance_bytes + 64 + cpu.volumes.len() as u64 * volume::UNIFORM_BYTES;
        let mut instances: Vec<_> = cpu.draws.iter().map(|draw| draw.instance).collect();
        if instances.is_empty() {
            instances.push(bytemuck::Zeroable::zeroed());
        }
        let resources = managed.resources.clone();
        let consumer = managed.consumer.clone();
        let texture_pool = managed.textures.clone();
        let geometry_pool = managed.geometries.clone();
        let auxiliary = managed.auxiliary.clone();
        let _volume_hold = (!cpu.volumes.is_empty())
            .then(|| auxiliary.volumes.peek(volume::support_key()))
            .flatten();
        let variants: BTreeSet<_> = cpu
            .draws
            .iter()
            .map(|draw| auxiliary::variant(draw.blend))
            .collect();
        // Protect existing dependencies through validation and any admission-pressure cleanup.
        let cached_support = auxiliary.support.peek(auxiliary::key(None));
        let cached_pipelines: Vec<_> = variants
            .iter()
            .filter_map(|v| {
                auxiliary
                    .pipelines
                    .peek(auxiliary::key(Some(auxiliary::blend(*v))))
            })
            .collect();
        // This may release only unused view-local bindings. Older PreparedEffects retain theirs;
        // physical pools additionally honor lease-only pins from submitted frames.
        self.managed
            .as_mut()
            .unwrap()
            .bindings
            .retain(|key, value| cpu.textures.contains_key(key) || Arc::strong_count(value) > 1);
        let transaction = resources.allocation_transaction();
        let mut upload_pins = transaction.new_upload_frame()?;
        if cpu.textures.len() > resources.budget().limits().max_frame_pins {
            return Err(ResourceBudgetError::LimitExceeded("FX upload pin count").into());
        }
        let camera_key = private_frame_key(b"cell.fx.camera.v1")?;
        let instances_key = private_frame_key(b"cell.fx.instances.v1")?;
        let mut requests = BTreeMap::new();
        for (&key, value) in &cpu.textures {
            requests.insert(
                key,
                ResourceInfo {
                    class: ResourceClass::Texture,
                    bytes: value.bytes,
                },
            );
        }
        for (&key, value) in &cpu.geometries {
            requests.insert(
                key,
                ResourceInfo {
                    class: ResourceClass::Geometry,
                    bytes: value.bytes,
                },
            );
        }
        requests.insert(
            camera_key,
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: 64,
            },
        );
        requests.insert(
            instances_key,
            ResourceInfo {
                class: ResourceClass::Instance,
                bytes: instance_bytes,
            },
        );
        for item in &cpu.volumes {
            requests.insert(
                item.key,
                ResourceInfo {
                    class: ResourceClass::Instance,
                    bytes: volume::UNIFORM_BYTES,
                },
            );
        }
        if !cpu.volumes.is_empty() {
            requests.insert(volume::support_key(), auxiliary::info());
        }
        requests.insert(auxiliary::key(None), auxiliary::info());
        for variant in &variants {
            requests.insert(
                auxiliary::key(Some(auxiliary::blend(*variant))),
                auxiliary::info(),
            );
        }
        if requests.len() > resources.budget().limits().max_frame_pins {
            return Err(ResourceBudgetError::LimitExceeded("FX prepared pin count").into());
        }
        let mut reservations = reserve_managed_frame(
            resources.budget(),
            &consumer,
            &texture_pool,
            &geometry_pool,
            &auxiliary,
            &requests,
        )?;
        let mut leases = Vec::new();
        let volume_support = if cpu.volumes.is_empty() {
            None
        } else {
            let acquired = auxiliary
                .volumes
                .acquire_reserved(reservations.remove(&volume::support_key()).unwrap(), || {
                    Ok::<_, EffectRenderError>(volume::Support::new(&self.device))
                })?;
            leases.push(acquired.lease);
            Some(acquired.resource)
        };
        let support = auxiliary
            .support
            .acquire_reserved(reservations.remove(&auxiliary::key(None)).unwrap(), || {
                Ok::<_, EffectRenderError>(auxiliary::Support::new(&self.device))
            })?;
        leases.push(support.lease);
        let support = support.resource;
        let mut pipelines = BTreeMap::new();
        for variant in variants {
            let blend = auxiliary::blend(variant);
            let acquired = auxiliary.pipelines.acquire_reserved(
                reservations.remove(&auxiliary::key(Some(blend))).unwrap(),
                || auxiliary::Pipeline::new(&self.device, support.clone(), blend),
            )?;
            leases.push(acquired.lease);
            pipelines.insert(variant, acquired.resource);
        }
        drop(cached_pipelines);
        drop(cached_support);
        let mut textures = BTreeMap::new();
        let mut geometries = BTreeMap::new();
        let mut stats = EffectRenderStats {
            particles,
            surfaces,
            volumes: cpu.volumes.len(),
            texture_bytes: cpu.texture_bytes,
            geometry_bytes: cpu.geometry_bytes,
            frame_upload_bytes: frame_bytes,
            ..Default::default()
        };
        // All geometry and private buffers are allocated before queue writes. Any failure before
        // the texture loop therefore has no unsubmitted upload to retire.
        for (key, mut value) in cpu.geometries {
            let acquired = geometry_pool.acquire_reserved(
                reservations.remove(&key).unwrap(),
                || -> Result<Geometry, EffectRenderError> {
                    let (vertices, indices) = value
                        .data
                        .take()
                        .ok_or(EffectRenderError::Invalid("missing prepared proxy"))?;
                    Ok(Geometry {
                        _source: value.source.clone(),
                        vertices: self.device.create_buffer_init(
                            &wgpu::util::BufferInitDescriptor {
                                label: Some("effects.shared.proxy.vertices"),
                                contents: bytemuck::cast_slice(&vertices),
                                usage: wgpu::BufferUsages::VERTEX,
                            },
                        ),
                        indices: self.device.create_buffer_init(
                            &wgpu::util::BufferInitDescriptor {
                                label: Some("effects.shared.proxy.indices"),
                                contents: bytemuck::cast_slice(&indices),
                                usage: wgpu::BufferUsages::INDEX,
                            },
                        ),
                        vertex_range: 0..vertices.len() as u64
                            * std::mem::size_of::<Vertex>() as u64,
                        index_range: 0..indices.len() as u64 * 4,
                        count: indices.len() as u32,
                        center: value.center,
                        bytes: value.bytes,
                    })
                },
            )?;
            if acquired.created {
                stats.geometry_upload_bytes += acquired.resource.bytes;
            }
            leases.push(acquired.lease);
            geometries.insert(key, acquired.resource);
            drop(value.cached);
        }
        let mut instance_reservation = reservations.remove(&instances_key).unwrap();
        let mut camera_reservation = reservations.remove(&camera_key).unwrap();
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
        let camera_binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.frozen.camera.binding"),
            layout: &support.camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        leases.push(instance_reservation.try_commit()?);
        leases.push(camera_reservation.try_commit()?);
        let mut uploaded = false;
        for (key, source) in cpu.textures {
            let acquired = texture_pool.acquire_reserved(
                reservations.remove(&key).unwrap(),
                || -> Result<TextureAllocation, EffectRenderError> {
                    Ok(if let Some(mips) = &source.verified {
                        upload_texture(
                            &self.device,
                            resources.queue(),
                            mips.iter().map(AsRef::as_ref),
                        )
                    } else {
                        upload_texture(
                            &self.device,
                            resources.queue(),
                            std::iter::once(source.base.as_ref()),
                        )
                    })
                },
            )?;
            if acquired.created {
                stats.texture_upload_bytes += acquired.resource.bytes;
                upload_pins.retain_resource(&acquired.lease)?;
                uploaded = true;
            }
            let binding = if let Some(binding) = self.managed.as_ref().unwrap().bindings.get(&key) {
                binding.clone()
            } else {
                let binding = Arc::new(ManagedTexture {
                    binding: self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("effects.shared.texture.binding"),
                        layout: &support.texture_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(
                                    &acquired.resource.view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&support.sampler),
                            },
                        ],
                    }),
                    _source: source.base,
                    _verified: source.verified,
                    _allocation: acquired.resource,
                    _support: support.clone(),
                });
                self.managed
                    .as_mut()
                    .unwrap()
                    .bindings
                    .insert(key, binding.clone());
                binding
            };
            leases.push(acquired.lease);
            textures.insert(key, binding);
        }
        if uploaded {
            transaction.submit_tracked(
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("effects.resource.upload"),
                    })
                    .finish(),
                upload_pins,
            )?;
        }
        let mut draws: Vec<ManagedDraw> = Vec::new();
        for (index, draw) in cpu.draws.into_iter().enumerate() {
            let texture = textures[&draw.texture].clone();
            let geometry = geometries[&draw.geometry].clone();
            if let Some(previous) = draws.last_mut().filter(|last| {
                last.blend == draw.blend
                    && Arc::ptr_eq(&last.texture, &texture)
                    && Arc::ptr_eq(&last.geometry, &geometry)
            }) {
                previous.range.end = index as u32 + 1;
            } else {
                draws.push(ManagedDraw {
                    texture,
                    geometry,
                    blend: draw.blend,
                    range: index as u32..index as u32 + 1,
                });
            }
        }
        let mut volumes = Vec::with_capacity(cpu.volumes.len());
        for item in cpu.volumes {
            let texture = textures[&item.texture].clone();
            let reservation = reservations.remove(&item.key).unwrap();
            let (draw, lease) = volume::prepare(
                &self.device,
                item,
                texture,
                volume_support.as_ref().unwrap(),
                reservation,
            )?;
            volumes.push(draw);
            leases.push(lease);
        }
        stats.draw_calls = draws.len() + volumes.len();
        Ok(PreparedEffects {
            camera: camera_binding,
            _camera_buffer: camera_buffer,
            instances,
            draws: Vec::new(),
            stats,
            managed: Some(ManagedFrame {
                budget: resources.budget().clone(),
                draws,
                pipelines,
                volumes,
                volume_support,
                _support: support,
                leases,
            }),
        })
    }
}

fn reserve_managed_frame(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    textures: &TexturePool,
    geometry: &SharedGpuPool<Geometry>,
    auxiliary: &auxiliary::Auxiliary,
    requests: &BTreeMap<PhysicalKey, ResourceInfo>,
) -> Result<BTreeMap<PhysicalKey, Reservation>, EffectRenderError> {
    let attempt = || -> Result<BTreeMap<PhysicalKey, Reservation>, ResourceBudgetError> {
        let mut result = BTreeMap::new();
        for (&key, &info) in requests {
            let reservation = budget.reserve(consumer, key, info)?;
            if reservation.allocation_state()?
                == crate::core::resource_budget::AllocationState::Waiting
            {
                return Err(ResourceBudgetError::Busy);
            }
            result.insert(key, reservation);
        }
        Ok(result)
    };
    match attempt() {
        Ok(result) => return Ok(result),
        Err(error) => {
            if !matches!(
                error,
                ResourceBudgetError::DeviceBudgetExceeded | ResourceBudgetError::LimitExceeded(_)
            ) {
                return Err(error.into());
            }
            let logical = consumer.stats();
            let extra_logical = requests
                .iter()
                .filter(|(key, _)| !consumer.contains_resource(**key))
                .try_fold(0u64, |n, (_, info)| {
                    n.checked_add(info.bytes)
                        .ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_count = requests
                .keys()
                .filter(|key| !consumer.contains_resource(**key))
                .count();
            if logical
                .working_set_bytes
                .checked_add(extra_logical)
                .is_none_or(|n| n > consumer.limits().max_working_set_bytes)
                || logical.resources.saturating_add(extra_count) > consumer.limits().max_resources
            {
                return Err(ResourceBudgetError::ConsumerBudgetExceeded.into());
            }
            let state = budget.stats();
            let extra = requests
                .iter()
                .filter(|(key, _)| budget.resource_info(**key).is_none())
                .try_fold(0u64, |n, (_, info)| {
                    n.checked_add(info.bytes)
                        .ok_or(ResourceBudgetError::Overflow)
                })?;
            let count = requests
                .keys()
                .filter(|key| budget.resource_info(**key).is_none())
                .count();
            let reclaim = textures
                .reclaimable_bytes()
                .saturating_add(geometry.reclaimable_bytes());
            let reclaim_count = textures
                .reclaimable_entries()
                .saturating_add(geometry.reclaimable_entries())
                .saturating_add(auxiliary.reclaimable_entries());
            if state
                .physical_bytes
                .saturating_sub(reclaim)
                .checked_add(extra)
                .is_none_or(|n| n > budget.limits().max_physical_bytes)
                || state
                    .physical_resources
                    .saturating_sub(reclaim_count)
                    .saturating_add(count)
                    > budget.limits().max_resources
                || reclaim_count == 0
            {
                return Err(error.into());
            }
            textures.clear_unused();
            geometry.clear_unused();
            auxiliary.clear_unused();
        }
    }
    attempt().map_err(Into::into)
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
            let uv = validated_model_uv(source)?;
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
fn validated_model_uv(source: &DecodedPrimitive) -> Result<&Vec<[f32; 2]>, EffectRenderError> {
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
    Ok(uv)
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
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vertices,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &instances,
                }),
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
