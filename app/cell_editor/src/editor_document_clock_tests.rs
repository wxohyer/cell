use super::*;
use cell_3d::{animation::*, asset::LocalId, document::SceneDocument, projection::ResourceVersion};
use cell_id::{IdGeneratorExt, SystemIdGenerator};

#[test]
fn scene_document_clock_uses_elapsed_time_and_stops_for_inactive_or_paused_views() {
    let clip_version = ResourceVersion {
        asset: SystemIdGenerator.generate(),
        revision: SystemIdGenerator.generate(),
    };
    let snapshot = Arc::new(scene_editor::SceneResourceSnapshot {
        provenance: None,
        project_revision: cell_project::ProjectRevision::new(7),
        author_revision: 3,
        author_dirty: false,
        stats: Default::default(),
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            residency_generation: 0,
            readiness: Default::default(),
            project: SystemIdGenerator.generate(),
            scene_asset: SystemIdGenerator.generate(),
            scene: SceneDocument::new("Clock"),
            resources: Default::default(),
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: [(
                clip_version,
                Arc::new(AnimationAsset {
                    clip: AnimationClip {
                        name: "Cycle".into(),
                        duration: 8.,
                        tracks: vec![NodeAnimationTrack {
                            node: LocalId::new("clock-node").unwrap(),
                            translation: Some(AnimationChannel {
                                interpolation: Interpolation::Linear,
                                components: 3,
                                times: vec![0., 8.],
                                values: vec![0., 0., 0., 8., 0., 0.],
                                in_tangents: None,
                                out_tangents: None,
                            }),
                            rotation: None,
                            scale: None,
                        }],
                    },
                }),
            )]
            .into(),
            gaussians: Default::default(),
            audios: Default::default(),
            blocks: Default::default(),
            current_versions: Default::default(),
            projection: Default::default(),
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    });
    let author_before = snapshot.scene.clone();
    for deltas in [
        vec![1. / 30.; 30],
        vec![1. / 60.; 60],
        vec![1. / 120.; 120],
        vec![0.04, 0.1, 0.11, 0.25, 0.2, 0.2, 0.1],
        vec![0.75, 0.25],
    ] {
        let id = WidgetId::new_v4();
        let mut documents = EditorDocuments::new(id);
        let mut preview = ScenePreview::default();
        let scene_parts = scene_editor_frontend::scene_document_view::SceneViewParts::new();
        preview.set_animation_clip(Some(clip_version));
        preview.play_animation();
        documents.records.insert(
            "clock".into(),
            Record {
                #[cfg(not(target_arch = "wasm32"))]
                document_view: None,
                kind: EditorKind::Scene,
                asset: snapshot.scene_asset,
                root: id,
                title: "Clock fixture".into(),
                blueprint_metadata_context: None,
                blueprint_metadata_definition: None,
                ui_observation: None,
                spatial: None,
                surface: Surface::Scene(Box::new(SceneDocumentView {
                    image: ExternalImageId::new(),
                    ids: SceneCanvasIds {
                        viewport: id,
                        create_menu: id,
                        tools: id,
                        display_panel: id,
                        display_collapse: id,
                        display_toggle: id,
                        display_reset: id,
                        import_button: id,
                        write_buttons: [id; 4],
                        transform_tools: id,
                        navigation: id,
                        timeline: id,
                        time_label: id,
                        playback_speed: id,
                        playback_loop: id,
                    },
                    commands: vec![],
                    document_template: scene_parts.document_template,
                    toolbar_template: scene_parts.toolbar_template,
                    display_controls: scene_display::DisplayControls::new().1,
                    toolbar: id,
                    preview,
                    snapshot: Some(snapshot.clone()),
                })),
            },
        );
        documents.active = Some("clock".into());
        for delta in deltas {
            documents.tick_scene_animation(delta).unwrap();
        }
        let time = |documents: &EditorDocuments| {
            let Some(SceneDocumentView { preview, .. }) =
                documents.records["clock"].surface.scene()
            else {
                panic!()
            };
            preview.animation_time_for_test().unwrap()
        };
        assert!(
            (time(&documents) - 1.).abs() < 1e-5,
            "clock depends on frame rate: {}",
            time(&documents)
        );
        let before = time(&documents);
        documents.active = None;
        documents.tick_scene_animation(0.2).unwrap();
        assert_eq!(time(&documents), before);
        documents.active = Some("clock".into());
        documents.pause_scene_animation().unwrap();
        documents.tick_scene_animation(0.2).unwrap();
        assert_eq!(time(&documents), before);
        assert_eq!(snapshot.scene, author_before);
        assert_eq!(snapshot.author_revision, 3);
        assert!(!snapshot.author_dirty);
    }
}

fn playback_fixture() -> scene_editor::SceneResourceSnapshot {
    let make_clip = |name: &str, duration: f64| {
        let version = ResourceVersion {
            asset: SystemIdGenerator.generate(),
            revision: SystemIdGenerator.generate(),
        };
        (
            version,
            Arc::new(AnimationAsset {
                clip: AnimationClip {
                    name: name.into(),
                    duration,
                    tracks: vec![NodeAnimationTrack {
                        node: LocalId::new("clock-node").unwrap(),
                        translation: Some(AnimationChannel {
                            interpolation: Interpolation::Linear,
                            components: 3,
                            times: vec![0., duration],
                            values: vec![0., 0., 0., duration, 0., 0.],
                            in_tangents: None,
                            out_tangents: None,
                        }),
                        rotation: None,
                        scale: None,
                    }],
                },
            }),
        )
    };
    let animations: BTreeMap<_, _> = [make_clip("Cycle_720", 8.), make_clip("Intake", 2.)].into();
    let current_versions = animations.keys().map(|v| (v.asset, *v)).collect();
    scene_editor::SceneResourceSnapshot {
        provenance: None,
        project_revision: cell_project::ProjectRevision::new(7),
        author_revision: 3,
        author_dirty: false,
        stats: Default::default(),
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            residency_generation: 0,
            readiness: Default::default(),
            project: SystemIdGenerator.generate(),
            scene_asset: SystemIdGenerator.generate(),
            scene: SceneDocument::new("Playback"),
            resources: Default::default(),
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations,
            gaussians: Default::default(),
            audios: Default::default(),
            blocks: Default::default(),
            current_versions,
            projection: Default::default(),
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    }
}

#[test]
fn scene_non_looping_end_holds_last_frame_then_play_restarts() {
    let snapshot = playback_fixture();
    let author = snapshot.scene.clone();
    let mut preview = ScenePreview::default();
    preview.ensure_first_animation(&snapshot).unwrap();
    preview.set_looping(&snapshot, false).unwrap();
    preview.play_animation();
    preview.update_animation(&snapshot, 8.).unwrap();
    assert!(!preview.is_animation_playing());
    assert!((preview.playback_position().0 - 479. / 60.).abs() < 1e-10);
    preview.play_animation();
    assert_eq!(preview.playback_position().0, 0.);
    preview.update_animation(&snapshot, 0.125).unwrap();
    assert_eq!(preview.playback_position().0, 0.125);
    assert_eq!(snapshot.scene, author);
    assert_eq!(snapshot.author_revision, 3);
    assert!(!snapshot.author_dirty);
}

#[test]
fn scene_clip_switch_preserves_loop_and_speed_controls() {
    let snapshot = playback_fixture();
    let mut preview = ScenePreview::default();
    preview.ensure_first_animation(&snapshot).unwrap();
    preview.set_looping(&snapshot, false).unwrap();
    preview.set_speed(&snapshot, 0.5).unwrap();
    assert_eq!(preview.next_animation_clip(&snapshot).unwrap(), "Intake");
    preview.play_animation();
    preview.update_animation(&snapshot, 0.5).unwrap();
    assert_eq!(preview.playback_position(), (0.25, 2.));
    preview.update_animation(&snapshot, 4.).unwrap();
    assert!(
        !preview.is_animation_playing(),
        "clip switch reset the non-looping control"
    );
    assert!((preview.playback_position().0 - 119. / 60.).abs() < 1e-10);
    preview.play_animation();
    preview.update_animation(&snapshot, 0.5).unwrap();
    assert_eq!(
        preview.playback_position().0,
        0.25,
        "clip switch reset speed"
    );
}
