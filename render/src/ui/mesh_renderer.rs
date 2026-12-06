use super::external_image::{ExternalImageEncoding, ExternalImageRegistry, ExternalImageTarget};
use super::resources::UiResourceScope;
use super::retained_layer::{
    MAX_RETAINED_SEGMENTS, RetainedCompositeStep, RetainedSegmentPlan, RetainedUiKey,
    RetainedUiLayer, RetainedUiStats,
};
use super::target_pool::{MipmapGenerator, UiTargetPool};
use super::vector::{PreparedVector, VectorGpuStats, VectorRenderer};
use crate::core::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, ConsumerLease, FramePins, ResourceBudgetError,
    ResourceClass, ResourceLease,
};
use bytemuck::{Pod, Zeroable};
use cell_graphics::paint_image::{ExternalImageId, PaintImage, prepared_image_mode};
use cell_graphics::{UiDrawKind, UiMesh, UiPrimitiveKind, UiPrimitiveRange, Vertex};
use eui::{SharedFontAtlas, SharedImageAtlas, TextureDirtyRegion, TextureVersion};
use math::{Color32, Vec2, gamma_from_linear, linear_f32_from_gamma_u8};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, LazyLock},
};
use wgpu::util::DeviceExt;
use wgpu::{
    BindGroup, BindGroupLayout, Buffer, Color, CommandEncoderDescriptor, CurrentSurfaceTexture,
    IndexFormat, PolygonMode, RenderPassColorAttachment, RenderPassDescriptor, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor,
};

use crate::{core::context::RenderContext, ui::grid::UiGridRenderer};

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "mesh_renderer_translation_tests.rs"]
mod translation_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "mesh_renderer_admission_tests.rs"]
mod admission_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "mesh_renderer_debug_lazy_tests.rs"]
mod debug_lazy_tests;

/// GPU side vertex representation for UI rendering.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct GpuVertex {
    position: [f32; 2],
    color: [f32; 4],
    uv: [f32; 2],
    mode: f32,
    clip_min: [f32; 2],
    clip_max: [f32; 2],
    data: [f32; 4],
}

impl GpuVertex {
    pub(crate) fn desc() -> wgpu::VertexBufferLayout<'static> {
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
        Self {
            position: [vertex.pos.x, vertex.pos.y],
            color: linear_gpu_color(vertex.color),
            uv: [vertex.uv.x, vertex.uv.y],
            mode: vertex.mode,
            clip_min: [vertex.clip_min.x, vertex.clip_min.y],
            clip_max: [vertex.clip_max.x, vertex.clip_max.y],
            data: vertex.data,
        }
    }

    fn textured(pos: Vec2, color: Color32, uv: Vec2, clip_min: Vec2, clip_max: Vec2) -> Self {
        Self {
            position: [pos.x, pos.y],
            color: linear_gpu_color(color),
            uv: [uv.x, uv.y],
            mode: 1.0,
            clip_min: [clip_min.x, clip_min.y],
            clip_max: [clip_max.x, clip_max.y],
            data: [0.0; 4],
        }
    }
}

/// `Color32` is the authored/UI semantic representation and stores sRGB bytes.
/// The swapchain is sRGB, so shaders must receive linear RGB while alpha stays
/// linear. Keeping this conversion here also makes CSS, themes, and pickers use
/// one consistent color convention.
fn linear_gpu_color(color: Color32) -> [f32; 4] {
    // Byte channels have only 256 possible values. Evaluate the established
    // conversion once per process instead of repeating powf for every vertex.
    // Building the table with that function preserves its platform-specific
    // floating-point results, including the low-channel linear segment.
    static LINEAR_CHANNELS: LazyLock<[f32; 256]> =
        LazyLock::new(|| std::array::from_fn(|value| linear_f32_from_gamma_u8(value as u8)));
    let channels = &*LINEAR_CHANNELS;
    let [red, green, blue, alpha] = color.to_rgba();
    [
        channels[usize::from(red)],
        channels[usize::from(green)],
        channels[usize::from(blue)],
        f32::from(alpha) / 255.0,
    ]
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct ScreenUniform {
    size: [f32; 2],
    output_encoding: [f32; 2],
    translation: [f32; 2],
    _padding: [f32; 2],
}

fn valid_viewport_translation(size: Vec2, translation: Vec2) -> bool {
    size.x.is_finite()
        && size.y.is_finite()
        && size.x > 0.
        && size.y > 0.
        && translation.x.is_finite()
        && translation.y.is_finite()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WireframeUniform {
    size: [f32; 2],
    translation: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WireframeOverlayUniform {
    size_line: [f32; 4],
    line_color: [f32; 4],
    fill_color: [f32; 4],
    translation: [f32; 2],
    _padding: [f32; 2],
}

const WIREFRAME_FILL_COLOR: [f32; 4] = [0.0, 0.5, 1.0, 1.0];
const WIREFRAME_STROKE_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const OVERLAY_FILL_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];
const OVERLAY_LINE_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 0.85];
const OVERLAY_LINE_WIDTH: f32 = 0.02;

fn surface_encoded_clear_color(color: Color, encode_srgb: bool) -> Color {
    if !encode_srgb {
        return color;
    }
    Color {
        r: f64::from(gamma_from_linear(color.r as f32)),
        g: f64::from(gamma_from_linear(color.g as f32)),
        b: f64::from(gamma_from_linear(color.b as f32)),
        a: color.a,
    }
}

/// UI work submitted by the most recent render call.
///
/// The counters describe commands submitted by Cell. They are not GPU timing
/// measurements and do not imply that every submitted triangle was visible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiRenderStats {
    /// Cumulative preparation counters and current residency; separate from UI draw calls.
    pub vector: super::vector::VectorGpuStats,
    pub draw_calls: u64,
    /// Ordered CPU paint ranges compiled into the GPU batch.
    pub paint_ranges: u64,
    /// GPU batches emitted by the normal UI path, excluding optional grid/debug passes.
    pub batches: u64,
    pub vertices: u64,
    pub indices: u64,
    pub primitive_ranges: u64,
    pub submitted_triangles: u64,
    pub mesh_upload_bytes: u64,
    pub atlas_upload_bytes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiDebugMode {
    Normal,
    Wireframe,
    Overlay,
}

enum DrawImage {
    Atlas,
    Prepared(Arc<PreparedVector>),
    External(ExternalImageId),
}

impl DrawImage {
    fn same_binding(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Atlas, Self::Atlas) => true,
            (Self::Prepared(a), Self::Prepared(b)) => Arc::ptr_eq(a, b),
            (Self::External(a), Self::External(b)) => a == b,
            _ => false,
        }
    }
}

struct WireframeResources {
    pipeline: wgpu::RenderPipeline,
    fill_buffer: Buffer,
    fill_bind_group: BindGroup,
    stroke_buffer: Buffer,
    stroke_bind_group: BindGroup,
    allocation: ResourceLease,
}
impl WireframeResources {
    fn new(
        scope: &UiResourceScope,
        format: TextureFormat,
        wireframe_supported: bool,
        logical_size: Vec2,
        translation: Vec2,
    ) -> Result<Self, ResourceBudgetError> {
        // Known uniform payload is admitted before any shader/pipeline creation. Backend
        // pipeline bytes remain opaque, exactly as in the ordinary renderer constructor.
        let allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            (2 * std::mem::size_of::<WireframeUniform>()) as u64,
        )?;
        let device = scope.domain.device();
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
                bind_group_layouts: &[Some(&wireframe_uniform_layout)],
                immediate_size: 0,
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
                buffers: &[Some(GpuVertex::desc())],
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
            multiview_mask: None,
            cache: None,
        });

        let wireframe_fill_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.wireframe.fill.buffer"),
            contents: bytemuck::bytes_of(&WireframeUniform {
                size: [logical_size.x, logical_size.y],
                translation: [translation.x, translation.y],
                color: WIREFRAME_FILL_COLOR,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let wireframe_stroke_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.wireframe.stroke.buffer"),
                contents: bytemuck::bytes_of(&WireframeUniform {
                    size: [logical_size.x, logical_size.y],
                    translation: [translation.x, translation.y],
                    color: WIREFRAME_STROKE_COLOR,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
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

        Ok(Self {
            pipeline: pipeline_wireframe,
            fill_buffer: wireframe_fill_buffer,
            fill_bind_group: wireframe_fill_bind_group,
            stroke_buffer: wireframe_stroke_buffer,
            stroke_bind_group: wireframe_stroke_bind_group,
            allocation,
        })
    }
}
struct OverlayResources {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: Buffer,
    bind_group: BindGroup,
    allocation: ResourceLease,
}
impl OverlayResources {
    fn new(
        scope: &UiResourceScope,
        format: TextureFormat,
        logical_size: Vec2,
        translation: Vec2,
    ) -> Result<Self, ResourceBudgetError> {
        let allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            std::mem::size_of::<WireframeOverlayUniform>() as u64,
        )?;
        let device = scope.domain.device();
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
                bind_group_layouts: &[Some(&overlay_uniform_layout)],
                immediate_size: 0,
            });

        let pipeline_wireframe_overlay =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("render.ui.pipeline.wireframe.overlay"),
                layout: Some(&overlay_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &overlay_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(GpuVertex::desc())],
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
                multiview_mask: None,
                cache: None,
            });

        let wireframe_overlay_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.wireframe.overlay.buffer"),
                contents: bytemuck::bytes_of(&WireframeOverlayUniform {
                    size_line: [logical_size.x, logical_size.y, OVERLAY_LINE_WIDTH, 0.0],
                    line_color: OVERLAY_LINE_COLOR,
                    fill_color: OVERLAY_FILL_COLOR,
                    translation: [translation.x, translation.y],
                    _padding: [0.; 2],
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

        let wireframe_overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.wireframe.overlay.bindgroup"),
            layout: &overlay_uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wireframe_overlay_buffer.as_entire_binding(),
            }],
        });

        Ok(Self {
            pipeline: pipeline_wireframe_overlay,
            uniform_buffer: wireframe_overlay_buffer,
            bind_group: wireframe_overlay_bind_group,
            allocation,
        })
    }
}

fn create_ui_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    pipeline_layout: &wgpu::PipelineLayout,
    format: TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let pipeline_main = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.ui.pipeline"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(GpuVertex::desc())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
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
        multiview_mask: None,
        cache: None,
    });

    let pipeline_external_srgb = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.ui.pipeline.external-srgb"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(GpuVertex::desc())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_external_srgb"),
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
        multiview_mask: None,
        cache: None,
    });

    (pipeline_main, pipeline_external_srgb)
}

pub struct UiMeshRenderer {
    vectors: Option<VectorRenderer>,
    draw_images: Vec<DrawImage>,
    external_images: ExternalImageRegistry,
    surface_targets: UiTargetPool,
    retained_layer: RetainedUiLayer,
    mesh_content_revision: u64,
    vector_errors: Vec<String>,
    ui_shader: wgpu::ShaderModule,
    ui_pipeline_layout: wgpu::PipelineLayout,
    pipeline_main: wgpu::RenderPipeline,
    pipeline_external_srgb: wgpu::RenderPipeline,
    extra_surface_pipelines: HashMap<TextureFormat, (wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    mipmap_generator: MipmapGenerator,
    debug_wireframe: Option<WireframeResources>,
    debug_overlay: Option<OverlayResources>,
    target_format: TextureFormat,
    #[cfg(test)]
    debug_creations: (u64, u64),
    uniform_buffer: Buffer,
    uniform_bind_group: BindGroup,
    uniform_layout: BindGroupLayout,
    glyph_layout: BindGroupLayout,
    glyph_bind_group: BindGroup,
    glyph_sampler: wgpu::Sampler,
    uploaded_font: Option<TextureVersion>,
    uploaded_images: Option<TextureVersion>,
    glyph_texture: Texture,
    glyph_view: TextureView,
    glyph_size: (u32, u32),
    image_layout: BindGroupLayout,
    image_bind_group: BindGroup,
    image_sampler: wgpu::Sampler,
    image_texture: Texture,
    image_view: TextureView,
    image_size: (u32, u32),
    vertex_buffer: Option<Buffer>,
    index_buffer: Option<Buffer>,
    vertex_buffer_capacity: u64,
    index_buffer_capacity: u64,
    uploaded_vertices: Vec<GpuVertex>,
    uploaded_indices: Vec<u32>,
    primitive_ranges: Vec<UiPrimitiveRange>,
    draw_ranges: Vec<Range<u32>>,
    paint_range_count: usize,
    mesh_upload_bytes: u64,
    atlas_upload_bytes: u64,
    num_vertices: u32,
    num_indices: u32,
    logical_size: Vec2,
    translation: Vec2,
    output_needs_srgb_encoding: bool,
    debug_mode: UiDebugMode,
    wireframe_supported: bool,
    scope: UiResourceScope,
    base_allocation: ResourceLease,
    glyph_allocation: ResourceLease,
    image_allocation: ResourceLease,
    vertex_allocation: Option<ResourceLease>,
    index_allocation: Option<ResourceLease>,
    resource_error: Option<ResourceBudgetError>,
}

impl UiMeshRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let format = ctx
            .surface_config()
            .map(|config| config.format)
            .expect("UiMeshRenderer requires a configured surface");
        Self::new_with_format(ctx, format)
    }

    /// Creates a renderer for an explicit render-target format.
    ///
    /// This is the entry point for offscreen rendering where no surface exists.
    pub fn new_with_format(ctx: &RenderContext, format: TextureFormat) -> Self {
        Self::try_new_with_format(ctx, format).expect("UI device resource admission")
    }

    pub fn try_new_with_format(
        ctx: &RenderContext,
        format: TextureFormat,
    ) -> Result<Self, ResourceBudgetError> {
        let consumer = ctx
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())?;
        Self::with_consumer(ctx, format, consumer)
    }

    pub fn with_consumer(
        ctx: &RenderContext,
        format: TextureFormat,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer)?;
        let base_allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            std::mem::size_of::<ScreenUniform>() as u64,
        )?;
        let glyph_allocation = scope.allocate(ResourceClass::Texture, 1)?;
        let image_allocation = scope.allocate(ResourceClass::Texture, 4)?;
        let device = ctx.device();

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui.wgsl").into()),
        });

        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.uniform.layout"),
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
            bind_group_layouts: &[
                Some(&uniform_layout),
                Some(&glyph_layout),
                Some(&image_layout),
            ],
            immediate_size: 0,
        });

        let (pipeline_main, pipeline_external_srgb) =
            create_ui_pipelines(device, &shader, &pipeline_layout, format);

        let wireframe_supported = ctx
            .caps()
            .features
            .contains(wgpu::Features::POLYGON_MODE_LINE);

        // These buffers have never been submitted. Initialize through the creation mapping,
        // not a queue write/empty tracked submission: construction can happen inside a Host
        // producer while all prior frame slots are occupied. Allocation admission still applies.
        let viewport = ctx
            .surface_config()
            .map(|config| (config.width.max(1), config.height.max(1)))
            .unwrap_or((1, 1));
        let logical_size = Vec2::new(viewport.0 as f32, viewport.1 as f32);
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.uniform.buffer"),
            contents: bytemuck::bytes_of(&ScreenUniform {
                size: [logical_size.x, logical_size.y],
                output_encoding: [u8::from(!format.is_srgb()) as f32, 0.0],
                translation: [0.; 2],
                _padding: [0.; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.uniform.bindgroup"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let glyph_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.glyph.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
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
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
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
            format: TextureFormat::Rgba8UnormSrgb,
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

        let vectors = None;
        Ok(Self {
            vectors,
            external_images: ExternalImageRegistry::with_consumer(
                ctx.device_resources().clone(),
                scope.consumer.clone(),
                &image_layout,
                &image_sampler,
                Default::default(),
            )
            .map_err(|error| match error {
                super::external_image::ExternalImageError::Resources(error) => error,
                _ => ResourceBudgetError::WrongDomain,
            })?,
            surface_targets: UiTargetPool::with_consumer(
                ctx.device_resources().clone(),
                scope.consumer.clone(),
                &image_layout,
                &image_sampler,
                Default::default(),
            )
            .map_err(|error| match error {
                super::external_image::ExternalImageError::Resources(error) => error,
                _ => ResourceBudgetError::WrongDomain,
            })?,
            retained_layer: RetainedUiLayer::new(device, format),
            mesh_content_revision: 0,
            draw_images: Vec::new(),
            vector_errors: Vec::new(),
            ui_shader: shader,
            ui_pipeline_layout: pipeline_layout,
            pipeline_main,
            pipeline_external_srgb,
            extra_surface_pipelines: HashMap::new(),
            mipmap_generator: MipmapGenerator::new(device),
            debug_wireframe: None,
            debug_overlay: None,
            target_format: format,
            #[cfg(test)]
            debug_creations: (0, 0),
            uniform_buffer,
            uniform_bind_group,
            uniform_layout,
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
            vertex_buffer: None,
            index_buffer: None,
            vertex_buffer_capacity: 0,
            index_buffer_capacity: 0,
            uploaded_vertices: Vec::new(),
            uploaded_indices: Vec::new(),
            primitive_ranges: Vec::new(),
            draw_ranges: Vec::new(),
            paint_range_count: 0,
            mesh_upload_bytes: 0,
            atlas_upload_bytes: 0,
            uploaded_font: None,
            uploaded_images: None,
            num_vertices: 0,
            num_indices: 0,
            logical_size,
            translation: Vec2::ZERO,
            output_needs_srgb_encoding: !format.is_srgb(),
            debug_mode: UiDebugMode::Normal,
            wireframe_supported,
            scope,
            base_allocation,
            glyph_allocation,
            image_allocation,
            vertex_allocation: None,
            index_allocation: None,
            resource_error: None,
        })
    }

    /// Atomically publish atlas/mesh preparation. Changed atlas pixels go to candidate textures,
    /// because normalized old mesh UVs must keep sampling the previous atlas after any failure.
    /// A size change requires a mesh from the same CPU atlas generation.
    pub fn prepare_frame(
        &mut self,
        ctx: &RenderContext,
        font: &SharedFontAtlas,
        images: &SharedImageAtlas,
        mesh: Option<&UiMesh>,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let (font_changed, font_resized) = {
            let font = font.borrow();
            (
                self.uploaded_font != Some(font.texture_version()),
                font.texture_dimensions() != self.glyph_size,
            )
        };
        let (images_changed, images_resized) = {
            let images = images.borrow();
            (
                self.uploaded_images != Some(images.texture_version()),
                images.texture_dimensions() != self.image_size,
            )
        };
        if mesh.is_none() && (font_resized || images_resized) {
            return Err(ResourceBudgetError::LimitExceeded(
                "atlas resize requires matching UI mesh",
            ));
        }
        if !font_changed && !images_changed && !font_resized && !images_resized {
            // The normal geometry-only update can keep both committed atlas
            // bindings in place, with no rollback handles to clone or retire.
            let result = mesh.map_or(Ok(()), |mesh| self.try_upload_mesh(ctx, mesh));
            self.resource_error = result.as_ref().err().copied();
            return result;
        }
        let old_font = (
            self.glyph_texture.clone(),
            self.glyph_view.clone(),
            self.glyph_bind_group.clone(),
            self.glyph_size,
            self.uploaded_font,
            self.glyph_allocation.clone(),
        );
        let old_images = (
            self.image_texture.clone(),
            self.image_view.clone(),
            self.image_bind_group.clone(),
            self.image_size,
            self.uploaded_images,
            self.image_allocation.clone(),
        );
        // Force full candidate uploads, including same-size pixel changes. Taking a dirty record
        // cannot lose another renderer's update: revision mismatch always supports a full upload.
        if font_changed {
            self.glyph_size = (0, 0);
        }
        if images_changed {
            self.image_size = (0, 0);
        }
        let result = (|| {
            self.try_update_font_atlas(ctx, font)?;
            self.try_update_image_atlas(ctx, images)?;
            if let Some(mesh) = mesh {
                self.try_upload_mesh(ctx, mesh)?;
            }
            Ok(())
        })();
        if result.is_err() {
            (
                self.glyph_texture,
                self.glyph_view,
                self.glyph_bind_group,
                self.glyph_size,
                self.uploaded_font,
                self.glyph_allocation,
            ) = old_font;
            (
                self.image_texture,
                self.image_view,
                self.image_bind_group,
                self.image_size,
                self.uploaded_images,
                self.image_allocation,
            ) = old_images;
        }
        self.resource_error = result.as_ref().err().copied();
        result
    }

    pub fn consumer(&self) -> &ConsumerLease {
        &self.scope.consumer
    }
    pub fn resource_error(&self) -> Option<ResourceBudgetError> {
        self.resource_error
    }
    /// Call before submitting any encoder that samples this UI. Pending uploads are included.
    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        for allocation in [
            &self.base_allocation,
            &self.glyph_allocation,
            &self.image_allocation,
        ] {
            pins.retain_resource(allocation)?;
        }
        for allocation in [&self.vertex_allocation, &self.index_allocation]
            .into_iter()
            .flatten()
        {
            pins.retain_resource(allocation)?;
        }
        match self.debug_mode {
            UiDebugMode::Normal => {}
            UiDebugMode::Wireframe => {
                if let Some(debug) = &self.debug_wireframe {
                    pins.retain_resource(&debug.allocation)?;
                }
            }
            UiDebugMode::Overlay if self.wireframe_supported => {
                if let Some(debug) = &self.debug_wireframe {
                    pins.retain_resource(&debug.allocation)?;
                }
            }
            UiDebugMode::Overlay => {
                if let Some(debug) = &self.debug_overlay {
                    pins.retain_resource(&debug.allocation)?;
                }
            }
        }
        for image in &self.draw_images {
            match image {
                DrawImage::Prepared(image) => image.pin_frame(pins)?,
                DrawImage::External(id) => self.pin_image_target(*id, pins)?,
                DrawImage::Atlas => {}
            }
        }
        self.retained_layer.pin_active_segments(pins)?;
        Ok(())
    }

    pub fn update_viewport(&mut self, ctx: &RenderContext, width: u32, height: u32) {
        self.update_viewport_translated(
            ctx,
            Vec2::new(width.max(1) as f32, height.max(1) as f32),
            Vec2::ZERO,
        );
    }

    /// Places retained source geometry into an independently rendered viewport.
    /// `logical_size` describes the target in UI coordinates, independently of
    /// its physical texture resolution. Only uniforms change: callers can retain
    /// the uploaded vertex/index buffers while updating `translation` per frame.
    /// Source clips move with the geometry; the target attachment clips its edges.
    /// Invalid values leave the previous viewport and translation unchanged.
    pub fn update_viewport_translated(
        &mut self,
        ctx: &RenderContext,
        logical_size: Vec2,
        translation: Vec2,
    ) -> bool {
        if !valid_viewport_translation(logical_size, translation) {
            return false;
        }
        if self.logical_size == logical_size && self.translation == translation {
            return true;
        }
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            self.resource_error = Some(ResourceBudgetError::WrongDomain);
            return false;
        }
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = match transaction.new_upload_frame() {
            Ok(pins) => pins,
            Err(error) => {
                self.resource_error = Some(error);
                return false;
            }
        };
        if let Err(error) = pins.retain_resource(&self.base_allocation) {
            self.resource_error = Some(error);
            return false;
        }
        for allocation in [
            self.debug_wireframe.as_ref().map(|d| &d.allocation),
            self.debug_overlay.as_ref().map(|d| &d.allocation),
        ]
        .into_iter()
        .flatten()
        {
            if let Err(error) = pins.retain_resource(allocation) {
                self.resource_error = Some(error);
                return false;
            }
        }
        self.logical_size = logical_size;
        self.translation = translation;
        let uniform = ScreenUniform {
            size: [logical_size.x, logical_size.y],
            output_encoding: [u8::from(self.output_needs_srgb_encoding) as f32, 0.0],
            translation: [translation.x, translation.y],
            _padding: [0.; 2],
        };
        ctx.queue()
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        if let Some(debug) = &self.debug_wireframe {
            self.write_wireframe_uniform(ctx, &debug.fill_buffer, WIREFRAME_FILL_COLOR);
            self.write_wireframe_uniform(ctx, &debug.stroke_buffer, WIREFRAME_STROKE_COLOR);
        }
        if let Some(debug) = &self.debug_overlay {
            self.write_wireframe_overlay_uniform(ctx, &debug.uniform_buffer);
        }
        let encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render.ui.viewport-uniforms"),
            });
        if let Err(error) = transaction.submit_tracked(encoder.finish(), pins) {
            self.resource_error = Some(error);
            return false;
        }
        true
    }

    fn write_wireframe_uniform(&self, ctx: &RenderContext, buffer: &Buffer, color: [f32; 4]) {
        let uniform = WireframeUniform {
            size: [self.logical_size.x, self.logical_size.y],
            translation: [self.translation.x, self.translation.y],
            color,
        };
        ctx.queue()
            .write_buffer(buffer, 0, bytemuck::bytes_of(&uniform));
    }

    fn surface_encoded_clear_color(&self, color: Color) -> Color {
        surface_encoded_clear_color(color, self.output_needs_srgb_encoding)
    }

    fn write_wireframe_overlay_uniform(&self, ctx: &RenderContext, buffer: &Buffer) {
        let uniform = WireframeOverlayUniform {
            size_line: [
                self.logical_size.x,
                self.logical_size.y,
                OVERLAY_LINE_WIDTH,
                0.0,
            ],
            line_color: OVERLAY_LINE_COLOR,
            fill_color: OVERLAY_FILL_COLOR,
            translation: [self.translation.x, self.translation.y],
            _padding: [0.; 2],
        };
        ctx.queue()
            .write_buffer(buffer, 0, bytemuck::bytes_of(&uniform));
    }

    pub fn update_font_atlas(&mut self, ctx: &RenderContext, atlas: &SharedFontAtlas) {
        if let Err(error) = self.try_update_font_atlas(ctx, atlas) {
            self.resource_error = Some(error);
        }
    }

    pub fn try_update_font_atlas(
        &mut self,
        ctx: &RenderContext,
        atlas: &SharedFontAtlas,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let mut atlas_ref = atlas.borrow_mut();
        let (width, height) = atlas_ref.texture_dimensions();
        let needs_resize = self.glyph_size != (width, height);
        if !needs_resize && self.uploaded_font == Some(atlas_ref.texture_version()) {
            return Ok(());
        }
        let allocation = if needs_resize {
            Some(self.scope.allocate(
                ResourceClass::Texture,
                u64::from(width.max(1)) * u64::from(height.max(1)),
            )?)
        } else {
            None
        };
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = transaction.new_upload_frame()?;
        pins.retain_resource(allocation.as_ref().unwrap_or(&self.glyph_allocation))?;
        let dirty_region = atlas_ref.take_dirty_region_since(if needs_resize {
            None
        } else {
            self.uploaded_font
        });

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
            self.glyph_allocation = allocation.unwrap();
        }

        if let Some(region) = dirty_region {
            let (data, bytes_per_row) =
                atlas_region_bytes(atlas_ref.texture_data(), width, 1, region);
            if !data.is_empty() {
                self.atlas_upload_bytes = self.atlas_upload_bytes.saturating_add(data.len() as u64);
                ctx.queue().write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.glyph_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: region.x,
                            y: region.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(region.height),
                    },
                    wgpu::Extent3d {
                        width: region.width.max(1),
                        height: region.height.max(1),
                        depth_or_array_layers: 1,
                    },
                );
            }
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.atlas-upload"),
                });
            transaction.submit_tracked(encoder.finish(), pins)?;
            self.uploaded_font = Some(atlas_ref.texture_version());
        }
        Ok(())
    }

    pub fn update_image_atlas(&mut self, ctx: &RenderContext, atlas: &SharedImageAtlas) {
        if let Err(error) = self.try_update_image_atlas(ctx, atlas) {
            self.resource_error = Some(error);
        }
    }

    pub fn try_update_image_atlas(
        &mut self,
        ctx: &RenderContext,
        atlas: &SharedImageAtlas,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let mut atlas_ref = atlas.borrow_mut();
        let (width, height) = atlas_ref.texture_dimensions();
        let needs_resize = self.image_size != (width, height);
        if !needs_resize && self.uploaded_images == Some(atlas_ref.texture_version()) {
            return Ok(());
        }
        let allocation = if needs_resize {
            Some(self.scope.allocate(
                ResourceClass::Texture,
                u64::from(width.max(1)) * u64::from(height.max(1)) * 4,
            )?)
        } else {
            None
        };
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = transaction.new_upload_frame()?;
        pins.retain_resource(allocation.as_ref().unwrap_or(&self.image_allocation))?;
        let dirty_region = atlas_ref.take_dirty_region_since(if needs_resize {
            None
        } else {
            self.uploaded_images
        });

        if needs_resize {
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
                format: TextureFormat::Rgba8UnormSrgb,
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
            self.image_size = (width, height);
            self.image_allocation = allocation.unwrap();
        }

        if let Some(region) = dirty_region {
            let (data, bytes_per_row) =
                atlas_region_bytes(atlas_ref.texture_data(), width, 4, region);
            if !data.is_empty() {
                self.atlas_upload_bytes = self.atlas_upload_bytes.saturating_add(data.len() as u64);
                ctx.queue().write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.image_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: region.x,
                            y: region.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(region.height.max(1)),
                    },
                    wgpu::Extent3d {
                        width: region.width.max(1),
                        height: region.height.max(1),
                        depth_or_array_layers: 1,
                    },
                );
            }
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.atlas-upload"),
                });
            transaction.submit_tracked(encoder.finish(), pins)?;
            self.uploaded_images = Some(atlas_ref.texture_version());
        }
        Ok(())
    }

    pub fn upload_mesh(&mut self, ctx: &RenderContext, mesh: &UiMesh) {
        if let Err(error) = self.try_upload_mesh(ctx, mesh) {
            self.resource_error = Some(error);
        }
    }
    pub fn try_upload_mesh(
        &mut self,
        ctx: &RenderContext,
        mesh: &UiMesh,
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if mesh.vertices.is_empty() && mesh.indices.is_empty() && mesh.glyphs.is_empty() {
            self.draw_images.clear();
            self.vector_errors.clear();
            if let Some(vectors) = &mut self.vectors {
                vectors.clear_unused();
            }
            self.num_vertices = 0;
            self.num_indices = 0;
            self.mesh_content_revision = self.mesh_content_revision.wrapping_add(1);
            self.primitive_ranges.clear();
            self.draw_ranges.clear();
            self.paint_range_count = 0;
            self.mesh_upload_bytes = 0;
            self.resource_error = None;
            return Ok(());
        }

        let compiled = compile_ui_mesh(mesh);
        let vertices = compiled.vertices;
        let indices = compiled.indices;
        // Admit both growth allocations before either old buffer or painter plan is mutated.
        let vertex_bytes = std::mem::size_of_val(vertices.as_slice()) as u64;
        let index_bytes = std::mem::size_of_val(indices.as_slice()) as u64;
        let vertex_allocation = if vertex_bytes > self.vertex_buffer_capacity {
            Some(
                self.scope
                    .allocate(ResourceClass::Geometry, buffer_capacity(vertex_bytes))?,
            )
        } else {
            None
        };
        let index_allocation = if index_bytes > self.index_buffer_capacity {
            Some(
                self.scope
                    .allocate(ResourceClass::Geometry, buffer_capacity(index_bytes))?,
            )
        } else {
            None
        };

        let old_images = std::mem::take(&mut self.draw_images);
        let old_ranges = std::mem::take(&mut self.draw_ranges);
        self.resource_error = None;
        self.prepare_image_batches(ctx, mesh, &vertices, &indices);
        if let Some(error) = self.resource_error {
            self.draw_images = old_images;
            self.draw_ranges = old_ranges;
            return Err(error);
        }
        if vertices == self.uploaded_vertices && indices == self.uploaded_indices {
            // An empty frame disables drawing without discarding resident buffers. Restoring
            // those same bytes must restore their active counts even though no upload is needed.
            self.num_vertices = vertices.len() as u32;
            self.num_indices = indices.len() as u32;
            self.mesh_content_revision = self.mesh_content_revision.wrapping_add(1);
            self.primitive_ranges = compiled.primitive_ranges;
            self.paint_range_count = compiled.paint_range_count;
            self.mesh_upload_bytes = 0;
            return Ok(());
        }
        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let mut pins = match transaction.new_upload_frame() {
            Ok(pins) => pins,
            Err(error) => {
                self.draw_images = old_images;
                self.draw_ranges = old_ranges;
                return Err(error);
            }
        };
        // Pin the complete candidate before writes. Old buffers remain charged until replacement
        // and any earlier submission have both released them.
        for allocation in [
            &self.base_allocation,
            &self.glyph_allocation,
            &self.image_allocation,
        ] {
            pins.retain_resource(allocation)?;
        }
        for allocation in [
            vertex_allocation
                .as_ref()
                .or(self.vertex_allocation.as_ref()),
            index_allocation.as_ref().or(self.index_allocation.as_ref()),
        ]
        .into_iter()
        .flatten()
        {
            pins.retain_resource(allocation)?;
        }
        let vertex_upload_bytes = write_buffer_delta(
            ctx,
            &mut self.vertex_buffer,
            &mut self.vertex_buffer_capacity,
            &mut self.uploaded_vertices,
            "render.ui.vertex.buffer",
            &vertices,
            wgpu::BufferUsages::VERTEX,
        );
        let index_upload_bytes = write_buffer_delta(
            ctx,
            &mut self.index_buffer,
            &mut self.index_buffer_capacity,
            &mut self.uploaded_indices,
            "render.ui.index.buffer",
            &indices,
            wgpu::BufferUsages::INDEX,
        );

        if let Some(allocation) = vertex_allocation {
            self.vertex_allocation = Some(allocation);
        }
        if let Some(allocation) = index_allocation {
            self.index_allocation = Some(allocation);
        }
        let encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render.ui.mesh-upload"),
            });
        transaction.submit_tracked(encoder.finish(), pins)?;
        self.primitive_ranges = compiled.primitive_ranges;
        self.paint_range_count = compiled.paint_range_count;
        self.mesh_upload_bytes = vertex_upload_bytes.saturating_add(index_upload_bytes);
        self.num_vertices = vertices.len() as u32;
        self.num_indices = indices.len() as u32;
        self.mesh_content_revision = self.mesh_content_revision.wrapping_add(1);
        self.resource_error = None;
        Ok(())
    }

    pub fn vector_stats(&self) -> VectorGpuStats {
        self.vectors
            .as_ref()
            .map_or_else(VectorGpuStats::default, VectorRenderer::stats)
    }
    pub fn vector_errors(&self) -> &[String] {
        &self.vector_errors
    }

    fn prepare_image_batches(
        &mut self,
        ctx: &RenderContext,
        mesh: &UiMesh,
        vertices: &[GpuVertex],
        indices: &[u32],
    ) {
        self.draw_images.clear();
        self.draw_ranges.clear();
        self.vector_errors.clear();
        if mesh.paint_images.is_empty() {
            if !indices.is_empty() {
                self.draw_ranges.push(0..indices.len() as u32);
                self.draw_images.push(DrawImage::Atlas);
            }
            if let Some(vectors) = &mut self.vectors {
                vectors.clear_unused();
            }
            return;
        }
        if self.vectors.is_none()
            && mesh
                .paint_images
                .iter()
                .any(|image| !matches!(image, PaintImage::External(_)))
        {
            match VectorRenderer::with_consumer(
                ctx,
                &self.image_layout,
                &self.image_sampler,
                self.scope.consumer.clone(),
            ) {
                Ok(renderer) => self.vectors = Some(renderer),
                Err(error) => {
                    if let super::vector::VectorGpuError::Resources(reason) = &error {
                        self.resource_error = Some(*reason);
                    }
                    self.vector_errors.push(error.to_string());
                    return;
                }
            }
        }
        let scale = ctx.surface_config().map_or(1.0, |c| {
            (c.width as f32 / self.logical_size.x).max(c.height as f32 / self.logical_size.y)
        });
        let mut prepared: HashMap<(u8, usize, u32, u32), Option<Arc<PreparedVector>>> =
            HashMap::new();
        // queue.write_texture is ordered before this one tracked submission. A frame
        // with dozens of thumbnails must not spend one in-flight slot per raster.
        let mut raster_batch: Option<FramePins> = None;
        let flush_rasters = |pins: FramePins| {
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.raster-batch"),
                });
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .map(|_| ())
        };
        for (triangle, face) in indices.as_chunks::<3>().0.iter().enumerate() {
            let vertex = &vertices[face[0] as usize];
            let mut image = DrawImage::Atlas;
            if prepared_image_mode(vertex.mode) {
                let image_index = vertex.data[0] as usize;
                if let Some(PaintImage::External(id)) = mesh.paint_images.get(image_index) {
                    // Keep the ID even before the producer registers its first texture.
                    // The binding is resolved at draw time, independently of mesh uploads.
                    image = DrawImage::External(*id);
                } else {
                    let a = &vertices[face[0] as usize];
                    let b = &vertices[face[1] as usize];
                    let c = &vertices[face[2] as usize];
                    let uv1 = Vec2::new(b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]);
                    let uv2 = Vec2::new(c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
                    let p1 =
                        Vec2::new(b.position[0] - a.position[0], b.position[1] - a.position[1]);
                    let p2 =
                        Vec2::new(c.position[0] - a.position[0], c.position[1] - a.position[1]);
                    let det = uv1.x * uv2.y - uv1.y * uv2.x;
                    if !det.is_finite() || det.abs() < 1e-6 {
                        continue;
                    }
                    let width = (((p1 * uv2.y - p2 * uv1.y) / det).length() * scale - 0.001)
                        .ceil()
                        .max(1.0) as u32;
                    let height = (((p2 * uv1.x - p1 * uv2.x) / det).length() * scale - 0.001)
                        .ceil()
                        .max(1.0) as u32;
                    let key = match mesh.paint_images.get(image_index) {
                        Some(PaintImage::Vector(source)) => {
                            (1, Arc::as_ptr(source) as usize, width, height)
                        }
                        Some(PaintImage::Raster {
                            pixels,
                            width,
                            height,
                        }) => (
                            2,
                            Arc::as_ptr(pixels) as *const u8 as usize,
                            *width,
                            *height,
                        ),
                        None | Some(PaintImage::External(_)) => (0, image_index, width, height),
                    };
                    let prepared_image = prepared
                        .entry(key)
                        .or_insert_with(|| {
                            let result = match mesh.paint_images.get(image_index) {
                                Some(PaintImage::Vector(geometry)) => raster_batch
                                    .take()
                                    .map(flush_rasters)
                                    .transpose()
                                    .map_err(super::vector::VectorGpuError::Resources)
                                    .and_then(|_| {
                                        self.vectors.as_mut().unwrap().prepare(
                                            ctx,
                                            geometry.clone(),
                                            width,
                                            height,
                                        )
                                    }),
                                Some(PaintImage::Raster {
                                    pixels,
                                    width,
                                    height,
                                }) => {
                                    if let Some(prepared) = self
                                        .vectors
                                        .as_mut()
                                        .unwrap()
                                        .cached_raster(pixels, *width, *height)
                                    {
                                        return Some(prepared);
                                    }
                                    let admission = if raster_batch.is_none() {
                                        ctx.device_resources()
                                            .allocation_transaction()
                                            .new_upload_frame()
                                            .map(|pins| raster_batch = Some(pins))
                                    } else {
                                        Ok(())
                                    };
                                    admission
                                        .map_err(super::vector::VectorGpuError::Resources)
                                        .and_then(|_| {
                                            self.vectors.as_mut().unwrap().upload_raster_batched(
                                                ctx,
                                                pixels.clone(),
                                                *width,
                                                *height,
                                                raster_batch.as_mut().unwrap(),
                                            )
                                        })
                                }
                                None | Some(PaintImage::External(_)) => {
                                    if self.vector_errors.len() < 16 {
                                        self.vector_errors
                                            .push("invalid frame image reference".into());
                                    }
                                    return None;
                                }
                            };
                            match result {
                                Ok(image) => Some(image),
                                Err(error) => {
                                    if let super::vector::VectorGpuError::Resources(reason) = &error
                                    {
                                        self.resource_error = Some(*reason);
                                    }
                                    if self.vector_errors.len() < 16 {
                                        self.vector_errors.push(error.to_string());
                                    }
                                    None
                                }
                            }
                        })
                        .clone();
                    // Failure is diagnosed, not sampled from an unrelated atlas.
                    let Some(prepared_image) = prepared_image else {
                        continue;
                    };
                    image = DrawImage::Prepared(prepared_image);
                }
            }
            let start = (triangle * 3) as u32;
            let same = self
                .draw_images
                .last()
                .is_some_and(|old| old.same_binding(&image));
            if same && self.draw_ranges.last().is_some_and(|r| r.end == start) {
                self.draw_ranges.last_mut().unwrap().end += 3;
            } else {
                self.draw_ranges.push(start..start + 3);
                self.draw_images.push(image);
            }
        }
        if let Some(pins) = raster_batch.take()
            && let Err(error) = flush_rasters(pins)
        {
            self.resource_error = Some(error);
            if self.vector_errors.len() < 16 {
                self.vector_errors.push(error.to_string());
            }
        }
        for error in &self.vector_errors {
            log::warn!("vector preparation: {error}");
        }
    }

    /// GPU-owned images from external producers (3D viewports, pathtracer, thumbnails).
    pub fn external_images(&self) -> &ExternalImageRegistry {
        &self.external_images
    }

    pub fn external_images_mut(&mut self) -> &mut ExternalImageRegistry {
        &mut self.external_images
    }

    /// Dedicated GPU target pool for UI-owned offscreen surfaces and spatial UI targets.
    pub fn surface_targets(&self) -> &UiTargetPool {
        &self.surface_targets
    }

    pub fn surface_targets_mut(&mut self) -> &mut UiTargetPool {
        &mut self.surface_targets
    }

    /// Disjoint mutable borrow of external producer images alongside read-only UI surface targets.
    pub fn external_images_and_surface_targets(
        &mut self,
    ) -> (&mut ExternalImageRegistry, &UiTargetPool) {
        (&mut self.external_images, &self.surface_targets)
    }

    fn resolve_image_target(&self, id: ExternalImageId) -> Option<&Arc<ExternalImageTarget>> {
        self.surface_targets
            .get(id)
            .or_else(|| self.external_images.get(id))
    }

    fn resolve_image_bind_group(&self, id: ExternalImageId) -> Option<&wgpu::BindGroup> {
        self.surface_targets
            .bind_group(id)
            .or_else(|| self.external_images.bind_group(id))
    }

    fn pin_image_target(
        &self,
        id: ExternalImageId,
        pins: &mut FramePins,
    ) -> Result<(), ResourceBudgetError> {
        if self.surface_targets.get(id).is_some() {
            self.surface_targets.pin_target(id, pins)
        } else {
            self.external_images.pin_image(id, pins)
        }
    }

    pub(super) fn surface_format(&self) -> TextureFormat {
        self.target_format
    }

    pub(super) fn surface_texture_versions(
        &self,
    ) -> (Option<TextureVersion>, Option<TextureVersion>) {
        (self.uploaded_font, self.uploaded_images)
    }

    fn prepare_draw_images_for_mesh(
        &mut self,
        ctx: &RenderContext,
        vertices: &[GpuVertex],
        indices: &[u32],
        paint_images: &[PaintImage],
        scale: f32,
    ) -> Result<(Vec<Range<u32>>, Vec<DrawImage>), ResourceBudgetError> {
        let mut draw_ranges: Vec<Range<u32>> = Vec::new();
        let mut draw_images: Vec<DrawImage> = Vec::new();
        if paint_images.is_empty() {
            if !indices.is_empty() {
                draw_ranges.push(0..indices.len() as u32);
                draw_images.push(DrawImage::Atlas);
            }
            return Ok((draw_ranges, draw_images));
        }
        if self.vectors.is_none()
            && paint_images
                .iter()
                .any(|image| !matches!(image, PaintImage::External(_)))
        {
            match VectorRenderer::with_consumer(
                ctx,
                &self.image_layout,
                &self.image_sampler,
                self.scope.consumer.clone(),
            ) {
                Ok(renderer) => self.vectors = Some(renderer),
                Err(super::vector::VectorGpuError::Resources(reason)) => return Err(reason),
                Err(error) => {
                    if self.vector_errors.len() < 16 {
                        self.vector_errors.push(error.to_string());
                    }
                    return Ok((draw_ranges, draw_images));
                }
            }
        }
        let mut prepared: HashMap<(u8, usize, u32, u32), Option<Arc<PreparedVector>>> =
            HashMap::new();
        let mut raster_batch: Option<FramePins> = None;
        let flush_rasters = |pins: FramePins| {
            let encoder = ctx
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("render.ui.surface.raster-batch"),
                });
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .map(|_| ())
        };
        for (triangle, face) in indices.as_chunks::<3>().0.iter().enumerate() {
            let vertex = &vertices[face[0] as usize];
            let mut image = DrawImage::Atlas;
            if prepared_image_mode(vertex.mode) {
                let image_index = vertex.data[0] as usize;
                if let Some(PaintImage::External(id)) = paint_images.get(image_index) {
                    image = DrawImage::External(*id);
                } else {
                    let a = &vertices[face[0] as usize];
                    let b = &vertices[face[1] as usize];
                    let c = &vertices[face[2] as usize];
                    let uv1 = Vec2::new(b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]);
                    let uv2 = Vec2::new(c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]);
                    let p1 =
                        Vec2::new(b.position[0] - a.position[0], b.position[1] - a.position[1]);
                    let p2 =
                        Vec2::new(c.position[0] - a.position[0], c.position[1] - a.position[1]);
                    let det = uv1.x * uv2.y - uv1.y * uv2.x;
                    if !det.is_finite() || det.abs() < 1e-6 {
                        continue;
                    }
                    let width = (((p1 * uv2.y - p2 * uv1.y) / det).length() * scale - 0.001)
                        .ceil()
                        .max(1.0) as u32;
                    let height = (((p2 * uv1.x - p1 * uv2.x) / det).length() * scale - 0.001)
                        .ceil()
                        .max(1.0) as u32;
                    let key = match paint_images.get(image_index) {
                        Some(PaintImage::Vector(source)) => {
                            (1, Arc::as_ptr(source) as usize, width, height)
                        }
                        Some(PaintImage::Raster {
                            pixels,
                            width,
                            height,
                        }) => (
                            2,
                            Arc::as_ptr(pixels) as *const u8 as usize,
                            *width,
                            *height,
                        ),
                        None | Some(PaintImage::External(_)) => (0, image_index, width, height),
                    };
                    let mut resource_err = None;
                    let prepared_image = prepared
                        .entry(key)
                        .or_insert_with(|| {
                            let result = match paint_images.get(image_index) {
                                Some(PaintImage::Vector(geometry)) => raster_batch
                                    .take()
                                    .map(flush_rasters)
                                    .transpose()
                                    .map_err(super::vector::VectorGpuError::Resources)
                                    .and_then(|_| {
                                        self.vectors.as_mut().unwrap().prepare(
                                            ctx,
                                            geometry.clone(),
                                            width,
                                            height,
                                        )
                                    }),
                                Some(PaintImage::Raster {
                                    pixels,
                                    width,
                                    height,
                                }) => {
                                    if let Some(prepared) = self
                                        .vectors
                                        .as_mut()
                                        .unwrap()
                                        .cached_raster(pixels, *width, *height)
                                    {
                                        return Some(prepared);
                                    }
                                    let admission = if raster_batch.is_none() {
                                        ctx.device_resources()
                                            .allocation_transaction()
                                            .new_upload_frame()
                                            .map(|pins| raster_batch = Some(pins))
                                    } else {
                                        Ok(())
                                    };
                                    admission
                                        .map_err(super::vector::VectorGpuError::Resources)
                                        .and_then(|_| {
                                            self.vectors.as_mut().unwrap().upload_raster_batched(
                                                ctx,
                                                pixels.clone(),
                                                *width,
                                                *height,
                                                raster_batch.as_mut().unwrap(),
                                            )
                                        })
                                }
                                None | Some(PaintImage::External(_)) => return None,
                            };
                            match result {
                                Ok(image) => Some(image),
                                Err(super::vector::VectorGpuError::Resources(reason)) => {
                                    resource_err = Some(reason);
                                    None
                                }
                                Err(error) => {
                                    if self.vector_errors.len() < 16 {
                                        self.vector_errors.push(error.to_string());
                                    }
                                    None
                                }
                            }
                        })
                        .clone();
                    if let Some(reason) = resource_err {
                        return Err(reason);
                    }
                    let Some(prepared_image) = prepared_image else {
                        continue;
                    };
                    image = DrawImage::Prepared(prepared_image);
                }
            }
            let start = (triangle * 3) as u32;
            let same = draw_images
                .last()
                .is_some_and(|old| old.same_binding(&image));
            if same && draw_ranges.last().is_some_and(|r| r.end == start) {
                draw_ranges.last_mut().unwrap().end += 3;
            } else {
                draw_ranges.push(start..start + 3);
                draw_images.push(image);
            }
        }
        if let Some(pins) = raster_batch.take() {
            flush_rasters(pins)?;
        }
        Ok((draw_ranges, draw_images))
    }

    /// Share the window's prepared atlas and pipeline, with an immutable viewport
    /// and independent geometry for every encoded surface.
    pub(super) fn encode_surface_mesh(
        &mut self,
        ctx: &RenderContext,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        target: &ExternalImageTarget,
        logical_size: Vec2,
        mesh: CompiledUiMesh,
        paint_images: &[PaintImage],
    ) -> Result<(), ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let target_lease = target
            .allocation()
            .ok_or(ResourceBudgetError::WrongDomain)?;
        let (phys_w, phys_h) = target.size();
        let scale = (phys_w as f32 / logical_size.x.max(1.0))
            .max(phys_h as f32 / logical_size.y.max(1.0))
            .max(1.0);
        let (draw_ranges, draw_images) = self.prepare_draw_images_for_mesh(
            ctx,
            &mesh.vertices,
            &mesh.indices,
            paint_images,
            scale,
        )?;
        for image in &draw_images {
            match image {
                DrawImage::Atlas => {}
                DrawImage::Prepared(prepared) => prepared.pin_frame(pins)?,
                DrawImage::External(id) => self.pin_image_target(*id, pins)?,
            }
        }
        let buffers = if mesh.indices.is_empty() {
            pins.retain_resource(target_lease)?;
            None
        } else {
            let output_needs_srgb = !target.format().is_srgb();
            let viewport = ScreenUniform {
                size: [logical_size.x, logical_size.y],
                output_encoding: [u8::from(output_needs_srgb) as f32, 0.0],
                translation: [0.0; 2],
                _padding: [0.0; 2],
            };
            let uniform_lease = self.scope.allocate(
                ResourceClass::PipelineAuxiliary,
                std::mem::size_of_val(&viewport) as u64,
            )?;
            let vertex_lease = self.scope.allocate(
                ResourceClass::Geometry,
                std::mem::size_of_val(mesh.vertices.as_slice()) as u64,
            )?;
            let index_lease = self.scope.allocate(
                ResourceClass::Geometry,
                std::mem::size_of_val(mesh.indices.as_slice()) as u64,
            )?;
            pins.retain_resources(&[
                target_lease,
                &self.glyph_allocation,
                &self.image_allocation,
                &uniform_lease,
                &vertex_lease,
                &index_lease,
            ])?;
            let device = ctx.device();
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.viewport"),
                contents: bytemuck::bytes_of(&viewport),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.surface.viewport.binding"),
                layout: &self.uniform_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.vertices"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.ui.surface.indices"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            Some((binding, vertices, indices))
        };
        let target_format = target.format();
        if target_format != self.target_format
            && !self.extra_surface_pipelines.contains_key(&target_format)
        {
            let pipelines = create_ui_pipelines(
                ctx.device(),
                &self.ui_shader,
                &self.ui_pipeline_layout,
                target_format,
            );
            self.extra_surface_pipelines
                .insert(target_format, pipelines);
        }
        let (pipeline_main, pipeline_external_srgb) = if target_format == self.target_format {
            (&self.pipeline_main, &self.pipeline_external_srgb)
        } else {
            let (main, ext) = &self.extra_surface_pipelines[&target_format];
            (main, ext)
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.surface"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.render_view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let Some((binding, vertices, indices)) = &buffers {
                pass.set_pipeline(pipeline_main);
                pass.set_bind_group(0, binding, &[]);
                pass.set_bind_group(1, &self.glyph_bind_group, &[]);
                pass.set_bind_group(2, &self.image_bind_group, &[]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
                for (range, image) in draw_ranges.iter().zip(&draw_images) {
                    let (bind_group, encoded) = match image {
                        DrawImage::Atlas => (&self.image_bind_group, false),
                        DrawImage::Prepared(prepared) => (&prepared.bind_group, false),
                        DrawImage::External(id) => {
                            let Some(bind_group) = self.resolve_image_bind_group(*id) else {
                                continue;
                            };
                            let encoded = self.resolve_image_target(*id).is_some_and(|t| {
                                t.encoding() != ExternalImageEncoding::LinearPremultiplied
                            });
                            (bind_group, encoded)
                        }
                    };
                    pass.set_pipeline(if encoded {
                        pipeline_external_srgb
                    } else {
                        pipeline_main
                    });
                    pass.set_bind_group(2, bind_group, &[]);
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
            }
        }
        if target.mip_level_count() > 1 {
            self.mipmap_generator
                .encode_mipmaps(ctx.device(), encoder, target);
        }
        Ok(())
    }

    fn image_available(&self, image: &DrawImage) -> bool {
        match image {
            DrawImage::External(id) => self.resolve_image_target(*id).is_some(),
            _ => true,
        }
    }

    /// Resets counters which describe data transferred during one host frame.
    pub fn begin_frame(&mut self) {
        self.mesh_upload_bytes = 0;
        self.atlas_upload_bytes = 0;
    }

    /// Returns the exact UI draw plan used by the current renderer state.
    ///
    /// Call this only after a successful render. `includes_grid` must match the
    /// render entry point used for that frame.
    pub fn current_frame_stats(&self, includes_grid: bool) -> UiRenderStats {
        let mut stats = ui_render_stats(UiRenderPlanStats {
            mode: self.debug_mode,
            wireframe_supported: self.wireframe_supported,
            includes_grid,
            buffers_ready: self.vertex_buffer.is_some() && self.index_buffer.is_some(),
            vertices: self.num_vertices,
            indices: self.num_indices,
            primitive_ranges: &self.primitive_ranges,
            draw_range_count: self
                .draw_images
                .iter()
                .filter(|i| self.image_available(i))
                .count(),
            normal_indices: self
                .draw_ranges
                .iter()
                .zip(&self.draw_images)
                .filter(|(_, image)| self.image_available(image))
                .map(|(range, _)| u64::from(range.end - range.start))
                .sum(),
            paint_range_count: self.paint_range_count,
            mesh_upload_bytes: self.mesh_upload_bytes,
            atlas_upload_bytes: self.atlas_upload_bytes,
        });
        stats.vector = self.vector_stats();
        stats
    }

    pub fn render_to_surface(
        &self,
        ctx: &RenderContext,
        clear_color: Color,
    ) -> Result<(), CurrentSurfaceTexture> {
        self.render_to_surface_with_grid(ctx, clear_color, None)
    }

    pub fn render_to_surface_with_grid(
        &self,
        ctx: &RenderContext,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) -> Result<(), CurrentSurfaceTexture> {
        let surface = ctx
            .surface()
            .expect("UiMeshRenderer requires an active surface");
        let output = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            error => return Err(error),
        };
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.render_to_view_with_grid(ctx, &view, clear_color, grid);
        ctx.queue().present(output);
        Ok(())
    }

    pub fn render_to_view(&self, ctx: &RenderContext, view: &TextureView, clear_color: Color) {
        self.render_to_view_with_grid(ctx, view, clear_color, None);
    }

    pub fn render_to_view_with_grid(
        &self,
        ctx: &RenderContext,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) {
        let mut encoder = ctx
            .device()
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render.ui.encoder"),
            });

        let mut pins = match ctx.device_resources().new_frame() {
            Ok(pins) => pins,
            Err(_) => return,
        };
        if self.pin_frame(&mut pins).is_err()
            || grid.is_some_and(|grid| grid.pin_frame(&mut pins).is_err())
        {
            return;
        }
        self.encode_to_view_with_grid(&mut encoder, view, clear_color, grid);
        let _ = ctx
            .device_resources()
            .submit_tracked(encoder.finish(), pins);
    }

    /// Toggle whole-window retained UI layer compositing (default: enabled).
    pub fn set_retained_layer_enabled(&mut self, enabled: bool) {
        self.retained_layer.set_enabled(enabled);
    }

    pub fn retained_layer_enabled(&self) -> bool {
        self.retained_layer.enabled()
    }

    pub fn retained_layer_stats(&self) -> RetainedUiStats {
        self.retained_layer.stats()
    }

    /// Prepare the whole-window retained UI layer for the upcoming swapchain pass.
    ///
    /// - Frame 0 after any UI change: draws directly (zero extra pass during resize/drag).
    /// - Frame 1 with unchanged UI: bakes static UI segment(s) once into offscreen textures.
    /// - Frames 2+ with unchanged UI (e.g. continuous 3D/pathtrace rendering): skips all UI
    ///   rasterization and composites via 1 fullscreen triangle per static segment + live
    ///   `ExternalImage` viewport quad(s).
    pub fn prepare_retained_layer(
        &mut self,
        ctx: &RenderContext,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        physical_size: (u32, u32),
        clear_color: Color,
    ) -> Result<bool, ResourceBudgetError> {
        if !Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if !self.retained_layer.enabled()
            || self.debug_mode != UiDebugMode::Normal
            || self.num_indices == 0
            || self.vertex_buffer.is_none()
            || self.index_buffer.is_none()
        {
            self.retained_layer.clear_frame_activation();
            return Ok(false);
        }

        let mut segment_plans: Vec<RetainedSegmentPlan> = Vec::new();
        let mut steps: Vec<RetainedCompositeStep> = Vec::new();
        let mut surface_target_ptrs: Vec<(ExternalImageId, usize)> = Vec::new();
        let mut current_start: Option<usize> = None;
        let mut current_indices: u64 = 0;

        let flush_static = |start: &mut Option<usize>,
                            end: usize,
                            index_count: &mut u64,
                            segment_plans: &mut Vec<RetainedSegmentPlan>,
                            steps: &mut Vec<RetainedCompositeStep>| {
            if let Some(s) = start.take() {
                let segment_index = segment_plans.len();
                let opaque_clear = steps.is_empty();
                segment_plans.push(RetainedSegmentPlan {
                    draw_indices: s..end,
                    opaque_clear,
                    index_count: *index_count,
                });
                steps.push(RetainedCompositeStep::BlitSegment {
                    segment_index,
                    opaque_replace: opaque_clear,
                });
                *index_count = 0;
            }
        };

        for (draw_index, (range, image)) in
            self.draw_ranges.iter().zip(&self.draw_images).enumerate()
        {
            let is_live_external = match image {
                DrawImage::External(id) => {
                    if let Some(surface_target) = self.surface_targets.get(*id) {
                        surface_target_ptrs.push((*id, Arc::as_ptr(surface_target) as usize));
                        false
                    } else {
                        true
                    }
                }
                DrawImage::Atlas | DrawImage::Prepared(_) => false,
            };
            if is_live_external {
                flush_static(
                    &mut current_start,
                    draw_index,
                    &mut current_indices,
                    &mut segment_plans,
                    &mut steps,
                );
                steps.push(RetainedCompositeStep::LiveExternalDraw { draw_index });
            } else {
                if current_start.is_none() {
                    current_start = Some(draw_index);
                }
                current_indices =
                    current_indices.saturating_add(u64::from(range.end - range.start));
            }
        }
        flush_static(
            &mut current_start,
            self.draw_ranges.len(),
            &mut current_indices,
            &mut segment_plans,
            &mut steps,
        );

        if segment_plans.is_empty() || segment_plans.len() > MAX_RETAINED_SEGMENTS {
            self.retained_layer.clear_frame_activation();
            return Ok(false);
        }

        let key = RetainedUiKey::new(
            self.mesh_content_revision,
            physical_size,
            self.logical_size,
            self.translation,
            clear_color,
            self.target_format,
            self.uploaded_font,
            self.uploaded_images,
            surface_target_ptrs,
        );

        let bake_plans = self.retained_layer.begin_prepare(
            ctx.device(),
            &self.scope,
            pins,
            key,
            segment_plans,
            steps,
        )?;
        if let Some(plans) = bake_plans {
            let encoded_clear = self.surface_encoded_clear_color(clear_color);
            for (seg_index, plan) in plans.iter().enumerate() {
                let target_view = &self
                    .retained_layer
                    .segment_target(seg_index)
                    .expect("allocated retained UI segment")
                    .view;
                let load_color = if plan.opaque_clear {
                    encoded_clear
                } else {
                    Color::TRANSPARENT
                };
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("render.ui.retained_layer.bake"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: target_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(load_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                self.draw_main_range(&mut pass, plan.draw_indices.clone());
            }
        }
        Ok(self.retained_layer.is_active_for_frame())
    }

    /// Resolve whether the encoder carrying any newly baked retained UI layer entered the GPU queue.
    pub fn finish_retained_layer_frame(&mut self, submitted: bool) {
        self.retained_layer.finish_frame(submitted);
    }

    /// Appends the UI pass after producer passes in the same command encoder.
    /// The caller owns submission and presentation.
    pub fn encode_to_view_with_grid(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &TextureView,
        clear_color: Color,
        grid: Option<&UiGridRenderer>,
    ) {
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("render.ui.pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.surface_encoded_clear_color(clear_color)),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if let Some(grid_renderer) = grid {
                grid_renderer.draw(&mut pass);
            }

            match self.debug_mode {
                UiDebugMode::Normal => {
                    if grid.is_none() && self.retained_layer.is_active_for_frame() {
                        self.draw_retained_composite(&mut pass);
                    } else {
                        self.draw_main(&mut pass);
                    }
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
    }

    /// Compatibility setter. Failure retains the last complete mode and records the normal
    /// renderer resource error; Hosts should use try_set_debug_mode to reject that render turn.
    pub fn set_debug_mode(&mut self, mode: UiDebugMode) {
        if let Err(error) = self.try_set_debug_mode(mode) {
            self.resource_error = Some(error);
        }
    }

    /// The mutable demand boundary prepares only the representation actually requested.
    /// Creation mapping initializes uniforms without queue writes or a tracked submission.
    /// Drawing/encoding stays &self and never creates resources inside an active render pass.
    pub fn try_set_debug_mode(&mut self, mode: UiDebugMode) -> Result<(), ResourceBudgetError> {
        if !self.scope.consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        let needs_wireframe = mode == UiDebugMode::Wireframe
            || (mode == UiDebugMode::Overlay && self.wireframe_supported);
        if needs_wireframe && self.debug_wireframe.is_none() {
            let debug = WireframeResources::new(
                &self.scope,
                self.target_format,
                self.wireframe_supported,
                self.logical_size,
                self.translation,
            )?;
            self.debug_wireframe = Some(debug);
            #[cfg(test)]
            {
                self.debug_creations.0 += 1;
            }
        } else if mode == UiDebugMode::Overlay
            && !self.wireframe_supported
            && self.debug_overlay.is_none()
        {
            let debug = OverlayResources::new(
                &self.scope,
                self.target_format,
                self.logical_size,
                self.translation,
            )?;
            self.debug_overlay = Some(debug);
            #[cfg(test)]
            {
                self.debug_creations.1 += 1;
            }
        }
        self.debug_mode = mode;
        Ok(())
    }

    pub fn debug_mode(&self) -> UiDebugMode {
        self.debug_mode
    }

    fn draw_main<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        self.draw_main_range(pass, 0..self.draw_ranges.len());
    }

    fn draw_main_range<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, range_slice: Range<usize>) {
        if self.num_indices == 0 || range_slice.is_empty() {
            return;
        }
        if let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer) {
            pass.set_pipeline(&self.pipeline_main);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_bind_group(1, &self.glyph_bind_group, &[]);
            pass.set_bind_group(2, &self.image_bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            for (range, image) in self.draw_ranges[range_slice.clone()]
                .iter()
                .zip(&self.draw_images[range_slice])
            {
                let binding = match image {
                    DrawImage::Atlas => &self.image_bind_group,
                    DrawImage::Prepared(image) => &image.bind_group,
                    DrawImage::External(id) => {
                        let Some(binding) = self.resolve_image_bind_group(*id) else {
                            continue;
                        };
                        binding
                    }
                };
                // The ID can be registered/replaced after mesh upload. Representation
                // belongs to the live target, never to stale vertex data or a global flag.
                let encoded = matches!(image, DrawImage::External(id)
                    if self.resolve_image_target(*id).is_some_and(|target|
                        target.encoding() != ExternalImageEncoding::LinearPremultiplied));
                pass.set_pipeline(if encoded {
                    &self.pipeline_external_srgb
                } else {
                    &self.pipeline_main
                });
                pass.set_bind_group(2, binding, &[]);
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }
    }

    fn draw_retained_composite<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        let mut ui_buffers_bound = false;
        for &step in self.retained_layer.steps() {
            match step {
                RetainedCompositeStep::BlitSegment {
                    segment_index,
                    opaque_replace,
                } => {
                    let Some(segment) = self.retained_layer.segment_target(segment_index) else {
                        continue;
                    };
                    pass.set_pipeline(if opaque_replace {
                        self.retained_layer.pipeline_replace()
                    } else {
                        self.retained_layer.pipeline_premultiplied()
                    });
                    pass.set_bind_group(0, &segment.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                    ui_buffers_bound = false;
                }
                RetainedCompositeStep::LiveExternalDraw { draw_index } => {
                    let Some(range) = self.draw_ranges.get(draw_index) else {
                        continue;
                    };
                    let Some(DrawImage::External(id)) = self.draw_images.get(draw_index) else {
                        continue;
                    };
                    let Some(binding) = self.resolve_image_bind_group(*id) else {
                        continue;
                    };
                    let (Some(vertex), Some(index)) = (&self.vertex_buffer, &self.index_buffer)
                    else {
                        continue;
                    };
                    let encoded = self.resolve_image_target(*id).is_some_and(|target| {
                        target.encoding() != ExternalImageEncoding::LinearPremultiplied
                    });
                    pass.set_pipeline(if encoded {
                        &self.pipeline_external_srgb
                    } else {
                        &self.pipeline_main
                    });
                    if !ui_buffers_bound {
                        pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                        pass.set_bind_group(1, &self.glyph_bind_group, &[]);
                        pass.set_vertex_buffer(0, vertex.slice(..));
                        pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
                        ui_buffers_bound = true;
                    }
                    pass.set_bind_group(2, binding, &[]);
                    pass.draw_indexed(range.clone(), 0, 0..1);
                }
            }
        }
    }

    fn draw_wireframe<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.primitive_ranges.is_empty() {
            return;
        }
        if let (Some(vertex), Some(index), Some(debug)) = (
            &self.vertex_buffer,
            &self.index_buffer,
            &self.debug_wireframe,
        ) {
            pass.set_pipeline(&debug.pipeline);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            let mut current_kind: Option<UiPrimitiveKind> = None;
            for range in &self.primitive_ranges {
                if current_kind != Some(range.kind) {
                    match range.kind {
                        UiPrimitiveKind::Fill => {
                            pass.set_bind_group(0, &debug.fill_bind_group, &[]);
                        }
                        UiPrimitiveKind::Stroke => {
                            pass.set_bind_group(0, &debug.stroke_bind_group, &[]);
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
        if let (Some(vertex), Some(index), Some(debug)) =
            (&self.vertex_buffer, &self.index_buffer, &self.debug_overlay)
        {
            pass.set_pipeline(&debug.pipeline);
            pass.set_bind_group(0, &debug.bind_group, &[]);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
            pass.draw_indexed(0..self.num_indices, 0, 0..1);
        }
    }
}

pub(crate) struct CompiledUiMesh {
    pub(crate) vertices: Vec<GpuVertex>,
    pub(crate) indices: Vec<u32>,
    primitive_ranges: Vec<UiPrimitiveRange>,
    paint_range_count: usize,
}

/// Converts EUI's retained geometry/glyph storage into one painter-ordered GPU stream.
///
/// Geometry and glyphs share the same pipeline and bind groups. Their CPU storage is
/// separate only for retained text/export APIs, so alternating paint ranges must not
/// become alternating GPU draw calls. Reordering indices preserves alpha composition
/// while allowing the normal render path to submit one batch.
pub(crate) fn compile_ui_mesh(mesh: &UiMesh) -> CompiledUiMesh {
    let mut vertices = Vec::with_capacity(mesh.vertices.len() + mesh.glyphs.len() * 4);
    vertices.extend(mesh.vertices.iter().copied().map(GpuVertex::from_geometry));

    let geometry_index_count = mesh.indices.len() as u32;
    for glyph in &mesh.glyphs {
        let min = glyph.min;
        let max = glyph.max;
        let color = glyph.color;
        let clip_min = glyph.clip_min;
        let clip_max = glyph.clip_max;
        vertices.extend_from_slice(&[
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
        ]);
    }

    if mesh.draw_ranges().is_empty() {
        let mut indices = mesh.indices.clone();
        append_glyph_indices(
            &mut indices,
            mesh.vertices.len() as u32,
            0,
            mesh.glyphs.len() as u32,
        );
        let primitive_ranges = if mesh.primitive_ranges().is_empty() && !indices.is_empty() {
            vec![UiPrimitiveRange {
                kind: UiPrimitiveKind::Fill,
                index_start: 0,
                index_count: indices.len() as u32,
            }]
        } else {
            let mut ranges = mesh.primitive_ranges().to_vec();
            let glyph_count = mesh.glyphs.len() as u32 * 6;
            if glyph_count > 0 {
                ranges.push(UiPrimitiveRange {
                    kind: UiPrimitiveKind::Fill,
                    index_start: geometry_index_count,
                    index_count: glyph_count,
                });
            }
            ranges
        };
        return CompiledUiMesh {
            vertices,
            indices,
            primitive_ranges,
            paint_range_count: usize::from(!mesh.is_empty()),
        };
    }

    let mut indices = Vec::with_capacity(mesh.indices.len() + mesh.glyphs.len() * 6);
    let mut primitive_ranges = Vec::with_capacity(mesh.primitive_ranges().len());
    let mut primitive_cursor = 0;

    for draw in mesh.draw_ranges() {
        let output_start = indices.len() as u32;
        match draw.kind {
            UiDrawKind::Geometry => {
                let source_start = draw.start;
                let source_end = source_start.saturating_add(draw.count);
                indices
                    .extend_from_slice(&mesh.indices[source_start as usize..source_end as usize]);

                while primitive_cursor < mesh.primitive_ranges().len()
                    && mesh.primitive_ranges()[primitive_cursor].index_start
                        + mesh.primitive_ranges()[primitive_cursor].index_count
                        <= source_start
                {
                    primitive_cursor += 1;
                }
                let mut cursor = primitive_cursor;
                while cursor < mesh.primitive_ranges().len() {
                    let source = mesh.primitive_ranges()[cursor];
                    let overlap_start = source.index_start.max(source_start);
                    let overlap_end = (source.index_start + source.index_count).min(source_end);
                    if overlap_start >= source_end {
                        break;
                    }
                    if overlap_end > overlap_start {
                        primitive_ranges.push(UiPrimitiveRange {
                            kind: source.kind,
                            index_start: output_start + overlap_start - source_start,
                            index_count: overlap_end - overlap_start,
                        });
                    }
                    cursor += 1;
                }
                primitive_cursor = cursor;
            }
            UiDrawKind::Glyph => {
                let source_count = draw.count * 6;
                append_glyph_indices(
                    &mut indices,
                    mesh.vertices.len() as u32,
                    draw.start,
                    draw.count,
                );
                primitive_ranges.push(UiPrimitiveRange {
                    kind: UiPrimitiveKind::Fill,
                    index_start: output_start,
                    index_count: source_count,
                });
            }
        }
    }

    CompiledUiMesh {
        vertices,
        indices,
        primitive_ranges,
        paint_range_count: mesh.draw_ranges().len(),
    }
}

fn append_glyph_indices(
    indices: &mut Vec<u32>,
    geometry_vertex_count: u32,
    glyph_start: u32,
    glyph_count: u32,
) {
    for glyph in glyph_start..glyph_start + glyph_count {
        let base = geometry_vertex_count + glyph * 4;
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

struct UiRenderPlanStats<'a> {
    mode: UiDebugMode,
    wireframe_supported: bool,
    includes_grid: bool,
    buffers_ready: bool,
    vertices: u32,
    indices: u32,
    primitive_ranges: &'a [UiPrimitiveRange],
    draw_range_count: usize,
    normal_indices: u64,
    paint_range_count: usize,
    mesh_upload_bytes: u64,
    atlas_upload_bytes: u64,
}

fn ui_render_stats(plan: UiRenderPlanStats<'_>) -> UiRenderStats {
    let mut draw_calls = u64::from(plan.includes_grid);
    let mut submitted_indices = 0_u64;
    if plan.buffers_ready && plan.indices > 0 {
        match plan.mode {
            UiDebugMode::Normal => {
                draw_calls += plan.draw_range_count as u64;
                submitted_indices += plan.normal_indices;
            }
            UiDebugMode::Wireframe => {
                draw_calls += plan.primitive_ranges.len() as u64;
                submitted_indices += plan
                    .primitive_ranges
                    .iter()
                    .map(|range| u64::from(range.index_count))
                    .sum::<u64>();
            }
            UiDebugMode::Overlay => {
                draw_calls += plan.draw_range_count as u64;
                submitted_indices += plan.normal_indices;
                if plan.wireframe_supported {
                    draw_calls += plan.primitive_ranges.len() as u64;
                    submitted_indices += plan
                        .primitive_ranges
                        .iter()
                        .map(|range| u64::from(range.index_count))
                        .sum::<u64>();
                } else {
                    draw_calls += 1;
                    submitted_indices += u64::from(plan.indices);
                }
            }
        }
    }

    UiRenderStats {
        vector: Default::default(),
        draw_calls,
        paint_ranges: plan.paint_range_count as u64,
        batches: if plan.buffers_ready && plan.indices > 0 {
            plan.draw_range_count as u64
        } else {
            0
        },
        vertices: u64::from(plan.vertices),
        indices: u64::from(plan.indices),
        primitive_ranges: plan.primitive_ranges.len() as u64,
        submitted_triangles: submitted_indices / 3 + u64::from(plan.includes_grid),
        mesh_upload_bytes: plan.mesh_upload_bytes,
        atlas_upload_bytes: plan.atlas_upload_bytes,
    }
}

fn write_buffer_delta<T: Pod + PartialEq + Copy>(
    ctx: &RenderContext,
    buffer: &mut Option<Buffer>,
    capacity: &mut u64,
    previous: &mut Vec<T>,
    label: &'static str,
    values: &[T],
    usage: wgpu::BufferUsages,
) -> u64 {
    if values.is_empty() {
        previous.clear();
        return 0;
    }
    let required = std::mem::size_of_val(values) as u64;
    let reallocated = buffer.is_none() || required > *capacity;
    if reallocated {
        *capacity = buffer_capacity(required);
        *buffer = Some(ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: *capacity,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }

    let (start, end) = if reallocated {
        (0, values.len())
    } else {
        let prefix = values
            .iter()
            .zip(previous.iter())
            .take_while(|(new, old)| new == old)
            .count();
        if prefix == values.len() && values.len() == previous.len() {
            return 0;
        }
        let end = if values.len() == previous.len() {
            let suffix = values[prefix..]
                .iter()
                .rev()
                .zip(previous[prefix..].iter().rev())
                .take_while(|(new, old)| new == old)
                .count();
            values.len() - suffix
        } else {
            values.len()
        };
        (prefix, end)
    };

    let element_size = std::mem::size_of::<T>();
    if start == end {
        previous.clear();
        previous.extend_from_slice(values);
        return 0;
    }
    let changed = bytemuck::cast_slice(&values[start..end]);
    ctx.queue().write_buffer(
        buffer.as_ref().expect("buffer was allocated"),
        (start * element_size) as u64,
        changed,
    );
    previous.clear();
    previous.extend_from_slice(values);
    changed.len() as u64
}

fn atlas_region_bytes(
    data: &[u8],
    atlas_width: u32,
    bytes_per_pixel: u32,
    region: TextureDirtyRegion,
) -> (&[u8], u32) {
    let bytes_per_row = atlas_width.max(1) * bytes_per_pixel;
    if region.width == 0 || region.height == 0 {
        return (&[], bytes_per_row);
    }
    let start = ((region.y * atlas_width + region.x) * bytes_per_pixel) as usize;
    let len = ((region.height - 1) * bytes_per_row + region.width * bytes_per_pixel) as usize;
    (&data[start..start + len], bytes_per_row)
}

fn buffer_capacity(required: u64) -> u64 {
    required.max(256).next_power_of_two()
}

#[cfg(test)]
mod tests {
    use super::{
        GpuVertex, ScreenUniform, UiDebugMode, UiPrimitiveKind, UiPrimitiveRange,
        UiRenderPlanStats, buffer_capacity, compile_ui_mesh, surface_encoded_clear_color,
        ui_render_stats,
    };
    use cell_graphics::{GlyphQuad, UiMeshBuilder, Vertex};
    use math::{Color32, Rect, Vec2, linear_f32_from_gamma_u8};
    use wgpu::Color;

    #[test]
    fn authored_srgb_vertex_colors_are_linearized_once_for_the_gpu() {
        let vertex = GpuVertex::from_geometry(Vertex::new(
            Vec2::ZERO,
            Color32::from_rgba_unmultiplied(128, 64, 32, 128),
        ));

        assert_eq!(vertex.color[0], linear_f32_from_gamma_u8(128));
        assert_eq!(vertex.color[1], linear_f32_from_gamma_u8(64));
        assert_eq!(vertex.color[2], linear_f32_from_gamma_u8(32));
        assert_eq!(vertex.color[3], 128.0 / 255.0);
    }

    #[test]
    fn cached_srgb_channels_match_original_conversion_bits_for_every_byte() {
        let mut mesh = cell_graphics::UiMesh::default();
        let mut expected = Vec::new();
        for red in 0u8..=255 {
            // Every byte appears in each RGB channel and alpha. Differing
            // permutations also detect accidental channel swaps or premultiplication.
            let green = red.wrapping_add(83);
            let blue = red.wrapping_mul(73);
            let alpha = red.wrapping_add(127);
            let color = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
            expected.push(
                [
                    linear_f32_from_gamma_u8(red),
                    linear_f32_from_gamma_u8(green),
                    linear_f32_from_gamma_u8(blue),
                    f32::from(alpha) / 255.,
                ]
                .map(f32::to_bits),
            );
            mesh.vertices
                .push(Vertex::new(Vec2::new(f32::from(red), 0.), color));
            mesh.glyphs.push(GlyphQuad {
                min: Vec2::ZERO,
                max: Vec2::splat(4.),
                uv_min: Vec2::ZERO,
                uv_max: Vec2::splat(1.),
                color,
                clip_min: Vec2::ZERO,
                clip_max: Vec2::splat(100.),
            });
        }
        let compiled = compile_ui_mesh(&mesh);
        assert_eq!(compiled.vertices.len(), 256 * 5);
        for (index, expected) in expected.into_iter().enumerate() {
            assert_eq!(compiled.vertices[index].color.map(f32::to_bits), expected);
            for corner in 0..4 {
                assert_eq!(
                    compiled.vertices[256 + index * 4 + corner]
                        .color
                        .map(f32::to_bits),
                    expected
                );
            }
        }
    }

    #[test]
    fn dynamic_buffer_capacity_grows_geometrically() {
        assert_eq!(buffer_capacity(1), 256);
        assert_eq!(buffer_capacity(256), 256);
        assert_eq!(buffer_capacity(257), 512);
    }

    #[test]
    fn screen_uniform_and_non_srgb_clear_color_match_web_surface_contract() {
        assert_eq!(std::mem::size_of::<ScreenUniform>(), 32);
        assert_eq!(std::mem::offset_of!(ScreenUniform, translation), 16);
        assert_eq!(std::mem::size_of::<super::WireframeUniform>(), 32);
        assert_eq!(std::mem::size_of::<super::WireframeOverlayUniform>(), 64);
        let linear = Color {
            r: 0.035,
            g: 0.05,
            b: 0.075,
            a: 1.0,
        };
        assert_eq!(surface_encoded_clear_color(linear, false), linear);
        let encoded = surface_encoded_clear_color(linear, true);
        assert!(encoded.r > linear.r);
        assert!(encoded.g > linear.g);
        assert!(encoded.b > linear.b);
        assert_eq!(encoded.a, linear.a);
    }

    #[test]
    fn ui_stats_follow_the_actual_debug_draw_plan() {
        let ranges = [
            UiPrimitiveRange {
                kind: UiPrimitiveKind::Fill,
                index_start: 0,
                index_count: 6,
            },
            UiPrimitiveRange {
                kind: UiPrimitiveKind::Stroke,
                index_start: 6,
                index_count: 12,
            },
        ];

        let stats = |mode, includes_grid| {
            ui_render_stats(UiRenderPlanStats {
                mode,
                wireframe_supported: true,
                includes_grid,
                buffers_ready: true,
                vertices: 12,
                indices: 18,
                primitive_ranges: &ranges,
                draw_range_count: 1,
                normal_indices: 18,
                paint_range_count: 9,
                mesh_upload_bytes: 128,
                atlas_upload_bytes: 64,
            })
        };
        let normal = stats(UiDebugMode::Normal, false);
        assert_eq!(normal.draw_calls, 1);
        assert_eq!(normal.batches, 1);
        assert_eq!(normal.paint_ranges, 9);
        assert_eq!(normal.mesh_upload_bytes, 128);
        assert_eq!(normal.atlas_upload_bytes, 64);
        assert_eq!(normal.submitted_triangles, 6);

        let wireframe = stats(UiDebugMode::Wireframe, false);
        assert_eq!(wireframe.draw_calls, 2);
        assert_eq!(wireframe.submitted_triangles, 6);

        let overlay = stats(UiDebugMode::Overlay, true);
        assert_eq!(overlay.draw_calls, 4);
        assert_eq!(overlay.submitted_triangles, 13);
    }

    #[test]
    fn interleaved_geometry_and_text_compile_to_one_ordered_index_stream() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
            Some(Color32::from_rgb(255, 255, 255)),
            None,
        );
        builder.add_glyph(GlyphQuad {
            min: Vec2::new(1.0, 1.0),
            max: Vec2::new(5.0, 8.0),
            uv_min: Vec2::ZERO,
            uv_max: Vec2::new(0.5, 0.5),
            color: Color32::from_rgb(255, 255, 255),
            clip_min: Vec2::ZERO,
            clip_max: Vec2::new(100.0, 100.0),
        });
        builder.add_rect(
            Rect::from_min_max(Vec2::new(2.0, 2.0), Vec2::new(8.0, 8.0)),
            Some(Color32::from_rgb(0, 0, 0)),
            None,
        );
        let mesh = builder.finish();

        let compiled = compile_ui_mesh(&mesh);
        assert_eq!(compiled.paint_range_count, 3);
        assert_eq!(compiled.indices.len(), mesh.indices.len() + 6);
        let glyph_vertex_start = mesh.vertices.len() as u32;
        assert!(
            compiled.indices[6..12]
                .iter()
                .all(|index| *index >= glyph_vertex_start)
        );
        assert!(
            compiled.indices[12..]
                .iter()
                .all(|index| *index < glyph_vertex_start)
        );
    }
}
