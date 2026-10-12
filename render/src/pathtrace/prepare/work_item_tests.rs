//! CPU regressions for sorting 28-byte (Bounds, raw ordinal) work items, then
//! filling the unchanged GPU payload. No GPU or source mutation is involved.
use super::*;
use bytemuck::Zeroable;
use cell_3d::asset::DecodedPrimitive;
use std::{cell::Cell, mem::size_of};

fn fixture() -> TraceScene {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut tangents = Vec::new();
    let mut colors = Vec::new();
    let mut texcoords = vec![Vec::new(); 4];
    for ordinal in 0..17 {
        let x = ((ordinal * 11) % 17) as f32;
        let p = if [3, 9].contains(&ordinal) {
            [[x, 0., 0.]; 3]
        } else {
            [
                [x, 0., ordinal as f32 * 0.01],
                [x + 0.3, 0., 0.],
                [x, 0.6, 0.1],
            ]
        };
        for (corner, p) in p.into_iter().enumerate() {
            let value = (ordinal * 3 + corner) as f32;
            positions.push(p);
            normals.push([0.2 + value * 0.01, 0.4, 0.8]);
            tangents.push([
                1.,
                value * 0.001,
                0.,
                if corner % 2 == 0 { 1. } else { -1. },
            ]);
            colors.push([
                value / 64.,
                0.2 + corner as f32 * 0.1,
                0.6,
                0.1 + value / 64.,
            ]);
            for (set, uv) in texcoords.iter_mut().enumerate() {
                uv.push([value * 0.03 + set as f32, corner as f32 * 0.2 - set as f32]);
            }
        }
    }
    let geometry = DecodedPrimitive {
        // Nontrivial source indices distinguish raw ordinal from vertex address;
        // rotating each face also makes every packed corner attribute observable.
        indices: (0..17u32)
            .flat_map(|ordinal| {
                std::array::from_fn::<_, 3, _>(|corner| {
                    ordinal * 3 + (corner as u32 + ordinal % 3) % 3
                })
            })
            .collect(),
        positions,
        normals: Some(normals),
        tangents: Some(tangents),
        texcoords,
        colors: Some(colors),
        joints: None,
        weights: None,
    };
    let materials = vec![
        TraceMaterial {
            base_color: [0.1, 0.3, 0.5, 0.8],
            metallic: 0.2,
            roughness: 0.35,
            ..Default::default()
        },
        TraceMaterial {
            base_color: [0.7, 0.2, 0.1, 0.6],
            metallic: 0.8,
            roughness: 0.65,
            emissive: [0.2, 0.3, 0.4],
            alpha_blend: true,
            double_sided: true,
            ..Default::default()
        },
    ];
    TraceScene {
        meshes: vec![TraceMesh {
            name: "all attribute work items".into(),
            geometry,
        }],
        instances: (0..6)
            .map(|source| {
                let mut world = IDENTITY;
                world[3][0] = ((source * 5) % 6) as f64 * 25.;
                world[0][0] = if source == 4 { -1. } else { 1. };
                TraceInstance {
                    mesh: 0,
                    material: source % 2,
                    world,
                }
            })
            .collect(),
        materials,
        lights: vec![TraceLight::Point {
            position: [0., 4., 2.],
            intensity: [1., 2., 3.],
            range: None,
        }],
        ..Default::default()
    }
}

fn face64(p: [[f32; 3]; 3]) -> Option<[f32; 3]> {
    let a: [f64; 3] = std::array::from_fn(|k| p[1][k] as f64 - p[0][k] as f64);
    let b: [f64; 3] = std::array::from_fn(|k| p[2][k] as f64 - p[0][k] as f64);
    let n = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let magnitude = n.iter().map(|x| x.abs()).fold(0f64, f64::max);
    if magnitude == 0. {
        return None;
    }
    let n = n.map(|x| x / magnitude);
    let length = n.iter().map(|x| x * x).sum::<f64>().sqrt();
    Some(n.map(|x| (x / length) as f32))
}
fn normalize32(n: [f32; 3]) -> [f32; 3] {
    let length = n.iter().map(|x| x * x).sum::<f32>().sqrt();
    n.map(|x| x / length)
}

/// Independent source packing reference, retaining the former full-payload
/// tuple only inside this small CPU fixture. The production SAH is deliberately
/// shared: this oracle checks the representation change, not SAH distribution.
fn legacy_payload(g: &DecodedPrimitive) -> (Vec<GpuTriangle>, Vec<GpuBvhNode>) {
    let mut items = Vec::new();
    for (ordinal, ix) in g.indices.chunks_exact(3).enumerate() {
        let p = [
            g.positions[ix[0] as usize],
            g.positions[ix[1] as usize],
            g.positions[ix[2] as usize],
        ];
        let Some(face) = face64(p) else {
            continue;
        };
        let mut triangle = GpuTriangle::zeroed();
        let mut bounds = Bounds::empty();
        for corner in 0..3 {
            let vertex = ix[corner] as usize;
            bounds.add(p[corner]);
            triangle.positions[corner] = [p[corner][0], p[corner][1], p[corner][2], 1.];
            let n = normalize32(g.normals.as_ref().map(|v| v[vertex]).unwrap_or(face));
            triangle.normals[corner] = [n[0], n[1], n[2], 0.];
            triangle.tangents[corner] = g.tangents.as_ref().map(|v| v[vertex]).unwrap_or([0.; 4]);
            triangle.colors[corner] = g.colors.as_ref().map(|v| v[vertex]).unwrap_or([1.; 4]);
            for (set, uv) in g.texcoords.iter().enumerate() {
                let target = if set < 2 {
                    &mut triangle.uv01[corner]
                } else {
                    &mut triangle.uv23[corner]
                };
                target[(set % 2) * 2..(set % 2) * 2 + 2].copy_from_slice(&uv[vertex]);
            }
        }
        triangle.normals[0][3] = ordinal as f32;
        items.push((bounds, triangle));
    }
    let mut nodes = Vec::with_capacity(items.len() * 2 - 1);
    build_bvh_with_stats(
        &mut nodes,
        &mut items,
        0,
        0,
        &|| Ok(()),
        &mut BvhBuildStatistics::default(),
    )
    .unwrap();
    (
        items.into_iter().map(|(_, triangle)| triangle).collect(),
        nodes,
    )
}

fn packed_records(scene: &PreparedScene) -> Vec<[u32; 4]> {
    let mut result = Vec::new();
    for (kind, records) in [
        bytemuck::cast_slice::<GpuBvhNode, [u32; 4]>(&scene.nodes),
        bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&scene.instances),
        bytemuck::cast_slice::<GpuMaterial, [u32; 4]>(&scene.materials),
        bytemuck::cast_slice::<GpuLight, [u32; 4]>(&scene.lights),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(result.len(), scene.record_offsets[kind] as usize);
        result.extend_from_slice(records);
    }
    result
}

#[test]
fn compact_work_items_preserve_every_gpu_payload_byte_and_record_binding() {
    let source = fixture();
    let before = format!("{source:?}");
    let prepared = prepare(&source).unwrap();
    let repeated = prepare(&source).unwrap();
    let (expected, expected_blas) = legacy_payload(&source.meshes[0].geometry);
    assert_eq!(size_of::<GpuTriangle>(), 288);
    assert_eq!(size_of::<(Bounds, u32)>(), 28);
    assert_eq!(
        bytemuck::cast_slice::<GpuTriangle, u8>(&prepared.triangles),
        bytemuck::cast_slice::<GpuTriangle, u8>(&expected)
    );
    assert_eq!(
        bytemuck::cast_slice::<GpuBvhNode, u8>(&prepared.nodes[..expected_blas.len()]),
        bytemuck::cast_slice::<GpuBvhNode, u8>(&expected_blas)
    );
    let mut ordinals: Vec<_> = prepared
        .triangles
        .iter()
        .map(|t| t.normals[0][3] as usize)
        .collect();
    ordinals.sort_unstable();
    assert_eq!(
        ordinals,
        (0..17).filter(|n| ![3, 9].contains(n)).collect::<Vec<_>>()
    );
    assert_eq!(prepared.blas_count(), 1);
    assert_eq!(prepared.instances.len(), source.instances.len());
    for instance in &prepared.instances {
        let original = &source.instances[instance.meta[3] as usize];
        assert_eq!(instance.meta[1], original.material as u32);
        assert_eq!(instance.meta[2], (original.world[0][0] < 0.) as u32);
        assert_eq!(
            instance.world[0][3],
            (original.world[3][0] - prepared.origin[0]) as f32
        );
        assert_eq!(
            prepared.materials[original.material].base_color,
            source.materials[original.material].base_color
        );
    }
    assert_eq!(prepared.lights.len(), 1 + expected.len() * 3);
    for light in &prepared.lights[1..] {
        assert_eq!(light.meta[0], 4);
        let instance = &prepared.instances[light.meta[1] as usize];
        assert_eq!(instance.meta[1], 1);
        assert!(![3., 9.].contains(&prepared.triangles[light.meta[2] as usize].normals[0][3]));
    }
    assert_eq!(prepared.records, packed_records(&prepared));
    assert_eq!(prepared.records, repeated.records);
    assert_eq!(
        prepared.render_input_digest(),
        repeated.render_input_digest()
    );
    assert_eq!(prepared.record_offsets, repeated.record_offsets);
    assert_eq!(format!("{source:?}"), before);
}

#[test]
fn missing_normals_preserve_scaled_f64_faces_for_tiny_nonzero_geometry() {
    let p = [[0., 0., 0.], [2e-30, 0., 1e-30], [0., 3e-30, 1e-30]];
    let expected = face64(p).unwrap();
    let source = TraceScene {
        meshes: vec![TraceMesh {
            name: "f64 face after ordinal sort".into(),
            geometry: DecodedPrimitive {
                positions: p.to_vec(),
                indices: vec![0, 1, 2, 0, 0, 0],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = prepare(&source).unwrap();
    assert_eq!(prepared.triangles.len(), 1);
    let triangle = &prepared.triangles[0];
    assert_eq!(triangle.positions.map(|p| [p[0], p[1], p[2]]), p);
    assert_eq!(triangle.normals[0][3], 0.);
    for n in triangle.normals {
        for axis in 0..3 {
            assert!((n[axis] - expected[axis]).abs() < 2e-6);
        }
    }
    assert_eq!(triangle.tangents, [[0.; 4]; 3]);
    assert_eq!(triangle.colors, [[1.; 4]; 3]);
    assert_eq!(triangle.uv01, [[0.; 4]; 3]);
    assert_eq!(triangle.uv23, [[0.; 4]; 3]);
}

fn pad_degenerate_raw(source: &mut TraceScene, raw: usize) {
    let indices = &mut source.meshes[0].geometry.indices;
    while indices.len() / 3 < raw {
        indices.extend_from_slice(&[0, 0, 0]);
    }
}

#[test]
fn scratch_forecast_tracks_28_byte_raw_items_not_312_byte_payload_tuples() {
    let mut small = fixture();
    pad_degenerate_raw(&mut small, 100);
    let mut large = small.clone();
    pad_degenerate_raw(&mut large, 2100);
    let a = estimate_preparation(&small).unwrap();
    let b = estimate_preparation(&large).unwrap();
    assert_eq!(size_of::<(Bounds, u32)>(), 28);
    assert_eq!(size_of::<(Bounds, GpuTriangle)>(), 312);
    // 100*28 already dominates the six-instance TLAS and one-pixel HDR
    // scratch phases. Everything else, including filtered triangles, is equal.
    assert!(100 * 28 > small.instances.len() * size_of::<(Bounds, GpuInstance)>());
    assert_eq!(a.triangles, b.triangles);
    assert_eq!(a.retained_bytes, b.retained_bytes);
    assert_eq!(b.scratch_bytes - a.scratch_bytes, (2100 - 100) * 28);
    assert_eq!(
        b.managed_peak_bytes - a.managed_peak_bytes,
        (2100 - 100) * 28
    );
    let prepared_a = prepare(&small).unwrap();
    let prepared_b = prepare(&large).unwrap();
    assert_eq!(
        prepared_a.render_input_digest(),
        prepared_b.render_input_digest()
    );
    assert!(prepared_b.retained_cpu_bytes().unwrap() <= b.retained_bytes);
}

#[test]
fn every_prepare_checkpoint_can_cancel_scan_or_late_payload_fill_without_source_mutation() {
    let mut source = fixture();
    source.instances.truncate(1);
    let before = format!("{source:?}");
    let checkpoints = Cell::new(0usize);
    let accepted = prepare_with_cancel(&source, &|| {
        checkpoints.set(checkpoints.get() + 1);
        false
    })
    .unwrap();
    let total = checkpoints.get();
    assert!(total > 10);
    // Sweep every callback of the complete production path. This includes the
    // raw scan and the new post-SAH fill; no fragile hard-coded phase offset or
    // test-only production hook is required to reach its later checkpoints.
    for stop in 1..=total {
        let calls = Cell::new(0usize);
        let result = prepare_with_cancel(&source, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= stop
        });
        assert_eq!(
            result.unwrap_err(),
            "preparation cancelled",
            "checkpoint {stop}/{total}"
        );
    }
    assert_eq!(format!("{source:?}"), before);
    assert_eq!(
        accepted.render_input_digest(),
        prepare(&source).unwrap().render_input_digest()
    );
}

#[test]
fn post_sah_fill_checks_cancellation_after_the_first_1024_payloads() {
    let p = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let count = 1025;
    let source = TraceScene {
        meshes: vec![TraceMesh {
            name: "periodic late payload cancellation".into(),
            geometry: DecodedPrimitive {
                positions: (0..count).flat_map(|_| p).collect(),
                indices: (0..count * 3).map(|i| i as u32).collect(),
                normals: Some(vec![[0., 0., 1.]; count * 3]),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    // Equal centroids retain source order through the production builder. The
    // last face's used zero normal is reached immediately after fill checkpoint
    // 1024. It calibrates that exact checkpoint without a hard-coded global
    // callback number or a hook in production source.
    let mut marker = source.clone();
    marker.meshes[0].geometry.normals.as_mut().unwrap()[1024 * 3] = [0.; 3];
    let calls = Cell::new(0usize);
    let error = prepare_with_cancel(&marker, &|| {
        calls.set(calls.get() + 1);
        false
    })
    .unwrap_err();
    assert!(error.contains("zero vertex normal"));
    let fill_checkpoint = calls.get();
    let before = format!("{source:?}");
    calls.set(0);
    let cancelled = prepare_with_cancel(&source, &|| {
        calls.set(calls.get() + 1);
        calls.get() >= fill_checkpoint
    })
    .unwrap_err();
    assert_eq!(cancelled, "preparation cancelled");
    assert_eq!(calls.get(), fill_checkpoint);
    assert_eq!(format!("{source:?}"), before);
}

#[test]
fn used_zero_normals_reject_but_unused_and_degenerate_zero_normals_keep_existing_rules() {
    let source = fixture();
    let expected = prepare(&source).unwrap().render_input_digest();
    let mut used = source.clone();
    used.meshes[0].geometry.normals.as_mut().unwrap()[0] = [0.; 3];
    assert!(prepare(&used).unwrap_err().contains("zero vertex normal"));

    let mut degenerate = source.clone();
    degenerate.meshes[0].geometry.normals.as_mut().unwrap()[3 * 3] = [0.; 3];
    assert_eq!(
        prepare(&degenerate).unwrap().render_input_digest(),
        expected
    );

    let mut unused = source.clone();
    let g = &mut unused.meshes[0].geometry;
    g.positions.push([40., 40., 40.]);
    g.normals.as_mut().unwrap().push([0.; 3]);
    g.tangents.as_mut().unwrap().push([1., 0., 0., 1.]);
    g.colors.as_mut().unwrap().push([1.; 4]);
    for uv in &mut g.texcoords {
        uv.push([0.; 2]);
    }
    assert_eq!(prepare(&unused).unwrap().render_input_digest(), expected);
    unused.meshes[0]
        .geometry
        .normals
        .as_mut()
        .unwrap()
        .last_mut()
        .unwrap()[0] = f32::NAN;
    assert!(prepare(&unused).unwrap_err().contains("non-finite"));

    // Authored tangent qualification still scans every source vertex, including
    // a strictly degenerate face. This differs intentionally from used normals.
    let mut bad_tangent = source.clone();
    bad_tangent.meshes[0].geometry.tangents.as_mut().unwrap()[3 * 3] = [0.; 4];
    assert!(
        prepare(&bad_tangent)
            .unwrap_err()
            .contains("invalid authored tangent basis")
    );
    let mut empty = source;
    empty.meshes[0].geometry.indices.fill(0);
    assert!(
        prepare(&empty)
            .unwrap_err()
            .contains("no traceable triangles")
    );
}
