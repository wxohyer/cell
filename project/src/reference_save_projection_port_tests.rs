//! R1b-B：同一个正式 Native/Web Port 在 owned projection More 等待中必须可用。
//! 只在测试构建注册项目专属 gate；真实 Fs/IDB、生命周期与授权 Port 均不替换。
#[cfg(target_arch = "wasm32")]
#[path = "reference_save_preparing_port_tests.rs"]
pub(crate) mod preparing_port_tests;
#[path = "reference_history_admission_port_tests.rs"]
pub(crate) mod reference_history_admission_port_tests;
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    task::{Context, Poll, Waker},
    time::Duration,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::*;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test_configure!(run_in_browser);

// 与 reference_pending_projection_tests 共用同一严格测试领域合同；仅测试夹具，
// 不新增生产 profile 或格式。原夹具包含 Native FaultFs，不能整体挂到 wasm。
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
    ) -> std::result::Result<&'static [&'static str], ProjectCommandError> {
        if schema != WORKING {
            return Err(bad());
        }
        delta(owner, value)?;
        Ok(&[])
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

#[derive(Default)]
struct TurnState {
    entered: bool,
    released: bool,
    waiter: Option<Waker>,
}
type TurnMap = BTreeMap<db::ProjectId, Arc<Mutex<TurnState>>>;
static TURN_GATES: OnceLock<Mutex<TurnMap>> = OnceLock::new();
fn turn_gates() -> &'static Mutex<TurnMap> {
    TURN_GATES.get_or_init(Default::default)
}
struct ProjectionGate {
    project: db::ProjectId,
    state: Arc<Mutex<TurnState>>,
}
impl ProjectionGate {
    fn arm(project: db::ProjectId) -> Self {
        let state = Arc::new(Mutex::new(TurnState::default()));
        assert!(
            turn_gates()
                .lock()
                .unwrap()
                .insert(project, state.clone())
                .is_none()
        );
        Self { project, state }
    }
    fn entered(&self) -> bool {
        self.state.lock().unwrap().entered
    }
    fn release(&self) {
        let wake = {
            let mut state = self.state.lock().unwrap();
            state.released = true;
            state.waiter.take()
        };
        if let Some(wake) = wake {
            wake.wake();
        }
    }
}
impl Drop for ProjectionGate {
    fn drop(&mut self) {
        self.release();
        turn_gates().lock().unwrap().remove(&self.project);
    }
}

/// Core 仅在真实 projection More 后调用；无已注册项目时立即返回。
/// callback 自身不持有 Core Mutex、Web ResourceOperation 或借用。
pub(crate) async fn projection_turn_gate(project: db::ProjectId) {
    let state = turn_gates().lock().unwrap().get(&project).cloned();
    let Some(state) = state else {
        return;
    };
    std::future::poll_fn(|cx| {
        let mut state = state.lock().unwrap();
        state.entered = true;
        if state.released {
            Poll::Ready(())
        } else {
            state.waiter = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
}

// 真实浏览器 task turn 让 IDB 请求完成；单纯反复 self-wake 会饿死 IDB 事件。
#[cfg(target_arch = "wasm32")]
async fn host_turn() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}
#[cfg(not(target_arch = "wasm32"))]
async fn host_turn() {
    std::thread::sleep(Duration::from_millis(1));
}

async fn reach_exact_more<F: Future + ?Sized>(mut save: Pin<&mut F>, gate: &ProjectionGate) {
    let started = web_time::Instant::now();
    loop {
        // 手动推进的是原 future；不重建请求、不刷新 cursor。Pending 只有 gate.entered
        // 才算成功，IDB/线程/首个普通 Pending 都不能冒充投影让步证据。
        let polled = save.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(
            polled.is_pending(),
            "Save finished before a real projection More gate"
        );
        if gate.entered() {
            assert!(
                save.as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
                    .is_pending()
            );
            return;
        }
        if started.elapsed() > Duration::from_secs(15) {
            gate.release();
            panic!("real Port never reached the exact projection More gate within 15 seconds");
        }
        host_turn().await;
    }
}

// 后续也沿同一 future 有界消费，避免已释放 gate 后另一个非预期 Pending 无限等待。
async fn finish_bounded<F: Future + ?Sized>(mut operation: Pin<&mut F>) -> F::Output {
    let started = web_time::Instant::now();
    loop {
        if let Poll::Ready(value) = operation
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            return value;
        }
        assert!(
            started.elapsed() <= Duration::from_secs(15),
            "actual Port did not complete within 15 seconds"
        );
        host_turn().await;
    }
}

struct PortFixture {
    // 保留原 Provider 与同一 Port 生命周期，不重开 Core、不替换存储。
    _provider: ProjectStoreProviderHandle,
    session: ProjectSessionHandle,
    a: AssetId,
    b: AssetId,
    original_b: Vec<u8>,
    #[cfg(not(target_arch = "wasm32"))]
    _temp: tempfile::TempDir,
}
impl PortFixture {
    async fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let (temp, provider, locator) = {
            let artifacts = std::path::Path::new(
                "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r2-saved/port-tests",
            );
            std::fs::create_dir_all(artifacts).unwrap();
            let temp = tempfile::Builder::new()
                .prefix("actual-fs-")
                .tempdir_in(artifacts)
                .unwrap();
            let provider: ProjectStoreProviderHandle = Arc::new(
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user-state")),
            );
            let locator = Some(ProjectLocator::DesktopPath(
                temp.path().join("projection.cell"),
            ));
            (temp, provider, locator)
        };
        #[cfg(target_arch = "wasm32")]
        let (provider, locator): (ProjectStoreProviderHandle, Option<ProjectLocator>) = (
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap()),
            None,
        );
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        provider
            .register_creation_template(Arc::new(Template))
            .unwrap();
        let session = ProjectLifecycleCommands::trusted_local(provider.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "R1b real Port projection gate".into(),
                    locator,
                },
                PROFILE.into(),
            ))
            .await
            .into_session()
            .expect("formal lifecycle must return the actual platform Port");
        let catalog = session.current_catalog().unwrap();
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
        let original_b = read_body(session.as_ref(), b)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .to_vec();
        Self {
            _provider: provider,
            session,
            a,
            b,
            original_b,
            #[cfg(not(target_arch = "wasm32"))]
            _temp: temp,
        }
    }
}
// 额外记录真实持久 Head；它不替代上面的同 Port 授权读探针。
async fn physical_head(f: &PortFixture) -> Vec<u8> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read(
            f._temp
                .path()
                .join("projection.cell")
                .join(crate::publication::PROJECT_HEAD_PATH),
        )
        .unwrap()
    }
    #[cfg(target_arch = "wasm32")]
    {
        use cell_storage::{AsyncStorage, StorageScheme, VirtualPath, WebHybridStorage};
        let storage = WebHybridStorage::open(&super::project_database_name(
            f.session.manifest().project_id,
        ))
        .await
        .unwrap();
        storage
            .read_async(
                &VirtualPath::new(
                    StorageScheme::Project,
                    crate::publication::PROJECT_HEAD_PATH,
                )
                .unwrap(),
                &OperationContext::default(),
            )
            .await
            .unwrap()
    }
}

async fn read_body(session: &dyn ProjectSessionPort, asset: AssetId) -> ProjectWorkingCopy {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: MAX,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .document
}
fn scalar_command(owner: AssetId, document: &ProjectWorkingCopy, next: u64) -> ProjectCommand {
    let before = Body::checked(document.bytes.materialize(MAX as usize).unwrap())
        .unwrap()
        .value;
    ProjectCommand::ApplySemanticAction {
        asset: owner,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: target(owner),
            operation: OP.parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "scalar.before".parse().unwrap(),
                    SemanticValue::Integer(before as i64),
                ),
                (
                    "scalar.after".parse().unwrap(),
                    SemanticValue::Integer(next as i64),
                ),
            ]),
            expected_revision: Some(document.revision),
            dry_run: false,
        },
    }
}
async fn accept_value(
    session: &dyn ProjectSessionPort,
    asset: AssetId,
    document: &ProjectWorkingCopy,
    next: u64,
) -> ProjectSessionEditResult {
    let cid = SystemIdGenerator.generate();
    let cursor = session.edit_cursor().unwrap();
    let accepted = session
        .accept_session_edit(
            cid,
            scalar_command(asset, document, next),
            "Port gate author edit".into(),
            session.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(
        accepted.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{accepted:?}"
    );
    assert_eq!(accepted.command_id, cid);
    assert_eq!(accepted.from, cursor);
    assert_eq!(accepted.to.seq, cursor.seq + 1);
    accepted
}

#[derive(Clone, Copy, Debug)]
enum SaveEntry {
    Reviewed,
    All,
    Document,
}
enum SaveOutcome {
    Reviewed(ProjectPreparedSessionSave),
    Published(ProjectSessionSaveResult),
}
fn start_save(
    session: &dyn ProjectSessionPort,
    entry: SaveEntry,
    asset: AssetId,
    cid: ProjectCommandId,
    revision: ProjectRevision,
    cursor: ProjectEditCursor,
) -> ProjectSessionFuture<'_, SaveOutcome> {
    Box::pin(async move {
        let label = "R1b original gated save".to_owned();
        match entry {
            SaveEntry::Reviewed => session
                .prepare_session_save_scoped_with_history(
                    cid,
                    ProjectSessionSaveScope::Document(asset),
                    ProjectSessionSaveHistory::Checkpoint,
                    label,
                    revision,
                    cursor,
                )
                .await
                .map(SaveOutcome::Reviewed),
            SaveEntry::All => session
                .save_all_session_edits_with_history(
                    cid,
                    label,
                    revision,
                    cursor,
                    ProjectSessionSaveHistory::Checkpoint,
                )
                .await
                .map(SaveOutcome::Published),
            SaveEntry::Document => session
                .save_document_session_edits(cid, asset, label, revision, cursor)
                .await
                .map(SaveOutcome::Published),
        }
    })
}
async fn port_releases_session_during_projection(entry: SaveEntry, accept_tail: bool) {
    let f = PortFixture::new().await;
    let port = f.session.as_ref();
    let initial = read_body(port, f.a).await;
    accept_value(port, f.a, &initial, 1).await;
    let cursor = port.edit_cursor().unwrap();
    let revision = port.current_project_revision().unwrap();
    let project = port.manifest().project_id;
    let history = port.history_state().unwrap();
    let before_catalog = port.current_catalog().unwrap();
    let head_before = physical_head(&f).await;
    let cid = SystemIdGenerator.generate();
    let gate = ProjectionGate::arm(project);
    let mut saving = start_save(port, entry, f.a, cid, revision, cursor);
    reach_exact_more(saving.as_mut(), &gate).await;

    // 此授权读取与保存共享同一实际 Port。Native try_lock/Web try_borrow若未释放
    // 会立刻 Busy，测试不另启线程，也不等待阻塞锁；失败时 gate Drop 必定释放。
    let during = port
        .session_author_image(project, f.a, revision, cursor, MAX)
        .expect("same actual Port must authorize and read while the exact More gate is held");
    assert_eq!(during.cursor, cursor);
    assert_eq!(
        Body::checked(during.document.bytes.materialize(MAX as usize).unwrap())
            .unwrap()
            .value,
        1
    );
    assert!(during.document.dirty);
    assert_eq!(port.history_state().unwrap(), history);
    assert_eq!(port.current_project_revision().unwrap(), revision);
    assert_eq!(port.current_catalog().unwrap(), before_catalog);
    assert!(
        saving
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );

    assert_eq!(physical_head(&f).await, head_before);

    if accept_tail {
        // 尾编辑只有上述锁释放门通过后才发，仍使用原 Port/当前被授权作者源。
        let tail = accept_value(port, f.a, &during.document, 2).await;
        let tail_history = port.history_state().unwrap();
        assert_eq!(tail.to.seq, cursor.seq + 1);
        assert!(
            saving
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        gate.release();
        let failure = match finish_bounded(saving.as_mut()).await {
            Err(error) => error,
            Ok(_) => panic!("old projection source must not silently rebase over accepted tail"),
        };
        assert_eq!(
            failure.code(),
            ProjectSessionErrorCode::RevisionConflict,
            "{failure:?}"
        );
        assert!(
            failure
                .provider_message()
                .contains("Save projection original source changed"),
            "{failure:?}"
        );
        assert_eq!(physical_head(&f).await, head_before);
        assert_eq!(port.edit_cursor().unwrap(), tail.to);
        assert_eq!(port.current_project_revision().unwrap(), revision);
        assert_eq!(port.current_catalog().unwrap(), before_catalog);
        assert_eq!(port.history_state().unwrap(), tail_history);
        let after = port
            .session_author_image(project, f.a, revision, tail.to, MAX)
            .unwrap();
        assert_eq!(
            Body::checked(after.document.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            2
        );
        assert!(after.document.dirty);
    } else {
        gate.release();
        let result = match finish_bounded(saving.as_mut()).await.unwrap() {
            SaveOutcome::Reviewed(plan) => {
                assert_eq!(plan.preview().command_id, cid);
                assert_eq!(plan.expected_edit(), cursor);
                assert_eq!(plan.expected_published_revision(), revision);
                finish_bounded(port.apply_prepared_session_save(plan).as_mut())
                    .await
                    .unwrap()
            }
            SaveOutcome::Published(result) => result,
        };
        assert_eq!(result.command.command_id, cid);
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{result:?}"
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(port.edit_cursor().unwrap(), cursor);
        let after = read_body(port, f.a).await;
        assert_eq!(
            Body::checked(after.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            1
        );
        assert!(!after.dirty);
        assert_ne!(physical_head(&f).await, head_before);
    }
    assert_eq!(
        read_body(port, f.b)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap(),
        f.original_b
    );
}

#[cfg(not(target_arch = "wasm32"))]
macro_rules! port_case {
    ($name:ident, $entry:ident, $tail:expr) => {
        #[test]
        fn $name() {
            pollster::block_on(port_releases_session_during_projection(
                SaveEntry::$entry,
                $tail,
            ));
        }
    };
}
#[cfg(target_arch = "wasm32")]
macro_rules! port_case {
    ($name:ident, $entry:ident, $tail:expr) => {
        #[wasm_bindgen_test(async)]
        async fn $name() {
            port_releases_session_during_projection(SaveEntry::$entry, $tail).await;
        }
    };
}
port_case!(
    reviewed_save_projection_more_releases_actual_port_for_authorized_read,
    Reviewed,
    false
);
port_case!(
    direct_all_save_projection_more_releases_actual_port_for_authorized_read,
    All,
    false
);
port_case!(
    direct_document_save_projection_more_releases_actual_port_for_authorized_read,
    Document,
    false
);
port_case!(
    projection_more_accepts_actual_port_tail_and_rejects_original_source,
    Reviewed,
    true
);
