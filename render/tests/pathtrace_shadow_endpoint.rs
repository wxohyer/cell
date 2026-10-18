//! Independent wide-angle Lambert energy and real shadow endpoint occluder gates.
//! CPU oracle integrates projected area in f64; ignored GPU gates exercise both ABIs.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::asset::{DecodedPrimitive, PbrExtensions};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
        gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler},
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        prepare::{self, PreparedScene},
        tracer::{TraceImage, TraceSettings},
    },
};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const EDGE: u32 = 32;
const SEED: u32 = 137;
const BASE: [f32; 4] = [0.4, 0.6, 0.8, 1.];
fn output(subdirectory: &str) -> PathBuf {
    let root = std::env::var_os("CELL_PATHTRACE_SHADOW_ENDPOINT_CAPTURE_DIR")
        .map(PathBuf::from)
        .expect("set CELL_PATHTRACE_SHADOW_ENDPOINT_CAPTURE_DIR under /Volumes/App/codex");
    assert!(root.starts_with("/Volumes/App/codex"));
    let out = root.join(subdirectory);
    std::fs::create_dir_all(&out).unwrap();
    out
}
fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
    let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                ..Default::default()
            })
            .await
            .expect("shadow-endpoint gate needs actual GPU");
        eprintln!("shadow-endpoint {abi:?}: {:?}", adapter.get_info());
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
        DeviceResources::new(instance, device, queue, Default::default())
    })
}
fn geometry(points: Vec<[f32; 3]>, indices: Vec<u32>, scale: f32) -> DecodedPrimitive {
    DecodedPrimitive {
        positions: points.into_iter().map(|p| p.map(|v| v * scale)).collect(),
        indices,
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    }
}
fn instance(mesh: usize, material: usize, scale: f32, z: f64) -> TraceInstance {
    let mut world = IDENTITY;
    for (axis, column) in world.iter_mut().enumerate().take(3) {
        column[axis] = 1. / f64::from(scale);
    }
    world[3][2] = z;
    TraceInstance {
        mesh,
        material,
        world,
    }
}
fn lambert() -> TraceMaterial {
    TraceMaterial {
        base_color: BASE,
        roughness: 0.3,
        extensions: PbrExtensions {
            specular_weight: 0.,
            ..Default::default()
        },
        ..Default::default()
    }
}
fn camera(half_height: f32) -> TraceCamera {
    TraceCamera {
        position: [0., 0., 0.5],
        target: [0.; 3],
        projection: TraceProjection::Orthographic { half_height },
        ..Default::default()
    }
}
// Wide square: corner cosine is 1/3; old offset-distance approximation self-occludes.
fn shadow_scene(blocker: u32) -> Arc<PreparedScene> {
    let receiver = geometry(
        vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
        vec![0, 1, 2, 0, 2, 3],
        1.,
    );
    let emitter = geometry(
        vec![[-2., -2., 0.], [-2., 2., 0.], [2., 2., 0.], [2., -2., 0.]],
        vec![0, 1, 2, 0, 2, 3],
        1.,
    );
    // World gap fixed independently of production epsilon; float ULP << gap < old 2epsilon.
    let gap = 1e-5_f32;
    let mut input = TraceScene {
        meshes: vec![
            TraceMesh {
                name: "Lambert receiver".into(),
                geometry: receiver,
            },
            TraceMesh {
                name: "wide emitter".into(),
                geometry: emitter,
            },
        ],
        instances: vec![instance(0, 0, 1., 0.), instance(1, 1, 1., 1.)],
        materials: vec![
            lambert(),
            TraceMaterial {
                base_color: [0., 0., 0., 1.],
                metallic: 1.,
                roughness: 0.,
                emissive: [1.; 3],
                ..Default::default()
            },
            TraceMaterial {
                base_color: [0., 0., 0., 1.],
                double_sided: true,
                ..Default::default()
            },
        ],
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            ..Default::default()
        },
        default_camera: camera(0.001),
        ..Default::default()
    };
    if blocker > 0 {
        input.meshes.push(TraceMesh {
            name: "independent near-end opaque blocker".into(),
            geometry: geometry(
                vec![[-2., -2., 0.], [2., -2., 0.], [2., 2., 0.], [-2., 2., 0.]],
                vec![0, 1, 2, 0, 2, 3],
                1.,
            ),
        });
        input.instances.push(instance(
            2,
            2,
            1.,
            1. + if blocker == 1 {
                -f64::from(gap)
            } else {
                f64::from(gap)
            },
        ));
    }
    Arc::new(prepare::prepare(&input).unwrap())
}
fn tick(job: &mut RenderJob, admission: &GpuWorkClient) {
    job.domain.device().poll(wgpu::PollType::Poll).unwrap();
    job.retire_completed().unwrap();
    if !job.needs_encode() {
        admission.withdraw();
        return;
    }
    if !job.domain.has_submission_capacity() {
        return;
    }
    let Some(permit) = admission.try_acquire() else {
        return;
    };
    let mut encoder = job
        .domain
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = job.domain.new_frame().unwrap();
    let Some(batch) = job
        .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
        .unwrap()
    else {
        return;
    };
    job.domain.submit_tracked(encoder.finish(), pins).unwrap();
    let completed = batch.into_completion();
    job.domain.queue().on_submitted_work_done(move || {
        completed();
        drop(permit);
    });
}
fn render(
    domain: &Arc<DeviceResources>,
    admission: &GpuWorkClient,
    scene: &Arc<PreparedScene>,
    abi: TraceAbi,
    debug: u32,
    depth: u32,
    spp: u32,
) -> Arc<TraceImage> {
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        EDGE,
        EDGE,
        spp,
        abi,
    )
    .unwrap();
    job.settings = TraceSettings {
        seed: SEED,
        max_bounces: depth,
        diffuse_bounces: depth,
        glossy_bounces: depth,
        roulette_start: depth + 1,
        debug_mode: debug,
        background_mode: 4,
        ..Default::default()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "shadow endpoint Job watchdog: {abi:?} debug={debug} depth={depth}"
        );
        tick(&mut job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().unwrap().clone();
    assert!(image.samples.iter().all(|&v| v == spp));
    assert_eq!(image.pixels.len(), (EDGE * EDGE) as usize);
    image
}
fn record(
    out: &Path,
    report: &mut String,
    label: &str,
    image: &TraceImage,
    failures: &mut Vec<String>,
) {
    std::fs::write(
        out.join(format!("{label}.rgba32f")),
        bytemuck::cast_slice(&image.pixels),
    )
    .unwrap();
    std::fs::write(
        out.join(format!("{label}.samples-u32")),
        bytemuck::cast_slice(&image.samples),
    )
    .unwrap();
    for (name, values) in [("normal", &image.normals), ("albedo", &image.albedo)] {
        if let Some(values) = values {
            std::fs::write(
                out.join(format!("{label}.{name}-rgb32f")),
                bytemuck::cast_slice(values),
            )
            .unwrap();
        }
    }
    image::save_buffer_with_format(
        out.join(format!("{label}.png")),
        &image.tone_mapped_rgba8(0.),
        EDGE,
        EDGE,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .unwrap();
    let finite = image.pixels.iter().flatten().all(|v| v.is_finite());
    writeln!(
        report,
        "{label}: mean={:?} finite={finite} invalid={} diagnostic=0x{:x}",
        mean(image),
        image.invalid_samples,
        image.diagnostics.bits()
    )
    .unwrap();
    if !finite || image.invalid_samples != 0 || image.diagnostics.bits() != 0 {
        failures.push(format!("{label}: invalid/numeric image"));
    }
    std::fs::write(out.join("capture.txt"), report.as_bytes()).unwrap();
}
fn mean(image: &TraceImage) -> [f64; 3] {
    std::array::from_fn(|c| {
        image.pixels.iter().map(|p| f64::from(p[c])).sum::<f64>() / image.pixels.len() as f64
    })
}

fn factor(steps: usize) -> f64 {
    let step = 4. / steps as f64;
    let mut sum = 0.;
    for yi in 0..steps {
        for xi in 0..steps {
            let x = -2. + (xi as f64 + 0.5) * step;
            let y = -2. + (yi as f64 + 0.5) * step;
            let r2 = x * x + y * y + 1.;
            sum += 1. / (std::f64::consts::PI * r2 * r2);
        }
    }
    sum * step * step
}
#[test]
fn independent_wide_square_integral_converges() {
    assert!((factor(512) - factor(256)).abs() < 1e-5);
    assert!((factor(512) - 0.8310289904190817).abs() < 1e-12);
    assert!(1e-5_f32 > 16. * f32::EPSILON);
}
#[test]
#[ignore = "actual GPU shadow endpoint baseline; serialize both ABIs"]
fn wide_square_and_real_near_endpoint_blockers_two_abis() {
    let out = output("core");
    let mut report = String::from(
        "32x32 64SPP seed137 pure Lambert wide square halfwidth2 height1; near-end gap1e-5\n",
    );
    let mut failures = vec![];
    let expected = BASE[..3]
        .iter()
        .map(|v| f64::from(*v) * factor(512))
        .collect::<Vec<_>>();
    writeln!(report, "independent f64 expected={expected:?}").unwrap();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scheduler = domain.shared(GpuWorkScheduler::default);
        let admission = scheduler.register(GpuWorkPriority::Interactive);
        for blocker in 0..3 {
            for depth in [1, 2] {
                let image = render(
                    &domain,
                    &admission,
                    &shadow_scene(blocker),
                    abi,
                    0,
                    depth,
                    64,
                );
                let label = format!("{abi:?}-blocker{blocker}-depth{depth}");
                record(&out, &mut report, &label, &image, &mut failures);
                let measured = mean(&image);
                for c in 0..3 {
                    if blocker != 1 && (measured[c] - expected[c]).abs() > 0.02 * expected[c] + 2e-4
                    {
                        failures.push(format!(
                            "{label}: channel{c} measured={} expected={}",
                            measured[c], expected[c]
                        ));
                    }
                    if blocker == 1 && measured[c].abs() > 2e-4 {
                        failures.push(format!(
                            "{label}: real blocker leaked channel{c}={}",
                            measured[c]
                        ));
                    }
                }
            }
        }
    }
    writeln!(report, "failures={failures:#?}").unwrap();
    std::fs::write(out.join("capture.txt"), report).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}
