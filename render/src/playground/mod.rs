mod triangle;
mod ui;

use bytemuck::bytes_of;
use eui::SharedFontAtlas;
use math::UiMesh;
use wgpu::util::DeviceExt;

pub use triangle::TriangleRenderer;
use ui::UiRenderer;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniformRaw {
    pub view_proj: [[f32; 4]; 4],
}

impl CameraUniformRaw {
    pub fn identity() -> Self {
        Self {
            view_proj: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }
}

pub struct PlaygroundRenderer {
    triangle: TriangleRenderer,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    ui: UiRenderer,
}

impl PlaygroundRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        font_atlas: SharedFontAtlas,
    ) -> Self {
        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.playground.camera_bind_group_layout"),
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

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.camera_buffer"),
            contents: bytes_of(&CameraUniformRaw::identity()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.camera_bind_group"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let triangle = TriangleRenderer::new(device, surface_format, &camera_bind_group_layout);
        let ui = UiRenderer::new(device, surface_format, font_atlas);

        Self {
            triangle,
            camera_buffer,
            camera_bind_group,
            ui,
        }
    }

    pub fn update_viewport(&self, queue: &wgpu::Queue, width: f32, height: f32) {
        self.ui.update_screen_uniform(queue, width, height);
    }

    pub fn update_camera(&self, queue: &wgpu::Queue, uniform: &CameraUniformRaw) {
        queue.write_buffer(&self.camera_buffer, 0, bytes_of(uniform));
    }

    pub fn update_ui(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &UiMesh) {
        self.ui.ensure_font_texture(device, queue);
        self.ui.upload_mesh(device, mesh);
    }

    pub fn render(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render.playground.render_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.05,
                        g: 0.08,
                        b: 0.12,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        self.triangle.draw(&mut pass, &self.camera_bind_group);
        self.ui.render(&mut pass);
    }
}
