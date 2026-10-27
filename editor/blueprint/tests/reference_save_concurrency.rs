//! Independent real-Fs reference Save concurrency tests. Native only: no Web,
//! process-kill or hardware-durability claim. No alternate writer/reducer.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{Effect, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::*;
use cell_storage::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025";
const PROFILE: &str = "qa.reference-save-concurrency.v1";
const HEAD: &str = ".cell/HEAD.json";
const MAX_BODY: usize = 32 * 1024 * 1024;
type Session = ProjectResourceSession<GatedFs, SystemIdGenerator>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Point {
    PreparingObjectRead,
    BeforeHeadWrite,
    AfterHeadDelegate,
}
#[derive(Default)]
struct GateState {
    armed: Option<Point>,
    entered: bool,
    released: bool,
    actual_path: Option<String>,
}
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}
impl Gate {
    fn arm(&self, point: Point) {
        *self.state.lock().unwrap() = GateState {
            armed: Some(point),
            ..Default::default()
        };
    }
    fn boundary(&self, point: Point, path: &VirtualPath) {
        let mut s = self.state.lock().unwrap();
        if s.armed != Some(point) {
            return;
        }
        s.armed = None; // Only the first real operation blocks, not the tail's IO.
        s.entered = true;
        s.actual_path = Some(path.to_string());
        self.changed.notify_all();
        let (s, timeout) = self
            .changed
            .wait_timeout_while(s, Duration::from_secs(10), |s| !s.released)
            .unwrap();
        assert!(
            !timeout.timed_out() && s.released,
            "actual IO gate not released within 10s"
        );
    }
    fn entered(&self) {
        let (s, timeout) = self
            .changed
            .wait_timeout_while(self.state.lock().unwrap(), Duration::from_secs(10), |s| {
                !s.entered
            })
            .unwrap();
        assert!(
            !timeout.timed_out() && s.entered,
            "worker never polled the real IO gate within 10s"
        );
        println!("reference Save actual gate path={:?}", s.actual_path);
    }
    fn release(&self) {
        // This is also called while unwinding; poison cannot prevent release.
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        s.released = true;
        self.changed.notify_all();
    }
}

#[derive(Clone)]
struct GatedFs {
    fs: Arc<DesktopFsStorage>,
    gate: Arc<Gate>,
    writes: Arc<AtomicUsize>,
    head_writes: Arc<AtomicUsize>,
}
impl GatedFs {
    fn new(root: &PathBuf) -> Self {
        Self {
            fs: Arc::new(
                DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, root)
                    .build()
                    .unwrap(),
            ),
            gate: Arc::new(Gate::default()),
            writes: Arc::new(AtomicUsize::new(0)),
            head_writes: Arc::new(AtomicUsize::new(0)),
        }
    }
    fn write_counts(&self) -> (usize, usize) {
        (
            self.writes.load(Ordering::SeqCst),
            self.head_writes.load(Ordering::SeqCst),
        )
    }
}
impl Storage for GatedFs {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.fs.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        if p.path().starts_with(".cell/objects/") {
            self.gate.boundary(Point::PreparingObjectRead, p);
        }
        self.fs.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.fs.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        if p.path() == HEAD {
            self.gate.boundary(Point::BeforeHeadWrite, p);
        }
        self.fs.write_atomic(p, b, c)?;
        self.writes.fetch_add(1, Ordering::SeqCst);
        if p.path() == HEAD {
            self.head_writes.fetch_add(1, Ordering::SeqCst);
            self.gate.boundary(Point::AfterHeadDelegate, p);
        }
        Ok(())
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.fs.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.fs.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.fs.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.fs.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.fs.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.fs.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.fs.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.fs.flush_parent(p)
    }
}

struct Worker<T> {
    gate: Arc<Gate>,
    join: Option<JoinHandle<T>>,
}
impl<T: Send + 'static> Worker<T> {
    fn spawn<F: FnOnce() -> T + Send + 'static>(gate: Arc<Gate>, work: F) -> Self {
        let join = std::thread::spawn(work);
        Self {
            gate,
            join: Some(join),
        }
    }
    fn finish(mut self) -> T {
        self.gate.release();
        self.join
            .take()
            .unwrap()
            .join()
            .expect("original worker panicked")
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.gate.release();
        if let Some(worker) = self.join.take() {
            let _ = worker.join();
        }
    }
}

struct Fixture {
    session: Session,
    storage: GatedFs,
    principal: PrincipalContext,
    a: db::AssetId,
    b: db::AssetId,
    initial_a: Vec<u8>,
    initial_b: Vec<u8>,
}
fn principal_from_our_formal_baseline(catalog: &db::ResourceCatalog) -> PrincipalContext {
    let scope = db::project_scope(catalog).unwrap();
    let owners: BTreeSet<_> = catalog
        .policies
        .rules()
        .filter_map(|r| {
            if r.scope == scope
                && r.effect == Effect::Allow
                && r.capability.as_str() == "project.domain.edit"
            {
                if let SubjectSelector::Principal(p) = r.subject {
                    return Some(p);
                }
            }
            None
        })
        .collect();
    assert_eq!(
        owners.len(),
        1,
        "our trusted formal local-owner fixture must be unambiguous"
    );
    let id = *owners.iter().next().unwrap();
    for cap in [
        "project.view",
        "asset.view",
        "project.domain.edit",
        "project.domain.commit",
    ] {
        assert!(catalog.policies.rules().any(|r| r.scope == scope
            && r.effect == Effect::Allow
            && r.capability.as_str() == cap
            && r.subject == SubjectSelector::Principal(id)
            && r.conditions.is_empty()));
    }
    // Trusted TEST Host only: the formal local-owner bootstrap uses empty
    // roles/groups/claims. Never infer a production principal from untrusted disk.
    PrincipalContext::new(id)
}
async fn guarded_open(root: &PathBuf, project: db::ProjectId, storage: GatedFs) -> Session {
    let workspace = db::ProjectWorkspace::open(root).unwrap();
    assert_eq!(workspace.manifest().project_id, project);
    let lease = Arc::new(Mutex::new(
        ProjectWriteLease::acquire(workspace.layout(), project).unwrap(),
    ));
    assert_eq!(lease.lock().unwrap().record().project_id, project);
    assert!(lease.lock().unwrap().health_error().is_none());
    let guard = ProjectReferenceWriterGuard::native(lease);
    ProjectResourceSession::open_with_domains(
        storage,
        ProjectAccessMode::Writable,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(BlueprintProjectAdapter::new())],
        Some(guard),
    )
    .await
    .unwrap()
}
async fn body(session: &Session, principal: &PrincipalContext, a: db::AssetId) -> Vec<u8> {
    session
        .read_domain_document(principal, a)
        .await
        .unwrap()
        .bytes
        .materialize(MAX_BODY)
        .unwrap()
        .to_vec()
}
async fn saved(session: &Session, principal: &PrincipalContext, a: db::AssetId) -> Vec<u8> {
    session
        .read_saved_author_document(
            principal,
            &ProjectSavedAuthorDocumentRequest {
                project: session.state().catalog.project_id,
                asset: a,
                revision: session.state().catalog.assets[&a].current_revision.unwrap(),
                expected_project_revision: session.revision(),
                max_bytes: MAX_BODY as u64,
            },
            &OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}
fn request(
    session: &Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
    label: &str,
) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: label.into(),
        merge_key: None,
        dry_run: false,
        command,
    }
}
async fn move_to(
    session: &mut Session,
    principal: &PrincipalContext,
    a: db::AssetId,
    position: [f64; 2],
) {
    let current = session.read_domain_document(principal, a).await.unwrap();
    let doc = decode_program(current.bytes.materialize(MAX_BODY).unwrap()).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition.graph(doc.main_graph).unwrap().nodes[0].id;
    let semantic =
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: graph_semantic_ref(a.into_raw(), graph),
            operation: "blueprint.nodes_move".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                        node_semantic_ref(a.into_raw(), graph, node),
                    ))]),
                ),
                (
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::List(
                        position.into_iter().map(SemanticValue::Number).collect(),
                    )]),
                ),
            ]),
            expected_revision: Some(current.revision),
            dry_run: false,
        };
    let original = ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: request(
            session,
            principal,
            ProjectCommand::ApplySemanticAction {
                asset: a,
                request: semantic,
            },
            "actual BP tail",
        ),
    };
    let result = session.accept_in_session(&original).await;
    assert_eq!(result.command_id, original.command.command_id);
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.to.seq, original.expected.seq + 1);
    assert!(
        result
            .changes
            .iter()
            .any(|c| matches!(c, ProjectChange::Semantic {asset, ..} if *asset == a))
    );
}
impl Fixture {
    async fn new(case: &str) -> Self {
        let parent = PathBuf::from(ROOT).join("p3-new-format/save-concurrency-tests");
        std::fs::create_dir_all(&parent).unwrap();
        let nonce: ProjectCommandId = SystemIdGenerator.generate();
        let directory = parent.join(format!("{case}-{nonce}"));
        std::fs::create_dir(&directory).unwrap();
        let root = directory.join("formal.cell");
        println!("reference Save real Fs root={}", root.display());
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state"));
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    ["A.bp", "B.bp"]
                        .into_iter()
                        .map(|path| ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new(path).unwrap(),
                            display_name: path.into(),
                        })
                        .collect(),
                )
                .unwrap(),
            ))
            .unwrap();
        let created = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Actual Save concurrency".into(),
                    locator: Some(ProjectLocator::DesktopPath(root.clone())),
                },
                PROFILE.into(),
            ))
            .await
            .into_session()
            .unwrap();
        let catalog = created.current_catalog().unwrap();
        let a = catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == "A.bp")
            .unwrap()
            .id;
        let b = catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == "B.bp")
            .unwrap()
            .id;
        let principal = principal_from_our_formal_baseline(&catalog);
        let project = catalog.project_id;
        drop(created);
        drop(provider); // Do not keep the Provider's original real lease alive.
        let storage = GatedFs::new(&root);
        let mut session = guarded_open(&root, project, storage.clone()).await;
        let initial_a = body(&session, &principal, a).await;
        let initial_b = body(&session, &principal, b).await;
        move_to(&mut session, &principal, a, [96., 48.]).await;
        let n = session.edit_cursor();
        assert_eq!(session.flush_recovery().await.unwrap(), n.seq);
        drop(session);
        // Cold backend state ensures Preparing must actually fetch its frozen
        // source from Fs, not just inspect an already-resident object cache.
        let session = guarded_open(&root, project, storage.clone()).await;
        assert!(session.state().working_copies[&a].dirty);
        Self {
            session,
            storage,
            principal,
            a,
            b,
            initial_a,
            initial_b,
        }
    }
    fn save_request(&self, label: &str) -> ProjectCommandRequest {
        request(
            &self.session,
            &self.principal,
            ProjectCommand::CommitWorkingCopy {
                asset: self.a,
                message: label.into(),
            },
            label,
        )
    }
    async fn prepare(
        &self,
        original: &ProjectCommandRequest,
        policy: ProjectSessionSaveHistory,
    ) -> ProjectPreparedSessionSave<SystemIdGenerator> {
        self.session
            .prepare_session_save_with_history(original, self.session.edit_cursor(), policy)
            .await
            .unwrap()
    }
}

#[derive(Debug, PartialEq)]
struct AuthorSnapshot {
    catalog: serde_json::Value,
    copies: BTreeMap<db::AssetId, (Vec<u8>, String, u64, bool, String)>,
    cursor: ProjectEditCursor,
    history: ProjectHistoryState,
}
fn snapshot(session: &Session) -> AuthorSnapshot {
    AuthorSnapshot {
        catalog: serde_json::to_value(&session.state().catalog).unwrap(),
        copies: session
            .state()
            .working_copies
            .iter()
            .map(|(id, c)| {
                (
                    *id,
                    (
                        c.bytes.materialize(MAX_BODY).unwrap().to_vec(),
                        c.domain.clone(),
                        c.revision,
                        c.dirty,
                        c.bytes.root_identity().to_string(),
                    ),
                )
            })
            .collect(),
        cursor: session.edit_cursor(),
        history: session.history_state(),
    }
}

#[test]
fn actual_preparing_poll_accepts_tail_but_saves_only_frozen_n_k() {
    pollster::block_on(async {
        let mut f = Fixture::new("preparing-tail").await;
        let n = f.session.edit_cursor();
        let frozen_a = body(&f.session, &f.principal, f.a).await;
        let b_record = f.session.state().catalog.assets[&f.b].clone();
        let original = f.save_request("frozen N owner A");
        let plan = f
            .prepare(&original, ProjectSessionSaveHistory::Preserve)
            .await;
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        f.storage.gate.arm(Point::PreparingObjectRead);
        let storage = f.storage.clone();
        let worker = Worker::spawn(storage.gate.clone(), move || {
            pollster::block_on(frozen.publish(&storage))
        });
        f.storage.gate.entered(); // The publish Future has really been polled.
        move_to(&mut f.session, &f.principal, f.a, [192., 96.]).await;
        move_to(&mut f.session, &f.principal, f.b, [256., 128.]).await;
        let m = f.session.edit_cursor();
        assert_eq!(m.seq, n.seq + 2);
        let latest_a = body(&f.session, &f.principal, f.a).await;
        let latest_b = body(&f.session, &f.principal, f.b).await;
        let history = f.session.history_state();
        let completed = worker.finish();
        let result = f.session.complete_session_save(completed);
        assert_eq!(result.command.command_id, original.command_id);
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{result:?}"
        );
        assert_eq!(result.saved_through, n);
        assert_eq!(f.session.edit_cursor(), m);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(body(&f.session, &f.principal, f.a).await, latest_a);
        assert_eq!(body(&f.session, &f.principal, f.b).await, latest_b);
        assert_eq!(saved(&f.session, &f.principal, f.a).await, frozen_a);
        assert_eq!(saved(&f.session, &f.principal, f.b).await, f.initial_b);
        assert_eq!(f.session.state().catalog.assets[&f.b], b_record);
        assert!(f.session.state().working_copies[&f.a].dirty);
        assert!(f.session.state().working_copies[&f.b].dirty);
        assert_ne!(f.initial_a, latest_a);
    });
}

async fn duplicate_during_real_head(point: Point) {
    let mut f = Fixture::new(if point == Point::BeforeHeadWrite {
        "before-head"
    } else {
        "after-head"
    })
    .await;
    let original = f.save_request("one original worker");
    let p1 = f
        .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
        .await;
    let p2 = f
        .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
        .await;
    let p3 = f
        .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
        .await;
    let first = f.session.freeze_prepared_session_save(p1).unwrap();
    f.storage.gate.arm(point);
    let storage = f.storage.clone();
    let worker = Worker::spawn(storage.gate.clone(), move || {
        pollster::block_on(first.publish(&storage))
    });
    f.storage.gate.entered();
    let before = snapshot(&f.session);
    let writes = f.storage.write_counts();
    // This API rejects duplicate freeze while the owner is active. Do not
    // manufacture a nonowner Frozen merely to exercise its publish or Drop.
    drop(p3); // Dropping only a legal passive Prepared must not cancel owner IO.
    assert!(f.session.session_save_in_progress());
    assert!(!f.session.session_save_needs_reconciliation());
    {
        let rejected_observer = match f.session.freeze_prepared_session_save(p2) {
            Err(result) => result,
            Ok(_) => {
                panic!("active original owner must reject duplicate freeze; no invented worker")
            }
        };
        assert!(
            matches!(
                rejected_observer.command.status,
                ProjectCommandStatus::Rejected | ProjectCommandStatus::Conflict
            ),
            "active duplicate must reject/Busy: {rejected_observer:?}"
        );
        assert!(
            rejected_observer
                .command
                .diagnostics
                .iter()
                .all(|d| d.code != ProjectErrorCode::RecoveryRequired)
        );
        assert_eq!(rejected_observer.command.command_id, original.command_id);
        assert_eq!(
            f.storage.write_counts(),
            writes,
            "duplicate freeze must perform zero writes"
        );
        assert_eq!(
            snapshot(&f.session),
            before,
            "old prepared duplicate freeze cannot install or mutate Author"
        );
        assert!(f.session.session_save_in_progress());
        assert!(!f.session.session_save_needs_reconciliation());
        drop(rejected_observer);
    }
    // A FRESH prepare in Writing is rejected at prepare, not represented by a
    // ReferencePending plan. Only Unknown/Confirmed can obtain that plan. Keep
    // the complete original request and original cursor; do not refresh/reissue
    // identity or use the unwrap helper intended for successful preparation.
    let original_value = serde_json::to_value(&original).unwrap();
    let original_cursor = before.cursor;
    assert_eq!(f.session.edit_cursor(), original_cursor);
    assert_eq!(f.session.revision(), original.expected_revision);
    let fresh_error = match f
        .session
        .prepare_session_save_with_history(
            &original,
            original_cursor,
            ProjectSessionSaveHistory::Checkpoint,
        )
        .await
    {
        Err(error) => error,
        Ok(_) => panic!("Writing fresh prepare must reject in progress, not create Pending"),
    };
    assert_eq!(fresh_error.code, ProjectErrorCode::OperationFailed);
    assert_eq!(fresh_error.message, "original Save is still in progress");
    // This error type carries no CID; bind it to the exact invocation rather
    // than inventing a result receipt. Full request fields and source stay exact.
    assert_eq!(serde_json::to_value(&original).unwrap(), original_value);
    assert_eq!(
        f.storage.write_counts(),
        writes,
        "prepare-stage rejection performs zero writes"
    );
    assert_eq!(
        snapshot(&f.session),
        before,
        "fresh prepare-stage refusal preserves full source"
    );
    assert_eq!(
        snapshot(&f.session),
        before,
        "Busy observation cannot install or mutate Author"
    );
    assert!(
        f.session.session_save_in_progress(),
        "nonowner Busy must not release lane"
    );
    assert!(
        !f.session.session_save_needs_reconciliation(),
        "Busy must not downgrade original outcome"
    );
    let first_completed = worker.finish();
    // The original worker is now genuinely Confirmed but not installed. The
    // public same-CID Pending/resume path is the legal way to obtain a second
    // Completed. No Clone/forged token or active nonowner worker is used.
    let writes = f.storage.write_counts();
    let resume = f
        .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
        .await;
    assert!(resume.is_reconciliation());
    let resumed = f.session.freeze_prepared_session_save(resume).unwrap();
    let second_completed = resumed.publish(&f.storage).await;
    assert_eq!(
        f.storage.write_counts(),
        writes,
        "Confirmed resume performs no new publication"
    );
    assert_eq!(
        snapshot(&f.session),
        before,
        "neither completion installed before Core delivery"
    );
    let result = f.session.complete_session_save(first_completed);
    assert_eq!(result.command.command_id, original.command_id);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{result:?}"
    );
    let installed = snapshot(&f.session);
    let writes = f.storage.write_counts();
    let repeated = f.session.complete_session_save(second_completed);
    assert_eq!(
        repeated, result,
        "delayed completion returns exact original determinate result"
    );
    assert_eq!(f.storage.write_counts(), writes);
    assert_eq!(
        snapshot(&f.session),
        installed,
        "no replay/history duplicate or fake old-epoch Unknown"
    );
}
#[test]
fn duplicate_worker_before_head_preserves_original_lane_and_late_completion() {
    pollster::block_on(duplicate_during_real_head(Point::BeforeHeadWrite));
}
#[test]
fn duplicate_worker_after_head_delegate_preserves_original_lane_and_late_completion() {
    pollster::block_on(duplicate_during_real_head(Point::AfterHeadDelegate));
}

#[test]
fn confirmed_worker_lost_host_completion_resumes_original_candidate_without_republication() {
    pollster::block_on(async {
        let mut f = Fixture::new("lost-host-completion").await;
        let original = f.save_request("original confirmed result");
        let plan = f
            .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
            .await;
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let before = snapshot(&f.session);
        let completed = frozen.publish(&f.storage).await;
        let writes = f.storage.write_counts();
        assert_eq!(
            snapshot(&f.session),
            before,
            "publish alone must not install Author"
        );
        drop(completed); // Real returned completion is lost; no forged clone.
        let resume = f
            .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
            .await;
        assert!(
            resume.is_reconciliation(),
            "lost host completion resumes the original flight"
        );
        let resumed = f.session.freeze_prepared_session_save(resume).unwrap();
        let result = f
            .session
            .complete_session_save(resumed.publish(&f.storage).await);
        assert_eq!(result.command.command_id, original.command_id);
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{result:?}"
        );
        assert_eq!(
            f.storage.write_counts(),
            writes,
            "confirmed candidate is reconciled, not written twice"
        );
        assert_eq!(
            f.session.history_state().undo_len,
            before.history.undo_len + 1
        );
        assert!(!f.session.session_save_needs_reconciliation());
    });
}
// R3-A1仅公有ProjectSession/Command与真实Fs；不使用cell_project cfgtest probes。
use std::sync::atomic::AtomicU64;

async fn fixture_r3a(case: &str) -> (Fixture, PathBuf) {
    let parent = PathBuf::from(ROOT).join("p3-r3a-publication/tests/blueprint-fs");
    std::fs::create_dir_all(&parent).unwrap();
    let nonce: ProjectCommandId = SystemIdGenerator.generate();
    let directory = parent.join(format!("{case}-{nonce}"));
    std::fs::create_dir(&directory).unwrap();
    let root = directory.join("formal.cell");
    println!("reference Save real Fs root={}", root.display());
    let provider = DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state"));
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
        .register_creation_template(Arc::new(
            BlueprintCreationTemplate::new(
                PROFILE,
                ["A.bp", "B.bp"]
                    .into_iter()
                    .map(|path| ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new(path).unwrap(),
                        display_name: path.into(),
                    })
                    .collect(),
            )
            .unwrap(),
        ))
        .unwrap();
    let created = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Actual Save concurrency".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .unwrap();
    let catalog = created.current_catalog().unwrap();
    let a = catalog
        .assets
        .values()
        .find(|a| a.path.as_str() == "A.bp")
        .unwrap()
        .id;
    let b = catalog
        .assets
        .values()
        .find(|a| a.path.as_str() == "B.bp")
        .unwrap()
        .id;
    let principal = principal_from_our_formal_baseline(&catalog);
    let project = catalog.project_id;
    drop(created);
    drop(provider); // Do not keep the Provider's original real lease alive.
    let storage = GatedFs::new(&root);
    let mut session = guarded_open(&root, project, storage.clone()).await;
    let initial_a = body(&session, &principal, a).await;
    let initial_b = body(&session, &principal, b).await;
    move_to(&mut session, &principal, a, [96., 48.]).await;
    let n = session.edit_cursor();
    assert_eq!(session.flush_recovery().await.unwrap(), n.seq);
    drop(session);
    // Cold backend state ensures Preparing must actually fetch its frozen
    // source from Fs, not just inspect an already-resident object cache.
    let session = guarded_open(&root, project, storage.clone()).await;
    assert!(session.state().working_copies[&a].dirty);
    let fixture = Fixture {
        session,
        storage,
        principal,
        a,
        b,
        initial_a,
        initial_b,
    };
    (fixture, root)
}

#[derive(Clone)]
struct PreparingReadFault {
    inner: GatedFs,
    fail_path: Arc<Mutex<bool>>,
    injected: Arc<AtomicU64>,
    writes: Arc<AtomicU64>,
}
impl PreparingReadFault {
    fn new(inner: GatedFs) -> Self {
        Self {
            inner,
            fail_path: Arc::new(Mutex::new(false)),
            injected: Arc::new(AtomicU64::new(0)),
            writes: Arc::new(AtomicU64::new(0)),
        }
    }
    fn arm(&self) {
        *self.fail_path.lock().unwrap() = true;
    }
}
impl Storage for PreparingReadFault {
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
        if *armed && p.path().starts_with(".cell/objects/") {
            *armed = false;
            self.injected.fetch_add(1, Ordering::SeqCst);
            return Err(StorageError::InjectedFailure(
                "R3 actual Blueprint Preparing object before real read delegate",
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

#[test]
fn actual_blueprint_known_failed_lost_completion_redelivers_original_error_without_writes() {
    pollster::block_on(async {
        let (mut f, root) = fixture_r3a("knownfailed-lost").await;
        let original = f.save_request("R3 original known failure");
        let plan = f
            .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
            .await;
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let before = snapshot(&f.session);
        let saved_before = saved(&f.session, &f.principal, f.a).await;
        let wrapper = PreparingReadFault::new(f.storage.clone());
        wrapper.arm();
        let completed = frozen.publish(&wrapper).await;
        assert_eq!(wrapper.injected.load(Ordering::SeqCst), 1);
        assert_eq!(wrapper.writes.load(Ordering::SeqCst), 0);
        assert_eq!(snapshot(&f.session), before);
        drop(completed);
        let resume = f
            .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
            .await;
        assert!(resume.is_reconciliation());
        let frozen = f.session.freeze_prepared_session_save(resume).unwrap();
        let result = f
            .session
            .complete_session_save(frozen.publish(&wrapper).await);
        assert_eq!(result.command.command_id, original.command_id);
        assert_ne!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(wrapper.injected.load(Ordering::SeqCst), 1);
        assert_eq!(wrapper.writes.load(Ordering::SeqCst), 0);
        assert_eq!(snapshot(&f.session), before);
        assert_eq!(saved(&f.session, &f.principal, f.a).await, saved_before);
        assert_eq!(body(&f.session, &f.principal, f.b).await, f.initial_b);
        assert!(!f.session.recovery_required());
        assert!(!f.session.session_save_needs_reconciliation());
        drop(wrapper);
        verify_post_completion_cold(f, root, None).await;
    });
}

#[test]
fn actual_blueprint_foreign_success_and_error_completed_save_preserve_both_sessions() {
    pollster::block_on(async {
        for fail in [false, true] {
            let (mut owner, owner_root) = fixture_r3a(if fail {
                "foreign-error-owner"
            } else {
                "foreign-ok-owner"
            })
            .await;
            let (mut receiver, receiver_root) = fixture_r3a(if fail {
                "foreign-error-receiver"
            } else {
                "foreign-ok-receiver"
            })
            .await;
            let original = owner.save_request("R3 owner original Save");
            let original_expected = owner.session.edit_cursor();
            let plan = owner
                .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
                .await;
            let frozen = owner.session.freeze_prepared_session_save(plan).unwrap();
            let wrapper = PreparingReadFault::new(owner.storage.clone());
            if fail {
                wrapper.arm();
            }
            let completed = frozen.publish(&wrapper).await;
            assert_eq!(wrapper.injected.load(Ordering::SeqCst), u64::from(fail));
            let owner_before = snapshot(&owner.session);
            let receiver_before = snapshot(&receiver.session);
            let receiver_saved = saved(&receiver.session, &receiver.principal, receiver.a).await;
            let owner_needs = owner.session.session_save_needs_reconciliation();
            let writes = owner.storage.write_counts();
            let result = receiver.session.complete_session_save(completed);
            assert_ne!(result.command.status, ProjectCommandStatus::Applied);
            assert!(!receiver.session.recovery_required());
            assert_eq!(snapshot(&receiver.session), receiver_before);
            assert_eq!(
                saved(&receiver.session, &receiver.principal, receiver.a).await,
                receiver_saved
            );
            assert_eq!(snapshot(&owner.session), owner_before);
            assert!(!owner.session.recovery_required());
            assert_eq!(
                owner.session.session_save_needs_reconciliation(),
                owner_needs
            );
            assert_eq!(owner.storage.write_counts(), writes);
            // 原owner仍可经同CID公有协议消费；成功只安装原结果，失败只交付原错误。
            let resume = owner
                .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
                .await;
            assert!(resume.is_reconciliation());
            let frozen = owner.session.freeze_prepared_session_save(resume).unwrap();
            let result = owner
                .session
                .complete_session_save(frozen.publish(&wrapper).await);
            assert_eq!(result.command.command_id, original.command_id);
            if fail {
                assert_ne!(result.command.status, ProjectCommandStatus::Applied);
            } else {
                assert_eq!(result.command.status, ProjectCommandStatus::Applied);
            }
            assert_eq!(owner.storage.write_counts(), writes);
            assert!(!owner.session.session_save_needs_reconciliation());
            drop(wrapper);
            verify_post_completion_cold(
                owner,
                owner_root,
                if fail {
                    None
                } else {
                    Some((original, original_expected))
                },
            )
            .await;
            verify_post_completion_cold(receiver, receiver_root, None).await;
        }
    });
}

// 公有API fresh Session后端冷开；失败CID未持久化，不把失败重发冒充恢复。
#[derive(Debug, PartialEq, serde::Serialize)]
struct PostCompletionSnapshot {
    catalog: serde_json::Value,
    author: BTreeMap<db::AssetId, (Vec<u8>, String, u64, bool)>,
    saved: BTreeMap<db::AssetId, Vec<u8>>,
    cursor: ProjectEditCursor,
    history: ProjectHistoryState,
}
async fn post_completion_snapshot(
    session: &Session,
    principal: &PrincipalContext,
    a: db::AssetId,
    b: db::AssetId,
) -> PostCompletionSnapshot {
    let mut author = BTreeMap::new();
    let mut selected = BTreeMap::new();
    for asset in [a, b] {
        let document = session
            .read_domain_document(principal, asset)
            .await
            .unwrap();
        author.insert(
            asset,
            (
                document.bytes.materialize(MAX_BODY).unwrap().to_vec(),
                document.domain,
                document.revision,
                document.dirty,
            ),
        );
        selected.insert(asset, saved(session, principal, asset).await);
    }
    PostCompletionSnapshot {
        catalog: serde_json::to_value(&session.state().catalog).unwrap(),
        author,
        saved: selected,
        cursor: session.edit_cursor(),
        history: session.history_state(),
    }
}
async fn history_step(
    session: &mut Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
) {
    let edit = ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: request(session, principal, command, "R3 cold full history endpoint"),
    };
    let result = session.accept_in_session(&edit).await;
    assert_eq!(result.command_id, edit.command.command_id);
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
}
async fn verify_post_completion_cold(
    f: Fixture,
    root: PathBuf,
    cached_success: Option<(ProjectCommandRequest, ProjectEditCursor)>,
) {
    let before = post_completion_snapshot(&f.session, &f.principal, f.a, f.b).await;
    let project = f.session.state().catalog.project_id;
    let principal = f.principal.clone();
    let a = f.a;
    let b = f.b;
    let initial_a = f.initial_a.clone();
    let initial_b = f.initial_b.clone();
    assert_eq!(before.history.redo_len, 0);
    assert!(before.history.undo_len == 1 || before.history.undo_len == 2);
    std::fs::write(
        root.parent()
            .unwrap()
            .join("post-completion-before-cold.json"),
        serde_json::to_vec_pretty(&before).unwrap(),
    )
    .unwrap();
    // 正常释放fixture所持Session及其真实writer guard，之后才重新取得lease。
    drop(f);
    let storage = GatedFs::new(&root);
    let mut reopened = guarded_open(&root, project, storage.clone()).await;
    let after = post_completion_snapshot(&reopened, &principal, a, b).await;
    std::fs::write(
        root.parent()
            .unwrap()
            .join("post-completion-after-cold.json"),
        serde_json::to_vec_pretty(&after).unwrap(),
    )
    .unwrap();
    assert_eq!(
        after, before,
        "fresh guarded Session must preserve every public author/Saved/catalog/history/cursor field"
    );
    assert_eq!(body(&reopened, &principal, b).await, initial_b);
    if let Some((original, expected)) = cached_success {
        let writes = storage.write_counts();
        let plan = reopened
            .prepare_session_save_with_history(
                &original,
                expected,
                ProjectSessionSaveHistory::Checkpoint,
            )
            .await
            .unwrap();
        let result = reopened.apply_prepared_session_save(plan).await;
        assert_eq!(result.command.command_id, original.command_id);
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{result:?}"
        );
        assert_eq!(
            storage.write_counts(),
            writes,
            "cold cached original CID must not republish"
        );
        assert_eq!(
            post_completion_snapshot(&reopened, &principal, a, b).await,
            before
        );
    }
    // 已知全history仅原edit或edit+CheckpointSave：完整Undo/Redo因果链不以摘要替代。
    let count = before.history.undo_len;
    let current_a = before.author[&a].0.clone();
    for step in 1..=count {
        history_step(&mut reopened, &principal, ProjectCommand::Undo).await;
        assert_eq!(reopened.history_state().undo_len, count - step);
        assert_eq!(reopened.history_state().redo_len, step);
        assert_eq!(
            body(&reopened, &principal, a).await,
            if step == count {
                initial_a.clone()
            } else {
                current_a.clone()
            }
        );
        assert_eq!(saved(&reopened, &principal, a).await, initial_a);
        assert_eq!(body(&reopened, &principal, b).await, initial_b);
    }
    for step in 1..=count {
        history_step(&mut reopened, &principal, ProjectCommand::Redo).await;
        assert_eq!(reopened.history_state().undo_len, step);
        assert_eq!(reopened.history_state().redo_len, count - step);
        assert_eq!(body(&reopened, &principal, a).await, current_a);
        assert_eq!(
            saved(&reopened, &principal, a).await,
            if step == count {
                before.saved[&a].clone()
            } else {
                initial_a.clone()
            }
        );
        assert_eq!(body(&reopened, &principal, b).await, initial_b);
    }
    assert_eq!(reopened.history_state(), before.history);
    assert_eq!(body(&reopened, &principal, a).await, before.author[&a].0);
    assert_eq!(saved(&reopened, &principal, a).await, before.saved[&a]);
    println!(
        "R3 post-completion public cold+full UndoRedo root={}",
        root.display()
    );
}
