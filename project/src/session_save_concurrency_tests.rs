use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticRef};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};
use std::sync::{
    Condvar,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

type Session = ProjectResourceSession<GateStorage, SequenceIdGenerator>;
#[derive(Clone, Copy, PartialEq)]
enum GateAt {
    HeadRead,
    HeadWrite,
}
#[derive(Default)]
struct Gate {
    armed: Option<GateAt>,
    entered: bool,
    released: bool,
}
#[derive(Default)]
struct Backend {
    memory: MemoryStorage,
    gate: Mutex<Gate>,
    changed: Condvar,
    fail_next_write: AtomicBool,
    fail_next_head_read: AtomicBool,
    fail_after_head: AtomicBool,
    head_writes: AtomicUsize,
}
#[derive(Clone, Default)]
struct GateStorage(Arc<Backend>);
impl GateStorage {
    fn arm(&self, at: GateAt) {
        *self.0.gate.lock().unwrap() = Gate {
            armed: Some(at),
            entered: false,
            released: false,
        };
    }
    fn boundary(&self, at: GateAt, path: &VirtualPath) {
        if path.path() != crate::publication::PROJECT_HEAD_PATH {
            return;
        }
        let mut gate = self.0.gate.lock().unwrap();
        if gate.armed != Some(at) {
            return;
        }
        gate.armed = None;
        gate.entered = true;
        self.0.changed.notify_all();
        let (gate, timeout) = self
            .0
            .changed
            .wait_timeout_while(gate, Duration::from_secs(10), |g| !g.released)
            .unwrap();
        assert!(
            !timeout.timed_out() && gate.released,
            "save gate was not released"
        );
    }
    fn entered(&self) {
        let (gate, timeout) = self
            .0
            .changed
            .wait_timeout_while(self.0.gate.lock().unwrap(), Duration::from_secs(10), |g| {
                !g.entered
            })
            .unwrap();
        assert!(
            !timeout.timed_out() && gate.entered,
            "save never reached real storage gate"
        );
    }
    fn release(&self) {
        self.0.gate.lock().unwrap().released = true;
        self.0.changed.notify_all();
    }
    fn head(&self) -> Vec<u8> {
        self.0
            .memory
            .read(
                &path(crate::publication::PROJECT_HEAD_PATH),
                &OperationContext::default(),
            )
            .unwrap()
    }
}
impl Storage for GateStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mut caps = self.0.memory.capabilities(scheme)?;
        caps.atomic_batch = false; // Exercise the journalled per-file publication boundaries.
        Ok(caps)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.boundary(GateAt::HeadRead, p);
        if p.path() == crate::publication::PROJECT_HEAD_PATH
            && self.0.fail_next_head_read.swap(false, Ordering::SeqCst)
        {
            return Err(StorageError::InjectedFailure(
                "temporary recovery read failure",
            ));
        }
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
        self.boundary(GateAt::HeadWrite, p);
        if self.0.fail_next_write.swap(false, Ordering::SeqCst) {
            return Err(StorageError::InjectedFailure("before save write"));
        }
        self.0.memory.write_atomic(p, b, c)?;
        if p.path() == crate::publication::PROJECT_HEAD_PATH {
            self.0.head_writes.fetch_add(1, Ordering::SeqCst);
            if self.0.fail_after_head.swap(false, Ordering::SeqCst) {
                return Err(StorageError::InjectedFailure(
                    "Head replaced but reply lost",
                ));
            }
        }
        Ok(())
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
}
fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

fn action_value(request: &SemanticActionRequest) -> u64 {
    match request.arguments.get(
        &"test.value"
            .parse::<cell_semantics::SemanticName>()
            .unwrap(),
    ) {
        Some(cell_semantics::SemanticValue::Integer(value)) => u64::try_from(*value).unwrap(),
        _ => panic!("counter fixture requires an integer"),
    }
}

struct CounterBody {
    value: u64,
    encodes: Arc<AtomicUsize>,
    references: Vec<crate::ProjectDomainAssetReference>,
}
impl crate::ProjectDomainWorkingState for CounterBody {
    fn schema(&self) -> &str {
        "save.counter.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        20
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.target
            != SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw())
            || request.expected_revision != Some(revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "counter identity/revision mismatch",
            ));
        }
        Ok(Some(crate::ProjectDomainDeltaResult {
            delta: serde_json::json!({"before":self.value,"after":action_value(request)}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        let (from, to) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        if delta[from].as_u64() != Some(self.value) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "counter precondition",
            ));
        }
        Ok(Arc::new(Self {
            value: delta[to].as_u64().unwrap(),
            encodes: self.encodes.clone(),
            references: self.references.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.encodes.fetch_add(1, Ordering::SeqCst);
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &self.references
    }
}
struct CounterAdapter {
    typed: bool,
    encodes: Arc<AtomicUsize>,
    peer: Option<AssetId>,
}
impl ProjectDomainAdapter for CounterAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.save.counter".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|b| b.parse::<u64>().ok())
            .map(|_| ())
            .ok_or_else(|| {
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "invalid counter")
            })
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Ok(crate::ProjectDomainApplyResult {
            bytes: action_value(request).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.typed.then_some("save.counter.v1")
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        if !self.typed {
            return Ok(None);
        }
        self.validate_document(bytes)?;
        Ok(Some(Arc::new(CounterBody {
            value: std::str::from_utf8(bytes).unwrap().parse().unwrap(),
            encodes: self.encodes.clone(),
            references: self.referenced_assets(bytes)?,
        })))
    }
    fn referenced_assets(
        &self,
        _: &[u8],
    ) -> Result<Vec<crate::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(self
            .peer
            .into_iter()
            .map(|asset| crate::ProjectDomainAssetReference {
                asset,
                expected_kind: Some(AssetKind::Binary),
                pinned_revision: None,
            })
            .collect())
    }
    fn validates_relations(&self) -> bool {
        self.peer.is_some()
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        let Some(peer) = self.peer else {
            return Ok(crate::ProjectDomainRelationCheck::Complete);
        };
        let Some(source) = descriptors.get(peer, None) else {
            return Ok(crate::ProjectDomainRelationCheck::Require(
                self.referenced_assets(bytes)?,
            ));
        };
        if source.bytes.as_ref() != bytes {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "peer counter differs",
            ));
        }
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }
}
struct Fixture {
    session: Session,
    storage: GateStorage,
    principal: PrincipalContext,
    asset: AssetId,
    ids: SequenceIdGenerator,
    encodes: Arc<AtomicUsize>,
}

#[test]
fn automatic_publication_preserves_author_undo_redo_and_saved_versions() {
    for working in [false, true] {
        for typed in [false, true] {
            let mut f = Fixture::new(typed, working);
            f.edit(1);
            let history = f.session.history_state();
            let revision = f.session.revision();
            let publish = |f: &mut Fixture| {
                let request = f.request(ProjectCommand::SaveAll);
                let cursor = f.session.edit_cursor();
                let frozen = f
                    .session
                    .freeze_session_save_with_history(
                        &request,
                        cursor,
                        crate::ProjectSessionSaveHistory::Preserve,
                    )
                    .unwrap()
                    .unwrap();
                let completed = pollster::block_on(frozen.publish(&f.storage));
                let saved = f.session.complete_session_save(completed);
                assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
                assert_eq!(saved.saved_through, cursor);
                assert!(!f.session.state.working_copies[&f.asset].dirty);
            };
            publish(&mut f);
            assert!(f.session.revision() > revision);
            assert!(
                f.session.state.catalog.assets[&f.asset]
                    .current_revision
                    .is_some()
            );
            assert_eq!(f.session.history_state(), history);
            f.history_move(true);
            assert_eq!(f.value(), 0);
            assert!(
                f.session.state.working_copies.contains_key(&f.asset),
                "Undo after publication must not fall back to the edited saved body"
            );
            let undone = f.session.history_state();
            assert!(undone.can_redo);
            publish(&mut f);
            assert_eq!(f.session.history_state(), undone);
            assert_eq!(f.value(), 0);
            f.history_move(false);
            assert_eq!(f.value(), 1);
        }
    }
}

#[test]
fn automatic_publication_retains_concurrent_tail_without_a_checkpoint() {
    for typed in [false, true] {
        let mut f = Fixture::new(typed, true);
        f.edit(1);
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save_with_history(
                &request,
                cursor,
                crate::ProjectSessionSaveHistory::Preserve,
            )
            .unwrap()
            .unwrap();
        f.storage.arm(GateAt::HeadWrite);
        let storage = f.storage.clone();
        let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&storage)));
        f.storage.entered();
        f.edit(2);
        f.history_move(true);
        let history = f.session.history_state();
        f.storage.release();
        let saved = f.session.complete_session_save(worker.join().unwrap());
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.value(), 1);
        f.history_move(false);
        assert_eq!(f.value(), 2);
    }
}

#[test]
fn automatic_publication_unknown_result_requires_original_history_policy() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    let history = f.session.history_state();
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save_with_history(
            &request,
            cursor,
            crate::ProjectSessionSaveHistory::Preserve,
        )
        .unwrap()
        .unwrap();
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let failed = f.session.complete_session_save(completed);
    assert_ne!(failed.command.status, ProjectCommandStatus::Applied);
    assert!(f.session.session_save_needs_reconciliation());
    assert!(
        f.session
            .freeze_session_save_with_history(
                &request,
                cursor,
                crate::ProjectSessionSaveHistory::Checkpoint,
            )
            .is_err(),
        "reconciliation must not change the original history policy"
    );
    let original = f
        .session
        .freeze_session_save_with_history(
            &request,
            cursor,
            crate::ProjectSessionSaveHistory::Preserve,
        )
        .unwrap()
        .unwrap();
    let completed = pollster::block_on(original.publish(&f.storage));
    let saved = f.session.complete_session_save(completed);
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert_eq!(f.session.history_state(), history);
    f.history_move(true);
    assert_eq!(f.value(), 0);
}

#[test]
fn automatic_publication_keeps_explicit_save_checkpoint_reversible() {
    for typed in [false, true] {
        let mut f = Fixture::new(typed, true);
        f.edit(1);
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save_with_history(
                &request,
                cursor,
                crate::ProjectSessionSaveHistory::Preserve,
            )
            .unwrap()
            .unwrap();
        let completed = pollster::block_on(frozen.publish(&f.storage));
        assert_eq!(
            f.session.complete_session_save(completed).command.status,
            ProjectCommandStatus::Applied
        );
        f.edit(2);
        let before_save = f.session.history_state().undo_len;
        assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.history_state().undo_len, before_save + 1);
        f.history_move(true); // Explicit UndoSave, not the author edit.
        assert_eq!(f.value(), 2);
        assert!(f.session.state.working_copies[&f.asset].dirty);
        f.history_move(true);
        assert_eq!(f.value(), 1);
        f.history_move(false);
        assert_eq!(f.value(), 2);
        f.history_move(false);
        assert!(!f.session.state.working_copies[&f.asset].dirty);
    }
}
impl Fixture {
    fn new(typed: bool, working: bool) -> Self {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(7_300_000);
            let project = ids.generate();
            let asset = ids.generate();
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = ResourceCatalog::new(project, "Frozen save");
            for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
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
                    path: AssetPath::new("Blueprints/counter.bin").unwrap(),
                    display_name: "Counter".into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            if working {
                state.working_copies.insert(
                    asset,
                    crate::ProjectWorkingCopy {
                        domain: "test.save.counter".into(),
                        revision: 0,
                        bytes: b"0".to_vec().into(),
                        dirty: false,
                    },
                );
            }
            let storage = GateStorage::default();
            let encodes = Arc::new(AtomicUsize::new(0));
            let mut session = Session::create(
                storage.clone(),
                state,
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(7_400_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            session
                .register_domain_adapter(Arc::new(CounterAdapter {
                    typed,
                    encodes: encodes.clone(),
                    peer: None,
                }))
                .unwrap();
            Self {
                session,
                storage,
                principal,
                asset,
                ids,
                encodes,
            }
        })
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Frozen save regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn edit(&mut self, value: u64) {
        let revision = self
            .session
            .state
            .working_copies
            .get(&self.asset)
            .map_or(0, |c| c.revision);
        let action = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: SemanticRef::persistent("test.counter".parse().unwrap(), *self.asset.as_raw()),
            operation: "test.counter.set".parse().unwrap(),
            arguments: BTreeMap::from_iter([(
                "test.value".parse().unwrap(),
                cell_semantics::SemanticValue::Integer(value as i64),
            )]),
            expected_revision: Some(revision),
            dry_run: false,
        };
        let command = self.request(ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: action,
        });
        self.accept(command);
    }
    fn accept(&mut self, command: ProjectCommandRequest) {
        let result =
            pollster::block_on(self.session.accept_in_session(&ProjectSessionEditRequest {
                expected: self.session.edit_cursor(),
                command,
            }));
        assert_eq!(
            result.status,
            crate::ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
    }
    fn history_move(&mut self, undo: bool) {
        let command = self.request(if undo {
            ProjectCommand::Undo
        } else {
            ProjectCommand::Redo
        });
        self.accept(command);
    }
    fn value(&self) -> u64 {
        self.session
            .state
            .working_copies
            .get(&self.asset)
            .map_or(0, |c| {
                std::str::from_utf8(&c.bytes).unwrap().parse().unwrap()
            })
    }
    fn save(&mut self) -> crate::ProjectSessionSaveResult {
        let request = self.request(ProjectCommand::SaveAll);
        let cursor = self.session.edit_cursor();
        pollster::block_on(self.session.save_all_in_session(&request, cursor))
    }
}

#[test]
fn real_head_gate_accepts_later_edits_and_retains_undo_redo_and_id_frontier() {
    for typed in [false, true] {
        let mut f = Fixture::new(typed, true);
        f.edit(1);
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let before_encodes = f.encodes.load(Ordering::SeqCst);
        let frozen = f
            .session
            .freeze_session_save(&request, cursor)
            .unwrap()
            .unwrap();
        assert_eq!(
            f.encodes.load(Ordering::SeqCst),
            before_encodes,
            "freeze must not encode"
        );
        f.storage.arm(GateAt::HeadWrite);
        let storage = f.storage.clone();
        let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&storage)));
        f.storage.entered();
        assert!(f.session.session_save_in_progress());
        f.edit(2); // Real author command while the publication future is blocked in storage.
        let mut generator = f.session.ids.clone();
        let next_id = generator.next_raw();
        let other = f.request(ProjectCommand::SaveAll);
        assert!(
            f.session
                .freeze_session_save(&other, f.session.edit_cursor())
                .is_err()
        );
        if typed {
            assert!(
                !f.session.state.working_copies[&f.asset]
                    .bytes
                    .is_materialized()
            );
        }
        f.storage.release();
        let completion = worker.join().unwrap();
        let result = f.session.complete_session_save(completion);
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(f.session.edit_cursor().seq, 2);
        assert_eq!(
            f.session.revision(),
            request.expected_revision.next().unwrap()
        );
        assert_eq!(f.session.history_state().undo_len, 3);
        assert!(f.session.state.working_copies[&f.asset].dirty);
        assert_eq!(
            f.session.ids.clone().next_raw(),
            next_id,
            "older save generator must not roll back concurrent allocation"
        );
        if typed {
            assert!(
                !f.session.state.working_copies[&f.asset]
                    .bytes
                    .is_materialized(),
                "install must not encode newer body"
            );
        }
        assert_eq!(f.value(), 2);
        let stored = pollster::block_on(crate::managed::load(&f.storage)).unwrap();
        assert_eq!(stored.state.working_copies[&f.asset].bytes.as_slice(), b"1");
        f.history_move(true);
        assert_eq!(f.value(), 1);
        assert!(!f.session.state.working_copies[&f.asset].dirty);
        f.history_move(false);
        assert_eq!(f.value(), 2);
        assert!(f.session.state.working_copies[&f.asset].dirty);
        assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.history_state().undo_len, 4);
        f.history_move(true); // Undo the second Save, retaining the newest author value.
        assert_eq!(f.value(), 2);
        assert!(f.session.state.working_copies[&f.asset].dirty);
        f.history_move(true); // Then undo the newer author edit.
        assert_eq!(f.value(), 1);
        f.history_move(false);
        assert_eq!(f.value(), 2);
        assert!(f.session.state.working_copies[&f.asset].dirty);
        f.history_move(false); // Redo Save restores the saved version/clean marker.
        assert_eq!(f.value(), 2);
        assert!(!f.session.state.working_copies[&f.asset].dirty);
    }
}

#[test]
fn reconciliation_review_releases_save_flight_lock_before_head_read() {
    let mut f = Fixture::new(false, true);
    f.edit(1);
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let plan = pollster::block_on(f.session.prepare_session_save(&request, cursor)).unwrap();
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let failed = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_ne!(failed.command.status, ProjectCommandStatus::Applied);
    assert!(f.session.recovery_required());
    let flight = saves()
        .lock()
        .unwrap()
        .get(&cursor.session)
        .unwrap()
        .clone();
    let storage = f.storage.clone();
    storage.arm(GateAt::HeadRead);
    let worker = std::thread::spawn(move || {
        let review = pollster::block_on(f.session.prepare_session_save(&request, cursor));
        (f, review)
    });
    storage.entered();
    let lock_available = flight.try_lock().is_ok();
    storage.release();
    let (mut f, review) = worker.join().unwrap();
    assert!(
        lock_available,
        "storage I/O must not retain the save flight mutex"
    );
    let plan = review.unwrap();
    assert!(plan.is_reconciliation());
    let head = storage.head();
    let result = pollster::block_on(f.session.apply_prepared_session_save(plan));
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(result.saved_through, cursor);
    assert_eq!(storage.head(), head);
    assert!(!f.session.recovery_required());
}

#[test]
fn undo_during_save_retains_redo_and_branch_does_not_become_falsely_clean() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    f.edit(2);
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    f.storage.arm(GateAt::HeadWrite);
    let storage = f.storage.clone();
    let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&storage)));
    f.storage.entered();
    f.history_move(true);
    assert_eq!(f.value(), 1);
    f.storage.release();
    let result = f.session.complete_session_save(worker.join().unwrap());
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(f.session.history_state().redo_len, 2);
    assert!(f.session.state.working_copies[&f.asset].dirty);
    f.history_move(false);
    assert_eq!(f.value(), 2);
    assert!(f.session.state.working_copies[&f.asset].dirty);
    f.history_move(false); // Redo the saved checkpoint as well.
    assert_eq!(f.value(), 2);
    assert!(!f.session.state.working_copies[&f.asset].dirty);
    f.history_move(true); // Undo Save.
    assert_eq!(f.value(), 2);
    f.history_move(true); // Undo the frozen author edit.

    f.edit(9);
    assert_eq!(f.value(), 9);
    assert!(f.session.state.working_copies[&f.asset].dirty);
    f.history_move(true);
    assert_eq!(f.value(), 1);
    f.history_move(false);
    assert_eq!(f.value(), 9);
}

#[test]
fn first_materialized_copy_can_undo_after_save_without_reading_new_saved_bytes() {
    let mut f = Fixture::new(false, false);
    f.edit(1);
    assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
    assert_eq!(f.session.history_state().undo_len, 2);
    f.history_move(true); // Undo Save, not the scalar edit.
    assert_eq!(f.value(), 1);
    assert!(f.session.state.working_copies[&f.asset].dirty);
    f.history_move(true); // Undo the first materialized author edit.
    assert_eq!(f.value(), 0);
    f.history_move(false);
    assert_eq!(f.value(), 1);
    assert!(f.session.state.working_copies[&f.asset].dirty);
    f.history_move(false);
    assert_eq!(f.value(), 1);
    assert!(!f.session.state.working_copies[&f.asset].dirty);
}

#[test]
fn known_save_failure_keeps_author_state_history_cursor_and_ids() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    let head = f.storage.head();
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    f.edit(2);
    let next = f.session.ids.clone().next_raw();
    f.storage.0.fail_next_write.store(true, Ordering::SeqCst);
    let done = pollster::block_on(frozen.publish(&f.storage));
    let result = f.session.complete_session_save(done);
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(f.storage.head(), head);
    assert_eq!(f.value(), 2);
    assert_eq!(f.session.saved_through_seq(), 0);
    assert_eq!(f.session.edit_cursor().seq, 2);
    assert_eq!(f.session.history_state().undo_len, 2);
    assert_eq!(f.session.ids.clone().next_raw(), next);
    assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
}

#[test]
fn lost_reply_after_head_replacement_reconciles_once_without_losing_later_edits() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    f.storage.arm(GateAt::HeadWrite);
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let storage = f.storage.clone();
    let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&storage)));
    f.storage.entered();
    f.edit(2);
    let next = f.session.ids.clone().next_raw();
    f.storage.release();
    let result = f.session.complete_session_save(worker.join().unwrap());
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert!(f.session.recovery_required());
    let observed = f
        .session
        .session_author_image(
            &f.principal,
            f.session.state.catalog.project_id,
            f.asset,
            f.session.revision(),
            f.session.edit_cursor(),
            4096,
        )
        .unwrap();
    assert_eq!(observed.cursor.seq, 2);
    assert_eq!(observed.document.bytes.as_slice(), b"2");
    assert_eq!(observed.published_revision, request.expected_revision);
    assert_eq!(f.value(), 2);
    assert_eq!(f.session.revision(), request.expected_revision);
    let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
    f.storage
        .0
        .fail_next_head_read
        .store(true, Ordering::SeqCst);
    let retry = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    let done = pollster::block_on(retry.publish(&f.storage));
    let failed_recovery = f.session.complete_session_save(done);
    assert_ne!(
        failed_recovery.command.status,
        ProjectCommandStatus::Applied
    );
    assert!(
        f.session.recovery_required(),
        "an unreadable Head cannot discharge an unknown outcome"
    );
    assert_eq!(f.value(), 2);
    let unrelated = f.request(ProjectCommand::SaveAll);
    assert!(
        f.session
            .freeze_session_save(&unrelated, f.session.edit_cursor())
            .is_err()
    );
    let reconcile = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    let completed = pollster::block_on(reconcile.publish(&f.storage));
    let recovered = f.session.complete_session_save(completed);
    assert_eq!(
        recovered.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        recovered.command.diagnostics
    );
    assert_eq!(recovered.saved_through, cursor);
    assert_eq!(f.value(), 2);
    assert!(!f.session.recovery_required());
    assert_eq!(f.session.ids.clone().next_raw(), next);
    assert_eq!(
        f.session.revision(),
        request.expected_revision.next().unwrap()
    );
    assert_eq!(
        f.storage.0.head_writes.load(Ordering::SeqCst),
        writes,
        "reconciliation must not republish Head"
    );
    f.history_move(true);
    assert_eq!(f.value(), 1);
    f.history_move(false);
    assert_eq!(f.value(), 2);
}

#[test]
fn external_head_change_at_real_read_gate_does_not_clobber_head_or_author() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    f.storage.arm(GateAt::HeadRead);
    let storage = f.storage.clone();
    let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&storage)));
    f.storage.entered();
    f.edit(2);
    let head = f.storage.head();
    let mut replaced: serde_json::Value = serde_json::from_slice(&head).unwrap();
    replaced["generation"] = serde_json::json!(99);
    let external = serde_json::to_vec(&replaced).unwrap();
    f.storage
        .0
        .memory
        .write_atomic(
            &path(crate::publication::PROJECT_HEAD_PATH),
            &external,
            &OperationContext::default(),
        )
        .unwrap();
    f.storage.release();
    let result = f.session.complete_session_save(worker.join().unwrap());
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(f.storage.head(), external);
    assert_eq!(f.value(), 2);
    assert_eq!(f.session.edit_cursor().seq, 2);
    assert_eq!(f.session.history_state().undo_len, 2);
    assert_eq!(f.session.saved_through_seq(), 0);
}

#[test]
fn saved_prefix_rebases_recovery_and_reopen_keeps_suffix_history() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    assert_eq!(pollster::block_on(f.session.flush_recovery()).unwrap(), 1);
    let request = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_save(&request, cursor)
        .unwrap()
        .unwrap();
    f.edit(2);
    let done = pollster::block_on(frozen.publish(&f.storage));
    let result = f.session.complete_session_save(done);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert!(
        !f.session.recovery_disabled,
        "{:?}",
        result.command.diagnostics
    );
    assert_eq!(pollster::block_on(f.session.flush_recovery()).unwrap(), 2);
    let candidates = pollster::block_on(f.session.recovery_candidates()).unwrap();
    let candidate = candidates
        .iter()
        .find(|c| c.base_matches_current_head)
        .unwrap();
    assert_eq!(candidate.first_seq, 2);
    assert_eq!(candidate.last_seq, 2);
    let mut reopened = pollster::block_on(Session::open(
        f.storage.clone(),
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(9_000_000),
        HistoryLimits::default(),
    ))
    .unwrap();
    reopened
        .register_domain_adapter(Arc::new(CounterAdapter {
            typed: true,
            encodes: f.encodes.clone(),
            peer: None,
        }))
        .unwrap();
    pollster::block_on(reopened.restore_recovery_segments(&f.principal, &candidate.paths)).unwrap();
    assert_eq!(
        reopened.state.working_copies[&f.asset].bytes.as_slice(),
        b"2"
    );
    assert_eq!(reopened.history_state().undo_len, 3);
    assert_eq!(reopened.saved_through_seq(), 1);
    let command = ProjectCommandRequest {
        expected_revision: reopened.revision(),
        ..f.request(ProjectCommand::Undo)
    };
    let result = pollster::block_on(reopened.accept_in_session(&ProjectSessionEditRequest {
        expected: reopened.edit_cursor(),
        command,
    }));
    assert_eq!(
        result.status,
        crate::ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(
        reopened.state.working_copies[&f.asset].bytes.as_slice(),
        b"1"
    );
}

#[test]
fn save_rechecks_commit_permission_and_rejected_freeze_never_publishes() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    let head = f.storage.head();
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "project.domain.commit".parse().unwrap(),
            db::project_scope(&f.session.state.catalog).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let result = f.save();
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert!(
        result
            .command
            .diagnostics
            .iter()
            .any(|d| d.code == ProjectErrorCode::PermissionDenied)
    );
    assert_eq!(f.storage.head(), head);
    assert_eq!(f.value(), 1);
    assert_eq!(f.session.history_state().undo_len, 1);
}

#[test]
fn frozen_save_carries_relation_object_evidence_and_rechecks_source_reads() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
    f.session
        .configure_domain_adapter(Arc::new(CounterAdapter {
            typed: true,
            encodes: f.encodes.clone(),
            peer: Some(f.asset),
        }))
        .unwrap();
    f.edit(2);
    let request = f.request(ProjectCommand::SaveAll);
    let frozen = f
        .session
        .freeze_session_save(&request, f.session.edit_cursor())
        .unwrap()
        .unwrap();
    let done = pollster::block_on(frozen.publish(&f.storage));
    {
        let flight = done
            .flight
            .as_ref()
            .expect("legacy publication fixture")
            .lock()
            .unwrap();
        let prepared = flight
            .prepared
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", flight.outcome));
        assert_eq!(
            prepared.evidence.objects.get(&db::BlobId::for_bytes(b"2")),
            Some(&1)
        );
    }
    let result = f.session.complete_session_save(done);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    f.edit(3);
    let head = f.storage.head();
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "asset.view".parse().unwrap(),
            db::project_scope(&f.session.state.catalog).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let result = f.save();
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert!(
        result
            .command
            .diagnostics
            .iter()
            .any(|d| d.code == ProjectErrorCode::PermissionDenied)
    );
    assert_eq!(f.storage.head(), head);
    assert_eq!(f.value(), 3);
}

#[test]
fn exact_cursor_save_alias_admits_delayed_requests_but_reports_real_revision() {
    for typed in [false, true] {
        let mut f = Fixture::new(typed, true);
        f.edit(1);
        let save = f.request(ProjectCommand::SaveAll);
        let frozen = f
            .session
            .freeze_session_save(&save, f.session.edit_cursor())
            .unwrap()
            .unwrap();
        f.edit(2);
        let cursor = f.session.edit_cursor();
        let delayed_request_id = f.ids.generate();
        let delayed = f.request(ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request: SemanticActionRequest {
                request_id: delayed_request_id,
                target: SemanticRef::persistent("test.counter".parse().unwrap(), *f.asset.as_raw()),
                operation: "test.counter.set".parse().unwrap(),
                arguments: BTreeMap::from_iter([(
                    "test.value".parse().unwrap(),
                    cell_semantics::SemanticValue::Integer(3),
                )]),
                expected_revision: Some(2),
                dry_run: false,
            },
        });
        let done = pollster::block_on(frozen.publish(&f.storage));
        assert_eq!(
            f.session.complete_session_save(done).command.status,
            ProjectCommandStatus::Applied
        );
        let result = pollster::block_on(f.session.accept_in_session(&ProjectSessionEditRequest {
            command: delayed.clone(),
            expected: cursor,
        }));
        assert_eq!(
            result.status,
            crate::ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(
            result.published_revision,
            save.expected_revision.next().unwrap()
        );
        assert_ne!(result.published_revision, delayed.expected_revision);
        assert_eq!(f.value(), 3);
        assert_eq!(f.session.saved_through_seq(), 1);
        assert_eq!(f.session.history_state().undo_len, 4);
        let stale = ProjectSessionEditRequest {
            command: ProjectCommandRequest {
                command_id: f.ids.generate(),
                ..delayed.clone()
            },
            expected: cursor,
        };
        assert_eq!(
            pollster::block_on(f.session.accept_in_session(&stale)).status,
            crate::ProjectSessionEditStatus::Conflict
        );
        let foreign = ProjectSessionEditRequest {
            command: ProjectCommandRequest {
                command_id: f.ids.generate(),
                ..delayed.clone()
            },
            expected: ProjectEditCursor {
                session: SystemIdGenerator.generate(),
                seq: f.session.edit_cursor().seq,
            },
        };
        assert_eq!(
            pollster::block_on(f.session.accept_in_session(&foreign)).status,
            crate::ProjectSessionEditStatus::Conflict
        );
        let wrong = ProjectSessionEditRequest {
            command: ProjectCommandRequest {
                command_id: f.ids.generate(),
                expected_revision: ProjectRevision::new(99),
                ..delayed.clone()
            },
            expected: f.session.edit_cursor(),
        };
        assert_eq!(
            pollster::block_on(f.session.accept_in_session(&wrong)).status,
            crate::ProjectSessionEditStatus::Conflict
        );
        f.history_move(true);
        assert_eq!(f.value(), 2);
        f.history_move(false);
        assert_eq!(f.value(), 3);
    }
}

#[test]
fn durable_undo_save_keeps_author_value_and_redo_reopens_that_value() {
    let mut f = Fixture::new(true, true);
    f.edit(123);
    assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
    let undo = f.request(ProjectCommand::Undo);
    let result = pollster::block_on(f.session.execute(&undo));
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(f.value(), 123);
    assert!(f.session.state.working_copies[&f.asset].dirty);
    let redo = f.request(ProjectCommand::Redo);
    let result = pollster::block_on(f.session.execute(&redo));
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.diagnostics
    );
    let reopened = pollster::block_on(Session::open(
        f.storage.clone(),
        ProjectAccessMode::ReadOnly,
        SequenceIdGenerator::new(9_900_000),
        HistoryLimits::default(),
    ))
    .unwrap();
    assert_eq!(
        reopened.state.working_copies[&f.asset].bytes.as_slice(),
        b"123"
    );
}

struct MixedAdapter {
    inner: CounterAdapter,
    kind: AssetKind,
    domain: &'static str,
}
impl ProjectDomainAdapter for MixedAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.domain.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == self.kind
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.inner.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        self.inner.apply_action(asset, bytes, revision, request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.inner.working_state_schema()
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        self.inner.open_working_state(asset, bytes)
    }
}

#[test]
fn mixed_blueprint_ui_scene_prefix_keeps_global_undo_and_rejects_durable_interleaving() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(8_600_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(ids.generate(), "Mixed save gate");
        for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let kinds = [
            AssetKind::Blueprint,
            AssetKind::Custom("ui".into()),
            AssetKind::Scene,
        ];
        let domains = ["test.save.blueprint", "test.save.ui", "test.save.scene"];
        let assets: Vec<AssetId> = (0..3).map(|_| ids.generate()).collect();
        for (i, asset) in assets.iter().enumerate() {
            let now = chrono::Utc::now();
            catalog.assets.insert(
                *asset,
                AssetRecord {
                    id: *asset,
                    kind: kinds[i].clone(),
                    path: AssetPath::new(format!("Blueprints/mixed-{i}.bin")).unwrap(),
                    display_name: format!("Mixed {i}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for (i, asset) in assets.iter().enumerate() {
            state.working_copies.insert(
                *asset,
                crate::ProjectWorkingCopy {
                    domain: domains[i].into(),
                    revision: 0,
                    bytes: b"0".to_vec().into(),
                    dirty: false,
                },
            );
        }
        let storage = GateStorage::default();
        let mut session = Session::create(
            storage.clone(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(8_700_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        for i in 0..3 {
            session
                .register_domain_adapter(Arc::new(MixedAdapter {
                    kind: kinds[i].clone(),
                    domain: domains[i],
                    inner: CounterAdapter {
                        typed: i != 1,
                        encodes: Arc::new(AtomicUsize::new(0)),
                        peer: None,
                    },
                }))
                .unwrap();
        }
        fn request(
            session: &Session,
            ids: &mut SequenceIdGenerator,
            principal: &PrincipalContext,
            command: ProjectCommand,
        ) -> ProjectCommandRequest {
            ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Mixed save gate".into(),
                merge_key: None,
                dry_run: false,
                command,
            }
        }
        async fn edit(
            session: &mut Session,
            ids: &mut SequenceIdGenerator,
            principal: &PrincipalContext,
            asset: AssetId,
            value: i64,
        ) {
            let action = SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw()),
                operation: "test.counter.set".parse().unwrap(),
                arguments: BTreeMap::from_iter([(
                    "test.value".parse().unwrap(),
                    cell_semantics::SemanticValue::Integer(value),
                )]),
                expected_revision: Some(session.state.working_copies[&asset].revision),
                dry_run: false,
            };
            let command = request(
                session,
                ids,
                principal,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: action,
                },
            );
            let result = session
                .accept_in_session(&ProjectSessionEditRequest {
                    expected: session.edit_cursor(),
                    command,
                })
                .await;
            assert_eq!(
                result.status,
                crate::ProjectSessionEditStatus::AcceptedInSession,
                "{:?}",
                result.diagnostics
            );
        }
        for asset in &assets {
            edit(&mut session, &mut ids, &principal, *asset, 1).await;
        }
        let cursor = session.edit_cursor();
        let save = request(&session, &mut ids, &principal, ProjectCommand::SaveAll);
        let frozen = session.freeze_session_save(&save, cursor).unwrap().unwrap();
        storage.arm(GateAt::HeadWrite);
        let writer = storage.clone();
        let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&writer)));
        storage.entered();
        edit(&mut session, &mut ids, &principal, assets[1], 2).await;
        let structural = request(
            &session,
            &mut ids,
            &principal,
            ProjectCommand::CreateFolder {
                parent: crate::ProjectEntryRef::Project {
                    id: session.state.catalog.project_id,
                },
                name: "MustNotPublish".into(),
            },
        );
        assert_eq!(
            session.execute(&structural).await.status,
            ProjectCommandStatus::Conflict
        );
        storage.release();
        let result = session.complete_session_save(worker.join().unwrap());
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(session.edit_cursor().seq, 4);
        assert_eq!(session.history_state().undo_len, 5); // Three edits, Save, late UI edit.
        let stored = crate::managed::load(&storage).await.unwrap();
        for asset in &assets {
            assert_eq!(stored.state.working_copies[asset].bytes.as_slice(), b"1");
        }
        assert_eq!(
            session.state.working_copies[&assets[1]].bytes.as_slice(),
            b"2"
        );
        assert!(session.state.working_copies[&assets[1]].dirty);
        let structural = request(
            &session,
            &mut ids,
            &principal,
            ProjectCommand::CreateFolder {
                parent: crate::ProjectEntryRef::Project {
                    id: session.state.catalog.project_id,
                },
                name: "StillNeedsSave".into(),
            },
        );
        assert_eq!(
            session.execute(&structural).await.status,
            ProjectCommandStatus::Conflict
        );
        for command in [ProjectCommand::Undo, ProjectCommand::Undo] {
            let command = request(&session, &mut ids, &principal, command);
            let result = session
                .accept_in_session(&ProjectSessionEditRequest {
                    expected: session.edit_cursor(),
                    command,
                })
                .await;
            assert_eq!(
                result.status,
                crate::ProjectSessionEditStatus::AcceptedInSession,
                "{:?}",
                result.diagnostics
            );
        }
        for asset in &assets {
            assert_eq!(session.state.working_copies[asset].bytes.as_slice(), b"1");
            assert!(
                session.state.working_copies[asset].dirty,
                "UndoSave retains all three accepted bodies dirty"
            );
        }
        for command in [ProjectCommand::Redo, ProjectCommand::Redo] {
            let command = request(&session, &mut ids, &principal, command);
            let result = session
                .accept_in_session(&ProjectSessionEditRequest {
                    expected: session.edit_cursor(),
                    command,
                })
                .await;
            assert_eq!(
                result.status,
                crate::ProjectSessionEditStatus::AcceptedInSession,
                "{:?}",
                result.diagnostics
            );
        }
        assert_eq!(
            session.state.working_copies[&assets[1]].bytes.as_slice(),
            b"2"
        );
        assert!(session.state.working_copies[&assets[1]].dirty);
        assert!(!session.state.working_copies[&assets[0]].dirty);
        assert!(!session.state.working_copies[&assets[2]].dirty);
    });
}

#[test]
fn crossing_frozen_save_undo_recovers_exact_body_catalog_versions_and_both_stacks() {
    for typed in [false, true] {
        let mut f = Fixture::new(typed, true);
        f.edit(1);
        let save = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&save, cursor)
            .unwrap()
            .unwrap();
        f.history_move(true); // This was accepted before the Save checkpoint existed.
        let done = pollster::block_on(frozen.publish(&f.storage));
        let result = f.session.complete_session_save(done);
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert!(
            !f.session.recovery_disabled,
            "a checkpoint crossing must not disable recovery capture"
        );
        assert_eq!(f.value(), 0);
        assert_eq!(f.session.history_state().undo_len, 0);
        assert_eq!(f.session.history_state().redo_len, 2);
        assert_eq!(pollster::block_on(f.session.flush_recovery()).unwrap(), 2);
        let expected_state = f.session.state.clone();
        let expected_cursor = f.session.edit_cursor();
        let (expected_undo, expected_redo) = f.session.history.entries_for_backup();
        let expected_undo = expected_undo
            .iter()
            .map(ProjectChangeSet::recovery_record)
            .collect::<Vec<_>>();
        let expected_redo = expected_redo
            .iter()
            .map(ProjectChangeSet::recovery_record)
            .collect::<Vec<_>>();
        let candidates = pollster::block_on(f.session.recovery_candidates()).unwrap();
        let candidate = candidates
            .iter()
            .find(|c| c.base_matches_current_head)
            .unwrap();
        let mut reopened = pollster::block_on(Session::open(
            f.storage.clone(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(10_000_000),
            HistoryLimits::default(),
        ))
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(CounterAdapter {
                typed,
                encodes: f.encodes.clone(),
                peer: None,
            }))
            .unwrap();
        pollster::block_on(reopened.restore_recovery_segments(&f.principal, &candidate.paths))
            .unwrap();
        assert_eq!(reopened.state, expected_state);
        assert_eq!(reopened.edit_cursor(), expected_cursor);
        assert_eq!(reopened.saved_through_seq(), cursor.seq);
        let (undo, redo) = reopened.history.entries_for_backup();
        assert_eq!(
            undo.iter()
                .map(ProjectChangeSet::recovery_record)
                .collect::<Vec<_>>(),
            expected_undo
        );
        assert_eq!(
            redo.iter()
                .map(ProjectChangeSet::recovery_record)
                .collect::<Vec<_>>(),
            expected_redo
        );
        // First Redo restores the original author edit; second Redo restores Save.
        for command in [ProjectCommand::Redo, ProjectCommand::Redo] {
            let request = ProjectCommandRequest {
                expected_revision: reopened.revision(),
                ..f.request(command)
            };
            let receipt =
                pollster::block_on(reopened.accept_in_session(&ProjectSessionEditRequest {
                    expected: reopened.edit_cursor(),
                    command: request,
                }));
            assert_eq!(
                receipt.status,
                crate::ProjectSessionEditStatus::AcceptedInSession,
                "{:?}",
                receipt.diagnostics
            );
        }
        assert_eq!(
            reopened.state.working_copies[&f.asset].bytes.as_slice(),
            b"1"
        );
        assert!(!reopened.state.working_copies[&f.asset].dirty);
    }
}

#[test]
fn recovery_checkpoint_crossing_rejects_revoked_commit_permission_atomically() {
    let mut f = Fixture::new(true, true);
    f.edit(1);
    assert_eq!(f.save().command.status, ProjectCommandStatus::Applied);
    let mut history = f.session.history.clone();
    let target = history.entries_for_backup().0[0].id;
    let mut candidate = f.session.state.clone();
    candidate
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "project.domain.commit".parse().unwrap(),
            db::project_scope(&candidate.catalog).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let before = candidate.clone();
    let before_history = history
        .entries_for_backup()
        .0
        .iter()
        .map(ProjectChangeSet::recovery_record)
        .collect::<Vec<_>>();
    let result = f.session.apply_recovery_history_move(
        &f.principal,
        &mut history,
        &mut candidate,
        target,
        true,
        |_, _| Ok(()),
    );
    assert!(matches!(
        result,
        Err(crate::session_recovery::RecoveryLogError::Validation)
    ));
    assert_eq!(candidate, before);
    assert_eq!(
        history
            .entries_for_backup()
            .0
            .iter()
            .map(ProjectChangeSet::recovery_record)
            .collect::<Vec<_>>(),
        before_history
    );
    assert_eq!(history.redo_len(), 0);
}
