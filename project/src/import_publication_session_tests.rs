use super::*;
use crate::ProjectWorkingCopy;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use db::{AssetKind, AssetPath, BlobReference, ReversibleOperation};
use std::collections::BTreeMap;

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
        session
            .commit_change_set(&principal, change, ids.clone(), vec![])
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
