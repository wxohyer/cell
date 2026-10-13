use cell_3d::{asset::*, document::*, parametric::*, projection::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use math::core::Affine3d;
use std::{collections::BTreeMap, sync::Arc};

fn cube(
    scene: &mut SceneDocument,
    ids: &mut SequenceIdGenerator,
    parent: Option<SceneEntityId>,
) -> SceneEntityId {
    let entity = scene.create_entity(ids, parent, "Cube").unwrap();
    scene
        .add_component(
            ids,
            entity,
            ParametricMeshKind::Cube.default_mesh().into_component(),
        )
        .unwrap();
    entity
}
fn project(scene: &SceneDocument, resources: &SceneProjectionResources) -> SceneProjection {
    project_static_scene(scene, resources, Default::default(), &|| false).unwrap()
}
#[test]
fn local_plane_uses_inverse_transpose_with_rotation_nonuniform_scale_and_mirror() {
    let normal = [
        std::f64::consts::FRAC_1_SQRT_2,
        0.,
        std::f64::consts::FRAC_1_SQRT_2,
    ];
    let plane = SceneSectionPlane {
        normal,
        offset: 0.25,
        ..Default::default()
    };
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let world =
        Affine3d::from_scale_rotation_translation([-2., 3., 0.5], [0., q, 0., q], [20., -3., 8.]);
    for side in [SectionKeepSide::Positive, SectionKeepSide::Negative] {
        let p = SceneSectionPlane {
            keep_side: side,
            ..plane
        }
        .world_plane(world)
        .unwrap()
        .unwrap();
        let mut ids = SequenceIdGenerator::new(812_123);
        let projected = ProjectedSectionPlane {
            owner: ProjectedEntityId::Author(ids.generate()),
            plane: p,
        };
        let delta = Affine3d::from_scale_rotation_translation(
            [3., 0.4, -2.],
            [0., 0., q, q],
            [-6., 9., 1.],
        );
        let drafted = projected.transformed(delta).unwrap();
        let expected = SceneSectionPlane {
            keep_side: side,
            ..plane
        }
        .world_plane(delta * world)
        .unwrap()
        .unwrap();
        assert_eq!(drafted.owner, projected.owner);
        assert!(
            drafted
                .plane
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-12)
        );
        for local in [[2., 0., 1.], [-2., 0., -1.], [0., 8., 0.]] {
            let point = world.transform_point(local);
            let local_distance = (0..3).map(|i| local[i] * normal[i]).sum::<f64>() - plane.offset;
            let distance = (0..3).map(|i| point[i] * p[i]).sum::<f64>() + p[3];
            assert_eq!(
                distance >= 0.,
                (local_distance >= 0.) == (side == SectionKeepSide::Positive)
            );
        }
    }
}
#[test]
fn subtree_and_prefab_scope_inherit_disable_and_roundtrip_without_new_identity() {
    let mut ids = SequenceIdGenerator::new(811_881);
    let mut scene = SceneDocument::new("Sections");
    let root = scene
        .create_entity(&mut ids, None, "Section scope")
        .unwrap();
    scene.entities.get_mut(&root).unwrap().section_plane = Some(SceneSectionPlane::default());
    let child = cube(&mut scene, &mut ids, Some(root));
    let sibling = cube(&mut scene, &mut ids, None);
    let prefab_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let mut prefab = PrefabDocument::new(prefab_version.asset, "Nested");
    let definition_root = prefab.root;
    cube(&mut prefab.scene, &mut ids, Some(definition_root));
    let placement = scene
        .instantiate_prefab(
            &mut ids,
            Some(root),
            prefab_version.asset,
            "Clipped instance",
        )
        .unwrap();
    let resources = SceneProjectionResources {
        prefabs: BTreeMap::from([(
            prefab_version.asset,
            Arc::new(Versioned {
                version: prefab_version,
                document: prefab,
            }),
        )]),
        ..Default::default()
    };
    let original = scene.clone();
    let output = project(&scene, &resources);
    assert_eq!(output.draws.len(), 3);
    for draw in &output.draws {
        assert_eq!(
            draw.section_plane.map(|p| p.plane),
            if draw.entity == ProjectedEntityId::Author(sibling) {
                None
            } else {
                Some([0., 0., 1., 0.])
            }
        );
    }
    scene.entities.get_mut(&placement).unwrap().section_plane = Some(SceneSectionPlane {
        enabled: false,
        ..Default::default()
    });
    let disabled = project(&scene, &resources);
    assert_eq!(
        disabled
            .draws
            .iter()
            .filter(|d| d.section_plane.is_some())
            .count(),
        1
    );
    assert!(
        disabled
            .draws
            .iter()
            .any(|d| d.entity == ProjectedEntityId::Author(child) && d.section_plane.is_some())
    );
    let json = serde_json::to_vec(&scene).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&json).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, scene);
    assert_eq!(project(&reopened, &resources), disabled);
    assert_eq!(
        scene.entities.keys().collect::<Vec<_>>(),
        original.entities.keys().collect::<Vec<_>>()
    );
}
#[test]
fn present_plane_is_strict_and_invalid_numbers_are_rejected_even_when_disabled() {
    let mut bad = SceneSectionPlane {
        enabled: false,
        normal: [0.; 3],
        ..Default::default()
    };
    assert!(bad.validate().is_err());
    bad.normal = [0., 0., 1.];
    bad.offset = f64::NAN;
    assert!(bad.validate().is_err());
    let valid = serde_json::to_value(SceneSectionPlane::default()).unwrap();
    for key in ["enabled", "normal", "offset", "keep_side"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<SceneSectionPlane>(missing).is_err());
    }
    let mut unknown = valid;
    unknown["spelling_error"] = true.into();
    assert!(serde_json::from_value::<SceneSectionPlane>(unknown).is_err());
}
#[test]
fn model_node_animation_does_not_move_the_host_section_plane() {
    let mut ids = SequenceIdGenerator::new(811_882);
    let AssetData::Model(model) = AssetDocument::decode(include_bytes!("fixtures/model-v1.json"))
        .unwrap()
        .data
    else {
        panic!("model")
    };
    let version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let node = model
        .nodes
        .iter()
        .find(|n| n.mesh.is_some())
        .unwrap()
        .id
        .clone();
    let model = Arc::new(Versioned {
        version,
        document: model,
    });
    let mut scene = SceneDocument::new("Animated section");
    let entity = scene.create_entity(&mut ids, None, "Host").unwrap();
    let component = scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::MeshRenderer {
                model: version.asset,
                material_bindings: vec![],
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    scene.entities.get_mut(&entity).unwrap().section_plane = Some(SceneSectionPlane::default());
    let resources = SceneProjectionResources {
        models: BTreeMap::from([(version.asset, model.clone())]),
        ..Default::default()
    };
    let output = project(&scene, &resources);
    let clip = cell_3d::animation::AnimationClip {
        name: "Piston".into(),
        duration: 1.,
        tracks: vec![cell_3d::animation::NodeAnimationTrack {
            node,
            translation: Some(cell_3d::animation::AnimationChannel {
                interpolation: cell_3d::animation::Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 0., 0., 0., 0., 3.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    };
    let animated = apply_node_animation_to_instance(
        &output,
        &model,
        &clip,
        1.,
        ProjectedComponentId::Author(component),
    )
    .unwrap();
    assert_ne!(animated.draws[0].world, output.draws[0].world);
    assert_eq!(
        animated.draws[0].section_plane,
        output.draws[0].section_plane
    );
    assert_eq!(
        scene.entities[&entity].section_plane,
        Some(SceneSectionPlane::default())
    );
}
