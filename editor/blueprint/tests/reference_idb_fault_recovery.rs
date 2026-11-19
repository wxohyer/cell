//! R3-D real IndexedDB failures on a nonempty public Blueprint Save.
//! Fresh guarded Core instances below are backend reconnects, not browser process cold starts.
#![cfg(all(feature = "memory-first-authoring", target_arch = "wasm32"))]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::{
    AsyncStorage, OperationContext, StorageScheme, VirtualPath, WebHybridStorage, WebStorage,
};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};
use wasm_bindgen::prelude::*;
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.reference-idb-fault.v1";
const LIMIT: usize = 32 * 1024 * 1024;
const HEAD: &str = "project://.cell/HEAD.json";
struct Backend;
impl Backend {
    fn new(_: &str) -> Self {
        Self
    }
    async fn provider(&self) -> ProjectStoreProviderHandle {
        let provider: ProjectStoreProviderHandle =
            Rc::new(WebProjectStoreProvider::open().await.unwrap());
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    ["Graphs/A.bp", "Graphs/B.bp"]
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
        provider
    }
    fn request(&self, name: &str) -> ProjectCreateRequest {
        ProjectCreateRequest {
            name: name.into(),
            locator: None,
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

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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

#[wasm_bindgen(inline_js = r#"
export function faultInstall(database, mode) {
 if(globalThis.__r3dFault)throw Error('fault already installed');
 const original=IDBObjectStore.prototype.put;
 const state={database,mode,hits:0,delegates:0,success:0,abort:0,complete:0,heads:[]};
 state.restore=()=>{IDBObjectStore.prototype.put=original;};
 IDBObjectStore.prototype.put=function(value,key){
  if(this.transaction.db.name!==database||this.name!=='files'||String(key)!=='project://.cell/HEAD.json')return original.apply(this,arguments);
  const bytes=Array.from(value), head=JSON.parse(new TextDecoder().decode(value));
  state.heads.push({bytes,head});
  const selected=mode==='abort'?head.phase==='intent':mode===head.phase;
  if(!selected||state.hits)return original.apply(this,arguments);
  state.hits++;
  const tx=this.transaction,originalAbort=tx.onabort,originalComplete=tx.oncomplete;
  if(typeof originalAbort!=='function'||typeof originalComplete!=='function')throw Error('missing original transaction ACK handlers');
  // Count the actual browser event before its Rust callback can wake/poll the
  // waiting future. A later addEventListener can run after Rust reads receipt.
  tx.onabort=function(event){
   if(event.type!=='abort'||this!==tx)throw Error('unexpected actual abort event');
   state.abort++;
   return originalAbort.call(this,event);
  };
  tx.oncomplete=function(event){
   if(event.type!=='complete'||this!==tx)throw Error('unexpected actual complete event');
   state.complete++;
   // ACK fault invokes the captured Rust failure callback directly. It does
   // not dispatch an abort event or call the actual-abort counting wrapper.
   return (mode==='abort'?originalComplete:originalAbort).call(this,event);
  };
  const request=original.apply(this,arguments);state.delegates++;
  request.addEventListener('success',()=>{state.success++;if(mode==='abort')tx.abort();},{once:true});
  return request;
 };
 globalThis.__r3dFault=state;
}
export function faultRestore(){const s=globalThis.__r3dFault;if(!s)return '{}';s.restore();delete globalThis.__r3dFault;const {restore,...r}=s;return JSON.stringify(r);}
export function watchInstall(database){
 const put=IDBObjectStore.prototype.put,del=IDBObjectStore.prototype.delete;const state={writes:0};
 const match=s=>s.transaction.db.name===database&&s.name==='files';
 IDBObjectStore.prototype.put=function(){if(match(this))state.writes++;return put.apply(this,arguments);};
 IDBObjectStore.prototype.delete=function(){if(match(this))state.writes++;return del.apply(this,arguments);};
 globalThis.__r3dWatch={state,restore:()=>{IDBObjectStore.prototype.put=put;IDBObjectStore.prototype.delete=del;}};
}
export function watchRestore(){const s=globalThis.__r3dWatch;if(!s)return -1;s.restore();delete globalThis.__r3dWatch;return s.state.writes;}
export function readColdFixture(){const value=localStorage.getItem('codex:r3d:idb:cold-fixture');if(!value)throw Error('fixture-only producer must run first in the same origin/profile');return value;}
export function keepEvidence(key,text){localStorage.setItem('codex:r3d:idb:'+key,text);console.log('R3D_IDB_FORENSIC '+text);}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    fn faultInstall(database: &str, mode: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn faultRestore() -> Result<String, JsValue>;
    #[wasm_bindgen(catch)]
    fn watchInstall(database: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    fn watchRestore() -> Result<u32, JsValue>;
    #[wasm_bindgen(catch)]
    fn readColdFixture() -> Result<String, JsValue>;
    #[wasm_bindgen(catch)]
    fn keepEvidence(key: &str, text: &str) -> Result<(), JsValue>;
}
struct Fault(bool);
impl Fault {
    fn new(db: &str, mode: &str) -> Self {
        faultInstall(db, mode).unwrap();
        Self(true)
    }
    fn restore(mut self) -> serde_json::Value {
        let raw = faultRestore().unwrap();
        self.0 = false;
        serde_json::from_str(&raw).unwrap()
    }
}
impl Drop for Fault {
    fn drop(&mut self) {
        if self.0 {
            let _ = faultRestore();
        }
    }
}
struct Watch(bool);
impl Watch {
    fn new(db: &str) -> Self {
        watchInstall(db).unwrap();
        Self(true)
    }
    fn restore(mut self) -> u32 {
        let n = watchRestore().unwrap();
        self.0 = false;
        n
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if self.0 {
            let _ = watchRestore();
        }
    }
}
type Core = ProjectResourceSession<WebHybridStorage, SystemIdGenerator>;
async fn core_open(project: db::ProjectId) -> Result<Core, ProjectResourceSessionError> {
    let lease = Rc::new(WebProjectWriteLease::acquire(project).await.unwrap());
    ProjectResourceSession::open_with_domains(
        WebHybridStorage::open(&format!("cell-baseline-1-project-{project}"))
            .await
            .unwrap(),
        ProjectAccessMode::Writable,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(BlueprintProjectAdapter::new())],
        Some(ProjectReferenceWriterGuard::web(lease)),
    )
    .await
}
async fn files(storage: &WebStorage) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![VirtualPath::root(StorageScheme::Project)];
    while let Some(p) = todo.pop() {
        for m in storage.list_async(&p).await.unwrap() {
            if m.is_directory {
                todo.push(m.path);
            } else {
                out.insert(
                    m.path.to_string(),
                    storage
                        .read_async(&m.path, &OperationContext::default().with_budget(m.len))
                        .await
                        .unwrap(),
                );
            }
        }
    }
    out
}
async fn core_body(s: &Core, p: &cell_permission::PrincipalContext, a: db::AssetId) -> Vec<u8> {
    s.read_domain_document(p, a)
        .await
        .unwrap()
        .bytes
        .materialize(LIMIT)
        .unwrap()
        .to_vec()
}
async fn core_saved(s: &Core, p: &cell_permission::PrincipalContext, a: db::AssetId) -> Vec<u8> {
    s.read_saved_author_document(
        p,
        &ProjectSavedAuthorDocumentRequest {
            project: s.state().catalog.project_id,
            asset: a,
            revision: s.state().catalog.assets[&a].current_revision.unwrap(),
            expected_project_revision: s.revision(),
            max_bytes: LIMIT as u64,
        },
        &OperationContext::default(),
    )
    .await
    .unwrap()
    .bytes
}
fn evidence(key: &str, value: serde_json::Value) {
    keepEvidence(key, &serde_json::to_string(&value).unwrap()).unwrap();
}
fn pending_save_plan(head: &serde_json::Value) -> (VirtualPath, db::BlobId) {
    assert_eq!(head["phase"], "intent");
    assert_eq!(head["pending_plan"]["role"], "publication_plan");
    let digest: db::BlobId =
        serde_json::from_value(head["pending_plan"]["digest"].clone()).unwrap();
    let hex = digest.hex();
    let path = format!("project://.cell/publish-plans/{}/{}", &hex[..2], hex)
        .parse()
        .unwrap();
    (path, digest)
}

fn inspect_save_plan(
    head: &serde_json::Value,
    files: &BTreeMap<String, Vec<u8>>,
) -> serde_json::Value {
    let (path, digest) = pending_save_plan(head);
    let bytes = &files[&path.to_string()];
    assert_eq!(
        bytes.len() as u64,
        head["pending_plan"]["length"].as_u64().unwrap()
    );
    assert_eq!(db::BlobId::for_bytes(bytes), digest);
    let plan = cell_project::inspect_packed_object_for_test(bytes).unwrap();
    assert_eq!(plan["project"], head["project"]);
    assert_eq!(plan["role"], "publication_plan");
    plan
}

async fn case(mode: &str, fixture_only: bool) {
    let backend = Backend::new(mode);
    let provider = backend.provider().await;
    let session = create(&backend, &provider, true).await;
    let project = session.manifest().project_id;
    let database = format!("cell-baseline-1-project-{project}");
    let cat = session.current_catalog().unwrap();
    let a = cat
        .assets
        .values()
        .find(|a| a.path.as_str() == "Graphs/A.bp")
        .unwrap()
        .id;
    let b = cat
        .assets
        .values()
        .find(|a| a.path.as_str() == "Graphs/B.bp")
        .unwrap()
        .id;
    let initial = observe(&session, [a, b]).await;
    let edit = prepare_move(&session, a, [96., 48.]).await;
    let author_query = edit.result_query(1 << 20).unwrap();
    let principal = match &author_query.original {
        ProjectCommandResultBinding::Author { request } => request.command.principal.clone(),
        _ => unreachable!(),
    };
    assert_eq!(
        session
            .apply_prepared_session_edit(edit)
            .await
            .unwrap()
            .status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    session.flush_session_recovery().await.unwrap();
    let before = observe(&session, [a, b]).await;
    let author_fact = serde_json::to_value(
        session
            .query_command_result(&author_query, &OperationContext::default())
            .unwrap(),
    )
    .unwrap()["fact"]
        .clone();
    drop(session);
    drop(provider);
    let mut s = core_open(project).await.unwrap();
    let storage = WebStorage::open(&database).await.unwrap();
    let source = storage
        .read_async(&HEAD.parse().unwrap(), &OperationContext::default())
        .await
        .unwrap();
    let request = ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: s.revision(),
        principal: principal.clone(),
        label: "R3D original Save".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::CommitWorkingCopy {
            asset: a,
            message: "R3D original Save".into(),
        },
    };
    let save = s
        .prepare_session_save_with_history(
            &request,
            s.edit_cursor(),
            ProjectSessionSaveHistory::Preserve,
        )
        .await
        .unwrap();
    let query = save.result_query(1 << 20).unwrap();
    let frozen = s.freeze_prepared_session_save(save).unwrap();
    let fault = Fault::new(&database, mode);
    let completed = frozen.publish(s.storage()).await;
    let receipt = fault.restore(); // Restore browser globals before every product assertion.
    let result = s.complete_session_save(completed);
    let interrupted = files(&storage).await;
    evidence(
        &format!("{project}:interrupted"),
        serde_json::json!({"mode":mode,"project":project,"database":database,"query":query,"author_query":author_query,"author_fact":author_fact,"source":source,"files":interrupted,"fault":receipt,"result":format!("{result:?}"),"author":before.author,"history":before.history,"initial_saved":initial.saved,"scope":"real IDB; guarded reconnect; not a new browser process"}),
    );
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert!(
        result
            .command
            .diagnostics
            .iter()
            .any(|d| d.code == ProjectErrorCode::RecoveryRequired)
    );
    assert_eq!(receipt["hits"], 1);
    assert_eq!(receipt["delegates"], 1);
    assert_eq!(receipt["success"], 1);
    assert_eq!(receipt["abort"], if mode == "abort" { 1 } else { 0 });
    assert_eq!(receipt["complete"], if mode == "abort" { 0 } else { 1 });
    let head = &interrupted[HEAD];
    let head_json: serde_json::Value = serde_json::from_slice(head).unwrap();
    if mode == "abort" {
        assert_eq!(head, &source);
    } else {
        assert_eq!(head_json["phase"], mode);
    }
    drop(s);
    if fixture_only {
        assert_eq!(mode, "intent");
        let plan = inspect_save_plan(&head_json, &interrupted);
        let final_bytes: Vec<u8> =
            serde_json::from_value(plan["payload"]["final_head"].clone()).unwrap();
        assert_eq!(
            plan["payload"]["operation"],
            serde_json::to_value(request.command_id).unwrap()
        );
        let index = WebStorage::open("cell-baseline-1-project-index")
            .await
            .unwrap();
        let index_bytes = index
            .read_async(
                &"user://projects/index.json".parse().unwrap(),
                &OperationContext::default(),
            )
            .await
            .unwrap();
        evidence(
            "cold-fixture",
            serde_json::json!({"status":"FIXTURE_ONLY_NOT_RECOVERY_PASS","project":project,"database":database,"a":a,"b":b,"query":query,"author_query":author_query,"author_fact":author_fact,"before":before,"initial":initial,"source":source,"files":interrupted,"index_bytes":index_bytes,"fault":receipt,"pending_plan":head_json["pending_plan"],"final_bytes":final_bytes,"save_cid":request.command_id}),
        );
        // No reopen/recover follows. QA must terminate this browser and start a
        // new PID on this exact origin/profile before invoking the consumer.
        return;
    }
    if mode == "intent" {
        // Both negatives target the actual pending plan required by restart. Restore
        // its original immutable bytes before the positive-control recovery.
        let (path, digest) = pending_save_plan(&head_json);
        let original = interrupted[&path.to_string()].clone();
        assert_eq!(db::BlobId::for_bytes(&original), digest);
        for malformed in [false, true] {
            if malformed {
                storage
                    .write_atomic_async(&path, b"malformed", &OperationContext::default())
                    .await
                    .unwrap();
            } else {
                storage.remove_async(&path).await.unwrap();
            }
            let damaged = files(&storage).await;
            let watch = Watch::new(&database);
            let failed = core_open(project).await;
            let writes = watch.restore();
            // Restore original material before asserting, so failed assertions cannot
            // strand the test's project with intentionally missing/corrupt CAS bytes.
            storage
                .write_atomic_async(&path, &original, &OperationContext::default())
                .await
                .unwrap();
            evidence(
                &format!("{project}:negative:{malformed}"),
                serde_json::json!({"files":damaged,"path":path.to_string(),"original":original,"malformed":malformed,"writes":writes,"rejected":failed.is_err()}),
            );
            assert!(
                failed.is_err(),
                "invalid required plan cannot install a partial Session"
            );
            assert_eq!(writes, 0);
        }
        assert_eq!(files(&storage).await, interrupted);
    }
    let reopened = core_open(project).await.unwrap();
    assert_eq!(
        core_body(&reopened, &principal, a).await,
        before.author[&a].0
    );
    assert_eq!(
        core_body(&reopened, &principal, b).await,
        before.author[&b].0
    );
    let actual_author = serde_json::to_value(
        reopened
            .query_command_result(&principal, &author_query, &OperationContext::default())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(actual_author["fact"], author_fact);
    let save_result = reopened
        .query_command_result(&principal, &query, &OperationContext::default())
        .unwrap();
    if mode == "abort" {
        assert!(!matches!(
            save_result,
            ProjectCommandResultState::Settled { .. }
        ));
        assert_eq!(
            core_saved(&reopened, &principal, a).await,
            initial.saved[&a]
        );
    } else {
        assert!(
            matches!(&save_result,ProjectCommandResultState::Settled{fact,..} if matches!(fact.outcome,ProjectSettledCommandOutcome::PublicationApplied{..}))
        );
        assert_eq!(
            core_saved(&reopened, &principal, a).await,
            before.author[&a].0
        );
    }
    assert_eq!(reopened.history_state(), before.history);
    assert_eq!(
        core_saved(&reopened, &principal, b).await,
        initial.saved[&b]
    );
    let after = files(&storage).await;
    if mode == "intent" {
        let plan = inspect_save_plan(&head_json, &interrupted);
        let expected_final: Vec<u8> =
            serde_json::from_value(plan["payload"]["final_head"].clone()).unwrap();
        assert_eq!(
            after[HEAD], expected_final,
            "restart must finish the exact original plan final bytes"
        );
    }

    for (p, bytes) in &interrupted {
        if p != HEAD {
            assert_eq!(after.get(p), Some(bytes), "original immutable object {p}");
        }
    }
    if mode != "intent" {
        assert_eq!(after, interrupted);
    }
    evidence(
        &format!("{project}:recovered"),
        serde_json::json!({"files":after,"save_result":save_result,"author_result":actual_author,"history":reopened.history_state(),"cursor":reopened.edit_cursor()}),
    );
}
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn real_idb_abort_preserves_source_and_synced_author() {
    case("abort", false).await;
}
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn real_idb_intent_unknown_recovers_original_save() {
    case("intent", false).await;
}
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn real_idb_final_unknown_recovers_without_republication() {
    case("ready", false).await;
}

/// Produces an unresolved real Intent; a passing producer is not a recovery pass.
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn real_idb_cold_fixture_only_producer_intent_unknown() {
    case("intent", true).await;
}
/// Invoke only in a genuinely new Chrome process using the producer origin/profile.
/// This consumer never imports forensic JSON into IndexedDB or reissues Save.
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn real_idb_new_browser_process_consumer_original_intent() {
    let metadata: serde_json::Value = serde_json::from_str(&readColdFixture().unwrap()).unwrap();
    assert_eq!(metadata["status"], "FIXTURE_ONLY_NOT_RECOVERY_PASS");
    let project: db::ProjectId = serde_json::from_value(metadata["project"].clone()).unwrap();
    let database = metadata["database"].as_str().unwrap();
    let a: db::AssetId = serde_json::from_value(metadata["a"].clone()).unwrap();
    let b: db::AssetId = serde_json::from_value(metadata["b"].clone()).unwrap();
    let query: ProjectCommandResultQuery =
        serde_json::from_value(metadata["query"].clone()).unwrap();
    let author_query: ProjectCommandResultQuery =
        serde_json::from_value(metadata["author_query"].clone()).unwrap();
    let before: Observation = serde_json::from_value(metadata["before"].clone()).unwrap();
    let initial: Observation = serde_json::from_value(metadata["initial"].clone()).unwrap();
    let original_files: BTreeMap<String, Vec<u8>> =
        serde_json::from_value(metadata["files"].clone()).unwrap();
    let final_bytes: Vec<u8> = serde_json::from_value(metadata["final_bytes"].clone()).unwrap();
    let principal = match &query.original {
        ProjectCommandResultBinding::Save { request, .. } => {
            assert_eq!(
                serde_json::to_value(request.command_id).unwrap(),
                metadata["save_cid"]
            );
            request.principal.clone()
        }
        _ => panic!("original fixture must bind Save"),
    };
    let storage = WebStorage::open(database).await.unwrap();
    assert_eq!(
        files(&storage).await,
        original_files,
        "new process must find the unresolved original IDB bytes, without importing the JSON evidence"
    );
    let index = WebStorage::open("cell-baseline-1-project-index")
        .await
        .unwrap();
    let index_path: VirtualPath = "user://projects/index.json".parse().unwrap();
    let original_index: Vec<u8> = serde_json::from_value(metadata["index_bytes"].clone()).unwrap();
    assert_eq!(
        index
            .read_async(&index_path, &OperationContext::default())
            .await
            .unwrap(),
        original_index
    );
    let reopened = core_open(project).await.unwrap();
    assert_eq!(
        core_body(&reopened, &principal, a).await,
        before.author[&a].0
    );
    assert_eq!(
        core_body(&reopened, &principal, b).await,
        before.author[&b].0
    );
    assert_eq!(
        core_saved(&reopened, &principal, a).await,
        before.author[&a].0
    );
    assert_eq!(
        core_saved(&reopened, &principal, b).await,
        initial.saved[&b]
    );
    assert_eq!(reopened.history_state(), before.history);
    assert_eq!(reopened.edit_cursor(), before.cursor);
    let author = reopened
        .query_command_result(&principal, &author_query, &OperationContext::default())
        .unwrap();
    assert_eq!(
        serde_json::to_value(&author).unwrap()["fact"],
        metadata["author_fact"]
    );
    let saved = reopened
        .query_command_result(&principal, &query, &OperationContext::default())
        .unwrap();
    match &saved {
        ProjectCommandResultState::Settled { fact, .. } => {
            assert_eq!(
                serde_json::to_value(fact.command_id).unwrap(),
                metadata["save_cid"]
            );
            assert!(matches!(
                fact.outcome,
                ProjectSettledCommandOutcome::PublicationApplied { .. }
            ));
        }
        _ => panic!("original Save must settle after new-process intent recovery"),
    };
    let after = files(&storage).await;
    assert_eq!(after[HEAD], final_bytes);
    for (path, bytes) in &original_files {
        if path != HEAD {
            assert_eq!(
                after.get(path),
                Some(bytes),
                "original immutable bytes changed: {path}"
            );
        }
    }
    assert_eq!(after.len(), original_files.len());
    assert_eq!(
        index
            .read_async(&index_path, &OperationContext::default())
            .await
            .unwrap(),
        original_index
    );
    evidence(
        "cold-consumer",
        serde_json::json!({"status":"RECOVERY_ASSERTIONS_PASS_REQUIRE_EXTERNAL_PID_RECEIPT","project":project,"query":query,"author":author,"saved":saved,"history":reopened.history_state(),"cursor":reopened.edit_cursor(),"files":after,"index_bytes":original_index}),
    );
}
