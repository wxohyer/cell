//! 软体系统（体素化、全局/局部形状匹配、粒子间接触与 Akinci 液固双向边界体积）。

use std::collections::HashMap;
use std::f32::consts::PI;

use bytemuck::{Pod, Zeroable};

use crate::sim::core::{
    hash_grid::{HashGrid, NeighborList},
    particles::{ParticleRange, ParticleSystem},
};
use crate::sim::sdf::{TriMesh, ray_x_intersects_triangle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeMatchingMode {
    Global,
    Local,
}

#[derive(Clone, Debug)]
pub struct VoxelShape {
    pub positions: Vec<[f32; 3]>,
    pub surface_count: usize,
    pub edges: Vec<[u32; 2]>,
}

/// 将封闭三角网格体素化为粒子云（表面粒子在前，便于直接作为流体边界切片）。
pub fn voxelize_mesh(mesh: &TriMesh, particle_radius: f32) -> VoxelShape {
    let spacing = (2.0 * particle_radius).max(1e-4);
    let (bmin, bmax) = mesh.bounds();
    let nx = (((bmax[0] - bmin[0]) / spacing).ceil() as i32).clamp(1, 64);
    let ny = (((bmax[1] - bmin[1]) / spacing).ceil() as i32).clamp(1, 64);
    let nz = (((bmax[2] - bmin[2]) / spacing).ceil() as i32).clamp(1, 64);

    let tris: Vec<([f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3])> = mesh
        .indices
        .chunks_exact(3)
        .map(|tri| {
            let a = mesh.positions[tri[0] as usize];
            let b = mesh.positions[tri[1] as usize];
            let c = mesh.positions[tri[2] as usize];
            let tmin = [
                a[0].min(b[0]).min(c[0]),
                a[1].min(b[1]).min(c[1]),
                a[2].min(b[2]).min(c[2]),
            ];
            let tmax = [
                a[0].max(b[0]).max(c[0]),
                a[1].max(b[1]).max(c[1]),
                a[2].max(b[2]).max(c[2]),
            ];
            (a, b, c, tmin, tmax)
        })
        .collect();

    let mut occupied: HashMap<(i32, i32, i32), [f32; 3]> = HashMap::new();
    for iz in 0..nz {
        let pz = bmin[2] + (iz as f32 + 0.5) * spacing;
        for iy in 0..ny {
            let py = bmin[1] + (iy as f32 + 0.5) * spacing;
            let ry = py + 1.37e-5;
            let rz = pz + 2.11e-5;
            for ix in 0..nx {
                let px = bmin[0] + (ix as f32 + 0.5) * spacing;
                let mut hits = 0u32;
                for &(a, b, c, tmin, tmax) in &tris {
                    if ry >= tmin[1]
                        && ry <= tmax[1]
                        && rz >= tmin[2]
                        && rz <= tmax[2]
                        && tmax[0] >= px
                        && ray_x_intersects_triangle([px, ry, rz], a, b, c)
                    {
                        hits += 1;
                    }
                }
                if hits % 2 == 1 {
                    occupied.insert((ix, iy, iz), [px, py, pz]);
                }
            }
        }
    }

    // 兜底：若网格非水密导致奇偶射线未命中足够内部体素，则基于网格表面采样生成忠实于原形状的体素。
    if occupied.len() < 12 {
        for &[px, py, pz] in &mesh.positions {
            let ix = ((px - bmin[0]) / spacing).floor() as i32;
            let iy = ((py - bmin[1]) / spacing).floor() as i32;
            let iz = ((pz - bmin[2]) / spacing).floor() as i32;
            let center = [
                bmin[0] + (ix as f32 + 0.5) * spacing,
                bmin[1] + (iy as f32 + 0.5) * spacing,
                bmin[2] + (iz as f32 + 0.5) * spacing,
            ];
            occupied.entry((ix, iy, iz)).or_insert(center);
        }
    }
    if occupied.len() < 4 {
        let c = [
            0.5 * (bmin[0] + bmax[0]),
            0.5 * (bmin[1] + bmax[1]),
            0.5 * (bmin[2] + bmax[2]),
        ];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    occupied.insert(
                        (dx, dy, dz),
                        [
                            c[0] + (dx as f32 - 0.5) * spacing,
                            c[1] + (dy as f32 - 0.5) * spacing,
                            c[2] + (dz as f32 - 0.5) * spacing,
                        ],
                    );
                }
            }
        }
    }

    // 分离表面体素与内部体素（表面优先）
    let mut surface_keys = Vec::new();
    let mut interior_keys = Vec::new();
    for &key in occupied.keys() {
        let (x, y, z) = key;
        let is_surf = [
            (x - 1, y, z),
            (x + 1, y, z),
            (x, y - 1, z),
            (x, y + 1, z),
            (x, y, z - 1),
            (x, y, z + 1),
        ]
        .iter()
        .any(|nb| !occupied.contains_key(nb));
        if is_surf {
            surface_keys.push(key);
        } else {
            interior_keys.push(key);
        }
    }
    surface_keys.sort();
    interior_keys.sort();
    let surface_count = surface_keys.len();

    let mut key_to_idx = HashMap::with_capacity(occupied.len());
    let mut positions = Vec::with_capacity(occupied.len());
    for key in surface_keys.into_iter().chain(interior_keys.into_iter()) {
        let idx = positions.len() as u32;
        key_to_idx.insert(key, idx);
        positions.push(occupied[&key]);
    }

    // 构建 26 邻域边（去重：只记录 idx_a < idx_b）
    let mut edges = Vec::new();
    for (&(x, y, z), &i) in &key_to_idx {
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    if let Some(&j) = key_to_idx.get(&(x + dx, y + dy, z + dz)) {
                        if i < j {
                            edges.push([i, j]);
                        }
                    }
                }
            }
        }
    }

    VoxelShape {
        positions,
        surface_count,
        edges,
    }
}

#[derive(Clone, Debug)]
pub struct SoftbodyDef {
    pub range: ParticleRange,
    pub surface_count: u32,
    pub compliance: f32,
    pub edges: Vec<[u32; 2]>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct SoftbodyUniform {
    num_bodies: u32,
    capacity: u32,
    span_start: u32,
    span_count: u32,
    dt: f32,
    particle_radius: f32,
    h: f32,
    poly6_coeff: f32,
    local_mode: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BodyMeta {
    start: u32,
    count: u32,
    surface_count: u32,
    _pad: u32,
    compliance: f32,
    _p0: f32,
    _p1: f32,
    _p2: f32,
}

pub struct SoftbodySystem {
    pub mode: ShapeMatchingMode,
    pub bodies: Vec<SoftbodyDef>,
    pub span: ParticleRange,
    #[allow(dead_code)]
    pub body_centers: wgpu::Buffer,
    #[allow(dead_code)]
    pub body_rotations: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    _meta_buf: wgpu::Buffer,
    pub rest_offsets: wgpu::Buffer,
    _weights: wgpu::Buffer,
    _particle_body: wgpu::Buffer,
    _nbr_offsets: wgpu::Buffer,
    _nbr_indices: wgpu::Buffer,
    _pred_scratch: wgpu::Buffer,
    _contact_delta: wgpu::Buffer,
    _is_boundary: wgpu::Buffer,
    frames_pipe: wgpu::ComputePipeline,
    frames_bg: wgpu::BindGroup,
    global_pipe: wgpu::ComputePipeline,
    global_bg: wgpu::BindGroup,
    local_pipe: wgpu::ComputePipeline,
    local_bg: wgpu::BindGroup,
    copy_local_pipe: wgpu::ComputePipeline,
    copy_local_bg: wgpu::BindGroup,
    contact_pipe: wgpu::ComputePipeline,
    contact_bg: wgpu::BindGroup,
    apply_contact_pipe: wgpu::ComputePipeline,
    apply_contact_bg: wgpu::BindGroup,
    boundary_pipe: wgpu::ComputePipeline,
    boundary_bg: wgpu::BindGroup,
}

impl SoftbodySystem {
    pub fn new(
        particles: &mut ParticleSystem,
        queue: &wgpu::Queue,
        grid: &HashGrid,
        neighbors: &NeighborList,
        bodies: Vec<SoftbodyDef>,
        mode: ShapeMatchingMode,
        extra_boundary_ranges: &[ParticleRange],
    ) -> Self {
        let cap = particles.capacity as usize;
        let span_start = bodies.iter().map(|b| b.range.start).min().unwrap_or(0);
        let span_end = bodies.iter().map(|b| b.range.end()).max().unwrap_or(0);
        let span = ParticleRange::new(span_start, span_end.saturating_sub(span_start));

        // 为每个软体分配独立碰撞组（禁止内部自碰撞，允许跨体碰撞）
        for (b_idx, body) in bodies.iter().enumerate() {
            particles.set_collision_group(queue, body.range, (b_idx as u32) + 1);
        }

        let mut meta_vec = Vec::with_capacity(bodies.len().max(1));
        let mut rest_offsets = vec![[0.0f32; 4]; cap];
        let mut weights = vec![1.0f32; cap];
        let mut particle_body = vec![u32::MAX; cap];
        let mut is_boundary = vec![0u32; cap];

        // 局部形状匹配邻接表
        let mut degree = vec![0u32; cap];
        for (b_idx, body) in bodies.iter().enumerate() {
            meta_vec.push(BodyMeta {
                start: body.range.start,
                count: body.range.count,
                surface_count: body.surface_count,
                _pad: 0,
                compliance: body.compliance,
                _p0: 0.0,
                _p1: 0.0,
                _p2: 0.0,
            });
            let s = body.range.start as usize;
            let c = body.range.count as usize;
            let mut com = [0.0f32; 3];
            let mut w_sum = 0.0f32;
            for k in 0..c {
                let im = particles.host_inv_mass[s + k];
                let m = if im > 0.0 { 1.0 / im } else { 1.0 };
                weights[s + k] = m;
                let p = particles.host_positions[s + k];
                com[0] += p[0] * m;
                com[1] += p[1] * m;
                com[2] += p[2] * m;
                w_sum += m;
                particle_body[s + k] = b_idx as u32;
                degree[s + k] += 1; // self
                if (k as u32) < body.surface_count {
                    is_boundary[s + k] = 1;
                }
            }
            let inv_w = 1.0 / w_sum.max(1e-6);
            com[0] *= inv_w;
            com[1] *= inv_w;
            com[2] *= inv_w;
            for k in 0..c {
                let p = particles.host_positions[s + k];
                rest_offsets[s + k] = [
                    p[0] - com[0],
                    p[1] - com[1],
                    p[2] - com[2],
                    body.compliance,
                ];
            }
            for &[ea, eb] in &body.edges {
                let ga = s + ea as usize;
                let gb = s + eb as usize;
                if ga < cap && gb < cap {
                    degree[ga] += 1;
                    degree[gb] += 1;
                }
            }
        }
        for &r in extra_boundary_ranges {
            for idx in r.start..r.end() {
                if (idx as usize) < cap {
                    is_boundary[idx as usize] = 1;
                }
            }
        }
        if meta_vec.is_empty() {
            meta_vec.push(BodyMeta::zeroed());
        }

        let mut nbr_offsets = vec![0u32; cap + 1];
        for i in 0..cap {
            nbr_offsets[i + 1] = nbr_offsets[i] + degree[i];
        }
        let mut nbr_indices = vec![0u32; (nbr_offsets[cap] as usize).max(1)];
        let mut cursor = nbr_offsets[..cap].to_vec();
        for body in &bodies {
            let s = body.range.start as usize;
            let c = body.range.count as usize;
            for k in 0..c {
                let g = s + k;
                nbr_indices[cursor[g] as usize] = g as u32;
                cursor[g] += 1;
            }
            for &[ea, eb] in &body.edges {
                let ga = s + ea as usize;
                let gb = s + eb as usize;
                if ga < cap && gb < cap {
                    nbr_indices[cursor[ga] as usize] = gb as u32;
                    cursor[ga] += 1;
                    nbr_indices[cursor[gb] as usize] = ga as u32;
                    cursor[gb] += 1;
                }
            }
        }

        let device = &particles.device;
        let rw = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let make_init = |label: &str, bytes: &[u8]| {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len().max(16) as u64,
                usage: rw,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytes);
            buf
        };
        let make_empty = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage: rw,
                mapped_at_creation: false,
            })
        };

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("softbody.uniform"),
            size: std::mem::size_of::<SoftbodyUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let meta_buf = make_init("softbody.meta", bytemuck::cast_slice(&meta_vec));
        let rest_buf = make_init("softbody.rest", bytemuck::cast_slice(&rest_offsets));
        let weights_buf = make_init("softbody.weights", bytemuck::cast_slice(&weights));
        let pbody_buf = make_init("softbody.pbody", bytemuck::cast_slice(&particle_body));
        let nbr_off_buf = make_init("softbody.nbr_off", bytemuck::cast_slice(&nbr_offsets));
        let nbr_idx_buf = make_init("softbody.nbr_idx", bytemuck::cast_slice(&nbr_indices));
        let is_bnd_buf = make_init("softbody.is_bnd", bytemuck::cast_slice(&is_boundary));

        let num_bodies = bodies.len().max(1) as u64;
        let body_centers = make_empty("softbody.centers", num_bodies * 16);
        let body_rotations = make_empty("softbody.rotations", num_bodies * 3 * 16);
        let pred_scratch = make_empty("softbody.pred_scratch", (cap as u64) * 16);
        let contact_delta = make_empty("softbody.contact_delta", (cap as u64) * 16);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("softbody.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/softbody.wgsl").into()),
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

        // Pass 1: frames
        let frames_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("softbody.frames_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, false), s_ent(6, false),
            ],
        });
        let frames_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.frames_bg"),
            layout: &frames_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: meta_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: rest_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: weights_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: body_centers.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: body_rotations.as_entire_binding() },
            ],
        });
        let frames_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("softbody.frames_pl"),
            bind_group_layouts: &[Some(&frames_bgl)],
            immediate_size: 0,
        });
        let frames_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.frames"),
            layout: Some(&frames_pl),
            module: &shader,
            entry_point: Some("solve_body_frames"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 2: global
        let global_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("softbody.global_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, false), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, true),
            ],
        });
        let global_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.global_bg"),
            layout: &global_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pbody_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: rest_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: body_centers.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: body_rotations.as_entire_binding() },
            ],
        });
        let global_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("softbody.global_pl"),
            bind_group_layouts: &[Some(&global_bgl)],
            immediate_size: 0,
        });
        let global_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.global"),
            layout: Some(&global_pl),
            module: &shader,
            entry_point: Some("apply_global_match"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 3: local
        let local_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("softbody.local_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, false),
            ],
        });
        let local_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.local_bg"),
            layout: &local_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: rest_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: nbr_off_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: nbr_idx_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: pred_scratch.as_entire_binding() },
            ],
        });
        let copy_local_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.copy_local_bg"),
            layout: &local_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pred_scratch.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: rest_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: nbr_off_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: nbr_idx_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: particles.predicted_positions.as_entire_binding() },
            ],
        });
        let local_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("softbody.local_pl"),
            bind_group_layouts: &[Some(&local_bgl)],
            immediate_size: 0,
        });
        let local_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.local"),
            layout: Some(&local_pl),
            module: &shader,
            entry_point: Some("solve_local_match"),
            compilation_options: Default::default(),
            cache: None,
        });
        let copy_local_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.copy_local"),
            layout: Some(&local_pl),
            module: &shader,
            entry_point: Some("copy_local_out"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 4: particle contacts
        let contact_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("softbody.contact_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, true), s_ent(7, false),
            ],
        });
        let contact_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.contact_bg"),
            layout: &contact_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.inv_mass.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.collision_group.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: contact_delta.as_entire_binding() },
            ],
        });
        let contact_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("softbody.contact_pl"),
            bind_group_layouts: &[Some(&contact_bgl)],
            immediate_size: 0,
        });
        let contact_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.contacts"),
            layout: Some(&contact_pl),
            module: &shader,
            entry_point: Some("solve_particle_contacts"),
            compilation_options: Default::default(),
            cache: None,
        });

        let apply_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("softbody.apply_contact_bgl"),
            entries: &[u_ent(0), s_ent(1, false), s_ent(2, true)],
        });
        let apply_contact_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.apply_contact_bg"),
            layout: &apply_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: contact_delta.as_entire_binding() },
            ],
        });
        let apply_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("softbody.apply_contact_pl"),
            bind_group_layouts: &[Some(&apply_bgl)],
            immediate_size: 0,
        });
        let apply_contact_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.apply_contact"),
            layout: Some(&apply_pl),
            module: &shader,
            entry_point: Some("apply_contact_delta"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Pass 5: boundary volume
        let bnd_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("softbody.bnd_bgl"),
            entries: &[
                u_ent(0), s_ent(1, true), s_ent(2, true), s_ent(3, true),
                s_ent(4, true), s_ent(5, true), s_ent(6, false),
            ],
        });
        let boundary_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("softbody.bnd_bg"),
            layout: &bnd_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: grid.sorted_indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: neighbors.indices.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: neighbors.counts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: is_bnd_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: particles.boundary_volume.as_entire_binding() },
            ],
        });
        let bnd_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("softbody.bnd_pl"),
            bind_group_layouts: &[Some(&bnd_bgl)],
            immediate_size: 0,
        });
        let boundary_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("softbody.boundary_vol"),
            layout: Some(&bnd_pl),
            module: &shader,
            entry_point: Some("compute_boundary_volume"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            mode,
            bodies,
            span,
            body_centers,
            body_rotations,
            uniform_buf,
            _meta_buf: meta_buf,
            rest_offsets: rest_buf,
            _weights: weights_buf,
            _particle_body: pbody_buf,
            _nbr_offsets: nbr_off_buf,
            _nbr_indices: nbr_idx_buf,
            _pred_scratch: pred_scratch,
            _contact_delta: contact_delta,
            _is_boundary: is_bnd_buf,
            frames_pipe,
            frames_bg,
            global_pipe,
            global_bg,
            local_pipe,
            local_bg,
            copy_local_pipe,
            copy_local_bg,
            contact_pipe,
            contact_bg,
            apply_contact_pipe,
            apply_contact_bg,
            boundary_pipe,
            boundary_bg,
        }
    }

    pub fn upload_uniform(&self, queue: &wgpu::Queue, particles: &ParticleSystem, dt: f32) {
        let h = 4.0 * particles.particle_radius;
        let poly6_coeff = 315.0 / (64.0 * PI * h.powi(9));
        let u = SoftbodyUniform {
            num_bodies: self.bodies.len() as u32,
            capacity: particles.capacity,
            span_start: self.span.start,
            span_count: self.span.count,
            dt,
            particle_radius: particles.particle_radius,
            h,
            poly6_coeff,
            local_mode: u32::from(self.mode == ShapeMatchingMode::Local),
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
    }

    pub fn encode_boundary_volume(&self, encoder: &mut wgpu::CommandEncoder, capacity: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("softbody.boundary_volume"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.boundary_pipe);
        pass.set_bind_group(0, &self.boundary_bg, &[]);
        pass.dispatch_workgroups(capacity.div_ceil(64), 1, 1);
    }

    pub fn encode_solve_iteration(&self, encoder: &mut wgpu::CommandEncoder, capacity: u32) {
        if self.bodies.is_empty() || self.span.is_empty() {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("softbody.solve"),
            timestamp_writes: None,
        });
        // 粒子间接触（不同软体之间）
        pass.set_pipeline(&self.contact_pipe);
        pass.set_bind_group(0, &self.contact_bg, &[]);
        pass.dispatch_workgroups(capacity.div_ceil(64), 1, 1);

        pass.set_pipeline(&self.apply_contact_pipe);
        pass.set_bind_group(0, &self.apply_contact_bg, &[]);
        pass.dispatch_workgroups(self.span.count.div_ceil(64), 1, 1);

        match self.mode {
            ShapeMatchingMode::Global => {
                pass.set_pipeline(&self.frames_pipe);
                pass.set_bind_group(0, &self.frames_bg, &[]);
                pass.dispatch_workgroups((self.bodies.len() as u32).div_ceil(64), 1, 1);

                pass.set_pipeline(&self.global_pipe);
                pass.set_bind_group(0, &self.global_bg, &[]);
                pass.dispatch_workgroups(self.span.count.div_ceil(64), 1, 1);
            }
            ShapeMatchingMode::Local => {
                pass.set_pipeline(&self.local_pipe);
                pass.set_bind_group(0, &self.local_bg, &[]);
                pass.dispatch_workgroups(self.span.count.div_ceil(64), 1, 1);

                pass.set_pipeline(&self.copy_local_pipe);
                pass.set_bind_group(0, &self.copy_local_bg, &[]);
                pass.dispatch_workgroups(self.span.count.div_ceil(64), 1, 1);
            }
        }
    }
}
