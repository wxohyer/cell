//! R3-A2受控backend adapter持真实ProjectWriteLease；非OS takeover/Native worker sticky门。
//! 全部计划来自正式Session，失败现场在首次产品断言前持久保留。
use super::*;
use crate::session_recovery::{RecoveryLogError, SessionPreparedRecovery};
use std::sync::atomic::AtomicU64;

struct ActualLeaseOwner {
    project: db::ProjectId,
    lease: Mutex<Option<ProjectWriteLease>>,
}
impl ProjectExclusiveBackendWriter for ActualLeaseOwner {
    fn project(&self) -> db::ProjectId {
        self.project
    }
    fn check_exclusive(&self) -> std::result::Result<(), ProjectCommandError> {
        let mut held = self.lease.lock().unwrap();
        let lease = held.as_mut().ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "controlled backend actual ProjectWriteLease was released",
            )
        })?;
        if lease.record().project_id != self.project {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "actual lease project differs",
            ));
        }
        lease
            .heartbeat()
            .map_err(|e| ProjectCommandError::new(ProjectErrorCode::OperationFailed, e.to_string()))
    }
}
impl ActualLeaseOwner {
    fn revoke(&self) -> PathBuf {
        let lease = self
            .lease
            .lock()
            .unwrap()
            .take()
            .expect("actual lease still owned before controlled revoke");
        let path = lease.path().to_owned();
        drop(lease); // 真正释放租约并删除其owning record，绝不设置bool模拟锁。
        assert!(
            !path.exists(),
            "actual lease owning record must be removed by real Drop"
        );
        path
    }
}
async fn fence_fixture() -> (Fixture, Arc<ActualLeaseOwner>) {
    let artifact = std::path::Path::new(
        "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3a2-fence-budget/tests",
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
    let lease = ProjectWriteLease::acquire(workspace.layout(), project).unwrap();
    let owner = Arc::new(ActualLeaseOwner {
        project,
        lease: Mutex::new(Some(lease)),
    });
    owner.check_exclusive().unwrap();
    assert!(
        ProjectWriteLease::acquire(workspace.layout(), project).is_err(),
        "healthy owner must hold a real exclusive lease"
    );
    let guard = ProjectReferenceWriterGuard::backend(owner.clone());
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
    let fixture = Fixture {
        _temp: temp,
        root,
        session,
        principal,
        a,
        b,
        original_b,
    };
    (fixture, owner)
}

struct FenceFs {
    inner: FaultFs,
    attempts: AtomicU64,
    delegates: AtomicU64,
    fail_at: u64,
    after_delegate: bool,
    written: Mutex<Vec<Vec<u8>>>,
}
impl Storage for FenceFs {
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

macro_rules! fence_probe {
    ($prepared:expr) => {
        match &$prepared {
            SessionPreparedRecovery::Reference(batch) => {
                batch.publication_probe_for_test().unwrap()
            }
            SessionPreparedRecovery::Legacy(_) => {
                panic!("A2 must use original Reference publication")
            }
        }
    };
}
fn original_reference_error(error: RecoveryLogError) -> ProjectCommandError {
    match error {
        RecoveryLogError::Reference(error) => error,
        other => panic!("original Reference error required: {other:?}"),
    }
}
fn materials(
    f: &Fixture,
    stage: &str,
    request: &ProjectSessionEditRequest,
    storage: &FenceFs,
    probe: impl std::fmt::Debug,
) {
    fn read_tree(
        root: &std::path::Path,
        dir: &std::path::Path,
        out: &mut BTreeMap<PathBuf, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                read_tree(root, &entry.path(), out)
            } else {
                out.insert(
                    entry.path().strip_prefix(root).unwrap().to_owned(),
                    std::fs::read(entry.path()).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    read_tree(&f.root, &f.root, &mut files);
    let destination = f.root.parent().unwrap().join("forensics").join(stage);
    std::fs::create_dir_all(&destination).unwrap();
    let mut manifest = vec![];
    for (path, bytes) in files {
        let target = destination.join("project").join(&path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, &bytes).unwrap();
        manifest.push(serde_json::json!({"path":path,"length":bytes.len(),"digest":BlobId::for_bytes(&bytes)}));
    }
    let runtime = f.session.reference.as_ref().unwrap();
    let (undo, redo) = f.session.history.entries_for_backup();
    let undo: Vec<_> = undo.into_iter().map(|e| format!("{e:?}")).collect();
    let redo: Vec<_> = redo.into_iter().map(|e| format!("{e:?}")).collect();
    let receipt = serde_json::json!({"scope":"controlled backend actual lease; not OS takeover/native worker sticky", "stage":stage,"root":f.root,"project":runtime.project,"source_CID":request.command.command_id,"request":request,"probe":format!("{probe:#?}"),"head":runtime.head.head,"state_root":runtime.state_root,"author":f.session.state,"saved":runtime.selections,"physical_saved":runtime.physical_selections,"history_undo":undo,"history_redo":redo,"cursor":f.session.edit_cursor(),"pending_refs":runtime.pending.refs.values().collect::<Vec<_>>(),"pending_count":runtime.pending_count,"pending_bytes":runtime.pending_bytes,"head_attempts":storage.attempts.load(Ordering::SeqCst),"head_successful_delegates":storage.delegates.load(Ordering::SeqCst),"head_written_bytes":storage.written.lock().unwrap().clone(),"files":manifest});
    std::fs::write(
        destination.join("receipt.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
    println!("A2 forensic {}", serde_json::to_string(&receipt).unwrap());
}
#[test]
fn unknown_original_plan_preserves_recovery_required_after_actual_lease_release() {
    pollster::block_on(async {
        let (mut f, owner) = fence_fixture().await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        let prepared = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let storage = FenceFs {
            inner: f.session.storage.as_inner().clone(),
            attempts: AtomicU64::new(0),
            delegates: AtomicU64::new(0),
            fail_at: 1,
            after_delegate: true,
            written: Mutex::new(vec![]),
        };
        let initial = fence_probe!(prepared);
        materials(
            &f,
            "healthy-before-publication",
            &request,
            &storage,
            &initial,
        );
        let error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
        assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
        let unknown = fence_probe!(prepared);
        assert_eq!(unknown.phase, "Unknown");
        assert!(unknown.plan.is_some());
        materials(
            &f,
            "original-unknown-before-lease-release",
            &request,
            &storage,
            &unknown,
        );
        owner.revoke();
        assert!(owner.check_exclusive().is_err());
        let author = serde_json::to_value(&f.session.state).unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let head = f.session.reference.as_ref().unwrap().head.head.clone();
        let writes = storage.delegates.load(Ordering::SeqCst);
        let attempts = storage.attempts.load(Ordering::SeqCst);
        let persist_error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
        // 两个正式consumer入口均执行后再断言，first-red也保留两条实际错误。
        let snapshot = f.session.freeze_recovery_batch().unwrap().unwrap();
        let prepare_error = match snapshot.prepare() {
            Err(error) => original_reference_error(error),
            Ok(_) => panic!("revoked real lease cannot prepare publication"),
        };
        let retained = fence_probe!(prepared);
        materials(
            &f,
            "revoked-after-original-persist-and-prepare",
            &request,
            &storage,
            &retained,
        );
        std::fs::write(
            f.root.parent().unwrap().join("consumer-errors.txt"),
            format!("persist={persist_error:?}\nprepare={prepare_error:?}\n"),
        )
        .unwrap();
        println!(
            "A2 original Unknown revoked lease: persist={persist_error:?}; prepare={prepare_error:?}"
        );
        assert_eq!(retained.phase, "Unknown");
        assert_eq!(retained.identity, unknown.identity);
        assert_eq!(
            serde_json::to_value(&retained.plan).unwrap(),
            serde_json::to_value(&unknown.plan).unwrap()
        );
        assert_eq!(format!("{:?}", retained.job), format!("{:?}", unknown.job));
        assert_eq!(retained.quota, unknown.quota);
        assert_eq!(storage.delegates.load(Ordering::SeqCst), writes);
        assert_eq!(storage.attempts.load(Ordering::SeqCst), attempts);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.reference.as_ref().unwrap().head.head, head);
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(
            persist_error.code,
            ProjectErrorCode::RecoveryRequired,
            "original Unknown must remain uncertain when its real lease disappears"
        );
        assert_eq!(
            prepare_error.code,
            ProjectErrorCode::RecoveryRequired,
            "formal reprepare must not report known failure for original Unknown"
        );
    });
}
// 仅真实query/reconcile，lease持续健康，不使用early fence错误消耗次数。
struct QueryFs {
    inner: FenceFs,
    head_reads: AtomicU64,
}
impl Storage for QueryFs {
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
        if p.path() == crate::publication::PROJECT_HEAD_PATH {
            self.head_reads.fetch_add(1, Ordering::SeqCst);
        }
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
        self.inner.write_atomic(p, b, c)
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

fn query_storage(inner: FaultFs) -> QueryFs {
    QueryFs {
        inner: FenceFs {
            inner,
            attempts: AtomicU64::new(0),
            delegates: AtomicU64::new(0),
            fail_at: 1,
            after_delegate: true,
            written: Mutex::new(vec![]),
        },
        head_reads: AtomicU64::new(0),
    }
}
#[test]
fn original_unknown_plan_rejects_formal_foreign_head_then_recovers_same_intent_and_cold_state() {
    pollster::block_on(async {
        let (mut f, owner) = fence_fixture().await;
        let (donor, _donor_owner) = fence_fixture().await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        let prepared = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let storage = query_storage(f.session.storage.as_inner().clone());
        let error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
        assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
        let original = fence_probe!(prepared);
        let plan = original.plan.as_ref().unwrap();
        let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        let original_intent = std::fs::read(&head_path).unwrap();
        let foreign =
            std::fs::read(donor.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
        let digest = BlobId::for_bytes(&foreign);
        assert_ne!(Some(digest), plan.source_head());
        assert_ne!(digest, plan.intent_head());
        assert_ne!(digest, plan.final_head());
        let author = serde_json::to_value(&f.session.state).unwrap();
        let saved =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap();
        let physical_saved =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().physical_selections)
                .unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        materials(
            &f,
            "foreign-before-external-head",
            &request,
            &storage.inner,
            &original,
        );
        std::fs::write(&head_path, &foreign).unwrap();
        let writes = storage.inner.attempts.load(Ordering::SeqCst);
        let reads = storage.head_reads.load(Ordering::SeqCst);
        let error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
        let retained = fence_probe!(prepared);
        materials(
            &f,
            "foreign-rejected-without-overwrite",
            &request,
            &storage.inner,
            &retained,
        );
        assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
        assert!(error.message.contains("foreign HEAD"));
        assert!(storage.head_reads.load(Ordering::SeqCst) > reads);
        assert_eq!(std::fs::read(&head_path).unwrap(), foreign);
        assert_eq!(storage.inner.attempts.load(Ordering::SeqCst), writes);
        assert_eq!(retained.phase, "Unknown");
        assert_eq!(retained.identity, original.identity);
        assert_eq!(
            serde_json::to_value(&retained.plan).unwrap(),
            serde_json::to_value(&original.plan).unwrap()
        );
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap(),
            saved
        );
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().physical_selections)
                .unwrap(),
            physical_saved
        );
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        owner.check_exclusive().unwrap();
        std::fs::write(&head_path, &original_intent).unwrap();
        prepared.persist(&storage).await.unwrap();
        let confirmed = fence_probe!(prepared);
        assert_eq!(confirmed.identity, original.identity);
        assert_eq!(
            serde_json::to_value(&confirmed.plan).unwrap(),
            serde_json::to_value(&original.plan).unwrap()
        );
        f.session.ack_recovery_batch(prepared).unwrap();
        let reopened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(reopened.edit_cursor(), cursor);
        assert_eq!(
            serde_json::to_value(&reopened.state.catalog).unwrap(),
            serde_json::to_value(&f.session.state.catalog).unwrap()
        );
        for asset in [f.a, f.b] {
            let actual = reopened
                .read_domain_document(&f.principal, asset)
                .await
                .unwrap();
            let expected = f.author(asset).await;
            assert_eq!(
                actual.bytes.materialize(MAX as usize).unwrap(),
                expected.bytes.materialize(MAX as usize).unwrap()
            );
            assert_eq!(actual.revision, expected.revision);
            assert_eq!(actual.dirty, expected.dirty);
        }
        let (undo, redo) = f.session.history.entries_for_backup();
        let (cold_undo, cold_redo) = reopened.history.entries_for_backup();
        assert_eq!(
            undo.into_iter().map(|e| e.id).collect::<Vec<_>>(),
            cold_undo.into_iter().map(|e| e.id).collect::<Vec<_>>()
        );
        assert_eq!(
            redo.into_iter().map(|e| e.id).collect::<Vec<_>>(),
            cold_redo.into_iter().map(|e| e.id).collect::<Vec<_>>()
        );
        materials(
            &f,
            "foreign-restored-original-plan-confirmed-cold",
            &request,
            &storage.inner,
            &confirmed,
        );
    });
}

#[test]
fn original_unknown_query_budget_exhaustion_keeps_same_job_plan_and_accepted_roots() {
    pollster::block_on(async {
        let (mut f, owner) = fence_fixture().await;
        let (donor, _donor_owner) = fence_fixture().await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        let prepared = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let storage = query_storage(f.session.storage.as_inner().clone());
        assert_eq!(
            original_reference_error(prepared.persist(&storage).await.unwrap_err()).code,
            ProjectErrorCode::RecoveryRequired
        );
        let original = fence_probe!(prepared);
        let original_job = original.job.as_ref().unwrap();
        // fund_reconcile只能从同job parent向原publication补额；真实每次reconcile先收4MiB IO。
        let total_io = original_job
            .parent
            .unwrap()
            .logical_io
            .checked_add(original_job.publication.unwrap().logical_io)
            .unwrap();
        let maximum = total_io / (4 * crate::reference_format::CONTROL_BYTES) + 2;
        let foreign =
            std::fs::read(donor.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
        let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        std::fs::write(&head_path, &foreign).unwrap();
        let author = serde_json::to_value(&f.session.state).unwrap();
        let saved =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap();
        let physical_saved =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().physical_selections)
                .unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let writes = storage.inner.attempts.load(Ordering::SeqCst);
        let axes = |p: crate::reference_format::BudgetAllowance,
                    q: crate::reference_format::BudgetAllowance| {
            [
                p.visits + q.visits,
                p.logical_io + q.logical_io,
                p.work + q.work,
                p.stage + q.stage,
                p.resident + q.resident,
            ]
        };
        let mut previous_axes = axes(
            original_job.parent.unwrap(),
            original_job.publication.unwrap(),
        );
        let mut last_io = total_io;
        let mut exhausted = false;
        materials(
            &f,
            "query-before-repeated-real-reconcile",
            &request,
            &storage.inner,
            &original,
        );
        for attempt in 1..=maximum {
            owner.check_exclusive().unwrap();
            let reads = storage.head_reads.load(Ordering::SeqCst);
            let error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
            let current = fence_probe!(prepared);
            let job = current.job.as_ref().unwrap();
            let remaining = job.parent.unwrap().logical_io + job.publication.unwrap().logical_io;
            let attempts_root = f.root.parent().unwrap().join("query-attempts");
            std::fs::create_dir_all(&attempts_root).unwrap();
            std::fs::write(attempts_root.join(format!("{attempt:05}.json")),serde_json::to_vec_pretty(&serde_json::json!({"attempt":attempt,"maximum":maximum,"initial_io":total_io,"remaining_io":remaining,"head_reads":storage.head_reads.load(Ordering::SeqCst),"head_attempts":storage.inner.attempts.load(Ordering::SeqCst),"head_delegates":storage.inner.delegates.load(Ordering::SeqCst),"error_code":format!("{:?}",error.code),"error_message":error.message,"probe":format!("{current:#?}")})).unwrap()).unwrap();
            let current_axes = axes(job.parent.unwrap(), job.publication.unwrap());
            assert!(
                current_axes
                    .iter()
                    .zip(previous_axes)
                    .all(|(now, old)| *now <= old),
                "original owner+phase axes cannot revive"
            );
            previous_axes = current_axes;
            assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
            assert_eq!(current.phase, "Unknown");
            assert_eq!(current.identity, original.identity);
            assert_eq!(
                serde_json::to_value(&current.plan).unwrap(),
                serde_json::to_value(&original.plan).unwrap()
            );
            assert!(remaining <= last_io);
            last_io = remaining;
            assert_eq!(storage.inner.attempts.load(Ordering::SeqCst), writes);
            assert_eq!(std::fs::read(&head_path).unwrap(), foreign);
            println!(
                "A2 original query attempt={attempt}/{maximum} remaining_io={remaining} reads={} error={error:?}",
                storage.head_reads.load(Ordering::SeqCst)
            );
            if error.message.contains("job phase escrow unavailable") {
                assert_eq!(
                    storage.head_reads.load(Ordering::SeqCst),
                    reads,
                    "fund failure happens before any new real query IO"
                );
                materials(
                    &f,
                    "query-original-owner-exhausted",
                    &request,
                    &storage.inner,
                    &current,
                );
                exhausted = true;
                break;
            }
            assert!(error.message.contains("foreign HEAD"));
            assert!(
                storage.head_reads.load(Ordering::SeqCst) > reads,
                "each successful funding must reach actual reconciliation HEAD read"
            );
        }
        assert!(
            exhausted,
            "finite original IO allowance must exhaust without refresh"
        );
        let exhausted_probe = fence_probe!(prepared);
        let reads = storage.head_reads.load(Ordering::SeqCst);
        let error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
        assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
        assert!(error.message.contains("job phase escrow unavailable"));
        assert_eq!(storage.head_reads.load(Ordering::SeqCst), reads);
        let after = fence_probe!(prepared);
        assert_eq!(
            format!("{:?}", after.job),
            format!("{:?}", exhausted_probe.job)
        );
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap(),
            saved
        );
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().physical_selections)
                .unwrap(),
            physical_saved
        );
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.recovery_synced_seq, 0);
        owner.check_exclusive().unwrap();
        materials(
            &f,
            "query-after-exhausted-retry-no-new-owner",
            &request,
            &storage.inner,
            &after,
        );
    });
}

#[test]
fn initial_pending_actual_lease_release_stays_known_failed_without_publication_plan() {
    pollster::block_on(async {
        let (mut f, owner) = fence_fixture().await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        let prepared = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let storage = query_storage(f.session.storage.as_inner().clone());
        let initial = fence_probe!(prepared);
        assert_eq!(initial.phase, "Pending");
        assert!(initial.plan.is_none());
        materials(
            &f,
            "pending-healthy-before-actual-lease-release",
            &request,
            &storage.inner,
            &initial,
        );
        owner.revoke();
        assert!(owner.check_exclusive().is_err());
        let author = serde_json::to_value(&f.session.state).unwrap();
        let saved =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap();
        let physical_saved =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().physical_selections)
                .unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let head = f.session.reference.as_ref().unwrap().head.head.clone();
        let disk_head = std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
        let persist_error = original_reference_error(prepared.persist(&storage).await.unwrap_err());
        let snapshot = f.session.freeze_recovery_batch().unwrap().unwrap();
        let prepare_error = match snapshot.prepare() {
            Err(error) => original_reference_error(error),
            Ok(_) => panic!("no real lease remains for a new Pending publication"),
        };
        let after = fence_probe!(prepared);
        materials(
            &f,
            "pending-lease-released-consumers-remain-known",
            &request,
            &storage.inner,
            &after,
        );
        std::fs::write(
            f.root.parent().unwrap().join("pending-consumer-errors.txt"),
            format!("persist={persist_error:?}\nprepare={prepare_error:?}\n"),
        )
        .unwrap();
        assert_eq!(persist_error.code, ProjectErrorCode::OperationFailed);
        assert_eq!(prepare_error.code, ProjectErrorCode::OperationFailed);
        assert_eq!(after.phase, "Pending");
        assert!(after.plan.is_none());
        assert_eq!(after.identity, initial.identity);
        assert_eq!(format!("{:?}", after.job), format!("{:?}", initial.job));
        assert_eq!(after.quota, initial.quota);
        assert_eq!(storage.inner.attempts.load(Ordering::SeqCst), 0);
        assert_eq!(storage.inner.delegates.load(Ordering::SeqCst), 0);
        assert_eq!(storage.head_reads.load(Ordering::SeqCst), 0);
        assert_eq!(
            std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
            disk_head
        );
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap(),
            saved
        );
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().physical_selections)
                .unwrap(),
            physical_saved
        );
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.reference.as_ref().unwrap().head.head, head);
        assert_eq!(f.session.recovery_synced_seq, 0);
    });
}
