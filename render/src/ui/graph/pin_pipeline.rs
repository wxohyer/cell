//! Single-batch 32-byte [`GraphPinInstance`] SDF GPU pipeline.

use bytemuck::{bytes_of, cast_slice};
use cell_graphics::{GraphCameraUniform, GraphPinInstance};
use wgpu::util::DeviceExt;

use crate::ui::surface::EARLY_Z_DEPTH_FORMAT;

pub const GRAPH_PIN_WGSL_SOURCE: &str = include_str!("pin.wgsl");

const INITIAL_PIN_CAPACITY: usize = 256;

/// Single-batch instanced SDF renderer for graph pins & reroute dots.
pub struct GraphPinPipeline {
    pipeline_depth: wgpu::RenderPipeline,
    pipeline_no_depth: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    camera_buffer: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    instance_count: u32,
    bind_group: wgpu::BindGroup,
}

impl GraphPinPipeline {
    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.graph.pin.instances"),
            size: (capacity.max(1) * std::mem::size_of::<GraphPinInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        camera_buffer: &wgpu::Buffer,
        instance_buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.graph.pin.bind_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instance_buffer.as_entire_binding(),
                },
            ],
        })
    }

    fn build_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        depth_stencil: Option<wgpu::DepthStencilState>,
        label: &'static str,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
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
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.graph.pin.shader"),
            source: wgpu::ShaderSource::Wgsl(GRAPH_PIN_WGSL_SOURCE.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.graph.pin.bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<GraphCameraUniform>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<GraphPinInstance>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.graph.pin.pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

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
            "render.ui.graph.pin.pipeline.depth",
        );

        let pipeline_no_depth = Self::build_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            None,
            "render.ui.graph.pin.pipeline.no_depth",
        );

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.graph.pin.camera"),
            contents: bytes_of(&GraphCameraUniform::default()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let instance_capacity = INITIAL_PIN_CAPACITY;
        let instance_buffer = Self::create_instance_buffer(device, instance_capacity);
        let bind_group =
            Self::create_bind_group(device, &bind_group_layout, &camera_buffer, &instance_buffer);

        Self {
            pipeline_depth,
            pipeline_no_depth,
            bind_group_layout,
            camera_buffer,
            instance_buffer,
            instance_capacity,
            instance_count: 0,
            bind_group,
        }
    }

    pub fn write_camera(&self, queue: &wgpu::Queue, camera: &GraphCameraUniform) {
        queue.write_buffer(&self.camera_buffer, 0, bytes_of(camera));
    }

    pub fn upload_pins(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pins: &[GraphPinInstance],
    ) -> u64 {
        self.instance_count = pins.len() as u32;
        if pins.is_empty() {
            return 0;
        }
        if pins.len() > self.instance_capacity {
            let next_cap = pins.len().next_power_of_two().max(INITIAL_PIN_CAPACITY);
            self.instance_buffer = Self::create_instance_buffer(device, next_cap);
            self.instance_capacity = next_cap;
            self.bind_group = Self::create_bind_group(
                device,
                &self.bind_group_layout,
                &self.camera_buffer,
                &self.instance_buffer,
            );
        }
        let bytes = cast_slice(pins);
        queue.write_buffer(&self.instance_buffer, 0, bytes);
        bytes.len() as u64
    }

    /// Returns total allocated GPU storage buffer capacity in bytes (`instance_buffer`).
    pub fn allocated_buffer_bytes(&self) -> u64 {
        (self.instance_capacity.max(1) * std::mem::size_of::<GraphPinInstance>()) as u64
    }

    pub fn draw_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        if self.instance_count == 0 {
            return 0;
        }
        pass.set_pipeline(&self.pipeline_depth);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, 0..self.instance_count);
        1
    }

    pub fn draw_no_depth<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        if self.instance_count == 0 {
            return 0;
        }
        pass.set_pipeline(&self.pipeline_no_depth);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, 0..self.instance_count);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::GRAPH_PIN_WGSL_SOURCE;

    #[test]
    fn pin_wgsl_passes_naga_validation() {
        let module = wgpu::naga::front::wgsl::parse_str(GRAPH_PIN_WGSL_SOURCE)
            .expect("pin.wgsl must parse cleanly");
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .expect("pin.wgsl must pass full Naga validation");

        let names: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        for expected in ["vs_main", "fs_main"] {
            assert!(
                names.contains(&expected),
                "pin.wgsl missing entry point {expected}"
            );
        }
    }
}
