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
        project: SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(7),
        scene_asset: SystemIdGenerator.generate(),
        author_revision: 3,
        author_dirty: false,
        scene: SceneDocument::new("Clock"),
        resources: Default::default(),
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
        blocks: Default::default(),
        current_versions: Default::default(),
        projection: Default::default(),
        stats: Default::default(),
    });
    let author_before = snapshot.scene.clone();
    for deltas in [
        vec![1. / 30.; 30],
        vec![1. / 60.; 60],
        vec![1. / 120.; 120],
        vec![0.04, 0.1, 0.11, 0.25, 0.2, 0.2, 0.1],
    ] {
        let id = WidgetId::new_v4();
        let mut documents = EditorDocuments::new(id);
        let mut preview = ScenePreview::default();
        preview.set_animation_clip(Some(clip_version));
        preview.play_animation();
        documents.records.insert(
            "clock".into(),
            Record {
                asset: snapshot.scene_asset,
                root: id,
                surface: Surface::Scene {
                    image: ExternalImageId::new(),
                    ids: SceneCanvasIds {
                        viewport: id,
                        tools: id,
                        import_button: id,
                        write_buttons: [id; 4],
                        transform_tools: id,
                        navigation: id,
                    },
                    commands: vec![],
                    toolbar: id,
                    preview,
                    snapshot: Some(snapshot.clone()),
                },
            },
        );
        documents.active = Some("clock".into());
        for delta in deltas {
            documents.tick_scene_animation(delta).unwrap();
        }
        let time = |documents: &EditorDocuments| {
            let Surface::Scene { preview, .. } = &documents.records["clock"].surface else {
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
