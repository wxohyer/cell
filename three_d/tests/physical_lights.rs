use cell_3d::{
    asset::{AssetData, AssetDocument, LocalId, ModelAsset, ModelNode, Transform},
    document::{SceneComponentKind, SceneDocument, SceneDocumentError},
    light::{MAX_PUNCTUAL_LIGHTS, ModelLight, ModelLightBinding, ModelLighting, PunctualLight},
};
use cell_id::SequenceIdGenerator;
use serde_json::json;

const MODEL_V1: &str = include_str!("fixtures/model-v1.json");
// Fixed legacy representation: its intensity and range have no new physical units.
const LEGACY_POINT: &str =
    r#"{"component":"light","kind":"point","color":[0.125,0.5,1.0],"intensity":7.25,"range":12.0}"#;

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn base_model() -> ModelAsset {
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
fn spot_publishes_in_current_model_and_unknown_versions_reject_it() {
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
    assert_eq!(document.schema_version, 1);
    let bytes = document.encode().unwrap();
    assert_eq!(AssetDocument::decode(&bytes).unwrap(), document);
    let mut mislabeled = document;
    mislabeled.schema_version = 2;
    assert!(
        mislabeled.encode().is_err(),
        "unknown Model schema is rejected even with valid Spot data"
    );
}

fn model_with_lights() -> ModelAsset {
    let mut model = base_model();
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
fn current_model_keeps_identity_and_rejects_unitless_old_light() {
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
    let model = base_model();
    assert!(model.lighting.is_none());
    let rebuilt = AssetDocument::new(AssetData::Model(model));
    assert_eq!(rebuilt, document);
    assert!(
        !String::from_utf8(rebuilt.encode().unwrap())
            .unwrap()
            .contains("lighting")
    );

    assert!(serde_json::from_str::<SceneComponentKind>(LEGACY_POINT).is_err());
}

#[test]
fn current_optional_lighting_preserves_absence_but_rejects_explicit_null() {
    let original: serde_json::Value = serde_json::from_str(MODEL_V1).unwrap();
    let mut null = original.clone();
    null["data"]["value"]["lighting"] = serde_json::Value::Null;
    assert!(AssetDocument::decode(&serde_json::to_vec(&null).unwrap()).is_err());
    let mut empty = base_model();
    empty.lighting = Some(ModelLighting::default());
    for model in [empty, model_with_lights()] {
        let document = AssetDocument::new(AssetData::Model(model));
        assert_eq!(document.schema_version, 1);
        assert_eq!(
            AssetDocument::decode(&document.encode().unwrap()).unwrap(),
            document
        );
    }
    for version in [0, 2, 3, 4, 99] {
        let mut value = original.clone();
        value["schema_version"] = version.into();
        assert!(AssetDocument::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    }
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
fn current_model_roundtrip_and_array_reordering_preserve_light_identity() {
    let mut model = model_with_lights();
    let original_nodes = model.nodes.clone();
    let document = AssetDocument::new(AssetData::Model(model.clone()));
    assert_eq!(document.schema_version, 1);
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
fn canonical_scene_light_components_keep_unit_validation_and_identity_on_reopen() {
    use cell_3d::light::{DirectionalLight, PointLight, SpotLight};
    for component_kind in [
        SceneComponentKind::PointLight(PointLight {
            color_linear: [0.125, 0.5, 1.0],
            intensity_candela: 80.0,
            range_meters: Some(12.0),
        }),
        SceneComponentKind::DirectionalLight(DirectionalLight {
            color_linear: [1.0, 0.5, 0.125],
            illuminance_lux: 12_000.0,
        }),
        SceneComponentKind::SpotLight(SpotLight {
            color_linear: [1.0; 3],
            intensity_candela: 1000.0,
            range_meters: Some(20.0),
            inner_cone_angle_rad: 0.0,
            outer_cone_angle_rad: std::f64::consts::FRAC_PI_2,
        }),
    ] {
        let mut ids = SequenceIdGenerator::new(74_000_000);
        let mut scene = SceneDocument::new("Physical light");
        let entity = scene.create_entity(&mut ids, None, "Lamp").unwrap();
        let component = scene
            .add_component(&mut ids, entity, component_kind.clone())
            .unwrap();
        scene.validate().unwrap();
        let bytes = serde_json::to_vec(&scene).unwrap();
        let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
        reopened.validate().unwrap();
        assert_eq!(reopened, scene);
        assert_eq!(reopened.components[&component].entity, entity);
        assert_eq!(reopened.components[&component].kind, component_kind);
        let mut invalid = scene.clone();
        match &mut invalid.components.get_mut(&component).unwrap().kind {
            SceneComponentKind::PointLight(v) => v.range_meters = Some(0.0),
            SceneComponentKind::DirectionalLight(v) => v.illuminance_lux = -1.0,
            SceneComponentKind::SpotLight(v) => {
                v.inner_cone_angle_rad = v.outer_cone_angle_rad + 0.1
            }
            _ => unreachable!(),
        }
        assert_eq!(invalid.validate(), Err(SceneDocumentError::InvalidLight));
        assert_eq!(
            serde_json::to_vec(&scene).unwrap(),
            bytes,
            "a rejected candidate does not rewrite the confirmed author"
        );
    }
    let invalid = PunctualLight::Point {
        color_linear: [1.; 3],
        intensity_candela: 5.,
        range_meters: Some(0.),
    };
    let mut model = model_with_lights();
    model.lighting.as_mut().unwrap().lights[0].light = invalid;
    assert!(
        AssetDocument::new(AssetData::Model(model))
            .encode()
            .is_err()
    );
}

#[test]
fn current_header_cannot_wrap_retired_generic_or_unitless_scene_light_tags() {
    use cell_3d::{document::PrefabDocument, light::PointLight};
    use cell_id::IdGeneratorExt;
    let mut ids = SequenceIdGenerator::new(74_010_000);
    let mut scene = SceneDocument::new("Current lights");
    let entity = scene.create_entity(&mut ids, None, "Lamp").unwrap();
    let component = scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::PointLight(PointLight {
                color_linear: [1.; 3],
                intensity_candela: 10.,
                range_meters: None,
            }),
        )
        .unwrap();
    let bytes = serde_json::to_vec(&scene).unwrap();
    for old_kind in [
        serde_json::from_str::<serde_json::Value>(LEGACY_POINT).unwrap(),
        json!({"component":"punctual_light","light":point()}),
    ] {
        let mut wrapped: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wrapped["format_generation"], "cell-baseline-1");
        assert_eq!(wrapped["schema_version"], 1);
        wrapped["components"][component.to_string()]["kind"] = old_kind.clone();
        assert!(
            serde_json::from_slice::<SceneDocument>(&serde_json::to_vec(&wrapped).unwrap())
                .is_err()
        );
        let mut prefab = PrefabDocument::new(ids.generate(), "Current prefab");
        let root = prefab.root;
        let light = prefab
            .scene
            .add_component(&mut ids, root, scene.components[&component].kind.clone())
            .unwrap();
        let before = serde_json::to_vec(&prefab).unwrap();
        let mut wrapped: serde_json::Value = serde_json::from_slice(&before).unwrap();
        wrapped["scene"]["components"][light.to_string()]["kind"] = old_kind;
        assert!(
            serde_json::from_slice::<PrefabDocument>(&serde_json::to_vec(&wrapped).unwrap())
                .is_err()
        );
        assert_eq!(serde_json::to_vec(&prefab).unwrap(), before);
    }
    assert_eq!(serde_json::to_vec(&scene).unwrap(), bytes);
    assert_eq!(
        serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
        scene
    );
}
