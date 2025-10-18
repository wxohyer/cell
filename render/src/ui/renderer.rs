use std::mem;

use bytemuck::{Pod, Zeroable};
use eui::SharedFontAtlas;
use math::{Color32, UiMesh, Vec2, Vertex};
use wgpu::{SurfaceError, TextureFormat, util::DeviceExt};

use crate::core::context::RenderContext;

/// Renderer responsible for translating [`UiMesh`] data into GPU draw calls.
///
/// The implementation owns the render pipeline, font atlas texture and the
/// transient vertex/index buffers required to render a full UI frame.
pub struct UiRenderer {
    surface_format: TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    font_bind_group_layout: wgpu::BindGroupLayout,
    font_bind_group: wgpu::BindGroup,
    glyph_texture: wgpu::Texture,
    glyph_texture_view: wgpu::TextureView,
    glyph_sampler: wgpu::Sampler,
    glyph_texture_size: (u32, u32),
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    num_indices: u32,
    font_atlas: SharedFontAtlas,
    size: (u32, u32),
    clear_color: wgpu::Color,
}

impl UiRenderer {
    /// Creates a renderer using the given swap-chain format and viewport size.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: TextureFormat,
        width: u32,
        height: u32,
        font_atlas: SharedFontAtlas,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.uniform_layout"),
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

        let font_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.ui.font_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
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

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.pipeline_layout"),
            bind_group_layouts: &[&uniform_layout, &font_bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[GpuVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.screen_uniform"),
            size: mem::size_of::<ScreenUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
            label: Some("render.ui.screen_bind_group"),
        });

        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.glyph_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let (glyph_texture, glyph_texture_view, glyph_texture_size) =
            Self::create_font_texture(device, queue, &font_atlas);

        let font_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &font_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&glyph_texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&glyph_sampler),
                },
            ],
            label: Some("render.ui.font_bind_group"),
        });

        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.vertex_buffer"),
            size: 4,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });

        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.index_buffer"),
            size: 4,
            usage: wgpu::BufferUsages::INDEX,
            mapped_at_creation: false,
        });

        let mut renderer = Self {
            surface_format,
            pipeline,
            uniform_buffer,
            uniform_bind_group,
            font_bind_group_layout,
            font_bind_group,
            glyph_texture,
            glyph_texture_view,
            glyph_sampler,
            glyph_texture_size,
            vertex_buffer,
            index_buffer,
            num_indices: 0,
            font_atlas,
            size: (width.max(1), height.max(1)),
            clear_color: wgpu::Color {
                r: 0.06,
                g: 0.07,
                b: 0.09,
                a: 1.0,
            },
        };

        renderer.update_uniforms(queue);
        renderer
    }

    /// Sets the clear color for the UI render pass.
    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear_color = color;
    }

    /// Resizes the viewport, updating the screen uniform used by shaders.
    pub fn resize(&mut self, queue: &wgpu::Queue, width: u32, height: u32) {
        let new_size = (width.max(1), height.max(1));
        if self.size != new_size {
            self.size = new_size;
            self.update_uniforms(queue);
        }
    }

    /// Renders the provided mesh using the resources stored in the renderer.
    pub fn render(&mut self, ctx: &RenderContext, mesh: UiMesh) -> Result<(), SurfaceError> {
        let device = ctx.device();
        let queue = ctx.queue();
        if let Some(config) = ctx.surface_config() {
            self.resize(queue, config.width, config.height);
        }

        self.ensure_font_texture(device, queue);
        self.upload_mesh(device, mesh);

        let surface = ctx
            .surface()
            .expect("UiRenderer::render requires a surface on the context");
        let output = surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("render.ui.encoder"),
        });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.font_bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            if self.num_indices > 0 {
                pass.draw_indexed(0..self.num_indices, 0, 0..1);
            }
        }

        queue.submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }

    fn update_uniforms(&self, queue: &wgpu::Queue) {
        let uniform = ScreenUniform {
            size: [self.size.0 as f32, self.size.1 as f32],
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    fn ensure_font_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut atlas = self.font_atlas.borrow_mut();
        let (width, height) = atlas.texture_dimensions();
        if width == 0 || height == 0 {
            return;
        }

        let needs_resize = self.glyph_texture_size != (width, height);
        if needs_resize {
            self.glyph_texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.ui.glyph_atlas"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.glyph_texture_view = self
                .glyph_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.font_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                layout: &self.font_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.glyph_texture_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.glyph_sampler),
                    },
                ],
                label: Some("render.ui.font_bind_group"),
            });
            self.glyph_texture_size = (width, height);
        }

        if needs_resize || atlas.take_dirty() {
            let data = atlas.texture_data();
            if !data.is_empty() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.glyph_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    fn upload_mesh(&mut self, device: &wgpu::Device, mesh: UiMesh) {
        let mut vertices = Vec::with_capacity(mesh.vertices.len() + mesh.glyphs.len() * 4);
        for vertex in mesh.vertices {
            vertices.push(GpuVertex::from_geometry(vertex));
        }

        let mut indices = mesh.indices;
        let mut base_index = vertices.len() as u32;
        for glyph in mesh.glyphs {
            let quad_vertices = GpuVertex::textured_quad(
                glyph.min,
                glyph.max,
                glyph.uv_min,
                glyph.uv_max,
                glyph.color,
                glyph.clip_min,
                glyph.clip_max,
            );
            vertices.extend_from_slice(&quad_vertices);
            indices.extend_from_slice(&[
                base_index,
                base_index + 1,
                base_index + 2,
                base_index,
                base_index + 2,
                base_index + 3,
            ]);
            base_index += 4;
        }

        if vertices.is_empty() {
            self.num_indices = 0;
            return;
        }

        self.vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        self.index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        self.num_indices = indices.len() as u32;
    }

    fn create_font_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        atlas: &SharedFontAtlas,
    ) -> (wgpu::Texture, wgpu::TextureView, (u32, u32)) {
        let mut atlas_ref = atlas.borrow_mut();
        let (mut width, mut height) = atlas_ref.texture_dimensions();
        if width == 0 {
            width = 1;
        }
        if height == 0 {
            height = 1;
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.ui.glyph_atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        if !atlas_ref.texture_data().is_empty() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                atlas_ref.texture_data(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        atlas_ref.take_dirty();
        drop(atlas_ref);

        (texture, view, (width, height))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 2],
    color: [f32; 4],
    uv: [f32; 2],
    mode: f32,
    clip_min: [f32; 2],
    clip_max: [f32; 2],
    data: [f32; 4],
}

impl GpuVertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 44,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 52,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }

    fn from_geometry(vertex: Vertex) -> Self {
        let [r, g, b, a] = vertex.color.to_rgba();
        Self {
            position: [vertex.pos.x, vertex.pos.y],
            color: [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ],
            uv: [vertex.uv.x, vertex.uv.y],
            mode: vertex.mode,
            clip_min: [vertex.clip_min.x, vertex.clip_min.y],
            clip_max: [vertex.clip_max.x, vertex.clip_max.y],
            data: vertex.data,
        }
    }

    fn textured_quad(
        min: Vec2,
        max: Vec2,
        uv_min: Vec2,
        uv_max: Vec2,
        color: Color32,
        clip_min: Vec2,
        clip_max: Vec2,
    ) -> [Self; 4] {
        let [r, g, b, a] = color.to_rgba();
        let base = [
            (Vec2::new(min.x, min.y), Vec2::new(uv_min.x, uv_min.y)),
            (Vec2::new(max.x, min.y), Vec2::new(uv_max.x, uv_min.y)),
            (Vec2::new(max.x, max.y), Vec2::new(uv_max.x, uv_max.y)),
            (Vec2::new(min.x, max.y), Vec2::new(uv_min.x, uv_max.y)),
        ];
        base.map(|(pos, uv)| Self {
            position: [pos.x, pos.y],
            color: [
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ],
            uv: [uv.x, uv.y],
            mode: 1.0,
            clip_min: [clip_min.x, clip_min.y],
            clip_max: [clip_max.x, clip_max.y],
            data: [0.0; 4],
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ScreenUniform {
    size: [f32; 2],
}
