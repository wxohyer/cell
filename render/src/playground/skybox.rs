use bytemuck::bytes_of;
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, Default)]
pub struct SkyboxGradient {
    pub top_color: [f32; 3],
    pub bottom_color: [f32; 3],
}

impl SkyboxGradient {
    fn to_raw(self) -> SkyboxParamsRaw {
        SkyboxParamsRaw {
            top_color: [self.top_color[0], self.top_color[1], self.top_color[2], 1.0],
            bottom_color: [
                self.bottom_color[0],
                self.bottom_color[1],
                self.bottom_color[2],
                1.0,
            ],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyboxParamsRaw {
    top_color: [f32; 4],
    bottom_color: [f32; 4],
}

pub struct SkyboxRenderer {
    pipeline: wgpu::RenderPipeline,
    _params_buffer: wgpu::Buffer,
    _params_bind_group_layout: wgpu::BindGroupLayout,
    params_bind_group: wgpu::BindGroup,
    gradient: SkyboxGradient,
}

impl SkyboxRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        camera_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let gradient = SkyboxGradient {
            top_color: [0.05, 0.09, 0.18],
            bottom_color: [0.35, 0.45, 0.65],
        };
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.skybox.params_buffer"),
            contents: bytes_of(&gradient.to_raw()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let params_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.skybox.params_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let params_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.skybox.params_bind_group"),
            layout: &params_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params_buffer.as_entire_binding(),
            }],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.skybox.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skybox.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.playground.skybox.pipeline_layout"),
            bind_group_layouts: &[camera_layout, &params_bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.skybox.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            _params_buffer: params_buffer,
            _params_bind_group_layout: params_bind_group_layout,
            params_bind_group,
            gradient,
        }
    }

    pub fn clear_color(&self) -> wgpu::Color {
        wgpu::Color {
            r: self.gradient.bottom_color[0] as f64,
            g: self.gradient.bottom_color[1] as f64,
            b: self.gradient.bottom_color[2] as f64,
            a: 1.0,
        }
    }

    pub fn render<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        camera_bind_group: &'a wgpu::BindGroup,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, camera_bind_group, &[]);
        pass.set_bind_group(1, &self.params_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
