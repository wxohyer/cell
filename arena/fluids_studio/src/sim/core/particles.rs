//! 统一粒子存储池（液体、软体、布料、气体共享同一个 ParticleSystem 与全局 particleRadius）。

use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParticleRange {
    pub start: u32,
    pub count: u32,
}

impl ParticleRange {
    pub const fn new(start: u32, count: u32) -> Self {
        Self { start, count }
    }

    pub const fn end(self) -> u32 {
        self.start + self.count
    }

    pub const fn is_empty(self) -> bool {
        self.count == 0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ParticleInit {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub inv_mass: f32,
    pub collision_group: u32,
}

impl Default for ParticleInit {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            velocity: [0.0; 3],
            inv_mass: 1.0,
            collision_group: 0,
        }
    }
}

pub struct ParticleSystem {
    pub device: Arc<wgpu::Device>,
    pub capacity: u32,
    pub particle_radius: f32,
    pub positions: wgpu::Buffer,
    pub predicted_positions: wgpu::Buffer,
    pub velocities: wgpu::Buffer,
    pub inv_mass: wgpu::Buffer,
    pub collision_group: wgpu::Buffer,
    pub boundary_volume: wgpu::Buffer,
    pub rotations: wgpu::Buffer,
    pub predicted_rotations: wgpu::Buffer,
    pub angular_velocities: wgpu::Buffer,
    // CPU 镜像用于初始化、软体静息态计算与诊断。
    pub host_positions: Vec<[f32; 4]>,
    pub host_inv_mass: Vec<f32>,
    pub host_collision_group: Vec<u32>,
}

impl ParticleSystem {
    pub fn new(device: Arc<wgpu::Device>, capacity: u32, particle_radius: f32) -> Self {
        let cap = capacity.max(1) as usize;
        let vec4_bytes = (cap * 16) as u64;
        let scalar_bytes = (cap * 4) as u64;
        let storage_rw = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;

        let make = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: storage_rw,
                mapped_at_creation: false,
            })
        };

        let positions = make("particles.positions", vec4_bytes);
        let predicted_positions = make("particles.predicted_positions", vec4_bytes);
        let velocities = make("particles.velocities", vec4_bytes);
        let inv_mass = make("particles.inv_mass", scalar_bytes);
        let collision_group = make("particles.collision_group", scalar_bytes);
        let boundary_volume = make("particles.boundary_volume", scalar_bytes);
        let rotations = make("particles.rotations", vec4_bytes);
        let predicted_rotations = make("particles.predicted_rotations", vec4_bytes);
        let angular_velocities = make("particles.angular_velocities", vec4_bytes);

        Self {
            device,
            capacity: capacity.max(1),
            particle_radius,
            positions,
            predicted_positions,
            velocities,
            inv_mass,
            collision_group,
            boundary_volume,
            rotations,
            predicted_rotations,
            angular_velocities,
            host_positions: vec![[0.0, 0.0, 0.0, 1.0]; cap],
            host_inv_mass: vec![0.0; cap],
            host_collision_group: vec![0; cap],
        }
    }

    pub fn upload_particles(
        &mut self,
        queue: &wgpu::Queue,
        items: &[ParticleInit],
        start: u32,
    ) {
        if items.is_empty() {
            return;
        }
        let s = start as usize;
        assert!(
            s + items.len() <= self.capacity as usize,
            "upload_particles out of bounds: {} + {} > {}",
            s,
            items.len(),
            self.capacity
        );
        let mut pos_data = Vec::with_capacity(items.len());
        let mut vel_data = Vec::with_capacity(items.len());
        let mut im_data = Vec::with_capacity(items.len());
        let mut grp_data = Vec::with_capacity(items.len());
        let mut rot_data = Vec::with_capacity(items.len());
        let mut zero_v4 = Vec::with_capacity(items.len());
        let mut zero_f32 = Vec::with_capacity(items.len());

        for (k, item) in items.iter().enumerate() {
            let p4 = [item.position[0], item.position[1], item.position[2], 1.0];
            let v4 = [item.velocity[0], item.velocity[1], item.velocity[2], 0.0];
            self.host_positions[s + k] = p4;
            self.host_inv_mass[s + k] = item.inv_mass;
            self.host_collision_group[s + k] = item.collision_group;
            pos_data.push(p4);
            vel_data.push(v4);
            im_data.push(item.inv_mass);
            grp_data.push(item.collision_group);
            rot_data.push([0.0f32, 0.0, 0.0, 1.0]);
            zero_v4.push([0.0f32; 4]);
            zero_f32.push(0.0f32);
        }

        let off_v4 = (s * 16) as u64;
        let off_s = (s * 4) as u64;
        queue.write_buffer(&self.positions, off_v4, bytemuck::cast_slice(&pos_data));
        queue.write_buffer(
            &self.predicted_positions,
            off_v4,
            bytemuck::cast_slice(&pos_data),
        );
        queue.write_buffer(&self.velocities, off_v4, bytemuck::cast_slice(&vel_data));
        queue.write_buffer(&self.inv_mass, off_s, bytemuck::cast_slice(&im_data));
        queue.write_buffer(
            &self.collision_group,
            off_s,
            bytemuck::cast_slice(&grp_data),
        );
        queue.write_buffer(
            &self.boundary_volume,
            off_s,
            bytemuck::cast_slice(&zero_f32),
        );
        queue.write_buffer(&self.rotations, off_v4, bytemuck::cast_slice(&rot_data));
        queue.write_buffer(
            &self.predicted_rotations,
            off_v4,
            bytemuck::cast_slice(&rot_data),
        );
        queue.write_buffer(
            &self.angular_velocities,
            off_v4,
            bytemuck::cast_slice(&zero_v4),
        );
    }

    pub fn set_collision_group(
        &mut self,
        queue: &wgpu::Queue,
        range: ParticleRange,
        group: u32,
    ) {
        if range.is_empty() {
            return;
        }
        let s = range.start as usize;
        let e = range.end() as usize;
        for slot in &mut self.host_collision_group[s..e] {
            *slot = group;
        }
        queue.write_buffer(
            &self.collision_group,
            (s * 4) as u64,
            bytemuck::cast_slice(&self.host_collision_group[s..e]),
        );
    }
}
