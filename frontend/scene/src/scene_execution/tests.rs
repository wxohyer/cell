//! Session regressions use a tiny authorized-style snapshot with animated attachment and FX.
use super::*;
use cell_3d::animation::{
    AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
};
use cell_3d::{asset::*, document::*, effects::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc};

struct Fixture {
    snapshot: SceneResourceSnapshot,
    clip: Option<ResourceVersion>,
    animator: Option<SceneComponentId>,
}
fn id(s: &str) -> LocalId {
    LocalId::new(s).unwrap()
}
fn version() -> ResourceVersion {
    ResourceVersion {
        asset: SystemIdGenerator.generate(),
        revision: SystemIdGenerator.generate(),
    }
}
fn tiny_model() -> (ModelAsset, Vec<u8>) {
    let mut bytes: Vec<_> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
    let positions = TypedStream {
        format: ElementFormat::F32x3,
        count: 3,
        stride: 12,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset: 0,
            len: 36,
        }],
    };
    let indices = TypedStream {
        format: ElementFormat::U32,
        count: 3,
        stride: 4,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset: 36,
            len: 12,
        }],
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![
            ModelNode {
                id: id("basis"),
                name: "Import root scale".into(),
                parent: None,
                transform: Transform {
                    scale: [0.03; 3],
                    ..Default::default()
                },
                mesh: None,
            },
            ModelNode {
                id: id("plug"),
                name: "Animated attachment".into(),
                parent: Some(id("basis")),
                transform: Transform {
                    translation: [2., 0., 0.],
                    ..Default::default()
                },
                mesh: Some(id("mesh")),
            },
        ],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("triangle"),
                positions,
                indices,
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: None,
                bounds: Bounds {
                    min: [0.; 3],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
    };
    model.validate().unwrap();
    AssetDocument::new(AssetData::Model(model.clone()))
        .validate_blob("geometry", &bytes)
        .unwrap();
    (model, bytes)
}
fn fixture(with_model: bool, model_anchor: bool) -> Fixture {
    let mut ids = SystemIdGenerator;
    let scene_asset = ids.generate();
    let effect_version = version();
    let texture_version = version();
    let mut scene = SceneDocument::new("Small FX frame fixture");
    scene.schema_version = 4;
    let entity = scene.create_entity(&mut ids, None, "Engine").unwrap();
    scene
        .set_transform(
            entity,
            SceneTransform {
                translation: [10., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let transform = scene.entities[&entity].components[0];
    let pixel: Arc<[u8]> = Arc::from([255_u8; 4]);
    let block = DataBlock {
        role: "pixels".into(),
        blob: db::BlobId::for_bytes(&pixel),
        len: 4,
    };
    let texture = TextureAsset {
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![block.clone()],
        mips: vec![TextureMip {
            width: 1,
            height: 1,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: 4,
            }],
        }],
    };
    texture.validate().unwrap();
    let effect:EffectAsset = serde_json::from_value(json!({
        "name":"Pinned particle","profile":"teaching_v1","tick_rate":120,"duration_ticks":960,
        "play_mode":"periodic","seed":3,
        "resources":[{"id":"white","kind":"texture","source":{"asset":texture_version.asset,"revision":texture_version.revision}}],
        "anchors":[{"id":"origin","preview_transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]}}],
        "paths":[],"surfaces":[],"emitters":[{
            "id":"stationary","anchor":"origin","space":"anchor_local",
            "transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]},
            "window":[0,1],"rate_per_second":0,"bursts":[{"tick":0,"count":1}],"lifetime_ticks":[960,960],
            "motion":{"kind":"ballistic","speed":[0,0],"cone_degrees":0,"acceleration":[0,0,0]},
            "output":{"texture":"white","blend":"alpha","intensity":1},
            "size_over_life":[{"u":0,"value":0.04},{"u":1,"value":0.04}],
            "color_over_life":[{"u":0,"value":[1,1,1,1]},{"u":1,"value":[1,1,1,1]}]
        }]
    })).unwrap();
    effect.compile().unwrap();
    let mut resources = SceneProjectionResources::default();
    let mut blocks = BTreeMap::from([(block.blob, pixel)]);
    let mut current_versions = BTreeMap::from([
        (texture_version.asset, texture_version),
        (effect_version.asset, effect_version),
    ]);
    let mut animations = BTreeMap::new();
    let (clip, animator, anchor_component, node) = if with_model {
        let model_version = version();
        let clip_version = version();
        let (model, geometry) = tiny_model();
        blocks.insert(model.blocks[0].blob, Arc::from(geometry));
        resources.models.insert(
            model_version.asset,
            Arc::new(Versioned {
                version: model_version,
                document: model,
            }),
        );
        current_versions.insert(model_version.asset, model_version);
        current_versions.insert(clip_version.asset, clip_version);
        let renderer = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model: model_version.asset,
                    materials: vec![],
                    material_bindings: vec![],
                    cast_shadows: false,
                    receive_shadows: false,
                },
            )
            .unwrap();
        let animator = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::Animator {
                    controller: None,
                    clips: vec![clip_version.asset],
                    autoplay: true,
                    speed: 1.,
                },
            )
            .unwrap();
        let clip = AnimationClip {
            name: "Cycle_720".into(),
            duration: 8.,
            tracks: vec![NodeAnimationTrack {
                node: id("plug"),
                translation: Some(AnimationChannel {
                    interpolation: Interpolation::Linear,
                    components: 3,
                    times: vec![0., 8.],
                    values: vec![2., 0., 0., 10., 0., 0.],
                    in_tangents: None,
                    out_tangents: None,
                }),
                rotation: None,
                scale: None,
            }],
        };
        clip.validate().unwrap();
        animations.insert(clip_version, Arc::new(AnimationAsset { clip }));
        (
            Some(clip_version),
            Some(animator),
            if model_anchor { renderer } else { transform },
            model_anchor.then(|| EffectModelNode {
                model: AssetRef {
                    asset: model_version.asset,
                    revision: Some(model_version.revision),
                },
                node: id("plug"),
            }),
        )
    } else {
        (None, None, transform, None)
    };
    let target = |component, model_node| EffectTarget::Scene {
        scene: scene_asset,
        entity,
        component,
        instance_path: vec![],
        model_node,
    };
    let clock_target = animator.map(|a| target(a, None));
    let binding = EffectComponent {
        effect: AssetRef {
            asset: effect_version.asset,
            revision: Some(effect_version.revision),
        },
        enabled: true,
        seed_override: None,
        tint: [1.; 4],
        intensity: 1.,
        anchors: BTreeMap::from([(
            id("origin"),
            EffectAnchorBinding {
                target: target(anchor_component, node),
                offset: SceneTransform::default(),
            },
        )]),
        clock: clock_target
            .clone()
            .map_or(EffectClockBinding::Scene { group: id("fx") }, |target| {
                EffectClockBinding::Animator { target }
            }),
        clip_phase_maps: clip
            .zip(clock_target)
            .map(|(clip, target)| {
                vec![EffectClipPhaseMap {
                    clip: AssetRef {
                        asset: clip.asset,
                        revision: Some(clip.revision),
                    },
                    target,
                    phase_start_tick: 0,
                    phase_end_tick: 960,
                }]
            })
            .unwrap_or_default(),
        phase_offset_ticks: 0,
    };
    scene
        .add_component(&mut ids, entity, SceneComponentKind::Effect(binding))
        .unwrap();
    scene.validate().unwrap();
    let projection =
        project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
    let snapshot = SceneResourceSnapshot {
        provenance: None,
        residency_generation: 0,
        readiness: Default::default(),
        project: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(7),
        scene_asset,
        author_revision: 3,
        author_dirty: false,
        scene,
        resources,
        effects: BTreeMap::from([(effect_version, Arc::new(effect))]),
        effect_models: Default::default(),
        materials: Default::default(),
        textures: BTreeMap::from([(texture_version, Arc::new(texture))]),
        animations,
        gaussians: Default::default(),
        blocks,
        current_versions,
        projection,
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
    };
    assert_eq!(snapshot.effect_instances().unwrap().len(), 1);
    Fixture {
        snapshot,
        clip,
        animator,
    }
}

fn begin(
    session: &mut SceneExecutionSession,
    source: Arc<SceneResourceSnapshot>,
    options: SceneExecutionOptions,
) -> ScenePreparationTicket {
    session
        .control(SceneExecutionControl::Start(SceneExecutionStart {
            source,
            observer: OrbitCamera::default(),
            options,
        }))
        .unwrap()
        .unwrap()
}
fn ready(
    source: Arc<SceneResourceSnapshot>,
    options: SceneExecutionOptions,
) -> SceneExecutionSession {
    let mut session = SceneExecutionSession::default();
    let ticket = begin(&mut session, source.clone(), options);
    assert!(
        session
            .complete_preparation(ticket.run_id, Ok(source))
            .unwrap()
    );
    session
}
#[test]
fn confirmed_dirty_source_is_frozen_and_pause_preserves_mechanical_and_effect_frame() {
    let mut f = fixture(true, true);
    f.snapshot.author_dirty = true;
    f.snapshot.author_revision = 17;
    let baseline = f.snapshot.scene.clone();
    let source = Arc::new(f.snapshot);
    let mut session = ready(source.clone(), Default::default());
    assert!(Arc::ptr_eq(session.source().unwrap(), &source));
    session.advance(0.011).unwrap();
    session.advance(2.).unwrap();
    session.control(SceneExecutionControl::Pause).unwrap();
    let time = session.sample().unwrap();
    let projection = session.projection().unwrap().clone();
    let effect_time = session.effect_inputs()[0].frame.clone();
    assert!(!session.advance(300.).unwrap());
    session.observer.rotate(math::Vec2::new(12., 5.)).unwrap();
    assert_eq!(session.sample(), Some(time));
    assert_eq!(session.projection(), Some(&projection));
    assert_eq!(session.effect_inputs()[0].frame, &effect_time);
    assert_eq!(source.scene, baseline);
    assert!(source.author_dirty);
    assert_eq!(source.author_revision, 17);
    session.control(SceneExecutionControl::Resume).unwrap();
    session.advance(0.1).unwrap();
    assert!(session.sample().unwrap().seconds() > time.seconds());
    session.control(SceneExecutionControl::Stop).unwrap();
    assert!(session.source().is_none());
    assert_eq!(source.scene, baseline);
}
#[test]
fn stop_cancels_only_its_read_and_late_results_cannot_replace_a_new_run() {
    let f = fixture(false, false);
    let source = Arc::new(f.snapshot);
    let unrelated_author_operation = OperationContext::default();
    let mut session = SceneExecutionSession::default();
    let old = begin(&mut session, source.clone(), Default::default());
    session.stop();
    assert!(old.context.cancellation.is_cancelled());
    assert!(!unrelated_author_operation.cancellation.is_cancelled());
    let new = begin(&mut session, source.clone(), Default::default());
    assert_ne!(old.run_id, new.run_id);
    assert!(
        !session
            .complete_preparation(old.run_id, Ok(source.clone()))
            .unwrap()
    );
    assert!(
        !session
            .complete_preparation(old.run_id, Err("late failure".into()))
            .unwrap()
    );
    assert_eq!(session.state(), SceneExecutionState::Preparing);
    session
        .complete_preparation(new.run_id, Ok(source))
        .unwrap();
    assert_eq!(session.state(), SceneExecutionState::Running);
}
#[test]
fn changed_preparation_baseline_fails_and_releases_leases() {
    let source = Arc::new(fixture(false, false).snapshot);
    let mut session = SceneExecutionSession::default();
    let ticket = begin(&mut session, source.clone(), Default::default());
    let mut changed = (*source).clone();
    changed.author_revision += 1;
    assert!(
        session
            .complete_preparation(ticket.run_id, Ok(Arc::new(changed)))
            .is_err()
    );
    assert_eq!(session.state(), SceneExecutionState::Failed);
    assert!(session.error().is_some());
    assert!(session.source().is_none());
    assert!(ticket.context.cancellation.is_cancelled());
    assert_eq!(Arc::strong_count(&source), 1);
}
#[test]
fn unrelated_project_revision_can_continue_but_changed_dependency_stops() {
    let source = Arc::new(fixture(true, true).snapshot);
    let mut session = ready(source.clone(), Default::default());
    let mut authorized = (*source).clone();
    authorized.project_revision = source.project_revision.next().unwrap();
    assert!(session.reauthorize(&authorized));
    assert!(Arc::ptr_eq(session.source().unwrap(), &source));
    authorized
        .current_versions
        .values_mut()
        .next()
        .unwrap()
        .revision = SystemIdGenerator.generate();
    assert!(!session.reauthorize(&authorized));
    assert_eq!(session.state(), SceneExecutionState::Stopped);
}
#[test]
fn preview_autoplay_is_runtime_only_and_authored_policy_holds_false_animators() {
    let mut f = fixture(true, true);
    let animator = f.animator.unwrap();
    let SceneComponentKind::Animator { autoplay, .. } =
        &mut f.snapshot.scene.components.get_mut(&animator).unwrap().kind
    else {
        unreachable!()
    };
    *autoplay = false;
    let source = Arc::new(f.snapshot);
    let mut preview = ready(source.clone(), Default::default());
    let mut authored = ready(
        source.clone(),
        SceneExecutionOptions {
            autoplay: SceneAutoPlay::Authored,
            ..Default::default()
        },
    );
    let original = authored.projection().unwrap().clone();
    preview.advance(2.).unwrap();
    authored.advance(2.).unwrap();
    assert_ne!(preview.projection(), Some(&original));
    assert_eq!(authored.projection(), Some(&original));
    assert!(matches!(
        source.scene.components[&animator].kind,
        SceneComponentKind::Animator {
            autoplay: false,
            ..
        }
    ));
}
#[test]
fn explicit_exact_selection_overrides_author_order_without_rewriting_it() {
    let mut f = fixture(true, true);
    let animator = f.animator.unwrap();
    let first = f.clip.unwrap();
    let alternate = version();
    let mut clip = (*f.snapshot.animations[&first]).clone();
    clip.clip.name = "Different clip".into();
    clip.clip.tracks[0].translation.as_mut().unwrap().values[3] = 20.;
    f.snapshot.animations.insert(alternate, Arc::new(clip));
    f.snapshot
        .current_versions
        .insert(alternate.asset, alternate);
    let SceneComponentKind::Animator { clips, .. } =
        &mut f.snapshot.scene.components.get_mut(&animator).unwrap().kind
    else {
        unreachable!()
    };
    clips.push(alternate.asset);
    // FX mapping intentionally exists only for the authored first clip: explicit alternate yields a warning.
    let source = Arc::new(f.snapshot);
    let mut automatic = ready(source.clone(), Default::default());
    let mut explicit = ready(
        source.clone(),
        SceneExecutionOptions {
            clips: BTreeMap::from([(ProjectedComponentId::Author(animator), alternate)]),
            ..Default::default()
        },
    );
    automatic.advance(2.).unwrap();
    explicit.advance(2.).unwrap();
    assert_ne!(automatic.projection(), explicit.projection());
    assert!(
        matches!(&source.scene.components[&animator].kind, SceneComponentKind::Animator { clips, .. } if clips == &vec![first.asset, alternate.asset])
    );
    let mut options = SceneExecutionOptions::default();
    options
        .clips
        .insert(ProjectedComponentId::Author(animator), version());
    let mut invalid = SceneExecutionSession::default();
    let ticket = begin(&mut invalid, source.clone(), options);
    assert!(
        invalid
            .complete_preparation(ticket.run_id, Ok(source))
            .is_err()
    );
}
#[test]
fn controller_is_reported_and_invalid_delta_preserves_last_frame() {
    let mut f = fixture(true, true);
    let mut running = ready(Arc::new(f.snapshot.clone()), Default::default());
    running.advance(0.5).unwrap();
    let time = running.sample();
    let projection = running.projection().cloned();
    assert!(running.advance(f64::NAN).is_err());
    assert_eq!(running.sample(), time);
    assert_eq!(running.projection(), projection.as_ref());
    let SceneComponentKind::Animator { controller, .. } = &mut f
        .snapshot
        .scene
        .components
        .get_mut(&f.animator.unwrap())
        .unwrap()
        .kind
    else {
        unreachable!()
    };
    *controller = Some(SystemIdGenerator.generate());
    let source = Arc::new(f.snapshot);
    let mut unsupported = SceneExecutionSession::default();
    let ticket = begin(&mut unsupported, source.clone(), Default::default());
    let error = unsupported
        .complete_preparation(ticket.run_id, Ok(source))
        .unwrap_err();
    assert!(error.contains("Controller"));
}
#[test]
fn empty_scene_runs_and_stop_releases_source_for_twenty_cycles() {
    let mut source = fixture(false, false).snapshot;
    source.scene = SceneDocument::new("Static scene");
    source.projection = project_static_scene(
        &source.scene,
        &source.resources,
        ProjectionLimits::default(),
        &|| false,
    )
    .unwrap();
    source.effects.clear();
    source.textures.clear();
    source.blocks.clear();
    source.current_versions.clear();
    let source = Arc::new(source);
    let mut session = SceneExecutionSession::default();
    let mut ids = BTreeSet::new();
    for _ in 0..20 {
        let ticket = begin(&mut session, source.clone(), Default::default());
        assert!(ids.insert(ticket.run_id.value()));
        session
            .complete_preparation(ticket.run_id, Ok(source.clone()))
            .unwrap();
        session.advance(2.).unwrap();
        assert!(session.effect_inputs().is_empty());
        session.stop();
        assert_eq!(Arc::strong_count(&source), 1);
    }
}
#[test]
fn separate_animators_keep_independent_authored_clips_and_speeds() {
    let mut f = fixture(true, true);
    let mut ids = SystemIdGenerator;
    let second = f
        .snapshot
        .scene
        .create_entity(&mut ids, None, "Second engine")
        .unwrap();
    let model = *f.snapshot.resources.models.keys().next().unwrap();
    f.snapshot
        .scene
        .add_component(
            &mut ids,
            second,
            SceneComponentKind::MeshRenderer {
                model,
                materials: vec![],
                material_bindings: vec![],
                cast_shadows: false,
                receive_shadows: false,
            },
        )
        .unwrap();
    let v = version();
    let mut clip = (*f.snapshot.animations[&f.clip.unwrap()]).clone();
    clip.clip.name = "Second authored clip".into();
    clip.clip.tracks[0].translation.as_mut().unwrap().values[3] = 18.;
    f.snapshot.animations.insert(v, Arc::new(clip));
    f.snapshot.current_versions.insert(v.asset, v);
    let animator = f
        .snapshot
        .scene
        .add_component(
            &mut ids,
            second,
            SceneComponentKind::Animator {
                controller: None,
                clips: vec![v.asset],
                autoplay: false,
                speed: 2.,
            },
        )
        .unwrap();
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        ProjectionLimits::default(),
        &|| false,
    )
    .unwrap();
    let source = Arc::new(f.snapshot);
    let mut session = ready(source.clone(), Default::default());
    session.advance(1.).unwrap();
    let runtime = session.running.as_ref().unwrap();
    assert_eq!(
        runtime
            .state
            .animator(ProjectedComponentId::Author(f.animator.unwrap()))
            .unwrap()
            .sample()
            .clip,
        f.clip.unwrap()
    );
    assert_eq!(
        runtime
            .state
            .animator(ProjectedComponentId::Author(animator))
            .unwrap()
            .sample()
            .clip,
        v
    );
    let model = &source.resources.models[&model];
    let target = source
        .resolve_animator_renderer(
            ProjectedComponentId::Author(animator),
            AssetRef {
                asset: v.asset,
                revision: Some(v.revision),
            },
        )
        .unwrap();
    let expected = apply_node_animation_to_instance(
        &source.projection,
        model,
        &source.animations[&v].clip,
        2.,
        target.component,
    )
    .unwrap();
    let actual_second: Vec<_> = runtime
        .state
        .projection()
        .draws
        .iter()
        .filter(|d| d.entity == ProjectedEntityId::Author(second))
        .collect();
    let expected_second: Vec<_> = expected
        .draws
        .iter()
        .filter(|d| d.entity == ProjectedEntityId::Author(second))
        .collect();
    assert_eq!(actual_second, expected_second);
}
#[test]
fn dropping_session_cancels_pending_preparation_and_low_quality_cannot_start_runtime() {
    let source = Arc::new(fixture(false, false).snapshot);
    let ticket = {
        let mut session = SceneExecutionSession::default();
        begin(&mut session, source.clone(), Default::default())
    };
    assert!(ticket.context.cancellation.is_cancelled());
    let mut session = SceneExecutionSession::default();
    let ticket = begin(&mut session, source.clone(), Default::default());
    let mut incomplete = (*source).clone();
    incomplete.demand = cell_3d::display::ResourceDemand::FLAT;
    assert!(
        session
            .complete_preparation(ticket.run_id, Ok(Arc::new(incomplete)))
            .unwrap_err()
            .contains("资源")
    );
}

#[test]
fn paused_progressive_resources_reveal_current_fx_without_advancing_or_replacing_authority() {
    use scene_editor::SceneResourceReadiness::{Pending, Ready};
    let f = fixture(true, true);
    let mut ready_source = f.snapshot;
    ready_source.author_dirty = true;
    ready_source.readiness = ready_source
        .current_versions
        .values()
        .copied()
        .map(|v| (v, Ready))
        .collect();
    ready_source.residency_generation = 2;
    let complete = Arc::new(ready_source);
    let mut partial = (*complete).clone();
    partial.residency_generation = 0;
    partial
        .readiness
        .values_mut()
        .for_each(|state| *state = Pending);
    partial.blocks.clear();
    partial.prepared = Default::default();
    let partial = Arc::new(partial);
    let mut session = ready(partial.clone(), Default::default());
    session.advance(0.5).unwrap();
    session.control(SceneExecutionControl::Pause).unwrap();
    session.observer.rotate(math::Vec2::new(13., 7.)).unwrap();
    let time = session.sample();
    let pose = session.projection().cloned();
    let camera = session.observer;
    assert!(session.effect_inputs().is_empty());
    assert_eq!(
        session.projection().unwrap().draws.len(),
        1,
        "logical pose exists even before geometry arrives"
    );
    let mut reference = ready(complete.clone(), Default::default());
    reference.advance(0.5).unwrap();
    let expected = reference.effect_inputs()[0].frame.clone();
    assert!(session.update_resources(complete.clone()).unwrap());
    assert_eq!(session.state(), SceneExecutionState::Paused);
    assert_eq!(session.sample(), time);
    assert_eq!(session.projection(), pose.as_ref());
    assert_eq!(session.observer, camera);
    assert_eq!(session.effect_inputs()[0].frame, &expected);
    assert!(Arc::ptr_eq(session.source().unwrap(), &complete));
    assert!(
        !session.update_resources(partial).unwrap(),
        "late generation cannot regress the ready view"
    );
    assert!(!session.update_resources(complete.clone()).unwrap());
    assert_eq!(session.sample(), time);
    assert!(complete.author_dirty);
}

#[test]
fn progressive_foreign_baseline_or_residency_loss_preserves_live_session() {
    use scene_editor::SceneResourceReadiness::{Pending, Ready};
    let mut source = fixture(false, false).snapshot;
    source.readiness = source
        .current_versions
        .values()
        .copied()
        .map(|v| (v, Ready))
        .collect();
    source.residency_generation = 2;
    let source = Arc::new(source);
    let mut session = ready(source.clone(), Default::default());
    session.advance(0.25).unwrap();
    session.control(SceneExecutionControl::Pause).unwrap();
    let time = session.sample();
    let old_frame = session.effect_inputs()[0].frame.clone();
    let mut foreign = (*source).clone();
    foreign.residency_generation += 1;
    foreign.author_revision += 1;
    assert!(session.update_resources(Arc::new(foreign)).is_err());
    let mut regressed = (*source).clone();
    regressed.residency_generation += 1;
    *regressed.readiness.values_mut().next().unwrap() = Pending;
    assert!(session.update_resources(Arc::new(regressed)).is_err());
    let mut dropped = (*source).clone();
    dropped.residency_generation += 1;
    dropped.blocks.clear();
    assert!(session.update_resources(Arc::new(dropped)).is_err());
    assert!(Arc::ptr_eq(session.source().unwrap(), &source));
    assert_eq!(session.sample(), time);
    assert_eq!(session.effect_inputs()[0].frame, &old_frame);
    assert_eq!(session.state(), SceneExecutionState::Paused);
}

#[test]
fn stop_and_drop_cancel_remaining_reads_after_initial_runtime_frame_is_ready() {
    for drop_session in [false, true] {
        let source = Arc::new(fixture(false, false).snapshot);
        let mut session = SceneExecutionSession::default();
        let ticket = begin(&mut session, source.clone(), Default::default());
        session
            .complete_preparation(ticket.run_id, Ok(source.clone()))
            .unwrap();
        assert!(!ticket.context.cancellation.is_cancelled());
        session.control(SceneExecutionControl::Pause).unwrap();
        let mut next = (*source).clone();
        next.residency_generation += 1;
        assert!(session.update_resources(Arc::new(next)).unwrap());
        assert!(!ticket.context.cancellation.is_cancelled());
        if drop_session {
            drop(session);
        } else {
            session.control(SceneExecutionControl::Stop).unwrap();
        }
        assert!(
            ticket.context.cancellation.is_cancelled(),
            "ready/paused runtime still owns the progressive read lifetime"
        );
    }
}

#[test]
fn authority_revalidation_stops_changed_source_and_cancels_running_reads() {
    let source = Arc::new(fixture(true, true).snapshot);
    let mut session = SceneExecutionSession::default();
    let ticket = begin(&mut session, source.clone(), Default::default());
    session
        .complete_preparation(ticket.run_id, Ok(source.clone()))
        .unwrap();
    session.advance(0.5).unwrap();
    session.control(SceneExecutionControl::Pause).unwrap();
    // Resource admission errors deliberately preserve the last valid Run; authority invalidation
    // is a separate decision and must invoke reauthorize/Stop in the composition root.
    let mut changed = (*source).clone();
    changed.author_revision += 1;
    changed.residency_generation += 1;
    assert!(session.update_resources(Arc::new(changed.clone())).is_err());
    assert_eq!(session.state(), SceneExecutionState::Paused);
    assert!(!ticket.context.cancellation.is_cancelled());
    assert!(!session.reauthorize(&changed));
    assert_eq!(session.state(), SceneExecutionState::Stopped);
    assert!(session.source().is_none());
    assert!(ticket.context.cancellation.is_cancelled());
}
