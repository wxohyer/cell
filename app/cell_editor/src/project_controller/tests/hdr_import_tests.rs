use super::*;
use cell_3d::{
    asset::{AssetData, AssetDocument, PixelFormat},
    import_record::{IMPORT_RECORD_KIND, ImportRecord},
};
fn source() -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
    bytes
}
fn file() -> cell_project::ProjectImportFile {
    cell_project::ProjectImportFile {
        name: "Studio.hdr".into(),
        bytes: source(),
    }
}
fn plan(c: &ProjectController) -> super::super::hdr_imports::HdrTextureImportRequest {
    let p = c.current_project_id().unwrap();
    c.plan_hdr_texture_import(p, ProjectEntryRef::Project { id: p }, file())
        .unwrap()
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn hdr_import_joins_unpublished_author_state_once_without_publishing_other_edits() {
    let (dir, mut controller) = controller_fixture("HdrAuthorImport");
    let project = controller.current_project_id().unwrap();
    let outcome = controller.execute(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Unpublished".into(),
        },
        "尚未发布的目录",
        Default::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, outcome)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let session = controller.session.clone().unwrap();
    let cursor = session.edit_cursor().unwrap();
    assert!(!session.session_is_fully_published(project, cursor).unwrap());
    let head_path = dir.path().join("HdrAuthorImport.cell/.cell/HEAD.json");
    let head = std::fs::read(&head_path).unwrap();
    let history = session.history_state().unwrap();
    let request = plan(&controller);
    assert_eq!(request.author_cursor, Some(cursor));
    let published_revision = request.revision;
    let outcome = controller.import_hdr_texture_request(request);
    let replies = drain_scene_tasks(&mut controller, outcome);
    assert!(
        replies.iter().all(|r| r.error_code.is_none()),
        "{replies:?}"
    );
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published_revision.value()
    );
    assert_eq!(session.current_catalog().unwrap().assets.len(), 2);
    assert_eq!(std::fs::read(head_path).unwrap(), head);
    assert!(
        !session
            .session_is_fully_published(project, session.edit_cursor().unwrap())
            .unwrap()
    );
}
#[test]
fn hdr_import_controller_picker_and_headless_path_publish_source_pair_and_name_once() {
    let (_dir, mut controller) = controller_fixture("HdrImportApp");
    let before = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let request = plan(&controller);
    let source_identity = request.options.source.clone();
    let target = request.target.clone();
    let result = controller.import_hdr_texture_request(request);
    assert!(
        drain_scene_tasks(&mut controller, result)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let session = controller.session.as_ref().unwrap();
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    let catalog = session.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    let texture = catalog
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Texture)
        .unwrap();
    let record = catalog
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Custom(IMPORT_RECORD_KIND.into()))
        .unwrap();
    assert_eq!(texture.path, target.texture_path);
    assert_eq!(record.path, target.record_path);
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let read = |asset: db::AssetId, revision_asset: db::AssetRevisionId| {
        pollster::block_on(session.read_resource_blob(
            ProjectResourceBlobRequest {
                project: catalog.project_id,
                asset,
                revision: revision_asset,
                role: "content".into(),
                max_bytes: 1024 * 1024,
                expected_project_revision: Some(revision),
            },
            OperationContext::default(),
        ))
        .unwrap()
        .bytes
    };
    let AssetData::Texture(t) =
        AssetDocument::decode(&read(texture.id, texture.current_revision.unwrap()))
            .unwrap()
            .data
    else {
        panic!()
    };
    assert_eq!(t.format, PixelFormat::Rgba16Float);
    let r = ImportRecord::decode(&read(record.id, record.current_revision.unwrap())).unwrap();
    assert_eq!(r.sources[0].source, source_identity);
    assert_eq!(r.sources[0].digest, db::BlobId::for_bytes(&source()));
    assert_eq!(r.references()[0].asset, texture.id);
    assert_eq!(r.references()[0].revision, texture.current_revision);
    let second = plan(&controller);
    assert_eq!(second.target.texture_path.as_str(), "Studio 2.celltexture");
    assert_eq!(second.target.record_path.as_str(), "Studio 2.cellimport");
    let project = controller.current_project_id().unwrap();
    let selected = crate::image_file_picker::SelectedImages {
        project,
        destination: ProjectEntryRef::Project { id: project },
        files: vec![file()],
    };
    let result = controller.import_selected_hdr_texture(selected);
    assert!(
        drain_scene_tasks(&mut controller, result)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    assert_eq!(controller.current_catalog().unwrap().assets.len(), 4);
}
#[test]
fn hdr_import_controller_rejects_stale_frozen_revision_without_rebase() {
    let (_dir, mut controller) = controller_fixture("HdrStalePlan");
    let request = plan(&controller);
    let project = controller.current_project_id().unwrap();
    let result = controller.execute(
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Other".into(),
        },
        "目录变化",
        Default::default(),
    );
    drain_scene_tasks(&mut controller, result);
    let before = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let result = controller.import_hdr_texture_request(request);
    let results = drain_scene_tasks(&mut controller, result);
    assert!(results.iter().any(|r| r.error_code.is_some()));
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        before
    );
    assert!(controller.current_catalog().unwrap().assets.is_empty());
}
#[test]
fn hdr_import_controller_late_applied_updates_project_after_view_retirement() {
    let (_dir, mut controller) = controller_fixture("HdrLateView");
    let request = plan(&controller);
    let release = controller.pause_writer_for_test();
    let result = controller.import_hdr_texture_request(request);
    controller.active_document = None;
    release.send(()).unwrap();
    let results = drain_scene_tasks(&mut controller, result);
    assert!(results.iter().all(|r| r.error_code.is_none()));
    assert_eq!(controller.current_catalog().unwrap().assets.len(), 2);
    assert!(controller.active_document().is_none());
}
#[test]
fn hdr_import_controller_cancel_drains_original_task_without_publishing() {
    let (_dir, mut controller) = controller_fixture("HdrCancelTask");
    let request = plan(&controller);
    let before = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let release = controller.pause_writer_for_test();
    let outcome = controller.import_hdr_texture_request(request);
    assert!(controller.cancel_hdr_texture_import());
    release.send(()).unwrap();
    let results = drain_scene_tasks(&mut controller, outcome);
    assert!(results.iter().any(|r| r.error_code.is_some()));
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        before
    );
    assert!(controller.current_catalog().unwrap().assets.is_empty());
    assert!(!controller.cancel_hdr_texture_import());
}
#[test]
fn hdr_imported_texture_image_consumer_is_derived_and_save_reopen_keeps_canonical_source() {
    let (dir, mut controller) = controller_fixture("HdrDisplayApp");
    let request = plan(&controller);
    let outcome = controller.import_hdr_texture_request(request);
    assert!(
        drain_scene_tasks(&mut controller, outcome)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let catalog = controller.current_catalog().unwrap();
    let texture = catalog
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Texture)
        .unwrap();
    let asset = texture.id;
    let saved_revision = texture.current_revision.unwrap();
    let before = catalog.revisions[&saved_revision].blobs.clone();
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    controller.set_visible_images(&[asset]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.image_preview(asset).is_none() {
        controller.poll_async();
        assert!(
            controller.image_preview_error(asset).is_none(),
            "{:?}",
            controller.image_preview_error(asset)
        );
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let preview = controller.image_preview(asset).unwrap();
    assert_eq!(preview.source_size, (2, 1));
    assert!(preview.note.contains("Reinhard"));
    assert!(preview.note.contains("Asset"));
    assert!(preview.note.contains(&saved_revision.to_string()));
    assert_eq!(preview.preview.pixels[0], 213);
    assert_eq!(preview.preview.pixels.len(), 8);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    assert_eq!(
        controller.current_catalog().unwrap().revisions[&saved_revision].blobs,
        before
    );
    let outcome = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, outcome)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    let outcome = controller.close_project();
    assert!(outcome.error_code.is_none());
    let outcome = controller.open_project_path_with_access(
        &dir.path().join("HdrDisplayApp.cell"),
        "重开HDR",
        ProjectAccessMode::Writable,
    );
    assert!(
        drain_scene_tasks(&mut controller, outcome)
            .iter()
            .all(|r| r.error_code.is_none())
    );
    assert_eq!(
        controller.current_catalog().unwrap().revisions[&saved_revision].blobs,
        before
    );
    controller.set_visible_images(&[asset]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.image_preview(asset).is_none() {
        controller.poll_async();
        assert!(
            controller.image_preview_error(asset).is_none(),
            "{:?}",
            controller.image_preview_error(asset)
        );
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(
        controller.image_preview(asset).unwrap().preview.pixels[0],
        213
    );
}
