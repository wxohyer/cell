//! Sparse Class-C `BorderBeam` instanced overlay pipeline (zero bloat on `SurfaceInstanceCompact`).

use std::ops::Range;

use cell_graphics::{BorderBeamInstance, SurfaceGlobals};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, BlendState, Buffer, BufferBindingType, BufferDescriptor,
    BufferUsages, ColorTargetState, ColorWrites, CompareFunction, DepthStencilState, Device,
    FragmentState, MultisampleState, PipelineLayoutDescriptor, PrimitiveState, Queue, RenderPass,
    RenderPipeline, RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    StencilState, TextureFormat, VertexState,
};

use super::EARLY_Z_DEPTH_FORMAT;

pub const BORDER_BEAM_WGSL: &str = include_str!("border_beam.wgsl");

const INITIAL_INSTANCE_CAPACITY: usize = 16;

pub struct BorderBeamPipeline {
    pipeline: RenderPipeline,
    pipeline_depth: RenderPipeline,
    bind_group_layout: BindGroupLayout,
    globals_buffer: Buffer,
    instance_buffer: Buffer,
    depth_buffer: Buffer,
    bind_group: BindGroup,
    instance_capacity: usize,
    instance_count: u32,
    fallback_depths: Vec<f32>,
}

impl BorderBeamPipeline {
    pub fn new(device: &Device, target_format: TextureFormat) -> Self {
        Self::new_with_cache(device, target_format, None)
    }

    pub fn new_with_cache(
        device: &Device,
        target_format: TextureFormat,
        cache: Option<&wgpu::PipelineCache>,
    ) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("cell_ui_border_beam_shader"),
            source: ShaderSource::Wgsl(BORDER_BEAM_WGSL.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("cell_ui_border_beam_bgl"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("cell_ui_border_beam_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let make_pipeline = |label: &'static str, depth_stencil: Option<DepthStencilState>| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(ColorTargetState {
                        format: target_format,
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
        };

        let pipeline = make_pipeline("cell_ui_border_beam_pipeline", None);
        let pipeline_depth = make_pipeline(
            "cell_ui_border_beam_pipeline_depth",
            Some(DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::LessEqual),
                stencil: StencilState::default(),
                bias: Default::default(),
            }),
        );

        let globals_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("cell_ui_border_beam_globals"),
            size: std::mem::size_of::<SurfaceGlobals>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instance_buffer = Self::create_instance_buffer(device, INITIAL_INSTANCE_CAPACITY);
        let depth_buffer = Self::create_depth_buffer(device, INITIAL_INSTANCE_CAPACITY);
        let bind_group = Self::create_bind_group(
            device,
            &bind_group_layout,
            &globals_buffer,
            &instance_buffer,
            &depth_buffer,
        );

        Self {
            pipeline,
            pipeline_depth,
            bind_group_layout,
            globals_buffer,
            instance_buffer,
            depth_buffer,
            bind_group,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            instance_count: 0,
            fallback_depths: Vec::new(),
        }
    }

    fn create_instance_buffer(device: &Device, capacity: usize) -> Buffer {
        let size = (capacity.max(1) * std::mem::size_of::<BorderBeamInstance>()) as u64;
        device.create_buffer(&BufferDescriptor {
            label: Some("cell_ui_border_beam_instances"),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_depth_buffer(device: &Device, capacity: usize) -> Buffer {
        let size = (capacity.max(1) * std::mem::size_of::<f32>()) as u64;
        device.create_buffer(&BufferDescriptor {
            label: Some("cell_ui_border_beam_depths"),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_bind_group(
        device: &Device,
        layout: &BindGroupLayout,
        globals: &Buffer,
        instances: &Buffer,
        depths: &Buffer,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("cell_ui_border_beam_bg"),
            layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: instances.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: depths.as_entire_binding(),
                },
            ],
        })
    }

    pub fn upload_globals(&self, queue: &Queue, globals: SurfaceGlobals) {
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
    }

    fn ensure_instance_capacity(&mut self, device: &Device, count: usize) {
        if count > self.instance_capacity {
            let new_cap = count.next_power_of_two().max(INITIAL_INSTANCE_CAPACITY);
            self.instance_buffer = Self::create_instance_buffer(device, new_cap);
            self.depth_buffer = Self::create_depth_buffer(device, new_cap);
            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.globals_buffer,
                &self.instance_buffer,
                &self.depth_buffer,
            );
            self.instance_capacity = new_cap;
        }
    }

    pub fn upload_instances(
        &mut self,
        device: &Device,
        queue: &Queue,
        instances: &[BorderBeamInstance],
        depths: &[f32],
    ) {
        self.instance_count = instances.len() as u32;
        if instances.is_empty() {
            return;
        }
        self.ensure_instance_capacity(device, instances.len());
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(instances));
        if depths.len() == instances.len() {
            queue.write_buffer(&self.depth_buffer, 0, bytemuck::cast_slice(depths));
        } else {
            self.fallback_depths.clear();
            self.fallback_depths.resize(instances.len(), 0.5_f32);
            queue.write_buffer(
                &self.depth_buffer,
                0,
                bytemuck::cast_slice(&self.fallback_depths),
            );
        }
    }

    pub fn upload_instances_staged(
        &mut self,
        device: &Device,
        belt: &mut wgpu::util::StagingBelt,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[BorderBeamInstance],
        depths: &[f32],
    ) -> u64 {
        self.instance_count = instances.len() as u32;
        if instances.is_empty() {
            return 0;
        }
        self.ensure_instance_capacity(device, instances.len());
        let inst_bytes: &[u8] = bytemuck::cast_slice(instances);
        if let Some(size) = wgpu::BufferSize::new(inst_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.instance_buffer, 0, size)
                .copy_from_slice(inst_bytes);
        }
        let depth_bytes: &[u8] = if depths.len() == instances.len() {
            bytemuck::cast_slice(depths)
        } else {
            self.fallback_depths.clear();
            self.fallback_depths.resize(instances.len(), 0.5_f32);
            bytemuck::cast_slice(&self.fallback_depths)
        };
        if let Some(size) = wgpu::BufferSize::new(depth_bytes.len() as u64) {
            belt.write_buffer(encoder, &self.depth_buffer, 0, size)
                .copy_from_slice(depth_bytes);
        }
        (inst_bytes.len() + depth_bytes.len()) as u64
    }

    /// Builds an immutable per-surface bind group so multiple offscreen surfaces encoded into the
    /// same `wgpu::CommandEncoder` never overwrite shared pipeline buffers via `queue.write_buffer`.
    pub fn create_transient_bind_group(
        &mut self,
        device: &Device,
        globals: SurfaceGlobals,
        instances: &[BorderBeamInstance],
        depths: &[f32],
    ) -> Option<BindGroup> {
        use wgpu::util::DeviceExt;
        if instances.is_empty() {
            return None;
        }
        let globals_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cell_ui_border_beam_transient_globals"),
            contents: bytemuck::bytes_of(&globals),
            usage: BufferUsages::UNIFORM,
        });
        let instance_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cell_ui_border_beam_transient_instances"),
            contents: bytemuck::cast_slice(instances),
            usage: BufferUsages::STORAGE,
        });
        let depth_slice: &[f32] = if depths.len() == instances.len() {
            depths
        } else {
            self.fallback_depths.clear();
            self.fallback_depths.resize(instances.len(), 0.5_f32);
            &self.fallback_depths
        };
        let depth_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cell_ui_border_beam_transient_depths"),
            contents: bytemuck::cast_slice(depth_slice),
            usage: BufferUsages::STORAGE,
        });
        Some(Self::create_bind_group(
            device,
            &self.bind_group_layout,
            &globals_buffer,
            &instance_buffer,
            &depth_buffer,
        ))
    }

    pub fn draw_range_with_bind_group<'a>(
        &'a self,
        pass: &mut RenderPass<'a>,
        bind_group: &'a BindGroup,
        instance_count: u32,
        range: Range<u32>,
    ) {
        if range.is_empty() || range.end > instance_count {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(bind_group), &[]);
        pass.draw(0..6, range);
    }

    pub fn draw_range<'a>(&'a self, pass: &mut RenderPass<'a>, range: Range<u32>) {
        self.encode_range(pass, range);
    }

    pub fn encode_range<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        range: Range<u32>,
    ) {
        if range.is_empty() || range.end > self.instance_count {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(&self.bind_group), &[]);
        pass.draw(0..6, range);
    }

    pub fn draw_range_with_depth<'a>(&'a self, pass: &mut RenderPass<'a>, range: Range<u32>) {
        self.encode_range_with_depth(pass, range);
    }

    pub fn encode_range_with_depth<'a, P: wgpu::util::RenderEncoder<'a> + ?Sized>(
        &'a self,
        pass: &mut P,
        range: Range<u32>,
    ) {
        if range.is_empty() || range.end > self.instance_count {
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
    fn border_beam_wgsl_parses_and_validates_with_naga() {
        let module = wgpu::naga::front::wgsl::parse_str(BORDER_BEAM_WGSL)
            .expect("border_beam.wgsl must parse cleanly");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("border_beam.wgsl must validate under baseline WebGPU capabilities");
    }
}
