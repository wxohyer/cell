//! CPU frame assembly regressions. Small validated snapshots avoid source IO and large imports.
use super::*;
use cell_3d::animation::{
    AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde_json::json;
use std::sync::Arc;

pub(crate) struct Fixture {
    pub(crate) snapshot: SceneResourceSnapshot,
    entity: SceneEntityId,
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
pub(crate) fn fixture(with_model: bool, model_anchor: bool) -> Fixture {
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
        project_revision: cell_project::ProjectRevision::new(7),
        scene_asset,
        author_revision: 3,
        author_dirty: false,
        provenance: None,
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
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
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
    snapshot.prepared = editor_resources::PreparedResources::from_verified(primitives, mips);
    assert_eq!(snapshot.effect_instances().unwrap().len(), 1);
    Fixture {
        snapshot,
        entity,
        clip,
        animator,
    }
}

#[test]
fn model_node_anchor_applies_import_scale_exactly_once() {
    let f = fixture(true, true);
    let mut effects = SceneEffects::default();
    let projection = effects
        .sample(
            &f.snapshot,
            f.clip,
            TimeSample::from_ticks(120., 0).unwrap(),
            true,
            true,
            None,
        )
        .unwrap();
    let particle = &effects.inputs()[0].frame.particles[0];
    // Scene x=10; imported root scale=.03; animated child x=3 at one second.
    assert!(
        (particle.position[0] - 10.09).abs() < 1e-9,
        "{:?}",
        particle.position
    );
    assert!(
        (projection.draws[0].world.transform_point([0.; 3])[0] - particle.position[0]).abs() < 1e-9
    );
    assert!((particle.size - 0.0012).abs() < 1e-9);
}

#[test]
fn repeated_frame_assembly_and_render_inputs_do_not_advance_time() {
    let f = fixture(true, true);
    let before = f.snapshot.scene.clone();
    let sample = TimeSample::from_ticks(123.5, 11).unwrap();
    let mut effects = SceneEffects::default();
    let first = effects
        .sample(&f.snapshot, f.clip, sample, true, true, None)
        .unwrap();
    let first_frame = effects.inputs()[0].frame.clone();
    for _ in 0..8 {
        assert_eq!(effects.inputs()[0].frame, &first_frame);
        assert_eq!(
            effects
                .sample(&f.snapshot, f.clip, sample, true, false, None)
                .unwrap(),
            first
        );
        assert_eq!(effects.inputs()[0].frame, &first_frame);
    }
    assert_eq!(sample.ticks(), 123.5);
    assert_eq!(f.snapshot.scene, before);
    assert!(!f.snapshot.author_dirty);
}

#[test]
fn inactive_animator_without_renderer_cannot_break_active_scene() {
    let mut f = fixture(true, false);
    let entity = f
        .snapshot
        .scene
        .create_entity(&mut SystemIdGenerator, None, "Inactive invalid subtree")
        .unwrap();
    f.snapshot
        .scene
        .add_component(
            &mut SystemIdGenerator,
            entity,
            SceneComponentKind::Animator {
                controller: None,
                clips: vec![f.clip.unwrap().asset],
                autoplay: true,
                speed: 0.25,
            },
        )
        .unwrap();
    f.snapshot.scene.entities.get_mut(&entity).unwrap().active = false;
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    assert_eq!(group_duration(&f.snapshot, f.clip), 8.);
    let mut effects = SceneEffects::default();
    effects
        .sample(
            &f.snapshot,
            f.clip,
            TimeSample::from_ticks(120., 0).unwrap(),
            true,
            true,
            None,
        )
        .unwrap();
    assert_eq!(effects.inputs().len(), 1);
}

#[test]
fn authored_animator_speed_sets_shared_group_duration() {
    for (speed, expected) in [(0.5, 16.), (2., 4.)] {
        let mut f = fixture(true, true);
        let SceneComponentKind::Animator { speed: value, .. } = &mut f
            .snapshot
            .scene
            .components
            .get_mut(&f.animator.unwrap())
            .unwrap()
            .kind
        else {
            panic!()
        };
        *value = speed;
        assert_eq!(group_duration(&f.snapshot, f.clip), expected);
        let mut effects = SceneEffects::default();
        effects
            .sample(
                &f.snapshot,
                f.clip,
                TimeSample::from_ticks(120., 0).unwrap(),
                true,
                false,
                None,
            )
            .unwrap();
        assert!(
            (effects.inputs()[0].frame.particles[0].position[0] - (10. + 0.03 * (2. + speed)))
                .abs()
                < 1e-9
        );
    }
}

#[test]
fn draft_moves_mechanical_draws_and_effects_together_without_author_write() {
    let f = fixture(true, true);
    let before = f.snapshot.scene.clone();
    let sample = TimeSample::from_ticks(120., 0).unwrap();
    let mut effects = SceneEffects::default();
    let rest = effects
        .sample(&f.snapshot, f.clip, sample, true, true, None)
        .unwrap();
    let rest_x = effects.inputs()[0].frame.particles[0].position[0];
    let draft = SceneTransform {
        translation: [12., 0., 0.],
        ..Default::default()
    };
    let moved = effects
        .sample(
            &f.snapshot,
            f.clip,
            sample,
            true,
            false,
            Some((f.entity, draft)),
        )
        .unwrap();
    assert!((effects.inputs()[0].frame.particles[0].position[0] - rest_x - 2.).abs() < 1e-9);
    let a = rest.draws[0].world.transform_point([0.; 3]);
    let b = moved.draws[0].world.transform_point([0.; 3]);
    assert!((b[0] - a[0] - 2.).abs() < 1e-9);
    assert_eq!(f.snapshot.scene, before);
    assert_eq!(f.snapshot.author_revision, 3);
    assert!(!f.snapshot.author_dirty);
    assert_eq!(
        effects
            .sample(&f.snapshot, f.clip, sample, true, false, None)
            .unwrap(),
        rest
    );
}

#[test]
fn effects_only_scene_has_fit_bounds_and_a_current_frame() {
    let f = fixture(false, false);
    assert!(f.snapshot.projection.bounds.is_none());
    assert!(f.snapshot.animations.is_empty());
    assert_eq!(group_duration(&f.snapshot, None), 8.);
    let mut effects = SceneEffects::default();
    let projection = effects
        .sample(
            &f.snapshot,
            None,
            TimeSample::from_ticks(120., 0).unwrap(),
            true,
            true,
            None,
        )
        .unwrap();
    assert!(projection.draws.is_empty());
    let bounds = effects.bounds.expect("FX-only Scene must fit effects");
    assert!(bounds.min[0] < 10. && bounds.max[0] > 10.);
    assert_eq!(effects.inputs()[0].frame.particles.len(), 1);
    assert_eq!(
        effects.inputs()[0].frame.particles[0].position,
        [10., 0., 0.]
    );
}

#[test]
fn unmapped_clip_skips_only_effect_and_keeps_mechanics_running() {
    let mut f = fixture(true, false);
    let original = f.clip.unwrap();
    let other = version();
    let mut clip = (*f.snapshot.animations[&original]).clone();
    clip.clip.name = "Unmapped".into();
    f.snapshot.animations.insert(other, Arc::new(clip));
    f.snapshot.current_versions.insert(other.asset, other);
    let SceneComponentKind::Animator { clips, .. } = &mut f
        .snapshot
        .scene
        .components
        .get_mut(&f.animator.unwrap())
        .unwrap()
        .kind
    else {
        panic!("animator")
    };
    clips.push(other.asset);
    let mut state = SceneEffects::default();
    let time = TimeSample::from_ticks(60., 0).unwrap();
    let posed = state
        .sample(&f.snapshot, Some(other), time, true, false, None)
        .unwrap();
    assert!(state.inputs().is_empty());
    assert!(
        state
            .warning
            .as_deref()
            .is_some_and(|s| s.contains("Unmapped"))
    );
    assert!(
        posed
            .draws
            .iter()
            .zip(&f.snapshot.projection.draws)
            .any(|(a, b)| a.world != b.world)
    );
    state
        .sample(&f.snapshot, Some(original), time, true, false, None)
        .unwrap();
    assert_eq!(state.inputs().len(), 1);
    assert!(state.warning.is_none());
}

#[test]
fn accepting_a_new_scene_releases_picker_without_hover_or_encode() {
    let first = fixture(true, false);
    let mut preview = crate::scene_preview::ScenePreview::default();
    preview.accept_snapshot(&first.snapshot);
    assert!(
        preview
            .pick(
                &first.snapshot,
                math::Vec2::splat(200.),
                math::Vec2::splat(100.)
            )
            .unwrap()
            .hits
            .is_empty()
    );
    preview.seed_picker_for_test(&first.snapshot);
    assert!(preview.pick_cache_stats().cached_primitives > 0);
    let empty = fixture(false, false);
    preview.accept_snapshot(&empty.snapshot);
    assert_eq!(
        preview.pick_cache_stats(),
        cell_3d::picking::PickStats::default()
    );
}

#[test]
#[ignore = "requires actual GPU; paused ScenePreview evaluation and view redraw regression"]
fn paused_scene_camera_redraw_reuses_evaluation_and_preserves_drafts() {
    use cell_graphics::paint_image::ExternalImageId;
    use eui_winit::UiGpuFrame;
    use math::{Rect, Vec2};
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("Scene preparation GPU {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        render::RenderContext::new(instance, device, queue, None, None)
    });
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let f = fixture(true, true);
    let entity = f.entity;
    let snapshot = Arc::new(f.snapshot);
    let authored = snapshot.scene.clone();
    let mut preview = crate::scene_preview::ScenePreview::default();
    preview.set_animation_clip(f.clip);
    preview.seek_animation(&snapshot, 0.5).unwrap();
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.));
    let settle_uploads = std::cell::Cell::new(true);
    let frame_limits = std::cell::Cell::new(eui_winit::FrameResourceLimits::default());
    let mut frame = |preview: &mut crate::scene_preview::ScenePreview,
                     source: Option<&Arc<SceneResourceSnapshot>>|
     -> Result<Vec<u8>, String> {
        for _ in 0..32 {
            let mut resources = eui_winit::FrameResourceBudget::new(frame_limits.get());
            let mut encoder = ctx.device().create_command_encoder(&Default::default());
            let mut pins = ctx.device_resources().new_frame().unwrap();
            preview.encode(
                &mut UiGpuFrame {
                    context: &ctx,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    resources: &mut resources,
                    images,
                    logical_size: Vec2::splat(256.),
                    physical_size: (256, 256),
                    scale_factor: 1.,
                },
                image,
                bounds,
                source,
            )?;
            let uploads =
                render::core::upload_scheduler::UploadScheduler::shared(ctx.device_resources())
                    .unwrap();
            let cap = resources.begin_upload_pump().unwrap();
            let pumped = uploads.pump(cap).unwrap();
            resources
                .finish_upload_pump(
                    pumped.staging_bytes,
                    pumped.payload_bytes,
                    pumped.blocked.is_some(),
                )
                .unwrap();
            let target = images.get(image).unwrap();
            let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene-evaluation-readback"),
                size: 256 * 256 * 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: target.texture(),
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256 * 4),
                        rows_per_image: Some(256),
                    },
                },
                wgpu::Extent3d {
                    width: 256,
                    height: 256,
                    depth_or_array_layers: 1,
                },
            );
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            let (send, recv) = std::sync::mpsc::channel();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = send.send(r);
            });
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(20)),
                })
                .unwrap();
            recv.recv_timeout(std::time::Duration::from_secs(20))
                .unwrap()
                .unwrap();
            let bytes = buffer
                .slice(..)
                .get_mapped_range()
                .expect("GPU readback range must be mapped")
                .to_vec();
            buffer.unmap();
            if !settle_uploads.get() || !preview.gpu_resources_pending_for_test() {
                return Ok(bytes);
            }
        }
        Err("streamed scene did not settle in 32 test host frames".into())
    };
    let first = frame(&mut preview, Some(&snapshot)).unwrap();
    let generation = preview.resource_update_generation();
    assert_eq!(generation, 1);
    let frozen = preview.animation_time_for_test();
    for _ in 0..4 {
        preview.orbit.rotate(Vec2::new(11., 4.)).unwrap();
        preview.update_animation(&snapshot, 1.).unwrap();
        let changed = frame(&mut preview, Some(&snapshot)).unwrap();
        assert_ne!(changed, first, "camera must still redraw while paused");
        assert_eq!(preview.resource_update_generation(), generation);
        assert_eq!(preview.animation_time_for_test(), frozen);
    }
    eprintln!(
        "PAUSED_SCENE_PREPARATION initial={generation} after_camera_redraws={} frozen_time={frozen:?}",
        preview.resource_update_generation()
    );
    preview.fit_requested = true;
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), generation + 1);
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), generation + 1);
    preview.seek_animation(&snapshot, 0.5).unwrap();
    frame(&mut preview, Some(&snapshot)).unwrap();
    let sought = preview.resource_update_generation();
    assert_eq!(sought, generation + 2);
    preview.play_animation();
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), sought);
    preview.update_animation(&snapshot, 0.02).unwrap();
    frame(&mut preview, Some(&snapshot)).unwrap();
    preview.pause_animation();
    let playing = preview.resource_update_generation();
    assert_eq!(playing, sought + 1);
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), playing);
    preview.selected = Some(entity);
    preview
        .interaction
        .configure(Some(crate::scene_interaction::Lease::new(
            &snapshot, entity,
        )));
    frame(&mut preview, Some(&snapshot)).unwrap();
    let point = preview
        .interaction
        .test_axis_point()
        .expect("fixture has visible transform handle");
    use eui_components::ImageViewportGestureAction as G;
    preview
        .interaction
        .gesture(G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        })
        .unwrap();
    preview
        .interaction
        .gesture(G::Update {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(12., 0.),
        })
        .unwrap();
    assert!(preview.interaction.visual_edit().is_some());
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), playing + 1);
    preview.interaction.cancel();
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), playing + 2);
    let mut bad = (*snapshot).clone();
    bad.author_revision += 1;
    bad.resources.models.clear();
    let accepted = preview.resource_update_generation();
    assert!(frame(&mut preview, Some(&Arc::new(bad))).is_err());
    assert_eq!(preview.resource_update_generation(), accepted);
    let mut repaired = (*snapshot).clone();
    repaired.author_revision += 1;
    frame(&mut preview, Some(&Arc::new(repaired))).unwrap();
    assert_eq!(preview.resource_update_generation(), accepted + 1);
    frame(&mut preview, None).unwrap();
    let empty = preview.resource_update_generation();
    frame(&mut preview, None).unwrap();
    assert_eq!(preview.resource_update_generation(), empty);
    frame(&mut preview, Some(&snapshot)).unwrap();
    let restored = preview.resource_update_generation();
    assert_eq!(restored, 1, "restored Scene owns a fresh scoped renderer");
    let evaluations = preview.scene_evaluations;
    let frozen = preview.animation_time_for_test();
    let mut fast = (*snapshot).clone();
    fast.demand = cell_3d::display::ResourceDemand::FLAT;
    preview
        .set_display_request(cell_3d::display::DisplayRequest::preset(
            cell_3d::display::DisplayPreset::EditFast,
            cell_3d::display::ViewPurpose::SceneEdit,
        ))
        .unwrap();
    frame(&mut preview, Some(&Arc::new(fast))).unwrap();
    assert_eq!(preview.resource_update_generation(), restored + 1);
    frame(&mut preview, Some(&snapshot)).unwrap();
    assert_eq!(preview.resource_update_generation(), restored + 2);
    assert_eq!(
        preview.scene_evaluations, evaluations,
        "display demand must not resample animation or FX"
    );
    assert_eq!(preview.animation_time_for_test(), frozen);
    let mut pending = (*snapshot).clone();
    pending.residency_generation = 1;
    pending.readiness = pending
        .current_versions
        .values()
        .map(|v| (*v, scene_editor::SceneResourceReadiness::Ready))
        .collect();
    let model = *pending.resources.models.keys().next().unwrap();
    pending.readiness.insert(
        pending.current_versions[&model],
        scene_editor::SceneResourceReadiness::Pending,
    );
    frame(&mut preview, Some(&Arc::new(pending))).unwrap();
    let mut ready = (*snapshot).clone();
    ready.residency_generation = 2;
    frame(&mut preview, Some(&Arc::new(ready))).unwrap();
    assert_eq!(
        preview.scene_evaluations, evaluations,
        "residency must not resample animation or FX"
    );
    assert_eq!(preview.animation_time_for_test(), frozen);
    assert_eq!(snapshot.scene, authored);
    // A large new MatCap map needs several host frames. While it uploads, draw the accepted
    // old pose + old FX frame through the current camera, rather than mixing in a newer sample.
    preview.selected = None;
    preview.interaction.configure(None);
    preview
        .set_display_request(cell_3d::display::DisplayRequest {
            shading: cell_3d::display::ShadingMode::UnlitTextured,
            tone_mapping: false,
            lighting: cell_3d::display::LightingSource::None,
            studio_ibl: false,
            shadows: false,
            ..cell_3d::display::DisplayRequest::preset(
                cell_3d::display::DisplayPreset::EditPreview,
                cell_3d::display::ViewPurpose::SceneEdit,
            )
        })
        .unwrap();
    let baseline = frame(&mut preview, Some(&snapshot)).unwrap();
    let accepted_generation = preview.resource_update_generation();
    let mut changed = (*snapshot).clone();
    changed.project_revision =
        cell_project::ProjectRevision::new(snapshot.project_revision.value() + 1);
    let map_version = version();
    let pixels: Arc<[u8]> = Arc::from([0_u8, 255, 0, 255].repeat(64 * 64));
    let map = TextureAsset {
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: db::BlobId::for_bytes(&pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: 64,
            height: 64,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    };
    changed.blocks.insert(map.blocks[0].blob, pixels);
    changed.textures.insert(map_version, Arc::new(map));
    changed
        .current_versions
        .insert(map_version.asset, map_version);
    let material_version = version();
    changed.materials.insert(
        material_version,
        Arc::new(MaterialAsset {
            model: MaterialModel::MatCap { tint: [1.; 4] },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![TextureBinding {
                id: id("matcap"),
                texture: AssetRef {
                    asset: map_version.asset,
                    revision: Some(map_version.revision),
                },
                usage: TextureUsage::MatCap,
                color_space: ColorSpace::Srgb,
                channels: TextureChannels::Rgb,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::ClampToEdge,
                    wrap_v: WrapMode::ClampToEdge,
                    min: FilterMode::Linear,
                    mag: FilterMode::Linear,
                    mip: None,
                },
            }],
        }),
    );
    changed
        .current_versions
        .insert(material_version.asset, material_version);
    for draw in &mut changed.projection.draws {
        draw.material = Some(AssetRef {
            asset: material_version.asset,
            revision: Some(material_version.revision),
        });
    }
    // Offline canonical preparation; this is a frozen view fixture, not a Project author write.
    let primitives = changed
        .projection
        .draws
        .iter()
        .map(|draw| {
            let model =
                &changed.resources.models[&draw.geometry.model().unwrap().model.asset].document;
            (
                draw.geometry.model().unwrap().clone(),
                changed
                    .prepared
                    .primitive(draw.geometry.model().unwrap(), model)
                    .unwrap(),
            )
        })
        .collect();
    let mips = changed
        .textures
        .iter()
        .map(|(version, texture)| {
            (
                *version,
                Arc::new(
                    texture
                        .decode_verified_mips(1024 * 1024, |block| {
                            changed.blocks.get(&block.blob).map(AsRef::as_ref)
                        })
                        .unwrap(),
                ),
            )
        })
        .collect();
    changed.prepared = editor_resources::PreparedResources::from_verified(primitives, mips);
    let changed = Arc::new(changed);
    frame_limits.set(eui_winit::FrameResourceLimits {
        cpu_prepare_bytes: 1024 * 1024,
        // Base camera/overlay uniforms require about 7 KiB; the 16 KiB MatCap must still stream.
        upload_bytes: 8 * 1024,
    });
    settle_uploads.set(false);
    preview.seek_animation(&changed, 1.).unwrap();
    let pending = frame(&mut preview, Some(&changed)).unwrap();
    assert!(preview.gpu_resources_pending_for_test());
    assert_eq!(preview.resource_update_generation(), accepted_generation);
    assert_eq!(
        pending, baseline,
        "pending must retain both old material and old FX sample"
    );
    let pending_evaluations = preview.scene_evaluations;
    preview.orbit.rotate(Vec2::new(12., 3.)).unwrap();
    let panned = frame(&mut preview, Some(&changed)).unwrap();
    assert_ne!(
        panned, pending,
        "pending camera movement must redraw accepted resources"
    );
    assert_eq!(preview.scene_evaluations, pending_evaluations);
    let suspended_time = preview.animation_time_for_test();
    preview.suspend_gpu_preparation();
    assert!(!preview.gpu_resources_pending_for_test());
    assert_eq!(preview.resource_update_generation(), accepted_generation);
    assert_eq!(preview.animation_time_for_test(), suspended_time);
    assert_eq!(
        preview.gpu_frame_demand(),
        eui_winit::FrameDemand::default()
    );
    settle_uploads.set(true);
    let committed = frame(&mut preview, Some(&changed)).unwrap();
    assert!(!preview.gpu_resources_pending_for_test());
    assert_ne!(committed, panned);
    assert_eq!(preview.scene_evaluations, pending_evaluations);
    // An impossible whole-frame commit is remembered across ordinary playback ticks; increasing
    // the budget admits a fresh current sample, rather than retrying the same doomed work forever.
    let mut too_large = (*changed).clone();
    too_large.project_revision =
        cell_project::ProjectRevision::new(changed.project_revision.value() + 1);
    let material = version();
    too_large.materials.insert(
        material,
        Arc::new(MaterialAsset {
            model: MaterialModel::Unlit {
                color: [0., 0., 1., 1.],
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: Vec::new(),
        }),
    );
    too_large.current_versions.insert(material.asset, material);
    for draw in &mut too_large.projection.draws {
        draw.material = Some(AssetRef {
            asset: material.asset,
            revision: Some(material.revision),
        });
    }
    let too_large = Arc::new(too_large);
    frame_limits.set(eui_winit::FrameResourceLimits {
        cpu_prepare_bytes: 1024 * 1024,
        upload_bytes: 100,
    });
    preview.seek_animation(&too_large, 1.).unwrap();
    let rejected = frame(&mut preview, Some(&too_large)).unwrap_err();
    assert!(rejected.contains("frame allowance"), "{rejected}");
    let rejected_evaluations = preview.scene_evaluations;
    let rejected_generation = preview.resource_update_generation();
    preview.play_animation();
    for _ in 0..3 {
        preview.update_animation(&too_large, 0.01).unwrap();
        assert_eq!(frame(&mut preview, Some(&too_large)).unwrap_err(), rejected);
        assert_eq!(preview.scene_evaluations, rejected_evaluations);
        assert_eq!(preview.resource_update_generation(), rejected_generation);
        assert!(!preview.gpu_resources_pending_for_test());
    }
    preview.pause_animation();
    frame_limits.set(eui_winit::FrameResourceLimits {
        cpu_prepare_bytes: 1024 * 1024,
        // Base camera/overlay uniforms require about 7 KiB; the 16 KiB MatCap must still stream.
        upload_bytes: 8 * 1024,
    });
    frame(&mut preview, Some(&too_large)).unwrap();
    assert_eq!(
        preview.resource_update_generation(),
        rejected_generation + 1
    );
    assert_eq!(preview.scene_evaluations, rejected_evaluations + 1);
    // A selected animated zero-scale mesh retains validated resources but has no accepted draw.
    // Its CPU descriptor must not leak into the geometry highlight mask or picking projection.
    let mut hidden = (*too_large).clone();
    hidden.project_revision =
        cell_project::ProjectRevision::new(too_large.project_revision.value() + 1);
    hidden.author_revision += 1;
    let old_clip = f.clip.unwrap();
    let hidden_clip = ResourceVersion {
        asset: old_clip.asset,
        revision: version().revision,
    };
    let mut animation = (**hidden.animations.get(&old_clip).unwrap()).clone();
    animation.clip.tracks.push(NodeAnimationTrack {
        node: id("basis"),
        translation: None,
        rotation: None,
        scale: Some(AnimationChannel {
            interpolation: Interpolation::Linear,
            components: 3,
            times: vec![0., 8.],
            values: vec![0.; 6],
            in_tangents: None,
            out_tangents: None,
        }),
    });
    animation.clip.validate().unwrap();
    hidden.animations.remove(&old_clip);
    hidden.animations.insert(hidden_clip, Arc::new(animation));
    hidden
        .current_versions
        .insert(hidden_clip.asset, hidden_clip);
    for component in hidden.scene.components.values_mut() {
        if let SceneComponentKind::Effect(binding) = &mut component.kind {
            for mapping in &mut binding.clip_phase_maps {
                if mapping.clip.asset == old_clip.asset {
                    mapping.clip.revision = Some(hidden_clip.revision);
                }
            }
        }
    }
    let hidden = Arc::new(hidden);
    preview.selected = Some(entity);
    preview.set_animation_clip(Some(hidden_clip));
    frame(&mut preview, Some(&hidden)).unwrap();
    assert!(
        preview
            .pick(&hidden, Vec2::splat(256.), Vec2::splat(128.))
            .unwrap()
            .hits
            .is_empty()
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn residency_refresh_binds_new_fx_resources_without_resampling_frozen_frames() {
    let f = fixture(true, true);
    let mut effects = SceneEffects::default();
    let sample = TimeSample::from_ticks(480., 8).unwrap();
    let original = effects
        .sample(&f.snapshot, f.clip, sample, true, true, None)
        .unwrap();
    let frames = effects.frames.clone();
    assert!(!effects.inputs().is_empty());
    let texture = *f.snapshot.textures.keys().next().unwrap();
    let mut pending = f.snapshot.clone();
    pending.readiness = pending
        .current_versions
        .values()
        .map(|version| (*version, scene_editor::SceneResourceReadiness::Ready))
        .collect();
    pending
        .readiness
        .insert(texture, scene_editor::SceneResourceReadiness::Pending);
    pending.residency_generation = 1;
    for block in &pending.textures[&texture].blocks {
        pending.blocks.remove(&block.blob);
    }
    effects.refresh_resources(&pending).unwrap();
    assert!(effects.inputs().is_empty());
    assert_eq!(effects.frames, frames);
    let mut ready = f.snapshot.clone();
    ready.residency_generation = 2;
    effects.refresh_resources(&ready).unwrap();
    assert!(!effects.inputs().is_empty());
    assert_eq!(effects.frames, frames);
    assert_eq!(
        effects
            .sample(&ready, f.clip, sample, true, false, None)
            .unwrap(),
        original
    );
}

fn runtime_two_engines() -> (Fixture, SceneEntityId, SceneComponentId) {
    let mut f = fixture(true, true);
    let mut ids = SystemIdGenerator;
    let b = f
        .snapshot
        .scene
        .create_entity(&mut ids, None, "Engine B")
        .unwrap();
    f.snapshot
        .scene
        .set_transform(
            b,
            SceneTransform {
                translation: [30., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let mut map = BTreeMap::from([(
        f.snapshot.scene.entities[&f.entity].components[0],
        f.snapshot.scene.entities[&b].components[0],
    )]);
    let components: Vec<_> = f.snapshot.scene.entities[&f.entity]
        .components
        .iter()
        .map(|id| f.snapshot.scene.components[id].clone())
        .collect();
    for c in &components {
        if matches!(
            c.kind,
            SceneComponentKind::Transform(_) | SceneComponentKind::Effect(_)
        ) {
            continue;
        }
        let new = f
            .snapshot
            .scene
            .add_component(&mut ids, b, c.kind.clone())
            .unwrap();
        map.insert(c.id, new);
    }
    let target = |target: &mut EffectTarget| {
        let EffectTarget::Scene {
            entity, component, ..
        } = target
        else {
            panic!()
        };
        *entity = b;
        *component = map[component];
    };
    for c in &components {
        if let SceneComponentKind::Effect(binding) = &c.kind {
            let mut binding = binding.clone();
            for a in binding.anchors.values_mut() {
                target(&mut a.target);
            }
            if let EffectClockBinding::Animator { target: t } = &mut binding.clock {
                target(t)
            }
            for p in &mut binding.clip_phase_maps {
                target(&mut p.target);
            }
            f.snapshot
                .scene
                .add_component(&mut ids, b, SceneComponentKind::Effect(binding))
                .unwrap();
        }
    }
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let animator = map[&f.animator.unwrap()];
    (f, b, animator)
}
#[test]
fn runtime_two_animators_pause_resume_speed_seek_and_effects_share_each_phase() {
    use crate::runtime_overrides::RuntimeSceneState;
    let (f, b, animator_b) = runtime_two_engines();
    let source = Arc::new(f.snapshot);
    let original = source.scene.clone();
    let mut run = RuntimeSceneState::new(source.clone()).unwrap();
    let a = ProjectedComponentId::Author(f.animator.unwrap());
    let b_anim = ProjectedComponentId::Author(animator_b);
    run.advance(1.25).unwrap();
    run.animator_pause(a).unwrap();
    run.advance(0.75).unwrap();
    assert_eq!(run.animator(a).unwrap().sample().seconds, 1.25);
    assert_eq!(run.animator(b_anim).unwrap().sample().seconds, 2.);
    let draw = |run: &RuntimeSceneState, entity| {
        run.projection()
            .draws
            .iter()
            .find(|d| d.entity == ProjectedEntityId::Author(entity))
            .unwrap()
            .world
            .transform_point([0.; 3])[0]
    };
    assert!((draw(&run, f.entity) - 10.0975).abs() < 1e-9);
    assert!((draw(&run, b) - 30.12).abs() < 1e-9);
    let positions: Vec<_> = run
        .effect_inputs()
        .iter()
        .map(|i| i.frame.particles[0].position[0])
        .collect();
    assert!(positions.iter().any(|x| (*x - 10.0975).abs() < 1e-9));
    assert!(positions.iter().any(|x| (*x - 30.12).abs() < 1e-9));
    run.animator_resume(a).unwrap();
    run.animator_set_speed(a, 2.).unwrap();
    run.advance(0.5).unwrap();
    assert_eq!(run.animator(a).unwrap().sample().seconds, 2.25);
    assert_eq!(run.animator(b_anim).unwrap().sample().seconds, 2.5);
    run.animator_seek(a, 8.).unwrap();
    assert_eq!(run.animator(a).unwrap().sample().seconds, 8.);
    run.animator_set_speed(a, 0.).unwrap();
    run.advance(0.5).unwrap();
    assert_eq!(run.animator(a).unwrap().sample().seconds, 8.);
    run.animator_stop(a).unwrap();
    assert_eq!(run.animator(a).unwrap().sample().seconds, 0.);
    assert_eq!(source.scene, original);
}
#[test]
fn runtime_inactive_to_active_rebuilds_model_fx_bounds_and_retains_source() {
    use crate::runtime_overrides::RuntimeSceneState;
    let mut f = fixture(true, true);
    f.snapshot.scene.entities.get_mut(&f.entity).unwrap().active = false;
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let source = Arc::new(f.snapshot);
    let original = source.scene.clone();
    let mut run = RuntimeSceneState::new(source.clone()).unwrap();
    assert!(run.projection().draws.is_empty());
    assert!(run.effect_inputs().is_empty());
    run.set_active(ProjectedEntityId::Author(f.entity), true)
        .unwrap();
    run.advance(1.).unwrap();
    assert_eq!(run.projection().draws.len(), 1);
    assert_eq!(run.effect_inputs().len(), 1);
    assert!((run.effect_inputs()[0].frame.particles[0].position[0] - 10.09).abs() < 1e-9);
    run.set_transform(
        ProjectedEntityId::Author(f.entity),
        SceneTransform {
            translation: [40., 0., 0.],
            ..Default::default()
        },
    )
    .unwrap();
    assert!((run.effect_inputs()[0].frame.particles[0].position[0] - 40.09).abs() < 1e-9);
    assert!(run.projection().bounds.unwrap().min[0] >= 40.);
    run.set_active(ProjectedEntityId::Author(f.entity), false)
        .unwrap();
    assert!(run.projection().draws.is_empty());
    assert!(run.effect_inputs().is_empty());
    assert!(run.projection().bounds.is_none());
    assert_eq!(source.scene, original);
    assert!(!source.author_dirty);
}
#[test]
fn runtime_invalid_candidates_preserve_epoch_time_pose_and_fx() {
    use crate::runtime_overrides::RuntimeSceneState;
    let f = fixture(true, true);
    let a = ProjectedComponentId::Author(f.animator.unwrap());
    let mut run = RuntimeSceneState::new(Arc::new(f.snapshot)).unwrap();
    run.advance(0.25).unwrap();
    let epoch = run.sample_epoch();
    let sample = run.sample();
    let projection = run.projection().clone();
    let frame = run.effect_inputs()[0].frame.clone();
    let animator = run.animator(a).unwrap().clone();
    for value in [-1., 8.01, f64::NAN, f64::INFINITY] {
        assert!(run.animator_seek(a, value).is_err());
    }
    assert!(run.animator_set_speed(a, -1.).is_err());
    assert!(run.advance(f64::MAX).is_err());
    assert!(
        run.set_transform(
            ProjectedEntityId::Author(f.entity),
            SceneTransform {
                scale: [0.; 3],
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(run.sample_epoch(), epoch);
    assert_eq!(run.sample(), sample);
    assert_eq!(run.projection(), &projection);
    assert_eq!(run.effect_inputs()[0].frame, &frame);
    assert_eq!(run.animator(a), Some(&animator));
    assert!(
        !run.set_transform(
            ProjectedEntityId::Author(f.entity),
            run.get_transform(ProjectedEntityId::Author(f.entity))
                .unwrap()
        )
        .unwrap()
    );
    assert_eq!(run.sample_epoch(), epoch);
}
#[test]
fn runtime_paused_transform_and_resource_refresh_do_not_reset_phase() {
    use crate::runtime_overrides::RuntimeSceneState;
    let f = fixture(true, true);
    let a = ProjectedComponentId::Author(f.animator.unwrap());
    let source = Arc::new(f.snapshot);
    let mut run = RuntimeSceneState::new(source.clone()).unwrap();
    run.advance(1.25).unwrap();
    run.pause();
    let sample = run.sample();
    let phase = run.animator(a).unwrap().sample();
    run.set_transform(
        ProjectedEntityId::Author(f.entity),
        SceneTransform {
            translation: [20., 0., 0.],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(run.sample(), sample);
    assert_eq!(run.animator(a).unwrap().sample(), phase);
    let mut refresh = (*source).clone();
    refresh.residency_generation += 1;
    assert!(run.update_resources(Arc::new(refresh)).unwrap());
    assert_eq!(run.animator(a).unwrap().sample(), phase);
    assert!(!run.advance(5.).unwrap());
    run.resume();
    run.advance(0.5).unwrap();
    assert_eq!(run.animator(a).unwrap().sample().seconds, 1.75);
}

#[test]
fn runtime_two_prefab_instances_have_separate_phase_transform_active_and_fx() {
    use crate::runtime_overrides::RuntimeSceneState;
    let mut f = fixture(true, true);
    let prefab = version();
    let as_local = |t: &mut EffectTarget| {
        let EffectTarget::Scene {
            entity,
            component,
            model_node,
            ..
        } = t.clone()
        else {
            panic!()
        };
        *t = EffectTarget::PrefabLocal {
            entity,
            component,
            model_node,
        };
    };
    for c in f.snapshot.scene.components.values_mut() {
        if let SceneComponentKind::Effect(binding) = &mut c.kind {
            for a in binding.anchors.values_mut() {
                as_local(&mut a.target)
            }
            if let EffectClockBinding::Animator { target } = &mut binding.clock {
                as_local(target)
            }
            for p in &mut binding.clip_phase_maps {
                as_local(&mut p.target)
            }
        }
    }
    let definition = PrefabDocument {
        format_generation: cell_3d::FORMAT_GENERATION.into(),
        schema_id: "cell.prefab".into(),
        schema_version: 1,
        root: f.entity,
        scene: f.snapshot.scene.clone(),
    };
    definition.validate().unwrap();
    f.snapshot.resources.prefabs.insert(
        prefab.asset,
        Arc::new(Versioned {
            version: prefab,
            document: definition,
        }),
    );
    let mut scene = SceneDocument::new("Two Engines");
    let mut ids = SystemIdGenerator;
    let a = scene
        .instantiate_prefab(&mut ids, None, prefab.asset, "Engine A")
        .unwrap();
    let b = scene
        .instantiate_prefab(&mut ids, None, prefab.asset, "Engine B")
        .unwrap();
    scene
        .set_transform(
            b,
            SceneTransform {
                translation: [20., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let ai = scene.entities[&a].prefab_source.as_ref().unwrap().instance;
    let bi = scene.entities[&b].prefab_source.as_ref().unwrap().instance;
    let mut external = f.snapshot.resources.prefabs[&prefab.asset]
        .document
        .scene
        .components
        .values()
        .find_map(|c| match &c.kind {
            SceneComponentKind::Effect(e) => Some(e.clone()),
            _ => None,
        })
        .unwrap();
    let to_instance = |t: &mut EffectTarget| {
        let EffectTarget::PrefabLocal {
            entity,
            component,
            model_node,
        } = t.clone()
        else {
            panic!()
        };
        *t = EffectTarget::Scene {
            scene: f.snapshot.scene_asset,
            entity,
            component,
            instance_path: vec![ai],
            model_node,
        };
    };
    for anchor in external.anchors.values_mut() {
        to_instance(&mut anchor.target)
    }
    if let EffectClockBinding::Animator { target } = &mut external.clock {
        to_instance(target)
    }
    for mapping in &mut external.clip_phase_maps {
        to_instance(&mut mapping.target)
    }
    let watcher = scene
        .create_entity(&mut ids, None, "External FX depending on A")
        .unwrap();
    scene
        .add_component(&mut ids, watcher, SceneComponentKind::Effect(external))
        .unwrap();
    f.snapshot.scene = scene;
    f.snapshot.current_versions.insert(prefab.asset, prefab);
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let source = Arc::new(f.snapshot);
    let before = source.scene.clone();
    let mut run = RuntimeSceneState::new(source.clone()).unwrap();
    let aa = ProjectedComponentId::Prefab {
        instance: ai,
        component: f.animator.unwrap(),
    };
    let ba = ProjectedComponentId::Prefab {
        instance: bi,
        component: f.animator.unwrap(),
    };
    run.advance(1.).unwrap();
    run.animator_pause(aa).unwrap();
    run.animator_set_speed(ba, 2.).unwrap();
    run.advance(0.5).unwrap();
    assert_eq!(run.animator(aa).unwrap().sample().seconds, 1.);
    assert_eq!(run.animator(ba).unwrap().sample().seconds, 2.);
    let ae = ProjectedEntityId::Prefab {
        instance: ai,
        entity: f.entity,
    };
    let be = ProjectedEntityId::Prefab {
        instance: bi,
        entity: f.entity,
    };
    run.set_transform(
        ae,
        SceneTransform {
            translation: [5., 0., 0.],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(run.get_transform(be).unwrap().translation, [10., 0., 0.]);
    let bx = run
        .projection()
        .draws
        .iter()
        .find(|d| d.entity == be)
        .unwrap()
        .world
        .transform_point([0.; 3])[0];
    assert!((bx - 30.12).abs() < 1e-9);
    run.set_active(ProjectedEntityId::Author(a), false).unwrap();
    assert_eq!(run.projection().draws.len(), 1);
    assert_eq!(run.effect_inputs().len(), 1);
    assert!((run.effect_inputs()[0].frame.particles[0].position[0] - bx).abs() < 1e-9);
    let old_epoch = run.sample_epoch();
    assert!(run.retire_prefab(ai).unwrap());
    assert!(run.sample_epoch() > old_epoch);
    assert!(!run.retire_prefab(ai).unwrap());
    assert!(
        !run.projection()
            .entities
            .iter()
            .any(|e| matches!(e.id,ProjectedEntityId::Prefab {instance,..} if instance==ai))
    );
    assert!(run.get_transform(ae).is_err());
    assert!(run.set_active(ae, true).is_err());
    assert!(run.animator(aa).is_none());
    assert_eq!(run.projection().draws.len(), 1);
    assert_eq!(run.effect_inputs().len(), 1);
    run.animator_play(ba, f.clip.unwrap(), 1.).unwrap();
    run.advance(0.5).unwrap();
    assert_eq!(run.animator(ba).unwrap().sample().seconds, 2.);
    assert_eq!(run.effect_inputs().len(), 1);
    assert_eq!(source.scene, before);
    let SceneComponentKind::PrefabInstance {
        local_to_entity, ..
    } = &source.scene.components[&source.scene.entities[&a].components[1]].kind
    else {
        panic!()
    };
    assert_eq!(local_to_entity.len(), 1);
}
#[test]
fn runtime_activating_invalid_inactive_animator_fails_without_mutating_any_frame() {
    use crate::runtime_overrides::RuntimeSceneState;
    let mut f = fixture(true, true);
    let mut ids = SystemIdGenerator;
    let bad = f
        .snapshot
        .scene
        .create_entity(&mut ids, None, "Disabled invalid Animator")
        .unwrap();
    f.snapshot
        .scene
        .add_component(
            &mut ids,
            bad,
            SceneComponentKind::Animator {
                controller: None,
                clips: vec![f.clip.unwrap().asset],
                autoplay: true,
                speed: 1.,
            },
        )
        .unwrap();
    f.snapshot.scene.entities.get_mut(&bad).unwrap().active = false;
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let mut run = RuntimeSceneState::new(Arc::new(f.snapshot)).unwrap();
    let epoch = run.sample_epoch();
    let pose = run.projection().clone();
    let frame = run.effect_inputs()[0].frame.clone();
    assert!(
        run.set_active(ProjectedEntityId::Author(bad), true)
            .is_err()
    );
    assert!(!run.get_active(ProjectedEntityId::Author(bad)).unwrap());
    assert_eq!(run.sample_epoch(), epoch);
    assert_eq!(run.projection(), &pose);
    assert_eq!(run.effect_inputs()[0].frame, &frame);
}

#[test]
fn runtime_scene_clock_once_effect_does_not_repeat_at_its_duration() {
    use crate::runtime_overrides::RuntimeSceneState;
    let mut f = fixture(false, false);
    let effect = *f.snapshot.effects.keys().next().unwrap();
    Arc::make_mut(f.snapshot.effects.get_mut(&effect).unwrap()).play_mode = PlayMode::Once;
    let mut run = RuntimeSceneState::new(Arc::new(f.snapshot)).unwrap();
    assert_eq!(run.effect_inputs()[0].frame.particles.len(), 1);
    run.advance(9.).unwrap();
    assert!(run.effect_inputs()[0].frame.particles.is_empty());
    assert_eq!(run.sample().seconds(), 9.);
}
#[test]
fn runtime_reflected_scaled_rotated_trs_moves_draw_and_fx_anchor_in_same_frame() {
    use crate::runtime_overrides::RuntimeSceneState;
    let f = fixture(true, true);
    let key = ProjectedEntityId::Author(f.entity);
    let mut run = RuntimeSceneState::new(Arc::new(f.snapshot)).unwrap();
    run.advance(1.).unwrap();
    let q = (0.5_f64).sqrt();
    run.set_transform(
        key,
        SceneTransform {
            translation: [-4., 3., 7.],
            rotation: [0., 0., q, q],
            scale: [-2., 3., 0.5],
        },
    )
    .unwrap();
    let draw = run.projection().draws[0].world.transform_point([0.; 3]);
    let particle = run.effect_inputs()[0].frame.particles[0].position;
    for i in 0..3 {
        assert!((draw[i] - particle[i]).abs() < 1e-9);
    }
    assert!((draw[0] + 4.).abs() < 1e-9);
    assert!((draw[1] - 2.82).abs() < 1e-9);
    assert!((draw[2] - 7.).abs() < 1e-9);
}

#[test]
fn runtime_standalone_prefab_fx_requires_real_root_domain_and_keeps_local_author_targets() {
    use crate::runtime_overrides::RuntimeSceneState;
    let mut f = fixture(true, true);
    let as_local = |t: &mut EffectTarget| {
        let EffectTarget::Scene {
            entity,
            component,
            model_node,
            ..
        } = t.clone()
        else {
            panic!()
        };
        *t = EffectTarget::PrefabLocal {
            entity,
            component,
            model_node,
        };
    };
    for c in f.snapshot.scene.components.values_mut() {
        if let SceneComponentKind::Effect(binding) = &mut c.kind {
            for a in binding.anchors.values_mut() {
                as_local(&mut a.target)
            }
            if let EffectClockBinding::Animator { target } = &mut binding.clock {
                as_local(target)
            }
            for p in &mut binding.clip_phase_maps {
                as_local(&mut p.target)
            }
        }
    }
    let author = PrefabDocument {
        format_generation: cell_3d::FORMAT_GENERATION.into(),
        schema_id: "cell.prefab".into(),
        schema_version: 1,
        root: f.entity,
        scene: f.snapshot.scene.clone(),
    };
    author.validate().unwrap();
    let author_bytes = serde_json::to_vec(&author).unwrap();
    let provenance = scene_editor::SceneSnapshotProvenance {
        root_domain: "cell.prefab".into(),
        author: scene_editor::SceneSourceProvenance::Published {
            revision: SystemIdGenerator.generate(),
            content_hash: db::BlobId::for_bytes(&author_bytes),
        },
        resources: Default::default(),
    };
    assert!(RuntimeSceneState::new(Arc::new(f.snapshot.clone())).is_err());
    f.snapshot.provenance = Some(provenance.clone());
    let source = Arc::new(f.snapshot.clone());
    let mut run = RuntimeSceneState::new(source.clone()).unwrap();
    run.advance(1.).unwrap();
    assert!((run.effect_inputs()[0].frame.particles[0].position[0] - 10.09).abs() < 1e-9);
    assert_eq!(source.scene, author.scene);
    assert!(source.scene.components.values().any(|c|matches!(&c.kind,SceneComponentKind::Effect(e) if e.anchors.values().all(|a|matches!(a.target,EffectTarget::PrefabLocal{..})))));
    let mut wrong = f.snapshot;
    wrong.provenance.as_mut().unwrap().root_domain = "cell.scene".into();
    assert!(RuntimeSceneState::new(Arc::new(wrong)).is_err());
}
