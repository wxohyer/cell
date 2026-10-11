#![cfg(feature = "pathtrace")]
use render::pathtrace::{TraceAbi, shader_sources_for_abi};
const PROBE: &str = r#"
@group(1) @binding(0) var<storage,read_write> solid_probe:array<vec4<u32>>;
@compute @workgroup_size(64)
fn solid_probe_main(@builtin(global_invocation_id) id:vec3<u32>) {
 solid_lane_index=id.x%64u;
 let count=solid_probe[0].x;if id.x>=count {return;}
 let i=1u+3u*id.x;let o=1u+3u*count+5u*id.x;
 let a=bitcast<vec4<f32>>(solid_probe[i]);let b=bitcast<vec4<f32>>(solid_probe[i+1u]);let c=bitcast<vec4<f32>>(solid_probe[i+2u]);
 let e=solid_eval(a.x,a.y,b.xyz,c.xyz);let F=solid_fresnel(a.y,b.z);
 let s=solid_sample(a.x,a.y,b.xyz,solid_probe[i].z,vec2<f32>(a.w,b.w));
 let actual=solid_eval(a.x,a.y,b.xyz,s.direction);
 solid_probe[o]=bitcast<vec4<u32>>(vec4<f32>(e.value,e.pdf,F.r,F.t));
 solid_probe[o+1u]=bitcast<vec4<u32>>(vec4<f32>(s.direction,s.pdf));
 solid_probe[o+2u]=vec4<u32>(bitcast<u32>(s.weight),select(0u,1u,s.transmitted),select(0u,1u,s.delta),s.fault);
 solid_probe[o+3u]=vec4<u32>(s.reflection_bins,0u,0u,0u);
 solid_probe[o+4u]=bitcast<vec4<u32>>(vec4<f32>(actual.value,actual.pdf,0.0,0.0));
}
@compute @workgroup_size(64)
fn solid_precision_debug(@builtin(global_invocation_id) id:vec3<u32>) {
 solid_lane_index=id.x%64u;
 let count=solid_probe[0].x;if id.x>=count {return;}
 let i=1u+3u*id.x;let o=1u+3u*count+5u*id.x;
 let a=bitcast<vec4<f32>>(solid_probe[i]);let b=bitcast<vec4<f32>>(solid_probe[i+1u]);
 var c=solid_q(b.z);if !solid_delta(a.x,a.y) {c=solid_q_visible_cosine(b.xyz,a.x,vec2<u32>(vec2<f32>(a.w,b.w)*16777216.0));}
 let F=solid_q_fresnel(a.y,c);
 let test=solid_qmul(solid_q(0.6666666865348816),solid_q(0.6666666865348816));
 let add=solid_qadd(vec2<f32>(1.0,0.0),vec2<f32>(0.00000001,0.0));
 solid_probe[o]=bitcast<vec4<u32>>(vec4<f32>(c,F.r,F.t));
 solid_probe[o+1u]=bitcast<vec4<u32>>(vec4<f32>(test,add));
 let sqrt_test=solid_qsqrt(vec2<f32>(2.0,0.0));let div_test=solid_qdiv(solid_q(1.0),solid_q(3.0));
 solid_probe[o+2u]=bitcast<vec4<u32>>(vec4<f32>(sqrt_test,div_test));
 solid_probe[o+3u]=vec4<u32>(solid_reflection_bins(F),0u,0u,0u);
 solid_probe[o+4u]=vec4<u32>(0u);
}

@compute @workgroup_size(64)
fn solid_precision_debug_chain(@builtin(global_invocation_id) id:vec3<u32>) {
 solid_lane_index=id.x%64u;
 let count=solid_probe[0].x;if id.x>=count {return;}
 let i=1u+3u*id.x;let o=1u+3u*count+5u*id.x;
 let a=bitcast<vec4<f32>>(solid_probe[i]);let b=bitcast<vec4<f32>>(solid_probe[i+1u]);
 let stages=solid_precision_debug_stages(b.xyz,max(a.x,0.0001),vec2<u32>(vec2<f32>(a.w,b.w)*16777216.0));
 solid_probe[o]=stages[12u];solid_probe[o+1u]=stages[13u];solid_probe[o+2u]=stages[14u];solid_probe[o+3u]=stages[15u];solid_probe[o+4u]=stages[0u];
}

"#;
fn source(abi: TraceAbi) -> String {
    let extra = std::env::var_os("CELL_SOLID_STAGE_SOURCE")
        .map(|p| std::fs::read_to_string(p).unwrap())
        .unwrap_or_else(|| include_str!("support/solid_precision_debug.wgsl").to_owned());
    format!("{}\n{extra}\n{PROBE}", shader_sources_for_abi(abi)[0].1)
}
#[test]
fn solid_probe_validates_both_actual_sources() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let s = source(abi);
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
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "explicit actual GPU capture; frozen input/reference and fresh output required"]
fn solid_probe_actual_gpu_capture() {
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
    };
    use wgpu::util::DeviceExt;
    let input = std::env::var_os("CELL_SOLID_INPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/solid-glass-v1/input.u32le")
        });
    let out = PathBuf::from(std::env::var_os("CELL_SOLID_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    let bytes = std::fs::read(&input).unwrap();
    assert!(bytes.len() >= 16 && bytes.len() % 16 == 0);
    let count = u32::from_le_bytes(bytes[..4].try_into().unwrap());
    assert!((1..=8192).contains(&count));
    assert_eq!(bytes.len(), 16 + count as usize * 3 * 16);
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 3);
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 5);
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .unwrap();
        let errors = Arc::new(Mutex::new(Vec::new()));
        let captured = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            captured.lock().unwrap().push(e.to_string())
        }));
        std::fs::write(out.join("adapter.txt"), format!("{:?}", adapter.get_info())).unwrap();
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let dir = out.join(format!("{abi:?}"));
            std::fs::create_dir(&dir).unwrap();
            let s = source(abi);
            std::fs::write(dir.join("source.wgsl"), &s).unwrap();
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let mut data = bytes.clone();
            data.resize(16 + (count as usize * 3 + count as usize * 5) * 16, 0);
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("solid probe input/output"),
                contents: &data,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("solid probe readback"),
                size: data.len() as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let empty = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[],
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&empty), Some(&layout)],
                immediate_size: 0,
            });
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("actual solid math"),
                source: wgpu::ShaderSource::Wgsl(s.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(if std::env::var_os("CELL_SOLID_STAGE_SOURCE").is_some() {
                    "solid_precision_debug_chain"
                } else if std::env::var_os("CELL_SOLID_PRECISION_DEBUG").is_some() {
                    "solid_precision_debug"
                } else {
                    "solid_probe_main"
                }),
                compilation_options: Default::default(),
                cache: None,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            let eg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &empty,
                entries: &[],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &eg, &[]);
                pass.set_bind_group(1, &group, &[]);
                pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
            }
            encoder.copy_buffer_to_buffer(&buffer, 0, &read, 0, data.len() as u64);
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
            device
                .poll(wgpu::PollType::Wait {
                    timeout: Some(std::time::Duration::from_secs(60)),
                    submission_index: None,
                })
                .unwrap();
            rx.recv().unwrap().unwrap();
            let captured = read.slice(..).get_mapped_range().unwrap();
            std::fs::write(dir.join("output.bin"), &captured).unwrap();
            std::fs::write(
                dir.join("output-records.bin"),
                &captured[16 + count as usize * 3 * 16..],
            )
            .unwrap();
            drop(captured);
            read.unmap();
            let scopes = (
                internal.pop().await,
                oom.pop().await,
                validation.pop().await,
            );
            std::fs::write(
                dir.join("scopes.txt"),
                format!("{scopes:?}; uncaptured={:?}", errors.lock().unwrap()),
            )
            .unwrap();
            assert!(
                scopes.0.is_none() && scopes.1.is_none() && scopes.2.is_none(),
                "{scopes:?}"
            );
            assert!(errors.lock().unwrap().is_empty());
        }
    });
}
