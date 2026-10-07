//! CPU-only refit invariants. No device, queue, shader execution or renderer Host.
use super::super::*;
use cell_3d::asset::DecodedPrimitive;
use std::{cell::Cell, collections::BTreeMap, mem::size_of};

fn mesh(name: &str, vertical: bool, faces: usize) -> TraceMesh {
    let mut positions = vec![];
    let mut colors = vec![];
    for raw in 0..faces {
        let x = ((raw * 5) % faces) as f32 - 2.;
        let tri = if raw == 2 && faces > 4 {
            [[x, 0., 0.]; 3] // Keep a filtered raw-ordinal gap.
        } else if vertical {
            [[0., x, 0.], [0., x + 0.5, 0.], [0., x, 0.75]]
        } else {
            [[x, 0., 0.], [x + 0.5, 0., 0.], [x, 0.75, 0.]]
        };
        positions.extend(tri);
        colors.extend([[raw as f32 / 10., 0.25, 0.5, 1.]; 3]);
    }
    TraceMesh {
        name: name.into(),
        geometry: DecodedPrimitive {
            indices: (0..positions.len() as u32).collect(),
            positions,
            normals: None,
            tangents: None,
            texcoords: vec![],
            colors: Some(colors),
            joints: None,
            weights: None,
        },
    }
}
fn source() -> TraceScene {
    TraceScene {
        name: "refit shared/source-order fixture".into(),
        meshes: vec![
            mesh("shared horizontal", false, 7),
            mesh("shared vertical", true, 3),
            mesh("unreferenced BLAS", false, 1),
        ],
        instances: (0..12)
            .map(|source| {
                let mut world = IDENTITY;
                world[0][0] = if source % 4 == 0 { -1. } else { 1. };
                world[1][1] = if source % 2 == 0 { 0.5 } else { 1. };
                world[3] = [
                    17. + (((source * 7) % 12) as f64 - 6.) * 4.,
                    -8. + (source % 3) as f64,
                    3. + (source % 2) as f64,
                    1.,
                ];
                TraceInstance {
                    mesh: usize::from(source % 3 == 0),
                    material: source % 4,
                    world,
                }
            })
            .collect(),
        materials: vec![
            TraceMaterial::default(),
            TraceMaterial {
                name: "single-sided emitter".into(),
                emissive: [2., 1., 0.5],
                ..Default::default()
            },
            TraceMaterial {
                name: "double-sided emitter".into(),
                emissive: [2., 1., 0.5],
                double_sided: true,
                ..Default::default()
            },
            TraceMaterial {
                name: "quarter-coverage emitter".into(),
                emissive: [1., 2., 0.5],
                base_color: [0.5, 0.5, 0.5, 0.25],
                alpha_blend: true,
                ..Default::default()
            },
        ],
        lights: vec![
            TraceLight::Point {
                position: [0., 2., 5.],
                intensity: [1., 0.5, 0.25],
                range: None,
            },
            TraceLight::Directional {
                direction: [0., -1., 0.],
                radiance: [0.1, 0.2, 0.3],
            },
            TraceLight::Rectangle {
                corner: [-1., 3., 0.],
                u: [2., 0., 0.],
                v: [0., 0., 1.],
                radiance: [0.25, 0.5, 1.],
            },
            TraceLight::Spot {
                position: [0., 2., 5.],
                direction: [0., -1., 0.],
                intensity: [0.5, 0.25, 1.],
                range: None,
                inner_angle: 0.2,
                outer_angle: 0.6,
            },
        ],
        environment: TraceEnvironment {
            width: 2,
            height: 2,
            pixels: vec![
                [0.125, 0.25, 0.5],
                [0.5, 0.25, 0.125],
                [1., 0.5, 0.25],
                [0.25, 0.5, 1.],
            ],
            intensity: 1.25,
            rotation: 0.5,
        },
        ..Default::default()
    }
}
fn worlds(source: &TraceScene) -> Vec<Matrix4> {
    source
        .instances
        .iter()
        .map(|instance| instance.world)
        .collect()
}
fn changed(source: &TraceScene) -> Vec<Matrix4> {
    worlds(source)
        .into_iter()
        .enumerate()
        .map(|(i, mut world)| {
            world[3][0] += (i as f64 % 4. - 1.5) * 1.25;
            world[3][1] += 0.25;
            world[3][2] -= (i as f64 % 3. + 1.) * 0.125;
            world[0][0] *= if i % 3 == 0 { -1. } else { 1. };
            world[1][1] *= if i % 2 == 0 { 1.5 } else { 0.75 };
            world[2][2] = 2.;
            world[1][0] = 0.25;
            world[0][2] = 0.125;
            world
        })
        .collect()
}
fn bytes<T: Pod>(values: &[T]) -> &[u8] {
    bytemuck::cast_slice(values)
}
fn close(a: f64, b: f64, absolute: f64, relative: f64) {
    assert!(a.is_finite() && b.is_finite());
    assert!(
        (a - b).abs() <= absolute + relative * a.abs().max(b.abs()),
        "{a} != {b}"
    );
}
fn geometry_point(world: Matrix4, p: [f32; 3], origin: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| {
        world[0][r] * p[0] as f64
            + world[1][r] * p[1] as f64
            + world[2][r] * p[2] as f64
            + (world[3][r] - origin[r])
    })
}
fn area(points: [[f64; 3]; 3]) -> f64 {
    let a: [f64; 3] = std::array::from_fn(|i| points[1][i] - points[0][i]);
    let b: [f64; 3] = std::array::from_fn(|i| points[2][i] - points[0][i]);
    let cross = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    0.5 * cross.iter().map(|v| v * v).sum::<f64>().sqrt()
}
fn raw_triangle(source: &TraceScene, source_instance: usize, raw: usize) -> [[f32; 3]; 3] {
    let geometry = &source.meshes[source.instances[source_instance].mesh].geometry;
    let ix = &geometry.indices[raw * 3..raw * 3 + 3];
    [
        geometry.positions[ix[0] as usize],
        geometry.positions[ix[1] as usize],
        geometry.positions[ix[2] as usize],
    ]
}
fn stats(scene: &PreparedScene) -> (usize, usize, u32, usize, usize, usize, usize) {
    let s = scene.bvh_statistics;
    (
        s.nodes,
        s.leaves,
        s.maximum_depth,
        s.sah_splits,
        s.median_fallbacks,
        s.median_fallback_items,
        s.median_sorted_items,
    )
}
fn same_scene(a: &PreparedScene, b: &PreparedScene) {
    assert_eq!(a.render_input_digest(), b.render_input_digest());
    assert_eq!(bytes(&a.triangles), bytes(&b.triangles));
    assert_eq!(bytes(&a.nodes), bytes(&b.nodes));
    assert_eq!(bytes(&a.instances), bytes(&b.instances));
    assert_eq!(bytes(&a.materials), bytes(&b.materials));
    assert_eq!(bytes(&a.lights), bytes(&b.lights));
    assert_eq!(bytes(&a.records), bytes(&b.records));
    assert_eq!(bytes(&a.texels), bytes(&b.texels));
    assert_eq!(a.instance_local_bounds.len(), b.instance_local_bounds.len());
    for (a, b) in a.instance_local_bounds.iter().zip(&b.instance_local_bounds) {
        assert_eq!(a.min.map(f32::to_bits), b.min.map(f32::to_bits));
        assert_eq!(a.max.map(f32::to_bits), b.max.map(f32::to_bits));
    }
    assert_eq!(
        a.environment_integral.to_bits(),
        b.environment_integral.to_bits()
    );
    assert_eq!(a.origin.map(f64::to_bits), b.origin.map(f64::to_bits));
    assert_eq!(a.default_camera, b.default_camera);
    assert_eq!(
        a.bounds_min.map(f32::to_bits),
        b.bounds_min.map(f32::to_bits)
    );
    assert_eq!(
        a.bounds_max.map(f32::to_bits),
        b.bounds_max.map(f32::to_bits)
    );
    assert_eq!(
        a.light_power.map(f32::to_bits),
        b.light_power.map(f32::to_bits)
    );
    assert_eq!(a.record_offsets, b.record_offsets);
    assert_eq!(a.tlas_root, b.tlas_root);
    assert_eq!(a.name, b.name);
    assert_eq!(a.diagnostics, b.diagnostics);
    assert_eq!(stats(a), stats(b));
}
fn allocations(scene: &PreparedScene) -> [(usize, usize); 8] {
    [
        (
            scene.triangles.as_ptr() as usize,
            scene.triangles.capacity(),
        ),
        (scene.nodes.as_ptr() as usize, scene.nodes.capacity()),
        (
            scene.instances.as_ptr() as usize,
            scene.instances.capacity(),
        ),
        (
            scene.instance_local_bounds.as_ptr() as usize,
            scene.instance_local_bounds.capacity(),
        ),
        (
            scene.materials.as_ptr() as usize,
            scene.materials.capacity(),
        ),
        (scene.lights.as_ptr() as usize, scene.lights.capacity()),
        (scene.records.as_ptr() as usize, scene.records.capacity()),
        (scene.texels.as_ptr() as usize, scene.texels.capacity()),
    ]
}
fn packed_consistent(scene: &PreparedScene) {
    for (kind, packed) in [
        bytemuck::cast_slice::<GpuBvhNode, [u32; 4]>(&scene.nodes),
        bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&scene.instances),
        bytemuck::cast_slice::<GpuMaterial, [u32; 4]>(&scene.materials),
        bytemuck::cast_slice::<GpuLight, [u32; 4]>(&scene.lights),
    ]
    .into_iter()
    .enumerate()
    {
        let start = scene.record_offsets[kind] as usize;
        assert_eq!(&scene.records[start..start + packed.len()], packed);
    }
}
fn cover_and_transforms(scene: &PreparedScene, input: &TraceScene, worlds: &[Matrix4]) {
    let mut visited = vec![false; scene.nodes.len()];
    let mut instances = vec![0u8; scene.instances.len()];
    let mut stack = vec![scene.tlas_root as usize];
    let mut minimum = [f64::INFINITY; 3];
    let mut maximum = [f64::NEG_INFINITY; 3];
    while let Some(index) = stack.pop() {
        assert!(index >= scene.tlas_root as usize && index < scene.nodes.len());
        assert!(
            !std::mem::replace(&mut visited[index], true),
            "cyclic/duplicated TLAS node"
        );
        let node = &scene.nodes[index];
        if node.links[3] == 0 {
            for child in &node.links[..2] {
                let child = *child as usize;
                assert!(child > index && child < scene.nodes.len());
                for axis in 0..3 {
                    // Both parent and child have their own conservative epsilon.
                    assert!(node.min[axis] <= scene.nodes[child].min[axis] + 1e-4);
                    assert!(node.max[axis] >= scene.nodes[child].max[axis] - 1e-4);
                }
                stack.push(child);
            }
        } else {
            let first = node.links[2] as usize;
            let end = first + node.links[3] as usize;
            assert!(node.links[3] <= 4 && end <= scene.instances.len());
            for physical in first..end {
                instances[physical] += 1;
                let instance = &scene.instances[physical];
                let source = instance.meta[3] as usize;
                let matrix = worlds[source];
                for row in 0..3 {
                    for column in 0..3 {
                        assert_eq!(
                            instance.world[row][column].to_bits(),
                            (matrix[column][row] as f32).to_bits()
                        );
                        let product = (0..3)
                            .map(|k| {
                                instance.inverse[row][k] as f64 * instance.world[k][column] as f64
                            })
                            .sum::<f64>();
                        close(product, if row == column { 1. } else { 0. }, 1e-6, 1e-6);
                        assert_eq!(
                            instance.normal[row][column].to_bits(),
                            instance.inverse[column][row].to_bits()
                        );
                    }
                    assert_eq!(
                        instance.world[row][3].to_bits(),
                        ((matrix[3][row] - scene.origin[row]) as f32).to_bits()
                    );
                    let translation = (0..3)
                        .map(|k| instance.inverse[row][k] as f64 * instance.world[k][3] as f64)
                        .sum::<f64>()
                        + instance.inverse[row][3] as f64;
                    close(translation, 0., 1e-4, 0.);
                }
                let determinant = matrix[0][0]
                    * (matrix[1][1] * matrix[2][2] - matrix[2][1] * matrix[1][2])
                    - matrix[1][0] * (matrix[0][1] * matrix[2][2] - matrix[2][1] * matrix[0][2])
                    + matrix[2][0] * (matrix[0][1] * matrix[1][2] - matrix[1][1] * matrix[0][2]);
                assert_eq!(instance.meta[2], u32::from(determinant < 0.));
                let geometry = &input.meshes[input.instances[source].mesh].geometry;
                let mut local_min = [f32::INFINITY; 3];
                let mut local_max = [f32::NEG_INFINITY; 3];
                for raw in 0..geometry.indices.len() / 3 {
                    let local = raw_triangle(input, source, raw);
                    if area(local.map(|p| p.map(f64::from))) == 0. {
                        continue;
                    }
                    for p in local {
                        for axis in 0..3 {
                            local_min[axis] = local_min[axis].min(p[axis]);
                            local_max[axis] = local_max[axis].max(p[axis]);
                        }
                        let p = geometry_point(matrix, p, scene.origin);
                        for axis in 0..3 {
                            assert!(
                                node.min[axis] as f64 <= p[axis]
                                    && node.max[axis] as f64 >= p[axis],
                                "leaf {index} misses source {source}: {p:?}"
                            );
                        }
                    }
                }
                // The contract transforms the unexpanded local geometry AABB,
                // which can be more conservative than transformed vertices.
                for corner in 0..8 {
                    let p = std::array::from_fn(|axis| {
                        if corner & (1 << axis) == 0 {
                            local_min[axis]
                        } else {
                            local_max[axis]
                        }
                    });
                    let p = geometry_point(matrix, p, scene.origin);
                    for axis in 0..3 {
                        assert!(
                            node.min[axis] as f64 <= p[axis] && node.max[axis] as f64 >= p[axis]
                        );
                        minimum[axis] = minimum[axis].min(p[axis]);
                        maximum[axis] = maximum[axis].max(p[axis]);
                    }
                }
            }
        }
    }
    assert!(visited[scene.tlas_root as usize..].iter().all(|v| *v));
    assert!(instances.iter().all(|v| *v == 1));
    for axis in 0..3 {
        close(scene.bounds_min[axis] as f64, minimum[axis], 1e-5, 1e-6);
        close(scene.bounds_max[axis] as f64, maximum[axis], 1e-5, 1e-6);
    }
}
fn light_key(scene: &PreparedScene, index: usize) -> (u32, usize, usize) {
    let light = scene.lights[index];
    if light.meta[0] == 4 {
        (
            4,
            scene.instances[light.meta[1] as usize].meta[3] as usize,
            scene.triangles[light.meta[2] as usize].normals[0][3] as usize,
        )
    } else {
        (light.meta[0], index, usize::MAX)
    }
}
fn masses(scene: &PreparedScene) -> BTreeMap<(u32, usize, usize), f64> {
    let mut prior = 0f32;
    scene
        .lights
        .iter()
        .enumerate()
        .map(|(index, light)| {
            let cdf = f32::from_bits(light.meta[3]);
            assert!(cdf > prior && cdf <= 1.);
            let mass = (cdf - prior) as f64;
            prior = cdf;
            (light_key(scene, index), mass)
        })
        .collect()
}
fn luminance(rgb: [f32; 3]) -> f64 {
    rgb[0] as f64 * 0.2126 + rgb[1] as f64 * 0.7152 + rgb[2] as f64 * 0.0722
}
fn proposals_match_oracles(scene: &PreparedScene, input: &TraceScene, worlds: &[Matrix4]) {
    let actual = masses(scene);
    assert_eq!(f32::from_bits(scene.lights.last().unwrap().meta[3]), 1.);
    let projected = std::f64::consts::PI
        * (0..3)
            .map(|axis| {
                ((scene.bounds_max[axis] as f64 - scene.bounds_min[axis] as f64) * 0.5).powi(2)
            })
            .sum::<f64>();
    let mut weights = vec![];
    for (index, light) in scene.lights.iter().enumerate() {
        let pi = std::f64::consts::PI;
        let weight = match light.meta[0] {
            0 => 4. * pi * luminance([light.emission[0], light.emission[1], light.emission[2]]),
            1 => projected * luminance([light.emission[0], light.emission[1], light.emission[2]]),
            2 => {
                2. * pi
                    * ((1. - light.p1[3] as f64) + (light.p1[3] as f64 - light.p2[3] as f64) / 3.)
                    * luminance([light.emission[0], light.emission[1], light.emission[2]])
            }
            3 => {
                pi * light.emission[3] as f64
                    * luminance([light.emission[0], light.emission[1], light.emission[2]])
            }
            4 => {
                let (_, source, raw) = light_key(scene, index);
                let points = raw_triangle(input, source, raw)
                    .map(|p| geometry_point(worlds[source], p, scene.origin));
                for (actual, expected) in [light.p0, light.p1, light.p2].iter().zip(points) {
                    for axis in 0..3 {
                        close(actual[axis] as f64, expected[axis], 1e-5, 1e-6);
                    }
                }
                let expected_area = area(points);
                close(light.emission[3] as f64, expected_area, 1e-6, 2e-6);
                let material = &input.materials[input.instances[source].material];
                let coverage = if material.alpha_blend {
                    material.base_color[3] as f64
                } else {
                    1.
                };
                pi * expected_area
                    * luminance(material.emissive)
                    * coverage
                    * if material.double_sided { 2. } else { 1. }
            }
            _ => panic!("unexpected light"),
        };
        weights.push(weight);
    }
    let total: f64 = weights.iter().sum();
    for (i, weight) in weights.iter().enumerate() {
        close(
            actual[&light_key(scene, i)],
            0.95 * weight / total + 0.05 / weights.len() as f64,
            1e-6,
            1e-5,
        );
    }
    let integral = input
        .environment
        .pixels
        .iter()
        .enumerate()
        .map(|(i, pixel)| {
            let row = i / input.environment.width as usize;
            let omega = ((std::f64::consts::PI * row as f64 / input.environment.height as f64)
                .cos()
                - (std::f64::consts::PI * (row + 1) as f64 / input.environment.height as f64)
                    .cos())
                * std::f64::consts::TAU
                / input.environment.width as f64;
            luminance(*pixel) * omega
        })
        .sum::<f64>();
    close(scene.environment_integral, integral, 1e-12, 1e-12);
    let env = integral * input.environment.intensity as f64 * projected;
    close(scene.light_power[0] as f64, env / (env + total), 1e-6, 1e-6);
    close(
        scene.light_power[1] as f64,
        total / (env + total),
        1e-6,
        1e-6,
    );
}

#[test]
fn refit_noop_preserves_every_gpu_input_and_reports_zero_work() {
    let input = source();
    let mut prepared = prepare(&input).unwrap();
    let original = prepared.clone();
    let allocation = allocations(&prepared);
    let estimate = prepared.estimate_instance_refit().unwrap();
    assert_eq!(
        estimate.retained_bytes,
        prepared.retained_cpu_bytes().unwrap()
    );
    assert!(estimate.scratch_bytes > 0);
    assert_eq!(
        estimate.managed_peak_bytes,
        estimate.retained_bytes + estimate.scratch_bytes
    );
    let outcome = prepared
        .refit_instances_with_cancel(&worlds(&input), estimate.managed_peak_bytes, &|| false)
        .unwrap();
    assert_eq!(
        (
            outcome.changed_instances,
            outcome.refitted_nodes,
            outcome.updated_emitters
        ),
        (0, 0, 0)
    );
    assert_eq!(outcome.estimate, estimate);
    same_scene(&prepared, &original);
    assert_eq!(allocations(&prepared), allocation);
    packed_consistent(&prepared);
}

#[test]
fn refit_source_order_shared_blas_reflections_and_packed_records_stay_coherent() {
    let input = source();
    let mut prepared = prepare(&input).unwrap();
    let original = prepared.clone();
    assert_eq!(prepared.blas_count(), 2);
    assert!(
        prepared
            .instances
            .iter()
            .enumerate()
            .any(|(i, v)| i != v.meta[3] as usize)
    );
    assert!(prepared.triangles.iter().any(|tri| tri.normals[0][3] > 2.));
    let allocation = allocations(&prepared);
    let changed = changed(&input);
    let estimate = prepared.estimate_instance_refit().unwrap();
    let outcome = prepared
        .refit_instances_with_cancel(&changed, estimate.managed_peak_bytes, &|| false)
        .unwrap();
    assert_eq!(outcome.changed_instances, input.instances.len());
    assert_eq!(
        outcome.refitted_nodes,
        prepared.nodes.len() - prepared.tlas_root as usize
    );
    assert_eq!(
        outcome.updated_emitters,
        prepared.lights.iter().filter(|v| v.meta[0] == 4).count()
    );
    assert_eq!(outcome.estimate, estimate);
    assert_eq!(allocations(&prepared), allocation);
    assert_ne!(
        prepared.render_input_digest(),
        original.render_input_digest()
    );
    assert_eq!(bytes(&prepared.triangles), bytes(&original.triangles));
    assert_eq!(
        bytes(&prepared.nodes[..prepared.tlas_root as usize]),
        bytes(&original.nodes[..original.tlas_root as usize])
    );
    assert_eq!(bytes(&prepared.materials), bytes(&original.materials));
    assert_eq!(bytes(&prepared.texels), bytes(&original.texels));
    assert_eq!(prepared.record_offsets, original.record_offsets);
    assert_eq!(prepared.origin, original.origin);
    assert_eq!(prepared.default_camera, original.default_camera);
    assert_eq!(stats(&prepared), stats(&original));
    for (old, new) in original.nodes.iter().zip(&prepared.nodes) {
        assert_eq!(old.links, new.links);
    }
    for (old, new) in original.instances.iter().zip(&prepared.instances) {
        assert_eq!(
            [old.meta[0], old.meta[1], old.meta[3]],
            [new.meta[0], new.meta[1], new.meta[3]]
        );
    }
    for (old, new) in original.lights.iter().zip(&prepared.lights) {
        assert_eq!(&old.meta[..3], &new.meta[..3]);
    }
    packed_consistent(&prepared);
    cover_and_transforms(&prepared, &input, &changed);
    proposals_match_oracles(&prepared, &input, &changed);
}

#[test]
fn refit_emitter_geometry_and_source_keyed_cdf_match_fresh_prepare() {
    let input = source();
    let transforms = changed(&input);
    let mut refitted = prepare(&input).unwrap();
    let estimate = refitted.estimate_instance_refit().unwrap();
    refitted
        .refit_instances_with_cancel(&transforms, estimate.managed_peak_bytes, &|| false)
        .unwrap();
    let mut rebuilt_input = input.clone();
    for (instance, world) in rebuilt_input.instances.iter_mut().zip(&transforms) {
        instance.world = *world;
    }
    let rebuilt = prepare(&rebuilt_input).unwrap();
    assert_eq!(bytes(&refitted.triangles), bytes(&rebuilt.triangles));
    proposals_match_oracles(&refitted, &input, &transforms);
    proposals_match_oracles(&rebuilt, &input, &transforms);
    let a = masses(&refitted);
    let b = masses(&rebuilt);
    assert_eq!(a.len(), b.len());
    for (key, value) in &a {
        close(*value, b[key], 1e-6, 1e-5);
    }
    for (a, b) in refitted.light_power.iter().zip(rebuilt.light_power) {
        close(*a as f64, b as f64, 1e-6, 1e-5);
    }
    // Rebuilding may choose a different origin, TLAS ordering and emitter order;
    // comparing raw records/digests here would assert a nonexistent contract.
    let rebuilt_lights = rebuilt
        .lights
        .iter()
        .enumerate()
        .map(|(i, light)| (light_key(&rebuilt, i), light))
        .collect::<BTreeMap<_, _>>();
    for (i, light) in refitted
        .lights
        .iter()
        .enumerate()
        .filter(|(_, light)| light.meta[0] == 4)
    {
        let fresh = rebuilt_lights[&light_key(&refitted, i)];
        close(
            light.emission[3] as f64,
            fresh.emission[3] as f64,
            1e-6,
            1e-5,
        );
        for (a, b) in [light.p0, light.p1, light.p2]
            .iter()
            .zip([fresh.p0, fresh.p1, fresh.p2])
        {
            for axis in 0..3 {
                close(
                    a[axis] as f64,
                    (b[axis] as f64 + rebuilt.origin[axis]) - refitted.origin[axis],
                    1e-5,
                    1e-6,
                );
            }
        }
    }
}

#[test]
fn refit_multiple_rounds_do_not_accumulate_tlas_padding_or_change_input_ids() {
    let input = source();
    let a = worlds(&input);
    let b = changed(&input);
    let mut prepared = prepare(&input).unwrap();
    let budget = prepared
        .estimate_instance_refit()
        .unwrap()
        .managed_peak_bytes;
    prepared
        .refit_instances_with_cancel(&b, budget, &|| false)
        .unwrap();
    let expected = prepared.clone();
    for _ in 0..8 {
        prepared
            .refit_instances_with_cancel(&a, budget, &|| false)
            .unwrap();
        prepared
            .refit_instances_with_cancel(&b, budget, &|| false)
            .unwrap();
        same_scene(&prepared, &expected);
        cover_and_transforms(&prepared, &input, &b);
    }
}

#[test]
fn refit_peak_one_byte_short_and_invalid_inputs_leave_snapshot_atomic() {
    let input = source();
    let base = prepare(&input).unwrap();
    let valid = changed(&input);
    let mut tested = base.clone();
    let prior = tested.clone();
    let allocation = allocations(&tested);
    let estimate = tested.estimate_instance_refit().unwrap();
    assert!(
        tested
            .refit_instances_with_cancel(&valid, estimate.managed_peak_bytes - 1, &|| false)
            .is_err()
    );
    same_scene(&tested, &prior);
    assert_eq!(allocations(&tested), allocation);
    tested
        .refit_instances_with_cancel(&valid, estimate.managed_peak_bytes, &|| false)
        .unwrap();
    let mut invalid = vec![valid[..valid.len() - 1].to_vec(), {
        let mut v = valid.clone();
        v.push(IDENTITY);
        v
    }];
    for (row, column, value) in [
        (0, 0, f64::NAN),
        (1, 1, f64::INFINITY),
        (0, 3, 0.25),
        (3, 3, 0.5),
        (0, 0, 0.),
        (0, 0, 1e-30),
        (2, 2, 1e100),
    ] {
        let mut v = worlds(&input);
        v[0][row][column] = value;
        invalid.push(v);
    }
    let mut far = worlds(&input);
    for matrix in &mut far {
        matrix[3][0] += 1e9;
    }
    invalid.push(far);
    let mut wide = worlds(&input);
    // Source instance 0 uses the vertical mesh: local X is identically zero.
    // Expand its nonzero Y extent, not the harmless zero-thickness X axis.
    wide[0][1][1] = 1e8;
    invalid.push(wide);
    for (case, worlds) in invalid.into_iter().enumerate() {
        let mut candidate = base.clone();
        let before = candidate.clone();
        let allocation = allocations(&candidate);
        let budget = candidate
            .estimate_instance_refit()
            .unwrap()
            .managed_peak_bytes;
        assert!(
            candidate
                .refit_instances_with_cancel(&worlds, budget, &|| false)
                .is_err(),
            "invalid case {case} accepted"
        );
        same_scene(&candidate, &before);
        assert_eq!(allocations(&candidate), allocation);
    }
}

#[test]
fn refit_large_scale_on_zero_extent_axis_remains_legal() {
    let input = source();
    assert_eq!(input.instances[0].mesh, 1);
    assert!(
        input.meshes[1]
            .geometry
            .positions
            .iter()
            .all(|p| p[0] == 0.)
    );
    let mut prepared = prepare(&input).unwrap();
    let original = prepared.clone();
    let mut transforms = worlds(&input);
    transforms[0][0][0] = -1e8;
    let estimate = prepared.estimate_instance_refit().unwrap();
    let outcome = prepared
        .refit_instances_with_cancel(&transforms, estimate.managed_peak_bytes, &|| false)
        .unwrap();
    assert_eq!(outcome.changed_instances, 1);
    assert_eq!(prepared.bounds_min, original.bounds_min);
    assert_eq!(prepared.bounds_max, original.bounds_max);
    cover_and_transforms(&prepared, &input, &transforms);
    packed_consistent(&prepared);
}

#[test]
fn refit_cancel_at_every_observed_checkpoint_leaves_original_graph_intact() {
    let input = source();
    let baseline = prepare(&input).unwrap();
    let worlds = changed(&input);
    let mut success = baseline.clone();
    let checks = Cell::new(0usize);
    let budget = success
        .estimate_instance_refit()
        .unwrap()
        .managed_peak_bytes;
    success
        .refit_instances_with_cancel(&worlds, budget, &|| {
            checks.set(checks.get() + 1);
            false
        })
        .unwrap();
    let total = checks.get();
    assert!(total > input.instances.len() + success.lights.len());
    assert!(
        total < 10_000,
        "fixture unexpectedly too large for every-checkpoint atomicity sweep"
    );
    for stop in 0..total {
        let mut prepared = baseline.clone();
        let before = prepared.clone();
        let allocation = allocations(&prepared);
        let seen = Cell::new(0usize);
        let budget = prepared
            .estimate_instance_refit()
            .unwrap()
            .managed_peak_bytes;
        let error = prepared
            .refit_instances_with_cancel(&worlds, budget, &|| {
                let current = seen.get();
                seen.set(current + 1);
                current >= stop
            })
            .unwrap_err();
        assert!(
            error.contains("cancel"),
            "checkpoint {stop}/{total}: {error}"
        );
        same_scene(&prepared, &before);
        assert_eq!(allocations(&prepared), allocation);
    }
    eprintln!(
        "REFIT_CANCEL_CHECKPOINTS {total}; every cancellation preserved typed/packed inputs and CPU metadata"
    );
}

#[test]
fn refit_fixed_large_origin_accepts_small_motion_and_rejects_rebase_requirement() {
    let mut input = source();
    for instance in &mut input.instances {
        instance.world[3][0] += 1e9;
        instance.world[3][1] -= 2e9;
    }
    let mut prepared = prepare(&input).unwrap();
    let origin = prepared.origin;
    let camera = prepared.default_camera;
    let mut moved = worlds(&input);
    for world in &mut moved {
        world[3][0] += 0.125;
        world[3][1] -= 0.25;
    }
    let budget = prepared
        .estimate_instance_refit()
        .unwrap()
        .managed_peak_bytes;
    prepared
        .refit_instances_with_cancel(&moved, budget, &|| false)
        .unwrap();
    assert_eq!(prepared.origin, origin);
    assert_eq!(prepared.default_camera, camera);
    cover_and_transforms(&prepared, &input, &moved);
    packed_consistent(&prepared);
    let before = prepared.clone();
    for world in &mut moved {
        world[3][0] += 1e9;
    }
    assert!(
        prepared
            .refit_instances_with_cancel(&moved, budget, &|| false)
            .is_err()
    );
    same_scene(&prepared, &before);
    assert!(size_of::<Bounds>() > 0); // Original unexpanded bounds remain a CPU-only owner.
}

fn candidate_matches_exclusive(candidate: &InstanceRefitCandidate, exclusive: &PreparedScene) {
    let base = candidate.base_scene();
    assert_eq!(
        bytes(&candidate.nodes),
        bytes(&exclusive.nodes[exclusive.tlas_root as usize..])
    );
    assert_eq!(bytes(&candidate.instances), bytes(&exclusive.instances));
    assert_eq!(bytes(&candidate.lights), bytes(&exclusive.lights));
    assert_eq!(candidate.bounds(), exclusive.bounds());
    assert_eq!(
        candidate.light_power.map(f32::to_bits),
        exclusive.light_power.map(f32::to_bits)
    );
    assert_eq!(
        candidate.dynamic_digest(),
        exclusive.instance_dynamic_digest()
    );
    assert_eq!(
        candidate.nodes.len(),
        base.nodes.len() - base.tlas_root as usize
    );
    assert_eq!(candidate.instances.len(), base.instances.len());
    assert_eq!(candidate.lights.len(), base.lights.len());
}

#[test]
fn refit_candidate_exact_layout_and_exclusive_m46_peak_are_separate() {
    use std::sync::Arc;
    let input = source();
    let base = Arc::new(prepare(&input).unwrap());
    let tlas = base.nodes.len() - base.tlas_root as usize;
    let estimate = base.estimate_instance_refit_candidate().unwrap();
    let payload = tlas * size_of::<GpuBvhNode>()
        + base.instances.len() * size_of::<GpuInstance>()
        + base.lights.len() * size_of::<GpuLight>();
    let scratch =
        (tlas + base.instances.len()) * size_of::<Bounds>() + base.lights.len() * size_of::<f64>();
    assert_eq!(
        estimate.retained_bytes,
        size_of::<InstanceRefitCandidate>() + payload
    );
    assert_eq!(estimate.scratch_bytes, scratch);
    assert_eq!(
        estimate.managed_peak_bytes,
        size_of::<InstanceRefitCandidate>() + payload + scratch
    );
    let legacy = base.estimate_instance_refit().unwrap();
    let m46_scratch = tlas * (size_of::<GpuBvhNode>() + size_of::<Bounds>())
        + base.instances.len() * size_of::<(Bounds, GpuInstance)>()
        + base.lights.len() * (size_of::<GpuLight>() + size_of::<f64>());
    assert_eq!(legacy.scratch_bytes, m46_scratch);
    assert_eq!(legacy.retained_bytes, base.retained_cpu_bytes().unwrap());
    assert_eq!(
        legacy.managed_peak_bytes,
        legacy.retained_bytes + m46_scratch
    );
    assert_eq!(
        estimate.managed_peak_bytes,
        legacy.scratch_bytes + size_of::<InstanceRefitCandidate>()
    );
    let candidate = PreparedScene::prepare_instance_refit(
        &base,
        &changed(&input),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    assert_eq!(
        candidate.retained_cpu_bytes().unwrap(),
        estimate.retained_bytes
    );
    assert_eq!(candidate.nodes.capacity(), candidate.nodes.len());
    assert_eq!(candidate.instances.capacity(), candidate.instances.len());
    assert_eq!(candidate.lights.capacity(), candidate.lights.len());
    assert_eq!(candidate.statistics().estimate, legacy);
    eprintln!(
        "REFIT_CANDIDATE_LAYOUT header={} payload={} scratch={} incremental_peak={} base={}",
        size_of::<InstanceRefitCandidate>(),
        payload,
        scratch,
        estimate.managed_peak_bytes,
        legacy.retained_bytes
    );
}

#[test]
fn refit_candidate_uses_shared_worker_and_never_copies_static_base_payloads() {
    use std::sync::Arc;
    let input = source();
    let base = Arc::new(prepare(&input).unwrap());
    let original = base.as_ref().clone();
    let allocation = allocations(&base);
    let desired = changed(&input);
    let estimate = base.estimate_instance_refit_candidate().unwrap();
    let candidate = PreparedScene::prepare_instance_refit(
        &base,
        &desired,
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    assert!(Arc::ptr_eq(candidate.base_scene(), &base));
    assert_eq!(Arc::strong_count(&base), 2);
    assert_eq!(allocations(candidate.base_scene()), allocation);
    same_scene(&base, &original);
    // The only deep clone in this comparison is the independent test oracle for
    // the old exclusive API. Production candidates retain the original Arc.
    let mut exclusive = base.as_ref().clone();
    let exclusive_peak = exclusive
        .estimate_instance_refit()
        .unwrap()
        .managed_peak_bytes;
    let statistics = exclusive
        .refit_instances_with_cancel(&desired, exclusive_peak, &|| false)
        .unwrap();
    candidate_matches_exclusive(&candidate, &exclusive);
    assert_eq!(
        candidate.statistics().changed_instances,
        statistics.changed_instances
    );
    assert_eq!(
        candidate.statistics().refitted_nodes,
        statistics.refitted_nodes
    );
    assert_eq!(
        candidate.statistics().updated_emitters,
        statistics.updated_emitters
    );
    assert_ne!(candidate.dynamic_digest(), base.instance_dynamic_digest());
    assert_eq!(
        bytes(&candidate.base_scene().triangles),
        bytes(&original.triangles)
    );
    assert_eq!(
        bytes(&candidate.base_scene().nodes[..base.tlas_root as usize]),
        bytes(&original.nodes[..base.tlas_root as usize])
    );
    assert_eq!(
        bytes(&candidate.base_scene().materials),
        bytes(&original.materials)
    );
    assert_eq!(
        bytes(&candidate.base_scene().texels),
        bytes(&original.texels)
    );
    assert_eq!(
        bytes(&candidate.base_scene().records),
        bytes(&original.records)
    );
    let repeated = PreparedScene::prepare_instance_refit(
        &base,
        &desired,
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    assert_eq!(candidate.dynamic_digest(), repeated.dynamic_digest());
    assert_eq!(bytes(&candidate.nodes), bytes(&repeated.nodes));
    assert_eq!(bytes(&candidate.instances), bytes(&repeated.instances));
    assert_eq!(bytes(&candidate.lights), bytes(&repeated.lights));
}

#[test]
fn refit_candidate_noop_contains_exact_base_payload_and_can_return_from_other_state() {
    use std::sync::Arc;
    let input = source();
    let base = Arc::new(prepare(&input).unwrap());
    let estimate = base.estimate_instance_refit_candidate().unwrap();
    let moved = PreparedScene::prepare_instance_refit(
        &base,
        &changed(&input),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    let initial = PreparedScene::prepare_instance_refit(
        &base,
        &worlds(&input),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    candidate_matches_exclusive(&initial, &base);
    let statistics = initial.statistics();
    assert_eq!(
        (
            statistics.changed_instances,
            statistics.refitted_nodes,
            statistics.updated_emitters
        ),
        (0, 0, 0)
    );
    assert_ne!(
        initial.dynamic_digest(),
        moved.dynamic_digest(),
        "zero changes relative to base still replace a different active dynamic state"
    );
    assert!(Arc::ptr_eq(initial.base_scene(), moved.base_scene()));
    let mut sub_quantum = worlds(&input);
    sub_quantum[0][3][0] += 1e-12;
    assert_ne!(sub_quantum[0], input.instances[0].world);
    let quantized = PreparedScene::prepare_instance_refit(
        &base,
        &sub_quantum,
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    assert_eq!(quantized.statistics().changed_instances, 0);
    candidate_matches_exclusive(&quantized, &base);
}

#[test]
fn refit_candidate_arc_owner_outlives_caller_and_digest_does_not_claim_base_identity() {
    use std::sync::Arc;
    let input = source();
    let base = Arc::new(prepare(&input).unwrap());
    let weak = Arc::downgrade(&base);
    let allocation = allocations(&base);
    let estimate = base.estimate_instance_refit_candidate().unwrap();
    let candidate = PreparedScene::prepare_instance_refit(
        &base,
        &worlds(&input),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    let original_full_digest = base.render_input_digest();
    drop(base);
    assert_eq!(weak.strong_count(), 1);
    assert!(weak.upgrade().is_some());
    assert_eq!(allocations(candidate.base_scene()), allocation);
    let mut other_input = input.clone();
    // A nonemitting material's roughness changes the static base but not these
    // dynamic payloads. The candidate must retain its exact, different Arc.
    other_input.materials[0].roughness = 0.875;
    let other_base = Arc::new(prepare(&other_input).unwrap());
    assert_ne!(other_base.render_input_digest(), original_full_digest);
    let other = PreparedScene::prepare_instance_refit(
        &other_base,
        &worlds(&other_input),
        other_base
            .estimate_instance_refit_candidate()
            .unwrap()
            .managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    assert_eq!(candidate.dynamic_digest(), other.dynamic_digest());
    assert!(!Arc::ptr_eq(candidate.base_scene(), other.base_scene()));
    drop(candidate);
    assert!(
        weak.upgrade().is_none(),
        "candidate was the last owner, not a hidden scene cache"
    );
}

#[test]
fn refit_candidate_incremental_global_and_overflow_admission_precede_payload_work() {
    use std::sync::Arc;
    let input = source();
    let base = Arc::new(prepare(&input).unwrap());
    let before = base.as_ref().clone();
    let allocation = allocations(&base);
    let estimate = base.estimate_instance_refit_candidate().unwrap();
    let checks = Cell::new(0);
    let error = PreparedScene::prepare_instance_refit(
        &base,
        &changed(&input),
        estimate.managed_peak_bytes - 1,
        &|| {
            checks.set(checks.get() + 1);
            false
        },
    )
    .unwrap_err();
    assert!(error.contains("budget"));
    assert_eq!(
        checks.get(),
        1,
        "budget rejection precedes transform/payload worker"
    );
    same_scene(&base, &before);
    assert_eq!(allocations(&base), allocation);
    assert_eq!(Arc::strong_count(&base), 1);
    // Exercise exact checked arithmetic without allocating a 512MiB fixture.
    let exact_base = MAX_CPU_BYTES - estimate.managed_peak_bytes;
    super::admit_candidate_peak(exact_base, estimate, estimate.managed_peak_bytes).unwrap();
    assert!(super::admit_candidate_peak(exact_base + 1, estimate, usize::MAX).is_err());
    assert!(
        super::admit_candidate_peak(usize::MAX, estimate, usize::MAX)
            .unwrap_err()
            .contains("overflow")
    );
    let accepted = PreparedScene::prepare_instance_refit(
        &base,
        &changed(&input),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    assert_eq!(
        accepted.retained_cpu_bytes().unwrap(),
        estimate.retained_bytes
    );
}

#[test]
fn refit_candidate_invalid_inputs_and_every_cancel_point_never_mutate_or_retain_base() {
    use std::sync::Arc;
    let input = source();
    let base = Arc::new(prepare(&input).unwrap());
    let before = base.as_ref().clone();
    let allocation = allocations(&base);
    let budget = base
        .estimate_instance_refit_candidate()
        .unwrap()
        .managed_peak_bytes;
    let changed = changed(&input);
    let mut invalid = vec![changed[..changed.len() - 1].to_vec()];
    for value in [0., f64::NAN, f64::INFINITY] {
        let mut matrices = worlds(&input);
        matrices[0][0][0] = value;
        invalid.push(matrices);
    }
    let mut far = worlds(&input);
    for matrix in &mut far {
        matrix[3][0] += 1e9;
    }
    invalid.push(far);
    for matrices in invalid {
        assert!(
            PreparedScene::prepare_instance_refit(&base, &matrices, budget, &|| false).is_err()
        );
        same_scene(&base, &before);
        assert_eq!(Arc::strong_count(&base), 1);
    }
    for (label, matrices) in [("changed", changed), ("no-op", worlds(&input))] {
        let calls = Cell::new(0usize);
        let candidate = PreparedScene::prepare_instance_refit(&base, &matrices, budget, &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap();
        let total = calls.get();
        drop(candidate);
        assert!(total > input.instances.len() && total < 10_000);
        for stop in 0..total {
            let seen = Cell::new(0usize);
            let error = PreparedScene::prepare_instance_refit(&base, &matrices, budget, &|| {
                let index = seen.get();
                seen.set(index + 1);
                index >= stop
            })
            .unwrap_err();
            assert!(
                error.contains("cancel"),
                "{label} checkpoint {stop}/{total}: {error}"
            );
            same_scene(&base, &before);
            assert_eq!(allocations(&base), allocation);
            assert_eq!(
                Arc::strong_count(&base),
                1,
                "failed candidates retain no base owner"
            );
        }
        eprintln!("REFIT_CANDIDATE_CANCEL {label}: {total} exact checked checkpoints");
    }
}
