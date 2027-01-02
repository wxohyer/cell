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
        initial_trail: None,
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
        initial_trail: None,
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
fn live_path_progress_samples_curve_distance_without_restarting_or_retiming_emission() {
    use crate::effects::{EffectControls, EffectInstance, FirePathSampler, ops};
    use crate::runtime::TimeSample;

    let doc = AssetDocument::decode(include_bytes!("../fixtures/campfire.fx")).unwrap();
    let AssetData::Effect(mut asset) = doc.data else {
        unreachable!()
    };
    let system = asset.systems[0].id.clone();
    let source = asset.systems[0].fire().unwrap().objects[0].id.clone();
    let mut controls = EffectControls::default();
    assert!(
        controls
            .set_fire_emitter_path_progress(&asset, &system, &source, 0.5)
            .is_err()
    );

    let index = ops::add_default_path(&mut asset).unwrap();
    let path = &mut asset.paths[index];
    // The midpoint of this symmetric arc is above the chord between its endpoints.
    path.segments[0] = [[0., 0., 0.], [0., 2., 0.], [2., 2., 0.], [2., 0., 0.]];
    path.transform.translation = [1., 2., 3.];
    let object = &mut asset.systems[0].fire_mut().unwrap().objects[0];
    let FireObjectKind::Emitter(emitter) = &mut object.kind else {
        unreachable!()
    };
    emitter.shape = FireShape::Sphere;
    emitter.radius = 0.25;
    object.motion = Some(FirePathMotion {
        path: path.id.clone(),
        window: [12, 132],
        progress: vec![0., 0.25, 1.],
        end_scale: 0.5,
        initial_trail: None,
    });
    let program = asset.compile().unwrap();
    let draw = |c: &EffectControls| {
        program
            .evaluate_controlled(
                TimeSample::from_ticks(72., 1).unwrap(),
                &EffectInstance::default(),
                c,
            )
            .unwrap()
            .fire
            .remove(0)
    };
    let base = draw(&controls);
    let authored = &base.path_sampler;
    assert!(!authored.has_progress_overrides());
    assert!(!controls.is_fire_emitter_overridden(&system, &source));
    controls
        .set_fire_emitter_path_progress(&asset, &system, &source, 0.)
        .unwrap();
    assert!(controls.is_fire_emitter_overridden(&system, &source));
    let start = draw(&controls);
    controls
        .set_fire_emitter_path_progress(&asset, &system, &source, 1.)
        .unwrap();
    let end = draw(&controls);
    assert_eq!(start.definition, base.definition);
    assert_eq!(end.request_generation, base.request_generation);
    let a = &start.path_sampler;
    let b = &end.path_sampler;
    assert!(b.has_progress_overrides());
    assert!(a.same_paths(b) && b.same_paths(authored));
    assert_ne!(a, b);
    let pose = |step, alpha| b.sample_between(a, &source, step, alpha).unwrap();
    assert_eq!(pose(6, 0.), ([1., 2., 3.], 0.25, true));
    assert_eq!(pose(6, 1.), ([3., 2., 3.], 0.125, true));
    assert_eq!(pose(6, -1.), a.sample(&source, 6).unwrap());
    assert_eq!(pose(6, 2.), b.sample(&source, 6).unwrap());
    assert_eq!(pose(6, f64::NAN), b.sample(&source, 6).unwrap());
    let (center, radius, _) = pose(36, 0.5);
    assert!((center[0] - 2.).abs() < 1e-5 && (center[1] - 3.5).abs() < 1e-5);
    assert_eq!(radius, 0.1875);
    assert_ne!(center, authored.sample(&source, 36).unwrap().0);
    for (step, active) in [
        (5, false),
        (6, true),
        (65, true),
        (66, false),
        (6 + u64::from(asset.duration_ticks) / 2, true),
    ] {
        assert_eq!(pose(step, 0.5).2, active);
        assert_eq!(b.sample(&source, step).unwrap().2, active);
    }
    assert_eq!(
        b.sample_between(authored, &source, 36, 0.),
        b.sample(&source, 36)
    );
    for invalid in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        assert!(
            controls
                .set_fire_emitter_path_progress(&asset, &system, &source, invalid)
                .is_err()
        );
    }
    assert!(
        controls
            .set_fire_emitter_path_progress(&asset, &system, &id("absent"), 0.5)
            .is_err()
    );
    assert_eq!(draw(&controls), end);
    controls
        .clear_fire_emitter_overrides(&asset, &system, &source)
        .unwrap();
    assert!(!controls.is_fire_emitter_overridden(&system, &source));
    let restored = draw(&controls);
    assert_eq!(restored, base);
    assert_eq!(
        restored.path_sampler.sample_between(b, &source, 36, 0.),
        authored.sample(&source, 36)
    );
    asset.paths[index].transform.translation[0] += 1.;
    let moved = FirePathSampler::new(&asset, asset.systems[0].fire().unwrap());
    assert!(!b.same_paths(&moved));
}

#[test]
fn initial_trail_validates_roundtrips_and_samples_history() {
    use crate::effects::{FirePathSampler, PlayMode, ops};
    let mut doc = AssetDocument::decode(include_bytes!("../fixtures/campfire.fx")).unwrap();
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    asset.duration_ticks = 240;
    asset.play_mode = PlayMode::Once;
    let path_index = ops::add_scene_path(asset, false).unwrap();
    let path_id = asset.paths[path_index].id.clone();
    let trail = FireInitialTrail {
        duration_seconds: 1.5,
        spread_rate: 0.4,
        turbulence: 0.7,
        relax_steps: 3,
    };
    let object = &mut asset.systems[0].fire_mut().unwrap().objects[0];
    let FireObjectKind::Emitter(emitter) = &mut object.kind else {
        unreachable!()
    };
    emitter.shape = FireShape::Sphere;
    emitter.radius = 0.25;
    object.motion = Some(FirePathMotion {
        path: path_id,
        window: [0, 240],
        progress: Vec::new(),
        end_scale: 1.0,
        initial_trail: Some(trail),
    });
    let object_id = object.id.clone();
    asset.validate().unwrap();

    let bytes = doc.encode().unwrap();
    crate::effects::validate_json(&bytes).unwrap();
    let parsed = AssetDocument::decode(&bytes).unwrap();
    assert_eq!(parsed, doc);

    let AssetData::Effect(asset) = &doc.data else {
        unreachable!()
    };
    let sampler = FirePathSampler::new(asset, asset.systems[0].fire().unwrap());
    assert_eq!(sampler.initial_trail(&object_id), Some(trail));
    let samples = sampler.sample_trail_history(&object_id, 0, trail, 32);
    assert!(samples.len() >= 8);
    assert!((samples.first().unwrap().start_age - 1.5).abs() < 1e-4);
    assert!(samples.last().unwrap().end_age.abs() < 1e-4);
    assert!(samples.iter().all(|s| {
        s.start.iter().all(|v| v.is_finite())
            && s.end.iter().all(|v| v.is_finite())
            && s.velocity.iter().all(|v| v.is_finite())
    }));

    // 校验越界参数与碰撞体禁用 initial_trail
    let AssetData::Effect(asset) = &mut doc.data else {
        unreachable!()
    };
    asset.systems[0].fire_mut().unwrap().objects[0]
        .motion
        .as_mut()
        .unwrap()
        .initial_trail = Some(FireInitialTrail {
        relax_steps: 7,
        ..trail
    });
    assert!(asset.validate().is_err());
}
