//! Real adapter probe of canonical 32-record material loads, six binding routes,
//! authored mip selection, surface endpoints and visibility/light offsets.
#[path = "../../../tests/support/pixel_storage.rs"]
mod storage_wire;
const STORAGE_STRIDE: usize = crate::pathtrace::tracer::ACCUMULATION_PIXEL_BYTES;
use super::*;
use crate::pathtrace::TraceAbi;
use cell_3d::asset::*;
use wgpu::util::DeviceExt;

const HARNESS: &str = r#"
fn probe_write(index:u32,value:vec4<u32>) {pixels[index].count=value;}
fn probe_binding(index:u32,b:TextureBinding) {
    probe_write(index,b.image);probe_write(index+1u,bitcast<vec4<u32>>(b.transform));
    probe_write(index+2u,bitcast<vec4<u32>>(b.rotation));probe_write(index+3u,b.sampling);
}
@compute @workgroup_size(1) fn material_probe() {
    for(var i=0u;i<3u;i++) {
        let m=load_material(i);let o=i*MATERIAL_RECORDS;
        probe_write(o,bitcast<vec4<u32>>(m.base_color));probe_write(o+1u,bitcast<vec4<u32>>(m.emission));
        probe_write(o+2u,bitcast<vec4<u32>>(m.factors));probe_write(o+3u,m.flags);
        for(var j=0u;j<4u;j++) {probe_binding(o+4u+j*4u,m.maps[j]);}
        probe_write(o+20u,bitcast<vec4<u32>>(m.extension_factors));probe_write(o+21u,bitcast<vec4<u32>>(m.specular_color));
        for(var j=0u;j<2u;j++) {probe_binding(o+22u+j*4u,m.specular_maps[j]);}
        probe_write(o+30u,bitcast<vec4<u32>>(m.coat_factors));probe_write(o+31u,bitcast<vec4<u32>>(m.coat_tint));
        let v=load_visibility_material(i);probe_write(106u+i,vec4<u32>(bitcast<u32>(v.alpha_mode),v.double_sided,0u,0u));
        let ray=point_ray(vec3<f32>(0.25,0.25,1.0),vec3<f32>(0.0,0.0,-1.0),0u);
        let s=surface(Hit(1.0,vec2<f32>(0.25),0u,i,NONE,0u),ray);
        probe_write(121u+i,bitcast<vec4<u32>>(vec4<f32>(s.dielectric_f0,s.dielectric_f90)));
    }
    for(var i=0u;i<2u;i++) {
        let l=load_light(i);let o=96u+i*5u;
        probe_write(o,l.header);probe_write(o+1u,bitcast<vec4<u32>>(l.p0));probe_write(o+2u,bitcast<vec4<u32>>(l.p1));
        probe_write(o+3u,bitcast<vec4<u32>>(l.p2));probe_write(o+4u,bitcast<vec4<u32>>(l.emission));
    }
    let m=load_material(1u);
    for(var role=0u;role<6u;role++) {
        let b=material_texture_binding(m,role);
        let base=texture_sample_query(b,triangles[0u],vec2<f32>(0.25),TextureFootprint(vec2<f32>(0.0),vec2<f32>(0.0),false,false),false);
        let mip=texture_sample_query(b,triangles[0u],vec2<f32>(0.25),TextureFootprint(vec2<f32>(16.0,0.0),vec2<f32>(0.0,16.0),true,false),false);
        probe_write(109u+role,bitcast<vec4<u32>>(base.value));probe_write(115u+role,bitcast<vec4<u32>>(mip.value));
        pixels[115u+role].sum=vec4<f32>(mip.mip_lod);
    }
}
"#;
const ROWS: usize = 124;
const BASE: [[u8; 4]; 6] = [
    [255, 64, 128, 255],
    [10, 96, 192, 32],
    [128, 128, 255, 64],
    [64, 128, 255, 0],
    [255, 0, 64, 128],
    [128, 64, 255, 0],
];
const MIP: [[u8; 4]; 6] = [
    [32, 128, 255, 128],
    [255, 224, 64, 128],
    [128, 160, 251, 128],
    [255, 32, 64, 128],
    [0, 255, 32, 64],
    [64, 255, 128, 255],
];
fn source_pixels(role: usize) -> [[u8; 4]; 4] {
    match role {
        4 => [
            [0, 255, 32, 0],
            BASE[4],
            [128, 32, 255, 64],
            [64, 128, 0, 255],
        ],
        5 => [
            BASE[5],
            [64, 128, 0, 255],
            [255, 0, 64, 128],
            [0, 255, 128, 64],
        ],
        _ => [BASE[role]; 4],
    }
}
// Independent nearest sampler for the authored fixture. Compute its UV and
// repeat/mirror index directly, without reading packed bindings or shader math.
fn source_sample(role: usize) -> [u8; 4] {
    let coordinate = 0.25 * (1. + (role % 4) as f64);
    let scaled = [2. * coordinate, 0.75 * coordinate];
    let uv = [
        0.25 + 0.31f64.cos() * scaled[0] - 0.31f64.sin() * scaled[1],
        -0.5 + 0.31f64.sin() * scaled[0] + 0.31f64.cos() * scaled[1],
    ];
    let x = ((uv[0] * 2.).floor() as i32).rem_euclid(2);
    let period = ((uv[1] * 2.).floor() as i32).rem_euclid(4);
    let y = if period < 2 { period } else { 3 - period };
    source_pixels(role)[(y * 2 + x) as usize]
}
fn fixture() -> TraceScene {
    let binding = |role: usize| TraceTextureBinding {
        texture: role,
        uv_set: (role % 4) as u8,
        transform: TextureTransform {
            offset: [0.25, -0.5],
            scale: [2., 0.75],
            rotation: 0.31,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Nearest,
            mag: FilterMode::Linear,
            mip: Some(FilterMode::Linear),
        },
    };
    let material = |i: usize| TraceMaterial {
        base_color: [0.7, 0.3, 0.1, 1.],
        metallic: i as f32 * 0.4,
        roughness: 0.3 + i as f32 * 0.1,
        double_sided: i == 1,
        alpha_cutoff: if i == 1 { Some(0.3) } else { None },
        extensions: PbrExtensions {
            ior: [0., 1., 2.5][i],
            specular_weight: [0.25, 0.5, 1.][i],
            specular_color: [2., 0.3, 4.],
            ..Default::default()
        },
        maps: std::array::from_fn(|role| Some(binding(role))),
        specular_maps: std::array::from_fn(|role| Some(binding(role + 4))),
        ..Default::default()
    };
    TraceScene {
        meshes: vec![TraceMesh {
            name: "six role probes".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: Some(vec![[0., 0., 1.]; 3]),
                tangents: Some(vec![[1., 0., 0., 1.]; 3]),
                colors: None,
                texcoords: (0..4)
                    .map(|i| vec![[0., 0.], [1. + i as f32, 0.], [0., 1. + i as f32]])
                    .collect(),
                joints: None,
                weights: None,
            },
        }],
        instances: (0..3)
            .map(|material| TraceInstance {
                mesh: 0,
                material,
                world: IDENTITY,
            })
            .collect(),
        materials: (0..3).map(material).collect(),
        textures: (0..6)
            .map(|role| TraceTexture::Authored {
                mips: vec![
                    DecodedTextureMip {
                        width: 2,
                        height: 2,
                        pixels: TexturePixels::Rgba8Unorm(
                            source_pixels(role).into_iter().flatten().collect(),
                        ),
                    },
                    DecodedTextureMip {
                        width: 1,
                        height: 1,
                        pixels: TexturePixels::Rgba8Unorm(MIP[role].to_vec()),
                    },
                ],
            })
            .collect(),
        lights: vec![
            TraceLight::Point {
                position: [2., 3., 4.],
                intensity: [1., 2., 3.],
                range: Some(8.),
            },
            TraceLight::Directional {
                direction: [0., -1., 0.],
                radiance: [0.3, 0.7, 1.1],
            },
        ],
        ..Default::default()
    }
}
fn source(abi: TraceAbi) -> String {
    format!(
        "{}\n{HARNESS}",
        crate::pathtrace::shader_sources_for_abi(abi)[0].1
    )
}
#[test]
fn material_probe_shaders_validate_both_abis_without_gpu() {
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let source = source(abi);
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
fn decode(role: usize, p: [u8; 4]) -> [f32; 4] {
    std::array::from_fn(|c| {
        let value = f64::from(p[c]) / 255.;
        if c < 3 && matches!(role, 0 | 3 | 5) {
            if value <= 0.04045 {
                (value / 12.92) as f32
            } else {
                ((value + 0.055) / 1.055).powf(2.4) as f32
            }
        } else {
            value as f32
        }
    })
}
#[test]
#[ignore = "actual GPU; serialize with other GPU acceptance"]
fn material32_six_roles_endpoints_mips_and_mr_patch_readback_on_exact_abis() {
    let input = fixture();
    let prepared = prepare(&input).unwrap();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("material32 probe adapter: {:?}", adapter.get_info());
    let artifact = std::env::var_os("CELL_RT6_PROBE_OUTPUT").map(std::path::PathBuf::from);
    if let Some(path) = &artifact {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(
            path.join("adapter.txt"),
            format!("{:?}", adapter.get_info()),
        )
        .unwrap();
    }
    for (abi, slots) in [(TraceAbi::Compact4, 4), (TraceAbi::Extended8, 8)] {
        let mut limits = wgpu::Limits::default();
        limits.max_storage_buffers_per_shader_stage = slots;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(device.limits().max_storage_buffers_per_shader_stage, slots);
        let error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        if let Some(path) = &artifact {
            std::fs::write(path.join(format!("{abi:?}-probe.wgsl")), source(abi)).unwrap();
            std::fs::write(
                path.join(format!("{abi:?}-production.wgsl")),
                crate::pathtrace::shader_sources_for_abi(abi)[0].1,
            )
            .unwrap();
            for index in 0..if abi == TraceAbi::Compact4 { 3 } else { 7 } {
                std::fs::write(
                    path.join(format!("{abi:?}-input-{index}.bin")),
                    prepared.gpu_scene_bytes(abi, index),
                )
                .unwrap();
            }
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("actual production material probe"),
            source: wgpu::ShaderSource::Wgsl(source(abi).into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("material_probe"),
            compilation_options: Default::default(),
            cache: None,
        });
        let mut params = [[0u32; 4]; 16];
        params[10] = prepared.record_offsets;
        if let Some(path) = &artifact {
            std::fs::write(
                path.join(format!("{abi:?}-parameters.bin")),
                bytemuck::cast_slice(&params),
            )
            .unwrap();
        }
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let indices: &[(u32, usize)] = match abi {
            TraceAbi::Compact4 => &[(1, 0), (2, 1), (3, 2)],
            TraceAbi::Extended8 => &[(1, 0), (3, 2), (4, 3), (5, 4), (6, 5)],
        };
        let buffers: Vec<_> = indices
            .iter()
            .map(|(_, i)| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: prepared.gpu_scene_bytes(abi, *i),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                })
            })
            .collect();
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (ROWS * STORAGE_STRIDE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (ROWS * STORAGE_STRIDE) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        entries.extend(indices.iter().zip(&buffers).map(|((binding, _), buffer)| {
            wgpu::BindGroupEntry {
                binding: *binding,
                resource: buffer.as_entire_binding(),
            }
        }));
        entries.push(wgpu::BindGroupEntry {
            binding: if abi == TraceAbi::Compact4 { 4 } else { 8 },
            resource: output.as_entire_binding(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let original_materials = prepared.gpu_scene_bytes(TraceAbi::Extended8, 3);
        let mut expected = original_materials.to_vec();
        for patched in [false, true] {
            if patched {
                for i in 0..3 {
                    let old = bytemuck::cast_slice::<u8, [f32; 4]>(original_materials)
                        [i * MATERIAL_RECORDS + 2];
                    let factors = [0.1 + i as f32 * 0.2, 0.8 - i as f32 * 0.2, old[2], old[3]];
                    let offset = i * MATERIAL_BYTES + 32;
                    expected[offset..offset + 16].copy_from_slice(bytemuck::bytes_of(&factors));
                    let (index, base) = if abi == TraceAbi::Compact4 {
                        (1, prepared.record_offsets[2] as u64 * 16)
                    } else {
                        (2, 0)
                    };
                    queue.write_buffer(
                        &buffers[index],
                        base + offset as u64,
                        bytemuck::bytes_of(&factors),
                    );
                }
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, (ROWS * STORAGE_STRIDE) as u64);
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
            if let Some(path) = &artifact {
                std::fs::write(
                    path.join(format!("{abi:?}-patched-{patched}-storage96.bin")),
                    &mapped,
                )
                .unwrap();
            }
            let fields = storage_wire::project_fields(&mapped, STORAGE_STRIDE);
            if let Some(path) = &artifact {
                std::fs::write(
                    path.join(format!("{abi:?}-patched-{patched}-readback.bin")),
                    &fields,
                )
                .unwrap();
            }
            let rows: &[[u32; 4]] = bytemuck::cast_slice(&fields);
            for (i, wanted) in bytemuck::cast_slice::<u8, [u32; 4]>(&expected)
                .iter()
                .enumerate()
            {
                assert_eq!(
                    rows[i * 5 + 1],
                    *wanted,
                    "{abi:?} patched={patched} material record {i}"
                );
            }
            for (i, wanted) in bytemuck::cast_slice::<u8, [u32; 4]>(
                prepared.gpu_scene_bytes(TraceAbi::Extended8, 4),
            )
            .iter()
            .enumerate()
            {
                assert_eq!(rows[(96 + i) * 5 + 1], *wanted, "{abi:?} light record {i}");
            }
            for role in 0..6 {
                for (row, pixel) in [(109 + role, source_sample(role)), (115 + role, MIP[role])] {
                    let actual = rows[row * 5 + 1].map(f32::from_bits);
                    let expected = decode(role, pixel);
                    for c in 0..4 {
                        assert!(
                            (actual[c] - expected[c]).abs() <= 2e-7,
                            "{abi:?} role={role} row={row} actual={actual:?} expected={expected:?}"
                        );
                    }
                }
                assert_eq!(f32::from_bits(rows[(115 + role) * 5][0]), 1.);
            }
            for i in 0..3 {
                assert_eq!(
                    rows[(106 + i) * 5 + 1],
                    [
                        input.materials[i].alpha_cutoff.unwrap_or(-1.).to_bits(),
                        u32::from(i == 1),
                        0,
                        0
                    ]
                );
                let e = input.materials[i].extensions;
                let weight = e.specular_weight * (f64::from(source_sample(4)[3]) / 255.);
                let ratio = if e.ior == 0. {
                    1.
                } else {
                    ((e.ior - 1.) / (e.ior + 1.)).powi(2)
                };
                let color = decode(5, source_sample(5));
                let expected = [
                    (weight * (ratio * e.specular_color[0] * f64::from(color[0])).min(1.)) as f32,
                    (weight * (ratio * e.specular_color[1] * f64::from(color[1])).min(1.)) as f32,
                    (weight * (ratio * e.specular_color[2] * f64::from(color[2])).min(1.)) as f32,
                    weight as f32,
                ];
                let actual = rows[(121 + i) * 5 + 1].map(f32::from_bits);
                for c in 0..4 {
                    assert!(
                        (actual[c] - expected[c]).abs() <= 2e-7,
                        "{abi:?} surface {i}: actual={actual:?} expected={expected:?}"
                    );
                }
            }
            drop(mapped);
            readback.unmap();
        }
        assert!(pollster::block_on(error_scope.pop()).is_none());
    }
}

#[test]
fn six_role_forecast_uv_validation_and_cancellation_preserve_source() {
    let mut source = fixture();
    let forecast = estimate_preparation(&source).unwrap();
    let prepared = prepare(&source).unwrap();
    assert!(prepared.retained_cpu_bytes().unwrap() <= forecast.retained_bytes);
    assert_eq!(prepared.materials.len(), 3);
    for material in &prepared.materials {
        for (role, binding) in material
            .maps
            .iter()
            .chain(material.specular_maps.iter())
            .enumerate()
        {
            assert_eq!(binding.image, [(role * 5) as u32, 2, 2, (role % 4) as u32]);
            assert_eq!(binding.transform, [0.25, -0.5, 2., 0.75]);
            assert_eq!(
                binding.rotation,
                [(0.31f64).cos() as f32, (0.31f64).sin() as f32, 2., 0.]
            );
            assert_eq!(binding.sampler, [0, 2, 0, 5]);
        }
    }
    assert_eq!(prepared.materials[0].specular_maps[0].image[3], 0);
    for role in 0..2 {
        let old = source.materials[0].specular_maps[role].clone();
        source.materials[0].specular_maps[role]
            .as_mut()
            .unwrap()
            .uv_set = 4;
        assert!(prepare(&source).is_err());
        source.materials[0].specular_maps[role] = old;
    }
    let digest = prepare(&source).unwrap().render_input_digest();
    assert!(prepare_with_cancel(&source, &|| true).is_err());
    assert_eq!(prepare(&source).unwrap().render_input_digest(), digest);
}
