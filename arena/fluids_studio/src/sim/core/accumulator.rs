//! 定点原子累加器（对应 threejs-particle-fluids 的 core/accumulator.ts）。
//! 保证并行散射加法严格满足交换律和结合律，提供确定性结果与饱和溢出检测。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::sim::core::particles::ParticleRange;

pub const HEADROOM: f32 = (1u32 << 30) as f32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct AccumUniform {
    count: u32,
    start: u32,
    inv_scale: f32,
    apply_scale: f32,
    headroom: f32,
    reset_overflow: u32,
    _pad0: u32,
    _pad1: u32,
}

pub struct Accumulator {
    pub capacity: u32,
    pub scale: f32,
    pub delta: wgpu::Buffer,
    pub overflow_flag: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    reset_pipeline: wgpu::ComputePipeline,
    apply_pipeline: wgpu::ComputePipeline,
}

impl Accumulator {
    pub fn new(device: &Arc<wgpu::Device>, capacity: u32, max_magnitude: f32, label: &str) -> Self {
        let cap = capacity.max(1);
        let scale = (HEADROOM / max_magnitude.max(1e-4)).floor();
        let storage_rw = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let delta = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(&format!("{label}.delta")),
            size: (cap as u64) * 3 * 4,
            usage: storage_rw,
            mapped_at_creation: false,
        });
        let overflow_flag = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(&format!("{label}.overflow")),
            size: 4,
            usage: storage_rw,
            mapped_at_creation: false,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(&format!("{label}.uniform")),
            size: std::mem::size_of::<AccumUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("accumulator.bgl"),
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
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("accumulator.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/accumulator.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("accumulator.pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let reset_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("accumulator.reset"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("reset"),
            compilation_options: Default::default(),
            cache: None,
        });
        let apply_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("accumulator.apply"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("apply"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            capacity: cap,
            scale,
            delta,
            overflow_flag,
            uniform_buf,
            bgl,
            reset_pipeline,
            apply_pipeline,
        }
    }

    pub fn create_bind_group(
        &self,
        device: &wgpu::Device,
        target: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("accumulator.bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.delta.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.overflow_flag.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: target.as_entire_binding(),
                },
            ],
        })
    }

    pub fn encode_reset(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        bg: &wgpu::BindGroup,
        reset_overflow: bool,
    ) {
        let u = AccumUniform {
            count: self.capacity,
            start: 0,
            inv_scale: 1.0 / self.scale,
            apply_scale: 1.0,
            headroom: HEADROOM,
            reset_overflow: u32::from(reset_overflow),
            _pad0: 0,
            _pad1: 0,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("accumulator.reset"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.reset_pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups((self.capacity * 3).div_ceil(64), 1, 1);
    }

    pub fn encode_apply(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        bg: &wgpu::BindGroup,
        range: ParticleRange,
        apply_scale: f32,
    ) {
        if range.is_empty() {
            return;
        }
        let u = AccumUniform {
            count: range.count,
            start: range.start,
            inv_scale: 1.0 / self.scale,
            apply_scale,
            headroom: HEADROOM,
            reset_overflow: 0,
            _pad0: 0,
            _pad1: 0,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("accumulator.apply"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.apply_pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups(range.count.div_ceil(64), 1, 1);
    }
}
