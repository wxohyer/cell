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

#[test]
fn fire_motion_uses_curve_transform_and_tapers_at_fixed_steps() {
    use crate::effects::{FirePathSampler, ops};
    let mut doc = AssetDocument::decode(include_bytes!("../fixtures/campfire.fx")).unwrap();
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    let index = ops::add_scene_path(asset, false).unwrap();
    let path = &mut asset.paths[index];
    path.transform.translation = [1., 2., 3.];
    let origin = path.segments[0][0];
    let path_id = path.id.clone();
    let object = &mut asset.systems[0].fire_mut().unwrap().objects[0];
    let FireObjectKind::Emitter(e) = &mut object.kind else {
        unreachable!()
    };
    e.shape = FireShape::Sphere;
    e.radius = 0.25;
    object.motion = Some(FirePathMotion {
        path: path_id,
        window: [12, 132],
        progress: Vec::new(),
        end_scale: 0.4,
    });
    let object_id = object.id.clone();
    let sampler = FirePathSampler::new(asset, asset.systems[0].fire().unwrap());
    let at = |step| sampler.sample(&object_id, step).unwrap();
    assert!(!at(5).2);
    assert!(at(6).2);
    assert_eq!(
        at(6).0,
        std::array::from_fn(|i| (origin[i] + (i + 1) as f64) as f32)
    );
    assert_eq!(at(6).1, 0.25);
    assert!((at(36).1 - 0.175).abs() < 1e-6);
    assert!((at(66).1 - 0.1).abs() < 1e-6);
    assert!(!at(66).2);
    assert_eq!(at(6), at(6 + u64::from(asset.duration_ticks) / 2));
    assert!(ops::delete_path(asset, index).is_err());
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    let object = &mut asset.systems[0].fire_mut().unwrap().objects[0];
    let FireObjectKind::Emitter(e) = &mut object.kind else {
        unreachable!()
    };
    e.shape = FireShape::Disk;
    object.motion.as_mut().unwrap().progress = vec![0., 0.25, 1.];
    asset.validate().unwrap();
    let disk = FirePathSampler::new(asset, asset.systems[0].fire().unwrap());
    assert_eq!(disk.sample(&object_id, 36).unwrap().0, at(21).0);
    asset.systems[0].fire_mut().unwrap().objects[0]
        .motion
        .as_mut()
        .unwrap()
        .progress[1] = 2.;
    assert!(asset.validate().is_err());
    asset.systems[0].fire_mut().unwrap().objects[0]
        .motion
        .as_mut()
        .unwrap()
        .progress
        .clear();
    asset.paths.clear();
    assert!(asset.validate().is_err());
}

#[test]
fn moving_fire_collider_and_ramp_round_trip_and_follow_the_same_clock() {
    use crate::effects::{FirePathSampler, ForceEmitter, ops};
    let mut doc = AssetDocument::decode(include_bytes!("../fixtures/campfire.fx")).unwrap();
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    asset.duration_ticks = 480;
    let path = ops::add_scene_path(asset, false).unwrap();
    let i = ops::add_collider(asset, ops::ColliderPrimitive::Box).unwrap();
    asset.colliders[i].motion = Some(FirePathMotion {
        path: asset.paths[path].id.clone(),
        window: [0, 480],
        progress: vec![0., 1., 0.],
        end_scale: 1.,
    });
    let target = ForceEmitter::Fire {
        system: asset.systems[0].id.clone(),
        object: asset.systems[0].fire().unwrap().objects[0].id.clone(),
    };
    asset.set_collider_selected(i, target, true).unwrap();
    let sim = asset.systems[0].fire_mut().unwrap();
    let initial = (sim.flame.color, sim.flame.brightness);
    let ramp = FireColorRamp {
        window: [240, 460],
        color: [0.3, 0.01, 0.],
        brightness: 0.2,
    };
    sim.color_ramp = Some(ramp);
    asset.validate().unwrap();
    let groups = asset.projected_fire_groups(0);
    let sampler = FirePathSampler::new(asset, &groups[0]);
    assert_eq!(sampler.appearance(120), Some(initial));
    assert_eq!(sampler.appearance(230), Some((ramp.color, ramp.brightness)));
    assert_ne!(sampler.appearance(175), Some(initial));
    let id = &asset.colliders[i].id;
    assert_eq!(
        sampler.sample(id, 0).unwrap().0,
        sampler.sample(id, 240).unwrap().0
    );
    assert_ne!(
        asset.fire_collider_position(i, 0.),
        asset.fire_collider_position(i, 2.)
    );
    assert_eq!(
        asset.fire_collider_position(i, 1.),
        asset.fire_collider_position(i, 3.)
    );
    drop(groups);
    assert!(ops::delete_path(asset, path).is_err());
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    asset.colliders[i].motion.as_mut().unwrap().progress[1] = 1.2;
    assert!(asset.validate().is_err());
}

#[test]
fn shared_fire_stages_sample_exact_ticks_and_reject_ambiguous_tracks() {
    use crate::effects::{FirePathSampler, PlayMode};
    let mut doc = AssetDocument::decode(include_bytes!("../fixtures/campfire.fx")).unwrap();
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    asset.duration_ticks = 960;
    asset.play_mode = PlayMode::Periodic;
    let d = asset.systems[0].fire_mut().unwrap();
    let base = FireStage::initial(d);
    let cold = FireStage {
        tick: 240,
        brightness: 0.1,
        ..base
    };
    let hot = FireStage {
        tick: 480,
        brightness: 1.1,
        ..base
    };
    d.stages = vec![cold, hot];
    let sample = FirePathSampler::new(asset, asset.systems[0].fire().unwrap());
    assert_eq!(sample.stage(120), Some(cold));
    assert!((sample.stage(180).unwrap().brightness - 0.6).abs() < 1e-5);
    assert_eq!(sample.stage(240), Some(hot));
    assert_eq!(sample.stage(480), Some(base));
    asset.validate().unwrap();
    let mut bad = asset.clone();
    bad.systems[0].fire_mut().unwrap().stages.push(hot);
    assert!(bad.validate().is_err());
    bad.systems[0].fire_mut().unwrap().stages[2].tick = 961;
    assert!(bad.validate().is_err());
    let encoded = doc.encode().unwrap();
    assert_eq!(AssetDocument::decode(&encoded).unwrap(), doc);
}
