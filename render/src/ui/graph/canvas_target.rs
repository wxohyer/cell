//! Composite offscreen `ExternalImageId` GPU renderer for `graph_canvas`.
//!
//! Combines `GraphGridPipeline`, `GraphWirePipeline`, and existing `SurfacePipeline`
//! inside a single `EARLY_Z_DEPTH_FORMAT` (`Depth24Plus`) render pass, plus an opaque
//! node interior Early-Z depth prepass so hardware Early-Z skips grid/wire shading
//! under opaque node cards without modifying any existing UI pipeline.

use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable, cast_slice};
use cell_graphics::{
    GraphCameraUniform, GraphPinInstance, GridUniform, SurfaceInstance, WireSegInstance,
    WireThemeUniform, paint_image::ExternalImageId,
};
use math::Rect;

use super::grid_pipeline::GraphGridPipeline;
use super::pin_pipeline::GraphPinPipeline;
use super::wire_pipeline::{GraphWirePipeline, WireUploadStats};
use crate::core::context::RenderContext;
use crate::ui::external_image::{ExternalImageEncoding, ExternalImageRegistry};
use crate::ui::surface::{EARLY_Z_DEPTH_FORMAT, SurfacePipeline};

const NODE_DEPTH_PREPASS_WGSL: &str = r#"
struct NodeDepthRect {
    // (center_x, center_y, half_w, half_h) in screen px
    rect: vec4<f32>,
    // (corner_radius_px, depth_z, viewport_w, viewport_h)
    params: vec4<f32>,
};

@group(0) @binding(0)
var<storage, read> rects: array<NodeDepthRect>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_px: vec2<f32>,
    @location(1) @interpolate(flat) half_size_radius: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    let corner = quad[vid];
    let item = rects[iid];
    // Shrink slightly inward by 1.25px so node border AA pixels are never prematurely rejected.
    let inner_half = max(item.rect.zw - vec2<f32>(1.25, 1.25), vec2<f32>(0.0, 0.0));
    let local_px = corner * inner_half;
    let screen_px = item.rect.xy + local_px;
    let dims = max(item.params.zw, vec2<f32>(1.0, 1.0));
    let ndc = vec2<f32>(
        (screen_px.x / dims.x) * 2.0 - 1.0,
        1.0 - (screen_px.y / dims.y) * 2.0,
    );
    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, clamp(item.params.y, 0.001, 0.999), 1.0);
    out.local_px = local_px;
    out.half_size_radius = vec3<f32>(inner_half.x, inner_half.y, max(item.params.x - 1.0, 0.0));
    return out;
}

@fragment
fn fs_main(inp: VsOut) {
    let half_s = inp.half_size_radius.xy;
    let r = min(inp.half_size_radius.z, min(half_s.x, half_s.y));
    let q = abs(inp.local_px) - half_s + vec2<f32>(r, r);
    let dist = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
    if (dist > 0.0) {
        discard;
    }
}
"#;

const WIRE_LAYER_COMPOSITE_WGSL: &str = r#"
@group(0) @binding(0)
var wire_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    // Place at depth 0.49: behind all opaque nodes (0.25..=0.48) so hardware Early-Z still
    // skips compositing under node cards, and strictly in front of all wire layers
    // (error 0.50..0.54, selected 0.55..0.60, normal 0.62..0.78) so Sub-pass A core depth
    // writes never self-cull selected/error wires during compositing.
    return vec4<f32>(pos[vid], 0.49, 1.0);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let coord = vec2<i32>(pos.xy);
    let color = textureLoad(wire_tex, coord, 0);
    if (color.a <= 0.001 && dot(color.rgb, color.rgb) < 1e-6) {
        discard;
    }
    return color;
}
"#;

const ELASTIC_STRETCH_WGSL: &str = r#"
struct ElasticStretchUniform {
    // (pull_x, pull_y, falloff_exp, poisson_ratio)
    pull_and_params: vec4<f32>,
    // (tint_weight, srgb_encoded_output, tint_slope, 0.0)
    tint_params: vec4<f32>,
    // Outer transition color in target color space (linear or sRGB)
    tint_outer_rgb: vec4<f32>,
    // Inner boundary peak color in target color space (linear or sRGB)
    tint_inner_rgb: vec4<f32>,
};

@group(0) @binding(0)
var scene_tex: texture_2d<f32>;
@group(0) @binding(1)
var scene_sampler: sampler;
@group(0) @binding(2)
var<uniform> params: ElasticStretchUniform;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let p = pos[vid];
    var out: VsOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn safe_pow(base: f32, exp: f32) -> f32 {
    if (base <= 1e-6) {
        return 0.0;
    }
    return pow(base, exp);
}

fn elastic_axis_inv(u: f32, pull: f32, p: f32) -> f32 {
    let a = clamp(pull, -0.45, 0.45);
    if (abs(a) <= 1e-6) {
        return u;
    }
    let uc = clamp(u, 0.0, 1.0);
    if (a > 0.0) {
        return uc - (a / p) * (1.0 - safe_pow(1.0 - uc, p));
    } else {
        let s = -a;
        return uc + (s / p) * (1.0 - safe_pow(uc, p));
    }
}

fn elastic_axis_strain(u: f32, pull: f32, p: f32) -> f32 {
    let a = clamp(pull, -0.45, 0.45);
    if (abs(a) <= 1e-6) {
        return 0.0;
    }
    let pm1 = max(p - 1.0, 0.1);
    let uc = clamp(u, 0.0, 1.0);
    if (a > 0.0) {
        return a * safe_pow(1.0 - uc, pm1);
    } else {
        return (-a) * safe_pow(uc, pm1);
    }
}

fn elastic_poisson_offset(t: f32, cross_strain: f32, poisson: f32) -> f32 {
    if (t <= 0.0 || t >= 1.0 || cross_strain <= 1e-6) {
        return 0.0;
    }
    return poisson * cross_strain * (t - 0.5) * 4.0 * t * (1.0 - t);
}

@fragment
fn fs_main(inp: VsOut) -> @location(0) vec4<f32> {
    let pull = params.pull_and_params.xy;
    let p = max(params.pull_and_params.z, 1.1);
    let poisson = params.pull_and_params.w;

    let u_base = elastic_axis_inv(inp.uv.x, pull.x, p);
    let v_base = elastic_axis_inv(inp.uv.y, pull.y, p);
    let eps_x = elastic_axis_strain(inp.uv.x, pull.x, p);
    let eps_y = elastic_axis_strain(inp.uv.y, pull.y, p);

    let src_uv = clamp(
        vec2<f32>(
            u_base + elastic_poisson_offset(u_base, eps_y, poisson),
            v_base + elastic_poisson_offset(v_base, eps_x, poisson),
        ),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let base = textureSampleLevel(scene_tex, scene_sampler, src_uv, 0.0);
    let tint_weight = clamp(params.tint_params.x, 0.0, 1.0);
    if (tint_weight <= 1e-4) {
        return base;
    }
    let strain_norm = clamp(length(vec2<f32>(eps_x, eps_y)) / 0.24, 0.0, 1.0);
    let grad_curve = smoothstep(0.02, 1.0, strain_norm);
    let slope = clamp(params.tint_params.z, 0.5, 6.0);
    let shaped = safe_pow(grad_curve, slope * 0.5);
    let edge_rim = safe_pow(grad_curve, slope);
    let grad_rgb = mix(params.tint_outer_rgb.rgb, params.tint_inner_rgb.rgb, edge_rim);
    let tint_alpha = clamp(tint_weight * (0.52 * shaped + 0.20 * edge_rim), 0.0, 0.80);
    return vec4<f32>(mix(base.rgb, grad_rgb, tint_alpha), base.a);
}
"#;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
struct ElasticStretchUniform {
    pull_and_params: [f32; 4],
    tint_params: [f32; 4],
    tint_outer_rgb: [f32; 4],
    tint_inner_rgb: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<ElasticStretchUniform>() == 64);

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, Pod, Zeroable)]
struct NodeDepthRect {
    rect: [f32; 4],
    params: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<NodeDepthRect>() == 32);

struct NodeDepthPrepass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    buffer: wgpu::Buffer,
    capacity: usize,
    count: u32,
    bind_group: wgpu::BindGroup,
    scratch: Vec<NodeDepthRect>,
}

impl NodeDepthPrepass {
    fn create_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.graph.node_depth_prepass.rects"),
            size: (capacity.max(1) * std::mem::size_of::<NodeDepthRect>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.graph.node_depth_prepass.bind_group"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        })
    }

    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.graph.node_depth_prepass.shader"),
            source: wgpu::ShaderSource::Wgsl(NODE_DEPTH_PREPASS_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.graph.node_depth_prepass.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<NodeDepthRect>() as u64
                    ),
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.graph.node_depth_prepass.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.graph.node_depth_prepass.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let capacity = 64;
        let buffer = Self::create_buffer(device, capacity);
        let bind_group = Self::create_bind_group(device, &layout, &buffer);
        Self {
            pipeline,
            layout,
            buffer,
            capacity,
            count: 0,
            bind_group,
            scratch: Vec::new(),
        }
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        nodes: &[SurfaceInstance],
        node_depths: &[f32],
        viewport_size: [f32; 2],
    ) -> u64 {
        self.scratch.clear();
        for (idx, inst) in nodes.iter().enumerate() {
            // Only write Early-Z depth for opaque node bodies (`alpha >= 0.96`).
            if inst.fill_color[3] < 0.96 || inst.rect[2] <= 2.0 || inst.rect[3] <= 2.0 {
                continue;
            }
            let max_r = inst.corner_radii.iter().copied().fold(0.0_f32, f32::max);
            self.scratch.push(NodeDepthRect {
                rect: inst.rect,
                params: [
                    max_r,
                    node_depths.get(idx).copied().unwrap_or(0.35),
                    viewport_size[0],
                    viewport_size[1],
                ],
            });
        }
        self.count = self.scratch.len() as u32;
        if self.scratch.is_empty() {
            return 0;
        }
        if self.scratch.len() > self.capacity {
            self.capacity = self.scratch.len().next_power_of_two().max(64);
            self.buffer = Self::create_buffer(device, self.capacity);
            self.bind_group = Self::create_bind_group(device, &self.layout, &self.buffer);
        }
        let bytes = cast_slice(&self.scratch);
        queue.write_buffer(&self.buffer, 0, bytes);
        bytes.len() as u64
    }

    fn allocated_buffer_bytes(&self) -> u64 {
        (self.capacity.max(1) * std::mem::size_of::<NodeDepthRect>()) as u64
    }

    fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) -> u32 {
        if self.count == 0 {
            return 0;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..6, 0..self.count);
        1
    }
}

/// Telemetry returned per GPU frame by [`GraphCanvasGpuTarget`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GraphGpuFrameStats {
    pub draw_calls: u32,
    pub wire_upload: WireUploadStats,
    pub surface_upload_bytes: u64,
    /// Total allocated GPU storage buffer capacity across wires, pins, prepass, and surfaces.
    pub allocated_buffer_bytes: u64,
    pub node_depth_prepass_count: u32,
    pub comment_surface_count: u32,
    pub node_surface_count: u32,
    pub pin_count: u32,
}

/// Input frame payload submitted to [`GraphCanvasGpuTarget::encode`].
pub struct GraphCanvasDrawData<'a> {
    pub bounds: Rect,
    pub scale_factor: f32,
    pub time_sec: f32,
    pub camera: GraphCameraUniform,
    pub grid: GridUniform,
    pub wire_theme: WireThemeUniform,
    pub core_wire_segments: &'a [WireSegInstance],
    pub dirty_wire_ranges: Option<&'a [Range<usize>]>,
    pub orb_wire_segments: &'a [WireSegInstance],
    pub comment_surfaces: &'a [SurfaceInstance],
    pub node_surfaces: &'a [SurfaceInstance],
    pub node_depths: &'a [f32],
    pub pins: &'a [GraphPinInstance],
    /// Optional dirty revision for non-wire static batches (`node_depth_prepass`, `surfaces`, `pins`).
    /// When `Some(rev)` matches the previous frame's revision, viewport, and counts, non-wire
    /// `queue.write_buffer` uploads are skipped (e.g. orb-only animation frames).
    pub static_batch_revision: Option<u64>,
    /// Signed nonlinear elastic overscroll pull `[pull_x, pull_y]` in `[-0.45, 0.45]`.
    /// When non-zero, the rendered scene is warped via a fullscreen rubber-membrane pixel-stretch pass.
    pub elastic_pull: [f32; 2],
    /// Optional gradient tint overlay weight (`0.0..=1.0`) on deformed elastic regions (`0.0` = off).
    pub elastic_tint_weight: f32,
    /// Gradient tint slope/falloff exponent (`0.5..=6.0`; lower = wider/softer, higher = steeper near edge).
    pub elastic_tint_slope: f32,
    /// Outer transition gradient color in sRGB `0.0..=1.0`.
    pub elastic_tint_outer_rgb: [f32; 3],
    /// Inner boundary peak gradient color in sRGB `0.0..=1.0`.
    pub elastic_tint_inner_rgb: [f32; 3],
}

struct WireLayerCompositePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl WireLayerCompositePipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.graph.wire_layer_composite.shader"),
            source: wgpu::ShaderSource::Wgsl(WIRE_LAYER_COMPOSITE_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.graph.wire_layer_composite.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.graph.wire_layer_composite.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.graph.wire_layer_composite.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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
                format: EARLY_Z_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout }
    }

    fn create_bind_group(
        &self,
        device: &wgpu::Device,
        wire_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.graph.wire_layer_composite.bind_group"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(wire_view),
            }],
        })
    }
}

struct GraphWireLayerAttachment {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    composite_bind_group: wgpu::BindGroup,
}

impl GraphWireLayerAttachment {
    fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        composite: &WireLayerCompositePipeline,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.ui.graph.wire_layer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let composite_bind_group = composite.create_bind_group(device, &view);
        Self {
            size: (width, height),
            format,
            _texture: texture,
            view,
            composite_bind_group,
        }
    }
}

struct ElasticStretchPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
}

impl ElasticStretchPipeline {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.graph.elastic_stretch.shader"),
            source: wgpu::ShaderSource::Wgsl(ELASTIC_STRETCH_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.graph.elastic_stretch.layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<ElasticStretchUniform>() as u64,
                        ),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.graph.elastic_stretch.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.graph.elastic_stretch.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.graph.elastic_stretch.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.ui.graph.elastic_stretch.uniform"),
            size: std::mem::size_of::<ElasticStretchUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            sampler,
            uniform_buf,
        }
    }

    fn create_bind_group(
        &self,
        device: &wgpu::Device,
        scene_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.graph.elastic_stretch.bind_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.uniform_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn write_uniform(&self, queue: &wgpu::Queue, uniform: &ElasticStretchUniform) {
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(uniform));
    }
}

struct GraphSceneLayerAttachment {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    stretch_bind_group: wgpu::BindGroup,
}

impl GraphSceneLayerAttachment {
    fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        stretch: &ElasticStretchPipeline,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.ui.graph.scene_layer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let stretch_bind_group = stretch.create_bind_group(device, &view);
        Self {
            size: (width, height),
            format,
            _texture: texture,
            view,
            stretch_bind_group,
        }
    }
}

struct GraphCanvasPipelines {
    device: Arc<wgpu::Device>,
    format: wgpu::TextureFormat,
    grid: GraphGridPipeline,
    wires: GraphWirePipeline,
    wire_composite: WireLayerCompositePipeline,
    elastic_stretch: ElasticStretchPipeline,
    pins: GraphPinPipeline,
    surfaces: SurfacePipeline,
    node_depth_prepass: NodeDepthPrepass,
}

impl GraphCanvasPipelines {
    fn new(device: Arc<wgpu::Device>, format: wgpu::TextureFormat) -> Self {
        let grid = GraphGridPipeline::new(&device, format);
        let wires = GraphWirePipeline::new(&device, format);
        let wire_composite = WireLayerCompositePipeline::new(&device, format);
        let elastic_stretch = ElasticStretchPipeline::new(&device, format);
        let pins = GraphPinPipeline::new(&device, format);
        let surfaces = SurfacePipeline::new(&device, format);
        let node_depth_prepass = NodeDepthPrepass::new(&device, format);
        Self {
            device,
            format,
            grid,
            wires,
            wire_composite,
            elastic_stretch,
            pins,
            surfaces,
            node_depth_prepass,
        }
    }

    fn matches(&self, device: &Arc<wgpu::Device>, format: wgpu::TextureFormat) -> bool {
        Arc::ptr_eq(&self.device, device) && self.format == format
    }
}

struct GraphDepthAttachment {
    size: (u32, u32),
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl GraphDepthAttachment {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.ui.graph.depth24plus"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: EARLY_Z_DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            size: (width, height),
            _texture: texture,
            view,
        }
    }
}

/// Self-contained offscreen GPU target for rendering a `graph_canvas` viewport to an [`ExternalImageId`].
pub struct GraphCanvasGpuTarget {
    pipelines: Option<GraphCanvasPipelines>,
    depth: Option<GraphDepthAttachment>,
    wire_layer: Option<GraphWireLayerAttachment>,
    scene_layer: Option<GraphSceneLayerAttachment>,
    surface_scratch: Vec<SurfaceInstance>,
    surface_depths_scratch: Vec<f32>,
    surface_clips_scratch: Vec<Option<[f32; 4]>>,
    early_z_enabled: bool,
    dual_stage_wire_depth: bool,
    last_static_batch_revision: Option<u64>,
    last_static_early_z: bool,
    last_static_viewport: (u32, u32),
    last_comment_count: usize,
    last_node_count: usize,
    last_pin_count: usize,
}

impl Default for GraphCanvasGpuTarget {
    fn default() -> Self {
        Self {
            pipelines: None,
            depth: None,
            wire_layer: None,
            scene_layer: None,
            surface_scratch: Vec::new(),
            surface_depths_scratch: Vec::new(),
            surface_clips_scratch: Vec::new(),
            early_z_enabled: true,
            dual_stage_wire_depth: true,
            last_static_batch_revision: None,
            last_static_early_z: true,
            last_static_viewport: (0, 0),
            last_comment_count: 0,
            last_node_count: 0,
            last_pin_count: 0,
        }
    }
}

impl GraphCanvasGpuTarget {
    /// Toggles the Early-Z opaque node depth prepass (`true` by default) for A/B benchmarking.
    pub fn set_early_z_enabled(&mut self, enabled: bool) {
        self.early_z_enabled = enabled;
    }

    /// Toggles dual-stage wire depth deduplication vs single-pass feather blending (`true` by default).
    pub fn set_dual_stage_wire_depth(&mut self, enabled: bool) {
        self.dual_stage_wire_depth = enabled;
    }
    fn ensure_pipelines(&mut self, device: &Arc<wgpu::Device>, format: wgpu::TextureFormat) {
        let needs_init = self
            .pipelines
            .as_ref()
            .is_none_or(|pipes| !pipes.matches(device, format));
        if !needs_init {
            return;
        }
        self.pipelines = Some(GraphCanvasPipelines::new(device.clone(), format));
        self.depth = None;
        self.wire_layer = None;
        self.scene_layer = None;
        self.last_static_batch_revision = None;
    }

    fn ensure_depth_view(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let needs_resize = self
            .depth
            .as_ref()
            .is_none_or(|att| att.size != (width, height));
        if needs_resize {
            self.depth = Some(GraphDepthAttachment::new(device, width, height));
        }
    }

    fn ensure_wire_layer(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) {
        let needs_resize = self
            .wire_layer
            .as_ref()
            .is_none_or(|att| att.size != (width, height) || att.format != format);
        if needs_resize && let Some(pipes) = self.pipelines.as_ref() {
            self.wire_layer = Some(GraphWireLayerAttachment::new(
                device,
                width,
                height,
                format,
                &pipes.wire_composite,
            ));
        }
    }

    fn ensure_scene_layer(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) {
        let needs_resize = self
            .scene_layer
            .as_ref()
            .is_none_or(|att| att.size != (width, height) || att.format != format);
        if needs_resize && let Some(pipes) = self.pipelines.as_ref() {
            self.scene_layer = Some(GraphSceneLayerAttachment::new(
                device,
                width,
                height,
                format,
                &pipes.elastic_stretch,
            ));
        }
    }

    /// Encodes the full Early-Z graph canvas frame into `image_id`.
    pub fn encode(
        &mut self,
        ctx: &RenderContext<'_>,
        encoder: &mut wgpu::CommandEncoder,
        images: &mut ExternalImageRegistry,
        image_id: ExternalImageId,
        data: &GraphCanvasDrawData<'_>,
    ) -> Result<GraphGpuFrameStats, String> {
        let size = data.bounds.size();
        if size.x <= 0.0 || size.y <= 0.0 {
            return Ok(GraphGpuFrameStats::default());
        }
        let format = ctx
            .surface_config()
            .ok_or("GraphCanvasGpuTarget requires a configured surface")?
            .format;
        let device = ctx.shared_device();
        let queue = ctx.queue();
        self.ensure_pipelines(&device, format);

        let scale = data.scale_factor.max(1.0);
        let width = (size.x * scale).ceil().max(1.0) as u32;
        let height = (size.y * scale).ceil().max(1.0) as u32;
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };
        let srgb_flag = if encoding == ExternalImageEncoding::LinearPremultiplied {
            0.0
        } else {
            1.0
        };

        let target = match images.get(image_id) {
            Some(existing)
                if existing.size() == (width, height)
                    && existing.format() == format
                    && existing.encoding() == encoding =>
            {
                existing.clone()
            }
            _ => images
                .create_target_with_encoding(image_id, width, height, format, encoding)
                .map_err(|e| e.to_string())?,
        };
        let elastic_active =
            data.elastic_pull[0].abs() > 1.0e-5 || data.elastic_pull[1].abs() > 1.0e-5;
        self.ensure_depth_view(&device, width, height);
        if self.dual_stage_wire_depth {
            self.ensure_wire_layer(&device, width, height, format);
        }
        if elastic_active {
            self.ensure_scene_layer(&device, width, height, format);
        }

        let Some(pipes) = self.pipelines.as_mut() else {
            return Err("GraphCanvasGpuTarget pipelines not initialized".into());
        };
        let Some(depth_att) = self.depth.as_ref() else {
            return Err("GraphCanvasGpuTarget depth attachment not initialized".into());
        };
        let wire_layer_att = self.wire_layer.as_ref();
        let scene_layer_att = if elastic_active {
            self.scene_layer.as_ref()
        } else {
            None
        };
        let scene_color_view = scene_layer_att
            .map(|att| &att.view)
            .unwrap_or_else(|| target.view());

        let mut camera = data.camera;
        camera.viewport[0] = size.x;
        camera.viewport[1] = size.y;
        camera.viewport[2] = scale;
        camera.stretch_flags[0] = 1.0;
        camera.stretch_flags[1] = 1.0;
        camera.stretch_flags[2] = srgb_flag;

        let mut grid_uniform = data.grid;
        grid_uniform.viewport_min_size = [0.0, 0.0, width as f32, height as f32];
        grid_uniform.camera[2] = (data.grid.camera[2] * scale).max(1.0e-4);
        grid_uniform.camera[3] = scale;
        grid_uniform.line_params[3] = srgb_flag;

        pipes.grid.write_uniform(queue, &grid_uniform);
        pipes.grid.write_camera(queue, &camera);

        pipes.wires.write_camera(queue, &camera);
        pipes.wires.write_theme(queue, &data.wire_theme);
        // 动态相机与全局着色参数独立于静态批次上传，确保静态批次命中缓存时缩放/平移/时间仍实时更新。
        pipes.pins.write_camera(queue, &camera);
        pipes.surfaces.write_globals(
            queue,
            [size.x, size.y],
            scale,
            data.time_sec,
            [0.0, 0.0],
            false,
        );
        let wire_upload = pipes.wires.upload_segments(
            &device,
            queue,
            data.core_wire_segments,
            data.dirty_wire_ranges,
            data.orb_wire_segments,
        );

        let comment_count = data.comment_surfaces.len();
        let node_count = data.node_surfaces.len();
        let pin_count = data.pins.len();
        let static_dirty = match data.static_batch_revision {
            Some(rev) => {
                self.last_static_batch_revision != Some(rev)
                    || self.last_static_early_z != self.early_z_enabled
                    || self.last_static_viewport != (width, height)
                    || self.last_comment_count != comment_count
                    || self.last_node_count != node_count
                    || self.last_pin_count != pin_count
            }
            None => true,
        };

        let surface_upload_bytes = if static_dirty {
            let prepass_bytes = if self.early_z_enabled {
                pipes.node_depth_prepass.upload(
                    &device,
                    queue,
                    data.node_surfaces,
                    data.node_depths,
                    [size.x, size.y],
                )
            } else {
                pipes.node_depth_prepass.count = 0;
                0
            };

            // Combine comment frames + node shells into a single 96B SurfaceInstanceCompact upload.
            self.surface_scratch.clear();
            self.surface_depths_scratch.clear();
            self.surface_clips_scratch.clear();
            self.surface_scratch
                .extend_from_slice(data.comment_surfaces);
            for i in 0..comment_count {
                let z = (0.88 - i as f32 * 0.0002).clamp(0.80, 0.92);
                self.surface_depths_scratch.push(z);
                self.surface_clips_scratch.push(None);
            }
            self.surface_scratch.extend_from_slice(data.node_surfaces);
            for i in 0..node_count {
                let z = data
                    .node_depths
                    .get(i)
                    .copied()
                    .unwrap_or_else(|| (0.45 - i as f32 * 0.0001).clamp(0.25, 0.48));
                self.surface_depths_scratch.push(z);
                self.surface_clips_scratch.push(None);
            }

            let pin_upload_bytes = pipes.pins.upload_pins(&device, queue, data.pins);

            let inst_bytes = pipes.surfaces.upload_instances(
                &device,
                queue,
                &self.surface_scratch,
                &self.surface_clips_scratch,
                &self.surface_depths_scratch,
            );
            self.last_static_batch_revision = data.static_batch_revision;
            self.last_static_early_z = self.early_z_enabled;
            self.last_static_viewport = (width, height);
            self.last_comment_count = comment_count;
            self.last_node_count = node_count;
            self.last_pin_count = pin_count;
            inst_bytes + prepass_bytes + pin_upload_bytes
        } else {
            0
        };

        let mut draw_calls = 0u32;
        let use_max_wire_layer = self.dual_stage_wire_depth
            && pipes.wires.has_segments()
            && wire_layer_att.is_some();

        if use_max_wire_layer {
            let wire_att = wire_layer_att.expect("checked is_some");

            // Pass 1: Early-Z opaque node depth prepass + infinite grid + comment frames.
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("render.ui.graph.canvas_pass_bg"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_color_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_att.view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });

                if self.early_z_enabled {
                    draw_calls += pipes.node_depth_prepass.draw(&mut pass);
                }
                draw_calls += pipes.grid.draw_depth(&mut pass);
                if comment_count > 0 {
                    pipes
                        .surfaces
                        .draw_range_with_depth(&mut pass, 0..comment_count as u32);
                    draw_calls += 1;
                }
            }

            // Pass 2: Render all wire & orb OBB capsule segments into the transparent offscreen
            // wire layer using `BlendOperation::Max` (exact joint union, zero double-blending)
            // while sharing the Early-Z depth attachment so opaque nodes still cull wires.
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("render.ui.graph.wire_layer_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &wire_att.view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_att.view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                draw_calls += pipes.wires.draw_max_depth(&mut pass);
            }

            // Pass 3: Composite the zero-seam wire layer onto `scene_color_view` with Premultiplied Alpha,
            // then draw node shells and pins on top.
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("render.ui.graph.canvas_pass_fg"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_color_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_att.view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });

                pass.set_pipeline(&pipes.wire_composite.pipeline);
                pass.set_bind_group(0, &wire_att.composite_bind_group, &[]);
                pass.draw(0..3, 0..1);
                draw_calls += 1;

                if node_count > 0 {
                    let start = comment_count as u32;
                    pipes
                        .surfaces
                        .draw_range_with_depth(&mut pass, start..(start + node_count as u32));
                    draw_calls += 1;
                }
                draw_calls += pipes.pins.draw_depth(&mut pass);
            }
        } else {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.graph.canvas_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_att.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if self.early_z_enabled {
                draw_calls += pipes.node_depth_prepass.draw(&mut pass);
            }
            draw_calls += pipes.grid.draw_depth(&mut pass);
            if comment_count > 0 {
                pipes
                    .surfaces
                    .draw_range_with_depth(&mut pass, 0..comment_count as u32);
                draw_calls += 1;
            }
            if pipes.wires.has_segments() {
                draw_calls += pipes.wires.draw_single_pass_depth(&mut pass);
            }
            if node_count > 0 {
                let start = comment_count as u32;
                pipes
                    .surfaces
                    .draw_range_with_depth(&mut pass, start..(start + node_count as u32));
                draw_calls += 1;
            }
            draw_calls += pipes.pins.draw_depth(&mut pass);
        }

        // Fullscreen nonlinear elastic pixel-stretch post-pass when overscrolled.
        if let Some(scene_att) = scene_layer_att {
            let to_target_space = |rgb: [f32; 3]| -> [f32; 4] {
                let conv = |c: f32| {
                    let v = c.clamp(0.0, 1.0);
                    if srgb_flag > 0.5 {
                        v
                    } else if v <= 0.04045 {
                        v / 12.92
                    } else {
                        ((v + 0.055) / 1.055).powf(2.4)
                    }
                };
                [conv(rgb[0]), conv(rgb[1]), conv(rgb[2]), 0.0]
            };
            pipes.elastic_stretch.write_uniform(
                queue,
                &ElasticStretchUniform {
                    pull_and_params: [data.elastic_pull[0], data.elastic_pull[1], 2.6, 0.14],
                    tint_params: [
                        data.elastic_tint_weight.clamp(0.0, 1.0),
                        srgb_flag,
                        data.elastic_tint_slope.clamp(0.5, 6.0),
                        0.0,
                    ],
                    tint_outer_rgb: to_target_space(data.elastic_tint_outer_rgb),
                    tint_inner_rgb: to_target_space(data.elastic_tint_inner_rgb),
                },
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.graph.elastic_stretch_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipes.elastic_stretch.pipeline);
            pass.set_bind_group(0, &scene_att.stretch_bind_group, &[]);
            pass.draw(0..3, 0..1);
            draw_calls += 1;
        }

        let allocated_buffer_bytes = pipes.wires.allocated_buffer_bytes()
            + pipes.pins.allocated_buffer_bytes()
            + pipes.node_depth_prepass.allocated_buffer_bytes()
            + pipes.surfaces.allocated_buffer_bytes();

        Ok(GraphGpuFrameStats {
            draw_calls,
            wire_upload,
            surface_upload_bytes,
            allocated_buffer_bytes,
            node_depth_prepass_count: pipes.node_depth_prepass.count,
            comment_surface_count: comment_count as u32,
            node_surface_count: node_count as u32,
            pin_count: pin_count as u32,
        })
    }
}

/// Validates all graph WGSL modules using Naga at test time (no GPU required).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::graph::grid_pipeline::GRAPH_GRID_WGSL_SOURCE;
    use crate::ui::graph::pin_pipeline::GRAPH_PIN_WGSL_SOURCE;
    use crate::ui::graph::wire_pipeline::GRAPH_WIRE_WGSL_SOURCE;

    fn validate_wgsl(name: &str, src: &str) {
        let module = wgpu::naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} failed WGSL parse: {e}"));
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} failed Naga validation: {e}"));
    }

    #[test]
    fn graph_wgsl_shaders_pass_naga_validation() {
        validate_wgsl("wire.wgsl", GRAPH_WIRE_WGSL_SOURCE);
        validate_wgsl("grid.wgsl", GRAPH_GRID_WGSL_SOURCE);
        validate_wgsl("pin.wgsl", GRAPH_PIN_WGSL_SOURCE);
        validate_wgsl("node_depth_prepass.wgsl", NODE_DEPTH_PREPASS_WGSL);
        validate_wgsl("wire_layer_composite.wgsl", WIRE_LAYER_COMPOSITE_WGSL);
        validate_wgsl("elastic_stretch.wgsl", ELASTIC_STRETCH_WGSL);
    }
}
