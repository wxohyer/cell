//! R1a 接受/维护与 R1b 延后投影、来源合同的独立 Native 回归。
//! 作为 history.rs 的测试子模块，复用严格领域 fixture 与正式 Core 接口。
//! 不引入公共观察 API，不复制预留/投影算法；执行结果以独立 QA 收据为准。
use super::*;
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{Effect, PrincipalContext, SubjectSelector};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::*;
use db::{AssetId, AssetKind, AssetPath, BlobId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

const PROFILE: &str = "qa.pending_projection.v1";
const DOMAIN: &str = "qa.pending_scalar";
const WORKING: &str = "qa.pending_scalar_working.v1";
const OP: &str = "scalar.set";
const SENTINEL: &str = "catalog-only-owner-must-not-be-traversed";
const MAX: u64 = 4096;

thread_local! {
    // 仅测试线程内的领域解释计数；worker编码不能冒充重新解释原命令。
    static REDUCER_INVOCATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
fn reducer_invocations() -> u64 {
    REDUCER_INVOCATIONS.with(std::cell::Cell::get)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    schema: String,
    version: u32,
    owner: AssetId,
    value: u64,
    sentinel: String,
}
impl Body {
    fn initial(owner: AssetId) -> Self {
        Self {
            schema: DOMAIN.into(),
            version: 1,
            owner,
            value: 0,
            sentinel: SENTINEL.into(),
        }
    }
    fn checked(bytes: &[u8]) -> std::result::Result<Self, ProjectCommandError> {
        if bytes.len() > MAX as usize {
            return Err(bad());
        }
        let value: Self = serde_json::from_slice(bytes).map_err(|_| bad())?;
        if value.schema != DOMAIN
            || value.version != 1
            || value.value > 1000
            || value.sentinel != SENTINEL
        {
            return Err(bad());
        }
        Ok(value)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    schema: String,
    version: u32,
    owner: AssetId,
    before: u64,
    after: u64,
}
fn bad() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::InvalidRequest,
        "strict catalog test-domain identity/value",
    )
}
fn target(owner: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        DOMAIN.parse().unwrap(),
        *owner.as_raw(),
        SemanticPath::new("value").unwrap(),
    )
}
fn diff(owner: AssetId, before: u64, after: u64) -> SemanticDiff {
    SemanticDiff {
        changes: if before == after {
            vec![]
        } else {
            vec![SemanticChange::PropertyChanged {
                target: target(owner),
                property: "scalar.value".parse().unwrap(),
                before: Some(SemanticValue::Integer(before as i64)),
                after: Some(SemanticValue::Integer(after as i64)),
            }]
        },
    }
}
fn delta(
    owner: AssetId,
    value: &serde_json::Value,
) -> std::result::Result<Delta, ProjectCommandError> {
    let d: Delta = serde_json::from_value(value.clone()).map_err(|_| bad())?;
    if d.schema != WORKING
        || d.version != 1
        || d.owner != owner
        || d.before > 1000
        || d.after > 1000
    {
        return Err(bad());
    }
    Ok(d)
}
impl ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        MAX as usize
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        REDUCER_INVOCATIONS.with(|calls| calls.set(calls.get().checked_add(1).unwrap()));
        if owner != self.owner
            || request.target != target(owner)
            || request.operation.as_str() != OP
            || request.expected_revision != Some(revision)
            || request.dry_run
            || request.arguments.len() != 2
        {
            return Err(bad());
        }
        let scalar = |key: &str| match request
            .arguments
            .get(&key.parse::<cell_semantics::SemanticName>().unwrap())
        {
            Some(SemanticValue::Integer(n)) => u64::try_from(*n)
                .ok()
                .filter(|n| *n <= 1000)
                .ok_or_else(bad),
            _ => Err(bad()),
        };
        if scalar("scalar.before")? != self.value {
            return Err(bad());
        }
        let next = scalar("scalar.after")?;
        let d = Delta {
            schema: WORKING.into(),
            version: 1,
            owner,
            before: self.value,
            after: next,
        };
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(d).unwrap(),
            diff: diff(owner, self.value, next),
            reverse_diff: diff(owner, next, self.value),
        }))
    }
    fn is_noop_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> std::result::Result<bool, ProjectCommandError> {
        self.prepare_action(owner, revision, request)?;
        let d = delta(owner, &prepared.delta)?;
        Ok(d.before == self.value && d.after == self.value)
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> std::result::Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let d = delta(self.owner, value)?;
        let (from, to) = if reverse {
            (d.after, d.before)
        } else {
            (d.before, d.after)
        };
        if self.value != from {
            return Err(bad());
        }
        Ok(Arc::new(Self {
            value: to,
            ..self.clone()
        }))
    }
}
struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, owner: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Ok(Body::initial(owner).encode())
    }
    fn validate_document(&self, bytes: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Body::checked(bytes).map(|_| ())
    }
    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == OP
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(body)))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        let prepared = body
            .prepare_action(owner, revision, request)?
            .ok_or_else(bad)?;
        Ok(ProjectDomainApplyResult {
            bytes: body.transition(&prepared.delta, false)?.encode(),
            diff: prepared.diff,
            reverse_diff: prepared.reverse_diff,
        })
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: DOMAIN,
            canonical_version: 1,
            working_schema: WORKING,
            delta_version: 1,
            operations: &[OP],
            max_body_bytes: MAX,
            max_delta_bytes: MAX,
            max_paired_diff_bytes: MAX,
        })
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        let b = Body::checked(bytes)?;
        if b.owner != owner {
            return Err(bad());
        }
        Ok(b.encode())
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> std::result::Result<(), ProjectCommandError> {
        if schema != WORKING {
            return Err(bad());
        }
        delta(owner, value)?;
        Ok(())
    }
}
struct Template;
impl ProjectCreationTemplate for Template {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        ["A", "B"]
            .into_iter()
            .map(|n| ProjectTemplateAsset {
                kind: AssetKind::Binary,
                path: AssetPath::new(format!("{n}.bin")).unwrap(),
                display_name: n.into(),
            })
            .collect()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(Adapter)]
    }
    fn create_document(
        &self,
        index: usize,
        owner: AssetId,
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        if index >= 2 {
            return Err(bad());
        }
        Adapter.create_document(owner)
    }
}

// This is a real formal lifecycle-created Fs baseline, reopened with its actual
// Native writer lease. It never fabricates Catalog/history/CAS or a fence.
type Session = ProjectResourceSession<FaultFs, SystemIdGenerator>;
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    session: Session,
    principal: PrincipalContext,
    a: AssetId,
    b: AssetId,
    original_b: Vec<u8>,
}
fn local_owner_of_our_formal_fixture(catalog: &db::ResourceCatalog) -> PrincipalContext {
    let scope = db::project_scope(catalog).unwrap();
    let owners: BTreeSet<_> = catalog
        .policies
        .rules()
        .filter_map(|r| {
            if r.scope == scope
                && r.effect == Effect::Allow
                && r.capability.as_str() == "project.domain.edit"
                && r.conditions.is_empty()
            {
                if let SubjectSelector::Principal(id) = r.subject {
                    return Some(id);
                }
            }
            None
        })
        .collect();
    assert_eq!(
        owners.len(),
        1,
        "trusted local fixture owner must be unique"
    );
    let owner = *owners.iter().next().unwrap();
    for capability in [
        "project.view",
        "asset.view",
        "project.domain.edit",
        "project.domain.commit",
    ] {
        assert!(catalog.policies.rules().any(|r| r.scope == scope
            && r.effect == Effect::Allow
            && r.subject == SubjectSelector::Principal(owner)
            && r.capability.as_str() == capability
            && r.conditions.is_empty()));
    }
    // Trusted TEST Host only: never derive production authentication from an
    // untrusted project's self-reported policy. This baseline was just created
    // by the actual local lifecycle, with its empty role/group/claim context.
    PrincipalContext::new(owner)
}
impl Fixture {
    async fn new() -> Self {
        Self::new_in(None).await
    }
    async fn new_in(base: Option<&std::path::Path>) -> Self {
        Self::new_with_limits(base, db::HistoryLimits::default()).await
    }
    async fn new_with_limits(base: Option<&std::path::Path>, limits: db::HistoryLimits) -> Self {
        let temp = match base {
            Some(base) => tempfile::tempdir_in(base).unwrap(),
            None => tempfile::tempdir().unwrap(),
        };
        let root = temp.path().join("pending.cell");
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user-state"));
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
            limits,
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
        Self {
            _temp: temp,
            root,
            session,
            principal,
            a,
            b,
            original_b,
        }
    }
    async fn request(&self, owner: AssetId, next: u64) -> ProjectSessionEditRequest {
        let current = self
            .session
            .read_domain_document(&self.principal, owner)
            .await
            .unwrap();
        let previous = Body::checked(current.bytes.materialize(MAX as usize).unwrap()).unwrap();
        ProjectSessionEditRequest {
            expected: self.session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "R1a formal scalar".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: owner,
                    request: SemanticActionRequest {
                        request_id: SystemIdGenerator.generate(),
                        target: target(owner),
                        operation: OP.parse().unwrap(),
                        arguments: BTreeMap::from([
                            (
                                "scalar.before".parse().unwrap(),
                                SemanticValue::Integer(previous.value as i64),
                            ),
                            (
                                "scalar.after".parse().unwrap(),
                                SemanticValue::Integer(next as i64),
                            ),
                        ]),
                        expected_revision: Some(current.revision),
                        dry_run: false,
                    },
                },
            },
        }
    }
    async fn accept(&mut self, original: &ProjectSessionEditRequest) -> ProjectSessionEditResult {
        let result = self.session.accept_in_session(original).await;
        assert_eq!(result.command_id, original.command.command_id);
        assert_eq!(result.from, original.expected);
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        assert_eq!(result.to.seq, original.expected.seq + 1);
        assert!(
            self.session
                .accepted_edit_ids
                .contains(&original.command.command_id)
        );
        assert_eq!(
            self.session.edit_receipts[&original.command.command_id].0,
            *original
        );
        result
    }
    async fn author(&self, owner: AssetId) -> ProjectWorkingCopy {
        self.session
            .read_domain_document(&self.principal, owner)
            .await
            .unwrap()
    }
    async fn assert_b_unchanged(&self) {
        let b = self.author(self.b).await;
        assert_eq!(
            b.bytes.materialize(MAX as usize).unwrap(),
            self.original_b.as_slice()
        );
        assert!(!b.dirty);
    }
}

#[derive(Default)]
struct HeadState {
    armed: bool,
    entered: bool,
    released: bool,
}
#[derive(Default)]
struct HeadGate {
    state: Mutex<HeadState>,
    changed: Condvar,
}
impl HeadGate {
    fn arm(&self) {
        *self.state.lock().unwrap() = HeadState {
            armed: true,
            ..Default::default()
        };
    }
    fn enter(&self) {
        let mut s = self.state.lock().unwrap();
        if !s.armed {
            return;
        }
        s.armed = false;
        s.entered = true;
        self.changed.notify_all();
        let (s, deadline) = self
            .changed
            .wait_timeout_while(s, Duration::from_secs(10), |s| !s.released)
            .unwrap();
        assert!(
            !deadline.timed_out() && s.released,
            "real HEAD IO gate deadline"
        );
    }
    fn wait(&self) {
        let (s, deadline) = self
            .changed
            .wait_timeout_while(self.state.lock().unwrap(), Duration::from_secs(10), |s| {
                !s.entered
            })
            .unwrap();
        assert!(
            !deadline.timed_out() && s.entered,
            "worker never entered real HEAD IO"
        );
    }
    fn release(&self) {
        self.state.lock().unwrap().released = true;
        self.changed.notify_all();
    }
}
#[derive(Clone)]
struct FaultFs {
    fs: Arc<DesktopFsStorage>,
    gate: Arc<HeadGate>,
    fault: Arc<AtomicU8>,
    head_written: Arc<AtomicBool>,
    /// 精确 PublishedCommit 读拒绝，用于区分 typed 来源和 Full 特有来源证明。
    full_publication_read_guard: Arc<Mutex<Option<VirtualPath>>>,
    full_publication_read_attempts: Arc<std::sync::atomic::AtomicUsize>,
    block_cas_reads: Arc<AtomicBool>,
    blocked_cas_attempts: Arc<std::sync::atomic::AtomicUsize>,
    head_during_read: Arc<Mutex<Option<Vec<u8>>>>,
    packed_record_fault: Arc<Mutex<Option<(BlobId, u64, bool)>>>,
}
impl FaultFs {
    fn new(root: &std::path::Path) -> Self {
        Self {
            fs: Arc::new(
                DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, root)
                    .build()
                    .unwrap(),
            ),
            gate: Arc::new(HeadGate::default()),
            fault: Arc::new(AtomicU8::new(0)),
            head_written: Arc::new(AtomicBool::new(false)),
            full_publication_read_guard: Arc::new(Mutex::new(None)),
            full_publication_read_attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            block_cas_reads: Arc::new(AtomicBool::new(false)),
            blocked_cas_attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            head_during_read: Arc::new(Mutex::new(None)),
            packed_record_fault: Arc::default(),
        }
    }
    fn check_publication_read(&self, path: &VirtualPath) -> Result<(), StorageError> {
        if self.block_cas_reads.load(Ordering::SeqCst) && path.path().starts_with(".cell/objects/")
        {
            self.blocked_cas_attempts.fetch_add(1, Ordering::SeqCst);
            return Err(StorageError::InjectedFailure(
                "typed worker unexpectedly read a CAS object",
            ));
        }
        if self.full_publication_read_guard.lock().unwrap().as_ref() == Some(path) {
            self.full_publication_read_attempts
                .fetch_add(1, Ordering::SeqCst);
            return Err(StorageError::InjectedFailure(
                "Full-only PublishedCommit read",
            ));
        }
        Ok(())
    }
    fn fail(&self, mode: u8) {
        self.head_written.store(false, Ordering::SeqCst);
        self.fault.store(mode, Ordering::SeqCst);
    }
}
impl Storage for FaultFs {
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
        self.check_publication_read(p)?;
        if p.path() == crate::publication::PROJECT_HEAD_PATH {
            if let Some(bytes) = self.head_during_read.lock().unwrap().take() {
                self.fs.write_atomic(p, &bytes, c)?;
            }
        }
        if p.path() == crate::publication::PROJECT_HEAD_PATH
            && self.fault.load(Ordering::SeqCst) == 2
            && self.head_written.load(Ordering::SeqCst)
        {
            return Err(StorageError::InjectedFailure(
                "post-delegate HEAD reconciliation read",
            ));
        }
        self.fs.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.check_publication_read(p)?;
        let mut bytes = self.fs.read_range(p, r, c)?;
        let mut fault = self.packed_record_fault.lock().unwrap();
        if let Some((digest, length, corrupt)) = *fault
            && p.path().starts_with(".cell/segments/")
            && r.length == length
            && BlobId::for_bytes(&bytes) == digest
        {
            *fault = None;
            if !corrupt {
                return Err(StorageError::NotFound(p.clone()));
            }
            *bytes.last_mut().expect("packed records are nonempty") ^= 1;
        }
        Ok(bytes)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        let head = p.path() == crate::publication::PROJECT_HEAD_PATH;
        if head {
            self.gate.enter();
            if self.fault.load(Ordering::SeqCst) == 1 {
                return Err(StorageError::InjectedFailure("before real HEAD delegate"));
            }
        }
        self.fs.write_atomic(p, b, c)?;
        if head {
            self.head_written.store(true, Ordering::SeqCst);
            if self.fault.load(Ordering::SeqCst) == 2 {
                return Err(StorageError::InjectedFailure("after real HEAD delegate"));
            }
        }
        Ok(())
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.fs.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.fs.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.fs.list(p)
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
struct Worker<T> {
    gate: Arc<HeadGate>,
    join: Option<JoinHandle<T>>,
}
impl<T: Send + 'static> Worker<T> {
    fn spawn(gate: Arc<HeadGate>, f: impl FnOnce() -> T + Send + 'static) -> Self {
        Self {
            gate,
            join: Some(std::thread::spawn(f)),
        }
    }
    fn finish(mut self) -> T {
        self.gate.release();
        self.join
            .take()
            .unwrap()
            .join()
            .expect("original recovery job panicked")
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.gate.release();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
fn reservations(session: &Session) -> Vec<crate::reference_format::WalReservation> {
    session
        .reference
        .as_ref()
        .unwrap()
        .pending_reservations
        .ordered(&mut crate::reference_format::Budget::cold())
        .unwrap()
}
fn assert_same_tickets(
    before: &[crate::reference_format::WalReservation],
    after: &[crate::reference_format::WalReservation],
) {
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(after) {
        assert_eq!(a.sequence, b.sequence);
        assert_eq!(a.logical, b.logical);
        assert_eq!(a.resident, b.resident);
        assert_eq!(a.metadata, b.metadata);
        assert_eq!(a.cursor, b.cursor);
        assert_eq!(a.refs_upper(), b.refs_upper());
        assert_eq!(a.objects().refs, b.objects().refs);
        assert!(Arc::ptr_eq(a.objects(), b.objects()));
        match (a.facts(), b.facts()) {
            (Some(a), Some(b)) => assert!(Arc::ptr_eq(a, b)),
            (None, None) => {
                assert!(Arc::ptr_eq(
                    &a.projected().unwrap(),
                    &b.projected().unwrap()
                ));
            }
            _ => panic!("original reservation changed its facts/exact payload kind"),
        }
    }
}
fn assert_same_history(
    before: &db::OperationHistory<ProjectChangeSet>,
    after: &db::OperationHistory<ProjectChangeSet>,
) {
    assert!(before.shares_root_with(after));
    let (a, b) = before.entries_for_backup();
    let (c, d) = after.entries_for_backup();
    for (x, y) in a.into_iter().zip(c).chain(b.into_iter().zip(d)) {
        assert_eq!(x.id, y.id);
        assert!(
            std::ptr::eq(x, y),
            "actual immutable EntryArc operation must survive"
        );
    }
}
#[test]
fn actual_typed_ref_reservation_keeps_logical_resident_axes_and_rejects_before_install() {
    pollster::block_on(async {
        use crate::reference_format::{Budget, Role, WalReservation};
        let mut f = Fixture::new().await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        // 原typed-ref审计需要实际编码材料；只读Save review解析原N，不发布HEAD。
        let review_request = source_save_request(&f);
        let review = f
            .session
            .prepare_session_save(&review_request, f.session.edit_cursor())
            .await
            .unwrap();
        drop(review);
        let source = f.session.reference.as_ref().unwrap();
        let tickets = reservations(&f.session);
        assert_eq!(tickets.len(), 1);
        let actual = &tickets[0];
        let projected = actual
            .projected()
            .expect("readonly projection must resolve original ticket");
        let mut batch = (*projected.objects).clone();
        let cached = source.catalog.clone();
        assert_eq!(cached.role, Role::Catalog);
        let hex = cached.digest.hex();
        let path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{}", &hex[..2], hex),
        )
        .unwrap();
        let encoded = f
            .session
            .storage
            .read(&path, &OperationContext::default())
            .unwrap();
        assert!(cached.length > 0 && cached.length <= 64 << 20);
        let bytes =
            db::publication_object_codec::decode(encoded, cached.digest, cached.length).unwrap();
        assert_eq!(bytes.len() as u64, cached.length);
        batch.objects.remove(&cached.digest);
        batch
            .refs
            .insert((cached.role, cached.digest), cached.clone());
        // A duplicate exact typed binding aliases the same logical object, not a new
        // owner allocation. The already durable ref remains in the full F_e list.
        assert_eq!(
            batch
                .refs
                .insert((cached.role, cached.digest), cached.clone()),
            Some(cached.clone())
        );
        let rebuilt = WalReservation::from_batch(
            source.project,
            actual.sequence,
            &batch,
            projected.state.clone(),
            projected.frame.clone(),
            actual.cursor,
            &mut Budget::cold(),
        )
        .unwrap();
        assert_eq!(
            rebuilt.logical,
            batch.refs.values().map(|r| r.length).sum::<u64>()
        );
        assert_eq!(
            rebuilt.resident,
            batch.objects.values().map(|b| b.len() as u64).sum::<u64>()
        );
        assert!(
            rebuilt
                .projected()
                .unwrap()
                .refs
                .iter()
                .any(|r| r == &cached)
        );
        assert!(!rebuilt.objects().objects.contains_key(&cached.digest));
        let unique = crate::reference_format::admit_wal_refs(
            &crate::reference_format::QuotaSet::default(),
            source.project,
            rebuilt.projected().unwrap().refs.iter().cloned(),
            &mut Budget::cold(),
        )
        .unwrap();
        assert!(unique.logical_bytes() <= rebuilt.logical as u128);
        let retained = f.session.history.clone();
        let before_state = serde_json::to_value(&f.session.state).unwrap();
        let before_cursor = f.session.edit_cursor();
        let receipts = f.session.edit_receipts.len();
        let mut missing_frame = batch.clone();
        missing_frame
            .refs
            .remove(&(projected.frame.role, projected.frame.digest));
        assert!(
            WalReservation::from_batch(
                source.project,
                actual.sequence,
                &missing_frame,
                projected.state.clone(),
                projected.frame.clone(),
                actual.cursor,
                &mut Budget::cold()
            )
            .is_err()
        );
        let mut wrong_length = batch.clone();
        let owned = wrong_length
            .refs
            .values()
            .find(|r| wrong_length.objects.contains_key(&r.digest))
            .unwrap()
            .clone();
        wrong_length
            .refs
            .get_mut(&(owned.role, owned.digest))
            .unwrap()
            .length += 1;
        assert!(
            WalReservation::from_batch(
                source.project,
                actual.sequence,
                &wrong_length,
                projected.state.clone(),
                projected.frame.clone(),
                actual.cursor,
                &mut Budget::cold()
            )
            .is_err()
        );
        assert!(
            source.reserve_event(&rebuilt).is_err(),
            "already installed event ordinal is not a fresh candidate"
        );
        assert_eq!(
            serde_json::to_value(&f.session.state).unwrap(),
            before_state
        );
        assert_eq!(f.session.edit_cursor(), before_cursor);
        assert_eq!(f.session.edit_receipts.len(), receipts);
        assert_same_history(&retained, &f.session.history);
        assert_same_tickets(&tickets, &reservations(&f.session));
        f.assert_b_unchanged().await;
    });
}
#[test]
fn real_frozen_prefix_ack_preserves_same_cursor_noop_tail_and_failed_original_job() {
    pollster::block_on(async {
        // One logical test covers normal publication, a backend error at the
        // first HEAD write, and post-delegate/unobservable-HEAD uncertainty.
        // The publisher treats the first HEAD write backend error as Unknown;
        // this is not a KnownFailed/projection-cancel test. All use actual Fs.
        for fault in [0, 1, 2] {
            eprintln!(
                "R1a original recovery job fault={fault} (0=normal, 1=first_HEAD_backend_error_Unknown, 2=post_delegate_HEAD_unobservable_Unknown)"
            );
            let mut f = Fixture::new().await;
            let first = f.request(f.a, 1).await;
            f.accept(&first).await;
            let n = f.session.edit_cursor();
            let frozen_tickets = reservations(&f.session);
            let prepared = f
                .session
                .freeze_recovery_batch()
                .unwrap()
                .unwrap()
                .prepare()
                .unwrap();
            let storage = f.session.storage.clone();
            storage.gate.arm();
            storage.fail(fault);
            let gate = storage.gate.clone();
            let worker = Worker::spawn(gate.clone(), move || {
                pollster::block_on(async {
                    let calls = reducer_invocations();
                    let result = prepared.persist(&storage).await;
                    assert_eq!(
                        reducer_invocations(),
                        calls,
                        "the worker thread must not reinterpret the original command"
                    );
                    (prepared, result)
                })
            });
            gate.wait();
            let tail = f.request(f.a, 2).await;
            f.accept(&tail).await;
            let m = f.session.edit_cursor();
            assert_eq!(m.seq, n.seq + 1);
            let noop = f.request(f.a, 2).await;
            let history_before_noop = f.session.history.clone();
            let unchanged = f.session.accept_in_session(&noop).await;
            assert_eq!(
                unchanged.status,
                ProjectSessionEditStatus::AcceptedInSession
            );
            assert_eq!(unchanged.command_id, noop.command.command_id);
            assert_eq!(unchanged.from, m);
            assert_eq!(unchanged.to, m);
            assert_same_history(&history_before_noop, &f.session.history);
            let all_tickets = reservations(&f.session);
            assert_eq!(all_tickets.len(), frozen_tickets.len() + 2);
            assert_eq!(
                all_tickets[all_tickets.len() - 1].cursor,
                all_tickets[all_tickets.len() - 2].cursor
            );
            assert_ne!(
                all_tickets[all_tickets.len() - 1].sequence,
                all_tickets[all_tickets.len() - 2].sequence
            );
            let history = f.session.history.clone();
            let author = serde_json::to_value(&f.session.state).unwrap();
            let result_first = f.session.edit_receipts[&first.command.command_id].clone();
            let result_tail = f.session.edit_receipts[&tail.command.command_id].clone();
            let result_noop = f.session.edit_receipts[&noop.command.command_id].clone();
            let (prepared, persisted) = worker.finish();
            if fault != 0 {
                assert!(
                    persisted.is_err(),
                    "injected real IO boundary must not silently pass"
                );
                assert_eq!(f.session.recovery_synced_seq, 0);
                assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
                assert_same_history(&history, &f.session.history);
                assert_same_tickets(&all_tickets, &reservations(&f.session));
                if fault == 2 {
                    assert!(
                        f.session
                            .reference
                            .as_ref()
                            .unwrap()
                            .lane
                            .lock()
                            .unwrap()
                            .needs_reconciliation()
                    );
                }
                f.session.storage.fail(0);
                prepared.persist(&f.session.storage).await.unwrap();
            } else {
                persisted.unwrap();
            }
            assert_eq!(f.session.ack_recovery_batch(prepared).unwrap(), n.seq);
            assert_eq!(f.session.recovery_synced_seq, n.seq);
            assert_eq!(f.session.edit_cursor(), m);
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
            assert_same_history(&history, &f.session.history);
            assert_eq!(
                f.session.edit_receipts[&first.command.command_id].0,
                result_first.0
            );
            assert_eq!(
                f.session.edit_receipts[&first.command.command_id].1,
                result_first.1
            );
            assert_eq!(
                f.session.edit_receipts[&tail.command.command_id].1,
                result_tail.1
            );
            assert_eq!(
                f.session.edit_receipts[&noop.command.command_id].1,
                result_noop.1
            );
            let after = reservations(&f.session);
            assert_eq!(after.len(), 2);
            assert_same_tickets(&all_tickets[frozen_tickets.len()..], &after);
            f.assert_b_unchanged().await;
            assert_eq!(f.session.flush_recovery().await.unwrap(), m.seq);
            assert!(reservations(&f.session).is_empty());
            assert_same_history(&history, &f.session.history);
        }
    });
}

// 原Resource任务由同一个StorageHost驱动；只交回原completion，不新开backend/Session。
async fn finish_owned_resource_steps(
    session: &mut Session,
    mut step: super::ReferencePrepareStep<SystemIdGenerator>,
) -> super::ReferencePrepareStep<SystemIdGenerator> {
    loop {
        match step {
            super::ReferencePrepareStep::Resource { task } => {
                let storage = session.storage.clone();
                let completion = task.run(&storage).await;
                step = session.continue_reference_resource(completion).unwrap();
            }
            other => return other,
        }
    }
}

// 历史精确准入仍在接受前完成；只续接同一份语义候选。
async fn finish_owned_history_steps(
    session: &mut Session,
    mut step: super::ReferencePrepareStep<SystemIdGenerator>,
) -> super::ReferencePrepareStep<SystemIdGenerator> {
    loop {
        match finish_owned_resource_steps(session, step).await {
            super::ReferencePrepareStep::History { candidate, task } => {
                let calls = reducer_invocations();
                task.drive().await.unwrap();
                assert_eq!(reducer_invocations(), calls);
                step = session.continue_reference_candidate(candidate).unwrap();
            }
            other => return other,
        }
    }
}

// 只驱动同一个owned候选的CPU续接；不重跑prepare/reducer，也不发布HEAD。
async fn finish_owned_projection_steps(
    session: &mut Session,
    mut step: super::ReferencePrepareStep<SystemIdGenerator>,
) -> super::ReferencePrepareStep<SystemIdGenerator> {
    loop {
        match finish_owned_history_steps(session, step).await {
            super::ReferencePrepareStep::Project { prepared, task } => {
                let probe = task.probe().unwrap();
                assert!(probe.parent.is_none() && probe.publication.is_none());
                assert!(
                    probe.projection.is_some(),
                    "Project is the original candidate exact task"
                );
                let calls = reducer_invocations();
                task.drive().await.unwrap();
                assert_eq!(reducer_invocations(), calls);
                step = session.continue_reference_prepared(prepared).unwrap();
            }
            other => return other,
        }
    }
}

#[test]
fn maintenance_is_preterminal_and_revalidates_original_cid_expected_and_source() {
    pollster::block_on(async {
        use super::ReferencePrepareStep;
        let mut f = Fixture::new().await;
        let saved_catalog = serde_json::to_value(&f.session.state.catalog).unwrap();
        let mut deferred = None;
        // Exercise the actual production threshold/visit-exhausted seam. No
        // pending counter, budget, quota root or maintenance flag is forged.
        for value in 1..=300 {
            let original = f.request(f.a, value).await;
            let before = serde_json::to_value(&f.session.state).unwrap();
            let history = f.session.history.clone();
            let cursor = f.session.edit_cursor();
            let step = f.session.reference_prepare_step(&original).unwrap();
            match finish_owned_projection_steps(&mut f.session, step).await {
                ReferencePrepareStep::Resource { .. }
                | ReferencePrepareStep::History { .. }
                | ReferencePrepareStep::Project { .. } => {
                    unreachable!("owned resource/history/projection was resolved")
                }
                ReferencePrepareStep::Ready(plan) => {
                    assert_eq!(plan.reference_request(), Some(&original));
                    assert_eq!(plan.expected_edit(), original.expected);
                    assert_eq!(
                        plan.expected_published_revision(),
                        original.command.expected_revision
                    );
                    let result = f.session.apply_prepared_session_edit(plan).await;
                    assert_eq!(
                        result.status,
                        ProjectSessionEditStatus::AcceptedInSession,
                        "{result:?}"
                    );
                    assert_eq!(result.command_id, original.command.command_id);
                    assert_eq!(result.from, original.expected);
                    assert_eq!(result.to.seq, original.expected.seq + 1);
                }
                ReferencePrepareStep::Maintenance { ticket, prepared } => {
                    assert_eq!(ticket.command_id, original.command.command_id);
                    assert!(f.session.reference_cached_edit(&original).is_none());
                    assert!(
                        !f.session
                            .edit_receipts
                            .contains_key(&original.command.command_id)
                    );
                    assert!(
                        !f.session
                            .accepted_edit_ids
                            .contains(&original.command.command_id)
                    );
                    assert_eq!(serde_json::to_value(&f.session.state).unwrap(), before);
                    assert_eq!(f.session.edit_cursor(), cursor);
                    assert_same_history(&history, &f.session.history);
                    f.session
                        .validate_reference_maintenance(&ticket, &original)
                        .unwrap();
                    if let Some(plan) = &prepared {
                        assert_eq!(plan.reference_request(), Some(&original));
                    }
                    deferred = Some((original, ticket, prepared));
                    break;
                }
            }
        }
        let (original, ticket, prepared) = deferred.expect("actual small-event maintenance must occur by production 256 uncovered ordinal boundary");
        let before = serde_json::to_value(&f.session.state).unwrap();
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let mut foreign = original.clone();
        foreign.command.command_id = SystemIdGenerator.generate();
        assert_eq!(
            f.session
                .validate_reference_maintenance(&ticket, &foreign)
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        let mut altered = original.clone();
        altered.command.label.push_str(" altered");
        assert_eq!(
            f.session
                .validate_reference_maintenance(&ticket, &altered)
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        let mut stale_expected = original.clone();
        stale_expected.expected.seq += 1;
        assert_eq!(
            f.session
                .validate_reference_maintenance(&ticket, &stale_expected)
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert!(f.session.reference_cached_edit(&original).is_none());
        // Same original worker and source. Maintenance is not a hand-written
        // checkpoint, a Save, another author command, or a refreshed request.
        let frozen = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .expect("real pending prefix");
        let job = frozen.prepare().unwrap();
        job.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(job).unwrap();
        f.session
            .validate_reference_maintenance(&ticket, &original)
            .unwrap();
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), before);
        assert_eq!(
            serde_json::to_value(&f.session.state.catalog).unwrap(),
            saved_catalog
        );
        assert_same_history(&history, &f.session.history);
        assert!(f.session.reference_cached_edit(&original).is_none());
        let plan = match prepared {
            Some(plan) => plan, // Never discard/re-plan a genuine original candidate.
            None => {
                let mut ready = None;
                // The real facade permits multiple bounded worker prefixes.
                // Each step still has the same original source/CID/expected;
                // this is not an author command retry or cached rejection.
                for _ in 0..=256 {
                    f.session
                        .validate_reference_maintenance(&ticket, &original)
                        .unwrap();
                    assert!(f.session.reference_cached_edit(&original).is_none());
                    let step = f.session.reference_prepare_step(&original).unwrap();
                    match finish_owned_projection_steps(&mut f.session, step).await {
                        ReferencePrepareStep::Resource { .. }
                        | ReferencePrepareStep::History { .. }
                        | ReferencePrepareStep::Project { .. } => {
                            unreachable!("owned resource/history/projection was resolved")
                        }
                        ReferencePrepareStep::Ready(plan) => {
                            ready = Some(plan);
                            break;
                        }
                        ReferencePrepareStep::Maintenance {
                            ticket: next_ticket,
                            prepared: candidate,
                        } => {
                            f.session
                                .validate_reference_maintenance(&next_ticket, &original)
                                .unwrap();
                            let snapshot = f
                                .session
                                .freeze_recovery_batch()
                                .unwrap()
                                .expect("maintenance must retain actual work");
                            let job = snapshot.prepare().unwrap();
                            job.persist(&f.session.storage).await.unwrap();
                            f.session.ack_recovery_batch(job).unwrap();
                            f.session
                                .validate_reference_maintenance(&ticket, &original)
                                .unwrap();
                            assert_eq!(f.session.edit_cursor(), cursor);
                            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), before);
                            assert_same_history(&history, &f.session.history);
                            if let Some(candidate) = candidate {
                                ready = Some(candidate);
                                break;
                            }
                        }
                    }
                }
                ready.expect(
                    "bounded original maintenance did not make the original candidate ready",
                )
            }
        };
        assert_eq!(plan.reference_request(), Some(&original));
        assert_eq!(plan.expected_edit(), original.expected);
        assert_eq!(
            plan.expected_published_revision(),
            original.command.expected_revision
        );
        let accepted = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        assert_eq!(accepted.command_id, original.command.command_id);
        assert_eq!(accepted.from, original.expected);
        assert_eq!(accepted.to.seq, original.expected.seq + 1);
        assert_eq!(
            f.session.edit_receipts[&original.command.command_id].0,
            original
        );
        assert_eq!(
            f.session.edit_receipts[&original.command.command_id].1,
            accepted
        );
        f.assert_b_unchanged().await;

        // A genuine later author action invalidates the old maintenance source;
        // it must yield Conflict, not refresh the original expected/source.
        let mut changed = Fixture::new().await;
        let prefix = changed.request(changed.a, 1).await;
        changed.accept(&prefix).await;
        let stale = changed.request(changed.a, 3).await;
        let ticket = changed
            .session
            .capture_reference_maintenance(&stale)
            .unwrap();
        let snapshot = changed.session.freeze_recovery_batch().unwrap().unwrap();
        let job = snapshot.prepare().unwrap();
        job.persist(&changed.session.storage).await.unwrap();
        changed.session.ack_recovery_batch(job).unwrap();
        changed
            .session
            .validate_reference_maintenance(&ticket, &stale)
            .unwrap();
        let actual = changed.request(changed.a, 2).await;
        changed.accept(&actual).await;
        let after_author = serde_json::to_value(&changed.session.state).unwrap();
        let after_history = changed.session.history.clone();
        let conflict = changed
            .session
            .validate_reference_maintenance(&ticket, &stale)
            .unwrap_err();
        assert_eq!(conflict.code, ProjectErrorCode::RevisionConflict);
        assert!(
            !changed
                .session
                .edit_receipts
                .contains_key(&stale.command.command_id)
        );
        assert!(
            !changed
                .session
                .accepted_edit_ids
                .contains(&stale.command.command_id)
        );
        assert_eq!(
            serde_json::to_value(&changed.session.state).unwrap(),
            after_author
        );
        assert_same_history(&after_history, &changed.session.history);
        assert_eq!(
            changed.session.edit_receipts[&actual.command.command_id].0,
            actual
        );
        changed.assert_b_unchanged().await;
    });
}

#[test]
fn prepared_redo_reused_payload_survives_original_prefix_ack_without_replan() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original_a0 = f
            .author(f.a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .to_vec();
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        let original_a1 = f
            .author(f.a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .to_vec();
        let original_entry = f.session.history.clone();
        let n = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .expect("actual original A1 prefix");
        let prepared_prefix = frozen.prepare().unwrap();
        let history_request =
            |session: &Session, command: ProjectCommand| ProjectSessionEditRequest {
                expected: session.edit_cursor(),
                command: ProjectCommandRequest {
                    command_id: SystemIdGenerator.generate(),
                    expected_revision: session.revision(),
                    principal: f.principal.clone(),
                    label: "R1a original history interleave".into(),
                    merge_key: None,
                    dry_run: false,
                    command,
                },
            };
        let undo = history_request(&f.session, ProjectCommand::Undo);
        let undone = f.session.accept_in_session(&undo).await;
        assert_eq!(
            undone.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{undone:?}"
        );
        assert_eq!(undone.command_id, undo.command.command_id);
        assert_eq!(
            f.author(f.a).await.bytes.materialize(MAX as usize).unwrap(),
            original_a0.as_slice()
        );
        let redo = history_request(&f.session, ProjectCommand::Redo);
        let source = serde_json::to_value(&f.session.state).unwrap();
        let source_history = f.session.history.clone();
        let source_cursor = f.session.edit_cursor();
        let plan = f.session.prepare_session_edit(&redo).await.unwrap();
        assert_eq!(plan.reference_request(), Some(&redo));
        assert_eq!(plan.expected_edit(), redo.expected);
        assert_eq!(
            plan.expected_published_revision(),
            redo.command.expected_revision
        );
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), source);
        assert_same_history(&source_history, &f.session.history);
        assert!(
            !f.session
                .edit_receipts
                .contains_key(&redo.command.command_id)
        );
        let prefix_buffers: BTreeSet<_> = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .pending
            .objects
            .keys()
            .copied()
            .collect();
        // Publish/ACK the already frozen N after the genuine Redo plan has
        // captured its source. This changes only persistence, not author A0.
        prepared_prefix.persist(&f.session.storage).await.unwrap();
        assert_eq!(
            f.session.ack_recovery_batch(prepared_prefix).unwrap(),
            n.seq
        );
        assert_eq!(f.session.edit_cursor(), source_cursor);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), source);
        assert_same_history(&source_history, &f.session.history);
        let pending_after_ack = &f.session.reference.as_ref().unwrap().pending.objects;
        assert!(
            prefix_buffers
                .iter()
                .any(|hash| !pending_after_ack.contains_key(hash)),
            "interleaving must actually release at least one original prefix buffer"
        );
        let pending = f.session.reference.as_ref().unwrap();
        let exact_after_ack: u64 = pending
            .pending
            .objects
            .values()
            .map(|bytes| bytes.len() as u64)
            .sum();
        assert_eq!(
            pending.pending_bytes, exact_after_ack,
            "exact payload after original prefix ACK"
        );
        // Consume the exact original plan once. No new CID, expected cursor,
        // source refresh, prepare, or replayed author command is permitted here.
        let redone = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            redone.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{redone:?}"
        );
        assert_eq!(redone.command_id, redo.command.command_id);
        assert_eq!(redone.from, redo.expected);
        assert_eq!(redone.to.seq, redo.expected.seq + 1);
        assert_eq!(f.session.edit_receipts[&redo.command.command_id].0, redo);
        assert_eq!(f.session.edit_receipts[&redo.command.command_id].1, redone);
        assert_eq!(
            f.author(f.a).await.bytes.materialize(MAX as usize).unwrap(),
            original_a1.as_slice()
        );
        let (before_entries, before_redo) = original_entry.entries_for_backup();
        let (after_entries, after_redo) = f.session.history.entries_for_backup();
        assert_eq!(before_entries.len(), after_entries.len());
        assert_eq!(before_redo.len(), after_redo.len());
        for (before, after) in before_entries.into_iter().zip(after_entries) {
            assert_eq!(before.id, after.id);
            assert!(
                std::ptr::eq(before, after),
                "Redo must retain the original immutable EntryArc"
            );
        }
        let pending = f.session.reference.as_ref().unwrap();
        let exact_after_redo: u64 = pending
            .pending
            .objects
            .values()
            .map(|bytes| bytes.len() as u64)
            .sum();
        assert_eq!(
            pending.pending_bytes, exact_after_redo,
            "prepared reuse after ACK must recalculate actual newly owned payload"
        );
        let history = f.session.history.clone();
        let ids = |history: &db::OperationHistory<ProjectChangeSet>| {
            let (undo, redo) = history.entries_for_backup();
            (
                undo.into_iter().map(|entry| entry.id).collect::<Vec<_>>(),
                redo.into_iter().map(|entry| entry.id).collect::<Vec<_>>(),
            )
        };
        let expected_ids = ids(&history);
        let expected_cursor = f.session.edit_cursor();
        let expected_catalog = serde_json::to_value(&f.session.state.catalog).unwrap();
        assert_eq!(
            f.session.flush_recovery().await.unwrap(),
            expected_cursor.seq
        );
        assert!(reservations(&f.session).is_empty());
        assert!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .pending
                .objects
                .is_empty()
        );
        assert_eq!(f.session.reference.as_ref().unwrap().pending_bytes, 0);
        assert_same_history(&history, &f.session.history);
        f.assert_b_unchanged().await;
        let Fixture {
            _temp,
            root,
            session,
            principal,
            a,
            b,
            original_b,
        } = f;
        drop(session);
        let workspace = db::ProjectWorkspace::open(&root).unwrap();
        let project = workspace.manifest().project_id;
        let lease = Arc::new(Mutex::new(
            ProjectWriteLease::acquire(workspace.layout(), project).unwrap(),
        ));
        let guard = ProjectReferenceWriterGuard::native(lease);
        let reopened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&root),
            ProjectAccessMode::Writable,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            Some(guard),
        )
        .await
        .unwrap();
        assert_eq!(reopened.edit_cursor(), expected_cursor);
        assert_eq!(ids(&reopened.history), expected_ids);
        assert_eq!(
            serde_json::to_value(&reopened.state.catalog).unwrap(),
            expected_catalog
        );
        assert_eq!(
            reopened
                .read_domain_document(&principal, a)
                .await
                .unwrap()
                .bytes
                .materialize(MAX as usize)
                .unwrap(),
            original_a1.as_slice()
        );
        assert_eq!(
            reopened
                .read_domain_document(&principal, b)
                .await
                .unwrap()
                .bytes
                .materialize(MAX as usize)
                .unwrap(),
            original_b.as_slice()
        );
        assert!(reopened.state.working_copies[&a].dirty);
        assert!(!reopened.state.working_copies[&b].dirty);
        drop(reopened);
        drop(_temp);
    });
}

#[test]
fn late_same_flight_ack_joins_confirmed_frontier_without_retiring_same_cursor_tail() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let p = f.request(f.a, 1).await;
        f.accept(&p).await;
        let p_cursor = f.session.edit_cursor();
        let prepared_p_a = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let q = f.request(f.a, 2).await;
        f.accept(&q).await;
        let n = f.session.edit_cursor();
        assert!(p_cursor.seq < n.seq);
        let target_n = f.session.recovery_flush_target();
        // B joins the actual still-active P while holding its own request's N.
        // Both values come from freeze/prepare, never a cloned/forged Prepared.
        let prepared_p_b = f
            .session
            .freeze_recovery_batch_through(&target_n)
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        prepared_p_a.persist(&f.session.storage).await.unwrap();
        assert_eq!(
            f.session.ack_recovery_batch(prepared_p_a).unwrap(),
            p_cursor.seq
        );
        assert!(!f.session.recovery_flush_reached(&target_n).unwrap());
        let prepared_q = f
            .session
            .freeze_recovery_batch_through(&target_n)
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let tail = f.request(f.a, 3).await;
        f.accept(&tail).await;
        let m = f.session.edit_cursor();
        let noop = f.request(f.a, 3).await;
        let before_noop = f.session.history.clone();
        let accepted_noop = f.session.accept_in_session(&noop).await;
        assert_eq!(
            accepted_noop.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(accepted_noop.command_id, noop.command.command_id);
        assert_eq!(accepted_noop.from, m);
        assert_eq!(accepted_noop.to, m);
        assert_same_history(&before_noop, &f.session.history);
        prepared_q.persist(&f.session.storage).await.unwrap();
        assert_eq!(f.session.ack_recovery_batch(prepared_q).unwrap(), n.seq);
        assert_eq!(f.session.recovery_synced_seq, n.seq);
        assert!(f.session.recovery_flush_reached(&target_n).unwrap());
        let pending_tail = reservations(&f.session);
        assert_eq!(pending_tail.len(), 2);
        assert_eq!(pending_tail[0].cursor, pending_tail[1].cursor);
        assert!(pending_tail[0].sequence < pending_tail[1].sequence);
        let runtime = f.session.reference.as_ref().unwrap();
        assert_eq!(runtime.head.head.root_view.last_sequence, 2);
        assert_eq!(runtime.sequence, 4);
        let confirmed = runtime.head.bytes.clone();
        let author = serde_json::to_value(&f.session.state).unwrap();
        let history = f.session.history.clone();
        // P was confirmed earlier, Q is the actual current confirmed frontier.
        // A late observer must return the joined known watermark, not its N/M
        // request target or an old P cursor, and must not refund P twice.
        assert_eq!(f.session.ack_recovery_batch(prepared_p_b).unwrap(), n.seq);
        assert_eq!(f.session.recovery_synced_seq, n.seq);
        assert_eq!(
            f.session.reference.as_ref().unwrap().head.bytes.as_ref(),
            confirmed.as_ref()
        );
        assert_eq!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .head
                .head
                .root_view
                .last_sequence,
            2
        );
        assert_eq!(f.session.edit_cursor(), m);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_same_history(&history, &f.session.history);
        assert_same_tickets(&pending_tail, &reservations(&f.session));
        for original in [&p, &q, &tail, &noop] {
            assert_eq!(
                &f.session.edit_receipts[&original.command.command_id].0,
                original
            );
            assert_eq!(
                f.session.edit_receipts[&original.command.command_id]
                    .1
                    .status,
                ProjectSessionEditStatus::AcceptedInSession
            );
        }
        // The public Core flush now drains the still-owned tail including its
        // same-cursor no-op ordinal. The next call is genuinely empty and must
        // return the already confirmed watermark instead of zero or old P.
        assert_eq!(f.session.flush_recovery().await.unwrap(), m.seq);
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
        assert!(reservations(&f.session).is_empty());
        assert_eq!(f.session.flush_recovery().await.unwrap(), m.seq);
        assert_eq!(f.session.recovery_synced_seq, m.seq);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_same_history(&history, &f.session.history);
        f.assert_b_unchanged().await;
    });
}

#[test]
fn old_ack_is_rejected_by_real_foreign_session_and_real_foreign_epoch() {
    pollster::block_on(async {
        let mut original = Fixture::new().await;
        let edit = original.request(original.a, 1).await;
        original.accept(&edit).await;
        let p_a = original
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let p_other_session = original
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let p_other_epoch = original
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        p_a.persist(&original.session.storage).await.unwrap();
        original.session.ack_recovery_batch(p_a).unwrap();
        let project = original.session.state.catalog.project_id;
        let epoch = original.session.edit_cursor().session;
        // Real readonly cold Session over the same formally created Fs project:
        // same project and epoch do not grant this new lane the old ACK. The
        // old writer remains legitimately leased; no competing writer is made.
        let mut reader = ProjectResourceSession::open_with_domains(
            FaultFs::new(&original.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(reader.state.catalog.project_id, project);
        assert_eq!(reader.edit_cursor().session, epoch);
        let before_watermark = reader.recovery_synced_seq;
        let before_head = reader.reference.as_ref().unwrap().head.bytes.clone();
        let before_state = serde_json::to_value(&reader.state).unwrap();
        let before_history = reader.history.clone();
        assert!(reader.ack_recovery_batch(p_other_session).is_err());
        assert_eq!(reader.recovery_synced_seq, before_watermark);
        assert_eq!(
            reader.reference.as_ref().unwrap().head.bytes.as_ref(),
            before_head.as_ref()
        );
        assert_eq!(serde_json::to_value(&reader.state).unwrap(), before_state);
        assert_same_history(&before_history, &reader.history);

        // A second formal project provides a genuine independently generated
        // Session/epoch, not a fake same-project large integer watermark. This
        // is explicitly not a claim about same-project epoch rotation.
        let mut foreign = Fixture::new().await;
        assert_ne!(foreign.session.edit_cursor().session, epoch);
        assert_ne!(foreign.session.state.catalog.project_id, project);
        let one = foreign.request(foreign.a, 1).await;
        foreign.accept(&one).await;
        let two = foreign.request(foreign.a, 2).await;
        foreign.accept(&two).await;
        foreign.session.flush_recovery().await.unwrap();
        let watermark = foreign.session.recovery_synced_seq;
        assert_eq!(watermark, foreign.session.edit_cursor().seq);
        let head = foreign
            .session
            .reference
            .as_ref()
            .unwrap()
            .head
            .bytes
            .clone();
        let state = serde_json::to_value(&foreign.session.state).unwrap();
        let history = foreign.session.history.clone();
        assert!(foreign.session.ack_recovery_batch(p_other_epoch).is_err());
        assert_eq!(foreign.session.recovery_synced_seq, watermark);
        assert_eq!(
            foreign
                .session
                .reference
                .as_ref()
                .unwrap()
                .head
                .bytes
                .as_ref(),
            head.as_ref()
        );
        assert_eq!(serde_json::to_value(&foreign.session.state).unwrap(), state);
        assert_same_history(&history, &foreign.session.history);
        foreign.assert_b_unchanged().await;
    });
}

// R1b 来源合同：真实 Session、原计划与正式发布边界，不伪造盘面或修改预算。
fn source_pair(
    session: &Session,
) -> (
    crate::reference_format::LiveSource,
    Option<crate::reference_format::ProjectionSource>,
) {
    let runtime = session.reference.as_ref().unwrap();
    (runtime.live_source(), runtime.projection_source())
}
fn source_save_request(f: &Fixture) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: f.session.revision(),
        principal: f.principal.clone(),
        label: "R1b source Save".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::SaveAll,
    }
}
#[test]
fn live_source_same_cursor_result_only_invalidates_original_edit_maintenance_and_noop_save() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original = f.request(f.a, 1).await;
        let plan = f.session.prepare_session_edit(&original).await.unwrap();
        let ticket = f.session.capture_reference_maintenance(&original).unwrap();
        let save_request = source_save_request(&f);
        let save = f
            .session
            .prepare_session_save(&save_request, f.session.edit_cursor())
            .await
            .unwrap();
        let before = source_pair(&f.session);
        let history = f.session.history.clone();
        let author = serde_json::to_value(&f.session.state).unwrap();
        let noop = f.request(f.a, 0).await;
        let result = f.session.accept_in_session(&noop).await;
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(result.from, result.to);
        assert_eq!(result.to, original.expected);
        assert_same_history(&history, &f.session.history);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert_ne!(source_pair(&f.session).0, before.0);
        assert_ne!(source_pair(&f.session).1, before.1);
        let conflict = f
            .session
            .validate_reference_maintenance(&ticket, &original)
            .unwrap_err();
        assert_eq!(conflict.code, ProjectErrorCode::RevisionConflict);
        let rejected = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(rejected.status, ProjectSessionEditStatus::Conflict);
        let rejected_save = f
            .session
            .freeze_prepared_session_save(save)
            .err()
            .expect("old no-op Save cannot silently validate against newer ResultOnly");
        assert!(
            rejected_save
                .command
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::RevisionConflict)
        );
        assert_same_history(&history, &f.session.history);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), author);
        assert!(
            !f.session
                .accepted_edit_ids
                .contains(&original.command.command_id)
        );
        f.assert_b_unchanged().await;
    });
}
#[test]
fn live_and_projection_sources_survive_ordinary_ack_and_exact_coverage_checkpoint() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        // 接受N后没有伪造的current StateRoot；先用正式只读准备解析原N。
        assert!(source_pair(&f.session).1.is_none());
        let review_request = source_save_request(&f);
        let review = f
            .session
            .prepare_session_save(&review_request, f.session.edit_cursor())
            .await
            .unwrap();
        drop(review);
        let original = f.request(f.a, 2).await;
        let plan = f.session.prepare_session_edit(&original).await.unwrap();
        let ticket = f.session.capture_reference_maintenance(&original).unwrap();
        let before = source_pair(&f.session);
        assert!(before.1.as_ref().unwrap().previous_frame.is_some());
        let ordinary = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        ordinary.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(ordinary).unwrap();
        assert_eq!(source_pair(&f.session), before);
        f.session
            .validate_reference_maintenance(&ticket, &original)
            .unwrap();
        // 正式显式维护入口生成真实 coverage CP，不修改生产阈值。
        f.session.request_reference_maintenance().unwrap();
        let checkpoint = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        checkpoint.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(checkpoint).unwrap();
        let runtime = f.session.reference.as_ref().unwrap();
        assert_eq!(
            runtime.head.head.root_view.covered_sequence,
            runtime.sequence
        );
        assert!(runtime.latest_frame.is_none());
        assert_eq!(
            runtime.head.head.root_view.covered_frame_id,
            before.1.as_ref().unwrap().previous_frame
        );
        assert_eq!(
            source_pair(&f.session),
            before,
            "current coverage preserves exact root and effective predecessor; no representation rebase is claimed"
        );
        f.session
            .validate_reference_maintenance(&ticket, &original)
            .unwrap();
        let accepted = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        assert_eq!(accepted.command_id, original.command.command_id);
        assert_eq!(accepted.from, original.expected);
        f.session.flush_recovery().await.unwrap();
        f.assert_b_unchanged().await;
    });
}
#[test]
fn live_source_distinguishes_real_cold_reader_lane_and_foreign_epoch() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        f.session.flush_recovery().await.unwrap();
        let original = source_pair(&f.session);
        let reader = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(reader.edit_cursor(), f.session.edit_cursor());
        assert_eq!(
            reader.state.catalog.project_id,
            f.session.state.catalog.project_id
        );
        assert_eq!(
            source_pair(&reader).1,
            original.1,
            "same disk projection does not confer owning lane identity"
        );
        assert_ne!(source_pair(&reader).0, original.0);
        let foreign = Fixture::new().await;
        assert_ne!(
            foreign.session.edit_cursor().session,
            f.session.edit_cursor().session
        );
        assert_ne!(source_pair(&foreign.session).0, original.0);
    });
}
#[test]
fn live_source_save_n_preserves_actual_tail_and_exact_saved_projection_on_cold_open() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        let n = f.session.edit_cursor();
        let source_n = source_pair(&f.session);
        let request = source_save_request(&f);
        let plan = f.session.prepare_session_save(&request, n).await.unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let tail = f.request(f.a, 2).await;
        f.accept(&tail).await;
        let m = f.session.edit_cursor();
        let source_m = source_pair(&f.session);
        let noop = f.request(f.a, 2).await;
        let nooped = f.session.accept_in_session(&noop).await;
        assert_eq!(nooped.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(nooped.to, m);
        let after_noop = source_pair(&f.session);
        assert_ne!(source_m.0, after_noop.0);
        assert_ne!(source_n.0, after_noop.0);
        let storage = f.session.storage.clone();
        let completed = frozen.publish(&storage).await;
        let saved = f.session.complete_session_save(completed);
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(saved.saved_through, n);
        assert_eq!(f.session.edit_cursor(), m);
        assert_ne!(
            source_pair(&f.session).0,
            after_noop.0,
            "Save has its own event ordinal without advancing author cursor"
        );
        let saved_revision = f.session.reference.as_ref().unwrap().selections[&f.a].revision;
        for session in [
            &f.session,
            &ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(Adapter)],
                None,
            )
            .await
            .unwrap(),
        ] {
            let author = session
                .read_domain_document(&f.principal, f.a)
                .await
                .unwrap();
            assert_eq!(
                Body::checked(author.bytes.materialize(MAX as usize).unwrap())
                    .unwrap()
                    .value,
                2
            );
            assert!(author.dirty);
            let saved = session
                .read_saved_author_document(
                    &f.principal,
                    &ProjectSavedAuthorDocumentRequest {
                        project: session.state.catalog.project_id,
                        asset: f.a,
                        revision: saved_revision,
                        expected_project_revision: session.revision(),
                        max_bytes: MAX,
                    },
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            assert_eq!(Body::checked(&saved.bytes).unwrap().value, 1);
            assert_eq!(session.edit_cursor(), m);
        }
        f.assert_b_unchanged().await;
    });
}

#[path = "reference_deferred_projection_tests.rs"]
mod reference_deferred_projection_tests;

#[path = "reference_history_admission_tests.rs"]
mod reference_history_admission_tests;

#[path = "reference_history_more_ack_tests.rs"]
mod reference_history_more_ack_tests;

#[path = "reference_history_cold_receipt_order_tests.rs"]
mod reference_history_cold_receipt_order_tests;

#[path = "reference_actual_objects_tests.rs"]
mod reference_actual_objects_tests;

#[path = "reference_publication_fault_tests.rs"]
mod reference_publication_fault_tests;

#[path = "reference_publication_fence_tests.rs"]
mod reference_publication_fence_tests;

#[path = "reference_result_safety_tests.rs"]
mod reference_result_safety_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_settings_tests.rs"]
mod reference_settings_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_folders_tests.rs"]
mod reference_folders_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_folder_moves_tests.rs"]
mod reference_folder_moves_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_folder_trash_tests.rs"]
mod reference_folder_trash_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_asset_paths_tests.rs"]
mod reference_asset_paths_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_resource_lifecycle_tests.rs"]
mod reference_resource_lifecycle_tests;

#[path = "reference_domain_full_tests.rs"]
mod reference_domain_full_tests;

#[cfg(not(target_arch = "wasm32"))]
#[path = "reference_domain_resource_tests.rs"]
mod reference_domain_resource_tests;

#[path = "reference_format/load_transition_reuse_integration_tests.rs"]
mod cold_transition_reuse_integration_tests;
