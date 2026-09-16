//! CPU frame assembly regressions. Small validated snapshots avoid source IO and large imports.
use super::*;
use cell_3d::animation::{
    AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde_json::json;
use std::sync::Arc;

struct Fixture {
    snapshot: SceneResourceSnapshot,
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
    preview
        .pick(
            &first.snapshot,
            math::Vec2::new(200., 200.),
            math::Vec2::new(100., 100.),
        )
        .unwrap();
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
    let mut frame = |preview: &mut crate::scene_preview::ScenePreview,
                     source: Option<&Arc<SceneResourceSnapshot>>|
     -> Result<Vec<u8>, String> {
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        preview.encode(
            &mut UiGpuFrame {
                context: &ctx,
                encoder: &mut encoder,
                pins: &mut pins,
                images,
                logical_size: Vec2::splat(256.),
                physical_size: (256, 256),
                scale_factor: 1.,
            },
            image,
            bounds,
            source,
        )?;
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
        let bytes = buffer.slice(..).get_mapped_range().to_vec();
        buffer.unmap();
        Ok(bytes)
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
