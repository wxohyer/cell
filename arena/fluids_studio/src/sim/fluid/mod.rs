//! XPBD-PBF 流体求解器 + 隐式 Jacobi 粘性求解器。

use std::f32::consts::PI;

use bytemuck::{Pod, Zeroable};

use crate::sim::core::{
    accumulator::Accumulator,
    hash_grid::{HashGrid, NeighborList},
    particles::{ParticleRange, ParticleSystem},
};

#[derive(Clone, Copy, Debug)]
pub struct FluidConfig {
    pub rest_density: f32,
    pub compliance: f32,
    pub xsph_viscosity: f32,
    pub vorticity: f32,
    pub surface_tension: f32,
    pub implicit_viscosity: f32, // > 0 时启用隐式 Jacobi 粘性（蜂蜜等高粘流体）
    pub viscosity_iterations: u32,
}

impl Default for FluidConfig {
    fn default() -> Self {
        Self {
            rest_density: 1000.0,
            compliance: 1e-4,
            xsph_viscosity: 0.02,
            vorticity: 0.02,
            surface_tension: 0.08,
            implicit_viscosity: 0.0,
            viscosity_iterations: 12,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FluidUniform {
    capacity: u32,
    range_start: u32,
    range_count: u32,
    boundary_start: u32,
    boundary_count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
    h: f32,
    h2: f32,
    poly6_coeff: f32,
    spiky_grad_coeff: f32,
    rest_density: f32,
    compliance: f32,
    dt: f32,
    xsph_viscosity: f32,
    vorticity_eps: f32,
    surface_tension: f32,
    reaction_scale: f32,
    fluid_mass: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ViscUniform {
    capacity: u32,
    range_start: u32,
    range_count: u32,
    _pad: u32,
    h2: f32,
    poly6_coeff: f32,
    dt_nu_lap: f32,
    fluid_mass_over_rho0: f32,
}

pub struct FluidSolver {
    pub range: ParticleRange,
    pub boundary_range: ParticleRange,
    pub smoothing_radius: f32,
    pub fluid_mass: f32,
    pub config: FluidConfig,
    #[allow(dead_code)]
    pub density: wgpu::Buffer,
    #[allow(dead_code)]
    pub lambda: wgpu::Buffer,
    #[allow(dead_code)]
    pub delta_x: wgpu::Buffer,
    pub vel_scratch_a: wgpu::Buffer,
    #[allow(dead_code)]
    pub vel_scratch_b: wgpu::Buffer,
    #[allow(dead_code)]
    pub color_normal: wgpu::Buffer,
    #[allow(dead_code)]
    pub omega: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    visc_uniform_buf: wgpu::Buffer,
    // PBF pipelines & bind groups
    lambda_pipe: wgpu::ComputePipeline,
    lambda_bg0: wgpu::BindGroup,
    lambda_bg1: wgpu::BindGroup,
    pos_delta_pipe: wgpu::ComputePipeline,
    pos_delta_bg0: wgpu::BindGroup,
    pos_delta_bg1: wgpu::BindGroup,
    apply_delta_pipe: wgpu::ComputePipeline,
    apply_delta_bg: wgpu::BindGroup,
    color_normal_pipe: wgpu::ComputePipeline,
    color_normal_bg: wgpu::BindGroup,
    surface_tension_pipe: wgpu::ComputePipeline,
    surface_tension_bg0: wgpu::BindGroup,
    surface_tension_bg1: wgpu::BindGroup,
    xsph_pipe: wgpu::ComputePipeline,
    copy_vel_pipe: wgpu::ComputePipeline,
    xsph_bg_fwd: wgpu::BindGroup,
    xsph_bg_copy_back: wgpu::BindGroup,
    xsph_bg1: wgpu::BindGroup,
    vort_conf_pipe: wgpu::ComputePipeline,
    vort_conf_bg: wgpu::BindGroup,
    // Implicit ViscositySolver
    visc_pipe: wgpu::ComputePipeline,
    visc_bg_a_to_b: wgpu::BindGroup,
    visc_bg_b_to_a: wgpu::BindGroup,
}

impl FluidSolver {
    pub fn new(
        particles: &ParticleSystem,
        grid: &HashGrid,
        neighbors: &NeighborList,
        reaction_accum: &Accumulator,
        range: ParticleRange,
        boundary_range: ParticleRange,
        config: FluidConfig,
    ) -> Self {
        let device = &particles.device;
        let cap = particles.capacity;
        let spacing = 2.0 * particles.particle_radius;
        let h = 2.0 * spacing;
        let fluid_mass = config.rest_density * spacing * spacing * spacing;

        let rw = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let make = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: rw,
                mapped_at_creation: false,
            })
        };

        let density = make("fluid.density", (cap as u64) * 4);
        let lambda = make("fluid.lambda", (cap as u64) * 4);
        let delta_x = make("fluid.delta_x", (cap as u64) * 16);
        let vel_scratch_a = make("fluid.vel_scratch_a", (cap as u64) * 16);
        let vel_scratch_b = make("fluid.vel_scratch_b", (cap as u64) * 16);
        let color_normal = make("fluid.color_normal", (cap as u64) * 16);
        let omega = make("fluid.omega", (cap as u64) * 16);

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid.uniform"),
            size: std::mem::size_of::<FluidUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let visc_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid.visc_uniform"),
            size: std::mem::size_of::<ViscUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let pbf_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid.pbf_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/pbf.wgsl").into()),
        });
        let visc_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid.visc_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/viscosity.wgsl").into()),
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

        // 1. Lambda
        let lambda_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.lambda_bgl0"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, true), s_ent(7, false),
            ],
        });
        let lambda_bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.lambda_bgl1"),
            entries: &[s_ent(0, false)],
        });
        let lambda_bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.lambda_bg0"),
            layout: &lambda_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.boundary_volume.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: density.as_entire_binding() },
            ],
        });
        let lambda_bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.lambda_bg1"),
            layout: &lambda_bgl1,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: lambda.as_entire_binding() }],
        });
        let lambda_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.lambda_pl"),
            bind_group_layouts: &[Some(&lambda_bgl0), Some(&lambda_bgl1)],
            immediate_size: 0,
        });
        let lambda_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.compute_lambda"),
            layout: Some(&lambda_pl),
            module: &pbf_shader,
            entry_point: Some("compute_lambda"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 2. Position delta + boundary reaction
        let pd_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.pd_bgl0"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, true), s_ent(7, true),
            ],
        });
        let pd_bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.pd_bgl1"),
            entries: &[s_ent(0, false), s_ent(1, false)],
        });
        let pos_delta_bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.pd_bg0"),
            layout: &pd_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.boundary_volume.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: lambda.as_entire_binding() },
            ],
        });
        let pos_delta_bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.pd_bg1"),
            layout: &pd_bgl1,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: delta_x.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: reaction_accum.delta.as_entire_binding() },
            ],
        });
        let pd_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.pd_pl"),
            bind_group_layouts: &[Some(&pd_bgl0), Some(&pd_bgl1)],
            immediate_size: 0,
        });
        let pos_delta_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.compute_position_delta"),
            layout: Some(&pd_pl),
            module: &pbf_shader,
            entry_point: Some("compute_position_delta"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 3. Apply delta
        let ap_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.ap_bgl"),
            entries: &[u_ent(0), s_ent(1, false), s_ent(2, true)],
        });
        let apply_delta_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.ap_bg"),
            layout: &ap_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: delta_x.as_entire_binding() },
            ],
        });
        let ap_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.ap_pl"),
            bind_group_layouts: &[Some(&ap_bgl)],
            immediate_size: 0,
        });
        let apply_delta_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.apply_delta"),
            layout: Some(&ap_pl),
            module: &pbf_shader,
            entry_point: Some("apply_delta"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 4a. Color-field normal (Akinci 2013 eq.3)
        let cn_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.cn_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, false),
            ],
        });
        let color_normal_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.cn_bg"),
            layout: &cn_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.boundary_volume.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: color_normal.as_entire_binding() },
            ],
        });
        let cn_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.cn_pl"),
            bind_group_layouts: &[Some(&cn_bgl)],
            immediate_size: 0,
        });
        let color_normal_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.color_normal"),
            layout: Some(&cn_pl),
            module: &pbf_shader,
            entry_point: Some("compute_color_normal"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 4b. Surface tension (Cohesion + Curvature)
        let st_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.st_bgl0"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, false), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, true), s_ent(7, true),
            ],
        });
        let st_bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.st_bgl1"),
            entries: &[s_ent(0, true)],
        });
        let surface_tension_bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.st_bg0"),
            layout: &st_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: density.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: particles.boundary_volume.as_entire_binding() },
            ],
        });
        let surface_tension_bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.st_bg1"),
            layout: &st_bgl1,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: color_normal.as_entire_binding() }],
        });
        let st_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.st_pl"),
            bind_group_layouts: &[Some(&st_bgl0), Some(&st_bgl1)],
            immediate_size: 0,
        });
        let surface_tension_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.surface_tension"),
            layout: Some(&st_pl),
            module: &pbf_shader,
            entry_point: Some("apply_surface_tension"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 5a. XSPH + Vorticity ω
        let xv_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.xv_bgl0"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, false),
                s_ent(4, true), s_ent(5, true), s_ent(6, true), s_ent(7, true),
            ],
        });
        let xv_bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.xv_bgl1"),
            entries: &[s_ent(0, false)],
        });
        let xsph_bg_fwd = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.xv_bg_fwd"),
            layout: &xv_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: vel_scratch_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: particles.boundary_volume.as_entire_binding() },
            ],
        });
        let xsph_bg_copy_back = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.xv_bg_copy"),
            layout: &xv_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: vel_scratch_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: particles.boundary_volume.as_entire_binding() },
            ],
        });
        let xsph_bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.xv_bg1"),
            layout: &xv_bgl1,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: omega.as_entire_binding() }],
        });
        let xv_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.xv_pl"),
            bind_group_layouts: &[Some(&xv_bgl0), Some(&xv_bgl1)],
            immediate_size: 0,
        });
        let xsph_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.xsph_vorticity"),
            layout: Some(&xv_pl),
            module: &pbf_shader,
            entry_point: Some("xsph_and_vorticity"),
            compilation_options: Default::default(),
            cache: None,
        });
        let copy_vel_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.copy_vel"),
            layout: Some(&xv_pl),
            module: &pbf_shader,
            entry_point: Some("copy_vel_out"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 5b. Vorticity confinement η = ∇|ω|
        let vc_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.vc_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, false), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, true), s_ent(7, true),
            ],
        });
        let vort_conf_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.vc_bg"),
            layout: &vc_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: omega.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: particles.boundary_volume.as_entire_binding() },
            ],
        });
        let vc_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.vc_pl"),
            bind_group_layouts: &[Some(&vc_bgl)],
            immediate_size: 0,
        });
        let vort_conf_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.vorticity_confinement"),
            layout: Some(&vc_pl),
            module: &pbf_shader,
            entry_point: Some("apply_vorticity_confinement"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 6. Implicit ViscositySolver
        let visc_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fluid.visc_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, false), s_ent(5, true), s_ent(6, true), s_ent(7, true),
            ],
        });
        let visc_bg_a_to_b = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.visc_a_to_b"),
            layout: &visc_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: visc_uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: vel_scratch_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: vel_scratch_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: neighbors.counts.as_entire_binding() },
            ],
        });
        let visc_bg_b_to_a = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid.visc_b_to_a"),
            layout: &visc_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: visc_uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: vel_scratch_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: vel_scratch_a.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: neighbors.counts.as_entire_binding() },
            ],
        });
        let visc_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.visc_pl"),
            bind_group_layouts: &[Some(&visc_bgl)],
            immediate_size: 0,
        });
        let visc_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fluid.visc_jacobi"),
            layout: Some(&visc_pl),
            module: &visc_shader,
            entry_point: Some("jacobi_step"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            range,
            boundary_range,
            smoothing_radius: h,
            fluid_mass,
            config,
            density,
            lambda,
            delta_x,
            vel_scratch_a,
            vel_scratch_b,
            color_normal,
            omega,
            uniform_buf,
            visc_uniform_buf,
            lambda_pipe,
            lambda_bg0,
            lambda_bg1,
            pos_delta_pipe,
            pos_delta_bg0,
            pos_delta_bg1,
            apply_delta_pipe,
            apply_delta_bg,
            color_normal_pipe,
            color_normal_bg,
            surface_tension_pipe,
            surface_tension_bg0,
            surface_tension_bg1,
            xsph_pipe,
            copy_vel_pipe,
            xsph_bg_fwd,
            xsph_bg_copy_back,
            xsph_bg1,
            vort_conf_pipe,
            vort_conf_bg,
            visc_pipe,
            visc_bg_a_to_b,
            visc_bg_b_to_a,
        }
    }

    pub fn upload_uniforms(
        &self,
        queue: &wgpu::Queue,
        capacity: u32,
        dt: f32,
        reaction_scale: f32,
    ) {
        let h = self.smoothing_radius;
        let h2 = h * h;
        let poly6_coeff = 315.0 / (64.0 * PI * h.powi(9));
        let spiky_grad_coeff = -45.0 / (PI * h.powi(6));
        let u = FluidUniform {
            capacity,
            range_start: self.range.start,
            range_count: self.range.count,
            boundary_start: self.boundary_range.start,
            boundary_count: self.boundary_range.count,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
            h,
            h2,
            poly6_coeff,
            spiky_grad_coeff,
            rest_density: self.config.rest_density,
            compliance: self.config.compliance,
            dt,
            xsph_viscosity: self.config.xsph_viscosity,
            vorticity_eps: self.config.vorticity,
            surface_tension: self.config.surface_tension,
            reaction_scale: if self.boundary_range.is_empty() {
                0.0
            } else {
                reaction_scale
            },
            fluid_mass: self.fluid_mass,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));

        let vu = ViscUniform {
            capacity,
            range_start: self.range.start,
            range_count: self.range.count,
            _pad: 0,
            h2,
            poly6_coeff,
            dt_nu_lap: dt * self.config.implicit_viscosity * (10.0 / h2),
            fluid_mass_over_rho0: self.fluid_mass / self.config.rest_density,
        };
        queue.write_buffer(&self.visc_uniform_buf, 0, bytemuck::bytes_of(&vu));
    }

    pub fn encode_solve_iteration(&self, encoder: &mut wgpu::CommandEncoder, capacity: u32) {
        if self.range.is_empty() {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fluid.pbf_iter"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.lambda_pipe);
        pass.set_bind_group(0, &self.lambda_bg0, &[]);
        pass.set_bind_group(1, &self.lambda_bg1, &[]);
        pass.dispatch_workgroups(capacity.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.pos_delta_pipe);
        pass.set_bind_group(0, &self.pos_delta_bg0, &[]);
        pass.set_bind_group(1, &self.pos_delta_bg1, &[]);
        pass.dispatch_workgroups(capacity.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.apply_delta_pipe);
        pass.set_bind_group(0, &self.apply_delta_bg, &[]);
        pass.dispatch_workgroups(self.range.count.div_ceil(64), 1, 1);
    }

    pub fn encode_post_solve(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        particles: &ParticleSystem,
    ) {
        if self.range.is_empty() {
            return;
        }
        let cap = particles.capacity;
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fluid.post_solve"),
                timestamp_writes: None,
            });
            if self.config.surface_tension > 0.0 {
                pass.set_pipeline(&self.color_normal_pipe);
                pass.set_bind_group(0, &self.color_normal_bg, &[]);
                pass.dispatch_workgroups(cap.div_ceil(64), 1, 1);

                pass.set_pipeline(&self.surface_tension_pipe);
                pass.set_bind_group(0, &self.surface_tension_bg0, &[]);
                pass.set_bind_group(1, &self.surface_tension_bg1, &[]);
                pass.dispatch_workgroups(cap.div_ceil(64), 1, 1);
            }
            if self.config.xsph_viscosity > 0.0 || self.config.vorticity > 0.0 {
                pass.set_pipeline(&self.xsph_pipe);
                pass.set_bind_group(0, &self.xsph_bg_fwd, &[]);
                pass.set_bind_group(1, &self.xsph_bg1, &[]);
                pass.dispatch_workgroups(cap.div_ceil(64), 1, 1);

                pass.set_pipeline(&self.copy_vel_pipe);
                pass.set_bind_group(0, &self.xsph_bg_copy_back, &[]);
                pass.set_bind_group(1, &self.xsph_bg1, &[]);
                pass.dispatch_workgroups(self.range.count.div_ceil(64), 1, 1);

                if self.config.vorticity > 0.0 {
                    pass.set_pipeline(&self.vort_conf_pipe);
                    pass.set_bind_group(0, &self.vort_conf_bg, &[]);
                    pass.dispatch_workgroups(cap.div_ceil(64), 1, 1);
                }
            }
        }

        // 隐式高粘度 Jacobi 求解器
        if self.config.implicit_viscosity > 0.0 && self.config.viscosity_iterations > 0 {
            let byte_offset = (self.range.start as u64) * 16;
            let byte_len = (self.range.count as u64) * 16;
            encoder.copy_buffer_to_buffer(
                &particles.velocities,
                byte_offset,
                &self.vel_scratch_a,
                byte_offset,
                byte_len,
            );
            let iters = self.config.viscosity_iterations.clamp(2, 64);
            // 保证偶数次迭代使最终结果落在 vel_scratch_a 中
            let even_iters = if iters % 2 == 0 { iters } else { iters + 1 };
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fluid.implicit_viscosity"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.visc_pipe);
                for k in 0..even_iters {
                    let bg = if k % 2 == 0 {
                        &self.visc_bg_a_to_b
                    } else {
                        &self.visc_bg_b_to_a
                    };
                    pass.set_bind_group(0, bg, &[]);
                    pass.dispatch_workgroups(cap.div_ceil(64), 1, 1);
                }
            }
            encoder.copy_buffer_to_buffer(
                &self.vel_scratch_a,
                byte_offset,
                &particles.velocities,
                byte_offset,
                byte_len,
            );
        }
    }
}
