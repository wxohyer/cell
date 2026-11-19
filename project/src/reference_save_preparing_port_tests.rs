//! Web-only real Port/IDB Save N + author tail M. Test child of
//! reference_save_projection_port_tests; no substitute storage or Save writer.
use super::*;
use cell_storage::{AsyncStorage, StorageScheme, VirtualPath, WebHybridStorage};

#[derive(Default)]
struct PreparingState {
    entered: bool,
    released: bool,
    waiter: Option<Waker>,
}
struct Armed {
    cid: ProjectCommandId,
    expected: ProjectEditCursor,
    state: Arc<Mutex<PreparingState>>,
}
type Gates = BTreeMap<db::ProjectId, Armed>;
static PREPARING_GATES: OnceLock<Mutex<Gates>> = OnceLock::new();
fn gates() -> &'static Mutex<Gates> {
    PREPARING_GATES.get_or_init(Default::default)
}
struct PreparingGate {
    project: db::ProjectId,
    state: Arc<Mutex<PreparingState>>,
}
impl PreparingGate {
    fn arm(project: db::ProjectId, cid: ProjectCommandId, expected: ProjectEditCursor) -> Self {
        let state = Arc::new(Mutex::new(PreparingState::default()));
        assert!(
            gates()
                .lock()
                .unwrap()
                .insert(
                    project,
                    Armed {
                        cid,
                        expected,
                        state: state.clone()
                    }
                )
                .is_none()
        );
        Self { project, state }
    }
    fn entered(&self) -> bool {
        self.state.lock().unwrap().entered
    }
    fn release(&self) {
        let wake = {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            state.released = true;
            state.waiter.take()
        };
        if let Some(waker) = wake {
            waker.wake();
        }
    }
}
impl Drop for PreparingGate {
    fn drop(&mut self) {
        self.release();
        gates()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.project);
    }
}

/// Called only from the actual frozen publisher, after its original lane and
/// publisher have been checked. The bool is a short-lock phase snapshot; no
/// session, lane or flight lock is held over this await.
pub(crate) async fn preparing_turn_gate(
    project: db::ProjectId,
    cid: ProjectCommandId,
    expected: ProjectEditCursor,
    preparing: bool,
) {
    let state = {
        let map = gates().lock().unwrap();
        let Some(armed) = map.get(&project) else {
            return;
        };
        if armed.cid != cid {
            return;
        }
        assert_eq!(expected, armed.expected, "same frozen N binding");
        assert!(
            preparing,
            "only the armed actual flight may claim Preparing"
        );
        armed.state.clone()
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
    .await;
}

async fn reach_preparing<F: Future + ?Sized>(mut saving: Pin<&mut F>, gate: &PreparingGate) {
    let start = web_time::Instant::now();
    loop {
        assert!(
            saving
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending(),
            "original save completed before actual Preparing gate"
        );
        if gate.entered() {
            assert!(
                saving
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
                    .is_pending(),
                "same save future must remain parked"
            );
            return;
        }
        if start.elapsed() > Duration::from_secs(15) {
            gate.release();
            panic!("real Web Port never entered frozen Preparing within 15 seconds");
        }
        host_turn().await;
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectRef {
    role: String,
    version: u32,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
}
struct Audit {
    storage: WebHybridStorage,
    project: db::ProjectId,
}
impl Audit {
    async fn open(project: db::ProjectId) -> Self {
        Self {
            storage: WebHybridStorage::open(&super::super::project_database_name(project))
                .await
                .unwrap(),
            project,
        }
    }
    async fn read(&self, path: &str) -> Vec<u8> {
        self.storage
            .read_async(
                &VirtualPath::new(StorageScheme::Project, path).unwrap(),
                &OperationContext::default().with_budget(64 << 20),
            )
            .await
            .unwrap()
    }
    fn reference(&self, value: &serde_json::Value, role: &str) -> ObjectRef {
        let r: ObjectRef = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(r.role, role);
        assert_eq!(r.version, 1);
        assert_eq!(r.project, self.project);
        assert!(r.length > 0 && r.length <= 64 << 20);
        r
    }
    async fn object(&self, r: &ObjectRef) -> serde_json::Value {
        let hex = r.digest.hex();
        let encoded = self
            .read(&format!(".cell/objects/{}/{}", &hex[..2], hex))
            .await;
        let decoded = db::publication_object_codec::decode(encoded, r.digest, 64 << 20).unwrap();
        assert_eq!(decoded.len() as u64, r.length);
        assert_eq!(db::BlobId::for_bytes(&decoded), r.digest);
        let v = crate::reference_format::inspect_packed_object_for_test(&decoded).unwrap();
        assert_eq!(v["role"], r.role);
        assert_eq!(v["version"], r.version);
        assert_eq!(v["project"], serde_json::json!(self.project));
        v["payload"].clone()
    }
    async fn head(&self) -> serde_json::Value {
        let h: serde_json::Value =
            serde_json::from_slice(&self.read(crate::publication::PROJECT_HEAD_PATH).await)
                .unwrap();
        assert_eq!(h["project"], serde_json::json!(self.project));
        h
    }
    async fn catalog(&self, h: &serde_json::Value) -> db::ResourceCatalog {
        let publication = self
            .object(&self.reference(&h["root_view"]["published_commit"], "published_commit"))
            .await;
        serde_json::from_value(
            self.object(&self.reference(&publication["catalog"], "catalog"))
                .await,
        )
        .unwrap()
    }
    async fn history(
        &self,
        h: &serde_json::Value,
    ) -> (
        Vec<(db::ChangeSetId, ProjectCommandId, db::BlobId)>,
        Vec<(db::ChangeSetId, ProjectCommandId, db::BlobId)>,
    ) {
        let state = if h["root_view"]["wal_tip"].is_null() {
            self.object(&self.reference(&h["root_view"]["checkpoint"], "checkpoint"))
                .await["state"]
                .clone()
        } else {
            self.object(&self.reference(&h["root_view"]["wal_tip"], "wal_frame"))
                .await["state"]
                .clone()
        };
        let state = self.object(&self.reference(&state, "state_root")).await;
        let history = self
            .object(&self.reference(&state["history"], "history_root"))
            .await;
        let mut stacks = Vec::new();
        for name in ["undo", "redo"] {
            let mut pending = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            let mut entries = Vec::new();
            if !history[name].is_null() {
                pending.push(self.reference(&history[name], "history_node"));
            }
            while let Some(r) = pending.pop() {
                assert!(seen.insert(r.digest));
                assert!(seen.len() <= 2048);
                let node = self.object(&r).await;
                match node["kind"].as_str().unwrap() {
                    "branch" => {
                        pending.push(self.reference(&node["right"], "history_node"));
                        pending.push(self.reference(&node["left"], "history_node"));
                    }
                    "leaf" => {
                        let reference = self.reference(&node["entry"], "history_entry");
                        let entry = self.object(&reference).await;
                        assert_eq!(entry["origin"]["kind"], "single");
                        let request = self
                            .object(&self.reference(&entry["origin"]["request"], "request"))
                            .await;
                        let cid = match request["kind"].as_str().unwrap() {
                            "author" => request["value"]["command"]["command_id"].clone(),
                            "save" => request["value"]["command_id"].clone(),
                            other => panic!("unexpected history origin {other}"),
                        };
                        entries.push((
                            serde_json::from_value(entry["logical_id"].clone()).unwrap(),
                            serde_json::from_value(cid).unwrap(),
                            reference.digest,
                        ));
                    }
                    other => panic!("unexpected history node {other}"),
                }
            }
            assert_eq!(
                entries.len() as u64,
                history[format!("{name}_count")].as_u64().unwrap()
            );
            stacks.push(entries);
        }
        (stacks.remove(0), stacks.remove(0))
    }
    async fn anchor(
        &self,
        port: &dyn ProjectSessionPort,
        asset: AssetId,
        revision: db::AssetRevisionId,
        expected: &[u8],
    ) -> db::AssetRevision {
        let catalog = self.catalog(&self.head().await).await;
        let record = catalog.revisions.get(&revision).unwrap().clone();
        assert_eq!(record.asset_id, asset);
        assert_eq!(record.blobs.len(), 1);
        let content = &record.blobs[0];
        assert_eq!(content.role, "content");
        assert_eq!(content.blob, db::BlobId::for_bytes(expected));
        assert_eq!(content.len, expected.len() as u64);
        let hex = content.blob.hex();
        let raw = self
            .read(&format!(".cell/objects/{}/{}", &hex[..2], hex))
            .await;
        assert_eq!(raw, expected, "actual IDB CAS equals independent literal");
        let public = port
            .read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project: self.project,
                    asset,
                    revision,
                    expected_project_revision: port.current_project_revision().unwrap(),
                    max_bytes: MAX,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(public.asset, asset);
        assert_eq!(public.revision, revision);
        assert_eq!(public.hash, content.blob);
        assert_eq!(public.bytes, raw);
        assert!(public.references.is_empty());
        record
    }
}

fn literal(asset: AssetId, value: u64) -> Vec<u8> {
    // Independent literal: no tested adapter, reducer, Value serialization or
    // production encoder constructs the expected bytes.
    format!(r#"{{"schema":"qa.pending_scalar","version":1,"owner":"{asset}","value":{value},"sentinel":"catalog-only-owner-must-not-be-traversed"}}"#).into_bytes()
}

#[wasm_bindgen_test::wasm_bindgen_test]
async fn web_real_preparing_saves_frozen_n_with_author_tail_m_and_fresh_idb_reopen() {
    let f = PortFixture::new().await;
    let port = f.session.as_ref();
    let project = port.manifest().project_id;
    let a = f.a;
    let b = f.b;
    let initial_catalog = port.current_catalog().unwrap();
    let b_record = initial_catalog.assets[&b].clone();
    let b_revision = b_record.current_revision.unwrap();
    assert_eq!(f.original_b, literal(b, 0));
    let initial = read_body(port, a).await;
    let first = accept_value(port, a, &initial, 1).await;
    let n = first.to;
    let original_revision = port.current_project_revision().unwrap();
    let before_head = physical_head(&f).await;
    let cid: ProjectCommandId = SystemIdGenerator.generate();
    let gate = PreparingGate::arm(project, cid, n);
    let mut saving = port.save_document_session_edits(
        cid,
        a,
        "Web actual frozen N".into(),
        original_revision,
        n,
    );
    reach_preparing(saving.as_mut(), &gate).await;
    assert_eq!(port.edit_cursor().unwrap(), n);
    assert_eq!(port.current_project_revision().unwrap(), original_revision);
    assert_eq!(
        physical_head(&f).await,
        before_head,
        "actual original save has not published"
    );
    let at_n = read_body(port, a).await;
    assert_eq!(at_n.bytes.materialize(MAX as usize).unwrap(), literal(a, 1));
    let tail = accept_value(port, a, &at_n, 2).await;
    let m = tail.to;
    assert_eq!(m.seq, n.seq + 1);
    let b_during = read_body(port, b).await;
    assert_eq!(
        b_during.bytes.materialize(MAX as usize).unwrap(),
        f.original_b
    );
    assert_eq!(port.current_catalog().unwrap().assets[&b], b_record);
    assert!(
        saving
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    gate.release();
    let result = finish_bounded(saving.as_mut()).await.unwrap();
    assert_eq!(result.command.command_id, cid);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{result:?}"
    );
    assert_eq!(result.saved_through, n);
    assert_eq!(port.edit_cursor().unwrap(), m);
    let author_m = read_body(port, a).await;
    assert_eq!(
        author_m.bytes.materialize(MAX as usize).unwrap(),
        literal(a, 2)
    );
    assert!(author_m.dirty);
    assert_eq!(port.current_catalog().unwrap().assets[&b], b_record);
    let a_revision = port.current_catalog().unwrap().assets[&a]
        .current_revision
        .unwrap();
    assert_eq!(port.flush_session_recovery().await.unwrap(), m.seq);
    let audit = Audit::open(project).await;
    let a_record = audit.anchor(port, a, a_revision, &literal(a, 1)).await;
    let b_saved_record = audit.anchor(port, b, b_revision, &literal(b, 0)).await;
    let h = audit.head().await;
    let entries = audit.history(&h).await;
    assert_eq!(
        entries.0.iter().map(|entry| entry.1).collect::<Vec<_>>(),
        [first.command_id, cid, tail.command_id]
    );
    assert!(entries.1.is_empty());
    let ids: std::collections::BTreeSet<_> = entries.0.iter().map(|entry| entry.0).collect();
    assert_eq!(ids.len(), 3);
    let history = port.history_state().unwrap();
    drop(audit);
    drop(saving);
    drop(gate);
    drop(f);
    let provider: ProjectStoreProviderHandle =
        std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
    provider
        .register_domain_adapters(vec![Arc::new(Adapter)])
        .unwrap();
    provider
        .register_creation_template(Arc::new(Template))
        .unwrap();
    let reopened = provider
        .open_project(
            ProjectLocator::BrowserProject(project),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    let port = reopened.as_ref();
    assert_eq!(port.edit_cursor().unwrap(), m);
    assert_eq!(port.history_state().unwrap(), history);
    assert_eq!(
        read_body(port, a)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap(),
        literal(a, 2)
    );
    assert!(read_body(port, a).await.dirty);
    assert_eq!(
        read_body(port, b)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap(),
        literal(b, 0)
    );
    assert_eq!(port.current_catalog().unwrap().assets[&b], b_record);
    let audit = Audit::open(project).await;
    assert_eq!(
        audit.anchor(port, a, a_revision, &literal(a, 1)).await,
        a_record
    );
    assert_eq!(
        audit.anchor(port, b, b_revision, &literal(b, 0)).await,
        b_saved_record
    );
    assert_eq!(audit.history(&audit.head().await).await, entries);
}
