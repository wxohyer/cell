//! Test-only gated Fs helpers adapted from reference_save_concurrency.rs.
//! Native only; no alternate writer or reducer.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use super::{A_CANONICAL, A_REVERSED, B_CANONICAL, B_PRETTY, SeedTemplate, literal_n};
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
const PROFILE: &str = "qa.reference-canonical-saved.v1";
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
    root: PathBuf,
    n_cid: ProjectCommandId,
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
) -> ProjectCommandId {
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
    result.command_id
}
impl Fixture {
    async fn new(case: &str) -> Self {
        let parent = PathBuf::from(ROOT).join("p3-r2-saved/tests");
        std::fs::create_dir_all(&parent).unwrap();
        let nonce: ProjectCommandId = SystemIdGenerator.generate();
        let directory = parent.join(format!("{case}-{nonce}"));
        std::fs::create_dir(&directory).unwrap();
        let root = directory.join("created.cell");
        println!("reference Save real Fs root={}", root.display());
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state"));
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(SeedTemplate::new(
                ["A.bp", "B.bp"]
                    .into_iter()
                    .map(|path| ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new(path).unwrap(),
                        display_name: path.into(),
                    })
                    .collect(),
                false,
            )))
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
        assert_eq!(initial_a, A_CANONICAL);
        assert_eq!(initial_b, B_CANONICAL);
        let n_cid = move_to(&mut session, &principal, a, [96., 48.]).await;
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
            root,
            n_cid,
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

use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path};
const CAP: u64 = 32 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ref {
    role: String,
    version: u32,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
}
fn reference(value: &Value, role: &str, project: db::ProjectId) -> Ref {
    let r: Ref = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(r.role, role);
    assert_eq!(r.version, 1);
    assert_eq!(r.project, project);
    assert!(r.length > 0 && r.length <= CAP);
    r
}
fn raw_object(root: &Path, r: &Ref) -> Vec<u8> {
    let storage = cell_storage::DesktopFsStorage::builder()
        .mount(cell_storage::StorageScheme::Project, root)
        .build()
        .unwrap();
    let bytes = pollster::block_on(cell_project::read_packed_object_for_test(
        &storage, r.project, r.digest, r.length,
    ))
    .unwrap();
    assert_eq!(bytes.len() as u64, r.length);
    assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
    bytes
}
fn object(root: &Path, r: &Ref) -> Value {
    let value: Value = cell_project::inspect_packed_object_for_test(&raw_object(root, r)).unwrap();
    assert_eq!(value["role"], r.role);
    assert_eq!(value["version"], r.version);
    assert_eq!(value["project"], json!(r.project));
    value["payload"].clone()
}
fn indexed(root: &Path, index: &Value, key: &str, project: db::ProjectId, role: &str) -> Value {
    let mut r = reference(&index["tree"], "index_node", project);
    for _ in 0..=32 {
        let node = object(root, &r);
        match node["kind"].as_str().unwrap() {
            "leaf" => {
                let pair = node["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|pair| pair[0].as_str() == Some(key))
                    .expect("actual index key");
                return object(root, &reference(&pair[1], role, project));
            }
            "branch" => {
                let side = if key < node["split_key"].as_str().unwrap() {
                    "left"
                } else {
                    "right"
                };
                r = reference(&node[side], "index_node", project);
            }
            _ => panic!("unknown actual index variant"),
        }
    }
    panic!("bounded fixture index depth exceeded");
}
#[derive(Clone, Debug, PartialEq)]
struct DiskOwner {
    author: Value,
    saved: Value,
    image: Value,
}
fn disk_owner(root: &Path, head: &Value, asset: db::AssetId, project: db::ProjectId) -> DiskOwner {
    let state_ref = if head["root_view"]["wal_tip"].is_null() {
        object(
            root,
            &reference(&head["root_view"]["checkpoint"], "checkpoint", project),
        )["state"]
            .clone()
    } else {
        object(
            root,
            &reference(&head["root_view"]["wal_tip"], "wal_frame", project),
        )["state"]
            .clone()
    };
    let state = object(root, &reference(&state_ref, "state_root", project));
    let author = indexed(
        root,
        &state["author"],
        &asset.to_string(),
        project,
        "author_owner",
    );
    let saved = indexed(
        root,
        &state["saved"],
        &asset.to_string(),
        project,
        "saved_owner",
    );
    let image = indexed(
        root,
        &state["images"],
        author["image"].as_str().unwrap(),
        project,
        "image",
    );
    assert_eq!(author["owner"], json!(asset));
    assert_eq!(saved["owner"], json!(asset));
    assert_eq!(image["owner"], json!(asset));
    assert_eq!(image["id"], author["image"]);
    DiskOwner {
        author,
        saved,
        image,
    }
}
fn head(root: &Path) -> Value {
    let value: Value =
        serde_json::from_slice(&fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
    assert_eq!(value["phase"], "ready");
    assert!(value["pending_plan"].is_null());
    value
}

fn indexed_image(root: &Path, head: &Value, project: db::ProjectId, image_id: &str) -> Value {
    let state_ref = if head["root_view"]["wal_tip"].is_null() {
        object(
            root,
            &reference(&head["root_view"]["checkpoint"], "checkpoint", project),
        )["state"]
            .clone()
    } else {
        object(
            root,
            &reference(&head["root_view"]["wal_tip"], "wal_frame", project),
        )["state"]
            .clone()
    };
    let state = object(root, &reference(&state_ref, "state_root", project));
    indexed(root, &state["images"], image_id, project, "image")
}

#[test]
fn real_preparing_frozen_n_tail_m_keeps_exact_saved_content() {
    pollster::block_on(async {
        let mut f = Fixture::new("r2-real-preparing").await;
        let project = f.session.state().catalog.project_id;
        let n = f.session.edit_cursor();
        let backend = super::Backend {
            directory: f.root.parent().unwrap().to_path_buf(),
            reversed: false,
        };
        let audit = super::LongAudit::open(&backend, project).await;
        let initial_entries = audit.history().await;
        assert_eq!(initial_entries.0.len(), 1);
        assert!(initial_entries.1.is_empty());
        assert_eq!(initial_entries.0[0].creator, f.n_cid);
        let frozen = body(&f.session, &f.principal, f.a).await;
        let expected_n = literal_n(A_CANONICAL);
        assert_eq!(frozen, expected_n);
        let disk_n = disk_owner(&f.root, &head(&f.root), f.a, project);
        assert_eq!(disk_n.image["representation"]["kind"], "delta");
        let image_id = disk_n.author["image"].as_str().unwrap().to_owned();
        let b_record = f.session.state().catalog.assets[&f.b].clone();
        let original = f.save_request("R2 frozen N");
        let plan = f
            .prepare(&original, ProjectSessionSaveHistory::Checkpoint)
            .await;
        let frozen_plan = f.session.freeze_prepared_session_save(plan).unwrap();
        f.storage.gate.arm(Point::PreparingObjectRead);
        let storage = f.storage.clone();
        let worker = Worker::spawn(storage.gate.clone(), move || {
            pollster::block_on(frozen_plan.publish(&storage))
        });
        f.storage.gate.entered();
        let tail_a = move_to(&mut f.session, &f.principal, f.a, [192., 96.]).await;
        let tail_b = move_to(&mut f.session, &f.principal, f.b, [256., 128.]).await;
        let m = f.session.edit_cursor();
        assert_eq!(m.seq, n.seq + 2);
        let current_a = body(&f.session, &f.principal, f.a).await;
        let current_b = body(&f.session, &f.principal, f.b).await;
        let change = |seed: &[u8], x: &str, y: &str| {
            let input = std::str::from_utf8(seed).unwrap();
            let before = "\"position\": [\n                      16.0,\n                      -0.0\n                    ]";
            assert_eq!(input.matches(before).count(), 1);
            input.replacen(before, &format!("\"position\": [\n                      {x},\n                      {y}\n                    ]"), 1).into_bytes()
        };
        assert_eq!(current_a, change(A_CANONICAL, "192.0", "96.0"));
        assert_eq!(current_b, change(B_CANONICAL, "256.0", "128.0"));
        let result = f.session.complete_session_save(worker.finish());
        assert_eq!(result.command.command_id, original.command_id);
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(result.saved_through, n);
        assert_eq!(f.session.edit_cursor(), m);
        assert_eq!(body(&f.session, &f.principal, f.a).await, current_a);
        assert_eq!(body(&f.session, &f.principal, f.b).await, current_b);
        assert_eq!(f.session.state().catalog.assets[&f.b], b_record);
        let revision = f.session.state().catalog.assets[&f.a]
            .current_revision
            .unwrap();
        let actual = f
            .session
            .read_saved_author_document(
                &f.principal,
                &ProjectSavedAuthorDocumentRequest {
                    project,
                    asset: f.a,
                    revision,
                    expected_project_revision: f.session.revision(),
                    max_bytes: CAP,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(actual.asset, f.a);
        assert_eq!(actual.revision, revision);
        assert!(actual.references.is_empty());
        assert_eq!(actual.bytes, expected_n);
        assert_eq!(f.session.flush_recovery().await.unwrap(), m.seq);
        let h = head(&f.root);
        let published = object(
            &f.root,
            &reference(
                &h["root_view"]["published_commit"],
                "published_commit",
                project,
            ),
        );
        let disk_catalog: db::ResourceCatalog = serde_json::from_value(object(
            &f.root,
            &reference(&published["catalog"], "catalog", project),
        ))
        .unwrap();
        let record = &disk_catalog.revisions[&revision];
        assert_eq!(record.asset_id, f.a);
        assert_eq!(record.blobs.len(), 1);
        let content = &record.blobs[0];
        assert_eq!(content.role, "content");
        assert_eq!(content.blob, db::BlobId::for_bytes(&expected_n));
        assert_eq!(content.len, expected_n.len() as u64);
        let hash = content.blob.hex();
        assert_eq!(
            fs::read(f.root.join(".cell/objects").join(&hash[..2]).join(hash)).unwrap(),
            expected_n
        );
        assert_eq!(actual.hash, content.blob);
        let image = indexed_image(&f.root, &h, project, &image_id);
        assert_eq!(image["id"], image_id);
        assert_eq!(image["representation"]["kind"], "full");
        assert_ne!(
            disk_owner(&f.root, &h, f.a, project).author["image"],
            image_id
        );
        assert_eq!(saved(&f.session, &f.principal, f.b).await, f.initial_b);
        let entries = audit.history().await;
        assert_eq!(
            entries.0[0], initial_entries.0[0],
            "the original logical ID, creator CID and entry digest remain unchanged"
        );
        assert_eq!(
            entries.0.iter().map(|e| e.creator).collect::<Vec<_>>(),
            [f.n_cid, original.command_id, tail_a, tail_b]
        );
        assert!(entries.1.is_empty());
        let ids: BTreeSet<_> = entries.0.iter().map(|e| e.logical_id).collect();
        assert_eq!(ids.len(), entries.0.len());
        assert_ne!(A_REVERSED, A_CANONICAL);
        assert_ne!(B_PRETTY, B_CANONICAL);
    });
}
