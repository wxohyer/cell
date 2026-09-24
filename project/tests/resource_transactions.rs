use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectEntryRef, ProjectErrorCode, ProjectResourceSession,
    ProjectResourceState, ProjectRevision,
};
use cell_storage::{DesktopFsStorage, MemoryStorage, Storage, StorageScheme};
use db::{AssetKind, AssetPath, BlobId, DependencyEdge, HistoryLimits, ProjectId, ResourceCatalog};

const CAPABILITIES: &[&str] = &[
    "asset.view",
    "project.resource.create",
    "project.resource.rename",
    "project.resource.move",
    "project.resource.duplicate",
    "project.resource.delete",
    "project.resource.restore",
    "project.resource.set_entrypoint",
    "project.resource.import",
    "project.checkpoint",
];

#[test]
fn prepared_command_is_invalid_after_same_revision_session_reload() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let request = fixture.request(ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: fixture.project,
            },
            name: "AfterReload".into(),
        });
        let prepared = fixture.session.prepare_command(&request).await.unwrap();
        fixture.session.reload_from_storage().await.unwrap();
        assert_eq!(fixture.session.revision(), request.expected_revision);
        let result = fixture.session.apply_prepared(prepared).await;
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::RevisionConflict
        );
    });
}

struct Fixture {
    principal: PrincipalContext,
    other_principal: PrincipalContext,
    commands: SequenceIdGenerator,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    project: ProjectId,
}

impl Fixture {
    async fn new(limits: HistoryLimits) -> Self {
        let mut ids = SequenceIdGenerator::new(10_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let other_principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Transactions");
        let scope = project_scope(project);
        for capability in CAPABILITIES {
            let policy: PolicyId = ids.generate();
            catalog
                .policies
                .insert(PolicyRule::new(
                    policy,
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(100_000),
            limits,
        )
        .await
        .unwrap();
        Self {
            principal,
            other_principal,
            commands: SequenceIdGenerator::new(200_000),
            session,
            project,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        let label = format!("{command:?}");
        ProjectCommandRequest {
            command_id: self.commands.generate::<ProjectCommandId>(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label,
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn execute(&mut self, command: ProjectCommand) {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(
            result.diff.from_revision.value() + 1,
            result.revision.value()
        );
        assert_eq!(result.diff.to_revision, result.revision);
    }
}

#[test]
fn every_resource_command_is_reversible_and_preserves_asset_identity() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };
        fixture
            .execute(ProjectCommand::CreateFolder {
                parent: root.clone(),
                name: "Scratch".into(),
            })
            .await;
        let scratch = ProjectEntryRef::Folder {
            path: AssetPath::new("Scratch").unwrap(),
        };
        fixture
            .execute(ProjectCommand::CreateAsset {
                parent: scratch,
                name: "Player.blueprint".into(),
                kind: AssetKind::Blueprint,
            })
            .await;
        let asset = fixture
            .session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("Scratch/Player.blueprint").unwrap())
            .unwrap()
            .id;

        fixture
            .execute(ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: asset },
                name: "Hero.blueprint".into(),
            })
            .await;
        fixture
            .execute(ProjectCommand::MoveEntries {
                targets: vec![ProjectEntryRef::Asset { id: asset }],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Blueprints").unwrap(),
                },
            })
            .await;
        assert_eq!(
            fixture.session.state().catalog.assets[&asset].path.as_str(),
            "Blueprints/Hero.blueprint"
        );

        fixture
            .execute(ProjectCommand::DuplicateAssets {
                assets: vec![asset],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Blueprints").unwrap(),
                },
            })
            .await;
        assert!(
            fixture
                .session
                .state()
                .catalog
                .asset_by_path(&AssetPath::new("Blueprints/Hero Copy.blueprint").unwrap())
                .is_some()
        );

        fixture
            .execute(ProjectCommand::SetEntrypoint {
                role: "main.blueprint".into(),
                asset: Some(asset),
            })
            .await;
        fixture
            .execute(ProjectCommand::DeleteEntries {
                targets: vec![ProjectEntryRef::Asset { id: asset }],
            })
            .await;
        assert!(!fixture.session.state().catalog.assets.contains_key(&asset));
        assert!(
            !fixture
                .session
                .state()
                .entrypoints
                .contains_key("main.blueprint")
        );

        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&asset].id,
            asset,
            "undo must restore the same persistent asset identity"
        );
        assert_eq!(fixture.session.state().entrypoints["main.blueprint"], asset);
        fixture.execute(ProjectCommand::Redo).await;
        assert!(!fixture.session.state().catalog.assets.contains_key(&asset));

        fixture
            .execute(ProjectCommand::RestoreEntries {
                targets: vec![ProjectEntryRef::Asset { id: asset }],
            })
            .await;
        assert_eq!(fixture.session.state().catalog.assets[&asset].id, asset);
        assert!(!fixture.session.history_state().can_redo);
    });
}

#[test]
fn folder_changes_are_atomic_and_dependency_impact_blocks_unsafe_delete() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };
        fixture
            .execute(ProjectCommand::CreateFolder {
                parent: root.clone(),
                name: "Feature".into(),
            })
            .await;
        let feature = ProjectEntryRef::Folder {
            path: AssetPath::new("Feature").unwrap(),
        };
        fixture
            .execute(ProjectCommand::CreateAsset {
                parent: feature.clone(),
                name: "Target.scene".into(),
                kind: AssetKind::Scene,
            })
            .await;
        fixture
            .execute(ProjectCommand::CreateAsset {
                parent: root.clone(),
                name: "Source.blueprint".into(),
                kind: AssetKind::Blueprint,
            })
            .await;
        let target = fixture
            .session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("Feature/Target.scene").unwrap())
            .unwrap()
            .id;
        let source = fixture
            .session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("Source.blueprint").unwrap())
            .unwrap()
            .id;
        fixture
            .session
            .state()
            .catalog
            .dependencies
            .is_empty()
            .then_some(())
            .unwrap();

        // Recreate the session with one persisted dependency because catalog mutation is only
        // allowed before the transaction session starts.
        let mut state = fixture.session.state().clone();
        state.catalog.dependencies.push(DependencyEdge {
            source,
            target,
            pinned_revision: None,
            role: "scene".into(),
        });
        let storage = MemoryStorage::default();
        fixture.session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(300_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();

        let request = fixture.request(ProjectCommand::DeleteEntries {
            targets: vec![feature.clone()],
        });
        let result = fixture.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidRequest);
        assert!(fixture.session.state().catalog.assets.contains_key(&target));

        fixture
            .execute(ProjectCommand::DeleteEntries {
                targets: vec![feature.clone(), ProjectEntryRef::Asset { id: source }],
            })
            .await;
        assert!(!fixture.session.state().catalog.assets.contains_key(&target));
        fixture
            .execute(ProjectCommand::RestoreEntries {
                targets: vec![feature],
            })
            .await;
        assert_eq!(fixture.session.state().catalog.assets[&target].id, target);
    });
}

#[test]
fn revision_permission_path_and_dry_run_failures_have_zero_side_effects() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };

        let mut stale = fixture.request(ProjectCommand::CreateFolder {
            parent: root.clone(),
            name: "Stale".into(),
        });
        stale.expected_revision = ProjectRevision::new(4);
        let stale_result = fixture.session.execute(&stale).await;
        assert_eq!(stale_result.status, ProjectCommandStatus::Conflict);

        let mut denied = fixture.request(ProjectCommand::CreateFolder {
            parent: root.clone(),
            name: "Denied".into(),
        });
        denied.principal = fixture.other_principal.clone();
        let denied_result = fixture.session.execute(&denied).await;
        assert_eq!(denied_result.status, ProjectCommandStatus::Rejected);
        assert_eq!(
            denied_result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );

        let invalid = fixture.request(ProjectCommand::CreateFolder {
            parent: root.clone(),
            name: "../escape".into(),
        });
        assert_eq!(
            fixture.session.execute(&invalid).await.status,
            ProjectCommandStatus::Rejected
        );

        let mut dry_run = fixture.request(ProjectCommand::CreateFolder {
            parent: root,
            name: "Preview".into(),
        });
        dry_run.dry_run = true;
        let dry_result = fixture.session.execute(&dry_run).await;
        assert_eq!(dry_result.status, ProjectCommandStatus::Validated);
        assert_eq!(fixture.session.revision(), ProjectRevision::INITIAL);
        assert!(!fixture.session.history_state().can_undo);
        assert!(
            !fixture
                .session
                .state()
                .folders
                .contains(&AssetPath::new("Preview").unwrap())
        );
    });
}

#[test]
fn operation_and_atomic_write_failures_preserve_old_state_after_reopen() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };
        let request = fixture.request(ProjectCommand::CreateFolder {
            parent: root.clone(),
            name: "HalfApplied".into(),
        });
        let failed = fixture
            .session
            .execute_with_operation_failure(&request, 1)
            .await;
        assert_eq!(failed.status, ProjectCommandStatus::Rejected);
        assert_eq!(fixture.session.revision(), ProjectRevision::INITIAL);
        assert!(!fixture.session.history_state().can_undo);
        assert!(
            !fixture
                .session
                .state()
                .folders
                .contains(&AssetPath::new("HalfApplied").unwrap())
        );

        fixture.session.storage().inject_next_write_failure();
        let request = fixture.request(ProjectCommand::CreateFolder {
            parent: root,
            name: "NotPublished".into(),
        });
        let failed = fixture.session.execute(&request).await;
        assert_eq!(failed.status, ProjectCommandStatus::Rejected);
        assert_eq!(fixture.session.revision(), ProjectRevision::INITIAL);

        let storage = fixture.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(400_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.revision(), ProjectRevision::INITIAL);
        assert!(
            !reopened
                .state()
                .folders
                .contains(&AssetPath::new("NotPublished").unwrap())
        );
    });
}

#[test]
fn experimental_delta_journal_is_disabled_on_memory_storage() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let error = fixture.session.enable_delta_journal().await.unwrap_err();
        assert!(matches!(
            error,
            cell_project::ProjectResourceSessionError::Command(error)
                if error.code == ProjectErrorCode::Unsupported
        ));
        assert!(!fixture.session.delta_journal_enabled());
    });
}

#[test]
fn disabled_journal_keeps_managed_desktop_commands_and_reopen_working() {
    pollster::block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let mut ids = SequenceIdGenerator::new(410_000);
        let project = ids.generate::<ProjectId>();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Desktop Journal");
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "project.resource.create".parse().unwrap(),
                project_scope(project),
                Effect::Allow,
            ))
            .unwrap();
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(411_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert!(matches!(session.enable_delta_journal().await,
            Err(cell_project::ProjectResourceSessionError::Command(error))
            if error.code == ProjectErrorCode::Unsupported));
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "journal folder".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "Journalled".into(),
            },
        };
        assert_eq!(
            session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        drop(session);

        let reopened_storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let mut reopened = ProjectResourceSession::open(
            reopened_storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(412_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert!(!reopened.delta_journal_enabled());
        assert!(reopened.enable_delta_journal().await.is_err());
        assert!(
            !directory
                .path()
                .join(cell_project::delta_journal::DELTA_JOURNAL_PATH)
                .exists()
        );
        assert!(
            reopened
                .state()
                .folders
                .contains(&AssetPath::new("Journalled").unwrap())
        );
    });
}

#[test]
fn untrusted_journal_cannot_publish_and_is_preserved_for_diagnosis() {
    pollster::block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let mut ids = SequenceIdGenerator::new(420_000);
        let project = ids.generate::<ProjectId>();
        let principal = PrincipalContext::new(ids.generate());
        let catalog = ResourceCatalog::new(project, "Replay Journal");
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let precondition = BlobId::for_bytes(&serde_json::to_vec(&state).unwrap());
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(421_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        drop(session);

        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let path = AssetPath::new("Recovered").unwrap();
        let payload = cell_project::delta_journal::DeltaReplayPayload::forward(vec![
            cell_project::ProjectResourceOperation::SetFolder {
                path: path.clone(),
                before: false,
                after: true,
            },
        ]);
        let mut journal = cell_project::delta_journal::DeltaJournal::default();
        let record = cell_project::delta_journal::DeltaJournalRecord::prepared(
            0,
            project.to_string(),
            "replay",
            0,
            1,
            "project.change_set",
            1,
            serde_json::to_vec(&payload).unwrap(),
            precondition,
        )
        .unwrap();
        journal.append_prepared(record).unwrap();
        journal.commit(0).unwrap();
        cell_project::delta_journal::persist_delta_journal(
            &storage,
            &journal,
            &cell_storage::OperationContext::default(),
        )
        .await
        .unwrap();
        drop(storage);

        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, directory.path())
            .build()
            .unwrap();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(422_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        let journal_path = directory
            .path()
            .join(cell_project::delta_journal::DELTA_JOURNAL_PATH);
        let head_path = directory
            .path()
            .join(cell_project::publication::PROJECT_HEAD_PATH);
        let journal_before = std::fs::read(&journal_path).unwrap();
        let head_before = std::fs::read(&head_path).unwrap();
        assert!(reopened.enable_delta_journal().await.is_err());
        assert!(matches!(reopened.recover_delta_journal(&principal).await,
            Err(cell_project::ProjectResourceSessionError::Command(error))
            if error.code == ProjectErrorCode::Unsupported));
        assert_eq!(reopened.revision().value(), 0);
        assert!(!reopened.state().folders.contains(&path));
        assert_eq!(std::fs::read(&journal_path).unwrap(), journal_before);
        assert_eq!(std::fs::read(&head_path).unwrap(), head_before);
    });
}

#[test]
fn history_limits_trim_old_entries_and_new_edits_clear_redo() {
    pollster::block_on(async {
        let limits = HistoryLimits::new(2, 1024 * 1024).unwrap();
        let mut fixture = Fixture::new(limits).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };
        for name in ["One", "Two", "Three"] {
            fixture
                .execute(ProjectCommand::CreateFolder {
                    parent: root.clone(),
                    name: name.into(),
                })
                .await;
        }
        assert_eq!(fixture.session.history_state().undo_len, 2);
        fixture.execute(ProjectCommand::Undo).await;
        assert!(fixture.session.history_state().can_redo);
        fixture
            .execute(ProjectCommand::CreateFolder {
                parent: root,
                name: "Four".into(),
            })
            .await;
        assert!(!fixture.session.history_state().can_redo);
    });
}

#[test]
fn each_resource_operation_roundtrips_through_the_single_history() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };
        roundtrip(
            &mut fixture,
            ProjectCommand::CreateFolder {
                parent: root.clone(),
                name: "Roundtrip".into(),
            },
        )
        .await;
        let folder = ProjectEntryRef::Folder {
            path: AssetPath::new("Roundtrip").unwrap(),
        };
        roundtrip(
            &mut fixture,
            ProjectCommand::CreateAsset {
                parent: folder.clone(),
                name: "Item.ui".into(),
                kind: AssetKind::Custom("ui".into()),
            },
        )
        .await;
        let asset = fixture
            .session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("Roundtrip/Item.ui").unwrap())
            .unwrap()
            .id;
        roundtrip(
            &mut fixture,
            ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: asset },
                name: "Renamed.ui".into(),
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::MoveEntries {
                targets: vec![ProjectEntryRef::Asset { id: asset }],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("UI").unwrap(),
                },
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::DuplicateAssets {
                assets: vec![asset],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("UI").unwrap(),
                },
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::SetEntrypoint {
                role: "main.ui".into(),
                asset: Some(asset),
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::DeleteEntries {
                targets: vec![ProjectEntryRef::Asset { id: asset }],
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::RestoreEntries {
                targets: vec![ProjectEntryRef::Asset { id: asset }],
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::RenameEntry {
                target: folder.clone(),
                name: "FolderRenamed".into(),
            },
        )
        .await;
        roundtrip(
            &mut fixture,
            ProjectCommand::MoveEntries {
                targets: vec![ProjectEntryRef::Folder {
                    path: AssetPath::new("FolderRenamed").unwrap(),
                }],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Documents").unwrap(),
                },
            },
        )
        .await;
    });
}

#[test]
fn every_injected_operation_position_rolls_back_and_budget_rejection_is_clean() {
    pollster::block_on(async {
        for position in 0..=2 {
            let mut fixture = Fixture::new(HistoryLimits::default()).await;
            let request = fixture.request(ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: fixture.project,
                },
                name: format!("Failure{position}"),
            });
            assert_eq!(
                fixture
                    .session
                    .prepare(&request)
                    .await
                    .unwrap()
                    .operations()
                    .len(),
                2
            );
            let result = fixture
                .session
                .execute_with_operation_failure(&request, position)
                .await;
            assert_eq!(result.status, ProjectCommandStatus::Rejected);
            assert_eq!(fixture.session.revision(), ProjectRevision::INITIAL);
            assert!(!fixture.session.history_state().can_undo);
        }

        let mut fixture = Fixture::new(HistoryLimits::new(10, 1).unwrap()).await;
        let request = fixture.request(ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: fixture.project,
            },
            name: "TooLarge".into(),
        });
        let result = fixture.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(fixture.session.revision(), ProjectRevision::INITIAL);
        assert!(!fixture.session.history_state().can_undo);
    });
}

#[test]
fn undo_rechecks_permission_and_same_name_conflicts_do_not_mutate_history() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let root = ProjectEntryRef::Project {
            id: fixture.project,
        };
        fixture
            .execute(ProjectCommand::CreateFolder {
                parent: root.clone(),
                name: "Unique".into(),
            })
            .await;
        let before = fixture.session.state().clone();
        let before_history = fixture.session.history_state();

        let duplicate = fixture.request(ProjectCommand::CreateFolder {
            parent: root,
            name: "Unique".into(),
        });
        assert_eq!(
            fixture.session.execute(&duplicate).await.status,
            ProjectCommandStatus::Rejected
        );
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(fixture.session.history_state(), before_history);

        let mut undo = fixture.request(ProjectCommand::Undo);
        undo.principal = fixture.other_principal.clone();
        let denied = fixture.session.execute(&undo).await;
        assert_eq!(denied.status, ProjectCommandStatus::Rejected);
        assert_eq!(
            denied.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(fixture.session.history_state(), before_history);
    });
}

#[test]
fn multi_file_import_is_one_change_set_with_content_and_undo() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        let before = fixture.session.revision();
        fixture
            .execute(ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project {
                    id: fixture.project,
                },
                files: vec![
                    cell_project::ProjectImportFile {
                        name: "Robot.prefab".into(),
                        bytes: b"prefab".to_vec(),
                    },
                    cell_project::ProjectImportFile {
                        name: "Robot.glb".into(),
                        bytes: b"model".to_vec(),
                    },
                ],
            })
            .await;
        assert_eq!(fixture.session.revision().value(), before.value() + 1);
        assert_eq!(fixture.session.history_state().undo_len, 1);
        assert!(
            fixture
                .session
                .state()
                .catalog
                .assets
                .values()
                .any(|asset| {
                    asset.kind == AssetKind::Prefab && asset.path.as_str() == "Robot.prefab"
                })
        );
        assert!(
            fixture
                .session
                .state()
                .catalog
                .assets
                .values()
                .any(|asset| {
                    asset.kind == AssetKind::Model && asset.path.as_str() == "Robot.glb"
                })
        );
        assert_eq!(
            fixture
                .session
                .storage()
                .read(
                    &"project://Content/Robot.prefab".parse().unwrap(),
                    &cell_storage::OperationContext::default()
                )
                .unwrap(),
            b"prefab"
        );

        fixture.execute(ProjectCommand::Undo).await;
        assert!(fixture.session.state().catalog.assets.is_empty());
        fixture.execute(ProjectCommand::Redo).await;
        assert_eq!(fixture.session.state().catalog.assets.len(), 2);
    });
}

#[test]
fn checkpoint_is_persistent_but_does_not_enter_transient_undo_history() {
    pollster::block_on(async {
        let mut fixture = Fixture::new(HistoryLimits::default()).await;
        fixture
            .execute(ProjectCommand::CreateCheckpoint {
                message: "Recovery point".into(),
            })
            .await;
        assert_eq!(fixture.session.state().catalog.checkpoints.len(), 1);
        assert_eq!(fixture.session.history_state().undo_len, 0);
        let storage = fixture.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(900_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state().catalog.checkpoints.len(), 1);
        assert!(!reopened.history_state().can_undo);
    });
}

async fn roundtrip(fixture: &mut Fixture, command: ProjectCommand) {
    let before = fixture.session.state().clone();
    fixture.execute(command).await;
    let after = fixture.session.state().clone();
    assert_ne!(before, after);
    fixture.execute(ProjectCommand::Undo).await;
    let mut expected_undo = before.clone();
    for (id, record) in &after.catalog.assets {
        if !before.catalog.assets.contains_key(id) {
            expected_undo
                .catalog
                .retired_assets
                .insert(*id, record.clone());
        }
    }
    expected_undo
        .catalog
        .revisions
        .extend(after.catalog.revisions.clone());
    assert!(fixture.session.state().catalog.updated_at >= after.catalog.updated_at);
    expected_undo.catalog.updated_at = fixture.session.state().catalog.updated_at;
    assert_eq!(fixture.session.state(), &expected_undo);
    fixture.execute(ProjectCommand::Redo).await;
    let mut expected_redo = after;
    assert!(fixture.session.state().catalog.updated_at >= expected_undo.catalog.updated_at);
    expected_redo.catalog.updated_at = fixture.session.state().catalog.updated_at;
    assert_eq!(fixture.session.state(), &expected_redo);
}

fn project_scope(project: ProjectId) -> ScopePath {
    "project"
        .parse::<ScopePath>()
        .unwrap()
        .child(project.to_string())
        .unwrap()
}
