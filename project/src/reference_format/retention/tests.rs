use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, Storage};

const FIXTURE_HOST: &str = "retention-fixture";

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
    let principal = crate::host::local_principal(project, FIXTURE_HOST);
    let mut catalog = db::ResourceCatalog::new(project, &settings.name);
    crate::host::bootstrap_local_permissions(&mut catalog, &principal, FIXTURE_HOST).unwrap();
    let state = crate::ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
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
fn reference_retention_listing_failure_cannot_hide_an_existing_root_directory() {
    pollster::block_on(async {
        let (storage, _, _) = fixture().await;
        let refs = path(".cell/refs").unwrap();
        assert!(confirm_directory_absent(&storage, &refs).await.is_ok());
        let root = path(".cell/refs/unrecognized.json").unwrap();
        write(&storage, &root, b"{}");
        assert_eq!(
            confirm_directory_absent(&storage, &refs)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RecoveryRequired,
        );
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

#[derive(Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PriorHead {
    format: String,
    version: u32,
    project: ProjectId,
    phase: Phase,
    storage_generation: u64,
    root_view: HeadView,
    pending_plan: Option<ObjectRef>,
}

#[test]
fn reference_collection_current_creation_excludes_prior_reader_and_rejects_wrong_marker() {
    pollster::block_on(async {
        let (storage, mut head, digest) = fixture().await;
        assert!(head.supports_object_collection());
        assert_eq!(
            reference_collection_head(&storage, head.project, head.storage_generation)
                .await
                .unwrap(),
            digest,
        );
        assert_eq!(
            reference_collection_head(&storage, head.project, head.storage_generation + 1)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict,
        );
        assert_eq!(
            validate_reference_collection_source(&storage, digest)
                .await
                .unwrap(),
            head.project
        );
        let bytes = codec::head_bytes(&storage).await.unwrap().unwrap();
        assert!(decode::<PriorHead>(&bytes, Role::PublicationPlan, &mut Budget::hot()).is_err());
        assert_eq!(head.root_view.published_commit.version, VERSION);
        let bootstrap: Bootstrap = decode(
            &storage
                .read(&path("project.json").unwrap(), &Default::default())
                .unwrap(),
            Role::PublicationPlan,
            &mut Budget::hot(),
        )
        .unwrap();
        assert_eq!(bootstrap.version, VERSION);

        head.reader_protocol = None;
        assert!(
            head.validate().is_err(),
            "wire 2 requires the reader marker"
        );
        head.reader_protocol = Some(ReaderProtocol::ObjectCollectionV1);
        head.version = VERSION;
        assert!(
            head.validate().is_err(),
            "wire 1 cannot declare the reader marker"
        );
        let unsupported = String::from_utf8(bytes)
            .unwrap()
            .replace("object_collection_v1", "future_reader");
        assert!(
            decode::<Head>(
                unsupported.as_bytes(),
                Role::PublicationPlan,
                &mut Budget::hot()
            )
            .is_err()
        );
    });
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn reference_collection_legacy_head_keeps_its_profile_through_flush_and_save() {
    pollster::block_on(async {
        use crate::{
            ProjectCommand, ProjectCommandRequest, ProjectCommandStatus, ProjectSessionEditRequest,
            ProjectSessionEditStatus, ProjectSettingsSource, ProjectSettingsSourceQuery,
        };
        let (storage, mut head, _) = fixture().await;
        let project = head.project;
        let head_path = path(crate::publication::PROJECT_HEAD_PATH).unwrap();
        head.version = VERSION;
        head.reader_protocol = None;
        let bytes = encode(&head, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        let legacy: PriorHead = decode(&bytes, Role::PublicationPlan, &mut Budget::hot()).unwrap();
        assert_eq!(legacy.version, VERSION);
        write(&storage, &head_path, &bytes);
        let digest = BlobId::for_bytes(&bytes);
        assert_eq!(
            validate_reference_collection_source(&storage, digest)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );

        let mut ids = SequenceIdGenerator::new(0x5ce0_4332);
        let principal = crate::host::local_principal(project, FIXTURE_HOST);
        let mut writer = crate::ProjectResourceSession::open_with_domains(
            crate::staging::BorrowedStorage(&storage),
            ProjectAccessMode::Writable,
            ids.clone(),
            db::HistoryLimits::default(),
            vec![],
            Some(ProjectReferenceWriterGuard::backend(Arc::new(Writer(
                project,
            )))),
        )
        .await
        .unwrap();
        let settings_view = writer
            .query_project_settings_source(
                &principal,
                &ProjectSettingsSourceQuery {
                    project,
                    expected_revision: writer.revision(),
                    expected_cursor: writer.edit_cursor(),
                    source: ProjectSettingsSource::Author,
                },
            )
            .await
            .unwrap();
        let mut settings = settings_view.settings;
        settings.name = "Legacy updated through Save".into();
        let edit = ProjectSessionEditRequest {
            expected: writer.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: writer.revision(),
                principal: principal.clone(),
                label: "Change legacy settings".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::UpdateProjectSettings {
                    settings: settings.clone(),
                    expected_manifest: settings_view.source_token,
                },
            },
        };
        let accepted = writer.accept_in_session(&edit).await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        writer.flush_recovery().await.unwrap();
        let assert_legacy_head = |bytes: &[u8]| {
            let head: PriorHead = decode(bytes, Role::PublicationPlan, &mut Budget::hot()).unwrap();
            assert_eq!(head.version, VERSION);
        };
        assert_legacy_head(&codec::head_bytes(&storage).await.unwrap().unwrap());
        let save = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: writer.revision(),
            principal: principal.clone(),
            label: "Save legacy settings".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::SaveSettings,
        };
        let cursor = writer.edit_cursor();
        let saved = writer.save_settings_in_session(&save, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        let saved_head = codec::head_bytes(&storage).await.unwrap().unwrap();
        assert_legacy_head(&saved_head);
        assert_eq!(
            validate_reference_collection_source(&storage, BlobId::for_bytes(&saved_head))
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );
        drop(writer);

        let reopened = crate::ProjectResourceSession::open_with_domains(
            crate::staging::BorrowedStorage(&storage),
            ProjectAccessMode::ReadOnly,
            ids,
            db::HistoryLimits::default(),
            vec![],
            None,
        )
        .await
        .unwrap();
        let restored = reopened
            .query_project_settings_source(
                &principal,
                &ProjectSettingsSourceQuery {
                    project,
                    expected_revision: reopened.revision(),
                    expected_cursor: reopened.edit_cursor(),
                    source: ProjectSettingsSource::Published,
                },
            )
            .await
            .unwrap();
        assert_eq!(restored.settings, settings);
    });
}

#[test]
fn reference_collection_rejects_cross_profile_publish_and_restart_intent() {
    pollster::block_on(async {
        let (storage, mut candidate, _) = fixture().await;
        let mut ids = SequenceIdGenerator::new(0x4e95_3042);
        let project = candidate.project;
        let mut source = candidate.clone();
        source.version = VERSION;
        source.reader_protocol = None;
        let source = encode(&source, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        let err = publication::PreparedPublication::prepare(
            project,
            Some(source.clone()),
            candidate.clone(),
            ids.generate(),
            vec![],
            ObjectBatch::default(),
            &mut Budget::cold(),
        )
        .err()
        .expect("mixed publication blocked");
        assert!(err.message.contains("reader protocol"));

        candidate.storage_generation = 4;
        let final_head = encode(&candidate, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        let mut objects = ObjectBatch::default();
        let plan = objects
            .put(
                project,
                Role::PublicationPlan,
                &PublicationPlan {
                    operation: ids.generate(),
                    source_digest: Some(BlobId::for_bytes(&source)),
                    source: Some(source),
                    final_digest: BlobId::for_bytes(&final_head),
                    final_head,
                    roots: vec![],
                },
                &mut Budget::cold(),
            )
            .unwrap();
        objects
            .persist(&storage, &mut Budget::cold())
            .await
            .unwrap();
        let mut intent = candidate;
        intent.phase = Phase::Intent;
        intent.storage_generation = 3;
        intent.pending_plan = Some(plan);
        let bytes = encode(&intent, CONTROL_BYTES, &mut Budget::hot()).unwrap();
        let err = publication::RestartIntent::read(&storage, &intent, bytes, &mut Budget::cold())
            .await
            .err()
            .expect("mixed restart blocked");
        assert!(err.message.contains("reader protocol"));
    });
}
