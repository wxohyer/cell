//! 布料系统（网格拓扑构建、XPBD 拉伸/弯曲/长距系绳、空气动力学、速度阻尼与 GPU 顶点更新）。

use bytemuck::{Pod, Zeroable};

use crate::sim::core::{
    accumulator::Accumulator,
    particles::{ParticleInit, ParticleRange, ParticleSystem},
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct DistConstraint {
    i: u32,
    j: u32,
    rest_len: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BendConstraint {
    i0: u32,
    i1: u32,
    i2: u32,
    i3: u32,
    rest_len: f32,
    _p0: f32,
    _p1: f32,
    _p2: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct TetherConstraint {
    particle: u32,
    anchor: u32,
    max_dist: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ClothUniform {
    offset: u32,
    particle_count: u32,
    dist_count: u32,
    bend_count: u32,
    tether_count: u32,
    tri_count: u32,
    grid_cols: u32,
    grid_rows: u32,
    dt: f32,
    stretch_compliance: f32,
    bend_compliance: f32,
    tether_compliance: f32,
    accum_scale: f32,
    drag_coeff: f32,
    lift_coeff: f32,
    damping: f32,
    wind: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct ClothGraph {
    pub cols: u32,
    pub rows: u32,
    pub positions: Vec<[f32; 3]>,
    pub inv_mass: Vec<f32>,
    pub indices: Vec<u32>,
    dist: Vec<DistConstraint>,
    bend: Vec<BendConstraint>,
    tethers: Vec<TetherConstraint>,
    triangles: Vec<[u32; 4]>,
}

impl ClothGraph {
    /// 构建规则矩形布料网格（支持垂直幕布、水平垂落与倾斜篷布）。
    pub fn from_grid<F>(
        cols: u32,
        rows: u32,
        area_density: f32,
        pinned: &[u32],
        stretch_tolerance: f32,
        mut pos_fn: F,
    ) -> Self
    where
        F: FnMut(u32, u32, f32, f32) -> [f32; 3],
    {
        let n = (cols * rows) as usize;
        let mut positions = Vec::with_capacity(n);
        for r in 0..rows {
            let v = r as f32 / (rows - 1).max(1) as f32;
            for c in 0..cols {
                let u = c as f32 / (cols - 1).max(1) as f32;
                positions.push(pos_fn(c, r, u, v));
            }
        }

        let mut indices = Vec::with_capacity(((cols - 1) * (rows - 1) * 6) as usize);
        let mut triangles = Vec::with_capacity(((cols - 1) * (rows - 1) * 2) as usize);
        let mut masses = vec![0.0f32; n];
        for r in 0..(rows - 1) {
            for c in 0..(cols - 1) {
                let a = r * cols + c;
                let b = a + 1;
                let d = a + cols;
                let e = d + 1;
                let tris = [[a, b, e], [a, e, d]];
                for [i0, i1, i2] in tris {
                    indices.extend_from_slice(&[i0, i1, i2]);
                    triangles.push([i0, i1, i2, 0]);
                    let p0 = positions[i0 as usize];
                    let p1 = positions[i1 as usize];
                    let p2 = positions[i2 as usize];
                    let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
                    let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
                    let cr = [
                        e1[1] * e2[2] - e1[2] * e2[1],
                        e1[2] * e2[0] - e1[0] * e2[2],
                        e1[0] * e2[1] - e1[1] * e2[0],
                    ];
                    let area = 0.5 * (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                    let m = (area * area_density) / 3.0;
                    masses[i0 as usize] += m;
                    masses[i1 as usize] += m;
                    masses[i2 as usize] += m;
                }
            }
        }

        let mut inv_mass: Vec<f32> = masses
            .iter()
            .map(|&m| if m > 1e-8 { 1.0 / m } else { 1.0 })
            .collect();
        for &pin in pinned {
            if (pin as usize) < n {
                inv_mass[pin as usize] = 0.0;
            }
        }

        let dist_between = |a: u32, b: u32| -> f32 {
            let pa = positions[a as usize];
            let pb = positions[b as usize];
            let dx = pa[0] - pb[0];
            let dy = pa[1] - pb[1];
            let dz = pa[2] - pb[2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        };

        // 结构边 + 剪切边
        let mut dist = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let i = r * cols + c;
                if c + 1 < cols {
                    let j = i + 1;
                    dist.push(DistConstraint { i, j, rest_len: dist_between(i, j), _pad: 0.0 });
                }
                if r + 1 < rows {
                    let j = i + cols;
                    dist.push(DistConstraint { i, j, rest_len: dist_between(i, j), _pad: 0.0 });
                }
                if c + 1 < cols && r + 1 < rows {
                    let j1 = i + cols + 1;
                    dist.push(DistConstraint { i, j: j1, rest_len: dist_between(i, j1), _pad: 0.0 });
                    let a2 = i + 1;
                    let b2 = i + cols;
                    dist.push(DistConstraint { i: a2, j: b2, rest_len: dist_between(a2, b2), _pad: 0.0 });
                }
            }
        }

        // 弯曲跨距约束（水平与垂直隔一点）
        let mut bend = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let i = r * cols + c;
                if c + 2 < cols {
                    let j = i + 2;
                    bend.push(BendConstraint {
                        i0: i + 1,
                        i1: i + 1,
                        i2: i,
                        i3: j,
                        rest_len: dist_between(i, j),
                        _p0: 0.0,
                        _p1: 0.0,
                        _p2: 0.0,
                    });
                }
                if r + 2 < rows {
                    let j = i + 2 * cols;
                    bend.push(BendConstraint {
                        i0: i + cols,
                        i1: i + cols,
                        i2: i,
                        i3: j,
                        rest_len: dist_between(i, j),
                        _p0: 0.0,
                        _p1: 0.0,
                        _p2: 0.0,
                    });
                }
            }
        }

        // 长距系绳（每个非固定粒子连接到最近的固定锚点）
        let mut tethers = Vec::new();
        if !pinned.is_empty() {
            for idx in 0..(n as u32) {
                if inv_mass[idx as usize] <= 0.0 {
                    continue;
                }
                let mut best_anchor = pinned[0];
                let mut best_d = f32::INFINITY;
                for &anchor in pinned {
                    let d = dist_between(idx, anchor);
                    if d < best_d {
                        best_d = d;
                        best_anchor = anchor;
                    }
                }
                tethers.push(TetherConstraint {
                    particle: idx,
                    anchor: best_anchor,
                    max_dist: best_d * (1.0 + stretch_tolerance.max(0.0)),
                    _pad: 0.0,
                });
            }
        }

        Self {
            cols,
            rows,
            positions,
            inv_mass,
            indices,
            dist,
            bend,
            tethers,
            triangles,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClothConfig {
    pub stretch_compliance: f32,
    pub bend_compliance: f32,
    pub tether_compliance: f32,
    pub wind: [f32; 3],
    pub drag: f32,
    pub lift: f32,
    pub damping: f32,
}

impl Default for ClothConfig {
    fn default() -> Self {
        Self {
            stretch_compliance: 1e-7,
            bend_compliance: 1e-5,
            tether_compliance: 0.0,
            wind: [0.0; 3],
            drag: 0.6125,
            lift: 0.3,
            damping: 0.0,
        }
    }
}

pub struct ClothSystem {
    pub range: ParticleRange,
    pub cols: u32,
    pub rows: u32,
    pub config: ClothConfig,
    dist_count: u32,
    bend_count: u32,
    tether_count: u32,
    tri_count: u32,
    uniform_buf: wgpu::Buffer,
    accum: Accumulator,
    accum_bg: wgpu::BindGroup,
    _dist_buf: wgpu::Buffer,
    _bend_buf: wgpu::Buffer,
    _tether_buf: wgpu::Buffer,
    _tri_buf: wgpu::Buffer,
    _vel_scratch: wgpu::Buffer,
    dist_pipe: wgpu::ComputePipeline,
    dist_bg: wgpu::BindGroup,
    bend_pipe: wgpu::ComputePipeline,
    bend_bg: wgpu::BindGroup,
    tether_pipe: wgpu::ComputePipeline,
    tether_bg: wgpu::BindGroup,
    aero_pipe: wgpu::ComputePipeline,
    aero_bg: wgpu::BindGroup,
    damp_pipe: wgpu::ComputePipeline,
    damp_bg: wgpu::BindGroup,
    copy_vel_pipe: wgpu::ComputePipeline,
    copy_vel_bg: wgpu::BindGroup,
    mesh_pipe: wgpu::ComputePipeline,
    mesh_bgl: wgpu::BindGroupLayout,
}

impl ClothSystem {
    pub fn new(
        particles: &mut ParticleSystem,
        queue: &wgpu::Queue,
        graph: &ClothGraph,
        offset: u32,
        config: ClothConfig,
    ) -> Self {
        let range = ParticleRange::new(offset, graph.positions.len() as u32);
        let init: Vec<ParticleInit> = graph
            .positions
            .iter()
            .zip(graph.inv_mass.iter())
            .map(|(&position, &inv_mass)| ParticleInit {
                position,
                velocity: [0.0; 3],
                inv_mass,
                collision_group: 99,
            })
            .collect();
        particles.upload_particles(queue, &init, offset);

        let device = &particles.device;
        let accum = Accumulator::new(device, particles.capacity, 10.0, "cloth.accum");
        let accum_bg = accum.create_bind_group(device, &particles.predicted_positions);

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloth.uniform"),
            size: std::mem::size_of::<ClothUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let make_init = |label: &str, bytes: &[u8]| {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len().max(32) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if !bytes.is_empty() {
                queue.write_buffer(&buf, 0, bytes);
            }
            buf
        };

        let dist_buf = make_init("cloth.dist", bytemuck::cast_slice(&graph.dist));
        let bend_buf = make_init("cloth.bend", bytemuck::cast_slice(&graph.bend));
        let tether_buf = make_init("cloth.tether", bytemuck::cast_slice(&graph.tethers));
        let tri_buf = make_init("cloth.tris", bytemuck::cast_slice(&graph.triangles));
        let vel_scratch = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloth.vel_scratch"),
            size: (particles.capacity as u64) * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cloth.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/cloth.wgsl").into()),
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

        // Dist & Bend share the same 5-binding layout
        let db_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloth.db_bgl"),
            entries: &[u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true), s_ent(4, false)],
        });
        let dist_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.dist_bg"),
            layout: &db_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: dist_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: accum.delta.as_entire_binding() },
            ],
        });
        let bend_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.bend_bg"),
            layout: &db_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: bend_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: accum.delta.as_entire_binding() },
            ],
        });
        let db_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloth.db_pl"),
            bind_group_layouts: &[Some(&db_bgl)],
            immediate_size: 0,
        });
        let dist_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.solve_distance"),
            layout: Some(&db_pl),
            module: &shader,
            entry_point: Some("solve_distance"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bend_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.solve_bending"),
            layout: Some(&db_pl),
            module: &shader,
            entry_point: Some("solve_bending"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Tether
        let t_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloth.tether_bgl"),
            entries: &[u_ent(0), s_ent(1, true), s_ent(2, false), s_ent(3, true)],
        });
        let tether_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.tether_bg"),
            layout: &t_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tether_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.inv_mass.as_entire_binding() },
            ],
        });
        let t_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloth.tether_pl"),
            bind_group_layouts: &[Some(&t_bgl)],
            immediate_size: 0,
        });
        let tether_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.solve_tethers"),
            layout: Some(&t_pl),
            module: &shader,
            entry_point: Some("solve_tethers"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Aero
        let a_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloth.aero_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true),
                s_ent(3, true), s_ent(4, true), s_ent(5, false),
            ],
        });
        let aero_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.aero_bg"),
            layout: &a_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tri_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: accum.delta.as_entire_binding() },
            ],
        });
        let a_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloth.aero_pl"),
            bind_group_layouts: &[Some(&a_bgl)],
            immediate_size: 0,
        });
        let aero_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.apply_aero"),
            layout: Some(&a_pl),
            module: &shader,
            entry_point: Some("apply_aero"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Damping
        let d_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloth.damp_bgl"),
            entries: &[u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, false)],
        });
        let damp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.damp_bg"),
            layout: &d_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: vel_scratch.as_entire_binding() },
            ],
        });
        let copy_vel_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.copy_vel_bg"),
            layout: &d_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: vel_scratch.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.velocities.as_entire_binding() },
            ],
        });
        let d_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloth.damp_pl"),
            bind_group_layouts: &[Some(&d_bgl)],
            immediate_size: 0,
        });
        let damp_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.damp_velocity"),
            layout: Some(&d_pl),
            module: &shader,
            entry_point: Some("damp_velocity"),
            compilation_options: Default::default(),
            cache: None,
        });
        let copy_vel_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.copy_damped_vel"),
            layout: Some(&d_pl),
            module: &shader,
            entry_point: Some("copy_damped_vel"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Mesh vertex update
        let mesh_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloth.mesh_bgl"),
            entries: &[u_ent(0), s_ent(1, true), s_ent(2, false)],
        });
        let mesh_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloth.mesh_pl"),
            bind_group_layouts: &[Some(&mesh_bgl)],
            immediate_size: 0,
        });
        let mesh_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth.update_mesh"),
            layout: Some(&mesh_pl),
            module: &shader,
            entry_point: Some("update_cloth_mesh"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            range,
            cols: graph.cols,
            rows: graph.rows,
            config,
            dist_count: graph.dist.len() as u32,
            bend_count: graph.bend.len() as u32,
            tether_count: graph.tethers.len() as u32,
            tri_count: graph.triangles.len() as u32,
            uniform_buf,
            accum,
            accum_bg,
            _dist_buf: dist_buf,
            _bend_buf: bend_buf,
            _tether_buf: tether_buf,
            _tri_buf: tri_buf,
            _vel_scratch: vel_scratch,
            dist_pipe,
            dist_bg,
            bend_pipe,
            bend_bg,
            tether_pipe,
            tether_bg,
            aero_pipe,
            aero_bg,
            damp_pipe,
            damp_bg,
            copy_vel_pipe,
            copy_vel_bg,
            mesh_pipe,
            mesh_bgl,
        }
    }

    pub fn create_mesh_update_bind_group(
        &self,
        device: &wgpu::Device,
        particles: &ParticleSystem,
        vertex_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth.mesh_update_bg"),
            layout: &self.mesh_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: vertex_buf.as_entire_binding() },
            ],
        })
    }

    pub fn upload_uniform(&self, queue: &wgpu::Queue, dt: f32) {
        let u = ClothUniform {
            offset: self.range.start,
            particle_count: self.range.count,
            dist_count: self.dist_count,
            bend_count: self.bend_count,
            tether_count: self.tether_count,
            tri_count: self.tri_count,
            grid_cols: self.cols,
            grid_rows: self.rows,
            dt,
            stretch_compliance: self.config.stretch_compliance,
            bend_compliance: self.config.bend_compliance,
            tether_compliance: self.config.tether_compliance,
            accum_scale: self.accum.scale,
            drag_coeff: self.config.drag,
            lift_coeff: self.config.lift,
            damping: self.config.damping,
            wind: [self.config.wind[0], self.config.wind[1], self.config.wind[2], 0.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
    }

    pub fn encode_pre_solve(&self, encoder: &mut wgpu::CommandEncoder, queue: &wgpu::Queue) {
        if self.tri_count == 0 {
            return;
        }
        self.accum.encode_reset(encoder, queue, &self.accum_bg, false);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cloth.aero"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.aero_pipe);
            pass.set_bind_group(0, &self.aero_bg, &[]);
            pass.dispatch_workgroups(self.tri_count.div_ceil(64), 1, 1);
        }
        self.accum.encode_apply(encoder, queue, &self.accum_bg, self.range, 1.0);
    }

    pub fn encode_solve_iteration(&self, encoder: &mut wgpu::CommandEncoder, queue: &wgpu::Queue) {
        self.accum.encode_reset(encoder, queue, &self.accum_bg, false);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cloth.constraints"),
                timestamp_writes: None,
            });
            if self.dist_count > 0 {
                pass.set_pipeline(&self.dist_pipe);
                pass.set_bind_group(0, &self.dist_bg, &[]);
                pass.dispatch_workgroups(self.dist_count.div_ceil(64), 1, 1);
            }
            if self.bend_count > 0 {
                pass.set_pipeline(&self.bend_pipe);
                pass.set_bind_group(0, &self.bend_bg, &[]);
                pass.dispatch_workgroups(self.bend_count.div_ceil(64), 1, 1);
            }
        }
        self.accum.encode_apply(encoder, queue, &self.accum_bg, self.range, 1.0);

        if self.tether_count > 0 {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cloth.tethers"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.tether_pipe);
            pass.set_bind_group(0, &self.tether_bg, &[]);
            pass.dispatch_workgroups(self.tether_count.div_ceil(64), 1, 1);
        }
    }

    pub fn encode_post_solve(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.config.damping <= 0.0 {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cloth.damping"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.damp_pipe);
        pass.set_bind_group(0, &self.damp_bg, &[]);
        pass.dispatch_workgroups(self.range.count.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.copy_vel_pipe);
        pass.set_bind_group(0, &self.copy_vel_bg, &[]);
        pass.dispatch_workgroups(self.range.count.div_ceil(64), 1, 1);
    }

    pub fn encode_update_mesh(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mesh_bg: &wgpu::BindGroup,
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cloth.update_mesh"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.mesh_pipe);
        pass.set_bind_group(0, mesh_bg, &[]);
        pass.dispatch_workgroups(self.range.count.div_ceil(64), 1, 1);
    }
}
