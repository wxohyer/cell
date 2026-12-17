use super::*;
use crate::{ProjectEntryRef, ProjectRevision};

fn create_asset(project: ProjectId, name: &str) -> ProjectCommand {
    ProjectCommand::CreateAsset {
        parent: ProjectEntryRef::Project { id: project },
        name: name.into(),
        kind: AssetKind::Document,
    }
}

fn main_asset(asset: Option<AssetId>) -> ProjectCommand {
    ProjectCommand::SetEntrypoint {
        role: "main".into(),
        asset,
    }
}

#[test]
fn browser_entry_edits_keep_open_documents_and_saved_roots_consistent() {
    pollster::block_on(async {
        use ProjectDocumentSource::{Author, Saved};
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("Browser.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider.register_domain_adapters(vec![Arc::new(Adapter)]).unwrap();
        let a = SystemIdGenerator.generate();
        let b = SystemIdGenerator.generate();
        let session = ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
            ProjectCreateRequest { name: "Browser".into(), locator: Some(locator.clone()) },
            ProjectDocumentInitialState {
                main: Some(a),
                assets: [("A.test", a), ("Nested/Sub/B.test", b)].into_iter().map(|(path, id)| AssetImport {
                    id, kind: AssetKind::Document, path: AssetPath::new(path).unwrap(),
                    display_name: path.rsplit('/').next().unwrap().into(), tags: Default::default(),
                    message: String::new(), bytes: b"before".to_vec(),
                }).collect(),
            },
        ).await.unwrap();
        let asset = |id| ProjectEntryRef::Asset { id };
        let folder = |name: &str| ProjectEntryRef::Folder { path: AssetPath::new(name).unwrap() };
        let rename = |target, name: &str| ProjectCommand::RenameEntry { target, name: name.into() };
        let delete = |target| ProjectCommand::DeleteEntries { targets: vec![target] };
        let opened = session.open_document(a).await.unwrap();
        let old = opened.asset.current_revision;
        let b_view = session.open_document(b).await.unwrap().baseline;
        let execute = |cmd| session.execute_project_command(session.current_revision().unwrap(), SystemIdGenerator.generate(), cmd);
        assert!(execute(delete(asset(a))).await.is_err());
        assert!(execute(rename(asset(a),"Nested")).await.is_err());
        assert!(execute(rename(asset(a),"../bad")).await.is_err());
        assert!(execute(delete(folder("Missing"))).await.is_err());
        assert_eq!(session.current_revision().unwrap(), ProjectRevision::INITIAL);
        let renamed = execute(rename(asset(a),"Renamed.test")).await.unwrap();
        assert_eq!(renamed.status, ProjectCommandStatus::AcceptedInSession);
        let current = session.current_open_document(a).unwrap();
        assert_eq!(current.asset.display_name,"Renamed.test");
        assert_eq!(current.asset.current_revision,old);
        assert_eq!(current.working.encode(), b"before");
        assert_eq!(session.read_project_document_metadata(Author,a).await.unwrap(),current.asset);
        assert_eq!(session.read_project_document_metadata(Saved,a).await.unwrap().display_name,"A.test");
        session.flush_document_recovery().await.unwrap();
        execute(rename(folder("Nested"),"Moved")).await.unwrap();
        assert_eq!(session.current_open_document(b).unwrap().asset.path.as_str(),"Moved/Sub/B.test");
        assert!(session.list_project_documents(Author,None,10).await.unwrap().assets.iter().any(|x| x.path.as_str()=="Moved/Sub/B.test"));
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::SaveAll).await.unwrap();
        assert_eq!(session.read_project_document_metadata(Saved,a).await.unwrap().current_revision,old);
        let current = session.current_open_document(a).unwrap();
        session.execute_document_command(current.baseline,edit(current.baseline)).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        // Project undo must not rewind this later document edit.
        let before_history = session
            .document_history(session.current_open_document(a).unwrap().baseline)
            .unwrap();
        execute(ProjectCommand::Undo).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        assert_eq!(
            session
                .current_open_document(b)
                .unwrap()
                .asset
                .path
                .as_str(),
            "Nested/Sub/B.test"
        );
        let after_undo = session.current_open_document(a).unwrap();
        assert_eq!(after_undo.working.encode(), b"after");
        assert_eq!(
            session.document_history(after_undo.baseline).unwrap(),
            before_history
        );
        execute(ProjectCommand::Redo).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        assert_eq!(
            session
                .current_open_document(b)
                .unwrap()
                .asset
                .path
                .as_str(),
            "Moved/Sub/B.test"
        );
        execute(rename(asset(a), "Final.test")).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(delete(folder("Moved"))).await.unwrap();
        assert!(session.authorize_document_view(b_view).is_err());
        assert!(session.read_project_document_metadata(Author,b).await.is_err());
        assert_eq!(session.list_project_documents(Author,None,10).await.unwrap().assets.len(),1);
        assert_eq!(session.list_project_documents(Saved,None,10).await.unwrap().assets.len(),2);
        session.flush_document_recovery().await.unwrap();
        drop(session);
        let session=provider.open_document_project(locator.clone(), ProjectAccessMode::Writable).await.unwrap();
        assert!(session.open_document(b).await.is_err());
        assert!(session.open_saved_document(b).await.is_ok());
        let current=session.open_document(a).await.unwrap();
        assert_eq!(current.working.encode(),b"after");
        assert_eq!(current.asset.display_name,"Final.test");
        session.execute_project_command(session.current_revision().unwrap(), SystemIdGenerator.generate(), ProjectCommand::SaveAll).await.unwrap();
        drop(session);
        let session=provider.open_document_project(locator, ProjectAccessMode::ReadOnly).await.unwrap();
        assert!(session.open_saved_document(b).await.is_err());
        assert_eq!(session.open_saved_document(a).await.unwrap().asset.path.as_str(),"Final.test");
        assert!(session.execute_project_command(session.current_revision().unwrap(),SystemIdGenerator.generate(),rename(asset(a),"Changed.test")).await.is_err());
    });
}

#[test]
fn empty_project_commands_recover_dirty_and_publish_exact_saved() {
    pollster::block_on(async {
        use ProjectDocumentSource::{Author, Saved};

        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("Empty.cell");
        let locator = ProjectLocator::DesktopPath(path.clone());
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let request = ProjectCreateRequest {
            locator: Some(locator.clone()),
            name: "Empty".into(),
        };
        let lifecycle = ProjectLifecycleCommands::trusted_local(&provider);
        let original = crate::ProjectLifecycleRequest::create(request.clone());
        let lifecycle_command = original.command_id;
        let session = lifecycle
            .create_empty_document_project_for_request(original)
            .await
            .unwrap();
        assert!(
            matches!(lifecycle.create_empty_document_project(request).await,
            Err(error) if error.code() == ProjectStoreErrorCode::AlreadyExists)
        );
        let project = session.manifest().project_id;
        let storage = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let (head, _) = read_selected_head(&storage, &OperationContext::default())
            .await
            .unwrap();
        let origin =
            crate::document_storage::segment::DocumentSegment::new(project, lifecycle_command, 0);
        assert_eq!(head.checkpoint.segment, origin.inventory_entry().0);
        assert_eq!(session.state().unwrap().author, 0);
        assert!(
            session
                .project_manifest(Author)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        assert!(
            session
                .project_manifest(Saved)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        assert!(
            session
                .list_project_documents(Author, None, 1)
                .await
                .unwrap()
                .assets
                .is_empty()
        );
        let create_id = SystemIdGenerator.generate();
        let create = create_asset(project, "Main.test");
        let ticket = session
            .project_command_result_ticket(ProjectRevision::INITIAL, create_id, &create)
            .unwrap();
        assert!(matches!(
            session.query_command_result(ticket.clone()).await.unwrap(),
            ProjectDocumentCommandOutcome::NotCommitted
        ));
        let plan = session
            .prepare_project_command(ProjectRevision::INITIAL, create_id, create.clone())
            .await
            .unwrap();
        assert_eq!(plan.preview().command_id, create_id);
        assert_eq!(plan.preview().expected_revision, ProjectRevision::INITIAL);
        assert_eq!(plan.document_project_result_ticket(), Some(ticket.clone()));
        assert_eq!(
            session.current_revision().unwrap(),
            ProjectRevision::INITIAL
        );
        let reviewed = plan.preview().clone();
        let accepted = session.apply_prepared_project_command(plan).await.unwrap();
        assert_eq!(accepted.diff.changes, reviewed.changes);
        assert_eq!(accepted.status, ProjectCommandStatus::AcceptedInSession);
        assert_eq!(accepted.revision.value(), 1);
        assert!(matches!(
            session.query_command_result(ticket.clone()).await.unwrap(),
            ProjectDocumentCommandOutcome::AwaitingRecovery
        ));
        let [
            ProjectChange::EntryCreated { entry },
            ProjectChange::WorkingCopyChanged {
                asset: dirty,
                dirty: true,
            },
        ] = accepted.diff.changes.as_slice()
        else {
            panic!("create must return the standard EntryCreated diff");
        };
        let ProjectEntryRef::Asset { id: asset } = entry.key else {
            panic!("new asset identity");
        };
        assert_eq!(asset, *dirty);
        assert_eq!(reviewed.affected_assets, vec![asset]);
        assert_eq!(
            session
                .list_project_documents(Author, None, 1)
                .await
                .unwrap()
                .assets[0]
                .id,
            asset
        );
        assert!(
            session
                .list_project_documents(Saved, None, 1)
                .await
                .unwrap()
                .assets
                .is_empty()
        );
        let current = session.open_document(asset).await.unwrap();
        assert!(current.dirty && current.asset.current_revision.is_none());
        assert_eq!(current.working.encode(), b"initial");
        assert_eq!(
            session
                .read_project_document_metadata(Author, asset)
                .await
                .unwrap(),
            current.asset
        );
        assert!(matches!(
            session.read_project_document_metadata(Saved, asset).await,
            Err(error) if error.code() == ProjectSessionErrorCode::NotFound
        ));
        assert!(matches!(session.open_saved_document(asset).await,
            Err(error) if error.code() == ProjectSessionErrorCode::NotFound));
        assert_eq!(
            session
                .execute_project_command(ProjectRevision::new(0), create_id, create.clone())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RecoveryRequired
        );
        assert_eq!(session.flush_document_recovery().await.unwrap(), 1);
        assert_eq!(
            session
                .execute_project_command(
                    ProjectRevision::new(1),
                    SystemIdGenerator.generate(),
                    create.clone()
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::ExternalConflict
        );
        let entrypoint_id = SystemIdGenerator.generate();
        let plan = session
            .prepare_project_command(
                ProjectRevision::new(1),
                entrypoint_id,
                main_asset(Some(asset)),
            )
            .await
            .unwrap();
        assert_eq!(plan.affected_assets(), &[asset]);
        assert!(
            session
                .project_manifest(Author)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        let reviewed = plan.preview().clone();
        let entrypoint = session.apply_prepared_project_command(plan).await.unwrap();
        assert_eq!(entrypoint.diff.changes, reviewed.changes);
        assert_eq!(entrypoint.status, ProjectCommandStatus::AcceptedInSession);
        assert_eq!(
            session.project_manifest(Author).unwrap().entrypoints["main"],
            asset
        );
        assert!(
            session
                .project_manifest(Saved)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        assert!(!session.state().unwrap().publication_uncertain);
        assert_eq!(session.flush_document_recovery().await.unwrap(), 2);
        drop(session);

        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let state = session.state().unwrap();
        assert_eq!(
            (state.author, state.recovery_synced, state.saved_through),
            (2, 2, 0)
        );
        assert!(state.dirty);
        assert_eq!(
            session.project_manifest(Author).unwrap().entrypoints["main"],
            asset
        );
        assert!(
            session
                .project_manifest(Saved)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        for (id, command) in [(create_id, create), (entrypoint_id, main_asset(None))] {
            assert_eq!(
                session
                    .execute_project_command(ProjectRevision::new(2), id, command)
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::RevisionConflict
            );
        }
        assert_eq!(
            session.query_command_result(ticket.clone()).await.unwrap(),
            ProjectDocumentCommandOutcome::Synced {
                result: accepted.clone()
            }
        );
        let mut tampered = accepted.clone();
        tampered.diff.changes.pop();
        assert_eq!(
            session
                .acknowledge_observed_command_result(tampered)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidRequest
        );
        assert_eq!(
            session
                .acknowledge_observed_command_result(accepted)
                .await
                .unwrap(),
            ProjectDocumentCommandAcknowledgement::Acknowledged
        );
        assert!(matches!(
            session.query_command_result(ticket).await.unwrap(),
            ProjectDocumentCommandOutcome::Expired
        ));
        assert_eq!(session.state().unwrap(), state);

        let opened = session.open_document(asset).await.unwrap();
        let plan = session
            .prepare_project_command(
                ProjectRevision::new(2),
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        assert_eq!(plan.affected_assets(), &[asset]);
        let reviewed = plan.preview().clone();
        session.close_document_view(opened.baseline).await.unwrap();
        assert!(session.current_open_document(asset).is_err());
        assert_eq!(session.state().unwrap(), state);
        let saved = session.apply_prepared_project_command(plan).await.unwrap();
        assert_eq!(saved.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.command_id, reviewed.command_id);
        assert_eq!(saved.diff.changes, reviewed.changes);
        assert!(
            saved.diff.changes.iter().any(|change| matches!(
                change,
                ProjectChange::SettingsSavedSelectionChanged { .. }
            ))
        );
        assert!(saved.diff.changes.iter().any(|change| matches!(change,
            ProjectChange::AssetRevisionChanged { asset: id, before: None, after: Some(_) } if *id == asset)));
        let exact_saved = session
            .open_saved_document(asset)
            .await
            .unwrap()
            .asset
            .current_revision
            .unwrap();
        assert_eq!(
            session.project_manifest(Saved).unwrap().entrypoints["main"],
            asset
        );

        // Clearing the entrypoint is independently recoverable with the prior Saved intact.
        let cleared = session
            .execute_project_command(
                saved.revision,
                SystemIdGenerator.generate(),
                main_asset(None),
            )
            .await
            .unwrap();
        assert_eq!(
            session.flush_document_recovery().await.unwrap(),
            cleared.revision.value()
        );
        drop(session);

        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert!(
            session
                .project_manifest(Author)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        assert_eq!(
            session.project_manifest(Saved).unwrap().entrypoints["main"],
            asset
        );
        let metadata_only = session
            .execute_project_command(
                cleared.revision,
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        assert!(matches!(
            metadata_only.diff.changes.as_slice(),
            [ProjectChange::SettingsSavedSelectionChanged { .. }]
        ));
        drop(session);

        let session = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert!(!session.state().unwrap().dirty);
        assert!(
            session
                .project_manifest(Saved)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        let reopened = session.open_saved_document(asset).await.unwrap();
        assert_eq!(reopened.asset.current_revision, Some(exact_saved));
        assert_eq!(reopened.working.encode(), b"initial");
        assert_eq!(
            session
                .execute_project_command(
                    metadata_only.revision,
                    SystemIdGenerator.generate(),
                    main_asset(Some(asset)),
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::ReadOnly
        );
    });
}

#[test]
fn project_review_rejects_a_replaced_head_and_another_session() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temporary.path().join("Review.cell"));
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let first = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                locator: Some(locator.clone()),
                name: "Review".into(),
            })
            .await
            .unwrap();
        let plan = first
            .prepare_project_command(
                ProjectRevision::INITIAL,
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        assert!(plan.preview().changes.is_empty());
        let saved = first.apply_prepared_project_command(plan).await.unwrap();
        assert_eq!(saved.status, ProjectCommandStatus::Validated);
        assert_eq!(saved.revision, ProjectRevision::INITIAL);

        let create = first
            .execute_project_command(
                ProjectRevision::INITIAL,
                SystemIdGenerator.generate(),
                create_asset(first.manifest().project_id, "Main.test"),
            )
            .await
            .unwrap();
        first.flush_document_recovery().await.unwrap();
        let plan = first
            .prepare_project_command(
                create.revision,
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        first
            .acknowledge_observed_command_result(create.clone())
            .await
            .unwrap();
        assert_eq!(first.current_revision().unwrap(), create.revision);
        assert_eq!(
            first
                .apply_prepared_project_command(plan)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let plan = first
            .prepare_project_command(
                create.revision,
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        drop(first);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            reopened
                .apply_prepared_project_command(plan)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert!(reopened.state().unwrap().dirty);
        assert_eq!(reopened.current_revision().unwrap(), create.revision);
        assert_eq!(reopened.state().unwrap().saved_through, 0);
    });
}

#[test]
fn project_command_authorization_filters_directory_and_rejects_writes() {
    pollster::block_on(async {
        use cell_permission::{Effect, PolicyRule, SubjectSelector};
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("Restricted.cell");
        let layout = ProjectLayout::new(path.clone()).unwrap();
        std::fs::create_dir_all(layout.root()).unwrap();
        let mut manifest = ProjectManifest::new(SystemIdGenerator.generate(), "Restricted");
        manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
        manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
        let project = manifest.project_id;
        let hidden = SystemIdGenerator.generate();
        manifest.set_entrypoint("main", hidden);
        let principal = crate::host::local_principal(project, "desktop");
        let mut policies = PolicySet::new();
        for capability in ["project.view", "project.resource.set_entrypoint"] {
            policies
                .insert(PolicyRule::new(
                    SystemIdGenerator.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope_for(project).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter);
        let publisher = ProjectPublisher::new(mount(&path, ProjectAccessMode::Writable).unwrap());
        runtime::initialize(
            &publisher,
            manifest,
            ProjectDocumentInitialState {
                main: Some(hidden),
                assets: vec![AssetImport {
                    id: hidden,
                    kind: AssetKind::Document,
                    path: AssetPath::new("Hidden.test").unwrap(),
                    display_name: "Hidden".into(),
                    tags: Default::default(),
                    message: String::new(),
                    bytes: b"restricted".to_vec(),
                }],
            },
            &[Arc::clone(&adapter)],
            policies,
            SystemIdGenerator.generate(),
        )
        .await
        .unwrap();
        drop(publisher);
        let session = open(path, ProjectAccessMode::Writable, vec![adapter])
            .await
            .unwrap();
        let visible = session
            .list_project_documents(ProjectDocumentSource::Author, None, 1)
            .await
            .unwrap();
        assert!(visible.assets.is_empty() && visible.next_after.is_none());
        assert_eq!(
            session
                .read_project_document_metadata(ProjectDocumentSource::Author, hidden)
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert!(
            session
                .project_manifest(ProjectDocumentSource::Author)
                .unwrap()
                .entrypoints
                .is_empty()
        );
        for command in [
            create_asset(project, "Denied.test"),
            main_asset(None),
            ProjectCommand::SaveAll,
        ] {
            let error = session
                .execute_project_command(
                    ProjectRevision::new(0),
                    SystemIdGenerator.generate(),
                    command,
                )
                .await
                .unwrap_err();
            assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
        }
        assert_eq!(session.state().unwrap().author, 0);
    });
}

#[test]
fn unpublished_project_create_is_discarded_and_ack_retires_original_request() {
    pollster::block_on(async {
        let tmp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(tmp.path().join("Checkpoint.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(tmp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let first = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                locator: Some(locator.clone()),
                name: "Checkpoint".into(),
            })
            .await
            .unwrap();
        let create = create_asset(first.manifest().project_id, "Main.test");
        let command_id = SystemIdGenerator.generate();
        let initial = ProjectRevision::INITIAL;
        let ticket = first
            .project_command_result_ticket(initial, command_id, &create)
            .unwrap();
        let original = first
            .execute_project_command(initial, command_id, create.clone())
            .await
            .unwrap();
        drop(first);
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(session.current_revision().unwrap(), initial);
        assert_eq!(
            session.query_command_result(ticket.clone()).await.unwrap(),
            ProjectDocumentCommandOutcome::NotCommitted
        );
        let create = session
            .execute_project_command(initial, command_id, create.clone())
            .await
            .unwrap();
        assert_eq!(create.diff, original.diff);
        let ProjectChange::EntryCreated { entry } = &create.diff.changes[0] else {
            panic!("create diff");
        };
        let ProjectEntryRef::Asset { id: asset } = entry.key else {
            panic!("asset identity");
        };
        session.flush_document_recovery().await.unwrap();
        let mut revision = create.revision;
        for step in 0..65 {
            let receipt = session
                .execute_project_command(
                    revision,
                    SystemIdGenerator.generate(),
                    main_asset((step % 2 == 0).then_some(asset)),
                )
                .await
                .unwrap();
            revision = receipt.revision;
            session.flush_document_recovery().await.unwrap();
        }
        drop(session);
        let session = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(session.current_revision().unwrap(), revision);
        assert_eq!(
            session.query_command_result(ticket.clone()).await.unwrap(),
            ProjectDocumentCommandOutcome::Synced {
                result: create.clone()
            }
        );
        let proof = ticket.confirmation(&create).unwrap();
        assert_eq!(
            session.acknowledge_command_result(proof).await.unwrap(),
            ProjectDocumentCommandAcknowledgement::Acknowledged
        );
        let error = session
            .execute_project_command(
                initial,
                command_id,
                create_asset(session.manifest().project_id, "Main.test"),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::ResultDetailsExpired);
        assert!(error.provider_message().contains("watermark"));
        let mut rows = session
            .list_project_documents(ProjectDocumentSource::Author, None, 1)
            .await
            .unwrap()
            .assets;
        assert_eq!(rows.pop().unwrap().id, asset);
        assert!(rows.is_empty());
    });
}

#[test]
fn sparse_receipts_survive_full_window_save_reopen_and_out_of_order_confirmation() {
    pollster::block_on(async {
        let tmp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(tmp.path().join("Sparse.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(tmp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                locator: Some(locator.clone()),
                name: "Sparse".into(),
            })
            .await
            .unwrap();
        let create = session
            .execute_project_command(
                ProjectRevision::INITIAL,
                SystemIdGenerator.generate(),
                create_asset(session.manifest().project_id, "Main.test"),
            )
            .await
            .unwrap();
        let ProjectChange::EntryCreated { entry } = &create.diff.changes[0] else {
            panic!("create")
        };
        let ProjectEntryRef::Asset { id: asset } = entry.key else {
            panic!("asset")
        };
        session.flush_document_recovery().await.unwrap();
        session
            .acknowledge_observed_command_result(create)
            .await
            .unwrap();
        // Two lost save replies and 126 confirmed edits. This is a
        // dense v3 window with tombstones pinned behind the first save.
        let mut saves = Vec::new();
        let mut last_edit = None;
        for sequence in 2..=129 {
            let command = if sequence == 2 || sequence == 4 {
                ProjectCommand::SaveAll
            } else {
                main_asset((sequence == 3 || sequence % 2 == 0).then_some(asset))
            };
            let id = SystemIdGenerator.generate();
            let expected = ProjectRevision::new(sequence - 1);
            let ticket = session
                .project_command_result_ticket(expected, id, &command)
                .unwrap();
            let result = session
                .execute_project_command(expected, id, command)
                .await
                .unwrap();
            assert_eq!(result.revision.value(), sequence);
            session.flush_document_recovery().await.unwrap();
            if sequence == 2 || sequence == 4 {
                saves.push((ticket, result));
            } else {
                session
                    .acknowledge_observed_command_result(result)
                    .await
                    .unwrap();
                last_edit = Some(ticket);
            }
        }
        drop(session);
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let saved = session
            .execute_project_command(
                ProjectRevision::new(129),
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        assert_eq!(saved.revision.value(), 130);
        session
            .acknowledge_observed_command_result(saved)
            .await
            .unwrap();
        drop(session);
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let state = session.state().unwrap();
        assert_eq!((state.author, state.saved_through), (130, 130));
        assert_eq!(
            session
                .query_command_result(last_edit.unwrap())
                .await
                .unwrap(),
            ProjectDocumentCommandOutcome::Expired
        );
        for (ticket, result) in saves.into_iter().rev() {
            assert_eq!(
                session.query_command_result(ticket.clone()).await.unwrap(),
                ProjectDocumentCommandOutcome::Synced {
                    result: result.clone()
                }
            );
            assert_eq!(
                session
                    .execute_project_command(
                        ticket.expected_revision,
                        ticket.command_id,
                        ProjectCommand::SaveAll
                    )
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::RevisionConflict
            );
            let mut wrong_id = ticket.confirmation(&result).unwrap();
            wrong_id.ticket.command_id = SystemIdGenerator.generate();
            assert_eq!(
                session
                    .acknowledge_command_result(wrong_id)
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::InvalidRequest
            );
            let mut wrong = ticket.confirmation(&result).unwrap();
            wrong.revision = ProjectRevision::new(129);
            assert_eq!(
                session
                    .acknowledge_command_result(wrong)
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::InvalidRequest
            );
            session
                .acknowledge_observed_command_result(result)
                .await
                .unwrap();
            assert_eq!(
                session.query_command_result(ticket).await.unwrap(),
                ProjectDocumentCommandOutcome::Expired
            );
        }
        assert_eq!(session.state().unwrap(), state);
        drop(session);
        let session = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(session.state().unwrap(), state);
    });
}

#[test]
fn full_noop_ledger_preserves_dedup_but_does_not_block_real_edits() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(dir.path().join("state"));
        provider.register_domain_adapters(vec![Arc::new(Adapter)]).unwrap();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                locator: Some(ProjectLocator::DesktopPath(dir.path().join("Noops.cell"))),
                name: "Noops".into(),
            })
            .await
            .unwrap();
        let revision = session.current_revision().unwrap();
        let first: crate::ProjectCommandId = SystemIdGenerator.generate();
        for index in 0..4096 {
            let id = if index == 0 { first } else { SystemIdGenerator.generate() };
            let noop = session.execute_project_command(revision, id, ProjectCommand::SaveAll)
                .await.unwrap();
            assert_eq!(noop.status, ProjectCommandStatus::Validated);
        }
        let create = create_asset(session.manifest().project_id, "Real.test");
        let duplicate = session.execute_project_command(revision, first, create.clone()).await;
        assert!(matches!(duplicate, Err(ref e) if e.code() == ProjectSessionErrorCode::ResultDetailsExpired));
        let excess = session.execute_project_command(revision, SystemIdGenerator.generate(), ProjectCommand::SaveAll).await;
        assert!(matches!(excess, Err(ref e) if e.code() == ProjectSessionErrorCode::BudgetExceeded));
        let edit = session.execute_project_command(revision, SystemIdGenerator.generate(), create)
            .await.unwrap();
        assert_eq!(edit.status, ProjectCommandStatus::AcceptedInSession);
        session.flush_document_recovery().await.unwrap();
        let saved = session.execute_project_command(edit.revision, SystemIdGenerator.generate(), ProjectCommand::SaveAll)
            .await.unwrap();
        assert_eq!(saved.status, ProjectCommandStatus::Applied);
    });
}

#[test]
fn v3_move_paths_preserve_explicit_empty_subtrees_and_open_asset_identity() {
    pollster::block_on(async {
        use ProjectDocumentSource::{Author, Saved};
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("Moves.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider.register_domain_adapters(vec![Arc::new(Adapter)]).unwrap();
        let id = SystemIdGenerator.generate();
        let session = ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
            ProjectCreateRequest { name: "Moves".into(), locator: Some(locator.clone()) },
            ProjectDocumentInitialState {
                main: Some(id),
                assets: vec![AssetImport {
                    id, kind: AssetKind::Document,
                    path: AssetPath::new("Nested/Box/Model.test").unwrap(),
                    display_name: "Model.test".into(), tags: Default::default(),
                    message: String::new(), bytes: b"before".to_vec(),
                }],
            },
        ).await.unwrap();
        let root = ProjectEntryRef::Project { id: session.manifest().project_id };
        let folder = |name: &str| ProjectEntryRef::Folder { path: AssetPath::new(name).unwrap() };
        let mv = |targets, destination| ProjectCommand::MoveEntries { targets, destination };
        let execute = |command| session.execute_project_command(
            session.current_revision().unwrap(), SystemIdGenerator.generate(), command,
        );
        execute(ProjectCommand::CreateFolder {
            parent: folder("Nested/Box"), name: "Empty".into(),
        }).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::CreateFolder {
            parent: root.clone(), name: "Box".into(),
        }).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        let revision = session.current_revision().unwrap();
        let asset = ProjectEntryRef::Asset { id };
        let same = execute(mv(vec![asset.clone()], folder("Nested/Box"))).await.unwrap();
        assert_eq!(same.status, ProjectCommandStatus::Validated);
        assert!(same.diff.changes.is_empty());
        for rejected in [
            mv(vec![folder("Nested/Box")], root.clone()),
            mv(vec![folder("Nested/Box")], folder("Nested/Box/Empty")),
            mv(vec![folder("Nested/Box"), asset], root.clone()),
        ] {
            assert!(execute(rejected).await.is_err());
        }
        assert_eq!(revision, session.current_revision().unwrap());
        execute(ProjectCommand::DeleteEntries { targets: vec![folder("Box")] }).await.unwrap();
        session.flush_document_recovery().await.unwrap();

        let before = session.open_document(id).await.unwrap();
        let moved = execute(mv(vec![folder("Nested/Box")], root)).await.unwrap();
        assert_eq!(moved.status, ProjectCommandStatus::AcceptedInSession);
        assert!(matches!(
            moved.diff.changes.as_slice(),
            [ProjectChange::EntryMoved { target: ProjectEntryRef::Folder { .. }, .. }]
        ));
        let opened = session.current_open_document(id).unwrap();
        assert_eq!(opened.asset.id, before.asset.id);
        assert_eq!(opened.asset.current_revision, before.asset.current_revision);
        assert_eq!(opened.asset.path.as_str(), "Box/Model.test");
        assert_eq!(opened.working.encode(), before.working.encode());
        let explicit = session.project_manifest(Author).unwrap().document_folder_paths().unwrap();
        assert!(explicit.contains(&AssetPath::new("Box/Empty").unwrap()));
        assert!(!explicit.contains(&AssetPath::new("Nested/Box/Empty").unwrap()));
        assert_eq!(session.read_project_document_metadata(Saved, id).await.unwrap().path.as_str(), "Nested/Box/Model.test");
        assert_eq!(session.project_manifest(Author).unwrap().entrypoints["main"], id);
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::SaveAll).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        drop(session);
        let reopened = provider.open_document_project(locator, ProjectAccessMode::ReadOnly).await.unwrap();
        assert_eq!(reopened.open_saved_document(id).await.unwrap().asset, opened.asset);
        assert_eq!(reopened.project_manifest(Saved).unwrap().document_folder_paths().unwrap(), explicit);
        let read_only_move = mv(vec![folder("Box")], ProjectEntryRef::Project { id: reopened.manifest().project_id });
        assert!(reopened.execute_project_command(reopened.current_revision().unwrap(), SystemIdGenerator.generate(), read_only_move).await.is_err());
    });
}

#[test]
fn trash_survives_save_reopen_gc_conflict_and_restore() {
    pollster::block_on(async {
        use ProjectDocumentSource::{Author, Saved};
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("Trash.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let id = SystemIdGenerator.generate();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Trash".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![AssetImport {
                        id,
                        kind: AssetKind::Document,
                        path: AssetPath::new("Parts/B.test").unwrap(),
                        display_name: "B.test".into(),
                        tags: Default::default(),
                        message: String::new(),
                        bytes: b"before".to_vec(),
                    }],
                },
            )
            .await
            .unwrap();
        let root = ProjectEntryRef::Project {
            id: session.manifest().project_id,
        };
        let folder = |path: &str| ProjectEntryRef::Folder {
            path: AssetPath::new(path).unwrap(),
        };
        let original = session
            .read_project_document_metadata(Saved, id)
            .await
            .unwrap();
        let execute = |command| {
            session.execute_project_command(
                session.current_revision().unwrap(),
                SystemIdGenerator.generate(),
                command,
            )
        };
        execute(ProjectCommand::CreateFolder {
            parent: folder("Parts"),
            name: "Empty".into(),
        })
        .await
        .unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::SaveAll).await.unwrap();
        execute(ProjectCommand::DeleteEntries {
            targets: vec![folder("Parts")],
        })
        .await
        .unwrap();
        session.flush_document_recovery().await.unwrap();
        let batch = session.project_trash().unwrap()[0].id;
        assert!(
            session
                .read_project_document_metadata(Author, id)
                .await
                .is_err()
        );
        execute(ProjectCommand::Undo).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        assert_eq!(
            session
                .read_project_document_metadata(Author, id)
                .await
                .unwrap(),
            original
        );
        assert!(session.project_trash().unwrap().is_empty());
        execute(ProjectCommand::Redo).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::SaveAll).await.unwrap();
        drop(session);
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(session.project_trash().unwrap()[0].id, batch);
        assert!(session.project_resource_history().unwrap().undo.is_none());
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        session.maintain_document_storage().await.unwrap();
        let execute = |command| {
            session.execute_project_command(
                session.current_revision().unwrap(),
                SystemIdGenerator.generate(),
                command,
            )
        };
        let restore = || ProjectCommand::RestoreResourceBatch {
            batch,
            destination: None,
        };
        execute(ProjectCommand::CreateFolder {
            parent: root,
            name: "Parts".into(),
        })
        .await
        .unwrap();
        session.flush_document_recovery().await.unwrap();
        let before = session.current_revision().unwrap();
        assert!(execute(restore()).await.is_err());
        assert_eq!(session.current_revision().unwrap(), before);
        assert_eq!(session.project_trash().unwrap()[0].id, batch);
        execute(ProjectCommand::Undo).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(restore()).await.unwrap();
        session.flush_document_recovery().await.unwrap();
        assert!(
            session
                .read_project_document_metadata(Saved, id)
                .await
                .is_err()
        );
        assert_eq!(
            session.open_document(id).await.unwrap().working.encode(),
            b"before"
        );
        execute(ProjectCommand::SaveAll).await.unwrap();
        drop(session);
        let session = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            session
                .read_project_document_metadata(Saved, id)
                .await
                .unwrap(),
            original
        );
        assert!(
            session
                .project_manifest(Saved)
                .unwrap()
                .document_folder_paths()
                .unwrap()
                .contains(&AssetPath::new("Parts/Empty").unwrap())
        );
        assert!(session.project_trash().unwrap().is_empty());
    });
}
