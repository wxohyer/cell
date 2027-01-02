//! XPBD 积分器与图元碰撞体集（Plane / Sphere / OBB Box / Capsule）。

use bytemuck::{Pod, Zeroable};

use crate::sim::core::particles::ParticleSystem;

pub const MAX_COLLIDERS: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct StepUniform {
    pub count: u32,
    pub collider_count: u32,
    pub dt: f32,
    pub particle_radius: f32,
    pub gravity: [f32; 4],            // xyz=gravity, w=radial_strength
    pub radial_center: [f32; 4],      // xyz=center, w=swirl_strength
    pub container_min: [f32; 4],      // xyz=min, w=enabled
    pub container_max: [f32; 4],      // xyz=max, w=closed_top
    pub container_friction: [f32; 4], // x=friction, y=damping, z=max_speed, w=0
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PrimitiveCollider {
    pub kind_and_pad: [u32; 4],
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub quat: [f32; 4],
    pub vel_and_fric: [f32; 4],
    pub ang_vel: [f32; 4],
}

impl PrimitiveCollider {
    #[allow(dead_code)]
    pub fn plane(normal: [f32; 3], offset: f32, friction: f32) -> Self {
        Self {
            kind_and_pad: [0, 0, 0, 0],
            p0: [normal[0], normal[1], normal[2], offset],
            p1: [0.0; 4],
            quat: [0.0, 0.0, 0.0, 1.0],
            vel_and_fric: [0.0, 0.0, 0.0, friction],
            ang_vel: [0.0; 4],
        }
    }

    pub fn sphere(center: [f32; 3], radius: f32, friction: f32) -> Self {
        Self {
            kind_and_pad: [1, 0, 0, 0],
            p0: [center[0], center[1], center[2], radius],
            p1: [0.0; 4],
            quat: [0.0, 0.0, 0.0, 1.0],
            vel_and_fric: [0.0, 0.0, 0.0, friction],
            ang_vel: [0.0; 4],
        }
    }

    pub fn obb(center: [f32; 3], half_extents: [f32; 3], quat: [f32; 4], friction: f32) -> Self {
        Self {
            kind_and_pad: [2, 0, 0, 0],
            p0: [center[0], center[1], center[2], 0.0],
            p1: [half_extents[0], half_extents[1], half_extents[2], 0.0],
            quat,
            vel_and_fric: [0.0, 0.0, 0.0, friction],
            ang_vel: [0.0; 4],
        }
    }

    #[allow(dead_code)]
    pub fn capsule(a: [f32; 3], b: [f32; 3], radius: f32, friction: f32) -> Self {
        Self {
            kind_and_pad: [3, 0, 0, 0],
            p0: [a[0], a[1], a[2], radius],
            p1: [b[0], b[1], b[2], 0.0],
            quat: [0.0, 0.0, 0.0, 1.0],
            vel_and_fric: [0.0, 0.0, 0.0, friction],
            ang_vel: [0.0; 4],
        }
    }
}

pub struct IntegratorAndColliders {
    pub capacity: u32,
    pub uniform_buf: wgpu::Buffer,
    pub collider_buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
    predict_pipeline: wgpu::ComputePipeline,
    collide_pipeline: wgpu::ComputePipeline,
    advect_pipeline: wgpu::ComputePipeline,
}

impl IntegratorAndColliders {
    pub fn new(particles: &ParticleSystem) -> Self {
        let device = &particles.device;
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("integrate.uniform"),
            size: std::mem::size_of::<StepUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let collider_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("integrate.colliders"),
            size: (MAX_COLLIDERS * std::mem::size_of::<PrimitiveCollider>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("integrate.bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("integrate.bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: collider_buf.as_entire_binding() },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("integrate.shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../shaders/integrate_collide.wgsl").into(),
            ),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("integrate.pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let make_pipe = |entry: &str, label: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            capacity: particles.capacity,
            uniform_buf,
            collider_buf,
            bg,
            predict_pipeline: make_pipe("predict", "integrate.predict"),
            collide_pipeline: make_pipe("solve_colliders", "integrate.collide"),
            advect_pipeline: make_pipe("advect", "integrate.advect"),
        }
    }

    pub fn upload(&self, queue: &wgpu::Queue, step: &StepUniform, colliders: &[PrimitiveCollider]) {
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(step));
        if !colliders.is_empty() {
            let n = colliders.len().min(MAX_COLLIDERS);
            queue.write_buffer(&self.collider_buf, 0, bytemuck::cast_slice(&colliders[..n]));
        }
    }

    pub fn encode_predict(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("integrate.predict"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.predict_pipeline);
        pass.set_bind_group(0, &self.bg, &[]);
        pass.dispatch_workgroups(self.capacity.div_ceil(64), 1, 1);
    }

    pub fn encode_colliders(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("integrate.collide"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.collide_pipeline);
        pass.set_bind_group(0, &self.bg, &[]);
        pass.dispatch_workgroups(self.capacity.div_ceil(64), 1, 1);
    }

    pub fn encode_advect(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("integrate.advect"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.advect_pipeline);
        pass.set_bind_group(0, &self.bg, &[]);
        pass.dispatch_workgroups(self.capacity.div_ceil(64), 1, 1);
    }
}
