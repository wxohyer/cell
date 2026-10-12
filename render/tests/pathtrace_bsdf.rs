#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Actual production WGSL BSDF in a no-window numerical harness. No denoiser,
//! display transform, roulette, bounce truncation or shading-normal difference.
use wgpu::util::DeviceExt;
#[path = "support/ior_specular_numerics.rs"]
mod independent;

mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}
const HARNESS: &str = r#"
struct TestCase { base_metal:vec4<f32>, rough_view:vec4<f32> }
@group(1) @binding(0) var<storage,read> cases:array<TestCase>;
@group(1) @binding(1) var<storage,read_write> measurements:array<vec4<f32>>;
@compute @workgroup_size(64) fn furnace(@builtin(global_invocation_id) id:vec3<u32>) {
    let task=id.x;let case_id=task/16u;if case_id>=arrayLength(&cases) {return;}
    let c=cases[case_id];let alternative=task%16u>=8u;
    let s=Surface(vec3<f32>(0.0),vec3<f32>(0.0,0.0,1.0),vec3<f32>(0.0,0.0,1.0),c.base_metal.xyz,vec3<f32>(0.0),c.base_metal.w,c.rough_view.x,vec3<f32>(0.04),1.0,vec4<f32>(0.0),vec2<f32>(0.0),0u,vec4<f32>(0.0));
    let mu=c.rough_view.y;let wo=vec3<f32>(sqrt(max(0.0,1.0-mu*mu)),0.0,mu);
    let ad=c.rough_view.z==1.0;let ag=c.rough_view.w==1.0;
    var state=prepare_bsdf(s,wo,ad,ag);
    // A deliberately different, valid proposal tests the mean independently
    // of the production energy PMF. It does not change any physical f weights.
    if alternative {state.probability=vec3<f32>(0.5,0.0,0.5);if !ag {state.probability=vec3<f32>(0.0,0.0,1.0);}if !ad {state.probability=vec3<f32>(0.5,0.5,0.0);}}
    var rng=hash(case_id^hash(task%8u+801u));var sum=vec3<f32>(0.0);var square=vec3<f32>(0.0);
    var invalid=0.0;var reciprocity=0.0;var delta=0.0;
    for(var i=0u;i<4096u;i++) {
        let lobe=random(&rng);let u=vec2<f32>(random(&rng),random(&rng));
        let sample=sample_prepared_bsdf(s,state,wo,ad,ag,lobe,u);
        if all(sample.weight>=vec3<f32>(0.0)) && all(sample.weight<vec3<f32>(1e10)) {sum+=sample.weight;square+=sample.weight*sample.weight;} else {invalid+=1.0;}
        if sample.delta {delta+=1.0;}
        let wi=vec3<f32>(sqrt(u.x)*cos(2.0*PI*u.y),sqrt(u.x)*sin(2.0*PI*u.y),sqrt(1.0-u.x));
        let f=evaluate_bsdf(s,wo,wi,ad,ag).value;let reverse=evaluate_bsdf(s,wi,wo,ad,ag).value;
        let relative=abs(f-reverse)/max(vec3<f32>(1.0),max(abs(f),abs(reverse)));
        reciprocity=max(reciprocity,max(max(relative.x,relative.y),relative.z));
    }
    measurements[task*3u]=vec4<f32>(sum/4096.0,invalid);
    measurements[task*3u+1u]=vec4<f32>(square/4096.0,reciprocity);
    measurements[task*3u+2u]=vec4<f32>(state.probability,delta/4096.0);
}
"#;

#[test]
fn cpu_hemisphere_energy_table_averages_are_constant_across_directions() {
    let (rows, remainder) = coefficients::ENERGY_TABLE.as_chunks::<129>();
    assert!(remainder.is_empty());
    assert_eq!(rows.len(), 129);
    for (roughness, row) in rows.iter().enumerate() {
        for (cosine, entry) in row.iter().enumerate() {
            assert_eq!(
                entry[2..],
                row[0][2..],
                "hemisphere average varies at roughness {roughness}, cosine {cosine}"
            );
        }
    }
}

fn furnace_source() -> String {
    format!("{}\n{HARNESS}", render::pathtrace::shader_sources()[0].1).replace(
        "@group(0) @binding(0) var<uniform> p:Parameters;",
        "var<private> p:Parameters;",
    )
}

#[test]
fn cpu_production_shaders_and_furnace_validate_without_adapter() {
    let furnace = furnace_source();
    for (label, source) in render::pathtrace::shader_sources()
        .into_iter()
        .chain([("BSDF furnace", furnace.as_str())])
    {
        let module = wgpu::naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{label}: {}", error.emit_to_string(source)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{label}: {error:?}"));
    }
}

#[test]
fn white_furnace_reciprocity_and_pmf_invariance_on_production_wgsl() {
    run_legacy_furnace(4096, true);
}
#[test]
#[ignore = "separate fixed-seed 65536 diagnostic; never closes the original 4096 gate"]
fn legacy_194_fixed_seed_65536_convergence_diagnostic() {
    run_legacy_furnace(65536, false);
}
fn run_legacy_furnace(samples: usize, qualify: bool) {
    let (device, queue, adapter_info) = pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let info = adapter.get_info();
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        (device, queue, info)
    });
    println!("BSDF adapter: {adapter_info:?}");
    let mut cases: Vec<[[f32; 4]; 2]> = Vec::new();
    for base_metal in [[1., 1., 1., 0.], [1., 1., 1., 1.], [0.8, 0.3, 0.05, 0.5]] {
        for rough in [0., 0.031, 0.032, 0.1, 0.3, 0.6, 1.] {
            for mu in [0.001, 0.01, 0.05, 0.3, 1.] {
                cases.push([base_metal, [rough, mu, 1., 1.]]);
            }
        }
    }
    // Difficult grazing regions and roughness/cosine interpolation gaps.
    for metallic in [0., 1.] {
        for rough in [0.046875, 0.078125, 0.109375, 0.453125, 0.859375] {
            for mu in [0.0002, 0.002, 0.007, 0.5, 0.99] {
                cases.push([[1., 1., 1., metallic], [rough, mu, 1., 1.]]);
            }
        }
    }
    // Zero-energy PMF and the constant limiting cosine region stay finite.
    for base_metal in [[0., 0., 0., 1.], [1e-8, 1e-8, 1e-8, 1.], [0., 0., 0., 0.]] {
        for rough in [0., 0.032, 1.] {
            for mu in [1e-7, 1e-6, 1.] {
                cases.push([base_metal, [rough, mu, 1., 1.]]);
            }
        }
    }
    for metallic in [0., 1.] {
        for mu in [1e-7, 1e-6] {
            cases.push([[1., 1., 1., metallic], [0.032, mu, 1., 1.]]);
            cases.push([[1., 1., 1., metallic], [1., mu, 1., 1.]]);
        }
    }
    // Individual lobe limits must remove energy, not redistribute it.
    for (ad, ag) in [(0., 1.), (1., 0.)] {
        cases.push([[1., 1., 1., 0.], [0., 0.3, ad, ag]]);
        cases.push([[1., 1., 1., 0.], [1., 0.3, ad, ag]]);
    }
    let source = furnace_source()
        .replace("4096u", &format!("{samples}u"))
        .replace("4096.0", &format!("{samples}.0"));
    println!(
        "COMPILED_LEGACY_FURNACE_SHADER sha256={:x} samplesPerSeed={samples}",
        <sha2::Sha256 as sha2::Digest>::digest(source.as_bytes())
    );
    independent::artifact("legacy/shader.wgsl", source.as_bytes());
    independent::artifact("legacy/inputs.f32le", bytemuck::cast_slice(&cases));
    independent::artifact(
        "legacy/LUT.f32le",
        bytemuck::cast_slice(&coefficients::ENERGY_TABLE),
    );
    // Test-only private p defaults to zero, so table starts at texel zero. Other
    // production entry points and their unused bindings are not in this pipeline.
    let setup_errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production BSDF furnace"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("production BSDF furnace"),
        layout: None,
        module: &shader,
        entry_point: Some("furnace"),
        compilation_options: Default::default(),
        cache: None,
    });
    let make = |label, contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage,
        })
    };
    let table = make(
        "energy table",
        bytemuck::cast_slice(&coefficients::ENERGY_TABLE),
        wgpu::BufferUsages::STORAGE,
    );
    let input = make(
        "cases",
        bytemuck::cast_slice(&cases),
        wgpu::BufferUsages::STORAGE,
    );
    let tasks = cases.len() * 16;
    let size = (tasks * 3 * 16) as u64;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("measurements"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 3,
            resource: table.as_entire_binding(),
        }],
    });
    let group1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let setup_error = pollster::block_on(setup_errors.pop());
    independent::artifact(
        "legacy/setup-validation.txt",
        format!("{setup_error:?}").as_bytes(),
    );
    assert!(
        setup_error.is_none(),
        "Compact4 furnace pipeline/layout/bindings failed validation: {setup_error:?}"
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group0, &[]);
        pass.set_bind_group(1, &group1, &[]);
        pass.dispatch_workgroups((tasks as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap()
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(60)),
        })
        .unwrap();
    receive.recv().unwrap().unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let values: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
    independent::artifact(
        "legacy/case_mode_seed_rows3.f32le",
        bytemuck::cast_slice(values),
    );
    let mut failures = Vec::new();
    for (id, c) in cases.iter().enumerate() {
        let mut means = [[0f64; 3]; 2];
        let mut errors = [[0f64; 3]; 2];
        let mut pooled_errors = [[0f64; 3]; 2];
        let mut seed_means = [[[0f64; 8]; 3]; 2];
        for mode in 0..2 {
            for seed in 0..8 {
                let offset = (id * 16 + mode * 8 + seed) * 3;
                let mean = values[offset];
                let square = values[offset + 1];
                assert_eq!(mean[3], 0., "invalid BSDF {c:?}");
                assert!(square[3] < 1e-4, "reciprocity {c:?}: {}", square[3]);
                for k in 0..3 {
                    seed_means[mode][k][seed] = f64::from(mean[k]);
                    pooled_errors[mode][k] += (f64::from(square[k]) - f64::from(mean[k]).powi(2))
                        .max(0.)
                        / (8. * 8. * samples as f64);
                }
            }
        }
        for mode in 0..2 {
            for k in 0..3 {
                (means[mode][k], errors[mode][k]) = independent::mean_sem(&seed_means[mode][k]);
                pooled_errors[mode][k] = pooled_errors[mode][k].sqrt();
            }
        }
        let full_white = c[0][..3] == [1.; 3] && c[1][2..] == [1.; 2];
        for k in 0..3 {
            for mode in 0..2 {
                let tolerance = 0.003 + 6. * errors[mode][k];
                if (full_white && (means[mode][k] - 1.).abs() > tolerance)
                    || means[mode][k] > 1. + tolerance
                {
                    failures.push(format!(
                        "{c:?}, mode {mode}, channel {k}: {} ± {}",
                        means[mode][k], errors[mode][k]
                    ));
                }
            }
            let differences: [f64; 8] =
                std::array::from_fn(|seed| seed_means[0][k][seed] - seed_means[1][k][seed]);
            let (paired_mean, paired_sem) = independent::mean_sem(&differences);
            if paired_mean.abs() > 0.006 + 6. * paired_sem {
                failures.push(format!("PMF changes mean {c:?}: {means:?}, {errors:?}"));
            }
        }
        println!(
            "BSDF case {id} {c:?}: samplesPerSeed={samples} means={means:?}, seedSEM={errors:?}, originalPooledSEM={pooled_errors:?}"
        );
    }
    if qualify {
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    } else {
        for failure in failures {
            eprintln!("LEGACY_DIAGNOSTIC_OUTSIDE_ORIGINAL_GATE {failure}");
        }
    }
}
