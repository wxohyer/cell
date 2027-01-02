//! 3D 液面光线步进渲染器（对应 FluidSurfaceRenderer.ts）。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use render::ui::external_image::ExternalImageTarget;

use crate::gpu::viewport_renderer::{DEPTH_FORMAT, SCENE_HDR_FORMAT, ViewportRenderer};
use crate::render::surface_field::SurfaceField;

#[derive(Clone, Copy, Debug)]
pub struct FluidAppearance {
    pub tint: [f32; 3],
    pub attenuation: f32,
    pub scatter_tint: [f32; 3],
    pub scatter_strength: f32,
    pub ior: f32,
    pub roughness: f32,
    pub metallic: f32,
    pub refract_strength: f32,
    pub fresnel_boost: f32,
}

impl Default for FluidAppearance {
    fn default() -> Self {
        Self {
            tint: [0.62, 0.88, 0.98],
            attenuation: 0.65,
            scatter_tint: [0.10, 0.42, 0.62],
            scatter_strength: 0.35,
            ior: 1.333,
            roughness: 0.06,
            metallic: 0.0,
            refract_strength: 0.14,
            fresnel_boost: 1.05,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FluidSurfaceUniform {
    box_min: [f32; 4],
    box_max: [f32; 4],
    tint: [f32; 4],
    scatter: [f32; 4],
    optics: [f32; 4],
    inv_dims: [f32; 4],
}

pub struct FluidSurfaceRenderer {
    device: Arc<wgpu::Device>,
    uniform_buf: wgpu::Buffer,
    bg_sampler: wgpu::Sampler,
    bgl: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl FluidSurfaceRenderer {
    pub fn new(device: Arc<wgpu::Device>) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid_surface.uniform"),
            size: std::mem::size_of::<FluidSurfaceUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fluid_surface.bg_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid_surface.bgl"),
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
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid_surface.shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../shaders/fluid_surface.wgsl").into(),
            ),
        });
        let shadow_bgl = crate::gpu::viewport_renderer::create_shadow_bgl(&device);
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid_surface.pl"),
            bind_group_layouts: &[Some(&bgl), Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fluid_surface.pipeline"),
            layout: Some(&pl),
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
                    format: SCENE_HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Front), // 背面代理盒，确保相机进入液盒内部依然可渲染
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

        Self {
            device,
            uniform_buf,
            bg_sampler,
            bgl,
            pipeline,
        }
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        viewport: &ViewportRenderer,
        _target: &ExternalImageTarget,
        field: &SurfaceField,
        appearance: FluidAppearance,
    ) {
        let (Some(depth_view), Some(hdr_view), Some(bg_view), Some(bg_depth_view)) = (
            viewport.depth_view.as_ref(),
            viewport.scene_hdr_view.as_ref(),
            viewport.bg_color_view.as_ref(),
            viewport.bg_depth_view.as_ref(),
        ) else {
            return;
        };

        let u = FluidSurfaceUniform {
            box_min: [field.origin[0], field.origin[1], field.origin[2], field.voxel_size],
            box_max: [field.bounds_max[0], field.bounds_max[1], field.bounds_max[2], appearance.ior],
            tint: [
                appearance.tint[0],
                appearance.tint[1],
                appearance.tint[2],
                appearance.attenuation,
            ],
            scatter: [
                appearance.scatter_tint[0],
                appearance.scatter_tint[1],
                appearance.scatter_tint[2],
                appearance.scatter_strength,
            ],
            optics: [
                appearance.roughness,
                appearance.metallic,
                appearance.refract_strength,
                appearance.fresnel_boost,
            ],
            inv_dims: [
                1.0 / field.dims[0] as f32,
                1.0 / field.dims[1] as f32,
                1.0 / field.dims[2] as f32,
                if viewport.reflections_enabled { 1.0 } else { 0.0 },
            ],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid_surface.bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: viewport.camera_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&field.view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&field.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(bg_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.bg_sampler) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(bg_depth_view) },
            ],
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluid_surface.render_pass"),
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.set_bind_group(1, &viewport.shadow_bg, &[]);
        pass.draw(0..36, 0..1);
    }
}
