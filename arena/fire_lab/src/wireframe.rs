//! 在舞台渲染阶段绘制可被不透明模型遮挡的发射器线框。

use std::sync::Arc;

use math::core::Mat4;

const ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];

pub(super) struct Wireframe {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    uploaded_camera: Option<Mat4>,
    group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    uploaded: Arc<[[f32; 3]]>,
}

impl Wireframe {
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("发射器线框"),
            source: wgpu::ShaderSource::Wgsl(include_str!("wireframe.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("发射器线框"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<[f32; 3]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &ATTRIBUTES,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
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
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("发射器线框相机"),
            size: size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("发射器线框相机"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        Self {
            pipeline,
            camera,
            uploaded_camera: None,
            group,
            vertices: Self::vertex_buffer(device, 256),
            uploaded: Arc::default(),
        }
    }

    fn vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("发射器线框顶点"),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vertices: &Arc<[[f32; 3]]>,
        view_projection: Mat4,
    ) {
        // 固定视角播放时复用相机参数，和不动的线框一样无需重新上传。
        if self.uploaded_camera != Some(view_projection) {
            queue.write_buffer(
                &self.camera,
                0,
                bytemuck::bytes_of(&view_projection.to_cols_array_2d()),
            );
            self.uploaded_camera = Some(view_projection);
        }
        if !Arc::ptr_eq(&self.uploaded, vertices) {
            let bytes = bytemuck::cast_slice(&vertices[..]);
            let size = bytes.len() as u64;
            if size > self.vertices.size() {
                self.vertices = Self::vertex_buffer(device, size.next_power_of_two());
            }
            queue.write_buffer(&self.vertices, 0, bytes);
            self.uploaded = Arc::clone(vertices);
        }
    }

    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..self.uploaded.len() as u32, 0..1);
    }
}
