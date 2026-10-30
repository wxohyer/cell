//! 正式Full保存后的独立N否证。使用祖先真实Fixture/FaultFs/FullAdapter，
//! 不mint验证标记，不更改生产算法；此无metrics域不声称实际Arc共享。
use super::*;
use std::sync::atomic::AtomicU64;

struct ResetFullRules {
    old_upper: u8,
    old_calls: u64,
}
impl ResetFullRules {
    fn begin() -> Self {
        let old_upper = UPPER_BEHAVIOR.with(std::cell::Cell::get);
        let old_calls = FULL_APPLY_CALLS.with(std::cell::Cell::get);
        UPPER_BEHAVIOR.with(|v| v.set(0));
        FULL_APPLY_CALLS.with(|v| v.set(0));
        Self {
            old_upper,
            old_calls,
        }
    }
}
impl Drop for ResetFullRules {
    fn drop(&mut self) {
        UPPER_BEHAVIOR.with(|v| v.set(self.old_upper));
        FULL_APPLY_CALLS.with(|v| v.set(self.old_calls));
    }
}
#[derive(Clone)]
struct NDiffFaultFs {
    inner: FaultFs,
    n_state: VirtualPath,
    diff: VirtualPath,
    mode: u8,
    armed: Arc<AtomicBool>,
    fired: Arc<AtomicBool>,
    mutated: Arc<AtomicBool>,
    calls_at_n: Arc<AtomicU64>,
}
impl NDiffFaultFs {
    fn observe(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        if p == &self.n_state && !self.armed.load(Ordering::SeqCst) {
            let calls = FULL_APPLY_CALLS.with(std::cell::Cell::get);
            // 本fixture无metrics/retained-cause opt-in，原资格保守fallback：
            // current M四条 + 独立after proof_state四条均须完整成功，N才开始。
            assert_eq!(
                calls, 8,
                "the exact independent N root is read only after both original M passes completed"
            );
            self.calls_at_n.store(calls, Ordering::SeqCst);
            self.armed.store(true, Ordering::SeqCst);
            if self.mode == 3 {
                UPPER_BEHAVIOR.with(|v| v.set(4));
            }
        }
        if self.armed.load(Ordering::SeqCst)
            && p == &self.diff
            && !self.fired.swap(true, Ordering::SeqCst)
        {
            assert_eq!(
                FULL_APPLY_CALLS.with(std::cell::Cell::get),
                8,
                "the first N Diff is freshly inspected before N's first reducer; M success is insufficient"
            );
            match self.mode {
                0 | 3 => {}
                1 => {
                    self.mutated.store(true, Ordering::SeqCst);
                    self.inner.fs.remove(p)?;
                }
                2 => {
                    let context = OperationContext::default();
                    let mut bytes = self.inner.fs.read(p, &context)?;
                    assert!(!bytes.is_empty());
                    bytes[0] ^= 1;
                    self.mutated.store(true, Ordering::SeqCst);
                    self.inner.fs.write_atomic(p, &bytes, &context)?;
                }
                _ => unreachable!("closed N fault mode"),
            }
        }
        Ok(())
    }
}
impl Storage for NDiffFaultFs {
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
        self.observe(p)?;
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.observe(p)?;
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

struct RestoreDiff {
    fs: Arc<DesktopFsStorage>,
    path: VirtualPath,
    bytes: Vec<u8>,
    mutated: Arc<AtomicBool>,
}
impl RestoreDiff {
    fn restore(&self) {
        if self.mutated.swap(false, Ordering::SeqCst) {
            self.fs
                .write_atomic(&self.path, &self.bytes, &OperationContext::default())
                .unwrap();
        }
    }
}
impl Drop for RestoreDiff {
    fn drop(&mut self) {
        self.restore();
    }
}

async fn run_n_case(mode: u8) {
    UPPER_BEHAVIOR.with(|v| assert_eq!(v.get(), 0, "fixture begins under original current rules"));
    let mut f = full_fixture().await;
    for value in 1..=4 {
        let q = full_request(&f, value).await;
        f.accept(&q).await;
    }
    fixture_save(&mut f, ProjectSessionSaveHistory::Preserve).await;
    let expected_ids = identities(&f.session);
    let expected_history = f.session.history_state();
    let runtime = f.session.reference.as_ref().unwrap();
    let cp: refs::Checkpoint = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &runtime.head.head.root_view.checkpoint,
        runtime.project,
        refs::Role::Checkpoint,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let frame: refs::WalFrame = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        cp.save_proof.as_ref().unwrap(),
        runtime.project,
        refs::Role::WalFrame,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let proof = frame.save.as_ref().unwrap();
    assert_eq!(cp.state, frame.state);
    assert_ne!(
        cp.state, proof.frozen_state,
        "the exact N root differs from after M"
    );
    assert!(proof.tail.is_empty());
    let (undo, redo) = f.session.history.entries_for_backup();
    assert_eq!((undo.len(), redo.len()), (4, 0));
    let mut target = None;
    for i in 0..undo.len() {
        let change = undo.get(i).unwrap();
        let refs::Effect::DomainFull {
            source,
            forward_diff,
            ..
        } = &change.reference_entry().unwrap().effect
        else {
            panic!("all four formal accepted effects must be Full");
        };
        assert_ne!(
            source.source, proof.frozen_state,
            "N arm is not any earlier Full action's source read inside M"
        );
        if target.is_none() {
            target = Some(forward_diff.clone());
        }
    }
    let n_state = crate::publication::resource_object_path(proof.frozen_state.digest).unwrap();
    let diff = crate::publication::resource_object_path(target.unwrap().digest).unwrap();
    let original = f
        .session
        .storage
        .read(&diff, &OperationContext::default())
        .unwrap();
    let files = full_tree_hashes(&f.root);
    let fs = NDiffFaultFs {
        inner: FaultFs::new(&f.root),
        n_state,
        diff: diff.clone(),
        mode,
        armed: Arc::new(AtomicBool::new(false)),
        fired: Arc::new(AtomicBool::new(false)),
        mutated: Arc::new(AtomicBool::new(false)),
        calls_at_n: Arc::new(AtomicU64::new(0)),
    };
    let restore = RestoreDiff {
        fs: fs.inner.fs.clone(),
        path: diff,
        bytes: original,
        mutated: fs.mutated.clone(),
    };
    let _rules = ResetFullRules::begin();
    let opened = ProjectResourceSession::open_with_domains(
        fs.clone(),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(FullAdapter)],
        None,
    )
    .await;
    assert!(
        fs.armed.load(Ordering::SeqCst),
        "actual independent N StateRoot must be reached"
    );
    assert_eq!(
        fs.calls_at_n.load(Ordering::SeqCst),
        8,
        "both M four-entry passes must complete before N"
    );
    assert!(
        fs.fired.load(Ordering::SeqCst),
        "N must freshly inspect the real target Diff even with a Some(M) data source"
    );
    if mode == 0 {
        let opened = opened.unwrap();
        assert_eq!(
            FULL_APPLY_CALLS.with(std::cell::Cell::get),
            12,
            "M4 + original after fallback4 + independent N4: no reducer disappears"
        );
        assert_eq!(identities(&opened), expected_ids);
        assert_eq!(opened.history_state(), expected_history);
    } else {
        let error = opened
            .err()
            .expect("independent N must reject despite M success and matching data");
        assert_eq!(
            FULL_APPLY_CALLS.with(std::cell::Cell::get),
            8,
            "injected N failure occurs before its first original reducer, after full M success"
        );
        if mode == 3 {
            let ProjectResourceSessionError::Command(command) = &error else {
                panic!("current N rule must fail through the original Command error: {error:?}");
            };
            assert!(
                command
                    .message
                    .contains("generic persistent action rejected"),
                "{error:?}"
            );
        }
    }
    restore.restore();
    assert_eq!(
        full_tree_hashes(&f.root),
        files,
        "ReadOnly never repairs/writes the project; only explicit fault bytes are restored"
    );
}
#[test]
fn n_full_data_source_preserves_all_twelve_original_calls_and_exact_history() {
    pollster::block_on(run_n_case(0));
}
#[test]
fn n_full_fresh_diff_missing_after_m_success_is_rejected() {
    pollster::block_on(run_n_case(1));
}
#[test]
fn n_full_fresh_diff_corrupt_after_m_success_is_rejected() {
    pollster::block_on(run_n_case(2));
}
#[test]
fn n_full_current_rule_revoked_after_m_success_is_rejected() {
    pollster::block_on(run_n_case(3));
}
