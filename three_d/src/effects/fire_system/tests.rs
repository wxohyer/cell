use super::*;
use crate::asset::{AssetData, AssetDocument, AssetError};
use serde_json::{Value, json};

fn id(name: &str) -> LocalId {
    LocalId::new(name).unwrap()
}

#[test]
fn all_presets_are_standalone_typed_systems_in_the_asset_codec() {
    let mut document = AssetDocument::decode(include_bytes!("../fixtures/campfire.fx")).unwrap();
    for &preset in FirePreset::ALL {
        let sim = preset.build();
        assert!(!sim.objects.is_empty());
        sim.validate().unwrap();
        let AssetData::Effect(effect) = &mut document.data else {
            panic!("营火样本应为 Effect")
        };
        *effect.systems[0].fire_mut().unwrap() = sim;
        let bytes = document.encode().unwrap();
        assert_eq!(
            AssetDocument::decode(&bytes).unwrap(),
            document,
            "{preset:?}"
        );
        assert!(document.references().is_empty());
    }
}

#[test]
fn strict_shape_and_optional_fields_do_not_admit_invalid_fallbacks() {
    let json = serde_json::to_value(FireSimulationDefinition::default()).unwrap();
    for (key, value) in [
        ("shape", json!("cone")),
        ("type", json!("spark")),
        ("velocity", Value::Null),
        ("unknown", json!(0)),
    ] {
        let mut invalid = json.clone();
        invalid["objects"][0]["kind"][key] = value;
        assert!(
            serde_json::from_value::<FireSimulationDefinition>(invalid).is_err(),
            "{key}"
        );
    }
    let mut missing = json;
    missing["grid"]
        .as_object_mut()
        .unwrap()
        .remove("scalar_correction");
    assert!(serde_json::from_value::<FireSimulationDefinition>(missing).is_err());
}

#[test]
fn validate_inactive_modes_hidden_objects_and_cross_parameter_limits() {
    let mut sim = FireSimulationDefinition::default();
    sim.grid.max_voxels = 262_145;
    assert!(matches!(sim.validate(), Err(AssetError::Budget)));
    sim.grid.max_voxels = 4096;
    sim.grid.brick_size = FireBrickSize::ThirtyTwo;
    assert!(matches!(sim.validate(), Err(AssetError::Budget)));
    sim.grid.max_voxels = 32_u32.pow(3);
    sim.validate().unwrap();
    sim.objects[0].enabled = false;
    let FireObjectKind::Emitter(emitter) = &mut sim.objects[0].kind else {
        unreachable!()
    };
    emitter.burst.variation_period = f32::NAN;
    assert!(sim.validate().is_err());
    sim.objects[0].kind = FireObjectKind::Emitter(FireEmitter {
        velocity: Some(FireVelocity {
            direction: [0.0; 3],
            speed: 1.0,
        }),
        ..Default::default()
    });
    assert!(sim.validate().is_err());
    sim.objects.clear();
    sim.validate().unwrap();
    sim.smoke.color[2] = f32::INFINITY;
    assert!(sim.validate().is_err());
}

#[test]
fn force_scope_uses_identity_and_never_expands_to_global_on_detach() {
    let mut sim = FireSimulationDefinition::default();
    let emitter_id = sim.objects[0].id.clone();
    let scoped = |targets| {
        FireObject::new(
            id("wind"),
            "局部风",
            FireObjectKind::Force(FireForce {
                targets: Some(targets),
                ..Default::default()
            }),
        )
    };
    sim.objects.insert(0, scoped(vec![emitter_id.clone()]));
    sim.validate().unwrap();
    for targets in [
        vec![id("wind")],
        vec![id("unknown")],
        vec![emitter_id.clone(); 2],
    ] {
        sim.objects[0] = scoped(targets);
        assert!(sim.validate().is_err());
    }
    sim.objects[0] = scoped(vec![emitter_id.clone()]);
    let FireObjectKind::Emitter(value) = &mut sim.objects[1].kind else {
        unreachable!()
    };
    value.burst_mode = true;
    assert!(sim.validate().is_err());
    sim.detach_emitter(&emitter_id);
    assert_eq!(sim.objects[0], scoped(vec![]));
    sim.validate().unwrap();
    sim.objects.push(sim.objects[0].clone());
    assert!(sim.validate().is_err());
}

#[test]
fn surface_sampling_budget_counts_scoped_force_visits() {
    let mut sim = FireSimulationDefinition::default();
    sim.grid.voxel_size = 0.005;
    let target = sim.objects[0].id.clone();
    for index in 0..30 {
        sim.objects.push(FireObject::new(
            id(&format!("wind-{index}")),
            "风",
            FireObjectKind::Force(FireForce {
                targets: Some(vec![target.clone()]),
                ..Default::default()
            }),
        ));
    }
    assert!(matches!(sim.validate(), Err(AssetError::Budget)));
    sim.objects.pop();
    sim.validate().unwrap();
    sim.objects.clear();
    for index in 0..=MAX_FIRE_OBJECTS {
        sim.objects.push(FireObject::new(
            id(&format!("solid-{index}")),
            "盒体",
            FireObjectKind::Collider(FireCollider::default()),
        ));
    }
    assert!(matches!(sim.validate(), Err(AssetError::Budget)));
}
