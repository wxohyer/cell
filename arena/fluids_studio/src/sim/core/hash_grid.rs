//! Morton 空间哈希网格与列主序槽位邻居表（对应 core/hashGrid/HashGrid.ts & neighborList.ts）。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::sim::core::particles::{ParticleRange, ParticleSystem};

pub const MAX_NEIGHBORS: u32 = 64;
const BLOCK_SIZE: u32 = 256;
const MAX_TABLE_SIZE: u32 = 1 << 20; // 1,048,576

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GridParams {
    capacity: u32,
    table_size: u32,
    table_mask: u32,
    num_blocks: u32,
    inv_cell_size: f32,
    radius_sq: f32,
    range_start: u32,
    range_count: u32,
    origin: [f32; 4],
}

pub struct HashGrid {
    pub capacity: u32,
    pub table_size: u32,
    pub cell_size: f32,
    pub origin: [f32; 3],
    #[allow(dead_code)]
    pub cell_counts: wgpu::Buffer,
    pub cell_starts: wgpu::Buffer,
    pub cell_ends: wgpu::Buffer,
    #[allow(dead_code)]
    pub block_sums: wgpu::Buffer,
    #[allow(dead_code)]
    pub particle_cell: wgpu::Buffer,
    #[allow(dead_code)]
    pub particle_rank: wgpu::Buffer,
    pub sorted_indices: wgpu::Buffer,
    #[allow(dead_code)]
    pub slot_of: wgpu::Buffer,
    pub sorted_predicted_positions: wgpu::Buffer,
    #[allow(dead_code)]
    pub overflow_flag: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    clear_pipeline: wgpu::ComputePipeline,
    hist_pipeline: wgpu::ComputePipeline,
    block_scan_pipeline: wgpu::ComputePipeline,
    block_sum_scan_pipeline: wgpu::ComputePipeline,
    finalize_pipeline: wgpu::ComputePipeline,
    scatter_pipeline: wgpu::ComputePipeline,
    hist_bg: wgpu::BindGroup,
    scan_bg: wgpu::BindGroup,
    scatter_bg: wgpu::BindGroup,
    // NeighborList 共享 shader 与 layout
    nl_bgl: wgpu::BindGroupLayout,
    nl_reset_pipeline: wgpu::ComputePipeline,
    nl_build_pipeline: wgpu::ComputePipeline,
}

impl HashGrid {
    pub fn new(particles: &ParticleSystem, cell_size: f32, origin: [f32; 3]) -> Self {
        let device = &particles.device;
        let cap = particles.capacity.max(1);
        let table_size = (cap * 2).next_power_of_two().clamp(BLOCK_SIZE, MAX_TABLE_SIZE);
        let num_blocks = table_size.div_ceil(BLOCK_SIZE);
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

        let cell_counts = make("hash_grid.cell_counts", (table_size as u64) * 4);
        let cell_starts = make("hash_grid.cell_starts", (table_size as u64) * 4);
        let cell_ends = make("hash_grid.cell_ends", (table_size as u64) * 4);
        let block_sums = make("hash_grid.block_sums", (num_blocks.max(1) as u64) * 4);
        let particle_cell = make("hash_grid.particle_cell", (cap as u64) * 4);
        let particle_rank = make("hash_grid.particle_rank", (cap as u64) * 4);
        let sorted_indices = make("hash_grid.sorted_indices", (cap as u64) * 4);
        let slot_of = make("hash_grid.slot_of", (cap as u64) * 4);
        let sorted_predicted_positions =
            make("hash_grid.sorted_predicted_positions", (cap as u64) * 16);
        let overflow_flag = make("hash_grid.overflow_flag", 4);

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hash_grid.uniform"),
            size: std::mem::size_of::<GridParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hash_grid.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/hash_grid.wgsl").into()),
        });

        let uniform_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage_entry = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };

        // Pass 0 & 1: clear + histogram
        let hist_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hash_grid.hist_bgl"),
            entries: &[
                uniform_entry(0),
                storage_entry(1, true),
                storage_entry(2, false),
                storage_entry(3, false),
                storage_entry(4, false),
                storage_entry(5, false),
            ],
        });
        let hist_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hash_grid.hist_bg"),
            layout: &hist_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: cell_counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particle_cell.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: particle_rank.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: overflow_flag.as_entire_binding() },
            ],
        });
        let hist_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hash_grid.hist_pl"),
            bind_group_layouts: &[Some(&hist_bgl)],
            immediate_size: 0,
        });
        let clear_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("hash_grid.clear"),
            layout: Some(&hist_pl),
            module: &shader,
            entry_point: Some("clear_counts"),
            compilation_options: Default::default(),
            cache: None,
        });
        let hist_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("hash_grid.histogram"),
            layout: Some(&hist_pl),
            module: &shader,
            entry_point: Some("histogram"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 2, 3, 4: Blelloch scan
        let scan_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hash_grid.scan_bgl"),
            entries: &[
                uniform_entry(0),
                storage_entry(1, true),
                storage_entry(2, false),
                storage_entry(3, false),
                storage_entry(4, false),
            ],
        });
        let scan_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hash_grid.scan_bg"),
            layout: &scan_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: cell_counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: cell_starts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: cell_ends.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: block_sums.as_entire_binding() },
            ],
        });
        let scan_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hash_grid.scan_pl"),
            bind_group_layouts: &[Some(&scan_bgl)],
            immediate_size: 0,
        });
        let block_scan_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("hash_grid.block_scan"),
            layout: Some(&scan_pl),
            module: &shader,
            entry_point: Some("block_scan"),
            compilation_options: Default::default(),
            cache: None,
        });
        let block_sum_scan_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("hash_grid.scan_block_sums"),
                layout: Some(&scan_pl),
                module: &shader,
                entry_point: Some("scan_block_sums"),
                compilation_options: Default::default(),
                cache: None,
            });
        let finalize_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("hash_grid.finalize_ranges"),
            layout: Some(&scan_pl),
            module: &shader,
            entry_point: Some("finalize_ranges"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 5: Scatter
        let scatter_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hash_grid.scatter_bgl"),
            entries: &[
                uniform_entry(0),
                storage_entry(1, true),
                storage_entry(2, true),
                storage_entry(3, true),
                storage_entry(4, true),
                storage_entry(5, false),
                storage_entry(6, false),
                storage_entry(7, false),
            ],
        });
        let scatter_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hash_grid.scatter_bg"),
            layout: &scatter_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particle_cell.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particle_rank.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: cell_starts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: slot_of.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: sorted_predicted_positions.as_entire_binding() },
            ],
        });
        let scatter_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hash_grid.scatter_pl"),
            bind_group_layouts: &[Some(&scatter_bgl)],
            immediate_size: 0,
        });
        let scatter_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("hash_grid.scatter"),
            layout: Some(&scatter_pl),
            module: &shader,
            entry_point: Some("scatter"),
            compilation_options: Default::default(),
            cache: None,
        });

        // NeighborList pipelines
        let nl_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neighbor_list.bgl"),
            entries: &[
                uniform_entry(0),
                storage_entry(1, true),
                storage_entry(2, true),
                storage_entry(3, true),
                storage_entry(4, true),
                storage_entry(5, false),
                storage_entry(6, false),
                storage_entry(7, false),
            ],
        });
        let nl_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("neighbor_list.pl"),
            bind_group_layouts: &[Some(&nl_bgl)],
            immediate_size: 0,
        });
        let nl_reset_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("neighbor_list.reset"),
            layout: Some(&nl_pl),
            module: &shader,
            entry_point: Some("reset_nl_overflow"),
            compilation_options: Default::default(),
            cache: None,
        });
        let nl_build_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("neighbor_list.build"),
            layout: Some(&nl_pl),
            module: &shader,
            entry_point: Some("build_neighbor_list"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            capacity: cap,
            table_size,
            cell_size: cell_size.max(1e-4),
            origin,
            cell_counts,
            cell_starts,
            cell_ends,
            block_sums,
            particle_cell,
            particle_rank,
            sorted_indices,
            slot_of,
            sorted_predicted_positions,
            overflow_flag,
            uniform_buf,
            clear_pipeline,
            hist_pipeline,
            block_scan_pipeline,
            block_sum_scan_pipeline,
            finalize_pipeline,
            scatter_pipeline,
            hist_bg,
            scan_bg,
            scatter_bg,
            nl_bgl,
            nl_reset_pipeline,
            nl_build_pipeline,
        }
    }

    pub fn upload_uniform(&self, queue: &wgpu::Queue) {
        let u = GridParams {
            capacity: self.capacity,
            table_size: self.table_size,
            table_mask: self.table_size - 1,
            num_blocks: self.table_size.div_ceil(BLOCK_SIZE),
            inv_cell_size: 1.0 / self.cell_size,
            radius_sq: self.cell_size * self.cell_size,
            range_start: 0,
            range_count: self.capacity,
            origin: [self.origin[0], self.origin[1], self.origin[2], 0.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
    }

    pub fn encode_rebuild(&self, encoder: &mut wgpu::CommandEncoder) {
        let num_blocks = self.table_size.div_ceil(BLOCK_SIZE);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("hash_grid.rebuild"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.clear_pipeline);
        pass.set_bind_group(0, &self.hist_bg, &[]);
        pass.dispatch_workgroups(self.table_size.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.hist_pipeline);
        pass.set_bind_group(0, &self.hist_bg, &[]);
        pass.dispatch_workgroups(self.capacity.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.block_scan_pipeline);
        pass.set_bind_group(0, &self.scan_bg, &[]);
        pass.dispatch_workgroups(num_blocks, 1, 1);

        pass.set_pipeline(&self.block_sum_scan_pipeline);
        pass.set_bind_group(0, &self.scan_bg, &[]);
        pass.dispatch_workgroups(1, 1, 1);

        pass.set_pipeline(&self.finalize_pipeline);
        pass.set_bind_group(0, &self.scan_bg, &[]);
        pass.dispatch_workgroups(num_blocks, 1, 1);

        pass.set_pipeline(&self.scatter_pipeline);
        pass.set_bind_group(0, &self.scatter_bg, &[]);
        pass.dispatch_workgroups(self.capacity.div_ceil(64), 1, 1);
    }

    pub fn create_neighbor_list(
        &self,
        device: &Arc<wgpu::Device>,
        range: ParticleRange,
        radius: f32,
    ) -> NeighborList {
        let cap = self.capacity;
        let rw = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let indices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neighbor_list.indices"),
            size: (cap as u64) * (MAX_NEIGHBORS as u64) * 4,
            usage: rw,
            mapped_at_creation: false,
        });
        let counts = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neighbor_list.counts"),
            size: (cap as u64) * 4,
            usage: rw,
            mapped_at_creation: false,
        });
        let overflow_flag = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neighbor_list.overflow"),
            size: 4,
            usage: rw,
            mapped_at_creation: false,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neighbor_list.uniform"),
            size: std::mem::size_of::<GridParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neighbor_list.bg"),
            layout: &self.nl_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.sorted_predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.cell_starts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: self.cell_ends.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: overflow_flag.as_entire_binding() },
            ],
        });
        NeighborList {
            capacity: cap,
            range,
            radius,
            indices,
            counts,
            overflow_flag,
            uniform_buf,
            bg,
        }
    }

    pub fn upload_neighbor_uniform(&self, queue: &wgpu::Queue, nl: &NeighborList) {
        let u = GridParams {
            capacity: self.capacity,
            table_size: self.table_size,
            table_mask: self.table_size - 1,
            num_blocks: self.table_size.div_ceil(BLOCK_SIZE),
            inv_cell_size: 1.0 / self.cell_size,
            radius_sq: nl.radius * nl.radius,
            range_start: nl.range.start,
            range_count: nl.range.count,
            origin: [self.origin[0], self.origin[1], self.origin[2], 0.0],
        };
        queue.write_buffer(&nl.uniform_buf, 0, bytemuck::bytes_of(&u));
    }

    pub fn encode_build_neighbors(&self, encoder: &mut wgpu::CommandEncoder, nl: &NeighborList) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("neighbor_list.build"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.nl_reset_pipeline);
        pass.set_bind_group(0, &nl.bg, &[]);
        pass.dispatch_workgroups(1, 1, 1);

        pass.set_pipeline(&self.nl_build_pipeline);
        pass.set_bind_group(0, &nl.bg, &[]);
        pass.dispatch_workgroups(self.capacity.div_ceil(64), 1, 1);
    }
}

pub struct NeighborList {
    #[allow(dead_code)]
    pub capacity: u32,
    pub range: ParticleRange,
    pub radius: f32,
    pub indices: wgpu::Buffer,
    pub counts: wgpu::Buffer,
    #[allow(dead_code)]
    pub overflow_flag: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}
