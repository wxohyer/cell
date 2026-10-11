#![cfg(feature = "pathtrace")]
//! Conservative coat over full reflective PBR, with actual canonical table bindings.
use render::pathtrace::{TraceAbi, shader_sources_for_abi};
mod coefficients {
    include!("../src/pathtrace/bsdf_energy_data.rs");
}

mod correlated_coefficients {
    include!("../src/pathtrace/bsdf_correlated_energy_data.rs");
}

mod coat_fresnel_coefficients {
    include!("../src/pathtrace/bsdf_coat_fresnel_energy_data.rs");
}

mod layer_diffuse_coefficients {
    include!("../src/pathtrace/bsdf_layer_diffuse_energy_data.rs");
}

const PROBE: &str = r#"
@group(1) @binding(0) var<storage,read_write> rough_probe:array<vec4<u32>>;
@compute @workgroup_size(64)
fn rough_dot_probe(@builtin(global_invocation_id) id:vec3<u32>) {
 let count=rough_probe[0u].x;if id.x>=count {return;}
 let input=1u+12u*id.x;let output=1u+12u*count+17u*id.x;
 let a=bitcast<vec4<f32>>(rough_probe[input]);let b=bitcast<vec4<f32>>(rough_probe[input+1u]);
 let result=rough_dot(a.xyz,b.xyz);
 rough_probe[output]=vec4<u32>(result.bits,bitcast<u32>(result.sign),select(0u,1u,result.underflow),select(0u,1u,result.valid));
 rough_probe[output+1u]=vec4<u32>(bitcast<u32>(result.value),0u,0u,0u);
}
@compute @workgroup_size(64)
fn rough_pbr_probe(@builtin(global_invocation_id) id:vec3<u32>) {
 let count=rough_probe[0u].x;if id.x>=count {return;}
 let input=1u+12u*id.x;let output=1u+12u*count+17u*id.x;
 let n=bitcast<vec4<f32>>(rough_probe[input]);let g=bitcast<vec4<f32>>(rough_probe[input+1u]);
 let wo=bitcast<vec4<f32>>(rough_probe[input+2u]);let wi=bitcast<vec4<f32>>(rough_probe[input+3u]);
 let base=bitcast<vec4<f32>>(rough_probe[input+4u]);let params=bitcast<vec4<f32>>(rough_probe[input+5u]);
 let tint=bitcast<vec4<f32>>(rough_probe[input+6u]);let f0=bitcast<vec4<f32>>(rough_probe[input+7u]);
 let em=bitcast<vec4<f32>>(rough_probe[input+8u]);let position=bitcast<vec4<f32>>(rough_probe[input+9u]);
 let flags=rough_probe[input].w;
 let s=Surface(position.xyz,g.xyz,n.xyz,base.xyz,em.xyz,tint.w,params.w,f0.xyz,f0.w,vec4<f32>(0.0),vec2<f32>(0.0),0u,vec4<f32>(0.0));
 let prepared=prepare_rough_pbr_coat(s,wo.xyz,CoatScalar(params.x,params.y,params.z,tint.xyz),(flags&1u)!=0u,(flags&2u)!=0u);
 let evaluated=evaluate_rough_pbr_coat(prepared,wi.xyz);
 let sampled=sample_rough_pbr_coat(prepared,rough_probe[input+1u].w,vec2<f32>(wo.w,wi.w));
 rough_probe[output]=bitcast<vec4<u32>>(vec4<f32>(evaluated.bsdf.value,evaluated.bsdf.pdf));
 rough_probe[output+1u]=vec4<u32>(bitcast<u32>(evaluated.coat_value),bitcast<u32>(evaluated.conditionals.x),bitcast<u32>(prepared.coat.view_pass),prepared.failure);
 rough_probe[output+2u]=vec4<u32>(bitcast<u32>(evaluated.beta.x),bitcast<u32>(evaluated.beta.y),bitcast<u32>(evaluated.beta.z),evaluated.failure);
 rough_probe[output+3u]=bitcast<vec4<u32>>(prepared.probability);
 rough_probe[output+4u]=prepared.bins;
 rough_probe[output+5u]=vec4<u32>(bitcast<u32>(sampled.sample.direction.x),bitcast<u32>(sampled.sample.direction.y),bitcast<u32>(sampled.sample.direction.z),select(0u,1u,sampled.sample.delta));
 rough_probe[output+6u]=bitcast<vec4<u32>>(vec4<f32>(sampled.sample.weight,sampled.sample.pdf));
 rough_probe[output+7u]=vec4<u32>(sampled.failure_mask,select(0u,1u,sampled.sample.glossy),0u,0u);
 let pair=rough_pair_q46_halfvector(wo.xyz,wi.xyz);
 rough_probe[output+8u]=vec4<u32>(bitcast<u32>(pair.h.x),bitcast<u32>(pair.h.y),bitcast<u32>(pair.h.z),pair.fault);
 rough_probe[output+9u]=bitcast<vec4<u32>>(vec4<f32>(dot(n.xyz,wo.xyz),dot(n.xyz,wi.xyz),dot(g.xyz,wi.xyz),evaluated.cosine));
 rough_probe[output+10u]=bitcast<vec4<u32>>(vec4<f32>(prepared.coat.normal,prepared.coat.wo_length));
 rough_probe[output+11u]=bitcast<vec4<u32>>(prepared.proxies);
 var mu_o=0.0;if prepared.coat.normal_length>0.0 && prepared.coat.wo_length>0.0 {mu_o=rough_dot(n.xyz,wo.xyz).value/(prepared.coat.normal_length*prepared.coat.wo_length);}
 rough_probe[output+12u]=bitcast<vec4<u32>>(vec4<f32>(prepared.coat.view_pass,evaluated.incoming_pass,prepared.coat.pass_average,mu_o));
 rough_probe[output+13u]=bitcast<vec4<u32>>(prepared.base.outgoing);
 rough_probe[output+14u]=bitcast<vec4<u32>>(evaluated.incoming_energy.moments);
 rough_probe[output+15u]=bitcast<vec4<u32>>(prepared.base.outgoing_loss);
 rough_probe[output+16u]=bitcast<vec4<u32>>(evaluated.incoming_energy.loss);
}
"#;

fn source(abi: TraceAbi) -> String {
    format!("{}\n{PROBE}", shader_sources_for_abi(abi)[0].1)
}

#[test]
fn rough_pbr_resolves_both_actual_abi_sources() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let source = source(abi);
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "actual helper GPU capture; fresh output and preregistered oracle required"]
fn rough_pbr_actual_gpu_capture() {
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
    };
    use wgpu::util::DeviceExt;
    let output = PathBuf::from(std::env::var_os("CELL_ROUGH_PBR_OUTPUT").unwrap());
    assert!(output.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&output).expect("fresh evidence directory");
    let input = PathBuf::from(std::env::var_os("CELL_ROUGH_PBR_INPUT").unwrap());
    let bytes = std::fs::read(&input).unwrap();
    assert!(bytes.len() >= 16 && bytes.len() % 16 == 0);
    let count = u32::from_le_bytes(bytes[..4].try_into().unwrap());
    assert!((1..=16384).contains(&count));
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 12);
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 17);
    assert_eq!(
        u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
        0x50420001
    );
    assert_eq!(bytes.len(), 16 + count as usize * 29 * 16);
    let binary = std::env::current_exe().unwrap();
    let binary_before = std::fs::read(&binary).unwrap();
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let path = output.join(format!("{abi:?}"));
        std::fs::create_dir(&path).unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        std::fs::write(
            path.join("adapter.txt"),
            format!("{:?}", adapter.get_info()),
        )
        .unwrap();
        let mut limits = render::core::device_profile::for_adapter(
            &adapter,
            render::core::device_profile::GpuRequirements {
                required_compute_storage_buffers: slots,
                preferred_compute_storage_buffers: slots,
            },
        )
        .unwrap()
        .limits;
        limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))
        .unwrap();
        let uncaptured = Arc::new(Mutex::new(Vec::new()));
        let errors = uncaptured.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            errors.lock().unwrap().push(format!("{e:?}"))
        }));
        let v = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let o = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let i = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let shader_text = source(abi);
        std::fs::write(path.join("source.wgsl"), &shader_text).unwrap();
        let setup_errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rough Lambert candidate helper"),
            source: wgpu::ShaderSource::Wgsl(shader_text.into()),
        });
        let table_binding = if abi == TraceAbi::Compact4 { 3 } else { 7 };
        // Neutral Surface anisotropy still leaves the production texel accessor
        // reachable in Extended8. Bind both exact ABI slots; the shared energy
        // bytes are a safe dummy texel buffer for these isotropic probe cases.
        let mut probe_layout_entries = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: table_binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ];
        if abi == TraceAbi::Extended8 {
            let mut texels = probe_layout_entries[1];
            texels.binding = 6;
            probe_layout_entries.push(texels);
        }
        let empty = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("actual canonical p + energy table route"),
            entries: &probe_layout_entries,
        });
        // Nonzero offset verifies that both actual accessors respect p.env.w.
        let mut parameter_words = [0u32; 64];
        parameter_words[31] = 7;
        let parameters = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("actual Parameters 16 vec4"),
            contents: bytemuck::cast_slice(&parameter_words),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let mut table_data = vec![[42f32; 4]; 7];
        table_data.extend_from_slice(&coefficients::ENERGY_TABLE);
        table_data.extend_from_slice(&correlated_coefficients::ENERGY_TABLE);
        table_data.extend_from_slice(&coat_fresnel_coefficients::ENERGY_TABLE);
        table_data.extend_from_slice(&layer_diffuse_coefficients::ENERGY_TABLE);
        std::fs::write(
            path.join("table-buffer.f32le"),
            bytemuck::cast_slice(&table_data),
        )
        .unwrap();
        std::fs::write(
            path.join("parameters.u32le"),
            bytemuck::cast_slice(&parameter_words),
        )
        .unwrap();
        let table = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("canonical coefficient input with prefix"),
            contents: bytemuck::cast_slice(&table_data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&empty), Some(&group)],
            immediate_size: 0,
        });
        let entry = "rough_pbr_probe";
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&layout),
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[("CELL_THIN_TRANSPORT", 0.), ("CELL_COAT_TRANSPORT", 0.)],
                ..Default::default()
            },
            cache: None,
        });
        let data = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &group,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: data.as_entire_binding(),
            }],
        });
        let mut probe_bindings = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: parameters.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: table_binding,
                resource: table.as_entire_binding(),
            },
        ];
        if abi == TraceAbi::Extended8 {
            probe_bindings.push(wgpu::BindGroupEntry {
                binding: 6,
                resource: table.as_entire_binding(),
            });
        }
        let empty_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &empty,
            entries: &probe_bindings,
        });
        let setup_error = pollster::block_on(setup_errors.pop());
        std::fs::write(
            path.join("setup-validation.txt"),
            format!("{setup_error:?}"),
        )
        .unwrap();
        assert!(
            setup_error.is_none(),
            "{abi:?} probe pipeline/layout/bindings failed validation: {setup_error:?}; evidence={}",
            path.display()
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &empty_binding, &[]);
            pass.set_bind_group(1, &binding, &[]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&data, 0, &readback, 0, bytes.len() as u64);
        queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| send.send(r).unwrap());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(30)),
            })
            .unwrap();
        receive
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap()
            .unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        std::fs::write(path.join("output.bin"), &mapped).unwrap();
        drop(mapped);
        readback.unmap();
        let internal = pollster::block_on(i.pop());
        let oom = pollster::block_on(o.pop());
        let validation = pollster::block_on(v.pop());
        let scopes = (validation, oom, internal);
        std::fs::write(
            path.join("scopes.txt"),
            format!("{scopes:?}; uncaptured={:?}", uncaptured.lock().unwrap()),
        )
        .unwrap();
        assert!(
            scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
            "{abi:?} probe error scopes: {scopes:?}; evidence={}",
            path.display()
        );
        assert!(uncaptured.lock().unwrap().is_empty());
    }
    assert_eq!(binary_before, std::fs::read(binary).unwrap());
}
