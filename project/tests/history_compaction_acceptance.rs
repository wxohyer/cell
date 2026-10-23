#![cfg(not(target_arch = "wasm32"))]

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::publication::ProjectPublisher;
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectCommitError, ProjectEntryRef, ProjectSessionQueryPort, ProjectWriteLease,
};
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceRepository};

#[test]
#[ignore = "requires an explicit real project; opens read-only and checks physical Head purity"]
fn real_project_readonly_open_keeps_identity_and_head() {
    let root = std::path::PathBuf::from(
        std::env::var_os("CELL_COMPACTION_READONLY_PROJECT").expect("explicit QA project path"),
    );
    let head_path = root.join(".cell/HEAD.json");
    let before = std::fs::read(&head_path).unwrap();
    let manifest = ProjectWorkspace::open(&root).unwrap().manifest().clone();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert_eq!(session.manifest().project_id, manifest.project_id);
    assert!(!session.current_explorer_snapshot().entries.is_empty());
    println!(
        "project={} revision={} entries={} assets={} history={:?}",
        manifest.project_id,
        session.revision().value(),
        session.current_explorer_snapshot().entries.len(),
        session.current_catalog().assets.len(),
        session.history_state()
    );
    drop(session);
    assert_eq!(std::fs::read(head_path).unwrap(), before);
}

#[test]
fn new_request_text_budget_rejects_without_mutating_author_or_head() {
    pollster::block_on(async {
        let base = std::path::Path::new("/Volumes/App/codex/cell-project-compaction/qa");
        std::fs::create_dir_all(base).unwrap();
        let temporary = tempfile::tempdir_in(base).unwrap();
        let root = temporary.path().join("Labels.cell");
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Labels")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        drop(
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "Labels")
                .await
                .unwrap(),
        );
        current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        for (label, merge) in [
            ("x".repeat(1024), None),
            ("边".repeat(341) + "x", Some("m".repeat(1024))),
        ] {
            assert_eq!(
                session
                    .execute_command_with_merge(
                        ProjectCommand::CreateCheckpoint {
                            message: "Budget boundary".into()
                        },
                        label,
                        merge
                    )
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        for (label, merge) in [
            ("x".repeat(1025), None),
            ("边".repeat(342), None),
            ("normal".into(), Some("m".repeat(1025))),
        ] {
            let revision = session.revision();
            let history = session.history_state();
            let head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
            let entries = format!("{:?}", session.current_explorer_snapshot().entries);
            let result = session
                .execute_command_with_merge(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project { id: project },
                        name: "MustNotExist".into(),
                    },
                    label,
                    merge,
                )
                .unwrap();
            assert_eq!(result.status, ProjectCommandStatus::Rejected);
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|d| d.code == cell_project::ProjectErrorCode::BudgetExceeded)
            );
            assert_eq!(session.revision(), revision);
            assert_eq!(session.history_state(), history);
            assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
            assert_eq!(
                format!("{:?}", session.current_explorer_snapshot().entries),
                entries
            );
        }
    });
}

#[test]
fn desktop_legacy_objects_cold_open_and_new_history_undo_redo_survive_compaction() {
    pollster::block_on(async {
        let base = std::path::Path::new("/Volumes/App/codex/cell-project-compaction/qa");
        std::fs::create_dir_all(base).unwrap();
        let temporary = tempfile::tempdir_in(base).unwrap();
        let root = temporary.path().join("History.cell");
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "History")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        drop(
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "History")
                .await
                .unwrap(),
        );
        current_project_fixture::initialize(&root);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        for index in 0..30 {
            let result = session
                .execute_command(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project { id: project },
                        name: format!(
                            "Folder-{index:03}-{}",
                            "repeatable-author-content".repeat(3)
                        ),
                    },
                    "Create retained history",
                )
                .unwrap();
            assert_eq!(result.status, ProjectCommandStatus::Applied);
        }
        let final_entries = format!("{:?}", session.current_explorer_snapshot().entries);
        assert_eq!(session.history_state().undo_len, 30);
        let revision = session.revision();
        drop(session);
        // Materialize the legacy physical representation before exercising the migration.
        // Logical bytes and their content-addressed names remain identical.
        for entry in std::fs::read_dir(root.join(".cell/publication/objects")).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            if bytes.starts_with(b"CELLOBZ1") {
                use std::io::Read;
                let mut logical = Vec::new();
                flate2::read::ZlibDecoder::new(&bytes[16..])
                    .read_to_end(&mut logical)
                    .unwrap();
                let hash = db::BlobId::for_bytes(&logical).to_string();
                assert_eq!(
                    path.file_name().unwrap().to_str().unwrap(),
                    hash.strip_prefix("blob:").unwrap()
                );
                std::fs::write(path, logical).unwrap();
            }
        }
        let legacy = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let legacy_history = legacy.history_state();
        // Existing Desktop open intentionally starts a fresh author history.
        assert!(!legacy_history.can_undo);
        assert_eq!(
            format!("{:?}", legacy.current_explorer_snapshot().entries),
            final_entries
        );
        drop(legacy);
        let mut lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        let publisher = ProjectPublisher::new(storage);
        let head = publisher.head().await.unwrap().unwrap();
        let guard = || {
            lease
                .heartbeat()
                .map_err(|error| ProjectCommitError::InvalidPlan(error.to_string()))
        };
        let report = publisher.compact_objects(&head, guard).await.unwrap();
        assert!(report.rewritten_objects > 0);
        assert!(report.after_bytes < report.before_bytes);
        assert_eq!(publisher.head().await.unwrap().unwrap(), head);
        drop(lease);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(reopened.manifest().project_id, project);
        assert_eq!(reopened.revision(), revision);
        assert_eq!(reopened.history_state(), legacy_history);
        assert_eq!(
            format!("{:?}", reopened.current_explorer_snapshot().entries),
            final_entries
        );
        for index in 0..30 {
            assert_eq!(
                reopened
                    .execute_command(
                        ProjectCommand::CreateFolder {
                            parent: ProjectEntryRef::Project { id: project },
                            name: format!("New-{index:03}"),
                        },
                        "Post-compaction edit"
                    )
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        let edited_entries = format!("{:?}", reopened.current_explorer_snapshot().entries);
        for _ in 0..30 {
            assert_eq!(
                reopened
                    .execute_command(ProjectCommand::Undo, "Undo retained")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        assert_eq!(
            format!("{:?}", reopened.current_explorer_snapshot().entries),
            final_entries
        );
        for _ in 0..30 {
            assert_eq!(
                reopened
                    .execute_command(ProjectCommand::Redo, "Redo retained")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        drop(reopened);
        let cold = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            format!("{:?}", cold.current_explorer_snapshot().entries),
            edited_entries
        );
        #[cfg(feature = "memory-first-authoring")]
        {
            use cell_project::{
                ProjectSessionCommandPort, ProjectSessionEditStatus, ProjectSessionSaveHistory,
            };
            let published = cold.revision();
            let accepted = cold
                .accept_session_edit(
                    ids.generate(),
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project { id: project },
                        name: "Recovered-author-folder".into(),
                    },
                    "Unsaved recovery edit".into(),
                    published,
                    cold.edit_cursor().unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
            cold.flush_session_recovery().await.unwrap();
            let recovery_entries = format!("{:?}", cold.current_explorer_snapshot().entries);
            drop(cold);
            let mut lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &root)
                .build()
                .unwrap();
            let publisher = ProjectPublisher::new(storage);
            let head = publisher.head().await.unwrap().unwrap();
            publisher
                .compact_objects(&head, || {
                    lease
                        .heartbeat()
                        .map_err(|e| ProjectCommitError::InvalidPlan(e.to_string()))
                })
                .await
                .unwrap();
            drop(lease);
            let recovered = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
                .await
                .unwrap();
            let candidates = recovered.recovery_candidates().await.unwrap();
            let candidate = candidates
                .iter()
                .find(|c| c.base_matches_current_head)
                .unwrap();
            recovered
                .restore_session_recovery(candidate.paths.clone())
                .await
                .unwrap();
            assert_eq!(
                format!("{:?}", recovered.current_explorer_snapshot().entries),
                recovery_entries
            );
            for command in [ProjectCommand::Undo, ProjectCommand::Redo] {
                let result = recovered
                    .accept_session_edit(
                        ids.generate(),
                        command,
                        "Recovered history".into(),
                        published,
                        recovered.edit_cursor().unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            }
            assert_eq!(
                format!("{:?}", recovered.current_explorer_snapshot().entries),
                recovery_entries
            );
            let saved = recovered
                .save_all_session_edits_with_history(
                    ids.generate(),
                    "Preserve recovered".into(),
                    published,
                    recovered.edit_cursor().unwrap(),
                    ProjectSessionSaveHistory::Preserve,
                )
                .await
                .unwrap();
            assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
            drop(recovered);
            let cold = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
                .await
                .unwrap();
            assert_eq!(
                format!("{:?}", cold.current_explorer_snapshot().entries),
                recovery_entries
            );
        }
    });
}
