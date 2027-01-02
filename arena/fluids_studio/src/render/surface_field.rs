//! Zhu & Bridson (2005) 3D 稀疏表面场（对应 src/fluids/render/SurfaceField.ts）。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::sim::core::particles::{ParticleRange, ParticleSystem};
use crate::sim::core::primitives::StepUniform;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FieldUniform {
    dims: [u32; 4],          // nx, ny, nz, total_voxels
    bricks: [u32; 4],        // bx, by, bz, total_bricks
    range: [u32; 4],         // fluid_start, fluid_count, blur_taps, collider_count
    origin_voxel: [f32; 4],  // grid_origin.xyz, voxel_size
    params: [f32; 4],        // x=surface_radius_voxels, y=sigma_voxels, z=stretch_dt, w=max_stretch
    meniscus: [f32; 4],      // x=meniscus_height_m, y=meniscus_width_m, z=vol_scale, w=0
    container_min: [f32; 4], // xyz=container_min, w=container_enabled
    container_max: [f32; 4], // xyz=container_max, w=closed_top
}

pub struct SurfaceField {
    pub dims: [u32; 3],
    pub voxel_size: f32,
    pub origin: [f32; 3],
    pub bounds_max: [f32; 3],
    #[allow(dead_code)]
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    splat_pipe: wgpu::ComputePipeline,
    splat_bg: wgpu::BindGroup,
    expand_pipe: wgpu::ComputePipeline,
    expand_bg: wgpu::BindGroup,
    blur_x_pipe: wgpu::ComputePipeline,
    blur_x_bg: wgpu::BindGroup,
    blur_y_pipe: wgpu::ComputePipeline,
    blur_y_bg: wgpu::BindGroup,
    blur_z_pipe: wgpu::ComputePipeline,
    blur_z_bg: wgpu::BindGroup,
    total_voxels: u32,
    total_bricks: u32,
    fluid_range: ParticleRange,
    blur_taps: u32,
    sigma_voxels: f32,
    surface_radius_voxels: f32,
    spacing: f32,
}

impl SurfaceField {
    pub fn new(
        device: &Arc<wgpu::Device>,
        particles: &ParticleSystem,
        collider_buf: &wgpu::Buffer,
        fluid_range: ParticleRange,
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
        budget_multiplier: f32,
    ) -> Self {
        let count = fluid_range.count;
        let base_budget: f32 = if count < 20_000 {
            600_000.0
        } else if count < 50_000 {
            900_000.0
        } else {
            1_200_000.0
        };
        let voxel_budget = base_budget * budget_multiplier.max(0.5);

        let spacing = 2.0 * particles.particle_radius;
        let pad = spacing * 1.5;
        let origin = [
            bounds_min[0] - pad,
            bounds_min[1] - pad,
            bounds_min[2] - pad,
        ];
        let bmax = [
            bounds_max[0] + pad,
            bounds_max[1] + pad,
            bounds_max[2] + pad,
        ];
        let ext = [
            (bmax[0] - origin[0]).max(0.2),
            (bmax[1] - origin[1]).max(0.2),
            (bmax[2] - origin[2]).max(0.2),
        ];
        let vol = ext[0] * ext[1] * ext[2];
        let voxel_from_budget = (vol / voxel_budget).cbrt();
        let voxel_size = voxel_from_budget.max(spacing * 0.42).min(spacing * 0.95);

        let nx = ((ext[0] / voxel_size).ceil() as u32).clamp(16, 192);
        let ny = ((ext[1] / voxel_size).ceil() as u32).clamp(16, 192);
        let nz = ((ext[2] / voxel_size).ceil() as u32).clamp(16, 192);
        let dims = [nx, ny, nz];
        let total_voxels = nx * ny * nz;
        let bx = nx.div_ceil(8);
        let by = ny.div_ceil(8);
        let bz = nz.div_ceil(8);
        let total_bricks = bx * by * bz;

        let sigma_voxels = (0.75 * spacing / voxel_size).clamp(0.7, 2.4);
        let blur_taps = ((sigma_voxels * 2.5).ceil() as u32).clamp(2, 6);
        let surface_radius_voxels = (spacing * 0.68) / voxel_size;

        let rw = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let make = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: rw,
                mapped_at_creation: false,
            })
        };

        let sum_m = make("sf.sum_m", (total_voxels as u64) * 4);
        let sum_x = make("sf.sum_x", (total_voxels as u64) * 4);
        let sum_y = make("sf.sum_y", (total_voxels as u64) * 4);
        let sum_z = make("sf.sum_z", (total_voxels as u64) * 4);
        let marked_bricks = make("sf.marked_bricks", (total_bricks as u64) * 4);
        let active_bricks = make("sf.active_bricks", (total_bricks as u64) * 4);
        let blur_a = make("sf.blur_a", (total_voxels as u64) * 16);
        let blur_b = make("sf.blur_b", (total_voxels as u64) * 16);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sf.field_3d"),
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
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sf.sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sf.uniform"),
            size: std::mem::size_of::<FieldUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sf.shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../shaders/surface_field.wgsl").into(),
            ),
        });

        let u_ent = |b: u32| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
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

        // Pass 1: splat
        let splat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sf.splat_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, false),
                s_ent(4, false), s_ent(5, false), s_ent(6, false), s_ent(7, false),
            ],
        });
        let splat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sf.splat_bg"),
            layout: &splat_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: sum_m.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: sum_x.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: sum_y.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: sum_z.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: marked_bricks.as_entire_binding() },
            ],
        });
        let splat_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sf.splat_pl"),
            bind_group_layouts: &[Some(&splat_bgl)],
            immediate_size: 0,
        });
        let splat_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sf.splat"),
            layout: Some(&splat_pl),
            module: &shader,
            entry_point: Some("splat"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 2: expand_bricks
        let expand_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sf.expand_bgl"),
            entries: &[u_ent(0), s_ent(1, true), s_ent(2, false)],
        });
        let expand_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sf.expand_bg"),
            layout: &expand_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: marked_bricks.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: active_bricks.as_entire_binding() },
            ],
        });
        let expand_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sf.expand_pl"),
            bind_group_layouts: &[Some(&expand_bgl)],
            immediate_size: 0,
        });
        let expand_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sf.expand"),
            layout: Some(&expand_pl),
            module: &shader,
            entry_point: Some("expand_bricks"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 3a: blur_x
        let bx_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sf.bx_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, false), s_ent(7, false),
            ],
        });
        let blur_x_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sf.bx_bg"),
            layout: &bx_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: sum_m.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: sum_x.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: sum_y.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: sum_z.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: active_bricks.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: marked_bricks.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: blur_a.as_entire_binding() },
            ],
        });
        let bx_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sf.bx_pl"),
            bind_group_layouts: &[Some(&bx_bgl)],
            immediate_size: 0,
        });
        let blur_x_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sf.blur_x"),
            layout: Some(&bx_pl),
            module: &shader,
            entry_point: Some("blur_x"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 3b: blur_y
        let by_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sf.by_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, false),
                s_ent(4, false), s_ent(5, false), s_ent(6, false), s_ent(7, false),
            ],
        });
        let blur_y_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sf.by_bg"),
            layout: &by_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: blur_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: active_bricks.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: blur_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: sum_m.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: sum_x.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: sum_y.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: sum_z.as_entire_binding() },
            ],
        });
        let by_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sf.by_pl"),
            bind_group_layouts: &[Some(&by_bgl)],
            immediate_size: 0,
        });
        let blur_y_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sf.blur_y"),
            layout: Some(&by_pl),
            module: &shader,
            entry_point: Some("blur_y"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 3c + 4: blur_z_and_finalize（3 个 storage buffer + 1 个 storage texture，严守 <= 8）
        let bz_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sf.bz_bgl"),
            entries: &[
                u_ent(0),
                s_ent(1, true),
                s_ent(2, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D3,
                    },
                    count: None,
                },
                s_ent(4, true),
            ],
        });
        let blur_z_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sf.bz_bg"),
            layout: &bz_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: blur_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: active_bricks.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 4, resource: collider_buf.as_entire_binding() },
            ],
        });
        let bz_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sf.bz_pl"),
            bind_group_layouts: &[Some(&bz_bgl)],
            immediate_size: 0,
        });
        let blur_z_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sf.blur_z"),
            layout: Some(&bz_pl),
            module: &shader,
            entry_point: Some("blur_z_and_finalize"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            dims,
            voxel_size,
            origin,
            bounds_max: bmax,
            texture,
            view,
            sampler,
            uniform_buf,
            splat_pipe,
            splat_bg,
            expand_pipe,
            expand_bg,
            blur_x_pipe,
            blur_x_bg,
            blur_y_pipe,
            blur_y_bg,
            blur_z_pipe,
            blur_z_bg,
            total_voxels,
            total_bricks,
            fluid_range,
            blur_taps,
            sigma_voxels,
            surface_radius_voxels,
            spacing,
        }
    }

    pub fn encode_build(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        dt: f32,
        step: &StepUniform,
    ) {
        if self.fluid_range.is_empty() {
            return;
        }
        let r = self.spacing * 0.5;
        let vol_scale = (self.spacing / self.voxel_size).powi(3);
        let u = FieldUniform {
            dims: [self.dims[0], self.dims[1], self.dims[2], self.total_voxels],
            bricks: [
                self.dims[0].div_ceil(8),
                self.dims[1].div_ceil(8),
                self.dims[2].div_ceil(8),
                self.total_bricks,
            ],
            range: [
                self.fluid_range.start,
                self.fluid_range.count,
                self.blur_taps,
                step.collider_count,
            ],
            origin_voxel: [self.origin[0], self.origin[1], self.origin[2], self.voxel_size],
            params: [
                self.surface_radius_voxels,
                self.sigma_voxels,
                dt * 1.4,
                self.spacing * 3.0,
            ],
            meniscus: [r * 1.6, r * 2.5, vol_scale, 0.0],
            container_min: step.container_min,
            container_max: step.container_max,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("surface_field.build"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.splat_pipe);
        pass.set_bind_group(0, &self.splat_bg, &[]);
        pass.dispatch_workgroups(self.fluid_range.count.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.expand_pipe);
        pass.set_bind_group(0, &self.expand_bg, &[]);
        pass.dispatch_workgroups(self.total_bricks.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.blur_x_pipe);
        pass.set_bind_group(0, &self.blur_x_bg, &[]);
        pass.dispatch_workgroups(self.total_voxels.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.blur_y_pipe);
        pass.set_bind_group(0, &self.blur_y_bg, &[]);
        pass.dispatch_workgroups(self.total_voxels.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.blur_z_pipe);
        pass.set_bind_group(0, &self.blur_z_bg, &[]);
        pass.dispatch_workgroups(self.total_voxels.div_ceil(64), 1, 1);
    }
}
