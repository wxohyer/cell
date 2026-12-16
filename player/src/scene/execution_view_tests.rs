//! Read-only renderer regressions use a tiny authorized-style snapshot with animated attachment and FX.
use super::*;
use crate::scene::execution::{SceneRenderSnapshot, SceneRenderSource};
use crate::scene::runtime_overrides::RuntimeSceneState;
use cell_3d::animation::{
    AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
};
use cell_3d::{asset::*, document::*, effects::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_resources::scene::SceneRuntimeSnapshot as SceneResourceSnapshot;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A test Host holds the current runtime and exposes only an immutable rendering sample.
/// No preparation tickets, compatibility controls or second simulation state are involved.
struct RenderFixture {
    run: SceneRunId,
    state: Option<RuntimeSceneState>,
    observer: OrbitCamera,
}
impl RenderFixture {
    fn new(source: Arc<SceneResourceSnapshot>, observer: OrbitCamera) -> Self {
        Self {
            run: SceneRunId::new().unwrap(),
            state: Some(
                RuntimeSceneState::new_with_options(source, BTreeMap::new(), true).unwrap(),
            ),
            observer,
        }
    }
    fn runtime(&mut self) -> &mut RuntimeSceneState {
        self.state
            .as_mut()
            .expect("test Host has an active runtime")
    }
    fn retire(&mut self) {
        self.state = None;
    }
    fn source(&self) -> Option<&Arc<SceneResourceSnapshot>> {
        self.state.as_ref().map(RuntimeSceneState::source)
    }
    fn projection(&self) -> Option<&SceneProjection> {
        self.state.as_ref().map(RuntimeSceneState::projection)
    }
    fn sample(&self) -> Option<cell_3d::runtime::TimeSample> {
        self.state.as_ref().map(RuntimeSceneState::sample)
    }
    fn effect_inputs(&self) -> Vec<render::effects::EffectRenderInput<'_>> {
        self.state
            .as_ref()
            .map_or_else(Vec::new, RuntimeSceneState::effect_inputs)
    }
}
impl SceneRenderSource for RenderFixture {
    fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>> {
        let state = self.state.as_ref()?;
        Some(SceneRenderSnapshot {
            run: self.run,
            source: state.source(),
            additional_sources: Vec::new(),
            projection: state.projection(),
            sample: state.sample(),
            sample_epoch: state.sample_epoch(),
            effect_inputs: state.effect_inputs(),
        })
    }
}

#[test]
fn camera_plan_requires_explicit_seed_without_main_and_validates_authored_camera() {
    let mut ids = SystemIdGenerator;
    let mut scene = SceneDocument::new("camera");
    let entity = scene.create_entity(&mut ids, None, "Main").unwrap();
    let component = scene
        .add_component(
            &mut ids,
            entity,
            SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    let projection = SceneProjection {
        cameras: vec![ProjectedCamera {
            component: ProjectedComponentId::Author(component),
            entity: ProjectedEntityId::Author(entity),
            projection: cell_3d::document::CameraProjection::Perspective,
            field_of_view: 60.,
            orthographic_height: 10.,
            near: 0.1,
            far: 100.,
            world: math::core::Affine3d::IDENTITY,
        }],
        ..Default::default()
    };
    let viewport = Vec2::new(200., 100.);
    use crate::scene::camera::{EditorViewSnapshot, RunCameraPlan};
    let observer = OrbitCamera::default();
    let seed = EditorViewSnapshot::from_observer(observer, viewport).unwrap();
    assert!(RunCameraPlan::from_source(&scene, &projection, None).is_err());
    let fallback = RunCameraPlan::from_source(&scene, &projection, Some(seed))
        .unwrap()
        .resolve_pose(&scene, &projection, observer, viewport)
        .unwrap();
    assert_eq!(
        fallback.scene,
        OrbitCamera::default().camera(viewport).unwrap()
    );
    scene.set_main_camera(Some(component)).unwrap();
    let authored = RunCameraPlan::from_source(&scene, &projection, Some(seed))
        .unwrap()
        .resolve_pose(&scene, &projection, observer, viewport)
        .unwrap();
    let observer = OrbitCamera::default().camera(viewport).unwrap();
    assert_ne!(authored.scene.view_projection, observer.view_projection);
    assert_eq!(authored.scene.origin, [0.; 3]);
    assert_eq!(authored.eye, [0.; 3]);
    assert_eq!(authored.up, [0., 1., 0.]);
    assert_eq!(
        RunCameraPlan::from_source(&scene, &SceneProjection::default(), Some(seed)),
        Err("主相机已禁用或不在当前场景中".into())
    );
}

struct Fixture {
    snapshot: SceneResourceSnapshot,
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
    // This fixture's CPU setup uses the same sealed decoders as the loader. Runtime rendering
    // receives only verified inputs and never falls back to decoding on the UI thread.
    let mut primitives = BTreeMap::new();
    for model in snapshot.resources.models.values() {
        for primitive in model.document.meshes.iter().flat_map(|m| &m.primitives) {
            let decoded = model
                .document
                .decode_verified_primitive(&primitive.id, 1024 * 1024, |block| {
                    snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
                })
                .unwrap();
            primitives.insert(
                PrimitiveKey {
                    model: model.version,
                    primitive: primitive.id.clone(),
                },
                Arc::new(decoded),
            );
        }
    }
    let mips = snapshot
        .textures
        .iter()
        .map(|(version, texture)| {
            let decoded = texture
                .decode_verified_mips(1024 * 1024, |block| {
                    snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
                })
                .unwrap();
            (*version, Arc::new(decoded))
        })
        .collect();
    snapshot.prepared = cell_resources::PreparedResources::from_verified(primitives, mips);
    assert_eq!(snapshot.effect_instances().unwrap().len(), 1);
    Fixture { snapshot, animator }
}

#[test]
fn retina_targets_respect_hdr_depth_and_dimension_budgets() {
    for (size, scale) in [
        (Vec2::splat(8192.), 2.),
        (Vec2::new(3000., 1700.), 2.),
        (Vec2::new(10000., 1000.), 1.),
    ] {
        let limits = StaticViewLimits::default();
        let (w, h) = target_size(size, scale, 8192, limits).unwrap();
        assert!(w <= 8192 && h <= 8192);
        assert!(u64::from(w) * u64::from(h) * 8 <= limits.max_hdr_bytes);
        assert!(u64::from(w) * u64::from(h) * 4 <= limits.max_depth_bytes);
        assert!((w as f32 / h as f32 - size.x / size.y).abs() < 0.02);
    }
    assert!(target_size(Vec2::splat(f32::NAN), 1., 8192, Default::default()).is_err());
    assert!(target_size(Vec2::splat(256.), 0., 8192, Default::default()).is_err());
}

#[test]
#[ignore = "requires actual GPU; isolated runtime view, pause/camera/resize and submission pins"]
fn runtime_view_pauses_simulation_but_redraws_camera_and_resets_on_new_run() {
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("Runtime rendering GPU {:?}", adapter.get_info());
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
    let mut f = fixture(true, true);
    for component in f.snapshot.scene.components.values_mut() {
        if let SceneComponentKind::MeshRenderer {
            cast_shadows,
            receive_shadows,
            ..
        } = &mut component.kind
        {
            *cast_shadows = true;
            *receive_shadows = true;
        }
    }
    f.snapshot.projection = project_static_scene(
        &f.snapshot.scene,
        &f.snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let content_hash = db::BlobId::for_bytes(&serde_json::to_vec(&f.snapshot.scene).unwrap());
    let source_identity = cell_resources::scene::SceneSourceIdentity {
        root: None,
        content_hash,
        source_stamp: content_hash,
    };
    f.snapshot.source_identity = Some(source_identity);
    let source = Arc::new(f.snapshot);
    let authored = source.scene.clone();
    let start = |host: &mut RenderFixture| {
        *host = RenderFixture::new(source.clone(), Default::default());
        host.runtime().advance(0.5).unwrap();
        let fit_bounds = host.projection().unwrap().bounds;
        host.observer.fit(fit_bounds, Vec2::splat(256.)).unwrap();
        host.runtime().pause();
        host.run
    };
    let mut host = RenderFixture::new(source.clone(), Default::default());
    let first_run = start(&mut host);
    let mut runtime = SceneExecutionView::default();
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    use render::core::frame_resources::FrameResourceLimits;
    let low_limits = FrameResourceLimits {
        cpu_prepare_bytes: 88,
        upload_bytes: 4096,
    };
    // The configured 4 KiB limit cannot silently pay the cold renderer's 16,484-byte defaults.
    assert!(
        host_frame(&ctx, images, &mut runtime, &host, image, 256, low_limits)
            .unwrap_err()
            .contains("initialization")
    );
    // Declare ordinary 16 MiB initialization frames, including studio IBL. The following
    // 4 KiB experiment then measures streaming/dynamic work, not hidden initialization credit.
    let mut init_source = (*source).clone();
    init_source.scene = SceneDocument::new("Explicit runtime initialization");
    init_source.projection = Default::default();
    init_source.animations.clear();
    init_source.effects.clear();
    let init_source = Arc::new(init_source);
    let mut init_host = RenderFixture::new(init_source.clone(), Default::default());
    let mut initialized = false;
    let mut initialization_bytes = 0;
    for _ in 0..16 {
        let (pixels, work) = host_frame(
            &ctx,
            images,
            &mut runtime,
            &init_host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        initialization_bytes += work.dynamic_upload_reserved_bytes + work.scheduled_upload_bytes;
        if pixels.is_some() {
            initialized = true;
            break;
        }
    }
    assert!(initialized);
    assert!(initialization_bytes >= 16_484 + 274_416);
    init_host.retire();
    runtime.clear_camera_plan();
    host_frame(
        &ctx,
        images,
        &mut runtime,
        &init_host,
        image,
        256,
        Default::default(),
    )
    .unwrap();
    assert!(runtime.gpu.is_none());
    let (initial_pixels, initial_work) =
        host_frame(&ctx, images, &mut runtime, &host, image, 256, low_limits).unwrap();
    assert!(initial_pixels.is_none());
    assert_eq!(initial_work.cpu_prepared_bytes, 88);
    assert!(runtime.cpu_preparation_pending());
    let packed_capacity = runtime
        .gpu
        .as_ref()
        .unwrap()
        .renderer
        .streamed_status()
        .cpu_packed_source_bytes;
    host.runtime().resume();
    for _ in 0..2 {
        host.runtime().advance(0.1).unwrap();
        let (pixels, work) =
            host_frame(&ctx, images, &mut runtime, &host, image, 256, low_limits).unwrap();
        assert!(pixels.is_none());
        assert_eq!(
            work.cpu_prepared_bytes, 88,
            "animation must continue the same CPU packing job"
        );
        assert_eq!(
            runtime
                .gpu
                .as_ref()
                .unwrap()
                .renderer
                .streamed_status()
                .cpu_packed_source_bytes,
            packed_capacity
        );
    }
    host.runtime().pause();
    let fit_bounds = host.projection().unwrap().bounds;
    host.observer.fit(fit_bounds, Vec2::splat(256.)).unwrap();
    let frame_limits = std::cell::Cell::new(low_limits);
    let last_work = std::cell::Cell::new(None);
    let replace_target = std::cell::Cell::new(false);
    let mut frame = |runtime: &mut SceneExecutionView,
                     host: &RenderFixture,
                     edge: u32|
     -> Result<Vec<u8>, String> {
        for _ in 0..128 {
            if replace_target.replace(false) {
                images
                    .create_target(image, edge, edge, wgpu::TextureFormat::Rgba8UnormSrgb)
                    .unwrap();
            }
            let (pixels, work) =
                host_frame(&ctx, images, runtime, host, image, edge, frame_limits.get())?;
            last_work.set(Some(work));
            if let Some(pixels) = pixels {
                return Ok(pixels);
            }
        }
        Err("runtime streamed resources did not become drawable within 128 host frames".into())
    };
    // Area-light sampling enlarged the current camera uniforms. The original 4 KiB
    // streaming allowance must reject a complete mechanical frame rather than overrun it.
    let error = frame(&mut runtime, &host, 256).unwrap_err();
    assert!(error.contains("动态上传超过单帧预算"));
    let gpu = runtime.gpu.as_ref().unwrap();
    let mechanical_upload = gpu
        .renderer
        .estimated_dynamic_upload_bytes(&gpu.view, None, None)
        .unwrap();
    assert!(mechanical_upload > low_limits.upload_bytes);
    // Explicitly admit the measured mechanical cost plus the same 4 KiB streaming/FX
    // allowance. CPU packing stays at 88 bytes per frame throughout this experiment.
    let drawable_limits = FrameResourceLimits {
        upload_bytes: mechanical_upload + low_limits.upload_bytes,
        ..low_limits
    };
    frame_limits.set(drawable_limits);
    let first = frame(&mut runtime, &host, 256).unwrap();
    let first_work = last_work.get().unwrap();
    assert!(
        first_work.dynamic_upload_reserved_bytes + first_work.scheduled_upload_bytes
            <= drawable_limits.upload_bytes
    );
    frame_limits.set(FrameResourceLimits::default());
    assert_eq!(
        runtime.resolved_plan().unwrap().actual.lighting,
        cell_3d::display::LightingSource::StudioLights
    );
    assert!(runtime.resolved_plan().unwrap().actual.studio_ibl);
    assert!(runtime.resolved_plan().unwrap().requested.shadows);
    assert!(runtime.lighting_diagnostic().unwrap().contains("预览灯光"));
    assert!(source.projection.lights.is_empty());
    assert!(matches!(
        runtime.shadow_status(),
        Some(DirectionalShadowStatus::Active { resolution: 2048 })
    ));
    assert!(runtime.gpu.as_ref().unwrap().view.stats().shadow_draw_calls > 0);
    let initial = runtime
        .gpu
        .as_ref()
        .unwrap()
        .renderer
        .stats()
        .update_generation;
    assert_eq!(initial, 1);
    assert!(
        first
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel != &first[..4]),
        "mesh/FX must render beyond clear background"
    );
    // An unrelated UI redraw of an unchanged paused view reuses the image, with no producer
    // uploads; camera changes still redraw. Replacing the backing target invalidates that cache.
    let same = frame(&mut runtime, &host, 256).unwrap();
    assert_eq!(same, first);
    let idle = last_work.get().unwrap();
    assert_eq!(idle.cpu_prepared_bytes, 0);
    assert_eq!(idle.dynamic_upload_reserved_bytes, 0);
    assert_eq!(idle.scheduled_upload_bytes, 0);
    // The paused picture must not mask a filter-only change on a same-size target.
    for quality in [
        QualityProfile::Low,
        QualityProfile::Balanced,
        QualityProfile::High,
    ] {
        runtime.set_raster_quality(quality);
        let next = frame(&mut runtime, &host, 256).unwrap();
        let stats = runtime.last_encoded_stats().unwrap();
        assert_eq!(stats.quality, Some(quality));
        assert_eq!(
            stats.filters.edge_antialiasing,
            quality != QualityProfile::Low
        );
        assert_eq!(
            stats.filters.high_quality_pbr,
            quality == QualityProfile::High
        );
        if quality == QualityProfile::High {
            assert_eq!(next, first);
        }
    }
    replace_target.set(true);
    let recreated = frame(&mut runtime, &host, 256).unwrap();
    assert_eq!(
        recreated, first,
        "same-sized replacement target must be repainted"
    );
    assert!(last_work.get().unwrap().dynamic_upload_reserved_bytes > 0);
    let frozen = host.sample();
    let projection = host.projection().cloned();
    let particles = host.effect_inputs()[0].frame.clone();
    let graph = runtime.gpu.as_ref().unwrap().view.graph_signature();
    assert!(graph.is_some());
    for _ in 0..3 {
        host.observer.rotate(Vec2::new(20., 8.)).unwrap();
        assert!(!host.runtime().advance(2.).unwrap());
        let redraw = frame(&mut runtime, &host, 256).unwrap();
        assert_ne!(redraw, first);
        assert!(last_work.get().unwrap().dynamic_upload_reserved_bytes > 0);
        let repeated = frame(&mut runtime, &host, 256).unwrap();
        assert_eq!(repeated, redraw);
        assert_eq!(last_work.get().unwrap().dynamic_upload_reserved_bytes, 0);
        let gpu = runtime.gpu.as_ref().unwrap();
        assert_eq!(gpu.renderer.stats().update_generation, initial);
        assert_eq!(gpu.view.graph_signature(), graph);
        assert_eq!(gpu.view.stats().gizmo_draw_calls, 0);
        assert_eq!(gpu.view.stats().highlight_draw_calls, 0);
        assert_eq!(gpu.view.stats().environment_draw_calls, 0);
        assert_eq!(host.sample(), frozen);
        assert_eq!(host.projection(), projection.as_ref());
        assert_eq!(host.effect_inputs()[0].frame, &particles);
    }
    frame(&mut runtime, &host, 512).unwrap();
    assert_eq!(
        runtime
            .gpu
            .as_ref()
            .unwrap()
            .renderer
            .stats()
            .update_generation,
        initial
    );
    assert_ne!(runtime.gpu.as_ref().unwrap().view.graph_signature(), graph);
    host.runtime().resume();
    host.runtime().advance(0.1).unwrap();
    frame(&mut runtime, &host, 256).unwrap();
    assert_eq!(
        runtime
            .gpu
            .as_ref()
            .unwrap()
            .renderer
            .stats()
            .update_generation,
        initial + 1
    );
    let stats = runtime.gpu.as_ref().unwrap().view.stats();
    assert!(stats.hdr_bytes > 0 && stats.display_draw_calls > 0);
    eprintln!(
        "RUNTIME_VIEW graph={:?} stats={stats:?}",
        runtime.gpu.as_ref().unwrap().view.graph_pass_names()
    );
    let old_run = runtime.gpu.as_ref().unwrap().run;
    host.retire();
    runtime.clear_camera_plan();
    let second_run = start(&mut host);
    assert_ne!(first_run, second_run);
    frame(&mut runtime, &host, 256).unwrap();
    assert_ne!(runtime.gpu.as_ref().unwrap().run, old_run);
    assert_eq!(
        runtime
            .gpu
            .as_ref()
            .unwrap()
            .renderer
            .stats()
            .update_generation,
        1
    );
    assert_eq!(source.scene, authored);
    assert_eq!(source.source_identity, Some(source_identity));
    assert!(!runtime.resolved_plan().unwrap().actual.editor_overlay);
    host.retire();
    runtime.clear_camera_plan();

    // An authored Point rig must not be silently replaced by studio lights or acquire fake shadows.
    let mut point_scene = (*source).clone();
    let mut ids = SystemIdGenerator;
    let lamp = point_scene
        .scene
        .create_entity(&mut ids, None, "Authored Point light")
        .unwrap();
    point_scene
        .scene
        .add_component(
            &mut ids,
            lamp,
            SceneComponentKind::PointLight(cell_3d::light::PointLight {
                color_linear: [0.8, 0.5, 0.2],
                intensity_candela: 1.,
                range_meters: None,
            }),
        )
        .unwrap();
    point_scene.projection = project_static_scene(
        &point_scene.scene,
        &point_scene.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    let point_scene = Arc::new(point_scene);
    let point_author = point_scene.scene.clone();
    host = RenderFixture::new(point_scene.clone(), Default::default());
    host.runtime().advance(0.5).unwrap();
    host.runtime().pause();
    let fit_bounds = host.projection().unwrap().bounds;
    host.observer.fit(fit_bounds, Vec2::splat(256.)).unwrap();
    frame(&mut runtime, &host, 256).unwrap();
    assert_eq!(
        runtime.resolved_plan().unwrap().actual.lighting,
        cell_3d::display::LightingSource::Scene
    );
    assert!(!runtime.resolved_plan().unwrap().actual.studio_ibl);
    assert!(runtime.lighting_diagnostic().is_none());
    assert_eq!(
        runtime.shadow_status(),
        Some(DirectionalShadowStatus::NoDirectionalLight)
    );
    assert_eq!(
        runtime.gpu.as_ref().unwrap().view.stats().shadow_draw_calls,
        0
    );
    assert_eq!(point_scene.scene, point_author);
    host.retire();
    runtime.clear_camera_plan();

    // Even when the device cache is warm, descriptor-only input must not draw missing payloads.
    // A new ready batch reveals geometry/FX at the existing paused logical sample.
    use cell_resources::scene::SceneResourceReadiness::{Pending, Ready};
    let mut partial = (*source).clone();
    partial.readiness = partial
        .current_versions
        .values()
        .copied()
        .map(|v| (v, Pending))
        .collect();
    partial.residency_generation = 0;
    partial.blocks.clear();
    partial.prepared = Default::default();
    let partial = Arc::new(partial);
    host = RenderFixture::new(partial.clone(), Default::default());
    host.runtime().advance(0.5).unwrap();
    host.runtime().pause();
    let fit_bounds = host.projection().unwrap().bounds;
    host.observer.fit(fit_bounds, Vec2::splat(256.)).unwrap();
    let pending_pixels = frame(&mut runtime, &host, 256).unwrap();
    assert_eq!(runtime.gpu.as_ref().unwrap().renderer.stats().draws, 0);
    assert!(host.effect_inputs().is_empty());
    let frozen_sample = host.sample();
    let frozen_pose = host.projection().cloned();
    let frozen_observer = host.observer;
    let mut ready = (*source).clone();
    ready.readiness = ready
        .current_versions
        .values()
        .copied()
        .map(|v| (v, Ready))
        .collect();
    ready.residency_generation = 1;
    assert!(host.runtime().update_resources(Arc::new(ready)).unwrap());
    let ready_pixels = frame(&mut runtime, &host, 256).unwrap();
    assert_ne!(ready_pixels, pending_pixels);
    assert_eq!(runtime.gpu.as_ref().unwrap().renderer.stats().draws, 1);
    assert_eq!(
        runtime
            .gpu
            .as_ref()
            .unwrap()
            .renderer
            .stats()
            .update_generation,
        2
    );
    assert_eq!(host.effect_inputs().len(), 1);
    assert_eq!(host.sample(), frozen_sample);
    assert_eq!(host.projection(), frozen_pose.as_ref());
    assert_eq!(host.observer, frozen_observer);
    assert_eq!(runtime.gpu.as_ref().unwrap().residency, Some(1));
    host.observer.rotate(Vec2::new(7., 3.)).unwrap();
    frame(&mut runtime, &host, 256).unwrap();
    assert_eq!(
        runtime
            .gpu
            .as_ref()
            .unwrap()
            .renderer
            .stats()
            .update_generation,
        2
    );
    host.retire();
    runtime.clear_camera_plan();
    assert!(frame(&mut runtime, &host, 256).unwrap().is_empty());
    drop(frame);
    assert!(runtime.gpu.is_none());
    assert!(images.get(image).is_none());
    assert_eq!(ctx.device_resources().budget().stats().submitted_frames, 0);

    // Prepare a drawable target through the current progressive Host boundary first.
    // A single cold encode is not a readiness receipt; then encode a camera redraw and
    // retire the output before submission to check tracked allocation pins.
    start(&mut host);
    let mut ready = false;
    for _ in 0..128 {
        let (pixels, _) = host_frame(
            &ctx,
            images,
            &mut runtime,
            &host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        if pixels.is_some_and(|pixels| !pixels.is_empty()) {
            ready = true;
            break;
        }
    }
    assert!(
        ready,
        "unsubmitted-frame retirement needs a real drawable target"
    );
    host.observer.rotate(Vec2::new(1., 0.)).unwrap();
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    let mut frame_resources = render::core::frame_resources::FrameResourceBudget::default();
    runtime
        .encode_source(
            &mut UiGpuFrame {
                resources: &mut frame_resources,
                context: &ctx,
                encoder: &mut encoder,
                pins: &mut pins,
                images,
                logical_size: Vec2::splat(256.),
                physical_size: (256, 256),
                scale_factor: 1.,
            },
            image,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.)),
            &host,
            host.observer,
        )
        .unwrap();
    let targets = || {
        ctx.device_resources()
            .budget()
            .stats()
            .by_class
            .get(&render::core::resource_budget::ResourceClass::ViewTarget)
            .copied()
            .unwrap_or(0)
    };
    let allocated_targets = targets();
    assert!(allocated_targets > 0);
    runtime.clear();
    images.unregister(image);
    host.retire();
    runtime.clear_camera_plan();
    assert_eq!(
        targets(),
        allocated_targets,
        "closing a view cannot release an unsubmitted frame's physical charge"
    );
    let cap = frame_resources.begin_upload_pump().unwrap();
    let uploads =
        render::core::upload_scheduler::UploadScheduler::shared(ctx.device_resources()).unwrap();
    let upload = uploads.pump(cap).unwrap();
    frame_resources
        .finish_upload_pump(
            upload.staging_bytes,
            upload.payload_bytes,
            upload.blocked.is_some(),
        )
        .unwrap();
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(20)),
        })
        .unwrap();
    assert_eq!(
        targets(),
        0,
        "completed frame releases retired runtime targets"
    );
    assert_eq!(ctx.device_resources().budget().stats().submitted_frames, 0);

    // A rejected whole-frame redraw must not mark its output accepted. Raising the allowance
    // on a later explicit redraw retries the same paused pose, with no seek/restart required.
    start(&mut host);
    let mut drawable = false;
    for _ in 0..128 {
        let (pixels, _) = host_frame(
            &ctx,
            images,
            &mut runtime,
            &host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        if pixels.is_some_and(|pixels| !pixels.is_empty()) {
            drawable = true;
            break;
        }
    }
    assert!(drawable);
    let accepted_output = runtime.gpu.as_ref().unwrap().rendered;
    let entity = *source.scene.entities.keys().next().unwrap();
    let target = ProjectedEntityId::Author(entity);
    let mut changed = host.runtime().get_transform(target).unwrap();
    changed.translation[0] += 1.;
    host.runtime().set_transform(target, changed).unwrap();
    let frozen = host.sample();
    let error = host_frame(
        &ctx,
        images,
        &mut runtime,
        &host,
        image,
        256,
        FrameResourceLimits {
            cpu_prepare_bytes: 16 * 1024 * 1024,
            upload_bytes: 4,
        },
    )
    .unwrap_err();
    assert!(error.contains("动态上传超过单帧预算"), "{error}");
    assert_eq!(
        runtime.gpu.as_ref().unwrap().rendered,
        accepted_output,
        "rejected pose cannot replace the prior complete output key"
    );
    assert!(
        images.get(image).is_some(),
        "rejected commit retains the last complete output"
    );
    let mut accepted = false;
    for _ in 0..16 {
        let (pixels, _) = host_frame(
            &ctx,
            images,
            &mut runtime,
            &host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        if pixels.is_some() {
            accepted = true;
            break;
        }
    }
    assert!(accepted);
    assert_ne!(
        runtime.gpu.as_ref().unwrap().rendered,
        accepted_output,
        "raising the frame allowance must present the pending pose"
    );
    assert_eq!(runtime.gpu.as_ref().unwrap().renderer.stats().draws, 1);
    assert_eq!(host.sample(), frozen);
    host.retire();
    runtime.clear_camera_plan();
    host_frame(
        &ctx,
        images,
        &mut runtime,
        &host,
        image,
        256,
        Default::default(),
    )
    .unwrap();
    assert!(images.get(image).is_none());

    // An earlier producer consuming this frame's allowance is a transient admission delay,
    // never a simulation error or an automatic Pause. Begin with resident resources so this
    // proves frame-budget deferral, rather than conflating it with a new Run's resource wait.
    start(&mut host);
    let mut drawable = false;
    for _ in 0..128 {
        let (pixels, _) = host_frame(
            &ctx,
            images,
            &mut runtime,
            &host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        if pixels.is_some_and(|pixels| !pixels.is_empty()) {
            drawable = true;
            break;
        }
    }
    assert!(drawable);
    host.runtime().resume();
    host.runtime().advance(0.25).unwrap();
    let before_busy = host.sample();
    let normal_limits = FrameResourceLimits::default();
    let (busy_pixels, _) = host_frame_with_reserved(
        &ctx,
        images,
        &mut runtime,
        &host,
        HostFrameConfig {
            image,
            edge: 256,
            limits: normal_limits,
            already_reserved: normal_limits.upload_bytes,
        },
    )
    .unwrap();
    assert!(busy_pixels.is_none());
    assert!(host.state.as_ref().unwrap().is_playing());
    assert_eq!(host.sample(), before_busy);
    assert!(
        !runtime
            .gpu
            .as_ref()
            .unwrap()
            .renderer
            .streamed_status()
            .pending,
        "resource residency must be complete before testing a frame admission delay"
    );
    assert!(runtime.gpu.as_ref().unwrap().deferred_frame);
    assert!(runtime.budget_deferred());
    host.runtime().advance(0.1).unwrap();
    assert!(host.sample().unwrap().seconds() > before_busy.unwrap().seconds());
    let advanced = host.sample();
    let mut resumed = false;
    for _ in 0..16 {
        let (pixels, _) =
            host_frame(&ctx, images, &mut runtime, &host, image, 256, normal_limits).unwrap();
        if pixels.is_some() {
            resumed = true;
            break;
        }
    }
    assert!(resumed);
    assert!(host.state.as_ref().unwrap().is_playing());
    assert_eq!(host.sample(), advanced);
    assert!(!runtime.budget_deferred());
    host.retire();
    runtime.clear_camera_plan();
    host_frame(&ctx, images, &mut runtime, &host, image, 256, normal_limits).unwrap();

    // Twenty real GPU lifecycles share only bounded device caches. Completed frame targets,
    // private instance buffers and scoped consumers must not accumulate after Stop.
    let uploads =
        render::core::upload_scheduler::UploadScheduler::shared(ctx.device_resources()).unwrap();
    uploads.collect_completed();
    uploads.collect_unused();
    let baseline = ctx.device_resources().budget().stats();
    for cycle in 0..20 {
        start(&mut host);
        let frozen = host.sample();
        let mut displayed = false;
        for _ in 0..128 {
            let (pixels, _) = host_frame(
                &ctx,
                images,
                &mut runtime,
                &host,
                image,
                256,
                Default::default(),
            )
            .unwrap();
            if pixels.is_some() {
                displayed = true;
                break;
            }
        }
        assert!(
            displayed,
            "cycle {cycle} must publish a complete runtime image"
        );
        assert_eq!(host.sample(), frozen);
        host.retire();
        runtime.clear_camera_plan();
        host_frame(
            &ctx,
            images,
            &mut runtime,
            &host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        uploads.collect_completed();
        uploads.collect_unused();
        let retired = ctx.device_resources().budget().stats();
        assert_eq!(retired.submitted_frames, 0, "cycle {cycle}");
        assert_eq!(retired.reserved_bytes, 0, "cycle {cycle}");
        assert_eq!(
            retired.physical_bytes, baseline.physical_bytes,
            "cycle {cycle}"
        );
        assert_eq!(
            retired.physical_resources, baseline.physical_resources,
            "cycle {cycle}"
        );
        assert_eq!(retired.consumers, baseline.consumers, "cycle {cycle}");
        assert_eq!(source.scene, authored);
        assert_eq!(source.source_identity, Some(source_identity));
    }
    eprintln!(
        "RUNTIME_STOP_CYCLES count=20 physical_bytes={} physical_resources={} consumers={} no_growth=true",
        baseline.physical_bytes, baseline.physical_resources, baseline.consumers
    );
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn stereo_quality_is_transient_and_dimension_limits_do_not_rewrite_lighting() {
    let mut stereo = StereoSceneExecutionView::default();
    assert!(
        stereo
            .eyes
            .iter()
            .all(|eye| eye.raster_quality() == QualityProfile::High)
    );
    for quality in [
        QualityProfile::Low,
        QualityProfile::Balanced,
        QualityProfile::High,
    ] {
        stereo.set_raster_quality(quality);
        for eye in &mut stereo.eyes {
            eye.clear();
            assert_eq!(eye.raster_quality(), quality);
            assert!(eye.last_encoded_stats().is_none());
            let plan = runtime_plan(&SceneProjection::default(), quality, 1280).unwrap();
            assert_eq!(plan.max_dimension, 1280);
            assert_eq!(plan.actual.quality, quality);
            assert!(plan.actual.studio_ibl);
            assert!(plan.reasons.contains(&RenderPolicyReason::DimensionLimited));
        }
    }
}

#[test]
fn missing_lights_get_explicit_preview_defaults_but_authored_lights_are_preserved() {
    use cell_3d::{display::LightingSource, light::PunctualLight};
    let empty = SceneProjection::default();
    let fallback = runtime_plan(&empty, QualityProfile::High, 8192).unwrap();
    assert_eq!(fallback.actual.lighting, LightingSource::StudioLights);
    assert!(fallback.actual.studio_ibl);
    assert!(fallback.requested.shadows);
    assert!(empty.lights.is_empty());
    let f = fixture(true, true);
    for light in [
        PunctualLight::Point {
            color_linear: [0.2, 0.4, 0.8],
            intensity_candela: 3.,
            range_meters: Some(10.),
        },
        PunctualLight::Directional {
            color_linear: [1., 0.5, 0.2],
            illuminance_lux: 2.,
        },
    ] {
        let mut projection = f.snapshot.projection.clone();
        projection.lights.push(ProjectedLight {
            id: ProjectedLightId::Author(ProjectedComponentId::Author(f.animator.unwrap())),
            light,
            world: math::core::Affine3d::IDENTITY,
        });
        let before = projection.clone();
        let plan = runtime_plan(&projection, QualityProfile::High, 8192).unwrap();
        assert_eq!(plan.actual.lighting, LightingSource::Scene);
        assert!(!plan.actual.studio_ibl);
        assert_eq!(projection, before);
    }
    let mut area_only = SceneProjection::default();
    area_only.area_lights.push(ProjectedAreaLight {
        component: ProjectedComponentId::Author(f.animator.unwrap()),
        entity: ProjectedEntityId::Author(SystemIdGenerator.generate()),
        light: cell_3d::light::AreaLight {
            color_linear: [1.; 3],
            luminous_flux_lm: 500.,
            width_meters: 2.,
            height_meters: 1.,
        },
        world: math::core::Affine3d::IDENTITY,
    });
    let plan = runtime_plan(&area_only, QualityProfile::High, 8192).unwrap();
    assert_eq!(plan.actual.lighting, LightingSource::Scene);
}

struct HostFrameConfig {
    image: ExternalImageId,
    edge: u32,
    limits: render::core::frame_resources::FrameResourceLimits,
    already_reserved: u64,
}

/// Simulate the Host boundary: every producer sees one allowance, then exactly one device pump.
/// GPU readiness is consumed by the next frame, including paused runtimes with no simulation tick.
fn host_frame(
    ctx: &render::RenderContext,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    runtime: &mut SceneExecutionView,
    host: &RenderFixture,
    image: ExternalImageId,
    edge: u32,
    limits: render::core::frame_resources::FrameResourceLimits,
) -> Result<
    (
        Option<Vec<u8>>,
        render::core::frame_resources::FrameResourceStats,
    ),
    String,
> {
    host_frame_with_reserved(
        ctx,
        images,
        runtime,
        host,
        HostFrameConfig {
            image,
            edge,
            limits,
            already_reserved: 0,
        },
    )
}
fn host_frame_with_reserved(
    ctx: &render::RenderContext,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    runtime: &mut SceneExecutionView,
    host: &RenderFixture,
    config: HostFrameConfig,
) -> Result<
    (
        Option<Vec<u8>>,
        render::core::frame_resources::FrameResourceStats,
    ),
    String,
> {
    host_frame_source(ctx, images, runtime, host, host.observer, config)
}
fn host_frame_source(
    ctx: &render::RenderContext,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    runtime: &mut SceneExecutionView,
    source: &dyn crate::scene::execution::SceneRenderSource,
    observer: OrbitCamera,
    config: HostFrameConfig,
) -> Result<
    (
        Option<Vec<u8>>,
        render::core::frame_resources::FrameResourceStats,
    ),
    String,
> {
    use render::core::{frame_resources::FrameResourceBudget, upload_scheduler::UploadScheduler};
    let HostFrameConfig {
        image,
        edge,
        limits,
        already_reserved,
    } = config;
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let mut pins = ctx.device_resources().new_frame().unwrap();
    let mut resources = FrameResourceBudget::new(limits);
    resources.reserve_dynamic_upload(already_reserved).unwrap();
    let scheduler = UploadScheduler::shared(ctx.device_resources()).unwrap();
    scheduler.collect_completed();
    if scheduler.work_status().queued_jobs > 0 && limits.upload_bytes >= 4 {
        resources
            .protect_scheduler_upload(
                (limits.upload_bytes / 2)
                    .max(4)
                    .min(resources.upload_remaining()),
            )
            .unwrap();
    }
    let size = Vec2::splat(edge as f32);
    if runtime.camera_plan().is_none()
        && let Some(snapshot) = source.render_snapshot()
    {
        let seed = crate::scene::camera::EditorViewSnapshot::from_observer(observer, size)?;
        runtime.set_camera_plan(crate::scene::camera::RunCameraPlan::from_source(
            &snapshot.source.scene,
            snapshot.projection,
            Some(seed),
        )?);
    }
    runtime.encode_source(
        &mut UiGpuFrame {
            context: ctx,
            encoder: &mut encoder,
            pins: &mut pins,
            resources: &mut resources,
            images,
            logical_size: size,
            physical_size: (edge, edge),
            scale_factor: 1.,
        },
        image,
        Rect::from_min_max(Vec2::ZERO, size),
        source,
        observer,
    )?;
    let complete = runtime.gpu.as_ref().is_none_or(|gpu| !gpu.deferred_frame);
    let buffer = if complete {
        images.get(image).map(|target| {
            assert_eq!(target.size(), (edge, edge));
            let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("runtime-streamed-readback"),
                size: u64::from(edge) * u64::from(edge) * 4,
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
                        bytes_per_row: Some(edge * 4),
                        rows_per_image: Some(edge),
                    },
                },
                wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: 1,
                },
            );
            buffer
        })
    } else {
        None
    };
    let cap = resources.begin_upload_pump().unwrap();
    let report = scheduler.pump(cap).unwrap();
    resources
        .finish_upload_pump(
            report.staging_bytes,
            report.payload_bytes,
            report.blocked.is_some(),
        )
        .unwrap();
    let stats = resources.stats();
    assert_eq!(stats.upload_pump_calls, 1);
    assert!(stats.cpu_prepared_bytes <= limits.cpu_prepare_bytes);
    assert!(
        stats.dynamic_upload_reserved_bytes + stats.scheduled_upload_bytes <= limits.upload_bytes
    );
    ctx.device_resources()
        .submit_tracked(encoder.finish(), pins)
        .map_err(|e| e.to_string())?;
    let receiver = buffer.as_ref().map(|buffer| {
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        rx
    });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            // Allow cold software Vulkan shader compilation on headless CI.
            timeout: Some(std::time::Duration::from_secs(
                std::env::var("CELL_LIGHT_QA_TIMEOUT_SECS")
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(20)
                    .clamp(1, 300),
            )),
        })
        .unwrap();
    let pixels = if let Some(buffer) = buffer {
        receiver
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap()
            .unwrap();
        let pixels = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped")
            .to_vec();
        buffer.unmap();
        Some(pixels)
    } else {
        complete.then(Vec::new)
    };
    Ok((pixels, stats))
}

#[test]
fn readonly_render_epoch_updates_paused_projection_without_advancing_the_producer() {
    use crate::scene::execution::{SceneRenderSnapshot, SceneRenderSource};
    struct ReadonlyProjection<'a> {
        host: &'a RenderFixture,
        projection: SceneProjection,
        epoch: u64,
    }
    impl SceneRenderSource for ReadonlyProjection<'_> {
        fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>> {
            let mut snapshot = self.host.render_snapshot()?;
            snapshot.projection = &self.projection;
            snapshot.sample_epoch = self.epoch;
            Some(snapshot)
        }
    }
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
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
    let source = Arc::new(fixture(true, true).snapshot);
    let author = source.scene.clone();
    let mut host = RenderFixture::new(source.clone(), OrbitCamera::default());
    host.runtime().advance(0.5).unwrap();
    host.runtime().pause();
    let sample = host.sample();
    let mut observer = OrbitCamera::default();
    observer
        .fit(host.projection().unwrap().bounds, Vec2::splat(256.))
        .unwrap();
    let mut projection = ReadonlyProjection {
        projection: host.projection().unwrap().clone(),
        host: &host,
        epoch: 1,
    };
    let mut view = SceneExecutionView::default();
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image = ExternalImageId::new();
    let limits = render::core::frame_resources::FrameResourceLimits::default();
    for _ in 0..100 {
        host_frame_source(
            &ctx,
            images,
            &mut view,
            &projection,
            observer,
            HostFrameConfig {
                image,
                edge: 256,
                limits,
                already_reserved: 0,
            },
        )
        .unwrap();
        if view
            .gpu
            .as_ref()
            .is_some_and(|g| !g.deferred_frame && !g.renderer.streamed_status().pending)
        {
            break;
        }
    }
    assert!(view.gpu.as_ref().unwrap().rendered.is_some());
    assert!(!view.gpu.as_ref().unwrap().deferred_frame);
    let initial = view
        .gpu
        .as_ref()
        .unwrap()
        .renderer
        .stats()
        .update_generation;
    assert_eq!(view.gpu.as_ref().unwrap().sample_epoch, Some(1));
    projection.projection.draws.clear();
    projection.projection.unique_primitives = 0;
    projection.epoch = 2;
    for _ in 0..100 {
        host_frame_source(
            &ctx,
            images,
            &mut view,
            &projection,
            observer,
            HostFrameConfig {
                image,
                edge: 256,
                limits,
                already_reserved: 0,
            },
        )
        .unwrap();
        if view
            .gpu
            .as_ref()
            .is_some_and(|g| !g.deferred_frame && !g.renderer.streamed_status().pending)
        {
            break;
        }
    }
    let gpu = view.gpu.as_ref().unwrap();
    assert!(gpu.renderer.stats().update_generation > initial);
    assert_eq!(gpu.sample, sample);
    assert_eq!(gpu.sample_epoch, Some(2));
    let latest = gpu.renderer.stats().update_generation;
    observer.rotate(Vec2::new(0.1, 0.)).unwrap();
    host_frame_source(
        &ctx,
        images,
        &mut view,
        &projection,
        observer,
        HostFrameConfig {
            image,
            edge: 256,
            limits,
            already_reserved: 0,
        },
    )
    .unwrap();
    assert_eq!(
        view.gpu
            .as_ref()
            .unwrap()
            .renderer
            .stats()
            .update_generation,
        latest
    );
    assert_eq!(host.sample(), sample);
    assert_eq!(source.scene, author);
    view.clear();
    drop(ui);
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn composite_render_resources_keep_exact_layer_versions_and_reject_floating_ambiguity() {
    use crate::scene::execution::SceneRenderSnapshot;
    let root = Arc::new(fixture(true, true).snapshot);
    let mut child = root.as_ref().clone();
    child.scene_asset = SystemIdGenerator.generate();
    let asset = *root.resources.models.keys().next().unwrap();
    let old = root.resources.models[&asset].version;
    let next = ResourceVersion {
        asset,
        revision: SystemIdGenerator.generate(),
    };
    let mut model = root.resources.models[&asset].as_ref().clone();
    model.version = next;
    child.resources.models.insert(asset, Arc::new(model));
    child.current_versions.insert(asset, next);
    child.residency_generation = 2;
    let child = Arc::new(child);
    let snapshot = SceneRenderSnapshot {
        run: crate::scene::execution::SceneRunId::new().unwrap(),
        source: &root,
        additional_sources: vec![&child],
        projection: &root.projection,
        sample: cell_3d::runtime::TimeSample::from_ticks(0., 0).unwrap(),
        sample_epoch: 0,
        effect_inputs: vec![],
    };
    let resources = CompositeResources::new(&snapshot).unwrap();
    assert!(resources.model_owner(old).is_some());
    assert!(resources.model_owner(next).is_some());
    assert!(resources.model(old).is_some());
    assert!(resources.model(next).is_some());
    assert_eq!(
        resources
            .resolve_exact(&AssetRef {
                asset,
                revision: Some(next.revision)
            })
            .unwrap(),
        Some(next)
    );
    assert!(
        resources
            .resolve_exact(&AssetRef {
                asset,
                revision: None
            })
            .unwrap_err()
            .contains("多个浮动版本")
    );
    let mut projection = root.projection.clone();
    let mut overlay = projection.draws[0].clone();
    overlay.geometry.model_mut().unwrap().model = next;
    projection.draws.push(overlay);
    resources.retain_ready_draws(&mut projection).unwrap();
    assert_eq!(projection.draws.len(), root.projection.draws.len() + 1);
    assert_eq!(resources.epochs().len(), 2);
    assert_eq!(resources.epochs()[1].residency, 2);
    let mut foreign = child.as_ref().clone();
    foreign.project = SystemIdGenerator.generate();
    let foreign = Arc::new(foreign);
    let foreign_snapshot = SceneRenderSnapshot {
        additional_sources: vec![&foreign],
        ..snapshot
    };
    assert!(CompositeResources::new(&foreign_snapshot).is_err());
}

#[test]
#[ignore = "requires actual GPU; generated meshes through runtime with an authored main camera"]
fn parametric_runtime_main_camera_produces_visible_pixels_without_author_changes() {
    use cell_3d::parametric::ParametricMeshKind;
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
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
    let mut snapshot = fixture(false, false).snapshot;
    snapshot.scene = SceneDocument::new("Generated runtime");
    snapshot.resources = Default::default();
    snapshot.effects.clear();
    snapshot.effect_models.clear();
    snapshot.animations.clear();
    snapshot.textures.clear();
    snapshot.blocks.clear();
    snapshot.current_versions.clear();
    snapshot.prepared = Default::default();
    let mut ids = SystemIdGenerator;
    for (kind, translation) in [
        (ParametricMeshKind::Cube, [-1.5, 0., 0.]),
        (ParametricMeshKind::UvSphere, [1.5, 0., 0.]),
        (ParametricMeshKind::Grid, [0., -1., 0.]),
    ] {
        let entity = snapshot
            .scene
            .create_entity(&mut ids, None, "Generated")
            .unwrap();
        let transform = snapshot.scene.entities[&entity].components[0];
        if let SceneComponentKind::Transform(value) =
            &mut snapshot.scene.components.get_mut(&transform).unwrap().kind
        {
            value.translation = translation;
        }
        snapshot
            .scene
            .add_component(&mut ids, entity, kind.default_mesh().into_component())
            .unwrap();
    }
    let entity = snapshot
        .scene
        .create_entity(&mut ids, None, "Main camera")
        .unwrap();
    let transform = snapshot.scene.entities[&entity].components[0];
    if let SceneComponentKind::Transform(value) =
        &mut snapshot.scene.components.get_mut(&transform).unwrap().kind
    {
        value.translation = [0., 2.5, 8.];
        value.rotation =
            math::core::quaternion_from_euler_xyz_f64([-15_f64.to_radians(), 0., 0.]).unwrap();
    }
    let camera = snapshot
        .scene
        .add_component(
            &mut ids,
            entity,
            cell_3d::document::SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    snapshot.scene.set_main_camera(Some(camera)).unwrap();
    snapshot.projection = project_static_scene(
        &snapshot.scene,
        &snapshot.resources,
        Default::default(),
        &|| false,
    )
    .unwrap();
    assert_eq!(snapshot.projection.draws.len(), 3);
    snapshot.resources.generated = snapshot.projection.generated.clone();
    snapshot
        .prepared
        .prepare_generated(&snapshot.projection)
        .unwrap();
    let source = Arc::new(snapshot);
    let author = source.scene.clone();
    let host = RenderFixture::new(source.clone(), OrbitCamera::default());
    let mut view = SceneExecutionView::default();
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut pixels = None;
    for _ in 0..100 {
        let (frame, _) = host_frame(
            &ctx,
            ui.external_images_mut(),
            &mut view,
            &host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        if frame.as_ref().is_some_and(|pixels| !pixels.is_empty()) {
            pixels = frame;
            break;
        }
    }
    let pixels = pixels.expect("runtime must finish preparing a visible target");
    let lit = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0].max(p[1]).max(p[2]) > 90)
        .count();
    assert!(
        lit > 300,
        "generated runtime must not be a black clear frame; lit={lit}"
    );
    assert!(view.gpu.as_ref().unwrap().view.stats().draw_calls >= 1);
    assert_eq!(source.scene, author);
    assert_eq!(host.source().unwrap().scene, author);
    if let Ok(path) = std::env::var("CELL_RUNTIME_PARAMETRIC_CAPTURE") {
        std::fs::write(path, &pixels).unwrap();
    }
    // An ordinary Camera exists, but no author main is selected. The explicit editor seed
    // carries its optical pose into the new run without serializing or mutating that camera.
    let mut fallback_source = source.as_ref().clone();
    fallback_source.scene.set_main_camera(None).unwrap();
    let optics = &fallback_source.projection.cameras[0];
    let pose = crate::scene::camera::authored_pose(optics, Vec2::splat(256.)).unwrap();
    let observer = OrbitCamera::from_view_pose(
        pose.eye,
        CameraBasis {
            right: pose.right,
            up: pose.up,
            back: pose.scene.forward.map(|v| -v),
        },
        5.,
        render::three_d::CameraProjection::Perspective,
        optics.field_of_view.to_radians(),
        optics.orthographic_height,
        [optics.near, optics.far],
    )
    .unwrap();
    let seed = crate::scene::camera::EditorViewSnapshot::from_observer(observer, Vec2::splat(256.))
        .unwrap();
    let fallback_source = Arc::new(fallback_source);
    let fallback_author = fallback_source.scene.clone();
    let fallback_host = RenderFixture::new(fallback_source.clone(), seed.observer());
    view.clear();
    view.set_camera_plan(
        crate::scene::camera::RunCameraPlan::from_source(
            &fallback_source.scene,
            &fallback_source.projection,
            Some(seed),
        )
        .unwrap(),
    );
    let mut fallback_pixels = None;
    for _ in 0..100 {
        let (frame, _) = host_frame(
            &ctx,
            ui.external_images_mut(),
            &mut view,
            &fallback_host,
            image,
            256,
            Default::default(),
        )
        .unwrap();
        if frame.as_ref().is_some_and(|p| !p.is_empty()) {
            fallback_pixels = frame;
            break;
        }
    }
    let fallback_pixels = fallback_pixels.expect("editor fallback must produce actual GPU pixels");
    let fallback_lit = fallback_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0].max(p[1]).max(p[2]) > 90)
        .count();
    assert!(
        fallback_lit > 300,
        "fallback must show generated Meshes; lit={fallback_lit}"
    );
    let differing = pixels
        .iter()
        .zip(&fallback_pixels)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert!(
        differing < 100,
        "inherited optics must retain first-frame appearance; differing channels={differing}"
    );
    assert_eq!(fallback_source.scene, fallback_author);
    assert_eq!(fallback_host.source().unwrap().scene, fallback_author);
    view.clear();
    view.clear_camera_plan();
    drop(ui);
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
fn explicit_host_plans_rebind_between_authored_and_fallback_runs_and_freeze_through_reset() {
    use crate::scene::camera::{EditorViewSnapshot, RunCameraPlan};
    let mut view = SceneExecutionView::default();
    let viewport = Vec2::new(600., 300.);
    let mut authored_ids = Vec::new();
    for main in [true, false, true, false] {
        let mut f = fixture(false, false);
        let mut ids = SystemIdGenerator;
        if main {
            let entity = f
                .snapshot
                .scene
                .create_entity(&mut ids, None, "Main camera")
                .unwrap();
            let camera = f
                .snapshot
                .scene
                .add_component(
                    &mut ids,
                    entity,
                    SceneCamera::perspective_default().into_component(),
                )
                .unwrap();
            f.snapshot.scene.set_main_camera(Some(camera)).unwrap();
            f.snapshot.projection = project_static_scene(
                &f.snapshot.scene,
                &f.snapshot.resources,
                Default::default(),
                &|| false,
            )
            .unwrap();
            authored_ids.push(camera);
        }
        let source = Arc::new(f.snapshot);
        let author = source.scene.clone();
        let mut runtime = RenderFixture::new(source.clone(), OrbitCamera::default());
        let seed = EditorViewSnapshot::from_observer(runtime.observer, viewport).unwrap();
        let plan =
            RunCameraPlan::from_source(&source.scene, runtime.projection().unwrap(), Some(seed))
                .unwrap();
        view.set_camera_plan(plan.clone());
        if main {
            assert_eq!(plan, RunCameraPlan::Authored(*authored_ids.last().unwrap()));
        } else {
            assert!(matches!(plan, RunCameraPlan::EditorFallback(_)));
        }
        plan.resolve_pose(
            &source.scene,
            runtime.projection().unwrap(),
            runtime.observer,
            viewport,
        )
        .unwrap();
        runtime.observer.rotate(Vec2::new(20., 10.)).unwrap();
        view.clear();
        assert_eq!(
            view.camera_plan(),
            Some(&plan),
            "GPU reset never recaptures the current Run seed"
        );
        plan.resolve_pose(
            &source.scene,
            runtime.projection().unwrap(),
            runtime.observer,
            Vec2::new(900., 300.),
        )
        .unwrap();
        assert_eq!(source.scene, author);
        runtime.retire();
        view.clear();
        view.clear_camera_plan();
        assert!(view.camera_plan().is_none());
    }
    assert_ne!(authored_ids[0], authored_ids[1]);
}

#[test]
fn device_reset_preserves_explicit_host_plan_and_stop_retires_it() {
    use crate::scene::camera::{EditorViewSnapshot, RunCameraPlan};
    let mut view = SceneExecutionView::default();
    let mut observer = OrbitCamera::default();
    observer.rotate(Vec2::new(70., 30.)).unwrap();
    let explicit = RunCameraPlan::EditorFallback(Box::new(
        EditorViewSnapshot::from_observer(observer, Vec2::new(400., 200.)).unwrap(),
    ));
    view.set_camera_plan(explicit.clone());
    view.clear();
    assert_eq!(view.camera_plan(), Some(&explicit));
    view.clear_camera_plan();
    assert_eq!(view.camera_plan(), None);
    view.clear();
    assert_eq!(
        view.camera_plan(),
        None,
        "device reset cannot invent a camera plan after Stop"
    );
}

#[test]
#[ignore = "requires a GPU for stereo target readback"]
fn world_ui_stereo_samples_one_texture_in_both_eye_targets() {
    use crate::scene::camera::ViewCameraPose;
    use cell_3d::ui_surface::UiSurface;
    use render::core::frame_resources::FrameResourceBudget;
    let ctx = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
        render::RenderContext::new(instance, device, queue, None, None)
    });
    let mut ids = SystemIdGenerator;
    let mut scene = SceneDocument::new("Stereo wall");
    let entity = scene.create_entity(&mut ids, None, "Wall").unwrap();
    let component = scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::UiSurface(UiSurface {
                world_width: 1.,
                logical_size: [64, 64],
                ..Default::default()
            }),
        )
        .unwrap();
    let snapshot = SceneResourceSnapshot::from_scene_document(
        ids.generate(),
        ids.generate(),
        cell_resources::scene::SceneRootKind::Scene,
        scene,
    )
    .unwrap();
    let host = RenderFixture::new(Arc::new(snapshot), OrbitCamera::default());
    let mut renderer =
        render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = renderer.external_images_mut();
    let image = ExternalImageId::new();
    let texture = images
        .create_target(image, 1, 1, wgpu::TextureFormat::Rgba8UnormSrgb)
        .unwrap();
    ctx.queue().write_texture(
        texture.texture().as_image_copy(),
        &[255, 0, 0, 255],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let size = Vec2::splat(64.);
    let bounds = Rect::from_min_max(Vec2::ZERO, size);
    let owner = blueprint::OwnerHandle {
        run: ids.generate(),
        owner: ids.generate(),
        generation: 1,
    };
    let textures = WorldTextures::from([(
        ProjectedComponentId::Author(component),
        (
            owner,
            eui::UiSurfaceOutput {
                image,
                generation: 7,
                hit_revision: 1,
                rect: bounds,
                logical_size: size,
                physical_size: [1, 1],
            },
            texture,
        ),
    )]);
    let mut stereo = StereoSceneExecutionView::default();
    let eyes = [-0.25, 0.25].map(|shift| StereoEye {
        bounds,
        image: ExternalImageId::new(),
        pose: ViewCameraPose {
            scene: StaticCamera {
                view_projection: [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., -1., 0.],
                    [shift, 0., 0.5, 1.],
                ],
                origin: [0.; 3],
                forward: [0., 0., -1.],
            },
            eye: [0., 0., 1.],
            right: [1., 0., 0.],
            up: [0., 1., 0.],
        },
    });
    for _ in 0..64 {
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame().unwrap();
        let mut resources = FrameResourceBudget::new(Default::default());
        stereo
            .encode(
                &mut UiGpuFrame {
                    context: &ctx,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    resources: &mut resources,
                    images,
                    logical_size: size,
                    physical_size: (64, 64),
                    scale_factor: 1.,
                },
                &host,
                eyes,
                &textures,
            )
            .unwrap();
        let ready = stereo
            .eyes
            .iter()
            .all(|eye| eye.world_ui_presentation().is_some());
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)
            .unwrap();
        ctx.device()
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        if ready {
            break;
        }
    }
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    let buffers = eyes.map(|eye| {
        let target = images.get(eye.image).unwrap();
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64 * 64 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(64),
                },
            },
            target.texture().size(),
        );
        buffer
    });
    ctx.device_resources()
        .submit_tracked(
            encoder.finish(),
            ctx.device_resources().new_frame().unwrap(),
        )
        .unwrap();
    let centers = buffers.map(|buffer| {
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        ctx.device()
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        rx.recv().unwrap().unwrap();
        let bytes = buffer.slice(..).get_mapped_range().unwrap();
        let red = bytes[32 * 256..33 * 256]
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[0] > 100 && p[0] > p[1].saturating_add(80))
            .map(|(x, _)| x)
            .collect::<Vec<_>>();
        assert!(red.len() >= 28, "missing UI pixels in eye");
        red.iter().sum::<usize>() / red.len()
    });
    assert!(
        centers[1] >= centers[0] + 14,
        "left and right eye projections: {centers:?}"
    );
    for eye in stereo.eyes {
        let display = eye.world_ui_presentation().unwrap();
        assert_eq!(display.panels[0].generation, 7);
        assert_eq!(display.panels[0].owner, owner);
    }
}

fn fire_test_context() -> render::RenderContext<'static> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: render::fire_preview::OPTIONAL_FEATURES,
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        render::RenderContext::new(instance, device, queue, None, None)
    })
}

#[test]
#[ignore = "requires GPU readback"]
fn fluid_runtime_sleeps_when_paused_and_rebuilds_after_deactivation() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut f = fixture(false, false);
    let asset = Arc::make_mut(f.snapshot.effects.values_mut().next().unwrap());
    ops::add_system(asset, ops::SystemTemplate::FluidSystem).unwrap();
    let mut host = RenderFixture::new(Arc::new(f.snapshot), OrbitCamera::default());
    host.observer
        .fit(
            Some(WorldBounds {
                min: [5.5, -0.5, -4.5],
                max: [14.5, 2., 4.5],
            }),
            Vec2::splat(256.),
        )
        .unwrap();
    host.runtime().advance(0.35).unwrap();
    host.runtime().pause();
    let entity = host.projection().unwrap().entities[0].id;
    let mut view = SceneExecutionView::default();
    let mut settle = |view: &mut SceneExecutionView, host: &RenderFixture| {
        for _ in 0..96 {
            let (pixels, _) = host_frame(
                &ctx,
                ui.external_images_mut(),
                view,
                host,
                image,
                256,
                Default::default(),
            )
            .unwrap();
            view.world_view_presented();
            if let Some(pixels) = pixels
                && view
                    .complete_frame_ready(host, Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.)))
            {
                assert!(!view.fire_needs_redraw());
                return pixels;
            }
        }
        panic!("paused water did not settle")
    };
    let water = settle(&mut view, &host);
    assert_eq!(water, settle(&mut view, &host));
    host.runtime().set_active(entity, false).unwrap();
    let empty = settle(&mut view, &host);
    assert!(
        water
            .chunks_exact(4)
            .zip(empty.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
            > 1000
    );
    host.runtime().set_active(entity, true).unwrap();
    assert_eq!(water, settle(&mut view, &host));
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires sparse fire GPU and HDR readback"]
fn mixed_fire_runtime_matches_pause_and_releases_retired_layers() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut f = fixture(false, false);
    let asset = Arc::make_mut(f.snapshot.effects.values_mut().next().unwrap());
    ops::add_system(asset, ops::SystemTemplate::FireSimulation).unwrap();
    let emitter = asset.emitters_mut().next().unwrap();
    emitter.transform.translation = [1., 1.5, 0.];
    for key in &mut emitter.size_over_life {
        key.value = 0.35;
    }
    let mut host = RenderFixture::new(Arc::new(f.snapshot), OrbitCamera::default());
    host.observer
        .fit(
            Some(WorldBounds {
                min: [8.5, -0.5, -1.5],
                max: [11.5, 2.5, 1.5],
            }),
            Vec2::splat(256.),
        )
        .unwrap();
    host.runtime().advance(0.3).unwrap();
    host.runtime().pause();
    let sample = host.sample();
    let entity = host.projection().unwrap().entities[0].id;
    let mut view = SceneExecutionView::default();
    let mut settle = |view: &mut SceneExecutionView, host: &RenderFixture| {
        let mut first = None;
        for _ in 0..96 {
            let (pixels, _) = host_frame(
                &ctx,
                ui.external_images_mut(),
                view,
                host,
                image,
                256,
                Default::default(),
            )
            .unwrap();
            let redraw = view.fire_needs_redraw();
            view.world_view_presented();
            assert!(!view.fire_needs_redraw(), "a receipt is consumed only once");
            if let Some(pixels) = pixels {
                if view
                    .complete_frame_ready(host, Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.)))
                {
                    assert!(!redraw, "a settled paused view must sleep");
                    return (first, pixels);
                }
                if !pixels.is_empty() && view.gpu.as_ref().is_some_and(|g| g.fire.pending()) {
                    assert!(redraw, "a paused seek must schedule its own next frame");
                    first.get_or_insert(pixels);
                }
            }
        }
        panic!("paused fire did not settle");
    };
    let (before, mixed) = settle(&mut view, &host);
    let before = before.expect("first submitted frame precedes volume simulation");
    let diff = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
    };
    assert!(
        diff(&before, &mixed) > 100,
        "fire did not change the particle frame"
    );
    assert_eq!(mixed, settle(&mut view, &host).1);
    // Compare tier caps on one accepted, paused field, isolated from distance LOD.
    assert_eq!(view.raster_quality(), QualityProfile::High);
    let step = view.presented_fire_stats().unwrap().layers[0].simulation_step;
    assert_eq!(step, 18);
    view.set_fire_view_options(render::fire_scene::FireViewOptions {
        lod: false,
        max_history_bytes: 1,
        ..Default::default()
    });
    let mut rays = Vec::new();
    for (tier, orders) in [
        (QualityProfile::High, 3),
        (QualityProfile::Balanced, 2),
        (QualityProfile::Low, 1),
        (QualityProfile::High, 3),
    ] {
        view.set_raster_quality(tier);
        let (initial, _) = settle(&mut view, &host);
        assert!(initial.is_none(), "tier switch restarted the simulation");
        let stats = view.presented_fire_stats().unwrap();
        assert_eq!((stats.requested, stats.effective), (tier, tier));
        assert_eq!(stats.layers[0].simulation_step, step);
        assert_eq!(stats.history_bytes, 0);
        assert_eq!(stats.scattering_orders, orders);
        assert_eq!(sample, host.sample());
        rays.push(stats.layers[0].ray_limit);
        eprintln!("paused tier {stats:?}");
    }
    assert_eq!(
        rays,
        [
            rays[0],
            rays[0].div_ceil(2).max(8),
            rays[0].div_ceil(4).max(8),
            rays[0]
        ]
    );
    assert!(rays[0] > rays[1] && rays[1] > rays[2]);
    view.set_fire_view_options(Default::default());
    assert_eq!(sample, host.sample());
    assert!(!view.cpu_preparation_pending());
    host.runtime().set_active(entity, false).unwrap();
    let empty = settle(&mut view, &host).1;
    assert!(diff(&before, &empty) > 10, "particle missing");
    assert!(!view.cpu_preparation_pending());
    host.runtime().set_active(entity, true).unwrap();
    let (restart, again) = settle(&mut view, &host);
    assert_eq!(restart.unwrap(), before);
    assert!(diff(&before, &again) > 100);
    host.runtime().resume();
    host.runtime().advance(1.5).unwrap();
    host.runtime().pause();
    let (_, mature) = settle(&mut view, &host);
    assert!(diff(&again, &mature) > 100, "fire stopped evolving");
    assert_eq!(mature, settle(&mut view, &host).1);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[derive(Clone, Copy)]
struct FireShadowCase {
    cast: bool,
    receive: bool,
    x: f64,
    directional: bool,
}

fn fire_receiver_scene(shadow: Option<FireShadowCase>) -> SceneResourceSnapshot {
    use cell_3d::parametric::{ParametricSurface, PlaneMesh, UvSphereMesh};
    let mut snapshot = fixture(false, false).snapshot;
    let material = version();
    snapshot.current_versions.insert(material.asset, material);
    snapshot.materials.insert(
        material,
        Arc::new(MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.62, 0.62, 0.62, 1.],
                metallic: 0.,
                roughness: 0.78,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: Default::default(),
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        }),
    );
    let surface = ParametricSurface {
        material: Some(AssetRef {
            asset: material.asset,
            revision: None,
        }),
        ..Default::default()
    };
    let mut ids = SystemIdGenerator;
    let scene = &mut snapshot.scene;
    if let Some(case) = shadow {
        let fire = *scene.entities.keys().next().unwrap();
        scene
            .set_transform(
                fire,
                SceneTransform {
                    translation: [10. + case.x, 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let mut add = |kind, translation| {
        let id = scene.create_entity(&mut ids, None, "Receiver").unwrap();
        scene
            .set_transform(
                id,
                SceneTransform {
                    translation,
                    ..Default::default()
                },
            )
            .unwrap();
        scene.add_component(&mut ids, id, kind).unwrap()
    };
    let sphere = SceneComponentKind::UvSphereMesh(UvSphereMesh {
        radius: if shadow.is_some() { 0.44 } else { 0.7 },
        surface: ParametricSurface {
            cast_shadows: shadow.is_none_or(|c| c.cast),
            ..surface.clone()
        },
        ..Default::default()
    });
    if let Some(case) = shadow {
        add(sphere.clone(), [9.18, 0.44, 1.05]);
        add(sphere, [10.82, 0.44, 1.05]);
        if case.directional {
            add(
                SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
                    color_linear: [1.; 3],
                    illuminance_lux: 0.25,
                }),
                [0.; 3],
            );
        }
    } else {
        add(sphere.clone(), [8.35, 0.7, 0.]);
        add(sphere, [11.65, 0.7, 0.]);
    }
    add(
        SceneComponentKind::PlaneMesh(PlaneMesh {
            length: 8.,
            width: 7.,
            surface: ParametricSurface {
                cast_shadows: shadow.is_none(),
                receive_shadows: shadow.is_none_or(|c| c.receive),
                ..surface
            },
            ..Default::default()
        }),
        [10., 0., 0.],
    );
    add(
        SceneComponentKind::PointLight(cell_3d::light::PointLight {
            color_linear: [1.; 3],
            intensity_candela: 2.,
            range_meters: Some(12.),
        }),
        [10., 4., 2.],
    );
    let camera = add(
        SceneCamera::perspective_default().into_component(),
        [10., 1.55, 5.],
    );
    if shadow.is_some() {
        let pitch = -33_f64.to_radians();
        scene
            .set_transform(
                scene.components[&camera].entity,
                SceneTransform {
                    translation: [10., 3.5, 4.6],
                    rotation: [(pitch * 0.5).sin(), 0., 0., (pitch * 0.5).cos()],
                    ..Default::default()
                },
            )
            .unwrap();
    }
    scene.set_main_camera(Some(camera)).unwrap();
    snapshot.projection =
        project_static_scene(scene, &snapshot.resources, Default::default(), &|| false).unwrap();
    snapshot.resources.generated = snapshot.projection.generated.clone();
    snapshot
        .prepared
        .prepare_generated(&snapshot.projection)
        .unwrap();
    let effect = Arc::make_mut(snapshot.effects.values_mut().next().unwrap());
    ops::add_system(effect, ops::SystemTemplate::FireSimulation).unwrap();
    snapshot
}

fn fire_model_frames(
    ctx: &render::RenderContext,
    ui: &mut render::UiMeshRenderer,
    image: ExternalImageId,
    source: SceneResourceSnapshot,
) -> (Vec<u8>, Vec<u8>, StaticViewStats) {
    let mut host = RenderFixture::new(Arc::new(source), Default::default());
    let mut view = SceneExecutionView::default();
    let mut sample = |dt| {
        host.runtime().resume();
        host.runtime().advance(dt).unwrap();
        host.runtime().pause();
        for _ in 0..80 {
            let (pixels, _) = host_frame(
                ctx,
                ui.external_images_mut(),
                &mut view,
                &host,
                image,
                256,
                Default::default(),
            )
            .unwrap();
            view.world_view_presented();
            if let Some(pixels) = pixels
                && view
                    .complete_frame_ready(&host, Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.)))
            {
                return pixels;
            }
        }
        panic!("lighted scene did not settle");
    };
    let early = sample(0.15);
    let grown = sample(1.65);
    assert_eq!(sample(0.), grown);
    (early, grown, view.last_encoded_stats().unwrap())
}

/// The opaque sphere is outside the fire silhouette. Differences on its inner
/// face therefore measure incident light, not the HDR volume overlay.
#[test]
#[ignore = "requires sparse fire GPU and PBR readback"]
fn fire_lights_follow_emission_on_scene_models() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let snapshot = fire_receiver_scene(None);
    let mut render = |enabled: bool, intensity: f32, tint: [f32; 3]| {
        let mut source = snapshot.clone();
        let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
        let fire = effect
            .systems
            .iter_mut()
            .find_map(EffectSystem::fire_mut)
            .unwrap();
        fire.lighting.illuminate_scene = enabled;
        fire.lighting.intensity = intensity;
        fire.flame.color = tint;
        let (early, grown, stats) = fire_model_frames(&ctx, &mut ui, image, source);
        assert_eq!(stats.point_shadow_lights, u32::from(enabled));
        (early, grown)
    };
    let (_, off) = render(false, 12., [1.; 3]);
    let (early, warm) = render(true, 12., [1.; 3]);
    let (_, dim) = render(true, 0.5, [1.; 3]);
    let (_, blue) = render(true, 12., [0., 0., 1.]);
    // The authored fill remains white and the same models receive the fire
    // independently of the flame's camera-relative position.
    let receiver = |pixels: &[u8]| -> [u32; 3] {
        let mut total = [0; 3];
        for y in 148..168 {
            for x in 69..81 {
                for i in 0..3 {
                    total[i] += u32::from(pixels[(y * 256 + x) * 4 + i]);
                }
            }
        }
        total
    };
    if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
        for (name, pixels) in [
            ("off", &off),
            ("early", &early),
            ("warm", &warm),
            ("dim", &dim),
            ("blue", &blue),
        ] {
            std::fs::write(
                std::path::Path::new(&path).join(format!("{name}.rgba")),
                pixels,
            )
            .unwrap();
            eprintln!("{name}: {:?}", receiver(pixels));
        }
    }
    assert!(receiver(&off)[0] > 0);
    assert!(receiver(&warm)[0] > receiver(&off)[0] + 2000);
    assert!(receiver(&warm)[0] < 250 * 240, "receiver washed out");
    assert!(receiver(&warm)[0] > receiver(&early)[0]);
    assert!(receiver(&dim)[0] > receiver(&off)[0] && receiver(&dim)[0] < receiver(&warm)[0]);
    assert!(receiver(&warm)[0] > receiver(&warm)[2]);
    assert!(receiver(&blue)[2] > receiver(&blue)[0]);
    assert!(pollster::block_on(scope.pop()).is_none());
}

/// Compare identical PBR scenes with just cast/receive toggled. The foreground
/// is entirely floor, outside both the fire volume and the model silhouettes.
#[test]
#[ignore = "requires sparse fire GPU and shadow depth readback"]
fn fire_point_shadows_follow_the_flame_and_preserve_fill() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut sample = |name: &str, case: FireShadowCase| {
        let mut source = fire_receiver_scene(Some(case));
        let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
        let fire = effect
            .systems
            .iter_mut()
            .find_map(EffectSystem::fire_mut)
            .unwrap();
        fire.lighting.illuminate_scene = true;
        fire.lighting.intensity = 12.;
        // Isolate the six-face geometry shadow from smoke extinction.
        fire.smoke.shadow_density = 0.;
        let (early, grown, stats) = fire_model_frames(&ctx, &mut ui, image, source);
        if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
            let dir = std::path::Path::new(&path);
            std::fs::write(dir.join(format!("{name}.rgba")), &grown).unwrap();
            std::fs::write(dir.join(format!("{name}-early.rgba")), &early).unwrap();
        }
        assert_eq!(stats.point_shadow_lights, u32::from(case.cast));
        if case.cast {
            assert_eq!(stats.point_shadow_resolution, 256);
            assert!(stats.shadow_draw_calls >= 6 + usize::from(case.directional));
        }
        (early, grown)
    };
    let base = FireShadowCase {
        cast: true,
        receive: true,
        x: 0.,
        directional: false,
    };
    let (early_plain, plain) = sample(
        "plain",
        FireShadowCase {
            cast: false,
            ..base
        },
    );
    let (early, shadows) = sample("shadows", base);
    let (_, bypass) = sample(
        "bypass",
        FireShadowCase {
            receive: false,
            ..base
        },
    );
    let moved = FireShadowCase { x: 0.85, ..base };
    let (_, moved_plain) = sample(
        "moved-plain",
        FireShadowCase {
            cast: false,
            ..moved
        },
    );
    let (_, shifted) = sample("shifted", moved);
    sample(
        "combined",
        FireShadowCase {
            directional: true,
            ..base
        },
    );
    let mask = |lit: &[u8], shaded: &[u8]| {
        (186..236)
            .flat_map(|y| (12..244).map(move |x| (y * 256 + x) * 4))
            .filter(|&p: &usize| lit[p].saturating_sub(shaded[p]) > 20)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let blocked = mask(&plain, &shadows);
    assert!(blocked.len() > 200, "missing shadows on the floor");
    assert!(
        blocked.iter().all(|&p| shadows[p] > 20),
        "lost authored fill"
    );
    assert!(mask(&plain, &bypass).is_empty());
    assert!(mask(&early_plain, &early).len() < blocked.len());
    let shifted_mask = mask(&moved_plain, &shifted);
    assert!(shifted_mask.len() > 200);
    assert!(blocked.difference(&shifted_mask).count() > 100);
    assert!(shifted_mask.difference(&blocked).count() > 100);
    assert!(pollster::block_on(scope.pop()).is_none());
}

/// The emitting grid, camera, fill and geometry are identical across samples.
/// A separate cold smoke plume crosses just one light-to-surface path.
#[test]
#[ignore = "requires sparse fire GPU and PBR readback"]
fn fire_smoke_shadows_cross_systems_on_models_and_floor() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut sample = |name: &str, density: f32, position: [f32; 3], floor_receive: Option<bool>| {
        let mut source = fire_receiver_scene(floor_receive.map(|receive| FireShadowCase {
            cast: false,
            receive,
            x: 0.,
            directional: false,
        }));
        let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
        ops::add_system(effect, ops::SystemTemplate::FireSimulation).unwrap();
        let mut fires = effect.systems.iter_mut().filter_map(EffectSystem::fire_mut);
        let fire = fires.next().unwrap();
        if floor_receive.is_some() {
            // Isolate a single smoke-only caster with no mesh shadow pass.
            fire.smoke.shadow_density = 0.;
        }
        let plume = fires.next().unwrap();
        plume.lighting.illuminate_scene = false;
        plume.smoke.shadow_density = density;
        plume.smoke.density = 0.3;
        plume.motion.buoyancy = 0.;
        plume.motion.smoke_weight = 0.;
        let FireObjectKind::Emitter(e) = &mut plume.objects[0].kind else {
            unreachable!()
        };
        e.emission = FireEmission {
            smoke: 4.,
            ..Default::default()
        };
        e.shape = FireShape::Sphere;
        e.radius = 0.26;
        e.position = position;
        let (early, grown, stats) = fire_model_frames(&ctx, &mut ui, image, source);
        if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
            let dir = std::path::Path::new(&path);
            std::fs::write(dir.join(format!("{name}.rgba")), &grown).unwrap();
            std::fs::write(dir.join(format!("{name}-early.rgba")), &early).unwrap();
        }
        let geometry = floor_receive.is_none();
        assert_eq!(
            stats.smoke_shadow_volumes,
            u32::from(density > 0.) + u32::from(geometry)
        );
        assert_eq!(stats.point_shadow_resolution > 0, geometry);
        assert_eq!(stats.shadow_draw_calls > 0, geometry);
        (early, grown)
    };
    let left = [-0.38, 0.34, 0.55];
    let (early_clear, clear) = sample("clear", 0., left, Some(true));
    let (early_smoke, smoke) = sample("smoke", 3.5, left, Some(true));
    let (_, bypass) = sample("no-receive", 3.5, left, Some(false));
    let (_, right) = sample("right", 3.5, [0.38, 0.34, 0.55], Some(true));
    let loss = |a: &[u8], b: &[u8], x: std::ops::Range<usize>, y: std::ops::Range<usize>| -> u32 {
        y.map(|y| {
            x.clone()
                .map(|x| {
                    let p = (y * 256 + x) * 4;
                    u32::from(a[p].saturating_sub(b[p]))
                })
                .sum::<u32>()
        })
        .sum()
    };
    let floor = |a: &[u8], b: &[u8]| loss(a, b, 20..110, 186..228);
    assert!(floor(&clear, &smoke) > floor(&early_clear, &early_smoke) + 10000);
    assert_eq!(floor(&clear, &bypass), 0);
    assert!(floor(&clear, &smoke) > floor(&clear, &right) + 10000);
    assert!(
        loss(&clear, &right, 146..236, 186..228) > loss(&clear, &smoke, 146..236, 186..228) + 10000
    );

    // The second grid occupies a different Z slab from the campfire. Both
    // smoke and solid occlusion are enabled. Sample inside each sphere.
    let near = [-0.7, 0.65, 0.2];
    let (_, lit) = sample("models-clear", 0., near, None);
    let (_, shaded) = sample("models-smoke", 3.5, near, None);
    let (_, beyond) = sample("models-beyond", 3.5, [-2.7, 0.65, 0.2], None);
    let model = |b: &[u8]| loss(&lit, b, 69..81, 148..168);
    if std::env::var_os("CELL_LIGHT_QA").is_some() {
        eprintln!(
            "floor early={} grown={} bypass={} moved={} model left={} right={} beyond={}",
            floor(&early_clear, &early_smoke),
            floor(&clear, &smoke),
            floor(&clear, &bypass),
            floor(&clear, &right),
            model(&shaded),
            loss(&lit, &shaded, 175..187, 148..168),
            model(&beyond)
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
    assert!(model(&shaded) > 2000);
    assert!(model(&beyond) < 500);
    assert!(loss(&lit, &shaded, 175..187, 148..168) < 500);
}

fn smoke_only_scene(systems: usize, camera_position: [f64; 3]) -> SceneResourceSnapshot {
    let mut source = fixture(false, false).snapshot;
    let mut ids = SystemIdGenerator;
    let scene = &mut source.scene;
    let id = scene.create_entity(&mut ids, None, "Camera").unwrap();
    scene
        .set_transform(
            id,
            SceneTransform {
                translation: camera_position,
                ..Default::default()
            },
        )
        .unwrap();
    let camera = scene
        .add_component(
            &mut ids,
            id,
            SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    scene.set_main_camera(Some(camera)).unwrap();
    source.projection =
        project_static_scene(scene, &source.resources, Default::default(), &|| false).unwrap();
    let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
    for _ in 0..systems {
        ops::add_system(effect, ops::SystemTemplate::FireSimulation).unwrap();
    }
    source
}

/// No opaque receivers or authored lights. Pair each lit image with a matching
/// reference to cancel direct flame emission, camera extinction and sky light.
#[test]
#[ignore = "requires sparse fire GPU and volume readback"]
fn fire_scattering_lights_cold_smoke_and_shadows_the_far_side() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut sample = |name: &str, enabled: bool, shadow: f32, half: bool, x: f32| {
        let mut source = smoke_only_scene(2, [10., 1.1, 3.15]);
        let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
        let mut fires = effect.systems.iter_mut().filter_map(EffectSystem::fire_mut);
        let lamp = fires.next().unwrap();
        lamp.lighting.illuminate_scene = enabled;
        lamp.lighting.intensity = 18.;
        lamp.flame.brightness = 3.5;
        lamp.smoke.density = 0.;
        lamp.smoke.shadow_density = 0.;
        let FireObjectKind::Emitter(e) = &mut lamp.objects[0].kind else {
            unreachable!()
        };
        e.position = [x, 0.27, -0.55];
        let plume = fires.next().unwrap();
        plume.lighting.illuminate_scene = false;
        plume.flame.brightness = 0.;
        plume.smoke.color = [0.52; 3];
        plume.smoke.density = 1.2;
        plume.smoke.shadow_density = shadow;
        plume.motion.buoyancy = 0.;
        plume.motion.smoke_weight = 0.;
        plume.rendering.half_resolution = half;
        let FireObjectKind::Emitter(e) = &mut plume.objects[0].kind else {
            unreachable!()
        };
        e.position = [0., 0.75, 0.];
        e.velocity = Some(FireVelocity {
            speed: 0.75,
            ..Default::default()
        });
        e.shape = FireShape::Sphere;
        e.radius = 0.75;
        e.emission = FireEmission {
            smoke: 2.,
            ..Default::default()
        };
        let (_, pixels, stats) = fire_model_frames(&ctx, &mut ui, image, source);
        assert_eq!(stats.shadow_draw_calls, 0);
        if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
            std::fs::write(
                std::path::Path::new(&path).join(format!("{name}.rgba")),
                &pixels,
            )
            .unwrap();
        }
        pixels
    };
    let off = sample("off-clear", false, 0., true, -1.42);
    let clear = sample("lit-clear", true, 0., true, -1.42);
    let dark = sample("off-smoke", false, 5., true, -1.42);
    let lit = sample("lit-smoke", true, 5., true, -1.42);
    let full_dark = sample("off-full", false, 5., false, -1.42);
    let full = sample("lit-full", true, 5., false, -1.42);
    let right_dark = sample("off-right", false, 5., false, 1.42);
    let right = sample("lit-right", true, 5., false, 1.42);
    let gain = |a: &[u8], b: &[u8], start: usize, c: usize| -> i32 {
        (110..150)
            .flat_map(|y| (start..start + 28).map(move |x| (y * 256 + x) * 4 + c))
            .map(|p| i32::from(a[p]) - i32::from(b[p]))
            .sum()
    };
    let gains = |a: &[u8], b: &[u8]| [gain(a, b, 80, 0), gain(a, b, 148, 0), gain(a, b, 80, 2)];
    let open = gains(&clear, &off);
    let shaded = gains(&lit, &dark);
    let full_gain = gains(&full, &full_dark);
    let moved = gains(&right, &right_dark);
    eprintln!(
        "scatter [left red,right red,left blue] clear={open:?} shaded={shaded:?} full={full_gain:?} moved={moved:?}"
    );
    assert!(pollster::block_on(scope.pop()).is_none());
    assert!(open[0] > open[1] && open[1] > 1000);
    assert!(shaded[0] > 1000 && shaded[0] > shaded[2]);
    assert!(shaded[1] < open[1] && shaded[0] < open[0]);
    // The farther path must lose a larger fraction of incident energy.
    assert!(i64::from(shaded[1]) * i64::from(open[0]) < i64::from(shaded[0]) * i64::from(open[1]));
    assert!((full_gain[0] - shaded[0]).abs() < shaded[0] / 4);
    assert!(moved[1] > moved[0] + 1000);
}

/// A non-shadow-casting receiver, two independent intervening plumes, and a
/// fire. The camera sees them side by side, so the foreground plumes cannot
/// darken the receiver by alpha blending. Only the first plume's albedo is
/// varied for the indirect-light contrast.
#[test]
#[ignore = "requires sparse fire GPU and volume readback"]
fn fire_scattering_across_layers_transmits_and_bounces_light() {
    let ctx = fire_test_context();
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut sample =
        |name: &str, shadows: [f32; 2], reflectance: f32, beyond: bool, reverse: bool| {
            let mut source = smoke_only_scene(4, [9.72, 1.1, 3.55]);
            let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
            let mut fires = effect.systems.iter_mut().filter_map(EffectSystem::fire_mut);
            let lamp = fires.next().unwrap();
            lamp.lighting.intensity = 20.;
            lamp.flame.brightness = 16.;
            lamp.smoke.density = 0.;
            lamp.smoke.shadow_density = 0.;
            let FireObjectKind::Emitter(e) = &mut lamp.objects[0].kind else {
                unreachable!()
            };
            e.position = [-1.44, 0.35, 0.];
            e.radius = 0.50;
            for (plume, (x, radius, shadow, albedo)) in fires.zip([
                (0.85, 0.52, 0., 0.76),
                (
                    if beyond { 2.3 } else { -0.72 },
                    0.31,
                    shadows[0],
                    reflectance,
                ),
                (if beyond { 3.1 } else { -0.06 }, 0.31, shadows[1], 0.72),
            ]) {
                plume.lighting.illuminate_scene = false;
                plume.flame.brightness = 0.;
                plume.smoke.color = [albedo; 3];
                plume.smoke.density = 2.;
                plume.smoke.shadow_density = shadow;
                plume.motion.buoyancy = 0.;
                plume.motion.smoke_weight = 0.;
                let FireObjectKind::Emitter(e) = &mut plume.objects[0].kind else {
                    unreachable!()
                };
                e.position = [x, 0.75, 0.];
                e.shape = FireShape::Sphere;
                e.radius = radius;
                e.emission = FireEmission {
                    smoke: 3.,
                    ..Default::default()
                };
            }
            if reverse {
                effect.systems.reverse();
            }
            let (_, pixels, stats) = fire_model_frames(&ctx, &mut ui, image, source);
            assert_eq!(stats.shadow_draw_calls, 0);
            assert_eq!(stats.smoke_shadow_volumes, 0);
            if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
                std::fs::write(
                    std::path::Path::new(&path).join(format!("{name}.rgba")),
                    &pixels,
                )
                .unwrap();
            }
            let red = (138..164)
                .flat_map(|y| (174..198).map(move |x| (y * 256 + x) * 4))
                .map(|p| u32::from(pixels[p]))
                .sum::<u32>();
            eprintln!("{name}: {red}");
            red
        };
    let clear = sample("layers-clear", [0., 0.], 0.9, false, false);
    let one = sample("layers-one", [1.3, 0.], 0.9, false, false);
    let two = sample("layers-two", [1.3, 1.3], 0.9, false, false);
    let black = sample("layers-black", [1.3, 1.3], 0., false, false);
    let beyond = sample("layers-beyond", [1.3, 1.3], 0.9, true, false);
    let reverse = sample("layers-reverse", [1.3, 1.3], 0.9, false, true);
    assert!(clear > one + 1000 && one > two + 500);
    assert!(two > black + 100);
    assert!(beyond > one + 1000);
    assert!(reverse.abs_diff(two) < 200);
}

/// A transparent shadow-only layer in front of a visible plume must attenuate
/// the key light even without any fire-light batches or opaque receivers.
#[test]
#[ignore = "requires sparse fire GPU and volume readback"]
fn fire_scattering_directional_shadow_without_fire_lights() {
    let ctx = fire_test_context();
    let mut ui = render::UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let image = ExternalImageId::new();
    let mut sample = |z: f32, shadow: f32| {
        let mut source = smoke_only_scene(2, [10., 1.1, 3.15]);
        let mut ids = SystemIdGenerator;
        let scene = &mut source.scene;
        let id = scene.create_entity(&mut ids, None, "Sun").unwrap();
        scene
            .add_component(
                &mut ids,
                id,
                SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
                    color_linear: [1.; 3],
                    illuminance_lux: 18.,
                }),
            )
            .unwrap();
        source.projection =
            project_static_scene(scene, &source.resources, Default::default(), &|| false).unwrap();
        let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
        let fires = effect.systems.iter_mut().filter_map(EffectSystem::fire_mut);
        for (plume, (depth, density, extinction)) in fires.zip([(z, 0., shadow), (0., 1.5, 0.)]) {
            plume.lighting.illuminate_scene = false;
            plume.flame.brightness = 0.;
            plume.smoke.color = [0.75; 3];
            plume.smoke.density = density;
            plume.smoke.shadow_density = extinction;
            plume.motion.buoyancy = 0.;
            plume.motion.smoke_weight = 0.;
            let FireObjectKind::Emitter(e) = &mut plume.objects[0].kind else {
                unreachable!()
            };
            e.position = [0., 0.75, depth];
            e.shape = FireShape::Sphere;
            e.radius = 0.5;
            e.emission = FireEmission {
                smoke: 3.,
                ..Default::default()
            };
        }
        let (_, pixels, stats) = fire_model_frames(&ctx, &mut ui, image, source);
        assert_eq!(stats.point_shadow_lights, 0);
        (138..164)
            .flat_map(|y| (116..140).map(move |x| (y * 256 + x) * 4))
            .map(|p| u32::from(pixels[p]))
            .sum::<u32>()
    };
    let open = sample(1.2, 0.);
    let occluded = sample(1.2, 4.);
    let behind = sample(-1.2, 4.);
    eprintln!("directional: {open} {occluded} {behind}");
    assert!(open > occluded + 1000);
    assert!(behind.abs_diff(open) < 200);
}

/// The fixed seed (3), camera and cold receiver match the existing cross-layer
/// test. The side wall never projects into x=174..198, y=138..164, including
/// after the small camera pan. No floor or mesh in this scene receives shadows.
fn smoke_probe_source(flame: bool) -> SceneResourceSnapshot {
    let mut source = smoke_only_scene(if flame { 2 } else { 1 }, [9.72, 1.1, 3.55]);
    let effect = Arc::make_mut(source.effects.values_mut().next().unwrap());
    let mut fires = effect.systems.iter_mut().filter_map(EffectSystem::fire_mut);
    if flame {
        let key = fires.next().unwrap();
        key.lighting.intensity = 20.;
        key.flame.brightness = 16.;
        key.flame.color = [1., 0., 0.];
        key.smoke.density = 0.;
        key.smoke.shadow_density = 0.;
        let FireObjectKind::Emitter(e) = &mut key.objects[0].kind else {
            unreachable!()
        };
        e.position = [-1.44, 0.35, 0.];
        e.radius = 0.5;
    }
    let plume = fires.next().unwrap();
    plume.lighting.illuminate_scene = false;
    plume.flame.brightness = 0.;
    plume.smoke.color = [0.76; 3];
    plume.smoke.density = 2.;
    plume.smoke.shadow_density = 0.;
    plume.motion.buoyancy = 0.;
    plume.motion.smoke_weight = 0.;
    let FireObjectKind::Emitter(e) = &mut plume.objects[0].kind else {
        unreachable!()
    };
    e.position = [0.85, 0.75, 0.];
    e.shape = FireShape::Sphere;
    e.radius = 0.52;
    e.emission = FireEmission {
        smoke: 3.,
        ..Default::default()
    };
    source
}

fn smoke_pose(translation: [f64; 3], yaw_degrees: f64) -> SceneTransform {
    let half = yaw_degrees.to_radians() / 2.;
    SceneTransform {
        translation,
        rotation: [0., half.sin(), 0., half.cos()],
        ..Default::default()
    }
}

fn smoke_fixture_entity(
    source: &mut SceneResourceSnapshot,
    name: &str,
    pose: SceneTransform,
    kind: SceneComponentKind,
) -> ProjectedEntityId {
    let mut ids = SystemIdGenerator;
    let scene = &mut source.scene;
    let entity = scene.create_entity(&mut ids, None, name).unwrap();
    scene.set_transform(entity, pose).unwrap();
    scene.add_component(&mut ids, entity, kind).unwrap();
    ProjectedEntityId::Author(entity)
}

fn smoke_screen(source: &mut SceneResourceSnapshot, cast_shadows: bool) -> ProjectedEntityId {
    use cell_3d::parametric::{CubeMesh, ParametricSurface};
    smoke_fixture_entity(
        source,
        "Baffle",
        smoke_pose([9.7, 0.9, 0.], 0.),
        SceneComponentKind::CubeMesh(CubeMesh {
            length: 0.12,
            width: 1.8,
            height: 2.2,
            surface: ParametricSurface {
                cast_shadows,
                receive_shadows: false,
                material: None,
            },
            ..Default::default()
        }),
    )
}

struct SmokeProbe {
    host: RenderFixture,
    view: SceneExecutionView,
    image: ExternalImageId,
    ui: render::UiMeshRenderer,
}

fn smoke_patch(pixels: &[u8], left: usize, top: usize) -> [u32; 3] {
    std::array::from_fn(|c| {
        (top..top + 26)
            .flat_map(|y| (left..left + 24).map(move |x| 4 * (y * 256 + x) + c))
            .map(|p| u32::from(pixels[p]))
            .sum()
    })
}

impl SmokeProbe {
    fn new(ctx: &render::RenderContext, mut source: SceneResourceSnapshot) -> Self {
        source.projection = project_static_scene(
            &source.scene,
            &source.resources,
            Default::default(),
            &|| false,
        )
        .unwrap();
        source.resources.generated = source.projection.generated.clone();
        source
            .prepared
            .prepare_generated(&source.projection)
            .unwrap();
        let mut host = RenderFixture::new(Arc::new(source), Default::default());
        host.runtime().advance(0.6).unwrap();
        host.runtime().pause();
        Self {
            host,
            view: SceneExecutionView::default(),
            image: ExternalImageId::new(),
            ui: render::UiMeshRenderer::new_with_format(ctx, wgpu::TextureFormat::Rgba8UnormSrgb),
        }
    }

    fn active(&mut self, entity: ProjectedEntityId, enabled: bool) {
        self.host.runtime().set_active(entity, enabled).unwrap();
    }
    fn pose(&mut self, entity: ProjectedEntityId, pose: SceneTransform) {
        self.host.runtime().set_transform(entity, pose).unwrap();
    }

    /// Measured wall time includes streaming, simulation catch-up and readback.
    /// Only the first image advances the solver to fixed step 36.
    fn read(&mut self, ctx: &render::RenderContext, tag: &str) -> Vec<u8> {
        let started = std::time::Instant::now();
        let sample = self.host.sample();
        for attempt in 1..=80 {
            let (pixels, _) = host_frame(
                ctx,
                self.ui.external_images_mut(),
                &mut self.view,
                &self.host,
                self.image,
                256,
                Default::default(),
            )
            .unwrap();
            self.view.world_view_presented();
            if let Some(pixels) = pixels
                && self.view.complete_frame_ready(
                    &self.host,
                    Rect::from_min_max(Vec2::ZERO, Vec2::splat(256.)),
                )
            {
                assert_eq!(self.host.sample(), sample);
                assert_eq!(pixels.len(), 4 * 256 * 256);
                let stats = self.view.last_encoded_stats().unwrap();
                let record = format!(
                    "{tag} seed=3 seconds=0.6 host_frames={attempt} wall_ms={:.3} rgb_sum={:?} shadow_draws={} shadow_bytes={}",
                    started.elapsed().as_secs_f64() * 1000.,
                    smoke_patch(&pixels, 174, 138),
                    stats.shadow_draw_calls,
                    stats.shadow_bytes
                );
                eprintln!("{record}");
                if let Some(path) = std::env::var_os("CELL_LIGHT_QA") {
                    let folder = std::path::Path::new(&path);
                    std::fs::write(folder.join(format!("{tag}.rgba")), &pixels).unwrap();
                    std::fs::write(folder.join(format!("{tag}.txt")), record).unwrap();
                }
                return pixels;
            }
        }
        panic!("paused smoke probe {tag} did not settle");
    }

    fn rgb(&mut self, ctx: &render::RenderContext, tag: &str) -> [u32; 3] {
        smoke_patch(&self.read(ctx, tag), 174, 138)
    }
}

#[test]
#[ignore = "requires sparse fire GPU, directional and six-face shadows"]
fn fire_scattering_baffle_casts_into_smoke_without_receiving_surfaces() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut source = smoke_probe_source(true);
    let wall = smoke_screen(&mut source, true);
    let inert = smoke_screen(&mut source, false);
    let camera = ProjectedEntityId::Author(
        source.scene.components[&source.scene.main_camera.unwrap()].entity,
    );
    smoke_fixture_entity(
        &mut source,
        "Blue fill from +X",
        smoke_pose([0.; 3], 90.),
        SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
            color_linear: [0., 0., 1.],
            illuminance_lux: 8.,
        }),
    );
    let mut probe = SmokeProbe::new(&ctx, source);
    probe.active(wall, false);
    probe.active(inert, false);
    let time = probe.host.sample();
    let clear = probe.read(&ctx, "01-open");
    let open = smoke_patch(&clear, 174, 138);
    probe.active(inert, true);
    let no_cast = probe.rgb(&ctx, "01-cast-off");
    assert_eq!(
        probe.view.last_encoded_stats().unwrap().shadow_draw_calls,
        0
    );
    probe.active(inert, false);
    probe.active(wall, true);
    let blocked = probe.read(&ctx, "01-block-fire");
    let dark = smoke_patch(&blocked, 174, 138);
    let stats = probe.view.last_encoded_stats().unwrap();
    assert_eq!(stats.point_shadow_lights, 1);
    assert!(stats.point_shadow_resolution > 0 && stats.shadow_draw_calls >= 7);
    let request = probe.view.resolved_plan().unwrap().requested;
    probe.view.test_display_override = Some(cell_3d::display::DisplayRequest {
        shadows: false,
        ..request
    });
    let off = probe.rgb(&ctx, "01-shadows-off");
    assert_eq!(
        probe.view.last_encoded_stats().unwrap().shadow_draw_calls,
        0
    );
    probe.view.test_display_override = None;
    probe.pose(wall, smoke_pose([7., 0.9, 0.], 0.));
    let behind_light = probe.rgb(&ctx, "01-behind-flame");
    probe.pose(wall, smoke_pose([9.7, 0.9, 2.], 0.));
    let outside = probe.rgb(&ctx, "01-off-axis");
    // This position lies beyond the smoke from the flame, and between
    // the smoke and the blue directional light. Only blue should dim.
    probe.pose(wall, smoke_pose([12.4, 0.9, 0.], 0.));
    let behind_smoke = probe.rgb(&ctx, "01-block-sun");
    probe.pose(wall, smoke_pose([9.7, 0.9, 0.], 0.));
    probe.pose(camera, smoke_pose([9.82, 1.1, 3.55], 0.));
    let panned_dark = probe.rgb(&ctx, "01-panned-blocked");
    probe.active(wall, false);
    let panned_open = probe.rgb(&ctx, "01-panned-open");
    assert_eq!(probe.host.sample(), time);
    assert!(pollster::block_on(scope.pop()).is_none());
    for lit in [open, no_cast, off, behind_light, outside, behind_smoke] {
        assert!(lit[0] > dark[0] + 1000, "flame light {lit:?} vs {dark:?}");
    }
    assert!(panned_open[0] > panned_dark[0] + 1000);
    assert!(
        dark[2] > behind_smoke[2] + 1000,
        "blue fill vanished or leaked"
    );
    // The key's own visible emission is left of the moving screen.
    let flame = smoke_patch(&clear, 45, 151)[0];
    assert!(flame > 50 * 24 * 26);
    assert!(smoke_patch(&blocked, 45, 151)[0].abs_diff(flame) < flame / 20);
}

/// Yaw a scene spot about +Y, taking local -Z as the beam direction,
/// on the same frozen plume as an independently animated finite red point.
/// A zero-energy authored light prevents automatic fallback to studio lights
/// while the actual test lamps are removed.
#[test]
#[ignore = "requires sparse fire GPU, scene lights and volume readback"]
fn fire_scattering_scene_point_and_spot_follow_range_cone_and_window() {
    use cell_3d::display::{DisplayRequest, LightingSource};
    use cell_3d::light::{PointLight, SpotLight};
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut source = smoke_probe_source(false);
    let left = smoke_screen(&mut source, true);
    let right = smoke_screen(&mut source, true);
    let near = smoke_pose([12.05, 0.75, 0.], 0.);
    let point = smoke_fixture_entity(
        &mut source,
        "Red point",
        near,
        SceneComponentKind::PointLight(PointLight {
            color_linear: [1., 0., 0.],
            intensity_candela: 18.,
            range_meters: Some(4.),
        }),
    );
    let spot_position = [8.55, 0.75, 0.];
    let spot = smoke_fixture_entity(
        &mut source,
        "Blue spot",
        smoke_pose(spot_position, -90.),
        SceneComponentKind::SpotLight(SpotLight {
            color_linear: [0., 0., 1.],
            intensity_candela: 70.,
            range_meters: Some(6.),
            inner_cone_angle_rad: 8_f64.to_radians(),
            outer_cone_angle_rad: 15_f64.to_radians(),
        }),
    );
    smoke_fixture_entity(
        &mut source,
        "Zero energy",
        near,
        SceneComponentKind::PointLight(PointLight {
            color_linear: [0., 1., 0.],
            intensity_candela: 0.,
            range_meters: None,
        }),
    );
    let mut probe = SmokeProbe::new(&ctx, source);
    for entity in [point, spot, left, right] {
        probe.active(entity, false);
    }
    let time = probe.host.sample();
    let zero = probe.rgb(&ctx, "03-zero");
    let request = probe.view.resolved_plan().unwrap().requested;
    assert_eq!(request.lighting, LightingSource::Scene);
    probe.active(point, true);
    let red = probe.rgb(&ctx, "03-near");
    probe.pose(point, smoke_pose([13.55, 0.75, 0.], 0.));
    let far = probe.rgb(&ctx, "03-far");
    probe.pose(point, smoke_pose([16., 0.75, 0.], 0.));
    let beyond = probe.rgb(&ctx, "03-out-of-range");
    probe.active(point, false);
    probe.active(spot, true);
    let blue = probe.rgb(&ctx, "03-spot");
    probe.pose(spot, smoke_pose(spot_position, 0.));
    let turned = probe.rgb(&ctx, "03-spot-turned");
    probe.pose(spot, smoke_pose(spot_position, -90.));
    probe.pose(point, near);
    probe.active(point, true);
    let both = probe.rgb(&ctx, "03-mixed");
    probe.view.test_display_override = Some(DisplayRequest {
        lighting: LightingSource::None,
        ..request
    });
    let disabled = probe.rgb(&ctx, "03-direct-off");
    probe.view.test_display_override = None;
    probe.active(left, true);
    let blocked = probe.rgb(&ctx, "03-closed");
    let draws = probe.view.last_encoded_stats().unwrap().shadow_draw_calls;
    // Each screen is 1.8 m wide along Z. Leave a 0.20 m vertical slit
    // halfway to the smoke, then slide the whole frame off the beam.
    probe.pose(left, smoke_pose([9.7, 0.9, -1.], 0.));
    probe.pose(right, smoke_pose([9.7, 0.9, 1.], 0.));
    probe.active(right, true);
    let slit = probe.rgb(&ctx, "03-slit");
    probe.pose(left, smoke_pose([9.7, 0.9, -2.], 0.));
    probe.pose(right, smoke_pose([9.7, 0.9, 2.], 0.));
    let open = probe.rgb(&ctx, "03-window-open");
    probe.active(spot, false);
    probe.active(point, false);
    let removed = probe.rgb(&ctx, "03-removed");
    probe.view.test_display_override = Some(DisplayRequest {
        lighting: LightingSource::StudioLights,
        shadows: false,
        ..request
    });
    let studio = probe.rgb(&ctx, "03-studio");
    assert!(pollster::block_on(scope.pop()).is_none());
    assert_eq!(time, probe.host.sample());
    assert!(
        red[0] > far[0] + 1000 && far[0] > beyond[0] + 500,
        "point near={red:?} far={far:?} beyond={beyond:?}"
    );
    assert!(
        blue[2] > turned[2] + 1000,
        "spot on={blue:?} turned={turned:?}"
    );
    assert!(
        both[0] > blue[0] + 1000 && both[2] > red[2] + 1000,
        "mixed={both:?}"
    );
    assert!(draws >= 6 && both[2] > blocked[2] + 1000);
    assert!(
        blocked[0] > zero[0] + 1000,
        "occluder incorrectly killed red fill"
    );
    assert!(
        slit[2] > blocked[2] + 500 && open[2] > slit[2] + 500,
        "window closed={blocked:?} slit={slit:?} open={open:?}"
    );
    assert!(studio[1] > zero[1] + 500);
    for dark in [beyond, turned, disabled, removed] {
        assert!(
            dark.into_iter().zip(zero).all(|(a, b)| a.abs_diff(b) < 500),
            "residual light {dark:?} vs zero {zero:?}"
        );
    }
}

/// A lit smoke-only receiver, one admitted fire and one unbounded scene
/// point. Alternating which ray is blocked detects swapped shadow slots.
#[test]
#[ignore = "requires sparse fire GPU and mixed light readback"]
fn fire_scattering_scene_point_keeps_its_identity_beside_fire() {
    let ctx = fire_test_context();
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut source = smoke_probe_source(true);
    use cell_3d::parametric::{CubeMesh, ParametricSurface};
    let mut ids = SystemIdGenerator;
    let prefab = version();
    let mut document = PrefabDocument::new(prefab.asset, "Baffle");
    document
        .scene
        .add_component(
            &mut ids,
            document.root,
            SceneComponentKind::CubeMesh(CubeMesh {
                length: 0.12,
                width: 1.8,
                height: 2.2,
                surface: ParametricSurface {
                    receive_shadows: false,
                    ..Default::default()
                },
                ..Default::default()
            }),
        )
        .unwrap();
    source.current_versions.insert(prefab.asset, prefab);
    source.resources.prefabs.insert(
        prefab.asset,
        Arc::new(Versioned {
            version: prefab,
            document,
        }),
    );
    let instance = source
        .scene
        .instantiate_prefab(&mut ids, None, prefab.asset, "Moving baffle")
        .unwrap();
    source
        .scene
        .set_transform(instance, smoke_pose([9.7, 0.9, 0.], 0.))
        .unwrap();
    let wall = ProjectedEntityId::Author(instance);
    let lamp = smoke_fixture_entity(
        &mut source,
        "Blue point",
        smoke_pose([13.3, 0.75, 0.], 0.),
        SceneComponentKind::PointLight(cell_3d::light::PointLight {
            color_linear: [0., 0., 1.],
            intensity_candela: 65.,
            range_meters: None,
        }),
    );
    let mut probe = SmokeProbe::new(&ctx, source);
    probe.active(wall, false);
    let both = probe.rgb(&ctx, "03-fire-and-point");
    probe.active(wall, true);
    let point = probe.rgb(&ctx, "03-hide-fire");
    probe.pose(wall, smoke_pose([12.2, 0.9, 0.], 0.));
    let fire = probe.rgb(&ctx, "03-hide-point");
    // The beam to [10.85, 0.75, 0] crosses the -X/-Z cube-face boundary.
    // Reposition only the runtime Prefab instance; no new simulation tick.
    probe.pose(wall, smoke_pose([12.2, 0.9, 1.35], 0.));
    for (z, tag) in [(2.15, "x"), (2.45, "seam"), (2.75, "z")] {
        probe.pose(lamp, smoke_pose([13.3, 0.75, z], 0.));
        probe.active(wall, true);
        let blocked = probe.rgb(&ctx, &format!("03-prefab-{tag}-blocked"));
        probe.active(wall, false);
        let open = probe.rgb(&ctx, &format!("03-prefab-{tag}-open"));
        assert!(
            open[2] > blocked[2] + 1000,
            "face {tag} open={open:?} blocked={blocked:?}"
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
    assert!(both[0] > point[0] + 1000 && fire[0] > point[0] + 1000);
    assert!(both[2] > fire[2] + 1000 && point[2] > fire[2] + 1000);
}
