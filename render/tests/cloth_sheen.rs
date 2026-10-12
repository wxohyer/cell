#![cfg(not(target_arch = "wasm32"))]
#[path = "support/sheen_reference.rs"]
mod reference;
#[cfg(feature = "pathtrace")]
mod base_coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}

#[test]
fn ltc_pdf_integrates_to_one_and_matches_sampled_moments() {
    let table = reference::table();
    assert_eq!(table.len(), 1024);
    assert_eq!(table[0], [0.01415, 0.00060, 0.00001]);
    // Independent uniform-solid-angle midpoint quadrature versus transformed
    // cosine sampling. Neither method uses the other's PDF or weights.
    for r in [0.1, 0.3, 0.5, 0.8, 1.] {
        for mu in [0.05, 0.2, 0.5, 0.9, 1.] {
            let c = reference::coefficients(&table, mu, r);
            if c[2] == 0. {
                continue;
            }
            let mut integral = 0.;
            let mut first = [0.; 3];
            for z in 0..512 {
                for phi in 0..1024 {
                    let z = (z as f64 + 0.5) / 512.;
                    let phi = (phi as f64 + 0.5) * std::f64::consts::TAU / 1024.;
                    let radius = (1. - z * z).sqrt();
                    let v = [radius * phi.cos(), radius * phi.sin(), z];
                    let w = reference::pdf(v, c) * std::f64::consts::TAU / (512. * 1024.);
                    integral += w;
                    for j in 0..3 {
                        first[j] += v[j] * w;
                    }
                }
            }
            assert!(
                (integral - 1.).abs() < 0.0005,
                "r={r} mu={mu} integral={integral}"
            );
            let mut moment = [0.; 3];
            for i in 0..65536 {
                let u = [
                    (i as f64 + 0.5) / 65536.,
                    (i as f64 * 0.6180339887498949).fract(),
                ];
                let v = reference::sample(c, u);
                assert!(v[2] > 0.);
                for j in 0..3 {
                    moment[j] += v[j] / 65536.;
                }
            }
            for j in 0..3 {
                assert!(
                    (moment[j] - first[j]).abs() < 0.0005,
                    "r={r} mu={mu} axis={j} quadrature={} sampled={}",
                    first[j],
                    moment[j]
                );
            }
            // A white base with the Cycles scalar layer attenuation cannot gain
            // energy in any channel; color=white closes the furnace exactly.
            for color in [[1.; 3], [0.2, 0.4, 0.8], [0.; 3]] {
                let scale = 1. - color.into_iter().fold(0., f64::max) * c[2];
                for value in color {
                    let furnace = scale + value * c[2] * integral;
                    assert!((0. ..=1.0005).contains(&furnace));
                }
            }
        }
    }
}

#[test]
fn raster_production_sheen_sources_validate() {
    let sources = [
        render::three_d::static_preview_shader_source(false),
        render::three_d::static_preview_shader_source(true),
    ];
    for source in sources {
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}

#[cfg(feature = "pathtrace")]
const PROBE: &str = r#"
struct SheenCase {params:vec4<f32>,light:vec4<f32>}
@group(1) @binding(0) var<storage,read> sheen_cases:array<SheenCase>;
@group(1) @binding(1) var<storage,read_write> sheen_results:array<vec4<f32>>;
@compute @workgroup_size(32) fn sheen_probe(@builtin(global_invocation_id) id:vec3<u32>) {
 let i=id.x;if i>=arrayLength(&sheen_cases) {return;}
 let item=sheen_cases[i];let mu=item.params.x;let r=item.params.y;let u=item.params.zw;
 let c=sheen_coefficients(mu,r);let sampled=sheen_sample_local(c,u);
 sheen_results[7u*i]=vec4<f32>(c,sheen_density(item.light.xyz,c));
 sheen_results[7u*i+1u]=vec4<f32>(sampled,sheen_density(sampled,c));
 let s=Surface(vec3<f32>(0.0),vec3<f32>(0.0,0.0,1.0),vec3<f32>(0.0,0.0,1.0),vec3<f32>(0.7),vec3<f32>(0.0),0.0,0.0,vec3<f32>(0.0),0.0,vec4<f32>(0.0),vec2<f32>(0.0),0u,vec4<f32>(0.2,0.4,0.8,r));
 let wo=vec3<f32>(sqrt(max(0.0,1.0-mu*mu)),0.0,mu);let state=prepare_bsdf(s,wo,true,true);
 let evaluated=evaluate_prepared_bsdf(s,state,wo,item.light.xyz,true,true);
 sheen_results[7u*i+2u]=vec4<f32>(evaluated.value,evaluated.pdf);
 let result=sample_prepared_bsdf(s,state,wo,true,true,item.light.w,u);
 let checked=evaluate_prepared_bsdf(s,state,wo,result.direction,true,true);
 let expected=checked.value*max(result.direction.z,0.0)/max(checked.pdf,1e-30);
 sheen_results[7u*i+3u]=vec4<f32>(abs(result.weight-expected),abs(result.pdf-checked.pdf));
 var rough=s;rough.roughness=0.5;rough.dielectric_f0=vec3<f32>(0.04);rough.dielectric_f90=1.0;
 var stress=prepare_bsdf(rough,wo,true,true);stress.probability=vec3<f32>(1.0/16777216.0,1.0/16777216.0,1.0-2.0/16777216.0);
 sheen_results[7u*i+4u]=sheen_probabilities(rough,stress,c,true);
 var mirror=s;mirror.dielectric_f0=vec3<f32>(0.04);mirror.dielectric_f90=1.0;
 let mirror_state=prepare_bsdf(mirror,wo,true,true);
 let mirror_sample=sample_prepared_bsdf(mirror,mirror_state,wo,true,true,0.0,u);
 sheen_results[7u*i+5u]=vec4<f32>(mirror_sample.weight*mirror_sample.pdf,select(0.0,1.0,mirror_sample.delta));
 let pmf=sheen_probabilities(rough,stress,c,true);var boundary=0.0;var error=0.0;
 for(var family=0u;family<4u;family++) {
  if pmf[family]<=0.0 {continue;}
  var expected_direction:vec3<f32>;
  if family==3u {expected_direction=sheen_frame(rough.normal,wo)*sheen_sample_local(c,u);}
  else {
   var selector=0.0;if family==1u {selector=stress.probability.x;}
   if family==2u {selector=stress.probability.x+stress.probability.y;}
   expected_direction=sample_base_prepared_bsdf(rough,stress,wo,true,true,selector,u).direction;
  }
  let first=sample_prepared_bsdf(rough,stress,wo,true,true,boundary,u);
  let last=sample_prepared_bsdf(rough,stress,wo,true,true,boundary+pmf[family]-1.0/16777216.0,u);
  error=max(error,max(length(first.direction-expected_direction),length(last.direction-expected_direction)));
  boundary+=pmf[family];
 }
 sheen_results[7u*i+6u]=vec4<f32>(error,boundary,0.0,0.0);
}
"#;
#[cfg(feature = "pathtrace")]
fn probe_source(abi: render::pathtrace::TraceAbi) -> String {
    format!(
        "{}\n{PROBE}",
        render::pathtrace::shader_sources_for_abi(abi)[0].1
    )
}
#[cfg(feature = "pathtrace")]
#[test]
fn pathtrace_sheen_probe_validates_both_abis_without_gpu() {
    for abi in [
        render::pathtrace::TraceAbi::Compact4,
        render::pathtrace::TraceAbi::Extended8,
    ] {
        let source = probe_source(abi);
        let module = wgpu::naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}

#[cfg(feature = "pathtrace")]
#[test]
#[ignore = "requires an exclusive GPU queue and CELL_SHEEN_OUTPUT fresh evidence directory"]
fn production_sheen_gpu_matches_independent_f64_and_sample_eval_on_both_abis() {
    use std::sync::{Arc, Mutex};
    use wgpu::util::DeviceExt;
    let output = std::path::PathBuf::from(
        std::env::var_os("CELL_SHEEN_OUTPUT").expect("fresh evidence directory"),
    );
    assert!(output.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&output).unwrap();
    let mut cases = vec![];
    for r in [0.001f32, 0.03, 0.1, 0.5, 1.] {
        for mu in [0.0001f32, 0.05, 0.25, 0.7, 1.] {
            for (u, selector) in [
                ([0.0001, 0.01], 0.),
                ([0.2, 0.3], 0.1),
                ([0.5, 0.7], 0.4),
                ([0.9999, 0.99], 0.9),
            ] {
                cases.push([[mu, r, u[0], u[1]], [-0.48, 0.64, 0.6, selector]]);
            }
        }
    }
    let table = reference::table();
    for abi in [
        render::pathtrace::TraceAbi::Compact4,
        render::pathtrace::TraceAbi::Extended8,
    ] {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let uncaptured = Arc::new(Mutex::new(vec![]));
        let errors = uncaptured.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            errors.lock().unwrap().push(format!("{e:?}"))
        }));
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        std::fs::write(
            output.join(format!("{abi:?}-adapter.txt")),
            format!("{:?}", adapter.get_info()),
        )
        .unwrap();
        let source = probe_source(abi);
        std::fs::write(output.join(format!("{abi:?}.wgsl")), &source).unwrap();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production sheen probe"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let binding = if abi == render::pathtrace::TraceAbi::Compact4 {
            3
        } else {
            7
        };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        // The merged base dispatcher also references anisotropy texels, even
        // when this probe supplies neutral anisotropy. Extended8 keeps those
        // texels at binding 6 and the base energy coefficients at binding 7.
        let mut g0_entries = vec![
            entry(0, wgpu::BufferBindingType::Uniform),
            entry(
                binding,
                wgpu::BufferBindingType::Storage { read_only: true },
            ),
        ];
        if abi == render::pathtrace::TraceAbi::Extended8 {
            g0_entries.push(entry(
                6,
                wgpu::BufferBindingType::Storage { read_only: true },
            ));
        }
        let g0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &g0_entries,
        });
        let g1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(1, wgpu::BufferBindingType::Storage { read_only: false }),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&g0), Some(&g1)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&layout),
            module: &module,
            entry_point: Some("sheen_probe"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[
                    ("CELL_THIN_TRANSPORT", 0.),
                    ("CELL_COAT_TRANSPORT", 0.),
                    ("CELL_SOLID_TRANSPORT", 0.),
                ],
                ..Default::default()
            },
            cache: None,
        });
        let parameters = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &[0; 256],
            usage: wgpu::BufferUsages::UNIFORM,
        });
        // Use the real base coefficients for the rough three-family selector stress.
        // No shader source or table accessor is replaced for QA.
        let coefficients = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&base_coefficients::ENERGY_TABLE),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let inputs = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&cases),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let size = (cases.len() * 7 * 16) as u64;
        let results = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut b0_entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: parameters.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding,
                resource: coefficients.as_entire_binding(),
            },
        ];
        if abi == render::pathtrace::TraceAbi::Extended8 {
            b0_entries.push(wgpu::BindGroupEntry {
                binding: 6,
                resource: coefficients.as_entire_binding(),
            });
        }
        let b0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &g0,
            entries: &b0_entries,
        });
        let b1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &g1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: inputs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: results.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &b0, &[]);
            pass.set_bind_group(1, &b1, &[]);
            pass.dispatch_workgroups((cases.len() as u32).div_ceil(32), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&results, 0, &readback, 0, size);
        queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                sender.send(result).unwrap()
            });
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        receiver.recv().unwrap().unwrap();
        let validation = pollster::block_on(scope.pop());
        std::fs::write(
            output.join(format!("{abi:?}-validation.txt")),
            format!("{validation:?}"),
        )
        .unwrap();
        assert!(validation.is_none(), "{abi:?}: {validation:?}");
        assert!(uncaptured.lock().unwrap().is_empty());
        let bytes = readback.slice(..).get_mapped_range().unwrap();
        std::fs::write(output.join(format!("{abi:?}-results.f32le")), &bytes).unwrap();
        let values: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
        for (i, [params, light]) in cases.iter().enumerate() {
            let c = reference::coefficients(&table, f64::from(params[0]), f64::from(params[1]));
            let direction = light[..3]
                .try_into()
                .map(|v: [f32; 3]| v.map(f64::from))
                .unwrap();
            let pdf = reference::pdf(direction, c);
            let actual = values[7 * i];
            for j in 0..3 {
                assert!(
                    (f64::from(actual[j]) - c[j]).abs() < 3e-6,
                    "{abi:?} case{i} coefficients {actual:?} expected{c:?}"
                );
            }
            assert!(
                (f64::from(actual[3]) - pdf).abs() < 2e-6 + pdf.abs() * 0.0003,
                "{abi:?} case{i} pdf {} expected{pdf}",
                actual[3]
            );
            let expected = reference::sample(c, [f64::from(params[2]), f64::from(params[3])]);
            for j in 0..3 {
                assert!(
                    (f64::from(values[7 * i + 1][j]) - expected[j]).abs() < 0.00003,
                    "{abi:?} sample case{i}"
                );
            }
            let boundaries = values[7 * i + 6];
            assert!(
                boundaries[0].is_finite() && boundaries[0] < 0.000001,
                "{abi:?} selector first/last bin case{i}: {boundaries:?}"
            );
            assert_eq!(boundaries[1], 1.);
            let stress = values[7 * i + 4];
            assert_eq!(stress.iter().sum::<f32>(), 1.);
            assert!(stress[..3].iter().all(|v| *v >= 1. / 16777216.));
            assert!(stress.iter().all(|v| (v * 16777216.).fract() == 0.));
            assert_eq!(stress[3] > 0., c[2] > 0.);
            let delta = values[7 * i + 5];
            assert_eq!(delta[3], 1.);
            let expected_delta =
                (0.04 + 0.96 * (1. - f64::from(params[0])).powi(5)) * (1. - 0.8 * c[2]);
            assert!(
                delta[..3]
                    .iter()
                    .all(|v| (f64::from(*v) - expected_delta).abs() < 0.000002)
            );
            let scale = 1. - 0.8 * c[2];
            let p = 1. - ((1. - 0.8 * c[2]) * 16777216.).round() / 16777216.;
            let evaluated = values[7 * i + 2];
            for j in 0..3 {
                let value = 0.7 / std::f64::consts::PI * scale
                    + [0.2, 0.4, 0.8][j] * c[2] * pdf / direction[2];
                assert!(
                    (f64::from(evaluated[j]) - value).abs() < 2e-6 + value.abs() * 0.0004,
                    "{abi:?} BRDF case{i} {evaluated:?} expected{value}"
                );
            }
            let expected_pdf = (1. - p) * direction[2] / std::f64::consts::PI + p * pdf;
            assert!(
                (f64::from(evaluated[3]) - expected_pdf).abs() < 3e-6 + expected_pdf.abs() * 0.0004
            );
            assert!(
                values[7 * i + 3]
                    .iter()
                    .all(|v| v.is_finite() && *v < 0.00001),
                "{abi:?} sample/eval case{i}: {:?}",
                values[7 * i + 3]
            );
        }
        std::fs::write(output.join(format!("{abi:?}-gate.txt")),format!("{} cases: coefficient, f64 density, sample direction, layered BRDF, mixture PDF and sample/eval gates passed\n",cases.len())).unwrap();
    }
}

#[test]
#[ignore = "requires an exclusive GPU queue and fresh CELL_SHEEN_RASTER_OUTPUT"]
fn raster_sheen_direct_core_matches_reference_and_preserves_backfacing_base() {
    use wgpu::util::DeviceExt;
    let out = std::path::PathBuf::from(std::env::var_os("CELL_SHEEN_RASTER_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    let source = format!(
        "{}\n{}",
        render::three_d::static_preview_shader_source(false),
        r#"
@group(3) @binding(0) var<storage,read_write> raster_sheen_output:array<vec4<f32>>;
@compute @workgroup_size(8) fn raster_sheen_probe(@builtin(global_invocation_id) id:vec3<u32>) {
 let values=array<f32,8>(-1.0,-0.1,0.0,0.0001,0.1,0.3,0.7,1.0);
 let mu=values[id.x];let v=vec3<f32>(sqrt(max(0.0,1.0-mu*mu)),0.0,mu);
 raster_sheen_output[id.x]=vec4<f32>(raster_sheen_direct(vec3<f32>(0.0,0.0,1.0),v,vec3<f32>(-0.48,0.64,0.6),vec3<f32>(0.3,0.5,0.7)),1.0);
}
"#
    );
    std::fs::write(out.join("source.wgsl"), &source).unwrap();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    std::fs::write(out.join("adapter.txt"), format!("{:?}", adapter.get_info())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let empty = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[],
    });
    let entry = |ty| wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[entry(wgpu::BufferBindingType::Uniform)],
    });
    let output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[entry(wgpu::BufferBindingType::Storage { read_only: false })],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[
            Some(&empty),
            Some(&uniform_layout),
            Some(&empty),
            Some(&output_layout),
        ],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&layout),
        module: &module,
        entry_point: Some("raster_sheen_probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let mut words = [0u32; 108];
    words[86] = 1;
    for (word, value) in words[104..108].iter_mut().zip([0.2f32, 0.4, 0.8, 0.5]) {
        *word = value.to_bits();
    }
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&words),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let result = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 128,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 128,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let blank = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &empty,
        entries: &[],
    });
    let materials = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &uniform_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let outputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &output_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: result.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &blank, &[]);
        pass.set_bind_group(1, &materials, &[]);
        pass.set_bind_group(2, &blank, &[]);
        pass.set_bind_group(3, &outputs, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&result, 0, &readback, 0, 128);
    queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| sender.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    receiver.recv().unwrap().unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
    let bytes = readback.slice(..).get_mapped_range().unwrap();
    std::fs::write(out.join("results.rgba32f"), &bytes).unwrap();
    let values: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
    for value in &values[..3] {
        assert_eq!(*value, [0.3, 0.5, 0.7, 1.]);
    }
    let table = reference::table();
    for (i, mu) in [0.0001, 0.1, 0.3, 0.7, 1.].into_iter().enumerate() {
        let c = reference::coefficients(&table, mu, 0.5);
        let pdf = reference::pdf([-0.48, 0.64, 0.6], c);
        let scale = 1. - 0.8 * c[2];
        for j in 0..3 {
            let expected = [0.3, 0.5, 0.7][j] * scale + [0.2, 0.4, 0.8][j] * c[2] * pdf;
            assert!((f64::from(values[i + 3][j]) - expected).abs() < 0.000003);
        }
    }
    std::fs::write(out.join("gate.txt"),"8 actual raster direct-core cases passed: backfacing/zero view base exact, positive view f64 LTC\n").unwrap();
}
