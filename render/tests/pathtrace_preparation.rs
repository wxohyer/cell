#![cfg(feature = "pathtrace")]

use cell_3d::asset::DecodedPrimitive;
use render::pathtrace::{input::*, prepare};

fn triangle_scene() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "shared triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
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
fn shared_instances_keep_one_triangle_and_distinct_transforms() {
    let mut scene = triangle_scene();
    let mut world = IDENTITY;
    world[3][0] = 4.;
    scene.instances.push(TraceInstance {
        mesh: 0,
        material: 0,
        world,
    });
    let prepared = prepare::prepare(&scene).expect("valid shared geometry");
    assert_eq!(prepared.triangle_count(), 1);
    assert_eq!(prepared.instance_count(), 2);
    assert_ne!(
        prepared.instance_transform_relative_to_origin(0),
        prepared.instance_transform_relative_to_origin(1)
    );
    assert_eq!(prepared.blas_count(), 1);
}

#[test]
fn invalid_identity_indices_nonfinite_geometry_and_singular_transform_are_rejected() {
    let mut invalid = triangle_scene();
    invalid.instances[0].material = 1;
    assert!(prepare::prepare(&invalid).is_err());
    let mut invalid = triangle_scene();
    invalid.meshes[0].geometry.positions[0][0] = f32::NAN;
    assert!(prepare::prepare(&invalid).is_err());
    let mut invalid = triangle_scene();
    invalid.instances[0].world[0][0] = 0.;
    assert!(prepare::prepare(&invalid).is_err());
}

#[test]
fn cancellation_does_not_prepare_or_modify_the_source() {
    let source = triangle_scene();
    let positions = source.meshes[0].geometry.positions.clone();
    assert!(prepare::prepare_with_cancel(&source, &|| true).is_err());
    assert_eq!(source.meshes[0].geometry.positions, positions);
    assert_eq!(source.instances.len(), 1);
}
