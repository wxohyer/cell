//! UI 网格渲染器门面：定义 GPU 顶点/统一缓冲结构、管线创建与渲染器状态，并聚合初始化上传、图像表面与帧通道子模块。

use super::backdrop::{BackdropRenderer, BackdropUniform};
use super::blur::{
    AdaptiveQualityGovernor, DualKawaseBlur, EffectQuality, EffectTexture, EffectiveQualityTier,
};
use super::external_image::{ExternalImageEncoding, ExternalImageRegistry, ExternalImageTarget};
use super::post_process::{
    UiPostProcessFrameInfo, UiPostProcessPass, UiPostProcessStack, UiPostProcessStats,
};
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
#[cfg(test)]
use math::Color32;
use math::{Vec2, gamma_from_linear, linear_f32_from_gamma_u8};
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

/// Shared clip-rect entry for UI geometry vertices (`24 bytes`, 4/8B compatible).
///
/// Slot `0` is always [`UiVertexClip::UNCLIPPED`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct UiVertexClip {
    pub(crate) min_pos: [f32; 2],
    pub(crate) max_pos: [f32; 2],
    pub(crate) radius: f32,
    pub(crate) _pad: u32,
}

const _: () = assert!(std::mem::size_of::<UiVertexClip>() == 24);
const _: () = assert!(std::mem::align_of::<UiVertexClip>() == 4);

impl UiVertexClip {
    pub(crate) const UNCLIPPED: Self = Self {
        min_pos: [-1.0e30, -1.0e30],
        max_pos: [1.0e30, 1.0e30],
        radius: 0.0,
        _pad: 0,
    };

    #[inline]
    pub(crate) fn from_parts(min_pos: [f32; 2], max_pos: [f32; 2], radius: f32) -> Self {
        Self {
            min_pos,
            max_pos,
            radius,
            _pad: 0,
        }
    }

    #[inline]
    pub(crate) fn key(self) -> [u32; 5] {
        [
            self.min_pos[0].to_bits(),
            self.min_pos[1].to_bits(),
            self.max_pos[0].to_bits(),
            self.max_pos[1].to_bits(),
            self.radius.to_bits(),
        ]
    }
}

/// Compact 40-byte GPU vertex representation for UI rendering (halved from 80 bytes).
///
/// Clip rectangles/radii live in the shared `UiVertexClip` storage buffer (`clip_idx`),
/// per-vertex auxiliary `vec4<f32>` payloads live in the shared `vertex_data` storage
/// buffer (`data_idx`, slot 0 = zero), and authored sRGB bytes are packed losslessly in
/// `color_rgba8` and linearized once per vertex in `ui.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct GpuVertex {
    position: [f32; 2],
    uv: [f32; 2],
    color_rgba8: u32,
    pub(super) mode: f32,
    pub(super) depth: f32,
    data_idx: u32,
    clip_idx: u32,
    pub(super) transform_id: u32,
}

const _: () = assert!(std::mem::size_of::<GpuVertex>() == 40);
const _: () = assert!(std::mem::size_of::<GpuVertex>() <= 40);
const _: () = assert!(std::mem::align_of::<GpuVertex>() == 4);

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
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Uint32,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 28,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Uint32,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Uint32,
                },
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Uint32,
                },
            ],
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn from_geometry(vertex: Vertex) -> Self {
        Self::from_geometry_indexed(vertex, 0, 0, 0)
    }

    pub(super) fn from_geometry_indexed(
        vertex: Vertex,
        data_idx: u32,
        clip_idx: u32,
        transform_id: u32,
    ) -> Self {
        Self {
            position: [vertex.pos.x, vertex.pos.y],
            uv: [vertex.uv.x, vertex.uv.y],
            color_rgba8: u32::from_le_bytes(vertex.color.to_rgba()),
            mode: vertex.mode,
            depth: 0.5,
            data_idx,
            clip_idx,
            transform_id,
        }
    }

    #[inline]
    pub(super) fn color_alpha(self) -> f32 {
        f32::from(((self.color_rgba8 >> 24) & 0xFF) as u8) / 255.0
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn linear_color(self) -> [f32; 4] {
        linear_gpu_color_rgba8(self.color_rgba8)
    }
}

/// `Color32` is the authored/UI semantic representation and stores sRGB bytes.
/// The swapchain is sRGB, so shaders must receive linear RGB while alpha stays
/// linear. Keeping this conversion here also makes CSS, themes, and pickers use
/// one consistent color convention.
#[cfg_attr(not(test), allow(dead_code))]
fn linear_gpu_color_rgba8(rgba8: u32) -> [f32; 4] {
    // Byte channels have only 256 possible values. Evaluate the established
    // conversion once per process instead of repeating powf for every vertex.
    // Building the table with that function preserves its platform-specific
    // floating-point results, including the low-channel linear segment.
    static LINEAR_CHANNELS: LazyLock<[f32; 256]> =
        LazyLock::new(|| std::array::from_fn(|value| linear_f32_from_gamma_u8(value as u8)));
    let channels = &*LINEAR_CHANNELS;
    let [red, green, blue, alpha] = rgba8.to_le_bytes();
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
    /// Early-Z two-pass bucketing & sparse overlay telemetry for the latest frame.
    pub early_z: EarlyZStats,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiDebugMode {
    Normal,
    Wireframe,
    Overlay,
}

#[derive(Clone)]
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
        uniform_layout: &BindGroupLayout,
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
                bind_group_layouts: &[Some(&wireframe_uniform_layout), Some(uniform_layout)],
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
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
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
        uniform_layout: &BindGroupLayout,
        vertex_tables_layout: &BindGroupLayout,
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
                bind_group_layouts: &[
                    Some(&overlay_uniform_layout),
                    Some(uniform_layout),
                    Some(vertex_tables_layout),
                ],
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
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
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
    cache: Option<&wgpu::PipelineCache>,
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
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache,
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
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache,
    });

    (pipeline_main, pipeline_external_srgb)
}

/// TBDR-friendly transient `Depth24Plus` attachment (`LoadOp::Clear(1.0)` + `StoreOp::Discard`).
pub(super) struct EarlyZDepthTarget {
    pub(super) _texture: Texture,
    pub(super) view: TextureView,
    pub(super) size: (u32, u32),
    pub(super) _allocation: ResourceLease,
}

fn create_ui_depth_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    pipeline_layout: &wgpu::PipelineLayout,
    format: TextureFormat,
    cache: Option<&wgpu::PipelineCache>,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let depth_format = crate::ui::surface::EARLY_Z_DEPTH_FORMAT;

    // Pass 1: Opaque solid front-to-back (blend = None, CompareFunction::Less, depth_write = true).
    let pipeline_opaque_depth = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.ui.pipeline.opaque-depth"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(GpuVertex::desc())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_opaque_solid"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache,
    });

    // Pass 2: Transparent / edges / glyphs back-to-front (PREMULTIPLIED_ALPHA_BLENDING, LessEqual, depth_write = false).
    let pipeline_main_depth = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.ui.pipeline.main-depth"),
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
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache,
    });

    let pipeline_external_srgb_depth =
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.pipeline.external-srgb-depth"),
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
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache,
        });

    (
        pipeline_opaque_depth,
        pipeline_main_depth,
        pipeline_external_srgb_depth,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UiRenderBundleKey {
    pub(super) state_version: u64,
    pub(super) external_revision: u64,
    pub(super) surface_revision: u64,
    pub(super) target_format: TextureFormat,
    pub(super) early_z: bool,
}

struct CachedUiRenderBundle {
    key: UiRenderBundleKey,
    bundle: Arc<wgpu::RenderBundle>,
    work: crate::ui::retained_layer::UiWindowWork,
}

#[derive(Default)]
struct UiRenderBundleCache {
    entry: Option<CachedUiRenderBundle>,
    hits: u64,
    misses: u64,
}

pub struct UiMeshRenderer {
    vectors: Option<VectorRenderer>,
    draw_images: Vec<DrawImage>,
    external_images: ExternalImageRegistry,
    surface_targets: UiTargetPool,
    retained_layer: RetainedUiLayer,
    retained_prepare_scratch: RetainedPrepareScratch,
    compile_scratch: CompiledUiMesh,
    post_process: UiPostProcessStack,
    mesh_content_revision: u64,
    bundle_state_version: u64,
    render_bundle_cache: std::sync::Mutex<UiRenderBundleCache>,
    vector_errors: Vec<String>,
    ui_shader: wgpu::ShaderModule,
    ui_pipeline_layout: wgpu::PipelineLayout,
    pipeline_main: wgpu::RenderPipeline,
    pipeline_external_srgb: wgpu::RenderPipeline,
    pipeline_opaque_depth: wgpu::RenderPipeline,
    pipeline_main_depth: wgpu::RenderPipeline,
    #[allow(dead_code)]
    pipeline_external_srgb_depth: wgpu::RenderPipeline,
    early_z_depth: Option<EarlyZDepthTarget>,
    extra_surface_pipelines: HashMap<TextureFormat, (wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    offscreen_surface_pipelines: HashMap<TextureFormat, crate::ui::surface::SurfacePipeline>,
    offscreen_border_beam_pipelines: HashMap<TextureFormat, crate::ui::surface::BorderBeamPipeline>,
    offscreen_glyph_pipelines: HashMap<TextureFormat, crate::ui::glyph_pipeline::GlyphPipeline>,
    mipmap_generator: MipmapGenerator,
    debug_wireframe: Option<WireframeResources>,
    debug_overlay: Option<OverlayResources>,
    target_format: TextureFormat,
    #[cfg(test)]
    debug_creations: (u64, u64),
    uniform_buffer: Buffer,
    transform_buffer: Buffer,
    transform_slot_capacity: usize,
    transform_slots_cpu: Vec<cell_graphics::UiTransformSlot>,
    vertex_clip_buffer: Buffer,
    vertex_clip_capacity: usize,
    uploaded_vertex_clips: Vec<UiVertexClip>,
    vertex_data_buffer: Buffer,
    vertex_data_capacity: usize,
    uploaded_vertex_data: Vec<[f32; 4]>,
    uniform_bind_group: BindGroup,
    uniform_layout: BindGroupLayout,
    vertex_tables_layout: BindGroupLayout,
    vertex_tables_bind_group: BindGroup,
    effect_params_texture: Texture,
    effect_params_view: TextureView,
    effect_params_size: (u32, u32),
    effect_params_allocation: ResourceLease,
    uploaded_effect_params: Vec<[f32; 4]>,
    filter_layers: Vec<cell_graphics::UiFilterLayer>,
    backdrop_requests: Vec<cell_graphics::UiBackdropRequest>,
    effect_steps: Vec<mesh_compile::CompiledEffectStep>,
    effect_segments: Vec<mesh_compile::EffectSegment>,
    blur_pipeline: Option<DualKawaseBlur>,
    backdrop_renderer: Option<BackdropRenderer>,
    quality_governor: AdaptiveQualityGovernor,
    surface_pipeline: crate::ui::surface::SurfacePipeline,
    surface_instances: Vec<cell_graphics::SurfaceInstance>,
    surface_clips: Vec<Option<[f32; 4]>>,
    surface_depths: Vec<f32>,
    surface_transform_ids: Vec<u32>,
    border_beam_pipeline: crate::ui::surface::BorderBeamPipeline,
    border_beam_instances: Vec<cell_graphics::BorderBeamInstance>,
    border_beam_depths: Vec<f32>,
    glyph_pipeline: crate::ui::glyph_pipeline::GlyphPipeline,
    glyph_instances: Vec<cell_graphics::GlyphInstanceCompact>,
    glyph_clips: Vec<cell_graphics::GlyphClipRect>,
    glyph_depths: Vec<f32>,
    painter_steps: Vec<mesh_compile::CompiledPainterStep>,
    transparent_painter_steps: Vec<mesh_compile::CompiledPainterStep>,
    opaque_vertex_buffer: Option<Buffer>,
    opaque_index_buffer: Option<Buffer>,
    transparent_index_buffer: Option<Buffer>,
    opaque_vertex_capacity: u64,
    opaque_index_capacity: u64,
    transparent_index_capacity: u64,
    num_opaque_indices: u32,
    num_transparent_indices: u32,
    early_z_stats: mesh_compile::EarlyZStats,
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
    staging_belt: wgpu::util::StagingBelt,
    vertex_buffer: Option<Buffer>,
    index_buffer: Option<Buffer>,
    vertex_buffer_capacity: u64,
    index_buffer_capacity: u64,
    uploaded_vertices: Vec<GpuVertex>,
    uploaded_indices: Vec<u32>,
    primitive_ranges: Vec<UiPrimitiveRange>,
    draw_ranges: Vec<Range<u32>>,
    transparent_draw_ranges: Vec<Range<u32>>,
    transparent_draw_images: Vec<DrawImage>,
    live_draw_mask: Vec<bool>,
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

mod frame_and_passes;
mod images_and_surfaces;
mod mesh_compile;
pub use mesh_compile::EarlyZStats;
mod setup_and_uploads;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct RetainedPrepareScratch {
    pub(super) segment_plans: Vec<RetainedSegmentPlan>,
    pub(super) steps: Vec<RetainedCompositeStep>,
    pub(super) surface_bindings: Vec<crate::ui::retained_layer::SurfaceBinding>,
}

impl RetainedPrepareScratch {
    pub(super) fn clear(&mut self) {
        self.segment_plans.clear();
        self.steps.clear();
        self.surface_bindings.clear();
    }

    pub(super) fn shrink_if_oversized(&mut self) {
        if self.segment_plans.capacity() > 256 {
            self.segment_plans.shrink_to(256);
        }
        if self.steps.capacity() > 512 {
            self.steps.shrink_to(512);
        }
        if self.surface_bindings.capacity() > 256 {
            self.surface_bindings.shrink_to(256);
        }
    }
}

pub(crate) use mesh_compile::{
    CompiledUiMesh, compile_ui_mesh, compile_ui_mesh_into,
};
#[cfg(test)]
use mesh_compile::compile_ui_mesh_pair;
#[allow(unused_imports)]
use mesh_compile::{
    compile_ui_mesh_pair_into,
};
use mesh_compile::{
    UiRenderPlanStats, atlas_region_bytes, buffer_capacity, ui_render_stats, write_buffer_delta,
    write_buffer_staged,
};

#[cfg(test)]
mod pma_shader_validation_tests {
    use super::GpuVertex;

    fn vertex_format_matches_naga_type(
        format: wgpu::VertexFormat,
        ty: &wgpu::naga::TypeInner,
    ) -> bool {
        use wgpu::VertexFormat;
        use wgpu::naga::{ScalarKind, TypeInner, VectorSize};
        match (format, ty) {
            (VertexFormat::Float32, TypeInner::Scalar(s)) => s.kind == ScalarKind::Float,
            (VertexFormat::Uint32, TypeInner::Scalar(s)) => s.kind == ScalarKind::Uint,
            (VertexFormat::Sint32, TypeInner::Scalar(s)) => s.kind == ScalarKind::Sint,
            (VertexFormat::Float32x2, TypeInner::Vector { size: VectorSize::Bi, scalar }) => {
                scalar.kind == ScalarKind::Float
            }
            (VertexFormat::Float32x3, TypeInner::Vector { size: VectorSize::Tri, scalar }) => {
                scalar.kind == ScalarKind::Float
            }
            (VertexFormat::Float32x4, TypeInner::Vector { size: VectorSize::Quad, scalar }) => {
                scalar.kind == ScalarKind::Float
            }
            (VertexFormat::Uint32x2, TypeInner::Vector { size: VectorSize::Bi, scalar }) => {
                scalar.kind == ScalarKind::Uint
            }
            (VertexFormat::Uint32x4, TypeInner::Vector { size: VectorSize::Quad, scalar }) => {
                scalar.kind == ScalarKind::Uint
            }
            _ => false,
        }
    }

    #[test]
    fn all_pma_migrated_ui_shaders_validate_with_naga_baseline() {
        let shaders: &[(&str, &str)] = &[
            ("ui.wgsl", include_str!("../shaders/ui.wgsl")),
            ("ui_wireframe.wgsl", include_str!("../shaders/ui_wireframe.wgsl")),
            (
                "ui_wireframe_overlay.wgsl",
                include_str!("../shaders/ui_wireframe_overlay.wgsl"),
            ),
            ("vector.wgsl", include_str!("../shaders/vector.wgsl")),
            ("ui_grid.wgsl", include_str!("../shaders/ui_grid.wgsl")),
            ("ui_backdrop.wgsl", include_str!("../shaders/ui_backdrop.wgsl")),
        ];
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        for (name, src) in shaders {
            let module = wgpu::naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|err| panic!("{name} WGSL parse error: {err}"));
            validator
                .validate(&module)
                .unwrap_or_else(|err| panic!("{name} WGSL validation error: {err}"));
        }
    }

    #[test]
    fn ui_vertex_shaders_match_gpu_vertex_layout() {
        let layout = GpuVertex::desc();
        let shaders: &[(&str, &str)] = &[
            ("ui.wgsl", include_str!("../shaders/ui.wgsl")),
            ("ui_wireframe.wgsl", include_str!("../shaders/ui_wireframe.wgsl")),
            (
                "ui_wireframe_overlay.wgsl",
                include_str!("../shaders/ui_wireframe_overlay.wgsl"),
            ),
        ];
        for (name, src) in shaders {
            let module = wgpu::naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|err| panic!("{name} WGSL parse error: {err}"));
            let vs = module
                .entry_points
                .iter()
                .find(|ep| ep.stage == wgpu::naga::ShaderStage::Vertex)
                .unwrap_or_else(|| panic!("{name} missing vertex entry point"));
            let mut checked = 0usize;
            for arg in &vs.function.arguments {
                if let Some(wgpu::naga::Binding::Location { location, .. }) = arg.binding {
                    let attr = layout
                        .attributes
                        .iter()
                        .find(|a| a.shader_location == location)
                        .unwrap_or_else(|| {
                            panic!("{name}: vertex arg @location({location}) not in GpuVertex::desc()")
                        });
                    let ty = &module.types[arg.ty].inner;
                    assert!(
                        vertex_format_matches_naga_type(attr.format, ty),
                        "{name}: @location({location}) expects {ty:?}, but GpuVertex::desc() provides {:?}",
                        attr.format
                    );
                    checked += 1;
                } else if let wgpu::naga::TypeInner::Struct { members, .. } = &module.types[arg.ty].inner {
                    for member in members {
                        if let Some(wgpu::naga::Binding::Location { location, .. }) = member.binding {
                            let attr = layout
                                .attributes
                                .iter()
                                .find(|a| a.shader_location == location)
                                .unwrap_or_else(|| {
                                    panic!("{name}: vertex member @location({location}) not in GpuVertex::desc()")
                                });
                            let ty = &module.types[member.ty].inner;
                            assert!(
                                vertex_format_matches_naga_type(attr.format, ty),
                                "{name}: @location({location}) expects {ty:?}, but GpuVertex::desc() provides {:?}",
                                attr.format
                            );
                            checked += 1;
                        }
                    }
                }
            }
            assert!(checked > 0, "{name}: expected at least one vertex location input");
        }
    }
}
