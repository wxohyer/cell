use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyboxVertex {
    position: [f32; 3],
}

impl SkyboxVertex {
    fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        const ATTRS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkyboxVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
}

const SKYBOX_VERTICES: &[SkyboxVertex] = &[
    SkyboxVertex {
        position: [-1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, 1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [-1.0, -1.0, -1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, 1.0],
    },
    SkyboxVertex {
        position: [1.0, -1.0, -1.0],
    },
];

const SKYBOX_VERTEX_COUNT: u32 = SKYBOX_VERTICES.len() as u32;

pub struct SkyboxRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
}

impl SkyboxRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skybox.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.playground.skybox_pipeline_layout"),
            bind_group_layouts: &[camera_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.skybox_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[SkyboxVertex::layout()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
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
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.skybox_vertices"),
            contents: bytemuck::cast_slice(SKYBOX_VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            pipeline,
            vertex_buffer,
        }
    }

    pub fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, camera_bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..SKYBOX_VERTEX_COUNT, 0..1);
    }
}
