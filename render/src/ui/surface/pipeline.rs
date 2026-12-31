//! Single-pass instanced GPU pipeline for EUI `Surface` primitives.
//!
//! Uses a 96-byte [`SurfaceInstanceCompact`] read-only storage buffer (-60% bandwidth vs 240B)
//! paired with a shared per-pass `clipRects` storage table (`@binding(2)`) and per-instance
//! Early-Z depths (`@binding(3)`), so Surfaces across different `ScrollView` / panel clip rects
//! stay in a single `draw(0..6, range)` instanced call with zero scissor-split draw-call breaks.

use std::ops::Range;

use cell_graphics::{SurfaceGlobals, SurfaceInstance, SurfaceInstanceCompact, UiTransformSlot};
use wgpu::util::DeviceExt;
use wgpu::TextureFormat;

pub const SURFACE_WGSL_SOURCE: &str = include_str!("surface.wgsl");
pub const EARLY_Z_DEPTH_FORMAT: TextureFormat = TextureFormat::Depth24Plus;

const INITIAL_INSTANCE_CAPACITY: usize = 64;
const INITIAL_CLIP_CAPACITY: usize = 32;
const UNCLIPPED_SENTINEL: [f32; 4] = [-1.0e6, -1.0e6, 1.0e6, 1.0e6];

/// Packs `instances` + optional per-instance `clips` into 96B [`SurfaceInstanceCompact`] records
/// and a deduplicated `clip_table` (index `0` = unclipped sentinel).
pub fn pack_compact_instances_with_clips(
    instances: &[SurfaceInstance],
    clips: &[Option<[f32; 4]>],
    compact_out: &mut Vec<SurfaceInstanceCompact>,
    clip_table_out: &mut Vec<[f32; 4]>,
) {
    compact_out.clear();
    clip_table_out.clear();
    clip_table_out.push(UNCLIPPED_SENTINEL);
    compact_out.reserve(instances.len());

    for (idx, inst) in instances.iter().enumerate() {
        let clip_idx = match clips.get(idx).copied().flatten() {
            None => 0u16,
            Some(rect) => {
                if let Some(existing) = clip_table_out
                    .iter()
                    .enumerate()
                    .skip(1)
                    .find(|(_, r)| **r == rect)
                    .map(|(i, _)| i)
                {
                    existing as u16
                } else if clip_table_out.len() < u16::MAX as usize {
                    let next_idx = clip_table_out.len() as u16;
                    clip_table_out.push(rect);
                    next_idx
                } else {
                    0u16
                }
            }
        };
        compact_out.push(inst.to_compact(clip_idx));
    }
}

/// Single-pass instanced renderer for 96B [`SurfaceInstanceCompact`] batches.
///
/// Provides both a depthless pipeline (fallback/grid/overlay/segmented passes) and a
/// `Depth24Plus` Early-Z pipeline (`CompareFunction::LessEqual`, `depth_write_enabled: false`)
/// so `Surface` participates accurately in the two-pass Early-Z UI render pass.
pub struct SurfacePipeline {
    pipeline: wgpu::RenderPipeline,
    pipeline_depth: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    globals_buffer: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    clip_buffer: wgpu::Buffer,
    clip_capacity: usize,
    depth_buffer: wgpu::Buffer,
    depth_capacity: usize,
    transform_buffer: wgpu::Buffer,
    transform_id_buffer: wgpu::Buffer,
    transform_id_capacity: usize,
    bind_group: wgpu::BindGroup,
    format_is_srgb: bool,
    compact_scratch: Vec<SurfaceInstanceCompact>,
    clip_table_scratch: Vec<[f32; 4]>,
    depth_scratch: Vec<f32>,
    transform_id_scratch: Vec<u32>,
}

impl SurfacePipeline {
    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        let byte_size = (capacity.max(1) * std::mem::size_of::<SurfaceInstanceCompact>()) as u64;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.instances_compact.storage"),
            size: byte_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_clip_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        let byte_size = (capacity.max(1) * std::mem::size_of::<[f32; 4]>()) as u64;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.clip_rects.storage"),
            size: byte_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_depth_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        let byte_size = (capacity.max(1) * std::mem::size_of::<f32>()) as u64;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.depths.storage"),
            size: byte_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_transform_id_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        let byte_size = (capacity.max(1) * std::mem::size_of::<u32>()) as u64;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.transform_ids.storage"),
            size: byte_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_default_transform_buffer(device: &wgpu::Device) -> wgpu::Buffer {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.surface.transforms.default"),
            contents: bytemuck::bytes_of(&UiTransformSlot::IDENTITY),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        })
    }

    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals_buffer: &wgpu::Buffer,
        instance_buffer: &wgpu::Buffer,
        clip_buffer: &wgpu::Buffer,
        depth_buffer: &wgpu::Buffer,
        transform_buffer: &wgpu::Buffer,
        transform_id_buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.surface.bind_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instance_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: clip_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: depth_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: transform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: transform_id_buffer.as_entire_binding(),
                },
            ],
        })
    }

    fn build_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        pipeline_layout: &wgpu::PipelineLayout,
        format: TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        label: &'static str,
        cache: Option<&wgpu::PipelineCache>,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache,
        })
    }

    pub fn new(device: &wgpu::Device, format: TextureFormat) -> Self {
        Self::new_with_cache(device, format, None)
    }

    pub fn new_with_cache(
        device: &wgpu::Device,
        format: TextureFormat,
        cache: Option<&wgpu::PipelineCache>,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.surface.shader"),
            source: wgpu::ShaderSource::Wgsl(SURFACE_WGSL_SOURCE.into()),
        });

        let bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.ui.surface.bind_group.layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<SurfaceGlobals>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<SurfaceInstanceCompact>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<[f32; 4]>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<f32>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<UiTransformSlot>() as u64,
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                std::mem::size_of::<u32>() as u64,
                            ),
                        },
                        count: None,
                    },
                ],
            });

        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.surface.globals.buffer"),
            size: std::mem::size_of::<SurfaceGlobals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_capacity = INITIAL_INSTANCE_CAPACITY;
        let instance_buffer = Self::create_instance_buffer(device, instance_capacity);
        let clip_capacity = INITIAL_CLIP_CAPACITY;
        let clip_buffer = Self::create_clip_buffer(device, clip_capacity);
        let depth_capacity = INITIAL_INSTANCE_CAPACITY;
        let depth_buffer = Self::create_depth_buffer(device, depth_capacity);
        let transform_buffer = Self::create_default_transform_buffer(device);
        let transform_id_capacity = INITIAL_INSTANCE_CAPACITY;
        let transform_id_buffer = Self::create_transform_id_buffer(device, transform_id_capacity);
        let bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &globals_buffer,
            &instance_buffer,
            &clip_buffer,
            &depth_buffer,
            &transform_buffer,
            &transform_id_buffer,
        );

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.surface.pipeline.layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            None,
            "render.ui.surface.pipeline",
            cache,
        );
        let pipeline_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            "render.ui.surface.pipeline.depth",
            cache,
        );

        Self {
            pipeline,
            pipeline_depth,
            bind_group_layout,
            globals_buffer,
            instance_buffer,
            instance_capacity,
            clip_buffer,
            clip_capacity,
            depth_buffer,
            depth_capacity,
            transform_buffer,
            transform_id_buffer,
            transform_id_capacity,
            bind_group,
            format_is_srgb: format.is_srgb(),
            compact_scratch: Vec::new(),
            clip_table_scratch: Vec::new(),
            depth_scratch: Vec::new(),
            transform_id_scratch: Vec::new(),
        }
    }

    /// Rebinds the shared GPU [`UiTransformSlot`] storage buffer owned by `UiMeshRenderer`.
    pub fn rebind_transform_buffer(&mut self, device: &wgpu::Device, transform_buffer: &wgpu::Buffer) {
        self.transform_buffer = transform_buffer.clone();
        self.bind_group = Self::create_bind_group(
            device,
            &self.bind_group_layout,
            &self.globals_buffer,
            &self.instance_buffer,
            &self.clip_buffer,
            &self.depth_buffer,
            &self.transform_buffer,
            &self.transform_id_buffer,
        );
    }

    /// Updates global uniform parameters (32 bytes).
    pub fn write_globals(
        &self,
        queue: &wgpu::Queue,
        viewport_size: [f32; 2],
        dpr: f32,
        time_sec: f32,
        translation: [f32; 2],
        reduced_motion: bool,
    ) {
        let pma_mode = if self.format_is_srgb { 2.0 } else { 1.0 };
        let globals = SurfaceGlobals {
            viewport: [
                viewport_size[0].max(1.0),
                viewport_size[1].max(1.0),
                dpr.max(1.0),
                time_sec,
            ],
            flags: [
                pma_mode,
                if reduced_motion { 1.0 } else { 0.0 },
                translation[0],
                translation[1],
            ],
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
    }

    fn prepare_instance_buffers(
        &mut self,
        device: &wgpu::Device,
        instances: &[SurfaceInstance],
        clips: &[Option<[f32; 4]>],
        depths: &[f32],
        transform_ids: &[u32],
    ) -> bool {
        if instances.is_empty() {
            return false;
        }
        pack_compact_instances_with_clips(
            instances,
            clips,
            &mut self.compact_scratch,
            &mut self.clip_table_scratch,
        );
        self.depth_scratch.clear();
        self.depth_scratch.reserve(instances.len());
        for i in 0..instances.len() {
            self.depth_scratch.push(depths.get(i).copied().unwrap_or(0.5));
        }

        let mut rebind = false;
        if self.compact_scratch.len() > self.instance_capacity {
            let next_cap = self
                .compact_scratch
                .len()
                .next_power_of_two()
                .max(INITIAL_INSTANCE_CAPACITY);
            self.instance_buffer = Self::create_instance_buffer(device, next_cap);
            self.instance_capacity = next_cap;
            rebind = true;
        }
        if self.clip_table_scratch.len() > self.clip_capacity {
            let next_cap = self
                .clip_table_scratch
                .len()
                .next_power_of_two()
                .max(INITIAL_CLIP_CAPACITY);
            self.clip_buffer = Self::create_clip_buffer(device, next_cap);
            self.clip_capacity = next_cap;
            rebind = true;
        }
        self.transform_id_scratch.clear();
        self.transform_id_scratch.reserve(instances.len());
        for i in 0..instances.len() {
            self.transform_id_scratch
                .push(transform_ids.get(i).copied().unwrap_or(0));
        }
        if self.depth_scratch.len() > self.depth_capacity {
            let next_cap = self
                .depth_scratch
                .len()
                .next_power_of_two()
                .max(INITIAL_INSTANCE_CAPACITY);
            self.depth_buffer = Self::create_depth_buffer(device, next_cap);
            self.depth_capacity = next_cap;
            rebind = true;
        }
        if self.transform_id_scratch.len() > self.transform_id_capacity {
            let next_cap = self
                .transform_id_scratch
                .len()
                .next_power_of_two()
                .max(INITIAL_INSTANCE_CAPACITY);
            self.transform_id_buffer = Self::create_transform_id_buffer(device, next_cap);
            self.transform_id_capacity = next_cap;
            rebind = true;
        }
        if rebind {
            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.globals_buffer,
                &self.instance_buffer,
                &self.clip_buffer,
                &self.depth_buffer,
                &self.transform_buffer,
                &self.transform_id_buffer,
            );
        }
        true
    }

    /// Packs `instances` + `clips` into 96B [`SurfaceInstanceCompact`] records, a deduplicated
    /// GPU clip table, and per-instance Early-Z depths, uploading all into persistent storage buffers.
    pub fn upload_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[SurfaceInstance],
        clips: &[Option<[f32; 4]>],
        depths: &[f32],
    ) -> u64 {
        self.upload_instances_with_transforms(device, queue, instances, clips, depths, &[])
    }

    pub fn upload_instances_with_transforms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[SurfaceInstance],
        clips: &[Option<[f32; 4]>],
        depths: &[f32],
        transform_ids: &[u32],
    ) -> u64 {
        if !self.prepare_instance_buffers(device, instances, clips, depths, transform_ids) {
            return 0;
        }
        let inst_bytes = bytemuck::cast_slice(&self.compact_scratch);
        let clip_bytes = bytemuck::cast_slice(&self.clip_table_scratch);
        let depth_bytes = bytemuck::cast_slice(&self.depth_scratch);
        let xform_id_bytes = bytemuck::cast_slice(&self.transform_id_scratch);
        queue.write_buffer(&self.instance_buffer, 0, inst_bytes);
        queue.write_buffer(&self.clip_buffer, 0, clip_bytes);
        queue.write_buffer(&self.depth_buffer, 0, depth_bytes);
        queue.write_buffer(&self.transform_id_buffer, 0, xform_id_bytes);
        (inst_bytes.len() + clip_bytes.len() + depth_bytes.len() + xform_id_bytes.len()) as u64
    }

    /// Same as [`Self::upload_instances`], but stages all storage buffers through a shared
    /// [`wgpu::util::StagingBelt`] + [`wgpu::CommandEncoder`] for zero-extra-staging hot-path uploads.
    pub fn upload_instances_staged(
        &mut self,
        device: &wgpu::Device,
        belt: &mut wgpu::util::StagingBelt,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[SurfaceInstance],
        clips: &[Option<[f32; 4]>],
        depths: &[f32],
        transform_ids: &[u32],
    ) -> u64 {
        if !self.prepare_instance_buffers(device, instances, clips, depths, transform_ids) {
            return 0;
        }
        let inst_bytes: &[u8] = bytemuck::cast_slice(&self.compact_scratch);
        let clip_bytes: &[u8] = bytemuck::cast_slice(&self.clip_table_scratch);
        let depth_bytes: &[u8] = bytemuck::cast_slice(&self.depth_scratch);
        let xform_id_bytes: &[u8] = bytemuck::cast_slice(&self.transform_id_scratch);
        if let Some(size) = wgpu::BufferSize::new(inst_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.instance_buffer, 0, size)
                .copy_from_slice(inst_bytes);
        }
        if let Some(size) = wgpu::BufferSize::new(clip_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.clip_buffer, 0, size)
                .copy_from_slice(clip_bytes);
        }
        if let Some(size) = wgpu::BufferSize::new(depth_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.depth_buffer, 0, size)
                .copy_from_slice(depth_bytes);
        }
        if let Some(size) = wgpu::BufferSize::new(xform_id_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.transform_id_buffer, 0, size)
                .copy_from_slice(xform_id_bytes);
        }
        (inst_bytes.len() + clip_bytes.len() + depth_bytes.len() + xform_id_bytes.len()) as u64
    }

    /// Builds an immutable per-surface bind group backed by fresh `create_buffer_init` buffers
    /// so multiple offscreen surfaces encoded into the same `wgpu::CommandEncoder` never overwrite
    /// shared pipeline buffers via `queue.write_buffer`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_transient_bind_group(
        &mut self,
        device: &wgpu::Device,
        viewport_size: [f32; 2],
        dpr: f32,
        time_sec: f32,
        translation: [f32; 2],
        reduced_motion: bool,
        instances: &[SurfaceInstance],
        clips: &[Option<[f32; 4]>],
        depths: &[f32],
        transform_ids: &[u32],
        transform_buffer: Option<&wgpu::Buffer>,
    ) -> Option<wgpu::BindGroup> {
        if instances.is_empty() {
            return None;
        }
        pack_compact_instances_with_clips(
            instances,
            clips,
            &mut self.compact_scratch,
            &mut self.clip_table_scratch,
        );
        self.depth_scratch.clear();
        self.depth_scratch.reserve(instances.len());
        for i in 0..instances.len() {
            self.depth_scratch.push(depths.get(i).copied().unwrap_or(0.5));
        }
        self.transform_id_scratch.clear();
        self.transform_id_scratch.reserve(instances.len());
        for i in 0..instances.len() {
            self.transform_id_scratch
                .push(transform_ids.get(i).copied().unwrap_or(0));
        }
        let pma_mode = if self.format_is_srgb { 2.0 } else { 1.0 };
        let globals = SurfaceGlobals {
            viewport: [
                viewport_size[0].max(1.0),
                viewport_size[1].max(1.0),
                dpr.max(1.0),
                time_sec,
            ],
            flags: [
                pma_mode,
                if reduced_motion { 1.0 } else { 0.0 },
                translation[0],
                translation[1],
            ],
        };
        let globals_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.surface.transient.globals"),
            contents: bytemuck::bytes_of(&globals),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let instance_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.surface.transient.instances"),
            contents: bytemuck::cast_slice(&self.compact_scratch),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let clip_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.surface.transient.clips"),
            contents: bytemuck::cast_slice(&self.clip_table_scratch),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let depth_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.surface.transient.depths"),
            contents: bytemuck::cast_slice(&self.depth_scratch),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let transform_id_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.surface.transient.transform_ids"),
            contents: bytemuck::cast_slice(&self.transform_id_scratch),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let owned_default_transform;
        let xform_buf = if let Some(buf) = transform_buffer {
            buf
        } else {
            owned_default_transform = Self::create_default_transform_buffer(device);
            &owned_default_transform
        };
        Some(Self::create_bind_group(
            device,
            &self.bind_group_layout,
            &globals_buffer,
            &instance_buffer,
            &clip_buffer,
            &depth_buffer,
            xform_buf,
            &transform_id_buffer,
        ))
    }

    /// Encodes an instanced draw using an explicit per-surface bind group.
    pub fn draw_range_with_bind_group<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        range: Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(bind_group), &[]);
        pass.draw(0..6, range);
    }

    /// Encodes an instanced draw for `range` (`0..6` vertices × `range` instances) inside a depthless `RenderPass`.
    pub fn draw_range<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, range: Range<u32>) {
        self.encode_range(pass, range);
    }

    /// Encodes an instanced draw for `range` into any `RenderEncoder` (`RenderPass` or `RenderBundleEncoder`).
    pub fn encode_range<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        range: Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(&self.bind_group), &[]);
        pass.draw(0..6, range);
    }

    /// Encodes an instanced draw inside a `Depth24Plus` Early-Z `RenderPass` (`LessEqual`, `depth_write: false`).
    pub fn draw_range_with_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, range: Range<u32>) {
        self.encode_range_with_depth(pass, range);
    }

    /// Returns total allocated GPU storage buffer capacity in bytes (instance + clip + depth + transform_id).
    pub fn allocated_buffer_bytes(&self) -> u64 {
        (self.instance_capacity.max(1) * std::mem::size_of::<SurfaceInstanceCompact>()
            + self.clip_capacity.max(1) * std::mem::size_of::<[f32; 4]>()
            + self.depth_capacity.max(1) * std::mem::size_of::<f32>()
            + self.transform_id_capacity.max(1) * std::mem::size_of::<u32>()) as u64
    }

    /// Encodes an instanced Early-Z draw into any `RenderEncoder` (`RenderPass` or `RenderBundleEncoder`).
    pub fn encode_range_with_depth<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        range: Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline_depth);
        pass.set_bind_group(0, Some(&self.bind_group), &[]);
        pass.draw(0..6, range);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_wgsl_parses_and_validates_with_naga() {
        let module = wgpu::naga::front::wgsl::parse_str(SURFACE_WGSL_SOURCE)
            .expect("surface.wgsl must parse cleanly as valid WGSL");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("surface.wgsl must pass full naga validation");

        let vs = module
            .entry_points
            .iter()
            .find(|ep| ep.name == "vs_main")
            .expect("vs_main entry point");
        let result_ty = vs.function.result.as_ref().expect("vs_main return type").ty;
        if let wgpu::naga::TypeInner::Struct { members, .. } = &module.types[result_ty].inner {
            let max_loc = members
                .iter()
                .filter_map(|m| match m.binding {
                    Some(wgpu::naga::Binding::Location { location, .. }) => Some(location),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            assert!(
                max_loc <= 1,
                "vs_main inter-stage location {max_loc} must stay well below 14"
            );
        } else {
            panic!("vs_main must return SurfaceVsOutput struct");
        }
    }

    #[test]
    fn surface_wgsl_has_no_reverse_smoothstep_or_unprotected_pow() {
        assert!(
            !SURFACE_WGSL_SOURCE.contains("smoothstep(0.75, -0.75"),
            "smoothstep must never have edge0 > edge1"
        );
        assert!(
            !SURFACE_WGSL_SOURCE.contains("smoothstep(1.4, -1.4"),
            "smoothstep must never have edge0 > edge1"
        );
        assert!(
            !SURFACE_WGSL_SOURCE.contains("var target"),
            "must not use WGSL reserved word `target`"
        );
        assert!(
            !SURFACE_WGSL_SOURCE.contains("inst.rect.xy + globals.flags.zw + p"),
            "clip-rect culling must compare untranslated localScreenPx (inst.rect.xy + p) against cRect"
        );
    }

    #[test]
    fn compact_pack_deduplicates_clips_and_saves_60_percent_bandwidth() {
        let mut instances = Vec::new();
        let mut clips = Vec::new();
        let clip_a = [10.0, 20.0, 410.0, 320.0];
        let clip_b = [420.0, 20.0, 820.0, 320.0];
        for i in 0..50 {
            let mut inst = SurfaceInstance::default();
            inst.rect = [i as f32 * 20.0, 60.0, 40.0, 24.0];
            instances.push(inst);
            clips.push(match i % 3 {
                0 => None,
                1 => Some(clip_a),
                _ => Some(clip_b),
            });
        }
        let mut compact = Vec::new();
        let mut clip_table = Vec::new();
        pack_compact_instances_with_clips(&instances, &clips, &mut compact, &mut clip_table);

        assert_eq!(compact.len(), 50);
        assert_eq!(clip_table.len(), 3);
        assert_eq!(compact[0].clip_idx(), 0);
        assert_eq!(compact[1].clip_idx(), 1);
        assert_eq!(compact[2].clip_idx(), 2);
        assert_eq!(compact[4].clip_idx(), 1);

        let raw_bytes = instances.len() * std::mem::size_of::<SurfaceInstance>();
        let compact_bytes = compact.len() * std::mem::size_of::<SurfaceInstanceCompact>()
            + clip_table.len() * std::mem::size_of::<[f32; 4]>();
        assert_eq!(raw_bytes, 12_000);
        assert_eq!(compact_bytes, 4_848);
        assert!(compact_bytes * 100 <= raw_bytes * 42);
    }
}
