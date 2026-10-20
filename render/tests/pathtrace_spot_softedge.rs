#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Independent narrow-Spot gate: actual Spot/Point Job ratios cancel distance/BSDF.
use render::{
    core::{
        device_profile::{GpuRequirements, for_adapter},
        device_resources::DeviceResources,
        frame_resources::FrameResourceBudget,
    },
    pathtrace::{self, TraceAbi, input::*, job::RenderJob, prepare, tracer::TraceImage},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
fn output() -> PathBuf {
    let p = PathBuf::from(
        std::env::var_os("CELL_SPOT_SOFTEDGE_OUTPUT").expect("explicit evidence directory"),
    );
    assert!(p.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&p).unwrap();
    p
}
fn domain(abi: TraceAbi) -> Arc<DeviceResources> {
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
            .unwrap();
        eprintln!("{abi:?} {:?}", adapter.get_info());
        let slots = if abi == TraceAbi::Compact4 { 4 } else { 8 };
        let mut profile = for_adapter(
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
fn wait(d: &DeviceResources) {
    d.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(120)),
        })
        .unwrap();
}
fn render(
    d: Arc<DeviceResources>,
    abi: TraceAbi,
    input: &TraceScene,
    camera: TraceCamera,
    bounces: u32,
) -> Arc<TraceImage> {
    let scene = Arc::new(prepare::prepare(input).unwrap());
    let mut job = RenderJob::new_with_abi(d.clone(), scene, camera, 8, 8, 1, abi).unwrap();
    job.presentation_enabled = false;
    job.tile_pixels = 64;
    job.settings.max_bounces = bounces;
    job.settings.roulette_start = 3;
    let start = Instant::now();
    while !job.is_complete() {
        assert!(start.elapsed() < Duration::from_secs(180), "job timed out");
        wait(&d);
        job.retire_completed().unwrap();
        if job.is_complete() {
            break;
        }
        let mut encoder = d.device().create_command_encoder(&Default::default());
        let mut pins = d.new_frame().unwrap();
        let mut budget = FrameResourceBudget::default();
        if let Some(batch) = job
            .encode_next(&mut encoder, &mut pins, &mut budget)
            .unwrap()
        {
            d.submit_tracked(encoder.finish(), pins).unwrap();
            d.queue().on_submitted_work_done(batch.into_completion());
        }
    }
    let image = job.image.as_ref().unwrap().clone();
    image.validate_diagnostics().unwrap();
    assert_eq!(image.invalid_samples, 0);
    assert!(image.samples.iter().all(|s| *s == 1));
    image
}
fn save(path: &Path, name: &str, image: &TraceImage) {
    std::fs::write(
        path.join(format!("{name}-rgba.bin")),
        bytemuck::cast_slice(&image.pixels),
    )
    .unwrap();
    let mut png = image::RgbaImage::new(image.width, image.height);
    for (p, v) in png.pixels_mut().zip(&image.pixels) {
        *p = image::Rgba([
            (v[0].clamp(0., 1.) * 255.) as u8,
            (v[1].clamp(0., 1.) * 255.) as u8,
            (v[2].clamp(0., 1.) * 255.) as u8,
            255,
        ]);
    }
    png.save(path.join(format!("{name}.png"))).unwrap();
}
fn plane() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "independent receiver".into(),
            geometry: cell_3d::asset::DecodedPrimitive {
                positions: vec![[-4., -4., 0.], [4., -4., 0.], [4., 4., 0.], [-4., 4., 0.]],
                indices: vec![0, 1, 2, 0, 2, 3],
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [1.; 4],
            metallic: 0.,
            roughness: 0.5,
            extensions: cell_3d::asset::PbrExtensions {
                specular_weight: 0.,
                ..Default::default()
            },
            ..Default::default()
        }],
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn light(spot: bool) -> TraceLight {
    if spot {
        TraceLight::Spot {
            position: [0., 0., 1.],
            direction: [0., 0., -1.],
            intensity: [2., 1., 0.5],
            range: None,
            inner_angle: 0.,
            outer_angle: 0.001,
        }
    } else {
        TraceLight::Point {
            position: [0., 0., 1.],
            intensity: [2., 1., 0.5],
            range: None,
        }
    }
}
fn camera(x: f32) -> TraceCamera {
    TraceCamera {
        position: [x, 0., 0.5],
        target: [x, 0., 0.],
        up: [0., 1., 0.],
        near: 0.01,
        projection: TraceProjection::Orthographic { half_height: 1e-9 },
        ..Default::default()
    }
}
// Frozen oracle uses the representable input cosines. Selected x is well inside
// one cosine rounding cell, so primary jitter cannot move to another cell.
fn oracle(x: f32) -> f64 {
    let length = (x * x + 1f32).sqrt();
    let cosine = 1f32 / length;
    let inner = 0f32.cos();
    let outer = 0.001f32.cos();
    let ramp = ((f64::from(cosine) - f64::from(outer)) / (f64::from(inner) - f64::from(outer)))
        .clamp(0., 1.);
    ramp * ramp
}
#[test]
fn narrow_spot_fixture_has_representable_half_ramp() {
    assert_eq!(1f32 - 0.001f32.cos(), 4.7683716e-7);
    assert_eq!(oracle(0.), 1.);
    assert_eq!(oracle(0.0007), 0.25);
    assert_eq!(oracle(0.0012), 0.);
    let mut s = plane();
    s.lights.push(light(true));
    prepare::prepare(&s).unwrap();
}
#[test]
#[ignore = "actual two-ABI narrow Spot RenderJob ratios; explicit evidence directory required"]
fn narrow_spot_real_job_preserves_nonzero_cosine_softedge() {
    let out = output();
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let d = domain(abi);
        let dir = out.join(format!("{abi:?}"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("production.wgsl"),
            pathtrace::shader_sources_for_abi(abi)[0].1,
        )
        .unwrap();
        for (name, x) in [("center", 0.), ("mid", 0.0007), ("outside", 0.0012)] {
            let mut s = plane();
            s.lights.push(light(false));
            let control = render(d.clone(), abi, &s, camera(x), 1);
            save(&dir, &format!("{name}-point"), &control);
            s.lights[0] = light(true);
            let spot = render(d.clone(), abi, &s, camera(x), 1);
            save(&dir, &format!("{name}-spot"), &spot);
            let expected = oracle(x);
            let mut report = format!(
                "x={x:?} expected={expected:.17} inner_cos={} outer_cos={}\n",
                0f32.cos(),
                0.001f32.cos()
            );
            for (a, b) in spot.pixels.iter().zip(&control.pixels) {
                for c in 0..3 {
                    assert!(b[c] > 0.1, "positive point control {b:?}");
                    let ratio = f64::from(a[c]) / f64::from(b[c]);
                    report.push_str(&format!("{ratio:.17} "));
                    if (ratio - expected).abs() > 2e-5 {
                        failures.push(format!("{abi:?}/{name} ratio {ratio} expected {expected}"));
                    }
                }
            }
            std::fs::write(dir.join(format!("{name}-ratios.txt")), report).unwrap();
        }
        wait(&d);
    }
    std::fs::write(
        out.join("result.txt"),
        format!("frozen ratio tolerance2e-5; failures={failures:#?}\n"),
    )
    .unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

fn declaration(source: &str, marker: &str) -> String {
    let start = source
        .find(marker)
        .unwrap_or_else(|| panic!("missing production {marker}"));
    let open = start + source[start..].find('{').unwrap();
    let mut depth = 0;
    for (i, c) in source[open..].char_indices() {
        if c == '{' {
            depth += 1;
        }
        if c == '}' {
            depth -= 1;
            if depth == 0 {
                return source[start..open + i + 1].to_owned();
            }
        }
    }
    panic!("unterminated {marker}")
}
// The entire production sample_light body is copied verbatim. Adapters below
// supply frozen light records and unreachable mesh/environment dependencies.
// This probe verifies the function only; real PreparedScene/Job is tested above.
fn probe_source(abi: TraceAbi) -> String {
    let production = pathtrace::shader_sources_for_abi(abi)[0].1;
    let mut s = String::from(
        "const FAR:f32=1e30; const NONE:u32=0xffffffffu; const CELL_ADVANCED_SURFACE:bool=false;\n",
    );
    for name in [
        "Triangle",
        "Instance",
        "TextureBinding",
        "Material",
        "Light",
        "Hit",
        "LightSample",
        "TextureFootprint",
        "Surface",
    ] {
        s.push_str(&declaration(production, &format!("struct {name} {{")));
        s.push('\n');
    }
    s.push_str(&declaration(production, "fn safe_normalize("));
    s.push_str(r#"
struct Ray { unused:f32 }
struct ProbeParameters { misc:vec4<u32> }
var<private> p:ProbeParameters;
var<private> triangles:array<Triangle,1>;
var<private> fixture:Light;
fn load_light(index:u32)->Light{return fixture;}
fn load_instance(index:u32)->Instance{var result:Instance;return result;}
fn load_material(index:u32)->Material{var result:Material;return result;}
fn light_probability(index:u32)->f32{return 1.0;}
fn environment_probability()->f32{return 0.0;}
fn sample_environment(u:vec3<f32>)->LightSample{var result:LightSample;return result;}
fn geometric_normal(i:Instance,a:vec3<f32>,b:vec3<f32>)->vec3<f32>{return vec3<f32>(0.0,0.0,1.0);}
fn texture_sample(t:TextureBinding,tri:Triangle,b:vec2<f32>,footprint:TextureFootprint)->vec4<f32>{return vec4<f32>(1.0);}
fn point_ray(a:vec3<f32>,b:vec3<f32>,seed:u32)->Ray{return Ray(0.0);}
fn surface(h:Hit,r:Ray)->Surface{var result:Surface;return result;}
fn opacity(t:Triangle,m:Material,b:vec2<f32>,footprint:TextureFootprint)->f32{return 1.0;}
"#);
    s.push_str(&declaration(production, "fn sample_light("));
    s.push_str(r#"
@group(0) @binding(0) var<storage,read_write> observed:array<vec4<f32>>;
@compute @workgroup_size(1) fn observe_spot(@builtin(global_invocation_id) id:vec3<u32>){
 let x=array<f32,5>(0.0,0.0005,0.0007,0.001,0.0012)[id.x];
 fixture.header=vec4<u32>(2u,0u,0u,bitcast<u32>(1.0));
 fixture.p0=vec4<f32>(0.0,0.0,1.0,0.0);
 // Freeze the CPU-packed cosine values, including the nonzero eight-ULP width.
 fixture.p1=vec4<f32>(0.0,0.0,-1.0,1.0);
 fixture.p2=vec4<f32>(0.0,0.0,0.0,0.999999523162841796875);
 fixture.emission=vec4<f32>(2.0,1.0,0.5,0.0);p.misc=vec4<u32>(0u,0u,1u,0u);
 let sampled=sample_light(vec3<f32>(x,0.0,0.0),vec4<f32>(0.5));
 observed[id.x]=vec4<f32>(sampled.radiance.x*sampled.distance*sampled.distance/2.0,sampled.direction.z,sampled.pdf,sampled.distance);
}
"#);
    s
}
#[test]
fn production_spot_probe_validates_for_both_abis() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let s = probe_source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&s)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&s)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}
#[test]
#[ignore = "actual GPU production sample_light probe; explicit evidence directory required"]
fn production_spot_sample_light_keeps_representable_softedge() {
    let out = output();
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let d = domain(abi);
        let source = probe_source(abi);
        std::fs::write(out.join(format!("{abi:?}-probe.wgsl")), &source).unwrap();
        let module = d
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("production Spot sample_light independent probe"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = d
            .device()
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("observe_spot"),
                compilation_options: Default::default(),
                cache: None,
            });
        let buffer = d.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 80,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = d.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 80,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group = d.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let mut encoder = d.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(5, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffer, 0, &readback, 0, 80);
        let pins = d.new_frame().unwrap();
        d.submit_tracked(encoder.finish(), pins).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        wait(&d);
        rx.recv_timeout(Duration::from_secs(120)).unwrap().unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
        std::fs::write(out.join(format!("{abi:?}-probe-rgba.bin")), &mapped).unwrap();
        let mut report = String::new();
        for (x, v) in [0., 0.0005, 0.0007, 0.001, 0.0012].into_iter().zip(values) {
            let expected = oracle(x);
            report.push_str(&format!("x={x:?} observed={v:?} oracle={expected:.17}\n"));
            if !v.iter().all(|v| v.is_finite())
                || (f64::from(v[0]) - expected).abs() > 2e-6
                || v[2] != 1.
            {
                failures.push(format!("{abi:?} x{x} {v:?} expected{expected}"));
            }
        }
        std::fs::write(out.join(format!("{abi:?}-probe.txt")), report).unwrap();
        drop(mapped);
        readback.unmap();
    }
    std::fs::write(
        out.join("result.txt"),
        format!("probe tolerance2e-6; failures={failures:#?}\n"),
    )
    .unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}
