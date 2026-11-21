//! Fail a native write before rename or lose its return value after installation.
use super::*;
use cell_storage::{
    ByteRange, Storage, StorageCapabilities, StorageError, StorageMetadata, VirtualPath,
};
use std::sync::atomic::{AtomicU8, Ordering};

const DATA: u8 = 1;
const HEAD: u8 = 2;
const ACK: u8 = 3;
const VOLATILE_RENAME: u8 = 4;
const HOLD_SAVE_HEAD: u8 = 5;

struct SaveGate {
    entered: std::sync::mpsc::SyncSender<()>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}

struct FaultStorage {
    fs: DesktopFsStorage,
    fault: Arc<AtomicU8>,
    durable_head: Arc<Mutex<Option<Vec<u8>>>>,
    gate: SaveGate,
}

impl Storage for FaultStorage {
    fn capabilities(
        &self,
        s: StorageScheme,
    ) -> std::result::Result<StorageCapabilities, StorageError> {
        self.fs.capabilities(s)
    }
    fn read(
        &self,
        p: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.fs.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.fs.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        let mode = self.fault.load(Ordering::SeqCst);
        let is_head = p.path() == crate::publication::PROJECT_HEAD_PATH;
        if (mode == DATA && !is_head) || (mode == HEAD && is_head) {
            self.fs.inject_next_replace_failure();
        }
        if mode == HOLD_SAVE_HEAD && is_head {
            self.gate.entered.send(()).unwrap();
            self.gate
                .release
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        }
        if mode == VOLATILE_RENAME && is_head {
            // The test backend models two images until the directory barrier.
            // Readers see the rename, a power cut may retain the former entry.
            *self.durable_head.lock().unwrap() = Some(self.fs.read(p, c)?);
        }
        self.fs.write_atomic(p, b, c)?;
        if matches!(mode, ACK | VOLATILE_RENAME) && is_head {
            return Err(StorageError::InjectedFailure("lost HEAD acknowledgement"));
        }
        Ok(())
    }
    fn list(&self, p: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.fs.list(p)
    }
    fn metadata(&self, p: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.fs.metadata(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.fs.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.fs.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.fs.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> std::result::Result<(), StorageError> {
        self.fs.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.fs.flush_parent(p)
    }
}

#[test]
fn native_data_head_and_ack_failures_preserve_original_edit_or_save() {
    pollster::block_on(async {
        for stage in [DATA, HEAD, ACK, VOLATILE_RENAME, HOLD_SAVE_HEAD] {
            for saving in [false, true] {
                if stage == HOLD_SAVE_HEAD && !saving {
                    continue;
                }
                let temp = tempfile::tempdir().unwrap();
                let path = temp.path().join("Fault.cell");
                let locator = ProjectLocator::DesktopPath(path.clone());
                let provider =
                    DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
                let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter);
                provider
                    .register_domain_adapters(vec![Arc::clone(&adapter)])
                    .unwrap();
                let asset = SystemIdGenerator.generate();
                let created = ProjectLifecycleCommands::trusted_local(&provider)
                    .create_document_project(
                        ProjectCreateRequest {
                            name: "Fault".into(),
                            locator: Some(locator.clone()),
                        },
                        ProjectDocumentInitialState {
                            main: Some(asset),
                            assets: vec![AssetImport {
                                id: asset,
                                kind: AssetKind::Document,
                                path: AssetPath::new("Fault.test").unwrap(),
                                display_name: "Fault".into(),
                                tags: Default::default(),
                                message: String::new(),
                                bytes: b"before".to_vec(),
                            }],
                        },
                    )
                    .await
                    .unwrap();
                drop(created);
                let fault = Arc::new(AtomicU8::new(0));
                let durable_head = Arc::new(Mutex::new(None));
                let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel(1);
                let (release_tx, release_rx) = std::sync::mpsc::channel();
                let storage = FaultStorage {
                    fs: mount(&path, ProjectAccessMode::Writable).unwrap(),
                    fault: Arc::clone(&fault),
                    durable_head: Arc::clone(&durable_head),
                    gate: SaveGate {
                        entered: entered_tx,
                        release: Mutex::new(release_rx),
                    },
                };
                let selected = runtime::select_mount(&storage, "desktop").await.unwrap();
                let layout = db::ProjectLayout::new(&path).unwrap();
                let lease = ProjectWriteLease::acquire(&layout, selected.project()).unwrap();
                let writer = ProjectReferenceWriterGuard::native(Arc::new(Mutex::new(lease)));
                let session = runtime::open_session(
                    storage,
                    ProjectAccessMode::Writable,
                    selected,
                    Some(writer),
                    vec![adapter],
                )
                .await
                .unwrap();
                let before = session.open_document(asset).await.unwrap();
                let accepted = session
                    .execute_document_command(before.baseline, edit(before.baseline))
                    .await
                    .unwrap();
                if saving {
                    session.flush_document_recovery().await.unwrap();
                }
                fault.store(stage, Ordering::SeqCst);
                if stage == HOLD_SAVE_HEAD {
                    let session = Arc::new(session);
                    let worker = Arc::clone(&session);
                    let baseline = accepted.baseline;
                    let pending = std::thread::spawn(move || {
                        pollster::block_on(
                            worker.save_document_project(baseline, SystemIdGenerator.generate()),
                        )
                    });
                    entered_rx
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .unwrap();
                    assert!(session.state().unwrap().save_in_flight);
                    assert!(
                        matches!(session.execute_document_command(baseline,edit(baseline)).await,
                        Err(e) if e.code()==ProjectSessionErrorCode::Busy)
                    );
                    assert!(
                        matches!(session.try_close_document_view(baseline),Err(e) if e.code()==ProjectSessionErrorCode::Busy)
                    );
                    assert_eq!(session.document_history(baseline).unwrap().undo_len, 1);
                    assert_eq!(
                        session
                            .open_saved_document(asset)
                            .await
                            .unwrap()
                            .working
                            .encode(),
                        b"before"
                    );
                    release_tx.send(()).unwrap();
                    let saved = pending.join().unwrap().unwrap();
                    fault.store(0, Ordering::SeqCst);
                    session
                        .execute_document_command(saved.baseline, edit(saved.baseline))
                        .await
                        .unwrap();
                    session.flush_document_recovery().await.unwrap();
                    assert_eq!(
                        session
                            .current_open_document(asset)
                            .unwrap()
                            .working
                            .encode(),
                        b"again"
                    );
                    assert_eq!(
                        session
                            .open_saved_document(asset)
                            .await
                            .unwrap()
                            .working
                            .encode(),
                        b"after"
                    );
                    assert_eq!(session.state().unwrap().saved_through, 2);
                    assert_eq!(session.state().unwrap().recovery_synced, 3);
                    continue;
                }
                let failed = if saving {
                    session
                        .save_document_project(accepted.baseline, SystemIdGenerator.generate())
                        .await
                        .map(|_| ())
                } else {
                    session.flush_document_recovery().await.map(|_| ())
                };
                assert!(
                    matches!(failed,Err(e) if e.code()==ProjectSessionErrorCode::RecoveryRequired)
                );
                assert!(session.state().unwrap().publication_uncertain);
                assert_eq!(
                    session
                        .current_open_document(asset)
                        .unwrap()
                        .working
                        .encode(),
                    b"after"
                );
                assert_eq!(
                    session
                        .document_history(accepted.baseline)
                        .unwrap()
                        .undo_len,
                    1
                );

                let read = provider
                    .open_document_project(locator.clone(), ProjectAccessMode::ReadOnly)
                    .await
                    .unwrap();
                let recovered = read.open_document(asset).await.unwrap();
                let expect_author = if saving || matches!(stage, ACK | VOLATILE_RENAME) {
                    b"after".as_slice()
                } else {
                    b"before".as_slice()
                };
                let expect_saved = if saving && matches!(stage, ACK | VOLATILE_RENAME) {
                    b"after".as_slice()
                } else {
                    b"before".as_slice()
                };
                assert_eq!(recovered.working.encode(), expect_author);
                assert_eq!(
                    read.open_saved_document(asset)
                        .await
                        .unwrap()
                        .working
                        .encode(),
                    expect_saved
                );
                assert_eq!(
                    read.document_history(recovered.baseline).unwrap(),
                    ProjectHistoryState::default()
                );
                drop(read);
                if stage == VOLATILE_RENAME {
                    drop(session);
                    let head = VirtualPath::new(
                        StorageScheme::Project,
                        crate::publication::PROJECT_HEAD_PATH,
                    )
                    .unwrap();
                    let last_durable = durable_head.lock().unwrap().take().unwrap();
                    mount(&path, ProjectAccessMode::Writable)
                        .unwrap()
                        .write_atomic(&head, &last_durable, &OperationContext::default())
                        .unwrap();
                    let reboot = provider
                        .open_document_project(locator.clone(), ProjectAccessMode::Writable)
                        .await
                        .unwrap();
                    let recovered = reboot.open_document(asset).await.unwrap();
                    assert_eq!(
                        recovered.working.encode(),
                        if saving {
                            b"after".as_slice()
                        } else {
                            b"before".as_slice()
                        }
                    );
                    assert_eq!(
                        reboot
                            .open_saved_document(asset)
                            .await
                            .unwrap()
                            .working
                            .encode(),
                        b"before"
                    );
                    assert_eq!(
                        reboot.document_history(recovered.baseline).unwrap(),
                        ProjectHistoryState::default()
                    );
                    reboot
                        .execute_document_command(recovered.baseline, edit(recovered.baseline))
                        .await
                        .unwrap();
                    reboot.flush_document_recovery().await.unwrap();
                    continue;
                }
                fault.store(0, Ordering::SeqCst);
                let expected_sequence = if saving { 2 } else { 1 };
                assert_eq!(
                    session.flush_document_recovery().await.unwrap(),
                    expected_sequence
                );
                assert_eq!(
                    session.flush_document_recovery().await.unwrap(),
                    expected_sequence
                );
                assert_eq!(
                    session
                        .document_history(accepted.baseline)
                        .unwrap()
                        .undo_len,
                    1
                );
                assert_eq!(
                    session
                        .open_saved_document(asset)
                        .await
                        .unwrap()
                        .working
                        .encode(),
                    if saving {
                        b"after".as_slice()
                    } else {
                        b"before".as_slice()
                    }
                );
            }
        }
    })
}

const PROCESS_ROOT: &str = "CELL_DOCUMENT_HISTORY_TEST_ROOT";

#[test]
#[ignore = "subprocess writes an accepted but unsynced edit and exits without dropping its session"]
fn abrupt_document_writer_child() {
    let root = std::path::PathBuf::from(std::env::var_os(PROCESS_ROOT).unwrap());
    pollster::block_on(async move {
        let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let asset = SystemIdGenerator.generate();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Process".into(),
                    locator: Some(ProjectLocator::DesktopPath(root.join("Process.cell"))),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Document,
                        path: AssetPath::new("Process.test").unwrap(),
                        display_name: "Process".into(),
                        tags: Default::default(),
                        message: String::new(),
                        bytes: b"before".to_vec(),
                    }],
                },
            )
            .await
            .unwrap();
        let before = session.open_document(asset).await.unwrap();
        let first = session
            .execute_document_command(before.baseline, edit(before.baseline))
            .await
            .unwrap();
        let saved = session
            .save_document_project(first.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        let second = session
            .execute_document_command(saved.baseline, edit(saved.baseline))
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();
        let third = session
            .execute_document_command(second.baseline, edit(second.baseline))
            .await
            .unwrap();
        assert_eq!(third.result.history.undo_len, 3);
        assert_eq!(
            session
                .current_open_document(asset)
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        // Exit the OS process with the real writer lease and unsynced plan still live.
        std::process::exit(73);
    });
}

#[test]
fn new_process_recovers_last_synced_edit_and_saved_with_empty_history() {
    let temp = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "document_session::native::tests::faults::abrupt_document_writer_child",
            "--ignored",
            "--nocapture",
        ])
        .env(PROCESS_ROOT, temp.path())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(73),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    pollster::block_on(async {
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let session = provider
            .open_document_project(
                ProjectLocator::DesktopPath(temp.path().join("Process.cell")),
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap();
        let asset = session.manifest().entrypoints["main"];
        let author = session.open_document(asset).await.unwrap();
        assert_eq!(author.working.encode(), b"again");
        assert_eq!(
            session
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert_eq!(
            session.document_history(author.baseline).unwrap(),
            ProjectHistoryState::default()
        );
        assert_eq!(session.state().unwrap().recovery_synced, 3);
        assert_eq!(session.state().unwrap().saved_through, 2);
        let next = session
            .execute_document_command(author.baseline, edit(author.baseline))
            .await
            .unwrap();
        assert_eq!(next.result.history.undo_len, 1);
        assert_eq!(session.flush_document_recovery().await.unwrap(), 4);
    });
}
