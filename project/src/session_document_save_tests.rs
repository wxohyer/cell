//! Bounded Core document-save regressions, using the formal domain and storage ports.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticRef, SemanticValue};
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
    fail_next_write: AtomicBool,
    fail_after_head: AtomicBool,
    head_writes: AtomicUsize,
    gate_after_retained: AtomicBool,
    fail_removes: AtomicBool,
}

#[derive(Clone, Default)]
struct GateStorage(Arc<Backend>);

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

impl GateStorage {
    fn arm(&self) {
        *self.0.gate.lock().unwrap() = Gate {
            armed: true,
            entered: false,
            released: false,
        };
    }

    fn boundary(&self, p: &VirtualPath) {
        if p.path() != crate::publication::PROJECT_HEAD_PATH
            || self.0.gate_after_retained.load(Ordering::SeqCst)
        {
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
            .wait_timeout_while(gate, Duration::from_secs(10), |g| !g.released)
            .unwrap();
        assert!(
            !timeout.timed_out() && gate.released,
            "Head gate not released"
        );
    }

    fn arm_after_retained(&self) {
        self.arm();
        self.0.gate_after_retained.store(true, Ordering::SeqCst);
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
            "save missed real Head gate"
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
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mut caps = self.0.memory.capabilities(s)?;
        caps.atomic_batch = false;
        Ok(caps)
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
        self.boundary(p);
        if self.0.fail_next_write.swap(false, Ordering::SeqCst) {
            return Err(StorageError::InjectedFailure("document save before write"));
        }
        self.0.memory.write_atomic(p, b, c)?;
        // The gate follows the retained author's logical marker even when the
        // private CAS uses a compressed physical representation.
        let logical = p
            .path()
            .strip_prefix(".cell/publication/objects/")
            .and_then(|name| format!("blob:{name}").parse::<db::BlobId>().ok())
            .and_then(|hash| {
                crate::object_codec::decode(b.to_vec(), hash, crate::object_codec::MAX_OBJECT_BYTES)
                    .ok()
            });
        if self.0.gate_after_retained.load(Ordering::SeqCst)
            && let Ok(value) =
                serde_json::from_slice::<serde_json::Value>(logical.as_deref().unwrap_or(b))
            && value.get("record").is_some()
            && value.get("catalog").is_some()
            && value.get("accepted_ids").is_some()
        {
            self.0.gate_after_retained.store(false, Ordering::SeqCst);
            self.boundary(&path(crate::publication::PROJECT_HEAD_PATH));
        }
        if p.path() == crate::publication::PROJECT_HEAD_PATH {
            self.0.head_writes.fetch_add(1, Ordering::SeqCst);
            if self.0.fail_after_head.swap(false, Ordering::SeqCst) {
                return Err(StorageError::InjectedFailure("document Head reply lost"));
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
        if self.0.fail_removes.load(Ordering::SeqCst) && p.path().ends_with(".rec") {
            return Err(StorageError::InjectedFailure("discard cleanup blocked"));
        }
        self.0.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.0.memory.flush(s)
    }
}

fn action_value(request: &SemanticActionRequest) -> u64 {
    match request.arguments.get(
        &"test.value"
            .parse::<cell_semantics::SemanticName>()
            .unwrap(),
    ) {
        Some(SemanticValue::Integer(value)) => u64::try_from(*value).unwrap(),
        _ => panic!("counter action requires an integer"),
    }
}

struct CounterBody(u64);

impl crate::ProjectDomainWorkingState for CounterBody {
    fn schema(&self) -> &str {
        "document.save.counter.v1"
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
            delta: serde_json::json!({"before": self.0, "after": action_value(request)}),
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
        if delta[from].as_u64() != Some(self.0) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "counter delta precondition",
            ));
        }
        Ok(Arc::new(Self(delta[to].as_u64().unwrap())))
    }
    fn encode(&self) -> Vec<u8> {
        self.0.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

// The same formal Adapter contract as the existing save fixture. Each run has
// one typed document and one byte-backed document, then swaps their save roles.
struct CounterAdapter {
    typed_asset: AssetId,
}

impl ProjectDomainAdapter for CounterAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.document.save.counter".parse().unwrap()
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
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "bad counter")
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
    fn query_snapshot_with_project(
        &self,
        _: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.validate_document(bytes)?;
        let mut snapshot = cell_semantics::SemanticSnapshot::new(self.domain(), revision);
        snapshot.nodes.push(cell_semantics::SemanticNode {
            reference: SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw()),
            kind: "test.counter".parse().unwrap(),
            label: "counter".into(),
            description: None,
            state: Default::default(),
            relations: Vec::new(),
            affordances: Vec::new(),
            origin: None,
            properties: BTreeMap::from([(
                "test.value".parse().unwrap(),
                cell_semantics::SemanticProperty {
                    value: SemanticValue::Integer(
                        std::str::from_utf8(bytes).unwrap().parse().unwrap(),
                    ),
                    mutable: true,
                    sensitive: false,
                },
            )]),
        });
        Ok(snapshot)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some("document.save.counter.v1")
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        if asset != self.typed_asset {
            return Ok(None);
        }
        self.validate_document(bytes)?;
        Ok(Some(Arc::new(CounterBody(
            std::str::from_utf8(bytes).unwrap().parse().unwrap(),
        ))))
    }
}

struct Fixture {
    session: Session,
    storage: GateStorage,
    principal: PrincipalContext,
    selected: AssetId,
    other: AssetId,
    typed: AssetId,
    ids: SequenceIdGenerator,
}

impl Fixture {
    fn new(typed_selected: bool, selected_copy: bool) -> Self {
        Self::new_configured(typed_selected, selected_copy, false)
    }
    fn new_configured(typed_selected: bool, selected_copy: bool, settings: bool) -> Self {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(18_300_000);
            let project = ids.generate();
            let selected = ids.generate();
            let other = ids.generate();
            let typed = if typed_selected { selected } else { other };
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = ResourceCatalog::new(project, "Scoped document save");
            for capability in [
                "asset.view",
                "project.view",
                "project.session.discard",
                "project.domain.edit",
                "project.domain.commit",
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
            if settings {
                for capability in [
                    "project.settings.edit",
                    "project.resource.create",
                    "project.resource.rename",
                    "project.resource.move",
                    "project.resource.delete",
                    "project.resource.restore",
                    "project.resource.set_entrypoint",
                    "project.resource.import",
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
                catalog.project_metadata = Some(
                    db::ProjectManifest::new(project, "Scoped document save")
                        .settings()
                        .metadata(),
                );
            }
            let now = chrono::Utc::now();
            for (asset, name) in [(selected, "selected"), (other, "other")] {
                catalog.assets.insert(
                    asset,
                    AssetRecord {
                        id: asset,
                        kind: AssetKind::Binary,
                        path: AssetPath::new(format!("Blueprints/{name}.bin")).unwrap(),
                        display_name: name.into(),
                        tags: Default::default(),
                        current_revision: None,
                        created_at: now,
                        updated_at: now,
                    },
                );
            }
            if settings {
                let id = ids.generate();
                catalog.assets.insert(
                    id,
                    AssetRecord {
                        id,
                        kind: AssetKind::Binary,
                        path: AssetPath::new("Blueprints/settings-retire.bin").unwrap(),
                        display_name: "settings-retire.bin".into(),
                        tags: Default::default(),
                        current_revision: None,
                        created_at: now,
                        updated_at: now,
                    },
                );
            }
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            for asset in [selected, other] {
                if asset == selected && !selected_copy {
                    continue;
                }
                state.working_copies.insert(
                    asset,
                    crate::ProjectWorkingCopy {
                        domain: "test.document.save.counter".into(),
                        revision: 0,
                        bytes: b"0".to_vec().into(),
                        dirty: true,
                    },
                );
            }
            let storage = GateStorage::default();
            if settings {
                let manifest = db::ProjectManifest::new(project, "Scoped document save");
                storage
                    .write_atomic(
                        &path("project.json"),
                        &crate::publication::readable_json_bytes(&manifest).unwrap(),
                        &Default::default(),
                    )
                    .unwrap();
            }
            let adapter = Arc::new(CounterAdapter { typed_asset: typed });
            let mut session = Session::create(
                storage.clone(),
                state,
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(18_400_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            session.register_domain_adapter(adapter.clone()).unwrap();
            let baseline = ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Establish saved document baseline".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::SaveAll,
            };
            let result = session.execute(&baseline).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                result.diagnostics
            );
            let mut session = Session::open(
                storage.clone(),
                ProjectAccessMode::Writable,
                session.ids.clone(),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            session.register_domain_adapter(adapter).unwrap();
            Self {
                session,
                storage,
                principal,
                selected,
                other,
                typed,
                ids,
            }
        })
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Document save regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    fn accept(&mut self, command: ProjectCommand) {
        let command = self.request(command);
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

    fn edit(&mut self, asset: AssetId, value: i64) {
        let request = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw()),
            operation: "test.counter.set".parse().unwrap(),
            arguments: BTreeMap::from_iter([(
                "test.value".parse().unwrap(),
                SemanticValue::Integer(value),
            )]),
            expected_revision: Some(
                self.session
                    .state
                    .working_copies
                    .get(&asset)
                    .map_or(0, |c| c.revision),
            ),
            dry_run: false,
        };
        self.accept(ProjectCommand::ApplySemanticAction { asset, request });
    }

    fn save_document(&mut self) -> ProjectSessionSaveResult {
        let request = self.request(ProjectCommand::CommitWorkingCopy {
            asset: self.selected,
            message: "Save selected counter".into(),
        });
        let cursor = self.session.edit_cursor();
        pollster::block_on(self.session.save_document_in_session(&request, cursor))
    }

    fn reopen(&self, mode: ProjectAccessMode) -> Session {
        let mut session = pollster::block_on(Session::open(
            self.storage.clone(),
            mode,
            SequenceIdGenerator::new(18_900_000),
            HistoryLimits::default(),
        ))
        .unwrap();
        session
            .register_domain_adapter(Arc::new(CounterAdapter {
                typed_asset: self.typed,
            }))
            .unwrap();
        session
    }
}

fn body(session: &Session, asset: AssetId, bytes: &[u8], dirty: bool) {
    let copy = &session.state.working_copies[&asset];
    assert_eq!(copy.bytes.as_slice(), bytes);
    assert_eq!(copy.dirty, dirty, "wrong clean marker for {asset:?}");
}

fn history_records(session: &Session) -> serde_json::Value {
    let (undo, redo) = session.history.entries_for_backup();
    serde_json::json!({
        "undo": undo.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>(),
        "redo": redo.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>()
    })
}

fn applied(result: &ProjectSessionSaveResult) {
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
}

#[test]
fn selected_document_save_preserves_other_root_and_versions_through_undo_redo_and_reopen() {
    for typed_selected in [false, true] {
        let mut f = Fixture::new(typed_selected, true);
        let selected_before = f.session.state.catalog.assets[&f.selected].current_revision;
        let other_before = f.session.state.catalog.assets[&f.other].current_revision;
        assert!(selected_before.is_some() && other_before.is_some());
        f.edit(f.selected, 10);
        f.edit(f.other, 20);
        let other_copy = f.session.state.working_copies[&f.other].clone();
        let cursor = f.session.edit_cursor();
        let revision = f.session.revision();
        let result = f.save_document();
        applied(&result);
        assert_eq!(result.saved_through, cursor);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.revision(), revision.next().unwrap());
        let selected_saved = f.session.state.catalog.assets[&f.selected].current_revision;
        assert!(selected_saved.is_some());
        assert_ne!(selected_saved, selected_before);
        assert_eq!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );
        assert_eq!(f.session.state.working_copies[&f.other], other_copy);
        body(&f.session, f.selected, b"10", false);
        body(&f.session, f.other, b"20", true);
        assert_eq!(f.session.history_state().undo_len, 3);
        assert_eq!(f.reopen(ProjectAccessMode::ReadOnly).state, f.session.state);

        f.accept(ProjectCommand::Undo);
        body(&f.session, f.selected, b"10", true);
        assert_eq!(
            f.session.state.catalog.assets[&f.selected].current_revision,
            selected_before
        );
        assert_eq!(f.session.state.working_copies[&f.other], other_copy);
        f.accept(ProjectCommand::Redo);
        body(&f.session, f.selected, b"10", false);
        assert_eq!(
            f.session.state.catalog.assets[&f.selected].current_revision,
            selected_saved
        );
        assert_eq!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );
        assert_eq!(f.session.state.working_copies[&f.other], other_copy);

        let save_all = f.request(ProjectCommand::SaveAll);
        let cursor = f.session.edit_cursor();
        let frozen = f
            .session
            .freeze_session_save(&save_all, cursor)
            .unwrap()
            .unwrap();
        let completed = pollster::block_on(frozen.publish(&f.storage));
        let result = f.session.complete_session_save(completed);
        applied(&result);
        assert_eq!(result.saved_through, cursor);
        body(&f.session, f.selected, b"10", false);
        body(&f.session, f.other, b"20", false);
        assert_eq!(
            f.session.state.catalog.assets[&f.selected].current_revision,
            selected_saved
        );
        assert_ne!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );
        assert_eq!(f.reopen(ProjectAccessMode::ReadOnly).state, f.session.state);
    }
}

#[test]
fn real_head_gate_retains_both_document_suffixes_and_recovery_history() {
    for typed_selected in [false, true] {
        let mut f = Fixture::new(typed_selected, true);
        let selected_before = f.session.state.catalog.assets[&f.selected].current_revision;
        let other_before = f.session.state.catalog.assets[&f.other].current_revision;
        f.edit(f.selected, 10);
        f.edit(f.other, 20);
        assert_eq!(pollster::block_on(f.session.flush_recovery()).unwrap(), 2);
        let request = f.request(ProjectCommand::CommitWorkingCopy {
            asset: f.selected,
            message: "Freeze selected counter".into(),
        });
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
        f.edit(f.selected, 11);
        f.edit(f.other, 21);
        assert!(
            !f.session.state.working_copies[&f.typed]
                .bytes
                .is_materialized()
        );
        let frontier = f.session.ids.clone().next_raw();
        f.storage.release();
        let result = f.session.complete_session_save(worker.join().unwrap());
        applied(&result);
        assert_eq!(result.saved_through, cursor);
        assert_eq!(f.session.edit_cursor().seq, 4);
        assert_eq!(f.session.history_state().undo_len, 5);
        assert_eq!(f.session.history_state().redo_len, 0);
        assert_eq!(f.session.ids.clone().next_raw(), frontier);
        assert!(
            !f.session.state.working_copies[&f.typed]
                .bytes
                .is_materialized()
        );
        let selected_saved = f.session.state.catalog.assets[&f.selected].current_revision;
        assert_ne!(selected_saved, selected_before);
        assert_eq!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );
        body(&f.session, f.selected, b"11", true);
        body(&f.session, f.other, b"21", true);
        let published = f.reopen(ProjectAccessMode::ReadOnly);
        body(&published, f.selected, b"10", false);
        body(&published, f.other, b"20", true);
        assert_eq!(
            published.state.catalog.assets[&f.selected].current_revision,
            selected_saved
        );
        assert_eq!(
            published.state.catalog.assets[&f.other].current_revision,
            other_before
        );

        f.accept(ProjectCommand::Undo);
        body(&f.session, f.selected, b"11", true);
        body(&f.session, f.other, b"20", true);
        f.accept(ProjectCommand::Undo);
        body(&f.session, f.selected, b"10", false);
        body(&f.session, f.other, b"20", true);
        f.accept(ProjectCommand::Undo);
        body(&f.session, f.selected, b"10", true);
        body(&f.session, f.other, b"20", true);
        assert_eq!(
            f.session.state.catalog.assets[&f.selected].current_revision,
            selected_before
        );
        assert_eq!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );
        f.accept(ProjectCommand::Redo);
        body(&f.session, f.selected, b"10", false);
        f.accept(ProjectCommand::Redo);
        body(&f.session, f.selected, b"11", true);
        f.accept(ProjectCommand::Redo);
        body(&f.session, f.other, b"21", true);
        assert_eq!(f.session.history_state().undo_len, 5);
        assert_eq!(f.session.history_state().redo_len, 0);
        assert_eq!(
            f.session.state.catalog.assets[&f.selected].current_revision,
            selected_saved
        );
        assert_eq!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );

        assert!(!f.session.recovery_disabled);
        assert_eq!(pollster::block_on(f.session.flush_recovery()).unwrap(), 10);
        let candidates = pollster::block_on(f.session.recovery_candidates()).unwrap();
        let candidate = candidates
            .iter()
            .find(|c| c.base_matches_current_head)
            .unwrap();
        assert_eq!(candidate.first_seq, 3);
        assert_eq!(candidate.last_seq, 10);
        let state = f.session.state.clone();
        let history = history_records(&f.session);
        let live_cursor = f.session.edit_cursor();
        let mut reopened = f.reopen(ProjectAccessMode::Writable);
        pollster::block_on(reopened.restore_recovery_segments(&f.principal, &candidate.paths))
            .unwrap();
        assert_eq!(reopened.state, state);
        assert_eq!(reopened.edit_cursor(), live_cursor);
        assert_eq!(reopened.saved_through_seq(), cursor.seq);
        assert_eq!(history_records(&reopened), history);
        f.session = reopened;
        let request = f.request(ProjectCommand::SaveAll);
        let result = pollster::block_on(f.session.save_all_in_session(&request, live_cursor));
        applied(&result);
        assert_eq!(result.saved_through, live_cursor);
        body(&f.session, f.selected, b"11", false);
        body(&f.session, f.other, b"21", false);
        assert_ne!(
            f.session.state.catalog.assets[&f.selected].current_revision,
            selected_saved
        );
        assert_ne!(
            f.session.state.catalog.assets[&f.other].current_revision,
            other_before
        );
        assert_eq!(f.reopen(ProjectAccessMode::ReadOnly).state, f.session.state);
    }
}

#[test]
fn clean_or_unopened_selected_document_is_noop_without_advancing_prefix_or_clearing_other() {
    for typed_selected in [false, true] {
        for selected_copy in [false, true] {
            let mut f = Fixture::new(typed_selected, selected_copy);
            f.edit(f.other, 20);
            if selected_copy {
                f.edit(f.selected, 10);
                applied(&f.save_document());
                f.edit(f.other, 21);
            }
            let state = f.session.state.clone();
            let history = history_records(&f.session);
            let cursor = f.session.edit_cursor();
            let saved = f.session.saved_through_seq();
            assert!(saved < cursor.seq);
            let revision = f.session.revision();
            let frontier = f.session.ids.clone().next_raw();
            let head = f.storage.head();
            let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
            let result = f.save_document();
            assert_eq!(
                result.command.status,
                ProjectCommandStatus::Validated,
                "{:?}",
                result.command.diagnostics
            );
            assert_eq!(result.saved_through.session, cursor.session);
            assert_eq!(result.saved_through.seq, saved);
            assert_eq!(f.session.saved_through_seq(), saved);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.revision(), revision);
            assert_eq!(f.session.state, state);
            assert_eq!(history_records(&f.session), history);
            assert_eq!(f.session.ids.clone().next_raw(), frontier);
            assert_eq!(f.storage.head(), head);
            assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
            assert!(!f.session.session_save_in_progress());
            body(
                &f.session,
                f.other,
                if selected_copy { b"21" } else { b"20" },
                true,
            );
            assert_eq!(
                f.session.state.working_copies.contains_key(&f.selected),
                selected_copy
            );
        }
    }
}

#[test]
fn stale_readonly_and_failed_document_save_retain_roots_and_reconcile_lost_head_reply() {
    for typed_selected in [false, true] {
        for lost_reply in [false, true] {
            let mut f = Fixture::new(typed_selected, true);
            let other_before = f.session.state.catalog.assets[&f.other].current_revision;
            f.edit(f.selected, 10);
            f.edit(f.other, 20);
            let state = f.session.state.clone();
            let history = history_records(&f.session);
            let cursor = f.session.edit_cursor();
            let head = f.storage.head();
            let frontier = f.session.ids.clone().next_raw();
            let request = f.request(ProjectCommand::CommitWorkingCopy {
                asset: f.selected,
                message: "Save with failure injection".into(),
            });
            let stale = ProjectEditCursor {
                seq: cursor.seq - 1,
                ..cursor
            };
            let result = pollster::block_on(f.session.save_document_in_session(&request, stale));
            assert_eq!(result.command.status, ProjectCommandStatus::Conflict);
            assert!(
                result
                    .command
                    .diagnostics
                    .iter()
                    .any(|d| d.code == ProjectErrorCode::RevisionConflict)
            );
            let mut stale_published = request.clone();
            stale_published.expected_revision = ProjectRevision::INITIAL;
            let result =
                pollster::block_on(f.session.save_document_in_session(&stale_published, cursor));
            assert_eq!(result.command.status, ProjectCommandStatus::Conflict);
            assert!(
                result
                    .command
                    .diagnostics
                    .iter()
                    .any(|d| d.code == ProjectErrorCode::RevisionConflict)
            );
            assert_eq!(f.session.state, state);
            assert_eq!(history_records(&f.session), history);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.ids.clone().next_raw(), frontier);
            assert_eq!(f.storage.head(), head);

            let frozen = f
                .session
                .freeze_session_save(&request, cursor)
                .unwrap()
                .unwrap();
            f.edit(f.selected, 11);
            f.edit(f.other, 21);
            let live_state = f.session.state.clone();
            let live_history = history_records(&f.session);
            let live_cursor = f.session.edit_cursor();
            let live_frontier = f.session.ids.clone().next_raw();
            if lost_reply {
                f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
            } else {
                f.storage.0.fail_next_write.store(true, Ordering::SeqCst);
            }
            let completed = pollster::block_on(frozen.publish(&f.storage));
            let result = f.session.complete_session_save(completed);
            assert_ne!(result.command.status, ProjectCommandStatus::Applied);
            assert_ne!(result.command.status, ProjectCommandStatus::Validated);
            assert!(!result.command.diagnostics.is_empty());
            assert_eq!(f.session.state, live_state);
            assert_eq!(history_records(&f.session), live_history);
            assert_eq!(f.session.edit_cursor(), live_cursor);
            assert_eq!(f.session.ids.clone().next_raw(), live_frontier);
            assert_eq!(f.session.revision(), request.expected_revision);
            assert_eq!(f.session.saved_through_seq(), 0);
            assert_eq!(f.session.recovery_required(), lost_reply);
            assert_eq!(
                f.session.state.catalog.assets[&f.other].current_revision,
                other_before
            );
            body(&f.session, f.selected, b"11", true);
            body(&f.session, f.other, b"21", true);
            if lost_reply {
                assert_ne!(f.storage.head(), head);
                let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
                let frozen = f
                    .session
                    .freeze_session_save(&request, cursor)
                    .unwrap()
                    .unwrap();
                let completed = pollster::block_on(frozen.publish(&f.storage));
                let result = f.session.complete_session_save(completed);
                applied(&result);
                assert_eq!(result.saved_through, cursor);
                assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
                assert_eq!(f.session.ids.clone().next_raw(), live_frontier);
                body(&f.session, f.selected, b"11", true);
                body(&f.session, f.other, b"21", true);
            } else {
                assert_eq!(f.storage.head(), head);
                let result = f.save_document();
                applied(&result);
                assert_eq!(result.saved_through, live_cursor);
                body(&f.session, f.selected, b"11", false);
                body(&f.session, f.other, b"21", true);
            }
            assert!(!f.session.recovery_required());
            assert_eq!(
                f.session.state.catalog.assets[&f.other].current_revision,
                other_before
            );
            let mut readonly = f.reopen(ProjectAccessMode::ReadOnly);
            let readonly_state = readonly.state.clone();
            let readonly_cursor = readonly.edit_cursor();
            let readonly_history = history_records(&readonly);
            let readonly_head = f.storage.head();
            let readonly_frontier = readonly.ids.clone().next_raw();
            let mut request = f.request(ProjectCommand::CommitWorkingCopy {
                asset: f.other,
                message: "Read-only selected save".into(),
            });
            request.expected_revision = readonly.revision();
            let result =
                pollster::block_on(readonly.save_document_in_session(&request, readonly_cursor));
            assert!(
                result
                    .command
                    .diagnostics
                    .iter()
                    .any(|d| d.code == ProjectErrorCode::PermissionDenied)
            );
            assert_ne!(result.command.status, ProjectCommandStatus::Applied);
            assert_eq!(readonly.state, readonly_state);
            assert_eq!(readonly.edit_cursor(), readonly_cursor);
            assert_eq!(history_records(&readonly), readonly_history);
            assert_eq!(readonly.ids.clone().next_raw(), readonly_frontier);
            assert_eq!(f.storage.head(), readonly_head);
            body(
                &readonly,
                f.other,
                if lost_reply { b"20" } else { b"21" },
                true,
            );
            assert_eq!(
                readonly.state.catalog.assets[&f.other].current_revision,
                other_before
            );
        }
    }
}

#[path = "session_settings_save_tests.rs"]
mod settings_scope_tests;

#[path = "session_lifecycle_tests.rs"]
mod lifecycle_tests;
