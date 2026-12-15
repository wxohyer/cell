//! Static-topology, GPU-resident XPBD experiment for the 33×33 drape.
//!
//! The viewer consumes particle positions directly on the GPU; headless
//! comparison reads back only the final snapshot. A launch per edge color
//! provides global synchronization without atomic float accumulation or
//! the workgroup limits of a single-group solver. The sequential M1 solver
//! stays unchanged; `align_cpu_reference` can reproduce this sweep order.
use crate::{
    clock::STEP_SECONDS,
    sim::{CLOTH_SIDE, FLOOR_Y, Preset, SHELL, SPHERE_CENTER, SPHERE_RADIUS, Simulation},
};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::{num::NonZeroU64, time::Duration};
use wgpu::util::DeviceExt;

const LANES: u32 = 64;
const SUBSTEPS: u32 = 4;
const ITERATIONS: u32 = 3;
const BATCH_TICKS: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Particle {
    pos_w: [f32; 4],
    prev: [f32; 4],
    velocity: [f32; 4],
}

// Shared with the GPU render-deformation kernel: position starts at byte 0
// (pos_w.xyz); the w component is inverse mass.
pub(crate) const PARTICLE_STRIDE: wgpu::BufferAddress = size_of::<Particle>() as _;
const _: () = assert!(PARTICLE_STRIDE == 48 && std::mem::offset_of!(Particle, pos_w) == 0);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Edge {
    i: u32,
    j: u32,
    rest: f32,
    compliance: f32,
    lambda: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    range: [u32; 4],
    sphere: [f32; 4],
    integration: [f32; 4],
    floor: [f32; 4],
}

struct Colors {
    order: Vec<usize>,
    ranges: Vec<(u32, u32)>,
    edges: Vec<Edge>,
}

fn color(sim: &Simulation) -> Result<Colors, String> {
    if sim.preset() != Preset::Drape || sim.gpu_has_grab() {
        return Err("GPU XPBD currently supports only the ungrabbed drape".into());
    }
    let n = sim.positions.len();
    if n != CLOTH_SIDE * CLOTH_SIDE
        || n != sim.gpu_inverse_masses().len()
        || n != sim.gpu_velocities().len()
        || !sim.positions.iter().all(|p| p.is_finite())
        || !sim.gpu_velocities().iter().all(|v| v.is_finite())
    {
        return Err("invalid drape state".into());
    }
    let mut used = vec![0u64; n];
    let mut groups: Vec<Vec<(usize, Edge)>> = Vec::new();
    for (k, (i, j, rest, compliance)) in sim.gpu_edges().enumerate() {
        if i >= n || j >= n || i == j {
            return Err("invalid cloth edge".into());
        }
        let color = (used[i] | used[j]).trailing_ones();
        if color == u64::BITS {
            return Err("too many colors for this cloth topology".into());
        }
        let bit = 1u64 << color;
        used[i] |= bit;
        used[j] |= bit;
        if color as usize == groups.len() {
            groups.push(Vec::new());
        }
        groups[color as usize].push((
            k,
            Edge {
                i: i as u32,
                j: j as u32,
                rest,
                compliance,
                lambda: 0.0,
            },
        ));
    }
    let mut order = Vec::new();
    let mut edges = Vec::new();
    let mut ranges = Vec::new();
    for group in groups {
        ranges.push((edges.len() as u32, group.len() as u32));
        for (index, edge) in group {
            order.push(index);
            edges.push(edge);
        }
    }
    Ok(Colors {
        order,
        ranges,
        edges,
    })
}

/// For solver comparison only: call on a separate CPU copy before stepping.
/// This changes finite-iteration sweep order, not the material or topology.
pub fn align_cpu_reference(sim: &mut Simulation) -> Result<(), String> {
    let plan = color(sim)?;
    sim.gpu_reorder_edges(&plan.order);
    Ok(())
}

pub struct GpuCloth {
    points: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    predict: wgpu::ComputePipeline,
    solve: wgpu::ComputePipeline,
    contacts: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
    colors: Vec<(u32, u32)>, // dynamic uniform offset and dispatch width
    point_groups: u32,
    predict_groups: u32,
}

impl GpuCloth {
    /// Upload the ungrabbed fixture once. The queue is used by the caller
    /// when it submits the command buffer(s), not to update per-dispatch data.
    pub fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        sim: &Simulation,
    ) -> Result<Self, String> {
        let plan = color(sim)?;
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 2
            || limits.max_compute_invocations_per_workgroup < LANES
            || limits.max_compute_workgroup_size_x < LANES
            || limits.max_dynamic_uniform_buffers_per_pipeline_layout < 1
        {
            return Err("this wgpu device lacks compute or storage capabilities".into());
        }
        let initial: Vec<Particle> = sim
            .positions
            .iter()
            .zip(sim.gpu_inverse_masses())
            .zip(sim.gpu_velocities())
            .map(|((&p, &w), &v)| Particle {
                pos_w: p.extend(w).to_array(),
                prev: p.extend(0.0).to_array(),
                velocity: v.extend(0.0).to_array(),
            })
            .collect();

        let particle_count = initial.len() as u32;
        let edge_count = plan.edges.len() as u32;
        let group_count = particle_count.max(edge_count).div_ceil(LANES);
        let max_storage = size_of_val(initial.as_slice()).max(size_of_val(plan.edges.as_slice()));
        if max_storage > limits.max_storage_buffer_binding_size as usize
            || max_storage as u64 > limits.max_buffer_size
            || group_count > limits.max_compute_workgroups_per_dimension
        {
            return Err("drape buffers exceed this device's limits".into());
        }
        let points = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cloth XPBD particles"),
            contents: bytemuck::cast_slice(&initial),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let constraints = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cloth XPBD colored edges"),
            contents: bytemuck::cast_slice(&plan.edges),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let stride = size_of::<Params>()
            .next_multiple_of(limits.min_uniform_buffer_offset_alignment as usize);
        let mut uniforms = vec![0u8; plan.ranges.len() * stride];
        let h = STEP_SECONDS / SUBSTEPS as f32;
        let mut colors = Vec::new();
        for (i, &(first, count)) in plan.ranges.iter().enumerate() {
            let offset = i * stride;
            let params = Params {
                range: [first, count, particle_count, edge_count],
                sphere: SPHERE_CENTER.extend(SPHERE_RADIUS + SHELL).to_array(),
                integration: [h, 1.0 / (h * h), 1.0 / (1.0 + h * 0.65), sim.gpu_friction()],
                floor: [FLOOR_Y + SHELL, 0.32, 9.81, 0.0],
            };
            uniforms[offset..offset + size_of::<Params>()]
                .copy_from_slice(bytemuck::bytes_of(&params));
            colors.push((offset as u32, count.div_ceil(LANES)));
        }
        let ranges = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cloth XPBD immutable color ranges"),
            contents: &uniforms,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let uniform_size = NonZeroU64::new(size_of::<Params>() as u64);
        let storage = wgpu::BufferBindingType::Storage { read_only: false };
        let layout_entry = |binding, ty, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: dynamic,
                min_binding_size: if dynamic { uniform_size } else { None },
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloth XPBD resources"),
            entries: &[
                layout_entry(0, storage, false),
                layout_entry(1, storage, false),
                layout_entry(2, wgpu::BufferBindingType::Uniform, true),
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth XPBD"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: points.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: constraints.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &ranges,
                        offset: 0,
                        size: uniform_size,
                    }),
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloth XPBD"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/solver.wgsl"));
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Ok(Self {
            points,
            bind_group,
            predict: pipeline("predict"),
            solve: pipeline("solve_edges"),
            contacts: pipeline("contacts"),
            finish: pipeline("finish_velocity"),
            colors,
            point_groups: particle_count.div_ceil(LANES),
            predict_groups: group_count,
        })
    }

    pub(crate) fn particles_buffer(&self) -> &wgpu::Buffer {
        &self.points
    }

    pub(crate) fn n_particles(&self) -> usize {
        (self.points.size() / PARTICLE_STRIDE) as usize
    }

    /// Record one fixed tick in the caller's encoder. Submission order is
    /// authoritative; encoding alone never modifies a CPU-visible tick count.
    pub fn encode_tick(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cloth XPBD 60 Hz"),
            timestamp_writes: None,
        });
        for _ in 0..SUBSTEPS {
            pass.set_pipeline(&self.predict);
            pass.set_bind_group(0, &self.bind_group, &[0]);
            pass.dispatch_workgroups(self.predict_groups, 1, 1);
            for _ in 0..ITERATIONS {
                pass.set_pipeline(&self.solve);
                for &(offset, width) in &self.colors {
                    pass.set_bind_group(0, &self.bind_group, &[offset]);
                    pass.dispatch_workgroups(width, 1, 1);
                }
                pass.set_pipeline(&self.contacts);
                pass.dispatch_workgroups(self.point_groups, 1, 1);
            }
            pass.set_pipeline(&self.finish);
            pass.dispatch_workgroups(self.point_groups, 1, 1);
        }
    }

    /// Native diagnostic only. The interactive renderer need not call this.
    pub fn read_positions(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<Vec3>, String> {
        let size = self.points.size();
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloth XPBD final snapshot"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.points, 0, &staging, 0, size);
        let submitted = queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let slice = staging.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let timeout = Duration::from_secs(30);
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submitted),
                timeout: Some(timeout),
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(timeout)
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let mapped = slice.get_mapped_range().map_err(|e| e.to_string())?;
        let particles: &[Particle] =
            bytemuck::try_cast_slice(&mapped).map_err(|e| e.to_string())?;
        let mut result = Vec::with_capacity(particles.len());
        for p in particles {
            let xyz = Vec3::from_array([p.pos_w[0], p.pos_w[1], p.pos_w[2]]);
            if !xyz.is_finite() || !p.velocity.iter().all(|v| v.is_finite()) {
                return Err("GPU XPBD ended with non-finite values".into());
            }
            result.push(xyz);
        }
        drop(mapped);
        staging.unmap();
        Ok(result)
    }
}

/// Standalone CLI path. CPU/software-backed wgpu adapters are accepted and
/// printed for correctness testing, not as hardware performance substitutes.
pub async fn run(sim: &Simulation, ticks: usize) -> Result<Vec<Vec3>, String> {
    if ticks > 240 || sim.preset() != Preset::Drape || sim.gpu_has_grab() {
        return Err("GPU XPBD supports only ungrabbed drape with 0..=240 ticks".into());
    }
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .map_err(|e| e.to_string())?;
    let info = adapter.get_info();
    eprintln!(
        "cloth_lab XPBD: adapter={} backend={:?} type={:?}",
        info.name, info.backend, info.device_type
    );
    if !adapter
        .get_downlevel_capabilities()
        .flags
        .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
    {
        return Err("selected wgpu adapter does not support compute shaders".into());
    }
    let limits = wgpu::Limits::downlevel_defaults().using_alignment(adapter.limits());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("cloth XPBD"),
            required_limits: limits,
            ..Default::default()
        })
        .await
        .map_err(|e| e.to_string())?;
    let gpu = GpuCloth::new(&device, &queue, sim)?;
    eprintln!(
        "cloth_lab XPBD: colors={} dispatches_per_tick={} initial_upload_bytes={} final_readback_bytes={}",
        gpu.colors.len(),
        SUBSTEPS * (2 + ITERATIONS * (gpu.colors.len() as u32 + 1)),
        gpu.points.size()
            + sim.gpu_edges().count() as u64 * size_of::<Edge>() as u64
            + (gpu.colors.len()
                * size_of::<Params>()
                    .next_multiple_of(device.limits().min_uniform_buffer_offset_alignment as usize))
                as u64,
        gpu.points.size()
    );
    for start in (0..ticks).step_by(BATCH_TICKS) {
        let mut encoder = device.create_command_encoder(&Default::default());
        for _ in start..(start + BATCH_TICKS).min(ticks) {
            gpu.encode_tick(&mut encoder);
        }
        queue.submit([encoder.finish()]);
    }
    gpu.read_positions(&device, &queue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Fabric;

    #[test]
    fn colors_cover_edges_exactly_once_without_write_conflicts() {
        let sim = Simulation::new(Preset::Drape);
        let mut plan = color(&sim).unwrap();
        let n = sim.gpu_edges().count();
        assert_eq!(plan.edges.len(), n);
        plan.order.sort_unstable();
        assert!(plan.order.into_iter().eq(0..n));
        for (offset, count) in plan.ranges {
            let mut touched = vec![false; sim.positions.len()];
            for edge in &plan.edges[offset as usize..(offset + count) as usize] {
                for i in [edge.i, edge.j] {
                    assert!(!std::mem::replace(&mut touched[i as usize], true));
                }
            }
        }
    }

    #[test]
    fn unsupported_or_malformed_input_cannot_be_dispatched() {
        let mut sim = Simulation::new(Preset::Drape);
        sim.set_grab(Some((0, Vec3::ZERO)));
        assert!(color(&sim).is_err());
        sim.set_grab(None);
        sim.positions.pop();
        assert!(color(&sim).is_err());
        assert!(color(&Simulation::new(Preset::Jelly)).is_err());
        assert!(color(&Simulation::new(Preset::Fold)).is_err());
    }

    #[test]
    #[ignore = "requires a compute-capable wgpu adapter"]
    fn gpu_matches_colored_cpu_before_and_during_contact() {
        for fabric in [Fabric::Satin, Fabric::Cotton] {
            check_sample(fabric, 12, false, 0.0002, 0.001);
            check_sample(fabric, 32, true, 0.005, 0.03);
        }
    }

    // This is a numerical bisect, not a benchmark. The extra pass breaks
    // and readbacks intentionally isolate the first XPBD sweep of one
    // substep; final validation still exercises the unsplit encode_tick.
    #[test]
    #[ignore = "requires both headless Vulkan and OpenGL compute adapters"]
    fn trace_vulkan_gl_first_sweep() {
        for seed_tick in [0, 18] {
            let mut seed = Simulation::new(Preset::Drape);
            for _ in 0..seed_tick {
                seed.step(STEP_SECONDS);
            }
            let vk = pollster::block_on(first_sweep(wgpu::Backends::VULKAN, &seed));
            let gl = pollster::block_on(first_sweep(wgpu::Backends::GL, &seed));
            let mut first = None;
            for ((stage, v), (other_stage, g)) in vk.iter().zip(&gl) {
                assert_eq!(stage, other_stage);
                assert_eq!(v.len(), seed.positions.len());
                assert_eq!(v.len(), g.len());
                let peak = v
                    .iter()
                    .zip(g)
                    .map(|(a, b)| a.distance(*b))
                    .fold(0., f32::max);
                let differing = v.iter().zip(g).filter(|(a, b)| a != b).count();
                if differing > 0 {
                    first.get_or_insert(stage);
                }
                eprintln!(
                    "seed_tick={seed_tick} stage={stage} differing={differing} max_m={peak:.9e}"
                );
            }
            assert_eq!(vk[0].1, seed.positions);
            assert_eq!(gl[0].1, seed.positions);
            // At tick 18 there must be actual contact work to compare.
            if seed_tick == 18 {
                assert_ne!(vk[3].1, vk[4].1);
                assert_ne!(gl[3].1, gl[4].1);
            }
            eprintln!("seed_tick={seed_tick} first_divergence={first:?}");
        }
    }

    async fn first_sweep(
        backends: wgpu::Backends,
        sim: &Simulation,
    ) -> Vec<(&'static str, Vec<Vec3>)> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let info = adapter.get_info();
        eprintln!(
            "trace adapter={} backend={:?} type={:?}",
            info.name, info.backend, info.device_type
        );
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("cloth XPBD diagnostic"),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_alignment(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let gpu = GpuCloth::new(&device, &queue, sim).unwrap();
        let mut trace = vec![("initial", gpu.read_positions(&device, &queue).unwrap())];
        let mut dispatch = |label, pipeline, ranges: &[(u32, u32)]| {
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                for &(offset, width) in ranges {
                    pass.set_bind_group(0, &gpu.bind_group, &[offset]);
                    pass.dispatch_workgroups(width, 1, 1);
                }
            }
            queue.submit([encoder.finish()]);
            trace.push((label, gpu.read_positions(&device, &queue).unwrap()));
        };
        dispatch("predict", &gpu.predict, &[(0, gpu.predict_groups)]);
        dispatch("first_color", &gpu.solve, &gpu.colors[..1]);
        dispatch("all_edges", &gpu.solve, &gpu.colors[1..]);
        let last_offset = gpu.colors.last().unwrap().0;
        dispatch(
            "contacts",
            &gpu.contacts,
            &[(last_offset, gpu.point_groups)],
        );
        trace
    }

    fn check_sample(fabric: Fabric, ticks: usize, touching: bool, rms_limit: f32, max_limit: f32) {
        let mut sim = Simulation::with_fabric(Preset::Drape, fabric);
        let points = pollster::block_on(run(&sim, ticks)).expect("wgpu cloth run");
        align_cpu_reference(&mut sim).unwrap();
        for _ in 0..ticks {
            sim.step(STEP_SECONDS);
        }
        assert_eq!(points.len(), sim.positions.len());
        let mut max = 0.0f32;
        let mut squared = 0.0;
        for (&p, &reference) in points.iter().zip(&sim.positions) {
            max = max.max(p.distance(reference));
            squared += p.distance_squared(reference);
            assert!(p.y > FLOOR_Y && p.distance(SPHERE_CENTER) >= SPHERE_RADIUS + SHELL - 1e-4);
        }
        let rms = (squared / points.len() as f32).sqrt();
        eprintln!("{fabric:?}: ticks={ticks}, rms={rms:.6}m, max={max:.6}m");
        assert_eq!(
            points
                .iter()
                .any(|p| p.distance(SPHERE_CENTER) < SPHERE_RADIUS + SHELL + 1e-4),
            touching
        );
        assert!(rms < rms_limit && max < max_limit);
    }
}
