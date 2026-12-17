use super::*;
use crate::{
    asset::{AssetData, AssetDocument, AssetError},
    runtime::TimeSample,
};
fn asset() -> EffectAsset {
    match AssetDocument::decode(include_bytes!("fixtures/engine.fx"))
        .unwrap()
        .data
    {
        AssetData::Effect(a) => a,
        _ => panic!(),
    }
}
fn sample(program: &EffectProgram, t: f64) -> EffectFrame {
    program
        .evaluate(
            TimeSample::from_ticks(t, 0).unwrap(),
            &EffectInstance::default(),
        )
        .unwrap()
}
#[test]
fn candidate_roundtrip_and_committed_alias_gate() {
    let a = asset();
    a.validate().unwrap();
    assert!(a.validate_committed().is_err());
    let d = AssetDocument::new(AssetData::Effect(a));
    assert_eq!(d, AssetDocument::decode(&d.encode().unwrap()).unwrap());
    assert_eq!(d.kind(), db::AssetKind::Custom("cell.effect".into()));
    assert!(d.blobs().is_empty());
}
#[test]
fn random_access_is_independent_of_frame_history() {
    let p = asset().compile().unwrap();
    let direct = sample(&p, 500.25);
    for i in 0..1000 {
        let _ = sample(&p, i as f64);
    }
    assert_eq!(direct, sample(&p, 500.25));
    assert_eq!(sample(&p, 0.), sample(&p, 0.));
}
#[test]
fn periodic_boundary_has_canonical_smoke_tail() {
    let p = asset().compile().unwrap();
    let a = sample(&p, 0.);
    assert!(
        a.particles
            .iter()
            .any(|p| p.id.emitter.as_str() == "exhaust" && p.id.cycle == -1)
    );
    let mut b = sample(&p, 960.);
    for p in &mut b.particles {
        p.id.cycle -= 1;
    }
    assert_eq!(a, b);
}
#[test]
fn fractional_rate_birth_and_death_are_half_open() {
    let mut a = asset();
    a.systems[0].particles_mut().unwrap().emitters.truncate(1);
    a.surfaces.clear();
    let e = a.emitter_mut(0).unwrap();
    e.window = [0, 240];
    e.rate_per_second = 160;
    e.lifetime_ticks = [12, 12];
    let p = a.compile().unwrap();
    let at = sample(&p, 0.75);
    assert_eq!(at.particles.len(), 2);
    assert_eq!(sample(&p, 0.74999).particles.len(), 1);
    assert!(!sample(&p, 12.).particles.iter().any(|p| p.id.index == 0));
}
#[test]
fn once_rejects_truncated_lifetime_and_does_not_wrap_negative() {
    let mut a = asset();
    a.play_mode = PlayMode::Once;
    assert!(a.validate().is_err());
    a.systems[0].particles_mut().unwrap().emitters.truncate(1);
    a.surfaces.clear();
    let p = a.compile().unwrap();
    assert!(sample(&p, -1.).particles.is_empty());
    assert!(sample(&p, 960.).particles.is_empty());
    assert!(!sample(&p, 10.).particles.is_empty());
}
#[test]
fn invalid_ranges_refs_paths_and_budget_rejected() {
    let base = asset();
    let mut a = base.clone();
    a.emitter_mut(0).unwrap().anchor = LocalId::new("missing").unwrap();
    assert!(a.validate().is_err());
    a = base.clone();
    a.paths[0].segments[0] = [[0.; 3]; 4];
    assert!(a.validate().is_err());
    a = base.clone();
    a.emitter_mut(0).unwrap().rate_per_second = 4096;
    a.emitter_mut(0).unwrap().lifetime_ticks = [960, 960];
    assert!(matches!(a.validate(), Err(AssetError::Budget)));
    a = base;
    a.anchors[0].preview_transform.rotation = [0.; 4];
    assert!(a.validate().is_err());
}
#[test]
fn parser_rejects_unknown_duplicate_and_nested_fields() {
    let s = String::from_utf8(include_bytes!("fixtures/engine.fx").to_vec()).unwrap();
    assert!(
        AssetDocument::decode(
            s.replace("\"seed\": 42", "\"seed\": 42, \"seed\": 3")
                .as_bytes()
        )
        .is_err()
    );
    assert!(
        AssetDocument::decode(
            s.replace(
                "\"alias\": \"fx.smoke\"",
                "\"alias\": \"fx.smoke\", \"alias\": \"bad\""
            )
            .as_bytes()
        )
        .is_err()
    );
    assert!(
        AssetDocument::decode(
            s.replace("\"seed\": 42", "\"seed\": 42, \"shader\": \"code\"")
                .as_bytes()
        )
        .is_err()
    );
    let nested = format!("{}0{}", "[".repeat(34), "]".repeat(34));
    assert!(validate_json(nested.as_bytes()).is_err());
}
#[test]
fn emitter_transform_and_anchor_are_both_applied() {
    let mut a = asset();
    a.systems[0].particles_mut().unwrap().emitters.truncate(1);
    a.surfaces.clear();
    a.emitter_mut(0).unwrap().motion = Motion::Ballistic {
        speed: [0., 0.],
        cone_degrees: 0.,
        acceleration: [0.; 3],
    };
    a.emitter_mut(0).unwrap().transform.translation = [1., 2., 3.];
    a.anchors[0].preview_transform.translation = [4., 5., 6.];
    let f = sample(&a.compile().unwrap(), 0.);
    assert_eq!(f.particles[0].position, [5., 7., 9.]);
}
#[test]
fn flipbook_uses_age_not_global_time_and_validates_padding() {
    let mut a = asset();
    a.systems[0].particles_mut().unwrap().emitters.truncate(1);
    a.surfaces.clear();
    a.emitter_mut(0).unwrap().output.flipbook = Some(Flipbook {
        columns: 4,
        rows: 4,
        first_frame: 2,
        frame_count: 8,
        padding_pixels: 2,
        order: FlipbookOrder::RowMajorTopLeft,
        sampling: FlipbookSampling::Fps {
            fps: 60,
            wrap: UvAddress::Repeat,
        },
    });
    let f = sample(&a.compile().unwrap(), 10.);
    assert_eq!(f.particles[0].output.frame.unwrap().index, 7);
    let atlas = a.emitter(0).unwrap().output.flipbook.unwrap();
    assert!(atlas.validate_dimensions(16, 16).is_err());
    atlas.validate_dimensions(128, 128).unwrap();
}
#[test]
fn surface_phase_scale_and_uv_time_are_evaluated() {
    let a = asset();
    let f = sample(&a.compile().unwrap(), 480.);
    let s = &f.surfaces[0];
    assert!((s.transform[1][1] - 0.2).abs() < 1e-12);
    assert_eq!(s.output.time_seconds, 2.);
}
#[test]
fn random_test_vector_stable() {
    let id = LocalId::new("intake").unwrap();
    assert_eq!(random_word(42, &id, 0, 0, 0), 2093972736);
}
#[test]
fn schema_is_versioned_and_strict() {
    let v: serde_json::Value = serde_json::from_str(EFFECT_SCHEMA).unwrap();
    assert_eq!(v["additionalProperties"], false);
    assert_eq!(
        v["$defs"]["effect"]["properties"]["tick_rate"]["const"],
        120
    );
}

#[test]
fn stable_resource_bind_reference_discovery_and_copy() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(770_000);
    let mut doc = AssetDocument::new(AssetData::Effect(asset()));
    let sources: Vec<_> = (0..3)
        .map(|_| crate::asset::AssetRef {
            asset: ids.generate(),
            revision: None,
        })
        .collect();
    for (slot, reference) in ["smoke", "spark", "flow"].iter().zip(&sources) {
        doc.bind(slot, *reference).unwrap();
    }
    let AssetData::Effect(effect) = &doc.data else {
        panic!()
    };
    effect.validate_committed().unwrap();
    assert_eq!(doc.references().len(), 3);
    let replacement = ids.generate();
    doc.remap_assets(&[(sources[0].asset, replacement)].into())
        .unwrap();
    assert_eq!(doc.references()[0].0.asset, replacement);
    assert_eq!(doc, AssetDocument::decode(&doc.encode().unwrap()).unwrap());
    let pinned = crate::asset::AssetRef {
        asset: replacement,
        revision: Some(ids.generate()),
    };
    doc.bind("flow", pinned).unwrap();
    let old = doc.clone();
    assert!(
        doc.remap_assets(&[(replacement, ids.generate())].into())
            .is_err()
    );
    assert_eq!(doc, old);
}
#[test]
fn maximal_single_burst_is_accepted_and_bounded() {
    let mut a = asset();
    a.systems[0].particles_mut().unwrap().emitters.truncate(1);
    a.surfaces.clear();
    let e = a.emitter_mut(0).unwrap();
    e.rate_per_second = 0;
    e.bursts = vec![Burst {
        tick: 0,
        count: 4096,
    }];
    let p = a.compile().unwrap();
    assert_eq!(sample(&p, 0.).particles.len(), 4096);
}

#[test]
fn maximal_continuous_rate_is_bounded_at_death_boundary() {
    let mut a = asset();
    a.systems[0].particles_mut().unwrap().emitters.truncate(1);
    a.surfaces.clear();
    let e = a.emitter_mut(0).unwrap();
    e.rate_per_second = 4096;
    e.window = [0, 960];
    e.lifetime_ticks = [120, 120];
    let p = a.compile().unwrap();
    assert_eq!(sample(&p, 120.).particles.len(), 4096);
    assert_eq!(sample(&p, 120.75).particles.len(), 4096);
}

#[test]
fn cusp_between_path_lut_samples_is_rejected() {
    let mut a = asset();
    a.paths[0].segments[0] = [[0., 0., 0.], [1., 0., 0.], [-1., 0., 0.], [0., 0., 0.]];
    assert!(a.compile().is_err());
}

#[test]
fn sample_particle_effects_validate_and_evaluate() {
    let samples: &[(&str, &[u8], f64)] = &[
        (
            "01_fountain",
            include_bytes!("../../../examples/particles/01_fountain.fx"),
            120.0,
        ),
        (
            "02_sparks_burst",
            include_bytes!("../../../examples/particles/02_sparks_burst.fx"),
            100.0,
        ),
        (
            "03_magic_orbit",
            include_bytes!("../../../examples/particles/03_magic_orbit.fx"),
            120.0,
        ),
        (
            "04_rising_smoke",
            include_bytes!("../../../examples/particles/04_rising_smoke.fx"),
            180.0,
        ),
        (
            "05_snowfall",
            include_bytes!("../../../examples/particles/05_snowfall.fx"),
            180.0,
        ),
        (
            "06_fireworks",
            include_bytes!("../../../examples/particles/06_fireworks.fx"),
            120.0,
        ),
        (
            "07_campfire_sparks",
            include_bytes!("../../../examples/particles/07_campfire_sparks.fx"),
            120.0,
        ),
    ];
    for (name, bytes, tick) in samples {
        let doc = AssetDocument::decode(bytes)
            .unwrap_or_else(|e| panic!("sample {name} failed decode: {e:?}"));
        let AssetData::Effect(effect) = doc.data else {
            panic!("sample {name} is not an Effect");
        };
        assert_eq!(effect.has_fire(), *name == "07_campfire_sparks");
        effect
            .validate_committed()
            .unwrap_or_else(|e| panic!("sample {name} failed validate_committed: {e:?}"));
        let program = effect
            .compile()
            .unwrap_or_else(|e| panic!("sample {name} failed compile: {e:?}"));
        let frame = sample(&program, *tick);
        assert!(
            !frame.particles.is_empty(),
            "sample {name} produced 0 particles at tick {tick}"
        );
    }
}

#[test]
fn mixed_system_samples_bind_by_anchor_id_and_share_phase_appearance_and_wind() {
    let AssetData::Effect(mut a) = AssetDocument::decode(include_bytes!(
        "../../../examples/particles/07_campfire_sparks.fx"
    ))
    .unwrap()
    .data
    else {
        unreachable!()
    };
    let other = ops::add_default_anchor(&mut a).unwrap();
    a.anchors[other].preview_transform.translation = [55., 0., 0.];
    a.anchors.swap(0, other);
    assert!(ops::delete_anchor(&mut a, other).is_err());
    let mut instance = EffectInstance {
        tint: [0.25, 0.75, 1., 0.5],
        intensity: 2.,
        seed_override: Some(99),
        ..Default::default()
    };
    let pose = EffectTransform {
        translation: [2., 3., 4.],
        scale: [2., 1., 1.],
        ..Default::default()
    };
    instance
        .anchors
        .insert(a.anchors[other].id.clone(), pose.matrix());
    instance.anchors.insert(
        a.anchors[0].id.clone(),
        a.anchors[0].preview_transform.matrix(),
    );
    let program = a.compile().unwrap();
    let time = TimeSample::from_ticks(1080.5, 33).unwrap();
    let f = program.evaluate(time, &instance).unwrap();
    let layer = &f.fire[0];
    assert_eq!(layer.local_to_world, pose.matrix());
    assert_eq!(layer.tint, [0.5, 1.5, 2., 0.5]);
    assert_eq!(layer.local_wind.0, [0.21, 0., 0.]);
    assert_eq!((layer.cycle, layer.phase_ticks, layer.seed), (1, 120.5, 99));
    assert_eq!((layer.request_generation, layer.duration_ticks), (33, 960));
    assert!(!f.particles.is_empty());
    instance.enabled = false;
    assert_eq!(
        program.evaluate(time, &instance).unwrap(),
        EffectFrame::default()
    );
    a.systems[0].enabled = false;
    let f = sample(&a.compile().unwrap(), 120.);
    assert!(f.fire.is_empty() && !f.particles.is_empty());
    a.systems[0].fire_mut().unwrap().anchor = LocalId::new("missing").unwrap();
    assert!(a.compile().is_err());
}

#[test]
fn model_preview_placement_is_optional_validated_and_round_trips() {
    let mut effect = ops::ParticlePreset::Fountain.build("model placement");
    assert!(
        serde_json::to_value(&effect.resources[0])
            .unwrap()
            .get("preview_transform")
            .is_none()
    );
    let mut pose = EffectTransform::default();
    pose.translation = [2., 3., -4.];
    effect.resources[0].preview_transform = Some(pose);
    assert!(effect.validate().is_err());
    effect.resources[0].preview_transform = None;
    effect.resources.push(EffectResource {
        display_name: None,
        id: crate::asset::LocalId::new("reference").unwrap(),
        kind: ResourceKind::Model,
        source: EffectResourceSource::Alias {
            alias: "engine".into(),
        },
        preview_transform: Some(pose),
        preview_animation: None,
    });
    effect.validate().unwrap();
    let encoded = serde_json::to_vec(&effect).unwrap();
    let restored: EffectAsset = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(restored, effect);
    pose.scale[1] = 0.;
    effect.resources.last_mut().unwrap().preview_transform = Some(pose);
    assert!(effect.validate().is_err());
}

#[test]
fn model_preview_animation_is_exact_optional_and_excluded_from_runtime() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(771_000);
    let model = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let clip = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let mut effect = ops::ParticlePreset::Fountain.build("preview animation");
    let mut resource = serde_json::to_value(&effect.resources[0]).unwrap();
    assert!(resource.get("preview_animation").is_none());
    resource["preview_animation"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<EffectResource>(resource).is_err());
    effect.resources[0].preview_animation = Some(clip);
    assert!(effect.validate().is_err());
    effect.resources[0].preview_animation = None;
    effect.resources.push(EffectResource {
        display_name: None,
        id: LocalId::new("reference").unwrap(),
        kind: ResourceKind::Model,
        source: EffectResourceSource::Alias {
            alias: "engine".into(),
        },
        preview_transform: None,
        preview_animation: Some(clip),
    });
    assert!(effect.validate().is_err());
    let index = effect.resources.len() - 1;
    effect.resources[index].source = EffectResourceSource::Asset(model);
    effect.resources[index].preview_animation = Some(AssetRef {
        revision: None,
        ..clip
    });
    assert!(effect.validate().is_err());
    effect.resources[index].preview_animation = None;
    let runtime = AssetDocument::new(AssetData::Effect(effect.clone()));
    effect.resources[index].preview_animation = Some(clip);
    effect.validate_committed().unwrap();
    let mut author = AssetDocument::new(AssetData::Effect(effect));
    let original = author.encode().unwrap();
    assert_eq!(AssetDocument::decode(&original).unwrap(), author);
    assert_eq!(author.references(), vec![(model, db::AssetKind::Model)]);
    assert_eq!(
        author
            .freeze_runtime_references(&Default::default())
            .unwrap(),
        runtime
    );
    assert!(
        author
            .remap_assets(&[(clip.asset, ids.generate())].into())
            .is_err()
    );
    assert_eq!(author.encode().unwrap(), original);
}

#[test]
fn curve_render_is_opt_in_and_counts_shared_endpoints_once() {
    let mut effect = ops::ParticlePreset::Fountain.build("curve");
    let i = ops::add_default_path(&mut effect).unwrap();
    ops::append_path_segment(&mut effect, i).unwrap();
    let base = effect.max_particle_candidates().unwrap();
    let draws = |a: &EffectAsset| {
        sample(&a.compile().unwrap(), 1.)
            .particles
            .into_iter()
            .filter(|p| p.id.kind == PATH_RENDER_KIND)
            .count()
    };
    assert_eq!(draws(&effect), 0);
    ops::toggle_path_render(&mut effect, i).unwrap();
    let count = 2 * PATH_RENDER_STEPS + 1;
    assert_eq!(effect.max_particle_candidates().unwrap(), base + count);
    assert_eq!(draws(&effect), count);
    let document = AssetDocument::new(AssetData::Effect(effect.clone()));
    assert_eq!(
        AssetDocument::decode(&document.encode().unwrap()).unwrap(),
        document
    );
    ops::toggle_path_render(&mut effect, i).unwrap();
    assert_eq!(draws(&effect), 0);
}

#[test]
fn scene_path_native_controls_round_trip_and_transform_both_outputs() {
    for nurbs in [false, true] {
        let mut a = ops::ParticlePreset::Fountain.build("motion");
        let index = ops::add_scene_path(&mut a, nurbs).unwrap();
        assert!(a.paths[index].render.is_none());
        let spline = &mut a.paths[index].curve.as_mut().unwrap().splines[0];
        if nurbs {
            assert_eq!(spline.points.len(), 5);
            spline.points[2].co[1] = 1.;
        } else {
            spline.bezier_points[0].handle_right[2] = 0.6;
        }
        assert!(a.validate().is_err());
        ops::sync_scene_path(&mut a, index).unwrap();
        let path = a.paths[index].id.clone();
        a.emitter_mut(0).unwrap().motion = Motion::Path { path, radius: 0. };
        ops::toggle_path_render(&mut a, index).unwrap();
        let before = sample(&a.compile().unwrap(), 60.);
        a.paths[index].transform.translation = [3., 0., 0.];
        let document = AssetDocument::new(AssetData::Effect(a.clone()));
        let reopened = AssetDocument::decode(&document.encode().unwrap()).unwrap();
        let AssetData::Effect(reopened) = reopened.data else {
            panic!()
        };
        let after = sample(&reopened.compile().unwrap(), 60.);
        assert!(
            after
                .particles
                .iter()
                .any(|p| p.id.kind == PATH_RENDER_KIND)
        );
        assert!(
            after
                .particles
                .iter()
                .any(|p| p.id.kind != PATH_RENDER_KIND)
        );
        for (p, q) in before.particles.iter().zip(after.particles.iter()) {
            assert!((q.position[0] - p.position[0] - 3.).abs() < 1e-8);
        }
    }
}

#[test]
fn scene_curve_exchange_keeps_shape_and_allocates_new_identities() {
    for nurbs in [false, true] {
        let mut source = ops::ParticlePreset::Fountain.build("source");
        let i = ops::add_scene_path(&mut source, nurbs).unwrap();
        source.paths[i].transform.translation = [1., 2., 3.];
        let (curve, pose) = ops::scene_curve_source(&source.paths[i]).unwrap();
        let mut target = ops::ParticlePreset::Fountain.build("copy");
        let j = ops::insert_scene_curve(&mut target, curve.clone(), pose).unwrap();
        let (copy, local) = ops::scene_curve_source(&target.paths[j]).unwrap();
        assert_eq!(pose, local);
        assert_ne!(target.paths[j].id, source.paths[i].id);
        assert!(
            copy.point_ids()
                .iter()
                .all(|id| !curve.point_ids().contains(id))
        );
        let remap = copy
            .point_ids()
            .into_iter()
            .zip(curve.point_ids())
            .collect();
        let mut normalized = copy.clone();
        normalized.remap_point_ids_with(&remap);
        assert_eq!(&normalized, curve);
        let mut invalid = pose;
        invalid.scale[0] = -1.;
        assert!(ops::insert_scene_curve(&mut target, curve.clone(), invalid).is_err());
        assert_eq!(target.paths.len(), 1);
    }
}

#[test]
fn independent_colliders_round_trip_without_attaching_to_simulations() {
    let mut effect = ops::ParticlePreset::Fountain.build("collector");
    assert!(
        serde_json::to_value(&effect)
            .unwrap()
            .get("colliders")
            .is_none()
    );
    let before = effect.clone();
    let sphere = ops::add_collider(&mut effect, ops::ColliderPrimitive::Sphere).unwrap();
    let cube = ops::add_collider(&mut effect, ops::ColliderPrimitive::Box).unwrap();
    assert_eq!(effect.systems, before.systems);
    assert_eq!(
        sample(&effect.compile().unwrap(), 60.),
        sample(&before.compile().unwrap(), 60.)
    );
    assert!(matches!(
        &effect.colliders[sphere].kind,
        FireObjectKind::Collider(FireCollider {
            shape: FireColliderShape::Sphere { .. },
            ..
        })
    ));
    assert!(matches!(
        &effect.colliders[cube].kind,
        FireObjectKind::Collider(FireCollider {
            shape: FireColliderShape::Box { .. },
            ..
        })
    ));
    let mut history = ParticleDraftHistory::new(before.clone());
    assert!(history.record_snapshot("创建碰撞体", effect.clone()));
    let diff = history.diff_from_baseline();
    assert!(diff.colliders_changed && !diff.systems_changed && !diff.is_empty());
    assert_eq!(diff.summary_line(), "碰撞体");
    history.undo().unwrap();
    assert_eq!(history.current(), &before);
    history.redo().unwrap();
    assert_eq!(history.current(), &effect);
    effect.colliders[cube].enabled = false;
    effect.colliders[cube].name = "盒".repeat(42);
    let duplicate = ops::duplicate_collider(&mut effect, cube).unwrap();
    let original = &effect.colliders[cube];
    let copy = &effect.colliders[duplicate];
    assert_ne!(original.id, copy.id);
    assert_ne!(original.name, copy.name);
    assert_eq!(original.kind, copy.kind);
    assert!(!copy.enabled);
    let old_id = effect.colliders[sphere].id.clone();
    ops::delete_collider(&mut effect, sphere).unwrap();
    let next = ops::add_collider(&mut effect, ops::ColliderPrimitive::Sphere).unwrap();
    assert_ne!(effect.colliders[next].id, old_id);
    let system = ops::add_system(&mut effect, ops::SystemTemplate::FireSimulation).unwrap();
    let frame = sample(&effect.compile().unwrap(), 60.);
    assert_eq!(
        frame.fire[0].definition.as_ref(),
        effect.systems[system].fire().unwrap()
    );
    let doc = AssetDocument::new(AssetData::Effect(effect));
    assert_eq!(AssetDocument::decode(&doc.encode().unwrap()).unwrap(), doc);
}

#[test]
fn independent_colliders_reject_invalid_hidden_shapes_identity_and_overflow() {
    let mut effect = ops::ParticlePreset::Fountain.build("budget");
    for _ in 0..MAX_EFFECT_COLLIDERS {
        ops::add_collider(&mut effect, ops::ColliderPrimitive::Sphere).unwrap();
    }
    effect.validate_committed().unwrap();
    let full = effect.clone();
    assert!(ops::add_collider(&mut effect, ops::ColliderPrimitive::Box).is_err());
    assert!(ops::duplicate_collider(&mut effect, 0).is_err());
    assert!(ops::delete_collider(&mut effect, MAX_EFFECT_COLLIDERS).is_err());
    assert_eq!(effect, full);
    effect.colliders.push(full.colliders[0].clone());
    assert!(matches!(effect.validate(), Err(AssetError::Budget)));
    effect.colliders.pop();
    effect.colliders[1].id = full.colliders[0].id.clone();
    assert!(effect.validate().is_err());
    effect.colliders[1] = full.colliders[1].clone();
    effect.colliders[1].name = full.colliders[0].name.clone();
    assert!(effect.validate().is_err());
    effect.colliders[1] = full.colliders[1].clone();
    effect.colliders[1].enabled = false;
    for shape in [
        FireColliderShape::Sphere { radius: 0. },
        FireColliderShape::Box {
            size: [1., f32::NAN, 2.],
        },
    ] {
        effect.colliders[1].kind = FireObjectKind::Collider(FireCollider {
            shape,
            ..Default::default()
        });
        assert!(effect.validate().is_err());
    }
    effect.colliders[1].kind = FireObjectKind::Force(FireForce::default());
    assert!(effect.validate().is_err());
}

#[test]
fn delete_resource_guards_both_surface_slots() {
    let mut effect = asset();
    let model = LocalId::new("reference").unwrap();
    effect.resources.push(EffectResource {
        display_name: None,
        id: model.clone(),
        kind: ResourceKind::Model,
        source: EffectResourceSource::Alias {
            alias: "engine".into(),
        },
        preview_transform: None,
        preview_animation: None,
    });
    effect.surfaces[0].geometry = SurfaceGeometry::ModelPrimitive {
        model,
        node: LocalId::new("part").unwrap(),
        primitive: LocalId::new("mesh").unwrap(),
    };
    effect.validate().unwrap();
    let before = effect.clone();
    let texture = effect
        .resources
        .iter()
        .position(|r| r.id == effect.surfaces[0].output.texture)
        .unwrap();
    let index = effect.resources.len() - 1;
    assert!(ops::delete_resource(&mut effect, texture).is_err());
    assert!(ops::delete_resource(&mut effect, index).is_err());
    assert_eq!(effect, before);
}

#[test]
fn particle_collision_defaults_preserve_legacy_emitters_and_partial_config() {
    let effect = asset();
    let emitter = effect.emitter(0).unwrap();
    assert_eq!(
        emitter.collision,
        ParticleCollision {
            response: CollisionResponse::Stick,
            restitution: 0.5,
            friction: 0.2
        }
    );
    let mut json = serde_json::to_value(emitter).unwrap();
    assert!(json.get("collision").is_none());
    json["collision"] = serde_json::json!({"response":"bounce"});
    let edited: Emitter = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(
        edited.collision,
        ParticleCollision {
            response: CollisionResponse::Bounce,
            ..Default::default()
        }
    );
    for invalid in [
        serde_json::Value::Null,
        serde_json::json!({"response":"unknown"}),
        serde_json::json!({"friction":null}),
        serde_json::json!({"extra":false}),
    ] {
        json["collision"] = invalid;
        assert!(serde_json::from_value::<Emitter>(json.clone()).is_err());
    }
}

#[test]
fn particle_collision_round_trip_and_diff_only_the_edited_emitter() {
    let original = ops::ParticlePreset::Fountain.build("collision");
    let id = original.emitter(0).unwrap().id.as_str().to_owned();
    for (response, label) in [
        (CollisionResponse::Stick, "stick"),
        (CollisionResponse::Bounce, "bounce"),
        (CollisionResponse::Slide, "slide"),
        (CollisionResponse::Destroy, "destroy"),
    ] {
        let mut changed = original.clone();
        changed.emitter_mut(0).unwrap().collision = ParticleCollision {
            response,
            restitution: 1.,
            friction: 0.,
        };
        changed.validate_committed().unwrap();
        let diff = diff_effect_assets(&original, &changed);
        assert_eq!(diff.emitters_modified, std::slice::from_ref(&id));
        assert!(!diff.colliders_changed && !diff.systems_changed);
        let json = serde_json::to_value(changed.emitter(0).unwrap()).unwrap();
        assert_eq!(json["collision"]["response"], label);
        let doc = AssetDocument::new(AssetData::Effect(changed));
        assert_eq!(doc, AssetDocument::decode(&doc.encode().unwrap()).unwrap());
    }
}

#[test]
fn particle_collision_rejects_invalid_coefficients_even_without_bindings() {
    let mut effect = ops::ParticlePreset::Fountain.build("collision");
    for value in [-0.01, 1.01, f64::INFINITY, f64::NAN] {
        for (restitution, friction) in [(value, 0.2), (0.5, value)] {
            effect.emitter_mut(0).unwrap().collision = ParticleCollision {
                restitution,
                friction,
                ..Default::default()
            };
            assert!(effect.validate().is_err());
        }
    }
}

#[test]
fn effect_audio_objects_have_stable_local_identity_and_a_shared_slot_limit() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(1_745_320);
    let mut fx = asset();
    assert!(fx.sound_objects().next().is_none());
    assert!(serde_json::to_value(&fx).unwrap().get("sounds").is_none());
    let clip = AssetRef {
        asset: ids.generate(),
        revision: None,
    };
    let sound = EffectSound {
        id: LocalId::new("voice").unwrap(),
        name: "解说".into(),
        clip,
        volume: 0.75,
        looping: true,
    };
    let before = fx.clone();
    fx.sounds.push(sound.clone());
    assert!(diff_effect_assets(&before, &fx).global_changed);
    assert_eq!(fx.sound(&sound.id), Some(sound.clone()));
    for bad in ["audio", "..", ".", "a/b"] {
        fx.sounds[0].id = LocalId::new(bad).unwrap();
        assert!(fx.validate().is_err());
    }
    fx.sounds[0] = sound.clone();
    for bad in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
        fx.sounds[0].volume = bad;
        assert!(fx.validate().is_err());
    }
    fx.sounds[0] = sound.clone();
    fx.sounds[0].name = " ".into();
    assert!(fx.validate().is_err());
    fx.sounds[0] = sound.clone();
    fx.sounds.push(sound.clone());
    assert!(fx.validate().is_err());
    fx.sounds.pop();
    for i in 1..MAX_EFFECT_SOUNDS {
        fx.sounds.push(EffectSound {
            id: LocalId::new(format!("voice_{i}")).unwrap(),
            ..sound.clone()
        });
    }
    fx.validate().unwrap();
    fx.preview_audio = Some(clip);
    assert!(matches!(fx.validate(), Err(AssetError::Budget)));
    fx.sounds.pop();
    fx.validate().unwrap();
    let initial = fx.sound_objects().next().unwrap();
    assert_eq!(initial.id.as_str(), DEFAULT_SOUND_ID);
    assert_eq!(initial.clip, clip);
    assert_eq!(fx.sound_objects().count(), MAX_EFFECT_SOUNDS);
    let owner: db::AssetId = ids.generate();
    let target = EffectBehaviorTarget::Sound {
        id: sound.id.clone(),
    };
    let key = target.runtime_object_id(owner.into_raw());
    assert_ne!(key, effect_emitter_object_id(owner.into_raw(), &sound.id));
    assert_ne!(key, effect_sound_object_id(owner.into_raw(), &initial.id));
    fx.sounds.reverse();
    assert_eq!(fx.sound(&sound.id), Some(sound));
    fx.validate_behavior_target(&target).unwrap();
    fx.sounds.pop();
    assert!(fx.validate_behavior_target(&target).is_err());
}

#[test]
fn audio_track_defaults_validation_and_roundtrip() {
    let before = asset();
    assert_eq!(before.audio_volume, 1.0);
    assert!(!before.audio_looping);
    let mut after = before.clone();
    for volume in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        after.audio_volume = volume;
        assert!(after.validate().is_err());
    }
    after.audio_volume = 0.0;
    after.validate().unwrap();
    assert!(history::diff_effect_assets(&before, &after).global_changed);
    after.audio_volume = 1.0;
    after.audio_looping = true;
    assert!(history::diff_effect_assets(&before, &after).global_changed);
    after.audio_volume = 0.375;
    let encoded = serde_json::to_vec(&after).unwrap();
    assert_eq!(
        serde_json::from_slice::<EffectAsset>(&encoded).unwrap(),
        after
    );
}
