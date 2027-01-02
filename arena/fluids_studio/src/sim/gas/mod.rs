//! 气体与烟雾示踪粒子系统（环形缓冲发射 + 热源浮力 + SPH 速度场平流）。

use bytemuck::{Pod, Zeroable};

use crate::sim::core::{
    hash_grid::HashGrid,
    particles::{ParticleRange, ParticleSystem},
};

#[derive(Clone, Copy, Debug)]
pub struct GasConfig {
    pub capacity: u32,
    pub lifetime: f32,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub heat_center: [f32; 3],
    pub heat_radius: f32,
    pub buoyancy: f32,
    pub cooling: f32,
    pub swirl: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GasUniform {
    tracer_capacity: u32,
    spawn_start: u32,
    spawn_count: u32,
    air_start: u32,
    air_count: u32,
    table_size: u32,
    _pad0: u32,
    _pad1: u32,
    dt: f32,
    lifetime: f32,
    cell_size: f32,
    h: f32,
    buoyancy: f32,
    cooling: f32,
    swirl: f32,
    _pad2: f32,
    bounds_min: [f32; 4],
    bounds_max: [f32; 4],
    heat_source: [f32; 4],
    grid_origin: [f32; 4],
}

pub struct GasSystem {
    pub air_range: ParticleRange,
    pub config: GasConfig,
    pub smoke_pos: wgpu::Buffer,
    #[allow(dead_code)]
    pub smoke_vel: wgpu::Buffer,
    pub smoke_age: wgpu::Buffer,
    pub smoke_alive: wgpu::Buffer,
    #[allow(dead_code)]
    pub air_temp: wgpu::Buffer,
    spawns_buf: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    cursor: u32,
    pending: Vec<[f32; 4]>,
    spawn_pipe: wgpu::ComputePipeline,
    spawn_bg: wgpu::BindGroup,
    heat_pipe: wgpu::ComputePipeline,
    heat_bg: wgpu::BindGroup,
    advect_pipe: wgpu::ComputePipeline,
    advect_bg0: wgpu::BindGroup,
    advect_bg1: wgpu::BindGroup,
}

impl GasSystem {
    pub fn new(
        particles: &ParticleSystem,
        grid: &HashGrid,
        air_range: ParticleRange,
        config: GasConfig,
    ) -> Self {
        let device = &particles.device;
        let cap = config.capacity.max(1) as u64;
        let rw = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let make = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage: rw,
                mapped_at_creation: false,
            })
        };

        let smoke_pos = make("gas.smoke_pos", cap * 16);
        let smoke_vel = make("gas.smoke_vel", cap * 16);
        let smoke_age = make("gas.smoke_age", cap * 4);
        let smoke_alive = make("gas.smoke_alive", cap * 4);
        let spawns_buf = make("gas.spawns", cap * 16);
        let air_temp = make("gas.air_temp", (air_range.count.max(1) as u64) * 4);
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gas.uniform"),
            size: std::mem::size_of::<GasUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gas.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/gas.wgsl").into()),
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

        // 1. Spawn
        let spawn_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas.spawn_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, false),
                s_ent(3, false), s_ent(4, false), s_ent(5, false),
            ],
        });
        let spawn_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas.spawn_bg"),
            layout: &spawn_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: spawns_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: smoke_pos.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: smoke_vel.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: smoke_age.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: smoke_alive.as_entire_binding() },
            ],
        });
        let spawn_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas.spawn_pl"),
            bind_group_layouts: &[Some(&spawn_bgl)],
            immediate_size: 0,
        });
        let spawn_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas.spawn"),
            layout: Some(&spawn_pl),
            module: &shader,
            entry_point: Some("spawn_tracers"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 2. Heat
        let heat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas.heat_bgl"),
            entries: &[u_ent(0), s_ent(1, true), s_ent(2, false), s_ent(3, false)],
        });
        let heat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas.heat_bg"),
            layout: &heat_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: air_temp.as_entire_binding() },
            ],
        });
        let heat_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas.heat_pl"),
            bind_group_layouts: &[Some(&heat_bgl)],
            immediate_size: 0,
        });
        let heat_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas.heat"),
            layout: Some(&heat_pl),
            module: &shader,
            entry_point: Some("update_air_heat"),
            compilation_options: Default::default(),
            cache: None,
        });

        // 3. Advect
        let adv_bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas.adv_bgl0"),
            entries: &[
                u_ent(0), s_ent(1, false), s_ent(2, false), s_ent(3, false),
                s_ent(4, false), s_ent(5, true), s_ent(6, true), s_ent(7, true),
            ],
        });
        let adv_bgl1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gas.adv_bgl1"),
            entries: &[s_ent(0, true), s_ent(1, true)],
        });
        let advect_bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas.adv_bg0"),
            layout: &adv_bgl0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: smoke_pos.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: smoke_vel.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: smoke_age.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: smoke_alive.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: grid.cell_starts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: grid.cell_ends.as_entire_binding() },
            ],
        });
        let advect_bg1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gas.adv_bg1"),
            layout: &adv_bgl1,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.velocities.as_entire_binding() },
            ],
        });
        let adv_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gas.adv_pl"),
            bind_group_layouts: &[Some(&adv_bgl0), Some(&adv_bgl1)],
            immediate_size: 0,
        });
        let advect_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gas.advect"),
            layout: Some(&adv_pl),
            module: &shader,
            entry_point: Some("advect_tracers"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            air_range,
            config,
            smoke_pos,
            smoke_vel,
            smoke_age,
            smoke_alive,
            air_temp,
            spawns_buf,
            uniform_buf,
            cursor: 0,
            pending: Vec::with_capacity(512),
            spawn_pipe,
            spawn_bg,
            heat_pipe,
            heat_bg,
            advect_pipe,
            advect_bg0,
            advect_bg1,
        }
    }

    pub fn emit(&mut self, pos: [f32; 3]) {
        if self.pending.len() < self.config.capacity as usize {
            self.pending.push([pos[0], pos[1], pos[2], 1.0]);
        }
    }

    pub fn encode_step(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        grid: &HashGrid,
        dt: f32,
    ) {
        let spawn_count = self.pending.len() as u32;
        if spawn_count > 0 {
            queue.write_buffer(&self.spawns_buf, 0, bytemuck::cast_slice(&self.pending));
        }
        let spawn_start = self.cursor;
        self.cursor = (self.cursor + spawn_count) % self.config.capacity.max(1);
        self.pending.clear();

        let u = GasUniform {
            tracer_capacity: self.config.capacity,
            spawn_start,
            spawn_count,
            air_start: self.air_range.start,
            air_count: self.air_range.count,
            table_size: grid.table_size,
            _pad0: 0,
            _pad1: 0,
            dt,
            lifetime: self.config.lifetime,
            cell_size: grid.cell_size,
            h: grid.cell_size,
            buoyancy: self.config.buoyancy,
            cooling: self.config.cooling,
            swirl: self.config.swirl,
            _pad2: 0.0,
            bounds_min: [
                self.config.bounds_min[0],
                self.config.bounds_min[1],
                self.config.bounds_min[2],
                0.0,
            ],
            bounds_max: [
                self.config.bounds_max[0],
                self.config.bounds_max[1],
                self.config.bounds_max[2],
                0.0,
            ],
            heat_source: [
                self.config.heat_center[0],
                self.config.heat_center[1],
                self.config.heat_center[2],
                self.config.heat_radius,
            ],
            grid_origin: [grid.origin[0], grid.origin[1], grid.origin[2], 0.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("gas.step"),
            timestamp_writes: None,
        });
        if spawn_count > 0 {
            pass.set_pipeline(&self.spawn_pipe);
            pass.set_bind_group(0, &self.spawn_bg, &[]);
            pass.dispatch_workgroups(spawn_count.div_ceil(64), 1, 1);
        }
        if self.air_range.count > 0 {
            pass.set_pipeline(&self.heat_pipe);
            pass.set_bind_group(0, &self.heat_bg, &[]);
            pass.dispatch_workgroups(self.air_range.count.div_ceil(64), 1, 1);
        }
        pass.set_pipeline(&self.advect_pipe);
        pass.set_bind_group(0, &self.advect_bg0, &[]);
        pass.set_bind_group(1, &self.advect_bg1, &[]);
        pass.dispatch_workgroups(self.config.capacity.div_ceil(64), 1, 1);
    }
}
