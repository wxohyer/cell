use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::PrincipalContext;
use cell_storage::{MemoryStorage, Storage};

struct Writer(ProjectId);

impl ProjectExclusiveBackendWriter for Writer {
    fn project(&self) -> ProjectId {
        self.0
    }

    fn check_exclusive(&self) -> Result<()> {
        Ok(())
    }
}

async fn fixture() -> (MemoryStorage, Head, BlobId) {
    let mut ids = SequenceIdGenerator::new(0x43ce_0245);
    let storage = MemoryStorage::default();
    let project = ids.generate();
    let settings = db::ProjectSettings {
        name: "Retention fixture".into(),
        author: String::new(),
        description: String::new(),
        version: String::new(),
        icon: "cube".into(),
        raytracing_enabled: false,
        main: None,
    };
    let state = crate::ProjectResourceState::new(
        db::ResourceCatalog::new(project, &settings.name),
        BTreeMap::new(),
    )
    .unwrap();
    let principal = PrincipalContext::new(ids.generate());
    let session = crate::ProjectResourceSession::create_with_domains(
        crate::staging::BorrowedStorage(&storage),
        state,
        settings,
        ids,
        db::HistoryLimits::default(),
        vec![],
        principal,
        ProjectReferenceWriterGuard::backend(Arc::new(Writer(project))),
    )
    .await
    .unwrap();
    drop(session);
    let head_bytes = codec::head_bytes(&storage).await.unwrap().unwrap();
    let head = decode(&head_bytes, Role::PublicationPlan, &mut Budget::hot()).unwrap();
    (storage, head, BlobId::for_bytes(&head_bytes))
}

fn write<T: Storage>(storage: &T, path: &VirtualPath, bytes: &[u8]) {
    storage
        .write_atomic(path, bytes, &OperationContext::default())
        .unwrap();
}

fn write_cas(storage: &MemoryStorage, bytes: &[u8]) -> BlobId {
    let digest = BlobId::for_bytes(bytes);
    write(
        storage,
        &crate::publication::resource_object_path(digest).unwrap(),
        bytes,
    );
    digest
}

fn inventory(
    storage: &MemoryStorage,
    expected: BlobId,
) -> impl Future<Output = Result<ReferenceRetentionInventory>> {
    reference_retention_inventory(storage, &[], db::HistoryLimits::default(), expected)
}

fn snapshot(storage: &MemoryStorage) -> BTreeMap<VirtualPath, Vec<u8>> {
    let mut pending = vec![VirtualPath::root(StorageScheme::Project)];
    let mut files = BTreeMap::new();
    while let Some(dir) = pending.pop() {
        for child in storage.list(&dir).unwrap() {
            if child.is_directory {
                pending.push(child.path);
            } else {
                let bytes = storage
                    .read(&child.path, &OperationContext::default())
                    .unwrap();
                files.insert(child.path, bytes);
            }
        }
    }
    files
}

#[test]
fn reference_retention_reports_verified_roots_and_orphan_without_mutations() {
    pollster::block_on(async {
        let (storage, head, expected) = fixture().await;
        let mut batch = ObjectBatch::default();
        let orphan = batch
            .put(
                head.project,
                Role::Settings,
                &db::ProjectSettings {
                    name: "Orphan payload".into(),
                    author: String::new(),
                    description: String::new(),
                    version: String::new(),
                    icon: "cube".into(),
                    raytracing_enabled: false,
                    main: None,
                },
                &mut Budget::hot(),
            )
            .unwrap();
        let diff = batch
            .put(
                head.project,
                Role::Diff,
                &Vec::<crate::ProjectChange>::new(),
                &mut Budget::hot(),
            )
            .unwrap();
        batch.persist(&storage, &mut Budget::cold()).await.unwrap();
        let opaque = write_cas(
            &storage,
            format!("opaque document literal {}", orphan.digest).as_bytes(),
        );
        let before = snapshot(&storage);

        let report = inventory(&storage, expected).await.unwrap();
        assert_eq!(report.project, head.project);
        assert_eq!(report.head, expected);
        assert_eq!(report.storage_generation, head.storage_generation);
        assert!(report.retained.iter().any(|object| {
            object.digest == head.root_view.checkpoint.digest
                && object
                    .reasons
                    .contains(&ReferenceRetentionReason::ColdRecovery)
        }));
        assert!(report.retained.iter().any(|object| {
            object.digest == head.root_view.published_commit.digest
                && object
                    .reasons
                    .contains(&ReferenceRetentionReason::PublishedVersion)
        }));
        assert!(report.retained.iter().any(|object| {
            object.digest == opaque
                && object
                    .reasons
                    .contains(&ReferenceRetentionReason::OpaqueBody)
        }));
        assert!(report.retained.iter().any(|object| {
            object.digest == diff.digest
                && object
                    .reasons
                    .contains(&ReferenceRetentionReason::ResultMaterial)
        }));
        assert!(report.retained.iter().any(|object| {
            object.roles.contains(&Role::PublicationPlan.into())
                && object
                    .reasons
                    .contains(&ReferenceRetentionReason::CreationRecovery)
        }));
        assert!(
            report
                .candidates
                .iter()
                .any(|object| object.digest == orphan.digest
                    && object.roles.contains(&Role::Settings.into())
                    && object.bytes == orphan.length)
        );
        assert_eq!(
            report.candidate_bytes,
            report.candidates.iter().map(|row| row.bytes).sum::<u64>()
        );
        assert_eq!(snapshot(&storage), before);
    });
}

#[test]
fn reference_retention_rejects_changed_head_unknown_control_and_missing_root() {
    pollster::block_on(async {
        let (storage, head, expected) = fixture().await;
        let original = codec::head_bytes(&storage).await.unwrap().unwrap();
        let head_path = path(crate::publication::PROJECT_HEAD_PATH).unwrap();
        write(&storage, &head_path, b"foreign head");
        assert_eq!(
            inventory(&storage, expected).await.unwrap_err().code,
            ProjectErrorCode::RevisionConflict
        );
        write(&storage, &head_path, &original);

        let unrecognized = path(".cell/refs/unknown-root.json").unwrap();
        write(&storage, &unrecognized, b"{}");
        assert_eq!(
            inventory(&storage, expected).await.unwrap_err().code,
            ProjectErrorCode::RecoveryRequired
        );
        storage.remove(&unrecognized).unwrap();

        let checkpoint =
            crate::publication::resource_object_path(head.root_view.checkpoint.digest).unwrap();
        storage.remove(&checkpoint).unwrap();
        assert!(inventory(&storage, expected).await.is_err());
    });
}

#[test]
fn reference_retention_rejects_foreign_and_malformed_cas_envelopes() {
    pollster::block_on(async {
        let (storage, head, expected) = fixture().await;
        let mut foreign = SequenceIdGenerator::new(0x1480_82bf);
        let project: ProjectId = foreign.generate();
        let foreign =
            format!(r#"{{"role":"checkpoint","version":1,"project":"{project}","payload":null}}"#);
        let digest = write_cas(&storage, foreign.as_bytes());
        assert!(
            inventory(&storage, expected)
                .await
                .unwrap_err()
                .message
                .contains("envelope identity")
        );
        storage
            .remove(&crate::publication::resource_object_path(digest).unwrap())
            .unwrap();

        let project = head.project;
        let malformed =
            format!(r#"{{"role":"checkpoint","version":1,"project":"{project}","payload":null}}"#);
        write_cas(&storage, malformed.as_bytes());
        assert!(inventory(&storage, expected).await.is_err());
    });
}
