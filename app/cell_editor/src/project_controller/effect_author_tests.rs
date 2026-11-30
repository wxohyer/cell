use super::*;
use crate::project_controller::tests::{controller_fixture, drain_scene_tasks};
use cell_3d::asset::*;
use cell_project::{
    CandidateAssetKey, ImportAssetTarget, ImportBudget, ImportCandidateAsset, ImportCandidateBlob,
    ImportCandidateGraph,
};
use std::time::{Duration, Instant};

fn read(controller: &mut ProjectController, asset: AssetId, lease: EffectViewLease) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        controller.request_effect_author(Some(asset), lease);
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        if controller
            .effect_author_frame(asset)
            .is_some_and(|frame| frame.author.is_some() && !frame.pending)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Effect author read failed: {:?}",
            controller.effect_author_frame(asset).and_then(|f| f.error)
        );
        std::thread::yield_now();
    }
}
fn fixture(
    name: &str,
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    EffectViewLease,
) {
    let (dir, mut controller) = controller_fixture(name);
    let session = controller.session.clone().unwrap();
    let project = session.manifest().project_id;
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    pollster::block_on(async {
        let context = OperationContext::default();
        let run = session
            .begin_import(
                ImportBudget {
                    chunk_bytes: 16,
                    total_bytes: 16,
                    chunks: 1,
                },
                revision,
                context.clone(),
            )
            .await
            .unwrap();
        let blob = session
            .stage_import_blob(&run, &[255; 16], context.clone())
            .await
            .unwrap();
        let texture = AssetDocument::new(AssetData::Texture(TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: blob.blob_id(),
                len: 16,
            }],
            mips: vec![TextureMip {
                width: 2,
                height: 2,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 16,
                }],
            }],
        }));
        let texture_key = CandidateAssetKey::new("texture").unwrap();
        let effect = serde_json::to_vec(&serde_json::json!({"schema_id":"cell.effect","schema_version":1,"data":{"kind":"effect","value":{
            "name":"Editable effect","profile":"teaching_v1","tick_rate":120,"duration_ticks":120,"play_mode":"periodic","seed":1,
            "resources":[{"id":"texture","kind":"texture","source":{"alias":"texture"}}],
            "anchors":[{"id":"root","preview_transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]}}],"paths":[],"emitters":[],
            "surfaces":[{"id":"surface","anchor":"root","transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]},"window":[0,120],"geometry":{"kind":"quad","size":[1,1]},"output":{"texture":"texture","blend":"alpha","intensity":1},"color_over_phase":[{"u":0,"value":[0,0,1,0]},{"u":1,"value":[0,0,1,1]}],"scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}]}]
        }}})).unwrap();
        let candidate = scene_editor::effect_import_candidate(
            &effect,
            CandidateAssetKey::new("effect").unwrap(),
            db::AssetPath::new("Editable.celleffect").unwrap(),
            &std::collections::BTreeMap::from([(
                "texture".into(),
                ImportAssetTarget::candidate(texture_key.clone()),
            )]),
        )
        .unwrap();
        let seal = session.seal_import(&run, context.clone()).await.unwrap();
        let graph = ImportCandidateGraph {
            assets: vec![
                ImportCandidateAsset {
                    key: texture_key,
                    kind: AssetKind::Texture,
                    path: db::AssetPath::new("White.celltexture").unwrap(),
                    display_name: "White".into(),
                    tags: Default::default(),
                    document: texture.encode().unwrap(),
                    blobs: vec![ImportCandidateBlob {
                        role: "pixels".into(),
                        blob,
                    }],
                    bindings: Default::default(),
                },
                candidate,
            ],
            ..Default::default()
        };
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                ProjectEntryRef::Project { id: project },
                "Import Effect fixture".into(),
                revision,
                context,
            )
            .await
            .unwrap();
        #[cfg(feature = "memory-authoring-test")]
        if let Some(cursor) = session.author_cursor().unwrap() {
            let accepted = session
                .accept_prepared_session_edit(prepared, cursor)
                .await
                .unwrap();
            let outcome = controller.apply_session_history(
                (project, session.clone()),
                "Import Effect fixture".into(),
                Ok(accepted),
                None,
                None,
                Default::default(),
            );
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            return;
        }
        let result = session.apply_prepared(prepared).await.unwrap();
        let outcome = controller.apply_task_event(ProjectTaskEvent::CommandCompleted {
            result,
            label: "Import Effect fixture".into(),
            effects: Default::default(),
        });
        assert!(outcome.error_code.is_none(), "{outcome:?}");
    });
    let asset = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == scene_editor::effect_asset_kind())
        .unwrap()
        .id;
    let initial = controller.open_document(project, asset);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let lease = EffectViewLease {
        owner: eui::WidgetId::new_v4(),
        generation: 1,
    };
    read(&mut controller, asset, lease);
    (dir, controller, asset, lease)
}
fn request(controller: &ProjectController, asset: AssetId, seed: u32) -> EffectApplyRequest {
    let frame = controller.effect_author_frame(asset).unwrap();
    let author = frame.author.unwrap();
    let AssetData::Effect(mut definition) =
        AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    definition.seed = seed;
    EffectApplyRequest {
        version: EffectAuthorVersion {
            project: author.project,
            asset,
            project_revision: author.project_revision,
            author_revision: author.document.revision,
        },
        lease: frame.lease,
        original_hash: db::BlobId::for_bytes(&author.document.bytes),
        definition,
    }
}
#[test]
fn effect_author_confirm_once_noop_save_reopen_and_stale_cursor() {
    let (dir, mut controller, asset, lease) = fixture("EffectAuthorRoundtrip");
    let session = controller.session.clone().unwrap();
    let history = session.history_state().unwrap();
    let frozen = request(&controller, asset, 1234);
    let old = frozen.clone();
    let initial = controller.apply_effect_author(frozen);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    read(&mut controller, asset, lease);
    let AssetData::Effect(accepted) = AssetDocument::decode(
        &controller
            .cached_effect_author(asset)
            .unwrap()
            .document
            .bytes,
    )
    .unwrap()
    .data
    else {
        panic!()
    };
    assert_eq!(accepted.seed, 1234);
    assert!(
        controller
            .cached_effect_author(asset)
            .unwrap()
            .document
            .dirty
    );
    let stale = controller.apply_effect_author(old);
    assert_eq!(
        stale.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))
    );
    let after = session.history_state().unwrap();
    let unchanged = request(&controller, asset, 1234);
    let initial = controller.apply_effect_author(unchanged);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(session.history_state().unwrap(), after);
    assert!(matches!(
        controller.take_effect_author_receipt().unwrap().2,
        EffectSubmissionResult::NoChange
    ));
    let initial = controller.save_project();
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    drop(controller);
    drop(session);
    let mut reopened = ProjectController::new();
    let initial = reopened.open_project(ProjectSelection::NativePath(
        dir.path()
            .join("EffectAuthorRoundtrip.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    let outcomes = drain_scene_tasks(&mut reopened, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let project = reopened.current_project_id().unwrap();
    let initial = reopened.open_document(project, asset);
    drain_scene_tasks(&mut reopened, initial);
    read(&mut reopened, asset, lease);
    let author = reopened.cached_effect_author(asset).unwrap();
    let AssetData::Effect(effect) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    assert_eq!(effect.seed, 1234);
    assert!(!author.document.dirty);
}
