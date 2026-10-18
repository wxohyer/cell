//! Actual two-ABI scale-expression gates for geometric normals and mesh emission.
//! The normal-scene gate excludes self emission. The emitter scene is black except
//! for a mesh behind the primary camera: depth one is NEE only, depth two uses
//! NEE plus non-delta BSDF-hit emission/MIS. Scale equivalence is not a general
//! radiometric proof; a separate f64 Lambert area integral prevents empty success.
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
fn scales() -> [(&'static str, f32); 3] {
    [
        ("reference", 1.),
        ("binary-tiny", 2.0_f32.powi(-50)),
        ("decimal-tiny", 1e-15),
    ]
}
fn output(subdirectory: &str) -> PathBuf {
    let root = std::env::var_os("CELL_PATHTRACE_SCALE_FIX_CAPTURE_DIR")
        .map(PathBuf::from)
        .expect("set CELL_PATHTRACE_SCALE_FIX_CAPTURE_DIR under /Volumes/App/codex");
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
            .expect("scale-expression gate needs actual GPU");
        eprintln!("scaled-emission {abi:?}: {:?}", adapter.get_info());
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
fn lit_triangle(scale: f32) -> Arc<PreparedScene> {
    let input = TraceScene {
        meshes: vec![TraceMesh {
            name: "non-emissive geometric normal".into(),
            geometry: geometry(
                vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                vec![0, 1, 2],
                scale,
            ),
        }],
        instances: vec![instance(0, 0, scale, 0.)],
        materials: vec![lambert()],
        lights: vec![TraceLight::Directional {
            direction: [0., 0., -1.],
            radiance: [1., 0.75, 0.5],
        }],
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            ..Default::default()
        },
        default_camera: camera(1.25),
        ..Default::default()
    };
    let p = prepare::prepare(&input).unwrap();
    assert_eq!(p.triangle_count(), 1);
    Arc::new(p)
}
// At height1 and half-width1 the minimum direct-light cosine is1/sqrt(3),
// above the existing normal-offset/2epsilon shadow endpoint boundary. The wider
// half-width2 trial and its independent visibility diagnosis remain archived.
fn emitter_scene(scale: f32) -> Arc<PreparedScene> {
    let input = TraceScene {
        meshes: vec![
            TraceMesh {
                name: "fixed ordinary Lambert receiver".into(),
                geometry: geometry(
                    vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                    vec![0, 1, 2, 0, 2, 3],
                    1.,
                ),
            },
            TraceMesh {
                name: "scaled mesh emitter behind camera".into(),
                geometry: geometry(
                    vec![[-1., -1., 0.], [-1., 1., 0.], [1., 1., 0.], [1., -1., 0.]],
                    vec![0, 1, 2, 0, 2, 3],
                    scale,
                ),
            },
        ],
        instances: vec![instance(0, 0, 1., 0.), instance(1, 1, scale, 1.)],
        materials: vec![
            lambert(),
            TraceMaterial {
                base_color: [0., 0., 0., 1.],
                metallic: 1.,
                roughness: 0.,
                emissive: [1.; 3],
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
    let p = prepare::prepare(&input).unwrap();
    assert_eq!(p.triangle_count(), 4);
    assert_eq!(p.instance_count(), 2);
    Arc::new(p)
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
            "scale Job watchdog: {abi:?} debug={debug} depth={depth}"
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
fn compare(
    report: &mut String,
    label: &str,
    reference: &TraceImage,
    candidate: &TraceImage,
    failures: &mut Vec<String>,
) {
    let mut maximum = 0_f32;
    let mut l1 = 0_f64;
    let mut total = 0_f64;
    for (a, b) in reference.pixels.iter().zip(&candidate.pixels) {
        for (&a, &b) in a.iter().zip(b) {
            maximum = maximum.max((a - b).abs());
            l1 += f64::from((a - b).abs());
            total += f64::from(a.abs());
        }
    }
    let relative = l1 / total.max(1e-20);
    writeln!(
        report,
        "{label}: scale max_rgba_delta={maximum:e} relative_l1={relative:e}"
    )
    .unwrap();
    if maximum > 3e-4 || relative > 3e-4 {
        failures.push(format!(
            "{label}: scale expression changed image max={maximum:e} relative={relative:e}"
        ));
    }
}

#[test]
#[ignore = "actual two-ABI non-emissive scaled geometry; serialize GPU"]
fn tiny_nonemissive_geometry_retains_direct_light_and_surface_normals_two_abis() {
    let out = output("nonemissive");
    let mut report = String::from(
        "32x32 SPP8 seed137 non-emissive triangle; directional light only; no authored normals\n",
    );
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scheduler = domain.shared(GpuWorkScheduler::default);
        let admission = scheduler.register(GpuWorkPriority::Interactive);
        for (debug, mode) in [(0, "beauty"), (1, "surface-normal")] {
            let mut reference: Option<Arc<TraceImage>> = None;
            for (label, scale) in scales() {
                let image = render(&domain, &admission, &lit_triangle(scale), abi, debug, 1, 8);
                let label = format!("{abi:?}-{mode}-{label}");
                record(&out, &mut report, &label, &image, &mut failures);
                if let Some(before) = &reference {
                    compare(&mut report, &label, before, &image, &mut failures);
                } else {
                    assert!(
                        mean(&image).iter().any(|&v| v > 0.01),
                        "lit nonempty reference"
                    );
                    if debug == 0 {
                        let normals = image.normals.as_ref().unwrap();
                        let hit = normals.iter().filter(|n| n[2] > 0.9).count();
                        assert!(
                            hit > 250 && hit < 500,
                            "nonempty geometric normal guide {hit}"
                        );
                    }
                    reference = Some(image);
                }
            }
        }
    }
    writeln!(report, "failures={failures:#?}").unwrap();
    std::fs::write(out.join("capture.txt"), report).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

// Independent f64 midpoint area integral of cos(receiver)*cos(emitter)/(PI*r^2).
// The primary footprint half-height .001 changes this center value by much less
// than the fixed 2% stochastic acceptance window; no renderer image is the oracle.
fn lambert_square_factor(steps: usize) -> f64 {
    let step = 2. / steps as f64;
    let mut integral = 0.;
    for y in 0..steps {
        for x in 0..steps {
            let x = -1. + (x as f64 + 0.5) * step;
            let y = -1. + (y as f64 + 0.5) * step;
            let r2 = x * x + y * y + 1.;
            integral += 1. / (std::f64::consts::PI * r2 * r2);
        }
    }
    integral * step * step
}

#[test]
#[ignore = "actual two-ABI scaled mesh emitter NEE and non-delta MIS; serialize GPU"]
fn tiny_mesh_emitters_preserve_nee_and_bsdf_hit_mis_two_abis() {
    let out = output("mesh-emitter");
    let mut report = String::from(
        "32x32 SPP64 seed137 black environment; ordinary fixed Lambert receiver; only mesh emitter behind primary camera\n",
    );
    let factor = lambert_square_factor(512);
    assert!((factor - lambert_square_factor(256)).abs() < 1e-5);
    let expected = [BASE[0], BASE[1], BASE[2]].map(|v| f64::from(v) * factor);
    writeln!(
        report,
        "f64_center_Lambert_target={expected:?} factor={factor}"
    )
    .unwrap();
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scheduler = domain.shared(GpuWorkScheduler::default);
        let admission = scheduler.register(GpuWorkPriority::Interactive);
        let mut direct_reference = None;
        for depth in [1, 2] {
            let mut reference: Option<Arc<TraceImage>> = None;
            for (variant, scale) in scales() {
                let image = render(
                    &domain,
                    &admission,
                    &emitter_scene(scale),
                    abi,
                    0,
                    depth,
                    64,
                );
                let label = format!("{abi:?}-depth{depth}-{variant}");
                record(&out, &mut report, &label, &image, &mut failures);
                let measured = mean(&image);
                for c in 0..3 {
                    if (measured[c] - expected[c]).abs() > 0.02 * expected[c] + 2e-4 {
                        failures.push(format!(
                            "{label}: Lambert energy channel{c} observed={} target={}",
                            measured[c], expected[c]
                        ));
                    }
                }
                if let Some(before) = &reference {
                    compare(&mut report, &label, before, &image, &mut failures);
                } else {
                    assert!(
                        measured.iter().all(|&v| v > 0.1),
                        "nonzero direct/MIS reference"
                    );
                    let normals = image.normals.as_ref().unwrap();
                    assert!(
                        normals.iter().all(|n| n[2] > 0.99),
                        "primary rays see receiver, never emitter"
                    );
                    if depth == 1 {
                        direct_reference = Some(image.clone());
                    } else {
                        let first = direct_reference.as_ref().unwrap();
                        let differing = first
                            .pixels
                            .iter()
                            .zip(&image.pixels)
                            .filter(|(a, b)| {
                                a.iter().zip(*b).take(3).any(|(a, b)| (a - b).abs() > 1e-5)
                            })
                            .count();
                        writeln!(
                            report,
                            "{abi:?}: depth1_vs_depth2_pixels_over_1e-5={differing}"
                        )
                        .unwrap();
                        assert!(
                            differing > (EDGE * EDGE / 2) as usize,
                            "MIS and BSDF continuation must execute a different estimator"
                        );
                    }
                    reference = Some(image);
                }
            }
        }
    }
    writeln!(report, "failures={failures:#?}").unwrap();
    std::fs::write(out.join("capture.txt"), report).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

// Numerical probe adapters below supply only frozen records and a selected-light
// probability. They do not stand in for PreparedScene packing or ABI uploads.
// emissive_pdf and all its geometry helpers are extracted verbatim from each
// production ABI source; the Job test above covers real packing and transport.
fn declaration(source: &str, marker: &str) -> String {
    let start = source
        .find(marker)
        .unwrap_or_else(|| panic!("missing production {marker}"));
    let open = start + source[start..].find('{').unwrap();
    let mut balance = 0;
    for (offset, byte) in source.as_bytes()[open..].iter().enumerate() {
        match byte {
            b'{' => balance += 1,
            b'}' => {
                balance -= 1;
                if balance == 0 {
                    return source[start..open + offset + 1].to_owned();
                }
            }
            _ => {}
        }
    }
    panic!("unclosed production declaration {marker}");
}
fn pdf_probe_source(abi: TraceAbi) -> String {
    let production = render::pathtrace::shader_sources_for_abi(abi)[0].1;
    let mut source = String::from("const NONE:u32=0xffffffffu;\n");
    source.push_str(
        production
            .lines()
            .find(|line| line.starts_with("alias ShadowQPoint="))
            .expect("production Ray endpoint type"),
    );
    source.push('\n');
    for name in [
        "Triangle",
        "Instance",
        "TextureBinding",
        "Material",
        "Light",
        "Hit",
        "Ray",
        "Parameters",
    ] {
        writeln!(
            source,
            "{}",
            declaration(production, &format!("struct {name} {{"))
        )
        .unwrap();
    }
    for name in [
        "point_ray",
        "safe_normalize",
        "vector",
        "max_abs3",
        "geometry_scale_risk",
        "geometry_scale",
        "geometric_normal",
        "emissive_pdf",
        "power_heuristic",
    ] {
        let marker = format!("fn {name}(");
        if production.contains(&marker) {
            writeln!(source, "{}", declaration(production, &marker)).unwrap();
        }
    }
    source.push_str(
        r#"
var<private> p:Parameters;
var<private> triangles:array<Triangle,1>;
var<private> fixture_instance:Instance;
var<private> fixture_material:Material;
var<private> fixture_light:Light;
fn load_instance(index:u32)->Instance {return fixture_instance;}
fn load_material(index:u32)->Material {return fixture_material;}
fn load_light(index:u32)->Light {return fixture_light;}
fn light_probability(index:u32)->f32 {return 1.0;}
@group(0) @binding(0) var<storage,read_write> observed:array<vec4<f32>>;
@compute @workgroup_size(1) fn observe_pdf(@builtin(global_invocation_id) invocation:vec3<u32>) {
 let row=invocation.x;if row>=3u {return;}
 var scale=1.0;if row==1u {scale=0.0000000000000008881784197001252;}
 if row==2u {scale=1e-15;}
 triangles[0].positions[0]=vec4<f32>(0.0);
 triangles[0].positions[1]=vec4<f32>(0.0,2.0*scale,0.0,0.0);
 triangles[0].positions[2]=vec4<f32>(2.0*scale,0.0,0.0,0.0);
 fixture_instance.normal[0]=vec4<f32>(scale,0.0,0.0,0.0);
 fixture_instance.normal[1]=vec4<f32>(0.0,scale,0.0,0.0);
 fixture_instance.normal[2]=vec4<f32>(0.0,0.0,scale,0.0);
 fixture_material.flags=vec4<u32>(0u);
 fixture_light.header=vec4<u32>(4u,0u,0u,bitcast<u32>(1.0));
 fixture_light.emission=vec4<f32>(1.0,1.0,1.0,2.0);
 p.misc=vec4<u32>(0u,0u,1u,0u);p.state=vec4<u32>(0u);
 let hit=Hit(1.0,vec2<f32>(0.25),0u,0u,0xffffffffu,1u);
 let ray=point_ray(vec3<f32>(0.0),vec3<f32>(0.0,0.0,1.0),0u);
 let pdf=emissive_pdf(hit,ray);
 let bsdf_pdf=0.3183098861837907;
 let weight=power_heuristic(bsdf_pdf,pdf);
 observed[row]=vec4<f32>(pdf,weight,scale,1.0);
}
"#,
    );
    source
}

#[test]
fn scaled_emissive_pdf_probe_parses_actual_production_functions_for_both_abis() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let source = pdf_probe_source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{abi:?}: {}", error.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{abi:?}: {error:?}"));
    }
}

#[test]
#[ignore = "actual GPU production emissive_pdf numeric probe with explicit record adapters"]
fn production_emissive_pdf_and_positive_bsdf_mis_weight_ignore_local_scale_two_abis() {
    let out = output("pdf-probe");
    let mut report = String::from(
        "Production emissive_pdf; fixture record adapters, no PreparedScene ABI claim. One world-area2 triangle at distance1, normal-Z, choose probability1 => PDF0.5. BSDF pdf1/PI.\n",
    );
    let expected_pdf = 0.5_f64;
    let bsdf = 1. / std::f64::consts::PI;
    let expected_weight = bsdf * bsdf / (bsdf * bsdf + expected_pdf * expected_pdf);
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let source = pdf_probe_source(abi);
        std::fs::write(out.join(format!("{abi:?}-probe.wgsl")), &source).unwrap();
        let module = domain
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("production scaled emissive_pdf numeric probe"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = domain
            .device()
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("observe_pdf"),
                compilation_options: Default::default(),
                cache: None,
            });
        let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 3 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 3 * 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group = domain
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(3, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffer, 0, &readback, 0, 3 * 16);
        let pins = domain.new_frame().unwrap();
        domain.submit_tracked(encoder.finish(), pins).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                sender.send(result).unwrap()
            });
        domain
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(30)),
            })
            .unwrap();
        receiver
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
        for ((name, _), value) in scales().iter().zip(values) {
            writeln!(report,"{abi:?}-{name}: pdf={} positive_bsdf_emission_MIS_weight={} expected_pdf={expected_pdf} expected_weight={expected_weight}",value[0],value[1]).unwrap();
            if !value.iter().all(|v| v.is_finite())
                || (f64::from(value[0]) - expected_pdf).abs() > 2e-6
                || (f64::from(value[1]) - expected_weight).abs() > 2e-6
            {
                failures.push(format!(
                    "{abi:?}-{name}: production emitter PDF/MIS weight wrong {value:?}"
                ));
            }
        }
        drop(mapped);
        readback.unmap();
    }
    writeln!(report, "failures={failures:#?}").unwrap();
    std::fs::write(out.join("capture.txt"), report).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

// Recreates the original analytic mirror parameters in Core without depending
// on an old QA Project or a reference image. Decimal f64 [.3,.6,.9] remains the
// oracle, not narrowed f32 input or a previous renderer's accumulated pixels.
fn analytic_mirror_scene() -> Arc<PreparedScene> {
    Arc::new(
        prepare::prepare(&TraceScene {
            name: "original mirror analytic gate 64x64 64SPP seed0".into(),
            meshes: vec![TraceMesh {
                name: "normal-incidence mirror larger than orthographic view".into(),
                geometry: geometry(
                    vec![[-2., -2., 0.], [2., -2., 0.], [2., 2., 0.], [-2., 2., 0.]],
                    vec![0, 1, 2, 0, 2, 3],
                    1.,
                ),
            }],
            instances: vec![instance(0, 0, 1., 0.)],
            materials: vec![TraceMaterial {
                base_color: [0.3, 0.6, 0.9, 1.],
                metallic: 1.,
                roughness: 0.,
                ..Default::default()
            }],
            environment: TraceEnvironment {
                pixels: vec![[1.; 3]],
                ..Default::default()
            },
            default_camera: TraceCamera {
                position: [0., 0., 2.],
                target: [0.; 3],
                projection: TraceProjection::Orthographic { half_height: 1. },
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap(),
    )
}
fn render_analytic_mirror(
    domain: &Arc<DeviceResources>,
    admission: &GpuWorkClient,
    scene: &Arc<PreparedScene>,
    abi: TraceAbi,
) -> Arc<TraceImage> {
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        scene.clone(),
        scene.default_camera(),
        64,
        64,
        64,
        abi,
    )
    .unwrap();
    job.settings = TraceSettings {
        seed: 0,
        ..Default::default()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "original mirror Job watchdog {abi:?}"
        );
        tick(&mut job, admission);
        std::thread::sleep(Duration::from_millis(1));
    }
    job.image
        .as_ref()
        .expect("real completed mirror readback")
        .clone()
}

#[test]
#[ignore = "actual two-ABI original mirror maxAbs3e-7 gate; serialize GPU"]
fn original_mirror_64spp_seed0_preserves_decimal_analytic_gate_two_abis() {
    use sha2::{Digest, Sha256};
    let out = output("original-mirror-gate");
    let expected = [0.3_f64, 0.6, 0.9];
    let limit = 3e-7_f64;
    let scene = analytic_mirror_scene();
    let mut report = String::from(
        "original analytic mirror gate: 64x64 64SPP seed0 metal1 rough0 base [.3,.6,.9] unit-white HDR ortho [0,0,2] toward0 no denoise; expected decimal f64 [.3,.6,.9], unchanged maxAbs<=3e-7. Core fixture, no claim of author Project/Blender producer validation.\n",
    );
    let mut failures = vec![];
    let mut reference: Option<Arc<TraceImage>> = None;
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scheduler = domain.shared(GpuWorkScheduler::default);
        let admission = scheduler.register(GpuWorkPriority::Interactive);
        let image = render_analytic_mirror(&domain, &admission, &scene, abi);
        assert_eq!((image.width, image.height), (64, 64));
        assert_eq!(image.pixels.len(), 64 * 64);
        assert_eq!(image.samples.len(), 64 * 64);
        let prefix = format!("{abi:?}");
        std::fs::write(
            out.join(format!("{prefix}.rgba32f")),
            bytemuck::cast_slice(&image.pixels),
        )
        .unwrap();
        std::fs::write(
            out.join(format!("{prefix}.samples-u32")),
            bytemuck::cast_slice(&image.samples),
        )
        .unwrap();
        image::save_buffer_with_format(
            out.join(format!("{prefix}.png")),
            &image.tone_mapped_rgba8(0.),
            64,
            64,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        let mut maximum = 0_f64;
        let mut numeric = false;
        let mut alpha_one = true;
        for pixel in &image.pixels {
            numeric |= !pixel.iter().all(|v| v.is_finite());
            alpha_one &= pixel[3] == 1.;
            for channel in 0..3 {
                maximum = maximum.max((f64::from(pixel[channel]) - expected[channel]).abs());
            }
        }
        let samples64 = image.samples.iter().all(|&v| v == 64);
        let shader = render::pathtrace::shader_sources_for_abi(abi)[0].1;
        writeln!(report,"{abi:?}: maxAbs={maximum:e} limit={limit:e} expected_f64={expected:?} first_actual={:?} alpha_one={alpha_one} samples64={samples64} nonfinite={numeric} invalid={} diagnostics=0x{:x} producer_shader_sha256={:x}",image.pixels[0],image.invalid_samples,image.diagnostics.bits(),Sha256::digest(shader.as_bytes())).unwrap();
        if maximum > limit
            || numeric
            || !alpha_one
            || !samples64
            || image.invalid_samples != 0
            || image.diagnostics.bits() != 0
        {
            failures.push(format!("{abi:?}: original mirror gate failed maxAbs={maximum:e}, limit={limit:e}, alpha1={alpha_one}, samples64={samples64}, nonfinite={numeric}, invalid={},diagnostic={}",image.invalid_samples,image.diagnostics.bits()));
        }
        if let Some(before) = &reference {
            let exact = before
                .pixels
                .iter()
                .zip(&image.pixels)
                .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits));
            writeln!(report, "two_ABI_exact_RGBA={exact}").unwrap();
            if !exact {
                failures.push("original mirror ABI pixels differ".into());
            }
        } else {
            reference = Some(image);
        }
        std::fs::write(out.join("capture.txt"), report.as_bytes()).unwrap();
    }
    writeln!(report, "failures={failures:#?}").unwrap();
    eprintln!("{report}");
    std::fs::write(out.join("capture.txt"), report).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}
