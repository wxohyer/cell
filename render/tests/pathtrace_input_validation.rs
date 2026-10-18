//! Input validation regression through prepare, production WGSL and
//! tracked RenderJob completion. This is an actual-device test, run explicitly
//! with --ignored --exact --nocapture --test-threads=1.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]

use cell_3d::asset::DecodedPrimitive;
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
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const EDGE: u32 = 32;
const SPP: u32 = 8;
const SEED: u32 = 137;

fn domain(slots: u32) -> (Arc<DeviceResources>, String) {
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
            .expect("input-validation regression requires a real compute adapter");
        let adapter_description = format!("{:?}", adapter.get_info());
        let mut profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .expect("adapter supports requested storage-buffer ABI");
        profile.limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("input validation exact ABI"),
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .expect("create exact ABI device");
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
        (
            DeviceResources::new(instance, device, queue, Default::default()),
            adapter_description,
        )
    })
}

fn source(normal: [f32; 3], light: TraceLight, half_width: f32) -> TraceScene {
    TraceScene {
        name: "finite normal/light validation".into(),
        meshes: vec![TraceMesh {
            name: "non-emissive opaque triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![
                    [-half_width, -half_width, 0.],
                    [half_width, -half_width, 0.],
                    [0., half_width, 0.],
                ],
                normals: Some(vec![normal; 3]),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [0.7, 0.4, 0.2, 1.],
            roughness: 0.7,
            emissive: [0.; 3],
            ..Default::default()
        }],
        lights: vec![light],
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            ..Default::default()
        },
        default_camera: TraceCamera {
            position: [0., 0., 3.],
            target: [0.; 3],
            projection: TraceProjection::Orthographic { half_height: 1.25 },
            ..Default::default()
        },
        ..Default::default()
    }
}

fn directional(direction: [f32; 3]) -> TraceLight {
    TraceLight::Directional {
        direction,
        radiance: [2., 1.5, 1.],
    }
}
fn spot(direction: [f32; 3]) -> TraceLight {
    TraceLight::Spot {
        position: [0., 0., 3.],
        direction,
        intensity: [30., 24., 18.],
        range: None,
        inner_angle: 0.25,
        outer_angle: 0.6,
    }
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
    let mut budget = FrameResourceBudget::default();
    let Some(batch) = job
        .encode_next(&mut encoder, &mut pins, &mut budget)
        .unwrap()
    else {
        return;
    };
    job.domain.submit_tracked(encoder.finish(), pins).unwrap();
    let complete = batch.into_completion();
    job.domain.queue().on_submitted_work_done(move || {
        complete();
        drop(permit);
    });
}

fn render(
    domain: &Arc<DeviceResources>,
    admission: &GpuWorkClient,
    prepared: &Arc<PreparedScene>,
    abi: TraceAbi,
    camera: TraceCamera,
) -> Arc<TraceImage> {
    let validation = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let candidate = RenderJob::new_with_abi(
        domain.clone(),
        prepared.clone(),
        camera,
        EDGE,
        EDGE,
        SPP,
        abi,
    );
    domain.device().poll(wgpu::PollType::Poll).unwrap();
    assert!(
        pollster::block_on(validation.pop()).is_none(),
        "pipeline validation"
    );
    let mut job = candidate.unwrap();
    assert_eq!(job.actual_abi(), abi);
    job.tile_pixels = 257;
    job.settings = TraceSettings {
        seed: SEED,
        max_bounces: 1,
        diffuse_bounces: 1,
        glossy_bounces: 1,
        roulette_start: 2,
        debug_mode: 0,
        background_mode: 4,
        ..Default::default()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "GPU timeout: {abi:?} spp={} pending={} upload={:?}",
            job.completed_spp(),
            job.pending(),
            job.tracer.preparation_progress()
        );
        tick(&mut job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
    let image = job.image.as_ref().expect("real completed readback").clone();
    assert_eq!(image.samples.len(), (EDGE * EDGE) as usize);
    assert!(image.samples.iter().all(|&n| n == SPP));
    image
}

fn save(out: &Path, label: &str, image: &TraceImage) {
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
    let preview: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| {
            [p[0], p[1], p[2]].map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8)
        })
        .collect();
    image::save_buffer(
        out.join(format!("{label}.png")),
        &preview,
        EDGE,
        EDGE,
        image::ColorType::Rgb8,
    )
    .unwrap();
    if let Some(albedo) = &image.albedo {
        std::fs::write(
            out.join(format!("{label}.albedo-rgb32f")),
            bytemuck::cast_slice(albedo),
        )
        .unwrap();
    }
    if let Some(normals) = &image.normals {
        std::fs::write(
            out.join(format!("{label}.normals-rgb32f")),
            bytemuck::cast_slice(normals),
        )
        .unwrap();
    }
}

fn record(report: &mut String, label: &str, image: &TraceImage) {
    let covered = image.pixels.iter().filter(|p| p[3] > 0.).count();
    let energy: f64 = image
        .pixels
        .iter()
        .map(|p| f64::from(p[0] + p[1] + p[2]))
        .sum();
    writeln!(
        report,
        "{label}: covered={covered}; rgb_sum={energy}; invalid={}; diagnostics=0x{:x}",
        image.invalid_samples,
        image.diagnostics.bits()
    )
    .unwrap();
    assert!(
        covered > 80,
        "{label}: reference/candidate must visibly hit the triangle"
    );
    assert!(
        energy > 1.,
        "{label}: non-emissive triangle must actually receive its light"
    );
    assert_eq!(image.invalid_samples, 0, "{label}");
    assert_eq!(image.diagnostics.bits(), 0, "{label}");
    assert!(
        image.pixels.iter().flatten().all(|v| v.is_finite()),
        "{label}"
    );
    for guide in [
        image.albedo.as_ref().unwrap(),
        image.normals.as_ref().unwrap(),
    ] {
        assert!(
            guide.iter().flatten().all(|v| v.is_finite()),
            "{label}: finite beauty guides"
        );
        assert!(
            guide.iter().flatten().any(|v| v.abs() > 0.1),
            "{label}: nonempty beauty guide"
        );
    }
}

fn compare(report: &mut String, label: &str, control: &TraceImage, candidate: &TraceImage) {
    let mut max_delta = 0_f32;
    let mut l1 = 0_f64;
    let mut energy = 0_f64;
    for (a, b) in control.pixels.iter().zip(&candidate.pixels) {
        for (a, b) in a.iter().zip(b) {
            max_delta = max_delta.max((a - b).abs());
            l1 += f64::from((a - b).abs());
            energy += f64::from(a.abs());
        }
    }
    let relative_l1 = l1 / energy;
    writeln!(
        report,
        "{label}: max_rgba_delta={max_delta:e}; relative_l1={relative_l1:e}"
    )
    .unwrap();
    assert!(
        max_delta <= 2e-5 && relative_l1 <= 1e-5,
        "{label}: changed rendered result; max={max_delta:e}; rel_l1={relative_l1:e}"
    );
}

#[test]
#[ignore = "requires actual GPU; writes captures to CELL_PATHTRACE_INPUT_CAPTURE_DIR"]
fn finite_vectors_and_projection_domains_render_in_both_abis() {
    let out = std::env::var_os("CELL_PATHTRACE_INPUT_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .expect(
            "set CELL_PATHTRACE_INPUT_CAPTURE_DIR to a task directory under /Volumes/App/codex",
        );
    std::fs::create_dir_all(&out).unwrap();
    let mut report = format!(
        "32x32; SPP={SPP}; seed={SEED}; non-emissive opaque triangle; black environment; controls are fixed before candidates\n"
    );
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let (domain, adapter) = domain(slots);
        writeln!(report, "{abi:?}; exact_slots={slots}; adapter={adapter}").unwrap();
        eprintln!("{abi:?}: {adapter}");
        let scheduler = domain.shared(GpuWorkScheduler::default);
        let admission = scheduler.register(GpuWorkPriority::Interactive);
        // Same scene and same light, changing only normal magnitude. Directional
        // and Spot candidates change only direction magnitude, never intensity.
        let variants = [
            (
                "directional-control",
                [1., 0., 1.],
                directional([0., 0., -1.]),
                None,
            ),
            (
                "large-normal",
                [1e30, 0., 1e30],
                directional([0., 0., -1.]),
                Some(0),
            ),
            (
                "large-directional",
                [1., 0., 1.],
                directional([0., 0., -1e30]),
                Some(0),
            ),
            ("spot-control", [1., 0., 1.], spot([0., 0., -1.]), None),
            ("large-spot", [1., 0., 1.], spot([0., 0., -1e30]), Some(3)),
        ];
        let mut images: Vec<Arc<TraceImage>> = vec![];
        for (label, normal, light, control) in variants {
            let input = source(normal, light, 1.);
            let scene =
                Arc::new(prepare::prepare(&input).unwrap_or_else(|e| panic!("{label}: {e}")));
            let image = render(&domain, &admission, &scene, abi, scene.default_camera());
            let label = format!("{abi:?}-{label}");
            save(&out, &label, &image);
            record(&mut report, &label, &image);
            if let Some(control) = control {
                compare(&mut report, &label, &images[control], &image);
            }
            images.push(image);
            std::fs::write(out.join("capture.txt"), &report).unwrap();
        }
        // Control already uses the public Core camera FOV .5, which frame accepts.
        // Its prepared scene carries an unrelated valid default FOV 45. Candidate
        // moves the exact same camera into prepare; geometry/light do not change.
        let mut fov_source = source([0., 0., 1.], directional([0., 0., -1.]), 0.01);
        let narrow = TraceCamera {
            position: [0., 0., 3.],
            target: [0.; 3],
            fov_y: 0.5,
            projection: TraceProjection::Perspective,
            ..Default::default()
        };
        fov_source.default_camera = TraceCamera {
            fov_y: 45.,
            ..narrow
        };
        let control = Arc::new(prepare::prepare(&fov_source).unwrap());
        let control_image = render(&domain, &admission, &control, abi, narrow);
        let label = format!("{abi:?}-fov-half-control");
        save(&out, &label, &control_image);
        record(&mut report, &label, &control_image);
        fov_source.default_camera = narrow;
        let candidate = Arc::new(
            prepare::prepare(&fov_source).expect("prepare accepts Core perspective FOV .5"),
        );
        let candidate_image = render(
            &domain,
            &admission,
            &candidate,
            abi,
            candidate.default_camera(),
        );
        let label = format!("{abi:?}-fov-half-prepared");
        save(&out, &label, &candidate_image);
        record(&mut report, &label, &candidate_image);
        compare(&mut report, &label, &control_image, &candidate_image);
        std::fs::write(out.join("capture.txt"), &report).unwrap();
        // Orthographic projection ignores the saved perspective FOV. Both
        // preparations and actual Job cameras differ only in this unused field.
        let mut ortho_source = source([0., 0., 1.], directional([0., 0., -1.]), 1.);
        let control = Arc::new(prepare::prepare(&ortho_source).unwrap());
        let control_image = render(&domain, &admission, &control, abi, control.default_camera());
        let label = format!("{abi:?}-orthographic-control");
        save(&out, &label, &control_image);
        record(&mut report, &label, &control_image);
        ortho_source.default_camera.fov_y = 0.;
        let candidate = Arc::new(
            prepare::prepare(&ortho_source).expect("orthographic ignores unused perspective FOV 0"),
        );
        let candidate_image = render(
            &domain,
            &admission,
            &candidate,
            abi,
            candidate.default_camera(),
        );
        let label = format!("{abi:?}-orthographic-unused-fov-zero");
        save(&out, &label, &candidate_image);
        record(&mut report, &label, &candidate_image);
        compare(&mut report, &label, &control_image, &candidate_image);
        std::fs::write(out.join("capture.txt"), &report).unwrap();
    }
    eprintln!("{report}");
}
