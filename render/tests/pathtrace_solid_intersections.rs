#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
//! Directed regressions for the production shared-edge and exact-zero tests.
//! These finite dyadic fixtures have analytic t/side answers. They are not a
//! claim of exact predicates for arbitrary floating-point triangle geometry.
use render::pathtrace::{TraceAbi, shader_sources_for_abi};
use wgpu::util::DeviceExt;

const PROBE: &str = r#"
@group(1) @binding(0) var<storage,read_write> edge_probe:array<vec4<u32>>;
@compute @workgroup_size(64)
fn edge_probe_main(@builtin(global_invocation_id) id:vec3<u32>) {
 solid_lane_index=id.x%64u;
 let count=edge_probe[0].x;if id.x>=count {return;}
 let i=1u+3u*id.x;
 let a=bitcast<vec4<f32>>(edge_probe[i]);
 let b=bitcast<vec4<f32>>(edge_probe[i+1u]);
 let options=edge_probe[i+2u];
 let ray=point_ray(a.xyz,b.xyz,0u);
 let hit=solid_triangle_hit(ray,options.x,a.w,1u,options.y!=0u);
 edge_probe[1u+3u*count+id.x]=bitcast<vec4<u32>>(vec4<f32>(hit,0.0));
}
"#;

fn triangle(points: [[f32; 3]; 3]) -> [f32; 72] {
    let mut packed = [0.; 72];
    for (i, point) in points.into_iter().enumerate() {
        packed[4 * i..4 * i + 3].copy_from_slice(&point);
    }
    packed
}

#[test]
#[ignore = "actual GPU directed closed-glass intersection regression; fresh output required"]
fn solid_shared_edge_vertex_tangent_and_exact_zero_gpu() {
    let out = std::path::PathBuf::from(std::env::var_os("CELL_SOLID_EDGE_OUTPUT").unwrap());
    assert!(out.starts_with("/Volumes/App/codex"));
    std::fs::create_dir(&out).unwrap();
    let mut triangles = [
        triangle([[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]]),
        triangle([[0., 0., 0.], [1., 1., 0.], [0., 1., 0.]]),
        triangle([[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]]),
        triangle([[1., 0., 0.], [0., 0., 0.], [0., 0., -1.]]),
    ];
    // Triangle 0/1 share the diagonal opposite vertex 1/2.
    triangles[0][11] = 2.;
    triangles[1][19] = 1.;
    // Triangle 2/3 share their bottom/top edge opposite vertex 2.
    triangles[2][19] = 4.;
    triangles[3][19] = 3.;
    // name, origin, direction, triangle, allow_zero, expected hit parameter.
    let cases = [
        (
            "diagonal-a",
            [0.5, 0.5, 1.],
            [0., 0., -1.],
            0,
            false,
            Some(1.),
        ),
        (
            "diagonal-b",
            [0.5, 0.5, 1.],
            [0., 0., -1.],
            1,
            false,
            Some(1.),
        ),
        (
            "shared-vertex-a",
            [0., 0., 1.],
            [0., 0., -1.],
            0,
            false,
            Some(1.),
        ),
        (
            "shared-vertex-b",
            [0., 0., 1.],
            [0., 0., -1.],
            1,
            false,
            Some(1.),
        ),
        (
            "above-diagonal-a",
            [0.5, f32::from_bits(0x3f000001), 1.],
            [0., 0., -1.],
            0,
            false,
            None,
        ),
        (
            "above-diagonal-b",
            [0.5, f32::from_bits(0x3f000001), 1.],
            [0., 0., -1.],
            1,
            false,
            Some(1.),
        ),
        (
            "boundary-exclusive",
            [0.75, 0.25, 0.],
            [0., 0., 1.],
            0,
            false,
            None,
        ),
        (
            "boundary-inclusive",
            [0.75, 0.25, 0.],
            [0., 0., 1.],
            0,
            true,
            Some(0.),
        ),
        (
            "tangent-floor",
            [0.5, -1., -1.],
            [0., 1., 1.],
            2,
            false,
            None,
        ),
        (
            "tangent-wall",
            [0.5, -1., -1.],
            [0., 1., 1.],
            3,
            false,
            None,
        ),
        (
            "enter-edge-floor",
            [0.5, -1., 1.],
            [0., 1., -1.],
            2,
            false,
            Some(1.),
        ),
        (
            "enter-edge-wall",
            [0.5, -1., 1.],
            [0., 1., -1.],
            3,
            false,
            Some(1.),
        ),
    ];
    let mut words = vec![cases.len() as u32, 0, 0, 0];
    for (_, origin, direction, index, zero, _) in cases {
        words.extend(origin.map(f32::to_bits));
        words.push(4f32.to_bits());
        words.extend(direction.map(f32::to_bits));
        words.push(0);
        words.extend([index, u32::from(zero), 0, 0]);
    }
    let output_start = words.len();
    words.resize(output_start + 4 * cases.len(), 0);
    let triangle_words = triangles.into_iter().flatten().collect::<Vec<_>>();
    std::fs::write(out.join("inputs.u32le"), bytemuck::cast_slice(&words)).unwrap();
    std::fs::write(
        out.join("triangles.f32le"),
        bytemuck::cast_slice(&triangle_words),
    )
    .unwrap();
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        let mut reference = None;
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
            let scene = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("analytic shared-edge triangles"),
                contents: bytemuck::cast_slice(&triangle_words),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let data = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("analytic edge probes"),
                contents: bytemuck::cast_slice(&words),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (words.len() * 4) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let binding = |slot, read_only| wgpu::BindGroupLayoutEntry {
                binding: slot,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[binding(1, true)],
            });
            let data_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[binding(0, false)],
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&scene_layout), Some(&data_layout)],
                immediate_size: 0,
            });
            let source = format!("{}\n{PROBE}", shader_sources_for_abi(abi)[0].1);
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&layout),
                module: &shader,
                entry_point: Some("edge_probe_main"),
                compilation_options: Default::default(),
                cache: None,
            });
            let scene_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &scene_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 1,
                    resource: scene.as_entire_binding(),
                }],
            });
            let data_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &data_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: data.as_entire_binding(),
                }],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &scene_group, &[]);
                pass.set_bind_group(1, &data_group, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&data, 0, &read, 0, (words.len() * 4) as u64);
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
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
            std::fs::write(out.join(format!("{abi:?}-output.u32le")), &bytes).unwrap();
            for (index, (name, _, _, _, _, expected)) in cases.iter().enumerate() {
                let start = 4 * (output_start + 4 * index);
                let t = f32::from_le_bytes(bytes[start..start + 4].try_into().unwrap());
                match expected {
                    Some(expected) => assert_eq!(t, *expected, "{abi:?}/{name}"),
                    None => assert!(t < 0., "{abi:?}/{name}: {t}"),
                }
            }
            if let Some(reference) = &reference {
                assert_eq!(reference, &bytes, "C4/E8 directed edge outputs");
            } else {
                reference = Some(bytes);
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
