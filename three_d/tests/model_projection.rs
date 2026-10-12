#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use std::cell::Cell;

use cell_3d::{asset::*, projection::*, skinning::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn triangle() -> Versioned<ModelAsset> {
    let document = AssetDocument::decode(include_bytes!("fixtures/model-v1.json")).unwrap();
    document
        .validate_blob("geometry", include_bytes!("fixtures/triangle-v1.bin"))
        .unwrap();
    let AssetData::Model(document) = document.data else {
        panic!("Model fixture")
    };
    let mut ids = SequenceIdGenerator::new(910_000);
    Versioned {
        version: ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        },
        document,
    }
}

fn project(model: &Versioned<ModelAsset>) -> ModelProjection {
    project_static_model(model, ProjectionLimits::default(), &|| false).unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn borrowed_model_projection_matches_versioned_without_changing_descriptor() {
    let model = triangle();
    let before = model.document.clone();
    let borrowed = project_static_model_from_asset(
        model.version,
        &model.document,
        ProjectionLimits::default(),
        &|| false,
    )
    .unwrap();
    assert_eq!(borrowed, project(&model));
    assert_eq!(model.document, before);
    assert!(matches!(
        project_static_model_from_asset(
            model.version,
            &model.document,
            ProjectionLimits::default(),
            &|| true
        ),
        Err(ProjectionError::Cancelled)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn model_and_light_projection_keeps_original_identity_and_large_f64_world() {
    use cell_3d::light::{ModelLight, ModelLightBinding, ModelLighting, PunctualLight};
    let mut model = triangle();
    let parent = model.document.nodes[0].id.clone();
    model.document.nodes[0].transform.translation = [1.0e12; 3];
    model.document.nodes.push(ModelNode {
        id: local("light-placement"),
        name: "Actual light placement".into(),
        parent: Some(parent),
        transform: Transform {
            translation: [0.25, 0.5, 0.75],
            ..Default::default()
        },
        mesh: None,
    });
    let definition = PunctualLight::Point {
        color_linear: [0.25, 0.5, 1.],
        intensity_candela: 12.,
        range_meters: Some(3.),
    };
    model.document.lighting = Some(ModelLighting {
        lights: vec![ModelLight {
            id: local("actual-light"),
            name: "Actual light".into(),
            light: definition.clone(),
        }],
        bindings: vec![ModelLightBinding {
            node: local("light-placement"),
            light: local("actual-light"),
        }],
    });
    let before = model.document.clone();
    let paired = project_static_model_and_lights_from_asset(
        model.version,
        &model.document,
        ProjectionLimits::default(),
        &|| false,
    )
    .unwrap();
    assert_eq!(paired.model, project(&model));
    assert_eq!(paired.lights.len(), 1);
    let light = &paired.lights[0];
    assert_eq!(light.model, model.version);
    assert_eq!(light.node, local("light-placement"));
    assert_eq!(light.light, local("actual-light"));
    assert_eq!(light.definition, definition);
    assert_eq!(
        light.world.transform_point([0.; 3]),
        [1.0e12 + 0.25, 1.0e12 + 0.5, 1.0e12 + 0.75]
    );
    assert_eq!(model.document, before);
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-11, "{actual} != {expected}");
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_identity_and_material_pins_survive_reordering_without_changing_source() {
    let mut model = triangle();
    let mut ids = SequenceIdGenerator::new(920_000);
    let pinned = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let floating = AssetRef {
        asset: ids.generate(),
        revision: None,
    };
    model.document.material_slots[0].material = Some(pinned);
    model.document.material_slots.push(MaterialSlot {
        id: local("slot:other"),
        material: Some(floating),
    });
    let mut mesh = model.document.meshes[0].clone();
    mesh.id = local("mesh:other");
    mesh.primitives[0].id = local("primitive:other");
    mesh.primitives[0].material_slot = Some(local("slot:other"));
    model.document.meshes.push(mesh);
    let mut instance = model.document.nodes[0].clone();
    instance.id = local("node:instance");
    instance.transform.translation = [4., 0., 0.];
    model.document.nodes.push(instance);
    let mut other = model.document.nodes[0].clone();
    other.id = local("node:other");
    other.mesh = Some(local("mesh:other"));
    model.document.nodes.push(other);
    let before = serde_json::to_vec(&model.document).unwrap();

    let result = project(&model);
    assert_eq!(result.model, model.version);
    assert_eq!(result.model_nodes, 3);
    assert_eq!(result.draws.len(), 3);
    for draw in &result.draws {
        assert_eq!(draw.geometry.model, model.version);
        assert_eq!(draw.skin_palette, None);
        if draw.node == local("node:other") {
            assert_eq!(draw.geometry.primitive, local("primitive:other"));
            assert_eq!(draw.material, Some(floating));
        } else {
            assert_eq!(draw.geometry.primitive, local("primitive:surface"));
            assert_eq!(draw.material, Some(pinned));
        }
    }
    assert_eq!(serde_json::to_vec(&model.document).unwrap(), before);
    model.document.nodes.reverse();
    model.document.meshes.reverse();
    model.document.material_slots.reverse();
    assert_eq!(project(&model), result);

    model.version.revision = ids.generate();
    let next_version = project(&model);
    assert_ne!(next_version.model, result.model);
    assert!(
        next_version
            .draws
            .iter()
            .all(|draw| draw.geometry.model == model.version)
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_hierarchy_preserves_shear_negative_scale_and_all_bounds_corners() {
    let mut model = triangle();
    let mut child = model.document.nodes[0].clone();
    child.id = local("node:child");
    child.parent = Some(model.document.nodes[0].id.clone());
    let half = std::f64::consts::FRAC_PI_8;
    child.transform.rotation = [0., 0., half.sin(), half.cos()];
    child.transform.translation = [0., 3., 0.];
    model.document.nodes[0].mesh = None;
    model.document.nodes[0].transform.scale = [2., 1., -1.];
    model.document.nodes[0].transform.translation = [1., 0., 0.];
    model.document.nodes.push(child);
    model.document.meshes[0].primitives[0].bounds.max[2] = 2.;

    let result = project(&model);
    assert_eq!(result.model_nodes, 2);
    assert_eq!(result.draws.len(), 1);
    let draw = &result.draws[0];
    let columns = draw.world.columns();
    let dot: f64 = columns[0]
        .into_iter()
        .zip(columns[1])
        .map(|(a, b)| a * b)
        .sum();
    assert!((dot + 1.5).abs() < 1e-12, "shear must survive: {dot}");
    assert!((draw.world.determinant() + 2.).abs() < 1e-12);
    let sqrt_two = std::f64::consts::SQRT_2;
    near(
        draw.world.transform_point([1., 2., 3.]),
        [1. - sqrt_two, 3. + 3. / sqrt_two, -3.],
    );
    let bounds = result.bounds.unwrap();
    near(bounds.min, [1. - sqrt_two, 3., -2.]);
    near(bounds.max, [1. + sqrt_two, 3. + sqrt_two, 0.]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_skinned_model_keeps_mesh_local_rest_palette_and_source_bytes() {
    let mut model = triangle();
    let mut bytes = include_bytes!("fixtures/triangle-v1.bin").to_vec();
    let joint_offset = bytes.len() as u64;
    bytes.extend([0_u16; 12].into_iter().flat_map(u16::to_le_bytes));
    let weight_offset = bytes.len() as u64;
    bytes.extend(
        [1_f32, 0., 0., 0.]
            .into_iter()
            .cycle()
            .take(12)
            .flat_map(f32::to_le_bytes),
    );
    model.document.blocks[0] = DataBlock {
        role: "geometry".into(),
        blob: BlobId::for_bytes(&bytes),
        len: bytes.len() as u64,
    };
    let primitive = &mut model.document.meshes[0].primitives[0];
    primitive.joints = Some(TypedStream {
        format: ElementFormat::U16x4,
        count: 3,
        stride: 8,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset: joint_offset,
            len: 24,
        }],
    });
    primitive.weights = Some(TypedStream {
        format: ElementFormat::F32x4,
        count: 3,
        stride: 16,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset: weight_offset,
            len: 48,
        }],
    });
    model.document.nodes[0].transform.translation = [2., 0., 0.];
    model.document.nodes.push(ModelNode {
        id: local("node:joint"),
        name: "Joint".into(),
        parent: None,
        transform: Transform {
            translation: [5., 0., 0.],
            ..Default::default()
        },
        mesh: None,
    });
    model.document.skinning = Some(SkinnedModel {
        skeleton: Skeleton {
            id: local("skeleton:rest"),
            joints: vec![local("node:joint")],
            parents: vec![None],
            rest_pose: vec![cell_3d::document::SceneTransform {
                translation: [5., 0., 0.],
                ..Default::default()
            }],
        },
        bindings: vec![SkinBinding {
            skeleton: local("skeleton:rest"),
            joint_nodes: vec![local("node:joint")],
            inverse_bind: vec![[
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [-3., 0., 0., 1.],
            ]],
        }],
    });
    model.document.validate().unwrap();
    AssetDocument::new(AssetData::Model(model.document.clone()))
        .validate_blob("geometry", &bytes)
        .unwrap();
    let before = serde_json::to_vec(&model.document).unwrap();

    let result = project(&model);
    assert_eq!(result.model_nodes, 2);
    assert_eq!(result.draws.len(), 1);
    assert_eq!(
        result.draws[0].skin_palette,
        Some(vec![[
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ]])
    );
    near(result.bounds.unwrap().min, [2., 0., 0.]);
    near(result.bounds.unwrap().max, [3., 1., 0.]);
    assert_eq!(serde_json::to_vec(&model.document).unwrap(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_node_draw_and_depth_limits_are_inclusive_and_independent_of_scene_limits() {
    let mut model = triangle();
    let mut child = model.document.nodes[0].clone();
    child.id = local("node:child");
    child.parent = Some(model.document.nodes[0].id.clone());
    model.document.nodes.push(child);
    let exact = ProjectionLimits {
        max_document_entities: 0,
        max_document_components: 0,
        max_expanded_entities: 0,
        max_model_nodes: 2,
        max_draws: 2,
        max_depth: 1,
        max_name_bytes: 0,
    };
    for reverse in [false, true] {
        if reverse {
            model.document.nodes.reverse();
        }
        assert_eq!(
            project_static_model(&model, exact, &|| false)
                .unwrap()
                .draws
                .len(),
            2
        );
        for (limits, reason) in [
            (
                ProjectionLimits {
                    max_model_nodes: 1,
                    ..exact
                },
                "model nodes",
            ),
            (
                ProjectionLimits {
                    max_draws: 1,
                    ..exact
                },
                "model draws",
            ),
            (
                ProjectionLimits {
                    max_depth: 0,
                    ..exact
                },
                "model depth",
            ),
        ] {
            assert!(matches!(
                project_static_model(&model, limits, &|| false),
                Err(ProjectionError::Budget(field)) if field == reason
            ));
        }
    }
    // Bound the hierarchy before allocating validation indexes, even for invalid input.
    model.document.nodes[0].transform.scale[0] = f64::NAN;
    assert!(matches!(
        project_static_model(
            &model,
            ProjectionLimits {
                max_model_nodes: 1,
                ..exact
            },
            &|| false
        ),
        Err(ProjectionError::Budget("model nodes"))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_geometry_free_hierarchy_has_no_bounds_or_draws() {
    let mut model = triangle();
    model.document.nodes[0].mesh = None;
    let result = project_static_model(
        &model,
        ProjectionLimits {
            max_model_nodes: 1,
            max_draws: 0,
            max_depth: 0,
            ..Default::default()
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(result.model, model.version);
    assert_eq!(result.model_nodes, 1);
    assert!(result.draws.is_empty());
    assert_eq!(result.bounds, None);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_cancellation_preserves_input_and_allows_a_complete_retry() {
    let mut model = triangle();
    let original = model.document.nodes[0].clone();
    model.document.nodes = (0..100)
        .map(|index| {
            let mut node = original.clone();
            node.id = local(&format!("node:{index:03}"));
            node
        })
        .collect();
    let before = serde_json::to_vec(&model.document).unwrap();
    assert!(matches!(
        project_static_model(&model, ProjectionLimits::default(), &|| true),
        Err(ProjectionError::Cancelled)
    ));
    let checks = Cell::new(0);
    assert!(matches!(
        project_static_model(&model, ProjectionLimits::default(), &|| {
            checks.set(checks.get() + 1);
            checks.get() >= 8
        }),
        Err(ProjectionError::Cancelled)
    ));
    assert!(checks.get() >= 8);
    assert_eq!(serde_json::to_vec(&model.document).unwrap(), before);
    assert_eq!(project(&model).draws.len(), 100);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn standalone_invalid_models_and_overflowed_worlds_never_produce_a_projection() {
    let mut invalid = triangle();
    invalid.document.nodes[0].parent = Some(invalid.document.nodes[0].id.clone());
    assert!(matches!(
        project_static_model(&invalid, ProjectionLimits::default(), &|| false),
        Err(ProjectionError::Model(_))
    ));
    for bounds_overflow in [false, true] {
        let mut model = triangle();
        if bounds_overflow {
            model.document.meshes[0].primitives[0].bounds.max[0] = f64::MAX;
            model.document.nodes[0].transform.scale = [2., 1., 1.];
        } else {
            model.document.nodes[0].transform.scale = [1e200; 3];
            let mut child = model.document.nodes[0].clone();
            child.id = local("node:child");
            child.parent = Some(model.document.nodes[0].id.clone());
            model.document.nodes.push(child);
        }
        model.document.validate().unwrap();
        assert!(
            matches!(
                project_static_model(&model, ProjectionLimits::default(), &|| false),
                Err(ProjectionError::WorldOverflow)
            ),
            "bounds overflow: {bounds_overflow}"
        );
    }
}
