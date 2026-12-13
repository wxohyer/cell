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
            timeout: Some(std::time::Duration::from_secs(20)),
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
