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
