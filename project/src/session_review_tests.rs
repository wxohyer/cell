use super::*;
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticRef, SemanticValue};
use cell_storage::{
    ByteRange, MemoryStorage, Storage, StorageError, StorageMetadata, StorageMutation, VirtualPath,
};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct StoreInner {
    memory: MemoryStorage,
    writes: AtomicUsize,
    reads: AtomicUsize,
}
#[derive(Clone, Default)]
struct Store(Arc<StoreInner>);
impl Storage for Store {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.0.memory.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        self.0.memory.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        self.0.memory.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        self.0.memory.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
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
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        self.0.memory.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        self.0.memory.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        self.0.memory.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.0.writes.fetch_add(1, Ordering::SeqCst);
        self.0.memory.flush(s)
    }
}
#[derive(Default)]
struct Counts {
    creates: AtomicUsize,
    byte_actions: AtomicUsize,
    typed_actions: AtomicUsize,
    encodes: AtomicUsize,
    after_bound: AtomicUsize,
    transition_bound: AtomicUsize,
}
fn value(request: &SemanticActionRequest) -> i64 {
    match request.arguments.get(&"test.value".parse().unwrap()) {
        Some(SemanticValue::Integer(v)) => *v,
        _ => panic!("missing value"),
    }
}
fn identity(
    asset: AssetId,
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    if request.target != SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw())
        || request.expected_revision != Some(revision)
    {
        Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidTarget,
            "counter identity/revision mismatch",
        ))
    } else {
        Ok(())
    }
}
struct Body {
    value: i64,
    counts: Arc<Counts>,
    upper: usize,
}
impl crate::ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        "review.counter.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.upper
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        identity(asset, revision, request)?;
        self.counts.typed_actions.fetch_add(1, Ordering::SeqCst);
        Ok(Some(crate::ProjectDomainDeltaResult {
            delta: serde_json::json!({"before":self.value,"after":value(request),"before_bound":self.upper,"after_bound":self.counts.after_bound.load(Ordering::SeqCst).max(20)}),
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
        if delta[from].as_i64() != Some(self.value) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "delta old value changed",
            ));
        }
        Ok(Arc::new(Self {
            value: delta[to].as_i64().unwrap(),
            counts: self.counts.clone(),
            upper: self.counts.transition_bound.load(Ordering::SeqCst).max(
                delta[if reverse {
                    "before_bound"
                } else {
                    "after_bound"
                }]
                .as_u64()
                .unwrap() as usize,
            ),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.counts.encodes.fetch_add(1, Ordering::SeqCst);
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
struct Adapter {
    typed: bool,
    counts: Arc<Counts>,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.review.counter".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.counts.creates.fetch_add(1, Ordering::SeqCst);
        Ok(b"0".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .map(|_| ())
            .ok_or_else(|| {
                ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "bad counter")
            })
    }
    fn apply_action(
        &self,
        asset: AssetId,
        _: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        identity(asset, revision, request)?;
        self.counts.byte_actions.fetch_add(1, Ordering::SeqCst);
        Ok(crate::ProjectDomainApplyResult {
            bytes: value(request).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.typed.then_some("review.counter.v1")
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
        Ok(Some(Arc::new(Body {
            value: std::str::from_utf8(bytes).unwrap().parse().unwrap(),
            counts: self.counts.clone(),
            upper: 20,
        })))
    }
}
type Session = ProjectResourceSession<Store, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    store: Store,
    principal: PrincipalContext,
    assets: [AssetId; 2],
    ids: SequenceIdGenerator,
    counts: Arc<Counts>,
    typed: bool,
}
impl Fixture {
    async fn new(typed: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(31_000_000);
        let project = ids.generate();
        let assets = [ids.generate(), ids.generate()];
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Ordinary review");
        for cap in [
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.create",
            "project.resource.rename",
            "project.resource.delete",
            "project.resource.restore",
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
        for (index, asset) in assets.iter().enumerate() {
            catalog.assets.insert(
                *asset,
                AssetRecord {
                    id: *asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!("{index}.bin")).unwrap(),
                    display_name: format!("Counter {index}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for asset in assets {
            state.working_copies.insert(
                asset,
                crate::ProjectWorkingCopy {
                    domain: "test.review.counter".into(),
                    revision: 0,
                    bytes: b"0".to_vec().into(),
                    dirty: false,
                },
            );
        }
        let store = Store::default();
        let counts = Arc::new(Counts::default());
        let mut session = Session::create(
            store.clone(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(32_000_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(Adapter {
                typed,
                counts: counts.clone(),
            }))
            .unwrap();
        Self {
            session,
            store,
            principal,
            assets,
            ids,
            counts,
            typed,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectSessionEditRequest {
        ProjectSessionEditRequest {
            expected: self.session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: self.ids.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "Ordinary review regression".into(),
                merge_key: None,
                dry_run: false,
                command,
            },
        }
    }
    fn action(&mut self, index: usize, v: i64) -> ProjectSessionEditRequest {
        let asset = self.assets[index];
        let action = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: SemanticRef::persistent("test.counter".parse().unwrap(), *asset.as_raw()),
            operation: "test.counter.set".parse().unwrap(),
            arguments: BTreeMap::from([("test.value".parse().unwrap(), SemanticValue::Integer(v))]),
            expected_revision: Some(self.session.state.working_copies[&asset].revision),
            dry_run: false,
        };
        self.request(ProjectCommand::ApplySemanticAction {
            asset,
            request: action,
        })
    }
    async fn edit(&mut self, index: usize, v: i64) {
        let request = self.action(index, v);
        let result = self.session.accept_in_session(&request).await;
        ok(&result);
    }
    async fn history_move(&mut self, undo: bool) {
        let request = self.request(if undo {
            ProjectCommand::Undo
        } else {
            ProjectCommand::Redo
        });
        let result = self.session.accept_in_session(&request).await;
        ok(&result);
    }
    async fn save(&mut self) {
        let request = self.request(ProjectCommand::SaveAll);
        let result = self
            .session
            .save_all_in_session(&request.command, request.expected)
            .await;
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
    }
    fn head(&self) -> Vec<u8> {
        self.store
            .0
            .memory
            .read(
                &VirtualPath::new(
                    StorageScheme::Project,
                    crate::publication::PROJECT_HEAD_PATH,
                )
                .unwrap(),
                &OperationContext::default(),
            )
            .unwrap()
    }
    async fn reopen(&self) -> Session {
        let mut s = Session::open(
            self.store.clone(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(33_000_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        s.register_domain_adapter(Arc::new(Adapter {
            typed: self.typed,
            counts: self.counts.clone(),
        }))
        .unwrap();
        s
    }
}
fn ok(r: &ProjectSessionEditResult) {
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
}
fn records(s: &Session) -> serde_json::Value {
    let (u, r) = s.history.entries_for_backup();
    serde_json::json!({"undo":u.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>(),"redo":r.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>()})
}
#[derive(Debug, PartialEq)]
struct Root {
    state: ProjectResourceState,
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    epoch: u64,
    allocation: u64,
    frontier: cell_id::CellId,
    history: serde_json::Value,
    head: Vec<u8>,
    writes: usize,
}
fn root(f: &Fixture) -> Root {
    Root {
        state: f.session.state.clone(),
        cursor: f.session.edit_cursor(),
        revision: f.session.revision(),
        epoch: f.session.state_epoch,
        allocation: f.session.review_allocation_epoch,
        frontier: f.session.ids.clone().next_raw(),
        history: records(&f.session),
        head: f.head(),
        writes: f.store.0.writes.load(Ordering::SeqCst),
    }
}

#[test]
fn reviewed_catalog_freezes_initial_body_preview_ids_and_preserves_other_dirty_history_recovery() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.edit(1, 9).await;
        let request = f.request(ProjectCommand::CreateAsset {
            parent: crate::ProjectEntryRef::Project {
                id: f.session.state.catalog.project_id,
            },
            name: "new.bin".into(),
            kind: AssetKind::Binary,
        });
        let before = root(&f);
        let creates = f.counts.creates.load(Ordering::SeqCst);
        let plan = f.session.prepare_session_edit(&request).await.unwrap();
        let preview = plan.preview().clone();
        let asset = preview.affected_assets[0];
        assert_eq!(plan.project(), f.session.state.catalog.project_id);
        assert_eq!(plan.expected_edit(), request.expected);
        assert!(!plan.authorization_requirements().is_empty());
        assert_eq!(root(&f), before);
        assert_eq!(f.counts.creates.load(Ordering::SeqCst), creates + 1);
        let result = f.session.apply_prepared_session_edit(plan).await;
        ok(&result);
        assert_eq!(result.changes, preview.changes);
        assert_eq!(result.command_id, preview.command_id);
        assert_eq!(result.history.undo_len, 2);
        assert_eq!(f.head(), before.head);
        assert_eq!(f.counts.creates.load(Ordering::SeqCst), creates + 1);
        assert_eq!(
            f.session.state.working_copies[&asset].bytes.as_slice(),
            b"0"
        );
        assert!(f.session.state.working_copies[&asset].dirty);
        assert_eq!(
            f.session.state.working_copies[&f.assets[1]],
            before.state.working_copies[&f.assets[1]]
        );
        f.session.flush_recovery().await.unwrap();
        let candidates = f.session.recovery_candidates().await.unwrap();
        let c = candidates
            .iter()
            .find(|c| c.base_matches_current_head)
            .unwrap();
        let state = f.session.state.clone();
        let history = records(&f.session);
        let mut reopened = f.reopen().await;
        reopened
            .restore_recovery_segments(&f.principal, &c.paths)
            .await
            .unwrap();
        assert_eq!(reopened.state, state);
        assert_eq!(records(&reopened), history);
        f.session = reopened;
        f.history_move(true).await;
        assert!(!f.session.state.catalog.assets.contains_key(&asset));
        assert!(f.session.state.working_copies[&f.assets[1]].dirty);
        f.history_move(false).await;
        assert!(f.session.state.catalog.assets.contains_key(&asset));
        assert_eq!(
            f.session.state.working_copies[&asset].bytes.as_slice(),
            b"0"
        );
        f.save().await;
        let saved = f.session.state.clone();
        let reopened = f.reopen().await;
        assert_eq!(reopened.state, saved);
        assert!(!reopened.state.working_copies[&f.assets[1]].dirty);
    });
}

#[test]
fn reviewed_typed_and_byte_actions_do_not_rerun_reducers_and_restore_the_same_history() {
    pollster::block_on(async {
        for typed in [false, true] {
            let mut f = Fixture::new(typed).await;
            f.edit(1, 9).await;
            let request = f.action(0, 10);
            let before = root(&f);
            let plan = f.session.prepare_session_edit(&request).await.unwrap();
            let preview = plan.preview().clone();
            assert_eq!(root(&f), before);
            let byte_calls = f.counts.byte_actions.load(Ordering::SeqCst);
            let typed_calls = f.counts.typed_actions.load(Ordering::SeqCst);
            let result = f.session.apply_prepared_session_edit(plan).await;
            ok(&result);
            assert_eq!(result.changes, preview.changes);
            assert_eq!(f.counts.byte_actions.load(Ordering::SeqCst), byte_calls);
            assert_eq!(f.counts.typed_actions.load(Ordering::SeqCst), typed_calls);
            assert_eq!(
                f.session.state.working_copies[&f.assets[0]]
                    .bytes
                    .as_slice(),
                b"10"
            );
            assert_eq!(f.head(), before.head);
            f.session.flush_recovery().await.unwrap();
            let candidates = f.session.recovery_candidates().await.unwrap();
            let c = candidates
                .iter()
                .find(|c| c.base_matches_current_head)
                .unwrap();
            let state = f.session.state.clone();
            let history = records(&f.session);
            let mut reopened = f.reopen().await;
            reopened
                .restore_recovery_segments(&f.principal, &c.paths)
                .await
                .unwrap();
            assert_eq!(reopened.state, state);
            assert_eq!(records(&reopened), history);
            f.session = reopened;
            f.history_move(true).await;
            assert_eq!(
                f.session.state.working_copies[&f.assets[0]]
                    .bytes
                    .as_slice(),
                b"0"
            );
            f.history_move(false).await;
            assert_eq!(
                f.session.state.working_copies[&f.assets[0]]
                    .bytes
                    .as_slice(),
                b"10"
            );
            f.save().await;
            assert_eq!(f.reopen().await.state, f.session.state);
        }
    });
}

#[test]
fn reviewed_stale_cursor_document_adapter_source_permission_session_and_reserved_ids_reject_atomically()
 {
    pollster::block_on(async {
        for reason in [
            "cursor",
            "document",
            "adapter",
            "source",
            "permission",
            "session",
            "ids",
        ] {
            let mut f = Fixture::new(true).await;
            f.edit(1, 9).await;
            let request = f.action(0, 10);
            let plan = f.session.prepare_session_edit(&request).await.unwrap();
            let mut frozen = None;
            match reason {
                "cursor" => f.edit(1, 11).await,
                "document" => {
                    f.session
                        .state
                        .working_copies
                        .get_mut(&f.assets[0])
                        .unwrap()
                        .revision += 1
                }
                "adapter" => f
                    .session
                    .configure_domain_adapter(Arc::new(Adapter {
                        typed: false,
                        counts: f.counts.clone(),
                    }))
                    .unwrap(),
                "source" => {
                    let path = VirtualPath::new(
                        StorageScheme::Project,
                        crate::publication::PROJECT_HEAD_PATH,
                    )
                    .unwrap();
                    let mut head: serde_json::Value = serde_json::from_slice(&f.head()).unwrap();
                    head["generation"] = serde_json::json!(99);
                    f.store
                        .0
                        .memory
                        .write_atomic(
                            &path,
                            &serde_json::to_vec(&head).unwrap(),
                            &OperationContext::default(),
                        )
                        .unwrap();
                }
                "permission" => {
                    f.session
                        .state
                        .catalog
                        .policies
                        .insert(PolicyRule::new(
                            f.ids.generate(),
                            SubjectSelector::Principal(f.principal.principal()),
                            "project.domain.edit".parse().unwrap(),
                            db::project_scope(&f.session.state.catalog).unwrap(),
                            Effect::Deny,
                        ))
                        .unwrap();
                }
                "session" => {
                    let other = Fixture::new(true).await;
                    f.session = other.session;
                    f.store = other.store;
                }
                "ids" => {
                    let save = f.request(ProjectCommand::SaveAll);
                    frozen = Some(
                        f.session
                            .freeze_session_save(&save.command, save.expected)
                            .unwrap()
                            .unwrap(),
                    );
                }
                _ => unreachable!(),
            }
            let before = root(&f);
            let result = f.session.apply_prepared_session_edit(plan).await;
            assert_ne!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{reason}"
            );
            assert!(!result.diagnostics.is_empty());
            assert_eq!(root(&f), before, "{reason}");
            if let Some(frozen) = frozen {
                let completion = frozen.publish(&f.store).await;
                let done = f.session.complete_session_save(completion);
                assert_eq!(
                    done.command.status,
                    ProjectCommandStatus::Applied,
                    "{:?}",
                    done.command.diagnostics
                );
            }
        }
    });
}

#[test]
fn review_prepare_rejects_wrong_document_revision_unsupported_commands_and_budget_without_writes() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        let mut request = f.action(0, 10);
        if let ProjectCommand::ApplySemanticAction { request, .. } = &mut request.command.command {
            request.expected_revision = Some(99);
        }
        let before = root(&f);
        assert!(f.session.prepare_session_edit(&request).await.is_err());
        assert_eq!(root(&f), before);
        for command in [
            ProjectCommand::SaveAll,
            ProjectCommand::Undo,
            ProjectCommand::Redo,
            ProjectCommand::CreateCheckpoint {
                message: "Checkpoint".into(),
            },
            ProjectCommand::ImportResourceGraph {
                destination: crate::ProjectEntryRef::Project {
                    id: f.session.state.catalog.project_id,
                },
            },
        ] {
            let request = f.request(command);
            let error = f
                .session
                .prepare_session_edit(&request)
                .await
                .err()
                .unwrap();
            assert_eq!(error.code, ProjectErrorCode::Unsupported);
            assert_eq!(root(&f), before);
        }
        f.session.history = OperationHistory::new(HistoryLimits::new(100, 1).unwrap());
        let request = f.action(0, 10);
        let before = root(&f);
        let error = f
            .session
            .prepare_session_edit(&request)
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        assert_eq!(root(&f), before);
    });
}

#[test]
fn ordinary_gui_hot_typed_accept_still_has_no_body_encode_or_storage_work() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        f.edit(0, 1).await;
        let reads = f.store.0.reads.load(Ordering::SeqCst);
        let writes = f.store.0.writes.load(Ordering::SeqCst);
        let encodes = f.counts.encodes.load(Ordering::SeqCst);
        f.edit(0, 2).await;
        assert_eq!(f.store.0.reads.load(Ordering::SeqCst), reads);
        assert_eq!(f.store.0.writes.load(Ordering::SeqCst), writes);
        assert_eq!(f.counts.encodes.load(Ordering::SeqCst), encodes);
        assert!(
            !f.session.state.working_copies[&f.assets[0]]
                .bytes
                .is_materialized()
        );
        assert_eq!(f.session.history_state().undo_len, 2);
    });
}

#[test]
fn review_source_before_after_and_late_apply_body_budgets_reject_without_encode_or_staging() {
    pollster::block_on(async {
        for boundary in [
            "before",
            "after",
            "apply-before",
            "apply-after",
            "aggregate",
        ] {
            let mut f = Fixture::new(true).await;
            let huge = MAX_REVIEW_DOCUMENT_BYTES + 1;
            if boundary == "before" {
                f.session
                    .state
                    .working_copies
                    .get_mut(&f.assets[0])
                    .unwrap()
                    .bytes = crate::ProjectDocumentBytes::from_working_state(Arc::new(Body {
                    value: 0,
                    counts: f.counts.clone(),
                    upper: huge,
                }));
            }
            if boundary == "after" {
                f.counts.after_bound.store(huge, Ordering::SeqCst);
            }
            if boundary == "aggregate" {
                for index in 0..9 {
                    let asset = f.ids.generate();
                    let mut record = f.session.state.catalog.assets[&f.assets[0]].clone();
                    record.id = asset;
                    record.path = AssetPath::new(format!("budget-{index}.bin")).unwrap();
                    f.session.state.catalog.assets.insert(asset, record);
                    f.session.state.working_copies.insert(
                        asset,
                        crate::ProjectWorkingCopy {
                            domain: "test.review.counter".into(),
                            revision: 0,
                            dirty: true,
                            bytes: crate::ProjectDocumentBytes::from_working_state(Arc::new(
                                Body {
                                    value: 0,
                                    counts: f.counts.clone(),
                                    upper: MAX_REVIEW_DOCUMENT_BYTES,
                                },
                            )),
                        },
                    );
                }
            }
            let request = f.action(0, 10);
            if boundary.starts_with("apply-") {
                let plan = f.session.prepare_session_edit(&request).await.unwrap();
                if boundary == "apply-before" {
                    f.session
                        .state
                        .working_copies
                        .get_mut(&f.assets[1])
                        .unwrap()
                        .bytes = crate::ProjectDocumentBytes::from_working_state(Arc::new(Body {
                        value: 0,
                        counts: f.counts.clone(),
                        upper: huge,
                    }));
                } else {
                    f.counts.transition_bound.store(huge, Ordering::SeqCst);
                }
                let before = root(&f);
                let encodes = f.counts.encodes.load(Ordering::SeqCst);
                let result = f.session.apply_prepared_session_edit(plan).await;
                assert_eq!(
                    result.status,
                    ProjectSessionEditStatus::Rejected,
                    "{boundary}: {:?}",
                    result.diagnostics
                );
                assert!(
                    result
                        .diagnostics
                        .iter()
                        .any(|d| d.code == ProjectErrorCode::BudgetExceeded)
                );
                assert_eq!(
                    f.counts.encodes.load(Ordering::SeqCst),
                    encodes,
                    "{boundary}"
                );
                assert_eq!(root(&f), before, "{boundary}");
            } else {
                let before = root(&f);
                let encodes = f.counts.encodes.load(Ordering::SeqCst);
                let error = f
                    .session
                    .prepare_session_edit(&request)
                    .await
                    .err()
                    .unwrap();
                assert_eq!(error.code, ProjectErrorCode::BudgetExceeded, "{boundary}");
                assert_eq!(
                    f.counts.encodes.load(Ordering::SeqCst),
                    encodes,
                    "{boundary}"
                );
                assert_eq!(root(&f), before, "{boundary}");
            }
        }
    });
}
