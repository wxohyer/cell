//! Producer association through real ProjectResourceSession acceptance paths.
//! MemoryStorage is the existing Core semantic fixture, not durable-WAL evidence.
use super::*;
use crate::entry_origin::{EntryOrigin, EntryProducer, ProducerKind, UnprovenReason};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticRef, SemanticValue,
};
use cell_storage::{
    AsyncStorage, ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities,
    StorageError, StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog, ReversibleOperation,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::*;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test_configure!(run_in_browser);
static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);
#[derive(Default)]
struct Gate {
    armed: bool,
    entered: bool,
    released: bool,
}
#[derive(Default)]
struct Backend {
    memory: MemoryStorage,
    #[cfg(not(target_arch = "wasm32"))]
    gate: Mutex<Gate>,
    #[cfg(not(target_arch = "wasm32"))]
    changed: std::sync::Condvar,
}
#[derive(Clone, Default)]
struct Store(Arc<Backend>);
impl Store {
    #[cfg(not(target_arch = "wasm32"))]
    fn at_head(&self, p: &VirtualPath) {
        if p.path() != crate::publication::PROJECT_HEAD_PATH {
            return;
        }
        let mut g = self.0.gate.lock().unwrap();
        if !g.armed {
            return;
        }
        g.armed = false;
        g.entered = true;
        self.0.changed.notify_all();
        let (g, t) = self
            .0
            .changed
            .wait_timeout_while(g, std::time::Duration::from_secs(10), |v| !v.released)
            .unwrap();
        assert!(!t.timed_out() && g.released, "origin save gate deadline");
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn arm(&self) {
        *self.0.gate.lock().unwrap() = Gate {
            armed: true,
            ..Default::default()
        };
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn entered(&self) {
        let (g, t) = self
            .0
            .changed
            .wait_timeout_while(
                self.0.gate.lock().unwrap(),
                std::time::Duration::from_secs(10),
                |v| !v.entered,
            )
            .unwrap();
        assert!(!t.timed_out() && g.entered);
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn release(&self) {
        self.0.gate.lock().unwrap().released = true;
        self.0.changed.notify_all();
    }
}
impl Storage for Store {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mut c = self.0.memory.capabilities(s)?;
        c.atomic_batch = false;
        Ok(c)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.0.memory.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.0.memory.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        #[cfg(not(target_arch = "wasm32"))]
        self.at_head(p);
        self.0.memory.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.0.memory.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.0.memory.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.memory.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.0.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.0.memory.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.0.memory.flush_parent(p)
    }
}
fn bad() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::InvalidRequest,
        "origin fixture rejected request",
    )
}
fn value(r: &SemanticActionRequest) -> Result<u64, ProjectCommandError> {
    r.arguments
        .get(
            &"origin.value"
                .parse::<cell_semantics::SemanticName>()
                .unwrap(),
        )
        .and_then(|v| {
            if let SemanticValue::Integer(n) = v {
                u64::try_from(*n).ok()
            } else {
                None
            }
        })
        .ok_or_else(bad)
}
fn reference(a: AssetId) -> SemanticRef {
    SemanticRef::persistent("origin.counter".parse().unwrap(), *a.as_raw())
}
fn changes(a: AssetId, from: u64, to: u64) -> SemanticDiff {
    SemanticDiff {
        changes: if from == to {
            vec![]
        } else {
            vec![SemanticChange::PropertyChanged {
                target: reference(a),
                property: "origin.value".parse().unwrap(),
                before: Some(SemanticValue::Integer(from as i64)),
                after: Some(SemanticValue::Integer(to as i64)),
            }]
        },
    }
}
struct Body {
    asset: AssetId,
    value: u64,
    encodes: Arc<AtomicUsize>,
    trap: Arc<AtomicBool>,
}
impl crate::ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        "origin.counter-working.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        20
    }
    fn prepare_action(
        &self,
        a: AssetId,
        rev: u64,
        r: &SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        if a != self.asset || r.target != reference(a) || r.expected_revision != Some(rev) {
            return Err(bad());
        }
        let next = value(r)?;
        Ok(Some(crate::ProjectDomainDeltaResult {
            delta: serde_json::json!({"asset":a,"before":self.value,"after":next}),
            diff: changes(a, self.value, next),
            reverse_diff: changes(a, next, self.value),
        }))
    }
    fn is_noop_action(
        &self,
        a: AssetId,
        rev: u64,
        r: &SemanticActionRequest,
        _: &crate::ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        self.prepare_action(a, rev, r)?;
        Ok(value(r)? == self.value)
    }
    fn transition(
        &self,
        d: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        let (from, to) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        if d[from].as_u64() != Some(self.value) {
            return Err(bad());
        }
        Ok(Arc::new(Self {
            asset: self.asset,
            value: d[to].as_u64().ok_or_else(bad)?,
            encodes: self.encodes.clone(),
            trap: self.trap.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        assert!(
            !self.trap.load(Ordering::SeqCst),
            "origin-only metadata must not encode body"
        );
        self.encodes.fetch_add(1, Ordering::SeqCst);
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
struct Adapter {
    typed: bool,
    encodes: Arc<AtomicUsize>,
    trap: Arc<AtomicBool>,
}
impl crate::ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "origin.counter".parse().unwrap()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        *k == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn validate_document(&self, b: &[u8]) -> Result<(), ProjectCommandError> {
        std::str::from_utf8(b)
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .map(|_| ())
            .ok_or_else(bad)
    }
    fn apply_action(
        &self,
        a: AssetId,
        b: &[u8],
        rev: u64,
        r: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        if r.expected_revision != Some(rev) || r.target != reference(a) {
            return Err(bad());
        }
        let old = std::str::from_utf8(b).unwrap().parse::<u64>().unwrap();
        let next = value(r)?;
        let pad = r
            .arguments
            .get(
                &"origin.padding"
                    .parse::<cell_semantics::SemanticName>()
                    .unwrap(),
            )
            .and_then(|v| {
                if let SemanticValue::Integer(n) = v {
                    usize::try_from(*n).ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        Ok(crate::ProjectDomainApplyResult {
            bytes: format!("{}{next}", "0".repeat(pad)).into_bytes(),
            diff: changes(a, old, next),
            reverse_diff: changes(a, next, old),
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.typed.then_some("origin.counter-working.v1")
    }
    fn open_working_state(
        &self,
        a: AssetId,
        b: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        self.validate_document(b)?;
        Ok(self.typed.then(|| {
            Arc::new(Body {
                asset: a,
                value: std::str::from_utf8(b).unwrap().parse().unwrap(),
                encodes: self.encodes.clone(),
                trap: self.trap.clone(),
            }) as Arc<dyn crate::ProjectDomainWorkingState>
        }))
    }
}
type Session = ProjectResourceSession<Store, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    store: Store,
    principal: PrincipalContext,
    asset: AssetId,
    ids: SequenceIdGenerator,
    encodes: Arc<AtomicUsize>,
    trap: Arc<AtomicBool>,
}
impl Fixture {
    async fn new(typed: bool, limits: HistoryLimits, initial: Vec<u8>) -> Self {
        let seed = 20_000_000 + (NEXT_FIXTURE.fetch_add(1, Ordering::SeqCst) as u128) * 100_000;
        let mut ids = SequenceIdGenerator::new(seed);
        let project = ids.generate();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Origin Session");
        for cap in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.resource.rename",
            "project.resource.move",
            "project.resource.import",
            "project.settings.edit",
            "project.checkpoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    cap.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("Blueprints/origin.bin").unwrap(),
                display_name: "Origin counter".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let manifest = db::ProjectManifest::new(project, "Origin Session");
        let bytes = serde_json::to_vec(&manifest).unwrap();
        catalog.project_manifest_hash = Some(db::BlobId::for_bytes(&bytes));
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            crate::ProjectWorkingCopy {
                domain: "origin.counter".into(),
                revision: 0,
                bytes: initial.into(),
                dirty: false,
            },
        );
        let store = Store::default();
        store
            .write_atomic(
                &"project://project.json".parse().unwrap(),
                &bytes,
                &OperationContext::default(),
            )
            .unwrap();
        let mut session = Session::create(
            store.clone(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(seed + 50_000),
            limits,
        )
        .await
        .unwrap();
        let encodes = Arc::new(AtomicUsize::new(0));
        let trap = Arc::new(AtomicBool::new(false));
        session
            .register_domain_adapter(Arc::new(Adapter {
                typed,
                encodes: encodes.clone(),
                trap: trap.clone(),
            }))
            .unwrap();
        Self {
            session,
            store,
            principal,
            asset,
            ids,
            encodes,
            trap,
        }
    }
    async fn standard(typed: bool) -> Self {
        Self::new(typed, HistoryLimits::default(), b"0".to_vec()).await
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "origin actual command".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn edit_request(
        &mut self,
        n: u64,
        pad: usize,
    ) -> (ProjectSessionEditRequest, cell_semantics::SemanticRequestId) {
        let semantic = self.ids.generate();
        let revision = self.session.state.working_copies[&self.asset].revision;
        let command = ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: semantic,
                target: reference(self.asset),
                operation: "origin.set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "origin.value".parse().unwrap(),
                        SemanticValue::Integer(n as i64),
                    ),
                    (
                        "origin.padding".parse().unwrap(),
                        SemanticValue::Integer(pad as i64),
                    ),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            },
        };
        let command = self.request(command);
        (
            ProjectSessionEditRequest {
                command,
                expected: self.session.edit_cursor(),
            },
            semantic,
        )
    }
    async fn accept(&mut self, r: &ProjectSessionEditRequest) -> crate::ProjectSessionEditResult {
        let out = self.session.accept_in_session(r).await;
        assert_eq!(
            out.status,
            crate::ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            out.diagnostics
        );
        assert_eq!(out.command_id, r.command.command_id);
        out
    }
    async fn edit(&mut self, n: u64) -> ProjectSessionEditRequest {
        let (r, _) = self.edit_request(n, 0);
        self.accept(&r).await;
        r
    }
    async fn move_history(&mut self, undo: bool) -> ProjectSessionEditRequest {
        let command = self.request(if undo {
            ProjectCommand::Undo
        } else {
            ProjectCommand::Redo
        });
        let r = ProjectSessionEditRequest {
            command,
            expected: self.session.edit_cursor(),
        };
        self.accept(&r).await;
        r
    }
    async fn publish(&mut self, policy: crate::ProjectSessionSaveHistory) -> ProjectCommandRequest {
        let r = self.request(ProjectCommand::SaveAll);
        let cursor = self.session.edit_cursor();
        let frozen = self
            .session
            .freeze_session_save_with_history(&r, cursor, policy)
            .unwrap()
            .unwrap();
        let done = frozen.publish(&self.store).await;
        let out = self.session.complete_session_save(done);
        assert_eq!(
            out.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            out.command.diagnostics
        );
        r
    }
    fn value(&self) -> u64 {
        std::str::from_utf8(&self.session.state.working_copies[&self.asset].bytes)
            .unwrap()
            .parse()
            .unwrap()
    }
    fn top(&self) -> ProjectChangeSet {
        self.session.history.next_undo().unwrap().clone()
    }
    async fn reopened(&self) -> Session {
        let mut s = Session::open(
            self.store.clone(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(
                90_000_000 + NEXT_FIXTURE.fetch_add(1, Ordering::SeqCst) as u128 * 100000,
            ),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        s.register_domain_adapter(Arc::new(Adapter {
            typed: true,
            encodes: self.encodes.clone(),
            trap: self.trap.clone(),
        }))
        .unwrap();
        s
    }
}
fn single(
    change: &ProjectChangeSet,
    r: &ProjectCommandRequest,
    kind: ProducerKind,
    cursor: Option<ProjectEditCursor>,
) {
    let EntryOrigin::Single(p) = change.entry_origin() else {
        panic!(
            "expected Single from actual request: {:?}",
            change.entry_origin()
        )
    };
    assert_eq!(p.command_id(), r.command_id);
    assert_eq!(p.kind(), kind);
    assert_eq!(p.principal(), r.principal.principal());
    assert_eq!(p.original_expected_revision(), r.expected_revision);
    assert_eq!(p.original_expected_cursor(), cursor.map(Into::into));
}
fn creator(change: &ProjectChangeSet) -> crate::ProjectCommandId {
    let EntryOrigin::Single(p) = change.entry_origin() else {
        panic!("expected Single")
    };
    p.command_id()
}
fn all_origins(session: &Session) -> Vec<EntryOrigin> {
    session
        .history
        .iter_undo()
        .chain(session.history.iter_redo())
        .map(|c| c.entry_origin().clone())
        .collect()
}
macro_rules! portable_case {
    ($name:ident,$logic:ident) => {
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn $name() {
            pollster::block_on($logic());
        }
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen_test(async)]
        async fn $name() {
            $logic().await;
        }
    };
}

async fn fresh_paths() {
    for typed in [true, false] {
        let mut f = Fixture::standard(typed).await;
        let (r, semantic) = f.edit_request(1, 0);
        f.accept(&r).await;
        single(
            &f.top(),
            &r.command,
            ProducerKind::SessionCommand,
            Some(r.expected),
        );
        let EntryOrigin::Single(p) = f.top().entry_origin().clone() else {
            unreachable!()
        };
        assert_eq!(p.project(), f.session.state.catalog.project_id);
        assert_ne!(
            r.command.command_id.as_raw(),
            semantic.as_raw(),
            "semantic request is not producer CID"
        );
    }
    let mut f = Fixture::standard(true).await;
    let project = f.session.state.catalog.project_id;
    let req = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "accepted-catalog".into(),
    });
    let edit = ProjectSessionEditRequest {
        command: req,
        expected: f.session.edit_cursor(),
    };
    f.accept(&edit).await;
    single(
        &f.top(),
        &edit.command,
        ProducerKind::SessionCommand,
        Some(edit.expected),
    );
    let req = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "reviewed-catalog".into(),
    });
    let edit = ProjectSessionEditRequest {
        command: req,
        expected: f.session.edit_cursor(),
    };
    let plan = f.session.prepare_session_edit(&edit).await.unwrap();
    let result = f.session.apply_prepared_session_edit(plan).await;
    assert_eq!(
        result.status,
        crate::ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    single(
        &f.top(),
        &edit.command,
        ProducerKind::SessionCommand,
        Some(edit.expected),
    );
    let mut f = Fixture::standard(false).await;
    let (r, semantic) = f.edit_request(1, 0);
    let out = f.session.execute(&r.command).await;
    assert_eq!(
        out.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        out.diagnostics
    );
    single(&f.top(), &r.command, ProducerKind::DurableCommand, None);
    assert_ne!(
        f.top().id.as_raw(),
        r.command.command_id.as_raw(),
        "durable allocator deliberately differs from request CID"
    );
    assert_ne!(r.command.command_id.as_raw(), semantic.as_raw());
}
portable_case!(
    fresh_producers_use_original_command_on_all_real_acceptance_paths,
    fresh_paths
);

async fn rejection_paths() {
    let mut f = Fixture::standard(true).await;
    let root = f.session.history.clone();
    let (noop, _) = f.edit_request(0, 0);
    f.accept(&noop).await;
    assert!(f.session.history.shares_root_with(&root));
    f.session.edit_seq = u64::MAX;
    let (noop, _) = f.edit_request(0, 0);
    f.accept(&noop).await;
    assert!(f.session.history.shares_root_with(&root));
    let (mutate, _) = f.edit_request(1, 0);
    assert_ne!(
        f.session.accept_in_session(&mutate).await.status,
        crate::ProjectSessionEditStatus::AcceptedInSession
    );
    assert!(f.session.history.shares_root_with(&root));
    let mut f = Fixture::standard(false).await;
    let project = f.session.state.catalog.project_id;
    let mut dry = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "dry-no-leaf".into(),
    });
    dry.dry_run = true;
    let root = f.session.history.clone();
    assert_eq!(
        f.session.execute(&dry).await.status,
        ProjectCommandStatus::Validated
    );
    assert!(f.session.history.shares_root_with(&root));
    let stale = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "stale-no-leaf".into(),
    });
    let plan = f.session.prepare_command(&stale).await.unwrap();
    let accepted = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "actual-new-source".into(),
    });
    assert_eq!(
        f.session.execute(&accepted).await.status,
        ProjectCommandStatus::Applied
    );
    let root = f.session.history.clone();
    assert_ne!(
        f.session.apply_prepared(plan).await.status,
        ProjectCommandStatus::Applied
    );
    assert!(f.session.history.shares_root_with(&root));
    single(&f.top(), &accepted, ProducerKind::DurableCommand, None);
    let failure = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "injected-no-leaf".into(),
    });
    let root = f.session.history.clone();
    let state = f.session.state.clone();
    assert_ne!(
        f.session
            .execute_with_operation_failure(&failure, 0)
            .await
            .status,
        ProjectCommandStatus::Applied
    );
    assert!(f.session.history.shares_root_with(&root));
    assert_eq!(f.session.state, state);
    let mut f = Fixture::standard(true).await;
    let (stale, _) = f.edit_request(1, 0);
    let plan = f.session.prepare_session_edit(&stale).await.unwrap();
    let accepted = f.edit(2).await;
    let root = f.session.history.clone();
    assert_ne!(
        f.session.apply_prepared_session_edit(plan).await.status,
        crate::ProjectSessionEditStatus::AcceptedInSession
    );
    assert!(f.session.history.shares_root_with(&root));
    single(
        &f.top(),
        &accepted.command,
        ProducerKind::SessionCommand,
        Some(accepted.expected),
    );
}
portable_case!(
    noop_seqmax_dryrun_stale_and_failed_apply_add_no_origin_leaf,
    rejection_paths
);

async fn moved_origins() {
    for typed in [true, false] {
        let mut f = Fixture::standard(typed).await;
        let a = f.edit(1).await;
        let old = f.session.history.clone();
        let leaf = f.top();
        let u = f.move_history(true).await;
        assert_ne!(u.command.command_id, a.command.command_id);
        single(
            f.session.history.next_redo().unwrap(),
            &a.command,
            ProducerKind::SessionCommand,
            Some(a.expected),
        );
        let r = f.move_history(false).await;
        assert_ne!(r.command.command_id, a.command.command_id);
        single(
            &f.top(),
            &a.command,
            ProducerKind::SessionCommand,
            Some(a.expected),
        );
        assert!(f.top().shares_payload_with(&leaf));
        assert_eq!(old.next_undo().unwrap().entry_origin(), leaf.entry_origin());
    }
}
portable_case!(
    undo_redo_receipt_cids_do_not_replace_original_entry_producer,
    moved_origins
);

async fn save_origins() {
    let mut f = Fixture::standard(true).await;
    let a = f.edit(1).await;
    let old = f.session.history.clone();
    let cursor = f.session.edit_cursor();
    let save = f
        .publish(crate::ProjectSessionSaveHistory::Checkpoint)
        .await;
    single(
        &f.top(),
        &save,
        ProducerKind::ExplicitSaveCheckpoint,
        Some(cursor),
    );
    let save_leaf = f.top();
    let u = f.move_history(true).await;
    assert_ne!(u.command.command_id, save.command_id);
    assert_eq!(
        f.session.history.next_redo().unwrap().entry_origin(),
        save_leaf.entry_origin()
    );
    let before = all_origins(&f.session);
    let auto = f.publish(crate::ProjectSessionSaveHistory::Preserve).await;
    assert_eq!(
        all_origins(&f.session),
        before,
        "Preserve adds no producer and retains old evidence"
    );
    assert!(
        all_origins(&f.session)
            .iter()
            .all(|o| !matches!(o,EntryOrigin::Single(p) if p.command_id()==auto.command_id))
    );
    let redo = f.move_history(false).await;
    assert_ne!(redo.command.command_id, save.command_id);
    assert_eq!(f.top().entry_origin(), save_leaf.entry_origin());
    assert_eq!(f.value(), 1);
    single(
        old.next_undo().unwrap(),
        &a.command,
        ProducerKind::SessionCommand,
        Some(a.expected),
    );
    // A delayed real request uses the proved save-alias path AFTER publication,
    // while its producer must retain the ORIGINAL expected revision/cursor.
    let mut f = Fixture::standard(true).await;
    f.edit(1).await;
    let save = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&save, cursor)
        .unwrap()
        .unwrap();
    f.edit(2).await;
    let (delayed, _) = f.edit_request(3, 0);
    let original_revision = delayed.command.expected_revision;
    let done = frozen.publish(&f.store).await;
    let saved = f.session.complete_session_save(done);
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let receipt = f.accept(&delayed).await;
    assert_ne!(
        receipt.published_revision, original_revision,
        "fixture must actually traverse save alias"
    );
    single(
        &f.top(),
        &delayed.command,
        ProducerKind::SessionCommand,
        Some(delayed.expected),
    );
    assert_eq!(f.value(), 3);
}
portable_case!(
    save_checkpoint_preserve_and_undosave_autosave_redo_keep_producers,
    save_origins
);

async fn portable_tail() {
    let mut f = Fixture::standard(true).await;
    let a = f.edit(1).await;
    let b = f.edit(2).await;
    let b_leaf = f.top();
    f.move_history(true).await;
    let save = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&save, cursor)
        .unwrap()
        .unwrap();
    // The tail is produced ONLY by actual acceptance while a real SaveFlight exists.
    let redo_b = f.move_history(false).await;
    let c = f.edit(3).await;
    let c_leaf = f.top();
    let undo_c = f.move_history(true).await;
    let redo_c = f.move_history(false).await;
    let checkpoint = f.request(ProjectCommand::CreateCheckpoint {
        message: "actual transient checkpoint tail".into(),
    });
    let checkpoint = ProjectSessionEditRequest {
        command: checkpoint,
        expected: f.session.edit_cursor(),
    };
    let root_before_checkpoint = f.session.history.clone();
    let receipt = f.accept(&checkpoint).await;
    assert!(
        f.session.history.shares_root_with(&root_before_checkpoint),
        "transient checkpoint has no accepted undo leaf"
    );
    let created = receipt
        .changes
        .iter()
        .filter_map(|c| match c {
            crate::ProjectChange::CheckpointCreated { checkpoint } => Some(*checkpoint),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1);
    assert!(
        f.session
            .state
            .catalog
            .checkpoints
            .contains_key(&created[0])
    );
    // Its in-flight origin is module-private: static hook review covers it.
    // This test observes only the real receipt/state and accepted SaveFlight.
    let completed = frozen.publish(&f.store).await;
    let out = f.session.complete_session_save(completed);
    assert_eq!(
        out.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        out.command.diagnostics
    );
    assert_eq!(f.value(), 3);
    assert!(
        f.session
            .state
            .catalog
            .checkpoints
            .contains_key(&created[0])
    );
    let ids = f
        .session
        .history
        .iter_undo()
        .map(creator)
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![
            a.command.command_id,
            save.command_id,
            b.command.command_id,
            c.command.command_id
        ]
    );
    let entries = f.session.history.entries_for_backup().0;
    assert_eq!(
        entries[2].entry_origin(),
        b_leaf.entry_origin(),
        "Redo suffix Execute retains B, never redo CID"
    );
    assert_eq!(entries[3].entry_origin(), c_leaf.entry_origin());
    for moved in [
        redo_b.command.command_id,
        undo_c.command.command_id,
        redo_c.command.command_id,
    ] {
        assert!(!ids.contains(&moved));
    }
    single(
        &entries[1],
        &save,
        ProducerKind::ExplicitSaveCheckpoint,
        Some(cursor),
    );
}
portable_case!(
    real_saveflight_execute_undo_redo_and_redo_suffix_preserve_target_origin,
    portable_tail
);

async fn portable_crossing() {
    let mut f = Fixture::standard(true).await;
    let a = f.edit(1).await;
    let leaf = f.top();
    let save = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&save, cursor)
        .unwrap()
        .unwrap();
    let undo = f.move_history(true).await;
    assert_eq!(f.value(), 0);
    let completed = frozen.publish(&f.store).await;
    let out = f.session.complete_session_save(completed);
    assert_eq!(
        out.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        out.command.diagnostics
    );
    assert_eq!(f.value(), 0);
    assert_eq!(f.session.history.undo_len(), 0);
    assert_eq!(f.session.history.redo_len(), 2);
    assert_eq!(
        f.session.history.next_redo().unwrap().entry_origin(),
        leaf.entry_origin()
    );
    let redo = f.move_history(false).await;
    single(
        &f.top(),
        &a.command,
        ProducerKind::SessionCommand,
        Some(a.expected),
    );
    assert_ne!(redo.command.command_id, a.command.command_id);
    assert_ne!(undo.command.command_id, a.command.command_id);
    let redo_save = f.move_history(false).await;
    single(
        &f.top(),
        &save,
        ProducerKind::ExplicitSaveCheckpoint,
        Some(cursor),
    );
    assert_ne!(redo_save.command.command_id, save.command_id);
}
portable_case!(
    real_saveflight_undo_crosses_inserted_checkpoint_without_rebinding,
    portable_crossing
);

async fn legacy_imports() {
    let mut f = Fixture::standard(true).await;
    let a = f.edit(1).await;
    let original = f.top();
    let exact_record = original.recovery_record();
    // A deliberately forged equality is only negative legacy evidence; it is
    // not the exact in-process record required for contextual inheritance.
    let mut equal_cid_record = exact_record.clone();
    equal_cid_record.id = db::ChangeSetId::from_raw(a.command.command_id.into_raw());
    assert_ne!(original.id.as_raw(), a.command.command_id.as_raw());
    let legacy = ProjectChangeSet::from_recovery_record(&f.session.state.catalog, equal_cid_record);
    assert_eq!(legacy.id.as_raw(), a.command.command_id.as_raw());
    assert_eq!(
        legacy.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::RecoveryRecord)
    );
    let producer = EntryProducer::from_validated_request(
        f.session.state.catalog.project_id,
        &a.command,
        ProducerKind::SessionCommand,
        Some(a.expected.into()),
    );
    assert!(legacy.clone().with_fresh_entry_producer(producer).is_err());
    let mut wrong = exact_record.clone();
    wrong.id = f.ids.generate();
    let wrong = ProjectChangeSet::from_recovery_record(&f.session.state.catalog, wrong);
    assert!(wrong.with_contextual_origin_from(&original).is_err());
    let exact_import =
        ProjectChangeSet::from_recovery_record(&f.session.state.catalog, exact_record);
    assert_eq!(exact_import.id, original.id);
    assert_eq!(
        exact_import.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::RecoveryRecord)
    );
    let contextual = exact_import
        .clone()
        .with_contextual_origin_from(&original)
        .unwrap();
    assert_eq!(contextual.entry_origin(), original.entry_origin());
    assert_eq!(
        legacy.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::RecoveryRecord)
    );
    // Actual recovery flush/open/restore cannot invent the accepted creator.
    f.session.flush_recovery().await.unwrap();
    let paths = f
        .session
        .recovery_candidates()
        .await
        .unwrap()
        .into_iter()
        .find(|v| v.base_matches_current_head)
        .unwrap()
        .paths;
    let mut restored = f.reopened().await;
    restored
        .restore_recovery_segments(&f.principal, &paths)
        .await
        .unwrap();
    assert_eq!(
        restored.history.next_undo().unwrap().entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::RecoveryRecord)
    );
    assert_eq!(restored.history.next_undo().unwrap().id, original.id);
    // SaveSettings must publish an ACTUAL accepted metadata change. With
    // unchanged settings it correctly returns Validated and creates no retained
    // packet; that no-op cannot establish this test's retained-origin boundary.
    let mut settings = crate::history::settings::current_settings(&f.session.state);
    settings.name = "Origin actual retained metadata".into();
    let expected_manifest = f
        .session
        .published_state
        .as_ref()
        .unwrap_or(&f.session.state)
        .catalog
        .project_manifest_hash
        .unwrap();
    let update = f.request(ProjectCommand::UpdateProjectSettings {
        settings,
        expected_manifest,
    });
    let update = ProjectSessionEditRequest {
        command: update,
        expected: f.session.edit_cursor(),
    };
    f.accept(&update).await;
    let settings_id = f.top().id;
    assert_ne!(settings_id, original.id);
    let expected_history_ids = f
        .session
        .history
        .iter_undo()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    let req = f.request(ProjectCommand::SaveSettings);
    let cursor = f.session.edit_cursor();
    let result = f.session.save_settings_in_session(&req, cursor).await;
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    let stored = crate::managed::load(&f.store).await.unwrap();
    let retained_record = stored
        .retained
        .as_ref()
        .expect("Applied scoped settings publication must really retain unsaved author/history");
    assert!(
        retained_record
            .undo
            .iter()
            .chain(&retained_record.redo)
            .any(|entry| entry.id == original.id)
    );
    assert!(
        retained_record
            .undo
            .iter()
            .chain(&retained_record.redo)
            .any(|entry| entry.id == settings_id)
    );
    let retained = f.reopened().await;
    assert!(retained.has_unpublished_edits());
    assert_eq!(
        retained.state.catalog.project_name,
        "Origin actual retained metadata"
    );
    let copy = &retained.state.working_copies[&f.asset];
    assert_eq!(copy.bytes.materialize(20).unwrap(), b"1");
    assert!(
        copy.dirty,
        "settings publication must not pretend to save the author body"
    );
    assert_eq!(
        retained
            .history
            .iter_undo()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
        expected_history_ids
    );
    let author_entry = retained
        .history
        .iter_undo()
        .chain(retained.history.iter_redo())
        .find(|entry| entry.id == original.id)
        .expect("original author logical ID retained independently of the new settings leaf");
    assert_eq!(
        author_entry.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::RecoveryRecord)
    );
    let settings_entry = retained
        .history
        .iter_undo()
        .chain(retained.history.iter_redo())
        .find(|entry| entry.id == settings_id)
        .expect("accepted metadata leaf is also retained");
    assert_eq!(
        settings_entry.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::RecoveryRecord)
    );
    single(
        &original,
        &a.command,
        ProducerKind::SessionCommand,
        Some(a.expected),
    );
}
portable_case!(
    records_real_recovery_and_retained_reopen_remain_unproven,
    legacy_imports
);

async fn attach_sharing() {
    let mut f = Fixture::standard(true).await;
    let (r, _) = f.edit_request(1, 0);
    let unbound = f.session.prepare(&r.command).await.unwrap();
    assert_eq!(
        unbound.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::Constructed)
    );
    let record = serde_json::to_vec(&unbound.recovery_record()).unwrap();
    let before = unbound.recovery_projection_parts();
    let encodes = f.encodes.load(Ordering::SeqCst);
    let producer = EntryProducer::from_validated_request(
        f.session.state.catalog.project_id,
        &r.command,
        ProducerKind::DurableCommand,
        None,
    );
    f.trap.store(true, Ordering::SeqCst);
    let bound = unbound
        .clone()
        .with_fresh_entry_producer(producer.clone())
        .unwrap();
    assert!(bound.shares_payload_with(&unbound));
    assert_eq!(f.encodes.load(Ordering::SeqCst), encodes);
    f.trap.store(false, Ordering::SeqCst);
    assert_eq!(
        serde_json::to_vec(&bound.recovery_record()).unwrap(),
        record,
        "memory origin is excluded from formal old wire"
    );
    let after = bound.recovery_projection_parts();
    assert_eq!(before.id, after.id);
    assert!(std::ptr::eq(before.operations, after.operations));
    assert!(std::ptr::eq(before.forward, after.forward));
    assert!(std::ptr::eq(before.reverse, after.reverse));
    assert!(std::ptr::eq(before.staged, after.staged));
    assert!(std::ptr::eq(before.new_objects, after.new_objects));
    assert!(std::ptr::eq(before.relation, after.relation));
    assert_eq!(before.label, after.label);
    assert_eq!(before.capability, after.capability);
    assert_eq!(before.forward_requirements, after.forward_requirements);
    assert_eq!(before.reverse_requirements, after.reverse_requirements);
    assert!(bound.clone().with_fresh_entry_producer(producer).is_err());
    let mut detached = bound.clone();
    detached.label.push_str(" detached-COW");
    assert!(!detached.shares_payload_with(&bound));
    assert_eq!(
        detached.entry_origin(),
        bound.entry_origin(),
        "association is not a payload hash seal"
    );
    assert_eq!(unbound.label, "origin actual command");
    assert_eq!(
        unbound.entry_origin(),
        &EntryOrigin::Unproven(UnprovenReason::Constructed)
    );
}
portable_case!(
    origin_attach_shares_payload_without_encoding_or_changing_old_wire,
    attach_sharing
);

async fn durable_merge() {
    let mut f = Fixture::standard(false).await;
    let (mut first, _) = f.edit_request(1, 0);
    first.command.merge_key = Some("origin.merge".into());
    assert_eq!(
        f.session.execute(&first.command).await.status,
        ProjectCommandStatus::Applied
    );
    let retained = f.session.history.clone();
    let first_leaf = f.top();
    single(
        &first_leaf,
        &first.command,
        ProducerKind::DurableCommand,
        None,
    );
    let (mut second, _) = f.edit_request(2, 0);
    second.command.merge_key = Some("origin.merge".into());
    let second_candidate = f
        .session
        .prepare(&second.command)
        .await
        .unwrap()
        .with_fresh_entry_producer(EntryProducer::from_validated_request(
            f.session.state.catalog.project_id,
            &second.command,
            ProducerKind::DurableCommand,
            None,
        ))
        .unwrap();
    assert_eq!(
        f.session.execute(&second.command).await.status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(f.session.history.undo_len(), 1);
    assert_eq!(f.top().entry_origin(), &EntryOrigin::MergedUnproven);
    single(
        retained.next_undo().unwrap(),
        &first.command,
        ProducerKind::DurableCommand,
        None,
    );
    single(
        &second_candidate,
        &second.command,
        ProducerKind::DurableCommand,
        None,
    );
    // Same request merge key but a real different effect: scratch merge returns false.
    let mut f = Fixture::standard(false).await;
    let (mut first, _) = f.edit_request(1, 0);
    first.command.merge_key = Some("origin.false".into());
    assert_eq!(
        f.session.execute(&first.command).await.status,
        ProjectCommandStatus::Applied
    );
    let project = f.session.state.catalog.project_id;
    let mut other = f.request(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: project },
        name: "different-merge-effect".into(),
    });
    other.merge_key = Some("origin.false".into());
    assert_eq!(
        f.session.execute(&other).await.status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(f.session.history.undo_len(), 2);
    single(
        &f.session.history.entries_for_backup().0[0],
        &first.command,
        ProducerKind::DurableCommand,
        None,
    );
    single(&f.top(), &other, ProducerKind::DurableCommand, None);
    // Derive an exact charge boundary from REAL prepared command payloads.
    // A long→short→long full-byte path makes a merged entry exceed either input.
    let mut probe = Fixture::new(false, HistoryLimits::default(), vec![b'0'; 4096]).await;
    let (mut a, _) = probe.edit_request(1, 0);
    a.command.merge_key = Some("origin.charge".into());
    assert_eq!(
        probe.session.execute(&a.command).await.status,
        ProjectCommandStatus::Applied
    );
    let one = probe.top();
    let (mut b, _) = probe.edit_request(2, 4096);
    b.command.merge_key = Some("origin.charge".into());
    let two = probe
        .session
        .prepare(&b.command)
        .await
        .unwrap()
        .with_fresh_entry_producer(EntryProducer::from_validated_request(
            probe.session.state.catalog.project_id,
            &b.command,
            ProducerKind::DurableCommand,
            None,
        ))
        .unwrap();
    let c1 = <ProjectChangeSet as ReversibleOperation<ProjectResourceState>>::estimated_bytes(&one);
    let c2 = <ProjectChangeSet as ReversibleOperation<ProjectResourceState>>::estimated_bytes(&two);
    let mut merged = one.clone();
    assert!(<ProjectChangeSet as ReversibleOperation<
        ProjectResourceState,
    >>::try_merge(&mut merged, &two));
    let cm =
        <ProjectChangeSet as ReversibleOperation<ProjectResourceState>>::estimated_bytes(&merged);
    let limit = c1.max(c2);
    assert!(
        cm > limit,
        "fixture must actually trigger merged-charge rejection"
    );
    let mut f = Fixture::new(
        false,
        HistoryLimits::new(1000, limit).unwrap(),
        vec![b'0'; 4096],
    )
    .await;
    let (mut a, _) = f.edit_request(1, 0);
    a.command.merge_key = Some("origin.charge".into());
    let out = f.session.execute(&a.command).await;
    assert_eq!(
        out.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        out.diagnostics
    );
    let retained = f.session.history.clone();
    let (mut b, _) = f.edit_request(2, 4096);
    b.command.merge_key = Some("origin.charge".into());
    let out = f.session.execute(&b.command).await;
    assert_eq!(
        out.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        out.diagnostics
    );
    single(
        retained.next_undo().unwrap(),
        &a.command,
        ProducerKind::DurableCommand,
        None,
    );
    single(&f.top(), &b.command, ProducerKind::DurableCommand, None);
    assert!(!matches!(
        f.top().entry_origin(),
        EntryOrigin::MergedUnproven
    ));
    // Total-byte trim may remove the old input from CURRENT history; retained
    // root and new accepted leaf must nevertheless preserve the two Singles.
    assert_eq!(f.session.history.undo_len(), 1);
}
portable_case!(
    actual_durable_merge_false_merge_and_charge_fallback_preserve_markers,
    durable_merge
);

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_real_head_gate_tail_retains_actual_creators() {
    pollster::block_on(async {
        let mut f = Fixture::standard(true).await;
        let a = f.edit(1).await;
        let save = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&save, cursor)
            .unwrap()
            .unwrap();
        f.store.arm();
        let store = f.store.clone();
        let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&store)));
        f.store.entered();
        let b = f.edit(2).await;
        let u = f.move_history(true).await;
        let r = f.move_history(false).await;
        f.store.release();
        let completed = worker.join().unwrap();
        let out = f.session.complete_session_save(completed);
        assert_eq!(
            out.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            out.command.diagnostics
        );
        assert_eq!(f.value(), 2);
        let ids = f
            .session
            .history
            .iter_undo()
            .map(creator)
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            vec![a.command.command_id, save.command_id, b.command.command_id]
        );
        assert!(!ids.contains(&u.command.command_id));
        assert!(!ids.contains(&r.command.command_id));
    });
}
