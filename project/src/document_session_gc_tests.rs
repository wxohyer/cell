use super::*;
use crate::document_storage::segment::DocumentSegment;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::process::{Child, Command, Stdio};

const EVIDENCE: &str = "CELL_DOCUMENT_GC_READER_FIXTURE";

#[test]
#[ignore = "started by reader_epoch_reclaims_with_newer_reader_still_open"]
fn read_only_child() {
    let root = std::path::PathBuf::from(std::env::var_os(EVIDENCE).unwrap());
    pollster::block_on(async {
        let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("reader-state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let session = provider
            .open_document_project(
                ProjectLocator::DesktopPath(root.join("Lease.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        let asset = session.manifest().entrypoints["main"];
        assert_eq!(
            session
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        std::fs::write(root.join("old-reader-ready"), b"ready").unwrap();
        std::io::stdin().lock().read_exact(&mut [0; 1]).unwrap();
        assert_eq!(
            session.open_document(asset).await.unwrap().working.encode(),
            b"before"
        );
    });
}

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn tree_sizes(dir: &Path) -> (u64, u64) {
    let mut bytes = 0;
    let mut allocated = 0;
    for item in std::fs::read_dir(dir).unwrap() {
        let item = item.unwrap();
        let m = match item.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => panic!("inspect allocation: {error}"),
        };
        if m.is_dir() {
            let (b, a) = tree_sizes(&item.path());
            bytes += b;
            allocated += a;
        } else if m.is_file() {
            bytes += m.len();
            allocated += m.blocks() * 512;
        }
    }
    (bytes, allocated)
}

async fn create_fixture(
    root: &Path,
    name: &str,
) -> (
    DesktopProjectStoreProvider,
    std::path::PathBuf,
    ProjectLocator,
    AssetId,
    ProjectId,
) {
    let path = root.join(format!("{name}.cell"));
    let locator = ProjectLocator::DesktopPath(path.clone());
    let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
    provider
        .register_domain_adapters(vec![Arc::new(Adapter)])
        .unwrap();
    let asset = SystemIdGenerator.generate();
    let writer = ProjectLifecycleCommands::trusted_local(&provider)
        .create_document_project(
            ProjectCreateRequest {
                name: name.into(),
                locator: Some(locator.clone()),
            },
            ProjectDocumentInitialState {
                main: Some(asset),
                assets: vec![AssetImport {
                    id: asset,
                    kind: AssetKind::Document,
                    path: AssetPath::new("Main.test").unwrap(),
                    display_name: "Main".into(),
                    tags: Default::default(),
                    message: String::new(),
                    bytes: b"before".to_vec(),
                }],
            },
        )
        .await
        .unwrap();
    (provider, path, locator, asset, writer.manifest().project_id)
}

#[test]
fn missing_selected_reader_record_is_not_a_revision_conflict() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, _) = create_fixture(temp.path(), "Incomplete").await;
        let storage = path.join(".cell/document-storage");
        let head = path.join(".cell/HEAD.json");
        let before = std::fs::read(&head).unwrap();
        let token = 10u64.to_le_bytes();
        std::fs::create_dir_all(storage.join("readers")).unwrap();
        std::fs::write(storage.join("reader-epoch"), token).unwrap();
        let record = storage.join("readers/000000000000000a.lock");

        // Simulate an archive that filtered *.lock but kept reader-epoch.
        for mode in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
            let error = provider
                .open_document_project(locator.clone(), mode)
                .await
                .err()
                .expect("a missing record must not silently fall back to epoch zero");
            assert_eq!(
                error.code(),
                crate::ProjectStoreErrorCode::StorageUnavailable
            );
            assert!(error.to_string().contains("readers/000000000000000a.lock"));
            assert!(!record.exists());
            assert!(!path.join(".cell/session.lock").exists());
            assert_eq!(std::fs::read(&head).unwrap(), before);
        }

        std::fs::write(&record, token).unwrap();
        let busy = std::fs::File::open(&record).unwrap();
        busy.try_lock().unwrap();
        let error = provider
            .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
            .await
            .err()
            .expect("an exclusive reader record still blocks access");
        assert_eq!(error.code(), crate::ProjectStoreErrorCode::Conflict);
        drop(busy);
        let session = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let saved = session.open_saved_document(asset).await.unwrap();
        assert_eq!(saved.working.encode(), b"before");
    });
}

#[test]
fn reader_epoch_reclaims_with_newer_reader_still_open() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, project) = create_fixture(temp.path(), "Lease").await;
        // A segment staged before an interrupted HEAD publication was never reachable.
        let publisher = ProjectPublisher::new(mount(&path, ProjectAccessMode::Writable).unwrap());
        let mut stage = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
        let orphan_payload = (0..2048u32)
            .flat_map(|i| *db::BlobId::for_bytes(&i.to_le_bytes()).as_bytes())
            .collect::<Vec<_>>();
        let unused = stage.append_page(&orphan_payload).unwrap();
        stage
            .stage(&publisher, &OperationContext::default())
            .await
            .unwrap();
        drop(publisher);
        let garbage = path.join(segment_path(unused.segment).unwrap().path());
        let physical = garbage.metadata().unwrap().blocks() * 512;
        assert!(physical > 0);

        let mut child = OwnedChild(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "document_session::native::tests::gc::read_only_child",
                    "--ignored",
                    "--nocapture",
                ])
                .env(EVIDENCE, temp.path())
                .stdin(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while !temp.path().join("old-reader-ready").exists() {
            assert!(child.0.try_wait().unwrap().is_none());
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let writer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let selected = writer.open_document(asset).await.unwrap();
        let edited = writer
            .execute_document_command(selected.baseline, edit(selected.baseline))
            .await
            .unwrap();
        writer.flush_document_recovery().await.unwrap();
        let before = tree_sizes(&path);
        let deferred = writer.maintain_document_storage().await.unwrap();
        assert!(deferred.deferred_for_readers);
        assert!(garbage.exists());
        let newer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            newer.open_document(asset).await.unwrap().working.encode(),
            b"after"
        );
        child.0.stdin.take().unwrap().write_all(b"x").unwrap();
        assert!(child.0.wait().unwrap().success());
        let swept = writer.maintain_document_storage().await.unwrap();
        assert!(!swept.deferred_for_readers);
        assert!(swept.removed_segments >= 1);
        assert!(swept.removed_logical_bytes >= unused.length as u64);
        assert!(!garbage.exists());
        let after = tree_sizes(&path);
        assert!(after.1 < before.1);
        println!(
            "document_gc_allocated original={} final={} released={} orphan_allocated={} old_epoch_released={} current_epoch={}",
            before.1,
            after.1,
            before.1 - after.1,
            physical,
            deferred.reader_epoch - 1,
            swept.reader_epoch
        );
        let undo = writer
            .execute_document_command(edited.baseline, ProjectCommand::Undo)
            .await
            .unwrap();
        writer.flush_document_recovery().await.unwrap();
        assert_eq!(
            writer
                .current_open_document(asset)
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        let redo = writer
            .execute_document_command(undo.baseline, ProjectCommand::Redo)
            .await
            .unwrap();
        writer
            .save_document_project(redo.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(
            newer
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        drop(newer);
        drop(writer);
        let cold = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            cold.open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
    })
}

#[test]
fn interrupted_retirement_rescans_only_valid_segment_paths_after_reopen() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, project) =
            create_fixture(temp.path(), "Restart").await;
        let publisher = ProjectPublisher::new(mount(&path, ProjectAccessMode::Writable).unwrap());
        let mut orphans = Vec::new();
        for value in [1, 2] {
            let mut staged = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
            let record = staged.append_page(&[value; 128]).unwrap();
            staged
                .stage(&publisher, &OperationContext::default())
                .await
                .unwrap();
            orphans.push((
                record.segment,
                path.join(segment_path(record.segment).unwrap().path()),
            ));
        }
        orphans.sort();
        drop(publisher);
        let reader = provider
            .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let writer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert!(
            writer
                .maintain_document_storage()
                .await
                .unwrap()
                .deferred_for_readers
        );
        let saved_copy = temp.path().join("protected-original");
        let sentinel = temp.path().join("outside-project");
        std::fs::write(&sentinel, b"sentinel").unwrap();
        std::fs::rename(&orphans[1].1, &saved_copy).unwrap();
        std::os::unix::fs::symlink(&sentinel, &orphans[1].1).unwrap();
        drop(reader);
        assert!(writer.maintain_document_storage().await.is_err());
        assert!(!orphans[0].1.exists());
        assert!(orphans[1].1.is_symlink());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"sentinel");
        assert_eq!(
            writer
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        drop(writer);
        std::fs::remove_file(&orphans[1].1).unwrap();
        std::fs::rename(saved_copy, &orphans[1].1).unwrap();
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            reopened
                .maintain_document_storage()
                .await
                .unwrap()
                .removed_segments,
            1
        );
        assert!(!orphans[1].1.exists());
        let author = reopened.open_document(asset).await.unwrap();
        reopened
            .execute_document_command(author.baseline, edit(author.baseline))
            .await
            .unwrap();
        reopened.flush_document_recovery().await.unwrap();
    });
}

#[test]
fn prepared_retirement_yields_to_foreground_publication_between_batches() {
    use std::sync::mpsc;
    use std::time::Duration;
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, project) =
            create_fixture(temp.path(), "Foreground").await;
        let publisher = ProjectPublisher::new(mount(&path, ProjectAccessMode::Writable).unwrap());
        for value in 0..20 {
            let mut staged = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
            staged.append_page(&[value; 128]).unwrap();
            staged
                .stage(&publisher, &OperationContext::default())
                .await
                .unwrap();
        }
        drop(publisher);
        let reader = provider
            .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let writer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let opened = writer.open_document(asset).await.unwrap();
        assert!(
            writer
                .maintain_document_storage()
                .await
                .unwrap()
                .deferred_for_readers
        );
        drop(reader);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let collector = Arc::clone(&writer);
        let job = std::thread::spawn(move || {
            runtime::gc_native::BEFORE_BATCH_UNLINK.with(|hook| {
                hook.set(Some(Box::new(move || {
                    entered_tx.send(()).unwrap();
                    resume_rx.recv_timeout(Duration::from_secs(8)).unwrap();
                })))
            });
            pollster::block_on(collector.maintain_document_storage())
        });
        entered_rx.recv_timeout(Duration::from_secs(8)).unwrap();
        let accepted = writer
            .execute_document_command(opened.baseline, edit(opened.baseline))
            .await
            .unwrap();
        assert_eq!(
            writer
                .current_open_document(asset)
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert_eq!(
            writer.flush_document_recovery().await.unwrap(),
            accepted.baseline.project_revision.value()
        );
        resume_tx.send(()).unwrap();
        assert!(
            matches!(job.join().unwrap(), Err(error) if error.code() == ProjectSessionErrorCode::RevisionConflict)
        );
        assert_eq!(
            writer
                .maintain_document_storage()
                .await
                .unwrap()
                .removed_segments,
            20
        );
        drop(writer);
        let cold = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            cold.open_document(asset).await.unwrap().working.encode(),
            b"after"
        );
    });
}

#[test]
#[ignore = "explicitly supplied independent physical acceptance replica"]
fn compact_independent_document_replica() {
    let path =
        std::path::PathBuf::from(std::env::var_os("CELL_DOCUMENT_COMPACTION_REPLICA").unwrap());
    assert_eq!(path.file_name().unwrap(), "Dense-copy.cell");
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        let locator = ProjectLocator::DesktopPath(path.clone());
        let before = tree_sizes(&path);
        let writer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let original = writer.state().unwrap();
        let report = writer.maintain_document_storage().await.unwrap();
        drop(writer);
        let cold = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let recovered = cold.state().unwrap();
        assert_eq!(
            (original.author, original.saved_through),
            (recovered.author, recovered.saved_through)
        );
        let after = tree_sizes(&path);
        println!(
            "document_dense logical_before={} allocated_before={} logical_after={} allocated_after={} removed_segments={} reader_epoch={} author={} saved={}",
            before.0,
            before.1,
            after.0,
            after.1,
            report.removed_segments,
            report.reader_epoch,
            recovered.author,
            recovered.saved_through
        );
        assert!(after.1 < before.1 && after.1 <= 8 << 20);
    });
}

async fn create_fragmented(
    temp: &Path,
) -> (
    std::path::PathBuf,
    ProjectLocator,
    DesktopProjectStoreProvider,
    Vec<AssetId>,
    Vec<u8>,
    ProjectDocumentProjectHandle,
) {
    let path = temp.join("Dense.cell");
    let locator = ProjectLocator::DesktopPath(path.clone());
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.join("state"));
    provider
        .register_domain_adapters(vec![Arc::new(Adapter)])
        .unwrap();
    let ids = (0..20)
        .map(|_| SystemIdGenerator.generate())
        .collect::<Vec<_>>();
    let payload = vec![b'x'; 16 << 10];
    let writer = ProjectLifecycleCommands::trusted_local(&provider)
        .create_document_project(
            ProjectCreateRequest {
                name: "Dense".into(),
                locator: Some(locator.clone()),
            },
            ProjectDocumentInitialState {
                main: Some(ids[0]),
                assets: ids
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| AssetImport {
                        id,
                        kind: AssetKind::Document,
                        path: AssetPath::new(format!("{i}.test")).unwrap(),
                        display_name: format!("Item {i}"),
                        tags: Default::default(),
                        message: String::new(),
                        bytes: payload.clone(),
                    })
                    .collect(),
            },
        )
        .await
        .unwrap();
    (path, locator, provider, ids, payload, writer)
}

#[test]
fn lost_dense_checkpoint_acknowledgement_resumes_original_physical_plan() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (path, locator, provider, ids, payload, writer) = create_fragmented(temp.path()).await;
        let before = tree_sizes(&path);
        runtime::gc_native::LOSE_RELOCATION_ACK.with(|armed| armed.set(true));
        assert!(writer.maintain_document_storage().await.is_err());
        assert!(writer.state().unwrap().publication_uncertain);
        assert!(matches!(
            writer.document_maintenance_status(),
            Some(ProjectDocumentMaintenanceStatus::Failed(diagnostic))
                if diagnostic.code == ProjectErrorCode::RecoveryRequired
        ));
        let fs = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let installed = read_selected_head(&fs, &OperationContext::default())
            .await
            .unwrap();
        let recovered = writer.maintain_document_storage().await.unwrap();
        assert!(recovered.removed_segments >= 20);
        assert_eq!(
            writer.document_maintenance_status(),
            Some(ProjectDocumentMaintenanceStatus::Completed(recovered))
        );
        assert!(!writer.state().unwrap().publication_uncertain);
        assert_eq!(
            read_selected_head(&fs, &OperationContext::default())
                .await
                .unwrap(),
            installed
        );
        assert!(tree_sizes(&path).1 < before.1);
        drop(writer);
        let cold = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            cold.open_saved_document(ids[0])
                .await
                .unwrap()
                .working
                .encode(),
            payload
        );
    });
}

#[test]
fn dense_checkpoint_preserves_exact_saved_revisions_and_old_reader() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (path, locator, provider, ids, payload, writer) = create_fragmented(temp.path()).await;
        let reader = provider
            .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let initial_storage = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let context = OperationContext::default();
        let (initial_head, _) = read_selected_head(&initial_storage, &context)
            .await
            .unwrap();
        let initial_reader = crate::document_storage::DocumentStorageReader::new(
            &initial_storage,
            initial_head.project,
            &context,
        );
        let mut budget = crate::document_storage::DocumentStorageReadBudget::new(1 << 20, 64);
        let entry = initial_reader
            .lookup(
                crate::document_storage::DocumentDirectorySource::Saved(
                    initial_head.saved_directory,
                ),
                ids[19],
                &mut budget,
            )
            .await
            .unwrap()
            .unwrap();
        let old_body = initial_reader
            .read_document_root(entry, &mut budget)
            .await
            .unwrap();
        let retired_body = path.join(segment_path(old_body.first_page.segment).unwrap().path());
        let old = reader.open_saved_document(ids[0]).await.unwrap();
        let opened = writer.open_document(ids[1]).await.unwrap();
        let id = SystemIdGenerator.generate();
        let cmd = edit(opened.baseline);
        let ticket = writer
            .document_command_result_ticket(opened.baseline, id, &cmd)
            .unwrap();
        let prepared = writer
            .prepare_document_command(opened.baseline, id, cmd)
            .await
            .unwrap();
        let accepted = writer
            .apply_prepared_document_command(prepared)
            .await
            .unwrap();
        let original_result = accepted.result;
        writer.flush_document_recovery().await.unwrap();
        writer
            .save_document_project(accepted.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        let fs = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let saved_generation = read_selected_head(&fs, &OperationContext::default())
            .await
            .unwrap()
            .0
            .generation;
        writer.close_document_view(accepted.baseline).await.unwrap();
        // The ordinary save and close enqueue the replacement. A successful
        // HEAD rename precedes acknowledgement to the in-memory authority.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let new = loop {
            let (head, _) = read_selected_head(&fs, &OperationContext::default())
                .await
                .unwrap();
            if head.generation > saved_generation
                && head.author_directory.segment == head.checkpoint.segment
            {
                match writer.open_saved_document(ids[0]).await {
                    Ok(new) => break new,
                    Err(e)
                        if matches!(
                            e.code(),
                            ProjectSessionErrorCode::Busy
                                | ProjectSessionErrorCode::RevisionConflict
                        ) => {}
                    Err(e) => panic!("open compacted Saved: {e}"),
                }
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(new.asset.current_revision, old.asset.current_revision);
        assert_eq!(
            new.baseline.document_revision,
            old.baseline.document_revision
        );
        assert_eq!(new.working.encode(), old.working.encode());
        assert_eq!(
            reader
                .open_saved_document(ids[19])
                .await
                .unwrap()
                .working
                .encode(),
            payload
        );
        drop(reader);
        // The previous logical commits still select the old physical body.
        // That remains true after reader retirement. Do not reclaim it until
        // both roots have advanced beyond the relocation.
        writer.maintain_document_storage().await.unwrap();
        assert!(
            retired_body.exists(),
            "recovery slots still reach the pre-compaction body"
        );
        let recovered = provider
            .open_document_recovery(locator.clone())
            .await
            .unwrap();
        assert_eq!(
            recovered
                .open_saved_document(ids[19])
                .await
                .unwrap()
                .working
                .encode(),
            payload
        );
        drop(recovered);

        for command in [
            ProjectCommand::CreateFolder {
                parent: crate::ProjectEntryRef::Project {
                    id: initial_head.project,
                },
                name: "AfterCompaction".into(),
            },
            ProjectCommand::SaveAll,
        ] {
            writer
                .execute_project_command(
                    writer.current_revision().unwrap(),
                    SystemIdGenerator.generate(),
                    command,
                )
                .await
                .unwrap();
            writer.flush_document_recovery().await.unwrap();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while retired_body.exists() {
            let _ = writer.maintain_document_storage().await;
            assert!(
                std::time::Instant::now() < deadline,
                "rotated recovery slots must not pin expired body"
            );
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        drop(writer);
        let cold = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            cold.query_command_result(ticket).await.unwrap(),
            crate::ProjectDocumentCommandOutcome::Synced {
                result: original_result
            }
        );
        assert_eq!(
            cold.open_saved_document(ids[1])
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        let doc = cold.open_document(ids[19]).await.unwrap();
        assert_eq!(doc.working.encode(), payload);
        cold.execute_document_command(doc.baseline, edit(doc.baseline))
            .await
            .unwrap();
        cold.flush_document_recovery().await.unwrap();
    });
}

#[test]
fn replacing_head_under_live_writer_fences_the_actual_unlink() {
    use cell_storage::{Storage, VirtualPath};
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, project) =
            create_fixture(temp.path(), "Replaced").await;
        let fs = mount(&path, ProjectAccessMode::Writable).unwrap();
        let context = OperationContext::default();
        let head_path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        let old_head = fs.read(&head_path, &context).unwrap();
        let publisher = ProjectPublisher::new(fs);
        let mut staged = DocumentSegment::new(project, SystemIdGenerator.generate(), 0);
        let record = staged.append_page(b"unpublished").unwrap();
        staged.stage(&publisher, &context).await.unwrap();
        let orphan = path.join(segment_path(record.segment).unwrap().path());
        let writer = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let doc = writer.open_document(asset).await.unwrap();
        writer
            .execute_document_command(doc.baseline, edit(doc.baseline))
            .await
            .unwrap();
        writer.flush_document_recovery().await.unwrap();
        let current_head = publisher.storage().read(&head_path, &context).unwrap();
        assert_ne!(old_head, current_head);
        let other = mount(&path, ProjectAccessMode::Writable).unwrap();
        let replaced = head_path.clone();
        runtime::gc_native::BEFORE_BATCH_UNLINK.with(|hook| {
            hook.set(Some(Box::new(move || {
                other
                    .write_atomic(&replaced, &old_head, &OperationContext::default())
                    .unwrap();
            })))
        });
        assert!(
            matches!(writer.maintain_document_storage().await, Err(error) if error.code() == ProjectSessionErrorCode::RevisionConflict)
        );
        assert!(orphan.is_file());
        publisher
            .storage()
            .write_atomic(&head_path, &current_head, &context)
            .unwrap();
        assert!(
            writer
                .maintain_document_storage()
                .await
                .unwrap()
                .removed_segments
                > 0
        );
        assert!(!orphan.exists());
        assert_eq!(
            writer.open_document(asset).await.unwrap().working.encode(),
            b"after"
        );
    });
}

#[test]
fn previous_document_point_is_explicit_read_only_after_head_damage() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, _) = create_fixture(temp.path(), "PreviousHead").await;
        assert!(
            provider
                .open_document_recovery(locator.clone())
                .await
                .is_err()
        );
        let writer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let selected = writer.open_document(asset).await.unwrap();
        writer
            .execute_document_command(selected.baseline, edit(selected.baseline))
            .await
            .unwrap();
        writer.flush_document_recovery().await.unwrap();
        assert_eq!(
            writer
                .current_open_document(asset)
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        writer.maintain_document_storage().await.unwrap();
        drop(writer);

        let head = path.join(crate::publication::PROJECT_HEAD_PATH);
        std::fs::write(&head, b"damaged-current-head").unwrap();
        assert!(
            provider
                .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
                .await
                .is_err(),
            "normal Saved must not silently select an older point"
        );
        let previous = provider
            .open_document_recovery(locator.clone())
            .await
            .unwrap();
        assert_eq!(previous.access_mode(), ProjectAccessMode::ReadOnly);
        assert_eq!(
            previous
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        assert!(previous.maintain_document_storage().await.is_err());
        assert_eq!(std::fs::read(&head).unwrap(), b"damaged-current-head");
        drop(previous);

        // Requiring every referenced record also catches damaged data instead
        // of certifying a recovery point merely because its HEAD parses.
        let fs = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let (previous, _) = crate::document_storage::control::read_recovery_head(
            &fs,
            1,
            &OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        use crate::document_storage::{
            DocumentDirectorySource, DocumentStorageReadBudget, DocumentStorageReader,
        };
        let context = OperationContext::default();
        let reader = DocumentStorageReader::new(&fs, previous.project, &context);
        let mut budget = DocumentStorageReadBudget::new(1 << 20, 32);
        let entry = reader
            .lookup(
                DocumentDirectorySource::Saved(previous.saved_directory),
                asset,
                &mut budget,
            )
            .await
            .unwrap()
            .unwrap();
        let root = reader.read_document_root(entry, &mut budget).await.unwrap();
        let object = path.join(segment_path(root.first_page.segment).unwrap().path());
        std::fs::remove_file(object).unwrap();
        assert!(provider.open_document_recovery(locator).await.is_err());
        assert_eq!(std::fs::read(&head).unwrap(), b"damaged-current-head");
    });
}

#[test]
fn interrupted_primary_replacement_keeps_the_other_recovery_slot() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let (provider, path, locator, asset, _) = create_fixture(temp.path(), "TwinHead").await;
        let writer = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let opened = writer.open_document(asset).await.unwrap();
        let edit = writer
            .execute_document_command(opened.baseline, edit(opened.baseline))
            .await
            .unwrap();
        writer
            .save_document_project(edit.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        let fs = mount(&path, ProjectAccessMode::ReadOnly).unwrap();
        let context = OperationContext::default();
        let (current, _) = read_selected_head(&fs, &context).await.unwrap();
        assert_eq!(current.sequence, 2);
        drop(writer);

        // This is the exact state after storing the predecessor of sequence
        // three, but before the replacement of the primary HEAD succeeds.
        use crate::document_storage::control::RECOVERY_HEAD_SLOTS;
        std::fs::write(path.join(RECOVERY_HEAD_SLOTS[1]), current.bytes().unwrap()).unwrap();
        let point = provider
            .open_document_recovery(locator.clone())
            .await
            .unwrap();
        assert_eq!(
            point.state().unwrap().author,
            1,
            "the active HEAD is not a predecessor"
        );
        assert_eq!(
            point.open_document(asset).await.unwrap().working.encode(),
            b"after"
        );
        drop(point);

        // Now fail the latest candidate's own checkpoint segment. The older
        // slot remains valid and the verifier may still open its exact roots.
        let broken = path.join(segment_path(current.checkpoint.segment).unwrap().path());
        std::fs::remove_file(broken).unwrap();
        let head = path.join(crate::publication::PROJECT_HEAD_PATH);
        std::fs::write(&head, b"bad-current-control").unwrap();
        let point = provider.open_document_recovery(locator).await.unwrap();
        assert_eq!(point.state().unwrap().author, 1);
        assert_eq!(std::fs::read(head).unwrap(), b"bad-current-control");
    });
}
