//! 3D 体积烟雾渲染器（对应 threejs-particle-fluids 的 GasVolumeRenderer）。

use bytemuck::{Pod, Zeroable};
use render::ui::external_image::ExternalImageTarget;

use crate::gpu::viewport_renderer::{SCENE_HDR_FORMAT, ViewportRenderer};
use crate::sim::gas::GasSystem;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GasVolUniform {
    nx: u32,
    ny: u32,
    nz: u32,
    tracer_capacity: u32,
    min_bounds: [f32; 4],
    extent: [f32; 4],
    light_dir: [f32; 4],
    color_lit: [f32; 4],
    color_shadow: [f32; 4],
    edge_fade: [f32; 4],
}

pub struct GasVolumeRenderer {
    pub nx: u32,
    pub ny: u32,
    pub nz: u32,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub density: f32,
    pub steps: u32,
    uniform_buf: wgpu::Buffer,
    _ticks_buf: wgpu::Buffer,
    _buf_a: wgpu::Buffer,
    _buf_b: wgpu::Buffer,
    _vol_tex: wgpu::Texture,
    vol_view: wgpu::TextureView,
    vol_sampler: wgpu::Sampler,
    clear_pipe: wgpu::ComputePipeline,
    splat_pipe: wgpu::ComputePipeline,
    splat_bg: wgpu::BindGroup,
    blur_x_pipe: wgpu::ComputePipeline,
    blur_y_pipe: wgpu::ComputePipeline,
    blur_z_pipe: wgpu::ComputePipeline,
    blur_x_bg: wgpu::BindGroup,
    blur_y_bg: wgpu::BindGroup,
    blur_z_bg: wgpu::BindGroup,
    light_pipe: wgpu::ComputePipeline,
    light_bg: wgpu::BindGroup,
    render_bgl: wgpu::BindGroupLayout,
    render_pipe: wgpu::RenderPipeline,
}

impl GasVolumeRenderer {
    pub fn new(
        device: &wgpu::Device,
        gas: &GasSystem,
        min: [f32; 3],
        max: [f32; 3],
        resolution: [u32; 3],
        density: f32,
    ) -> Self {
        let [nx, ny, nz] = resolution;
        let total = (nx * ny * nz) as u64;
        let rw = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gas_vol.uniform"),
            size: std::mem::size_of::<GasVolUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ticks_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gas_vol.ticks"),
            size: total * 4,
            usage: rw,
            mapped_at_creation: false,
        });
        let buf_a = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gas_vol.a"),
            size: total * 4,
            usage: rw,
            mapped_at_creation: false,
        });
        let buf_b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gas_vol.b"),
            size: total * 4,
            usage: rw,
            mapped_at_creation: false,
        });

        let vol_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gas_vol.tex3d"),
            size: wgpu::Extent3d {
                width: nx,
                height: ny,
                depth_or_array_layers: nz,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let vol_view = vol_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let vol_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gas_vol.sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gas_vol.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/gas_volume.wgsl").into()),
        });

        let u_ent = |b: u32, vis: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let s_ent = |b: u32, ro: bool| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: ro },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };

        // 1. Clear & Splat
        let splat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas_vol.splat_bgl"),
            entries: &[
                u_ent(0, wgpu::ShaderStages::COMPUTE),
                s_ent(1, true),
                s_ent(2, true),
                s_ent(3, true),
                s_ent(4, false),
            ],
        });
        let splat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas_vol.splat_bg"),
            layout: &splat_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: gas.smoke_pos.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: gas.smoke_age.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: gas.smoke_alive.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: ticks_buf.as_entire_binding() },
            ],
        });
        let splat_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas_vol.splat_pl"),
            bind_group_layouts: &[Some(&splat_bgl)],
            immediate_size: 0,
        });
        let clear_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas_vol.clear"),
            layout: Some(&splat_pl),
            module: &shader,
            entry_point: Some("clear_ticks"),
            compilation_options: Default::default(),
            cache: None,
        });
        let splat_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas_vol.splat"),
            layout: Some(&splat_pl),
            module: &shader,
            entry_point: Some("splat_tracers"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 2. Blur X/Y/Z
        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas_vol.blur_bgl"),
            entries: &[
                u_ent(0, wgpu::ShaderStages::COMPUTE),
                s_ent(1, true),
                s_ent(2, true),
                s_ent(3, false),
            ],
        });
        let blur_x_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas_vol.blur_x_bg"),
            layout: &blur_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: ticks_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: buf_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: buf_a.as_entire_binding() },
            ],
        });
        let blur_y_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas_vol.blur_y_bg"),
            layout: &blur_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: ticks_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: buf_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: buf_b.as_entire_binding() },
            ],
        });
        let blur_z_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas_vol.blur_z_bg"),
            layout: &blur_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: ticks_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: buf_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: buf_a.as_entire_binding() },
            ],
        });
        let blur_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas_vol.blur_pl"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });
        let blur_x_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas_vol.blur_x"),
            layout: Some(&blur_pl),
            module: &shader,
            entry_point: Some("blur_x_from_ticks"),
            compilation_options: Default::default(),
            cache: None,
        });
        let blur_y_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas_vol.blur_y"),
            layout: Some(&blur_pl),
            module: &shader,
            entry_point: Some("blur_y"),
            compilation_options: Default::default(),
            cache: None,
        });
        let blur_z_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas_vol.blur_z"),
            layout: Some(&blur_pl),
            module: &shader,
            entry_point: Some("blur_z"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 3. Bake lighting
        let light_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas_vol.light_bgl"),
            entries: &[
                u_ent(0, wgpu::ShaderStages::COMPUTE),
                s_ent(1, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D3,
                    },
                    count: None,
                },
            ],
        });
        let light_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas_vol.light_bg"),
            layout: &light_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: buf_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&vol_view) },
            ],
        });
        let light_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas_vol.light_pl"),
            bind_group_layouts: &[Some(&light_bgl)],
            immediate_size: 0,
        });
        let light_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas_vol.lighting"),
            layout: Some(&light_pl),
            module: &shader,
            entry_point: Some("bake_lighting"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 4. Render raymarcher
        let render_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas_vol.render_bgl"),
            entries: &[
                u_ent(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                u_ent(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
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
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let render_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas_vol.render_pl"),
            bind_group_layouts: &[Some(&render_bgl)],
            immediate_size: 0,
        });
        let render_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gas_vol.render_pipe"),
            layout: Some(&render_pl),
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
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Front),
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            nx,
            ny,
            nz,
            min,
            max,
            density,
            steps: 56,
            uniform_buf,
            _ticks_buf: ticks_buf,
            _buf_a: buf_a,
            _buf_b: buf_b,
            _vol_tex: vol_tex,
            vol_view,
            vol_sampler,
            clear_pipe,
            splat_pipe,
            splat_bg,
            blur_x_pipe,
            blur_y_pipe,
            blur_z_pipe,
            blur_x_bg,
            blur_y_bg,
            blur_z_bg,
            light_pipe,
            light_bg,
            render_bgl,
            render_pipe,
        }
    }

    pub fn encode_update(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        gas: &GasSystem,
    ) {
        let ext = [
            (self.max[0] - self.min[0]).max(1e-4),
            (self.max[1] - self.min[1]).max(1e-4),
            (self.max[2] - self.min[2]).max(1e-4),
        ];
        let total = self.nx * self.ny * self.nz;
        let extinction = 0.00058 / ((ext[0] * ext[1] * ext[2]) / total as f32);
        let u = GasVolUniform {
            nx: self.nx,
            ny: self.ny,
            nz: self.nz,
            tracer_capacity: gas.config.capacity,
            min_bounds: [self.min[0], self.min[1], self.min[2], gas.config.lifetime],
            extent: [ext[0], ext[1], ext[2], self.density],
            light_dir: [-0.35, 0.8, 0.4, extinction],
            color_lit: [0.85, 0.88, 0.91, 1.0],
            color_shadow: [0.23, 0.28, 0.35, 1.0],
            edge_fade: [0.07, 0.025, 0.24, self.steps as f32],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("gas_vol.update"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.clear_pipe);
        pass.set_bind_group(0, &self.splat_bg, &[]);
        pass.dispatch_workgroups(total.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.splat_pipe);
        pass.set_bind_group(0, &self.splat_bg, &[]);
        pass.dispatch_workgroups(gas.config.capacity.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.blur_x_pipe);
        pass.set_bind_group(0, &self.blur_x_bg, &[]);
        pass.dispatch_workgroups(total.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.blur_y_pipe);
        pass.set_bind_group(0, &self.blur_y_bg, &[]);
        pass.dispatch_workgroups(total.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.blur_z_pipe);
        pass.set_bind_group(0, &self.blur_z_bg, &[]);
        pass.dispatch_workgroups(total.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.light_pipe);
        pass.set_bind_group(0, &self.light_bg, &[]);
        pass.dispatch_workgroups(total.div_ceil(64), 1, 1);
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        viewport: &ViewportRenderer,
        _target: &ExternalImageTarget,
    ) {
        let (Some(depth_view), Some(hdr_view)) =
            (viewport.depth_view.as_ref(), viewport.scene_hdr_view.as_ref())
        else {
            return;
        };
        let bg = viewport.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas_vol.render_bg"),
            layout: &self.render_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: viewport.camera_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.vol_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.vol_sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(depth_view) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gas_vol.render_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.render_pipe);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..36, 0..1);
    }
}
