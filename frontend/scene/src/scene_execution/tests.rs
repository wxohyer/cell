//! 使用带动画附件和特效的微型授权快照，回归应用持有的运行状态。
use cell_player::scene::execution::*;
use cell_3d::animation::{
    AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
};
use cell_3d::{asset::*, document::*, effects::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use editor_resources::{scene::IntoSceneRuntimeSource, scene_effects::SceneSnapshotView};
use scene_editor::SceneResourceSnapshot;
use cell_player::scene::runtime_overrides::{RuntimeSceneState, same_frozen_scene_source};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Scene 运行回归夹具，持有只读场景快照与可选 Clip/Animator 身份。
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
        thumbnail_view: Default::default(),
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
    scene.schema_version = 1;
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
        encoding: cell_3d::asset::TextureEncoding::Raw,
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
        "paths":[],"surfaces":[],"systems":[{"id":"particles","name":"ParticleSystem","enabled":true,"kind":{"type":"particle_system","definition":{"emitters":[{
            "id":"stationary","anchor":"origin","space":"anchor_local",
            "transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]},
            "window":[0,1],"rate_per_second":0,"bursts":[{"tick":0,"count":1}],"lifetime_ticks":[960,960],
            "motion":{"kind":"ballistic","speed":[0,0],"cone_degrees":0,"acceleration":[0,0,0]},
            "output":{"texture":"white","blend":"alpha","intensity":1},
            "size_over_life":[{"u":0,"value":0.04},{"u":1,"value":0.04}],
            "color_over_life":[{"u":0,"value":[1,1,1,1]},{"u":1,"value":[1,1,1,1]}]
        }]}}}]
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
        project_revision: cell_project::ProjectRevision::new(7),
        author_revision: 3,
        author_dirty: false,
        stats: Default::default(),
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            residency_generation: 0,
            readiness: Default::default(),
            project: ids.generate(),
            scene_asset,
            scene,
            resources,
            effects: BTreeMap::from([(effect_version, Arc::new(effect))]),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: BTreeMap::from([(texture_version, Arc::new(texture))]),
            animations,
            gaussians: Default::default(),
            audios: Default::default(),
            blocks,
            current_versions,
            projection,
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    };
    assert_eq!(snapshot.effect_instances().unwrap().len(), 1);
    Fixture {
        snapshot,
        clip,
        animator,
    }
}

// 准备取消、迟到回执与授权失效由 ApplicationRun 负责；
// 组合根测试直接覆盖这些合同，不依赖已移除的前端外壳。
#[test]
fn frozen_source_comparison_distinguishes_unrelated_revision_from_dependency_changes() {
    let source = fixture(true, true).snapshot;
    let mut authorized = source.clone();
    authorized.project_revision = source.project_revision.next().unwrap();
    assert!(same_frozen_scene_source(&source, &authorized));
    authorized
        .current_versions
        .values_mut()
        .next()
        .unwrap()
        .revision = SystemIdGenerator.generate();
    assert!(!same_frozen_scene_source(&source, &authorized));
}

#[test]
fn confirmed_dirty_source_is_frozen_and_pause_preserves_mechanical_and_effect_frame() {
    let mut f = fixture(true, true);
    f.snapshot.author_dirty = true;
    f.snapshot.author_revision = 17;
    let baseline = f.snapshot.scene.clone();
    let source = Arc::new(f.snapshot);
    let mut runtime =
        RuntimeSceneState::new_with_options(source.clone(), BTreeMap::new(), true).unwrap();
    assert_eq!(
        runtime.source().source_identity,
        source.scene_source_identity()
    );
    runtime.advance(0.011).unwrap();
    runtime.advance(2.).unwrap();
    runtime.pause();
    let time = runtime.sample();
    let projection = runtime.projection().clone();
    let effect_time = runtime.effect_inputs()[0].frame.clone();
    assert!(!runtime.advance(300.).unwrap());
    let mut observer = render::three_d::OrbitCamera::default();
    observer.rotate(math::Vec2::new(12., 5.)).unwrap();
    assert_eq!(runtime.sample(), time);
    assert_eq!(runtime.projection(), &projection);
    assert_eq!(runtime.effect_inputs()[0].frame, &effect_time);
    assert_eq!(source.scene, baseline);
    assert!(source.author_dirty);
    assert_eq!(source.author_revision, 17);
    runtime.resume();
    runtime.advance(0.1).unwrap();
    assert!(runtime.sample().seconds() > time.seconds());
    drop(runtime);
    assert_eq!(Arc::strong_count(&source), 1);
    assert_eq!(source.scene, baseline);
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
    let mut preview =
        RuntimeSceneState::new_with_options(source.clone(), BTreeMap::new(), true).unwrap();
    let mut authored = RuntimeSceneState::new(source.clone()).unwrap();
    let original = authored.projection().clone();
    preview.advance(2.).unwrap();
    authored.advance(2.).unwrap();
    assert_ne!(preview.projection(), &original);
    assert_eq!(authored.projection(), &original);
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
    // 特效映射有意只配置给作者首个 Clip；明确选择其他片段时产生警告。
    let source = Arc::new(f.snapshot);
    let mut automatic =
        RuntimeSceneState::new_with_options(source.clone(), BTreeMap::new(), true).unwrap();
    let mut explicit = RuntimeSceneState::new_with_options(
        source.clone(),
        BTreeMap::from([(ProjectedComponentId::Author(animator), alternate)]),
        true,
    )
    .unwrap();
    automatic.advance(2.).unwrap();
    explicit.advance(2.).unwrap();
    assert_ne!(automatic.projection(), explicit.projection());
    assert!(
        matches!(&source.scene.components[&animator].kind, SceneComponentKind::Animator { clips, .. } if clips == &vec![first.asset, alternate.asset])
    );
    assert!(
        RuntimeSceneState::new_with_options(
            source,
            BTreeMap::from([(ProjectedComponentId::Author(animator), version())]),
            true
        )
        .is_err()
    );
}
#[test]
fn controller_is_reported_and_invalid_delta_preserves_last_frame() {
    let mut f = fixture(true, true);
    let mut running =
        RuntimeSceneState::new_with_options(Arc::new(f.snapshot.clone()), BTreeMap::new(), true)
            .unwrap();
    running.advance(0.5).unwrap();
    let time = running.sample();
    let projection = running.projection().clone();
    assert!(running.advance(f64::NAN).is_err());
    assert_eq!(running.sample(), time);
    assert_eq!(running.projection(), &projection);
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
    let error = RuntimeSceneState::new(source)
        .err()
        .expect("unsupported controller must fail");
    assert!(error.contains("Controller"));
}
#[test]
fn empty_runtime_drop_releases_source_for_twenty_independent_render_runs() {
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
    let mut ids = BTreeSet::new();
    for _ in 0..20 {
        let run = SceneRunId::new().unwrap();
        assert!(ids.insert(run.value()));
        let mut state = RuntimeSceneState::new(source.clone()).unwrap();
        state.advance(2.).unwrap();
        assert!(state.effect_inputs().is_empty());
        drop(state);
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
    let mut runtime =
        RuntimeSceneState::new_with_options(source.clone(), BTreeMap::new(), true).unwrap();
    runtime.advance(1.).unwrap();
    let runtime = &runtime;
    assert_eq!(
        runtime
            .animator(ProjectedComponentId::Author(f.animator.unwrap()))
            .unwrap()
            .sample()
            .clip,
        f.clip.unwrap()
    );
    assert_eq!(
        runtime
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
    let complete_runtime = complete.clone().into_runtime_source().unwrap();
    let mut partial = (*complete_runtime).clone();
    partial.residency_generation = 0;
    partial
        .readiness
        .values_mut()
        .for_each(|state| *state = Pending);
    partial.blocks.clear();
    partial.prepared = Default::default();
    let partial = Arc::new(partial);
    let mut runtime =
        RuntimeSceneState::new_with_options(partial.clone(), BTreeMap::new(), true).unwrap();
    runtime.advance(0.5).unwrap();
    runtime.pause();
    let mut observer = render::three_d::OrbitCamera::default();
    observer.rotate(math::Vec2::new(13., 7.)).unwrap();
    let time = runtime.sample();
    let pose = runtime.projection().clone();
    let camera = observer;
    assert!(runtime.effect_inputs().is_empty());
    assert_eq!(
        runtime.projection().draws.len(),
        1,
        "logical pose exists even before geometry arrives"
    );
    let mut reference =
        RuntimeSceneState::new_with_options(complete_runtime.clone(), BTreeMap::new(), true)
            .unwrap();
    reference.advance(0.5).unwrap();
    let expected = reference.effect_inputs()[0].frame.clone();
    assert!(runtime.update_resources(complete_runtime.clone()).unwrap());
    assert!(!runtime.is_playing());
    assert_eq!(runtime.sample(), time);
    assert_eq!(runtime.projection(), &pose);
    assert_eq!(observer, camera);
    assert_eq!(runtime.effect_inputs()[0].frame, &expected);
    assert!(Arc::ptr_eq(runtime.source(), &complete_runtime));
    assert!(
        !runtime.update_resources(partial).unwrap(),
        "late generation cannot regress the ready view"
    );
    assert!(!runtime.update_resources(complete_runtime.clone()).unwrap());
    assert_eq!(runtime.sample(), time);
    assert!(complete.author_dirty);
}

#[test]
fn progressive_foreign_baseline_or_residency_loss_preserves_live_runtime() {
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
    let mut runtime =
        RuntimeSceneState::new_with_options(source.clone(), BTreeMap::new(), true).unwrap();
    runtime.advance(0.25).unwrap();
    runtime.pause();
    let time = runtime.sample();
    let old_frame = runtime.effect_inputs()[0].frame.clone();
    let mut foreign = (*source).clone();
    foreign.residency_generation += 1;
    foreign.author_revision += 1;
    assert!(runtime.update_resources(Arc::new(foreign)).is_err());
    let mut regressed = (*source).clone();
    regressed.residency_generation += 1;
    *regressed.readiness.values_mut().next().unwrap() = Pending;
    assert!(runtime.update_resources(Arc::new(regressed)).is_err());
    let mut dropped = (*source).clone();
    dropped.residency_generation += 1;
    dropped.blocks.clear();
    assert!(runtime.update_resources(Arc::new(dropped)).is_err());
    assert_eq!(
        runtime.source().source_identity,
        source.scene_source_identity()
    );
    assert_eq!(runtime.sample(), time);
    assert_eq!(runtime.effect_inputs()[0].frame, &old_frame);
    assert!(!runtime.is_playing());
}
