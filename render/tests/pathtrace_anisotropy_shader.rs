#![cfg(feature = "pathtrace")]
use render::pathtrace::{TraceAbi, shader_sources_for_abi};

#[test]
fn anisotropy_actual_pathtrace_and_raster_sources_parse_and_validate() {
    let mut sources = vec![];
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        sources.push(shader_sources_for_abi(abi)[0].1.to_owned());
    }
    sources.push(render::three_d::static_preview_shader_source(false));
    sources.push(render::three_d::static_preview_shader_source(true));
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

#[cfg(not(target_arch = "wasm32"))]
#[path = "../src/pathtrace/bsdf_energy_data.rs"]
mod bsdf_energy_data;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../src/pathtrace/anisotropy_energy.rs"]
mod energy;

#[cfg(not(target_arch = "wasm32"))]
mod gpu {
    use super::*;
    use wgpu::util::DeviceExt;
    const PROBE: &str = r#"
struct AnisotropyCase { base:vec4<f32>, params:vec4<f32>, direction:vec4<f32> }
@group(1) @binding(0) var<storage,read> aniso_cases:array<AnisotropyCase>;
@group(1) @binding(1) var<storage,read_write> aniso_results:array<vec4<f32>>;
@compute @workgroup_size(1)
fn anisotropy_furnace(@builtin(global_invocation_id) id:vec3<u32>) {
 let case_index=id.x;if case_index>=arrayLength(&aniso_cases) {return;}
 let c=aniso_cases[case_index];let mu=c.params.w;
 let radius=sqrt(1.0-mu*mu);let wo=vec3<f32>(radius*cos(c.direction.x),radius*sin(c.direction.x),mu);
 let s=Surface(vec3<f32>(0.0),vec3<f32>(0.0,0.0,1.0),vec3<f32>(0.0,0.0,1.0),
   c.base.xyz,vec3<f32>(0.0),1.0,c.params.x,vec3<f32>(0.04),1.0,
   vec4<f32>(1.0,0.0,0.0,c.direction.y),c.params.yz,u32(c.direction.z),vec4<f32>(0.0));
 var state=prepare_bsdf(s,wo,false,true);
 if c.base.w==1.0 {state.probability=vec3<f32>(0.5,0.5,0.0);}
 var random_state=hash(case_index+19u);var sum=vec3<f32>(0.0);
 var invalid=0.0;var pdf_error=0.0;var reciprocal_error=0.0;
 for(var i=0u;i<65536u;i++) {
   let lobe=random(&random_state);let u=vec2<f32>(random(&random_state),random(&random_state));
   let sampled=sample_prepared_bsdf(s,state,wo,false,true,lobe,u);
   if any(sampled.weight<vec3<f32>(0.0)) || any(sampled.weight>=vec3<f32>(1e8)) {invalid+=1.0;}
   sum+=sampled.weight;
   let evaluated=evaluate_prepared_bsdf(s,state,wo,sampled.direction,false,true);
   pdf_error=max(pdf_error,abs(evaluated.pdf-sampled.pdf)/max(1.0,evaluated.pdf));
   let wi=vec3<f32>(sqrt(u.x)*cos(2.0*PI*u.y),sqrt(u.x)*sin(2.0*PI*u.y),sqrt(1.0-u.x));
   let a=evaluate_bsdf(s,wo,wi,false,true).value;let b=evaluate_bsdf(s,wi,wo,false,true).value;
   let relative=abs(a-b)/max(vec3<f32>(1.0),max(abs(a),abs(b)));
   reciprocal_error=max(reciprocal_error,max(max(relative.x,relative.y),relative.z));
 }
 aniso_results[case_index*3u]=vec4<f32>(sum/65536.0,invalid);
 aniso_results[case_index*3u+1u]=vec4<f32>(pdf_error,reciprocal_error,state.probability.xy);
 let frame=anisotropic_frame(s.normal,s.tangent,s.anisotropy.y);
 let h=normalize(vec3<f32>(0.3,0.4,0.8660254));let axes=anisotropic_axes(s.roughness,s.anisotropy.x);
 aniso_results[case_index*3u+2u]=vec4<f32>(frame[0].xy,anisotropic_d(transpose(frame)*h,axes),anisotropic_g1(transpose(frame)*wo,axes));
}
"#;
    fn source(abi: TraceAbi) -> String {
        format!("{}\n{PROBE}", shader_sources_for_abi(abi)[0].1).replace(
            "@group(0) @binding(0) var<uniform> p:Parameters;",
            "var<private> p:Parameters;",
        )
    }
    #[test]
    fn anisotropy_gpu_probe_validates_without_adapter() {
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let text = source(abi);
            let module = wgpu::naga::front::wgsl::parse_str(&text)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
        }
    }
    #[test]
    #[ignore = "exclusive GPU; production WGSL furnace, both ABIs; not yet an image/Cycles gate"]
    fn anisotropy_production_wgsl_furnace_pdf_reciprocity_and_abis() {
        let out = std::path::PathBuf::from(
            std::env::var_os("CELL_ANISOTROPY_GPU_OUTPUT").expect("fresh evidence output path"),
        );
        assert!(out.starts_with("/Volumes/App/codex"));
        std::fs::create_dir(&out).unwrap();
        let (device, queue) = pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            println!("anisotropy adapter {:?}", adapter.get_info());
            adapter.request_device(&Default::default()).await.unwrap()
        });
        let mut table = bsdf_energy_data::ENERGY_TABLE.to_vec();
        let mut cases = Vec::<[[f32; 4]; 3]>::new();
        for (rough, strength) in [(0.1, 1.), (0.35, 0.75), (1., 1.)] {
            let offset = table.len() as f32;
            table.extend(energy::build(rough, strength, &|| false).unwrap());
            for mu in [0.05, 0.5, 1.] {
                for (rotation, phi, hand) in [(0., 0., 1.), (0.7, 1.2, -1.)] {
                    for alternative in [0., 1.] {
                        cases.push([
                            [1., 1., 1., alternative],
                            [rough, strength, rotation, mu],
                            [phi, hand, offset, 0.],
                        ]);
                    }
                }
            }
        }
        std::fs::write(out.join("input.f32le"), bytemuck::cast_slice(&cases)).unwrap();
        std::fs::write(out.join("energy.f32le"), bytemuck::cast_slice(&table)).unwrap();
        let mut previous = None;
        for (name, abi) in [
            ("compact4", TraceAbi::Compact4),
            ("extended8", TraceAbi::Extended8),
        ] {
            let text = source(abi);
            std::fs::write(out.join(format!("{name}.wgsl")), &text).unwrap();
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("anisotropy production furnace"),
                source: wgpu::ShaderSource::Wgsl(text.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &shader,
                entry_point: Some("anisotropy_furnace"),
                compilation_options: Default::default(),
                cache: None,
            });
            let create = |bytes: &[u8]| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                })
            };
            let coefficients = create(bytemuck::cast_slice(&table));
            let input = create(bytemuck::cast_slice(&cases));
            let size = (cases.len() * 48) as u64;
            let result = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut table_entries = vec![wgpu::BindGroupEntry {
                binding: if abi == TraceAbi::Compact4 { 3 } else { 6 },
                resource: coefficients.as_entire_binding(),
            }];
            if abi == TraceAbi::Extended8 {
                table_entries.push(wgpu::BindGroupEntry {
                    binding: 7,
                    resource: coefficients.as_entire_binding(),
                });
            }
            let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &table_entries,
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
                        resource: result.as_entire_binding(),
                    },
                ],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group0, &[]);
                pass.set_bind_group(1, &group1, &[]);
                pass.dispatch_workgroups(cases.len() as u32, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&result, 0, &read, 0, size);
            queue.submit([encoder.finish()]);
            let (send, receive) = std::sync::mpsc::channel();
            read.slice(..)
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
            let bytes = read.slice(..).get_mapped_range().unwrap();
            std::fs::write(out.join(format!("{name}.f32le")), &bytes).unwrap();
            let rows: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
            for (i, pair) in rows.chunks_exact(3).enumerate() {
                assert!(
                    pair.iter().flatten().all(|x| x.is_finite()),
                    "nonfinite {i}"
                );
                assert_eq!(pair[0][3], 0., "invalid sample {i}");
                assert!(
                    (pair[0][0] - 1.).abs() < 0.025,
                    "white furnace {i}: {:?}",
                    pair[0]
                );
                assert!(pair[1][0] < 2e-5, "PDF mismatch {i}: {:?}", pair[1]);
                assert!(pair[1][1] < 1e-4, "reciprocity {i}: {:?}", pair[1]);
                let case = cases[i];
                let rough = f64::from(case[1][0]);
                let strength = f64::from(case[1][1]);
                let theta = f64::from(case[1][2]);
                let hand = f64::from(case[2][1]);
                let aspect = (1. - 0.9 * strength).sqrt();
                let axes = [rough * rough / aspect, rough * rough * aspect];
                let (sin, cos) = theta.sin_cos();
                let h = [0.3_f64, 0.4, 0.8660254];
                let norm = h.iter().map(|x| x * x).sum::<f64>().sqrt();
                let hx = (cos * h[0] + hand * sin * h[1]) / norm;
                let hy = (-sin * h[0] + hand * cos * h[1]) / norm;
                let hz = h[2] / norm;
                let d = 1.
                    / (std::f64::consts::PI
                        * axes[0]
                        * axes[1]
                        * (hx * hx / (axes[0] * axes[0])
                            + hy * hy / (axes[1] * axes[1])
                            + hz * hz)
                            .powi(2));
                assert!(
                    (f64::from(pair[2][0]) - cos).abs() < 2e-6
                        && (f64::from(pair[2][1]) - hand * sin).abs() < 2e-6,
                    "rotation/handedness {i}"
                );
                assert!(
                    (f64::from(pair[2][2]) - d).abs() < 2e-5 * d.max(1.),
                    "directional NDF {i}"
                );
            }
            if let Some(previous) = &previous {
                assert_eq!(previous, bytes.as_ref(), "ABI raw output mismatch");
            } else {
                previous = Some(bytes.to_vec());
            }
        }
    }
}
