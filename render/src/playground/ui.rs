use bytemuck::{Pod, Zeroable};
use eui::{SharedFontAtlas, SharedImageAtlas};
use math::{Color32, UiDrawKind, UiMesh, Vec2, Vertex};
use std::ops::Range;
use wgpu::util::DeviceExt;

pub struct UiRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: Option<wgpu::Buffer>,
    index_buffer: Option<wgpu::Buffer>,
    num_indices: u32,
    draw_ranges: Vec<Range<u32>>,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    font_bind_group_layout: wgpu::BindGroupLayout,
    font_bind_group: wgpu::BindGroup,
    glyph_texture: wgpu::Texture,
    glyph_texture_view: wgpu::TextureView,
    glyph_sampler: wgpu::Sampler,
    glyph_texture_size: (u32, u32),
    font_atlas: SharedFontAtlas,
    image_bind_group_layout: wgpu::BindGroupLayout,
    image_bind_group: wgpu::BindGroup,
    image_texture: wgpu::Texture,
    image_texture_view: wgpu::TextureView,
    image_sampler: wgpu::Sampler,
    image_texture_size: (u32, u32),
    image_atlas: SharedImageAtlas,
    surface_format: wgpu::TextureFormat,
}

impl UiRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        font_atlas: SharedFontAtlas,
        image_atlas: SharedImageAtlas,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.playground.ui_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.ui_uniform_layout"),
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

        let font_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.ui_font_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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

        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.playground.ui_image_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
            label: Some("render.playground.ui_pipeline_layout"),
            bind_group_layouts: &[
                Some(&uniform_layout),
                Some(&font_layout),
                Some(&image_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.playground.ui_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[GpuVertex::layout()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.playground.ui_uniform_buffer"),
            size: std::mem::size_of::<ScreenUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.ui_uniform_bind_group"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.ui_glyph_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let glyph_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.ui_glyph_texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let glyph_texture_view = glyph_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let font_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.ui_font_bind_group"),
            layout: &font_layout,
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
        });

        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.playground.ui_image_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let image_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.playground.ui_image_texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let image_texture_view = image_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let image_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.playground.ui_image_bind_group"),
            layout: &image_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&image_texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&image_sampler),
                },
            ],
        });

        Self {
            pipeline,
            vertex_buffer: None,
            index_buffer: None,
            num_indices: 0,
            draw_ranges: Vec::new(),
            uniform_buffer,
            uniform_bind_group,
            font_bind_group_layout: font_layout,
            font_bind_group,
            glyph_texture,
            glyph_texture_view,
            glyph_sampler,
            glyph_texture_size: (1, 1),
            font_atlas,
            image_bind_group_layout: image_layout,
            image_bind_group,
            image_texture,
            image_texture_view,
            image_sampler,
            image_texture_size: (1, 1),
            image_atlas,
            surface_format,
        }
    }

    #[allow(dead_code)]
    pub fn surface_format(&self) -> wgpu::TextureFormat {
        self.surface_format
    }

    pub fn update_screen_uniform(&self, queue: &wgpu::Queue, width: f32, height: f32) {
        let uniform = ScreenUniform {
            size: [width, height],
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    pub fn ensure_font_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut atlas = self.font_atlas.borrow_mut();
        let (mut width, mut height) = atlas.texture_dimensions();
        width = width.max(1);
        height = height.max(1);

        let needs_resize = self.glyph_texture_size != (width, height);
        if needs_resize {
            self.glyph_texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.playground.ui_glyph_texture"),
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
                label: Some("render.playground.ui_font_bind_group"),
            });
            self.glyph_texture_size = (width, height);
        }

        if needs_resize || atlas.take_dirty() {
            let data = atlas.texture_data();
            if !data.is_empty() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfoBase {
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

    pub fn ensure_image_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let mut atlas = self.image_atlas.borrow_mut();
        let (mut width, mut height) = atlas.texture_dimensions();
        width = width.max(1);
        height = height.max(1);

        let needs_resize = self.image_texture_size != (width, height);
        if needs_resize {
            self.image_texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.playground.ui_image_texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.image_texture_view = self
                .image_texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.image_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.playground.ui_image_bind_group"),
                layout: &self.image_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.image_texture_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                    },
                ],
            });
            self.image_texture_size = (width, height);
        }

        if needs_resize || atlas.take_dirty() {
            let data = atlas.texture_data();
            if !data.is_empty() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfoBase {
                        texture: &self.image_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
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

    pub fn upload_mesh(&mut self, device: &wgpu::Device, mesh: &UiMesh) {
        let mut vertices =
            Vec::with_capacity(mesh.vertices.len().saturating_add(mesh.glyphs.len() * 4));
        for vertex in &mesh.vertices {
            vertices.push(GpuVertex::from_geometry(vertex));
        }

        let mut indices = mesh.indices.clone();
        let geometry_index_count = indices.len() as u32;
        let mut base_index = vertices.len() as u32;
        for glyph in &mesh.glyphs {
            let min = glyph.min;
            let max = glyph.max;
            let color = glyph.color;
            let clip_min = glyph.clip_min;
            let clip_max = glyph.clip_max;
            let quad_vertices = [
                GpuVertex::textured(min, color, glyph.uv_min, clip_min, clip_max),
                GpuVertex::textured(
                    Vec2::new(max.x, min.y),
                    color,
                    Vec2::new(glyph.uv_max.x, glyph.uv_min.y),
                    clip_min,
                    clip_max,
                ),
                GpuVertex::textured(max, color, glyph.uv_max, clip_min, clip_max),
                GpuVertex::textured(
                    Vec2::new(min.x, max.y),
                    color,
                    Vec2::new(glyph.uv_min.x, glyph.uv_max.y),
                    clip_min,
                    clip_max,
                ),
            ];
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
            self.vertex_buffer = None;
            self.index_buffer = None;
            self.num_indices = 0;
            self.draw_ranges.clear();
            return;
        }

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.ui_vertex_buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.playground.ui_index_buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        self.vertex_buffer = Some(vertex_buffer);
        self.index_buffer = Some(index_buffer);
        self.draw_ranges = if mesh.draw_ranges().is_empty() {
            std::iter::once(0..indices.len() as u32).collect()
        } else {
            mesh.draw_ranges()
                .iter()
                .filter_map(|range| {
                    let (start, count) = match range.kind {
                        UiDrawKind::Geometry => (range.start, range.count),
                        UiDrawKind::Glyph => {
                            (geometry_index_count + range.start * 6, range.count * 6)
                        }
                    };
                    (count > 0).then_some(start..start + count)
                })
                .collect()
        };
        self.num_indices = indices.len() as u32;
    }

    pub fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bind_group, &[]);
        pass.set_bind_group(1, &self.font_bind_group, &[]);
        pass.set_bind_group(2, &self.image_bind_group, &[]);

        if self.num_indices == 0 {
            return;
        }

        if let (Some(vertex_buffer), Some(index_buffer)) = (&self.vertex_buffer, &self.index_buffer)
        {
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for range in &self.draw_ranges {
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ScreenUniform {
    size: [f32; 2],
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
    fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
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

    fn from_geometry(vertex: &Vertex) -> Self {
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

    fn textured(pos: Vec2, color: Color32, uv: Vec2, clip_min: Vec2, clip_max: Vec2) -> Self {
        let [r, g, b, a] = color.to_rgba();
        Self {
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
        }
    }
}
