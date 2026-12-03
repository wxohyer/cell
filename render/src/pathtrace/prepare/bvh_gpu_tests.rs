//! Production traversal versus a tree-independent primitive scan on the SAME
//! PreparedScene layout. accepted_triangle is shared deliberately: this tests
//! acceleration, not the triangle solver/alpha/sidedness implementation itself.
//! No cross-builder Blend identity or bit-identical beauty claim is made.
use super::*;
use cell_3d::asset::{
    DecodedPrimitive, DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode,
};
use wgpu::util::DeviceExt;

const RESULT_ROWS: usize = 8;
const HARNESS: &str = r#"
// One auxiliary buffer retains the four-storage-slot contract. Its immutable
// prefix holds instance ranges and rays; disjoint per-ray result rows follow.
@group(1) @binding(0) var<storage,read_write> traversal_qa:array<vec4<u32>>;
fn brute_hit(ray:Ray,maximum:f32,only_instance:u32)->Hit {
    var result=miss(maximum);
    for(var i=0u;i<p.misc.w;i++) {
        if only_instance!=NONE && i!=only_instance {continue;}
        let inst=load_instance(i);let local=local_ray(ray,inst);
        let visibility=load_visibility_material(inst.header.y);let range=traversal_qa[i];
        for(var j=0u;j<range.y;j++) {
            let triangle=range.x+j;
            let hit=accepted_triangle(local,triangle,inst.header.y,visibility,result.distance,i);
            if hit.x>0.0 {result=Hit(hit.x,hit.yz,triangle,i,NONE,1u);}
        }
    }
    return result;
}
fn brute_shadow(ray:Ray,maximum:f32)->bool {
    for(var i=0u;i<p.misc.w;i++) {
        let inst=load_instance(i);let local=local_ray(ray,inst);
        let visibility=load_visibility_material(inst.header.y);let range=traversal_qa[i];
        for(var j=0u;j<range.y;j++) {
            if accepted_triangle(local,range.x+j,inst.header.y,visibility,maximum,i).x>0.0 {return true;}
        }
    }
    return false;
}
fn hit_identity(hit:Hit)->vec4<u32> {
    if hit.kind==0u {return vec4<u32>(0u,NONE,NONE,NONE);}
    return vec4<u32>(hit.kind,hit.triangle,hit.instance,load_instance(hit.instance).header.w);
}
fn closest_membership(ray:Ray,maximum:f32,fast:Hit,reference:Hit,only_instance:u32)->vec2<f32> {
    if reference.kind==0u {return vec2<f32>(0.0,select(0.0,1.0,fast.kind==0u));}
    let tolerance=2e-5*max(1.0,abs(reference.distance));
    var ties=0.0;var member=0.0;
    for(var i=0u;i<p.misc.w;i++) {
        if only_instance!=NONE && i!=only_instance {continue;}
        let inst=load_instance(i);let local=local_ray(ray,inst);
        let visibility=load_visibility_material(inst.header.y);let range=traversal_qa[i];
        for(var j=0u;j<range.y;j++) {
            let triangle=range.x+j;
            // Use the original ray maximum so equal-distance candidates are not
            // discarded by the production solver's strict maximum comparison.
            let hit=accepted_triangle(local,triangle,inst.header.y,visibility,maximum,i);
            if hit.x>0.0 && abs(hit.x-reference.distance)<=tolerance {
                ties+=1.0;
                if fast.kind==1u && fast.instance==i && fast.triangle==triangle
                    && inst.header.w==range.z && abs(fast.distance-hit.x)<=tolerance
                    && all(abs(fast.bary-hit.yz)<=vec2<f32>(2e-5)) {member=1.0;}
            }
        }
    }
    return vec2<f32>(ties,member);
}
@compute @workgroup_size(64) fn compare_traversal(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=p.state.z {return;}
    let input_offset=p.misc.w+id.x*3u;
    let o=bitcast<vec4<f32>>(traversal_qa[input_offset]);
    let d=bitcast<vec4<f32>>(traversal_qa[input_offset+1u]);let control=traversal_qa[input_offset+2u];
    var ray=point_ray(o.xyz,d.xyz,control.x);
    if control.y!=0u {
        ray.primary=true;ray.origin_x=o.xyz+vec3<f32>(0.001,0.0,0.0);
        ray.origin_y=o.xyz+vec3<f32>(0.0,0.001,0.0);
        ray.direction_x=d.xyz;ray.direction_y=d.xyz;
    }
    let fast=trace_scene(ray,o.w,false);let reference=brute_hit(ray,o.w,NONE);
    let membership=closest_membership(ray,o.w,fast,reference,NONE);
    let fast_blas=trace_blas(ray,control.z,miss(o.w));
    let reference_blas=brute_hit(ray,o.w,control.z);
    let blas_membership=closest_membership(ray,o.w,fast_blas,reference_blas,control.z);
    let output_offset=p.misc.w+p.state.z*3u+id.x*8u;
    traversal_qa[output_offset]=hit_identity(fast);
    traversal_qa[output_offset+1u]=hit_identity(reference);
    traversal_qa[output_offset+2u]=bitcast<vec4<u32>>(vec4<f32>(fast.distance,fast.bary,reference.distance));
    traversal_qa[output_offset+3u]=bitcast<vec4<u32>>(vec4<f32>(reference.bary,membership));
    traversal_qa[output_offset+4u]=vec4<u32>(select(0u,1u,shadow_scene(ray,o.w)),select(0u,1u,brute_shadow(ray,o.w)),fast_blas.kind,reference_blas.kind);
    traversal_qa[output_offset+5u]=bitcast<vec4<u32>>(vec4<f32>(fast_blas.distance,fast_blas.bary,reference_blas.distance));
    traversal_qa[output_offset+6u]=vec4<u32>(fast_blas.triangle,reference_blas.triangle,hit_identity(fast_blas).w,hit_identity(reference_blas).w);
    traversal_qa[output_offset+7u]=bitcast<vec4<u32>>(vec4<f32>(reference_blas.bary,blas_membership));
}
"#;

fn mesh(name: &str, triangles: &[[[f32; 3]; 3]]) -> TraceMesh {
    let positions: Vec<_> = triangles.iter().flatten().copied().collect();
    TraceMesh {
        name: name.into(),
        geometry: DecodedPrimitive {
            indices: (0..positions.len() as u32).collect(),
            positions,
            normals: None,
            tangents: None,
            texcoords: vec![
                (0..triangles.len())
                    .flat_map(|_| [[0., 0.], [1., 0.], [0.5, 1.]])
                    .collect(),
            ],
            colors: Some(
                (0..triangles.len())
                    .flat_map(|_| [[1.; 4], [1., 1., 1., 0.7], [1., 1., 1., 0.3]])
                    .collect(),
            ),
            joints: None,
            weights: None,
        },
    }
}

fn instance(mesh: usize, material: usize, scale: [f64; 3], position: [f64; 3]) -> TraceInstance {
    let mut world = IDENTITY;
    for axis in 0..3 {
        world[axis][axis] = scale[axis];
        world[3][axis] = position[axis];
    }
    TraceInstance {
        mesh,
        material,
        world,
    }
}

fn scene() -> TraceScene {
    let mut grid = vec![];
    for y in -1..=1 {
        for x in -1..=1 {
            let x = x as f32 * 0.8;
            let y = y as f32 * 0.6;
            grid.push([
                [x - 0.3, y - 0.2, 0.],
                [x + 0.3, y - 0.2, 0.],
                [x, y + 0.3, 0.],
            ]);
        }
    }
    let binding = TraceTextureBinding {
        texture: 0,
        uv_set: 0,
        transform: TextureTransform {
            offset: [-0.125, 0.],
            scale: [1.5, 0.75],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip: None,
        },
    };
    let mut mask = TraceMaterial {
        double_sided: true,
        alpha_cutoff: Some(0.5),
        base_color: [1.; 4],
        ..Default::default()
    };
    mask.maps[0] = Some(binding.clone());
    let mut blend = TraceMaterial {
        double_sided: true,
        alpha_blend: true,
        base_color: [1., 1., 1., 0.55],
        ..Default::default()
    };
    let mut linear = binding;
    linear.sampler.min = FilterMode::Linear;
    linear.sampler.mag = FilterMode::Linear;
    blend.maps[0] = Some(linear);
    TraceScene {
        meshes: vec![
            mesh("shared nine-triangle BLAS", &grid),
            mesh(
                "coincident primitives and centroid ties",
                &[[[-0.5, -0.4, 0.], [0.5, -0.4, 0.], [0., 0.8, 0.]]; 9],
            ),
            mesh(
                "thin local triangle",
                &[[[-0.75, -1e-5, 0.], [0.75, -1e-5, 0.], [0., 1e-5, 0.]]],
            ),
            mesh(
                "vertical plane for X-axis rays",
                &[[[0., -0.7, -0.6], [0., 0.7, -0.6], [0., 0., 0.7]]],
            ),
        ],
        materials: vec![
            TraceMaterial::default(),
            TraceMaterial {
                double_sided: true,
                ..Default::default()
            },
            mask,
            blend,
            TraceMaterial {
                double_sided: true,
                base_color: [1., 1., 1., 0.],
                alpha_cutoff: Some(1.),
                ..Default::default()
            },
        ],
        instances: vec![
            instance(0, 0, [1.; 3], [-2., 0., 0.]),
            instance(0, 0, [1.; 3], [0., 0., -1.]),
            instance(0, 1, [1.4, 0.6, 2.], [2., 0., 0.4]),
            instance(0, 1, [-1.1, 1.3, 0.5], [-2., 2., -0.5]),
            instance(1, 1, [1.; 3], [0., 2., 0.]),
            instance(2, 1, [0.8, 8000., 1.5], [2., 2., 0.2]),
            instance(0, 2, [1.; 3], [-2., -2., 0.3]),
            instance(0, 3, [1.; 3], [0., -2., 0.6]),
            instance(0, 0, [1.; 3], [0., -2., -0.4]),
            instance(0, 4, [1.; 3], [2., -2., 0.8]),
            instance(3, 1, [1.; 3], [4., 0., 0.3]),
            instance(1, 1, [1.; 3], [0., 2., 0.]),
        ],
        textures: vec![TraceTexture::Authored {
            mips: vec![DecodedTextureMip {
                width: 2,
                height: 2,
                pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![
                    255, 255, 255, 255, 255, 255, 255, 0, 255, 255, 255, 0, 255, 255, 255, 255,
                ]),
            }],
        }],
        ..Default::default()
    }
}

#[derive(Clone, Debug)]
struct Probe {
    origin: [f32; 3],
    direction: [f32; 3],
    maximum: f32,
    instance: u32,
    seed: u32,
    primary: bool,
    label: String,
}

fn probes(source: &TraceScene, prepared: &PreparedScene) -> Vec<Probe> {
    let mut result = vec![];
    let local = |world: [f32; 3]| {
        std::array::from_fn(|axis| (world[axis] as f64 - prepared.origin[axis]) as f32)
    };
    let mut push = |origin, direction, maximum, instance, label: String| {
        let index = result.len() as u32;
        result.push(Probe {
            origin,
            direction,
            maximum,
            instance,
            seed: index.wrapping_mul(0x9e3779b9).wrapping_add(81),
            primary: index % 2 == 0,
            label,
        });
    };
    for y in 0..32 {
        for x in 0..32 {
            let world = [
                -3.5 + (x as f32 + 0.5) * 8. / 32.,
                -3.5 + (y as f32 + 0.5) * 7. / 32.,
                5.,
            ];
            let selected = ((x + 3 * y) as usize % prepared.instances.len()) as u32;
            let maximum = if (x + y) % 7 == 0 { 2. } else { 20. };
            push(
                local(world),
                [0., 0., -1.],
                maximum,
                selected,
                format!("front grid {x},{y}"),
            );
            push(
                local([world[0], world[1], -4.]),
                [0., 0., 1.],
                maximum,
                selected,
                format!("back grid {x},{y}"),
            );
        }
    }
    for y in 0..16 {
        for z in 0..8 {
            let yy = -1. + (y as f32 + 0.5) / 8.;
            let zz = -0.8 + (z as f32 + 0.5) / 4.;
            for (xx, dx) in [(6., -1.), (-4., 1.)] {
                push(
                    local([xx, yy, zz]),
                    [dx, 0., 0.],
                    20.,
                    0,
                    format!("X-axis {y},{z}, sign {dx}"),
                );
            }
        }
    }
    for (prepared_id, inst) in prepared.instances.iter().enumerate() {
        let source_inst = &source.instances[inst.meta[3] as usize];
        let geometry = &source.meshes[source_inst.mesh].geometry;
        for (primitive, indices) in geometry.indices.chunks_exact(3).enumerate() {
            let center: [f32; 3] = std::array::from_fn(|axis| {
                indices
                    .iter()
                    .map(|id| geometry.positions[*id as usize][axis])
                    .sum::<f32>()
                    / 3.
            });
            let target = point_rows(inst.world, center);
            for direction in [[0., 0., -1.], [1., 0., -1e-6], [1., 0., -1e-8]] {
                push(
                    std::array::from_fn(|axis| target[axis] - 2. * direction[axis]),
                    direction,
                    4.,
                    prepared_id as u32,
                    format!(
                        "targeted source {} primitive {primitive} direction {direction:?}",
                        inst.meta[3]
                    ),
                );
            }
        }
        let node = prepared.nodes[inst.meta[0] as usize];
        // Query the actual world-space TLAS root's padded faces below; BLAS
        // bounds here are local and are used only after the instance transform.
        let edge = point_rows(
            inst.world,
            [node.min[0], (node.min[1] + node.max[1]) * 0.5, node.max[2]],
        );
        push(
            [edge[0], edge[1], edge[2] + 2.],
            [0., 0., -1.],
            10.,
            prepared_id as u32,
            format!("transformed BLAS box face {prepared_id}"),
        );
    }
    let root = prepared.nodes[prepared.tlas_root as usize];
    for x in [
        root.min[0].next_down(),
        root.min[0],
        root.min[0].next_up(),
        root.max[0].next_down(),
        root.max[0],
        root.max[0].next_up(),
    ] {
        push(
            [x, (root.min[1] + root.max[1]) * 0.5, root.max[2] + 2.],
            [0., 0., -1.],
            20.,
            0,
            format!("TLAS face/neighbor x={x}"),
        );
    }
    assert!((512..=4096).contains(&result.len()));
    result
}

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
}
impl Harness {
    fn new() -> Self {
        let (device, queue) = pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&Default::default())
                .await
                .expect("real BVH GPU adapter");
            eprintln!("BVH traversal adapter: {:?}", adapter.get_info());
            adapter.request_device(&Default::default()).await.unwrap()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production BVH versus primitive scan"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{HARNESS}", crate::pathtrace::shader_sources()[0].1).into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("production BVH versus primitive scan"),
            layout: None,
            module: &shader,
            entry_point: Some("compare_traversal"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            device,
            queue,
            pipeline,
        }
    }

    fn run(
        &self,
        source: &TraceScene,
        scene: &PreparedScene,
        probes: &[Probe],
    ) -> Vec<[[u32; 4]; RESULT_ROWS]> {
        // The builder emits meshes consecutively, merely permuting triangles
        // within each mesh. Fixture faces are all nondegenerate. These ranges
        // come from the SOURCE mesh lists, never from traversing the BVH leaves.
        let mut ranges = vec![];
        let mut first = 0;
        for mesh in &source.meshes {
            let count = mesh.geometry.indices.len() / 3;
            ranges.push((first, count));
            first += count;
        }
        assert_eq!(first, scene.triangles.len());
        let mut data: Vec<[u32; 4]> = scene
            .instances
            .iter()
            .map(|inst| {
                let original = inst.meta[3] as usize;
                let (first, count) = ranges[source.instances[original].mesh];
                [first as u32, count as u32, original as u32, 0]
            })
            .collect();
        for probe in probes {
            assert!((probe.instance as usize) < scene.instances.len());
            data.push(
                [
                    probe.origin[0],
                    probe.origin[1],
                    probe.origin[2],
                    probe.maximum,
                ]
                .map(f32::to_bits),
            );
            data.push(
                [
                    probe.direction[0],
                    probe.direction[1],
                    probe.direction[2],
                    0.,
                ]
                .map(f32::to_bits),
            );
            data.push([probe.seed, u32::from(probe.primary), probe.instance, 0]);
        }
        let result_start = data.len();
        data.resize(result_start + probes.len() * RESULT_ROWS, [0; 4]);
        let mut parameters = [[0u32; 4]; 16];
        parameters[6] = [
            0,
            scene.tlas_root,
            scene.lights.len() as u32,
            scene.instances.len() as u32,
        ];
        parameters[9] = [0, 0, probes.len() as u32, 0];
        parameters[10] = scene.record_offsets;
        assert!(
            scene.lights.is_empty(),
            "rectangle lights are outside this acceleration-only fixture"
        );
        assert_eq!(std::mem::size_of_val(&parameters), 256);
        let make = |label, bytes: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytes,
                    usage,
                })
        };
        let uniform = make(
            "actual parameter ABI",
            bytemuck::cast_slice(&parameters),
            wgpu::BufferUsages::UNIFORM,
        );
        let triangles = make(
            "actual prepared triangles",
            bytemuck::cast_slice(&scene.triangles),
            wgpu::BufferUsages::STORAGE,
        );
        let records = make(
            "actual prepared packed records",
            bytemuck::cast_slice(&scene.records),
            wgpu::BufferUsages::STORAGE,
        );
        let texels = make(
            "actual prepared texels",
            bytemuck::cast_slice(&scene.texels),
            wgpu::BufferUsages::STORAGE,
        );
        let qa = make(
            "ranges rays and results",
            bytemuck::cast_slice(&data),
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let size = (probes.len() * RESULT_ROWS * 16) as u64;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("traversal comparison readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group0 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: triangles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: records.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: texels.as_entire_binding(),
                },
            ],
        });
        let group1 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: qa.as_entire_binding(),
            }],
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group0, &[]);
            pass.set_bind_group(1, &group1, &[]);
            pass.dispatch_workgroups((probes.len() as u32).div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&qa, (result_start * 16) as u64, &readback, 0, size);
        self.queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap()
            });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(60)),
            })
            .unwrap();
        receive.recv().unwrap().unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        let output = bytemuck::cast_slice::<u8, [[u32; 4]; RESULT_ROWS]>(&mapped).to_vec();
        drop(mapped);
        readback.unmap();
        output
    }
}

fn check_results(
    scene: &PreparedScene,
    probes: &[Probe],
    results: &[[[u32; 4]; RESULT_ROWS]],
) -> [usize; 4] {
    assert_eq!(probes.len(), results.len());
    let mut counts = [0usize; 4]; // hit, miss, tied closest, direct BLAS hit
    for (probe, row) in probes.iter().zip(results) {
        let global = row[2].map(f32::from_bits);
        let membership = row[3].map(f32::from_bits);
        let blas = row[5].map(f32::from_bits);
        let blas_membership = row[7].map(f32::from_bits);
        assert!(
            global
                .iter()
                .chain(&membership)
                .chain(&blas)
                .chain(&blas_membership)
                .all(|v| v.is_finite()),
            "nonfinite {}",
            probe.label
        );
        assert_eq!(
            row[0][0], row[1][0],
            "closest hit/miss {}: {row:?}",
            probe.label
        );
        assert_eq!(row[4][0], row[4][1], "shadow any-hit {}", probe.label);
        assert_eq!(row[4][2], row[4][3], "direct BLAS hit/miss {}", probe.label);
        assert_eq!(
            membership[3], 1.,
            "fast closest outside legitimate tied identity/bary set {}",
            probe.label
        );
        assert_eq!(
            blas_membership[3], 1.,
            "fast BLAS outside legitimate tied identity/bary set {}",
            probe.label
        );
        for pair in [global, blas] {
            assert!(
                (pair[0] - pair[3]).abs() <= 2e-5 * pair[3].abs().max(1.),
                "closest distance {}: {pair:?}",
                probe.label
            );
        }
        if row[0][0] == 1 {
            counts[0] += 1;
            assert_eq!(
                row[0][3], scene.instances[row[0][2] as usize].meta[3],
                "source instance identity {}",
                probe.label
            );
            if membership[2] == 1. {
                assert_eq!(row[0], row[1], "unambiguous identity {}", probe.label);
                assert!(
                    (global[1] - membership[0]).abs() <= 2e-5
                        && (global[2] - membership[1]).abs() <= 2e-5,
                    "unambiguous bary {}",
                    probe.label
                );
            } else {
                counts[2] += 1;
            }
        } else {
            counts[1] += 1;
        }
        if row[4][2] == 1 {
            counts[3] += 1;
            assert_eq!(row[6][2], scene.instances[probe.instance as usize].meta[3]);
            if blas_membership[2] == 1. {
                assert_eq!(
                    row[6][0], row[6][1],
                    "unambiguous BLAS triangle {}",
                    probe.label
                );
                assert_eq!(row[6][2], row[6][3]);
                assert!(
                    (blas[1] - blas_membership[0]).abs() <= 2e-5
                        && (blas[2] - blas_membership[1]).abs() <= 2e-5
                );
            }
        }
    }
    counts
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn actual_prepared_bvh_matches_brute_force_with_shared_transforms_alpha_and_ties() {
    let source = scene();
    let prepared = prepare(&source).unwrap();
    assert_eq!(prepared.blas_count(), 4);
    let probes = probes(&source, &prepared);
    let harness = Harness::new();
    let errors = harness
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let results = harness.run(&source, &prepared, &probes);
    let counts = check_results(&prepared, &probes, &results);
    assert!(
        counts[0] > 100 && counts[1] > 100 && counts[2] > 10 && counts[3] > 20,
        "fixture must exercise hits/misses/ties/BLAS: {counts:?}"
    );
    let mut hits_by_source = vec![0usize; source.instances.len()];
    for result in &results {
        if result[0][0] == 1 {
            hits_by_source[result[0][3] as usize] += 1;
        }
    }
    for (source_id, purpose) in [
        (3, "negative scale"),
        (5, "thin triangle"),
        (6, "Mask"),
        (7, "Blend"),
    ] {
        assert!(
            hits_by_source[source_id] > 0,
            "fixture did not hit {purpose}: {hits_by_source:?}"
        );
    }
    assert_eq!(
        hits_by_source[9], 0,
        "fully rejected Mask must never become a closest hit"
    );
    eprintln!(
        "production BVH {} rays: hit/miss/tied/direct-BLAS={counts:?}; same-layout Mask/Blend alpha keys preserved",
        probes.len()
    );
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn actual_refitted_tlas_matches_brute_force_preserving_blas_and_source_identity() {
    // This uploads the completed CPU candidate through the actual compact ABI.
    // It does not exercise an incremental GPU patch or a Host refit lifecycle.
    let mut source = scene();
    let mut prepared = prepare(&source).unwrap();
    let root = prepared.tlas_root as usize;
    let triangles = bytemuck::cast_slice::<GpuTriangle, u8>(&prepared.triangles).to_vec();
    let blas_nodes = bytemuck::cast_slice::<GpuBvhNode, u8>(&prepared.nodes[..root]).to_vec();
    let links: Vec<_> = prepared.nodes.iter().map(|node| node.links).collect();
    let identities: Vec<_> = prepared
        .instances
        .iter()
        .map(|instance| instance.meta)
        .collect();
    let local_bounds: Vec<_> = prepared
        .instance_local_bounds
        .iter()
        .map(|bounds| (bounds.min, bounds.max))
        .collect();
    let capacities = [
        prepared.triangles.capacity(),
        prepared.nodes.capacity(),
        prepared.instances.capacity(),
        prepared.records.capacity(),
        prepared.texels.capacity(),
        prepared.instance_local_bounds.capacity(),
    ];
    let texels = bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels).to_vec();
    let offsets = prepared.record_offsets;
    let origin = prepared.origin;
    let camera = prepared.default_camera;
    let before_digest = prepared.render_input_digest();
    let before_probes = probes(&source, &prepared);
    let harness = Harness::new();
    let errors = harness
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let before = harness.run(&source, &prepared, &before_probes);
    let before_counts = check_results(&prepared, &before_probes, &before);
    assert!(before_counts[0] > 100 && before_counts[1] > 100);

    // Column-major Rz * Ry * S with translation. The rational rotation entries
    // exercise off-diagonal world/inverse terms, including a negative determinant
    // on the SAME source instance 3 and a sign change on Blend source instance 7.
    let transformed = |scale: [f64; 3], position: [f64; 3]| {
        let (cz, sz, cy, sy) = (4. / 5., 3. / 5., 12. / 13., 5. / 13.);
        [
            [cz * cy * scale[0], sz * cy * scale[0], -sy * scale[0], 0.],
            [-sz * scale[1], cz * scale[1], 0., 0.],
            [cz * sy * scale[2], sz * sy * scale[2], cy * scale[2], 0.],
            [position[0], position[1], position[2], 1.],
        ]
    };
    for (source_id, scale, position) in [
        (2, [1.1, 0.8, 1.7], [2.1, 0.1, 0.2]),
        (3, [-0.8, 1.6, 0.7], [-2.1, 2.1, -0.1]),
        (6, [0.9, 1.2, 0.6], [-2.1, -2.1, 0.2]),
        (7, [-1.2, 0.7, 1.3], [0.2, -2.1, 0.5]),
    ] {
        source.instances[source_id].world = transformed(scale, position);
    }
    let worlds: Vec<_> = source
        .instances
        .iter()
        .map(|instance| instance.world)
        .collect();
    let estimate = prepared.estimate_instance_refit().unwrap();
    let stats = prepared
        .refit_instances_with_cancel(&worlds, estimate.managed_peak_bytes, &|| false)
        .unwrap();
    assert_eq!(stats.changed_instances, 4);
    assert_eq!(stats.refitted_nodes, prepared.nodes.len() - root);
    assert_eq!(stats.updated_emitters, 0);
    assert_eq!(stats.estimate, estimate);
    assert_ne!(prepared.render_input_digest(), before_digest);
    assert_eq!(prepared.origin, origin);
    assert_eq!(prepared.default_camera, camera);
    assert_eq!(prepared.record_offsets, offsets);
    assert_eq!(prepared.tlas_root as usize, root);
    assert_eq!(
        bytemuck::cast_slice::<GpuTriangle, u8>(&prepared.triangles),
        triangles
    );
    assert_eq!(
        bytemuck::cast_slice::<GpuBvhNode, u8>(&prepared.nodes[..root]),
        blas_nodes
    );
    assert_eq!(
        bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels),
        texels
    );
    assert_eq!(
        prepared
            .nodes
            .iter()
            .map(|node| node.links)
            .collect::<Vec<_>>(),
        links
    );
    assert_eq!(
        prepared
            .instance_local_bounds
            .iter()
            .map(|bounds| (bounds.min, bounds.max))
            .collect::<Vec<_>>(),
        local_bounds
    );
    assert_eq!(
        [
            prepared.triangles.capacity(),
            prepared.nodes.capacity(),
            prepared.instances.capacity(),
            prepared.records.capacity(),
            prepared.texels.capacity(),
            prepared.instance_local_bounds.capacity()
        ],
        capacities
    );
    for (old, new) in identities.iter().zip(&prepared.instances) {
        for component in [0, 1, 3] {
            assert_eq!(
                new.meta[component], old[component],
                "refit changed a BLAS/material/source address"
            );
        }
        let expected_negative = u32::from(old[3] == 3 || old[3] == 7);
        assert_eq!(
            new.meta[2], expected_negative,
            "source {} determinant",
            old[3]
        );
    }
    for (offset, packed) in [
        (
            offsets[0],
            bytemuck::cast_slice::<GpuBvhNode, [u32; 4]>(&prepared.nodes),
        ),
        (
            offsets[1],
            bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&prepared.instances),
        ),
    ] {
        assert_eq!(
            &prepared.records[offset as usize..offset as usize + packed.len()],
            packed
        );
    }

    // Fixed world rays prove the change was effective, while the fresh targeted
    // probes reach every moved alpha material rather than relying on grid luck.
    let fixed_after = harness.run(&source, &prepared, &before_probes);
    check_results(&prepared, &before_probes, &fixed_after);
    assert!(
        before
            .iter()
            .zip(&fixed_after)
            .any(|(a, b)| a[0] != b[0] || a[2][0] != b[2][0])
    );
    let mut after_probes = probes(&source, &prepared);
    for source_id in [2, 3, 6, 7] {
        let prepared_id = prepared
            .instances
            .iter()
            .position(|instance| instance.meta[3] == source_id)
            .unwrap();
        let inst = prepared.instances[prepared_id];
        let geometry = &source.meshes[source.instances[source_id as usize].mesh].geometry;
        let p: [[f32; 3]; 3] = std::array::from_fn(|i| {
            point_rows(inst.world, geometry.positions[geometry.indices[i] as usize])
        });
        let normal = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let target: [f32; 3] =
            std::array::from_fn(|axis| p[0][axis] * 0.8 + p[1][axis] * 0.1 + p[2][axis] * 0.1);
        for seed in 0..128u32 {
            after_probes.push(Probe {
                origin: std::array::from_fn(|axis| target[axis] + normal[axis] * 2.),
                direction: normal.map(|v| -v),
                maximum: 4.,
                instance: prepared_id as u32,
                seed: seed.wrapping_mul(0x9e37_79b9).wrapping_add(81),
                primary: seed % 2 == 0,
                label: format!("refitted source {source_id} alpha corner seed {seed}"),
            });
        }
    }
    let after = harness.run(&source, &prepared, &after_probes);
    let after_counts = check_results(&prepared, &after_probes, &after);
    assert!(
        after_counts[0] > 100
            && after_counts[1] > 100
            && after_counts[2] > 10
            && after_counts[3] > 20
    );
    for source_id in [2, 3, 6, 7] {
        assert!(
            after_probes.iter().zip(&after).any(|(probe, row)| {
                prepared.instances[probe.instance as usize].meta[3] == source_id && row[4][2] == 1
            }),
            "no actual direct BLAS hit on refitted source {source_id}"
        );
        assert!(
            after
                .iter()
                .any(|row| row[0][0] == 1 && row[0][3] == source_id),
            "no actual global closest hit on refitted source {source_id}"
        );
    }
    assert!(
        !after.iter().any(|row| row[0][0] == 1 && row[0][3] == 9),
        "refit exposed fully rejected Mask"
    );
    assert!(pollster::block_on(errors.pop()).is_none());
    eprintln!(
        "CPU refit uploaded through production compact ABI: before={before_counts:?}, after={after_counts:?}; {} rays, negative TRS/Mask/Blend source identities retained",
        after_probes.len()
    );
}

#[test]
#[ignore = "requires a real GPU adapter; run explicitly"]
fn simple_f64_triangle_cases_independently_anchor_gpu_distances_and_barycentrics() {
    // Deliberately only a few exact dyadic probes. The large comparison above
    // shares the production primitive solver and does not prove watertightness.
    let source = TraceScene {
        meshes: vec![mesh(
            "f64 oracle triangle",
            &[[[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]]],
        )],
        instances: vec![instance(0, 0, [1.; 3], [0.; 3])],
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = prepare(&source).unwrap();
    let probes: Vec<_> = [
        ([0., 0., 2.], 10.),
        ([0., -0.5, 2.], 10.),
        ([2., 0., 2.], 10.),
        ([0., 0., 2.], 1.5),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (origin, maximum))| Probe {
        origin,
        direction: [0., 0., -1.],
        maximum,
        instance: 0,
        seed: 81,
        primary: false,
        label: format!("f64 oracle {index}"),
    })
    .collect();
    let harness = Harness::new();
    let errors = harness
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let results = harness.run(&source, &prepared, &probes);
    check_results(&prepared, &probes, &results);
    for (probe, result) in probes.iter().zip(&results) {
        let t = -f64::from(probe.origin[2]) / f64::from(probe.direction[2]);
        let x = f64::from(probe.origin[0]) + t * f64::from(probe.direction[0]);
        let y = f64::from(probe.origin[1]) + t * f64::from(probe.direction[1]);
        let v = (y + 1.) / 2.;
        let u = (x + 1. - v) / 2.;
        let hit = t > 0. && t < f64::from(probe.maximum) && u >= 0. && v >= 0. && u + v <= 1.;
        assert_eq!(result[0][0] == 1, hit, "{}", probe.label);
        if hit {
            let actual = result[2].map(f32::from_bits);
            for (got, expected) in [actual[0], actual[1], actual[2]].into_iter().zip([t, u, v]) {
                assert!(
                    (f64::from(got) - expected).abs() < 1e-6,
                    "{}: {got} != {expected}",
                    probe.label
                );
            }
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

fn source_alpha_identity_fixture() -> TraceScene {
    let triangles =
        [-0.375, -0.125, 0.125, 0.375].map(|z| [[-0.75, -0.5, z], [0.75, -0.5, z], [0., 0.75, z]]);
    let mut shared = mesh(
        "four distinct Blend depths in one unchanged leaf",
        &triangles,
    );
    // Binary-exact alpha and constant per-face colors isolate the random key.
    shared.geometry.colors = Some(
        [0.125, 0.375, 0.625, 0.875]
            .into_iter()
            .flat_map(|alpha| [[1., 1., 1., alpha]; 3])
            .collect(),
    );
    TraceScene {
        meshes: vec![shared],
        instances: vec![
            instance(0, 0, [1.; 3], [-2., 0., 0.]),
            instance(0, 0, [1.; 3], [2., 0., 0.]),
        ],
        materials: vec![TraceMaterial {
            base_color: [1.; 4],
            double_sided: true,
            alpha_blend: true,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn repack_permuted_records(scene: &mut PreparedScene) {
    let record_count = scene.records.len();
    scene.records.clear();
    for (kind, values) in [
        bytemuck::cast_slice::<GpuBvhNode, [u32; 4]>(&scene.nodes),
        bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&scene.instances),
        bytemuck::cast_slice::<GpuMaterial, [u32; 4]>(&scene.materials),
        bytemuck::cast_slice::<GpuLight, [u32; 4]>(&scene.lights),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(scene.records.len(), scene.record_offsets[kind] as usize);
        scene.records.extend_from_slice(values);
    }
    assert_eq!(scene.records.len(), record_count);
}

#[derive(Debug, PartialEq, Eq)]
struct SourceAlphaSignature {
    closest_identity: [u32; 3], // hit kind, source instance, source triangle
    closest_distance_bary_bits: [u32; 3],
    shadow: u32,
    blas_identity: [u32; 3],
    blas_distance_bary_bits: [u32; 3],
}

fn source_triangle_ordinal(scene: &PreparedScene, triangle: u32) -> u32 {
    let value = scene.triangles[triangle as usize].normals[0][3];
    let ordinal = value as u32;
    assert!(value.is_finite() && value == ordinal as f32 && ordinal < 4);
    ordinal
}

fn source_alpha_signature(
    scene: &PreparedScene,
    result: &[[u32; 4]; RESULT_ROWS],
) -> SourceAlphaSignature {
    let closest_identity = if result[0][0] == 1 {
        [
            1,
            result[0][3],
            source_triangle_ordinal(scene, result[0][1]),
        ]
    } else {
        [0, u32::MAX, u32::MAX]
    };
    let blas_identity = if result[4][2] == 1 {
        [
            1,
            result[6][2],
            source_triangle_ordinal(scene, result[6][0]),
        ]
    } else {
        [0, u32::MAX, u32::MAX]
    };
    SourceAlphaSignature {
        closest_identity,
        closest_distance_bary_bits: [result[2][0], result[2][1], result[2][2]],
        shadow: result[4][0],
        blas_identity,
        blas_distance_bary_bits: [result[5][0], result[5][1], result[5][2]],
    }
}

#[test]
#[ignore = "Explicit serial GPU before/after regression for stable source Alpha identity"]
fn blend_source_identity_survives_triangle_and_instance_payload_permutations() {
    let source = source_alpha_identity_fixture();
    let original = prepare(&source).unwrap();
    assert_eq!(original.triangles.len(), 4);
    assert_eq!(original.instances.len(), 2);
    let blas_root = original.instances[0].meta[0];
    assert!(
        original
            .instances
            .iter()
            .all(|inst| inst.meta[0] == blas_root)
    );
    assert_eq!(original.nodes[blas_root as usize].links, [0, 0, 0, 4]);
    assert_eq!(
        original.nodes[original.tlas_root as usize].links,
        [0, 0, 0, 2]
    );
    for (ordinal, triangle) in original.triangles.iter().enumerate() {
        assert_eq!(
            triangle.normals[0][3], ordinal as f32,
            "CPU source-ordinal preparation must be present for the hash before/after comparison"
        );
    }

    let mut permuted = original.clone();
    let triangle_order = [2usize, 0, 3, 1];
    for (destination, source) in triangle_order.into_iter().enumerate() {
        permuted.triangles[destination] = original.triangles[source];
    }
    permuted.instances.swap(0, 1);
    // Single-leaf ranges still contain exactly the same payload sets. Do not
    // rebuild/fix nodes: only packed instance records need to follow the swap.
    repack_permuted_records(&mut permuted);
    assert_eq!(
        bytemuck::cast_slice::<GpuBvhNode, u8>(&original.nodes),
        bytemuck::cast_slice::<GpuBvhNode, u8>(&permuted.nodes)
    );
    assert_eq!(original.record_offsets, permuted.record_offsets);
    assert_eq!(original.tlas_root, permuted.tlas_root);

    let mut probes = vec![];
    for seed_index in 0..512u32 {
        let seed = 0x1020_3040 ^ seed_index.wrapping_mul(0x9e37_79b9);
        for source_id in 0..2u32 {
            let x = if source_id == 0 { -2. } else { 2. };
            let original_instance = original
                .instances
                .iter()
                .position(|instance| instance.meta[3] == source_id)
                .unwrap() as u32;
            for (label, world_origin, direction) in [
                ("center front", [x, 0., 3.], [0., 0., -1.]),
                ("offset front", [x + 0.125, -0.125, 3.], [0., 0., -1.]),
                ("center back", [x, 0., -3.], [0., 0., 1.]),
            ] {
                probes.push(Probe {
                    origin: std::array::from_fn(|axis| {
                        (world_origin[axis] as f64 - original.origin[axis]) as f32
                    }),
                    direction,
                    maximum: 10.,
                    instance: original_instance,
                    seed,
                    primary: seed_index % 2 == 0,
                    label: format!("source instance {source_id}, seed {seed_index}, {label}"),
                });
            }
        }
    }
    assert_eq!(probes.len(), 3072);
    let permuted_probes: Vec<_> = probes
        .iter()
        .cloned()
        .map(|mut probe| {
            let source_id = original.instances[probe.instance as usize].meta[3];
            probe.instance = permuted
                .instances
                .iter()
                .position(|instance| instance.meta[3] == source_id)
                .unwrap() as u32;
            probe
        })
        .collect();
    let harness = Harness::new();
    let errors = harness
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let before = harness.run(&source, &original, &probes);
    let after = harness.run(&source, &permuted, &permuted_probes);
    // Both layouts must independently match brute force first. Therefore a
    // later failure is an identity invariant, not a broken fixture or leaf range.
    let before_counts = check_results(&original, &probes, &before);
    let after_counts = check_results(&permuted, &permuted_probes, &after);
    assert!(before_counts[0] > 100 && before_counts[1] > 10 && before_counts[2] == 0);
    assert!(after_counts[0] > 100 && after_counts[1] > 10 && after_counts[2] == 0);
    assert!(pollster::block_on(errors.pop()).is_none());

    let mut differences = vec![];
    let mut source_hits = [[0usize; 4]; 2];
    for (index, (before, after)) in before.iter().zip(&after).enumerate() {
        let a = source_alpha_signature(&original, before);
        let b = source_alpha_signature(&permuted, after);
        if a.closest_identity[0] == 1 {
            source_hits[a.closest_identity[1] as usize][a.closest_identity[2] as usize] += 1;
        }
        if a != b {
            differences.push(index);
            if differences.len() <= 8 {
                eprintln!(
                    "source identity mismatch {}: before={a:?}, permuted={b:?}",
                    probes[index].label
                );
            }
        }
    }
    assert!(
        source_hits.iter().flatten().all(|hits| *hits > 0),
        "all source instances/triangles must be exercised: {source_hits:?}"
    );
    eprintln!(
        "stable source Alpha identity: {} probes, source hits={source_hits:?}, differing closest/shadow/BLAS signatures={}",
        probes.len(),
        differences.len()
    );
    assert!(
        differences.is_empty(),
        "payload permutation changed {} of {} fixed-ray/source-identity signatures; prepared-array indices must not seed Blend Alpha",
        differences.len(),
        probes.len()
    );
}
