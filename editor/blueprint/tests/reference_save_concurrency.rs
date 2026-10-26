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
