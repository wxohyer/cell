// R3-B真实Chrome IDB：精确构造/ACK故障，不使用MemoryStorage或伪PublicationPlan。
use super::*;
use crate::{
    ProjectCreationRecoveryContext, ProjectCreationRecoveryRequest, ProjectLifecycleCommands,
    ProjectLifecycleOutcome, ProjectLifecycleRequest, ProjectStoreProvider,
    WebProjectStoreProvider,
};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_test::wasm_bindgen_test;

#[wasm_bindgen(inline_js = r#"
export function r3b_creation_fault_install(mode) {
  if (globalThis.__codexR3bCreationFault) throw new Error('R3B fault already installed');
  const state={mode,hits:0,putDelegates:0,realComplete:0,realAbort:0,injectedAckErrors:0,channels:[],keys:[]};
  const oldChannel=globalThis.BroadcastChannel;
  const oldPut=IDBObjectStore.prototype.put;
  state.restore=()=>{globalThis.BroadcastChannel=oldChannel;IDBObjectStore.prototype.put=oldPut;};
  if(mode==='notification') {
    function Channel(name) {
      if(String(name).startsWith('cell-baseline-1-project-generation:') && state.hits===0) {
        state.hits++;state.channels.push(String(name));throw new Error('R3B actual generation channel constructor fault');
      }
      return new oldChannel(name);
    }
    Channel.prototype=oldChannel.prototype;
    globalThis.BroadcastChannel=Channel;
  } else if(mode==='index_ack') {
    IDBObjectStore.prototype.put=function(value,key) {
      const exact=this.transaction.db.name==='cell-baseline-1-project-index' && this.name==='files' && String(key)==='user://projects/index.json';
      if(!exact || state.hits!==0) return oldPut.apply(this,arguments);
      state.hits++;state.keys.push({database:this.transaction.db.name,store:this.name,key:String(key)});
      const tx=this.transaction;
      const abortAck=tx.onabort;
      tx.addEventListener('abort',()=>{state.realAbort++;},{once:true});
      // 原put和真实commit均完成；仅将原客户端完成ACK转为失败，绝不称真实abort。
      tx.oncomplete=function(event) {
        state.realComplete++;state.injectedAckErrors++;
        if(typeof abortAck!=='function') throw new Error('R3B original transaction ACK handler missing');
        abortAck.call(tx,event);
      };
      const request=oldPut.apply(this,arguments);state.putDelegates++;return request;
    };
  } else throw new Error('unknown R3B fault mode');
  globalThis.__codexR3bCreationFault=state;
}
export function r3b_creation_fault_restore() {
  const state=globalThis.__codexR3bCreationFault;if(!state)return '{}';
  state.restore();delete globalThis.__codexR3bCreationFault;
  const {restore,...receipt}=state;return JSON.stringify(receipt);
}
export function r3b_creation_persist(key,text) {
  localStorage.setItem('codex:r3b:creation:'+key,text);
  console.log('R3B_IDB_FORENSIC '+text);
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    fn r3b_creation_fault_install(mode: &str) -> Result<(), wasm_bindgen::JsValue>;
    #[wasm_bindgen(catch)]
    fn r3b_creation_fault_restore() -> Result<String, wasm_bindgen::JsValue>;
    #[wasm_bindgen(catch)]
    fn r3b_creation_persist(key: &str, text: &str) -> Result<(), wasm_bindgen::JsValue>;
}
struct ActualBrowserFault(bool);
impl ActualBrowserFault {
    fn install(mode: &str) -> Self {
        r3b_creation_fault_install(mode).unwrap();
        Self(true)
    }
    fn restore(mut self) -> serde_json::Value {
        let value = r3b_creation_fault_restore().unwrap();
        self.0 = false;
        serde_json::from_str(&value).unwrap()
    }
}
impl Drop for ActualBrowserFault {
    fn drop(&mut self) {
        if self.0 {
            let _ = r3b_creation_fault_restore();
        }
    }
}

async fn actual_idb_files(storage: &WebHybridStorage) -> BTreeMap<String, Vec<u8>> {
    let mut directories = vec![VirtualPath::root(StorageScheme::Project)];
    let mut files = BTreeMap::new();
    while let Some(directory) = directories.pop() {
        for metadata in storage.list_async(&directory).await.unwrap() {
            if metadata.is_directory {
                directories.push(metadata.path)
            } else {
                let bytes = storage
                    .read_async(
                        &metadata.path,
                        &OperationContext::default().with_budget(metadata.len),
                    )
                    .await
                    .unwrap();
                files.insert(metadata.path.to_string(), bytes);
            }
        }
    }
    files
}
fn lifecycle_receipt(result: &crate::ProjectLifecycleResult) -> serde_json::Value {
    let outcome = match &result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            serde_json::json!({"kind":"created","manifest":session.manifest()})
        }
        ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
            serde_json::json!({"kind":"needs_open","record":record,"error":format!("{error:?}"),"context":error.creation_recovery()})
        }
        ProjectLifecycleOutcome::Unknown(error) | ProjectLifecycleOutcome::Rejected(error) => {
            serde_json::json!({"kind":"error","error":format!("{error:?}"),"context":error.creation_recovery()})
        }
        ProjectLifecycleOutcome::Migrated(_) => serde_json::json!({"kind":"unexpected_migration"}),
    };
    serde_json::json!({"CID":result.command_id,"outcome":outcome})
}
async fn persist_idb(
    stage: &str,
    context: &ProjectCreationRecoveryContext,
    storage: &WebHybridStorage,
    details: serde_json::Value,
) {
    let files = actual_idb_files(storage).await;
    let index = WebStorage::open(INDEX_DATABASE).await.unwrap();
    let index_bytes = match index
        .read_async(&index_path().unwrap(), &OperationContext::default())
        .await
    {
        Ok(bytes) => Some(bytes),
        Err(StorageError::NotFound(_)) => None,
        Err(error) => panic!("actual index material read failed: {error:?}"),
    };
    let manifest:Vec<_>=files.iter().map(|(path,bytes)|serde_json::json!({"path":path,"length":bytes.len(),"digest":db::BlobId::for_bytes(bytes)})).collect();
    let receipt = serde_json::json!({"stage":stage,"context":context,"source_publication_CID":context.publication().publication(),"details":details,"files":files,"manifest":manifest,"actual_index_bytes":index_bytes,"scope":"real Chrome IDB; no MemoryStorage; fault ACK loss is not transaction abort"});
    r3b_creation_persist(
        &format!("{}:{stage}", context.publication().project()),
        &serde_json::to_string(&receipt).unwrap(),
    )
    .unwrap();
}
async fn recover_lifecycle(
    provider: &WebProjectStoreProvider,
    context: &ProjectCreationRecoveryContext,
) -> crate::ProjectLifecycleResult {
    let request = ProjectLifecycleRequest::recover_creation(ProjectCreationRecoveryRequest {
        context: context.clone(),
    });
    assert_eq!(request.command_id, context.publication().publication());
    ProjectLifecycleCommands::trusted_local(provider)
        .execute(request)
        .await
}
async fn browser_creation_recovery_case(mode: &str) {
    let provider = WebProjectStoreProvider::open().await.unwrap();
    let fault = ActualBrowserFault::install(mode);
    let name = format!(
        "R3B {mode} {}",
        SystemIdGenerator.generate::<ProjectCommandId>()
    );
    let create = ProjectLifecycleRequest::create(crate::ProjectCreateRequest {
        name,
        locator: None,
    });
    let original_create_correlation = create.command_id;
    let result = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(create)
        .await;
    // 必须在任何产品assert前恢复全局浏览器API，再记录实际故障阶段/完整IDB材料。
    let fault_receipt = fault.restore();
    r3b_creation_persist(
        &format!("create-{original_create_correlation}"),
        &serde_json::to_string(
            &serde_json::json!({"fault":fault_receipt,"result":lifecycle_receipt(&result)}),
        )
        .unwrap(),
    )
    .unwrap();
    let error = match result.into_session() {
        Err(error) => error,
        Ok(_) => panic!("actual {mode} creation fault must fire"),
    };
    let context = error
        .creation_recovery()
        .expect("real browser failure must retain original creation context")
        .clone();
    let project = context.publication().project();
    let database = context.browser_database().unwrap().to_owned();
    let storage = WebHybridStorage::open(&database).await.unwrap();
    persist_idb("original-failure-before-assert",&context,&storage,serde_json::json!({"fault":fault_receipt,"error":format!("{error:?}"),"create_correlation":original_create_correlation})).await;
    assert_eq!(fault_receipt["hits"], 1);
    if mode == "notification" {
        assert!(matches!(
            context.stage(),
            crate::ProjectCreationRecoveryStage::BrowserNotification
        ));
    } else {
        assert!(matches!(
            context.stage(),
            crate::ProjectCreationRecoveryStage::BrowserIndex
        ));
        assert_eq!(fault_receipt["putDelegates"], 1);
        assert_eq!(fault_receipt["realComplete"], 1);
        assert_eq!(fault_receipt["realAbort"], 0);
        assert_eq!(fault_receipt["injectedAckErrors"], 1);
    }
    let original_files = actual_idb_files(&storage).await;
    let head_path = VirtualPath::new(
        StorageScheme::Project,
        crate::publication::PROJECT_HEAD_PATH,
    )
    .unwrap();
    let original_head = storage
        .read_async(&head_path, &OperationContext::default())
        .await
        .unwrap();
    assert_eq!(
        db::BlobId::for_bytes(&original_head),
        context.publication().final_head()
    );
    let index = WebProjectIndex::open().await.unwrap();
    let before_record = index.read().await.unwrap().projects.get(&project).cloned();
    if mode == "index_ack" {
        assert!(
            before_record.is_some(),
            "real index transaction committed before its ACK was failed"
        );
    }
    let recovered = recover_lifecycle(&provider, &context).await;
    persist_idb(
        "recover-before-result-assert",
        &context,
        &storage,
        lifecycle_receipt(&recovered),
    )
    .await;
    let session = recovered
        .into_session()
        .expect("original creation must recover without Create replay");
    assert_eq!(session.manifest().project_id, project);
    assert_eq!(actual_idb_files(&storage).await, original_files);
    let first_record = index
        .read()
        .await
        .unwrap()
        .projects
        .get(&project)
        .cloned()
        .unwrap();
    let resolved_database = index
        .read()
        .await
        .unwrap()
        .databases
        .get(&project)
        .cloned()
        .unwrap_or_else(|| project_database_name(project));
    assert_eq!(resolved_database, database);
    persist_idb("index-timestamp-and-canonical-mapping",&context,&storage,serde_json::json!({"index_created_at":first_record.created_at,"reopened_manifest_created_at":session.manifest().created_at,"timestamps_differ":first_record.created_at!=session.manifest().created_at,"canonical_database":database})).await;

    if let Some(before) = before_record {
        assert_eq!(
            first_record.created_at, before.created_at,
            "legal original T1 index timestamp must survive recovery from T2 catalog"
        );
    }
    let active = recover_lifecycle(&provider, &context).await;
    persist_idb(
        "active-original-context-safe-busy",
        &context,
        &storage,
        lifecycle_receipt(&active),
    )
    .await;
    let busy = match active.into_session() {
        Err(error) => error,
        Ok(_) => panic!("active original session must not get a second recovery writer"),
    };
    assert!(busy.creation_recovery().is_some());
    assert_eq!(
        busy.code(),
        crate::ProjectStoreErrorCode::LeaseBusy,
        "active same-registry session must expose the public safe Busy classification"
    );
    assert_eq!(
        serde_json::to_value(busy.creation_recovery().unwrap()).unwrap(),
        serde_json::to_value(&context).unwrap()
    );
    assert_eq!(actual_idb_files(&storage).await, original_files);
    // 绕过同registry的live-session短路，直接验证真实Web Locks不能授予第二writer。
    let live_cursor = session.edit_cursor().unwrap();
    let live_revision = session.current_project_revision().unwrap();
    let second_guard = WebProjectWriteLease::acquire(project).await;
    persist_idb("live-session-real-second-guard-rejected",&context,&storage,serde_json::json!({"result":match &second_guard {Err(error)=>format!("{error:?}"),Ok(_)=>"unexpected_second_guard".to_owned()},"cursor":live_cursor,"revision":live_revision})).await;
    match second_guard {
        Err(WebProjectLeaseError::Busy(held_project)) => assert_eq!(held_project, project),
        Err(error) => panic!("real second guard must be Busy, not an unrelated error: {error:?}"),
        Ok(guard) => {
            drop(guard);
            panic!("real Web Locks must not grant a second writer while original Session is live");
        }
    }
    assert_eq!(session.edit_cursor().unwrap(), live_cursor);
    assert_eq!(session.current_project_revision().unwrap(), live_revision);
    assert_eq!(session.manifest().project_id, project);
    assert_eq!(actual_idb_files(&storage).await, original_files);
    drop(session);
    let repeated = recover_lifecycle(&provider, &context).await;
    persist_idb(
        "dropped-session-repeat-before-result-assert",
        &context,
        &storage,
        lifecycle_receipt(&repeated),
    )
    .await;
    let repeated = repeated
        .into_session()
        .expect("same original context must recover after prior Session drop");
    assert_eq!(repeated.manifest().project_id, project);
    assert_eq!(actual_idb_files(&storage).await, original_files);
    assert_eq!(
        index.read().await.unwrap().projects[&project].created_at,
        first_record.created_at
    );
    assert_eq!(
        storage
            .read_async(&head_path, &OperationContext::default())
            .await
            .unwrap(),
        original_head
    );
    drop(repeated);
}
#[wasm_bindgen_test]
async fn real_idb_notification_failure_recovers_original_context_and_repeats_after_drop() {
    browser_creation_recovery_case("notification").await;
}
#[wasm_bindgen_test]
async fn real_idb_committed_index_unknown_ack_preserves_original_row_and_recovers() {
    browser_creation_recovery_case("index_ack").await;
}
// 真实Web2的故障/forensic helper复用；不新增生产入口或伪Advanced HEAD。
#[wasm_bindgen(inline_js = r#"
export function r3b_negative_observe_install(database) {
  if(globalThis.__r3bNegativeObserver)throw new Error('negative observer already installed');
  const oldPut=IDBObjectStore.prototype.put,oldDelete=IDBObjectStore.prototype.delete;
  const state={writes:[]};
  const matches=(store,key)=>store.name==='files' && (store.transaction.db.name===database || (store.transaction.db.name==='cell-baseline-1-project-index' && String(key)==='user://projects/index.json'));
  IDBObjectStore.prototype.put=function(value,key){if(matches(this,key))state.writes.push({op:'put',database:this.transaction.db.name,key:String(key)});return oldPut.apply(this,arguments);};
  IDBObjectStore.prototype.delete=function(key){if(matches(this,key))state.writes.push({op:'delete',database:this.transaction.db.name,key:String(key)});return oldDelete.apply(this,arguments);};
  state.restore=()=>{IDBObjectStore.prototype.put=oldPut;IDBObjectStore.prototype.delete=oldDelete;};globalThis.__r3bNegativeObserver=state;
}
export function r3b_negative_observe_restore(){const state=globalThis.__r3bNegativeObserver;if(!state)return '{"writes":[]}';state.restore();delete globalThis.__r3bNegativeObserver;return JSON.stringify({writes:state.writes});}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    fn r3b_negative_observe_install(database: &str) -> Result<(), wasm_bindgen::JsValue>;
    #[wasm_bindgen(catch)]
    fn r3b_negative_observe_restore() -> Result<String, wasm_bindgen::JsValue>;
}
struct NegativeWriteObserver(bool);
impl NegativeWriteObserver {
    fn install(database: &str) -> Self {
        r3b_negative_observe_install(database).unwrap();
        Self(true)
    }
    fn restore(mut self) -> serde_json::Value {
        let raw = r3b_negative_observe_restore().unwrap();
        self.0 = false;
        serde_json::from_str(&raw).unwrap()
    }
}
impl Drop for NegativeWriteObserver {
    fn drop(&mut self) {
        if self.0 {
            let _ = r3b_negative_observe_restore();
        }
    }
}
#[wasm_bindgen_test]
async fn real_idb_registered_index_prevents_missing_head_resurrection_and_foreign_database_redirect()
 {
    for variant in 0..2 {
        let provider = WebProjectStoreProvider::open().await.unwrap();
        let fault = ActualBrowserFault::install("index_ack");
        let create = ProjectLifecycleRequest::create(crate::ProjectCreateRequest {
            name: format!(
                "R3B negative {variant} {}",
                SystemIdGenerator.generate::<ProjectCommandId>()
            ),
            locator: None,
        });
        let result = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(create)
            .await;
        let fault_receipt = fault.restore();
        r3b_creation_persist(
            &format!("negative-create-{variant}"),
            &serde_json::to_string(
                &serde_json::json!({"fault":fault_receipt,"result":lifecycle_receipt(&result)}),
            )
            .unwrap(),
        )
        .unwrap();
        let error = match result.into_session() {
            Err(error) => error,
            Ok(_) => panic!("real committed-index unknown ACK fixture must fail"),
        };
        let context = error.creation_recovery().unwrap().clone();
        let project = context.publication().project();
        let database = context.browser_database().unwrap().to_owned();
        let storage = WebHybridStorage::open(&database).await.unwrap();
        let index = WebProjectIndex::open().await.unwrap();
        let original_index = index.read().await.unwrap();
        persist_idb(
            "negative-original-index-registered-before-assert",
            &context,
            &storage,
            serde_json::json!({"fault":fault_receipt}),
        )
        .await;
        assert_eq!(fault_receipt["realComplete"], 1);
        assert!(original_index.projects.contains_key(&project));
        let head_path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        let mut donor_session = None;
        let mut donor_storage = None;
        let mut donor_before = None;
        if variant == 0 {
            storage.remove_async(&head_path).await.unwrap();
        } else {
            let donor = ProjectLifecycleCommands::trusted_local(&provider)
                .execute(ProjectLifecycleRequest::create(
                    crate::ProjectCreateRequest {
                        name: format!(
                            "R3B real foreign DB {}",
                            SystemIdGenerator.generate::<ProjectCommandId>()
                        ),
                        locator: None,
                    },
                ))
                .await
                .into_session()
                .unwrap();
            let donor_database = project_database_name(donor.manifest().project_id);
            assert_ne!(donor_database, database);
            let foreign = WebHybridStorage::open(&donor_database).await.unwrap();
            donor_before = Some(actual_idb_files(&foreign).await);
            donor_storage = Some(foreign);
            donor_session = Some(donor);
            let lease = WebProjectWriteLease::acquire_index(project).await.unwrap();
            let mut altered = index.read().await.unwrap();
            altered.databases.insert(project, donor_database);
            index.write(&altered).await.unwrap();
            drop(lease);
        }
        let before = actual_idb_files(&storage).await;
        let index_bytes = index
            .storage
            .read_async(&index_path().unwrap(), &OperationContext::default())
            .await
            .unwrap();
        persist_idb(
            "negative-real-modification-before-recover",
            &context,
            &storage,
            serde_json::json!({"variant":variant}),
        )
        .await;
        // 使用真正外部反序列化request：旧Source(None)hint不能覆盖actual index事实。
        let request: ProjectCreationRecoveryRequest = serde_json::from_value(
            serde_json::to_value(ProjectCreationRecoveryRequest {
                context: context.clone(),
            })
            .unwrap(),
        )
        .unwrap();
        let observer = NegativeWriteObserver::install(&database);
        let result = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(ProjectLifecycleRequest::recover_creation(request))
            .await;
        let writes = observer.restore(); // 任意产品断言之前恢复原真实浏览器方法。
        persist_idb("negative-rejected-before-assert",&context,&storage,serde_json::json!({"variant":variant,"writes":writes,"result":lifecycle_receipt(&result)})).await;
        assert!(
            matches!(&result.outcome, ProjectLifecycleOutcome::Unknown(_)),
            "strict negative must retain unresolved original recovery, never Applied or a fabricated NotApplied conclusion"
        );
        let error = match result.into_session() {
            Err(error) => error,
            Ok(_) => {
                panic!("registered lost HEAD/foreign actual DB cannot yield a partial Session")
            }
        };
        assert_eq!(error.creation_recovery(), Some(&context));
        // 当前public code只在receipt观测；正式oracle是Unknown+原ctx+精确cause+零真实writes。
        println!("R3B observed conservative public code={:?}", error.code());
        assert!(error.to_string().contains(if variant == 0 {
            "published creation target lost HEAD; original Source cannot be replayed"
        } else {
            "creation recovery cannot replace a foreign browser index mapping"
        }));
        assert!(writes["writes"].as_array().unwrap().is_empty());
        assert_eq!(actual_idb_files(&storage).await, before);
        assert_eq!(
            index
                .storage
                .read_async(&index_path().unwrap(), &OperationContext::default())
                .await
                .unwrap(),
            index_bytes
        );
        if variant == 0 {
            assert!(
                !actual_idb_files(&storage)
                    .await
                    .contains_key(&head_path.to_string()),
                "indexed missing HEAD must stay missing, never Source(None) replay"
            );
        }
        if let (Some(donor), Some(expected)) = (donor_storage.as_ref(), donor_before.as_ref()) {
            assert_eq!(&actual_idb_files(donor).await, expected);
        }
        // 仅还原本variant显式改过的导航mapping；不清理用户/其它项目行。
        if variant == 1 {
            let lease = WebProjectWriteLease::acquire_index(project).await.unwrap();
            let mut current = index.read().await.unwrap();
            match original_index.databases.get(&project) {
                Some(value) => {
                    current.databases.insert(project, value.clone());
                }
                None => {
                    current.databases.remove(&project);
                }
            }
            index.write(&current).await.unwrap();
            drop(lease);
        }
        drop(donor_session);
    }
}
