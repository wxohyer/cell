//! SparseFluid 网格打包单元测试。

use super::*;

#[cfg(test)]
mod packed_mesh_tests {
    use super::*;

    #[test]
    fn static_mesh_payload_reuses_samples_and_invalidates_on_edits() {
        let samples: Arc<[SurfaceSample]> = vec![SurfaceSample {
            position: [0.0, 1.0, 0.0],
            weight: 1.0,
        }]
        .into();
        let source = Source {
            id: 1,
            shape: SourceShape::Mesh {
                area: 1.0,
                cell_size: 0.05,
                samples: samples.clone(),
            },
            position: [0.0, 1.0, 0.0],
            previous_position: None,
            previous_radius: None,
            emission: Emission {
                flame: 1.0,
                heat: 2.0,
                ..Default::default()
            },
            velocity: [0.0; 3],
            velocity_response: 0.0,
            outward_speed: 0.0,
            variation: None,
        };
        let packed = MeshPayload::new(&source).expect("网格发射载荷");
        assert!(packed.matches(&source.clone()));
        let mut edited = source.clone();
        edited.emission.heat = 0.5;
        assert!(!packed.matches(&edited));
        let mut moved = source;
        moved.shape = SourceShape::Mesh {
            area: 1.0,
            cell_size: 0.05,
            samples: vec![SurfaceSample {
                position: [0.2, 1.0, 0.0],
                weight: 1.0,
            }]
            .into(),
        };
        assert!(!packed.matches(&moved));
    }
}
