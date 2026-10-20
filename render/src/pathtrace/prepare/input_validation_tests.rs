use super::*;
use cell_3d::asset::DecodedPrimitive;

fn scene() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "input validation triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        ..TraceScene::default()
    }
}

#[test]
fn large_finite_normals_and_light_directions_remain_nonzero_units() {
    for direction in [[1e30, 0., 0.], [1e30, 0., 1e30], [f32::MAX; 3]] {
        let norm = direction
            .map(f64::from)
            .iter()
            .map(|v| v * v)
            .sum::<f64>()
            .sqrt();
        let expected = direction.map(|v| (f64::from(v) / norm) as f32);
        let mut input = scene();
        input.meshes[0].geometry.normals = Some(vec![direction; 3]);
        let prepared = prepare(&input).unwrap();
        for vertex in prepared.triangles[0].normals {
            assert!(vertex.iter().all(|v| v.is_finite()));
            for i in 0..3 {
                assert!((vertex[i] - expected[i]).abs() <= 1e-6);
            }
            assert!((len([vertex[0], vertex[1], vertex[2]]) - 1.).abs() < 1e-6);
        }
        for light in [
            TraceLight::Directional {
                direction,
                radiance: [1.; 3],
            },
            TraceLight::Spot {
                position: [0., 0., 2.],
                direction,
                intensity: [1.; 3],
                range: None,
                inner_angle: 0.1,
                outer_angle: 0.4,
            },
        ] {
            let packed = pack_light(&light, [0.; 3]).unwrap();
            assert!(packed.p1.iter().all(|v| v.is_finite()));
            for i in 0..3 {
                assert!((packed.p1[i] - expected[i]).abs() <= 1e-6);
            }
            assert!((len(packed.p1[..3].try_into().unwrap()) - 1.).abs() < 1e-6);
        }
    }
    for direction in [[0.; 3], [f32::INFINITY, 0., 0.], [f32::NAN, 0., 0.]] {
        assert!(
            pack_light(
                &TraceLight::Directional {
                    direction,
                    radiance: [1.; 3]
                },
                [0.; 3]
            )
            .is_err()
        );
    }
}

#[test]
fn ordinary_normalization_preserves_existing_float_bits() {
    for vector in [[0., 0., 1.], [0.3, 0.7, -0.4], [2., -3., 4.]] {
        let length = len(vector);
        assert_eq!(
            unit(vector).map(f32::to_bits),
            vector.map(|v| (v / length).to_bits())
        );
    }
}

fn spot_input(inner_angle: f32, outer_angle: f32) -> TraceLight {
    TraceLight::Spot {
        position: [0., 0., 2.],
        direction: [0., 0., -1.],
        intensity: [2., 1., 0.5],
        range: Some(4.),
        inner_angle,
        outer_angle,
    }
}

#[test]
fn spot_distinct_angles_require_distinct_packed_cosines_without_mutating_input() {
    for (inner, outer) in [(0., 1e-5), (0.2, f32::from_bits(0.2f32.to_bits() + 1))] {
        assert!(inner < outer);
        assert_eq!(inner.cos(), outer.cos(), "fixture loses cosine width");
        let mut input = scene();
        input.lights.push(spot_input(inner, outer));
        let error = match prepare(&input) {
            Ok(_) => panic!("distinct author angles lost their nonzero cosine width"),
            Err(error) => error,
        };
        assert!(
            error.contains("Unsupported") && error.contains("cosine"),
            "{error}"
        );
        match &input.lights[0] {
            TraceLight::Spot {
                inner_angle,
                outer_angle,
                ..
            } => {
                assert_eq!(inner_angle.to_bits(), inner.to_bits());
                assert_eq!(outer_angle.to_bits(), outer.to_bits());
            }
            _ => panic!("author light kind changed"),
        }
    }
}

#[test]
fn spot_representable_soft_edges_and_explicit_raw_hard_edges_are_preserved() {
    for (inner, outer) in [(0., 0.001), (0.2, 0.6), (0.2, 0.2), (1e-5, 1e-5)] {
        let source = spot_input(inner, outer);
        let packed = pack_light(&source, [0.; 3]).unwrap();
        assert_eq!(packed.p1[3].to_bits(), inner.cos().to_bits());
        assert_eq!(packed.p2[3].to_bits(), outer.cos().to_bits());
        assert_eq!(packed.p0, [0., 0., 2., 4.]);
        assert_eq!(packed.emission, [2., 1., 0.5, 0.]);
        if inner < outer {
            assert!(packed.p1[3] > packed.p2[3]);
        } else {
            assert_eq!(packed.p1[3], packed.p2[3]);
        }
        let mut input = scene();
        input.lights.push(source);
        assert_eq!(prepare(&input).unwrap().lights.len(), 1);
    }
}

#[test]
fn preparation_accepts_the_same_projection_domain_as_the_shared_camera() {
    let mut input = scene();
    input.default_camera.fov_y = 0.5;
    assert!(super::super::camera::frame(input.default_camera, 1, 1).is_ok());
    assert!(prepare(&input).is_ok(), "narrow valid perspective FOV");
    input.default_camera.projection = TraceProjection::Orthographic { half_height: 2. };
    input.default_camera.fov_y = 0.;
    assert!(super::super::camera::frame(input.default_camera, 1, 1).is_ok());
    assert!(
        prepare(&input).is_ok(),
        "orthographic projection does not use FOV"
    );
}

#[test]
fn preparation_rejects_invalid_projection_and_clip_values_before_packing() {
    let mut cases = Vec::new();
    let base = TraceCamera::default();
    for fov_y in [0., 0.0001, 179., f32::INFINITY, f32::NAN] {
        cases.push(TraceCamera { fov_y, ..base });
    }
    for half_height in [0., -1., f32::INFINITY, f32::NAN] {
        cases.push(TraceCamera {
            projection: TraceProjection::Orthographic { half_height },
            ..base
        });
    }
    for aspect in [0., -1., 1e7, f32::NAN] {
        cases.push(TraceCamera {
            aspect_ratio: Some(aspect),
            ..base
        });
    }
    cases.push(TraceCamera { near: -1., ..base });
    cases.push(TraceCamera {
        near: 2.,
        far: Some(1.),
        ..base
    });
    cases.push(TraceCamera {
        target: base.position,
        ..base
    });
    cases.push(TraceCamera {
        up: [0.; 3],
        ..base
    });
    for camera in cases {
        let mut input = scene();
        input.default_camera = camera;
        assert!(super::super::camera::frame(camera, 1, 1).is_err());
        assert!(
            prepare(&input).is_err(),
            "invalid camera accepted: {camera:?}"
        );
    }
}
