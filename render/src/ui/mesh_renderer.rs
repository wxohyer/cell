use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use eui::SharedFontAtlas;
use math::{Color32, UiImageData, UiMesh, UiPrimitiveKind, UiPrimitiveRange, Vec2, Vertex};
use wgpu::{
    BindGroup, BindGroupLayout, Buffer, Color, CommandEncoderDescriptor, IndexFormat, PolygonMode,
    RenderPassColorAttachment, RenderPassDescriptor, SurfaceError, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
    util::DeviceExt,
};

use crate::core::context::RenderContext;

/// GPU side vertex representation for UI rendering.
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

    fn image(pos: Vec2, color: Color32, uv: Vec2, clip_min: Vec2, clip_max: Vec2) -> Self {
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
            mode: 5.0,
            clip_min: [clip_min.x, clip_min.y],
            clip_max: [clip_max.x, clip_max.y],
            data: [0.0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct AtlasEntry {
    uv_min: Vec2,
    uv_max: Vec2,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ScreenUniform {
    size: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WireframeUniform {
    size: [f32; 2],
    _padding: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WireframeOverlayUniform {
    size_line: [f32; 4],
    line_color: [f32; 4],
    fill_color: [f32; 4],
}

const WIREFRAME_FILL_COLOR: [f32; 4] = [0.0, 0.5, 1.0, 1.0];
const WIREFRAME_STROKE_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const OVERLAY_FILL_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
const OVERLAY_LINE_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 0.85];
const OVERLAY_LINE_WIDTH: f32 = 0.02;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiDebugMode {
    Normal,
    Wireframe,
    Overlay,
}

pub struct UiMeshRenderer {
    pipeline_main: wgpu::RenderPipeline,
    pipeline_wireframe: wgpu::RenderPipeline,
    pipeline_wireframe_overlay: wgpu::RenderPipeline,
    uniform_buffer: Buffer,
    uniform_bind_group: BindGroup,
    glyph_layout: BindGroupLayout,
    glyph_bind_group: BindGroup,
    glyph_sampler: wgpu::Sampler,
    glyph_texture: Texture,
    glyph_view: TextureView,
    glyph_size: (u32, u32),
    image_layout: BindGroupLayout,
    image_bind_group: BindGroup,
    image_sampler: wgpu::Sampler,
    image_texture: Texture,
    image_view: TextureView,
    image_size: (u32, u32),
    image_entries: HashMap<u64, AtlasEntry>,
    wireframe_fill_buffer: Buffer,
    wireframe_fill_bind_group: BindGroup,
    wireframe_stroke_buffer: Buffer,
    wireframe_stroke_bind_group: BindGroup,
    wireframe_overlay_buffer: Buffer,
    wireframe_overlay_bind_group: BindGroup,
    vertex_buffer: Option<Buffer>,
    index_buffer: Option<Buffer>,
    primitive_ranges: Vec<UiPrimitiveRange>,
    num_indices: u32,
    viewport: (u32, u32),
    debug_mode: UiDebugMode,
    wireframe_supported: bool,
}

impl UiMeshRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let device = ctx.device();
        let format = ctx
            .surface_config()
            .map(|config| config.format)
            .expect("UiMeshRenderer requires a configured surface");

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.uniform.layout"),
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

        let glyph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.glyph.layout"),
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

        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.image.layout"),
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
            label: Some("render.ui.pipeline.layout"),
            bind_group_layouts: &[&uniform_layout, &glyph_layout, &image_layout],
            push_constant_ranges: &[],
        });

        let pipeline_main = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                    format,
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

        let wireframe_supported = ctx
            .caps()
            .features
            .contains(wgpu::Features::POLYGON_MODE_LINE);

        let wireframe_uniform_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.ui.wireframe.uniform.layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let wireframe_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.wireframe.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui_wireframe.wgsl").into()),
        });

        let wireframe_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.ui.wireframe.pipeline.layout"),
                bind_group_layouts: &[&wireframe_uniform_layout],
                push_constant_ranges: &[],
            });

        let polygon_mode = if wireframe_supported {
            PolygonMode::Line
        } else {
            PolygonMode::Fill
        };

        let pipeline_wireframe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.pipeline.wireframe"),
            layout: Some(&wireframe_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &wireframe_shader,
                entry_point: Some("vs_main"),
                buffers: &[GpuVertex::desc()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &wireframe_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                polygon_mode,
                cull_mode: None,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let overlay_uniform_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("render.ui.wireframe.overlay.uniform.layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.wireframe.overlay.shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../shaders/ui_wireframe_overlay.wgsl").into(),
            ),
        });

        let overlay_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("render.ui.wireframe.overlay.pipeline.layout"),
                bind_group_layouts: &[&overlay_uniform_layout],
                push_constant_ranges: &[],
            });

        let pipeline_wireframe_overlay =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("render.ui.pipeline.wireframe.overlay"),
                layout: Some(&overlay_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &overlay_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[GpuVertex::desc()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &overlay_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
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
            label: Some("render.ui.uniform.buffer"),
            size: std::mem::size_of::<ScreenUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.uniform.bindgroup"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let wireframe_fill_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.wireframe.fill.buffer"),
            size: std::mem::size_of::<WireframeUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let wireframe_stroke_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.wireframe.stroke.buffer"),
            size: std::mem::size_of::<WireframeUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let wireframe_fill_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.wireframe.fill.bindgroup"),
            layout: &wireframe_uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wireframe_fill_buffer.as_entire_binding(),
            }],
        });

        let wireframe_stroke_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.wireframe.stroke.bindgroup"),
            layout: &wireframe_uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wireframe_stroke_buffer.as_entire_binding(),
            }],
        });

        let wireframe_overlay_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.wireframe.overlay.buffer"),
            size: std::mem::size_of::<WireframeOverlayUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let wireframe_overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.wireframe.overlay.bindgroup"),
            layout: &overlay_uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wireframe_overlay_buffer.as_entire_binding(),
            }],
        });

        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.glyph.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let glyph_texture = device.create_texture(&TextureDescriptor {
            label: Some("render.ui.glyph.texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let glyph_view = glyph_texture.create_view(&TextureViewDescriptor::default());
        let glyph_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.glyph.bindgroup"),
            layout: &glyph_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&glyph_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&glyph_sampler),
                },
            ],
        });

        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.image.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let image_texture = device.create_texture(&TextureDescriptor {
            label: Some("render.ui.image.texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let image_view = image_texture.create_view(&TextureViewDescriptor::default());
        let image_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.image.bindgroup"),
            layout: &image_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&image_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&image_sampler),
                },
            ],
        });

        let viewport = ctx
            .surface_config()
            .map(|config| (config.width, config.height))
            .unwrap_or((1, 1));

        let mut renderer = Self {
            pipeline_main,
            pipeline_wireframe,
            pipeline_wireframe_overlay,
            uniform_buffer,
            uniform_bind_group,
            glyph_layout,
            glyph_bind_group,
            glyph_sampler,
            glyph_texture,
            glyph_view,
            glyph_size: (1, 1),
            image_layout,
            image_bind_group,
            image_sampler,
            image_texture,
            image_view,
            image_size: (1, 1),
            image_entries: HashMap::new(),
            wireframe_fill_buffer,
            wireframe_fill_bind_group,
            wireframe_stroke_buffer,
            wireframe_stroke_bind_group,
            wireframe_overlay_buffer,
            wireframe_overlay_bind_group,
            vertex_buffer: None,
            index_buffer: None,
            primitive_ranges: Vec::new(),
            num_indices: 0,
            viewport,
            debug_mode: UiDebugMode::Normal,
            wireframe_supported,
        };
        renderer.update_viewport(ctx, viewport.0, viewport.1);
        renderer
    }

    pub fn update_viewport(&mut self, ctx: &RenderContext, width: u32, height: u32) {
        self.viewport = (width.max(1), height.max(1));
        let uniform = ScreenUniform {
            size: [self.viewport.0 as f32, self.viewport.1 as f32],
        };
        ctx.queue()
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        self.write_wireframe_uniform(ctx, &self.wireframe_fill_buffer, WIREFRAME_FILL_COLOR);
        self.write_wireframe_uniform(ctx, &self.wireframe_stroke_buffer, WIREFRAME_STROKE_COLOR);
        self.write_wireframe_overlay_uniform(ctx);
    }

    fn write_wireframe_uniform(&self, ctx: &RenderContext, buffer: &Buffer, color: [f32; 4]) {
        let uniform = WireframeUniform {
            size: [self.viewport.0 as f32, self.viewport.1 as f32],
            _padding: [0.0; 2],
            color,
        };
        ctx.queue()
            .write_buffer(buffer, 0, bytemuck::bytes_of(&uniform));
    }

    fn write_wireframe_overlay_uniform(&self, ctx: &RenderContext) {
        let uniform = WireframeOverlayUniform {
            size_line: [
                self.viewport.0 as f32,
                self.viewport.1 as f32,
                OVERLAY_LINE_WIDTH,
                0.0,
            ],
            line_color: OVERLAY_LINE_COLOR,
            fill_color: OVERLAY_FILL_COLOR,
        };
        ctx.queue().write_buffer(
            &self.wireframe_overlay_buffer,
            0,
            bytemuck::bytes_of(&uniform),
        );
    }

    pub fn update_font_atlas(&mut self, ctx: &RenderContext, atlas: &SharedFontAtlas) {
        let mut atlas_ref = atlas.borrow_mut();
        let (width, height) = atlas_ref.texture_dimensions();
        let needs_resize = self.glyph_size != (width, height);
        let dirty = needs_resize || atlas_ref.take_dirty();

        if needs_resize {
            self.glyph_texture = ctx.device().create_texture(&TextureDescriptor {
                label: Some("render.ui.glyph.texture"),
                size: wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::R8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.glyph_view = self
                .glyph_texture
                .create_view(&TextureViewDescriptor::default());
            self.glyph_bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.glyph.bindgroup"),
                layout: &self.glyph_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.glyph_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.glyph_sampler),
                    },
                ],
            });
            self.glyph_size = (width, height);
        }

        if dirty {
            let data = atlas_ref.texture_data();
            if !data.is_empty() {
                ctx.queue().write_texture(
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
                        width: width.max(1),
                        height: height.max(1),
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    pub fn upload_mesh(&mut self, ctx: &RenderContext, mesh: &UiMesh) {
        self.prepare_image_atlas(ctx, mesh);

        if mesh.vertices.is_empty()
            && mesh.indices.is_empty()
            && mesh.glyphs.is_empty()
            && mesh.images.is_empty()
        {
            self.num_indices = 0;
            self.vertex_buffer = None;
            self.index_buffer = None;
            self.primitive_ranges.clear();
            return;
        }

        let mut vertices =
            Vec::with_capacity(mesh.vertices.len() + (mesh.glyphs.len() + mesh.images.len()) * 4);
        for vertex in &mesh.vertices {
            vertices.push(GpuVertex::from_geometry(*vertex));
        }

        let mut indices = mesh.indices.clone();
        let mut primitive_ranges = mesh.primitive_ranges().to_vec();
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
            let start = indices.len() as u32;
            indices.extend_from_slice(&[
                base_index,
                base_index + 1,
                base_index + 2,
                base_index,
                base_index + 2,
                base_index + 3,
            ]);
            primitive_ranges.push(UiPrimitiveRange {
                kind: UiPrimitiveKind::Fill,
                index_start: start,
                index_count: 6,
            });
            base_index += 4;
        }

        for image in &mesh.images {
            let entry = match self.image_entries.get(&image.image.id()) {
                Some(entry) => entry,
                None => continue,
            };
            let rect = image.rect;
            let min = rect.min;
            let max = rect.max;
            let clip_min = image.clip_min;
            let clip_max = image.clip_max;
            let uv_min = Vec2::new(
                entry.uv_min.x + (entry.uv_max.x - entry.uv_min.x) * image.uv_min.x,
                entry.uv_min.y + (entry.uv_max.y - entry.uv_min.y) * image.uv_min.y,
            );
            let uv_max = Vec2::new(
                entry.uv_min.x + (entry.uv_max.x - entry.uv_min.x) * image.uv_max.x,
                entry.uv_min.y + (entry.uv_max.y - entry.uv_min.y) * image.uv_max.y,
            );
            let quad_vertices = [
                GpuVertex::image(min, image.color, uv_min, clip_min, clip_max),
                GpuVertex::image(
                    Vec2::new(max.x, min.y),
                    image.color,
                    Vec2::new(uv_max.x, uv_min.y),
                    clip_min,
                    clip_max,
                ),
                GpuVertex::image(max, image.color, uv_max, clip_min, clip_max),
                GpuVertex::image(
                    Vec2::new(min.x, max.y),
                    image.color,
                    Vec2::new(uv_min.x, uv_max.y),
                    clip_min,
                    clip_max,
                ),
            ];
            vertices.extend_from_slice(&quad_vertices);
            let start = indices.len() as u32;
            indices.extend_from_slice(&[
                base_index,
                base_index + 1,
                base_index + 2,
                base_index,
                base_index + 2,
                base_index + 3,
            ]);
            primitive_ranges.push(UiPrimitiveRange {
                kind: UiPrimitiveKind::Fill,
                index_start: start,
                index_count: 6,
            });
            base_index += 4;
        }

        self.vertex_buffer = Some(ctx.device().create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.vertex.buffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        ));

        self.index_buffer = Some(ctx.device().create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.index.buffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            },
        ));

        self.primitive_ranges = primitive_ranges;
        self.num_indices = indices.len() as u32;
    }

    pub fn render_to_surface(
        &self,
        ctx: &RenderContext,
        clear_color: Color,
    ) -> Result<(), SurfaceError> {
        let surface = ctx
            .surface()
            .expect("UiMeshRenderer requires an active surface");
        let output = surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.render_to_view(ctx, &view, clear_color);
        output.present();
        Ok(())
    }

    pub fn render_to_view(&self, ctx: &RenderContext, view: &TextureView, clear_color: Color) {
        let mut encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render.ui.encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("render.ui.pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            match self.debug_mode {
                UiDebugMode::Normal => {
                    self.draw_main(&mut pass);
                }
                UiDebugMode::Wireframe => {
                    self.draw_wireframe(&mut pass);
                }
                UiDebugMode::Overlay => {
                    self.draw_main(&mut pass);
                    if self.wireframe_supported {
                        self.draw_wireframe(&mut pass);
                    } else {
                        self.draw_wireframe_overlay(&mut pass);
                    }
                }
            }
        }

        ctx.queue().submit(Some(encoder.finish()));
    }

    pub fn set_debug_mode(&mut self, mode: UiDebugMode) {
        self.debug_mode = mode;
    }

    pub fn debug_mode(&self) -> UiDebugMode {
        self.debug_mode
    }

    fn prepare_image_atlas(&mut self, ctx: &RenderContext, mesh: &UiMesh) {
        if mesh.images.is_empty() {
            self.image_entries.clear();
            return;
        }

        let mut unique: Vec<(u64, Arc<UiImageData>)> = Vec::new();
        let mut seen = HashMap::new();
        for primitive in &mesh.images {
            let id = primitive.image.id();
            if seen.insert(id, ()).is_none() {
                unique.push((id, primitive.image.clone()));
            }
        }

        if unique.is_empty() {
            self.image_entries.clear();
            return;
        }

        let atlas_width = unique
            .iter()
            .map(|(_, image)| image.width())
            .max()
            .unwrap_or(1)
            .max(1);
        let atlas_height = unique
            .iter()
            .map(|(_, image)| image.height())
            .sum::<u32>()
            .max(1);

        let mut atlas_data = vec![0u8; (atlas_width * atlas_height * 4) as usize];
        let mut entries = HashMap::with_capacity(unique.len());
        let mut y_offset = 0u32;
        for (id, image) in unique {
            let width = image.width().max(1);
            let height = image.height().max(1);
            let pixels = image.pixels();
            for row in 0..height {
                let src_start = (row * width * 4) as usize;
                let src_end = src_start + (width * 4) as usize;
                let dst_row = y_offset + row;
                let dst_start = (dst_row * atlas_width * 4) as usize;
                let dst_end = dst_start + (width * 4) as usize;
                atlas_data[dst_start..dst_end].copy_from_slice(&pixels[src_start..src_end]);
                if width < atlas_width {
                    let pad_start = dst_end;
                    let pad_end = dst_start + (atlas_width * 4) as usize;
                    atlas_data[pad_start..pad_end].fill(0);
                }
            }
            let uv_min = Vec2::new(0.0, y_offset as f32 / atlas_height as f32);
            let uv_max = Vec2::new(
                width as f32 / atlas_width as f32,
                (y_offset + height) as f32 / atlas_height as f32,
            );
            entries.insert(id, AtlasEntry { uv_min, uv_max });
            y_offset += height;
        }

        self.ensure_image_texture(ctx, atlas_width, atlas_height);
        self.upload_image_pixels(ctx, atlas_width, atlas_height, &atlas_data);
        self.image_entries = entries;
    }

    fn ensure_image_texture(&mut self, ctx: &RenderContext, width: u32, height: u32) {
        if self.image_size == (width, height) {
            return;
        }

        self.image_texture = ctx.device().create_texture(&TextureDescriptor {
            label: Some("render.ui.image.texture"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.image_view = self
            .image_texture
            .create_view(&TextureViewDescriptor::default());
        self.image_bind_group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.image.bindgroup"),
            layout: &self.image_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.image_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                },
            ],
        });
        self.image_size = (width.max(1), height.max(1));
    }

    fn upload_image_pixels(&mut self, ctx: &RenderContext, width: u32, height: u32, pixels: &[u8]) {
        let row_bytes = (width * 4) as usize;
        let pitch = align_to(row_bytes, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        if pitch == row_bytes {
            ctx.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.image_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes as u32),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
            );
            return;
        }

        let mut padded = vec![0u8; pitch * height as usize];
        for y in 0..height as usize {
            let src_start = y * row_bytes;
            let src_end = src_start + row_bytes;
            let dst_start = y * pitch;
            let dst_end = dst_start + row_bytes;
            padded[dst_start..dst_end].copy_from_slice(&pixels[src_start..src_end]);
        }

        ctx.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.image_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch as u32),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
        );
    }

    fn draw_main<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.num_indices == 0 {
            return;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_main);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.glyph_bind_group, &[]);
            pass.set_bind_group(2, &self.image_bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..self.num_indices, 0, 0..1);
        }
    }

    fn draw_wireframe<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.primitive_ranges.is_empty() {
            return;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_wireframe);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            let mut current_kind: Option<UiPrimitiveKind> = None;
            for range in &self.primitive_ranges {
                if current_kind != Some(range.kind) {
                    match range.kind {
                        UiPrimitiveKind::Fill => {
                            pass.set_bind_group(0, &self.wireframe_fill_bind_group, &[]);
                        }
                        UiPrimitiveKind::Stroke => {
                            pass.set_bind_group(0, &self.wireframe_stroke_bind_group, &[]);
                        }
                    }
                    current_kind = Some(range.kind);
                }
                let start = range.index_start;
                let end = range.index_start + range.index_count;
                pass.draw_indexed(start..end, 0, 0..1);
            }
        }
    }

    fn draw_wireframe_overlay<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.num_indices == 0 {
            return;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_wireframe_overlay);
            pass.set_bind_group(0, &self.wireframe_overlay_bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..self.num_indices, 0, 0..1);
        }
    }
}

fn align_to(value: usize, alignment: usize) -> usize {
    if alignment == 0 {
        return value;
    }
    ((value + alignment - 1) / alignment) * alignment
}
