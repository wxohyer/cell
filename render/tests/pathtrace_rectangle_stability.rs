#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Independent real-job gates for a legal, ill-conditioned parallelogram.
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
        std::env::var_os("CELL_RECTANGLE_STABILITY_OUTPUT").expect("explicit evidence directory"),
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
fn camera() -> TraceCamera {
    TraceCamera {
        position: [1., -5e-5, 0.5],
        target: [1., -5e-5, 0.],
        up: [0., 1., 0.],
        near: 0.01,
        projection: TraceProjection::Orthographic { half_height: 1e-6 },
        ..Default::default()
    }
}
fn rectangle(radiance: [f32; 3]) -> TraceLight {
    TraceLight::Rectangle {
        corner: [0., 0., 1.],
        u: [1., 0., 0.],
        v: [1., -1e-4, 0.],
        radiance,
    }
}
// Independent f64 2D inverse, deliberately not a Gram determinant or the shader q algorithm.
fn qualify() {
    let vy = f64::from(-1e-4f32);
    for x in [1. - 1e-6, 1. + 1e-6] {
        for y in [f64::from(-5e-5f32) - 1e-6, f64::from(-5e-5f32) + 1e-6] {
            let t = y / vy;
            let s = x - t;
            assert!(
                (0.45..0.55).contains(&s) && (0.45..0.55).contains(&t),
                "fixture outside: {s} {t}"
            );
        }
    }
    let u = [1f32, 0., 0.];
    let v = [1f32, -1e-4, 0.];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    assert_eq!(dot(u, u) * dot(v, v) - dot(u, v) * dot(u, v), 0.);
    assert!(vy.abs() > 0.);
}
#[test]
fn skew_fixture_has_positive_f64_area_and_interior_roi_despite_f32_gram_cancellation() {
    qualify();
    prepare::prepare(&{
        let mut s = plane();
        s.lights.push(rectangle([2., 1., 0.5]));
        s
    })
    .unwrap();
}
#[test]
#[ignore = "actual two-ABI GPU RenderJob; explicit evidence directory required"]
fn skew_rectangle_is_seen_by_mirror_and_blocks_directional_shadow() {
    qualify();
    let out = output();
    let mut failures = Vec::new();
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let d = domain(abi);
        let dir = out.join(format!("{abi:?}"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("production.wgsl"),
            pathtrace::shader_sources_for_abi(abi)[0].1,
        )
        .unwrap();
        let mut mirror = plane();
        mirror.materials[0].metallic = 1.;
        mirror.materials[0].roughness = 0.;
        mirror.materials[0].extensions.specular_weight = 1.;
        let expected = [2., 1., 0.5];
        mirror.lights.push(rectangle(expected));
        let image = render(d.clone(), abi, &mirror, camera(), 2);
        save(&dir, "mirror", &image);
        if image
            .pixels
            .iter()
            .any(|p| (0..3).any(|c| (p[c] - expected[c]).abs() > 1e-5))
        {
            failures.push(format!(
                "{abi:?} mirror expected {expected:?}; first {:?}",
                image.pixels[0]
            ));
        }
        let mut receiver = plane();
        receiver.lights.push(TraceLight::Directional {
            direction: [0., 0., -1.],
            radiance: [2., 1., 0.5],
        });
        let control = render(d.clone(), abi, &receiver, camera(), 1);
        save(&dir, "directional-control", &control);
        for p in &control.pixels {
            for c in 0..3 {
                assert!(
                    (f64::from(p[c]) - f64::from(expected[c]) / std::f64::consts::PI).abs() < 2e-6,
                    "Lambert control {p:?}"
                );
            }
        }
        receiver.lights.push(rectangle([0.; 3]));
        let shadow = render(d.clone(), abi, &receiver, camera(), 1);
        save(&dir, "directional-shadow", &shadow);
        if shadow.pixels.iter().any(|p| p[..3] != [0.; 3]) {
            failures.push(format!(
                "{abi:?} directional blocker leaked; first {:?}",
                shadow.pixels[0]
            ));
        }
        wait(&d);
    }
    std::fs::write(out.join("fixture-and-result.txt"),format!("u=(1,0,0) v=(1,-1e-4,0); f64 ROI s,t in (0.45,0.55), f32 Gram=0; dimensions8x8 spp1; RGB tolerance mirror1e-5 directionalcontrol2e-6 shadow exact0; failures={failures:#?}\n")).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[derive(Debug)]
struct BoundaryCase {
    name: String,
    origin: [f32; 3],
    direction: [f32; 3],
    maximum: f32,
    u: [f32; 3],
    v: [f32; 3],
}
fn boundary_cases() -> Vec<BoundaryCase> {
    let mut cases = vec![];
    // Dyadic width gives exactly representable edge and corner points. It has
    // the same f32 Gram cancellation as the decimal real-Job fixture above.
    for (name, u, v) in [
        ("orthogonal", [1., 0., 0.], [0., 1., 0.]),
        ("skew", [1., 0., 0.], [1., -2f32.powi(-14), 0.]),
        ("skew-flipped", [1., -2f32.powi(-14), 0.], [1., 0., 0.]),
    ] {
        for (label, a, b) in [
            ("center", 0.5, 0.5),
            ("edge-s0", 0., 0.5),
            ("edge-s1", 1., 0.5),
            ("edge-t0", 0.5, 0.),
            ("edge-t1", 0.5, 1.),
            ("corner00", 0., 0.),
            ("corner10", 1., 0.),
            ("corner01", 0., 1.),
            ("corner11", 1., 1.),
        ] {
            let x = u[0] * a + v[0] * b;
            let y = u[1] * a + v[1] * b;
            for (side, z, dz) in [("front", 1., -1.), ("back", -1., 1.)] {
                cases.push(BoundaryCase {
                    name: format!("{name}/{label}/{side}"),
                    origin: [x, y, z],
                    direction: [0., 0., dz],
                    maximum: 2.,
                    u,
                    v,
                });
            }
        }
        let center = [(u[0] + v[0]) * 0.5, (u[1] + v[1]) * 0.5];
        for (label, z, dz, maximum) in [
            ("t-zero", 0., -1., 2.),
            ("t-negative", -1., -1., 2.),
            ("max-below", 1., -1., f32::from_bits(1f32.to_bits() - 1)),
            ("max-exact", 1., -1., 1.),
            ("max-above", 1., -1., f32::from_bits(1f32.to_bits() + 1)),
            ("parallel", 1., 0., 2.),
        ] {
            cases.push(BoundaryCase {
                name: format!("{name}/{label}"),
                origin: [center[0], center[1], z],
                direction: [0., 0., dz],
                maximum,
                u,
                v,
            });
        }
    }
    // Exact one-f32-step excursions on each side, selected in world coordinates
    // rather than creating a sub-ULP UV delta that disappears when packed.
    let up = |x: f32| f32::from_bits(x.to_bits() + 1);
    let down = |x: f32| f32::from_bits(x.to_bits() - 1);
    for (label, x, y) in [
        ("s-below", down(0.5), -2f32.powi(-15)),
        ("s-above", up(1.5), -2f32.powi(-15)),
        ("t-below", 0.5, 2f32.powi(-30)),
        ("t-above", 1.5, -up(2f32.powi(-14))),
    ] {
        cases.push(BoundaryCase {
            name: format!("skew/one-step-outside/{label}"),
            origin: [x, y, 1.],
            direction: [0., 0., -1.],
            maximum: 2.,
            u: [1., 0., 0.],
            v: [1., -2f32.powi(-14), 0.],
        });
    }
    cases
}
fn cross64(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot64(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
// Independent f64 Cramer solve: t*d - s*u - v*b = -origin. No q
// expansions, production plane threshold, Gram determinant or epsilon region.
fn boundary_reference(c: &BoundaryCase) -> Option<[f64; 3]> {
    let d = c.direction.map(f64::from);
    let u = c.u.map(|x| -f64::from(x));
    let v = c.v.map(|x| -f64::from(x));
    let r = c.origin.map(|x| -f64::from(x));
    let determinant = dot64(d, cross64(u, v));
    if determinant == 0. {
        return None;
    }
    let t = dot64(r, cross64(u, v)) / determinant;
    let a = dot64(d, cross64(r, v)) / determinant;
    let b = dot64(d, cross64(u, r)) / determinant;
    if t > 0. && t < f64::from(c.maximum) && (0.0..=1.).contains(&a) && (0.0..=1.).contains(&b) {
        Some([t, a, b])
    } else {
        None
    }
}
fn block(source: &str, marker: &str) -> String {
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
                return source[start..open + i + 1].into();
            }
        }
    }
    panic!("unterminated {marker}")
}
fn boundary_probe_source(abi: TraceAbi) -> String {
    let production = pathtrace::shader_sources_for_abi(abi)[0].1;
    let mut source = String::new();
    // Type/constant declarations are copied without changing production bodies.
    for line in production.lines() {
        let line = line.trim_start();
        if line.starts_with("struct ") {
            let name = line[7..]
                .split(|c: char| c == ' ' || c == '{')
                .next()
                .unwrap();
            source.push_str(&block(production, &format!("struct {name} {{")));
            source.push('\n');
        } else if line.starts_with("alias ")
            || line.starts_with("const ")
            || line.starts_with("override ")
        {
            let offset = production.find(line).unwrap();
            let end = production[offset..].find(';').unwrap();
            source.push_str(&production[offset..offset + end + 1]);
            source.push('\n');
        }
    }
    source.push_str("var<private> shadow_query_fault:u32;\nvar<private> triangles:array<Triangle,1>;\nvar<workgroup> solid_rounding_slots:array<atomic<u32>,64>;\nvar<private> solid_lane_index:u32;\n");
    let functions: Vec<_> = production
        .lines()
        .filter_map(|line| line.strip_prefix("fn "))
        .map(|line| {
            let name = line.split('(').next().unwrap();
            (name, block(production, &format!("fn {name}(")))
        })
        .collect();
    let mut names = vec!["rectangle_hit", "point_ray"];
    let mut done = std::collections::BTreeSet::new();
    while let Some(name) = names.pop() {
        if !done.insert(name) {
            continue;
        }
        let body = &functions.iter().find(|(n, _)| *n == name).unwrap().1;
        for (dep, _) in &functions {
            if *dep != name && body.contains(&format!("{dep}(")) {
                names.push(dep);
            }
        }
        source.push_str(body);
        source.push('\n');
    }
    source.push_str(
        r#"
@group(0) @binding(0) var<storage,read_write> boundary_rows:array<vec4<f32>>;
@compute @workgroup_size(1) fn observe_rectangle(@builtin(global_invocation_id) id:vec3<u32>){
 let i=id.x*6u;solid_lane_index=0u;shadow_query_fault=0u;
 let ray=point_ray(boundary_rows[i].xyz,boundary_rows[i+1u].xyz,0u);
 var light:Light;light.p0=vec4<f32>(0.0);light.p1=boundary_rows[i+2u];light.p2=boundary_rows[i+3u];
 let candidate=rectangle_hit(ray,light,boundary_rows[i].w);
 boundary_rows[i+5u]=vec4<f32>(candidate,f32(shadow_query_fault));
}
"#,
    );
    source
}
#[test]
fn rectangle_boundary_fixture_and_production_probe_are_valid() {
    let cases = boundary_cases();
    assert_eq!(cases.len(), 76);
    for c in &cases {
        let hit = boundary_reference(c);
        if c.name.contains("outside")
            || c.name.contains("t-zero")
            || c.name.contains("t-negative")
            || c.name.contains("max-below")
            || c.name.contains("max-exact")
            || c.name.contains("parallel")
        {
            assert!(hit.is_none(), "{c:?} {hit:?}");
        } else {
            assert!(hit.is_some(), "{c:?}");
        }
    }
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let s = boundary_probe_source(abi);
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
#[ignore = "actual GPU full production rectangle_hit, strict independent boundary oracle"]
fn production_rectangle_hit_obeys_closed_face_and_open_ray_interval() {
    use wgpu::util::DeviceExt;
    let out = output();
    let cases = boundary_cases();
    let mut failures = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let d = domain(abi);
        let source = boundary_probe_source(abi);
        std::fs::write(out.join(format!("{abi:?}-boundary.wgsl")), &source).unwrap();
        let module = d
            .device()
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("full production rectangle_hit strict boundary gate"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = d
            .device()
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("observe_rectangle"),
                compilation_options: Default::default(),
                cache: None,
            });
        let mut rows = vec![];
        for c in &cases {
            rows.extend([
                [c.origin[0], c.origin[1], c.origin[2], c.maximum],
                [c.direction[0], c.direction[1], c.direction[2], 0.],
                [c.u[0], c.u[1], c.u[2], 0.],
                [c.v[0], c.v[1], c.v[2], 0.],
                [0.; 4],
                [0.; 4],
            ]);
        }
        let bytes = bytemuck::cast_slice(&rows);
        std::fs::write(out.join(format!("{abi:?}-boundary-input.bin")), bytes).unwrap();
        let buffer = d
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
        let readback = d.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes.len() as u64,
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
            pass.dispatch_workgroups(cases.len() as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffer, 0, &readback, 0, bytes.len() as u64);
        let pins = d.new_frame().unwrap();
        d.submit_tracked(encoder.finish(), pins).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        wait(&d);
        rx.recv_timeout(Duration::from_secs(120)).unwrap().unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        std::fs::write(out.join(format!("{abi:?}-boundary-output.bin")), &mapped).unwrap();
        let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
        let mut report = String::new();
        for (i, c) in cases.iter().enumerate() {
            let actual = values[i * 6 + 5];
            let expected = boundary_reference(c);
            let okay = actual.iter().all(|v| v.is_finite())
                && actual[3] == 0.
                && match expected {
                    Some(e) => {
                        actual[0] > 0.
                            && (0..3).all(|axis| (f64::from(actual[axis]) - e[axis]).abs() < 2e-7)
                    }
                    None => actual[0] < 0.,
                };
            report.push_str(&format!(
                "{} input={c:?} oracle={expected:?} actual={actual:?} pass={okay}\n",
                c.name
            ));
            if !okay {
                failures.push(format!(
                    "{abi:?} {} expected{expected:?} actual{actual:?}",
                    c.name
                ));
            }
        }
        std::fs::write(out.join(format!("{abi:?}-boundary.txt")), report).unwrap();
        drop(mapped);
        readback.unmap();
    }
    std::fs::write(out.join("result.txt"),format!("complete production rectangle_hit and point_ray; ordinary NONE; no epsilon in hit/miss oracle; numeric tolerance2e-7 only after exact classification; failures={failures:#?}\n")).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "actual GPU fixed distant-unit-rectangle range diagnostic with old-function control"]
fn distant_unit_rectangle_keeps_ordinary_ray_range_without_underflow() {
    use wgpu::util::DeviceExt;
    let out = output();
    let z = 1e13f32;
    let fixtures = [
        ("unit", [-0.5, 0.5, z], [1., 0., 0.], [0., -1., 0.]),
        ("skew", [-1., 5e-5, z], [1., 0., 0.], [1., -1e-4, 0.]),
    ];
    for (geometry, corner, u, v) in fixtures {
        let out = out.join(geometry);
        std::fs::create_dir(&out).unwrap();
        let expected = [f64::from(z), 0.5, 0.5];
        // Formal preparation qualification precedes the diagnostic GPU dispatch.
        let mut scene = plane();
        scene.lights.push(TraceLight::Rectangle {
            corner,
            u,
            v,
            radiance: [1.; 3],
        });
        let reference_case = BoundaryCase {
            name: geometry.into(),
            origin: corner.map(|x| -x),
            direction: [0., 0., 1.],
            maximum: 1e30,
            u,
            v,
        };
        assert_eq!(boundary_reference(&reference_case), Some(expected));
        let prepared = prepare::prepare(&scene);
        std::fs::write(out.join("qualification.txt"),format!("source corner{corner:?},u{u:?},v{v:?}; ray origin0 direction+Z maximum1e30; independent f64 Cramer solve={expected:?}; prepare={:?}\n",prepared.as_ref().map(|_|"accepted"))).unwrap();
        prepared.unwrap();
        assert!(expected[0] > 0. && expected[0] < f64::from(1e30f32));
        let old_body = block(
            include_str!("fixtures/rectangle-gram-v1.wgsl"),
            "fn rectangle_hit(",
        );
        // Optional controlled-diagnostic input may only confirm the same frozen
        // old function. It cannot replace the regression oracle or implementation.
        if let Some(old_path) = std::env::var_os("CELL_RECTANGLE_OLD_SOURCE") {
            let old_path = PathBuf::from(old_path);
            assert!(old_path.starts_with("/Volumes/App/codex"));
            let old = std::fs::read_to_string(old_path).unwrap();
            assert_eq!(
                block(&old, "fn rectangle_hit("),
                old_body,
                "external old control differs from the repo-frozen b8bf3953 function"
            );
        }
        let current = pathtrace::shader_sources_for_abi(TraceAbi::Compact4)[0].1;
        let current_body = block(current, "fn rectangle_hit(");
        let rows: [[f32; 4]; 6] = [
            [0., 0., 0., 1e30],
            [0., 0., 1., 0.],
            [u[0], u[1], u[2], 0.],
            [v[0], v[1], v[2], 0.],
            [corner[0], corner[1], corner[2], 0.],
            [0.; 4],
        ];
        let mut failures = vec![];
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let d = domain(abi);
            for name in ["old", "candidate"] {
                let mut source = boundary_probe_source(abi)
                    .replace("light.p0=vec4<f32>(0.0);", "light.p0=boundary_rows[i+4u];");
                assert!(source.contains("light.p0=boundary_rows[i+4u];"));
                if name == "old" {
                    source = source.replace(&current_body, &old_body);
                }
                std::fs::write(out.join(format!("{abi:?}-{name}.wgsl")), &source).unwrap();
                let module = wgpu::naga::front::wgsl::parse_str(&source)
                    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .unwrap();
                let shader = d
                    .device()
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("fixed ordinary rectangle range diagnostic"),
                        source: wgpu::ShaderSource::Wgsl(source.into()),
                    });
                let pipeline =
                    d.device()
                        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                            label: None,
                            layout: None,
                            module: &shader,
                            entry_point: Some("observe_rectangle"),
                            compilation_options: Default::default(),
                            cache: None,
                        });
                let bytes = bytemuck::cast_slice(&rows);
                let buffer = d
                    .device()
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: None,
                        contents: bytes,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                    });
                let readback = d.device().create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 96,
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
                    pass.dispatch_workgroups(1, 1, 1);
                }
                encoder.copy_buffer_to_buffer(&buffer, 0, &readback, 0, 96);
                let pins = d.new_frame().unwrap();
                d.submit_tracked(encoder.finish(), pins).unwrap();
                let (tx, rx) = std::sync::mpsc::channel();
                readback
                    .slice(..)
                    .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
                wait(&d);
                rx.recv_timeout(Duration::from_secs(120)).unwrap().unwrap();
                let mapped = readback.slice(..).get_mapped_range().unwrap();
                std::fs::write(out.join(format!("{abi:?}-{name}-raw.bin")), &mapped).unwrap();
                let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
                let actual = values[5];
                let pass = if name == "old" && geometry == "skew" {
                    actual[0] < 0. && actual[3] == 0.
                } else {
                    actual[0] == z && actual[1] == 0.5 && actual[2] == 0.5 && actual[3] == 0.
                };
                let report = format!(
                    "{geometry}/{abi:?}/{name} expected={expected:?} (old skew expected original-defect miss),actual={actual:?},pass={pass}\n"
                );
                eprint!("{report}");
                std::fs::write(out.join(format!("{abi:?}-{name}.txt")), &report).unwrap();
                if !pass {
                    failures.push(report);
                }
                drop(mapped);
                readback.unmap();
            }
        }
        std::fs::write(out.join("result.txt"), format!("{failures:#?}\n")).unwrap();
        assert!(failures.is_empty(), "{failures:#?}");
    }
}

#[test]
fn distant_unit_and_skew_rectangle_fixtures_prepare_and_have_exact_f64_center() {
    let z = 1e13f32;
    for (name, corner, u, v) in [
        ("unit", [-0.5, 0.5, z], [1., 0., 0.], [0., -1., 0.]),
        ("skew", [-1., 5e-5, z], [1., 0., 0.], [1., -1e-4, 0.]),
    ] {
        let reference = BoundaryCase {
            name: name.into(),
            origin: corner.map(|x| -x),
            direction: [0., 0., 1.],
            maximum: 1e30,
            u,
            v,
        };
        assert_eq!(
            boundary_reference(&reference),
            Some([f64::from(z), 0.5, 0.5])
        );
        let mut source = plane();
        source.lights.push(TraceLight::Rectangle {
            corner,
            u,
            v,
            radiance: [1.; 3],
        });
        prepare::prepare(&source).unwrap();
    }
}
