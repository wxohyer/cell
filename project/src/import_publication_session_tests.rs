use super::*;
use crate::ProjectWorkingCopy;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use db::{AssetKind, AssetPath, BlobReference, ReversibleOperation};
use std::collections::BTreeMap;

#[test]
fn unknown_import_retirement_requires_unconsumed_seal_and_complete_unchanged_settled_head() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(980_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Import proof");
        catalog
            .policies
            .insert(cell_permission::PolicyRule::new(
                ids.generate(),
                cell_permission::SubjectSelector::Principal(principal.principal()),
                "project.resource.import".parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                cell_permission::Effect::Allow,
            ))
            .unwrap();
        let state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        let before = session.state.clone();
        let revision = session.revision();
        let budget = crate::ImportBudget {
            chunk_bytes: 16,
            total_bytes: 64,
            chunks: 4,
        };
        let context = OperationContext::default();
        let run = session
            .begin_import(&principal, revision, budget, &context)
            .await
            .unwrap();
        session
            .stage_import_blob(&run, &principal, b"retained bytes", &context)
            .await
            .unwrap();
        let seal = session
            .seal_import(&run, &principal, &context)
            .await
            .unwrap();
        session.consume_import_seal(&seal, &principal).unwrap();
        assert!(
            session
                .cancel_import(&run, &principal, &context)
                .await
                .is_err()
        );
        assert!(
            !session
                .retire_import_if_not_published(&run, &principal, &context)
                .await
                .unwrap()
        );
        assert_eq!(session.state, before);
        assert_eq!(session.revision(), revision);
        assert!(
            session
                .validate_import_seal(&seal, &principal, &context)
                .await
                .is_err()
        );
        let next = session
            .begin_import(&principal, revision, budget, &context)
            .await
            .unwrap();
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &session.storage,
        ));
        let original = publisher.head().await.unwrap().unwrap();
        let mut replacement = original.clone();
        replacement.commit_id = ids.generate();
        assert_eq!(replacement.generation, original.generation);
        session
            .storage
            .write_atomic(
                &cell_storage::VirtualPath::new(
                    cell_storage::StorageScheme::Project,
                    crate::publication::PROJECT_HEAD_PATH,
                )
                .unwrap(),
                &serde_json::to_vec(&replacement).unwrap(),
                &context,
            )
            .unwrap();
        assert!(
            !session
                .retire_import_if_not_published(&next, &principal, &context)
                .await
                .unwrap()
        );
        assert_eq!(session.state, before);
        assert_eq!(session.revision(), revision);
    });
}

#[test]
fn explicit_original_writer_recovery_finishes_real_pending_head_without_replaying() {
    pollster::block_on(async {
        use std::sync::atomic::Ordering;
        let mut found = false;
        for boundary in 1..=50 {
            let mut ids = SequenceIdGenerator::new(920_000 + boundary as u128 * 1000);
            let principal = PrincipalContext::new(ids.generate());
            let state = ProjectResourceState::new(
                db::ResourceCatalog::new(ids.generate(), "Before"),
                BTreeMap::new(),
            )
            .unwrap();
            let mut session = ProjectResourceSession::create(
                crate::test_support::CrashStorage::default(),
                state,
                ProjectAccessMode::Writable,
                ids.clone(),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            let mut committed = session.state.clone();
            committed.catalog.project_name = "Saved history".into();
            let change = ProjectChangeSet::from_states(
                ids.generate(),
                "Saved",
                None,
                &session.state,
                &committed,
                vec![],
                vec![],
                "project.metadata",
                Default::default(),
            );
            // White-box metadata-publication context for an already assembled
            // candidate. This does not claim public prepare admission or prove
            // origin association; the separate Session tests cover that path.
            let settings_request = ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Saved".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::SaveSettings,
            };
            session
                .commit_change_set(&settings_request, change, ids.clone(), vec![])
                .await
                .unwrap();
            assert!(session.history_state().can_undo);
            let baseline = session.revision();
            let healthy_state = session.state.clone();
            assert!(
                session
                    .recover_failed_publication_and_reset_history(baseline)
                    .await
                    .is_err()
            );
            assert_eq!(session.state, healthy_state);
            assert!(session.history_state().can_undo);
            let mut after = session.state.clone();
            after.catalog.project_name = "Recovered exact candidate".into();
            let change = ProjectChangeSet::from_states(
                ids.generate(),
                "Interrupted",
                None,
                &session.state,
                &after,
                vec![],
                vec![],
                "project.metadata",
                Default::default(),
            );
            session.storage.writes.store(0, Ordering::SeqCst);
            session.storage.fail_at.store(boundary, Ordering::SeqCst);
            // The fault test directly commits its prebuilt candidate. Name its
            // original fixture intent without inventing a Manifest baseline or
            // treating this context as a public Command/producer-origin proof.
            let interrupted_request = ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Interrupted".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::SaveSettings,
            };
            let result = session
                .commit_change_set(&interrupted_request, change, ids.clone(), vec![])
                .await;
            session.storage.fail_at.store(0, Ordering::SeqCst);
            if result.is_ok() || !session.recovery_required() {
                continue;
            }
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&session.storage),
            );
            let head = publisher.head().await.unwrap().unwrap();
            if head.generation != baseline.value() || publisher.load_state().await.is_ok() {
                continue;
            }
            // Real Applying intent exists, but HEAD has not installed it. Read-only
            // reopening cannot resolve this state; the original writer still owns recovery.
            found = true;
            assert!(
                session.reload_from_storage().await.is_err(),
                "ordinary reload still protects existing history"
            );
            assert!(
                session
                    .recover_failed_publication_and_reset_history(ProjectRevision::new(
                        baseline.value() + 1
                    ))
                    .await
                    .is_err()
            );
            assert_eq!(session.state, healthy_state);
            let original_history = session.history_state();
            let asset = ids.generate();
            let mut dirty = session.state.clone();
            dirty.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "test.dirty".into(),
                    revision: 1,
                    bytes: b"confirmed".to_vec().into(),
                    dirty: true,
                },
            );
            session.state = dirty.clone();
            assert!(
                session
                    .recover_failed_publication_and_reset_history(baseline)
                    .await
                    .is_err()
            );
            assert_eq!(session.state, dirty);
            assert_eq!(session.history_state(), original_history);
            session.state = healthy_state;
            session
                .recover_failed_publication_and_reset_history(baseline)
                .await
                .unwrap();
            assert_eq!(session.revision().value(), baseline.value() + 1);
            // commit_change_set stamps the publication time after preparing the
            // caller's candidate; every other installed author field must match.
            assert!(session.state.catalog.updated_at >= after.catalog.updated_at);
            after.catalog.updated_at = session.state.catalog.updated_at;
            assert_eq!(session.state, after);
            assert!(!session.recovery_required());
            assert!(!session.history_state().can_undo && !session.history_state().can_redo);
            let settled = crate::managed::load(&session.storage).await.unwrap();
            assert_eq!(settled.state, after);
            assert_eq!(settled.revision, session.revision());
            let final_revision = session.revision();
            assert!(
                session
                    .recover_failed_publication_and_reset_history(final_revision)
                    .await
                    .is_err()
            );
            assert_eq!(
                session.revision(),
                final_revision,
                "recovery never replays the original command"
            );
            break;
        }
        assert!(
            found,
            "fixture must exercise a real before-HEAD durable Applying intent"
        );
    });
}

#[test]
fn reference_publication_history_and_reopen_preserve_all_roles_without_payload_history() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(120_000);
        let principal = PrincipalContext::new(ids.generate());
        let catalog = db::ResourceCatalog::new(ids.generate(), "Reference publication");
        let state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        let bytes = vec![42; 4 * 1024 * 1024];
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &session.storage,
        ));
        let hash = publisher.store_object(&bytes).await.unwrap();
        let descriptor = b"small author descriptor".to_vec();
        let content_hash = db::BlobId::for_bytes(&descriptor);
        let asset = ids.generate();
        let revision = ids.generate();
        let now = chrono::Utc::now();
        let mut candidate = session.state.clone();
        candidate.catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: AssetKind::Model,
                path: AssetPath::new("sample.cellmodel").unwrap(),
                display_name: "sample".into(),
                tags: Default::default(),
                current_revision: Some(revision),
                created_at: now,
                updated_at: now,
            },
        );
        candidate.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                author: ids.generate(),
                created_at: now,
                message: "import".into(),
                blobs: vec![
                    BlobReference {
                        role: "content".into(),
                        blob: content_hash,
                        len: descriptor.len() as u64,
                    },
                    BlobReference {
                        role: "geometry/0".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    },
                ],
            },
        );
        candidate.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "test.model".into(),
                revision: 0,
                bytes: descriptor.clone().into(),
                dirty: false,
            },
        );
        candidate.validate().unwrap();
        let mut change = ProjectChangeSet::from_states(
            ids.generate(),
            "import",
            None,
            &session.state,
            &candidate,
            vec![],
            vec![],
            "project.resource.import",
            Default::default(),
        )
        .with_new_objects(BTreeMap::from([(content_hash, descriptor.clone())]));
        change.staged_objects = Arc::new(BTreeMap::from([(hash, bytes.len() as u64)]));
        assert!(change.estimated_bytes() < 64 * 1024);
        let backup = serde_json::to_vec(&change.backup_record()).unwrap();
        assert!(backup.len() < 64 * 1024);
        assert!(
            String::from_utf8(backup)
                .unwrap()
                .contains(&hash.to_string())
        );
        // White-box imported-graph candidate: the blobs/roles above are already
        // assembled. This private kernel test is not public sealed-import
        // admission and is not evidence of an externally validated producer.
        let import_request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "import".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ImportResourceGraph {
                destination: crate::ProjectEntryRef::Project {
                    id: session.state.catalog.project_id,
                },
            },
        };
        session
            .commit_change_set(&import_request, change, ids.clone(), vec![])
            .await
            .unwrap();
        assert_eq!(session.revision.value(), 1);
        let blob_path = crate::publication::resource_object_path(hash).unwrap();
        assert_eq!(
            session
                .storage
                .read(&blob_path, &OperationContext::default())
                .unwrap(),
            bytes
        );
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision,
            principal,
            label: "History".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::Undo,
        };
        session
            .commit_history_move(&request, vec![], true)
            .await
            .unwrap();
        assert!(!session.state.catalog.assets.contains_key(&asset));
        assert!(session.state.catalog.retired_assets.contains_key(&asset));
        session
            .commit_history_move(&request, vec![], false)
            .await
            .unwrap();
        assert_eq!(
            session.state.catalog.assets[&asset].current_revision,
            Some(revision)
        );
        let reopened = crate::managed::load(&session.storage).await.unwrap();
        assert_eq!(reopened.revision.value(), 3);
        assert_eq!(reopened.state, session.state);
        for blob in &reopened.state.catalog.revisions[&revision].blobs {
            let stored = session
                .storage
                .read(
                    &crate::publication::resource_object_path(blob.blob).unwrap(),
                    &OperationContext::default().with_budget(blob.len),
                )
                .unwrap();
            assert_eq!(stored.len() as u64, blob.len);
            assert_eq!(db::BlobId::for_bytes(&stored), blob.blob);
        }
        assert_eq!(
            reopened.state.working_copies[&asset].bytes.as_slice(),
            descriptor
        );
        session
            .commit_history_move(&request, vec![], true)
            .await
            .unwrap();
        session
            .storage
            .write_atomic(&blob_path, &[99], &OperationContext::default())
            .unwrap();
        assert!(
            session
                .commit_history_move(&request, vec![], false)
                .await
                .is_err()
        );
        assert_eq!(session.revision.value(), 4);
        assert!(!session.state.catalog.assets.contains_key(&asset));
        assert!(session.recovery_required());
        session
            .storage
            .write_atomic(&blob_path, &bytes, &OperationContext::default())
            .unwrap();
        session.reload_from_storage().await.unwrap();
        assert_eq!(session.revision.value(), 4);
        assert!(!session.state.catalog.assets.contains_key(&asset));
        assert!(!session.recovery_required());
    });
}
