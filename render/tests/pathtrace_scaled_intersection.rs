#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Numerical probes appended to both complete production shader sources.
//! Input rows are test storage, not the production scene ABI. The actual Job
//! upload/traversal regression is separate; this probe exercises production
//! scaled_triangle_hit/geometric_normal/solid_crossing_distance and plane_bary against f64 oracles.
use render::pathtrace::{TraceAbi, shader_sources_for_abi};
use sha2::{Digest, Sha256};
use wgpu::util::DeviceExt;

const PROBE: &str = r#"
struct ScaleCase { e1:vec4<f32>, e2:vec4<f32>, delta:vec4<f32>, direction:vec4<f32>, rows:array<vec4<f32>,3> }
@group(1) @binding(0) var<storage,read> scale_cases:array<ScaleCase>;
@group(1) @binding(1) var<storage,read_write> scale_output:array<vec4<f32>>;
// Frozen original opaque expression, independent of the new helper/dispatch.
fn original_hit(a:vec3<f32>,b:vec3<f32>,d:vec3<f32>,v:vec3<f32>,maximum:f32,double_sided:u32)->vec3<f32> {
 let normal=cross(a,b);
 if double_sided==0u && dot(normal,v)>=0.0 {return vec3<f32>(-1.0);}
 let q=cross(v,b);let determinant=dot(a,q);
 if abs(determinant)<=1e-7*length(normal)*length(v) {return vec3<f32>(-1.0);}
 let inverse=1.0/determinant;
 let u=dot(d,q)*inverse;if u<0.0 || u>1.0 {return vec3<f32>(-1.0);}
 let r=cross(d,a);let w=dot(v,r)*inverse;
 if w<0.0 || u+w>1.0 {return vec3<f32>(-1.0);}
 let t=dot(b,r)*inverse;if t<=0.0 || t>=maximum {return vec3<f32>(-1.0);}
 return vec3<f32>(t,u,w);
}
@compute @workgroup_size(64)
fn scale_probe_main(@builtin(global_invocation_id) id:vec3<u32>) {
 solid_lane_index=id.x%64u;
 if id.x>=arrayLength(&scale_cases) {return;}
 let c=scale_cases[id.x];let both=u32(c.delta.w);
 var a=c.e1.xyz;var b=c.e2.xyz;var d=c.delta.xyz;var v=c.direction.xyz;
 // The caller supplies the same positive power-of-two local coordinate change
 // as triangle_hit. No intersection/normal algorithm is copied into the probe.
 if c.e2.w>0.5 {
  let divisor=geometry_scale(max(max_abs3(a),max(max_abs3(b),max(max_abs3(d),max_abs3(v)))));
  a/=divisor;b/=divisor;d/=divisor;v/=divisor;
 }
 let hit=scaled_triangle_hit(a,b,d,v,c.e1.w,both);
 var inst:Instance;inst.normal=c.rows;
 let normal=geometric_normal(inst,c.e1.xyz,c.e2.xyz);
 let old=original_hit(c.e1.xyz,c.e2.xyz,c.delta.xyz,c.direction.xyz,c.e1.w,both);
 let old_normal=safe_normalize(vector(inst.normal,cross(c.e1.xyz,c.e2.xyz)));
 var tri:Triangle;
 tri.positions[0]=vec4<f32>(0.0);tri.positions[1]=vec4<f32>(c.e1.xyz,0.0);tri.positions[2]=vec4<f32>(c.e2.xyz,0.0);
 let crossing=solid_crossing_distance(point_ray(c.delta.xyz,c.direction.xyz,0u),tri);
 let denominator_sign=solid_qsign(crossing.denominator);
 var plane_t=0.0;
 if denominator_sign!=0 {plane_t=solid_qdiv(crossing.numerator,crossing.denominator).x;}
 let bary=plane_bary(tri,c.delta.xyz,c.direction.xyz);
 let i=6u*id.x;
 scale_output[i]=vec4<f32>(hit,0.0);scale_output[i+1u]=vec4<f32>(normal,0.0);
 scale_output[i+2u]=vec4<f32>(old,0.0);scale_output[i+3u]=vec4<f32>(old_normal,0.0);
 scale_output[i+4u]=vec4<f32>(plane_t,f32(denominator_sign),f32(solid_qsign(crossing.numerator)),crossing.denominator.x+crossing.denominator.y);
 scale_output[i+5u]=vec4<f32>(bary,0.0);
}
"#;
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Input {
    e1: [f32; 4],
    e2: [f32; 4],
    delta: [f32; 4],
    direction: [f32; 4],
    rows: [[f32; 4]; 3],
}
struct Case {
    name: String,
    input: Input,
    ordinary: bool,
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn xyz(a: [f32; 4]) -> [f64; 3] {
    [a[0] as f64, a[1] as f64, a[2] as f64]
}
fn oracle_hit(c: &Input) -> Option<[f64; 3]> {
    let (a, b, d, v) = (xyz(c.e1), xyz(c.e2), xyz(c.delta), xyz(c.direction));
    let n = cross(a, b);
    if c.delta[3] == 0. && dot(n, v) >= 0. {
        return None;
    }
    let q = cross(v, b);
    let determinant = dot(a, q);
    if determinant == 0. {
        return None;
    }
    let u = dot(d, q) / determinant;
    let r = cross(d, a);
    let w = dot(v, r) / determinant;
    let t = dot(b, r) / determinant;
    (u >= 0. && w >= 0. && u + w <= 1. && t > 0. && t < f64::from(c.e1[3])).then_some([t, u, w])
}
fn oracle_normal(c: &Input) -> [f64; 3] {
    let n = cross(xyz(c.e1), xyz(c.e2));
    let transformed = c.rows.map(|row| dot(xyz(row), n));
    let length = dot(transformed, transformed).sqrt();
    if length == 0. {
        [0.; 3]
    } else {
        transformed.map(|v| v / length)
    }
}
// Plane crossing has no sidedness, positive-t or maximum clipping: even a
// rejected opaque hit must preserve the denominator sign at an owner boundary.
fn oracle_crossing(c: &Input) -> (Option<f64>, f64, f64) {
    let normal = cross(xyz(c.e1), xyz(c.e2));
    let numerator = -dot(normal, xyz(c.delta));
    let denominator = dot(normal, xyz(c.direction));
    let sign = |value: f64| {
        if value > 0. {
            1.
        } else if value < 0. {
            -1.
        } else {
            0.
        }
    };
    (
        (denominator != 0.).then(|| numerator / denominator),
        sign(denominator),
        sign(numerator),
    )
}
// Independent f64 plane projection followed by a Gram-matrix solve; unlike
// triangle clipping, UV footprints remain valid outside the face and at t <= 0.
fn oracle_plane_bary(c: &Input) -> Option<[f64; 2]> {
    let (t, _, _) = oracle_crossing(c);
    let t = t?;
    let a = xyz(c.e1);
    let b = xyz(c.e2);
    let origin = xyz(c.delta);
    let direction = xyz(c.direction);
    let point = std::array::from_fn(|i| origin[i] + t * direction[i]);
    let aa = dot(a, a);
    let ab = dot(a, b);
    let bb = dot(b, b);
    let ap = dot(a, point);
    let bp = dot(b, point);
    let determinant = aa * bb - ab * ab;
    Some([
        (ap * bb - bp * ab) / determinant,
        (bp * aa - ap * ab) / determinant,
    ])
}
fn fixtures() -> Vec<Case> {
    let mut cases = Vec::new();
    for exponent in [-80, -66, -40, -20, 0, 20, 50] {
        let s = 2f32.powi(exponent);
        let ordinary = (-20..=20).contains(&exponent);
        let base = Input {
            e1: [s, 0., 0., 2.],
            e2: [0., s, 0., (!ordinary) as u8 as f32],
            delta: [0.25 * s, 0.25 * s, s, 0.],
            direction: [0., 0., -s, 0.],
            rows: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
        };
        for variant in 0..11 {
            let mut c = base;
            let label = match variant {
                0 => "front-single",
                1 => {
                    c.delta[2] = -s;
                    c.direction[2] = s;
                    "back-culled"
                }
                2 => {
                    c.delta[2] = -s;
                    c.direction[2] = s;
                    c.delta[3] = 1.;
                    "back-double"
                }
                3 => {
                    c.direction = [s, 0., 0., 0.];
                    "parallel"
                }
                4 => {
                    c.delta[0] = 1.25 * s;
                    "outside"
                }
                5 => {
                    c.e1[3] = 0.5;
                    "maximum-before"
                }
                6 => {
                    c.e1[3] = 1.;
                    "maximum-exclusive"
                }
                7 => {
                    c.e1[3] = -1.;
                    "negative-maximum"
                }
                8 => {
                    c.delta[2] = 0.;
                    "zero-t"
                }
                9 => {
                    c.delta[2] = -s;
                    "negative-t"
                }
                _ => {
                    c.delta[3] = 1.;
                    "front-double"
                }
            };
            cases.push(Case {
                name: format!("2^{exponent}/{label}"),
                input: c,
                ordinary,
            });
        }
        for (label, mirror) in [("tilted-nonuniform", 1.), ("tilted-mirrored", -1.)] {
            let mut c = base;
            c.e1 = [s, 2. * s, 0., 2.];
            c.e2 = [0., s, 3. * s, (!ordinary) as u8 as f32];
            c.delta = [0.25 * s, 0.75 * s, 1.75 * s, 1.];
            c.rows = [
                [1. / s, 0., 0., 0.],
                [0., 2. / s, 0., 0.],
                [0., 0., mirror * 0.5 / s, 0.],
            ];
            cases.push(Case {
                name: format!("2^{exponent}/{label}"),
                input: c,
                ordinary: exponent == 0,
            });
        }
    }
    cases
}
fn source(abi: TraceAbi) -> String {
    format!("{}\n{PROBE}", shader_sources_for_abi(abi)[0].1)
}
#[test]
fn scaled_intersection_probe_validates_both_abis_and_f64_fixture_contract() {
    assert_eq!(std::mem::size_of::<Input>(), 112);
    let trace = include_str!("../src/pathtrace/shaders/trace.wgsl");
    let interval = trace
        .split("fn accepted_triangle_interval(")
        .nth(1)
        .unwrap()
        .split("fn trace_blas(")
        .next()
        .unwrap();
    assert!(interval.contains("if candidate.x==0.0"));
    assert!(interval.contains("solid_crossing_distance(ray,tri).denominator"));
    assert!(!interval.contains("solid_plane_distance(ray,tri).denominator"));
    assert!(!trace.contains("solid_plane_distance("));
    let sss = include_str!("../src/pathtrace/shaders/subsurface.wgsl");
    assert!(sss.contains("solid_crossing_distance(local_ray(ray,instance),face).denominator"));
    assert!(!sss.contains("solid_plane_distance("));
    for c in fixtures() {
        let hit = oracle_hit(&c.input);
        if c.name.ends_with("front-single")
            || c.name.ends_with("front-double")
            || c.name.ends_with("back-double")
            || c.name.contains("tilted-")
        {
            assert_eq!(hit, Some([1., 0.25, 0.25]), "{}", c.name);
        } else {
            assert!(hit.is_none(), "{}", c.name);
        }
        let (plane_t, denominator_sign, _) = oracle_crossing(&c.input);
        if c.name.ends_with("parallel") {
            assert_eq!(plane_t, None);
            assert_eq!(denominator_sign, 0.);
        } else {
            let expected_t = if c.name.ends_with("zero-t") {
                0.
            } else if c.name.ends_with("negative-t") {
                -1.
            } else {
                1.
            };
            assert_eq!(plane_t, Some(expected_t), "{}", c.name);
            assert_ne!(denominator_sign, 0.);
        }
        let expected_bary = if c.name.ends_with("parallel") {
            None
        } else if c.name.ends_with("outside") {
            Some([1.25, 0.25])
        } else {
            Some([0.25, 0.25])
        };
        assert_eq!(oracle_plane_bary(&c.input), expected_bary, "{}", c.name);
        let n = oracle_normal(&c.input);
        assert!((dot(n, n) - 1.).abs() < 1e-14, "{}", c.name);
    }
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let text = source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|e| panic!("{abi:?}: {}", e.emit_to_string(&text)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{abi:?}: {e:?}"));
    }
}
#[test]
#[ignore = "actual GPU production helper numeric probe; run serially with fresh CELL_SCALE_PROBE_OUTPUT"]
fn scaled_intersection_and_geometric_normal_gpu_match_f64_and_ordinary_bits() {
    let output = std::path::PathBuf::from(
        std::env::var_os("CELL_SCALE_PROBE_OUTPUT").expect("fresh output directory"),
    );
    assert!(output.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&output).unwrap();
    let cases = fixtures();
    let inputs: Vec<_> = cases.iter().map(|c| c.input).collect();
    std::fs::write(output.join("inputs.f32le"), bytemuck::cast_slice(&inputs)).unwrap();
    let expected = cases
        .iter()
        .map(|case| {
            format!(
                "{}\t{}\t{:?}\t{:?}\t{:?}\t{:?}\n",
                case.name,
                case.ordinary,
                oracle_hit(&case.input),
                oracle_normal(&case.input),
                oracle_crossing(&case.input),
                oracle_plane_bary(&case.input)
            )
        })
        .collect::<String>();
    std::fs::write(
        output.join("cases.txt"),
        format!("name\tordinary_bits\texpected_hit(t,u,v)\texpected_normal(x,y,z)\tcrossing(t,den_sign,num_sign)\tplane_bary(u,v)\n{expected}"),
    )
    .unwrap();
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        std::fs::write(
            output.join("adapter.txt"),
            format!("{:?}", adapter.get_info()),
        )
        .unwrap();
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        let mut other_abi = None;
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("scale probe input"),
                contents: bytemuck::cast_slice(&inputs),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let size = (cases.len() * 96) as u64;
            let data = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let binding = |binding, read_only| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            let empty = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[],
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[binding(0, true), binding(1, false)],
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&empty), Some(&layout)],
                immediate_size: 0,
            });
            let text = source(abi);
            std::fs::write(
                output.join(format!("{abi:?}-source.sha256")),
                format!("{:x}\n", Sha256::digest(text.as_bytes())),
            )
            .unwrap();
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("production scaled geometry probe"),
                source: wgpu::ShaderSource::Wgsl(text.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some("scale_probe_main"),
                compilation_options: Default::default(),
                cache: None,
            });
            let empty_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &empty,
                entries: &[],
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: input.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: data.as_entire_binding(),
                    },
                ],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &empty_group, &[]);
                pass.set_bind_group(1, &group, &[]);
                pass.dispatch_workgroups((cases.len() as u32).div_ceil(64), 1, 1);
            }
            encoder.copy_buffer_to_buffer(&data, 0, &read, 0, size);
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(30)),
                })
                .unwrap();
            rx.recv().unwrap().unwrap();
            let mapped = read.slice(..).get_mapped_range().unwrap();
            let bytes = mapped.to_vec();
            drop(mapped);
            read.unmap();
            std::fs::write(output.join(format!("{abi:?}-output.f32le")), &bytes).unwrap();
            let values: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            for (i, c) in cases.iter().enumerate() {
                let row = &values[i * 24..i * 24 + 24];
                match oracle_hit(&c.input) {
                    Some(expected) => {
                        for k in 0..3 {
                            assert!(
                                row[k].is_finite()
                                    && (f64::from(row[k]) - expected[k]).abs() < 2e-6,
                                "{abi:?}/{} hit {row:?}",
                                c.name
                            );
                        }
                    }
                    None => assert_eq!(&row[..3], &[-1.; 3], "{abi:?}/{}", c.name),
                }
                let normal = oracle_normal(&c.input);
                for k in 0..3 {
                    assert!(
                        row[4 + k].is_finite() && (f64::from(row[4 + k]) - normal[k]).abs() < 2e-6,
                        "{abi:?}/{} normal {row:?}",
                        c.name
                    );
                }
                let (plane_t, denominator_sign, numerator_sign) = oracle_crossing(&c.input);
                assert_eq!(
                    f64::from(row[17]),
                    denominator_sign,
                    "{abi:?}/{} crossing denominator sign",
                    c.name
                );
                assert_eq!(
                    f64::from(row[18]),
                    numerator_sign,
                    "{abi:?}/{} crossing numerator sign",
                    c.name
                );
                assert!(
                    row[19].is_finite(),
                    "{abi:?}/{} crossing denominator",
                    c.name
                );
                if let Some(expected_t) = plane_t {
                    assert!(
                        row[19] != 0. && f64::from(row[19]).signum() == denominator_sign,
                        "{abi:?}/{} crossing denominator lost range",
                        c.name
                    );
                    assert!(
                        row[16].is_finite() && (f64::from(row[16]) - expected_t).abs() < 2e-6,
                        "{abi:?}/{} crossing t {} != {expected_t}",
                        c.name,
                        row[16]
                    );
                } else {
                    assert_eq!(row[19], 0., "{abi:?}/{} parallel denominator", c.name);
                    assert_eq!(row[16], 0., "{abi:?}/{} parallel t sentinel", c.name);
                }
                if let Some(expected_uv) = oracle_plane_bary(&c.input) {
                    assert_eq!(row[22], 1., "{abi:?}/{} plane bary valid", c.name);
                    for k in 0..2 {
                        assert!(
                            row[20 + k].is_finite()
                                && (f64::from(row[20 + k]) - expected_uv[k]).abs() < 2e-6,
                            "{abi:?}/{} plane bary {:?} != {expected_uv:?}",
                            c.name,
                            &row[20..23]
                        );
                    }
                } else {
                    assert_eq!(
                        &row[20..23],
                        &[0.; 3],
                        "{abi:?}/{} parallel plane bary",
                        c.name
                    );
                }
                if c.ordinary {
                    for k in 0..3 {
                        assert_eq!(
                            row[k].to_bits(),
                            row[8 + k].to_bits(),
                            "{abi:?}/{} original hit channel{k}",
                            c.name
                        );
                        assert_eq!(
                            row[4 + k].to_bits(),
                            row[12 + k].to_bits(),
                            "{abi:?}/{} original normal channel{k}",
                            c.name
                        );
                    }
                }
            }
            if let Some(previous) = &other_abi {
                assert_eq!(previous, &bytes, "both ABI helper outputs");
            } else {
                other_abi = Some(bytes);
            }
            let scopes = (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            );
            assert!(
                scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
                "{scopes:?}"
            );
        }
    });
}
