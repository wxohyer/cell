//! CPU admission regressions for full-detail interactive models above the old 200k cap.
use super::*;
use cell_3d::asset::DecodedPrimitive;
use sha2::{Digest, Sha256};

fn scene(triangles: usize) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "full-detail engine admission fixture".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: (0..triangles).flat_map(|_| [0, 1, 2]).collect(),
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        materials: vec![TraceMaterial::default()],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        ..Default::default()
    }
}
fn source_hash(scene: &TraceScene) -> [u8; 32] {
    let mut hash = Sha256::new();
    for mesh in &scene.meshes {
        hash.update(mesh.name.as_bytes());
        hash.update(bytemuck::cast_slice(&mesh.geometry.positions));
        hash.update(bytemuck::cast_slice(&mesh.geometry.indices));
    }
    hash.finalize().into()
}
#[test]
fn engine_sized_full_detail_mesh_keeps_every_triangle_and_source_ordinal() {
    const COUNT: usize = 293_890;
    let source = scene(COUNT);
    let before = source_hash(&source);
    let estimate = estimate_preparation(&source).unwrap();
    assert_eq!(estimate.triangles, COUNT);
    assert_eq!(
        estimate.triangle_bytes,
        COUNT * std::mem::size_of::<GpuTriangle>()
    );
    assert!(estimate.triangle_bytes <= MAX_STORAGE_BYTES);
    assert!(estimate.record_bytes <= MAX_STORAGE_BYTES);
    assert!(estimate.managed_peak_bytes <= MAX_CPU_BYTES);
    let prepared = prepare(&source).unwrap();
    assert_eq!(prepared.triangle_count(), COUNT);
    let mut seen = vec![false; COUNT];
    for triangle in &prepared.triangles {
        let ordinal = triangle.normals[0][3] as usize;
        assert!(ordinal < COUNT);
        assert_eq!(triangle.normals[0][3], ordinal as f32);
        assert!(!seen[ordinal], "source triangle {ordinal} duplicated");
        seen[ordinal] = true;
        assert_eq!(
            triangle.positions.map(|p| [p[0], p[1], p[2]]),
            [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
        );
    }
    assert!(
        seen.iter().all(|v| *v),
        "no source triangle may be dropped to meet admission"
    );
    assert_eq!(source_hash(&source), before);
    assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    assert_eq!(MAX_CPU_BYTES, 512 * 1024 * 1024);
    assert_eq!(MAX_STORAGE_BYTES, 128 * 1024 * 1024);
    assert_eq!(MAX_LIGHTS, 200_000);
}
#[test]
fn expanded_mesh_admission_keeps_cancel_and_invalid_geometry_checks() {
    let source = scene(16_384);
    let before = source_hash(&source);
    let polls = std::cell::Cell::new(0);
    let result = prepare_with_cancel(&source, &|| {
        let next = polls.get() + 1;
        polls.set(next);
        next > 8
    });
    assert_eq!(result.unwrap_err(), "preparation cancelled");
    assert!(polls.get() > 8);
    assert_eq!(source_hash(&source), before);
    for invalid in [f32::NAN, f32::INFINITY, 1_000_000_000.] {
        let mut source = scene(1);
        source.meshes[0].geometry.positions[1][0] = invalid;
        let before = source_hash(&source);
        assert!(estimate_preparation(&source).is_err());
        assert!(prepare(&source).is_err());
        assert_eq!(source_hash(&source), before);
    }
    let mut source = scene(1);
    source.meshes[0].geometry.indices[2] = 3;
    assert!(estimate_preparation(&source).is_err());
    assert!(prepare(&source).is_err());
}

#[test]
fn mesh_triangle_cap_is_checked_with_filtered_prefix_and_existing_byte_limits() {
    assert_eq!(MAX_TRIANGLES, 400_000);
    assert_eq!(
        admit_mesh_triangles("boundary", 3, MAX_TRIANGLES * 3, 0).unwrap(),
        MAX_TRIANGLES
    );
    assert_eq!(
        admit_mesh_triangles("prefix", 3, (MAX_TRIANGLES - 7) * 3, 7).unwrap(),
        MAX_TRIANGLES - 7
    );
    let over = admit_mesh_triangles("boundary", 3, (MAX_TRIANGLES + 1) * 3, 0).unwrap_err();
    for detail in [
        "requested=400001",
        "limit=400000",
        "this_raw=400001",
        "previous_filtered=0",
    ] {
        assert!(over.contains(detail), "missing {detail}: {over}");
    }
    assert!(admit_mesh_triangles("prefix", 3, MAX_TRIANGLES * 3, 1).is_err());
    assert!(
        admit_mesh_triangles("overflow", 3, 3, usize::MAX)
            .unwrap_err()
            .contains("triangle count overflow")
    );
    assert!(admit_mesh_triangles("empty positions", 0, 3, 0).is_err());
    assert!(admit_mesh_triangles("empty indices", 3, 0, 0).is_err());
    assert!(admit_mesh_triangles("non triangles", 3, 4, 0).is_err());
    assert_eq!(std::mem::size_of::<GpuTriangle>(), 288);
    assert_eq!(
        MAX_TRIANGLES * std::mem::size_of::<GpuTriangle>(),
        115_200_000
    );
    assert!(MAX_TRIANGLES * std::mem::size_of::<GpuTriangle>() < MAX_STORAGE_BYTES);
    assert!(
        MAX_TRIANGLES < 1 << 24,
        "raw source ordinals stay exact in packed f32 identity"
    );
    assert_eq!(MAX_CPU_BYTES, 512 * 1024 * 1024);
    assert_eq!(MAX_STORAGE_BYTES, 128 * 1024 * 1024);
}
