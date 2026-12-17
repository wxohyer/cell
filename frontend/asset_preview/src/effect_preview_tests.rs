//! 特效预览 CPU 准备与包围盒测试；GPU 使用独立显式验收夹具。
use super::*;

#[test]
fn fire_author_preview_does_not_require_a_raw_resource_snapshot() {
    let snapshot = fixture();
    let version = crate::effect_author_inspector::EffectAuthorVersion {
        project: snapshot.project,
        project_revision: snapshot.project_revision,
        asset: snapshot.root.asset,
        author_revision: 1,
    };
    let AssetData::Effect(mut effect) = AssetDocument::decode(include_bytes!(
        "../../../three_d/src/effects/fixtures/campfire.fx"
    ))
    .unwrap()
    .data
    else {
        panic!("营火样本属于 Effect");
    };
    let mut preview = EffectPreview::default();
    preview.set_builtin_author(version, &effect).unwrap();
    assert!(preview.is_ready());
    assert!(preview.source.is_none());
    effect.systems[0].fire_mut().unwrap().motion.buoyancy = 7.5;
    preview.set_author_candidate(version, 2, &effect).unwrap();
    assert!(preview.fire.is_active());
    assert!(preview.source.is_none());
}
use cell_3d::projection::ResourceVersion;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde_json::json;
use std::collections::BTreeMap;

pub(crate) fn fixture() -> Arc<AssetResourceSnapshot> {
    let mut ids = SystemIdGenerator;
    let root = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let texture_version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let bytes: Arc<[u8]> = Arc::from([255_u8; 4]);
    let blob = db::BlobId::for_bytes(&bytes);
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob,
            len: 4,
        }],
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
        "name":"Narrow UV window","profile":"teaching_v1","tick_rate":120,"duration_ticks":960,
        "play_mode":"periodic","seed":9,
        "resources":[{"id":"white","kind":"texture","source":{"asset":texture_version.asset,"revision":texture_version.revision}}],
        "anchors":[{"id":"origin","preview_transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]}}],
        "paths":[],"systems":[],"surfaces":[{
            "id":"uv","anchor":"origin","transform":{"translation":[1,2,3],"rotation":[0,0,0,1],"scale":[1,1,1]},
            "window":[137,138],"geometry":{"kind":"quad","size":[2,6]},
            "output":{"texture":"white","blend":"alpha","intensity":1,
                "uv":{"scale":[1,1],"offset":[0,0],"rotation_degrees":0,"scroll_per_second":[0,1],"rotation_speed_degrees":0,"address":"repeat"}},
            "color_over_phase":[{"u":0,"value":[1,1,1,1]},{"u":1,"value":[1,1,1,1]}],
            "scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}]
        }]
    })).unwrap();
    effect.compile().unwrap();
    Arc::new(AssetResourceSnapshot {
        project: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(3),
        root,
        kind: scene_editor::effect_asset_kind(),
        effects: BTreeMap::from([(root, Arc::new(effect))]),
        model_animations: Default::default(),
        models: Default::default(),
        materials: Default::default(),
        textures: BTreeMap::from([(texture_version, Arc::new(texture))]),
        blocks: BTreeMap::from([(blob, bytes)]),
        current_versions: BTreeMap::from([
            (root.asset, root),
            (texture_version.asset, texture_version),
        ]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
    })
}

#[test]
fn uv_only_one_tick_window_still_has_complete_fit_bounds() {
    let mut preview = EffectPreview::default();
    let metadata = preview.set_source(fixture()).unwrap();
    assert_eq!(metadata, (8., true));
    let bounds = preview
        .bounds
        .expect("a narrow UV-only effect must not fit the default empty scene");
    assert_eq!(bounds.min, [0., -1., 3.]);
    assert_eq!(bounds.max, [2., 5., 3.]);
    preview
        .sample(TimeSample::from_ticks(0., 0).unwrap())
        .unwrap();
    assert!(
        preview.frame.surfaces.is_empty(),
        "window begins at tick137, not at preview start"
    );
    preview
        .sample(TimeSample::from_ticks(137.5, 0).unwrap())
        .unwrap();
    assert_eq!(preview.frame.surfaces.len(), 1);
    assert_eq!(
        preview.bounds,
        Some(bounds),
        "current empty/nonempty state must not change fit bounds"
    );
    preview
        .sample(TimeSample::from_ticks(138., 0).unwrap())
        .unwrap();
    assert!(preview.frame.surfaces.is_empty());
}

#[test]
fn repeated_sample_and_source_reuse_preserve_identical_uv_state() {
    let source = fixture();
    let mut preview = EffectPreview::default();
    preview.set_source(source.clone()).unwrap();
    let sample = TimeSample::from_ticks(137.25, 4).unwrap();
    preview.sample(sample).unwrap();
    let expected = preview.frame.clone();
    for _ in 0..6 {
        preview.set_source(source.clone()).unwrap();
        preview.sample(sample).unwrap();
        assert_eq!(preview.frame, expected);
    }
    preview
        .sample(TimeSample::from_ticks(0., 5).unwrap())
        .unwrap();
    assert!(preview.frame.surfaces.is_empty());
    preview
        .sample(TimeSample::from_ticks(137.25, 6).unwrap())
        .unwrap();
    assert_eq!(
        preview.frame, expected,
        "seek request identity must not alter UV phase"
    );
}

#[test]
fn clearing_preview_resources_drops_sampled_output_and_ready_state() {
    let mut preview = EffectPreview::default();
    preview.set_source(fixture()).unwrap();
    preview
        .sample(TimeSample::from_ticks(137.5, 0).unwrap())
        .unwrap();
    assert!(preview.is_ready());
    assert_eq!(preview.frame.surfaces.len(), 1);
    preview.clear_resources();
    assert!(!preview.is_ready());
    assert!(preview.frame.surfaces.is_empty());
    assert!(preview.resources.textures.is_empty());
    assert!(
        preview
            .sample(TimeSample::from_ticks(137.5, 0).unwrap())
            .is_err()
    );
}

#[test]
fn author_and_draft_effect_overlay_preserve_saved_source_and_reject_changed_resource_closure() {
    let source = fixture();
    let saved = source.effects[&source.root].as_ref().clone();
    let version = crate::effect_author_inspector::EffectAuthorVersion {
        project: source.project,
        asset: source.root.asset,
        project_revision: source.project_revision,
        author_revision: 8,
    };
    let mut preview = EffectPreview::default();
    preview.set_source(source.clone()).unwrap();
    let mut candidate = saved.clone();
    candidate.seed += 1;
    candidate.surfaces[0].output.intensity = 3.;
    preview
        .set_author_candidate(version, 1, &candidate)
        .unwrap();
    preview
        .sample(TimeSample::from_ticks(137.5, 0).unwrap())
        .unwrap();
    assert_eq!(preview.frame.surfaces[0].output.intensity, 3.);
    assert_eq!(source.effects[&source.root].as_ref(), &saved);
    preview.set_source(source.clone()).unwrap();
    assert_eq!(
        preview.program.as_ref().unwrap().asset(),
        &candidate,
        "same saved snapshot must not overwrite the qualified author overlay"
    );
    let mut changed_reference = candidate.clone();
    changed_reference.resources[0].source = EffectResourceSource::Asset(AssetRef {
        asset: SystemIdGenerator.generate(),
        revision: None,
    });
    assert!(
        preview
            .set_author_candidate(version, 2, &changed_reference)
            .is_err()
    );
    assert_eq!(preview.program.as_ref().unwrap().asset(), &candidate);
    let mut stale = version;
    stale.author_revision += 1;
    stale.project_revision = cell_project::ProjectRevision::new(99);
    assert!(preview.set_author_candidate(stale, 2, &candidate).is_err());
    preview.set_author_candidate(version, 3, &saved).unwrap();
    assert_eq!(
        preview.program.as_ref().unwrap().asset(),
        &saved,
        "Cancel restores the author candidate without a write"
    );
}

#[test]
fn unchanged_effect_sample_reuses_frame_but_complete_time_and_source_changes_evaluate() {
    let source = fixture();
    let mut preview = EffectPreview::default();
    preview.set_source(source.clone()).unwrap();
    let time = TimeSample::from_ticks(137.25, 4).unwrap();
    preview.sample(time).unwrap();
    let expected = preview.frame.clone();
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        preview.set_source(source.clone()).unwrap();
        preview.sample(time).unwrap();
    }
    eprintln!(
        "effect stable 1000 samples: {:?}, evaluations={}",
        start.elapsed(),
        preview.sample_evaluations
    );
    assert_eq!(
        preview.sample_evaluations, 1,
        "stable sync must not evaluate the identical program/time again"
    );
    assert_eq!(preview.frame, expected);
    preview
        .sample(TimeSample::from_ticks(137.25, 5).unwrap())
        .unwrap();
    preview
        .sample(TimeSample::from_ticks(137.5, 5).unwrap())
        .unwrap();
    preview
        .sample(TimeSample::from_ticks(138.5, 5).unwrap())
        .unwrap();
    assert_eq!(preview.sample_evaluations, 4);
    let saved = source.effects[&source.root].as_ref().clone();
    let version = crate::effect_author_inspector::EffectAuthorVersion {
        project: source.project,
        asset: source.root.asset,
        project_revision: source.project_revision,
        author_revision: 8,
    };
    preview.set_author_candidate(version, 1, &saved).unwrap();
    preview
        .sample(TimeSample::from_ticks(138.5, 5).unwrap())
        .unwrap();
    assert_eq!(
        preview.sample_evaluations, 5,
        "a new author program must retire the sample"
    );
    preview.set_author_candidate(version, 1, &saved).unwrap();
    preview
        .sample(TimeSample::from_ticks(138.5, 5).unwrap())
        .unwrap();
    assert_eq!(preview.sample_evaluations, 5);
    preview.set_author_candidate(version, 2, &saved).unwrap();
    preview
        .sample(TimeSample::from_ticks(138.5, 5).unwrap())
        .unwrap();
    assert_eq!(
        preview.sample_evaluations, 5,
        "remounting the same author version keeps its sample"
    );
    preview.set_source(Arc::new((*source).clone())).unwrap();
    preview
        .sample(TimeSample::from_ticks(138.5, 5).unwrap())
        .unwrap();
    assert_eq!(
        preview.sample_evaluations, 6,
        "a new authorized source allocation must retire the sample"
    );
    preview.clear_resources();
    assert!(preview.sample(time).is_err());
    preview.set_source(source).unwrap();
    preview.sample(time).unwrap();
    assert_eq!(preview.sample_evaluations, 7);
}

fn builtin_campfire_fixture() -> Arc<AssetResourceSnapshot> {
    let mut ids = SystemIdGenerator;
    let root = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let effect: EffectAsset = serde_json::from_str(r#"{
        "name": "Campfire",
        "profile": "teaching_v1",
        "tick_rate": 120,
        "duration_ticks": 240,
        "play_mode": "periodic",
        "seed": 42,
        "resources": [
            {"id": "soft_circle", "kind": "texture", "source": {"builtin": "soft_circle"}},
            {"id": "spark_streak", "kind": "texture", "source": {"builtin": "spark_streak"}},
            {"id": "smoke_puff", "kind": "texture", "source": {"builtin": "smoke_puff"}}
        ],
        "anchors": [
            {"id": "origin", "preview_transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]}}
        ],
        "paths": [],
        "systems": [{"id":"particles","name":"ParticleSystem","enabled":true,
            "kind":{"type":"particle_system","definition":{"emitters": [
            {
                "id": "flame_core",
                "anchor": "origin",
                "space": "anchor_local",
                "window": [0, 240],
                "transform": {"translation": [0, 0.05, 0], "rotation": [-0.70710678, 0, 0, 0.70710678], "scale": [1, 1, 1]},
                "rate_per_second": 48,
                "bursts": [],
                "lifetime_ticks": [40, 72],
                "motion": {"kind": "ballistic", "speed": [0.8, 1.5], "cone_degrees": 18.0, "acceleration": [0.0, 0.6, 0.0]},
                "size_over_life": [{"u": 0.0, "value": 0.28}, {"u": 0.4, "value": 0.45}, {"u": 1.0, "value": 0.05}],
                "color_over_life": [{"u": 0.0, "value": [1.0, 0.92, 0.65, 0.95]}, {"u": 0.5, "value": [1.0, 0.45, 0.08, 0.85]}, {"u": 1.0, "value": [0.8, 0.12, 0.02, 0.0]}],
                "output": {
                    "texture": "soft_circle",
                    "blend": "additive",
                    "intensity": 2.4,
                    "uv": {"scale": [1, 1], "offset": [0, 0], "rotation_degrees": 0, "scroll_per_second": [0, 0], "rotation_speed_degrees": 0, "address": "clamp"}
                }
            },
            {
                "id": "rising_sparks",
                "anchor": "origin",
                "space": "anchor_local",
                "window": [0, 240],
                "transform": {"translation": [0, 0.1, 0], "rotation": [-0.70710678, 0, 0, 0.70710678], "scale": [1, 1, 1]},
                "rate_per_second": 24,
                "bursts": [],
                "lifetime_ticks": [60, 120],
                "motion": {"kind": "ballistic", "speed": [1.4, 2.6], "cone_degrees": 28.0, "acceleration": [0.0, 0.2, 0.0]},
                "size_over_life": [{"u": 0.0, "value": 0.07}, {"u": 1.0, "value": 0.02}],
                "color_over_life": [{"u": 0.0, "value": [1.0, 0.95, 0.75, 1.0]}, {"u": 1.0, "value": [1.0, 0.35, 0.05, 0.0]}],
                "output": {
                    "texture": "spark_streak",
                    "blend": "additive",
                    "intensity": 3.0,
                    "uv": {"scale": [1, 1], "offset": [0, 0], "rotation_degrees": 0, "scroll_per_second": [0, 0], "rotation_speed_degrees": 0, "address": "clamp"}
                }
            },
            {
                "id": "soft_smoke",
                "anchor": "origin",
                "space": "anchor_local",
                "window": [0, 240],
                "transform": {"translation": [0, 0.65, 0], "rotation": [-0.70710678, 0, 0, 0.70710678], "scale": [1, 1, 1]},
                "rate_per_second": 12,
                "bursts": [],
                "lifetime_ticks": [120, 180],
                "motion": {"kind": "ballistic", "speed": [0.5, 0.9], "cone_degrees": 22.0, "acceleration": [0.0, 0.3, 0.0]},
                "size_over_life": [{"u": 0.0, "value": 0.35}, {"u": 1.0, "value": 1.0}],
                "color_over_life": [{"u": 0.0, "value": [0.35, 0.35, 0.38, 0.0]}, {"u": 0.3, "value": [0.3, 0.3, 0.34, 0.35]}, {"u": 1.0, "value": [0.22, 0.22, 0.25, 0.0]}],
                "output": {
                    "texture": "smoke_puff",
                    "blend": "alpha",
                    "intensity": 1.0,
                    "uv": {"scale": [1, 1], "offset": [0, 0], "rotation_degrees": 0, "scroll_per_second": [0, 0], "rotation_speed_degrees": 0, "address": "clamp"}
                }
            }
        ]}}}],
        "surfaces": []
    }"#)
    .unwrap();
    effect.compile().unwrap();
    Arc::new(AssetResourceSnapshot {
        project: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(3),
        root,
        kind: scene_editor::effect_asset_kind(),
        effects: BTreeMap::from([(root, Arc::new(effect))]),
        model_animations: Default::default(),
        models: Default::default(),
        materials: Default::default(),
        textures: Default::default(),
        blocks: Default::default(),
        current_versions: BTreeMap::from([(root.asset, root)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
    })
}

#[test]
fn builtin_campfire_particle_preview_prepares_bounds_particles_and_camera() {
    let mut preview = EffectPreview::default();
    preview.guides = true;
    let (duration, periodic) = preview.set_source(builtin_campfire_fixture()).unwrap();
    assert_eq!((duration, periodic), (2.0, true));
    assert_eq!(preview.resources.textures.len(), 3);
    let bounds = preview
        .bounds
        .expect("builtin campfire must produce valid world bounds");
    assert!(
        bounds
            .min
            .iter()
            .chain(bounds.max.iter())
            .all(|v| v.is_finite()),
        "bounds must be finite: {bounds:?}"
    );
    let count = preview
        .sample(TimeSample::from_ticks(0., 0).unwrap())
        .unwrap();
    assert!(count > 0, "periodic campfire must have particles at t=0");
    assert!(
        !preview.guide_frame.particles.is_empty(),
        "guides must generate emitter/anchor markers"
    );
    preview
        .orbit
        .fit(preview.bounds, Vec2::splat(640.))
        .unwrap();
    let camera = preview.orbit.camera(Vec2::splat(640.)).unwrap();
    assert!(
        camera
            .view_projection
            .iter()
            .flatten()
            .all(|v| v.is_finite())
    );
    let basis = preview.orbit.basis();
    assert!(
        basis
            .right
            .iter()
            .chain(basis.up.iter())
            .all(|v| v.is_finite())
    );
}

#[test]
fn particle_viewport_rethemes_paused_draft_and_respects_white_background() {
    let dark = scene_view::viewport_palette(&eui::Theme::dark());
    let light = scene_view::viewport_palette(&eui::Theme::light());
    let mut preview = EffectPreview::default();
    preview.guides = true;
    preview.set_source(builtin_campfire_fixture()).unwrap();
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Emitter(0));
    let mut draft = preview.asset().unwrap().clone();
    draft.anchors[0].preview_transform.translation[0] = 1.;
    preview.set_spatial_draft(Some(&draft)).unwrap();
    let time = TimeSample::from_ticks(12., 0).unwrap();
    preview.sample(time).unwrap();
    let frame = preview.frame.clone();

    assert!(preview.ground && !preview.floor);
    preview.floor = true;
    preview.viewport_palette = dark;
    let (palette, dark_clear) = preview.prepare_viewport();
    assert_eq!(palette, dark);
    let dark_guides = preview.guide_frame.clone();
    preview.viewport_palette = light;
    let (palette, light_clear) = preview.prepare_viewport();
    assert_eq!(palette, light);
    assert_eq!(
        light_clear,
        ViewportPalette::linear(light.particle).map(f64::from)
    );
    assert!(light_clear[0] > dark_clear[0]);
    let markers = &preview.guide_frame.particles;
    assert_eq!(markers[0].color, ViewportPalette::linear(light.axis_z));
    assert_ne!(markers[0].color, dark_guides.particles[0].color);
    let anchor = markers.last().unwrap();
    assert_eq!(
        anchor.position,
        draft.anchors[0].preview_transform.translation
    );
    assert_eq!(
        anchor.color[..3],
        ViewportPalette::linear(light.selection)[..3]
    );
    assert!(anchor.color[3] < markers[0].color[3]);

    preview.white_background = true;
    preview.viewport_palette = dark;
    let (palette, white_clear) = preview.prepare_viewport();
    assert_eq!(white_clear, [0.9, 0.9, 0.9, 1.]);
    assert_eq!(palette, ViewportPalette::light());
    preview.white_background = false;
    preview.ground = false;
    assert_eq!(preview.prepare_viewport(), (dark, dark_clear));
    assert!(preview.floor);
    assert_eq!(preview.guide_frame, dark_guides);
    preview.sample(time).unwrap();
    assert_eq!(preview.sample_evaluations, 1);
    assert_eq!(preview.frame, frame);
}

#[test]
#[ignore = "requires native Metal GPU outside sandbox"]
fn builtin_campfire_particle_preview_renders_visible_pixels_on_gpu() {
    let context = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("GPU adapter");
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
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let image_id = ExternalImageId::new();

    let mut preview = EffectPreview::default();
    preview.guides = true;
    preview.set_source(builtin_campfire_fixture()).unwrap();
    let count = preview
        .sample(TimeSample::from_ticks(0., 0).unwrap())
        .unwrap();
    assert!(count > 0, "periodic campfire must have particles at t=0");

    let pixels = campfire_pixels(&context, images, image_id, &mut preview);
    let bright_warm_pixels = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 140 && p[0] > p[2].saturating_add(40))
        .count();
    assert!(
        bright_warm_pixels > 50,
        "expected visible campfire flame pixels, got only {bright_warm_pixels}"
    );

    // 同一张外部纹理上切换主题和网格，验证暂停时的真实呈现。
    preview.viewport_palette = scene_view::viewport_palette(&eui::Theme::light());
    let light = campfire_pixels(&context, images, image_id, &mut preview);
    preview.ground = false;
    let flat = campfire_pixels(&context, images, image_id, &mut preview);
    let background = preview.viewport_palette.particle.to_rgba();
    let matches_background = |pixel: &[u8]| {
        pixel
            .iter()
            .zip(background)
            .all(|(a, b)| a.abs_diff(b) <= 2)
    };
    let changed_background_pixels = |other: &[u8]| {
        flat.chunks_exact(4)
            .zip(other.chunks_exact(4))
            .filter(|(a, b)| matches_background(a) && !matches_background(b))
            .count()
    };
    let changed = changed_background_pixels(&pixels);
    assert!(
        changed > flat.chunks_exact(4).len() / 4,
        "light background pixels: {changed}"
    );
    let grid_pixels = changed_background_pixels(&light);
    assert!(
        grid_pixels > 100,
        "visible light grid pixels: {grid_pixels}"
    );
    assert_eq!(preview.sample_evaluations, 1);

    // The runtime bridge must display its supplied frame and must not fall
    // back to authored emission when the running Blueprint stops particles.
    let frozen = builtin_campfire_fixture();
    let asset = &frozen.effects[&frozen.root];
    let mut controlled = EffectPreview::default();
    controlled.ground = false;
    controlled.set_frozen_builtin_effect(asset).unwrap();
    assert!(controlled.set_frozen_effect_frame(preview.frame.clone()));
    let live = campfire_pixels(&context, images, image_id, &mut controlled);
    assert!(controlled.set_frozen_effect_frame(EffectFrame::default()));
    let stopped = campfire_pixels(&context, images, image_id, &mut controlled);
    let different = live
        .chunks_exact(4)
        .zip(stopped.chunks_exact(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 10))
        .count();
    assert!(different > 50, "runtime particle pixels: {different}");
    assert_eq!(controlled.sample_evaluations, 0);
    // 本用例设备未请求烟火所需的可选特性，降级时粒子仍能绘制。
    let mut fallback = EffectPreview::default();
    fallback.ground = false;
    fallback.install_builtin_program(&mixed_effect()).unwrap();
    assert!(
        fallback
            .sample(TimeSample::from_ticks(0., 0).unwrap())
            .unwrap()
            > 0
    );
    let pixels = campfire_pixels(&context, images, image_id, &mut fallback);
    assert!(!fallback.fire.is_active());
    assert!(fallback.fire.status().contains("GPU 不支持实时烟火"));
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > p[2].saturating_add(40))
    );
    assert!(
        pollster::block_on(scope.pop()).is_none(),
        "wgpu validation error during campfire particle rendering"
    );
}

fn campfire_pixels(
    context: &render::RenderContext<'_>,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    image_id: ExternalImageId,
    preview: &mut EffectPreview,
) -> Vec<u8> {
    preview_pixels::<192>(context, images, image_id, preview)
}

fn preview_pixels<const EDGE: u32>(
    context: &render::RenderContext<'_>,
    images: &mut render::ui::external_image::ExternalImageRegistry,
    image_id: ExternalImageId,
    preview: &mut EffectPreview,
) -> Vec<u8> {
    let mut frames = 0usize;
    crate::preview_resource_frame::settle(context, images, |frame| {
        frames += 1;
        preview.encode(
            frame,
            image_id,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(EDGE as f32)),
        )?;
        Ok(!preview.deferred && frame.images.get(image_id).is_some())
    });

    let warnings = preview
        .gpu
        .as_ref()
        .expect("preview gpu initialized")
        .effects
        .resource_warnings();
    assert!(
        warnings.is_empty(),
        "unexpected FX resource warnings: {warnings:?}"
    );
    assert!(
        frames <= 16,
        "builtin campfire should settle quickly, took {frames} frames"
    );

    let target = images.get(image_id).expect("rendered target image").clone();
    let buffer = context.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("campfire-readback"),
        size: u64::from(EDGE * EDGE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = context.device().create_command_encoder(&Default::default());
    let pins = context.device_resources().new_frame().unwrap();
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
                bytes_per_row: Some(EDGE * 4),
                rows_per_image: Some(EDGE),
            },
        },
        wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 1,
        },
    );
    context
        .device_resources()
        .submit_tracked(encoder.finish(), pins)
        .unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap();
        });
    context
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(15)),
        })
        .unwrap();
    receiver
        .recv_timeout(std::time::Duration::from_secs(15))
        .unwrap()
        .unwrap();
    let pixels = buffer
        .slice(..)
        .get_mapped_range()
        .expect("mapped readback")
        .to_vec();
    buffer.unmap();
    pixels
}

#[test]
fn frozen_effect_preview_keeps_the_sample_supplied_by_the_host() {
    let asset = ops::ParticlePreset::Fountain.build("Runtime preview");
    let time = TimeSample::from_ticks(53.0, 0).unwrap();
    let frame = asset
        .compile()
        .unwrap()
        .evaluate(time, &EffectInstance::default())
        .unwrap();
    assert!(!frame.particles.is_empty());
    let mut preview = EffectPreview::default();
    preview.set_frozen_builtin_effect(&asset).unwrap();
    assert!(preview.set_frozen_effect_frame(frame.clone()));
    assert_eq!(preview.frame, frame);
    assert!(!preview.set_frozen_effect_frame(frame));
    assert!(preview.set_frozen_effect_frame(EffectFrame::default()));
    assert!(preview.frame.particles.is_empty());
    let mixed = mixed_effect();
    preview.set_frozen_builtin_effect(&mixed).unwrap();
    assert!(
        !preview.fire.is_active(),
        "only the runtime may advance a frozen field"
    );
    let sample = mixed
        .compile()
        .unwrap()
        .evaluate(time, &EffectInstance::default())
        .unwrap();
    assert_eq!(sample.fire.len(), 2);
    assert!(preview.set_frozen_effect_frame(sample.clone()));
    assert_eq!(preview.frame, sample);
    let external = fixture();
    assert!(
        EffectPreview::default()
            .set_frozen_builtin_effect(&external.effects[&external.root])
            .is_err()
    );
}

pub(crate) fn mixed_effect() -> EffectAsset {
    let source = builtin_campfire_fixture();
    let mut asset = (*source.effects[&source.root]).clone();
    for (name, x) in [("left", -1.5), ("right", 1.5)] {
        let mut settings = FireSimulationDefinition {
            anchor: asset.anchors[0].id.clone(),
            ..Default::default()
        };
        let FireObjectKind::Emitter(emitter) = &mut settings.objects[0].kind else {
            unreachable!();
        };
        emitter.position[0] = x;
        asset.systems.push(EffectSystem {
            id: LocalId::new(name).unwrap(),
            name: name.to_owned(),
            enabled: true,
            kind: EffectSystemKind::FireSimulation(settings),
        });
    }
    asset
}

#[test]
fn mixed_preview_shares_bounds_filters_and_spatial_drafts_across_systems() {
    let mut asset = mixed_effect();
    let source = fixture();
    assert!(
        EffectPreview::default()
            .set_frozen_builtin_effect(&source.effects[&source.root])
            .is_err()
    );
    let version = crate::effect_author_inspector::EffectAuthorVersion {
        project: source.project,
        project_revision: source.project_revision,
        asset: source.root.asset,
        author_revision: 1,
    };
    let mut preview = EffectPreview::default();
    preview.set_builtin_author(version, &asset).unwrap();
    let time = TimeSample::from_ticks(12., 0).unwrap();
    let count = preview.sample(time).unwrap();
    assert!(count > 0);
    let bounds = preview.bounds.unwrap();
    assert!(bounds.min[0] < -3. && bounds.max[0] > 3.);
    assert!(preview.fire.status().contains("2 个烟火模拟"));

    let solo = ParticleVisibilityFilter {
        solo: true,
        ..Default::default()
    };
    preview.set_visibility_and_selection(solo.clone(), ParticleSelection::System(0));
    assert_eq!(preview.sample(time).unwrap(), count);
    assert!(!preview.fire.is_active());

    preview.set_visibility_and_selection(solo, ParticleSelection::FireObject(2, 0));
    assert_eq!(preview.sample(time).unwrap(), 0);
    assert!(preview.fire.status().contains("1 个烟火模拟"));
    let guides = preview.guide_frame.clone();
    assert!(!guides.particles.is_empty());
    assert!(guides.particles.iter().all(|p| p.position[0] > 0.));
    let mut draft = asset.clone();
    let fire = draft.systems[2].fire_mut().unwrap();
    let FireObjectKind::Emitter(emitter) = &mut fire.objects[0].kind else {
        unreachable!()
    };
    emitter.position[0] += 4.;
    preview.set_spatial_draft(Some(&draft)).unwrap();
    assert!(
        preview
            .guide_frame
            .particles
            .iter()
            .all(|p| p.position[0] > 4.)
    );
    assert_eq!(preview.asset(), Some(&asset));
    preview.set_spatial_draft(None).unwrap();
    assert_eq!(preview.guide_frame, guides);

    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Global);
    asset.systems[1].enabled = false;
    preview.set_author_candidate(version, 1, &asset).unwrap();
    assert_eq!(preview.sample(time).unwrap(), count);
    assert!(preview.fire.status().contains("1 个烟火模拟"));
    asset.systems.remove(2);
    preview.set_author_candidate(version, 2, &asset).unwrap();
    assert!(!preview.fire.is_active());
    assert_eq!(preview.sample(time).unwrap(), count);
}

#[cfg(not(target_arch = "wasm32"))]
fn simulation_context() -> render::RenderContext<'static> {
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "需要 GPU 读回水面"]
fn fluid_preview_replays_prewarm_and_seek_after_dropped_frame() {
    let context = simulation_context();
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let id = ExternalImageId::new();
    let AssetData::Effect(mut asset) = AssetDocument::decode(include_bytes!(
        "../../../three_d/src/effects/fixtures/shallow-water.fx"
    ))
    .unwrap()
    .data
    else {
        panic!()
    };
    asset.systems[0].fluid_mut().unwrap().prewarm_steps = 6;
    let mut preview = EffectPreview::default();
    preview.ground = false;
    preview.install_builtin_program(&asset).unwrap();
    assert!(preview.bounds.is_some());
    let mut clock = cell_3d::runtime::PlaybackGroup::new(8.).unwrap();
    clock.playing = false;
    clock.seek(0.6).unwrap();
    preview.sample(clock.sample()).unwrap();
    let first = campfire_pixels(&context, ui.external_images_mut(), id, &mut preview);
    assert!(preview.fluid_pending());
    assert!(preview.fluid_diagnostics(0).is_none());
    assert_eq!(
        first,
        campfire_pixels(&context, ui.external_images_mut(), id, &mut preview)
    );
    let mut settle = |time| {
        clock.seek(time).unwrap();
        preview.sample(clock.sample()).unwrap();
        for _ in 0..96 {
            let pixels = campfire_pixels(&context, ui.external_images_mut(), id, &mut preview);
            preview.presented(false, &mut clock).unwrap();
            if !preview.fluid_pending() {
                assert!(preview.fluid_diagnostics(0).is_some());
                return pixels;
            }
        }
        panic!("水面没有追上暂停位置")
    };
    let direct = settle(0.6);
    let earlier = settle(0.1);
    assert!(direct.iter().zip(&earlier).filter(|(a, b)| a != b).count() > 100);
    assert_eq!(direct, settle(0.6));
    assert_eq!(direct, settle(0.6));
    preview.frame.fluid.clear();
    campfire_pixels(&context, ui.external_images_mut(), id, &mut preview);
    assert!(preview.fluid_diagnostics(0).is_some());
    preview.presented(false, &mut clock).unwrap();
    assert!(preview.fluid_diagnostics(0).is_none());
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "需要支持实时烟火的 GPU"]
fn mixed_preview_renders_both_fire_systems_and_particles_with_shared_playback() {
    let context = simulation_context();
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let id = ExternalImageId::new();
    let mut preview = EffectPreview::default();
    preview.ground = false;
    let asset = mixed_effect();
    preview.install_builtin_program(&asset).unwrap();
    let mut clock = cell_3d::runtime::PlaybackGroup::new(2.).unwrap();
    clock.seek(8. / 60.).unwrap();
    assert!(preview.sample(clock.sample()).unwrap() > 0);
    let initial = campfire_pixels(&context, images, id, &mut preview);
    for _ in 0..4 {
        assert!(preview.presented(true, &mut clock).unwrap());
        campfire_pixels(&context, images, id, &mut preview);
    }
    assert!(!preview.fire.needs_present(&clock));
    let mixed = campfire_pixels(&context, images, id, &mut preview);
    let differences = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x.iter().zip(*y).any(|(a, b)| a.abs_diff(*b) > 5))
            .count()
    };
    assert!(differences(&initial, &mixed) > 10, "可见的实时烟火");

    // 只改变辅助显示，在同一暂停步验证网格、总开关与关闭后的原图。
    preview.guides = true;
    let guides = preview_pixels::<384>(&context, images, id, &mut preview);
    let grid = ParticleVisibilityFilter {
        show_fire_grid: true,
        ..Default::default()
    };
    preview.set_visibility_and_selection(grid, ParticleSelection::Global);
    let gridded = preview_pixels::<384>(&context, images, id, &mut preview);
    let changed = differences(&guides, &gridded);
    assert!(changed > 100, "活动烟火体素网格变化 {changed} 像素");
    preview.guides = false;
    let hidden = campfire_pixels(&context, images, id, &mut preview);
    assert!(differences(&mixed, &hidden) < 5);
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Global);
    preview.guides = true;
    let restored = preview_pixels::<384>(&context, images, id, &mut preview);
    assert!(differences(&guides, &restored) < 5);
    assert!(!preview.fire.needs_present(&clock));
    preview.guides = false;

    for index in 0..3 {
        let mut filter = ParticleVisibilityFilter::default();
        let key = ParticleSelection::System(index).key(&asset);
        assert!(filter.toggle_key(&key));
        preview.set_visibility_and_selection(filter, ParticleSelection::Global);
        preview.sample(clock.sample()).unwrap();
        let without = campfire_pixels(&context, images, id, &mut preview);
        assert!(
            differences(&without, &mixed) > 5,
            "隐藏 {key} 后应有像素变化"
        );
    }
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Global);
    clock.reset();
    preview.sample(clock.sample()).unwrap();
    campfire_pixels(&context, images, id, &mut preview);
    assert!(preview.presented(true, &mut clock).unwrap());
    assert!(!preview.fire.needs_present(&clock));
    let reset = campfire_pixels(&context, images, id, &mut preview);
    assert!(differences(&reset, &mixed) > 10);
    // 返回已呈现的时间点，允许超预算设备从头重放。
    clock.seek(8. / 60.).unwrap();
    preview.sample(clock.sample()).unwrap();
    let mut replay = campfire_pixels(&context, images, id, &mut preview);
    for _ in 0..4 {
        if !preview.fire.needs_present(&clock) {
            break;
        }
        preview.presented(true, &mut clock).unwrap();
        replay = campfire_pixels(&context, images, id, &mut preview);
    }
    assert!(!preview.fire.needs_present(&clock));
    assert!(
        differences(&mixed, &replay) < 5,
        "返回同一模拟步后画面应一致"
    );

    // 清空返回点后再走一次完全重算，避免只验证快照命中。
    preview.fire.restart_playback();
    campfire_pixels(&context, images, id, &mut preview);
    for _ in 0..4 {
        preview.presented(true, &mut clock).unwrap();
        replay = campfire_pixels(&context, images, id, &mut preview);
    }
    assert!(!preview.fire.needs_present(&clock));
    assert!(
        differences(&mixed, &replay) < 5,
        "相同初始条件应能重算同一画面"
    );

    let time = clock.sample();
    preview
        .fire
        .set_quality(cell_3d::display::QualityProfile::Low);
    campfire_pixels(&context, images, id, &mut preview);
    assert!(!preview.presented(true, &mut clock).unwrap());
    assert_eq!(clock.sample(), time);
    assert!(
        preview
            .fire
            .diagnostics(1, &clock)
            .unwrap()
            .contains("低档 · 模拟 8/8")
    );
    preview.fire.set_warmup(1, 1);
    clock.playing = true;
    let cold = campfire_pixels(&context, images, id, &mut preview);
    for i in 0..19 {
        let partial = campfire_pixels(&context, images, id, &mut preview);
        assert!(
            differences(&partial, &cold) < 5,
            "预热未完成时泄露了中间画面 {i}"
        );
        assert!(preview.presented(true, &mut clock).unwrap());
        assert_eq!(clock.sample(), time, "预热重算时不得推进作品时间 {i}");
    }
    assert!(!preview.fire.needs_present(&clock));
    assert!(
        preview
            .fire
            .diagnostics(1, &clock)
            .unwrap()
            .contains("38/38")
    );
    assert!(preview.fire.diagnostics(2, &clock).unwrap().contains("8/8"));
    let warm = campfire_pixels(&context, images, id, &mut preview);
    assert!(
        differences(&warm, &cold) > 5,
        "预热结束后应直接显示成熟的场"
    );
    clock.playing = false;
    let mut light = Vec::new();
    for name in ["寿命", "温度", "密度", "速度", "光照", "阴影"] {
        preview.fire.cycle_fire_debug(1);
        assert_eq!(preview.fire.fire_view_state(1).unwrap().2, name);
        if name == "光照" {
            light = campfire_pixels(&context, images, id, &mut preview);
        } else if name == "阴影" {
            let shadow = campfire_pixels(&context, images, id, &mut preview);
            assert!(
                differences(&light, &shadow) > 5,
                "光照和透射阴影必须读出不同信号"
            );
        }
    }
    assert_eq!(clock.sample(), time);
    assert_eq!(pollster::block_on(scope.pop()).map(|e| e.to_string()), None);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires sparse fire support and actual effect-workbench pixel readback"]
fn author_preview_renders_fire_particles_and_water_together() {
    use cell_3d::effects::{EffectAnchor, EffectTransform, FluidPreset};
    let mut asset = mixed_effect();
    // Keep one fire domain here; multi-domain camera workload has its own fixture.
    asset.systems.pop();
    let water = ops::add_system(&mut asset, ops::SystemTemplate::FluidSystem).unwrap();
    let water_anchor = LocalId::new("test-basin").unwrap();
    asset.anchors.push(EffectAnchor {
        display_name: None,
        id: water_anchor.clone(),
        preview_transform: EffectTransform {
            translation: [0.75, -0.4, 0.2],
            scale: [0.18; 3],
            ..Default::default()
        },
    });
    let mut basin = FluidPreset::Baffle.build();
    basin.anchor = water_anchor;
    basin.resolution = 64;
    basin.tracer_count = 0;
    *asset.systems[water].fluid_mut().unwrap() = basin;
    asset.validate().unwrap();

    let context = simulation_context();
    let scope = context
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let id = ExternalImageId::new();
    let mut preview = EffectPreview::default();
    preview.ground = false;
    preview.install_builtin_program(&asset).unwrap();
    let mut clock = cell_3d::runtime::PlaybackGroup::new(2.).unwrap();
    clock.seek(14. / 60.).unwrap();
    let sample = clock.sample();
    let mut settle = |preview: &mut EffectPreview, clock: &mut cell_3d::runtime::PlaybackGroup| {
        for _ in 0..30 {
            let pixels = campfire_pixels(&context, images, id, preview);
            if !preview.presented(true, clock).unwrap() {
                return pixels;
            }
        }
        panic!("mixed author viewport did not settle");
    };
    assert!(preview.sample(sample).unwrap() > 0);
    assert_eq!(preview.frame.fluid.len(), 1);
    let mixed = settle(&mut preview, &mut clock);
    assert!(preview.fluid_diagnostics(water).is_some());
    assert_eq!(clock.sample(), sample);
    for (index, label) in [(0, "particle"), (1, "fire"), (water, "water")] {
        let mut filter = ParticleVisibilityFilter::default();
        let key = ParticleSelection::System(index).key(&asset);
        assert!(filter.toggle_key(&key));
        preview.set_visibility_and_selection(filter, ParticleSelection::Global);
        preview.sample(sample).unwrap();
        let without = settle(&mut preview, &mut clock);
        let changed = mixed
            .chunks_exact(4)
            .zip(without.chunks_exact(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 5))
            .count();
        assert!(changed > 6, "hiding {label} did not change the mixed frame");
        assert_eq!(clock.sample(), sample);
        preview.set_visibility_and_selection(Default::default(), ParticleSelection::Global);
        preview.sample(sample).unwrap();
        assert_eq!(
            mixed,
            settle(&mut preview, &mut clock),
            "paused reconstruction changed"
        );
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

pub(crate) fn reference_fixture() -> Arc<AssetResourceSnapshot> {
    let mut source = fixture();
    let snapshot = Arc::make_mut(&mut source);
    let sphere = crate::asset_thumbnail::sphere::PreviewSphere::new();
    let version = sphere.model.version;
    snapshot.prepared = scene_editor::PreparedResources::from_verified(
        BTreeMap::from([(
            cell_3d::projection::PrimitiveKey {
                model: version,
                primitive: sphere.model.document.meshes[0].primitives[0].id.clone(),
            },
            sphere.verified,
        )]),
        Default::default(),
    );
    snapshot
        .blocks
        .insert(sphere.model.document.blocks[0].blob, sphere.bytes);
    snapshot
        .models
        .insert(version, Arc::new(sphere.model.document));
    snapshot.current_versions.insert(version.asset, version);
    let asset = Arc::make_mut(snapshot.effects.get_mut(&snapshot.root).unwrap());
    asset.resources.push(
        serde_json::from_value(
            json!({"id":"reference","kind":"model","source":{"asset":version.asset}}),
        )
        .unwrap(),
    );
    source
}

#[test]
fn resource_selection_previews_only_authorized_textures_and_reference_geometry() {
    let mut preview = EffectPreview::default();
    preview.set_source(reference_fixture()).unwrap();
    assert_eq!(preview.references.len(), 1);
    assert_eq!(preview.references[0].draws.len(), 1);
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Resource(0));
    assert_eq!(preview.selected_texture().unwrap().bytes(), &[255; 4]);
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Resource(1));
    assert!(preview.selected_texture().is_none());
    let size = Vec2::splat(500.);
    preview.frame_selection(size).unwrap();
    assert_eq!(preview.pick_reference(size * 0.5, size), Some(1));
    preview.clear_resources();
    assert_eq!(preview.pick_reference(size * 0.5, size), None);
    assert!(preview.references.is_empty());
    assert!(preview.selected_texture().is_none());
}

#[test]
fn reference_model_draft_uses_rest_pose_and_cancel_restores_bounds() {
    let snapshot = reference_fixture();
    let original = snapshot.effects[&snapshot.root].as_ref().clone();
    let mut preview = EffectPreview::default();
    preview.set_source(snapshot).unwrap();
    let before = preview.references[0].clone();
    let mut draft = original.clone();
    for x in [1., 2., 3.] {
        draft.resources[1].preview_transform = Some(EffectTransform {
            translation: [x, 0., 0.],
            ..Default::default()
        });
        assert!(EffectPreview::same_resource_bindings(&original, &draft));
        preview.set_spatial_draft(Some(&draft)).unwrap();
        let moved = &preview.references[0];
        assert_eq!(
            moved.bounds.unwrap().min[0],
            before.bounds.unwrap().min[0] + x
        );
        assert_eq!(
            moved.draws[0].world.columns()[3][0],
            before.draws[0].world.columns()[3][0] + x
        );
        assert_eq!(preview.asset(), Some(&original));
    }
    preview.set_spatial_draft(None).unwrap();
    assert_eq!(preview.references[0].bounds, before.bounds);
    assert_eq!(preview.references[0].draws[0].world, before.draws[0].world);
    draft.resources[1].source = draft.resources[0].source.clone();
    assert!(!EffectPreview::same_resource_bindings(&original, &draft));
}

#[test]
fn curve_overlay_tracks_the_frame_camera_and_picking_after_navigation() {
    let mut asset = ops::ParticlePreset::Fountain.build("camera");
    let i = ops::add_scene_path(&mut asset, false).unwrap();
    let target = ParticleTransformTarget::PathPoint {
        path: asset.paths[i].id.clone(),
        segment: 1,
        point: 0,
    };
    let handle = target.active_handle(&asset).unwrap();
    let program = asset.compile().unwrap();
    let state = (target, None);
    let mut size = Vec2::new(960., 640.);
    let mut orbit = OrbitCamera::default();
    let mut previous = None;
    for step in 0..5 {
        match step {
            1 => orbit.rotate(Vec2::new(36., 15.)).unwrap(),
            2 => orbit.pan(Vec2::new(50., -23.), size).unwrap(),
            3 => orbit.zoom(0.2).unwrap(),
            4 => size = Vec2::new(820., 600.),
            _ => {}
        }
        let camera = orbit.camera(size).unwrap();
        let mesh = EffectPreview::curve_mesh(Some(&state), Some(&program), camera, size).unwrap();
        let geo = ParticleTransformTarget::curve_geometry(&asset, i, camera, size)
            .unwrap()
            .with_curve_controls(true);
        let pixel = geo.handle_pixel(handle).unwrap();
        assert_eq!(
            ParticleTransformTarget::pick_path_point(&asset, i, camera, size, pixel),
            Some((1, 0))
        );
        assert!(
            mesh.vertices
                .iter()
                .any(|v| (v.position[0] - pixel.x).abs() < 9.
                    && (v.position[1] - pixel.y).abs() < 9.)
        );
        assert_ne!(previous.as_ref(), Some(&mesh));
        previous = Some(mesh);
    }
}

#[test]
#[ignore = "requires native GPU readback"]
fn collider_wire_pixels_and_picking_follow_the_same_draft() {
    let context = simulation_context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let id = ExternalImageId::new();
    let mut preview = EffectPreview::default();
    let mut asset = ops::ParticlePreset::Fountain.build("wire");
    preview.ground = false;
    preview.guides = true;
    preview.install_builtin_program(&asset).unwrap();
    let size = Vec2::splat(192.);
    let before = campfire_pixels(&context, images, id, &mut preview);
    for kind in ops::ColliderPrimitive::ALL {
        asset.colliders.clear();
        ops::add_collider(&mut asset, kind).unwrap();
        let FireObjectKind::Collider(c) = &mut asset.colliders[0].kind else {
            unreachable!()
        };
        c.position = [0.; 3];
        c.rotation = [20., 25., 30.];
        c.scale = [1.2, 0.8, 1.];
        preview.set_spatial_draft(Some(&asset)).unwrap();
        let after = campfire_pixels(&context, images, id, &mut preview);
        let hits = after
            .chunks_exact(4)
            .zip(before.chunks_exact(4))
            .enumerate()
            .filter(|(i, (a, b))| {
                a != b
                    && preview.pick_wire(Vec2::new((i % 192) as f32, (i / 192) as f32), size)
                        == Some(0)
            })
            .count();
        assert!(hits > 10, "wire hits {hits}");
        preview.set_spatial_draft(None).unwrap();
        assert_eq!(preview.pick_wire(size * 0.5, size), None);
        assert_eq!(campfire_pixels(&context, images, id, &mut preview), before);
    }
}

#[test]
fn deleted_slots_reindex_model_picking_and_restore_texture_and_model_on_undo() {
    let mut source = reference_fixture();
    let snapshot = Arc::make_mut(&mut source);
    let saved = Arc::make_mut(snapshot.effects.get_mut(&snapshot.root).unwrap());
    let mut extra = saved.resources[0].clone();
    extra.id = LocalId::new("extra").unwrap();
    let extra_id = extra.id.clone();
    saved.resources.insert(0, extra);
    let original = saved.clone();
    let version = crate::effect_author_inspector::EffectAuthorVersion {
        project: source.project,
        asset: source.root.asset,
        project_revision: source.project_revision,
        author_revision: 1,
    };
    let mut preview = EffectPreview::default();
    preview.set_source(source.clone()).unwrap();
    let size = Vec2::splat(500.);
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Resource(2));
    preview.frame_selection(size).unwrap();
    assert_eq!(preview.pick_reference(size * 0.5, size), Some(2));

    let mut draft = original.clone();
    ops::delete_resource(&mut draft, 0).unwrap();
    preview.set_author_candidate(version, 1, &draft).unwrap();
    assert_eq!(preview.pick_reference(size * 0.5, size), Some(1));
    assert!(!preview.resources.textures.contains_key(&extra_id));
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Resource(1));
    assert!(preview.selected_texture().is_none());

    ops::delete_resource(&mut draft, 1).unwrap();
    preview.set_author_candidate(version, 2, &draft).unwrap();
    preview.set_source(source.clone()).unwrap();
    assert_eq!(preview.pick_reference(size * 0.5, size), None);
    assert!(preview.reference_poses.is_empty());
    assert_eq!(preview.asset(), Some(&draft));
    assert_eq!(source.effects[&source.root].as_ref(), &original);

    // An undo can re-present the baseline under the same preview generation.
    preview.set_author_candidate(version, 2, &original).unwrap();
    assert_eq!(preview.pick_reference(size * 0.5, size), Some(2));
    preview.set_visibility_and_selection(Default::default(), ParticleSelection::Resource(0));
    assert_eq!(preview.selected_texture().unwrap().bytes(), &[255; 4]);
    assert!(preview.resources.textures.contains_key(&extra_id));
}

#[test]
fn deleted_slot_subset_cannot_change_identity_kind_order_or_pin() {
    let source = reference_fixture();
    let saved = source.effects[&source.root].as_ref();
    let mut subset = saved.clone();
    ops::delete_resource(&mut subset, 1).unwrap();
    assert!(EffectPreview::authorized_resource_subset(saved, &subset));
    assert!(!EffectPreview::same_resource_bindings(saved, &subset));
    let mut reordered = saved.clone();
    reordered.resources.swap(0, 1);
    assert!(!EffectPreview::authorized_resource_subset(
        saved, &reordered
    ));
    let mut changed = subset.clone();
    changed.resources[0].kind = ResourceKind::Model;
    assert!(!EffectPreview::authorized_resource_subset(saved, &changed));
    let mut changed = subset.clone();
    changed.resources[0].id = LocalId::new("other").unwrap();
    assert!(!EffectPreview::authorized_resource_subset(saved, &changed));
    let EffectResourceSource::Asset(pin) = &mut subset.resources[0].source else {
        panic!()
    };
    pin.revision = None;
    assert!(!EffectPreview::authorized_resource_subset(saved, &subset));
    let mut duplicate = saved.clone();
    duplicate.resources.push(saved.resources[1].clone());
    assert!(!EffectPreview::authorized_resource_subset(
        saved, &duplicate
    ));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires native GPU readback"]
fn paused_reference_preview_repaints_floor_and_grid_independently() {
    let context = simulation_context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let id = ExternalImageId::new();
    let mut preview = EffectPreview::default();
    // Rest the unit sphere on the receiver instead of burying half of it.
    let mut snapshot = reference_fixture();
    let source = Arc::make_mut(&mut snapshot);
    Arc::make_mut(source.effects.get_mut(&source.root).unwrap()).resources[1].preview_transform =
        Some(EffectTransform {
            translation: [0., 1., 0.],
            ..Default::default()
        });
    preview.set_source(snapshot).unwrap();
    preview
        .sample(TimeSample::from_ticks(0., 0).unwrap())
        .unwrap();
    let draw = |ui: &mut render::UiMeshRenderer, preview: &mut EffectPreview, grid, floor| {
        preview.ground = grid;
        preview.floor = floor;
        let pixels = campfire_pixels(&context, ui.external_images_mut(), id, preview);
        assert!(preview.gpu.as_ref().unwrap().picture.is_some());
        pixels
    };
    for palette in [ViewportPalette::light(), ViewportPalette::dark()] {
        preview.viewport_palette = palette;
        let bare = draw(&mut ui, &mut preview, false, false);
        let floor = draw(&mut ui, &mut preview, false, true);
        let both = draw(&mut ui, &mut preview, true, true);
        let grid = draw(&mut ui, &mut preview, true, false);
        let matches =
            |pixel: &[u8], color: [u8; 4]| pixel.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 2);
        // The ground is no longer flat. Require a visible range of shaded
        // values on pixels that were clear before enabling the floor.
        let tones = bare
            .chunks_exact(4)
            .zip(floor.chunks_exact(4))
            .filter(|(a, b)| matches(a, palette.particle.to_rgba()) && a != b)
            .map(|(_, b)| b[1])
            .collect::<std::collections::BTreeSet<_>>();
        assert!(tones.len() >= 8, "studio tone range: {tones:?}");
        let pixel_count = bare.len() / 4;
        let changed = bare
            .chunks_exact(4)
            .zip(floor.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > pixel_count / 10,
            "floor coverage: {changed}/{pixel_count}"
        );
        for (a, b) in [(&floor, &both), (&bare, &grid), (&grid, &both)] {
            assert!(
                a.chunks_exact(4)
                    .zip(b.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count()
                    > 100
            );
        }
        assert_eq!(draw(&mut ui, &mut preview, false, false), bare);
        preview.axes = true;
        let axes_only = draw(&mut ui, &mut preview, false, false);
        assert!(axes_only != bare && axes_only != grid);
        let all_lines = draw(&mut ui, &mut preview, true, true);
        assert!(all_lines != both);
        preview.shadows = true;
        for (grid_on, floor_on, original) in [(false, false, &axes_only), (true, true, &all_lines)]
        {
            let shadowed = draw(&mut ui, &mut preview, grid_on, floor_on);
            let darkened = original
                .chunks_exact(4)
                .zip(shadowed.chunks_exact(4))
                .filter(|(a, b)| a[1].saturating_sub(b[1]) > 2)
                .count();
            assert!(darkened > 12, "shadow coverage: {darkened}, grid={grid_on}");
        }
        if let Some(dir) = std::env::var_os("CELL_FX_STUDIO_CAPTURE") {
            let name = if palette == ViewportPalette::light() {
                "light.png"
            } else {
                "dark.png"
            };
            let pixels =
                preview_pixels::<768>(&context, ui.external_images_mut(), id, &mut preview);
            image::save_buffer(
                std::path::Path::new(&dir).join(name),
                &pixels,
                768,
                768,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        preview.shadows = false;
        preview.axes = false;
        assert_eq!(draw(&mut ui, &mut preview, true, true), both);
    }
    assert_eq!(preview.sample_evaluations, 1);
}

#[test]
#[ignore = "requires native GPU readback"]
fn model_eye_and_solo_change_pixels_and_picking_together() {
    let context = simulation_context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let images = ui.external_images_mut();
    let id = ExternalImageId::new();
    let mut preview = EffectPreview::default();
    preview.ground = false;
    preview.set_source(reference_fixture()).unwrap();
    let size = Vec2::splat(192.);
    let selected = ParticleSelection::Resource(1);
    let mut filter = ParticleVisibilityFilter::default();
    let key = selected.key(preview.asset().unwrap());
    let mut render = |preview: &mut EffectPreview, filter: &ParticleVisibilityFilter| {
        preview.set_visibility_and_selection(filter.clone(), selected.clone());
        preview.frame_selection(size).unwrap();
        preview.fit_requested = false;
        preview
            .sample(TimeSample::from_ticks(0., 0).unwrap())
            .unwrap();
        campfire_pixels(&context, images, id, preview)
    };
    preview.shadows = true;
    let shown = render(&mut preview, &filter);
    assert_eq!(preview.pick_reference(size * 0.5, size), Some(1));
    assert!(filter.toggle_key(&key));
    let hidden = render(&mut preview, &filter);
    assert!(shown != hidden);
    assert_eq!(preview.pick_reference(size * 0.5, size), None);
    filter.toggle_solo();
    assert!(render(&mut preview, &filter) == shown);
    assert_eq!(preview.pick_reference(size * 0.5, size), Some(1));
    filter.toggle_solo();
    assert!(render(&mut preview, &filter) == hidden);
}

fn animated_reference() -> (Arc<AssetResourceSnapshot>, ResourceVersion) {
    use cell_3d::animation::{
        AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
    };
    let mut source = reference_fixture();
    let snapshot = Arc::make_mut(&mut source);
    let (&model, data) = snapshot.models.first_key_value().unwrap();
    let version = ResourceVersion {
        asset: SystemIdGenerator.generate(),
        revision: SystemIdGenerator.generate(),
    };
    let clip = AnimationClip {
        name: "Move".into(),
        duration: 1.,
        tracks: vec![NodeAnimationTrack {
            node: data.nodes[0].id.clone(),
            translation: Some(AnimationChannel {
                interpolation: Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 0., 0., 2., 0., 0.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    };
    snapshot
        .model_animations
        .insert(model, vec![(version, Arc::new(AnimationAsset { clip }))]);
    (source, version)
}

#[test]
fn reference_clip_follows_playhead_without_accumulating_placement() {
    let (source, version) = animated_reference();
    let mut draft = source.effects[&source.root].as_ref().clone();
    let mut view = EffectPreview::default();
    view.set_source(source).unwrap();
    let x = |v: &EffectPreview| v.references[0].bounds.unwrap().min[0];
    let rest = x(&view);
    draft.resources[1].preview_transform = Some(EffectTransform {
        translation: [3., 0., 0.],
        ..Default::default()
    });
    draft.resources[1].preview_animation = Some(AssetRef {
        asset: version.asset,
        revision: Some(version.revision),
    });
    view.set_spatial_draft(Some(&draft)).unwrap();
    let sample = TimeSample::from_ticks(420., 1).unwrap();
    for (phase, offset) in [
        (0., 3.),
        (0.5, 4.),
        (0.5, 4.),
        (1.5, 5.),
        (0.25, 3.5),
        (0., 3.),
    ] {
        view.sample_at_phase(sample, phase).unwrap();
        assert!((x(&view) - rest - offset).abs() < 1e-5);
    }
    view.sample_at_phase(sample, 0.5).unwrap();
    view.set_spatial_draft(None).unwrap();
    view.sample_at_phase(sample, 0.5).unwrap();
    assert_eq!(x(&view), rest);
}

#[test]
#[ignore = "requires native GPU readback"]
fn reference_clip_repaints_and_rewinds_at_fixed_simulation_time() {
    let (mut source, version) = animated_reference();
    let snapshot = Arc::make_mut(&mut source);
    let effect = Arc::make_mut(snapshot.effects.get_mut(&snapshot.root).unwrap());
    effect.resources[1].preview_animation = Some(AssetRef {
        asset: version.asset,
        revision: Some(version.revision),
    });
    let context = simulation_context();
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let id = ExternalImageId::new();
    let mut view = EffectPreview::default();
    view.set_source(source).unwrap();
    view.set_visibility_and_selection(Default::default(), ParticleSelection::Resource(1));
    view.frame_selection(Vec2::splat(192.)).unwrap();
    view.fit_requested = false;
    let mut draw = |phase| {
        view.sample_at_phase(TimeSample::from_ticks(0., 1).unwrap(), phase)
            .unwrap();
        campfire_pixels(&context, ui.external_images_mut(), id, &mut view)
    };
    let start = draw(0.);
    let moved = draw(0.5);
    assert!(
        start
            .chunks_exact(4)
            .zip(moved.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
            > 100
    );
    assert!(start == draw(0.));
}

#[test]
fn soundtrack_clock_tracks_slow_frames_without_resetting_simulation() {
    let mut preview = EffectPreview::default();
    let mut clock = cell_3d::runtime::PlaybackGroup::new(8.).unwrap();
    clock.playing = true;
    let generation = clock.sample().request_generation;
    for seconds in [0., 0.156, 3.91, 4.1, 4.1, 7.98, 0.03, 0.42] {
        preview.soundtrack_cursor = Some(seconds);
        preview.playback.encoded = true;
        preview.presented(true, &mut clock).unwrap();
        assert!((clock.phase_seconds() - seconds).abs() < 1e-6);
        assert_eq!(clock.sample().request_generation, generation);
        assert!(!preview.presented(true, &mut clock).unwrap());
    }
    assert!((clock.time_seconds() - 8.42).abs() < 1e-6);
    preview.suspend_presentation();
    assert!(preview.soundtrack_cursor.is_none());
}

#[test]
fn local_behavior_seek_and_wrap_use_the_same_controls_without_changing_author() {
    let asset = mixed_effect();
    let mut view = EffectPreview::default();
    view.install_builtin_program(&asset).unwrap();
    let mut colors = Vec::new();
    for color in [[0., 0.5, 1.], [1., 0.25, 0.]] {
        let mut controls = EffectControls::default();
        controls
            .set_fire_simulation_flame_color(&asset, &asset.systems[1].id, color)
            .unwrap();
        colors.push(controls);
    }
    view.set_behavior_samples(Some(colors.into()));
    let first = TimeSample::from_ticks(0., 0).unwrap();
    let next = TimeSample::from_ticks(2., 1).unwrap();
    view.sample_at_phase(next, 1. / 60.).unwrap();
    assert_eq!(view.frame.fire[0].definition.flame.color, [1., 0.25, 0.]);
    view.sample_at_phase(first, 0.).unwrap();
    assert_eq!(view.frame.fire[0].definition.flame.color, [0., 0.5, 1.]);
    let wrapped = TimeSample::from_ticks(f64::from(asset.duration_ticks) + 2., 2).unwrap();
    view.sample_at_phase(wrapped, 1. / 60.).unwrap();
    assert_eq!(view.frame.fire[0].definition.flame.color, [1., 0.25, 0.]);
    assert_eq!(view.asset(), Some(&asset));
    view.set_behavior_samples(None);
    view.sample_at_phase(wrapped, 1. / 60.).unwrap();
    assert_eq!(
        view.frame.fire[0].definition.flame.color,
        asset.systems[1].fire().unwrap().flame.color
    );
}
