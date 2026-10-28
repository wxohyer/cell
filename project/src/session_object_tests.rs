//! Object cases reuse the complete root/history/identity Catalog fixture.
use super::*;

fn created(result: &crate::ProjectSessionEditResult) -> AssetId {
    result
        .changes
        .iter()
        .find_map(|change| match change {
            ProjectChange::EntryCreated { entry } => match entry.key {
                crate::ProjectEntryRef::Asset { id } => Some(id),
                _ => None,
            },
            _ => None,
        })
        .unwrap()
}
fn import(f: &Fixture, name: &str, bytes: Vec<u8>) -> ProjectCommand {
    ProjectCommand::ImportFiles {
        destination: crate::ProjectEntryRef::Project {
            id: f.session.state.catalog.project_id,
        },
        files: vec![crate::ProjectImportFile {
            name: name.into(),
            bytes,
        }],
    }
}
fn extraction(f: &mut Fixture) -> ProjectCommand {
    ProjectCommand::ExtractDomainArtifact {
        asset: f.asset,
        request: SemanticActionRequest {
            request_id: f.ids.generate(),
            target: SemanticRef::persistent(
                "test.catalog.slot".parse().unwrap(),
                *f.asset.as_raw(),
            ),
            operation: "test.extract".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(f.session.state.working_copies[&f.asset].revision),
            dry_run: false,
        },
        destination: crate::ProjectEntryRef::Project {
            id: f.session.state.catalog.project_id,
        },
        name: "Artifact.bin".into(),
        pin_new_reference: true,
    }
}

#[test]
fn cas_four_commands_pending_root_recover_exact_versions_ids_bodies_and_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let head = f.head();
        let original = f.session.state.working_copies[&f.asset].clone();
        let command = import(&f, "Imported.bin", b"5".to_vec());
        let imported = created(&f.accept(command).await);
        let copied = created(
            &f.accept(ProjectCommand::DuplicateAssets {
                assets: vec![f.asset],
                destination: crate::ProjectEntryRef::Project {
                    id: f.session.state.catalog.project_id,
                },
            })
            .await,
        );
        assert_eq!(
            f.session.state.working_copies[&copied].bytes,
            original.bytes
        );
        assert_eq!(f.session.state.working_copies[&f.asset], original);
        f.accept(ProjectCommand::ReplaceAssetContent {
            asset: f.other,
            role: "content".into(),
            bytes: b"9".to_vec(),
        })
        .await;
        assert_eq!(f.session.state.working_copies[&f.asset], original);
        let command = extraction(&mut f);
        let artifact = created(&f.accept(command).await);
        assert_eq!(f.head(), head);
        for asset in [imported, copied, artifact, f.other] {
            let revision = f.session.state.catalog.current_revision(asset).unwrap();
            for blob in &revision.blobs {
                crate::domain_relations::read_object(
                    f.session.storage(),
                    blob.blob,
                    blob.len,
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            }
        }
        let mut recovered = f.recover().await;
        let proof = recovered
            .recovery_restore_source
            .as_ref()
            .unwrap()
            .proof
            .clone();
        assert_eq!(
            recovered
                .reconcile_session_recovery(&f.principal, &proof)
                .await
                .unwrap()
                .restored_through_seq,
            recovered.edit_cursor().seq
        );
        let request = f.request(ProjectCommand::Undo);
        let undo = recovered
            .accept_in_session(&crate::ProjectSessionEditRequest {
                expected: recovered.edit_cursor(),
                command: request,
            })
            .await;
        assert_eq!(
            undo.status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(
            recovered.state.working_copies[&f.asset].bytes.as_slice(),
            b"123"
        );
        assert!(!recovered.state.catalog.assets.contains_key(&artifact));
        let request = f.request(ProjectCommand::Redo);
        assert_eq!(
            recovered
                .accept_in_session(&crate::ProjectSessionEditRequest {
                    expected: recovered.edit_cursor(),
                    command: request
                })
                .await
                .status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(
            recovered.state.working_copies[&artifact].bytes.as_slice(),
            b"99"
        );
    });
}

#[test]
fn cas_failure_permission_and_history_budget_rejections_preserve_root_and_id_frontier() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let state = f.session.state.clone();
        let history = histories(&f.session);
        let cursor = f.session.edit_cursor();
        let head = f.head();
        let mut frontier = f.session.ids.clone();
        let expected = frontier.generate::<crate::ProjectCommandId>();
        f.session.storage().inject_next_write_failure();
        let command = import(&f, "Failed.bin", b"5".to_vec());
        let request = f.request(command);
        assert_ne!(
            f.session
                .accept_in_session(&crate::ProjectSessionEditRequest {
                    expected: cursor,
                    command: request
                })
                .await
                .status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        let command = import(&f, "Denied.bin", b"6".to_vec());
        let mut request = f.request(command);
        request.principal = PrincipalContext::new(f.ids.generate());
        assert_eq!(
            f.session
                .accept_in_session(&crate::ProjectSessionEditRequest {
                    expected: cursor,
                    command: request
                })
                .await
                .status,
            crate::ProjectSessionEditStatus::Rejected
        );
        let budget = f.session.history.clone();
        f.session.history = OperationHistory::from_entries::<ProjectResourceState>(
            Vec::new(),
            Vec::new(),
            HistoryLimits::new(100, 32).unwrap(),
        )
        .unwrap();
        let command = import(&f, "Budget.bin", vec![b'5'; 4096]);
        let request = f.request(command);
        assert_ne!(
            f.session
                .accept_in_session(&crate::ProjectSessionEditRequest {
                    expected: cursor,
                    command: request
                })
                .await
                .status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        f.session.history = budget;
        assert_eq!(f.session.state, state);
        assert_eq!(histories(&f.session), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.head(), head);
        let mut actual = f.session.ids.clone();
        assert_eq!(actual.generate::<crate::ProjectCommandId>(), expected);
    });
}

#[test]
fn cas_frozen_save_suffix_keeps_import_copy_replace_extract_and_recovery() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&request, cursor)
            .unwrap()
            .unwrap();
        let command = import(&f, "Tail.bin", b"5".to_vec());
        let imported = created(&f.accept(command).await);
        let copied = created(
            &f.accept(ProjectCommand::DuplicateAssets {
                assets: vec![f.asset],
                destination: crate::ProjectEntryRef::Project {
                    id: f.session.state.catalog.project_id,
                },
            })
            .await,
        );
        f.accept(ProjectCommand::ReplaceAssetContent {
            asset: f.other,
            role: "content".into(),
            bytes: b"9".to_vec(),
        })
        .await;
        let command = extraction(&mut f);
        let artifact = created(&f.accept(command).await);
        let accepted = f.session.edit_cursor();
        let mut frontier = f.session.ids.clone();
        let completed = frozen.publish(f.session.storage()).await;
        let saved = f.session.complete_session_save(completed);
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.saved_through, cursor);
        assert_eq!(f.session.edit_cursor(), accepted);
        for asset in [imported, copied, artifact] {
            assert!(f.session.state.catalog.assets.contains_key(&asset));
        }
        assert_eq!(
            f.session.state.working_copies[&f.asset].bytes.as_slice(),
            b"124"
        );
        assert_eq!(
            f.session.state.working_copies[&f.other].bytes.as_slice(),
            b"9"
        );
        let mut actual = f.session.ids.clone();
        assert_eq!(
            actual.generate::<crate::ProjectCommandId>(),
            frontier.generate::<crate::ProjectCommandId>()
        );
        let mut recovered = f.recover().await;
        let mut request = f.request(ProjectCommand::SaveAll);
        request.expected_revision = recovered.revision();
        assert_eq!(
            recovered
                .save_all_in_session(&request, recovered.edit_cursor())
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(recovered.state.catalog.assets.contains_key(&artifact));
    });
}

#[test]
fn cas_large_frame_uses_verified_payload_and_corrupt_object_cannot_restore_or_clobber_author() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(123).await;
        let bytes = vec![b'0'; crate::session_recovery::MAX_RECOVERY_FRAME_BYTES + 1024];
        let command = import(&f, "Raw.obj", bytes.clone());
        let imported = created(&f.accept(command).await);
        f.session.flush_recovery().await.unwrap();
        assert!(
            f.session
                .recovery_log
                .as_ref()
                .unwrap()
                .frames
                .iter()
                .any(|frame| frame.object_payload.is_some())
        );
        let candidate = f
            .session
            .recovery_candidates()
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.base_matches_current_head)
            .unwrap();
        let root = f.session.state.clone();
        let source_history = histories(&f.session);
        let storage = std::mem::replace(
            &mut f.session.storage,
            crate::project_storage_host::ProjectStorageHost::new(MemoryStorage::default()),
        )
        .try_into_inner()
        .unwrap_or_else(|_| panic!("reopen fixture must exclusively own its original storage"));
        let mut restored = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(11_400_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        restored.register_domain_adapter(Arc::new(Counter)).unwrap();
        let raw = root.catalog.current_revision(imported).unwrap().blobs[0].clone();
        let object = crate::publication::resource_object_path(raw.blob).unwrap();
        restored
            .storage()
            .write_atomic(&object, b"bad", &OperationContext::default())
            .unwrap();
        let before = restored.state.clone();
        let cursor = restored.edit_cursor();
        assert!(
            restored
                .restore_recovery_segments(&f.principal, &candidate.paths)
                .await
                .is_err()
        );
        assert_eq!(restored.state, before);
        assert_eq!(restored.edit_cursor(), cursor);
        restored
            .storage()
            .write_atomic(&object, &bytes, &OperationContext::default())
            .unwrap();
        restored
            .restore_recovery_segments(&f.principal, &candidate.paths)
            .await
            .unwrap();
        assert_eq!(restored.state, root);
        assert_eq!(histories(&restored), source_history);
        assert_eq!(
            restored.state.working_copies[&imported].bytes.len(),
            bytes.len()
        );
    });
}
