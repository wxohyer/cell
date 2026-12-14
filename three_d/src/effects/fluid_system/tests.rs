use super::*;
use crate::{
    asset::{AssetData, AssetDocument, AssetError},
    effects::{EffectAsset, EffectInstance, EffectTransform, PlayMode, diff_effect_assets, ops::*},
    runtime::TimeSample,
};
use serde_json::json;

const FIXTURE: &[u8] = include_bytes!("../fixtures/shallow-water.fx");

fn water() -> EffectAsset {
    let AssetData::Effect(effect) = AssetDocument::decode(FIXTURE).unwrap().data else {
        unreachable!()
    };
    effect
}

#[test]
fn water_only_and_presets_round_trip_without_particle_resources() {
    let mut effect = water();
    assert_eq!(
        effect.systems[0].fluid(),
        Some(&FluidSystemDefinition::default())
    );
    for &preset in FluidPreset::ALL {
        delete_system(&mut effect, 0).unwrap();
        add_system(&mut effect, SystemTemplate::FluidPreset(preset)).unwrap();
        assert_eq!(effect.systems[0].name, preset.name());
        assert_eq!(effect.systems[0].fluid(), Some(&preset.build()));
        assert!(effect.resources.is_empty() && effect.emitter_count() == 0);
        effect.validate_committed().unwrap();
        let document = AssetDocument::new(AssetData::Effect(effect.clone()));
        assert_eq!(
            AssetDocument::decode(&document.encode().unwrap()).unwrap(),
            document
        );
    }
}

#[test]
fn material_and_tracers_round_trip_and_participate_in_semantic_diff() {
    let mut effect = water();
    let original = effect.clone();
    let water = effect.systems[0].fluid_mut().unwrap();
    water.surface = FluidSurface {
        color: [0.1, 0.2, 1.],
        absorption: [0., 3., 10.],
        roughness: 0.,
        opacity: 0.8,
        refraction: 1.,
    };
    assert!(diff_effect_assets(&original, &effect).systems_changed);
    let material = effect.clone();
    let water = effect.systems[0].fluid_mut().unwrap();
    water.tracer_count = MAX_FLUID_TRACERS;
    water.feedback = true;
    assert!(diff_effect_assets(&material, &effect).systems_changed);
    let document = AssetDocument::new(AssetData::Effect(effect));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
    let baffle = FluidPreset::Baffle.build();
    assert!(baffle.tracer_count > 0 && !baffle.feedback);
}

#[test]
fn identity_history_anchor_and_budget_survive_system_edits() {
    let mut fx = water();
    let spare = add_default_anchor(&mut fx).unwrap();
    assert!(delete_anchor(&mut fx, 0).is_err());
    let copy = duplicate_system(&mut fx, 0).unwrap();
    assert_ne!(fx.systems[copy].id, fx.systems[0].id);
    let before = fx.clone();
    fx.systems[copy].fluid_mut().unwrap().anchor = fx.anchors[spare].id.clone();
    assert!(diff_effect_assets(&before, &fx).systems_changed);
    let old = fx.clone();
    move_system(&mut fx, copy, 0).unwrap();
    assert!(diff_effect_assets(&old, &fx).systems_changed);
    assert_eq!(fx.systems[0], old.systems[copy]);
    delete_system(&mut fx, 0).unwrap();
    delete_anchor(&mut fx, spare).unwrap();
    for _ in 1..MAX_FLUID_SYSTEMS {
        add_system(&mut fx, SystemTemplate::FluidSystem).unwrap();
    }
    fx.systems[0].enabled = false;
    let before = fx.clone();
    assert!(add_system(&mut fx, SystemTemplate::FluidSystem).is_err());
    assert!(duplicate_system(&mut fx, 0).is_err());
    assert!(move_system(&mut fx, 0, 100).is_err());
    assert_eq!(fx, before);
    let mut excess = fx.systems[0].clone();
    excess.id = LocalId::new("excess").unwrap();
    fx.systems.push(excess);
    assert!(matches!(fx.validate(), Err(AssetError::Budget)));
}

#[test]
fn rejects_unknown_missing_and_out_of_budget_fluid_author_data() {
    let fixture: serde_json::Value = serde_json::from_slice(FIXTURE).unwrap();
    for (field, value) in [
        ("anchor", json!("missing")),
        ("resolution", json!(192)),
        ("preset", json!("unavailable")),
        ("inflow", json!(-0.1)),
        ("outflow", json!(4.1)),
        ("initial_depth", json!(2.1)),
        ("baffle_center", json!([4., 0.])),
        ("baffle_size", json!([0.01, 1.])),
        ("pulse_interval_ticks", json!(11)),
        ("prewarm_steps", json!(601)),
        ("surface", json!(null)),
        ("surface", json!({ "opacity": 1 })),
        ("tracer_count", json!(null)),
        ("tracer_count", json!(1025)),
        ("tracer_count", json!(0.5)),
        ("feedback", json!(null)),
        ("feedback", json!(1)),
        ("force", json!([9., 0.])),
        ("damping", json!(null)),
        ("grid_cache", json!({})),
    ] {
        let mut invalid = fixture.clone();
        invalid["data"]["value"]["systems"][0]["kind"]["definition"][field] = value;
        assert!(
            AssetDocument::decode(&serde_json::to_vec(&invalid).unwrap()).is_err(),
            "{field}"
        );
    }
    for (field, value) in [
        ("color", json!([0., 1., 1.1])),
        ("absorption", json!([10.1, 0., 0.])),
        ("roughness", json!(-0.01)),
        ("refraction", json!(1.1)),
        ("opacity", json!(null)),
        ("shader", json!("custom")),
    ] {
        let mut invalid = fixture.clone();
        let surface = &mut invalid["data"]["value"]["systems"][0]["kind"]["definition"]["surface"];
        *surface = json!(FluidSurface::default());
        surface[field] = value;
        assert!(
            AssetDocument::decode(&serde_json::to_vec(&invalid).unwrap()).is_err(),
            "surface.{field}"
        );
    }
    let mut missing = fixture;
    missing["data"]["value"]["systems"][0]["kind"]["definition"]
        .as_object_mut()
        .unwrap()
        .remove("preset");
    assert!(AssetDocument::decode(&serde_json::to_vec(&missing).unwrap()).is_err());
    let mut fx = water();
    fx.systems[0].fluid_mut().unwrap().damping = f32::NAN;
    assert!(fx.validate().is_err());
    let mut surface = FluidSurface::default();
    surface.absorption[0] = f32::INFINITY;
    assert!(surface.validate().is_err());
}

#[test]
fn frozen_draw_uses_the_bound_anchor_and_shared_clock_independent_of_request_history() {
    let mut fx = water();
    add_system(&mut fx, SystemTemplate::ParticleSystem).unwrap();
    add_system(&mut fx, SystemTemplate::FireSimulation).unwrap();
    let spare = add_default_anchor(&mut fx).unwrap();
    fx.anchors.swap(0, spare);
    fx.wind = EffectWind([4., 0., 0.]);
    let mut instance = EffectInstance {
        seed_override: Some(9),
        intensity: 2.,
        tint: [0.25, 0.5, 1., 0.75],
        ..Default::default()
    };
    let root = fx.anchors[spare].id.clone();
    let matrix = [
        [0., 0., -2., 0.],
        [0., 2., 0., 0.],
        [2., 0., 0., 0.],
        [4., 5., 6., 1.],
    ];
    instance.anchors.insert(root.clone(), matrix);
    instance.anchors.insert(
        fx.anchors[0].id.clone(),
        EffectTransform::default().matrix(),
    );
    let program = fx.compile().unwrap();
    let time = TimeSample::from_ticks(1080.5, 52).unwrap();
    let frame = program.evaluate(time, &instance).unwrap();
    assert!(!frame.particles.is_empty());
    let draw = &frame.fluid[0];
    assert_eq!(draw.local_to_world, matrix);
    assert_eq!(draw.local_wind.0, [0., 0., 2.]);
    assert_eq!((draw.seed, draw.tint), (9, [0.5, 1., 2., 0.75]));
    assert_eq!((draw.cycle, draw.phase_ticks), (1, 120.5));
    assert_eq!(draw.phase_ticks, frame.fire[0].phase_ticks);
    let old = program
        .evaluate(TimeSample::from_ticks(-1., 100).unwrap(), &instance)
        .unwrap();
    assert_eq!(old.fluid[0].cycle, -1);
    assert!(Arc::ptr_eq(&draw.definition, &old.fluid[0].definition));
    assert_eq!(program.evaluate(time, &instance).unwrap(), frame);
    // Leave enough time for the last periodic particle to die in Once mode.
    let emitter = fx.emitter_mut(0).unwrap();
    emitter.window[1] -= emitter.lifetime_ticks[1];
    fx.play_mode = PlayMode::Once;
    assert!(
        fx.compile()
            .unwrap()
            .evaluate(time, &instance)
            .unwrap()
            .fluid
            .is_empty()
    );
    fx.play_mode = PlayMode::Periodic;
    fx.systems[0].enabled = false;
    let other = fx.compile().unwrap().evaluate(time, &instance).unwrap();
    assert!(other.fluid.is_empty() && !other.fire.is_empty());
}

#[test]
fn tilted_singular_and_nonuniform_tanks_are_rejected_before_and_after_mounting() {
    for pose in [
        EffectTransform {
            scale: [1., 1., 2.],
            ..Default::default()
        },
        EffectTransform {
            scale: [1e-12; 3],
            ..Default::default()
        },
        EffectTransform {
            rotation: [1., 0., 0., 0.],
            ..Default::default()
        },
    ] {
        let mut fx = water();
        let mut instance = EffectInstance::default();
        instance
            .anchors
            .insert(fx.anchors[0].id.clone(), pose.matrix());
        assert!(
            fx.compile()
                .unwrap()
                .evaluate(TimeSample::from_ticks(0., 1).unwrap(), &instance)
                .is_err()
        );
        fx.anchors[0].preview_transform = pose;
        assert!(fx.validate_committed().is_err());
    }
}
