#![cfg(not(target_arch = "wasm32"))]

#[path = "current_project_fixture.rs"]
mod current_project_fixture;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectCommandError, DesktopProjectOpenError, DesktopProjectSession,
    DesktopProjectSessionRegistry, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectEntryRef, ProjectEntryState, ProjectExternalChangeState, ProjectSessionQueryPort,
};
use cell_project::{DesktopProjectStoreProvider, ProjectLocator, ProjectStoreProvider};
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};

#[test]
fn narrow_project_revision_tracks_commands_without_author_or_history_changes() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    let query = &session as &dyn ProjectSessionQueryPort;
    let first = query.current_project_revision().unwrap();
    let history = session.history_state();
    assert_eq!(query.current_project_revision().unwrap(), first);
    assert_eq!(session.history_state(), history);
    let result = session
        .execute_command(
            ProjectCommand::CreateCheckpoint {
                message: "revision query checkpoint".into(),
            },
            "revision query checkpoint",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    let next = query.current_project_revision().unwrap();
    assert!(next.value() > first.value());
    assert_eq!(next, session.revision());
}

#[test]
fn authoritative_unsaved_query_distinguishes_dirty_from_available_undo() {
    struct Adapter;
    impl cell_project::ProjectDomainAdapter for Adapter {
        fn domain(&self) -> cell_semantics::SemanticName {
            "test.unsaved_query".parse().unwrap()
        }
        fn supports(&self, kind: &AssetKind) -> bool {
            *kind == AssetKind::Binary
        }
        fn create_document(
            &self,
            _: db::AssetId,
        ) -> Result<Vec<u8>, cell_project::ProjectCommandError> {
            Ok(b"initial".to_vec())
        }
        fn validate_document(&self, bytes: &[u8]) -> Result<(), cell_project::ProjectCommandError> {
            if matches!(bytes, b"initial" | b"edited") {
                Ok(())
            } else {
                Err(cell_project::ProjectCommandError::new(
                    cell_project::ProjectErrorCode::InvalidRequest,
                    "invalid query test body",
                ))
            }
        }
        fn apply_action(
            &self,
            _: db::AssetId,
            _: &[u8],
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<cell_project::ProjectDomainApplyResult, cell_project::ProjectCommandError>
        {
            Ok(cell_project::ProjectDomainApplyResult {
                bytes: b"edited".to_vec(),
                diff: Default::default(),
                reverse_diff: Default::default(),
            })
        }
    }
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    session
        .register_domain_adapter(std::sync::Arc::new(Adapter))
        .unwrap();
    assert!(!session.has_unsaved_author_changes().unwrap());
    let created = session
        .execute_command_with_merge(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                kind: AssetKind::Binary,
                name: "Query.bin".into(),
            },
            "Create",
            None,
        )
        .unwrap();
    assert_eq!(created.status, ProjectCommandStatus::Applied);
    let catalog = session.current_catalog();
    let asset = catalog
        .assets
        .values()
        .find(|asset| asset.path.as_str() == "Query.bin")
        .unwrap()
        .id;
    assert!(session.history_state().can_undo);
    assert!(
        !session.has_unsaved_author_changes().unwrap(),
        "history availability is not unsaved author data"
    );
    let request = cell_semantics::SemanticActionRequest {
        request_id: SequenceIdGenerator::new(91_900_010).generate(),
        operation: "test.edit".parse().unwrap(),
        target: cell_semantics::SemanticRef::document_path(
            "test.document".parse().unwrap(),
            asset.into_raw(),
            cell_semantics::SemanticPath::new("root").unwrap(),
        ),
        expected_revision: Some(0),
        arguments: Default::default(),
        dry_run: false,
    };
    let edited = session
        .execute_command_with_merge(
            ProjectCommand::ApplySemanticAction { asset, request },
            "Edit",
            None,
        )
        .unwrap();
    assert_eq!(edited.status, ProjectCommandStatus::Applied);
    assert!(session.has_unsaved_author_changes().unwrap());
    let saved = session
        .execute_command_with_merge(
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "Save".into(),
            },
            "Save",
            None,
        )
        .unwrap();
    assert_eq!(saved.status, ProjectCommandStatus::Applied);
    assert!(session.history_state().can_undo);
    assert!(!session.has_unsaved_author_changes().unwrap());
    let undo = session
        .execute_command_with_merge(ProjectCommand::Undo, "Undo", None)
        .unwrap();
    assert_eq!(undo.status, ProjectCommandStatus::Applied);
    assert!(
        session.has_unsaved_author_changes().unwrap(),
        "Undo Save restores the confirmed dirty author state"
    );
}

fn project_fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Demo.cell");
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace = ProjectWorkspace::create(&root, ProjectManifest::new(project, "Demo")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let mut repository = pollster::block_on(ResourceRepository::create(
        storage,
        SequenceIdGenerator::default(),
        "Demo",
    ))
    .unwrap();
    assert_eq!(repository.catalog().project_id, project);
    pollster::block_on(repository.create_asset(
        AssetKind::Blueprint,
        AssetPath::new("Blueprints/Player.bp").unwrap(),
        "Player",
    ))
    .unwrap();
    crate::current_project_fixture::initialize(&root);
    (temporary, root)
}

#[test]
fn explicit_readonly_recovery_view_preserves_the_registered_writer_and_head() {
    let (temporary, root) = project_fixture();
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("users"));
    let locator = ProjectLocator::DesktopPath(root.clone());
    let writer =
        pollster::block_on(provider.open_project(locator.clone(), ProjectAccessMode::Writable))
            .unwrap();
    let project = writer.manifest().project_id;
    let head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
    let mismatch = match pollster::block_on(
        provider.open_project(locator.clone(), ProjectAccessMode::ReadOnly),
    ) {
        Ok(_) => panic!("ordinary open cannot reinterpret a registered writer as read-only"),
        Err(error) => error,
    };
    assert_eq!(
        mismatch.code(),
        cell_project::ProjectStoreErrorCode::Conflict
    );
    let normal =
        pollster::block_on(provider.open_project(locator.clone(), ProjectAccessMode::Writable))
            .unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&writer, &normal),
        "ordinary open retains its registry contract"
    );
    assert_eq!(normal.access_mode().unwrap(), ProjectAccessMode::Writable);
    let view =
        pollster::block_on(provider.open_project_readonly_recovery(locator.clone(), project))
            .unwrap();
    assert!(!std::sync::Arc::ptr_eq(&writer, &view));
    assert_eq!(view.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    assert_eq!(view.manifest().project_id, project);
    assert_eq!(view.current_catalog().unwrap().project_id, project);
    assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
    assert!(root.join(".cell/session.lock").exists());
    assert!(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable
        ))
        .is_err()
    );
    let wrong = SequenceIdGenerator::new(91_910_010).generate();
    assert!(
        pollster::block_on(provider.open_project_readonly_recovery(locator.clone(), wrong))
            .is_err()
    );
    assert_eq!(std::fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
    drop(normal);
    drop(writer);
    assert!(!root.join(".cell/session.lock").exists());
    // A read-only recovery view did not occupy the registry's writer slot.
    let reopened =
        pollster::block_on(provider.open_project(locator, ProjectAccessMode::Writable)).unwrap();
    assert_eq!(reopened.access_mode().unwrap(), ProjectAccessMode::Writable);
    assert_eq!(view.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
}

#[test]
fn opens_metadata_only_and_projects_a_read_only_tree() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();

    assert_eq!(session.manifest().name, "Demo");
    let explorer = session.current_explorer_snapshot();
    let browser = session.current_browser_snapshot(None).unwrap();
    assert_eq!(explorer.project_id, session.manifest().project_id);
    assert_eq!(explorer.generation, session.revision().value());
    assert_eq!(browser.generation, explorer.generation);
    assert!(explorer.entries.iter().any(|entry| {
        matches!(entry.key, ProjectEntryRef::Asset { .. })
            && entry.state == ProjectEntryState::ReadOnly
    }));
    assert!(!root.join(".cell/session.lock").exists());
}

#[test]
fn writable_open_is_exclusive_and_releases_the_lease() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert!(root.join(".cell/session.lock").exists());
    assert!(matches!(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable
        )),
        Err(DesktopProjectOpenError::Lease(_))
    ));
    drop(session);
    assert!(!root.join(".cell/session.lock").exists());
}

#[test]
fn registry_returns_one_session_handle_for_one_project() {
    let (_temporary, root) = project_fixture();
    let registry = DesktopProjectSessionRegistry::new();
    let first = pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();
    let second = pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();

    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(registry.live_session_count(), 1);
}

#[test]
fn registry_does_not_silently_upgrade_a_read_only_session() {
    let (_temporary, root) = project_fixture();
    let registry = DesktopProjectSessionRegistry::new();
    let _read_only = pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();

    assert!(matches!(
        pollster::block_on(registry.open(&root, ProjectAccessMode::Writable)),
        Err(DesktopProjectOpenError::ExistingSessionReadOnly)
    ));
}

#[test]
fn missing_authoritative_head_is_an_explicit_open_error() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Missing.cell");
    let mut ids = SequenceIdGenerator::default();
    ProjectWorkspace::create(&root, ProjectManifest::new(ids.generate(), "Missing")).unwrap();

    assert!(matches!(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::ReadOnly
        )),
        Err(DesktopProjectOpenError::ResourceSession(_))
    ));
}

#[test]
fn writable_session_routes_explorer_commands_through_one_history_and_reopens() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    let project = ProjectEntryRef::Project {
        id: session.manifest().project_id,
    };
    let created_folder = session
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: project,
                name: "Scratch".into(),
            },
            "Create folder",
        )
        .unwrap();
    assert_eq!(created_folder.status, ProjectCommandStatus::Applied);
    let scratch = ProjectEntryRef::Folder {
        path: AssetPath::new("Scratch").unwrap(),
    };
    let created_asset = session
        .execute_command(
            ProjectCommand::CreateAsset {
                parent: scratch,
                name: "Draft.document".into(),
                kind: AssetKind::Document,
            },
            "Create asset",
        )
        .unwrap();
    assert_eq!(created_asset.status, ProjectCommandStatus::Applied);
    let asset = session
        .current_explorer_snapshot()
        .entries
        .into_iter()
        .find_map(|entry| {
            (entry.relative_path.as_ref().map(AssetPath::as_str) == Some("Scratch/Draft.document"))
                .then_some(entry.key)
        })
        .and_then(|entry| match entry {
            ProjectEntryRef::Asset { id } => Some(id),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        session
            .execute_command(
                ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: asset },
                    name: "Final.document".into(),
                },
                "Rename",
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        session
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: asset }],
                },
                "Delete",
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        session
            .execute_command(ProjectCommand::Undo, "Undo")
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert!(
        session
            .current_explorer_snapshot()
            .entries
            .iter()
            .any(|entry| matches!(entry.key, ProjectEntryRef::Asset { id } if id == asset))
    );
    assert_eq!(
        session
            .execute_command(ProjectCommand::Redo, "Redo")
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert!(session.history_state().can_undo);
    let published_revision = session.revision();
    drop(session);

    let reopened = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert!(
        reopened
            .current_explorer_snapshot()
            .entries
            .iter()
            .any(|entry| {
                entry.relative_path.as_ref().map(AssetPath::as_str) == Some("Scratch")
            })
    );
    assert!(
        !reopened
            .current_explorer_snapshot()
            .entries
            .iter()
            .any(|entry| matches!(entry.key, ProjectEntryRef::Asset { id } if id == asset))
    );
    assert_eq!(reopened.revision(), published_revision);
    assert_eq!(
        reopened.current_explorer_snapshot().generation,
        published_revision.value()
    );
    assert_eq!(
        reopened.current_browser_snapshot(None).unwrap().generation,
        published_revision.value()
    );
    assert!(!reopened.history_state().can_undo);
    let published_catalog = reopened.current_catalog();
    drop(reopened);

    let head_path = root.join(cell_project::publication::PROJECT_HEAD_PATH);
    let head_before = std::fs::read(&head_path).unwrap();
    let read_only = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert!(published_revision.value() > 0);
    assert_eq!(read_only.revision(), published_revision);
    let explorer = ProjectSessionQueryPort::current_explorer_snapshot(&read_only).unwrap();
    assert_eq!(explorer.generation, published_revision.value());
    assert_eq!(explorer, read_only.current_explorer_snapshot());
    assert_eq!(
        ProjectSessionQueryPort::current_catalog(&read_only).unwrap(),
        published_catalog
    );
    let browser = ProjectSessionQueryPort::current_browser_snapshot(
        &read_only,
        Some(&ProjectEntryRef::Folder {
            path: AssetPath::new("Scratch").unwrap(),
        }),
    )
    .unwrap();
    assert_eq!(browser.generation, published_revision.value());
    assert!(
        !browser
            .entries
            .iter()
            .any(|entry| matches!(entry.key, ProjectEntryRef::Asset { id } if id == asset))
    );
    assert!(
        explorer
            .entries
            .iter()
            .all(|entry| entry.state == ProjectEntryState::ReadOnly)
    );
    assert!(
        !ProjectSessionQueryPort::history_state(&read_only)
            .unwrap()
            .can_undo
    );
    assert!(matches!(
        read_only.execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: read_only.manifest().project_id
                },
                name: "Forbidden".into(),
            },
            "Read-only create",
        ),
        Err(DesktopProjectCommandError::ReadOnly)
    ));
    assert!(!root.join(".cell/session.lock").exists());
    assert_eq!(std::fs::read(&head_path).unwrap(), head_before);
}

#[test]
fn external_content_stays_pending_until_resolved_and_conflicts_with_local_history() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    std::fs::write(root.join("Content/Documents/external.txt"), "external").unwrap();
    assert!(matches!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::ReloadAvailable { .. }
    ));
    assert!(session.reload_external_changes().is_err());
    assert!(matches!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::ReloadAvailable { .. }
    ));
    // An unsupported import cannot be silently acknowledged. Resolve this
    // synthetic addition externally before exercising the independent dirty gate.
    std::fs::remove_file(root.join("Content/Documents/external.txt")).unwrap();
    assert_eq!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged
    );

    session
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Local".into(),
            },
            "Local edit",
        )
        .unwrap();
    std::fs::write(root.join("Content/Documents/conflict.txt"), "conflict").unwrap();
    assert!(matches!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Conflict { .. }
    ));
    assert!(matches!(
        session.execute_command(ProjectCommand::Undo, "Undo"),
        Err(
            cell_project::DesktopProjectCommandError::ExternalChangesPending(
                ProjectExternalChangeState::Conflict { .. }
            )
        )
    ));
}

#[test]
fn pretty_printed_head_is_accepted_at_open_but_later_disk_edits_are_detected() {
    let (_temporary, root) = project_fixture();
    // First open installs the local trusted-host policy bootstrap in the current project.
    drop(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    let head_path = root.join(".cell/HEAD.json");
    let head: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&head_path).unwrap()).unwrap();
    let pretty = serde_json::to_vec_pretty(&head).unwrap();
    assert_ne!(pretty, std::fs::read(&head_path).unwrap());
    std::fs::write(&head_path, &pretty).unwrap();

    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert_eq!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged,
        "the accepted Head image must be the exact bytes already on disk"
    );
    let result = session
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Editable".into(),
            },
            "Native edit",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    assert_eq!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged
    );

    let mut changed = std::fs::read(&head_path).unwrap();
    changed.push(b' ');
    std::fs::write(&head_path, changed).unwrap();
    assert_ne!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged
    );
}

#[test]
fn desktop_port_prepared_commands_keep_reviewed_diff_and_reject_stale_application() {
    use cell_project::ProjectSessionCommandPort;
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    let project = session.manifest().project_id;
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().generation);
    let command = ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project { id: project },
        name: "Reviewed".into(),
    };
    let plan = pollster::block_on(ProjectSessionCommandPort::prepare_command(
        &session,
        command.clone(),
        "Reviewed".into(),
        revision,
    ))
    .unwrap();
    assert!(!root.join("Content/Reviewed").exists());
    session
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "Other".into(),
            },
            "Other",
        )
        .unwrap();
    let result =
        pollster::block_on(ProjectSessionCommandPort::apply_prepared(&session, plan)).unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Conflict);
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().generation);
    let plan = pollster::block_on(ProjectSessionCommandPort::prepare_command(
        &session,
        command,
        "Reviewed".into(),
        revision,
    ))
    .unwrap();
    let preview = plan.preview().clone();
    let result =
        pollster::block_on(ProjectSessionCommandPort::apply_prepared(&session, plan)).unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    assert_eq!(result.command_id, preview.command_id);
    assert_eq!(result.diff.changes, preview.changes);
    drop(session);
    let reopened = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert!(
        reopened
            .current_explorer_snapshot()
            .entries
            .iter()
            .any(|entry| entry.display_name == "Reviewed")
    );
}
