use cell_3d::{
    asset::{AssetData, AssetDocument, LocalId, ModelAsset, ModelNode, Transform},
    document::{
        LightKind, MeshMaterialBinding, PrefabDocument, SCENE_RUNTIME_SCHEMA_VERSION,
        SceneComponentKind, SceneDocument, SceneDocumentError,
    },
    light::{MAX_PUNCTUAL_LIGHTS, ModelLight, ModelLightBinding, ModelLighting, PunctualLight},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use serde_json::json;

const MODEL_V1: &str = include_str!("fixtures/model-v1.json");
// Fixed legacy representation: its intensity and range have no new physical units.
const LEGACY_POINT: &str =
    r#"{"component":"light","kind":"point","color":[0.125,0.5,1.0],"intensity":7.25,"range":12.0}"#;

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn old_model() -> ModelAsset {
    let AssetData::Model(model) = AssetDocument::decode(MODEL_V1.as_bytes()).unwrap().data else {
        unreachable!()
    };
    model
}

fn directional() -> PunctualLight {
    PunctualLight::Directional {
        color_linear: [1.0, 0.5, 0.125],
        illuminance_lux: 12_000.0,
    }
}

fn point() -> PunctualLight {
    PunctualLight::Point {
        color_linear: [0.125, 0.5, 1.0],
        intensity_candela: 80.0,
        range_meters: Some(12.0),
    }
}

#[test]
fn spot_publishes_as_model_v4_and_old_model_versions_reject_it() {
    let spot = PunctualLight::Spot {
        color_linear: [1.0; 3],
        intensity_candela: 1000.0,
        range_meters: Some(20.0),
        inner_cone_angle_rad: 0.0,
        outer_cone_angle_rad: std::f64::consts::FRAC_PI_2,
    };
    spot.validate().unwrap();
    let mut model = model_with_lights();
    model.lighting.as_mut().unwrap().lights[0].light = spot;
    let document = AssetDocument::new(AssetData::Model(model));
    assert_eq!(document.schema_version, 4);
    let bytes = document.encode().unwrap();
    assert_eq!(AssetDocument::decode(&bytes).unwrap(), document);
    let mut mislabeled = document;
    mislabeled.schema_version = 2;
    assert!(
        mislabeled.encode().is_err(),
        "Model v2 cannot claim Spot capability"
    );
}

fn model_with_lights() -> ModelAsset {
    let mut model = old_model();
    model.nodes.push(ModelNode {
        id: local("node:fill"),
        name: "Fill placement".into(),
        parent: Some(model.nodes[0].id.clone()),
        transform: Transform {
            translation: [2.0, 3.0, 4.0],
            ..Transform::default()
        },
        mesh: None,
    });
    model.lighting = Some(ModelLighting {
        lights: vec![
            ModelLight {
                id: local("light:key"),
                name: "Key".into(),
                light: directional(),
            },
            ModelLight {
                id: local("light:fill"),
                name: "Fill".into(),
                light: point(),
            },
        ],
        bindings: vec![
            ModelLightBinding {
                node: model.nodes[0].id.clone(),
                light: local("light:key"),
            },
            ModelLightBinding {
                node: local("node:fill"),
                light: local("light:fill"),
            },
        ],
    });
    model
}

#[test]
fn fixed_v1_model_and_legacy_light_keep_their_schema_and_identities() {
    let document = AssetDocument::decode(MODEL_V1.as_bytes()).unwrap();
    assert_eq!(document.schema_version, 1);
    assert_eq!(
        serde_json::to_vec(&document).unwrap(),
        MODEL_V1.trim().as_bytes()
    );
    let bytes = document.encode().unwrap();
    assert_eq!(bytes, serde_json::to_vec_pretty(&document).unwrap());
    let reopened = AssetDocument::decode(&bytes).unwrap();
    assert_eq!(reopened, document);
    assert_eq!(reopened.encode().unwrap(), bytes);
    let model = old_model();
    assert!(model.lighting.is_none());
    let rebuilt = AssetDocument::new(AssetData::Model(model));
    assert_eq!(rebuilt, document);
    assert!(
        !String::from_utf8(rebuilt.encode().unwrap())
            .unwrap()
            .contains("lighting")
    );

    let legacy: SceneComponentKind = serde_json::from_str(LEGACY_POINT).unwrap();
    assert_eq!(serde_json::to_string(&legacy).unwrap(), LEGACY_POINT);
    assert_eq!(
        legacy,
        SceneComponentKind::Light {
            kind: LightKind::Point,
            color: [0.125, 0.5, 1.0],
            intensity: 7.25,
            range: 12.0,
        }
    );
}

#[test]
fn v1_cannot_smuggle_lighting_and_v2_cannot_omit_its_extension() {
    let original: serde_json::Value = serde_json::from_str(MODEL_V1).unwrap();
    for extension in [
        serde_json::Value::Null,
        json!({"lights": [], "bindings": []}),
        serde_json::to_value(model_with_lights().lighting.unwrap()).unwrap(),
    ] {
        let mut forged = original.clone();
        forged["data"]["value"]["lighting"] = extension;
        assert!(AssetDocument::decode(&serde_json::to_vec(&forged).unwrap()).is_err());
    }
    let mut missing = original.clone();
    missing["schema_version"] = 2.into();
    assert!(AssetDocument::decode(&serde_json::to_vec(&missing).unwrap()).is_err());
    missing["data"]["value"]["lighting"] = serde_json::Value::Null;
    assert!(AssetDocument::decode(&serde_json::to_vec(&missing).unwrap()).is_err());

    let mut empty_extension = old_model();
    empty_extension.lighting = Some(ModelLighting::default());
    let explicit_v2 = AssetDocument::new(AssetData::Model(empty_extension));
    assert_eq!(explicit_v2.schema_version, 2);
    assert_eq!(
        AssetDocument::decode(&explicit_v2.encode().unwrap()).unwrap(),
        explicit_v2
    );
}

#[test]
fn physical_values_reject_non_finite_negative_and_invalid_color_or_range() {
    for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            PunctualLight::Directional {
                color_linear: [1.0; 3],
                illuminance_lux: bad,
            }
            .validate()
            .is_err()
        );
        assert!(
            PunctualLight::Point {
                color_linear: [1.0; 3],
                intensity_candela: bad,
                range_meters: None,
            }
            .validate()
            .is_err()
        );
    }
    for bad in [-0.001, 1.001, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for channel in 0..3 {
            let mut color = [0.5; 3];
            color[channel] = bad;
            assert!(
                PunctualLight::Directional {
                    color_linear: color,
                    illuminance_lux: 1.0,
                }
                .validate()
                .is_err()
            );
            assert!(
                PunctualLight::Point {
                    color_linear: color,
                    intensity_candela: 1.0,
                    range_meters: None,
                }
                .validate()
                .is_err()
            );
        }
    }
    for range in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            PunctualLight::Point {
                color_linear: [0.0, 0.5, 1.0],
                intensity_candela: 0.0,
                range_meters: Some(range),
            }
            .validate()
            .is_err()
        );
    }
    // Disabled lights and an absent range are valid author states, not invalid data.
    PunctualLight::Directional {
        color_linear: [0.0, 0.5, 1.0],
        illuminance_lux: 0.0,
    }
    .validate()
    .unwrap();
    for range_meters in [None, Some(0.001)] {
        PunctualLight::Point {
            color_linear: [0.0, 0.5, 1.0],
            intensity_candela: 0.0,
            range_meters,
        }
        .validate()
        .unwrap();
    }
}

#[test]
fn serialized_physical_units_cannot_be_silently_swapped_or_ignored() {
    for light in [directional(), point()] {
        let bytes = serde_json::to_vec(&light).unwrap();
        assert_eq!(
            serde_json::from_slice::<PunctualLight>(&bytes).unwrap(),
            light
        );
    }
    for invalid in [
        json!({"type":"directional", "color_linear":[1,1,1], "intensity_candela":10}),
        json!({"type":"point", "color_linear":[1,1,1], "illuminance_lux":10, "range_meters":null}),
        json!({"type":"directional", "color_linear":[1,1,1], "illuminance_lux":10, "range_meters":5}),
        json!({"type":"point", "color_linear":[1,1,1], "intensity_candela":10, "range_meters":5, "intensity":1}),
    ] {
        assert!(serde_json::from_value::<PunctualLight>(invalid).is_err());
    }
}

#[test]
fn model_v2_roundtrip_and_array_reordering_preserve_light_identity() {
    let mut model = model_with_lights();
    let original_nodes = model.nodes.clone();
    let document = AssetDocument::new(AssetData::Model(model.clone()));
    assert_eq!(document.schema_version, 2);
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );

    model.nodes.reverse();
    let lighting = model.lighting.as_mut().unwrap();
    lighting.lights.reverse();
    lighting.bindings.reverse();
    model.validate().unwrap();
    for binding in &model.lighting.as_ref().unwrap().bindings {
        let node = model
            .nodes
            .iter()
            .find(|node| node.id == binding.node)
            .unwrap();
        let before = original_nodes.iter().find(|old| old.id == node.id).unwrap();
        assert_eq!(node, before);
        let light = model
            .lighting
            .as_ref()
            .unwrap()
            .lights
            .iter()
            .find(|light| light.id == binding.light)
            .unwrap();
        assert_eq!(
            light.light,
            if node.id == local("node:fill") {
                point()
            } else {
                directional()
            }
        );
    }
    // One light definition may be placed on distinct nodes; node identity is the binding key.
    let lighting = model.lighting.as_mut().unwrap();
    lighting.bindings[0].light = lighting.bindings[1].light.clone();
    model.validate().unwrap();
}

#[test]
fn model_light_ids_share_the_model_namespace_and_bindings_require_exact_members() {
    let baseline = model_with_lights();
    for collision in [
        "node:root",
        "mesh:triangle",
        "slot:surface",
        "primitive:surface",
        "light:fill",
    ] {
        let mut invalid = baseline.clone();
        invalid.lighting.as_mut().unwrap().lights[0].id = local(collision);
        assert!(
            invalid.validate().is_err(),
            "accepted light identity collision: {collision}"
        );
    }
    for invalid_node in ["node:missing", "mesh:triangle", "light:key"] {
        let mut invalid = baseline.clone();
        invalid.lighting.as_mut().unwrap().bindings[0].node = local(invalid_node);
        assert!(
            invalid.validate().is_err(),
            "accepted non-node target: {invalid_node}"
        );
    }
    for invalid_light in ["light:missing", "node:root", "slot:surface"] {
        let mut invalid = baseline.clone();
        invalid.lighting.as_mut().unwrap().bindings[0].light = local(invalid_light);
        assert!(
            invalid.validate().is_err(),
            "accepted non-light reference: {invalid_light}"
        );
    }
    let mut duplicate_node = baseline.clone();
    let lighting = duplicate_node.lighting.as_mut().unwrap();
    lighting.bindings[1].node = lighting.bindings[0].node.clone();
    assert!(duplicate_node.validate().is_err());
    let mut duplicate_binding = baseline.clone();
    let lighting = duplicate_binding.lighting.as_mut().unwrap();
    lighting.bindings.push(lighting.bindings[0].clone());
    assert!(duplicate_binding.validate().is_err());
    for name in [" ".to_owned(), "bad\nname".to_owned(), "x".repeat(257)] {
        let mut invalid = baseline.clone();
        invalid.lighting.as_mut().unwrap().lights[0].name = name;
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn model_light_budget_is_checked_without_truncating_the_source_definitions() {
    let mut model = model_with_lights();
    let lighting = model.lighting.as_mut().unwrap();
    while lighting.lights.len() < MAX_PUNCTUAL_LIGHTS {
        let index = lighting.lights.len();
        lighting.lights.push(ModelLight {
            id: local(&format!("light:extra-{index}")),
            name: format!("Extra {index}"),
            light: point(),
        });
    }
    model.validate().unwrap();
    model.lighting.as_mut().unwrap().lights.push(ModelLight {
        id: local("light:over-budget"),
        name: "Over budget".into(),
        light: point(),
    });
    let before = model.clone();
    assert!(model.validate().is_err());
    assert_eq!(model, before);
    assert_eq!(
        model.lighting.unwrap().lights.len(),
        MAX_PUNCTUAL_LIGHTS + 1
    );
}

#[test]
fn punctual_components_require_scene_v3_and_keep_validation_on_reopen() {
    let mut ids = SequenceIdGenerator::new(74_000_000);
    let mut scene = SceneDocument::new("Physical light gate");
    let entity = scene.create_entity(&mut ids, None, "Lamp").unwrap();
    let component = scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::PunctualLight { light: point() },
        )
        .unwrap();
    for version in [1, 2] {
        scene.schema_version = version;
        let bytes = serde_json::to_vec(&scene).unwrap();
        let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(reopened.validate(), Err(SceneDocumentError::InvalidLight));
        assert!(reopened.migrate_runtime().is_err());
        assert_eq!(serde_json::to_vec(&reopened).unwrap(), bytes);
    }
    scene.schema_version = SCENE_RUNTIME_SCHEMA_VERSION;
    scene.validate().unwrap();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, scene);
    assert_eq!(reopened.migrate_runtime().unwrap(), None);
    assert_eq!(reopened.migrate_material_bindings().unwrap(), None);

    let invalid_light = PunctualLight::Point {
        color_linear: [1.0; 3],
        intensity_candela: 5.0,
        range_meters: Some(0.0),
    };
    scene.components.get_mut(&component).unwrap().kind = SceneComponentKind::PunctualLight {
        light: invalid_light.clone(),
    };
    assert_eq!(scene.validate(), Err(SceneDocumentError::InvalidLight));
    let mut model = model_with_lights();
    model.lighting.as_mut().unwrap().lights[0].light = invalid_light;
    assert!(
        AssetDocument::new(AssetData::Model(model))
            .encode()
            .is_err()
    );
}

#[test]
fn runtime_scene_upgrade_preserves_legacy_units_ids_and_v2_bindings() {
    for version in [1, 2] {
        let mut ids = SequenceIdGenerator::new(75_000_000 + version as u128 * 1_000);
        let mut scene = SceneDocument::new("Legacy scene");
        let root = scene.create_entity(&mut ids, None, "Assembly").unwrap();
        let child = scene
            .create_entity(&mut ids, Some(root), "Legacy lamp")
            .unwrap();
        let legacy = scene
            .add_component(&mut ids, child, serde_json::from_str(LEGACY_POINT).unwrap())
            .unwrap();
        scene.schema_version = version;
        if version == 2 {
            let model = ids.generate();
            scene
                .add_component(
                    &mut ids,
                    root,
                    SceneComponentKind::MeshRenderer {
                        model,
                        materials: Vec::new(),
                        material_bindings: vec![MeshMaterialBinding {
                            model,
                            slot: local("slot:surface"),
                            material: None,
                        }],
                        cast_shadows: true,
                        receive_shadows: false,
                    },
                )
                .unwrap();
        }
        scene.validate().unwrap();
        let before = serde_json::to_vec(&scene).unwrap();
        let upgraded = scene.migrate_runtime().unwrap().unwrap();
        let mut expected = scene.clone();
        expected.schema_version = SCENE_RUNTIME_SCHEMA_VERSION;
        assert_eq!(upgraded, expected);
        assert_eq!(
            serde_json::to_string(&upgraded.components[&legacy].kind).unwrap(),
            LEGACY_POINT
        );
        assert_eq!(serde_json::to_vec(&scene).unwrap(), before);
        assert_eq!(upgraded.migrate_runtime().unwrap(), None);
        assert_eq!(upgraded.migrate_material_bindings().unwrap(), None);
        let reopened: SceneDocument =
            serde_json::from_slice(&serde_json::to_vec(&upgraded).unwrap()).unwrap();
        reopened.validate().unwrap();
        assert_eq!(reopened, upgraded);
    }
}

#[test]
fn runtime_prefab_upgrade_preserves_definition_identity_and_legacy_light_values() {
    for version in [1, 2] {
        let mut ids = SequenceIdGenerator::new(76_000_000 + version as u128 * 1_000);
        let mut prefab = PrefabDocument::new(ids.generate(), "Legacy light definition");
        let child = prefab
            .scene
            .create_entity(&mut ids, Some(prefab.root), "Lamp")
            .unwrap();
        let legacy = prefab
            .scene
            .add_component(&mut ids, child, serde_json::from_str(LEGACY_POINT).unwrap())
            .unwrap();
        prefab.schema_version = version;
        prefab.scene.schema_version = version;
        prefab.validate().unwrap();
        let before = serde_json::to_vec(&prefab).unwrap();
        let upgraded = prefab.migrate_runtime().unwrap().unwrap();
        let mut expected = prefab.clone();
        expected.schema_version = SCENE_RUNTIME_SCHEMA_VERSION;
        expected.scene.schema_version = SCENE_RUNTIME_SCHEMA_VERSION;
        assert_eq!(upgraded, expected);
        assert_eq!(upgraded.root, prefab.root);
        assert_eq!(
            serde_json::to_string(&upgraded.scene.components[&legacy].kind).unwrap(),
            LEGACY_POINT
        );
        assert_eq!(serde_json::to_vec(&prefab).unwrap(), before);
        assert_eq!(upgraded.migrate_runtime().unwrap(), None);
        assert_eq!(upgraded.migrate_material_bindings().unwrap(), None);
        let reopened: PrefabDocument =
            serde_json::from_slice(&serde_json::to_vec(&upgraded).unwrap()).unwrap();
        reopened.validate().unwrap();
        assert_eq!(reopened, upgraded);
    }
}

#[test]
fn runtime_upgrade_cannot_guess_legacy_materials_or_repair_mismatched_prefab_versions() {
    let mut ids = SequenceIdGenerator::new(77_000_000);
    let mut prefab = PrefabDocument::new(ids.generate(), "Legacy positional material");
    let model = ids.generate();
    let material = ids.generate();
    prefab
        .scene
        .add_component(
            &mut ids,
            prefab.root,
            SceneComponentKind::MeshRenderer {
                model,
                materials: vec![material],
                material_bindings: Vec::new(),
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    prefab.validate().unwrap();
    let before = serde_json::to_vec(&prefab).unwrap();
    assert_eq!(
        prefab.scene.migrate_runtime(),
        Err(SceneDocumentError::LegacyMaterialMigration)
    );
    assert!(prefab.migrate_runtime().is_err());
    assert_eq!(serde_json::to_vec(&prefab).unwrap(), before);

    let original = PrefabDocument::new(ids.generate(), "Mismatched schema");
    for (outer, inner) in [(1, 3), (3, 1), (2, 3), (3, 2)] {
        let mut invalid = original.clone();
        invalid.schema_version = outer;
        invalid.scene.schema_version = inner;
        let before = serde_json::to_vec(&invalid).unwrap();
        assert!(invalid.migrate_runtime().is_err());
        assert_eq!(serde_json::to_vec(&invalid).unwrap(), before);
    }
}
