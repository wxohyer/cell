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
fn shadow_input(blocker: u32) -> TraceScene {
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
    input
}
fn shadow_scene(blocker: u32) -> Arc<PreparedScene> {
    Arc::new(prepare::prepare(&shadow_input(blocker)).unwrap())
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

// The oracle fixes world geometry and source radiometry independently of shadow epsilon.
fn light_type_scene(kind: &str, blocker: u32) -> Arc<PreparedScene> {
    let mut input = shadow_input(blocker);
    if blocker > 0
        && matches!(kind, "point" | "spot")
        && std::env::var("CELL_SHADOW_ENDPOINT_POINT_SINGLE").as_deref() == Ok("1")
        && std::env::var("CELL_SHADOW_ENDPOINT_POINT_QUAD").as_deref() != Ok("1")
    {
        // Isolate endpoint visibility from the archived quad shared-edge leak candidate.
        // This triangle covers the square; gap and strict black oracle are unchanged.
        input.meshes[2].geometry = geometry(
            vec![[-8., -4., 0.], [8., -4., 0.], [0., 12., 0.]],
            vec![0, 1, 2],
            1.,
        );
    }
    match kind {
        "mesh-front" => {}
        "mesh-back" | "mesh-double-back" => {
            for tri in input.meshes[1].geometry.indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
            input.materials[1].double_sided = kind == "mesh-double-back";
        }
        _ => {
            input.instances.remove(1);
            input.lights = match kind {
                "rectangle" => vec![TraceLight::Rectangle {
                    corner: [-2., -2., 1.],
                    u: [0., 4., 0.],
                    v: [4., 0., 0.],
                    radiance: [1.; 3],
                }],
                "point" => vec![TraceLight::Point {
                    position: [0., 0., 1.],
                    intensity: [1.; 3],
                    range: None,
                }],
                "spot" => vec![TraceLight::Spot {
                    position: [0., 0., 1.],
                    direction: [0., 0., -1.],
                    intensity: [1.; 3],
                    range: None,
                    inner_angle: 0.5,
                    outer_angle: 0.7,
                }],
                "directional" => vec![TraceLight::Directional {
                    direction: [0., 0., -1.],
                    radiance: [1.; 3],
                }],
                "environment" => vec![],
                _ => panic!("unknown source"),
            };
            if kind == "environment" {
                input.environment.pixels = vec![[1.; 3]];
            }
            if blocker > 0 && matches!(kind, "environment" | "directional") {
                // Independent far blocker, with independently integrated finite angular coverage.
                let last = input.instances.last_mut().unwrap();
                last.world[3][2] = 10.;
                input.meshes[2].geometry = geometry(
                    vec![[-2., -2., 0.], [2., -2., 0.], [2., 2., 0.], [-2., 2., 0.]],
                    vec![0, 1, 2, 0, 2, 3],
                    1.,
                );
                for p in &mut input.meshes[2].geometry.positions {
                    p[0] *= 10.;
                    p[1] *= 10.;
                }
            }
        }
    }
    Arc::new(prepare::prepare(&input).unwrap())
}
#[test]
fn light_type_fixtures_prepare_without_gpu() {
    for kind in [
        "mesh-front",
        "mesh-back",
        "mesh-double-back",
        "rectangle",
        "point",
        "spot",
        "directional",
        "environment",
    ] {
        for blocker in 0..3 {
            let scene = light_type_scene(kind, blocker);
            assert!(scene.triangle_count() >= 2);
        }
    }
}
#[test]
#[ignore = "actual GPU finite/infinite light endpoint regression; serialize both ABIs"]
fn light_types_respect_physical_front_and_behind_blockers_two_abis() {
    let out = output("light-types");
    let mut report = String::from(
        "Pure Lambert light-type regression; front gap1e-5, behind gap1e-5; infinite far blocker z10 halfwidth20\n",
    );
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let scheduler = domain.shared(GpuWorkScheduler::default);
        let admission = scheduler.register(GpuWorkPriority::Interactive);
        for kind in [
            "mesh-front",
            "mesh-back",
            "mesh-double-back",
            "rectangle",
            "point",
            "spot",
            "directional",
            "environment",
        ] {
            if std::env::var("CELL_SHADOW_ENDPOINT_POINT_ONLY").as_deref() == Ok("1")
                && !matches!(kind, "point" | "spot")
            {
                continue;
            }
            for blocker in 0..3 {
                // Infinite-source blocker variants are identical far planes, run one.
                if blocker == 2 && matches!(kind, "environment" | "directional") {
                    continue;
                }
                let image = render(
                    &domain,
                    &admission,
                    &light_type_scene(kind, blocker),
                    abi,
                    0,
                    1,
                    64,
                );
                let label = format!("{abi:?}-{kind}-blocker{blocker}");
                record(&out, &mut report, &label, &image, &mut failures);
                let dark = kind == "mesh-back" || (blocker == 1 && kind != "environment");
                let source_factor = match kind {
                    "mesh-front" | "mesh-double-back" | "rectangle" => factor(512),
                    "point" | "spot" | "directional" => 1. / std::f64::consts::PI,
                    "environment" if blocker == 1 => 1. - factor(512),
                    _ => 1.,
                };
                for (c, value) in mean(&image).into_iter().enumerate() {
                    let target = if dark {
                        0.
                    } else {
                        f64::from(BASE[c]) * source_factor
                    };
                    if (value - target).abs() > 0.02 * target + 2e-4 {
                        failures.push(format!(
                            "{label}: channel{c} measured={value} independent_target={target}"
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

// Frozen record adapters exercise actual opaque admission, not Alpha/Solid transport.
fn endpoint_probe_source(abi: TraceAbi) -> String {
    // A frozen source directory is an explicit diagnostic; default is actual production.
    let frozen = std::env::var_os("CELL_SHADOW_ENDPOINT_PROBE_SOURCE_DIR").map(PathBuf::from);
    let owned_source = frozen.as_ref().map(|root| {
        let trace = std::fs::read_to_string(root.join("trace.wgsl")).unwrap();
        render::pathtrace::shader_sources_for_abi(abi)[0]
            .1
            .replace(include_str!("../src/pathtrace/shaders/trace.wgsl"), &trace)
    });
    let production = owned_source
        .as_deref()
        .unwrap_or(render::pathtrace::shader_sources_for_abi(abi)[0].1);
    let mut source =
        String::from("const NONE:u32=0xffffffffu;const CELL_SOLID_TRANSPORT:bool=false;\n");
    if let Some(start) = production.find("alias ShadowQPoint=") {
        let end = start + production[start..].find(';').unwrap() + 1;
        source.push_str(&production[start..end]);
    }
    for name in [
        "Triangle",
        "Instance",
        "TextureBinding",
        "Material",
        "Light",
        "VisibilityMaterial",
        "Parameters",
        "Ray",
        "LightSample",
        "ShadowConnection",
        "BvhNode",
        "SolidFresnel",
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
        "point",
        "vector",
        "shadow_transform_point",
        "local_ray",
        "max_abs3",
        "geometry_scale_risk",
        "geometry_scale",
        "scaled_triangle_hit",
        "triangle_hit",
        "shadow_connection",
        "shadow_endpoint_triangle",
        "accepted_triangle",
        "hash",
    ] {
        if name == "shadow_transform_point" && !production.contains("fn shadow_transform_point(") {
            continue;
        }
        writeln!(
            source,
            "{}",
            declaration(production, &format!("fn {name}("))
        )
        .unwrap();
    }
    let owned_solid = frozen
        .as_ref()
        .map(|root| std::fs::read_to_string(root.join("solid_integrate.wgsl")).unwrap());
    let solid = owned_solid.as_deref().unwrap_or(include_str!(
        "../src/pathtrace/shaders/solid_integrate.wgsl"
    ));
    source.push_str(&solid[..solid.find("fn integrate_solid(").unwrap()]);
    source.push_str(include_str!(
        "../src/pathtrace/shaders/solid_precision.wgsl"
    ));
    source.push_str(r#"
struct TextureFootprint {dummy:u32}
var<private> shadow_query_fault:u32;
var<private> p:Parameters;
var<private> triangles:array<Triangle,2>;
var<private> fixture_light:Light;
fn load_light(index:u32)->Light {return fixture_light;}
fn load_material(index:u32)->Material {var m:Material;return m;}
fn load_instance(index:u32)->Instance {var i:Instance;return i;}
fn footprint(t:Triangle,r:Ray,b:vec2<f32>)->TextureFootprint{return TextureFootprint(0u);}
fn opacity(t:Triangle,m:Material,b:vec2<f32>,f:TextureFootprint)->f32{return 1.0;}
@group(0) @binding(0) var<storage,read_write> observed:array<vec4<f32>>;
@compute @workgroup_size(1) fn observe_endpoint(@builtin(global_invocation_id) id:vec3<u32>) {
 let row=id.x;if row>=21u{return;}solid_lane_index=id.x%64u;
 p.misc.z=1u;fixture_light.header=vec4<u32>(4u,0u,1u,0u);
 if row>=12u {
  let kind=(row-12u)/3u;let plane_case=(row-12u)%3u;
  let z=select(select(bitcast<f32>(0x3f7fffffu),1.0,plane_case==1u),bitcast<f32>(0x3f800001u),plane_case==2u);
  fixture_light.header=vec4<u32>(select(select(0u,2u,kind==1u),4u,kind==2u),0u,1u,0u);
  // Same-instance tested sibling is triangle0; selected emitter is triangle1.
  triangles[0].positions[0]=vec4<f32>(-1.0,-1.0,z,0.0);
  triangles[0].positions[1]=vec4<f32>(1.0,1.0,z,0.0);
  triangles[0].positions[2]=vec4<f32>(-1.0,1.0,z,0.0);
  // Interior front query avoids edge rounding; exact endpoint deliberately uses shared x=y.
  if plane_case!=1u {
   triangles[0].positions[0]=vec4<f32>(-2.0,-2.0,z,0.0);
   triangles[0].positions[1]=vec4<f32>(2.0,-2.0,z,0.0);
   triangles[0].positions[2]=vec4<f32>(0.0,4.0,z,0.0);
  }
  var light:LightSample;light.endpoint=vec3<f32>(0.40666306,0.40666306,1.0);light.endpoint_light=0u;light.direction=vec3<f32>(0.0,0.0,1.0);light.distance=2.0;
  let connection=shadow_connection(vec3<f32>(-6.623166e-6,-3.428322e-7,2e-6),light,0u);
  let candidate=accepted_triangle(connection.ray,0u,0u,VisibilityMaterial(-1.0,1u),connection.maximum,0u);
  observed[row]=vec4<f32>(candidate.x,select(0.0,1.0,connection.valid),f32(shadow_query_fault),select(0.0,1.0,plane_case==0u));return;
 }
 if row>=2u {
  triangles[0].positions[0]=vec4<f32>(0.0,0.0,1.0,0.0);
  triangles[0].positions[1]=vec4<f32>(1.0,0.0,1.0,0.0);
  triangles[0].positions[2]=vec4<f32>(0.0,1.0,1.0,0.0);
  var xy=vec2<f32>(0.25,0.00000001);var z=0.0;var maximum=2.0;
  if row==3u {xy.y=-0.00000001;}
  if row==4u {xy=vec2<f32>(0.00000001,0.25);}
  if row==5u {xy=vec2<f32>(-0.00000001,0.25);}
  if row==6u {xy=vec2<f32>(0.5,0.49999988);}
  if row==7u {xy=vec2<f32>(0.5,0.50000012);}
  if row>=8u {xy=vec2<f32>(0.5);}
  if row==9u {maximum=1.0;}
  if row==10u {z=1.0;}
  if row==11u {z=2.0;}
  var light:LightSample;light.endpoint=vec3<f32>(xy,z+maximum);light.endpoint_light=0u;light.direction=vec3<f32>(0.0,0.0,1.0);light.distance=maximum;
  let connection=shadow_connection(vec3<f32>(xy,z),light,0u);let ray=connection.ray;
  let candidate=accepted_triangle(ray,0u,0u,VisibilityMaterial(-1.0,1u),maximum,0u);
  observed[row]=vec4<f32>(candidate,select(0.0,1.0,row==2u||row==4u||row==6u||row==8u));return;
 }
 let gap=select(1e-5,1e-6,row==1u);
 p.misc.z=1u;fixture_light.header=vec4<u32>(4u,0u,1u,0u);
 for(var t=0u;t<2u;t++) {
  let z=select(1.0-gap,1.0,t==1u);
  triangles[t].positions[0]=vec4<f32>(-10.0,-10.0,z,0.0);
  triangles[t].positions[1]=vec4<f32>(0.0,20.0,z,0.0);
  triangles[t].positions[2]=vec4<f32>(20.0,-10.0,z,0.0);
 }
 var light:LightSample;light.direction=normalize(vec3<f32>(2.0,2.0,1.0));light.distance=3.0;light.endpoint=vec3<f32>(2.0,2.0,1.0);light.endpoint_light=0u;
 let connection=shadow_connection(vec3<f32>(0.0,0.0,0.0001),light,7u);
 let visibility=VisibilityMaterial(-1.0,1u);
 let near=accepted_triangle(connection.ray,0u,0u,visibility,connection.maximum,0u);
 // Deliberately widen only this query: selected far primitive must be excluded by identity.
 let endpoint=accepted_triangle(connection.ray,1u,0u,visibility,connection.maximum+0.01,0u);
 let wrong_instance=shadow_endpoint_triangle(connection.ray,1u,1u);
 observed[row]=vec4<f32>(near.x,endpoint.x,select(0.0,1.0,wrong_instance),select(0.0,1.0,connection.valid));
}
"#);
    source
}
#[test]
fn production_endpoint_probe_validates_both_abis() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let source = endpoint_probe_source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{abi:?}: {}", e.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}

#[test]
#[ignore = "actual GPU exact selected triangle exclusion and near-end blocker admission"]
fn exact_endpoint_exclusion_retains_same_instance_near_triangles_two_abis() {
    let out = output("endpoint-probe");
    let mut report = String::new();
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let domain = domain(abi);
        let source = endpoint_probe_source(abi);
        std::fs::write(out.join(format!("{abi:?}-probe.wgsl")), &source).unwrap();
        let module = domain
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("production endpoint admission probe"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = domain
            .device()
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("observe_endpoint"),
                compilation_options: Default::default(),
                cache: None,
            });
        let buffer = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 21 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = domain.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 21 * 16,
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
            pass.dispatch_workgroups(21, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffer, 0, &readback, 0, 21 * 16);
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

        for (row, value) in values.iter().enumerate() {
            if row >= 12 {
                writeln!(report, "{abi:?} oneULPcase{row}: result={value:?}").unwrap();
                if !value.iter().all(|v| v.is_finite())
                    || (value[0] > 0.) != (value[3] == 1.)
                    || value[1] != 1.
                    || value[2] != 0.
                {
                    failures.push(format!("{abi:?} oneULPcase{row}: {value:?}"));
                }
                continue;
            }
            if row >= 2 {
                let hit = value[0] > 0.0;
                writeln!(report, "{abi:?} edgecase{row}: result={value:?}").unwrap();
                if !value.iter().all(|v| v.is_finite()) || hit != (value[3] == 1.0) {
                    failures.push(format!("{abi:?} edgecase{row}: {value:?}"));
                }
                continue;
            }
            writeln!(report,"{abi:?} gap={} near_t={} excluded_endpoint_t={} wrong_instance_excluded={} valid={}",if row==0 {1e-5} else {1e-6},value[0],value[1],value[2],value[3]).unwrap();
            if !value.iter().all(|v| v.is_finite())
                || value[0] <= 0.0
                || value[1] >= 0.0
                || value[2] != 0.0
                || value[3] != 1.0
            {
                failures.push(format!("{abi:?} row{row}: {value:?}"));
            }
        }
        drop(mapped);
        readback.unmap();
    }
    writeln!(report, "failures={failures:#?}").unwrap();
    std::fs::write(out.join("capture.txt"), report).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

// Independent f64 geometry oracle. No production ray direction/range or epsilon enters it.
fn segment_triangle_f64(origin: [f64; 3], endpoint: [f64; 3], triangle: [[f64; 3]; 3]) -> bool {
    let sub = |a: [f64; 3], b: [f64; 3]| std::array::from_fn::<_, 3, _>(|i| a[i] - b[i]);
    let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let direction = sub(endpoint, origin);
    let a = sub(triangle[1], triangle[0]);
    let b = sub(triangle[2], triangle[0]);
    let n = cross(a, b);
    let denominator = dot(n, direction);
    if denominator == 0. {
        return false;
    }
    let t = dot(n, sub(triangle[0], origin)) / denominator;
    if !(t > 0. && t < 1.) {
        return false;
    }
    let hit = std::array::from_fn(|i| origin[i] + t * direction[i] - triangle[0][i]);
    let aa = dot(a, a);
    let ab = dot(a, b);
    let bb = dot(b, b);
    let determinant = aa * bb - ab * ab;
    if determinant <= 0. {
        return false;
    }
    let u = (dot(a, hit) * bb - dot(b, hit) * ab) / determinant;
    let v = (dot(b, hit) * aa - dot(a, hit) * ab) / determinant;
    u >= 0. && v >= 0. && u + v <= 1.
}

#[test]
fn independent_one_ulp_segment_fixture_distinguishes_real_front_and_behind_geometry() {
    // Z-swizzled actual seed88 catcher event; endpoint is exactly on x=y shared edge.
    let origin = [-6.623166e-6_f32, -3.428322e-7, 2e-6].map(f64::from);
    let endpoint = [0.40666306_f32, 0.40666306, 1.].map(f64::from);
    let previous = f32::from_bits(1_f32.to_bits() - 1);
    let next = f32::from_bits(1_f32.to_bits() + 1);
    assert!(previous < 1. && next > 1.);
    for (z, expected) in [(previous, true), (1., false), (next, false)] {
        // Large triangle keeps the near endpoint strictly inside, away from shared edges.
        let triangle = [
            [-2., -2., f64::from(z)],
            [2., -2., f64::from(z)],
            [0., 4., f64::from(z)],
        ];
        assert_eq!(
            segment_triangle_f64(origin, endpoint, triangle),
            expected,
            "world plane z={z:?}"
        );
    }
    for triangle in [
        [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.]],
        [[-1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]],
    ] {
        assert!(
            !segment_triangle_f64(origin, endpoint, triangle),
            "both exact shared endpoint faces are beyond the open segment"
        );
    }
}
