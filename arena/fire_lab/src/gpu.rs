use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::flow::Flow;

pub const GRID: [u32; 3] = [64, 96, 64];
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Uniform {
    pub eye: [f32; 4],
    pub forward: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub optics: [f32; 4],
    pub simulation: [f32; 4],
    pub control: [u32; 4],
    pub stage_light: [f32; 4],
}

pub struct FireGpu {
    pub device: Arc<wgpu::Device>,
    uniform: wgpu::Buffer,
    transport: wgpu::ComputePipeline,
    flow: Flow,
    preview: wgpu::RenderPipeline,
    transport_groups: [wgpu::BindGroup; 2],
    preview_groups: [wgpu::BindGroup; 2],
    current: usize,
}

impl FireGpu {
    pub fn new(device: Arc<wgpu::Device>, queue: &wgpu::Queue) -> Self {
        let shader = |label, source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let transport_shader = shader(
            "fire scalar transport",
            concat!(include_str!("field.wgsl"), include_str!("transport.wgsl")),
        );
        let preview_shader = shader(
            "fire volume preview",
            concat!(include_str!("field.wgsl"), include_str!("preview.wgsl")),
        );
        let transport = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fire scalar transport"),
            layout: None,
            module: &transport_shader,
            entry_point: Some("transport"),
            compilation_options: Default::default(),
            cache: None,
        });
        let preview = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fire volume preview"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &preview_shader,
                entry_point: Some("fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &preview_shader,
                entry_point: Some("preview"),
                compilation_options: Default::default(),
                targets: &[Some(TARGET_FORMAT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fire frame parameters"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fire trilinear sampling"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let fields: [wgpu::TextureView; 2] = std::array::from_fn(|_| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("fire smoke and heat volume"),
                    size: wgpu::Extent3d {
                        width: GRID[0],
                        height: GRID[1],
                        depth_or_array_layers: GRID[2],
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let common_entries = |index: usize| {
            [
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&fields[index]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ]
        };
        let flow = Flow::new(&device, &uniform, &sampler, &fields);
        let transport_layout = transport.get_bind_group_layout(0);
        let transport_groups = std::array::from_fn(|index| {
            let [parameters, old, sampler] = common_entries(index);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fire transport fields"),
                layout: &transport_layout,
                entries: &[
                    parameters,
                    old,
                    sampler,
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&fields[1 - index]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&flow.velocity[1 - index]),
                    },
                ],
            })
        });
        let spectrum = crate::engine::blackbody_lut::create_blackbody_texture(&device, queue)
            .create_view(&Default::default());
        let preview_layout = preview.get_bind_group_layout(0);
        let preview_groups = std::array::from_fn(|index| {
            let [parameters, field, sampler] = common_entries(index);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fire preview field"),
                layout: &preview_layout,
                entries: &[
                    parameters,
                    field,
                    sampler,
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&spectrum),
                    },
                ],
            })
        });
        Self {
            device,
            uniform,
            transport,
            flow,
            preview,
            transport_groups,
            preview_groups,
            current: 0,
        }
    }

    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        uniform: &Uniform,
        updates_field: bool,
    ) {
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(uniform));
        let mut visible = self.current;
        if updates_field {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("advect campfire volume"),
                timestamp_writes: None,
            });
            self.flow
                .encode(&mut pass, self.current, uniform.control[0] != 0);
            pass.set_pipeline(&self.transport);
            pass.set_bind_group(0, &self.transport_groups[self.current], &[]);
            let [x, y, z] = GRID.map(|size| size.div_ceil(4));
            pass.dispatch_workgroups(x, y, z);
            visible = 1 - self.current;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ray march campfire"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.preview);
        pass.set_bind_group(0, &self.preview_groups[visible], &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn submitted(&mut self) {
        self.current = 1 - self.current;
    }
}
