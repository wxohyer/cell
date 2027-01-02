//! 无 VSync 满血 GPU 吞吐基准测试（消除 60 Hz 窗口 DVFS 动态调频干扰）。
//! 运行方式：
//!   CELL_FIRE_LAB_PROFILE=/tmp/fire_bench.log CELL_FIRE_LAB_PROFILE_EVERY=1 \
//!   cargo test --locked --profile perf -p cell_fire --test gpu_bench -- --ignored --nocapture

use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Wake, Waker},
};

use cell_fire::{
    engine::{
        pool_layout::{BrickSize, GridDivisor},
        sparse_fluid::SparseFluid,
    },
    library::{
        fire_simulation::{FIXED_DT, FireSimulation},
        handles::{EmitterShape, RigidTransform},
        options::{
            EmitterKind, EmitterOptions, ForceField, ForceOptions, SimulationGrid,
            SimulationOptions,
        },
        scene_volume_renderer::{SceneVolumeRenderer, VolumeView},
    },
};

struct ThreadWaker(std::thread::Thread);
impl Wake for ThreadWaker {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.unpark();
    }
}
fn block_on<F: Future>(fut: F) -> F::Output {
    let waker = Waker::from(std::sync::Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::park(),
        }
    }
}

fn invert_4x4(m: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut a = [[0.0_f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = f64::from(m[c][r]);
        }
        a[r][4 + r] = 1.0;
    }
    for i in 0..4 {
        let mut pivot = i;
        for r in (i + 1)..4 {
            if a[r][i].abs() > a[pivot][i].abs() {
                pivot = r;
            }
        }
        a.swap(i, pivot);
        let div = a[i][i];
        for v in &mut a[i] {
            *v /= div;
        }
        for r in 0..4 {
            if r != i {
                let factor = a[r][i];
                for c in 0..8 {
                    a[r][c] -= factor * a[i][c];
                }
            }
        }
    }
    let mut inv = [[0.0_f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            inv[c][r] = a[r][4 + c] as f32;
        }
    }
    inv
}

fn perspective_view_inv(eye: [f32; 3], target: [f32; 3], fov_y: f32, aspect: f32) -> [[f32; 4]; 4] {
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let f = norm(sub(target, eye));
    let s = norm(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(s, f);
    let view = [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0],
    ];
    let near = 0.1_f32;
    let far = 100.0_f32;
    let t = 1.0 / (fov_y * 0.5).tan();
    let proj = [
        [t / aspect, 0.0, 0.0, 0.0],
        [0.0, t, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, (far * near) / (near - far), 0.0],
    ];
    let mut vp = [[0.0_f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            vp[c][r] = (0..4).map(|k| proj[k][r] * view[c][k]).sum();
        }
    }
    invert_4x4(vp)
}

fn run_scenario(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    name: &str,
    grid: SimulationGrid,
    max_voxels: u32,
    slots: u32,
    tiles: u32,
    radius: f32,
    viewport: [u32; 2],
    warmup_steps: usize,
    measure_steps: usize,
    with_wind: bool,
) {
    let mut options = SimulationOptions::default();
    options.grid.max_voxels = max_voxels;
    options.flame.lifespan = 0.65;
    options.rendering.ray_steps = 128;
    options.rendering.half_resolution = true;
    if name.contains("_tri") {
        options.rendering.filter =
            cell_fire::library::options::ReconstructionFilter::Trilinear;
    }
    if name.contains("_r48") {
        options.rendering.ray_steps = 48;
    }
    if name.contains("_1o") {
        options.rendering.ray_steps = 48;
        options.rendering.filter =
            cell_fire::library::options::ReconstructionFilter::Trilinear;
    }
    let mut sim = FireSimulation::new(grid, options).unwrap();
    let emitter = sim
        .add_emitter(
            EmitterOptions {
                radius,
                ..EmitterOptions::preset(EmitterKind::Fire)
            },
            RigidTransform::translation([0.0, 0.25, 0.0]).unwrap(),
        )
        .unwrap();
    let mut preview = sim.emitter_preview(emitter).unwrap();
    preview.shape = EmitterShape::Disk;
    sim.configure_emitter_preview(emitter, preview).unwrap();
    if with_wind {
        sim.add_force(
            ForceOptions {
                field: ForceField::Turbulence {
                    strength: 2.5,
                    scale: 1.5,
                },
                active: true,
            },
            None,
        )
        .unwrap();
    }

    let mut solver = SparseFluid::new(device, queue, grid, slots, tiles).unwrap();
    let mut renderer =
        SceneVolumeRenderer::new(device, queue, wgpu::TextureFormat::Rgba16Float).unwrap();
    let color_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench_color"),
        size: wgpu::Extent3d {
            width: viewport[0],
            height: viewport[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench_depth"),
        size: wgpu::Extent3d {
            width: viewport[0],
            height: viewport[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&Default::default());
    let depth_view = depth_tex.create_view(&Default::default());
    let inv_vp = perspective_view_inv(
        [0.0, 1.5, 4.0],
        [0.0, 0.9, 0.0],
        45.0_f32.to_radians(),
        viewport[0] as f32 / viewport[1] as f32,
    );

    if let Some(path) = std::env::var_os("CELL_FIRE_LAB_PROFILE") {
        cell_fire::gpu_timing::report(&format!("SCENARIO {name}"));
        let _ = path;
    }

    let step_and_render = |sim: &mut FireSimulation,
                           solver: &mut SparseFluid,
                           renderer: &mut SceneVolumeRenderer| {
        sim.update(FIXED_DT, solver).unwrap();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bench_render"),
        });
        let view = VolumeView {
            inverse_view_projection: inv_vp,
            size: viewport,
            color: &color_view,
            depth: &depth_view,
            sunlight: [4.0, 8.0, 5.0, 1.5],
            sunlight_color: [1.0, 0.95, 0.85, 1.0],
            ambient: [0.1, 0.1, 0.12, 0.2],
            material_params: [0.0; 4],
        };
        // 清空深度到远裁面 1.0
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear_depth"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        sim.encode_volume(queue, &mut encoder, solver, renderer, &view)
            .unwrap();
        queue.submit([encoder.finish()]);
        renderer.submitted();
    };

    for _ in 0..warmup_steps {
        step_and_render(&mut sim, &mut solver, &mut renderer);
    }
    let _ = device.poll(wgpu::PollType::wait_indefinitely());

    let t0 = std::time::Instant::now();
    for _ in 0..measure_steps {
        step_and_render(&mut sim, &mut solver, &mut renderer);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    }
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0 / measure_steps as f64;
    let stats = sim.stats(&solver, &renderer);
    println!(
        "BENCH {name:<16} | wall_ms/step={wall_ms:6.3} | active_voxels={:>8} | mem_mb={:6.2} | limited={}",
        stats.active_voxels,
        stats.estimated_memory_bytes as f64 / (1024.0 * 1024.0),
        stats.grid_limited
    );
}

#[test]
#[ignore = "无 VSync 满血 GPU 吞吐基准"]
fn offscreen_full_gpu_benchmark() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("GPU adapter");
    let features = wgpu::Features::SHADER_F16
        | wgpu::Features::TIMESTAMP_QUERY
        | (adapter.features() & wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("fire_gpu_bench"),
        required_features: features,
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .expect("GPU device");

    run_scenario(
        &device,
        &queue,
        "campfire_8_600p",
        SimulationGrid {
            voxel_size: 0.04,
            brick_size: BrickSize::Eight,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Full,
            scalar_correction: true,
            seed: 42,
        },
        262_144,
        512,
        128,
        0.45,
        [600, 430],
        40,
        60,
        true,
    );

    run_scenario(
        &device,
        &queue,
        "heavy_16_720p",
        SimulationGrid {
            voxel_size: 0.03,
            brick_size: BrickSize::Sixteen,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Full,
            scalar_correction: true,
            seed: 42,
        },
        1_048_576,
        512,
        128,
        0.55,
        [1280, 720],
        40,
        40,
        true,
    );

    run_scenario(
        &device,
        &queue,
        "full_hd_8_1080p",
        SimulationGrid {
            voxel_size: 0.035,
            brick_size: BrickSize::Eight,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Half,
            scalar_correction: true,
            seed: 42,
        },
        524_288,
        1024,
        128,
        0.5,
        [1920, 1080],
        40,
        40,
        true,
    );

    // === 精确 A/B 诊断：拆解 Slices 与 Advect 真正的大头 ===
    run_scenario(
        &device,
        &queue,
        "1080p_tri",
        SimulationGrid {
            voxel_size: 0.035,
            brick_size: BrickSize::Eight,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Half,
            scalar_correction: true,
            seed: 42,
        },
        524_288,
        1024,
        128,
        0.5,
        [1920, 1080],
        40,
        30,
        true,
    );
    run_scenario(
        &device,
        &queue,
        "1080p_r48",
        SimulationGrid {
            voxel_size: 0.035,
            brick_size: BrickSize::Eight,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Half,
            scalar_correction: true,
            seed: 42,
        },
        524_288,
        1024,
        128,
        0.5,
        [1920, 1080],
        40,
        30,
        true,
    );
    run_scenario(
        &device,
        &queue,
        "1080p_1o",
        SimulationGrid {
            voxel_size: 0.035,
            brick_size: BrickSize::Eight,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Half,
            scalar_correction: false,
            seed: 42,
        },
        524_288,
        1024,
        128,
        0.5,
        [1920, 1080],
        40,
        30,
        true,
    );
    run_scenario(
        &device,
        &queue,
        "heavy_1o",
        SimulationGrid {
            voxel_size: 0.03,
            brick_size: BrickSize::Sixteen,
            velocity_divisor: GridDivisor::Half,
            smoke_divisor: GridDivisor::Full,
            scalar_correction: false,
            seed: 42,
        },
        1_048_576,
        512,
        128,
        0.55,
        [1280, 720],
        40,
        30,
        true,
    );
    run_scenario(
        &device,
        &queue,
        "heavy_smoke_q",
        SimulationGrid {
            voxel_size: 0.03,
            brick_size: BrickSize::Sixteen,
            velocity_divisor: GridDivisor::Quarter,
            smoke_divisor: GridDivisor::Half,
            scalar_correction: false,
            seed: 42,
        },
        1_048_576,
        512,
        128,
        0.55,
        [1280, 720],
        40,
        30,
        true,
    );
}
