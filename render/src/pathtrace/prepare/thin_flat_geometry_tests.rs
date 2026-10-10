//! CPU geometry qualification fixtures; formal owner membership is tested separately.
//! Canonical bytes -> sealed decoder -> existing copy -> actual prepare/refit.
//! Axis expectations are independent; GPU Surface normalization is not emulated.
use super::*;
use crate::pathtrace::{TraceAbi, input_layout};
use cell_3d::asset::{
    BlobSpan, CoordinateSystem, DataBlock, ElementFormat, LocalId, MeshPrimitive, ModelAsset,
    ModelMesh, ModelNode, Transform, TypedStream, VerifiedPrimitive,
};

fn id(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn sealed_geometry(
    positions: &[[f32; 3]],
    normals: Option<&[[f32; 3]]>,
    indices: &[u32],
) -> VerifiedPrimitive {
    let mut bytes = Vec::new();
    for value in positions.iter().flatten() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let normals_offset = bytes.len() as u64;
    if let Some(normals) = normals {
        for value in normals.iter().flatten() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let indices_offset = bytes.len() as u64;
    for value in indices {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let stream = |format: ElementFormat, count: usize, offset: u64, len: usize| TypedStream {
        format,
        count: count as u64,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len: len as u64,
        }],
    };
    let bounds = cell_3d::asset::Bounds {
        min: std::array::from_fn(|axis| {
            positions
                .iter()
                .map(|p| f64::from(p[axis]))
                .fold(f64::INFINITY, f64::min)
        }),
        max: std::array::from_fn(|axis| {
            positions
                .iter()
                .map(|p| f64::from(p[axis]))
                .fold(f64::NEG_INFINITY, f64::max)
        }),
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: id("node"),
            name: "flat qualification".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("primitive"),
                positions: stream(
                    ElementFormat::F32x3,
                    positions.len(),
                    0,
                    positions.len() * 12,
                ),
                indices: stream(
                    ElementFormat::U32,
                    indices.len(),
                    indices_offset,
                    indices.len() * 4,
                ),
                normals: normals.map(|values| {
                    stream(
                        ElementFormat::F32x3,
                        values.len(),
                        normals_offset,
                        values.len() * 12,
                    )
                }),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: None,
                bounds,
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
    };
    model
        .decode_verified_primitive(&id("primitive"), 1024 * 1024, |_| Some(bytes.as_slice()))
        .unwrap()
}

fn scene_from_sealed(proof: &VerifiedPrimitive, worlds: &[Matrix4]) -> TraceScene {
    let geometry = input_layout::copy_geometry(proof, &|| false).unwrap();
    TraceScene {
        meshes: vec![TraceMesh {
            name: "real sealed flat fixture".into(),
            geometry,
        }],
        instances: worlds
            .iter()
            .enumerate()
            .map(|(i, world)| TraceInstance {
                mesh: 0,
                material: i % 2,
                world: *world,
            })
            .collect(),
        // Both current opaque. A future positive material may share this mesh;
        // these tests isolate geometry and do not grant a saved Source identity.
        materials: vec![
            TraceMaterial::default(),
            TraceMaterial {
                roughness: 0.,
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn prepared(proof: &VerifiedPrimitive, worlds: &[Matrix4]) -> PreparedScene {
    let scene = scene_from_sealed(proof, worlds);
    let forecast = estimate_preparation_with_cancel(&scene, &|| false).unwrap();
    assert!(forecast.managed_peak_bytes <= MAX_CPU_BYTES);
    prepare_with_cancel(&scene, &|| false).unwrap()
}

fn axis_triangle(axis: usize, a: f32, b: f32) -> [[f32; 3]; 3] {
    let u = (axis + 1) % 3;
    let v = (axis + 2) % 3;
    let mut positions = [[0.; 3]; 3];
    positions[1][u] = a;
    positions[2][v] = b;
    positions
}
fn signed_scale(exponent: i32, signs: [f64; 3]) -> Matrix4 {
    let mut world = IDENTITY;
    for axis in 0..3 {
        world[axis][axis] = signs[axis] * 2f64.powi(exponent);
    }
    world
}
fn assert_axis_normals(prepared: &PreparedScene, axis: usize, sign: f32) {
    for triangle in &prepared.triangles {
        for normal in triangle.normals {
            for component in 0..3 {
                assert_eq!(normal[component], if component == axis { sign } else { 0. });
            }
        }
    }
}

#[test]
fn sealed_missing_normals_pack_axis_faces_and_two_abi_payloads_match() {
    for axis in 0..3 {
        for (a, b) in [(1., 1.), (-2., 4.), (2f32.powi(-30), 2f32.powi(-20))] {
            let proof = sealed_geometry(&axis_triangle(axis, a, b), None, &[0, 1, 2]);
            assert!(proof.normals.is_none());
            let packed = prepared(&proof, &[IDENTITY]);
            assert_eq!(packed.triangle_count(), 1);
            assert_axis_normals(&packed, axis, if a * b < 0. { -1. } else { 1. });
            assert_eq!(packed.triangles[0].normals[0][3], 0.);
            assert_eq!(
                packed.gpu_scene_bytes(TraceAbi::Compact4, 0),
                packed.gpu_scene_bytes(TraceAbi::Extended8, 0)
            );
            let start = packed.record_offsets[1] as usize;
            let end = packed.record_offsets[2] as usize;
            assert_eq!(
                bytemuck::cast_slice::<[u32; 4], u8>(&packed.records[start..end]),
                packed.gpu_scene_bytes(TraceAbi::Extended8, 2)
            );
        }
    }
}

#[test]
fn provided_normals_remain_authored_and_copy_does_not_mutate_sealed_owner() {
    let normals = [[0., 1., 0.]; 3];
    let proof = sealed_geometry(&axis_triangle(2, 1., 1.), Some(&normals), &[0, 1, 2]);
    let original = proof.decoded_arc();
    let scene = scene_from_sealed(&proof, &[IDENTITY]);
    assert_eq!(scene.meshes[0].geometry.normals.as_ref().unwrap(), &normals);
    assert_ne!(
        scene.meshes[0].geometry.positions.as_ptr(),
        original.positions.as_ptr()
    );
    let packed = prepare(&scene).unwrap();
    assert_axis_normals(&packed, 1, 1.); // not silently rewritten to geometric +Z.
    assert_eq!(proof.normals.as_ref().unwrap(), &normals);
    assert!(input_layout::copy_geometry(&proof, &|| true).is_err());
}

#[test]
fn signed_dyadic_instances_and_refit_preserve_actual_packed_geometry() {
    let proof = sealed_geometry(&axis_triangle(2, 2., 4.), None, &[0, 1, 2]);
    for exponent in [-10, 0, 10] {
        let worlds: Vec<_> = (0..8)
            .map(|bits| {
                signed_scale(
                    exponent,
                    std::array::from_fn(|axis| if bits & (1 << axis) == 0 { 1. } else { -1. }),
                )
            })
            .collect();
        let mut packed = prepared(&proof, &worlds);
        assert_eq!(packed.triangle_count(), 1);
        assert_axis_normals(&packed, 2, 1.);
        for instance in &packed.instances {
            let world = worlds[instance.meta[3] as usize];
            let det_negative = (0..3).filter(|axis| world[*axis][*axis] < 0.).count() % 2 == 1;
            assert_eq!(instance.meta[2], u32::from(det_negative));
            for r in 0..3 {
                for c in 0..3 {
                    assert_eq!(
                        instance.normal[r][c],
                        if r == c {
                            (1. / world[r][r]) as f32
                        } else {
                            0.
                        }
                    );
                }
            }
        }
        let triangles = bytemuck::cast_slice::<GpuTriangle, u8>(&packed.triangles).to_vec();
        let static_blas =
            bytemuck::cast_slice::<GpuBvhNode, u8>(&packed.nodes[..packed.tlas_root as usize])
                .to_vec();
        let topology = packed.nodes.iter().map(|n| n.links).collect::<Vec<_>>();
        let material_bytes = bytemuck::cast_slice::<GpuMaterial, u8>(&packed.materials).to_vec();
        let original_origin = packed.origin;
        let original_digest = packed.render_input_digest();
        let changed: Vec<_> = worlds
            .iter()
            .map(|world| {
                let mut value = *world;
                value[0][0] = -value[0][0];
                value
            })
            .collect();
        let peak = packed.estimate_instance_refit().unwrap().managed_peak_bytes;
        let statistics = packed
            .refit_instances_with_cancel(&changed, peak, &|| false)
            .unwrap();
        assert_eq!(statistics.changed_instances, worlds.len());
        let full = prepared(&proof, &changed);
        eprintln!(
            "flat refit exponent={exponent}: origins {:?}/{:?}; cameras {:?}/{:?}",
            packed.origin, full.origin, packed.default_camera, full.default_camera
        );
        eprintln!(
            "source ordinals refit={:?} rebuild={:?}",
            packed
                .instances
                .iter()
                .map(|i| i.meta[3])
                .collect::<Vec<_>>(),
            full.instances.iter().map(|i| i.meta[3]).collect::<Vec<_>>()
        );
        let mut by_source_refit = packed.instances.clone();
        by_source_refit.sort_by_key(|i| i.meta[3]);
        let mut by_source_full = full.instances.clone();
        by_source_full.sort_by_key(|i| i.meta[3]);
        eprintln!(
            "instance bytes sorted by source equal={} triangles equal={} records equal={} TLAS roots={}/{} nodebytes equal={}",
            bytemuck::cast_slice::<GpuInstance, u8>(&by_source_refit)
                == bytemuck::cast_slice::<GpuInstance, u8>(&by_source_full),
            packed.gpu_scene_bytes(TraceAbi::Extended8, 0)
                == full.gpu_scene_bytes(TraceAbi::Extended8, 0),
            packed.records == full.records,
            packed.tlas_root,
            full.tlas_root,
            bytemuck::cast_slice::<GpuBvhNode, u8>(&packed.nodes)
                == bytemuck::cast_slice::<GpuBvhNode, u8>(&full.nodes)
        );
        eprintln!(
            "refit TLAS={:?}; rebuild TLAS={:?}",
            &packed.nodes[packed.tlas_root as usize..],
            &full.nodes[full.tlas_root as usize..]
        );
        assert_eq!(
            bytemuck::cast_slice::<GpuTriangle, u8>(&packed.triangles),
            triangles
        );
        assert_eq!(packed.origin, original_origin);
        assert_eq!(
            bytemuck::cast_slice::<GpuInstance, u8>(&by_source_refit),
            bytemuck::cast_slice::<GpuInstance, u8>(&by_source_full)
        );
        assert_eq!(
            bytemuck::cast_slice::<GpuBvhNode, u8>(&packed.nodes[..packed.tlas_root as usize]),
            static_blas
        );
        assert_eq!(
            packed.nodes.iter().map(|n| n.links).collect::<Vec<_>>(),
            topology
        );
        assert_eq!(
            bytemuck::cast_slice::<GpuMaterial, u8>(&packed.materials),
            material_bytes
        );
        assert_eq!(packed.bounds(), full.bounds()); // reuse real rebuild bounds, no extra mapper.
        let changed_digest = packed.render_input_digest();
        assert_ne!(changed_digest, original_digest);
        let peak = packed.estimate_instance_refit().unwrap().managed_peak_bytes;
        assert_eq!(
            packed
                .refit_instances_with_cancel(&changed, peak, &|| false)
                .unwrap()
                .changed_instances,
            0
        );
        assert_eq!(packed.render_input_digest(), changed_digest);
    }
}

#[test]
fn canonical_cancellation_and_tiny_cross_are_existing_cpu_prepare_gpu_risks() {
    let epsilon = 2f32.powi(-23);
    let positions = [[0., 0., 0.], [1. + epsilon, 1., 0.], [1., 1. - epsilon, 0.]];
    let proof = sealed_geometry(&positions, None, &[0, 1, 2]);
    let packed = prepared(&proof, &[IDENTITY]);
    assert_axis_normals(&packed, 2, -1.);
    let exact = (f64::from(positions[1][0]) * f64::from(positions[2][1])) - 1.;
    let rounded_product = std::hint::black_box(positions[1][0] * positions[2][1]);
    let rounded = std::hint::black_box(rounded_product - 1.);
    assert_eq!(exact, -2f64.powi(-46));
    assert_eq!(rounded, 0.);
    let edge = 2f32.powi(-70);
    let tiny = sealed_geometry(&axis_triangle(2, edge, edge), None, &[0, 1, 2]);
    let tiny_packed = prepared(&tiny, &[IDENTITY]);
    assert_axis_normals(&tiny_packed, 2, 1.);
    assert!((edge * edge).is_subnormal());
    // Current opaque prepare accepts both. No new guard is claimed; the GPU
    // cross/FTZ/Surface decoder needs a separate real-device diagnostic.
}

#[test]
fn degenerate_filter_keeps_original_triangle_address_and_budget_cancel_rules() {
    let proof = sealed_geometry(&axis_triangle(2, 1., 1.), None, &[0, 0, 1, 0, 1, 2]);
    let packed = prepared(&proof, &[IDENTITY]);
    assert_eq!(packed.triangle_count(), 1);
    assert_eq!(packed.triangles[0].normals[0][3], 1.);
    assert_eq!(proof.indices.len(), 6);
    let scene = scene_from_sealed(&proof, &[IDENTITY]);
    assert!(prepare_with_cancel(&scene, &|| true).is_err());
    assert!(input_layout::copy_geometry(&proof, &|| true).is_err());
    assert_eq!(proof.positions.len(), 3);
}
