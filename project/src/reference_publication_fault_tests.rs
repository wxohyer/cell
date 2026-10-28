//! R3-A1真实Native Fs与原Session Save first-red；不构造PublicationPlan。
use super::*;
use std::sync::atomic::AtomicU64;

async fn fixture() -> Fixture {
    let artifact = std::path::Path::new(
        "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3a-publication/tests",
    );
    std::fs::create_dir_all(artifact).unwrap();
    // 在任何产品断言之前持久保留实际执行目录；panic/first-red也不清现场。
    let persistent = tempfile::tempdir_in(artifact).unwrap().keep();
    println!("R3 persistent fixture: {}", persistent.display());
    std::fs::write(
        persistent.join("fixture-created.txt"),
        persistent.display().to_string(),
    )
    .unwrap();
    let root = persistent.join("pending.cell");
    let provider = DesktopProjectStoreProvider::with_user_state_root(persistent.join("user-state"));
    // 复用父fixture结构所需的无数据cleanup guard；实际作品完全位于上面的keep目录。
    let temp = tempfile::tempdir_in(artifact).unwrap();
    provider
        .register_domain_adapters(vec![Arc::new(Adapter)])
        .unwrap();
    provider
        .register_creation_template(Arc::new(Template))
        .unwrap();
    let created = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "R1a actual pending projection".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .expect("real formal lifecycle create");
    let catalog = created.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    let find = |path: &str| {
        catalog
            .assets
            .values()
            .find(|asset| asset.path.as_str() == path)
            .unwrap()
            .id
    };
    let a = find("A.bin");
    let b = find("B.bin");
    assert_ne!(a, b);
    let principal = local_owner_of_our_formal_fixture(&catalog);
    let project = catalog.project_id;
    drop(created);
    drop(provider);
    let workspace = db::ProjectWorkspace::open(&root).unwrap();
    assert_eq!(workspace.manifest().project_id, project);
    let lease = Arc::new(Mutex::new(
        ProjectWriteLease::acquire(workspace.layout(), project).unwrap(),
    ));
    assert_eq!(lease.lock().unwrap().record().project_id, project);
    assert!(lease.lock().unwrap().health_error().is_none());
    let guard = ProjectReferenceWriterGuard::native(lease);
    let storage = FaultFs::new(&root);
    let session = ProjectResourceSession::open_with_domains(
        storage,
        ProjectAccessMode::Writable,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(Adapter)],
        Some(guard),
    )
    .await
    .unwrap();
    let original_b = session
        .read_domain_document(&principal, b)
        .await
        .unwrap()
        .bytes
        .materialize(MAX as usize)
        .unwrap()
        .to_vec();
    Fixture {
        _temp: temp,
        root,
        session,
        principal,
        a,
        b,
        original_b,
    }
}

fn evidence(
    f: &Fixture,
    stage: &str,
    request: Option<&ProjectCommandRequest>,
    storage: Option<&ReadFaultFs>,
) {
    fn files(root: &std::path::Path, dir: &std::path::Path, result: &mut Vec<serde_json::Value>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if entry.file_type().unwrap().is_dir() {
                files(root, &entry.path(), result);
            } else {
                let bytes = std::fs::read(entry.path()).unwrap();
                result.push(serde_json::json!({"path":entry.path().strip_prefix(root).unwrap(), "length":bytes.len(), "digest":BlobId::for_bytes(&bytes)}));
            }
        }
    }
    let mut inventory = vec![];
    files(&f.root, &f.root, &mut inventory);
    let runtime = f.session.reference.as_ref().unwrap();
    let probe = f.session.reference_save_probe_for_test().unwrap();
    let phase = probe.as_ref().map(|p| serde_json::json!({
        "phase":p.phase,"identity":p.identity,"project":p.project,"CID":p.command_id,"expected":p.expected,
        "publisher_live":p.publisher_live,"prepublication_failure":p.prepublication_failure,"plan":p.plan,
        "parent":format!("{:?}",p.parent),"projection":format!("{:?}",p.projection),"publication":format!("{:?}",p.publication)
    }));
    let (undo, redo) = f.session.history.entries_for_backup();
    let undo: Vec<_> = undo
        .into_iter()
        .map(|entry| serde_json::json!({"id":entry.id,"entry_debug":format!("{entry:?}")}))
        .collect();
    let redo: Vec<_> = redo
        .into_iter()
        .map(|entry| serde_json::json!({"id":entry.id,"entry_debug":format!("{entry:?}")}))
        .collect();
    let record = serde_json::json!({"stage":stage,"root":f.root,"project":runtime.project,
        "source_CID":request.map(|r|r.command_id),"request":request,"head":runtime.head.head,
        "source_state":runtime.state_root,"cursor":f.session.edit_cursor(),"author":f.session.state,
        "saved":runtime.selections,"physical_saved":runtime.physical_selections,
        "history_undo":undo,"history_redo":redo,"recovery_required":f.session.recovery_required(),
        "phase":phase,"injected_reads":storage.map(|s|s.injected.load(Ordering::SeqCst)),
        "write_delegates":storage.map(|s|s.writes.load(Ordering::SeqCst)),"files":inventory});
    let line = serde_json::to_string(&record).unwrap();
    println!("R3 forensic {line}");
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(f.root.parent().unwrap().join("forensic-events.jsonl"))
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

#[derive(Clone)]
struct ReadFaultFs {
    inner: FaultFs,
    fail_path: Arc<Mutex<Option<VirtualPath>>>,
    injected: Arc<AtomicU64>,
    writes: Arc<AtomicU64>,
}
impl ReadFaultFs {
    fn new(inner: FaultFs) -> Self {
        Self {
            inner,
            fail_path: Arc::new(Mutex::new(None)),
            injected: Arc::new(AtomicU64::new(0)),
            writes: Arc::new(AtomicU64::new(0)),
        }
    }
    fn arm_state_read(&self, reference: &crate::reference_format::ObjectRef) {
        *self.fail_path.lock().unwrap() =
            Some(crate::publication::resource_object_path(reference.digest).unwrap());
    }
}
impl Storage for ReadFaultFs {
    fn capabilities(
        &self,
        s: StorageScheme,
    ) -> std::result::Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(s)
    }
    fn read(
        &self,
        p: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        let mut armed = self.fail_path.lock().unwrap();
        if armed.as_ref() == Some(p) {
            *armed = None;
            self.injected.fetch_add(1, Ordering::SeqCst);
            return Err(StorageError::InjectedFailure(
                "R3 original frozen N StateRoot before real read delegate",
            ));
        }
        drop(armed);
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> std::result::Result<(), StorageError> {
        self.inner.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.flush_parent(p)
    }
}

async fn dirty_flushed(f: &mut Fixture) {
    let edit = f.request(f.a, 1).await;
    f.accept(&edit).await;
    f.session.flush_recovery().await.unwrap();
}

#[derive(Default)]
struct SaveLaneWakeCounter {
    calls: AtomicU64,
}
impl std::task::Wake for SaveLaneWakeCounter {
    fn wake(self: Arc<Self>) {
        self.calls.fetch_add(1, Ordering::SeqCst);
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.calls.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn known_failed_lost_completion_redelivers_original_failure_without_publication() {
    pollster::block_on(async {
        let mut f = fixture().await;
        dirty_flushed(&mut f).await;
        let request = source_save_request(&f);
        let expected = f.session.edit_cursor();
        evidence(&f, "known_failed_before_prepare", Some(&request), None);
        let plan = f
            .session
            .prepare_session_save(&request, expected)
            .await
            .unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        assert_eq!(
            f.session
                .reference_save_probe_for_test()
                .unwrap()
                .unwrap()
                .phase,
            "Preparing"
        );
        let wakes = Arc::new(SaveLaneWakeCounter::default());
        let waker = std::task::Waker::from(wakes.clone());
        let mut context = std::task::Context::from_waker(&waker);
        let mut waiter = Box::pin(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .wait_save_lane()
                .unwrap(),
        );
        assert!(
            std::future::Future::poll(waiter.as_mut(), &mut context).is_pending(),
            "real maintenance consumer must await the Preparing Save lane"
        );
        let source = f.session.reference.as_ref().unwrap().state_root.clone();
        let storage = ReadFaultFs::new(f.session.storage.as_inner().clone());
        storage.arm_state_read(&source);
        let completed = frozen.publish(&storage).await;
        evidence(
            &f,
            "known_failed_after_fault",
            Some(&request),
            Some(&storage),
        );
        assert_eq!(storage.injected.load(Ordering::SeqCst), 1);
        let failed = f.session.reference_save_probe_for_test().unwrap().unwrap();
        assert_eq!(failed.phase, "KnownFailed");
        assert!(failed.prepublication_failure);
        assert!(failed.plan.is_none() && !failed.publisher_live);
        assert_eq!(failed.command_id, request.command_id);
        assert_eq!(failed.expected, expected);
        assert_eq!(storage.writes.load(Ordering::SeqCst), 0);
        let author = serde_json::to_value(&f.session.state).unwrap();
        let history = f.session.history.clone();
        let head = f.session.reference.as_ref().unwrap().head.head.clone();
        drop(completed);
        assert!(
            std::future::Future::poll(waiter.as_mut(), &mut context).is_pending(),
            "KnownFailed lost completion still owns the lane until original-CID delivery is consumed"
        );
        let wakes_before_consumption = wakes.calls.load(Ordering::SeqCst);
        evidence(
            &f,
            "known_failed_after_lost_completion_before_retry",
            Some(&request),
            Some(&storage),
        );
        let recovered=f.session.prepare_session_save(&request,expected).await
            .expect("lost KnownFailed completion must allow same-CID original failure delivery, never remain Busy");
        let frozen = f.session.freeze_prepared_session_save(recovered).unwrap();
        let completed = frozen.publish(&storage).await;
        let retained = f.session.reference_save_probe_for_test().unwrap().unwrap();
        assert_eq!(retained.identity, failed.identity);
        assert_eq!(retained.command_id, failed.command_id);
        assert_eq!(retained.parent, failed.parent);
        assert_eq!(retained.projection, failed.projection);
        assert_eq!(retained.publication, failed.publication);
        let result = f.session.complete_session_save(completed);
        assert!(
            wakes.calls.load(Ordering::SeqCst) > wakes_before_consumption,
            "original waiter must receive the lane release wake"
        );
        assert!(
            matches!(
                std::future::Future::poll(waiter.as_mut(), &mut context),
                std::task::Poll::Ready(Ok(()))
            ),
            "the same actual maintenance waiter must complete after original failure consumption"
        );
        assert_ne!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(storage.injected.load(Ordering::SeqCst), 1);
        assert_eq!(storage.writes.load(Ordering::SeqCst), 0);
        assert!(f.session.reference_save_probe_for_test().unwrap().is_none());
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.reference.as_ref().unwrap().head.head, head);
        assert_eq!(f.session.edit_cursor(), expected);
        assert!(!f.session.recovery_required());
        f.assert_b_unchanged().await;
    });
}

#[test]
fn foreign_success_and_error_save_completion_do_not_poison_receiver_or_owner_lane() {
    pollster::block_on(async {
        for fail in [false, true] {
            let mut owner = fixture().await;
            dirty_flushed(&mut owner).await;
            let mut receiver = fixture().await;
            let request = source_save_request(&owner);
            let expected = owner.session.edit_cursor();
            evidence(&owner, "foreign_owner_before_prepare", Some(&request), None);
            evidence(
                &receiver,
                "foreign_receiver_before_prepare",
                Some(&request),
                None,
            );
            let plan = owner
                .session
                .prepare_session_save(&request, expected)
                .await
                .unwrap();
            let frozen = owner.session.freeze_prepared_session_save(plan).unwrap();
            let storage = ReadFaultFs::new(owner.session.storage.as_inner().clone());
            if fail {
                storage.arm_state_read(&owner.session.reference.as_ref().unwrap().state_root);
            }
            let completed = frozen.publish(&storage).await;
            evidence(
                &owner,
                "foreign_owner_after_publish",
                Some(&request),
                Some(&storage),
            );
            evidence(
                &receiver,
                "foreign_receiver_before_complete",
                Some(&request),
                Some(&storage),
            );
            let owner_before = owner
                .session
                .reference_save_probe_for_test()
                .unwrap()
                .unwrap();
            assert_eq!(
                owner_before.phase,
                if fail { "KnownFailed" } else { "Confirmed" }
            );
            let state = serde_json::to_value(&receiver.session.state).unwrap();
            let history = receiver.session.history.clone();
            let head = receiver
                .session
                .reference
                .as_ref()
                .unwrap()
                .head
                .head
                .clone();
            let cursor = receiver.session.edit_cursor();
            assert!(!receiver.session.recovery_required());
            let result = receiver.session.complete_session_save(completed);
            evidence(
                &receiver,
                "foreign_receiver_after_complete",
                Some(&request),
                Some(&storage),
            );
            evidence(
                &owner,
                "foreign_owner_after_foreign_complete",
                Some(&request),
                Some(&storage),
            );
            assert_ne!(result.command.status, ProjectCommandStatus::Applied);
            assert!(
                !receiver.session.recovery_required(),
                "foreign completion must not poison a healthy unrelated receiver (fail={fail})"
            );
            assert_eq!(
                serde_json::to_value(&receiver.session.state).unwrap(),
                state
            );
            assert_same_history(&history, &receiver.session.history);
            assert_eq!(receiver.session.reference.as_ref().unwrap().head.head, head);
            assert_eq!(receiver.session.edit_cursor(), cursor);
            assert!(
                receiver
                    .session
                    .reference_save_probe_for_test()
                    .unwrap()
                    .is_none()
            );
            let owner_after = owner
                .session
                .reference_save_probe_for_test()
                .unwrap()
                .unwrap();
            assert_eq!(owner_after.identity, owner_before.identity);
            assert_eq!(owner_after.phase, owner_before.phase);
            assert_eq!(
                serde_json::to_value(&owner_after.plan).unwrap(),
                serde_json::to_value(&owner_before.plan).unwrap()
            );
            assert_eq!(owner_after.parent, owner_before.parent);
            assert_eq!(owner_after.projection, owner_before.projection);
            assert_eq!(owner_after.publication, owner_before.publication);
            assert!(!owner.session.recovery_required());
        }
    });
}
// 真正publisher取消：不修改生产phase/阈值。
// 正式Session recovery wrapper仍负责persist/ACK；仅借内层原Reference batch观察。
macro_rules! flush_probe {
    ($prepared:expr) => {
        match &$prepared {
            crate::session_recovery::SessionPreparedRecovery::Reference(batch) => {
                batch.publication_probe_for_test().unwrap()
            }
            crate::session_recovery::SessionPreparedRecovery::Legacy(_) => {
                panic!("R3 reference publication fixture must not use legacy recovery")
            }
        }
    };
}

#[derive(Default)]
struct CheckpointGateState {
    entered: bool,
    released: bool,
    waker: Option<std::task::Waker>,
}
struct CheckpointReadGate {
    inner: FaultFs,
    path: VirtualPath,
    gate: Arc<Mutex<CheckpointGateState>>,
}
impl AsyncStorage for CheckpointReadGate {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        Box::pin(async move { self.inner.capabilities(scheme) })
    }

    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if *path == self.path {
                std::future::poll_fn(|cx| {
                    let mut gate = self.gate.lock().unwrap();
                    gate.entered = true;
                    if gate.released {
                        std::task::Poll::Ready(())
                    } else {
                        gate.waker = Some(cx.waker().clone());
                        std::task::Poll::Pending
                    }
                })
                .await;
            }
            self.inner.read(path, context)
        })
    }

    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move { self.inner.read_range(path, range, context) })
    }

    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.inner.write_atomic(path, bytes, context) })
    }

    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.inner.apply_batch_atomic(mutations, context) })
    }

    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move { self.inner.metadata(path) })
    }

    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async move { self.inner.list(directory) })
    }

    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.inner.copy(source, destination, context) })
    }

    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.inner.move_path(source, destination, context) })
    }

    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.inner.remove(path) })
    }

    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        Box::pin(async move { self.inner.flush(scheme) })
    }

    fn flush_parent_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.inner.flush_parent(path) })
    }
}

struct NoopWake;
impl std::task::Wake for NoopWake {
    fn wake(self: Arc<Self>) {}
}
#[test]
fn actual_publisher_projecting_cancel_returns_original_job_and_resumes_natural_checkpoint() {
    pollster::block_on(async {
        let mut f = fixture().await;
        let mut reached = false;
        for value in 1..=512 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
            if f.session
                .reference
                .as_ref()
                .unwrap()
                .maintenance_required()
                .unwrap()
            {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "real maintenance threshold must be reached naturally"
        );
        let prepared = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let initial = flush_probe!(prepared);
        assert!(initial.checkpoint);
        let head_before =
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
        std::fs::write(
            f.root.parent().unwrap().join("publisher-initial-probe.txt"),
            format!("{initial:#?}"),
        )
        .unwrap();
        let gate = Arc::new(Mutex::new(CheckpointGateState::default()));
        let storage = CheckpointReadGate {
            inner: f.session.storage.as_inner().clone(),
            path: crate::publication::resource_object_path(initial.source_checkpoint.digest)
                .unwrap(),
            gate: gate.clone(),
        };
        let state = serde_json::to_value(&f.session.state).unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let mut publishing = Box::pin(prepared.persist(&storage));
        let waker = std::task::Waker::from(Arc::new(NoopWake));
        let mut context = std::task::Context::from_waker(&waker);
        assert!(std::future::Future::poll(publishing.as_mut(), &mut context).is_pending());
        assert!(
            gate.lock().unwrap().entered,
            "real checkpoint CAS read must actually be polled"
        );
        let active = flush_probe!(prepared);
        assert_eq!(active.phase, "Projecting");
        assert!(active.job_leased);
        assert!(active.plan.is_none());
        assert_eq!(
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            head_before
        );
        std::fs::write(
            f.root.parent().unwrap().join("publisher-active-probe.txt"),
            format!("{active:#?}"),
        )
        .unwrap();
        evidence(&f, "publisher_real_projecting_gate", None, None);
        drop(publishing);
        let cancelled = flush_probe!(prepared);
        assert_eq!(cancelled.phase, "KnownFailed");
        assert!(!cancelled.job_leased);
        assert!(cancelled.plan.is_none());
        assert_eq!(
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            head_before
        );
        std::fs::write(
            f.root
                .parent()
                .unwrap()
                .join("publisher-cancelled-probe.txt"),
            format!("{cancelled:#?}"),
        )
        .unwrap();
        assert_eq!(cancelled.identity, initial.identity);
        assert_eq!(
            cancelled.job.as_ref().unwrap().identity,
            initial.job.as_ref().unwrap().identity
        );
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), state);
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.recovery_synced_seq, 0);
        gate.lock().unwrap().released = true;
        prepared.persist(&storage).await.unwrap();
        let confirmed = flush_probe!(prepared);
        assert_eq!(confirmed.phase, "Confirmed");
        assert_eq!(confirmed.identity, initial.identity);
        assert_eq!(f.session.ack_recovery_batch(prepared).unwrap(), cursor.seq);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), state);
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        evidence(&f, "publisher_cancel_resumed_same_checkpoint", None, None);
    });
}
// 原plan Source/Intent/Final三条真实HEAD backend委托故障。
struct HeadBoundaryFs {
    inner: FaultFs,
    attempts: AtomicU64,
    delegates: AtomicU64,
    fail_at: u64,
    after_delegate: bool,
    written: Mutex<Vec<Vec<u8>>>,
}
impl Storage for HeadBoundaryFs {
    fn capabilities(
        &self,
        s: StorageScheme,
    ) -> std::result::Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(s)
    }
    fn read(
        &self,
        p: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        bytes: &[u8],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        if p.path() != crate::publication::PROJECT_HEAD_PATH {
            return self.inner.write_atomic(p, bytes, c);
        }
        let nth = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        if nth == self.fail_at && !self.after_delegate {
            return Err(StorageError::InjectedFailure(
                "R3 original HEAD before delegate",
            ));
        }
        self.inner.write_atomic(p, bytes, c)?;
        self.delegates.fetch_add(1, Ordering::SeqCst);
        self.written.lock().unwrap().push(bytes.to_vec());
        if nth == self.fail_at && self.after_delegate {
            return Err(StorageError::InjectedFailure(
                "R3 original HEAD after delegate",
            ));
        }
        Ok(())
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> std::result::Result<(), StorageError> {
        self.inner.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.flush_parent(p)
    }
}

#[test]
fn original_flush_source_intent_and_final_ack_errors_reconcile_same_plan_and_prefix() {
    pollster::block_on(async {
        for (fail_at, after_delegate, expected_delegates) in
            [(1, false, 2), (1, true, 2), (2, true, 3)]
        {
            let mut f = fixture().await;
            let request = f.request(f.a, 1).await;
            f.accept(&request).await;
            let original_cursor = f.session.edit_cursor();
            let state = serde_json::to_value(&f.session.state).unwrap();
            let history = f.session.history.clone();
            let prepared = f
                .session
                .freeze_recovery_batch()
                .unwrap()
                .unwrap()
                .prepare()
                .unwrap();
            let storage = HeadBoundaryFs {
                inner: f.session.storage.as_inner().clone(),
                attempts: AtomicU64::new(0),
                delegates: AtomicU64::new(0),
                fail_at,
                after_delegate,
                written: Mutex::new(vec![]),
            };
            let error = prepared.persist(&storage).await.unwrap_err();
            let crate::session_recovery::RecoveryLogError::Reference(error) = error else {
                panic!("R3 publication failure must retain the Reference error variant");
            };
            assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
            let failed = flush_probe!(prepared);
            assert_eq!(failed.phase, "Unknown");
            let plan = failed.plan.as_ref().unwrap();
            let actual = std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
            let digest = BlobId::for_bytes(&actual);
            assert_eq!(
                digest,
                match (fail_at, after_delegate) {
                    (1, false) => plan.source_head().unwrap(),
                    (1, true) => plan.intent_head(),
                    _ => plan.final_head(),
                }
            );
            evidence(
                &f,
                "flush_original_unknown_boundary",
                Some(&request.command),
                None,
            );
            assert_eq!(f.session.recovery_synced_seq, 0);
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), state);
            assert_same_history(&history, &f.session.history);
            prepared.persist(&storage).await.unwrap();
            let confirmed = flush_probe!(prepared);
            assert_eq!(confirmed.phase, "Confirmed");
            assert_eq!(confirmed.identity, failed.identity);
            assert_eq!(
                serde_json::to_value(&confirmed.plan).unwrap(),
                serde_json::to_value(&failed.plan).unwrap()
            );
            assert_eq!(storage.delegates.load(Ordering::SeqCst), expected_delegates);
            if fail_at == 2 {
                let writes = storage.written.lock().unwrap();
                assert_eq!(
                    writes[1], writes[2],
                    "Final reconciliation ACKs identical final bytes"
                );
            }
            assert_eq!(
                f.session.ack_recovery_batch(prepared).unwrap(),
                original_cursor.seq
            );
            assert_eq!(f.session.edit_cursor(), original_cursor);
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), state);
            assert_same_history(&history, &f.session.history);
        }
    });
}

#[test]
fn same_project_readonly_foreign_completion_preserves_exact_owner_lane() {
    pollster::block_on(async {
        let mut owner = fixture().await;
        dirty_flushed(&mut owner).await;
        let request = source_save_request(&owner);
        let expected = owner.session.edit_cursor();
        let plan = owner
            .session
            .prepare_session_save(&request, expected)
            .await
            .unwrap();
        let frozen = owner.session.freeze_prepared_session_save(plan).unwrap();
        let storage = ReadFaultFs::new(owner.session.storage.as_inner().clone());
        let completed = frozen.publish(&storage).await;
        let original = owner
            .session
            .reference_save_probe_for_test()
            .unwrap()
            .unwrap();
        assert_eq!(original.phase, "Confirmed");
        // 原owner仍持真实writer lease；同盘observer仅正式ReadOnly打开，绝无第二writer。
        let mut observer = ProjectResourceSession::open_with_domains(
            FaultFs::new(&owner.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            observer.state.catalog.project_id,
            owner.session.state.catalog.project_id
        );
        let observer_author = serde_json::to_value(&observer.state).unwrap();
        let observer_head = observer.reference.as_ref().unwrap().head.head.clone();
        let observer_history = observer.history.clone();
        let observer_cursor = observer.edit_cursor();
        let result = observer.complete_session_save(completed);
        assert_ne!(result.command.status, ProjectCommandStatus::Applied);
        assert!(
            !observer.recovery_required(),
            "same project is insufficient: foreign lane completion must not poison readonly observer"
        );
        assert_eq!(
            serde_json::to_value(&observer.state).unwrap(),
            observer_author
        );
        assert_eq!(
            observer.reference.as_ref().unwrap().head.head,
            observer_head
        );
        assert_same_history(&observer_history, &observer.history);
        assert_eq!(observer.edit_cursor(), observer_cursor);
        let retained = owner
            .session
            .reference_save_probe_for_test()
            .unwrap()
            .unwrap();
        assert_eq!(retained.identity, original.identity);
        assert_eq!(retained.phase, original.phase);
        assert_eq!(
            serde_json::to_value(&retained.plan).unwrap(),
            serde_json::to_value(&original.plan).unwrap()
        );
        assert_eq!(retained.parent, original.parent);
        assert_eq!(retained.projection, original.projection);
        assert_eq!(retained.publication, original.publication);
        let writes = storage.writes.load(Ordering::SeqCst);
        let resume = owner
            .session
            .prepare_session_save(&request, expected)
            .await
            .unwrap();
        assert!(resume.is_reconciliation());
        let frozen = owner.session.freeze_prepared_session_save(resume).unwrap();
        let result = owner
            .session
            .complete_session_save(frozen.publish(&storage).await);
        assert_eq!(result.command.command_id, request.command_id);
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(storage.writes.load(Ordering::SeqCst), writes);
        assert!(!owner.session.recovery_required());
        assert!(
            owner
                .session
                .reference_save_probe_for_test()
                .unwrap()
                .is_none()
        );
        evidence(
            &owner,
            "same_project_observer_rejected_owner_completed_original",
            Some(&request),
            Some(&storage),
        );
    });
}
