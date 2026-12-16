//! CPU frame assembly regressions. Small validated snapshots avoid source IO and large imports.
use cell_3d::animation::{
    AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
};
use cell_3d::{asset::*, document::*, effects::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_resources::scene::SceneRuntimeSnapshot as SceneResourceSnapshot;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

pub struct Fixture {
    pub snapshot: SceneResourceSnapshot,
    pub entity: SceneEntityId,
    pub clip: Option<ResourceVersion>,
    pub animator: Option<SceneComponentId>,
}
pub fn id(s: &str) -> LocalId {
    LocalId::new(s).unwrap()
}
pub fn version() -> ResourceVersion {
    ResourceVersion {
        asset: SystemIdGenerator.generate(),
        revision: SystemIdGenerator.generate(),
    }
}
pub fn tiny_model() -> (ModelAsset, Vec<u8>) {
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
pub fn fixture(with_model: bool, model_anchor: bool) -> Fixture {
    let mut ids = SystemIdGenerator;
    let scene_asset = ids.generate();
    let effect_version = version();
    let texture_version = version();
    let mut scene = SceneDocument::new("Small FX frame fixture");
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
    let mut snapshot = SceneResourceSnapshot {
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
        root_kind: cell_resources::scene::SceneRootKind::Scene,
        source_identity: None,
        effect_version_aliases: Default::default(),
    };
    // Offline fixture preparation: production ScenePreview never falls back to UI-thread decode.
    let mut primitives = BTreeMap::new();
    for model in snapshot.resources.models.values() {
        for primitive in model
            .document
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
        {
            let key = PrimitiveKey {
                model: model.version,
                primitive: primitive.id.clone(),
            };
            let decoded = model
                .document
                .decode_verified_primitive(&primitive.id, 1024 * 1024, |block| {
                    snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
                })
                .unwrap();
            primitives.insert(key, Arc::new(decoded));
        }
    }
    let mips = snapshot
        .textures
        .iter()
        .map(|(version, texture)| {
            (
                *version,
                Arc::new(
                    texture
                        .decode_verified_mips(1024 * 1024, |block| {
                            snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
                        })
                        .unwrap(),
                ),
            )
        })
        .collect();
    snapshot.prepared = cell_resources::PreparedResources::from_verified(primitives, mips);
    assert_eq!(snapshot.effect_instances().unwrap().len(), 1);
    Fixture {
        snapshot,
        entity,
        clip,
        animator,
    }
}

use cell_3d::parametric::*;
use cell_id::SequenceIdGenerator;
pub fn parameter_source() -> (Arc<SceneResourceSnapshot>, SceneComponentId) {
    let mut ids = SequenceIdGenerator::new(8899);
    let mut scene = SceneDocument::new("Worker");
    let entity = scene.create_entity(&mut ids, None, "Grid").unwrap();
    let id = ids.generate();
    scene.entities.get_mut(&entity).unwrap().components.push(id);
    scene.components.insert(
        id,
        SceneComponent {
            id,
            entity,
            kind: ParametricMeshKind::Grid.default_mesh().into_component(),
        },
    );
    let projection =
        project_static_scene(&scene, &Default::default(), Default::default(), &|| false).unwrap();
    let mut prepared = cell_resources::PreparedResources::default();
    prepared.prepare_generated(&projection).unwrap();
    (
        Arc::new(SceneResourceSnapshot {
            project: ids.generate(),
            scene_asset: ids.generate(),
            scene,
            resources: SceneProjectionResources {
                generated: projection.generated.clone(),
                ..Default::default()
            },
            effects: BTreeMap::new(),
            effect_models: BTreeMap::new(),
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            animations: BTreeMap::new(),
            gaussians: BTreeMap::new(),
            audios: Default::default(),
            blocks: BTreeMap::new(),
            current_versions: BTreeMap::new(),
            projection,
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared,
            residency_generation: 0,
            readiness: BTreeMap::new(),
            root_kind: cell_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
        id,
    )
}
