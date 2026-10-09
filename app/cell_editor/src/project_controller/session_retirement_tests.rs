//! Real Native writer leases: closing is not permission to discard author state.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectRevision;
use std::time::{Duration, Instant};

fn finish(
    controller: &mut ProjectController,
    initial: ProjectControllerOutcome,
) -> ProjectControllerOutcome {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = initial;
    while controller.has_pending_operation() {
        if let Some(outcome) = controller.poll_async() {
            last = outcome;
        }
        assert!(
            Instant::now() < deadline,
            "native lifecycle receipt timed out"
        );
        std::thread::yield_now();
    }
    last
}

fn accept_checkpoint(controller: &mut ProjectController) -> ProjectSessionHandle {
    let source = controller.session.as_ref().unwrap().clone();
    let project = source.manifest().project_id;
    let published = ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let cursor = source.edit_cursor().unwrap();
    let accepted = pollster::block_on(source.accept_session_edit(
        SystemIdGenerator.generate(),
        ProjectCommand::CreateCheckpoint {
            message: "retirement proof".into(),
        },
        "checkpoint before detach".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert!(
        !source
            .session_is_fully_published(project, accepted.to)
            .unwrap()
    );
    controller.record_session_accepted(project, source.clone(), &accepted);
    source
}

#[test]
fn cold_retained_catalog_root_switch_keeps_original_source_and_reopens_same_authority() {
    use crate::project_controller::project_settings::{SettingsProgress, SettingsWrite};

    fn drain_without_publication(controller: &mut ProjectController, phase: &str) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            // Consume queued original receipts even if an IO pending flag is idle.
            let completion = controller.poll_async_without_publication();
            let consumed_receipt = completion.is_some();
            if let Some(outcome) = completion {
                assert!(outcome.error_code.is_none(), "{phase}: {outcome:?}");
            }
            let author_task_pending = controller.tasks.is_pending();
            let save_task_pending = controller.session_saves.is_pending();
            let external_pending = controller.external_command_pending;
            let recovery_gate_pending = controller.recovery_pending;
            let author_read_requested = controller.author_read_requested();
            let queued_edit_pending = controller.scene.queued_edit.is_some();
            let recovery = controller.session_recovery.drain_observations_for_test();
            let recovery_pending = recovery.iter().any(|state| {
                state.task_host_pending
                    || state.pending_through.is_some()
                    || state.observation_catchup_pending
            });
            // Remaining unpublished authority, unsynced policy backlog and false
            // retirement proofs are not running IO. Leave their owners intact.
            if !consumed_receipt
                && !author_task_pending
                && !save_task_pending
                && !external_pending
                && !recovery_gate_pending
                && !author_read_requested
                && !queued_edit_pending
                && !recovery_pending
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{phase}: original tasks/receipts did not drain: author_task={author_task_pending} save_task={save_task_pending} external={external_pending} recovery_gate={recovery_gate_pending} author_read={author_read_requested} queued_edit={queued_edit_pending} consumed_receipt={consumed_receipt} recovery={recovery:?}"
            );
            std::thread::yield_now();
        }
    }

    fn assert_no_dirty_documents(source: &ProjectSessionHandle, revision: ProjectRevision) {
        let catalog = source.current_catalog().unwrap();
        for asset in catalog.assets.values() {
            let document = pollster::block_on(source.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: catalog.project_id,
                    asset: asset.id,
                    expected_project_revision: revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                cell_storage::OperationContext::default(),
            ))
            .unwrap();
            assert!(
                !document.document.dirty,
                "fixture must have only pending Catalog: {}",
                asset.id
            );
            assert!(
                document.saved_revision.is_some(),
                "fixture has an unpublished document: {}",
                asset.id
            );
        }
    }

    let name = "ColdRetainedCatalogA";
    let (temporary, mut first) = tests::controller_fixture(name);
    let root = temporary.path().join(format!("{name}.cell"));
    let project = first.current_project_id().unwrap();
    let folder = cell_project::ProjectEntryRef::Folder {
        path: db::AssetPath::new("PendingCatalogOnly").unwrap(),
    };
    let initial = resource_browser::BrowserProjectPort::execute(
        &mut first,
        ProjectCommand::CreateFolder {
            parent: cell_project::ProjectEntryRef::Project { id: project },
            name: "PendingCatalogOnly".into(),
        },
        "Accept pending Catalog only",
        resource_browser::BrowserCompletion::None,
    );
    let accepted = finish(&mut first, initial);
    assert!(accepted.error_code.is_none(), "CreateFolder: {accepted:?}");
    let (source, generation) = first.project_settings_source().unwrap();
    source.current_browser_snapshot(Some(&folder)).unwrap();
    let revision = ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let cursor = source.edit_cursor().unwrap();
    assert!(!source.session_is_fully_published(project, cursor).unwrap());
    assert_no_dirty_documents(&source, revision);
    let settings = pollster::block_on(source.query_project_settings(
        cell_project::ProjectSettingsQuery {
            project,
            expected_revision: revision,
        },
    ))
    .unwrap();
    let mut submitted = settings.settings;
    submitted.name = "Actually published Settings only".into();
    submitted.main = None;
    let (initial, receipt) = first.write_project_settings(
        project,
        generation,
        revision,
        SettingsWrite::Save {
            settings: submitted,
            manifest: settings.manifest_hash,
        },
        source.clone(),
        Some(cursor),
    );
    assert!(
        initial.error_code.is_none(),
        "Settings dispatch: {initial:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let saved_revision = loop {
        let (outcome, progress) = first.poll_project_settings_receipt(&receipt);
        if let Some(outcome) = outcome {
            assert!(
                outcome.error_code.is_none(),
                "Settings receipt: {outcome:?}"
            );
        }
        match progress {
            SettingsProgress::Saved(revision) => break revision,
            SettingsProgress::Pending => {}
            SettingsProgress::Rejected(error) | SettingsProgress::Unknown(error) => {
                panic!("Settings fixture did not actually publish: {error}");
            }
        }
        assert!(Instant::now() < deadline, "Settings receipt timed out");
        std::thread::sleep(Duration::from_millis(1));
    };
    drop(receipt);
    drain_without_publication(&mut first, "after Settings publication");
    assert_eq!(saved_revision.value(), revision.value() + 1);
    let cursor = source.edit_cursor().unwrap();
    assert!(!source.session_is_fully_published(project, cursor).unwrap());
    assert_no_dirty_documents(&source, saved_revision);
    source.current_browser_snapshot(Some(&folder)).unwrap();
    let expected_catalog = serde_json::to_value(source.current_catalog().unwrap()).unwrap();
    let manifest_bytes = std::fs::read(root.join("project.json")).unwrap();
    let manifest: db::ProjectManifest = serde_json::from_slice(&manifest_bytes).unwrap();
    assert_eq!(manifest.name, "Actually published Settings only");
    let head_bytes =
        std::fs::read(root.join(cell_project::publication::PROJECT_HEAD_PATH)).unwrap();
    let first_weak = Arc::downgrade(&source);
    eprintln!(
        "cold_root phase=settings_published project={project} cursor={cursor:?} fully_published=false dirty_documents=false owner={}",
        first.session_recovery.owns_source_for_test(&source)
    );
    drop(source);
    let closed = first.close_project();
    assert!(closed.error_code.is_none(), "first close: {closed:?}");
    drain_without_publication(&mut first, "first close");
    drop(first);
    assert_eq!(
        first_weak.strong_count(),
        0,
        "cold open requires all original writer/receipt references released"
    );

    let mut cold = ProjectController::new();
    cold.set_user_state_root_for_test(temporary.path().join("cold-user-state"));
    let initial = cold.open_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let opened = finish(&mut cold, initial);
    assert!(opened.error_code.is_none(), "cold open: {opened:?}");
    drain_without_publication(&mut cold, "cold open");
    let source = cold.session.as_ref().unwrap().clone();
    let cold_cursor = source.edit_cursor().unwrap();
    assert_eq!(source.manifest().project_id, project);
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        saved_revision.value()
    );
    assert_eq!(
        serde_json::to_value(source.current_catalog().unwrap()).unwrap(),
        expected_catalog
    );
    source.current_browser_snapshot(Some(&folder)).unwrap();
    assert_no_dirty_documents(&source, saved_revision);
    assert!(
        !source
            .session_is_fully_published(project, cold_cursor)
            .unwrap()
    );
    let owner_before = cold.session_recovery.owns_source_for_test(&source);
    let weak = Arc::downgrade(&source);
    eprintln!(
        "cold_root phase=cold_open project={project} cursor={cold_cursor:?} fully_published=false dirty_documents=false owner={owner_before} refs={}",
        weak.strong_count()
    );
    drop(source);

    let (other_temporary, mut other) = tests::controller_fixture("ColdRetainedCatalogB");
    let other_project = other.current_project_id().unwrap();
    let other_root = other_temporary.path().join("ColdRetainedCatalogB.cell");
    let closed = other.close_project();
    assert!(closed.error_code.is_none(), "B fixture close: {closed:?}");
    drain_without_publication(&mut other, "B fixture close");
    drop(other);
    assert!(
        cold.browser_state_writer
            .flush_blocking(Duration::from_secs(2)),
        "normal view-state drain before lifecycle"
    );
    let initial = cold.begin_automation_lifecycle(
        7001,
        crate::automation::ProjectIntent::Open {
            locator: cell_project::ProjectLocator::DesktopPath(other_root),
            access: ProjectAccessMode::Writable,
            expected_session_generation: cold.application_session_generation(),
        },
    );
    eprintln!(
        "cold_root phase=lifecycle_dispatch status={:?} error={:?}",
        initial.status, initial.error_code
    );
    assert!(
        initial.error_code.is_none(),
        "formal lifecycle refused; no gate bypass: {initial:?}"
    );
    let switched = finish(&mut cold, initial);
    eprintln!(
        "cold_root phase=lifecycle_complete status={:?} error={:?}",
        switched.status, switched.error_code
    );
    assert!(
        switched.error_code.is_none(),
        "formal lifecycle failed; no gate bypass: {switched:?}"
    );
    assert_eq!(cold.current_project_id(), Some(other_project));
    drain_without_publication(&mut cold, "after lifecycle switch");
    assert_eq!(
        std::fs::read(root.join("project.json")).unwrap(),
        manifest_bytes,
        "switch cannot rewrite A settings"
    );
    assert_eq!(
        std::fs::read(root.join(cell_project::publication::PROJECT_HEAD_PATH)).unwrap(),
        head_bytes,
        "switch cannot implicitly publish A"
    );
    let original = weak.upgrade();
    let owner_after = original
        .as_ref()
        .is_some_and(|source| cold.session_recovery.owns_source_for_test(source));
    eprintln!(
        "cold_root phase=after_switch owner_before={owner_before} owner_after={owner_after} refs={} head_unchanged=true manifest_unchanged=true",
        weak.strong_count()
    );
    assert!(
        original.is_some() && owner_after,
        "cold retained Catalog Root must have an independent original-source owner after formal switch; owner_before={owner_before}, owner_after={owner_after}, refs={}; unchanged Head/manifest do not prove disk data loss",
        weak.strong_count()
    );
    let original = original.unwrap();
    assert_eq!(original.edit_cursor().unwrap(), cold_cursor);
    assert!(
        !original
            .session_is_fully_published(project, cold_cursor)
            .unwrap()
    );
    drop(original);

    assert!(
        cold.browser_state_writer
            .flush_blocking(Duration::from_secs(2))
    );
    let initial = cold.begin_automation_lifecycle(
        7002,
        crate::automation::ProjectIntent::Open {
            locator: cell_project::ProjectLocator::DesktopPath(root),
            access: ProjectAccessMode::Writable,
            expected_session_generation: cold.application_session_generation(),
        },
    );
    assert!(
        initial.error_code.is_none(),
        "reattach dispatch: {initial:?}"
    );
    let reopened = finish(&mut cold, initial);
    assert!(
        reopened.error_code.is_none(),
        "reattach completion: {reopened:?}"
    );
    let current = cold.session.as_ref().unwrap();
    assert!(
        std::sync::Weak::ptr_eq(&weak, &Arc::downgrade(current)),
        "reattach must use the original cold authority"
    );
    assert_eq!(current.edit_cursor().unwrap(), cold_cursor);
    assert_eq!(
        serde_json::to_value(current.current_catalog().unwrap()).unwrap(),
        expected_catalog
    );
    assert!(
        !current
            .session_is_fully_published(project, cold_cursor)
            .unwrap()
    );
}

#[test]
fn clean_native_close_releases_writer_without_extra_poll_and_reopens_original_project() {
    let name = "NativeRetirementClean";
    let (temporary, mut controller) = tests::controller_fixture(name);
    let source = accept_checkpoint(&mut controller);
    let project = source.manifest().project_id;
    let cursor = source.edit_cursor().unwrap();
    let published = ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let saved = pollster::block_on(source.save_all_session_edits(
        SystemIdGenerator.generate(),
        "save before close".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert!(source.session_is_fully_published(project, cursor).unwrap());
    controller.record_session_published(project, source.clone(), saved.saved_through);
    let saved_revision = saved.command.revision;
    let checkpoints = source.current_catalog().unwrap().checkpoints.clone();
    let weak = Arc::downgrade(&source);
    drop(source);

    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    assert_eq!(
        weak.strong_count(),
        0,
        "a clean source must not need another poll to release"
    );
    let root = temporary.path().join(format!("{name}.cell"));
    let initial = controller.open_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let reopened = finish(&mut controller, initial);
    assert!(reopened.error_code.is_none(), "{reopened:?}");
    let current = controller.session.as_ref().unwrap();
    assert_eq!(current.manifest().project_id, project);
    assert_eq!(
        current.current_explorer_snapshot().unwrap().generation,
        saved_revision.value()
    );
    assert_eq!(current.current_catalog().unwrap().checkpoints, checkpoints);
}

#[test]
fn unpublished_native_close_reopens_the_original_authority_without_discard_or_publication() {
    let name = "NativeRetirementUnpublished";
    let (temporary, mut controller) = tests::controller_fixture(name);
    let source = accept_checkpoint(&mut controller);
    let project = source.manifest().project_id;
    let cursor = source.edit_cursor().unwrap();
    let before = source.current_explorer_snapshot().unwrap().generation;
    let weak = Arc::downgrade(&source);
    drop(source);

    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    let original = weak
        .upgrade()
        .expect("unpublished source must remain rooted");
    assert_eq!(original.edit_cursor().unwrap(), cursor);
    assert_eq!(
        original.current_explorer_snapshot().unwrap().generation,
        before
    );
    assert!(
        !original
            .session_is_fully_published(project, cursor)
            .unwrap()
    );
    let root = temporary.path().join(format!("{name}.cell"));
    let initial = controller.open_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let reopened = finish(&mut controller, initial);
    assert!(reopened.error_code.is_none(), "{reopened:?}");
    // The provider's weak-session registry may reuse the retained writer.
    // Success must not mean a second authority or a published/discarded edit.
    let current = controller.session.as_ref().unwrap();
    assert!(ProjectSessionHandle::ptr_eq(current, &original));
    assert_eq!(current.edit_cursor().unwrap(), cursor);
    assert!(!current.session_is_fully_published(project, cursor).unwrap());
    assert_eq!(original.edit_cursor().unwrap(), cursor);
    assert_eq!(
        original.current_explorer_snapshot().unwrap().generation,
        before
    );
}
