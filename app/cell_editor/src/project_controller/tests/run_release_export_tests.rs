//! Real saved runtime publication and session-bound delivery.
#![cfg(feature = "memory-authoring-test")]
use super::*;
use cell_blueprint_function::LibraryTarget;
use cell_project::{ProjectAuthorDocument, ProjectAuthorDocumentRequest};

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
}

fn saved_main(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (temporary, mut controller) = controller_fixture(name);
    // Keep the explicit Save boundary deterministic; export must not publish the
    // subsequent accepted draft through the background save scheduler.
    controller.set_author_interaction_active(true);
    let main: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    let initial = controller.set_selected_main_entrypoint(&[browser_entry(
        PROJECT_BROWSER_SOURCE_ID,
        main.to_string(),
    )]);
    settle(&mut controller, initial);
    open_scene_for_test(&mut controller, main);
    // CreateAsset supplies an initial document but no published content blob.
    // Make a real accepted body edit before the explicit setup Save.
    create_scene_entity_for_test(&mut controller);
    save_fixture_before_durable_operation(&mut controller);
    (temporary, controller, main)
}

fn read_author(controller: &ProjectController, asset: AssetId) -> ProjectAuthorDocument {
    let session = controller.session.as_ref().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: scene_revision(controller),
            max_bytes: 16 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}

fn actual_release(session: &ProjectSessionHandle) -> cell_publish::build::RuntimePublication {
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    pollster::block_on(super::super::run_release_export::publish_runtime_main(
        session.as_ref(),
        revision,
        LibraryTarget::Native,
        &blueprint::builtin_operation_specs(),
        OperationContext::default(),
    ))
    .unwrap()
}

#[test]
fn saved_run_controller_export_keeps_actual_dirty_main_revision_history_and_cursor() {
    let (_temporary, mut controller, main) = saved_main("SavedRunControllerReadonly");
    create_scene_entity_for_test(&mut controller);
    let session = controller.session.as_ref().unwrap().clone();
    let before_author = read_author(&controller, main);
    assert!(before_author.document.dirty);
    assert!(before_author.saved_revision.is_some());
    let before_revision = scene_revision(&controller);
    let before_cursor = session.edit_cursor().unwrap();
    let before_history = session.history_state().unwrap();
    let before_catalog = session.current_catalog().unwrap();
    for target in [LibraryTarget::Native, LibraryTarget::Web] {
        let initial = controller.export_saved_run_package(target);
        settle(&mut controller, initial);
        let bytes = controller
            .take_runtime_export()
            .expect("real saved run package");
        assert_eq!(&bytes[..8], b"CELLAPP\0");
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&bytes),
            0,
            bytes.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        reader.verify_all(&OperationContext::default()).unwrap();
        assert_eq!(
            reader.index().manifest.target_profiles[0].id,
            match target {
                LibraryTarget::Native => "native.raster",
                LibraryTarget::Web => "web.raster",
            }
        );
        assert!(controller.take_runtime_export().is_none());
        assert_eq!(scene_revision(&controller), before_revision);
        assert_eq!(session.edit_cursor().unwrap(), before_cursor);
        assert_eq!(session.history_state().unwrap(), before_history);
        assert_eq!(session.current_catalog().unwrap(), before_catalog);
        assert_eq!(read_author(&controller, main), before_author);
    }
}

#[test]
fn actual_saved_run_result_after_project_switch_does_not_offer_old_package() {
    let (_old_directory, mut controller, _) = saved_main("SavedRunOldProject");
    let old_session = controller.session.as_ref().unwrap().clone();
    let old_project = old_session.manifest().project_id;
    let generation = controller.session_binding_generation;
    let release = actual_release(&old_session);
    assert_eq!(&release.cellapp[..8], b"CELLAPP\0");
    let new_directory = tempfile::tempdir().unwrap();
    let initial = controller.create_project(ProjectSelection::NativePath(
        new_directory
            .path()
            .join("New.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    assert_ne!(controller.current_project_id(), Some(old_project));
    let current = controller.session.as_ref().unwrap().clone();
    let before = (
        current.current_catalog().unwrap(),
        current.history_state().unwrap(),
        current.edit_cursor().unwrap(),
        scene_revision(&controller),
    );
    let outcome = controller.apply_task_event(ProjectTaskEvent::SavedRunExported {
        project: old_project,
        session: old_session,
        generation,
        result: Ok(release),
    });
    assert!(outcome.status.contains("项目已切换"), "{outcome:?}");
    assert!(controller.take_runtime_export().is_none());
    assert_eq!(
        (
            current.current_catalog().unwrap(),
            current.history_state().unwrap(),
            current.edit_cursor().unwrap(),
            scene_revision(&controller)
        ),
        before
    );
}

#[test]
fn actual_saved_run_result_after_same_project_session_replacement_does_not_offer_old_package() {
    let (directory, mut controller, _) = saved_main("SavedRunNewSession");
    let old_session = controller.session.as_ref().unwrap().clone();
    let project = old_session.manifest().project_id;
    let generation = controller.session_binding_generation;
    let release = actual_release(&old_session);
    // A real independent read-only Session can coexist with the original write
    // lease. Install it through the normal ProjectOpened consumer, with the
    // same ProjectId: checking the project alone would accept the stale result.
    let replacement: ProjectSessionHandle = Arc::new(
        pollster::block_on(cell_project::DesktopProjectSession::open(
            directory.path().join("SavedRunNewSession.cell"),
            ProjectAccessMode::ReadOnly,
        ))
        .unwrap(),
    );
    assert_eq!(replacement.manifest().project_id, project);
    assert!(!ProjectSessionHandle::ptr_eq(&old_session, &replacement));
    let opened = controller.apply_task_event(ProjectTaskEvent::ProjectOpened {
        session: replacement.clone(),
        projects: vec![],
        label: "Real replacement Session".into(),
        browser_state: None,
        scene_tool_state: None,
        scene_tool_warning: None,
    });
    settle(&mut controller, opened);
    assert_eq!(controller.current_project_id(), Some(project));
    assert!(ProjectSessionHandle::ptr_eq(
        controller.session.as_ref().unwrap(),
        &replacement
    ));
    let before = (
        replacement.current_catalog().unwrap(),
        replacement.history_state().unwrap(),
        replacement.author_cursor().unwrap(),
        scene_revision(&controller),
    );
    let outcome = controller.apply_task_event(ProjectTaskEvent::SavedRunExported {
        project,
        session: old_session,
        generation,
        result: Ok(release),
    });
    assert!(outcome.status.contains("项目已切换"), "{outcome:?}");
    assert!(controller.take_runtime_export().is_none());
    assert_eq!(
        (
            replacement.current_catalog().unwrap(),
            replacement.history_state().unwrap(),
            replacement.author_cursor().unwrap(),
            scene_revision(&controller)
        ),
        before
    );
}

#[test]
fn queued_runtime_publication_is_not_offered_after_project_switch() {
    let (_old_directory, mut controller, _) = saved_main("QueuedRuntimeProject");
    let session = controller.session.as_ref().unwrap().clone();
    let project = session.manifest().project_id;
    let generation = controller.session_binding_generation;
    let release = actual_release(&session);
    let delivered = controller.apply_task_event(ProjectTaskEvent::SavedRunExported {
        project,
        session,
        generation,
        result: Ok(release),
    });
    assert!(delivered.error_code.is_none(), "{delivered:?}");
    let new_directory = tempfile::tempdir().unwrap();
    let initial = controller.create_project(ProjectSelection::NativePath(
        new_directory
            .path()
            .join("Other.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    assert_ne!(controller.current_project_id(), Some(project));
    assert!(controller.take_runtime_export().is_none());
    assert!(controller.take_package_export().is_none());
}

#[test]
fn saved_product_title_ignores_dirty_settings_then_updates_after_save_without_reopen() {
    let (_directory, controller, _) = saved_main("SavedProductTitle");
    let session = controller.session.as_ref().unwrap().clone();
    let project = session.manifest().project_id;
    let revision = scene_revision(&controller);
    let view = pollster::block_on(session.query_project_settings(
        cell_project::ProjectSettingsQuery {
            project,
            expected_revision: revision,
        },
    ))
    .unwrap();
    let original_title = view.settings.name.clone();
    let mut settings = view.settings;
    settings.name = "Saved title through the real settings command".into();
    let expected_title = settings.name.clone();
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
        ProjectCommand::UpdateProjectSettings {
            settings,
            expected_manifest: view.manifest_hash,
        },
        "Accept a different author title".into(),
        revision,
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let title = |publication: &cell_publish::build::RuntimePublication| {
        cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap()
        .index()
        .manifest
        .application
        .title
        .clone()
    };
    let before_save = actual_release(&session);
    assert_eq!(title(&before_save), original_title);
    assert_eq!(session.edit_cursor().unwrap(), accepted.to);
    let saved = pollster::block_on(session.save_settings_session_edits(
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
        "Save the author title".into(),
        revision,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let after_save = actual_release(&session);
    assert_eq!(title(&after_save), expected_title);
    assert_ne!(
        session.manifest().name,
        expected_title,
        "the opening Manifest must not be the new saved title source"
    );
    assert_eq!(session.edit_cursor().unwrap(), accepted.to);
}

#[test]
fn failed_saved_publication_does_not_emit_an_author_submission_discard() {
    let (_directory, mut controller, _) = saved_main("SavedPublicationReadonlyFailure");
    let session = controller.session.as_ref().unwrap().clone();
    let revision = scene_revision(&controller);
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: None,
        },
        "Remove main through the formal author command".into(),
        revision,
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let saved = pollster::block_on(session.save_all_session_edits(
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
        "Save a project without main".into(),
        revision,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let before = (
        session.edit_cursor().unwrap(),
        session.history_state().unwrap(),
        session.current_catalog().unwrap(),
    );
    let requested = controller.export_saved_run_package(LibraryTarget::Native);
    let outcomes = drain_scene_tasks(&mut controller, requested);
    let failure = outcomes
        .iter()
        .find(|result| result.error_code.is_some())
        .expect("missing Saved main must reject publication");
    assert!(
        !failure.discard_submitted_edit,
        "a failed readonly export must never discard an unrelated GUI author draft/submission"
    );
    assert!(controller.take_runtime_export().is_none());
    assert_eq!(
        (
            session.edit_cursor().unwrap(),
            session.history_state().unwrap(),
            session.current_catalog().unwrap()
        ),
        before
    );
}
