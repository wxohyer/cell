//! 复用父模块严格ScalarFixture/FaultFs，经真实Project Session和真实文件CAS。
//! cfg探针仅决定故障注入时刻，不生成作者/原因/权限证明。
use super::*;
use crate::reference_format as refs;

fn identities<S: AsyncStorage, G: cell_id::IdGenerator + Clone>(
    session: &ProjectResourceSession<S, G>,
) -> Vec<(db::ChangeSetId, refs::ObjectRef)> {
    session
        .history
        .iter_undo()
        .chain(session.history.iter_redo())
        .map(|change| {
            (
                change.id,
                change.reference_entry().unwrap().reference.clone(),
            )
        })
        .collect()
}

async fn four_wal_fixture(claims: bool) -> Fixture {
    let mut f = Fixture::new().await;
    for next in 1..=4 {
        let mut request = f.request(f.a, next).await;
        if claims {
            request.command.principal = request.command.principal.with_claim("qa", "non-simple");
        }
        f.accept(&request).await;
    }
    f.session.flush_recovery().await.unwrap();
    assert_eq!(
        f.session
            .reference
            .as_ref()
            .unwrap()
            .head
            .head
            .root_view
            .last_sequence,
        4
    );
    f
}

fn request_of_first_entry(f: &Fixture) -> refs::ObjectRef {
    f.session
        .history
        .iter_undo()
        .find_map(|change| match change.operations() {
            [ProjectResourceOperation::ApplyDomainDelta { asset, before, .. }]
                if *asset == f.a && before.revision == 0 =>
            {
                Some(change.reference_entry().unwrap().request.clone())
            }
            _ => None,
        })
        .expect("actual first accepted domain entry")
}

#[test]
fn cold_reuse_same_job_preserves_ids_and_runs_each_new_leaf_reducer() {
    pollster::block_on(async {
        let f = four_wal_fixture(false).await;
        let expected_ids = identities(&f.session);
        let expected_history = f.session.history_state();
        let expected_cursor = f.session.edit_cursor();
        let objects_before = full_tree_hashes(&f.root.join(".cell/objects"));
        refs::reset_cold_reuse_probe();
        let before_calls = reducer_invocations();
        let opened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        let probe = refs::cold_reuse_probe();
        assert!(
            probe.0 > 0 && probe.1 > 0 && probe.2 > 0,
            "actual Entry/root reuse must be reached: {probe:?}"
        );
        assert_eq!(
            reducer_invocations() - before_calls,
            4,
            "all four newly encountered immutable leaves must run the actual reducer once; old prefix causes are reused"
        );
        assert_eq!(identities(&opened), expected_ids);
        assert_eq!(opened.history_state(), expected_history);
        assert_eq!(opened.edit_cursor(), expected_cursor);
        assert_eq!(
            Body::checked(
                opened
                    .read_domain_document(&f.principal, f.a)
                    .await
                    .unwrap()
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
            )
            .unwrap()
            .value,
            4
        );
        assert_eq!(
            full_tree_hashes(&f.root.join(".cell/objects")),
            objects_before
        );
        println!(
            "cold_reuse_positive attempts={} entries={} roots={} new_reducer_calls=4",
            probe.0, probe.1, probe.2
        );
    });
}

/// 对一个已验证旧Entry的精确Request注入故障；只在同job后续reuse尝试后触发。
/// Noop模式用于独立正对照，任何其它读写都委派原真实FaultFs。
#[derive(Clone)]
struct ReuseFaultFs {
    inner: FaultFs,
    target: VirtualPath,
    mode: u8,
    fired: Arc<AtomicBool>,
    reject_validator: Arc<AtomicBool>,
}
impl ReuseFaultFs {
    fn observe(&self, path: &VirtualPath) -> std::result::Result<(), StorageError> {
        if self.mode == 0
            || path != &self.target
            || refs::cold_reuse_probe().0 == 0
            || self.fired.swap(true, Ordering::SeqCst)
        {
            return Ok(());
        }
        match self.mode {
            1 => self.inner.fs.remove(path),
            2 => {
                let context = OperationContext::default();
                let mut bytes = self.inner.fs.read(path, &context)?;
                assert!(!bytes.is_empty());
                bytes[0] ^= 1;
                self.inner.fs.write_atomic(path, &bytes, &context)
            }
            3 => {
                self.reject_validator.store(true, Ordering::SeqCst);
                Ok(())
            }
            _ => unreachable!("closed test fault mode"),
        }
    }
}
impl Storage for ReuseFaultFs {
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

async fn assert_fresh_cas_failure(mode: u8) {
    let f = four_wal_fixture(false).await;
    let request = request_of_first_entry(&f);
    let target = crate::publication::resource_object_path(request.digest).unwrap();
    let original = f
        .session
        .storage
        .read(&target, &OperationContext::default())
        .unwrap();
    let before_objects = full_tree_hashes(&f.root.join(".cell/objects"));
    let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
    let head_before = std::fs::read(&head_path).unwrap();
    let fs = ReuseFaultFs {
        inner: FaultFs::new(&f.root),
        target: target.clone(),
        mode,
        fired: Arc::new(AtomicBool::new(false)),
        reject_validator: Arc::new(AtomicBool::new(false)),
    };
    refs::reset_cold_reuse_probe();
    let opened = ProjectResourceSession::open_with_domains(
        fs.clone(),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(Adapter)],
        None,
    )
    .await;
    assert!(
        fs.fired.load(Ordering::SeqCst),
        "fault must be injected only after an actual later-state reusable cause lookup"
    );
    assert!(refs::cold_reuse_probe().0 > 0);
    assert!(
        opened.is_err(),
        "previously decoded/cached cause cannot excuse missing/corrupt current CAS"
    );
    assert_eq!(
        std::fs::read(&head_path).unwrap(),
        head_before,
        "readonly rejection must not repair HEAD or trim history"
    );
    fs.inner
        .fs
        .write_atomic(&target, &original, &OperationContext::default())
        .unwrap();
    assert_eq!(
        full_tree_hashes(&f.root.join(".cell/objects")),
        before_objects,
        "only the deliberately injected object changed; reader wrote no repair/history bytes"
    );
    println!(
        "cold_reuse_fresh_cas mode={mode} attempted={} rejected=true",
        refs::cold_reuse_probe().0
    );
}
#[test]
fn cold_reuse_missing_material_after_prior_validation_is_rejected() {
    pollster::block_on(assert_fresh_cas_failure(1));
}
#[test]
fn cold_reuse_same_length_corruption_after_prior_validation_is_rejected() {
    pollster::block_on(assert_fresh_cas_failure(2));
}

struct LiveValidationAdapter(Arc<AtomicBool>);
impl ProjectDomainAdapter for LiveValidationAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        Adapter.supports(k)
    }
    fn create_document(&self, a: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.create_document(a)
    }
    fn validate_document(&self, b: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Adapter.validate_document(b)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Adapter.persistence_descriptor()
    }
    fn working_state_schema(&self) -> Option<&str> {
        Adapter.working_state_schema()
    }
    fn canonical_image_bytes(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.canonical_image_bytes(a, b)
    }
    fn open_working_state(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        Adapter.open_working_state(a, b)
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        Adapter.apply_action(owner, bytes, revision, request)
    }
    fn validate_persisted_delta(
        &self,
        a: AssetId,
        s: &str,
        v: &serde_json::Value,
    ) -> std::result::Result<&'static [&'static str], ProjectCommandError> {
        Adapter.validate_persisted_delta(a, s, v)
    }
    fn validate_persistent_action(
        &self,
        _a: AssetId,
        _s: &dyn ProjectDomainWorkingState,
        _r: u64,
        _q: &SemanticActionRequest,
    ) -> std::result::Result<(), ProjectCommandError> {
        if self.0.load(Ordering::SeqCst) {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "current validator revoked after prior was verified",
            ))
        } else {
            Ok(())
        }
    }
}
#[test]
fn cold_reuse_rechecks_current_validator_after_valid_material_reads() {
    pollster::block_on(async {
        let f = four_wal_fixture(false).await;
        let request = request_of_first_entry(&f);
        let target = crate::publication::resource_object_path(request.digest).unwrap();
        let objects_before = full_tree_hashes(&f.root.join(".cell/objects"));
        let fs = ReuseFaultFs {
            inner: FaultFs::new(&f.root),
            target,
            mode: 3,
            fired: Arc::new(AtomicBool::new(false)),
            reject_validator: Arc::new(AtomicBool::new(false)),
        };
        refs::reset_cold_reuse_probe();
        let result = ProjectResourceSession::open_with_domains(
            fs.clone(),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(LiveValidationAdapter(fs.reject_validator.clone()))],
            None,
        )
        .await;
        assert!(fs.fired.load(Ordering::SeqCst));
        assert!(
            result.is_err(),
            "cached immutable cause does not cache current validator authorization"
        );
        assert_eq!(
            full_tree_hashes(&f.root.join(".cell/objects")),
            objects_before
        );
    });
}
#[test]
fn cold_reuse_non_simple_principal_keeps_formal_ability_and_uses_full_fallback() {
    pollster::block_on(async {
        let f = four_wal_fixture(true).await;
        let expected = identities(&f.session);
        refs::reset_cold_reuse_probe();
        let calls = reducer_invocations();
        let opened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            refs::cold_reuse_probe().1,
            0,
            "non-simple authority is not reduced to a primitive principal ID"
        );
        assert_eq!(
            reducer_invocations() - calls,
            10,
            "full original cause verifier for histories of lengths 1+2+3+4"
        );
        assert_eq!(identities(&opened), expected);
    });
}

async fn fixture_save(f: &mut Fixture, policy: ProjectSessionSaveHistory) {
    let cursor = f.session.edit_cursor();
    let request = ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: f.session.revision(),
        principal: f.principal.clone(),
        label: "formal exact-state save".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::SaveAll,
    };
    let plan = f
        .session
        .prepare_session_save_with_history(&request, cursor, policy)
        .await
        .unwrap();
    let saved = f.session.apply_prepared_session_save(plan).await;
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{saved:?}"
    );
}
async fn exact_save_fixture() -> Fixture {
    let mut f = four_wal_fixture(false).await;
    fixture_save(&mut f, ProjectSessionSaveHistory::Checkpoint).await;
    for value in 5..=8 {
        let q = f.request(f.a, value).await;
        f.accept(&q).await;
    }
    fixture_save(&mut f, ProjectSessionSaveHistory::Preserve).await;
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
    assert_eq!(
        cp.state, frame.state,
        "true exact same StateRef branch, not a mocked context"
    );
    let proof = frame.save.as_ref().expect("actual Preserve Save proof");
    assert_ne!(
        cp.state, proof.frozen_state,
        "after publication and frozen source remain distinct complete StateRefs"
    );
    let current_root: refs::StateRoot = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &cp.state,
        runtime.project,
        refs::Role::StateRoot,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let frozen_root: refs::StateRoot = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &proof.frozen_state,
        runtime.project,
        refs::Role::StateRoot,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    assert_ne!(
        current_root.history, frozen_root.history,
        "HistoryRoot includes the changed publication context"
    );
    let current_history: refs::HistoryRoot = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &current_root.history,
        runtime.project,
        refs::Role::HistoryRoot,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let frozen_history: refs::HistoryRoot = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &frozen_root.history,
        runtime.project,
        refs::Role::HistoryRoot,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    let publication: refs::PublishedCommit = refs::read_mixed(
        &f.session.storage,
        &refs::ObjectBatch::default(),
        &proof.published_commit,
        runtime.project,
        refs::Role::PublishedCommit,
        &mut refs::Budget::cold(),
    )
    .await
    .unwrap();
    assert_eq!(current_history.publication_context, proof.published_commit);
    assert_eq!(
        Some(&frozen_history.publication_context),
        publication.parent.as_ref(),
        "frozen source must retain the original parent publication context"
    );
    assert_eq!(
        (
            &current_history.undo,
            &current_history.redo,
            current_history.undo_count,
            current_history.redo_count,
            current_history.charged_bytes
        ),
        (
            &frozen_history.undo,
            &frozen_history.redo,
            frozen_history.undo_count,
            frozen_history.redo_count,
            frozen_history.charged_bytes
        ),
        "Preserve retains complete subtree identities, counts and charge under both publication contexts"
    );
    assert!(
        f.session.history.iter_undo().any(|c| matches!(
            c.reference_entry().unwrap().effect,
            refs::Effect::SavedSelection { .. }
        )),
        "initial Checkpoint leaves an actual NonDomain RequestData::Save cause"
    );
    f
}
fn first_remaining_domain_request(f: &Fixture) -> refs::ObjectRef {
    f.session
        .history
        .iter_undo()
        .filter_map(|change| match change.operations() {
            [ProjectResourceOperation::ApplyDomainDelta { before, .. }] => Some((
                before.revision,
                change.reference_entry().unwrap().request.clone(),
            )),
            _ => None,
        })
        .min_by_key(|(rev, _)| *rev)
        .unwrap()
        .1
}
#[test]
fn cold_exact_state_preserve_reuses_second_pass_and_authorizes_real_save_principal() {
    pollster::block_on(async {
        let f = exact_save_fixture().await;
        // Checkpoint新增SavedSelection而保留前四条Domain；其后另加四条。
        // 之前的“四+四”oracle漏掉原历史；current与独立frozen各需验证八条。
        let domain_causes = f
            .session
            .history
            .iter_undo()
            .chain(f.session.history.iter_redo())
            .filter(|change| {
                matches!(
                    change.reference_entry().unwrap().effect,
                    refs::Effect::Domain { .. }
                )
            })
            .count();
        let save_causes = f
            .session
            .history
            .iter_undo()
            .chain(f.session.history.iter_redo())
            .filter(|change| {
                matches!(
                    change.reference_entry().unwrap().effect,
                    refs::Effect::SavedSelection { .. }
                )
            })
            .count();
        assert_eq!(
            domain_causes, 8,
            "the original four Domain causes survive the first Checkpoint"
        );
        assert_eq!(
            save_causes, 1,
            "one real NonDomain Save cause remains in history"
        );
        let expected = identities(&f.session);
        let files = full_tree_hashes(&f.root);
        refs::reset_cold_reuse_probe();
        let calls = reducer_invocations();
        let opened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            reducer_invocations() - calls,
            2 * u64::try_from(domain_causes).unwrap(),
            "current eight causes + independently verified frozen eight; duplicate after proof_state would run 24"
        );
        assert!(
            refs::cold_reuse_probe().0 > 0,
            "real sameState materials refresh reached"
        );
        assert_eq!(identities(&opened), expected);
        assert_eq!(opened.history_state(), f.session.history_state());
        assert_eq!(
            full_tree_hashes(&f.root),
            files,
            "reader neither trims history nor changes lease/project files"
        );
    });
}
async fn assert_exact_material_or_hook_failure(mode: u8) {
    let f = exact_save_fixture().await;
    let request = first_remaining_domain_request(&f);
    let target = crate::publication::resource_object_path(request.digest).unwrap();
    let original = f
        .session
        .storage
        .read(&target, &OperationContext::default())
        .unwrap();
    let files = full_tree_hashes(&f.root);
    let fs = ReuseFaultFs {
        inner: FaultFs::new(&f.root),
        target: target.clone(),
        mode,
        fired: Arc::new(AtomicBool::new(false)),
        reject_validator: Arc::new(AtomicBool::new(false)),
    };
    let adapter: Arc<dyn ProjectDomainAdapter> = if mode == 3 {
        Arc::new(LiveValidationAdapter(fs.reject_validator.clone()))
    } else {
        Arc::new(Adapter)
    };
    refs::reset_cold_reuse_probe();
    let opened = ProjectResourceSession::open_with_domains(
        fs.clone(),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![adapter],
        None,
    )
    .await;
    assert!(
        fs.fired.load(Ordering::SeqCst),
        "fresh material is inspected after complete current state validation"
    );
    assert!(
        opened.is_err(),
        "sameState borrowing cannot excuse missing/hash-corrupt data or revoked current hook"
    );
    if mode == 1 || mode == 2 {
        fs.inner
            .fs
            .write_atomic(&target, &original, &OperationContext::default())
            .unwrap();
    }
    assert_eq!(
        full_tree_hashes(&f.root),
        files,
        "only explicit injected bytes changed; no reader repairs"
    );
}
#[test]
fn cold_exact_state_fresh_missing_material_rejects_after_complete_first_pass() {
    pollster::block_on(assert_exact_material_or_hook_failure(1));
}
#[test]
fn cold_exact_state_fresh_corrupt_material_rejects_after_complete_first_pass() {
    pollster::block_on(assert_exact_material_or_hook_failure(2));
}
#[test]
fn cold_exact_state_current_validator_revocation_is_not_cached() {
    pollster::block_on(assert_exact_material_or_hook_failure(3));
}
#[test]
fn cold_exact_state_actual_save_denies_foreign_principal_and_keeps_confirmed_history() {
    pollster::block_on(async {
        let mut f = four_wal_fixture(false).await;
        let original = identities(&f.session);
        let cursor = f.session.edit_cursor();
        let head = f.session.reference.as_ref().unwrap().head.bytes.clone();
        let request = ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: PrincipalContext::new(SystemIdGenerator.generate()),
            label: "foreign save denied".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::SaveAll,
        };
        let result = f
            .session
            .prepare_session_save_with_history(
                &request,
                cursor,
                ProjectSessionSaveHistory::Preserve,
            )
            .await;
        assert!(result.is_err());
        assert_eq!(identities(&f.session), original);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.reference.as_ref().unwrap().head.bytes, head);
    });
}

/// 使用原严格Body算法，仅把可证明编码长度缓存为exact数字，以区分小before/大after。
struct ExactSizedBody {
    body: Body,
    len: usize,
}
impl ProjectDomainWorkingState for ExactSizedBody {
    fn schema(&self) -> &str {
        WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.len
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        self.body.encode()
    }
    fn prepare_action(
        &self,
        a: AssetId,
        r: u64,
        q: &SemanticActionRequest,
    ) -> std::result::Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.body.prepare_action(a, r, q)
    }
    fn transition(
        &self,
        v: &serde_json::Value,
        reverse: bool,
    ) -> std::result::Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let bytes = self.body.transition(v, reverse)?.encode();
        let body = Body::checked(&bytes)?;
        Ok(Arc::new(Self {
            body,
            len: bytes.len(),
        }))
    }
}
struct CurrentLimitAdapter(Arc<std::sync::atomic::AtomicUsize>);
impl ProjectDomainAdapter for CurrentLimitAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        Adapter.supports(k)
    }
    fn create_document(&self, a: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.create_document(a)
    }
    fn validate_document(&self, b: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Adapter.validate_document(b)
    }
    fn apply_action(
        &self,
        a: AssetId,
        b: &[u8],
        r: u64,
        q: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        Adapter.apply_action(a, b, r, q)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        let mut p = Adapter.persistence_descriptor()?;
        p.max_body_bytes = self.0.load(Ordering::SeqCst) as u64;
        Some(p)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WORKING)
    }
    fn canonical_image_bytes(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.canonical_image_bytes(a, b)
    }
    fn validate_persisted_delta(
        &self,
        a: AssetId,
        s: &str,
        v: &serde_json::Value,
    ) -> std::result::Result<&'static [&'static str], ProjectCommandError> {
        Adapter.validate_persisted_delta(a, s, v)
    }
    fn open_working_state(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(b)?;
        if body.owner != a {
            return Err(bad());
        }
        Ok(Some(Arc::new(ExactSizedBody { body, len: b.len() })))
    }
}
#[derive(Clone)]
struct NarrowProfileFs {
    inner: FaultFs,
    target: VirtualPath,
    limit: Arc<std::sync::atomic::AtomicUsize>,
    to: usize,
    fired: Arc<AtomicBool>,
}
impl NarrowProfileFs {
    fn observe(&self, p: &VirtualPath) {
        if p == &self.target
            && refs::cold_reuse_probe().0 > 0
            && !self.fired.swap(true, Ordering::SeqCst)
        {
            self.limit.store(self.to, Ordering::SeqCst);
        }
    }
}
impl Storage for NarrowProfileFs {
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
        self.observe(p);
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.observe(p);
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
fn cold_exact_state_current_after_body_limit_narrowing_during_fresh_read_cannot_bypass_opening() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let q = f.request(f.a, 9).await;
        f.accept(&q).await;
        fixture_save(&mut f, ProjectSessionSaveHistory::Checkpoint).await;
        let before_size = f
            .author(f.a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .len();
        let q = f.request(f.a, 10).await;
        f.accept(&q).await;
        let after_size = f
            .author(f.a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .len();
        assert!(
            before_size < after_size,
            "real encoded value 9->10 must grow after while before stays under narrowed bound"
        );
        fixture_save(&mut f, ProjectSessionSaveHistory::Preserve).await;
        let request = first_remaining_domain_request(&f);
        let target = crate::publication::resource_object_path(request.digest).unwrap();
        let files = full_tree_hashes(&f.root);
        let limit = Arc::new(std::sync::atomic::AtomicUsize::new(MAX as usize));
        let fs = NarrowProfileFs {
            inner: FaultFs::new(&f.root),
            target,
            limit: limit.clone(),
            to: before_size,
            fired: Arc::new(AtomicBool::new(false)),
        };
        refs::reset_cold_reuse_probe();
        let result = ProjectResourceSession::open_with_domains(
            fs.clone(),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(CurrentLimitAdapter(limit))],
            None,
        )
        .await;
        assert!(
            fs.fired.load(Ordering::SeqCst),
            "descriptor narrows only after actual exact-state reuse is reached"
        );
        assert!(
            result.is_err(),
            "small before cannot qualify a larger after under current opening limit"
        );
        assert_eq!(full_tree_hashes(&f.root), files);
    });
}

// Test-only native opt-in for the same strict scalar domain. This exercises
// Core's private cause/material checks, not Blueprint allocation or birth bounds.
#[derive(Default)]
struct NativeCauseCounters {
    prepares: std::sync::atomic::AtomicUsize,
    transitions: std::sync::atomic::AtomicUsize,
    validations: std::sync::atomic::AtomicUsize,
}
struct NativeCauseBody {
    body: Body,
    counters: Arc<NativeCauseCounters>,
}
impl ProjectDomainWorkingState for NativeCauseBody {
    fn schema(&self) -> &str {
        WORKING
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        MAX as usize
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        self.body.encode()
    }
    fn requires_transition_budget(&self) -> bool {
        true
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        // The closed Body has exactly two heap strings. Include both Arc
        // allocations and the shared counters in full, with alignment allowance.
        Some(
            (std::mem::size_of::<Self>()
                + std::mem::size_of::<NativeCauseCounters>()
                + self.body.schema.capacity()
                + self.body.sentinel.capacity()
                + 128) as u64,
        )
    }
    fn transition_upper_bound(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> std::result::Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        Ok(Some(ProjectDomainTypedActionUpperBound {
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn prepare_action(
        &self,
        a: AssetId,
        r: u64,
        q: &SemanticActionRequest,
    ) -> std::result::Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.counters.prepares.fetch_add(1, Ordering::SeqCst);
        self.body.prepare_action(a, r, q)
    }
    fn transition(
        &self,
        v: &serde_json::Value,
        reverse: bool,
    ) -> std::result::Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        self.counters.transitions.fetch_add(1, Ordering::SeqCst);
        // Keep the original exact-old-value reducer and codec. The test's
        // 1 MiB upper covers these small transient scalar encode/decode copies.
        let bytes = self.body.transition(v, reverse)?.encode();
        Ok(Arc::new(Self {
            body: Body::checked(&bytes)?,
            counters: self.counters.clone(),
        }))
    }
}
struct NativeCauseAdapter {
    counters: Arc<NativeCauseCounters>,
    reject: Arc<AtomicBool>,
}
impl ProjectDomainAdapter for NativeCauseAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        Adapter.supports(k)
    }
    fn create_document(&self, a: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.create_document(a)
    }
    fn validate_document(&self, b: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Adapter.validate_document(b)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Adapter.persistence_descriptor()
    }
    fn working_state_schema(&self) -> Option<&str> {
        Adapter.working_state_schema()
    }
    fn canonical_image_bytes(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.canonical_image_bytes(a, b)
    }
    fn open_working_state(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(b)?;
        if body.owner != a {
            return Err(bad());
        }
        Ok(Some(Arc::new(NativeCauseBody {
            body,
            counters: self.counters.clone(),
        })))
    }
    fn apply_action(
        &self,
        a: AssetId,
        b: &[u8],
        r: u64,
        q: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        Adapter.apply_action(a, b, r, q)
    }
    fn validate_persisted_delta(
        &self,
        a: AssetId,
        s: &str,
        v: &serde_json::Value,
    ) -> std::result::Result<&'static [&'static str], ProjectCommandError> {
        Adapter.validate_persisted_delta(a, s, v)
    }
    fn typed_action_upper_bound(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &SemanticActionRequest,
        _: u64,
    ) -> std::result::Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        Ok(Some(ProjectDomainTypedActionUpperBound {
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn supports_retained_cause_validation(&self) -> bool {
        true
    }
    fn validate_persistent_action(
        &self,
        a: AssetId,
        source: &dyn ProjectDomainWorkingState,
        r: u64,
        q: &SemanticActionRequest,
    ) -> std::result::Result<(), ProjectCommandError> {
        self.counters.validations.fetch_add(1, Ordering::SeqCst);
        if self.reject.load(Ordering::SeqCst) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "native current validator revoked",
            ));
        }
        let body = source
            .as_any()
            .and_then(|v| v.downcast_ref::<NativeCauseBody>())
            .ok_or_else(bad)?;
        if body.body.owner != a
            || q.expected_revision != Some(r)
            || q.dry_run
            || q.operation.as_str() != OP
        {
            return Err(bad());
        }
        Ok(())
    }
}

async fn assert_native_cause_fresh_failure(mode: u8) {
    let f = four_wal_fixture(false).await;
    let reference = request_of_first_entry(&f);
    let target = crate::publication::resource_object_path(reference.digest).unwrap();
    let original = f
        .session
        .storage
        .read(&target, &OperationContext::default())
        .unwrap();
    let objects_before = full_tree_hashes(&f.root.join(".cell/objects"));
    let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
    let head_before = std::fs::read(&head_path).unwrap();
    // Each negative has a genuine same-domain positive control using the exact
    // same files. No synthetic cause/entry is inserted into the private cache.
    for fault in [0, mode] {
        let fs = ReuseFaultFs {
            inner: FaultFs::new(&f.root),
            target: target.clone(),
            mode: fault,
            fired: Arc::new(AtomicBool::new(false)),
            reject_validator: Arc::new(AtomicBool::new(false)),
        };
        let counters = Arc::new(NativeCauseCounters::default());
        refs::reset_cold_reuse_probe();
        let opened = ProjectResourceSession::open_with_domains(
            fs.clone(),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(NativeCauseAdapter {
                counters: counters.clone(),
                reject: fs.reject_validator.clone(),
            })],
            None,
        )
        .await;
        let probe = refs::cold_reuse_probe();
        assert!(probe.0 > 0, "real native reuse attempt required: {probe:?}");
        if fault == 0 {
            let opened = opened.unwrap();
            assert!(
                probe.1 > 0 && probe.2 > 0,
                "native entry/root reuse must be exercised: {probe:?}"
            );
            assert_eq!(identities(&opened), identities(&f.session));
            assert_eq!(
                counters.prepares.load(Ordering::SeqCst),
                4,
                "old prefix causes must not be re-prepared"
            );
            assert_eq!(
                counters.transitions.load(Ordering::SeqCst),
                8,
                "only four new image reducers plus their independent cause checks"
            );
        } else {
            assert!(
                fs.fired.load(Ordering::SeqCst),
                "fault must fire during the real later-state reuse read"
            );
            assert!(
                opened.is_err(),
                "native qualification cannot excuse fresh material/current validator failure"
            );
        }
        assert!(counters.validations.load(Ordering::SeqCst) > 0);
        assert_eq!(std::fs::read(&head_path).unwrap(), head_before);
        if fault == 1 || fault == 2 {
            fs.inner
                .fs
                .write_atomic(&target, &original, &OperationContext::default())
                .unwrap();
        }
        assert_eq!(
            full_tree_hashes(&f.root.join(".cell/objects")),
            objects_before,
            "reader must not repair or alter original CAS"
        );
        println!(
            "native_cause fault={fault} reuse={probe:?} prepare={} transition={} validator={}",
            counters.prepares.load(Ordering::SeqCst),
            counters.transitions.load(Ordering::SeqCst),
            counters.validations.load(Ordering::SeqCst)
        );
    }
}

#[test]
fn native_cause_reuse_fresh_missing_material_is_rejected() {
    pollster::block_on(assert_native_cause_fresh_failure(1));
}
#[test]
fn native_cause_reuse_fresh_same_length_corruption_is_rejected() {
    pollster::block_on(assert_native_cause_fresh_failure(2));
}
#[test]
fn native_cause_reuse_current_validator_revocation_is_rejected() {
    pollster::block_on(assert_native_cause_fresh_failure(3));
}

#[path = "load_diff_loan_full_cold_tests.rs"]
mod diff_loan_full_cold_tests;

#[path = "load_frozen_save_reuse_integration_tests.rs"]
mod cold_frozen_save_reuse_tests;

#[path = "load_saved_image_reuse_integration_tests.rs"]
mod saved_image_reuse_tests;
