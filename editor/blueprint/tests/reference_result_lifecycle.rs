//! Independent R3-C public Blueprint result lifecycle acceptance.
//! A backend reopen is not a process/browser cold start. These same two logical
//! cases must execute on Native and Chrome; compilation alone is not acceptance.
#![cfg(feature = "memory-first-authoring")]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const PROFILE: &str = "qa.reference-result-lifecycle.v1";
const LIMIT: usize = 32 * 1024 * 1024;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025";
static CASE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new(case: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let parent = std::path::Path::new(ROOT).join("p3-r3c-result-lifecycle/public-tests");
            std::fs::create_dir_all(&parent).unwrap();
            let unique: ProjectCommandId = SystemIdGenerator.generate();
            let directory = parent.join(format!("{case}-{unique}"));
            std::fs::create_dir(&directory).unwrap();
            println!("reference loop task-owned Fs root={}", directory.display());
            Self { directory }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = case;
            println!("reference loop real WebProvider/IDB; use isolated QA profile/origin");
            Self {}
        }
    }
    async fn provider(&self) -> ProjectStoreProviderHandle {
        #[cfg(not(target_arch = "wasm32"))]
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        #[cfg(target_arch = "wasm32")]
        let provider: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    vec![
                        ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new("Graphs/A.bp").unwrap(),
                            display_name: "Owner A".into(),
                        },
                        ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new("Graphs/B.bp").unwrap(),
                            display_name: "Owner B".into(),
                        },
                    ],
                )
                .unwrap(),
            ))
            .unwrap();
        provider
    }
    fn request(&self, name: &str) -> ProjectCreateRequest {
        ProjectCreateRequest {
            name: name.into(),
            #[cfg(not(target_arch = "wasm32"))]
            locator: Some(ProjectLocator::DesktopPath(
                self.directory.join("created.cell"),
            )),
            #[cfg(target_arch = "wasm32")]
            locator: None,
        }
    }
    fn locator(&self, project: db::ProjectId) -> ProjectLocator {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = project;
            ProjectLocator::DesktopPath(self.directory.join("created.cell"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            ProjectLocator::BrowserProject(project)
        }
    }
}

async fn create(
    backend: &Backend,
    provider: &ProjectStoreProviderHandle,
    pair: bool,
) -> ProjectSessionHandle {
    let request = backend.request(if pair {
        "Reference pair"
    } else {
        "Reference empty"
    });
    let request = if pair {
        ProjectLifecycleRequest::create_with_profile(request, PROFILE.into())
    } else {
        ProjectLifecycleRequest::create(request)
    };
    let cid = request.command_id;
    let result = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(request)
        .await;
    assert_eq!(result.command_id, cid);
    match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            assert_eq!(session.manifest().format, db::PROJECT_FORMAT);
            assert_eq!(
                session.manifest().format_version,
                db::PROJECT_FORMAT_VERSION
            );
            session
        }
        _ => panic!("formal create did not return Created; no legacy/toy fallback"),
    }
}

async fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}
async fn saved(session: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    let revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .expect("formally created owner has a saved baseline");
    session
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                revision,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}
fn bytes(document: &ProjectAuthorDocument) -> Vec<u8> {
    document.document.bytes.materialize(LIMIT).unwrap().to_vec()
}

#[derive(Debug, PartialEq)]
struct Observation {
    catalog: serde_json::Value,
    history: ProjectHistoryState,
    cursor: ProjectEditCursor,
    // Only test oracles: complete reads at explicit projection boundaries,
    // never another producer/reducer or an author-body cache used for writes.
    author: BTreeMap<db::AssetId, (Vec<u8>, u64, bool, Option<db::AssetRevisionId>)>,
    saved: BTreeMap<db::AssetId, Vec<u8>>,
}
async fn observe(session: &ProjectSessionHandle, owners: [db::AssetId; 2]) -> Observation {
    let mut docs = BTreeMap::new();
    let mut saved_docs = BTreeMap::new();
    for asset in owners {
        let read = author(session, asset).await;
        docs.insert(
            asset,
            (
                bytes(&read),
                read.document.revision,
                read.document.dirty,
                read.saved_revision,
            ),
        );
        saved_docs.insert(asset, saved(session, asset).await);
    }
    Observation {
        catalog: serde_json::to_value(session.current_catalog().unwrap()).unwrap(),
        history: session.history_state().unwrap(),
        cursor: session.edit_cursor().unwrap(),
        author: docs,
        saved: saved_docs,
    }
}

// Owns no author authority: immutable backend bytes are read solely as an oracle.
struct Disk {
    project: db::ProjectId,
    #[cfg(not(target_arch = "wasm32"))]
    lease_receipts: std::path::PathBuf,
    #[cfg(not(target_arch = "wasm32"))]
    storage: cell_storage::DesktopFsStorage,
    #[cfg(target_arch = "wasm32")]
    storage: cell_storage::WebStorage,
}
impl Disk {
    async fn open(backend: &Backend, project: db::ProjectId) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let storage = {
            let _ = project;
            cell_storage::DesktopFsStorage::builder()
                .mount(
                    cell_storage::StorageScheme::Project,
                    backend.directory.join("created.cell"),
                )
                .build()
                .unwrap()
        };
        #[cfg(target_arch = "wasm32")]
        let storage = {
            let _ = backend;
            cell_storage::WebStorage::open(&format!("cell-baseline-1-project-{project}"))
                .await
                .unwrap()
        };
        Self {
            storage,
            project,
            #[cfg(not(target_arch = "wasm32"))]
            lease_receipts: backend.directory.join("lease-observations.jsonl"),
        }
    }
    async fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        use cell_storage::{AsyncStorage, StorageScheme, VirtualPath};
        #[cfg(not(target_arch = "wasm32"))]
        let (owner_path, owner_bytes, owner, heartbeat) = {
            let owner_path =
                VirtualPath::new(StorageScheme::Project, ".cell/session.lock").unwrap();
            let owner_bytes = self
                .storage
                .read_async(&owner_path, &OperationContext::default())
                .await
                .unwrap();
            let owner: ProjectWriteLeaseRecord = serde_json::from_slice(&owner_bytes).unwrap();
            assert_eq!(owner.version, 1);
            assert_eq!(owner.project_id, self.project);
            assert_eq!(owner.process_id, std::process::id());
            assert!(!owner.process_start_token.as_deref().unwrap().is_empty());
            let heartbeat_path = VirtualPath::new(
                StorageScheme::Project,
                format!(
                    ".cell/journal/lease-heartbeats/{}.json",
                    owner.lease_id.as_raw()
                ),
            )
            .unwrap();
            let heartbeat_bytes = self
                .storage
                .read_async(&heartbeat_path, &OperationContext::default())
                .await
                .unwrap();
            let heartbeat: serde_json::Value = serde_json::from_slice(&heartbeat_bytes).unwrap();
            assert_eq!(heartbeat["version"], 1);
            assert_eq!(heartbeat["lease_id"], serde_json::json!(owner.lease_id));
            assert!(heartbeat["heartbeat_unix_ms"].as_u64().unwrap() >= owner.created_unix_ms);
            // Only the owning lease's exact protocol paths may be excluded.
            let valid = format!(
                "project://.cell/journal/lease-heartbeats/.heartbeat-{}-{}-1.tmp",
                owner.lease_id.as_raw(),
                owner.process_id
            );
            assert!(own_heartbeat_path(&valid, &owner));
            let foreign_pid = format!(
                "project://.cell/journal/lease-heartbeats/.heartbeat-{}-{}-1.tmp",
                owner.lease_id.as_raw(),
                owner.process_id.saturating_add(1)
            );
            assert!(!own_heartbeat_path(&foreign_pid, &owner));
            let foreign_lease: ProjectLeaseId = SystemIdGenerator.generate();
            let foreign_json = format!(
                "project://.cell/journal/lease-heartbeats/{}.json",
                foreign_lease.as_raw()
            );
            assert!(!own_heartbeat_path(&foreign_json, &owner));
            assert!(!own_heartbeat_path(
                &valid.replace("-1.tmp", "-x.tmp"),
                &owner
            ));
            assert!(!own_heartbeat_path(&format!("{valid}.json"), &owner));
            assert!(!own_heartbeat_path(
                &valid.replace("lease-heartbeats/", "lease-heartbeats-copy/"),
                &owner
            ));
            assert!(!own_heartbeat_path(
                "project://.cell/journal/lease-heartbeats/foreign.json",
                &owner
            ));
            (owner_path, owner_bytes, owner, heartbeat)
        };
        #[cfg(not(target_arch = "wasm32"))]
        let mut excluded_lease_paths = Vec::new();
        let mut pending = vec![VirtualPath::new(StorageScheme::Project, ".cell").unwrap()];
        let mut files = BTreeMap::new();
        while let Some(path) = pending.pop() {
            for entry in self.storage.list_async(&path).await.unwrap() {
                if entry.is_directory {
                    pending.push(entry.path);
                } else {
                    #[cfg(not(target_arch = "wasm32"))]
                    if own_heartbeat_path(&entry.path.to_string(), &owner) {
                        // Filter before read: an atomic heartbeat temporary may
                        // legitimately be renamed away immediately after list.
                        excluded_lease_paths.push((entry.path.to_string(), entry.len));
                        continue;
                    }
                    let data = self
                        .storage
                        .read_async(
                            &entry.path,
                            &OperationContext::default().with_budget(64 << 20),
                        )
                        .await
                        .unwrap();
                    files.insert(entry.path.to_string(), data);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use std::io::Write;
            let after = self
                .storage
                .read_async(&owner_path, &OperationContext::default())
                .await
                .unwrap();
            assert_eq!(
                after, owner_bytes,
                "snapshot must retain the same live writer owner"
            );
            let receipt = serde_json::json!({
                "project": self.project, "owner": owner, "heartbeat": heartbeat,
                "owner_bytes_digest": db::BlobId::for_bytes(&owner_bytes),
                "excluded_lease_paths": excluded_lease_paths,
                "work_file_count": files.len(),
                "contract": "only exact current owner heartbeat json and atomic temporary paths; owner checked before and after"
            });
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.lease_receipts)
                .unwrap();
            serde_json::to_writer(&mut log, &receipt).unwrap();
            log.write_all(b"\n").unwrap();
        }
        files
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn own_heartbeat_path(path: &str, owner: &ProjectWriteLeaseRecord) -> bool {
    let directory = "project://.cell/journal/lease-heartbeats/";
    let Some(name) = path.strip_prefix(directory) else {
        return false;
    };
    if name == format!("{}.json", owner.lease_id.as_raw()) {
        return true;
    }
    let prefix = format!(
        ".heartbeat-{}-{}-",
        owner.lease_id.as_raw(),
        owner.process_id
    );
    let Some(counter) = name
        .strip_prefix(&prefix)
        .and_then(|suffix| suffix.strip_suffix(".tmp"))
    else {
        return false;
    };
    // Mirrors lease.rs AtomicU64 sequence, with no separators or suffixes.
    !counter.is_empty()
        && !counter.starts_with('0')
        && counter.bytes().all(|b| b.is_ascii_digit())
        && counter.parse::<u64>().is_ok()
}

fn settled(
    session: &ProjectSessionHandle,
    query: &ProjectCommandResultQuery,
    expired: bool,
) -> ProjectSettledCommandFact {
    match session
        .query_command_result(query, &OperationContext::default())
        .unwrap()
    {
        ProjectCommandResultState::Settled { fact, details } => {
            assert_eq!(
                matches!(details, ProjectCommandResultDetails::Expired),
                expired,
                "{details:?}"
            );
            fact
        }
        other => panic!("original settled fact lost: {other:?}"),
    }
}

async fn prepare_move(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    position: [f64; 2],
) -> ProjectPreparedSessionEdit {
    let snapshot = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    let doc = decode_program(&bytes(&author(session, asset).await)).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition.graph(doc.main_graph).unwrap().nodes[0].id;
    let request =
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), graph),
            operation: "blueprint.nodes_move".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                        node_semantic_ref(asset.into_raw(), graph, node),
                    ))]),
                ),
                (
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::List(
                        position.into_iter().map(SemanticValue::Number).collect(),
                    )]),
                ),
            ]),
            expected_revision: Some(snapshot.document_revision),
            dry_run: false,
        };
    session
        .prepare_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction { asset, request },
            "R3-C actual Blueprint move".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap()
}

async fn replay(session: &ProjectSessionHandle, query: &ProjectCommandResultQuery, expired: bool) {
    match &query.original {
        ProjectCommandResultBinding::Author { request } => {
            let c = &request.command;
            let result = session
                .accept_session_edit(
                    c.command_id,
                    c.command.clone(),
                    c.label.clone(),
                    c.expected_revision,
                    request.expected,
                )
                .await
                .unwrap();
            assert_eq!(
                result.status,
                if expired {
                    ProjectSessionEditStatus::ResultDetailsExpired
                } else {
                    ProjectSessionEditStatus::AcceptedInSession
                }
            );
            let fact = settled(session, query, expired);
            assert_eq!(
                (
                    result.published_revision,
                    result.from,
                    result.to,
                    result.history
                ),
                (fact.published_revision, fact.from, fact.to, fact.history)
            );
        }
        ProjectCommandResultBinding::Save {
            request,
            expected,
            history,
        } => {
            let result = session
                .save_all_session_edits_with_history(
                    request.command_id,
                    request.label.clone(),
                    request.expected_revision,
                    *expected,
                    *history,
                )
                .await
                .unwrap();
            assert_eq!(
                result.command.status,
                if expired {
                    ProjectCommandStatus::ResultDetailsExpired
                } else {
                    ProjectCommandStatus::Applied
                }
            );
            let fact = settled(session, query, expired);
            assert_eq!(
                (result.command.revision, result.command.history),
                (fact.published_revision, fact.history)
            );
        }
    }
    let mut wrong = query.clone();
    let c = match &mut wrong.original {
        ProjectCommandResultBinding::Author { request } => &mut request.command,
        ProjectCommandResultBinding::Save { request, .. } => request,
    };
    c.label.push_str(" changed binding");
    assert!(
        session
            .query_command_result(&wrong, &OperationContext::default())
            .is_err()
    );
    match &wrong.original {
        ProjectCommandResultBinding::Author { request } => {
            let c = &request.command;
            if let Ok(result) = session
                .accept_session_edit(
                    c.command_id,
                    c.command.clone(),
                    c.label.clone(),
                    c.expected_revision,
                    request.expected,
                )
                .await
            {
                assert!(matches!(
                    result.status,
                    ProjectSessionEditStatus::Rejected | ProjectSessionEditStatus::Conflict
                ));
            }
        }
        ProjectCommandResultBinding::Save {
            request,
            expected,
            history,
        } => {
            if let Ok(result) = session
                .save_all_session_edits_with_history(
                    request.command_id,
                    request.label.clone(),
                    request.expected_revision,
                    *expected,
                    *history,
                )
                .await
            {
                assert!(matches!(
                    result.command.status,
                    ProjectCommandStatus::Rejected | ProjectCommandStatus::Conflict
                ));
            }
        }
    }
}

async fn unchanged_replay(
    session: &ProjectSessionHandle,
    disk: &Disk,
    owners: [db::AssetId; 2],
    query: &ProjectCommandResultQuery,
    expired: bool,
    fact: &ProjectSettledCommandFact,
) {
    let before = observe(session, owners).await;
    let files = disk.snapshot().await;
    assert_eq!(&settled(session, query, expired), fact);
    let mut tiny = query.clone();
    tiny.max_bytes = 1;
    assert!(
        session
            .query_command_result(&tiny, &OperationContext::default())
            .is_err()
    );
    let mut foreign = query.clone();
    foreign.project = SystemIdGenerator.generate();
    assert!(
        session
            .query_command_result(&foreign, &OperationContext::default())
            .is_err()
    );
    assert_eq!(
        &settled(session, query, expired),
        fact,
        "query failure cannot clear original fact"
    );
    replay(session, query, expired).await;
    assert_eq!(observe(session, owners).await, before);
    assert_eq!(
        disk.snapshot().await,
        files,
        "queries and old CID must not mutate HEAD/CAS/history files"
    );
}

async fn lifecycle(window: bool) {
    let backend = Backend::new(if window { "window" } else { "save" });
    let provider = backend.provider().await;
    let session = create(&backend, &provider, true).await;
    let project = session.manifest().project_id;
    let catalog = session.current_catalog().unwrap();
    let owner = |path: &str| {
        catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == path)
            .unwrap()
            .id
    };
    let owners = [owner("Graphs/A.bp"), owner("Graphs/B.bp")];
    let disk = Disk::open(&backend, project).await;
    let plan = prepare_move(&session, owners[0], [96., 48.]).await;
    let query = plan
        .result_query(1 << 20)
        .expect("exact Core principal and request");
    let accepted = session.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    let fact = settled(&session, &query, false);
    unchanged_replay(&session, &disk, owners, &query, false, &fact).await;
    let mut no_op = None;
    if window {
        // 256 is the existing public delivery window; natural accepting commands,
        // not a fabricated watermark or private StateRoot mutation.
        let initial = prepare_move(&session, owners[1], [160., 80.]).await;
        session.apply_prepared_session_edit(initial).await.unwrap();
        let stable_cursor = session.edit_cursor().unwrap();
        for _ in 0..256 {
            let plan = prepare_move(&session, owners[1], [160., 80.]).await;
            let query = plan.result_query(1 << 20).unwrap();
            let result = session.apply_prepared_session_edit(plan).await.unwrap();
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(
                result.from, result.to,
                "no-op consumes a fact ordinal, not an author cursor"
            );
            no_op = Some((query.clone(), settled(&session, &query, false)));
        }
        assert_eq!(
            session.edit_cursor().unwrap(),
            stable_cursor,
            "natural no-op facts must not advance author cursor"
        );
        session.flush_session_recovery().await.unwrap();
        let files = disk.snapshot().await;
        let head = files
            .iter()
            .find(|(path, _)| path.ends_with("/.cell/HEAD.json"))
            .expect("real HEAD")
            .1;
        let head: serde_json::Value = serde_json::from_slice(head).unwrap();
        assert!(
            head["root_view"]["covered_sequence"].as_u64().unwrap() > 0,
            "natural 256 maintenance must produce CP"
        );
        unchanged_replay(&session, &disk, owners, &query, true, &fact).await;
    }
    let save = session
        .prepare_session_save(
            SystemIdGenerator.generate(),
            None,
            "R3-C Save".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let save_query = save.result_query(1 << 20).unwrap();
    let saved_result = session.apply_prepared_session_save(save).await.unwrap();
    assert_eq!(saved_result.command.status, ProjectCommandStatus::Applied);
    let save_fact = settled(&session, &save_query, false);
    if let Some((query, fact)) = &no_op {
        unchanged_replay(&session, &disk, owners, query, true, fact).await;
    }
    unchanged_replay(&session, &disk, owners, &save_query, false, &save_fact).await;
    unchanged_replay(&session, &disk, owners, &query, true, &fact).await;
    // A new CID remains a valid author command after retirement.
    let next = prepare_move(&session, owners[0], [320., 180.]).await;
    assert_eq!(
        session
            .apply_prepared_session_edit(next)
            .await
            .unwrap()
            .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    session.flush_session_recovery().await.unwrap();
    let second = session
        .prepare_session_save(
            SystemIdGenerator.generate(),
            None,
            "R3-C next Save retires first Save".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let second_query = second.result_query(1 << 20).unwrap();
    assert_eq!(
        session
            .apply_prepared_session_save(second)
            .await
            .unwrap()
            .command
            .status,
        ProjectCommandStatus::Applied
    );
    settled(&session, &second_query, false);
    unchanged_replay(&session, &disk, owners, &query, true, &fact).await;
    unchanged_replay(&session, &disk, owners, &save_query, true, &save_fact).await;
    let expected = observe(&session, owners).await;
    drop(session);
    drop(provider);
    let provider = backend.provider().await;
    let reopened = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(observe(&reopened, owners).await, expected);
    unchanged_replay(&reopened, &disk, owners, &query, true, &fact).await;
    unchanged_replay(&reopened, &disk, owners, &save_query, true, &save_fact).await;
    if let Some((query, fact)) = &no_op {
        unchanged_replay(&reopened, &disk, owners, query, true, fact).await;
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_blueprint_save_retires_details_but_preserves_original_cid() {
    let _guard = CASE_LOCK.lock().unwrap();
    pollster::block_on(lifecycle(false));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_blueprint_save_retires_details_but_preserves_original_cid() {
    lifecycle(false).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn public_blueprint_256_window_eviction_preserves_fact_across_save_and_reopen() {
    let _guard = CASE_LOCK.lock().unwrap();
    pollster::block_on(lifecycle(true));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn public_blueprint_256_window_eviction_preserves_fact_across_save_and_reopen() {
    lifecycle(true).await;
}
