//! Fully-published is a read-only author-state predicate, never a save or a byte scan.
use crate::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticRef, SemanticValue};
use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageCapabilities, StorageError,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, ChangeSetId, HistoryLimits};
use std::collections::BTreeMap;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

type Session = ProjectResourceSession<ProbeStorage, SequenceIdGenerator>;

#[derive(Default)]
struct Gate {
    armed: bool,
    entered: bool,
    released: bool,
}

#[derive(Default)]
struct Backend {
    memory: MemoryStorage,
    gate: Mutex<Gate>,
    changed: Condvar,
    operations: AtomicUsize,
    fail_after_head: AtomicBool,
}

#[derive(Clone, Default)]
struct ProbeStorage(Arc<Backend>);

impl ProbeStorage {
    fn hit(&self) {
        self.0.operations.fetch_add(1, Ordering::SeqCst);
    }

    fn arm(&self) {
        *self.0.gate.lock().unwrap() = Gate {
            armed: true,
            entered: false,
            released: false,
        };
    }

    fn boundary(&self, path: &VirtualPath) {
        if path.path() != crate::publication::PROJECT_HEAD_PATH {
            return;
        }
        let mut gate = self.0.gate.lock().unwrap();
        if !gate.armed {
            return;
        }
        gate.armed = false;
        gate.entered = true;
        self.0.changed.notify_all();
        let (gate, timeout) = self
            .0
            .changed
            .wait_timeout_while(gate, Duration::from_secs(10), |gate| !gate.released)
            .unwrap();
        assert!(
            !timeout.timed_out() && gate.released,
            "publication gate not released"
        );
    }

    fn entered(&self) {
        let (gate, timeout) = self
            .0
            .changed
            .wait_timeout_while(
                self.0.gate.lock().unwrap(),
                Duration::from_secs(10),
                |gate| !gate.entered,
            )
            .unwrap();
        assert!(
            !timeout.timed_out() && gate.entered,
            "save did not reach actual Head write"
        );
    }

    fn release(&self) {
        self.0.gate.lock().unwrap().released = true;
        self.0.changed.notify_all();
    }
}

impl Storage for ProbeStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.hit();
        let mut caps = self.0.memory.capabilities(scheme)?;
        caps.atomic_batch = false;
        Ok(caps)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.hit();
        self.0.memory.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.hit();
        self.0.memory.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.hit();
        self.boundary(p);
        self.0.memory.write_atomic(p, b, c)?;
        if p.path() == crate::publication::PROJECT_HEAD_PATH
            && self.0.fail_after_head.swap(false, Ordering::SeqCst)
        {
            return Err(StorageError::InjectedFailure(
                "publication state Head reply lost",
            ));
        }
        Ok(())
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.hit();
        self.0.memory.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.hit();
        self.0.memory.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.hit();
        self.0.memory.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.hit();
        self.0.memory.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.hit();
        self.0.memory.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.hit();
        self.0.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.hit();
        self.0.memory.flush(s)
    }
}

struct CounterBody {
    value: i64,
    encodes: Arc<AtomicUsize>,
}

fn action_value(request: &SemanticActionRequest) -> i64 {
    match request.arguments.get(
        &"test.value"
            .parse::<cell_semantics::SemanticName>()
            .unwrap(),
    ) {
        Some(SemanticValue::Integer(value)) => *value,
        _ => panic!("counter action requires an integer"),
    }
}

impl ProjectDomainWorkingState for CounterBody {
    fn schema(&self) -> &str {
        "publication.counter.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        20
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.target
            != SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw())
            || request.expected_revision != Some(revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "counter identity/revision mismatch",
            ));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"before": self.value, "after": action_value(request)}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let (from, to) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        if delta[from].as_i64() != Some(self.value) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "counter precondition",
            ));
        }
        Ok(Arc::new(Self {
            value: delta[to].as_i64().unwrap(),
            encodes: self.encodes.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.encodes.fetch_add(1, Ordering::SeqCst);
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
}

struct CounterAdapter(Arc<AtomicUsize>);

impl ProjectDomainAdapter for CounterAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.publication.counter".parse().unwrap()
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
            .and_then(|text| text.parse::<i64>().ok())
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
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Ok(ProjectDomainApplyResult {
            bytes: action_value(request).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some("publication.counter.v1")
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(Some(Arc::new(CounterBody {
            value: std::str::from_utf8(bytes).unwrap().parse().unwrap(),
            encodes: self.0.clone(),
        })))
    }
}

struct Fixture {
    session: Session,
    storage: ProbeStorage,
    principal: PrincipalContext,
    assets: [AssetId; 2],
    commands: SequenceIdGenerator,
    encodes: Arc<AtomicUsize>,
}

impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(22_300_000);
        let project = ids.generate();
        let assets = [ids.generate(), ids.generate()];
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Publication state query");
        for capability in [
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.rename",
        ] {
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
        for (index, asset) in assets.iter().enumerate() {
            catalog.assets.insert(
                *asset,
                AssetRecord {
                    id: *asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!("counter-{index}.bin")).unwrap(),
                    display_name: format!("Counter {index}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let mut state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        for asset in assets {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "test.publication.counter".into(),
                    revision: 0,
                    bytes: b"0".to_vec().into(),
                    dirty: false,
                },
            );
        }
        let storage = ProbeStorage::default();
        let encodes = Arc::new(AtomicUsize::new(0));
        let mut session = Session::create(
            storage.clone(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(22_400_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(CounterAdapter(encodes.clone())))
            .unwrap();
        Self {
            session,
            storage,
            principal,
            assets,
            commands: ids,
            encodes,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.commands.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Publication query regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn accept(&mut self, command: ProjectCommand) {
        let command = self.request(command);
        let result = self
            .session
            .accept_in_session(&ProjectSessionEditRequest {
                expected: self.session.edit_cursor(),
                command,
            })
            .await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
    }

    async fn edit(&mut self, index: usize, value: i64) {
        let asset = self.assets[index];
        let request = SemanticActionRequest {
            request_id: self.commands.generate(),
            target: SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw()),
            operation: "test.counter.set".parse().unwrap(),
            arguments: BTreeMap::from([(
                "test.value".parse().unwrap(),
                SemanticValue::Integer(value),
            )]),
            expected_revision: Some(self.session.state.working_copies[&asset].revision),
            dry_run: false,
        };
        self.accept(ProjectCommand::ApplySemanticAction { asset, request })
            .await;
    }

    async fn save_all(&mut self) {
        let request = self.request(ProjectCommand::SaveAll);
        let cursor = self.session.edit_cursor();
        let result = self.session.save_all_in_session(&request, cursor).await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
    }
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    state: ProjectResourceState,
    published: Option<ProjectResourceState>,
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    epoch: u64,
    history: ProjectHistoryState,
    undo: Vec<ChangeSetId>,
    redo: Vec<ChangeSetId>,
    frontier: cell_id::CellId,
    saved: u64,
    synced: u64,
    recovery_required: bool,
    recovery_disabled: bool,
    in_progress: bool,
    reconciliation: bool,
    materialized: BTreeMap<AssetId, bool>,
    encodes: usize,
    storage_operations: usize,
}

fn snapshot(f: &Fixture) -> Snapshot {
    let (undo, redo) = f.session.history.entries_for_backup();
    Snapshot {
        state: f.session.state.clone(),
        published: f.session.published_state.clone(),
        cursor: f.session.edit_cursor(),
        revision: f.session.revision(),
        epoch: f.session.state_epoch,
        history: f.session.history_state(),
        undo: undo.iter().map(|step| step.id).collect(),
        redo: redo.iter().map(|step| step.id).collect(),
        frontier: f.session.ids.clone().next_raw(),
        saved: f.session.saved_through_seq(),
        synced: f.session.recovery_synced_seq(),
        recovery_required: f.session.recovery_required(),
        recovery_disabled: f.session.recovery_disabled,
        in_progress: f.session.session_save_in_progress(),
        reconciliation: f.session.session_save_needs_reconciliation(),
        materialized: f
            .session
            .state
            .working_copies
            .iter()
            .map(|(asset, copy)| (*asset, copy.bytes.is_materialized()))
            .collect(),
        encodes: f.encodes.load(Ordering::SeqCst),
        storage_operations: f.storage.0.operations.load(Ordering::SeqCst),
    }
}

fn query(
    f: &Fixture,
    project: db::ProjectId,
    cursor: ProjectEditCursor,
) -> Result<bool, ProjectSessionPortError> {
    let before = snapshot(f);
    let result = f.session.session_is_fully_published(project, cursor);
    let after = snapshot(f);
    // Measure query work before any deep test comparison can materialize a body.
    assert_eq!(
        after.storage_operations, before.storage_operations,
        "query performed storage I/O"
    );
    assert_eq!(after.encodes, before.encodes, "query encoded author bytes");
    assert_eq!(
        after.materialized, before.materialized,
        "query materialized author bytes"
    );
    assert_eq!(
        after, before,
        "query changed author state, cursor, history, IDs or epoch"
    );
    result
}

fn published(f: &Fixture, expected: bool) {
    assert_eq!(
        query(
            f,
            f.session.state.catalog.project_id,
            f.session.edit_cursor()
        )
        .unwrap(),
        expected
    );
}

#[test]
fn initial_clean_and_metadata_only_query_is_read_only_and_clean_document_noop_does_not_publish_metadata()
 {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        published(&f, true);
        published(&f, true);
        f.accept(ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: f.assets[0] },
            name: "renamed.bin".into(),
        })
        .await;
        assert!(
            f.session
                .state
                .working_copies
                .values()
                .all(|copy| !copy.dirty)
        );
        assert_eq!(f.session.edit_cursor().seq, 1);
        assert_eq!(f.session.saved_through_seq(), 0);
        published(&f, false);
        let request = f.request(ProjectCommand::CommitWorkingCopy {
            asset: f.assets[0],
            message: "Clean selected document".into(),
        });
        let result = f
            .session
            .save_document_in_session(&request, f.session.edit_cursor())
            .await;
        assert_eq!(result.command.status, ProjectCommandStatus::Validated);
        assert_eq!(result.saved_through.seq, 0);
        published(&f, false);
        f.save_all().await;
        assert_eq!(f.session.history_state().undo_len, 1);
        published(&f, true);
    });
}

#[test]
fn document_save_published_prefix_is_not_fully_published_until_other_dirty_document_is_saved() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(0, 10).await;
        f.edit(1, 20).await;
        assert!(
            f.session
                .state
                .working_copies
                .values()
                .all(|copy| !copy.bytes.is_materialized())
        );
        published(&f, false);
        let cursor = f.session.edit_cursor();
        let request = f.request(ProjectCommand::CommitWorkingCopy {
            asset: f.assets[0],
            message: "Save one document".into(),
        });
        let result = f.session.save_document_in_session(&request, cursor).await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(f.session.saved_through_seq(), f.session.edit_cursor().seq);
        assert!(!f.session.state.working_copies[&f.assets[0]].dirty);
        assert!(f.session.state.working_copies[&f.assets[1]].dirty);
        assert_eq!(
            f.session.state.catalog.assets[&f.assets[1]].current_revision,
            None
        );
        published(&f, false);
        f.save_all().await;
        assert!(
            f.session
                .state
                .working_copies
                .values()
                .all(|copy| !copy.dirty)
        );
        published(&f, true);
    });
}

#[test]
fn actual_head_flight_tail_and_unknown_outcome_are_not_fully_published_before_reconciliation() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(0, 10).await;
        f.edit(1, 20).await;
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&request, cursor)
            .unwrap()
            .unwrap();
        f.storage.arm();
        let writer = f.storage.clone();
        let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&writer)));
        f.storage.entered();
        assert!(f.session.session_save_in_progress());
        published(&f, false);
        f.edit(0, 11).await;
        assert!(
            !f.session.state.working_copies[&f.assets[0]]
                .bytes
                .is_materialized()
        );
        published(&f, false);
        f.storage.release();
        let result = f.session.complete_session_save(worker.join().unwrap());
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(f.session.edit_cursor().seq, cursor.seq + 1);
        assert!(f.session.state.working_copies[&f.assets[0]].dirty);
        published(&f, false);
        f.save_all().await;
        published(&f, true);

        f.edit(1, 21).await;
        let request = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&request, cursor)
            .unwrap()
            .unwrap();
        f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
        let completion = frozen.publish(&f.storage).await;
        let failed = f.session.complete_session_save(completion);
        assert_ne!(failed.command.status, ProjectCommandStatus::Applied);
        assert_ne!(failed.command.status, ProjectCommandStatus::Validated);
        assert!(f.session.recovery_required());
        assert!(f.session.session_save_needs_reconciliation());
        published(&f, false);
        let frozen = f
            .session
            .freeze_session_save(&request, cursor)
            .unwrap()
            .unwrap();
        let completion = frozen.publish(&f.storage).await;
        let reconciled = f.session.complete_session_save(completion);
        assert_eq!(
            reconciled.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            reconciled.command.diagnostics
        );
        assert_eq!(reconciled.saved_through, cursor);
        assert!(!f.session.recovery_required());
        assert!(!f.session.session_save_needs_reconciliation());
        published(&f, true);
    });
}

#[test]
fn foreign_project_session_and_stale_cursor_queries_reject_without_side_effects() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let project = f.session.state.catalog.project_id;
        let original = f.session.edit_cursor();
        let foreign_project = f.commands.generate();
        assert!(query(&f, foreign_project, original).is_err());
        let foreign_cursor = ProjectEditCursor {
            session: f.commands.generate(),
            seq: original.seq,
        };
        assert!(query(&f, project, foreign_cursor).is_err());
        f.edit(0, 10).await;
        assert!(query(&f, project, original).is_err());
        let future = ProjectEditCursor {
            seq: f.session.edit_cursor().seq + 1,
            ..f.session.edit_cursor()
        };
        assert!(query(&f, project, future).is_err());
        published(&f, false);
        f.save_all().await;
        published(&f, true);
        f.session = Session::open(
            f.storage.clone(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(22_900_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(CounterAdapter(f.encodes.clone())))
            .unwrap();
        published(&f, true);
        assert!(query(&f, project, original).is_err());
    });
}
