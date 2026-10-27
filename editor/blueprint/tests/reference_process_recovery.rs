//! R3-D actual Native child-process interruption. No production fault switch.
#![cfg(all(feature = "memory-first-authoring", unix, not(target_arch = "wasm32")))]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{Effect, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::*;
use cell_storage::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
const ROOT: &str =
    "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3d-core-faults/native-process";
const PROFILE: &str = "qa.reference-process-recovery.v1";
const HEAD: &str = ".cell/HEAD.json";
const MAX_BODY: usize = 32 * 1024 * 1024;
type Session = ProjectResourceSession<GatedFs, SystemIdGenerator>;
#[derive(Clone)]
struct GatedFs {
    fs: Arc<DesktopFsStorage>,
    gate: Arc<Mutex<Option<String>>>,
    heads: Arc<AtomicUsize>,
    root: PathBuf,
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
            gate: Arc::new(Mutex::new(None)),
            heads: Arc::new(AtomicUsize::new(0)),
            root: root.clone(),
        }
    }
    fn barrier(&self, point: &str, proposed: &[u8]) {
        if self.gate.lock().unwrap().as_deref() != Some(point) {
            return;
        }
        let dir = PathBuf::from(std::env::var("CELL_R3D_ROOT").unwrap());
        let head = std::fs::read(self.root.join(HEAD)).unwrap();
        let record = serde_json::json!({"point":point,"pid":std::process::id(),"path":HEAD,"head":serde_json::from_slice::<serde_json::Value>(&head).unwrap(),"proposed":serde_json::from_slice::<serde_json::Value>(proposed).unwrap(),"head_attempts":self.heads.load(Ordering::SeqCst),"owner":serde_json::from_slice::<ProjectWriteLeaseRecord>(&std::fs::read(self.root.join(".cell/session.lock")).unwrap()).unwrap()});
        write_json(&dir.join("barrier.json"), &record);
        // Remain in the actual Storage operation until the parent kills this child.
        loop {
            std::thread::park_timeout(Duration::from_secs(1));
        }
    }
}
fn write_json(path: &std::path::Path, value: &serde_json::Value) {
    let temporary = path.with_extension("tmp");
    let mut f = std::fs::File::create(&temporary).unwrap();
    f.write_all(&serde_json::to_vec_pretty(value).unwrap())
        .unwrap();
    f.sync_all().unwrap();
    drop(f);
    std::fs::rename(&temporary, path).unwrap();
}
impl Storage for GatedFs {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.fs.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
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
        if p.path() != HEAD {
            return self.fs.write_atomic(p, b, c);
        }
        let n = self.heads.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            self.barrier("source", b);
        }
        if n == 2 {
            self.barrier("intent", b);
        }
        self.fs.write_atomic(p, b, c)?;
        if n == 2 {
            self.barrier("final", b);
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

struct Fixture {
    session: Session,
    storage: GatedFs,
    principal: PrincipalContext,
    a: db::AssetId,
    b: db::AssetId,
    initial_a: Vec<u8>,
    initial_b: Vec<u8>,
    author_query: ProjectCommandResultQuery,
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
) -> ProjectCommandResultQuery {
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
    ProjectCommandResultQuery {
        project: session.state().catalog.project_id,
        original: ProjectCommandResultBinding::Author { request: original },
        max_bytes: 1 << 20,
    }
}
impl Fixture {
    async fn new(_case: &str) -> Self {
        let parent = PathBuf::from(std::env::var("CELL_R3D_ROOT").unwrap());
        std::fs::create_dir_all(&parent).unwrap();
        let directory = parent.join("child");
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
        let author_query = move_to(&mut session, &principal, a, [96., 48.]).await;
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
            author_query,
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

#[test]
fn native_process_child() {
    let Ok(case) = std::env::var("CELL_R3D_CASE") else {
        return;
    };
    pollster::block_on(async {
        let mut f = Fixture::new(&case).await;
        let original = f.save_request("R3-D original Save, never reissued");
        let plan = f
            .prepare(&original, ProjectSessionSaveHistory::Preserve)
            .await;
        let query = plan.result_query(1 << 20).unwrap();
        let dir = PathBuf::from(std::env::var("CELL_R3D_ROOT").unwrap());
        let author_fact = f
            .session
            .query_command_result(&f.principal, &f.author_query, &OperationContext::default())
            .unwrap();
        write_json(
            &dir.join("before.json"),
            &serde_json::json!({
              "project":f.session.state().catalog.project_id,"a":f.a,"b":f.b,
              "query":query,"author_query":f.author_query,"author_fact":author_fact,
              "author_a":body(&f.session,&f.principal,f.a).await,
              "initial_a":f.initial_a,"initial_b":f.initial_b,
              "history":f.session.history_state(),"cursor":f.session.edit_cursor(),
              "source_head":std::fs::read(f.storage.root.join(HEAD)).unwrap()
            }),
        );
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        f.storage.heads.store(0, Ordering::SeqCst);
        *f.storage.gate.lock().unwrap() = Some(case);
        let _ = frozen.publish(&f.storage).await;
        panic!("child unexpectedly passed actual IO barrier");
    });
}
// A failing parent assertion must not leave its own blocked child behind.
struct OwnedChild(std::process::Child);
impl std::ops::Deref for OwnedChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for OwnedChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
fn snapshot_files(root: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &std::path::Path, p: &std::path::Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(p).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let name = p.strip_prefix(root).unwrap().to_string_lossy().to_string();
                out.insert(name, std::fs::read(p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
// Only exact OS writer protocol records belonging to these two owners are
// excluded from the author-material oracle. All bytes are retained separately.
fn lease_protocol_file(
    path: &str,
    bytes: &[u8],
    old: &ProjectWriteLeaseRecord,
    current: &ProjectWriteLeaseRecord,
) -> bool {
    let owners = [old, current];
    if path == ".cell/session.lock" {
        let record: ProjectWriteLeaseRecord =
            serde_json::from_slice(bytes).expect("valid owner record");
        assert!(owners.contains(&&record));
        return true;
    }
    for owner in owners {
        if path
            == format!(
                ".cell/journal/lease-heartbeats/{}.json",
                owner.lease_id.as_raw()
            )
        {
            let record: serde_json::Value =
                serde_json::from_slice(bytes).expect("valid heartbeat record");
            assert_eq!(record.as_object().unwrap().len(), 3);
            assert_eq!(record["version"], 1);
            assert_eq!(
                record["lease_id"],
                serde_json::to_value(owner.lease_id).unwrap()
            );
            assert!(record["heartbeat_unix_ms"].as_u64().is_some());
            return true;
        }
    }
    let prefix = format!(".cell/journal/stale-leases/{}-", old.lease_id.as_raw());
    let suffix = format!("-{}.json", current.lease_id.as_raw());
    if let Some(timestamp) = path
        .strip_prefix(&prefix)
        .and_then(|v| v.strip_suffix(&suffix))
    {
        if !timestamp.is_empty()
            && timestamp.bytes().all(|b| b.is_ascii_digit())
            && timestamp.parse::<u64>().is_ok()
        {
            let record: ProjectWriteLeaseRecord =
                serde_json::from_slice(bytes).expect("valid archived owner");
            assert_eq!(&record, old);
            return true;
        }
    }
    if path == format!(".cell/session.reclaim-{}", old.lease_id.as_raw()) {
        assert_eq!(bytes, current.lease_id.to_string().as_bytes());
        assert_eq!(bytes.len(), 49);
        return true;
    }
    false
}
fn author_files(
    files: &BTreeMap<String, Vec<u8>>,
    old: &ProjectWriteLeaseRecord,
    current: &ProjectWriteLeaseRecord,
) -> BTreeMap<String, Vec<u8>> {
    files
        .iter()
        .filter(|(p, b)| !lease_protocol_file(p, b, old, current))
        .map(|(p, b)| (p.clone(), b.clone()))
        .collect()
}
fn assert_lease_filter_negative_paths(
    old: &ProjectWriteLeaseRecord,
    current: &ProjectWriteLeaseRecord,
) {
    let foreign: ProjectLeaseId = SystemIdGenerator.generate();
    for path in [
        format!(".cell/session.reclaim-{}", foreign.as_raw()),
        format!(".cell/session.reclaim-{}.extra", old.lease_id.as_raw()),
        "Content/release.bp".into(),
        "Content/session.lock.bp".into(),
        ".cell/journal/lease-heartbeats/foreign.json".into(),
        ".cell/metadata-lease.json".into(),
    ] {
        assert!(
            !lease_protocol_file(&path, b"author bytes", old, current),
            "must retain {path}"
        );
    }
}
fn run_kill_case(case: &str) {
    let unique: ProjectCommandId = SystemIdGenerator.generate();
    let dir = PathBuf::from(ROOT).join(format!("{case}-{unique}"));
    std::fs::create_dir_all(&dir).unwrap();
    let stdout = std::fs::File::create(dir.join("child.stdout.log")).unwrap();
    let stderr = std::fs::File::create(dir.join("child.stderr.log")).unwrap();
    let mut child = OwnedChild(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "native_process_child", "--nocapture"])
            .env("CELL_R3D_CASE", case)
            .env("CELL_R3D_ROOT", &dir)
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    while !dir.join("barrier.json").exists() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("child exited {status}; evidence {}", dir.display());
        }
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            let _ = child.wait();
            panic!("barrier timeout: {}", dir.display());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let barrier: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("barrier.json")).unwrap()).unwrap();
    assert_eq!(barrier["pid"].as_u64().unwrap(), u64::from(child.id()));
    assert_eq!(barrier["point"], case);
    let before: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("before.json")).unwrap()).unwrap();
    let project: db::ProjectId = serde_json::from_value(before["project"].clone()).unwrap();
    let root = dir.join("child/formal.cell");
    let workspace = db::ProjectWorkspace::open(&root).unwrap();
    let busy = ProjectWriteLease::acquire(workspace.layout(), project);
    assert!(
        matches!(busy, Err(ProjectLeaseError::Busy(_))),
        "live child must exclusively own lease"
    );
    // kill targets only the Child returned above; wait reaps it before takeover.
    child.kill().unwrap();
    let killed = child.wait().unwrap();
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(killed.signal(), Some(9), "actual SIGKILL exit required");
    let disk_before = snapshot_files(&root);
    write_json(
        &dir.join("interrupted-files.json"),
        &serde_json::to_value(&disk_before).unwrap(),
    );
    let interrupted = std::fs::read(root.join(HEAD)).unwrap();
    std::fs::write(dir.join("interrupted-head.json"), &interrupted).unwrap();
    let head: serde_json::Value = serde_json::from_slice(&interrupted).unwrap();
    let source: Vec<u8> = serde_json::from_value(before["source_head"].clone()).unwrap();
    let source_head: serde_json::Value = serde_json::from_slice(&source).unwrap();
    if case == "source" {
        assert_eq!(interrupted, source);
    } else if case == "intent" {
        assert_eq!(head["phase"], "intent");
        assert!(!head["pending_plan"].is_null());
    } else {
        assert_eq!(head["phase"], "ready");
        assert_eq!(head, barrier["proposed"]);
    }
    let old_lease: ProjectWriteLeaseRecord =
        serde_json::from_slice(&std::fs::read(root.join(".cell/session.lock")).unwrap()).unwrap();
    assert_eq!(old_lease.process_id, child.id());
    assert_eq!(old_lease.project_id, project);
    assert_eq!(serde_json::to_value(&old_lease).unwrap(), barrier["owner"]);
    pollster::block_on(async {
        let storage = GatedFs::new(&root);
        let session = guarded_open(&root, project, storage.clone()).await;
        let current: ProjectWriteLeaseRecord =
            serde_json::from_slice(&std::fs::read(root.join(".cell/session.lock")).unwrap())
                .unwrap();
        assert_ne!(current.lease_id, old_lease.lease_id);
        assert_eq!(current.process_id, std::process::id());
        assert_eq!(current.project_id, project);
        assert_lease_filter_negative_paths(&old_lease, &current);
        let disk_before = author_files(&disk_before, &old_lease, &current);
        let principal = principal_from_our_formal_baseline(&session.state().catalog);
        let a = serde_json::from_value(before["a"].clone()).unwrap();
        let b = serde_json::from_value(before["b"].clone()).unwrap();
        assert_eq!(
            body(&session, &principal, a).await,
            serde_json::from_value::<Vec<u8>>(before["author_a"].clone()).unwrap()
        );
        assert_eq!(
            body(&session, &principal, b).await,
            serde_json::from_value::<Vec<u8>>(before["initial_b"].clone()).unwrap()
        );
        assert_eq!(
            saved(&session, &principal, b).await,
            serde_json::from_value::<Vec<u8>>(before["initial_b"].clone()).unwrap()
        );
        let aq = serde_json::from_value(before["author_query"].clone()).unwrap();
        let author_fact = session
            .query_command_result(&principal, &aq, &OperationContext::default())
            .unwrap();
        // Save may retire detail bytes; compare immutable original author fact.
        assert!(
            matches!(&author_fact,ProjectCommandResultState::Settled{fact,..} if fact.outcome==ProjectSettledCommandOutcome::AuthorAccepted)
        );
        let fact = |v: serde_json::Value| v["fact"].clone();
        assert_eq!(
            fact(serde_json::to_value(&author_fact).unwrap()),
            fact(before["author_fact"].clone())
        );
        let q = serde_json::from_value(before["query"].clone()).unwrap();
        let result = session
            .query_command_result(&principal, &q, &OperationContext::default())
            .unwrap();
        if case == "source" {
            assert!(!matches!(result, ProjectCommandResultState::Settled { .. }));
            assert_eq!(
                saved(&session, &principal, a).await,
                serde_json::from_value::<Vec<u8>>(before["initial_a"].clone()).unwrap()
            );
            assert_eq!(
                serde_json::to_value(session.history_state()).unwrap(),
                before["history"]
            );
            assert_eq!(std::fs::read(root.join(HEAD)).unwrap(), source);
        } else {
            assert!(
                matches!(&result,ProjectCommandResultState::Settled{fact,..} if matches!(fact.outcome,ProjectSettledCommandOutcome::PublicationApplied{..}))
            );
            assert_eq!(
                saved(&session, &principal, a).await,
                serde_json::from_value::<Vec<u8>>(before["author_a"].clone()).unwrap()
            );
            let final_head: serde_json::Value =
                serde_json::from_slice(&std::fs::read(root.join(HEAD)).unwrap()).unwrap();
            if case == "intent" {
                assert_eq!(
                    final_head, barrier["proposed"],
                    "cold restart must finish the exact original candidate"
                );
            }
            assert_eq!(
                final_head["storage_generation"].as_u64().unwrap(),
                source_head["storage_generation"].as_u64().unwrap() + 2
            );
            if case == "final" {
                assert_eq!(storage.heads.load(Ordering::SeqCst), 0);
                assert_eq!(std::fs::read(root.join(HEAD)).unwrap(), interrupted);
            }
        }
        let runtime_files = snapshot_files(&root);
        write_json(
            &dir.join("recovered-all-files.json"),
            &serde_json::to_value(&runtime_files).unwrap(),
        );
        let disk_after = author_files(&runtime_files, &old_lease, &current);
        for (path, bytes) in &disk_before {
            if path != HEAD {
                assert_eq!(
                    disk_after.get(path),
                    Some(bytes),
                    "original immutable material changed: {path}"
                );
            }
        }
        if case != "intent" {
            assert_eq!(
                disk_after, disk_before,
                "Source/Final reopen must not republish"
            );
        }
        write_json(
            &dir.join("recovered-files.json"),
            &serde_json::to_value(&disk_after).unwrap(),
        );
        write_json(
            &dir.join("recovered.json"),
            &serde_json::json!({"result":result,"author_result":author_fact,"lease":current,"history":session.history_state(),"cursor":session.edit_cursor(),"head_writes":storage.heads.load(Ordering::SeqCst)}),
        );
    });
    println!(
        "R3-D actual child SIGKILL/{case} evidence={}",
        dir.display()
    );
}
#[test]
fn native_sigkill_source_preserves_synced_author_without_applied_save() {
    run_kill_case("source");
}
#[test]
fn native_sigkill_intent_recovers_original_plan() {
    run_kill_case("intent");
}
#[test]
fn native_sigkill_final_reopens_without_republication() {
    run_kill_case("final");
}
