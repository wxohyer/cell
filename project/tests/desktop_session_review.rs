#![cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
#[path = "current_project_fixture.rs"]
mod current_project_fixture;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};

#[test]
fn desktop_review_is_opaque_read_only_until_apply_and_readonly_provider_rejects_it() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("Review.cell");
        let mut ids = SequenceIdGenerator::new(34_000_000);
        let project = ids.generate();
        let workspace =
            db::ProjectWorkspace::create(&path, db::ProjectManifest::new(project, "Review"))
                .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        drop(
            db::ResourceRepository::create(storage, SequenceIdGenerator::new(34_000_000), "Review")
                .await
                .unwrap(),
        );
        current_project_fixture::initialize(&path);
        let session = DesktopProjectSession::open(&path, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let revision = session.revision();
        let cursor = session.edit_cursor().unwrap();
        let before = session.current_catalog();
        let history = session.history_state();
        let head = std::fs::read(path.join(".cell/HEAD.json")).unwrap();
        let command = ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Reviewed".into(),
        };
        let plan = session
            .prepare_session_edit(
                ids.generate(),
                command.clone(),
                "Create reviewed folder".into(),
                revision,
                cursor,
            )
            .await
            .unwrap();
        let preview = plan.preview().clone();
        assert_eq!(plan.expected_edit(), cursor);
        assert_eq!(plan.project(), project);
        assert!(!plan.authorization_requirements().is_empty());
        assert_eq!(session.current_catalog(), before);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state(), history);
        assert_eq!(std::fs::read(path.join(".cell/HEAD.json")).unwrap(), head);
        let result = session.apply_prepared_session_edit(plan).await.unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.changes, preview.changes);
        assert_eq!(result.command_id, preview.command_id);
        assert_eq!(result.published_revision, revision);
        assert_eq!(result.history.undo_len, history.undo_len + 1);
        assert_eq!(std::fs::read(path.join(".cell/HEAD.json")).unwrap(), head);
        let command = ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Denied".into(),
        };
        let plan = session
            .prepare_session_edit(
                ids.generate(),
                command,
                "Read-only reject".into(),
                revision,
                result.to,
            )
            .await
            .unwrap();
        let readonly = DesktopProjectSession::open(&path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let before = readonly.current_catalog();
        assert!(readonly.apply_prepared_session_edit(plan).await.is_err());
        assert_eq!(readonly.current_catalog(), before);
        assert_eq!(std::fs::read(path.join(".cell/HEAD.json")).unwrap(), head);
        let cursor = session.edit_cursor().unwrap();
        let history_plan = session
            .prepare_session_edit(
                ids.generate(),
                ProjectCommand::Undo,
                "Reviewed undo".into(),
                revision,
                cursor,
            )
            .await
            .unwrap();
        let expected = history_plan.preview().changes.clone();
        let undone = session
            .apply_prepared_session_edit(history_plan)
            .await
            .unwrap();
        assert_eq!(undone.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(undone.changes, expected);
        let redo = session
            .prepare_session_edit(
                ids.generate(),
                ProjectCommand::Redo,
                "Reviewed redo".into(),
                revision,
                undone.to,
            )
            .await
            .unwrap();
        let redone = session.apply_prepared_session_edit(redo).await.unwrap();
        assert_eq!(redone.status, ProjectSessionEditStatus::AcceptedInSession);
        let save = session
            .prepare_session_save(
                ids.generate(),
                None,
                "Reviewed project save".into(),
                revision,
                redone.to,
            )
            .await
            .unwrap();
        assert_eq!(save.asset(), None);
        assert_eq!(session.revision(), revision);
        let saved = session.apply_prepared_session_save(save).await.unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, redone.to);
    });
}
