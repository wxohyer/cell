use super::*;
use asset_preview::material_inspector::{
    MaterialApplyRequest, MaterialAuthorVersion, MaterialSubmissionResult,
};
use cell_3d::asset::{AssetData, AssetDocument, MaterialModel};

pub(crate) fn fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller) = controller_fixture(name);
    let project = controller.current_project_id().unwrap();
    let initial = controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "material.glb".into()),
        Some(ProjectEntryRef::Project { id: project }),
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let asset = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Material)
        .unwrap()
        .id;
    let initial = controller.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    read(&mut controller, asset);
    (dir, controller, asset)
}
#[cfg(feature = "memory-authoring-test")]
pub(crate) fn editable_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller) = session_controller_fixture(name);
    // A standalone material needs no scene, prefab or model imports.
    let session = controller.session.clone().unwrap();
    let cursor = session.edit_cursor().unwrap();
    let (prepared, asset, _) =
        super::super::material_previews::tests::prepare_preview_resources(&mut controller, false);
    let result =
        pollster::block_on(session.accept_prepared_session_edit(prepared, cursor)).unwrap();
    assert_eq!(
        result.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    controller.refresh();
    let project = controller.current_project_id().unwrap();
    let initial = controller.open_document(project, asset);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|r| r.error_code.is_none()),
        "{outcomes:?}"
    );
    read(&mut controller, asset);
    (dir, controller, asset)
}

fn read(controller: &mut ProjectController, asset: AssetId) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller
        .material_author_frame(asset)
        .and_then(|frame| frame.author)
        .is_none()
    {
        controller.request_material_author(Some(asset));
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(
            Instant::now() < deadline,
            "{:?}",
            controller
                .material_author_frame(asset)
                .and_then(|frame| frame.error)
        );
        std::thread::yield_now();
    }
}
fn request(controller: &ProjectController, asset: AssetId, roughness: f64) -> MaterialApplyRequest {
    let author = controller
        .material_author_frame(asset)
        .unwrap()
        .author
        .unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    let mut parameters = material.model.base_parameters().unwrap();
    parameters.roughness = roughness;
    MaterialApplyRequest {
        version: MaterialAuthorVersion {
            project: author.project,
            asset,
            project_revision: author.project_revision,
            author_revision: author.document.revision,
        },
        target: scene_editor::ThreeDResourceAdapter::material_root_ref(asset),
        parameters,
    }
}
#[test]
fn material_author_controller_confirm_no_change_and_stale_revision_share_project_authority() {
    let (_dir, mut controller, asset) = fixture("MaterialAuthorController");
    let session = controller.session.clone().unwrap();
    let initial = session.history_state().unwrap();
    let before = controller
        .material_author_frame(asset)
        .unwrap()
        .author
        .unwrap()
        .clone();
    let candidate = request(&controller, asset, 0.27);
    assert_eq!(
        session.history_state().unwrap(),
        initial,
        "constructing Draft/request has no author effect"
    );
    assert_eq!(
        controller.material_author_frame(asset).unwrap().author,
        Some(&before)
    );
    let result = controller.apply_material_author(candidate.clone());
    assert!(result.error_code.is_none(), "{result:?}");
    assert!(
        drain_scene_tasks(&mut controller, result)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert!(matches!(
        controller.take_material_author_receipt(),
        Some((_, MaterialSubmissionResult::Applied))
    ));
    let history = session.history_state().unwrap();
    assert_eq!(history.undo_len, initial.undo_len + 1);
    read(&mut controller, asset);
    let same = request(&controller, asset, 0.27);
    let result = controller.apply_material_author(same);
    assert!(
        drain_scene_tasks(&mut controller, result)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert!(matches!(
        controller.take_material_author_receipt(),
        Some((_, MaterialSubmissionResult::NoChange))
    ));
    assert_eq!(session.history_state().unwrap(), history);
    let stale = controller.apply_material_author(candidate);
    assert!(stale.error_code.is_some());
    assert_eq!(session.history_state().unwrap(), history);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn material_author_confirmation_keeps_published_revision_and_accepts_exactly_one_session_edit() {
    let (_dir, mut controller, asset) = fixture("MaterialSessionConfirmation");
    let session = controller.session.clone().unwrap();
    let published = controller.document_revision.unwrap();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let candidate = request(&controller, asset, 0.33);
    let initial = controller.apply_material_author(candidate);
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.has_pending_operation()
        || controller.author_read_requested()
        || controller.background_read_in_flight()
    {
        if let Some(result) = controller.poll_async_without_publication() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        assert!(
            Instant::now() < deadline,
            "material session confirmation did not settle"
        );
        std::thread::yield_now();
    }
    assert_eq!(controller.document_revision, Some(published));
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published.value()
    );
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert!(session.has_unsaved_author_changes().unwrap());
    assert!(
        controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
    assert!(matches!(
        controller.take_material_author_receipt(),
        Some((_, MaterialSubmissionResult::Applied))
    ));

    let initial = controller.apply_material_author(request(&controller, asset, 0.33));
    assert!(initial.error_code.is_none(), "{initial:?}");
    while controller.has_pending_operation() || controller.author_read_requested() {
        if let Some(result) = controller.poll_async_without_publication() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert!(matches!(
        controller.take_material_author_receipt(),
        Some((_, MaterialSubmissionResult::NoChange))
    ));

    // These completions must drive their own author reload. No repeated view
    // request is issued to hide an unretired snapshot after Undo/Redo or Save.
    fn settle_without_view_request(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) {
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.author_read_requested()
            || controller.background_read_in_flight()
        {
            if let Some(result) = controller.poll_async_without_publication() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                Instant::now() < deadline,
                "receipt did not reload material author"
            );
            std::thread::yield_now();
        }
    }
    fn assert_fresh(
        controller: &ProjectController,
        asset: AssetId,
    ) -> cell_project::ProjectAuthorDocument {
        let session = controller.session.as_ref().unwrap();
        let live = pollster::block_on(session.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: controller.document_revision.unwrap(),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        ))
        .unwrap();
        assert_eq!(controller.cached_material_author(asset), Some(&live));
        live
    }
    let initial = controller.execute(ProjectCommand::Undo, "撤销材质", Default::default());
    settle_without_view_request(&mut controller, initial);
    let undone = assert_fresh(&controller, asset);
    assert_eq!(undone.document.revision, 0);
    let initial = controller.execute(ProjectCommand::Redo, "重做材质", Default::default());
    settle_without_view_request(&mut controller, initial);
    let redone = assert_fresh(&controller, asset);
    assert!(redone.document.dirty);
    assert_ne!(undone.document.bytes, redone.document.bytes);
    let initial = controller.save_project();
    settle_without_view_request(&mut controller, initial);
    let saved = assert_fresh(&controller, asset);
    assert!(!saved.document.dirty);
    assert_eq!(saved.document.bytes, redone.document.bytes);
    assert!(saved.project_revision.value() > published.value());
}
#[test]
fn material_author_late_applied_is_consumed_after_material_view_retires() {
    let (_dir, mut controller, asset) = fixture("MaterialLateApplied");
    let session = controller.session.clone().unwrap();
    let before = session.history_state().unwrap();
    let candidate = request(&controller, asset, 0.18);
    let release = controller.pause_writer_for_test();
    let initial = controller.apply_material_author(candidate);
    assert!(initial.error_code.is_none());
    controller.active_document = None; // Retire the view while keeping its confirmed write alive.
    controller.request_material_author(None);
    release.send(()).unwrap();
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    assert!(controller.active_document().is_none());
    assert!(matches!(
        controller.take_material_author_receipt(),
        Some((_, MaterialSubmissionResult::Applied))
    ));
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let author = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: revision,
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    assert!(matches!(material.model, MaterialModel::Pbr { roughness, .. } if roughness == 0.18));
}
#[test]
fn material_author_read_only_session_shows_current_parameters_and_rejects_confirm() {
    let (dir, mut owner, asset) = fixture("MaterialAuthorReadOnly");
    let initial = owner.save_project();
    let results = drain_scene_tasks(&mut owner, initial);
    assert!(
        results.iter().all(|result| result.error_code.is_none()),
        "{results:?}"
    );
    let mut reader = ProjectController::new();
    let initial = reader
        .apply_startup(DesktopProjectStartup::parse(
            Some(dir.path().join("MaterialAuthorReadOnly.cell").as_os_str()),
            Some(std::ffi::OsStr::new("read-only")),
        ))
        .unwrap();
    assert!(complete_task(&mut reader, initial).error_code.is_none());
    let initial = reader.open_document(reader.current_project_id().unwrap(), asset);
    assert!(
        drain_scene_tasks(&mut reader, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    read(&mut reader, asset);
    let frame = reader.material_author_frame(asset).unwrap();
    assert!(!frame.writable);
    assert!(frame.author.is_some());
    let history = reader.session.as_ref().unwrap().history_state().unwrap();
    let candidate = request(&reader, asset, 0.11);
    assert!(reader.apply_material_author(candidate).error_code.is_some());
    assert_eq!(
        reader.session.as_ref().unwrap().history_state().unwrap(),
        history
    );
    assert!(owner.has_project_write_access());
}
/// Explicit Native QA artifact generator. Uses the same provider/import commands as the GUI.
#[test]
#[ignore = "writes the controlled Native MaterialQA project for real-window acceptance"]
fn material_author_generate_native_qa_project() {
    let root = std::path::Path::new(
        "/Volumes/App/codex/Cell-raytrace-qa/rt5/material-app/MaterialQA.cell",
    );
    assert!(
        !root.exists(),
        "preserve existing QA author edits: {}",
        root.display()
    );
    let mut controller = ProjectController::new();
    let initial = controller.create_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    assert!(complete_task(&mut controller, initial).error_code.is_none());
    let project = controller.current_project_id().unwrap();
    let png = include_bytes!("../../../fixtures/import-checker.png");
    let mut json = serde_json::to_vec(&serde_json::json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
        "materials":[{"name":"PaintQA","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1.0],"metallicFactor":0.2,"roughnessFactor":0.6,"baseColorTexture":{"index":0}}}],
        "textures":[{"source":0}],"images":[{"bufferView":2,"mimeType":"image/png"}],
        "buffers":[{"byteLength":60+png.len()}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24},{"buffer":0,"byteOffset":60,"byteLength":png.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}]
    })).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bin: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bin.extend(
        [0_f32, 0., 1., 0., 0., 1.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    bin.extend(png);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(0x4E4F534A_u32.to_le_bytes());
    bytes.extend(json);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(0x004E4942_u32.to_le_bytes());
    bytes.extend(bin);
    let initial = controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(bytes, "MaterialQA.glb".into()),
        Some(ProjectEntryRef::Project { id: project }),
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let catalog = controller.current_catalog().unwrap();
    let material = catalog
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Material)
        .unwrap();
    let texture = catalog
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Texture)
        .unwrap();
    let initial = controller.open_document(project, material.id);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    read(&mut controller, material.id);
    let author = controller
        .material_author_frame(material.id)
        .unwrap()
        .author
        .unwrap();
    let AssetData::Material(body) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    assert_eq!(body.textures.len(), 1);
    assert_eq!(body.textures[0].texture.asset, texture.id);
    let report = serde_json::json!({"project":project.to_string(),"path":root,"material":material.id.to_string(),"material_path":material.path.as_str(),"texture":texture.id.to_string(),"texture_path":texture.path.as_str(),"texture_bindings":body.textures.len(),"texture_reference_kind":if body.textures[0].texture.revision.is_some() {"pinned"} else {"floating"},"author_revision":author.document.revision,"project_revision":author.project_revision.value()});
    std::fs::write(
        root.parent().unwrap().join("qa-project.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
#[test]
fn material_author_and_saved_preview_progress_together_after_confirm_and_save() {
    let (_dir, mut controller, asset) = fixture("MaterialPreviewAuthorPriority");
    controller.clear_model_preview();
    fn settle(controller: &mut ProjectController, asset: AssetId) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation()
            || controller.material_preview_data(asset).is_none()
            || controller
                .material_author_frame(asset)
                .and_then(|frame| frame.author)
                .is_none()
        {
            controller.request_material_author(Some(asset));
            controller.request_material_preview(asset, None);
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                Instant::now() < deadline,
                "author_requested={} root_pending={} scene_refresh={} author_frame={} document_revision={:?} preview_error={:?} preview_pending={} model_pending={} preview={} live_pr={:?}",
                controller.material_author_read_requested(),
                controller.tasks.is_pending(),
                controller.scene.refresh_requested,
                controller
                    .material_author_frame(asset)
                    .and_then(|frame| frame.author)
                    .is_some(),
                controller.document_revision,
                controller.material_preview_error(asset),
                controller.material_previews.is_pending(),
                controller.model_previews.is_pending(),
                controller.material_previews.debug_state(),
                controller
                    .session
                    .as_ref()
                    .unwrap()
                    .current_explorer_snapshot()
                    .map(|snapshot| snapshot.generation)
            );
            std::thread::yield_now();
        }
    }
    fn roughness(controller: &ProjectController, asset: AssetId) -> f64 {
        let data = controller.material_preview_data(asset).unwrap();
        let MaterialModel::Pbr { roughness, .. } =
            data.material.materials[&data.material.root].model
        else {
            panic!()
        };
        roughness
    }
    settle(&mut controller, asset);
    let original_roughness = roughness(&controller, asset);
    let original_preview = controller.material_preview_data(asset).unwrap();
    let candidate = request(&controller, asset, 0.35);
    let result = controller.apply_material_author(candidate);
    assert!(result.error_code.is_none(), "{result:?}");
    settle(&mut controller, asset);
    // Accepted author parameters are intentionally absent from the saved preview.
    assert_eq!(roughness(&controller, asset), original_roughness);
    assert!(
        Arc::ptr_eq(
            &original_preview,
            &controller.material_preview_data(asset).unwrap(),
        ),
        "an unchanged saved resource key must keep its immutable preview"
    );
    eprintln!(
        "stage save; preview={}",
        controller.material_previews.debug_state()
    );
    let initial = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    settle(&mut controller, asset);
    assert_eq!(roughness(&controller, asset), 0.35);
    eprintln!(
        "stage undo save; preview={}",
        controller.material_previews.debug_state()
    );
    fn oracle(controller: &ProjectController, asset: AssetId, expected: f64, dirty: Option<bool>) {
        let session = controller.session.clone().unwrap();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let live = pollster::block_on(session.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: revision,
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        ))
        .unwrap();
        assert_eq!(
            controller
                .material_author_frame(asset)
                .unwrap()
                .author
                .unwrap(),
            &live
        );
        let AssetData::Material(material) =
            AssetDocument::decode(&live.document.bytes).unwrap().data
        else {
            panic!()
        };
        assert!(
            matches!(material.model, MaterialModel::Pbr { roughness, .. } if roughness == expected),
            "live={:?}; history={:?}",
            material.model,
            session.history_state()
        );
        if let Some(dirty) = dirty {
            assert_eq!(live.document.dirty, dirty);
        }
    }
    let result = controller.execute(ProjectCommand::Undo, "撤销保存发布", Default::default());
    assert!(result.error_code.is_none());
    settle(&mut controller, asset);
    assert_eq!(roughness(&controller, asset), original_roughness);
    oracle(&controller, asset, 0.35, Some(true));
    let result = controller.execute(ProjectCommand::Undo, "撤销材质参数", Default::default());
    assert!(result.error_code.is_none());
    settle(&mut controller, asset);
    assert_eq!(roughness(&controller, asset), original_roughness);
    oracle(&controller, asset, original_roughness, None);
    let result = controller.execute(ProjectCommand::Redo, "重做材质参数", Default::default());
    assert!(result.error_code.is_none());
    settle(&mut controller, asset);
    assert_eq!(roughness(&controller, asset), original_roughness);
    oracle(&controller, asset, 0.35, Some(true));
    let result = controller.execute(ProjectCommand::Redo, "重做保存发布", Default::default());
    assert!(result.error_code.is_none());
    settle(&mut controller, asset);
    assert_eq!(roughness(&controller, asset), 0.35);
    oracle(&controller, asset, 0.35, Some(false));
}
