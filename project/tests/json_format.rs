#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectCommandError, DesktopProjectSession, ProjectAccessMode, ProjectCommand,
    ProjectCommandStatus, ProjectCommitPhase, ProjectCommitPlan, ProjectEntryRef,
    ProjectExternalChangeState, ProjectStaging,
    publication::{PROJECT_HEAD_PATH, ProjectHead, ProjectPublisher},
};
use cell_storage::{
    DesktopFsStorage, MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath,
};
use db::{BlobId, ProjectManifest, ProjectWorkspace, ResourceCatalog};
use std::{fs, path::PathBuf};

struct CompactFixture {
    _temporary: tempfile::TempDir,
    root: PathBuf,
    original_objects: Vec<(PathBuf, Vec<u8>)>,
}

fn object(root: &std::path::Path, hash: BlobId) -> PathBuf {
    root.join(".cell/publication/objects").join(hash.hex())
}

fn compact_fixture() -> CompactFixture {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Readable.cell");
        let mut ids = SequenceIdGenerator::new(9_300_000);
        let project = ids.generate();
        let mut manifest = ProjectManifest::new(project, "可读元数据");
        manifest.format_version = 2;
        ProjectWorkspace::create(&root, manifest.clone()).unwrap();
        fs::write(
            root.join("project.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let catalog = serde_json::to_vec(&ResourceCatalog::new(project, &manifest.name)).unwrap();
        let session = serde_json::to_vec(&serde_json::json!({
            "schema_version": 3, "revision": 0, "folders": [], "tombstones": [],
            "entrypoints": {}, "working_copies": {},
        }))
        .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        let publisher = ProjectPublisher::new(storage);
        let ready = publisher
            .prepare(ids.generate(), None, 0, &catalog, &session, &[])
            .await
            .unwrap();
        let head = publisher.publish(ready).await.unwrap();
        let canonical_head = serde_json::to_vec(&head).unwrap();
        fs::write(root.join(PROJECT_HEAD_PATH), &canonical_head).unwrap();
        let original_objects = [catalog, session, canonical_head]
            .into_iter()
            .map(|bytes| (object(&root, BlobId::for_bytes(&bytes)), bytes))
            .collect();
        CompactFixture {
            _temporary: temporary,
            root,
            original_objects,
        }
    })
}

fn assert_readable_metadata(root: &std::path::Path) -> ProjectHead {
    let image = fs::read(root.join(PROJECT_HEAD_PATH)).unwrap();
    let head: ProjectHead = serde_json::from_slice(&image).unwrap();
    let mut expected = serde_json::to_vec_pretty(&head).unwrap();
    expected.push(b'\n');
    assert_eq!(image, expected);
    assert_eq!(
        head.schema_version, 4,
        "formatting must not advance the epoch"
    );
    assert_eq!(
        fs::read(object(
            root,
            BlobId::for_bytes(&serde_json::to_vec(&head).unwrap())
        ))
        .unwrap(),
        serde_json::to_vec(&head).unwrap(),
        "the Head identity object remains canonical compact JSON",
    );
    for hash in [head.catalog_hash, head.session_hash] {
        let bytes = fs::read(object(root, hash)).unwrap();
        assert_eq!(BlobId::for_bytes(&bytes), hash);
        assert!(bytes.contains(&b'\n'));
        assert_eq!(bytes.last(), Some(&b'\n'));
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap();
    }
    if let Some(hash) = head.parent_hash {
        let bytes = fs::read(object(root, hash)).unwrap();
        let parent: ProjectHead = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(bytes, serde_json::to_vec(&parent).unwrap());
        assert_eq!(BlobId::for_bytes(&bytes), hash);
        assert_eq!(parent.generation + 1, head.generation);
    }
    head
}

#[test]
fn old_compact_project_accepts_two_readable_commits_and_reopens_without_false_external_changes() {
    let fixture = compact_fixture();
    let read_only = pollster::block_on(DesktopProjectSession::open(
        &fixture.root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert_eq!(read_only.revision().value(), 0);
    drop(read_only);
    let session = pollster::block_on(DesktopProjectSession::open(
        &fixture.root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    for name in ["第一步", "第二步"] {
        let before = session.revision();
        let result = session
            .execute_command(
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    name: name.into(),
                },
                name,
            )
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.revision.value(), before.value() + 1);
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        assert_readable_metadata(&fixture.root);
    }
    let saved_revision = session.revision();
    let saved_head = fs::read(fixture.root.join(PROJECT_HEAD_PATH)).unwrap();
    drop(session);
    let reopened = pollster::block_on(DesktopProjectSession::open(
        &fixture.root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert_eq!(reopened.revision(), saved_revision);
    assert_eq!(
        fs::read(fixture.root.join(PROJECT_HEAD_PATH)).unwrap(),
        saved_head
    );
    assert_eq!(
        reopened.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged
    );
    for (path, bytes) in fixture.original_objects {
        assert_eq!(
            fs::read(path).unwrap(),
            bytes,
            "historical objects must not be rewritten"
        );
    }
}

#[test]
fn readable_head_receipts_do_not_accept_subsequent_external_images() {
    let fixture = compact_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &fixture.root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    let revision = session.revision();
    let head_path = fixture.root.join(PROJECT_HEAD_PATH);
    let image = fs::read(&head_path).unwrap();
    let mut external_head = image.clone();
    external_head.push(b'\n');
    fs::write(&head_path, &external_head).unwrap();
    assert!(matches!(
        session.poll_external_changes().unwrap(),
        ProjectExternalChangeState::ReloadAvailable { .. }
    ));
    let command = || ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        name: "不可覆盖外改".into(),
    };
    assert!(matches!(
        session.execute_command(command(), "外改检查"),
        Err(DesktopProjectCommandError::ExternalChangesPending(_))
    ));
    assert_eq!(session.revision(), revision);
    assert_eq!(fs::read(&head_path).unwrap(), external_head);
    fs::write(&head_path, image).unwrap();
    let content = fixture.root.join("Content/external.json");
    fs::write(&content, b"{\n  \"external\": true\n}\n").unwrap();
    assert!(matches!(
        session.execute_command(command(), "作者外改检查"),
        Err(DesktopProjectCommandError::ExternalChangesPending(_))
    ));
    assert_eq!(session.revision(), revision);
    assert_eq!(fs::read(content).unwrap(), b"{\n  \"external\": true\n}\n");
}

#[test]
fn compact_and_readable_metadata_keep_head_and_cas_integrity_gates() {
    let fixture = compact_fixture();
    let head_path = fixture.root.join(PROJECT_HEAD_PATH);
    let old_image = fs::read(&head_path).unwrap();
    let mut head: ProjectHead = serde_json::from_slice(&old_image).unwrap();
    let catalog_path = object(&fixture.root, head.catalog_hash);
    let old_catalog = fs::read(&catalog_path).unwrap();
    let mut corrupt = old_catalog.clone();
    corrupt.push(b' ');
    fs::write(&catalog_path, corrupt).unwrap();
    assert!(
        pollster::block_on(DesktopProjectSession::open(
            &fixture.root,
            ProjectAccessMode::ReadOnly
        ))
        .is_err()
    );
    fs::write(&catalog_path, old_catalog).unwrap();
    head.generation += 1;
    fs::write(&head_path, serde_json::to_vec_pretty(&head).unwrap()).unwrap();
    assert!(
        pollster::block_on(DesktopProjectSession::open(
            &fixture.root,
            ProjectAccessMode::ReadOnly
        ))
        .is_err()
    );
    fs::write(&head_path, old_image).unwrap();
    assert!(
        pollster::block_on(DesktopProjectSession::open(
            &fixture.root,
            ProjectAccessMode::ReadOnly
        ))
        .is_ok()
    );
}

#[test]
fn initial_install_keeps_manifest_and_legacy_barriers_readable() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Fresh.cell");
        let mut ids = SequenceIdGenerator::new(8_300_000);
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "新工程")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            db::ResourceRepository::create(storage, SequenceIdGenerator::new(8_300_000), "新工程")
                .await
                .unwrap();
        let standalone_catalog = fs::read(root.join(".cell/catalog.json")).unwrap();
        assert!(standalone_catalog.contains(&b'\n'));
        drop(repository);
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_readable_metadata(&root);
        for relative in [
            "project.json",
            ".cell/catalog.json",
            ".cell/session/resource-state.json",
        ] {
            let image = fs::read(root.join(relative)).unwrap();
            assert!(image.contains(&b'\n'), "{relative}");
            assert_eq!(image.last(), Some(&b'\n'));
            let value: serde_json::Value = serde_json::from_slice(&image).unwrap();
            if relative != "project.json" {
                assert_eq!(
                    value["schema_version"], 0,
                    "legacy paths retain their rejection barrier"
                );
                assert_eq!(value["authority"], "HEAD.json");
            }
        }
        assert_eq!(
            session.poll_external_changes().unwrap(),
            ProjectExternalChangeState::Unchanged
        );
    });
}

#[test]
fn legacy_compact_staged_json_recovers_and_reverts_with_its_exact_recorded_images() {
    pollster::block_on(async {
        for applying in [false, true] {
            let mut ids = SequenceIdGenerator::new(7_600_000);
            let mut catalog = ResourceCatalog::new(ids.generate(), "旧紧凑工程");
            let before = serde_json::to_vec(&catalog).unwrap();
            catalog.project_name = "旧紧凑提交".into();
            let after = serde_json::to_vec(&catalog).unwrap();
            let target = VirtualPath::new(StorageScheme::Project, ".cell/catalog.json").unwrap();
            let storage = MemoryStorage::default();
            storage
                .write_atomic(&target, &before, &OperationContext::default())
                .unwrap();
            let mut staging = ProjectStaging::new(storage, ids);
            let prepared = staging
                .prepare(ProjectCommitPlan::new(0, 1).write(target.clone(), after.clone()))
                .await
                .unwrap();
            if applying {
                let manifest = VirtualPath::new(
                    StorageScheme::Project,
                    format!(".cell/journal/commits/{}/commit.json", prepared.id.as_raw()),
                )
                .unwrap();
                let mut record: serde_json::Value = serde_json::from_slice(
                    &staging
                        .storage()
                        .read(&manifest, &OperationContext::default())
                        .unwrap(),
                )
                .unwrap();
                record["phase"] = "applying".into();
                staging
                    .storage()
                    .write_atomic(
                        &manifest,
                        &serde_json::to_vec(&record).unwrap(),
                        &OperationContext::default(),
                    )
                    .unwrap();
            }
            let report = staging.recover().await.unwrap();
            assert_eq!(report.applied, vec![prepared.id]);
            assert_eq!(
                staging.phase(prepared.id).await.unwrap(),
                ProjectCommitPhase::Applied
            );
            assert_eq!(
                staging
                    .storage()
                    .read(&target, &OperationContext::default())
                    .unwrap(),
                after
            );
            staging.revert(prepared.id).await.unwrap();
            assert_eq!(
                staging
                    .storage()
                    .read(&target, &OperationContext::default())
                    .unwrap(),
                before
            );
        }
    });
}

#[test]
fn applying_legacy_compact_head_recovery_acknowledges_the_preserved_storage_image() {
    let fixture = compact_fixture();
    let initial = pollster::block_on(DesktopProjectSession::open(
        &fixture.root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    drop(initial);
    let compact_after = pollster::block_on(async {
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &fixture.root)
            .build()
            .unwrap();
        let publisher = ProjectPublisher::new(storage);
        let (before, catalog, session) = publisher.load_state().await.unwrap().unwrap();
        let compact_catalog =
            serde_json::to_vec(&serde_json::from_slice::<ResourceCatalog>(&catalog).unwrap())
                .unwrap();
        let mut session: serde_json::Value = serde_json::from_slice(&session).unwrap();
        session["revision"] = (before.generation + 1).into();
        session["folders"]
            .as_array_mut()
            .unwrap()
            .push("旧提交".into());
        let compact_session = serde_json::to_vec(&session).unwrap();
        let mut ids = SequenceIdGenerator::new(7_900_000);
        let ready = publisher
            .prepare(
                ids.generate(),
                Some(&before),
                before.generation + 1,
                &compact_catalog,
                &compact_session,
                &[],
            )
            .await
            .unwrap();
        let journal_path = fixture.root.join(format!(
            ".cell/publication/journal/{}.json",
            ready.0.as_raw()
        ));
        let mut journal: serde_json::Value =
            serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
        journal["phase"] = "applying".into();
        let after: ProjectHead = serde_json::from_value(journal["after"].clone()).unwrap();
        let compact_head = serde_json::to_vec(&after).unwrap();
        // Reproduce the previous writer's exact durable state after Head and before Applied/Archive.
        fs::write(
            object(&fixture.root, BlobId::for_bytes(&compact_head)),
            &compact_head,
        )
        .unwrap();
        fs::write(fixture.root.join(PROJECT_HEAD_PATH), &compact_head).unwrap();
        fs::write(&journal_path, serde_json::to_vec(&journal).unwrap()).unwrap();
        (compact_head, after, journal_path)
    });
    let recovered = pollster::block_on(DesktopProjectSession::open(
        &fixture.root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert_eq!(recovered.revision().value(), compact_after.1.generation);
    assert_eq!(
        fs::read(fixture.root.join(PROJECT_HEAD_PATH)).unwrap(),
        compact_after.0
    );
    assert!(!compact_after.2.exists());
    assert!(
        fixture
            .root
            .join(format!(
                ".cell/publication/archive/{}.json",
                compact_after.1.commit_id.as_raw()
            ))
            .exists()
    );
    assert_eq!(
        recovered.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged
    );
    let result = recovered
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: recovered.manifest().project_id,
                },
                name: "恢复后提交".into(),
            },
            "恢复后提交",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    assert_readable_metadata(&fixture.root);
    assert_eq!(
        recovered.poll_external_changes().unwrap(),
        ProjectExternalChangeState::Unchanged
    );
}
