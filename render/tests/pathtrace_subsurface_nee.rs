#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Frozen physical gates for homogeneous volume next-event estimation.
//! Formal public RenderJob only. The independent f64 point reference integrates
//! the radiative transfer equation, and never calls WGSL/helper formula mirrors.
use cell_3d::{asset::*, render_recipe::RecipeSampling};
use render::{
    core::{
        device_profile::{self, GpuRequirements},
        device_resources::DeviceResources,
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
    },
    pathtrace::{
        TraceAbi,
        input::*,
        job::RenderJob,
        prepare,
        tracer::{TraceImage, TraceSettings, TraceTransportSpecialization},
    },
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const WIDTH: u32 = 32;
const SPP: u32 = 256;
const ROI: [u32; 4] = [8, 8, 24, 24];
const ABSOLUTE_MEAN_GATE: f64 = 0.015;
const GATES: &str = include_str!("fixtures/subsurface-nee-v1/cases-and-gates.json");
fn cube() -> DecodedPrimitive {
    DecodedPrimitive {
        positions: vec![
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5,
            4, 3, 7, 6, 3, 6, 2,
        ],
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    }
}
fn transform(scale: f64, translation: [f64; 3]) -> Matrix4 {
    let mut m = IDENTITY;
    for i in 0..3 {
        m[i][i] = scale;
        m[3][i] = translation[i];
    }
    m
}

fn body(albedo: [f32; 3], radius: [f64; 3], g: f64, weight: f64, ior: f64) -> TraceMaterial {
    let mut m = TraceMaterial {
        name: "homogeneous volume".into(),
        base_color: [albedo[0], albedo[1], albedo[2], 1.],
        roughness: 0.,
        double_sided: true,
        ..Default::default()
    };
    m.extensions.ior = ior;
    m.extensions.subsurface.weight = weight;
    m.extensions.subsurface.radius = radius;
    m.extensions.subsurface.anisotropy = g;
    m
}
fn scene(material: TraceMaterial, white: bool) -> TraceScene {
    TraceScene {
        name: "pre-registered subsurface NEE".into(),
        meshes: vec![TraceMesh {
            name: "outward closed cube".into(),
            geometry: cube(),
        }],
        materials: vec![material],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        environment: TraceEnvironment {
            pixels: vec![if white { [1.; 3] } else { [0.; 3] }],
            ..Default::default()
        },
        default_camera: TraceCamera {
            position: [0., 0., 6.],
            target: [0.; 3],
            near: 0.01,
            projection: TraceProjection::Orthographic { half_height: 0.8 },
            ..Default::default()
        },
        ..Default::default()
    }
}
fn area(source: &mut TraceScene, mesh: bool) {
    if !mesh {
        source.lights.push(TraceLight::Rectangle {
            corner: [4., -1., -1.],
            u: [0., 0., 2.],
            v: [0., 2., 0.],
            radiance: [100.; 3],
        });
    } else {
        let idx = source.materials.len();
        source.materials.push(TraceMaterial {
            base_color: [0., 0., 0., 1.],
            emissive: [100.; 3],
            ..Default::default()
        });
        let meshidx = source.meshes.len();
        source.meshes.push(TraceMesh {
            name: "matching mesh emitter".into(),
            geometry: DecodedPrimitive {
                positions: vec![[4., -1., -1.], [4., -1., 1.], [4., 1., 1.], [4., 1., -1.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        });
        source.instances.push(TraceInstance {
            mesh: meshidx,
            material: idx,
            world: IDENTITY,
        });
    }
}
fn blocker(source: &mut TraceScene) {
    let idx = source.materials.len();
    source.materials.push(TraceMaterial {
        base_color: [0., 0., 0., 1.],
        ..Default::default()
    });
    let mut world = IDENTITY;
    world[0][0] = 0.1;
    world[1][1] = 3.;
    world[2][2] = 3.;
    world[3][0] = 2.5;
    source.instances.push(TraceInstance {
        mesh: 0,
        material: idx,
        world,
    });
}
// Explicitly integrate camera extinction and in-medium light extinction over
// axial depth. The phase is isotropic (1/4pi), independent of the WGSL HG code.
// The distance to the cube wall comes from an ordinary f64 slab intersection.
fn point_single_collision(nodes: u32) -> f64 {
    let mut total = 0.;
    let [x0, y0, x1, y1] = ROI;
    for y in y0..y1 {
        for x in x0..x1 {
            let px = -0.8 + (f64::from(x) + 0.5) * 1.6 / f64::from(WIDTH);
            let py = 0.8 - (f64::from(y) + 0.5) * 1.6 / f64::from(WIDTH);
            for k in 0..nodes {
                let s = 2. * (f64::from(k) + 0.5) / f64::from(nodes);
                let p = [px, py, 1. - s];
                let d = [4. - px, -py, -p[2]];
                let r2 = d.iter().map(|v| v * v).sum::<f64>();
                let wi = d.map(|v| v / r2.sqrt());
                let exit = (0..3)
                    .filter_map(|i| {
                        if wi[i] > 0. {
                            Some((1. - p[i]) / wi[i])
                        } else if wi[i] < 0. {
                            Some((-1. - p[i]) / wi[i])
                        } else {
                            None
                        }
                    })
                    .fold(f64::INFINITY, f64::min);
                total += (-0.5 * (s + exit)).exp() * 0.005 / (4. * std::f64::consts::PI) * 1000.
                    / r2
                    * 2.
                    / f64::from(nodes);
            }
        }
    }
    total / f64::from((x1 - x0) * (y1 - y0))
}
#[test]
fn independent_single_collision_reference_converges_before_gpu() {
    let a = point_single_collision(1024);
    let b = point_single_collision(2048);
    assert!((a - b).abs() < 1e-8, "quadrature {a}/{b}");
    assert!(
        b > 0.005,
        "a missing NEE must fail support gate, prediction={b}"
    );
    // All later collisions are bounded by max incident I/r^2 times the
    // geometric albedo series. The point is >=3 world units from the volume.
    let higher_order_bound = 1000. / 9. * 0.01_f64.powi(2) / (1. - 0.01);
    assert!(higher_order_bound < ABSOLUTE_MEAN_GATE);
    eprintln!("POINT_SINGLE_COLLISION {b:.12}, higher_order_bound {higher_order_bound:.12}");
}
#[test]
fn physical_sources_prepare_and_do_not_mutate_or_relax_depth_contract() {
    for g in [-0.7, 0., 0.7] {
        let source = scene(body([1.; 3], [4.; 3], g, 1., 1.), true);
        let frozen = format!("{source:?}");
        let p = prepare::prepare(&source).unwrap();
        assert!(TraceTransportSpecialization::for_prepared(&p).is_solid());
        assert_eq!(format!("{source:?}"), frozen);
        let low = TraceSettings {
            max_bounces: 3,
            glossy_bounces: 2,
            ..Default::default()
        };
        assert!(render::pathtrace::tracer::validate_scene_settings(&p, low).is_err());
    }
}
fn domain(abi: TraceAbi, out: &Path) -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&Default::default())
            .await
            .expect("composition test requires an actual GPU");
        let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
        std::fs::write(
            out.join("adapter.txt"),
            format!(
                "{abi:?}\n{:?}\n{:?}\n",
                adapter.get_info(),
                adapter.limits()
            ),
        )
        .unwrap();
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
        DeviceResources::new(instance, device, queue, Default::default())
    })
}
fn render_scene(
    domain: &Arc<DeviceResources>,
    abi: TraceAbi,
    source: &TraceScene,
    out: &Path,
    name: &str,
    depth: u32,
) -> Result<Arc<TraceImage>, String> {
    std::fs::write(
        out.join(format!("{name}-source.txt")),
        format!("{source:#?}"),
    )
    .map_err(|e| e.to_string())?;
    let prepared = Arc::new(prepare::prepare(source)?);
    let mut job = RenderJob::new_with_abi(
        domain.clone(),
        prepared.clone(),
        prepared.default_camera(),
        WIDTH,
        WIDTH,
        SPP,
        abi,
    )?;
    if job.actual_abi() != abi {
        return Err("actual ABI mismatch".into());
    }
    job.settings = TraceSettings {
        seed: 83991,
        sampling: RecipeSampling::Sobol4,
        max_bounces: depth,
        diffuse_bounces: depth,
        glossy_bounces: depth,
        roulette_start: 32,
        ..Default::default()
    };
    job.tile_pixels = WIDTH * WIDTH;
    let start = Instant::now();
    let mut submissions = 0;
    let mut log = format!(
        "profile={} digest={:x?} transport={:?}\n",
        prepared.input_profile(),
        prepared.render_input_digest(),
        job.tracer.compiled_transport()
    );
    while !job.is_complete() {
        if start.elapsed() > Duration::from_secs(300) {
            return Err("composition RenderJob watchdog".into());
        }
        domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| format!("{e:?}"))?;
        job.retire_completed()?;
        if job.is_complete() {
            break;
        }
        let mut encoder = domain.device().create_command_encoder(&Default::default());
        let mut pins = domain.new_frame().map_err(|e| format!("{e:?}"))?;
        let mut budget = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 1024 * 1024,
            upload_bytes: 1024 * 1024,
        });
        if let Some(batch) = job.encode_next(&mut encoder, &mut pins, &mut budget)? {
            domain
                .submit_tracked(encoder.finish(), pins)
                .map_err(|e| format!("{e:?}"))?;
            domain
                .queue()
                .on_submitted_work_done(batch.into_completion());
            submissions += 1;
            domain
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(30)),
                })
                .map_err(|e| format!("{e:?}"))?;
        }
        log += &format!(
            "submissions={submissions} completed_spp={} image_spp={:?} pending={}\n",
            job.completed_spp(),
            job.image.as_ref().map(|i| i.min_spp()),
            job.pending()
        );
        std::fs::write(out.join(format!("{name}-pump.txt")), &log).map_err(|e| e.to_string())?;
    }
    let image = job
        .image
        .as_ref()
        .ok_or("completed Job without image")?
        .clone();
    std::fs::write(
        out.join(format!("{name}.rgba32le")),
        bytemuck::cast_slice(&image.pixels),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        out.join(format!("{name}-diagnostics.txt")),
        format!(
            "invalid={} completed_spp={} sample_min={:?} sample_max={:?}\n",
            image.invalid_samples,
            job.completed_spp(),
            image.samples.iter().min(),
            image.samples.iter().max()
        ),
    )
    .map_err(|e| e.to_string())?;
    image.validate_diagnostics()?;
    if image.invalid_samples != 0
        || job.completed_spp() != SPP
        || image.samples.iter().any(|n| *n != SPP)
    {
        return Err("fixed sample/invalid gate".into());
    }
    if image
        .pixels
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || *v < 0.)
    {
        return Err("nonfinite or negative actual scene image".into());
    }
    let preview: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| {
            p[..3]
                .iter()
                .map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8)
        })
        .collect();
    image::save_buffer(
        out.join(format!("{name}.png")),
        &preview,
        WIDTH,
        WIDTH,
        image::ColorType::Rgb8,
    )
    .map_err(|e| e.to_string())?;
    job.cancel();
    Ok(image)
}
fn mean(image: &TraceImage, region: [u32; 4]) -> [f64; 3] {
    let [x0, y0, x1, y1] = region;
    let mut sum = [0.; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            for c in 0..3 {
                sum[c] += f64::from(image.pixels[(y * WIDTH + x) as usize][c]);
            }
        }
    }
    sum.map(|v| v / f64::from((x1 - x0) * (y1 - y0)))
}

#[derive(Clone)]
struct Case {
    name: &'static str,
    source: TraceScene,
    depth: u32,
    expected: Option<[f64; 3]>,
}
fn cases() -> Vec<Case> {
    let mut cases = vec![];
    for (name, g) in [
        ("white-hg-negative", -0.7),
        ("white-hg-isotropic", 0.),
        ("white-hg-positive", 0.7),
    ] {
        cases.push(Case {
            name,
            source: scene(body([1.; 3], [4.; 3], g, 1., 1.), true),
            depth: 32,
            expected: Some([1.; 3]),
        });
    }
    for (name, ior) in [
        ("nested-equal-ior", 1.),
        ("nested-nonmatching-ior-fallback", 1.5),
    ] {
        let mut s = scene(body([1.; 3], [4.; 3], 0.7, 1., 1.), true);
        s.materials.push(body([1.; 3], [4.; 3], -0.7, 1., ior));
        s.instances.push(TraceInstance {
            mesh: 0,
            material: 1,
            world: transform(0.5, [0.; 3]),
        });
        cases.push(Case {
            name,
            source: s,
            depth: 32,
            expected: Some([1.; 3]),
        });
    }
    let radii = [0.6, 1.2, 2.4];
    for (name, weight) in [("rgb-beer", 1.), ("partial-weight-rgb-beer", 0.5)] {
        cases.push(Case {
            name,
            source: scene(body([0.; 3], radii, 0.7, weight, 1.), true),
            depth: 32,
            expected: Some(radii.map(|r| weight * (-2. / r).exp())),
        });
    }
    let mut point = scene(body([0.01; 3], [2.; 3], 0., 1., 1.), false);
    point.lights.push(TraceLight::Point {
        position: [4., 0., 0.],
        intensity: [1000.; 3],
        range: None,
    });
    cases.push(Case {
        name: "point-single-collision",
        source: point.clone(),
        depth: 32,
        expected: Some([point_single_collision(2048); 3]),
    });
    blocker(&mut point);
    cases.push(Case {
        name: "point-opaque-blocker",
        source: point,
        depth: 32,
        expected: Some([0.; 3]),
    });
    for mesh in [false, true] {
        let mut s = scene(body([0.01; 3], [2.; 3], 0., 1., 1.), false);
        area(&mut s, mesh);
        let name = if mesh { "mesh-emitter" } else { "area-emitter" };
        cases.push(Case {
            name,
            source: s.clone(),
            depth: 32,
            expected: None,
        });
        if !mesh {
            for (name, depth) in [
                ("area-depth-two-gloss-edge", 2),
                ("area-depth-three-gloss-edge", 3),
                ("area-depth-four-gloss-edge", 4),
            ] {
                cases.push(Case {
                    name,
                    source: s.clone(),
                    depth,
                    expected: None,
                });
            }
        }
        blocker(&mut s);
        cases.push(Case {
            name: if mesh {
                "mesh-opaque-blocker"
            } else {
                "area-opaque-blocker"
            },
            source: s,
            depth: 32,
            expected: Some([0.; 3]),
        });
    }
    cases
}
#[test]
fn all_preregistered_sources_have_qualified_geometry_and_fixed_gates() {
    assert!(GATES.contains("\"absolute_mean_gate\": 0.015"));
    assert!(GATES.contains("\"spp\": 256"));
    for c in cases() {
        let p = prepare::prepare(&c.source).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        assert!(TraceTransportSpecialization::for_prepared(&p).is_solid());
        assert!(
            render::pathtrace::tracer::validate_scene_settings(
                &p,
                TraceSettings {
                    max_bounces: c.depth,
                    diffuse_bounces: c.depth,
                    glossy_bounces: c.depth,
                    roulette_start: 32,
                    ..Default::default()
                }
            )
            .is_ok()
        );
    }
}
#[test]
#[ignore = "actual exclusive GPU RenderJobs; fresh CELL_SUBSURFACE_NEE_OUTPUT"]
fn subsurface_nee_physical_render_jobs_two_abis() {
    let out = PathBuf::from(
        std::env::var_os("CELL_SUBSURFACE_NEE_OUTPUT").expect("fresh explicit output"),
    );
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).expect("do not overwrite earlier failed captures");
    std::fs::write(out.join("cases-and-gates.json"), GATES).unwrap();
    let mut captures = BTreeMap::<String, Arc<TraceImage>>::new();
    let mut failures = vec![];
    let mut report = String::from("abi,case,mean_rgb,expected_rgb,depth\n");
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let path = out.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let d = domain(abi, &path);
        let errors = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = errors.clone();
        d.device()
            .on_uncaptured_error(Arc::new(move |e| sink.lock().unwrap().push(e.to_string())));
        let validation = d.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let oom = d.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal = d.device().push_error_scope(wgpu::ErrorFilter::Internal);
        for c in cases() {
            match render_scene(&d, abi, &c.source, &path, c.name, c.depth) {
                Ok(image) => {
                    let rgb = mean(&image, ROI);
                    report += &format!("{abi:?},{},{rgb:?},{:?},{}\n", c.name, c.expected, c.depth);
                    if let Some(expected) = c.expected {
                        for channel in 0..3 {
                            if (rgb[channel] - expected[channel]).abs() >= ABSOLUTE_MEAN_GATE {
                                failures.push(format!(
                                    "{abi:?} {} RGB{channel}: {} vs {} unchanged gate {}",
                                    c.name, rgb[channel], expected[channel], ABSOLUTE_MEAN_GATE
                                ));
                            }
                        }
                    }
                    if c.name == "point-single-collision" && rgb.iter().any(|v| *v <= 0.005) {
                        failures.push(format!("{abi:?} independent point support absent {rgb:?}"));
                    }
                    if matches!(
                        c.name,
                        "area-emitter" | "mesh-emitter" | "area-depth-four-gloss-edge"
                    ) && rgb.iter().any(|v| *v <= 0.0005)
                    {
                        failures.push(format!(
                            "{abi:?} area/mesh/remaining boundary support absent {} {rgb:?}",
                            c.name
                        ));
                    }
                    if matches!(
                        c.name,
                        "area-depth-two-gloss-edge" | "area-depth-three-gloss-edge"
                    ) && rgb.iter().any(|v| *v > 1e-7)
                    {
                        failures.push(format!("{abi:?} boundary/gloss budget leak {rgb:?}"));
                    }
                    if c.name.contains("opaque-blocker") && rgb.iter().any(|v| *v > 1e-7) {
                        failures.push(format!("{abi:?} opaque visibility leak {} {rgb:?}", c.name));
                    }
                    if abi == TraceAbi::Compact4 {
                        captures.insert(c.name.into(), image);
                    } else if let Some(first) = captures.get(c.name) {
                        if bytemuck::cast_slice::<_, u8>(&first.pixels)
                            != bytemuck::cast_slice::<_, u8>(&image.pixels)
                        {
                            failures.push(format!("two ABI exact image mismatch {}", c.name));
                        }
                    } else {
                        failures.push(format!("missing compact image {}", c.name));
                    }
                }
                Err(e) => {
                    std::fs::write(path.join(format!("{}-original-failure.txt", c.name)), &e)
                        .unwrap();
                    failures.push(format!("{abi:?} {} {e}", c.name));
                }
            }
            std::fs::write(out.join("summary.csv"), &report).unwrap();
            std::fs::write(out.join("original-failures.txt"), failures.join("\n")).unwrap();
        }
        let scopes = pollster::block_on(async {
            (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            )
        });
        std::fs::write(
            path.join("scopes.txt"),
            format!("{scopes:?} uncaptured={:?}", errors.lock().unwrap()),
        )
        .unwrap();
        if scopes.0.is_some()
            || scopes.1.is_some()
            || scopes.2.is_some()
            || !errors.lock().unwrap().is_empty()
        {
            failures.push(format!("{abi:?} GPU error scopes {scopes:?}"));
        }
    }
    if let (Some(a), Some(b)) = (captures.get("area-emitter"), captures.get("mesh-emitter")) {
        let a = mean(a, ROI);
        let b = mean(b, ROI);
        for c in 0..3 {
            if (a[c] - b[c]).abs() >= ABSOLUTE_MEAN_GATE {
                failures.push(format!(
                    "same area/mesh physical radiance mismatch {a:?}/{b:?}"
                ));
            }
        }
    }
    std::fs::write(out.join("original-failures.txt"), failures.join("\n")).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
}

// Deliberately impossible author state: an owned medium with an empty scene.
// This checks the actual production helper's failure behavior. It is not an
// admitted authored scene and must never convert a medium escape into black.
const CONNECTION_PROBE: &str = r#"
@group(1) @binding(0) var<storage,read_write> connection_probe_output:array<vec4<u32>>;
@compute @workgroup_size(1)
fn subsurface_connection_probe_main() {
 var owners:array<u32,8>;var indices:array<f32,8>;var sigma:array<vec3<f32>,8>;
 owners[0]=77u;indices[0]=1.0;sigma[0]=vec3<f32>(0.5,1.0,2.0);
 // These deliberately empty-scene probes retain the original untagged bounded
 // and infinite queries. Real sampled endpoint identity is covered separately.
 let infinite_light=LightSample(vec3<f32>(0.0,0.0,1.0),vec3<f32>(1.0),FAR,1.0,0u,vec3<f32>(0.0),NONE);
 let infinite=subsurface_connection(vec3<f32>(0.0),infinite_light,1u,owners,indices,sigma,32u,123u);
 connection_probe_output[0]=vec4<u32>(bitcast<u32>(infinite.attenuation.x),bitcast<u32>(infinite.attenuation.y),bitcast<u32>(infinite.attenuation.z),infinite.fault);
 let finite_light=LightSample(vec3<f32>(0.0,0.0,1.0),vec3<f32>(1.0),1.0,1.0,0u,vec3<f32>(0.0,0.0,1.0),NONE);
 let finite=subsurface_connection(vec3<f32>(0.0),finite_light,1u,owners,indices,sigma,32u,123u);
 connection_probe_output[1]=vec4<u32>(bitcast<u32>(finite.attenuation.x),bitcast<u32>(finite.attenuation.y),bitcast<u32>(finite.attenuation.z),finite.fault);
 for(var i=0u;i<5u;i++) {
  let mu=-1.0+0.5*f32(i);let outgoing=vec3<f32>(sqrt(max(0.0,1.0-mu*mu)),0.0,mu);
  let pdf=subsurface_phase_pdf(vec3<f32>(0.0,0.0,1.0),outgoing,0.3);
  connection_probe_output[2u+i]=vec4<u32>(bitcast<u32>(pdf),0u,0u,0u);
 }
}
"#;
fn connection_probe_source(abi: TraceAbi) -> String {
    format!(
        "{}\n{CONNECTION_PROBE}",
        render::pathtrace::shader_sources_for_abi(abi)[0].1
    )
}
#[test]
fn actual_connection_probe_sources_validate_and_independent_hg_density_normalizes() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let source = connection_probe_source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
    let n = 100000_u32;
    let g = 0.3_f64;
    let integral = (0..n)
        .map(|i| {
            let mu = -1. + 2. * (f64::from(i) + 0.5) / f64::from(n);
            (1. - g * g) / (2. * (1. + g * g - 2. * g * mu).powf(1.5)) * 2. / f64::from(n)
        })
        .sum::<f64>();
    assert!(
        (integral - 1.).abs() < 1e-8,
        "independent HG integral {integral}"
    );
}
#[test]
#[ignore = "actual production helper fault/finite-target GPU probe; exclusive queue, fresh CELL_SUBSURFACE_CONNECTION_OUTPUT"]
fn actual_connection_fault_and_finite_target_probe_two_abis() {
    use wgpu::util::DeviceExt;
    let out = PathBuf::from(
        std::env::var_os("CELL_SUBSURFACE_CONNECTION_OUTPUT").expect("fresh explicit output"),
    );
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).expect("retain failed captures");
    let mut captures = vec![];
    let mut failures = vec![];
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let mut limits = wgpu::Limits::default();
        limits.max_storage_buffers_per_shader_stage = 8;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            })
            .await
            .unwrap();
        std::fs::write(
            out.join("adapter.txt"),
            format!("{:?}\n{:?}", adapter.get_info(), device.limits()),
        )
        .unwrap();
        let errors = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e| sink.lock().unwrap().push(e.to_string())));
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let path = out.join(format!("{abi:?}"));
            std::fs::create_dir(&path).unwrap();
            let source = connection_probe_source(abi);
            std::fs::write(path.join("source.wgsl"), &source).unwrap();
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let params = vec![0_u8; 256];
            std::fs::write(path.join("parameters.bin"), &params).unwrap();
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("empty controlled Parameters; misc.w/state.y=0"),
                contents: &params,
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let mock = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("unreachable zero scene records"),
                contents: &vec![0_u8; 65536],
                usage: wgpu::BufferUsages::STORAGE,
            });
            let output = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("connection/HG actual output"),
                contents: &[0_u8; 112],
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 112,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("actual production connection helper"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("subsurface_connection_probe_main"),
                compilation_options: Default::default(),
                cache: None,
            });
            // Automatic layouts reflect only resources reachable from this entry. The
            // controlled empty scene still binds every statically reachable real ABI
            // input: triangles/records/texels or all six Extended8 scene input buffers.
            let last = if abi == TraceAbi::Compact4 { 3 } else { 6 };
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }];
            for binding in 1..=last {
                entries.push(wgpu::BindGroupEntry {
                    binding,
                    resource: mock.as_entire_binding(),
                });
            }
            let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let group1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: output.as_entire_binding(),
                }],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group0, &[]);
                pass.set_bind_group(1, &group1, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&output, 0, &read, 0, 112);
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
            let poll = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(60)),
            });
            std::fs::write(path.join("poll.txt"), format!("{poll:?}")).unwrap();
            let mapped = rx.recv().unwrap();
            std::fs::write(path.join("mapping.txt"), format!("{mapped:?}")).unwrap();
            let mut bytes = vec![];
            if mapped.is_ok() {
                let range = read.slice(..).get_mapped_range().unwrap();
                bytes.extend_from_slice(&range);
                std::fs::write(path.join("output.bin"), &bytes).unwrap();
                drop(range);
                read.unmap();
            }
            let scopes = (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            );
            std::fs::write(
                path.join("scopes.txt"),
                format!("{scopes:?}; uncaptured={:?}", errors.lock().unwrap()),
            )
            .unwrap();
            if poll.is_err()
                || mapped.is_err()
                || scopes.0.is_some()
                || scopes.1.is_some()
                || scopes.2.is_some()
                || !errors.lock().unwrap().is_empty()
            {
                failures.push(format!("{abi:?} GPU mapping/scope/poll failure {scopes:?}"));
                continue;
            }
            if bytes.len() != 112 {
                failures.push(format!("{abi:?} missing actual output bytes"));
                continue;
            }
            let words = bytes
                .chunks_exact(4)
                .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
                .collect::<Vec<_>>();
            if words[..3] != [0, 0, 0] || words[3] == 0 {
                failures.push(format!(
                    "{abi:?} escaped owned infinite medium silently returned black: {:?}",
                    &words[..4]
                ));
            }
            if words[7] != 0 {
                failures.push(format!(
                    "{abi:?} valid finite target wrongly faulted {}",
                    words[7]
                ));
            }
            for (c, sigma) in [0.5_f64, 1., 2.].into_iter().enumerate() {
                let actual = f64::from(f32::from_bits(words[4 + c]));
                let expected = (-sigma).exp();
                if !actual.is_finite() || (actual - expected).abs() > 2e-7 {
                    failures.push(format!("{abi:?} finite Beer RGB{c}: {actual}/{expected}"));
                }
            }
            for i in 0..5 {
                let mu = -1. + 0.5 * i as f64;
                let g = 0.3_f64;
                let expected = (1. - g * g)
                    / (4. * std::f64::consts::PI * (1. + g * g - 2. * g * mu).powf(1.5));
                let actual = f64::from(f32::from_bits(words[8 + 4 * i]));
                if !actual.is_finite() || (actual - expected).abs() > 2e-7 {
                    failures.push(format!("{abi:?} HG PDF mu{mu}: {actual}/{expected}"));
                }
            }
            captures.push(bytes);
        }
    });
    if captures.len() == 2 && captures[0] != captures[1] {
        failures.push("actual helper two-ABI bytes differ".into());
    }
    std::fs::write(out.join("original-failures.txt"), failures.join("\n")).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
}
