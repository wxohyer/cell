//! Opt-in native acceptance for the FourStroke V3 course, using the production browser path.
use super::*;

fn until(
    host: &mut ProjectController,
    description: &str,
    mut ready: impl FnMut(&mut ProjectController) -> bool,
) {
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while !ready(host) {
        if let Some(result) = host.poll_async() {
            assert!(result.error_code.is_none(), "{description}: {result:?}");
        }
        assert!(std::time::Instant::now() < until, "{description} timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "requires CELL_FOURSTROKE_PREVIEW_PROJECT pointing to the FourStroke course"]
fn fourstroke_v3_browser_previews_read_only() {
    let path =
        std::path::PathBuf::from(std::env::var_os("CELL_FOURSTROKE_PREVIEW_PROJECT").unwrap());
    let local = tempfile::tempdir().unwrap();
    let mut host = ProjectController::new();
    host.set_product_user_state_provider_for_test(local.path().join("user"));
    let start =
        host.open_project_path_with_access(&path, "FourStroke", ProjectAccessMode::ReadOnly);
    assert!(start.error_code.is_none(), "{start:?}");
    until(&mut host, "open FourStroke and index directory", |h| {
        h.session.is_some() && !h.document_directory.needs_poll() && !h.tasks.is_pending()
    });
    let source = host.session.clone().unwrap();
    assert_eq!(source.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    let documents = source.document_session().unwrap();
    let initial = documents.state().unwrap();
    let catalog = host.current_catalog().unwrap();
    let (mut textures, mut materials, mut models, mut effects) = (0, 0, 0, 0);

    for record in catalog.assets.values() {
        let kind = match &record.kind {
            AssetKind::Texture | AssetKind::Image => EditorKind::Asset,
            AssetKind::Material => EditorKind::Material,
            AssetKind::Model => EditorKind::Model,
            AssetKind::Effect => EditorKind::Effect,
            AssetKind::Custom(value) if value == "cell.effect" => EditorKind::Effect,
            _ => continue,
        };
        let id = record.id;
        let path = record.path.as_str();
        let revision = record.current_revision.unwrap();
        assert_eq!(catalog.revisions[&revision].asset_id, id, "{path}");
        let opened = host.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPinned {
                key: id.to_string(),
            },
        );
        assert!(opened.error_code.is_none(), "{path}: {opened:?}");
        until(&mut host, path, |h| h.active_document() == Some((id, kind)));
        match kind {
            EditorKind::Asset => {
                host.set_visible_images(&[id]);
                until(&mut host, path, |h| {
                    assert!(
                        h.image_preview_error(id).is_none(),
                        "{path}: {:?}",
                        h.image_preview_error(id)
                    );
                    h.image_preview(id).is_some()
                });
                let image = host.image_preview(id).unwrap();
                assert!(image.source_size.0 > 0 && image.source_size.1 > 0);
                assert!(!image.thumbnail.pixels.is_empty() && !image.preview.pixels.is_empty());
                textures += 1;
            }
            EditorKind::Material => {
                host.request_material_preview(id, None);
                until(&mut host, path, |h| {
                    assert!(
                        h.material_preview_error(id).is_none(),
                        "{path}: {:?}",
                        h.material_preview_error(id)
                    );
                    h.material_preview_data(id).is_some()
                });
                let snapshot = &host.material_preview_data(id).unwrap().material;
                assert_eq!(snapshot.root.revision, revision);
                assert!(snapshot.materials.contains_key(&snapshot.root));
                until(&mut host, path, |h| {
                    h.request_material_author(Some(id));
                    h.request_author_material_preview(id);
                    assert!(
                        h.material_author_read_error(id).is_none(),
                        "{path}: {:?}",
                        h.material_author_read_error(id)
                    );
                    assert!(
                        h.author_material_preview_error(id).is_none(),
                        "{path}: {:?}",
                        h.author_material_preview_error(id)
                    );
                    h.author_material_preview_input(id).is_some_and(|input| {
                        matches!(&input.source, asset_preview::material_data::MaterialPreviewSource::Author(source) if source.key().asset == id)
                    }) && h.material_definition_frame(id).is_some_and(|frame| !frame.textures.is_empty())
                });
                host.request_material_author(None);
                materials += 1;
            }
            EditorKind::Model | EditorKind::Effect => {
                host.request_model_preview(id);
                until(&mut host, path, |h| {
                    assert!(
                        h.model_preview_error(id).is_none(),
                        "{path}: {:?}",
                        h.model_preview_error(id)
                    );
                    h.model_preview_data(id).is_some()
                });
                match host.model_preview_data(id).unwrap().as_ref() {
                    ModelPreviewData::Mesh {
                        snapshot,
                        animations,
                    } => {
                        assert!(
                            snapshot.models.contains_key(&snapshot.root)
                                && !snapshot.blocks.is_empty()
                        );
                        assert_eq!(animations.len(), 5);
                        models += 1;
                    }
                    ModelPreviewData::Effect(snapshot) => {
                        assert!(snapshot.effects.contains_key(&snapshot.root));
                        effects += 1;
                    }
                    _ => panic!("wrong preview for {path}"),
                }
            }
            _ => unreachable!(),
        }
        eprintln!("ready {path}");
        host.close_document(id);
    }
    assert_eq!((textures, materials, models, effects), (34, 17, 1, 1));
    assert_eq!(documents.state().unwrap(), initial);
    eprintln!(
        "FourStroke previews: {textures} textures / {materials} materials / {models} model (5 clips) / {effects} effect, unchanged {initial:?}"
    );
}

#[test]
#[ignore = "requires read-only original and CELL_FOURSTROKE_PREVIEW_WRITABLE pointing to a disposable copy"]
fn fourstroke_v3_author_material_and_effect_previews() {
    for (mode, env) in [
        (
            ProjectAccessMode::ReadOnly,
            "CELL_FOURSTROKE_PREVIEW_PROJECT",
        ),
        (
            ProjectAccessMode::Writable,
            "CELL_FOURSTROKE_PREVIEW_WRITABLE",
        ),
    ] {
        let path = std::path::PathBuf::from(std::env::var_os(env).unwrap());
        let local = tempfile::tempdir().unwrap();
        let mut host = ProjectController::new();
        host.set_product_user_state_provider_for_test(local.path().join("user"));
        let result = host.open_project_path_with_access(&path, "FourStroke", mode);
        assert!(result.error_code.is_none(), "{result:?}");
        until(&mut host, "open FourStroke", |h| {
            h.session.is_some() && !h.document_directory.needs_poll() && !h.tasks.is_pending()
        });
        let source = host.session.clone().unwrap();
        assert_eq!(source.access_mode().unwrap(), mode);
        let project = source.manifest().project_id;
        let catalog = host.current_catalog().unwrap();
        let mut count = 0;
        for record in catalog.assets.values() {
            let id = record.id;
            let kind = match &record.kind {
                AssetKind::Material => EditorKind::Material,
                AssetKind::Custom(value) if value == "cell.effect" => EditorKind::Effect,
                _ => continue,
            };
            let result = host.open_document(project, id);
            assert!(result.error_code.is_none(), "{result:?}");
            until(&mut host, "activate tab", |h| {
                h.active_document() == Some((id, kind))
            });
            let lease = asset_preview::effect_author_inspector::EffectViewLease {
                owner: eui::WidgetId::new_v4(),
                generation: 1,
            };
            let deadline = std::time::Instant::now() + Duration::from_secs(15);
            loop {
                let _ = host.poll_async();
                if kind == EditorKind::Material {
                    host.request_material_author(Some(id));
                    host.request_author_material_preview(id);
                    assert!(
                        host.material_author_read_error(id).is_none(),
                        "{} inspector: {:?}",
                        record.path.as_str(),
                        host.material_author_read_error(id)
                    );
                    assert!(
                        host.author_material_preview_error(id).is_none(),
                        "{} preview: {:?}",
                        record.path.as_str(),
                        host.author_material_preview_error(id)
                    );
                    if host.author_material_preview_input(id).is_some() {
                        break;
                    }
                } else {
                    host.request_effect_author(Some(id), lease);
                    if let Some(frame) = host.effect_author_frame(id) {
                        assert!(
                            frame.error.is_none(),
                            "{}: {:?}",
                            record.path.as_str(),
                            frame.error
                        );
                        if let Some(author) = frame.author {
                            assert_eq!(author.document.domain, "cell.effect");
                            assert_eq!(frame.writable, mode == ProjectAccessMode::Writable);
                            break;
                        }
                    }
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{} {:?}",
                    record.path.as_str(),
                    host.material_author_preview_state_for_test(id)
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            host.close_document(id);
            count += 1;
        }
        assert_eq!(count, 18);
        eprintln!("{mode:?}: all {count} authored previews qualified");
    }
}

fn verify_all_v3_project_assets(host: &mut ProjectController, mode: ProjectAccessMode, label: &str) {
    let source = host.session.clone().expect("session should be open");
    assert_eq!(source.access_mode().unwrap(), mode, "{label}");
    let documents = source.document_session().expect("must be V3 document session");
    let initial = documents.state().unwrap();
    let catalog = host.current_catalog().expect("catalog should be indexed");
    let (mut textures, mut audio, mut materials, mut models, mut effects, mut other) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);

    let mut records: Vec<_> = catalog.assets.values().cloned().collect();
    records.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));

    for record in records {
        let id = record.id;
        let path = record.path.as_str();
        match &record.kind {
            AssetKind::Audio => {
                let opened = host.handle(
                    PROJECT_BROWSER_SOURCE_ID,
                    ProjectExplorerAction::OpenPinned {
                        key: id.to_string(),
                    },
                );
                assert!(
                    opened.error_code.is_none(),
                    "{label} audio OpenPinned {path}: {opened:?}"
                );
                assert_eq!(
                    host.scene.browser_selection,
                    Some(id),
                    "{label} audio selection {path}"
                );
                let previewed = host.handle(
                    PROJECT_BROWSER_SOURCE_ID,
                    ProjectExplorerAction::OpenPreview {
                        key: id.to_string(),
                    },
                );
                assert!(
                    previewed.error_code.is_none(),
                    "{label} audio OpenPreview {path}: {previewed:?}"
                );
                audio += 1;
                eprintln!("[{label}] audio ok: {path}");
            }
            AssetKind::Texture | AssetKind::Image => {
                let opened = host.handle(
                    PROJECT_BROWSER_SOURCE_ID,
                    ProjectExplorerAction::OpenPinned {
                        key: id.to_string(),
                    },
                );
                assert!(opened.error_code.is_none(), "{label} {path}: {opened:?}");
                until(host, path, |h| {
                    h.active_document() == Some((id, EditorKind::Asset))
                });
                host.set_visible_images(&[id]);
                until(host, path, |h| {
                    assert!(
                        h.image_preview_error(id).is_none(),
                        "{label} {path}: {:?}",
                        h.image_preview_error(id)
                    );
                    h.image_preview(id).is_some()
                });
                let image = host.image_preview(id).unwrap();
                assert!(image.source_size.0 > 0 && image.source_size.1 > 0, "{path}");
                assert!(
                    !image.thumbnail.pixels.is_empty() && !image.preview.pixels.is_empty(),
                    "{path}"
                );
                host.close_document(id);
                textures += 1;
            }
            AssetKind::Material => {
                let opened = host.handle(
                    PROJECT_BROWSER_SOURCE_ID,
                    ProjectExplorerAction::OpenPinned {
                        key: id.to_string(),
                    },
                );
                assert!(opened.error_code.is_none(), "{label} {path}: {opened:?}");
                until(host, path, |h| {
                    h.active_document() == Some((id, EditorKind::Material))
                });
                host.request_material_preview(id, None);
                until(host, path, |h| {
                    assert!(
                        h.material_preview_error(id).is_none(),
                        "{label} {path}: {:?}",
                        h.material_preview_error(id)
                    );
                    h.material_preview_data(id).is_some()
                });
                until(host, path, |h| {
                    h.request_material_author(Some(id));
                    h.request_author_material_preview(id);
                    assert!(
                        h.material_author_read_error(id).is_none(),
                        "{label} {path}: {:?}",
                        h.material_author_read_error(id)
                    );
                    assert!(
                        h.author_material_preview_error(id).is_none(),
                        "{label} {path}: {:?}",
                        h.author_material_preview_error(id)
                    );
                    h.author_material_preview_input(id).is_some()
                });
                host.request_material_author(None);
                host.close_document(id);
                materials += 1;
            }
            AssetKind::Model => {
                let opened = host.handle(
                    PROJECT_BROWSER_SOURCE_ID,
                    ProjectExplorerAction::OpenPinned {
                        key: id.to_string(),
                    },
                );
                assert!(opened.error_code.is_none(), "{label} {path}: {opened:?}");
                until(host, path, |h| {
                    h.active_document() == Some((id, EditorKind::Model))
                });
                host.request_model_preview(id);
                until(host, path, |h| {
                    assert!(
                        h.model_preview_error(id).is_none(),
                        "{label} {path}: {:?}",
                        h.model_preview_error(id)
                    );
                    h.model_preview_data(id).is_some()
                });
                match host.model_preview_data(id).unwrap().as_ref() {
                    ModelPreviewData::Mesh { snapshot, .. } => {
                        assert!(
                            snapshot.models.contains_key(&snapshot.root)
                                && !snapshot.blocks.is_empty(),
                            "{label} {path}"
                        );
                    }
                    other_preview => panic!("{label} wrong model preview for {path}: {other_preview:?}"),
                }
                host.close_document(id);
                models += 1;
            }
            kind if scene_editor::is_effect_asset_kind(kind) => {
                let opened = host.handle(
                    PROJECT_BROWSER_SOURCE_ID,
                    ProjectExplorerAction::OpenPinned {
                        key: id.to_string(),
                    },
                );
                assert!(opened.error_code.is_none(), "{label} {path}: {opened:?}");
                until(host, path, |h| {
                    h.active_document() == Some((id, EditorKind::Effect))
                });
                host.request_model_preview(id);
                until(host, path, |h| {
                    assert!(
                        h.model_preview_error(id).is_none(),
                        "{label} {path}: {:?}",
                        h.model_preview_error(id)
                    );
                    h.model_preview_data(id).is_some()
                });
                match host.model_preview_data(id).unwrap().as_ref() {
                    ModelPreviewData::Effect(snapshot) => {
                        assert!(snapshot.effects.contains_key(&snapshot.root), "{label} {path}");
                    }
                    other_preview => panic!("{label} wrong effect preview for {path}: {other_preview:?}"),
                }
                let lease = asset_preview::effect_author_inspector::EffectViewLease {
                    owner: eui::WidgetId::new_v4(),
                    generation: 1,
                };
                until(host, path, |h| {
                    h.request_effect_author(Some(id), lease);
                    if let Some(frame) = h.effect_author_frame(id) {
                        assert!(frame.error.is_none(), "{label} {path}: {:?}", frame.error);
                        if let Some(author) = frame.author {
                            assert_eq!(author.document.domain, "cell.effect", "{label} {path}");
                            assert_eq!(frame.writable, mode == ProjectAccessMode::Writable);
                            return true;
                        }
                    }
                    false
                });
                host.close_document(id);
                effects += 1;
                eprintln!("[{label}] effect ok: {path}");
            }
            _ => {
                other += 1;
            }
        }
    }
    if mode == ProjectAccessMode::ReadOnly {
        assert_eq!(documents.state().unwrap(), initial, "{label} read-only state must not change");
    }
    eprintln!(
        "[{label}] ALL ASSETS OK: {textures} textures, {audio} audio, {materials} materials, {models} models, {effects} effects, {other} other"
    );
}

#[test]
fn legacy_v2_project_is_rejected_on_v3_open() {
    let temp = tempfile::tempdir().unwrap();
    let legacy_root = temp.path().join("LegacyV2.cell");
    std::fs::create_dir_all(legacy_root.join(".cell")).unwrap();
    std::fs::write(
        legacy_root.join(".cell/HEAD.json"),
        br#"{"format":"cell-reference-project","version":2,"project":"00000000-0000-0000-0000-000000000001"}"#,
    )
    .unwrap();
    let mut host = ProjectController::new();
    host.set_product_user_state_provider_for_test(temp.path().join("user"));
    let start = host.open_project_path_with_access(
        &legacy_root,
        "LegacyV2",
        ProjectAccessMode::ReadOnly,
    );
    assert!(start.error_code.is_none(), "{start:?}");
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let failure = loop {
        if let Some(outcome) = host.poll_async() {
            break outcome;
        }
        assert!(std::time::Instant::now() < deadline, "legacy open timed out");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(
        failure.error_code.is_some(),
        "legacy V2 project must be rejected by V3 open: {failure:?}"
    );
    assert!(host.session.is_none(), "session must remain closed on legacy rejection");
}

#[test]
#[ignore = "requires CELL_REAL_V3_PROJECT pointing to a real V3 .cell project (e.g. EffectLab.cell)"]
fn v3_real_project_full_acceptance() {
    let original = std::path::PathBuf::from(std::env::var_os("CELL_REAL_V3_PROJECT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let mut host = ProjectController::new();
    host.set_product_user_state_provider_for_test(temp.path().join("user"));

    // 1. Open original ReadOnly and verify every asset
    let start = host.open_project_path_with_access(&original, "RealV3", ProjectAccessMode::ReadOnly);
    assert!(start.error_code.is_none(), "{start:?}");
    until(&mut host, "open real V3 project read-only", |h| {
        h.session.is_some() && !h.document_directory.needs_poll() && !h.tasks.is_pending()
    });
    verify_all_v3_project_assets(&mut host, ProjectAccessMode::ReadOnly, "original-ro");

    // 2. Save-As to a brand new pure V3 project directory
    let saved_as_root = temp.path().join("SavedAsPureV3.cell");
    let save_as = host.save_project_as(crate::command::ProjectSelection::NativePath(
        saved_as_root.to_string_lossy().into_owned(),
    ));
    assert!(save_as.error_code.is_none(), "save_project_as start: {save_as:?}");
    until(&mut host, "save_project_as complete", |h| {
        !h.tasks.is_pending()
    });

    // Verify HEAD.json is version 3
    let head_bytes = std::fs::read(saved_as_root.join(".cell/HEAD.json")).unwrap();
    let head_json: serde_json::Value = serde_json::from_slice(&head_bytes).unwrap();
    assert_eq!(head_json["version"], 3, "Saved-As HEAD must be V3: {head_json}");

    // Release the first controller's write lease on SavedAsPureV3.cell before reopening
    drop(host);

    // 3. Reopen Saved-As copy in Writable mode and re-verify every asset
    let mut reopened = ProjectController::new();
    reopened.set_product_user_state_provider_for_test(temp.path().join("user2"));
    let start2 = reopened.open_project_path_with_access(
        &saved_as_root,
        "SavedAsPureV3",
        ProjectAccessMode::Writable,
    );
    assert!(start2.error_code.is_none(), "{start2:?}");
    until(&mut reopened, "reopen SavedAsPureV3 writable", |h| {
        h.session.is_some() && !h.document_directory.needs_poll() && !h.tasks.is_pending()
    });
    verify_all_v3_project_assets(&mut reopened, ProjectAccessMode::Writable, "saved-as-rw");
}
