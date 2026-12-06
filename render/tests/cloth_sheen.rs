#![cfg(not(target_arch = "wasm32"))]
#[path = "support/sheen_reference.rs"]
mod reference;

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
#[test]
fn pathtrace_sheen_shader_sources_validate_both_abis_without_gpu() {
    for abi in [
        render::pathtrace::TraceAbi::Compact4,
        render::pathtrace::TraceAbi::Extended8,
    ] {
        for (name, source) in render::pathtrace::shader_sources_for_abi(abi) {
            let module = wgpu::naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} ({abi:?}): {e}"));
        }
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
