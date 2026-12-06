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
        "../../../three_d/src/effects/fixtures/campfire.celleffect"
    ))
    .unwrap()
    .data
    else {
        panic!("营火样本属于 Effect");
    };
    let mut preview = EffectPreview::default();
    preview.set_author_candidate(version, 1, &effect).unwrap();
    assert!(preview.is_ready());
    assert!(preview.source.is_none());
    effect.fire.as_mut().unwrap().buoyancy = 7.5;
    preview.set_author_candidate(version, 2, &effect).unwrap();
    assert!(preview.fire.is_some());
    assert!(preview.source.is_none());
}
use cell_3d::projection::ResourceVersion;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use serde_json::json;
use std::collections::BTreeMap;

fn fixture() -> Arc<AssetResourceSnapshot> {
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
        "paths":[],"emitters":[],"surfaces":[{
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
