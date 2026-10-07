use super::*;
use cell_3d::asset::DecodedPrimitive;

#[test]
fn source_triangle_ordinals_keep_filtered_gaps_and_payload_through_bvh_ordering() {
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    let mut expected = Vec::new();
    for ordinal in 0..9 {
        let x = ((ordinal * 7) % 9) as f32;
        let triangle = if ordinal == 2 {
            [[x, 0., 0.]; 3]
        } else {
            [[x, 0., 0.], [x + 0.25, 0., 0.], [x, 0.5, 0.]]
        };
        expected.push(triangle);
        positions.extend(triangle);
        colors.extend([[ordinal as f32 / 10., 0.2, 0.3, 0.4]; 3]);
    }
    let source = TraceScene {
        meshes: vec![TraceMesh {
            name: "source ordinal fixture".into(),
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
        }],
        instances: (0..7)
            .map(|ordinal| {
                let mut world = IDENTITY;
                world[3][0] = ((ordinal * 5) % 7) as f64 * 20.;
                TraceInstance {
                    mesh: 0,
                    material: 0,
                    world,
                }
            })
            .collect(),
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = prepare(&source).unwrap();
    let mut ordinals = Vec::new();
    for triangle in &prepared.triangles {
        let ordinal = triangle.normals[0][3] as usize;
        assert_eq!(triangle.normals[0][3], ordinal as f32);
        assert_ne!(ordinal, 2);
        assert_eq!(
            triangle.positions.map(|p| [p[0], p[1], p[2]]),
            expected[ordinal]
        );
        assert_eq!(triangle.colors, [[ordinal as f32 / 10., 0.2, 0.3, 0.4]; 3]);
        ordinals.push(ordinal);
    }
    ordinals.sort_unstable();
    assert_eq!(ordinals, [0, 1, 3, 4, 5, 6, 7, 8]);
    for instance in &prepared.instances {
        let source_id = instance.meta[3] as usize;
        let expected_x = (source.instances[source_id].world[3][0] - prepared.origin[0]) as f32;
        assert_eq!(instance.world[0][3], expected_x);
    }
    assert_eq!(prepared.blas_count(), 1);
    assert_eq!(prepared.nodes.capacity(), prepared.nodes.len());
    assert_eq!(prepared.records.capacity(), prepared.records.len());
    let digest = prepared.render_input_digest();
    let forecast = estimate_preparation(&source).unwrap();
    let mut spare = prepared.clone();
    spare
        .nodes
        .try_reserve_exact(forecast.bvh_nodes - spare.nodes.len())
        .unwrap();
    spare
        .records
        .try_reserve_exact(forecast.record_bytes / 16 - spare.records.len())
        .unwrap();
    assert!(spare.nodes.capacity() > spare.nodes.len());
    assert_eq!(spare.render_input_digest(), digest);
    assert_eq!(
        bytemuck::cast_slice::<GpuBvhNode, u8>(&spare.nodes),
        bytemuck::cast_slice::<GpuBvhNode, u8>(&prepared.nodes)
    );
    assert_eq!(spare.record_offsets, prepared.record_offsets);
    assert_eq!(std::mem::size_of::<GpuTriangle>(), 288);
    assert_eq!(std::mem::size_of::<GpuInstance>(), 160);
    assert!(MAX_TRIANGLES < (1 << 24)); // Every admitted raw ordinal is exact as f32.
    assert!(
        prepared.retained_cpu_bytes().unwrap()
            <= estimate_preparation(&source).unwrap().retained_bytes
    );
}
