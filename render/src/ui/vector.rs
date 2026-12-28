//! Bounded local 4x MSAA preparation for SVG geometry and general RGBA images.
//!
//! Prepared vector textures contain **linear premultiplied** RGB (stored with
//! sRGB encoding). UI composition must unpremultiply after sampling before its
//! straight-alpha blend. Explicit raster uploads contain straight sRGB RGBA.
//! Budgets count retained allocations; driver staging and in-flight retirement
//! are outside these counters. The caller also bounds new preparations/frame.
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use cell_graphics::svg::VectorGeometry;
use wgpu::util::DeviceExt;

use super::resources::UiResourceScope;
use crate::core::context::RenderContext;
use crate::core::resource_budget::{
    ConsumerLease, FramePins, ResourceBudgetError, ResourceClass, ResourceLease,
};

const VECTOR_LIMIT: u64 = 8 * 1024 * 1024;
const RASTER_LIMIT: u64 = 128 * 1024 * 1024;
const GEOMETRY_LIMIT: u64 = 4 * 1024 * 1024;
const MAX_VECTOR_ENTRIES: usize = 16;
const MAX_RASTER_ENTRIES: usize = 256;
const MAX_RASTER_EDGE: u32 = 4096;
const MAX_GEOMETRY_ENTRIES: usize = 64;
const MAX_VERTICES: usize = 65_536;
const MAX_INDICES: usize = 196_608;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VectorGpuError {
    #[error("UI device budget: {0}")]
    Resources(#[from] ResourceBudgetError),
    #[error("{resource} entry limit {limit} reached; retained frames pin all candidates")]
    EntriesPinned {
        resource: &'static str,
        limit: usize,
    },
    #[error("invalid {kind} dimensions {width}x{height}; maximum edge {max_edge}")]
    InvalidDimensions {
        kind: &'static str,
        width: u32,
        height: u32,
        max_edge: u32,
    },
    #[error("invalid vector geometry: {0}")]
    InvalidGeometry(&'static str),
    #[error("raster byte count {actual} does not match expected {expected}")]
    RasterLength { expected: usize, actual: usize },
    #[error(
        "{resource} budget exceeded: requested {requested} bytes, limit {limit}; retained frames may pin entries"
    )]
    BudgetExceeded {
        resource: &'static str,
        requested: u64,
        limit: u64,
    },
}

/// Stable frame-owned sampling resource. Keeping this Arc pins the cache entry.
pub struct PreparedVector {
    pub bind_group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,
    texture: wgpu::Texture,
    allocation: Option<ResourceLease>,
}
impl PreparedVector {
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        if let Some(allocation) = &self.allocation {
            pins.retain_resource(allocation)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VectorGpuStats {
    pub cache_hits: u64,
    pub vector_preparations: u64,
    pub raster_uploads: u64,
    pub geometry_uploads: u64,
    pub geometry_upload_bytes: u64,
    pub raster_upload_bytes: u64,
    pub msaa_allocations: u64,
    pub evictions: u64,
    pub vector_bytes: u64,
    pub raster_bytes: u64,
    /// Resident compact GPU vertex/index payload.
    pub geometry_bytes: u64,
    /// Deduplicated CPU payload retained by cache source Arcs (excludes metadata).
    pub retained_source_bytes: u64,
    pub msaa_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CompactVertex {
    position: [f32; 2],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPaint {
    rows: [[f32; 4]; 2],
    coordinates: [f32; 4],
    parameters: [f32; 4],
    info: [u32; 4],
}
fn paint_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    gradients: &[cell_graphics::svg::VectorGradient],
) -> wgpu::BindGroup {
    let mut paints = Vec::new();
    let mut stops: Vec<[[f32; 4]; 2]> = Vec::new();
    for g in gradients {
        paints.push(GpuPaint {
            rows: g.rows,
            coordinates: g.coordinates,
            parameters: [g.radius, g.opacity, 0., 0.],
            info: [g.kind, g.spread, stops.len() as u32, g.stops.len() as u32],
        });
        stops.extend(g.stops.iter().map(|s| {
            [
                [s.offset, s.rgba[0], s.rgba[1], s.rgba[2]],
                [s.rgba[3], 0., 0., 0.],
            ]
        }));
    }
    if paints.is_empty() {
        paints.push(GpuPaint::zeroed());
        stops.push([[0.; 4]; 2]);
    }
    let paints = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vector.paints"),
        contents: bytemuck::cast_slice(&paints),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let stops = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vector.stops"),
        contents: bytemuck::cast_slice(&stops),
        usage: wgpu::BufferUsages::STORAGE,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("vector.paint.group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: paints.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: stops.as_entire_binding(),
            },
        ],
    })
}

struct GeometryEntry {
    source: Arc<VectorGeometry>,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    paint_group: Option<wgpu::BindGroup>,
    bytes: u64,
    used: u64,
    allocation: Option<ResourceLease>,
}
enum Source {
    Vector(Arc<VectorGeometry>),
    Raster(Arc<[u8]>),
}
impl Source {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Vector(a), Self::Vector(b)) => Arc::ptr_eq(a, b),
            (Self::Raster(a), Self::Raster(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    fn raster(&self) -> bool {
        matches!(self, Self::Raster(_))
    }
}
struct TextureEntry {
    source: Source,
    prepared: Arc<PreparedVector>,
    used: u64,
}
struct MsaaTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    allocation: Option<ResourceLease>,
}

pub struct VectorRenderer {
    pipeline: wgpu::RenderPipeline,
    paint_layout: wgpu::BindGroupLayout,
    empty_paints: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    uniform_group: wgpu::BindGroup,
    image_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    textures: Vec<TextureEntry>,
    geometries: Vec<GeometryEntry>,
    msaa: Option<MsaaTarget>,
    tick: u64,
    stats: VectorGpuStats,
    scope: Option<UiResourceScope>,
    base_allocation: Option<ResourceLease>,
}

impl VectorRenderer {
    pub fn with_consumer(
        ctx: &RenderContext<'_>,
        image_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        consumer: ConsumerLease,
    ) -> Result<Self, VectorGpuError> {
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer)?;
        // Shared empty paint bindings (80 + 32) and the 16-byte transform uniform.
        let allocation = scope.allocate(ResourceClass::PipelineAuxiliary, 128)?;
        let mut renderer = Self::new(ctx, image_layout, sampler);
        renderer.scope = Some(scope);
        renderer.base_allocation = Some(allocation);
        Ok(renderer)
    }

    pub fn new(
        ctx: &RenderContext<'_>,
        image_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Self {
        let device = ctx.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vector.uniform.layout"),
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
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vector.uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vector.uniform.group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let paint_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vector.paint.layout"),
            entries: &[0, 1].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let empty_paints = paint_group(device, &paint_layout, &[]);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vector.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/vector.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vector.pipeline.layout"),
            bind_group_layouts: &[Some(&layout), Some(&paint_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vector.msaa.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Unorm8x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 4,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            paint_layout,
            empty_paints,
            uniform,
            uniform_group,
            image_layout: image_layout.clone(),
            sampler: sampler.clone(),
            textures: Vec::new(),
            geometries: Vec::new(),
            msaa: None,
            tick: 0,
            stats: VectorGpuStats::default(),
            scope: None,
            base_allocation: None,
        }
    }

    pub fn stats(&self) -> VectorGpuStats {
        self.stats
    }

    fn refresh_source_stats(&mut self) {
        let mut stats = self.stats;
        stats.retained_source_bytes = 0;
        let mut seen_geometry = Vec::new();
        let mut seen_raster = Vec::new();
        for source in self.geometries.iter().map(|entry| &entry.source).chain(
            self.textures
                .iter()
                .filter_map(|entry| match &entry.source {
                    Source::Vector(source) => Some(source),
                    Source::Raster(_) => None,
                }),
        ) {
            let pointer = Arc::as_ptr(source);
            if !seen_geometry.contains(&pointer) {
                seen_geometry.push(pointer);
                stats.retained_source_bytes += source.byte_len() as u64;
            }
        }
        for entry in &self.textures {
            if let Source::Raster(source) = &entry.source {
                let pointer = (source.as_ptr(), source.len());
                if !seen_raster.contains(&pointer) {
                    seen_raster.push(pointer);
                    stats.retained_source_bytes += source.len() as u64;
                }
            }
        }
        self.stats.retained_source_bytes = stats.retained_source_bytes;
    }

    pub fn prepare(
        &mut self,
        ctx: &RenderContext<'_>,
        geometry: Arc<VectorGeometry>,
        width: u32,
        height: u32,
    ) -> Result<Arc<PreparedVector>, VectorGpuError> {
        if self
            .scope
            .as_ref()
            .is_some_and(|scope| !Arc::ptr_eq(ctx.device_resources(), &scope.domain))
        {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        let bytes = dimensions(ctx, width, height, 1024, "vector")?;
        self.tick = self.tick.wrapping_add(1);
        let source = Source::Vector(geometry.clone());
        if let Some(prepared) = self.find(&source, width, height) {
            return Ok(prepared);
        }
        validate_geometry(&geometry)?;
        let domain = self.scope.as_ref().map(|scope| scope.domain.clone());
        let transaction = domain
            .as_ref()
            .map(|domain| domain.allocation_transaction());
        let mut pins = transaction
            .as_ref()
            .map(|transaction| transaction.new_upload_frame())
            .transpose()?;
        // Full missing candidate is admitted before allocation, writes, or replacing scratch.
        let texture_allocation = self.allocate(ResourceClass::Texture, bytes)?;
        let geometry_allocation = if self
            .geometries
            .iter()
            .any(|entry| Arc::ptr_eq(&entry.source, &geometry))
        {
            None
        } else {
            self.allocate(
                ResourceClass::Geometry,
                geometry_allocation_bytes(&geometry),
            )?
        };
        let msaa_allocation = if self
            .msaa
            .as_ref()
            .is_some_and(|target| target.width == width && target.height == height)
        {
            None
        } else {
            self.allocate(ResourceClass::ViewTarget, bytes * 4)?
        };
        self.reserve_texture(false, bytes)?;
        let geometry_index = self.prepare_geometry(ctx, geometry.clone(), geometry_allocation)?;
        self.ensure_msaa(ctx, width, height, msaa_allocation);
        let prepared = Arc::new(self.create_texture(ctx, width, height, texture_allocation));
        if let Some(pins) = &mut pins {
            prepared.pin_frame(pins)?;
            for allocation in [
                &self.base_allocation,
                &self.geometries[geometry_index].allocation,
                &self.msaa.as_ref().unwrap().allocation,
            ]
            .into_iter()
            .flatten()
            {
                pins.retain_resource(allocation)?;
            }
        }
        let view = prepared.texture.create_view(&Default::default());
        ctx.queue().write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&[geometry.size.x, geometry.size.y, 0.0_f32, 0.0]),
        );
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vector.prepare"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vector.msaa.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.msaa.as_ref().unwrap().view,
                    depth_slice: None,
                    resolve_target: Some(&view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            if !geometry.indices.is_empty() {
                let buffers = &self.geometries[geometry_index];
                pass.set_vertex_buffer(0, buffers.vertex_buffer.slice(..));
                pass.set_index_buffer(buffers.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(
                    1,
                    buffers.paint_group.as_ref().unwrap_or(&self.empty_paints),
                    &[],
                );
                if geometry.spans.is_empty() {
                    pass.draw_indexed(0..geometry.indices.len() as u32, 0, 0..1);
                } else {
                    for span in &geometry.spans {
                        pass.draw_indexed(span.start..span.end, 0, span.paint..span.paint + 1);
                    }
                }
            }
        }
        if let (Some(transaction), Some(pins)) = (transaction.as_ref(), pins) {
            transaction.submit_tracked(encoder.finish(), pins)?;
        } else {
            ctx.queue().submit([encoder.finish()]);
        }
        self.stats.vector_preparations += 1;
        self.stats.vector_bytes += bytes;
        self.textures.push(TextureEntry {
            source,
            prepared: prepared.clone(),
            used: self.tick,
        });
        self.refresh_source_stats();
        Ok(prepared)
    }

    /// Upload a general RGBA image, including a resource preview or thumbnail.
    /// Bytes are straight sRGB RGBA8. Images have independent byte/entry budgets
    /// from SVG resolves; sharing the same source Arc and dimensions reuses the
    /// existing upload. Frame-owned prepared Arcs keep live images resident.
    pub fn upload_raster(
        &mut self,
        ctx: &RenderContext<'_>,
        pixels: Arc<[u8]>,
        width: u32,
        height: u32,
    ) -> Result<Arc<PreparedVector>, VectorGpuError> {
        self.upload_raster_with_frame(ctx, pixels, width, height, None)
    }

    /// Retain several queue writes under one submitted upload frame. The caller must
    /// submit `pins` before sampling any returned texture.
    pub(crate) fn upload_raster_batched(
        &mut self,
        ctx: &RenderContext<'_>,
        pixels: Arc<[u8]>,
        width: u32,
        height: u32,
        pins: &mut FramePins,
    ) -> Result<Arc<PreparedVector>, VectorGpuError> {
        self.upload_raster_with_frame(ctx, pixels, width, height, Some(pins))
    }

    /// Reuse a resident raster before the caller opens a GPU upload frame.
    pub(crate) fn cached_raster(
        &mut self,
        pixels: &Arc<[u8]>,
        width: u32,
        height: u32,
    ) -> Option<Arc<PreparedVector>> {
        self.find(&Source::Raster(pixels.clone()), width, height)
    }

    fn upload_raster_with_frame(
        &mut self,
        ctx: &RenderContext<'_>,
        pixels: Arc<[u8]>,
        width: u32,
        height: u32,
        batch_pins: Option<&mut FramePins>,
    ) -> Result<Arc<PreparedVector>, VectorGpuError> {
        if self
            .scope
            .as_ref()
            .is_some_and(|scope| !Arc::ptr_eq(ctx.device_resources(), &scope.domain))
        {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        let bytes = dimensions(ctx, width, height, MAX_RASTER_EDGE, "raster")?;
        if pixels.len() != bytes as usize {
            return Err(VectorGpuError::RasterLength {
                expected: bytes as usize,
                actual: pixels.len(),
            });
        }
        self.tick = self.tick.wrapping_add(1);
        let source = Source::Raster(pixels.clone());
        if let Some(prepared) = self.find(&source, width, height) {
            return Ok(prepared);
        }
        let domain = self.scope.as_ref().map(|scope| scope.domain.clone());
        let transaction = batch_pins
            .is_none()
            .then(|| {
                domain
                    .as_ref()
                    .map(|domain| domain.allocation_transaction())
            })
            .flatten();
        let mut own_pins = transaction
            .as_ref()
            .map(|transaction| transaction.new_upload_frame())
            .transpose()?;
        let allocation = self.allocate(ResourceClass::Texture, bytes)?;
        self.reserve_texture(true, bytes)?;
        let prepared = Arc::new(self.create_texture(ctx, width, height, allocation));
        if let Some(pins) = batch_pins.or(own_pins.as_mut()) {
            prepared.pin_frame(pins)?;
        }
        ctx.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &prepared.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        if let (Some(transaction), Some(pins)) = (transaction.as_ref(), own_pins) {
            let encoder = ctx
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("ui.raster.upload"),
                });
            transaction.submit_tracked(encoder.finish(), pins)?;
        }
        self.stats.raster_uploads += 1;
        self.stats.raster_upload_bytes += bytes;
        self.stats.raster_bytes += bytes;
        self.textures.push(TextureEntry {
            source,
            prepared: prepared.clone(),
            used: self.tick,
        });
        self.refresh_source_stats();
        Ok(prepared)
    }

    fn find(&mut self, source: &Source, width: u32, height: u32) -> Option<Arc<PreparedVector>> {
        let entry = self.textures.iter_mut().find(|entry| {
            entry.source.same(source)
                && entry.prepared.width == width
                && entry.prepared.height == height
        })?;
        entry.used = self.tick;
        self.stats.cache_hits += 1;
        Some(entry.prepared.clone())
    }

    fn reserve_texture(&mut self, raster: bool, bytes: u64) -> Result<(), VectorGpuError> {
        let limit = if raster { RASTER_LIMIT } else { VECTOR_LIMIT };
        let entry_limit = if raster {
            MAX_RASTER_ENTRIES
        } else {
            MAX_VECTOR_ENTRIES
        };
        let resource = if raster { "raster" } else { "vector resolve" };
        // Check whether reclamation can succeed before evicting anything. A
        // rejected request must preserve even the unpinned, previously accepted
        // cache entries; pinned frame resources remain counted throughout.
        let mut pinned_bytes = 0_u64;
        let mut pinned_count = 0;
        for entry in self.textures.iter().filter(|entry| {
            entry.source.raster() == raster && Arc::strong_count(&entry.prepared) > 1
        }) {
            pinned_count += 1;
            pinned_bytes += u64::from(entry.prepared.width) * u64::from(entry.prepared.height) * 4;
        }
        if pinned_count >= entry_limit {
            return Err(VectorGpuError::EntriesPinned {
                resource,
                limit: entry_limit,
            });
        }
        if pinned_bytes.saturating_add(bytes) > limit {
            return Err(VectorGpuError::BudgetExceeded {
                resource,
                requested: pinned_bytes.saturating_add(bytes),
                limit,
            });
        }
        loop {
            let used = if raster {
                self.stats.raster_bytes
            } else {
                self.stats.vector_bytes
            };
            let count = self
                .textures
                .iter()
                .filter(|entry| entry.source.raster() == raster)
                .count();
            if used.saturating_add(bytes) <= limit && count < entry_limit {
                return Ok(());
            }
            let oldest = self
                .textures
                .iter()
                .enumerate()
                .filter(|(_, entry)| {
                    entry.source.raster() == raster && Arc::strong_count(&entry.prepared) == 1
                })
                .min_by_key(|(_, entry)| entry.used)
                .map(|(index, _)| index);
            let Some(index) = oldest else {
                if count >= entry_limit {
                    return Err(VectorGpuError::EntriesPinned {
                        resource,
                        limit: entry_limit,
                    });
                }
                return Err(VectorGpuError::BudgetExceeded {
                    resource,
                    requested: used.saturating_add(bytes),
                    limit,
                });
            };
            self.remove_texture(index);
        }
    }

    fn remove_texture(&mut self, index: usize) {
        let entry = self.textures.swap_remove(index);
        let bytes = u64::from(entry.prepared.width) * u64::from(entry.prepared.height) * 4;
        if entry.source.raster() {
            self.stats.raster_bytes -= bytes;
        } else {
            self.stats.vector_bytes -= bytes;
        }
        self.stats.evictions += 1;
        self.refresh_source_stats();
    }

    fn prepare_geometry(
        &mut self,
        ctx: &RenderContext<'_>,
        source: Arc<VectorGeometry>,
        allocation: Option<ResourceLease>,
    ) -> Result<usize, VectorGpuError> {
        if let Some(index) = self
            .geometries
            .iter()
            .position(|entry| Arc::ptr_eq(&entry.source, &source))
        {
            self.geometries[index].used = self.tick;
            return Ok(index);
        }
        let paint_bytes = if source.gradients.is_empty() {
            0
        } else {
            source.gradients.len() * 80
                + source
                    .gradients
                    .iter()
                    .map(|g| g.stops.len() * 32)
                    .sum::<usize>()
        };
        let bytes = (source.vertices.len() * 12 + source.indices.len() * 4 + paint_bytes) as u64;
        if bytes > GEOMETRY_LIMIT {
            return Err(VectorGpuError::BudgetExceeded {
                resource: "vector geometry",
                requested: bytes,
                limit: GEOMETRY_LIMIT,
            });
        }
        while self.stats.geometry_bytes + bytes > GEOMETRY_LIMIT
            || self.geometries.len() >= MAX_GEOMETRY_ENTRIES
        {
            let index = self
                .geometries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(index, _)| index)
                .unwrap();
            self.stats.geometry_bytes -= self.geometries.swap_remove(index).bytes;
            self.stats.evictions += 1;
        }
        let vertices: Vec<_> = source
            .vertices
            .iter()
            .map(|vertex| CompactVertex {
                position: [vertex.position.x, vertex.position.y],
                color: vertex.color.to_rgba(),
            })
            .collect();
        let vertex_buffer = ctx
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vector.compact.vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = ctx
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vector.indices"),
                contents: bytemuck::cast_slice(&source.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        self.stats.geometry_bytes += bytes;
        self.stats.geometry_uploads += 1;
        self.stats.geometry_upload_bytes += bytes;
        self.geometries.push(GeometryEntry {
            paint_group: (!source.gradients.is_empty())
                .then(|| paint_group(ctx.device(), &self.paint_layout, &source.gradients)),
            source,
            vertex_buffer,
            index_buffer,
            bytes,
            used: self.tick,
            allocation,
        });
        Ok(self.geometries.len() - 1)
    }

    fn allocate(
        &self,
        class: ResourceClass,
        bytes: u64,
    ) -> Result<Option<ResourceLease>, ResourceBudgetError> {
        self.scope
            .as_ref()
            .map(|scope| scope.allocate(class, bytes))
            .transpose()
    }
    fn create_texture(
        &self,
        ctx: &RenderContext<'_>,
        width: u32,
        height: u32,
        allocation: Option<ResourceLease>,
    ) -> PreparedVector {
        let texture = ctx.device().create_texture(&texture_descriptor(
            "vector.prepared",
            width,
            height,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
        ));
        let view = texture.create_view(&Default::default());
        let bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vector.prepared.group"),
            layout: &self.image_layout,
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
        PreparedVector {
            bind_group,
            width,
            height,
            texture,
            allocation,
        }
    }

    fn ensure_msaa(
        &mut self,
        ctx: &RenderContext<'_>,
        width: u32,
        height: u32,
        allocation: Option<ResourceLease>,
    ) {
        if self
            .msaa
            .as_ref()
            .is_some_and(|target| target.width == width && target.height == height)
        {
            return;
        }
        let texture = ctx.device().create_texture(&texture_descriptor(
            "vector.msaa.scratch",
            width,
            height,
            4,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        ));
        let view = texture.create_view(&Default::default());
        self.msaa = Some(MsaaTarget {
            _texture: texture,
            view,
            width,
            height,
            allocation,
        });
        self.stats.msaa_allocations += 1;
        self.stats.msaa_bytes = u64::from(width) * u64::from(height) * 16;
    }

    /// Explicit scene teardown/idle purge. Pinned frame textures remain valid and
    /// counted. Normal frame preparation uses LRU and should retain hot entries.
    pub fn clear_unused(&mut self) {
        let mut index = 0;
        while index < self.textures.len() {
            if Arc::strong_count(&self.textures[index].prepared) == 1 {
                self.remove_texture(index);
            } else {
                index += 1;
            }
        }
        self.geometries.clear();
        self.stats.geometry_bytes = 0;
        self.msaa = None;
        self.stats.msaa_bytes = 0;
        self.refresh_source_stats();
    }
}

fn geometry_allocation_bytes(source: &VectorGeometry) -> u64 {
    (source.vertices.len() * 12).max(4) as u64
        + (source.indices.len() * 4).max(4) as u64
        + if source.gradients.is_empty() {
            0
        } else {
            (source.gradients.len() * 80
                + source
                    .gradients
                    .iter()
                    .map(|g| g.stops.len() * 32)
                    .sum::<usize>()) as u64
        }
}

fn dimensions(
    ctx: &RenderContext<'_>,
    width: u32,
    height: u32,
    max_edge: u32,
    kind: &'static str,
) -> Result<u64, VectorGpuError> {
    let max_edge = max_edge.min(ctx.device().limits().max_texture_dimension_2d);
    if width == 0 || height == 0 || width > max_edge || height > max_edge {
        return Err(VectorGpuError::InvalidDimensions {
            kind,
            width,
            height,
            max_edge,
        });
    }
    u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|bytes| usize::try_from(*bytes).is_ok())
        .ok_or(VectorGpuError::InvalidDimensions {
            kind,
            width,
            height,
            max_edge,
        })
}
fn validate_geometry(geometry: &VectorGeometry) -> Result<(), VectorGpuError> {
    if !geometry.size.x.is_finite()
        || !geometry.size.y.is_finite()
        || geometry.size.x <= 0.0
        || geometry.size.y <= 0.0
    {
        return Err(VectorGpuError::InvalidGeometry(
            "source dimensions must be finite and positive",
        ));
    }
    if geometry.vertices.len() > MAX_VERTICES || geometry.indices.len() > MAX_INDICES {
        return Err(VectorGpuError::InvalidGeometry(
            "vertex/index budget exceeded",
        ));
    }
    if !geometry.indices.len().is_multiple_of(3) {
        return Err(VectorGpuError::InvalidGeometry(
            "indices must describe triangles",
        ));
    }
    if geometry.vertices.iter().any(|vertex| {
        !vertex.position.x.is_finite()
            || !vertex.position.y.is_finite()
            || vertex.position.x.abs() > 1e6
            || vertex.position.y.abs() > 1e6
    }) || geometry
        .indices
        .iter()
        .any(|&index| index as usize >= geometry.vertices.len())
    {
        return Err(VectorGpuError::InvalidGeometry(
            "non-finite vertex or out-of-range index",
        ));
    }
    if geometry.gradients.len() > 256
        || geometry.spans.len() > 4096
        || geometry
            .gradients
            .iter()
            .map(|g| g.stops.len())
            .sum::<usize>()
            > 4096
        || geometry.gradients.iter().any(|g| !g.valid())
    {
        return Err(VectorGpuError::InvalidGeometry("gradient budget or values"));
    }
    let mut end = 0;
    for span in &geometry.spans {
        if span.start != end
            || span.end <= span.start
            || span.end as usize > geometry.indices.len()
            || !span.end.is_multiple_of(3)
            || span.paint as usize > geometry.gradients.len()
        {
            return Err(VectorGpuError::InvalidGeometry(
                "unordered or invalid paint spans",
            ));
        }
        end = span.end;
    }
    if (!geometry.spans.is_empty() && end as usize != geometry.indices.len())
        || (geometry.spans.is_empty() && !geometry.gradients.is_empty())
    {
        return Err(VectorGpuError::InvalidGeometry("incomplete paint spans"));
    }
    Ok(())
}
fn texture_descriptor(
    label: &str,
    width: u32,
    height: u32,
    sample_count: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage,
        view_formats: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_graphics::svg::VectorVertex;
    #[cfg(not(target_arch = "wasm32"))]
    use math::linear_f32_from_gamma_u8;
    use math::{Color32, Vec2};

    fn triangle() -> Arc<VectorGeometry> {
        Arc::new(VectorGeometry {
            gradients: Box::default(),
            spans: Box::default(),
            vertices: [Vec2::ZERO, Vec2::new(16.0, 0.0), Vec2::new(0.0, 16.0)]
                .map(|position| VectorVertex {
                    position,
                    color: Color32::from_rgba_unmultiplied(128, 64, 32, 128),
                })
                .into(),
            indices: vec![0, 1, 2].into(),
            size: Vec2::splat(16.0),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    #[cfg(not(target_arch = "wasm32"))]
    fn managed_vector_raster_allocations_remain_charged_through_retirement() {
        use crate::core::resource_budget::{ConsumerBudgetLimits, ConsumerKind};
        let ctx = offscreen_context();
        let legacy = backend(&ctx);
        let consumer = ctx
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())
            .unwrap();
        let mut renderer = VectorRenderer::with_consumer(
            &ctx,
            &legacy.image_layout,
            &legacy.sampler,
            consumer.clone(),
        )
        .unwrap();
        drop(legacy);
        assert_eq!(consumer.stats().working_set_bytes, 128);
        let geometry = triangle();
        let output = renderer.prepare(&ctx, geometry.clone(), 16, 16).unwrap();
        let raster = renderer
            .upload_raster(&ctx, vec![255; 16].into(), 2, 2)
            .unwrap();
        let expected = 128 + geometry_allocation_bytes(&geometry) + 16 * 16 * 4 + 16 * 16 * 16 + 16;
        assert_eq!(
            ctx.device_resources().budget().stats().physical_bytes,
            expected
        );
        assert_eq!(consumer.stats().working_set_bytes, expected);
        assert!(Arc::ptr_eq(
            &output,
            &renderer.prepare(&ctx, geometry, 16, 16).unwrap()
        ));
        let mut pins = ctx.device_resources().new_frame().unwrap();
        output.pin_frame(&mut pins).unwrap();
        raster.pin_frame(&mut pins).unwrap();
        let receipt = pins.submit().unwrap();
        drop(renderer);
        drop(output);
        drop(raster);
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        assert_eq!(
            ctx.device_resources().budget().stats().physical_bytes,
            16 * 16 * 4 + 16
        );
        assert_eq!(consumer.stats().working_set_bytes, 16 * 16 * 4 + 16);
        receipt.complete();
        assert_eq!(ctx.device_resources().budget().stats().physical_bytes, 0);
    }

    #[test]
    fn compact_layout_and_geometry_validation_bound_uploads() {
        assert_eq!(std::mem::size_of::<CompactVertex>(), 12);
        let mut geometry = Arc::try_unwrap(triangle()).ok().unwrap();
        assert!(validate_geometry(&geometry).is_ok());
        geometry.indices[0] = 3;
        assert!(validate_geometry(&geometry).is_err());
        geometry.indices[0] = 0;
        geometry.vertices[0].position.x = f32::NAN;
        assert!(validate_geometry(&geometry).is_err());
        geometry.vertices[0].position.x = 0.0;
        geometry.size.y = 0.0;
        assert!(validate_geometry(&geometry).is_err());
    }

    // These GPU tests synchronously poll/map on a native host. Keep the shared
    // geometry validation test available to wasm without a blocking executor.
    #[cfg(not(target_arch = "wasm32"))]
    fn offscreen_context() -> RenderContext<'static> {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .expect("offscreen vector test requires a GPU adapter");
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            RenderContext::new(instance, device, queue, None, None)
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn backend(ctx: &RenderContext<'_>) -> VectorRenderer {
        let layout = ctx
            .device()
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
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
        let sampler = ctx
            .device()
            .create_sampler(&wgpu::SamplerDescriptor::default());
        VectorRenderer::new(ctx, &layout, &sampler)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn readback(ctx: &RenderContext<'_>, image: &PreparedVector) -> Vec<[u8; 4]> {
        let stride = (image.width * 4).div_ceil(256) * 256;
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride) * u64::from(image.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &image.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(image.height),
                },
            },
            wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue().submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap();
            });
        ctx.device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
            .unwrap();
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped");
        let pixels = data
            .chunks_exact(stride as usize)
            .flat_map(|row| {
                row[..image.width as usize * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
            })
            .collect();
        drop(data);
        buffer.unmap();
        pixels
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU adapter; run with --ignored"]
    #[cfg(not(target_arch = "wasm32"))]
    fn gradient_pixels_match_raster_and_reuse_geometry() {
        use cell_graphics::svg::SvgDocument;
        let ctx = offscreen_context();
        let mut renderer = backend(&ctx);
        let cases = [
            ("linearGradient", "x1='0' y1='0' x2='1' y2='1'", ""),
            (
                "linearGradient",
                "gradientUnits='userSpaceOnUse' x1='12' x2='40' spreadMethod='reflect' gradientTransform='rotate(15 32 32)'",
                "",
            ),
            (
                "linearGradient",
                "gradientUnits='userSpaceOnUse' x1='12' x2='40' spreadMethod='repeat'",
                "",
            ),
            (
                "radialGradient",
                "cx='.5' cy='.5' r='.5' fx='.25' fy='.3'",
                "",
            ),
            (
                "radialGradient",
                "cx='.5' cy='.5' r='.3' fx='.95' fy='.5'",
                "",
            ),
            (
                "radialGradient",
                "gradientUnits='userSpaceOnUse' cx='32' cy='32' r='25' fx='20' fy='25' gradientTransform='translate(10 0) rotate(20 32 32) scale(.7 1)' spreadMethod='reflect'",
                "",
            ),
            (
                "radialGradient",
                "cx='.5' cy='.5' r='.29997' fx='.8' fy='.5'",
                "",
            ),
            ("linearGradient", "", "stop-opacity='.4'"),
            (
                "linearGradient",
                "x1='.5' x2='.5' spreadMethod='repeat'",
                "",
            ),
            ("linearGradient", "x1='.5' x2='.5' spreadMethod='pad'", ""),
            (
                "radialGradient",
                "cx='.5' cy='.5' r='.3' fx='.8' fy='.5'",
                "",
            ),
        ];
        for (kind, attributes, alpha) in cases {
            let svg = format!(
                r##"<svg width="64" height="64"><defs><{kind} id="g" {attributes}><stop stop-color="#ff0010" {alpha}/><stop offset=".45" stop-color="#00baff"/><stop offset="1" stop-color="#105020"/></{kind}></defs><rect width="64" height="64" fill="url(#g)"/></svg>"##
            );
            let doc = SvgDocument::parse(svg.as_bytes(), 65536).unwrap();
            let geometry = Arc::new(doc.tessellate(0.1, false).unwrap());
            let raster = doc.rasterize(64, 64, false).unwrap();
            let prepared = renderer.prepare(&ctx, geometry.clone(), 64, 64).unwrap();
            let actual = readback(&ctx, &prepared);
            // Sample interior away from geometry boundaries; compare premultiplied linear light.
            for y in (5..60).step_by(9) {
                for x in (5..60).step_by(9) {
                    let i = y * 64 + x;
                    let expected = &raster[i * 4..i * 4 + 4];
                    assert!(
                        (actual[i][3] as i16 - expected[3] as i16).abs() <= 3,
                        "alpha {kind} {attributes} {x},{y}: {:?} vs {expected:?}",
                        actual[i]
                    );
                    for c in 0..3 {
                        let a = linear_f32_from_gamma_u8(actual[i][c]);
                        let b = linear_f32_from_gamma_u8(expected[c]) * expected[3] as f32 / 255.;
                        assert!(
                            (a - b).abs() < 0.025,
                            "color {kind} {attributes} {x},{y}: {:?} vs {expected:?}",
                            actual[i]
                        );
                    }
                }
            }
            let uploads = renderer.stats().geometry_upload_bytes;
            renderer.prepare(&ctx, geometry, 128, 128).unwrap();
            assert_eq!(uploads, renderer.stats().geometry_upload_bytes);
        }
    }

    /// Explicit GPU/readback gate; no window or browser required.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU adapter; run with --ignored"]
    #[cfg(not(target_arch = "wasm32"))]
    fn vector_offscreen_msaa_color_cache_and_limits() {
        let ctx = offscreen_context();
        let mut renderer = backend(&ctx);
        let source = triangle();
        let cold_start = std::time::Instant::now();
        let prepared = renderer.prepare(&ctx, source.clone(), 16, 16).unwrap();
        let cold_prepare = cold_start.elapsed();
        let pixels = readback(&ctx, &prepared);
        let interior = pixels[2 * 16 + 2];
        assert!((i16::from(interior[3]) - 128).abs() <= 1, "{interior:?}");
        for channel in 0..3 {
            let authored = [128, 64, 32][channel];
            let expected = linear_f32_from_gamma_u8(authored) * (128.0 / 255.0);
            let actual = linear_f32_from_gamma_u8(interior[channel]);
            assert!(
                (actual - expected).abs() < 0.004,
                "premultiplied linear mismatch {interior:?}"
            );
        }
        assert_eq!(pixels[15 * 16 + 15], [0; 4]);
        assert!(
            pixels.iter().any(|pixel| pixel[3] > 0 && pixel[3] < 128),
            "4x MSAA must provide fractional coverage"
        );
        let previous = renderer.stats();
        let repeated = renderer.prepare(&ctx, source.clone(), 16, 16).unwrap();
        assert!(Arc::ptr_eq(&prepared, &repeated));
        assert_eq!(
            renderer.stats().geometry_upload_bytes,
            previous.geometry_upload_bytes
        );
        assert_eq!(
            renderer.stats().vector_preparations,
            previous.vector_preparations
        );
        let hot_start = std::time::Instant::now();
        for _ in 0..1000 {
            let cached = renderer.prepare(&ctx, source.clone(), 16, 16).unwrap();
            assert!(Arc::ptr_eq(&prepared, &cached));
        }
        let hot_thousand = hot_start.elapsed();
        assert_eq!(
            renderer.stats().geometry_upload_bytes,
            previous.geometry_upload_bytes
        );
        assert_eq!(
            renderer.stats().vector_preparations,
            previous.vector_preparations
        );
        eprintln!(
            "vector GPU: compact_stride=12 cold_prepare_submit={cold_prepare:?} hot_1000={hot_thousand:?} geometry_upload_bytes={} (CPU timings; exclude GPU completion)",
            previous.geometry_upload_bytes
        );
        let resized = renderer.prepare(&ctx, source.clone(), 32, 32).unwrap();
        assert_eq!(
            renderer.stats().geometry_uploads,
            1,
            "resize reuses compact source buffers"
        );
        let second = renderer.prepare(&ctx, triangle(), 32, 32).unwrap();
        assert_eq!(
            renderer.stats().msaa_allocations,
            2,
            "same dimensions reuse scratch target"
        );
        let square = Arc::new(VectorGeometry {
            gradients: Box::default(),
            spans: Box::default(),
            vertices: [
                Vec2::ZERO,
                Vec2::new(16.0, 0.0),
                Vec2::splat(16.0),
                Vec2::new(0.0, 16.0),
            ]
            .map(|position| VectorVertex {
                position,
                color: Color32::from_rgba_unmultiplied(128, 64, 32, 128),
            })
            .into(),
            indices: vec![0, 1, 2, 0, 2, 3].into(),
            size: Vec2::splat(16.0),
        });
        let square_image = renderer.prepare(&ctx, square, 16, 16).unwrap();
        let square_pixels = readback(&ctx, &square_image);
        assert!(
            square_pixels
                .iter()
                .all(|pixel| pixel[3].abs_diff(128) <= 1),
            "shared triangle edge must have neither transparent seams nor double alpha"
        );
        drop(square_image);
        assert!(renderer.prepare(&ctx, source.clone(), 1025, 1).is_err());
        assert!(
            renderer
                .upload_raster(&ctx, vec![0_u8; 4].into(), 512, 512)
                .is_err()
        );
        let raster = renderer
            .upload_raster(&ctx, vec![128_u8, 64, 32, 128].into(), 1, 1)
            .unwrap();
        assert_eq!(
            readback(&ctx, &raster),
            vec![[128, 64, 32, 128]],
            "raster upload stays straight"
        );
        drop((prepared, repeated, resized, second, raster));
        renderer.clear_unused();
        assert_eq!(
            renderer.stats().vector_bytes
                + renderer.stats().raster_bytes
                + renderer.stats().geometry_bytes
                + renderer.stats().msaa_bytes,
            0
        );
        let large1 = renderer.prepare(&ctx, source.clone(), 1024, 1024).unwrap();
        let large2 = renderer.prepare(&ctx, triangle(), 1024, 1024).unwrap();
        assert!(matches!(
            renderer.prepare(&ctx, triangle(), 1024, 1024),
            Err(VectorGpuError::BudgetExceeded { .. })
        ));
        renderer.clear_unused();
        assert_eq!(
            renderer.stats().vector_bytes,
            VECTOR_LIMIT,
            "live frame resources remain counted"
        );
        assert_eq!(readback(&ctx, &large1)[0][3], 128);
        drop(large1);
        let recovered = renderer.prepare(&ctx, triangle(), 1024, 1024).unwrap();
        assert_eq!(renderer.stats().vector_bytes, VECTOR_LIMIT);
        drop((large2, recovered));
        renderer.clear_unused();
        assert_eq!(renderer.stats().vector_bytes, 0);
        let mut pinned = Vec::new();
        for _ in 0..MAX_VECTOR_ENTRIES {
            pinned.push(renderer.prepare(&ctx, triangle(), 1, 1).unwrap());
        }
        assert!(matches!(
            renderer.prepare(&ctx, triangle(), 1, 1),
            Err(VectorGpuError::EntriesPinned { .. })
        ));
    }
}
