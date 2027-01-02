//! 通用 3D 场景与粒子视口渲染器（Phase 0 基础框架，后续挂载流体液面、软体、布料与烟雾）。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use render::ui::external_image::ExternalImageTarget;

use crate::gpu::camera::{CameraUniform, MAT4_IDENTITY, OrbitCamera};

pub const VIEWPORT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub const SCENE_HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const SHADOW_MAP_SIZE: u32 = 2048;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ShadowUniform {
    pub light_view_proj: [[f32; 4]; 4],
    pub light_dir: [f32; 4],
    pub params: [f32; 4], // x = texel_size, y = bias, z = strength, w = enabled
}

pub fn create_shadow_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fluids_studio.shadow_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ],
    })
}

fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-8);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn build_shadow_uniform(enabled: bool) -> ShadowUniform {
    let light_dir = norm3([-0.42, 0.82, 0.45]);
    let target = [0.0f32, 0.35, 0.0];
    let eye = [
        target[0] + light_dir[0] * 6.0,
        target[1] + light_dir[1] * 6.0,
        target[2] + light_dir[2] * 6.0,
    ];
    let fwd = norm3([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let right = norm3(cross3(fwd, [0.0, 1.0, 0.0]));
    let up = cross3(right, fwd);
    let (l, r, b, t, n, f) = (-2.35f32, 2.35, -1.85, 2.15, 0.5, 14.0);
    let sx = 2.0 / (r - l);
    let sy = 2.0 / (t - b);
    let sz = 1.0 / (f - n);
    let tx = -(dot3(eye, right) * sx + (r + l) / (r - l));
    let ty = -(dot3(eye, up) * sy + (t + b) / (t - b));
    let tz = -(dot3(eye, fwd) * sz + n / (f - n));
    // 列主序 mat4x4<f32>
    let light_view_proj = [
        [right[0] * sx, up[0] * sy, fwd[0] * sz, 0.0],
        [right[1] * sx, up[1] * sy, fwd[1] * sz, 0.0],
        [right[2] * sx, up[2] * sy, fwd[2] * sz, 0.0],
        [tx, ty, tz, 1.0],
    ];
    ShadowUniform {
        light_view_proj,
        light_dir: [light_dir[0], light_dir[1], light_dir[2], 0.0],
        params: [1.0 / SHADOW_MAP_SIZE as f32, 0.0018, 0.58, if enabled { 1.0 } else { 0.0 }],
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct StageUniform {
    pub floor_y: f32,
    pub grid_scale: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    pub sky_top: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub sky_bottom: [f32; 4],
}

impl Default for StageUniform {
    fn default() -> Self {
        Self {
            floor_y: 0.0,
            grid_scale: 1.0,
            _pad0: 0.0,
            _pad1: 0.0,
            // 深邃暗影棚线性颜色（在 Rgba8UnormSrgb 下呈接近 #05080d → #10161e 的渐变）
            sky_top: [0.0022, 0.0036, 0.0062, 1.0],
            sky_horizon: [0.011, 0.016, 0.025, 1.0],
            sky_bottom: [0.0014, 0.0022, 0.0038, 1.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshUniform {
    pub model: [[f32; 4]; 4],
    pub base_color: [f32; 4],
    pub material: [f32; 4], // roughness, metallic, sheen, double_sided
    pub sheen_color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ParticleRenderParams {
    pub radius: f32,
    pub start_index: u32,
    pub color_mode: u32,
    pub _pad: u32,
    pub base_color: [f32; 4],
}

pub struct GpuMesh {
    pub vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    pub index_count: u32,
    pub uniform_buf: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    pub double_sided: bool,
    pub transparent: bool,
    pub cast_shadow: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SoftbodyVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub influences: [u32; 4],
    pub weights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SoftbodyDrawUniform {
    pub base_color: [f32; 4],
    pub material: [f32; 4],     // x=roughness, y=metallic, z=scale, w=clearcoat
    pub local_offset: [f32; 4], // xyz = mesh 相对体素 rest COM 的偏移
    pub body_index: u32,
    pub has_maps: u32,
    pub _pad1: u32,
    pub _pad2: u32,
}

pub struct GpuSoftbodyMesh {
    pub vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    pub index_count: u32,
    pub _uniform_buf: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

pub struct ViewportRenderer {
    pub device: Arc<wgpu::Device>,
    pub camera_buf: wgpu::Buffer,
    pub stage_buf: wgpu::Buffer,
    stage_bg: wgpu::BindGroup,
    pub shadow_buf: wgpu::Buffer,
    pub shadow_bg: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    shadow_pass_bg: wgpu::BindGroup,
    albedo_sampler: wgpu::Sampler,
    white_tex: wgpu::Texture,
    white_tex_view: wgpu::TextureView,
    flat_normal_tex: wgpu::Texture,
    flat_normal_view: wgpu::TextureView,
    mr_fallback_tex: wgpu::Texture,
    mr_fallback_view: wgpu::TextureView,
    sky_pipeline: wgpu::RenderPipeline,
    floor_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    mesh_bgl: wgpu::BindGroupLayout,
    mesh_pipeline_cull: wgpu::RenderPipeline,
    mesh_pipeline_double: wgpu::RenderPipeline,
    mesh_pipeline_glass: wgpu::RenderPipeline,
    mesh_shadow_pipeline: wgpu::RenderPipeline,
    sb_mesh_bgl: wgpu::BindGroupLayout,
    sb_mesh_pipeline: wgpu::RenderPipeline,
    sb_mesh_shadow_pipeline: wgpu::RenderPipeline,
    particle_bgl: wgpu::BindGroupLayout,
    particle_pipeline: wgpu::RenderPipeline,
    particle_params_buf: wgpu::Buffer,
    ao_ssao_bgl: wgpu::BindGroupLayout,
    ao_ssao_pipeline: wgpu::RenderPipeline,
    ao_denoise_bgl: wgpu::BindGroupLayout,
    ao_denoise_pipeline: wgpu::RenderPipeline,
    post_fx_bgl: wgpu::BindGroupLayout,
    post_fx_pipeline: wgpu::RenderPipeline,
    post_fx_sampler: wgpu::Sampler,
    ao_raw_tex: Option<wgpu::Texture>,
    ao_raw_view: Option<wgpu::TextureView>,
    ao_smooth_tex: Option<wgpu::Texture>,
    ao_smooth_view: Option<wgpu::TextureView>,
    line_buf: wgpu::Buffer,
    line_capacity: usize,
    line_count: u32,
    depth_size: (u32, u32),
    pub depth_texture: Option<wgpu::Texture>,
    pub depth_view: Option<wgpu::TextureView>,
    pub bg_depth_texture: Option<wgpu::Texture>,
    pub bg_depth_view: Option<wgpu::TextureView>,
    pub scene_hdr_texture: Option<wgpu::Texture>,
    pub scene_hdr_view: Option<wgpu::TextureView>,
    pub bg_color_texture: Option<wgpu::Texture>,
    pub bg_color_view: Option<wgpu::TextureView>,
    pub ao_enabled: bool,
    pub reflections_enabled: bool,
}

impl ViewportRenderer {
    pub fn new(device: Arc<wgpu::Device>) -> Self {
        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.camera_uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stage_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.stage_uniform"),
            size: std::mem::size_of::<StageUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let stage_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.stage_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let stage_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.stage_bg"),
            layout: &stage_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: stage_buf.as_entire_binding(),
                },
            ],
        });

        let shadow_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.shadow_uniform"),
            size: std::mem::size_of::<ShadowUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.shadow_map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluids_studio.shadow_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let shadow_bgl = create_shadow_bgl(&device);
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.shadow_bg"),
            layout: &shadow_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: shadow_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&shadow_sampler) },
            ],
        });
        let shadow_pass_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.shadow_pass_bgl"),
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
        let shadow_pass_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.shadow_pass_bg"),
            layout: &shadow_pass_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_buf.as_entire_binding(),
            }],
        });
        let albedo_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluids_studio.albedo_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let white_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.white_tex"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let white_tex_view = white_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let flat_normal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.flat_normal_tex"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let flat_normal_view = flat_normal_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mr_fallback_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.mr_fallback_tex"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mr_fallback_view = mr_fallback_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let stage_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluids_studio.stage_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/stage.wgsl").into()),
        });
        let stage_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.stage_pl"),
            bind_group_layouts: &[Some(&stage_bgl), Some(&shadow_bgl)],
            immediate_size: 0,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.sky_pipeline"),
            layout: Some(&stage_pl),
            vertex: wgpu::VertexState {
                module: &stage_shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &stage_shader,
                entry_point: Some("fs_sky"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let floor_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.floor_pipeline"),
            layout: Some(&stage_pl),
            vertex: wgpu::VertexState {
                module: &stage_shader,
                entry_point: Some("vs_floor"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &stage_shader,
                entry_point: Some("fs_floor"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.line_pipeline"),
            layout: Some(&stage_pl),
            vertex: wgpu::VertexState {
                module: &stage_shader,
                entry_point: Some("vs_line"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 12,
                            shader_location: 1,
                        },
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &stage_shader,
                entry_point: Some("fs_line"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_HDR_FORMAT,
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
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        // 通用 PBR 网格管线
        let mesh_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.mesh_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluids_studio.mesh_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/mesh.wgsl").into()),
        });
        let mesh_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.mesh_pl"),
            bind_group_layouts: &[Some(&mesh_bgl), Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let make_mesh_pipeline = |cull_mode: Option<wgpu::Face>, depth_write: bool, label: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&mesh_pl),
                vertex: wgpu::VertexState {
                    module: &mesh_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<MeshVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 12,
                                shader_location: 1,
                            },
                        ],
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &mesh_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_HDR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let mesh_pipeline_cull =
            make_mesh_pipeline(Some(wgpu::Face::Back), true, "fluids_studio.mesh_pipeline_cull");
        let mesh_pipeline_double =
            make_mesh_pipeline(None, true, "fluids_studio.mesh_pipeline_double");
        let mesh_pipeline_glass =
            make_mesh_pipeline(None, false, "fluids_studio.mesh_pipeline_glass");
        let mesh_shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.mesh_shadow_pl"),
            bind_group_layouts: &[Some(&mesh_bgl), Some(&shadow_pass_bgl)],
            immediate_size: 0,
        });
        let mesh_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.mesh_shadow_pipeline"),
            layout: Some(&mesh_shadow_pl),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<MeshVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        // GPU 驱动软体网格管线（直接读取 body_centers / body_rotations + UV 贴图 + 软阴影）
        let sb_mesh_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.sb_mesh_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 8,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let sb_mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluids_studio.sb_mesh_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/softbody_mesh.wgsl").into()),
        });
        let sb_mesh_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.sb_mesh_pl"),
            bind_group_layouts: &[Some(&sb_mesh_bgl), Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let sb_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SoftbodyVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 12,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 24,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Uint32x4,
                    offset: 32,
                    shader_location: 3,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 48,
                    shader_location: 4,
                },
            ],
        };
        let sb_mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.sb_mesh_pipeline"),
            layout: Some(&sb_mesh_pl),
            vertex: wgpu::VertexState {
                module: &sb_mesh_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(sb_vertex_layout.clone())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sb_mesh_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sb_mesh_shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.sb_mesh_shadow_pl"),
            bind_group_layouts: &[Some(&sb_mesh_bgl), Some(&shadow_pass_bgl)],
            immediate_size: 0,
        });
        let sb_mesh_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.sb_mesh_shadow_pipeline"),
            layout: Some(&sb_mesh_shadow_pl),
            vertex: wgpu::VertexState {
                module: &sb_mesh_shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Some(sb_vertex_layout)],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        // 粒子调试渲染管线
        let particle_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.particle_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let particle_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluids_studio.particle_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/particles.wgsl").into()),
        });
        let particle_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.particle_pl"),
            bind_group_layouts: &[Some(&particle_bgl)],
            immediate_size: 0,
        });
        let particle_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.particle_pipeline"),
            layout: Some(&particle_pl),
            vertex: wgpu::VertexState {
                module: &particle_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &particle_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let particle_params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.particle_params"),
            size: std::mem::size_of::<ParticleRenderParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // 三通道后处理：半分辨率 SSAO → 半分辨率双边滤波去噪 → 全分辨率合成 + FXAA + 微弱暗角
        let post_fx_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluids_studio.post_fx_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/post_fx.wgsl").into()),
        });
        let ao_ssao_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.ao_ssao_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ao_ssao_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.ao_ssao_pl"),
            bind_group_layouts: &[Some(&ao_ssao_bgl)],
            immediate_size: 0,
        });
        let ao_ssao_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.ao_ssao_pipeline"),
            layout: Some(&ao_ssao_pl),
            vertex: wgpu::VertexState {
                module: &post_fx_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_fx_shader,
                entry_point: Some("fs_ssao"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let ao_denoise_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.ao_denoise_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ao_denoise_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.ao_denoise_pl"),
            bind_group_layouts: &[Some(&ao_denoise_bgl)],
            immediate_size: 0,
        });
        let ao_denoise_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.ao_denoise_pipeline"),
            layout: Some(&ao_denoise_pl),
            vertex: wgpu::VertexState {
                module: &post_fx_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_fx_shader,
                entry_point: Some("fs_ao_denoise"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let post_fx_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluids_studio.post_fx_bgl"),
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let post_fx_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluids_studio.post_fx_pl"),
            bind_group_layouts: &[Some(&post_fx_bgl)],
            immediate_size: 0,
        });
        let post_fx_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluids_studio.post_fx_pipeline"),
            layout: Some(&post_fx_pl),
            vertex: wgpu::VertexState {
                module: &post_fx_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_fx_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: VIEWPORT_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let post_fx_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluids_studio.post_fx_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let line_capacity = 256;
        let line_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.line_vertices"),
            size: (line_capacity * std::mem::size_of::<LineVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            device,
            camera_buf,
            stage_buf,
            stage_bg,
            shadow_buf,
            shadow_bg,
            shadow_view,
            shadow_pass_bg,
            albedo_sampler,
            white_tex,
            white_tex_view,
            flat_normal_tex,
            flat_normal_view,
            mr_fallback_tex,
            mr_fallback_view,
            sky_pipeline,
            floor_pipeline,
            line_pipeline,
            mesh_bgl,
            mesh_pipeline_cull,
            mesh_pipeline_double,
            mesh_pipeline_glass,
            mesh_shadow_pipeline,
            sb_mesh_bgl,
            sb_mesh_pipeline,
            sb_mesh_shadow_pipeline,
            particle_bgl,
            particle_pipeline,
            particle_params_buf,
            ao_ssao_bgl,
            ao_ssao_pipeline,
            ao_denoise_bgl,
            ao_denoise_pipeline,
            post_fx_bgl,
            post_fx_pipeline,
            post_fx_sampler,
            ao_raw_tex: None,
            ao_raw_view: None,
            ao_smooth_tex: None,
            ao_smooth_view: None,
            line_buf,
            line_capacity,
            line_count: 0,
            depth_size: (0, 0),
            depth_texture: None,
            depth_view: None,
            bg_depth_texture: None,
            bg_depth_view: None,
            scene_hdr_texture: None,
            scene_hdr_view: None,
            bg_color_texture: None,
            bg_color_view: None,
            ao_enabled: true,
            reflections_enabled: true,
        }
    }

    pub fn ensure_attachments(&mut self, width: u32, height: u32) {
        if self.depth_size == (width, height) && self.depth_view.is_some() {
            return;
        }
        self.depth_size = (width, height);
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let bg_depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.bg_depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let bg_depth_view = bg_depth.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_hdr = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.scene_hdr"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scene_hdr_view = scene_hdr.create_view(&wgpu::TextureViewDescriptor::default());
        let bg = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.bg_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_HDR_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let bg_view = bg.create_view(&wgpu::TextureViewDescriptor::default());
        let hw = (width / 2).max(1);
        let hh = (height / 2).max(1);
        let ao_desc = |label: &'static str| wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: hw, height: hh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        let ao_raw = self.device.create_texture(&ao_desc("fluids_studio.ao_raw"));
        let ao_raw_view = ao_raw.create_view(&wgpu::TextureViewDescriptor::default());
        let ao_smooth = self.device.create_texture(&ao_desc("fluids_studio.ao_smooth"));
        let ao_smooth_view = ao_smooth.create_view(&wgpu::TextureViewDescriptor::default());
        self.depth_texture = Some(depth);
        self.depth_view = Some(depth_view);
        self.bg_depth_texture = Some(bg_depth);
        self.bg_depth_view = Some(bg_depth_view);
        self.scene_hdr_texture = Some(scene_hdr);
        self.scene_hdr_view = Some(scene_hdr_view);
        self.bg_color_texture = Some(bg);
        self.bg_color_view = Some(bg_view);
        self.ao_raw_tex = Some(ao_raw);
        self.ao_raw_view = Some(ao_raw_view);
        self.ao_smooth_tex = Some(ao_smooth);
        self.ao_smooth_view = Some(ao_smooth_view);
    }

    pub fn set_container_wireframe(&mut self, queue: &wgpu::Queue, min: [f32; 3], max: [f32; 3]) {
        let c = [0.46, 0.56, 0.68, 0.55];
        let p = [
            [min[0], min[1], min[2]],
            [max[0], min[1], min[2]],
            [max[0], min[1], max[2]],
            [min[0], min[1], max[2]],
            [min[0], max[1], min[2]],
            [max[0], max[1], min[2]],
            [max[0], max[1], max[2]],
            [min[0], max[1], max[2]],
        ];
        let edges = [
            (0, 1), (1, 2), (2, 3), (3, 0),
            (4, 5), (5, 6), (6, 7), (7, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ];
        let mut verts = Vec::with_capacity(edges.len() * 2);
        for (a, b) in edges {
            verts.push(LineVertex { pos: p[a], color: c });
            verts.push(LineVertex { pos: p[b], color: c });
        }
        if verts.len() > self.line_capacity {
            self.line_capacity = verts.len().next_power_of_two();
            self.line_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fluids_studio.line_vertices"),
                size: (self.line_capacity * std::mem::size_of::<LineVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.line_buf, 0, bytemuck::cast_slice(&verts));
        self.line_count = verts.len() as u32;
    }

    pub fn create_mesh(
        &self,
        queue: &wgpu::Queue,
        vertices: &[MeshVertex],
        indices: &[u32],
        uniform: MeshUniform,
        double_sided: bool,
    ) -> GpuMesh {
        self.create_mesh_ex(queue, vertices, indices, uniform, double_sided, false)
    }

    pub fn create_glass_mesh(
        &self,
        queue: &wgpu::Queue,
        vertices: &[MeshVertex],
        indices: &[u32],
        uniform: MeshUniform,
    ) -> GpuMesh {
        self.create_mesh_ex(queue, vertices, indices, uniform, true, true)
    }

    pub fn create_mesh_ex(
        &self,
        queue: &wgpu::Queue,
        vertices: &[MeshVertex],
        indices: &[u32],
        uniform: MeshUniform,
        double_sided: bool,
        transparent: bool,
    ) -> GpuMesh {
        let vertex_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.mesh_vb"),
            size: (vertices.len().max(1) * std::mem::size_of::<MeshVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        if !vertices.is_empty() {
            queue.write_buffer(&vertex_buf, 0, bytemuck::cast_slice(vertices));
        }
        let index_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.mesh_ib"),
            size: (indices.len().max(1) * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !indices.is_empty() {
            queue.write_buffer(&index_buf, 0, bytemuck::cast_slice(indices));
        }
        let uniform_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.mesh_ub"),
            size: std::mem::size_of::<MeshUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniform));
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.mesh_bg"),
            layout: &self.mesh_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform_buf.as_entire_binding(),
                },
            ],
        });
        GpuMesh {
            vertex_buf,
            index_buf,
            index_count: indices.len() as u32,
            uniform_buf,
            bind_group,
            double_sided,
            transparent,
            cast_shadow: !transparent,
        }
    }

    pub fn create_particle_bind_group(
        &self,
        positions_buf: &wgpu::Buffer,
        velocities_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.particle_bg"),
            layout: &self.particle_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.particle_params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: positions_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: velocities_buf.as_entire_binding(),
                },
            ],
        })
    }

    pub fn create_rgba_texture(
        &self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> wgpu::TextureView {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.albedo_tex"),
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
        queue.write_texture(
            tex.as_image_copy(),
            rgba,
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
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub fn create_linear_rgba_texture(
        &self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> wgpu::TextureView {
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluids_studio.linear_map_tex"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            tex.as_image_copy(),
            rgba,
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
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub fn init_white_fallback(&self, queue: &wgpu::Queue) {
        let upload_1x1 = |tex: &wgpu::Texture, px: [u8; 4]| {
            queue.write_texture(
                tex.as_image_copy(),
                &px,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            );
        };
        upload_1x1(&self.white_tex, [255, 255, 255, 255]);
        upload_1x1(&self.flat_normal_tex, [128, 128, 255, 255]);
        upload_1x1(&self.mr_fallback_tex, [255, 255, 255, 255]);
    }

    pub fn render_shadow_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        meshes: &[&GpuMesh],
        softbody_meshes: &[GpuSoftbodyMesh],
    ) {
        let su = build_shadow_uniform(true);
        queue.write_buffer(&self.shadow_buf, 0, bytemuck::bytes_of(&su));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluids_studio.shadow_pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_view,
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
        pass.set_bind_group(1, &self.shadow_pass_bg, &[]);
        pass.set_pipeline(&self.mesh_shadow_pipeline);
        for mesh in meshes {
            if mesh.index_count == 0 || mesh.transparent || !mesh.cast_shadow {
                continue;
            }
            pass.set_bind_group(0, &mesh.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
            pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
        if !softbody_meshes.is_empty() {
            pass.set_pipeline(&self.sb_mesh_shadow_pipeline);
            for mesh in softbody_meshes {
                if mesh.index_count == 0 {
                    continue;
                }
                pass.set_bind_group(0, &mesh.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..1);
            }
        }
    }

    pub fn update_camera_and_stage(
        &self,
        queue: &wgpu::Queue,
        camera: &OrbitCamera,
        width: u32,
        height: u32,
        stage: StageUniform,
    ) {
        let cam_u = camera.uniform(width as f32, height as f32);
        queue.write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&cam_u));
        queue.write_buffer(&self.stage_buf, 0, bytemuck::bytes_of(&stage));
    }

    pub fn render_stage_and_opaque(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        _target: &ExternalImageTarget,
        meshes: &[&GpuMesh],
    ) {
        let (Some(depth_view), Some(hdr_view)) =
            (self.depth_view.as_ref(), self.scene_hdr_view.as_ref())
        else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluids_studio.opaque_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.005,
                        g: 0.008,
                        b: 0.013,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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

        // 1. 天空盒
        pass.set_pipeline(&self.sky_pipeline);
        pass.set_bind_group(0, &self.stage_bg, &[]);
        pass.set_bind_group(1, &self.shadow_bg, &[]);
        pass.draw(0..3, 0..1);

        // 2. 工作室网格地面
        pass.set_pipeline(&self.floor_pipeline);
        pass.set_bind_group(0, &self.stage_bg, &[]);
        pass.set_bind_group(1, &self.shadow_bg, &[]);
        pass.draw(0..6, 0..1);

        // 3. 实体网格（碰撞体 / 软体 / 布料）
        for mesh in meshes {
            if mesh.index_count == 0 || mesh.transparent {
                continue;
            }
            pass.set_pipeline(if mesh.double_sided {
                &self.mesh_pipeline_double
            } else {
                &self.mesh_pipeline_cull
            });
            pass.set_bind_group(0, &mesh.bind_group, &[]);
            pass.set_bind_group(1, &self.shadow_bg, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
            pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }

        // 4. 容器线框
        if self.line_count > 0 {
            pass.set_pipeline(&self.line_pipeline);
            pass.set_bind_group(0, &self.stage_bg, &[]);
            pass.set_vertex_buffer(0, self.line_buf.slice(..));
            pass.draw(0..self.line_count, 0..1);
        }
    }

    pub fn clear_container_wireframe(&mut self) {
        self.line_count = 0;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_softbody_mesh(
        &self,
        queue: &wgpu::Queue,
        vertices: &[SoftbodyVertex],
        indices: &[u32],
        body_centers: &wgpu::Buffer,
        body_rotations: &wgpu::Buffer,
        particle_positions: &wgpu::Buffer,
        rest_offsets: &wgpu::Buffer,
        uniform: SoftbodyDrawUniform,
        albedo_view: Option<&wgpu::TextureView>,
        normal_view: Option<&wgpu::TextureView>,
        mr_view: Option<&wgpu::TextureView>,
    ) -> GpuSoftbodyMesh {
        self.init_white_fallback(queue);
        let vertex_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.sb_mesh_vb"),
            size: (vertices.len().max(1) * std::mem::size_of::<SoftbodyVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !vertices.is_empty() {
            queue.write_buffer(&vertex_buf, 0, bytemuck::cast_slice(vertices));
        }
        let index_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.sb_mesh_ib"),
            size: (indices.len().max(1) * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !indices.is_empty() {
            queue.write_buffer(&index_buf, 0, bytemuck::cast_slice(indices));
        }
        let uniform_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluids_studio.sb_mesh_ub"),
            size: std::mem::size_of::<SoftbodyDrawUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniform));
        let tex_view = albedo_view.unwrap_or(&self.white_tex_view);
        let nrm_view = normal_view.unwrap_or(&self.flat_normal_view);
        let mr_tex_view = mr_view.unwrap_or(&self.mr_fallback_view);
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.sb_mesh_bg"),
            layout: &self.sb_mesh_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.camera_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: body_centers.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: body_rotations.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(tex_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.albedo_sampler) },
                wgpu::BindGroupEntry { binding: 6, resource: particle_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: rest_offsets.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(nrm_view) },
                wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(mr_tex_view) },
            ],
        });
        GpuSoftbodyMesh {
            vertex_buf,
            index_buf,
            index_count: indices.len() as u32,
            _uniform_buf: uniform_buf,
            bind_group,
        }
    }

    pub fn render_softbody_meshes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        _target: &ExternalImageTarget,
        meshes: &[GpuSoftbodyMesh],
    ) {
        if meshes.is_empty() {
            return;
        }
        let (Some(depth_view), Some(hdr_view)) =
            (self.depth_view.as_ref(), self.scene_hdr_view.as_ref())
        else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluids_studio.sb_mesh_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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
        pass.set_pipeline(&self.sb_mesh_pipeline);
        pass.set_bind_group(1, &self.shadow_bg, &[]);
        for mesh in meshes {
            if mesh.index_count == 0 {
                continue;
            }
            pass.set_bind_group(0, &mesh.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
            pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }

    pub fn render_transparent_meshes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        _target: &ExternalImageTarget,
        meshes: &[&GpuMesh],
    ) {
        if !meshes.iter().any(|m| m.transparent && m.index_count > 0) {
            return;
        }
        let (Some(depth_view), Some(hdr_view)) =
            (self.depth_view.as_ref(), self.scene_hdr_view.as_ref())
        else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluids_studio.glass_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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
        pass.set_pipeline(&self.mesh_pipeline_glass);
        pass.set_bind_group(1, &self.shadow_bg, &[]);
        for mesh in meshes {
            if !mesh.transparent || mesh.index_count == 0 {
                continue;
            }
            pass.set_bind_group(0, &mesh.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
            pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }

    pub fn render_particles(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        _target: &ExternalImageTarget,
        particle_bg: &wgpu::BindGroup,
        params: ParticleRenderParams,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        let (Some(depth_view), Some(hdr_view)) =
            (self.depth_view.as_ref(), self.scene_hdr_view.as_ref())
        else {
            return;
        };
        queue.write_buffer(&self.particle_params_buf, 0, bytemuck::bytes_of(&params));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluids_studio.particle_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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
        pass.set_pipeline(&self.particle_pipeline);
        pass.set_bind_group(0, particle_bg, &[]);
        pass.draw(0..6, 0..count);
    }

    /// 三通道后处理：半分辨率 SSAO → 半分辨率深度引导双边滤波去噪 → 单次 ACES + FXAA + AO + 微弱暗角输出至 sRGB 视口。
    pub fn render_post_fx(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &ExternalImageTarget,
    ) {
        let (
            Some(hdr_view),
            Some(depth_view),
            Some(ao_raw_view),
            Some(ao_smooth_view),
        ) = (
            self.scene_hdr_view.as_ref(),
            self.depth_view.as_ref(),
            self.ao_raw_view.as_ref(),
            self.ao_smooth_view.as_ref(),
        ) else {
            return;
        };
        // Pass 1: 半分辨率 SSAO（当 ao_enabled=false 时清白跳过，零开销实时关闭 AO）
        if self.ao_enabled {
            let ssao_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluids_studio.ao_ssao_bg"),
                layout: &self.ao_ssao_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.camera_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth_view) },
                ],
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("fluids_studio.ao_ssao_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: ao_raw_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.ao_ssao_pipeline);
                pass.set_bind_group(0, &ssao_bg, &[]);
                pass.draw(0..3, 0..1);
            }
            // Pass 2: 半分辨率深度引导双边滤波去噪
            let dn_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluids_studio.ao_denoise_bg"),
                layout: &self.ao_denoise_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.camera_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(ao_raw_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(depth_view) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fluids_studio.ao_denoise_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ao_smooth_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.ao_denoise_pipeline);
            pass.set_bind_group(0, &dn_bg, &[]);
            pass.draw(0..3, 0..1);
        } else {
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fluids_studio.ao_clear_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ao_smooth_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        // Pass 3: 直接读取线性 HDR 场景缓冲执行单次 ACES Filmic + FXAA + AO 双线性上采样合成 + 微弱暗角
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluids_studio.post_fx_bg"),
            layout: &self.post_fx_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(hdr_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(ao_smooth_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.post_fx_sampler) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluids_studio.post_fx_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.render_view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.post_fx_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// 拷贝线性 HDR 不透明背景颜色与深度，供 3D 液面光线步进折射、深度早退与 SSR 采样。
    pub fn copy_background_color_and_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let (w, h) = self.depth_size;
        if w == 0 || h == 0 {
            return;
        }
        let extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        if let (Some(src), Some(dst)) = (self.scene_hdr_texture.as_ref(), self.bg_color_texture.as_ref()) {
            encoder.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), extent);
        }
        if let (Some(src), Some(dst)) = (self.depth_texture.as_ref(), self.bg_depth_texture.as_ref()) {
            encoder.copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), extent);
        }
    }
}

pub fn default_mesh_uniform(color: [f32; 4], roughness: f32, metallic: f32) -> MeshUniform {
    MeshUniform {
        model: MAT4_IDENTITY,
        base_color: color,
        material: [roughness, metallic, 0.0, 0.0],
        sheen_color: [1.0, 1.0, 1.0, 1.0],
    }
}
