//! Instanced 32-byte [`GlyphInstanceCompact`] renderer with shared clip-rect table and StagingBelt upload.

use std::ops::Range;

use cell_graphics::{GlyphClipRect, GlyphInstanceCompact};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, BlendState, Buffer, BufferBindingType, BufferDescriptor,
    BufferSize, BufferUsages, ColorTargetState, ColorWrites, CommandEncoder, CompareFunction,
    DepthStencilState, Device, FragmentState, MultisampleState, PipelineCache, PipelineLayout,
    PipelineLayoutDescriptor, PrimitiveState, Queue, RenderPass, RenderPipeline,
    RenderPipelineDescriptor, ShaderModule, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    StencilState, TextureFormat, VertexState,
};

use crate::ui::surface::EARLY_Z_DEPTH_FORMAT;

const INITIAL_GLYPH_CAPACITY: usize = 512;
const INITIAL_CLIP_CAPACITY: usize = 64;

pub const GLYPH_WGSL_SOURCE: &str = include_str!("../shaders/ui_glyph.wgsl");

pub struct GlyphPipeline {
    pipeline: RenderPipeline,
    pipeline_depth: RenderPipeline,
    storage_layout: BindGroupLayout,
    instance_buffer: Buffer,
    instance_capacity: usize,
    clip_buffer: Buffer,
    clip_capacity: usize,
    depth_buffer: Buffer,
    depth_capacity: usize,
    storage_bind_group: BindGroup,
    instance_count: u32,
    fallback_clips: Vec<GlyphClipRect>,
    fallback_depths: Vec<f32>,
}

impl GlyphPipeline {
    fn create_instance_buffer(device: &Device, capacity: usize) -> Buffer {
        let size = (capacity.max(1) * std::mem::size_of::<GlyphInstanceCompact>()) as u64;
        device.create_buffer(&BufferDescriptor {
            label: Some("render.ui.glyph.instances"),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_clip_buffer(device: &Device, capacity: usize) -> Buffer {
        let size = (capacity.max(1) * std::mem::size_of::<GlyphClipRect>()) as u64;
        device.create_buffer(&BufferDescriptor {
            label: Some("render.ui.glyph.clips"),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_depth_buffer(device: &Device, capacity: usize) -> Buffer {
        let size = (capacity.max(1) * std::mem::size_of::<f32>()) as u64;
        device.create_buffer(&BufferDescriptor {
            label: Some("render.ui.glyph.depths"),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_storage_bind_group(
        device: &Device,
        layout: &BindGroupLayout,
        instances: &Buffer,
        clips: &Buffer,
        depths: &Buffer,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("render.ui.glyph.storage.bind_group"),
            layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: instances.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: clips.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: depths.as_entire_binding(),
                },
            ],
        })
    }

    fn build_pipeline(
        device: &Device,
        shader: &ShaderModule,
        pipeline_layout: &PipelineLayout,
        format: TextureFormat,
        depth_stencil: Option<DepthStencilState>,
        label: &'static str,
        cache: Option<&PipelineCache>,
    ) -> RenderPipeline {
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(pipeline_layout),
            vertex: VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: PrimitiveState::default(),
            depth_stencil,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache,
        })
    }

    pub fn new_with_cache(
        device: &Device,
        format: TextureFormat,
        uniform_layout: &BindGroupLayout,
        glyph_layout: &BindGroupLayout,
        cache: Option<&PipelineCache>,
    ) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("render.ui.glyph.shader"),
            source: ShaderSource::Wgsl(GLYPH_WGSL_SOURCE.into()),
        });

        let storage_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("render.ui.glyph.storage.layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: BufferSize::new(
                            std::mem::size_of::<GlyphInstanceCompact>() as u64,
                        ),
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: BufferSize::new(
                            std::mem::size_of::<GlyphClipRect>() as u64,
                        ),
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: BufferSize::new(std::mem::size_of::<f32>() as u64),
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("render.ui.glyph.pipeline.layout"),
            bind_group_layouts: &[
                Some(uniform_layout),
                Some(glyph_layout),
                Some(&storage_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            None,
            "render.ui.glyph.pipeline",
            cache,
        );
        let pipeline_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            Some(DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::LessEqual),
                stencil: StencilState::default(),
                bias: Default::default(),
            }),
            "render.ui.glyph.pipeline.depth",
            cache,
        );

        let instance_capacity = INITIAL_GLYPH_CAPACITY;
        let clip_capacity = INITIAL_CLIP_CAPACITY;
        let depth_capacity = INITIAL_GLYPH_CAPACITY;
        let instance_buffer = Self::create_instance_buffer(device, instance_capacity);
        let clip_buffer = Self::create_clip_buffer(device, clip_capacity);
        let depth_buffer = Self::create_depth_buffer(device, depth_capacity);
        let storage_bind_group = Self::create_storage_bind_group(
            device,
            &storage_layout,
            &instance_buffer,
            &clip_buffer,
            &depth_buffer,
        );

        Self {
            pipeline,
            pipeline_depth,
            storage_layout,
            instance_buffer,
            instance_capacity,
            clip_buffer,
            clip_capacity,
            depth_buffer,
            depth_capacity,
            storage_bind_group,
            instance_count: 0,
            fallback_clips: Vec::new(),
            fallback_depths: Vec::new(),
        }
    }

    fn ensure_capacities(&mut self, device: &Device, inst_len: usize, clip_len: usize) {
        let mut rebind = false;
        if inst_len > self.instance_capacity {
            let cap = inst_len.next_power_of_two().max(INITIAL_GLYPH_CAPACITY);
            self.instance_buffer = Self::create_instance_buffer(device, cap);
            self.instance_capacity = cap;
            rebind = true;
        }
        if clip_len > self.clip_capacity {
            let cap = clip_len.next_power_of_two().max(INITIAL_CLIP_CAPACITY);
            self.clip_buffer = Self::create_clip_buffer(device, cap);
            self.clip_capacity = cap;
            rebind = true;
        }
        if inst_len > self.depth_capacity {
            let cap = inst_len.next_power_of_two().max(INITIAL_GLYPH_CAPACITY);
            self.depth_buffer = Self::create_depth_buffer(device, cap);
            self.depth_capacity = cap;
            rebind = true;
        }
        if rebind {
            self.storage_bind_group = Self::create_storage_bind_group(
                device,
                &self.storage_layout,
                &self.instance_buffer,
                &self.clip_buffer,
                &self.depth_buffer,
            );
        }
    }

    pub fn upload_instances(
        &mut self,
        device: &Device,
        queue: &Queue,
        instances: &[GlyphInstanceCompact],
        clips: &[GlyphClipRect],
        depths: &[f32],
    ) -> u64 {
        self.instance_count = instances.len() as u32;
        if instances.is_empty() {
            return 0;
        }
        let clip_len = clips.len().max(1);
        self.ensure_capacities(device, instances.len(), clip_len);
        let clip_slice: &[GlyphClipRect] = if clips.is_empty() {
            self.fallback_clips.clear();
            self.fallback_clips.push(GlyphClipRect::unclipped());
            &self.fallback_clips
        } else {
            clips
        };
        let depth_slice: &[f32] = if depths.len() == instances.len() {
            depths
        } else {
            self.fallback_depths.clear();
            self.fallback_depths.resize(instances.len(), 0.5_f32);
            &self.fallback_depths
        };
        let inst_bytes = bytemuck::cast_slice(instances);
        let clip_bytes = bytemuck::cast_slice(clip_slice);
        let depth_bytes = bytemuck::cast_slice(depth_slice);
        queue.write_buffer(&self.instance_buffer, 0, inst_bytes);
        queue.write_buffer(&self.clip_buffer, 0, clip_bytes);
        queue.write_buffer(&self.depth_buffer, 0, depth_bytes);
        (inst_bytes.len() + clip_bytes.len() + depth_bytes.len()) as u64
    }

    pub fn upload_instances_staged(
        &mut self,
        device: &Device,
        belt: &mut wgpu::util::StagingBelt,
        encoder: &mut CommandEncoder,
        instances: &[GlyphInstanceCompact],
        clips: &[GlyphClipRect],
        depths: &[f32],
    ) -> u64 {
        self.instance_count = instances.len() as u32;
        if instances.is_empty() {
            return 0;
        }
        let clip_len = clips.len().max(1);
        self.ensure_capacities(device, instances.len(), clip_len);
        let clip_slice: &[GlyphClipRect] = if clips.is_empty() {
            self.fallback_clips.clear();
            self.fallback_clips.push(GlyphClipRect::unclipped());
            &self.fallback_clips
        } else {
            clips
        };
        let depth_slice: &[f32] = if depths.len() == instances.len() {
            depths
        } else {
            self.fallback_depths.clear();
            self.fallback_depths.resize(instances.len(), 0.5_f32);
            &self.fallback_depths
        };
        let inst_bytes: &[u8] = bytemuck::cast_slice(instances);
        let clip_bytes: &[u8] = bytemuck::cast_slice(clip_slice);
        let depth_bytes: &[u8] = bytemuck::cast_slice(depth_slice);
        if let Some(size) = BufferSize::new(inst_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.instance_buffer, 0, size)
                .copy_from_slice(inst_bytes);
        }
        if let Some(size) = BufferSize::new(clip_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.clip_buffer, 0, size)
                .copy_from_slice(clip_bytes);
        }
        if let Some(size) = BufferSize::new(depth_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.depth_buffer, 0, size)
                .copy_from_slice(depth_bytes);
        }
        (inst_bytes.len() + clip_bytes.len() + depth_bytes.len()) as u64
    }

    /// Builds an immutable per-surface storage bind group so multiple offscreen surfaces encoded
    /// into the same `wgpu::CommandEncoder` never overwrite shared glyph instance buffers.
    pub fn create_transient_storage_bind_group(
        &mut self,
        device: &Device,
        instances: &[GlyphInstanceCompact],
        clips: &[GlyphClipRect],
        depths: &[f32],
    ) -> Option<BindGroup> {
        use wgpu::util::DeviceExt;
        if instances.is_empty() {
            return None;
        }
        let clip_slice: &[GlyphClipRect] = if clips.is_empty() {
            self.fallback_clips.clear();
            self.fallback_clips.push(GlyphClipRect::unclipped());
            &self.fallback_clips
        } else {
            clips
        };
        let depth_slice: &[f32] = if depths.len() == instances.len() {
            depths
        } else {
            self.fallback_depths.clear();
            self.fallback_depths.resize(instances.len(), 0.5_f32);
            &self.fallback_depths
        };
        let instance_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.glyph.transient.instances"),
            contents: bytemuck::cast_slice(instances),
            usage: BufferUsages::STORAGE,
        });
        let clip_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.glyph.transient.clips"),
            contents: bytemuck::cast_slice(clip_slice),
            usage: BufferUsages::STORAGE,
        });
        let depth_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.glyph.transient.depths"),
            contents: bytemuck::cast_slice(depth_slice),
            usage: BufferUsages::STORAGE,
        });
        Some(Self::create_storage_bind_group(
            device,
            &self.storage_layout,
            &instance_buffer,
            &clip_buffer,
            &depth_buffer,
        ))
    }

    pub fn draw_range_with_bind_group<'a>(
        &'a self,
        pass: &mut RenderPass<'a>,
        uniform_bind_group: &'a BindGroup,
        glyph_bind_group: &'a BindGroup,
        storage_bind_group: &'a BindGroup,
        instance_count: u32,
        range: Range<u32>,
    ) {
        if range.is_empty() || range.end > instance_count {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(uniform_bind_group), &[]);
        pass.set_bind_group(1, Some(glyph_bind_group), &[]);
        pass.set_bind_group(2, Some(storage_bind_group), &[]);
        pass.draw(0..6, range);
    }

    pub fn draw_range<'a>(
        &'a self,
        pass: &mut RenderPass<'a>,
        uniform_bind_group: &'a BindGroup,
        glyph_bind_group: &'a BindGroup,
        range: Range<u32>,
    ) {
        self.encode_range(pass, uniform_bind_group, glyph_bind_group, range);
    }

    pub fn encode_range<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        uniform_bind_group: &'a BindGroup,
        glyph_bind_group: &'a BindGroup,
        range: Range<u32>,
    ) {
        if range.is_empty() || range.end > self.instance_count {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(uniform_bind_group), &[]);
        pass.set_bind_group(1, Some(glyph_bind_group), &[]);
        pass.set_bind_group(2, Some(&self.storage_bind_group), &[]);
        pass.draw(0..6, range);
    }

    pub fn draw_range_with_depth<'a>(
        &'a self,
        pass: &mut RenderPass<'a>,
        uniform_bind_group: &'a BindGroup,
        glyph_bind_group: &'a BindGroup,
        range: Range<u32>,
    ) {
        self.encode_range_with_depth(pass, uniform_bind_group, glyph_bind_group, range);
    }

    pub fn encode_range_with_depth<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        uniform_bind_group: &'a BindGroup,
        glyph_bind_group: &'a BindGroup,
        range: Range<u32>,
    ) {
        if range.is_empty() || range.end > self.instance_count {
            return;
        }
        pass.set_pipeline(&self.pipeline_depth);
        pass.set_bind_group(0, Some(uniform_bind_group), &[]);
        pass.set_bind_group(1, Some(glyph_bind_group), &[]);
        pass.set_bind_group(2, Some(&self.storage_bind_group), &[]);
        pass.draw(0..6, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_glyph_wgsl_parses_and_validates_with_naga() {
        let module = wgpu::naga::front::wgsl::parse_str(GLYPH_WGSL_SOURCE)
            .expect("ui_glyph.wgsl must parse cleanly");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("ui_glyph.wgsl must validate under baseline WebGPU capabilities");
    }
}
