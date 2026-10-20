//! Opt-in proof, not empty-Diff inference; both accepted and reviewed Session paths.
use super::*;
use crate::{
    ProjectDomainApplyResult, ProjectDomainAssetReference, ProjectDomainDescriptors,
    ProjectDomainRelationCheck,
};
use cell_id::IdGenerator;

#[derive(Default)]
struct NoopChecks {
    hooks: AtomicUsize,
    prepares: AtomicUsize,
    transitions: AtomicUsize,
    reject: AtomicBool,
    references: Vec<crate::ProjectDomainAssetReference>,
}
struct NoopBody {
    body: Body,
    noop: Arc<NoopChecks>,
}
impl crate::ProjectDomainWorkingState for NoopBody {
    fn schema(&self) -> &str {
        self.body.schema()
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.body.encoded_size_upper_bound()
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        self.noop.prepares.fetch_add(1, Ordering::Relaxed);
        let mut prepared = self.body.prepare_action(asset, revision, request)?;
        if let Some(prepared) = &mut prepared {
            if request.operation.as_str() == "test.nonempty_reverse" {
                prepared.reverse_diff.changes.push(
                    cell_semantics::SemanticChange::PropertyChanged {
                        target: request.target.clone(),
                        property: "test.value".parse().unwrap(),
                        before: Some(SemanticValue::Integer(self.body.value as i64)),
                        after: Some(SemanticValue::Integer(value(request) as i64)),
                    },
                );
            }
        }
        Ok(prepared)
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &crate::ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        self.noop.hooks.fetch_add(1, Ordering::Relaxed);
        if self.noop.reject.load(Ordering::Relaxed) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "no-op proof rejected",
            ));
        }
        let expected = self.body.prepare_action(asset, revision, request)?.unwrap();
        Ok(request.operation.as_str().starts_with("test.noop")
            && value(request) == self.body.value
            && expected.delta == prepared.delta
            && prepared.diff.changes.is_empty()
            && prepared.reverse_diff.changes.is_empty())
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        self.noop.transitions.fetch_add(1, Ordering::Relaxed);
        let (before, after) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        if delta[before].as_u64() != Some(self.body.value) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "wrong old counter",
            ));
        }
        Ok(Arc::new(Self {
            body: Body {
                value: delta[after].as_u64().unwrap(),
                checks: self.body.checks.clone(),
            },
            noop: self.noop.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.body.encode()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &self.noop.references
    }
}
struct NoopAdapter {
    checks: Arc<Checks>,
    noop: Arc<NoopChecks>,
}
impl ProjectDomainAdapter for NoopAdapter {
    fn supports_noop_action(&self, _: &SemanticActionRequest) -> bool {
        true
    }
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Adapter(self.checks.clone()).create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        Adapter(self.checks.clone()).validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Adapter(self.checks.clone()).apply_action(asset, bytes, revision, request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(SCHEMA)
    }
    fn referenced_assets(
        &self,
        _: &[u8],
    ) -> Result<Vec<crate::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(self.noop.references.clone())
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        self.validate_document(bytes)?;
        self.checks.opens.fetch_add(1, Ordering::Relaxed);
        Ok(Some(Arc::new(NoopBody {
            body: Body {
                value: std::str::from_utf8(bytes).unwrap().parse().unwrap(),
                checks: self.checks.clone(),
            },
            noop: self.noop.clone(),
        })))
    }
}
fn fixture() -> (Fixture, Arc<NoopChecks>) {
    fixture_with_references(false)
}
fn fixture_with_references(references: bool) -> (Fixture, Arc<NoopChecks>) {
    let mut f = Fixture::new();
    let noop = Arc::new(NoopChecks {
        references: if references {
            vec![crate::ProjectDomainAssetReference {
                asset: f.other,
                expected_kind: Some(AssetKind::Binary),
                pinned_revision: None,
            }]
        } else {
            Vec::new()
        },
        ..Default::default()
    });
    // Test-only domain registration before any edit/proof. The public Session
    // author paths below still perform all normal authorization and lifecycle checks.
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(NoopAdapter {
            checks: f.checks.clone(),
            noop: noop.clone(),
        }))
        .unwrap();
    (f, noop)
}
fn request(f: &mut Fixture, operation: &str, n: i64) -> ProjectSessionEditRequest {
    let command = ProjectCommand::ApplySemanticAction {
        asset: f.target,
        request: SemanticActionRequest {
            request_id: f.ids.generate(),
            target: SemanticRef::persistent(DOMAIN.parse().unwrap(), *f.target.as_raw()),
            operation: operation.parse().unwrap(),
            arguments: [("test.value".parse().unwrap(), SemanticValue::Integer(n))].into(),
            expected_revision: Some(
                f.session
                    .state
                    .working_copies
                    .get(&f.target)
                    .map_or(0, |copy| copy.revision),
            ),
            dry_run: false,
        },
    };
    ProjectSessionEditRequest {
        command: f.request(command),
        expected: f.session.edit_cursor(),
    }
}
#[derive(Clone)]
struct Before {
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    body_revision: u64,
    dirty: bool,
    history: ProjectHistoryState,
    epoch: u64,
    recovery: usize,
    saved_through: u64,
    pending_author: bool,
    encodes: usize,
    next_id: cell_id::CellId,
}
impl Before {
    fn read(f: &Fixture) -> Self {
        let copy = &f.session.state.working_copies[&f.target];
        Self {
            cursor: f.session.edit_cursor(),
            revision: f.session.revision(),
            body_revision: copy.revision,
            dirty: copy.dirty,
            history: f.session.history_state(),
            epoch: f.session.state_epoch,
            recovery: f.session.recovery_pending.len(),
            saved_through: f.session.saved_through_seq(),
            pending_author: f.session.has_unpublished_edits(),
            encodes: f.checks.encodes.load(Ordering::Relaxed),
            next_id: f.session.ids.clone().next_raw(),
        }
    }
    fn unchanged(&self, f: &Fixture) {
        let now = Self::read(f);
        assert_eq!(now.cursor, self.cursor);
        assert_eq!(now.revision, self.revision);
        assert_eq!(now.body_revision, self.body_revision);
        assert_eq!(now.dirty, self.dirty);
        assert_eq!(now.history, self.history);
        assert_eq!(now.epoch, self.epoch);
        assert_eq!(now.recovery, self.recovery);
        assert_eq!(now.saved_through, self.saved_through);
        assert_eq!(now.pending_author, self.pending_author);
        assert_eq!(now.encodes, self.encodes);
        assert_eq!(now.next_id, self.next_id);
    }
    fn accepted(
        &self,
        f: &Fixture,
        request: &ProjectSessionEditRequest,
        result: &ProjectSessionEditResult,
    ) {
        assert_eq!(result.command_id, request.command.command_id);
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert!(result.changes.is_empty());
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.from, self.cursor);
        assert_eq!(result.to, self.cursor);
        self.unchanged(f);
    }
}
#[test]
fn direct_verified_noop_keeps_clean_dirty_history_redo_recovery_and_receipts() {
    let (mut f, noop) = fixture();
    // No-op from the cold body installs at most a typed cache, not an author edit.
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    let result = pollster::block_on(f.session.accept_in_session(&req));
    before.accepted(&f, &req, &result);
    assert_eq!(noop.transitions.load(Ordering::Relaxed), 0);
    let calls = noop.hooks.load(Ordering::Relaxed);
    let retry = pollster::block_on(f.session.accept_in_session(&req));
    assert_eq!(retry, result);
    assert_eq!(noop.hooks.load(Ordering::Relaxed), calls);
    let mut changed = req.clone();
    changed.command.label.push_str(" different");
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&changed)).status,
        ProjectSessionEditStatus::Rejected
    );
    before.unchanged(&f);
    // Preserve a real dirty author prefix and redo branch, not just an empty fixture.
    f.edit(f.target, 1, true);
    f.accept(ProjectCommand::Undo);
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    assert!(before.history.can_redo);
    let transitions = noop.transitions.load(Ordering::Relaxed);
    let result = pollster::block_on(f.session.accept_in_session(&req));
    before.accepted(&f, &req, &result);
    assert_eq!(noop.transitions.load(Ordering::Relaxed), transitions);
    f.accept(ProjectCommand::Redo);
    f.image(f.target, b"1", 1, true);
}
#[test]
fn reviewed_noop_keeps_same_cursor_and_never_reduces_again_at_apply() {
    let (mut f, noop) = fixture();
    f.edit(f.target, 1, true);
    f.accept(ProjectCommand::Undo);
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
    before.unchanged(&f);
    assert!(plan.preview().changes.is_empty());
    assert_eq!(plan.expected_edit(), before.cursor);
    let duplicate = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
    let hooks = noop.hooks.load(Ordering::Relaxed);
    let prepares = noop.prepares.load(Ordering::Relaxed);
    let transitions = noop.transitions.load(Ordering::Relaxed);
    let result = pollster::block_on(f.session.apply_prepared_session_edit(plan));
    before.accepted(&f, &req, &result);
    assert_eq!(
        pollster::block_on(f.session.apply_prepared_session_edit(duplicate)),
        result
    );
    assert_eq!(noop.hooks.load(Ordering::Relaxed), hooks);
    assert_eq!(noop.prepares.load(Ordering::Relaxed), prepares);
    assert_eq!(noop.transitions.load(Ordering::Relaxed), transitions);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&req)),
        result
    );
    before.unchanged(&f);
}
#[test]
fn empty_diffs_without_optin_or_with_real_mutation_keep_ordinary_edit_semantics() {
    let mut old = Fixture::new();
    let req = request(&mut old, "test.noop", 0);
    let cursor = old.session.edit_cursor();
    let result = pollster::block_on(old.session.accept_in_session(&req));
    assert_eq!(result.to.seq, cursor.seq + 1);
    assert!(!result.changes.is_empty());
    assert_eq!(old.checks.encodes.load(Ordering::Relaxed), 0);
    let (mut f, noop) = fixture();
    let req = request(&mut f, "test.noop", 9);
    let cursor = f.session.edit_cursor();
    let result = pollster::block_on(f.session.accept_in_session(&req));
    assert_eq!(result.to.seq, cursor.seq + 1);
    assert!(!result.changes.is_empty());
    assert_eq!(noop.hooks.load(Ordering::Relaxed), 1);
    f.image(f.target, b"9", 1, true);
    let req = request(&mut f, "test.nonempty_reverse", 9);
    let cursor = f.session.edit_cursor();
    let hooks = noop.hooks.load(Ordering::Relaxed);
    let result = pollster::block_on(f.session.accept_in_session(&req));
    assert_eq!(result.to.seq, cursor.seq + 1);
    assert!(!result.changes.is_empty());
    assert_eq!(noop.hooks.load(Ordering::Relaxed), hooks);
}
#[test]
fn permissions_stale_cursor_and_failed_proof_reject_before_any_noop_acceptance() {
    let (mut f, noop) = fixture();
    let mut denied = request(&mut f, "test.noop", 0);
    denied.command.principal = cell_permission::PrincipalContext::new(f.ids.generate());
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&denied)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&denied)).is_err());
    before.unchanged(&f);
    assert_eq!(noop.hooks.load(Ordering::Relaxed), 0);
    assert_eq!(noop.prepares.load(Ordering::Relaxed), 0);
    let mut stale = request(&mut f, "test.noop", 0);
    stale.expected.seq += 1;
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&stale)).status,
        ProjectSessionEditStatus::Conflict
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&stale)).is_err());
    before.unchanged(&f);
    assert_eq!(noop.hooks.load(Ordering::Relaxed), 0);
    noop.reject.store(true, Ordering::Relaxed);
    let req = request(&mut f, "test.noop", 0);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&req)).status,
        ProjectSessionEditStatus::Rejected
    );
    before.unchanged(&f);
}
#[test]
fn reviewed_noop_cannot_apply_after_cursor_or_policy_changed() {
    let (mut f, _) = fixture();
    let req = request(&mut f, "test.noop", 0);
    let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
    f.edit(f.target, 1, true);
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.apply_prepared_session_edit(plan)).status,
        ProjectSessionEditStatus::Conflict
    );
    before.unchanged(&f);
    let req = request(&mut f, "test.noop", 1);
    let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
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
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.apply_prepared_session_edit(plan)).status,
        ProjectSessionEditStatus::Rejected
    );
    before.unchanged(&f);
}
#[test]
fn noops_skip_sequence_overflow_and_receipts_remain_bounded_with_old_id_tombstone() {
    let (mut f, _) = fixture();
    f.session.edit_seq = u64::MAX;
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    let result = pollster::block_on(f.session.accept_in_session(&req));
    before.accepted(&f, &req, &result);
    let req2 = request(&mut f, "test.noop", 0);
    let plan = pollster::block_on(f.session.prepare_session_edit(&req2)).unwrap();
    let result = pollster::block_on(f.session.apply_prepared_session_edit(plan));
    before.accepted(&f, &req2, &result);
    let (mut f, _) = fixture();
    let first = request(&mut f, "test.noop", 0);
    pollster::block_on(f.session.accept_in_session(&first));
    for _ in 0..MAX_EDIT_RECEIPTS {
        let req = request(&mut f, "test.noop", 0);
        let result = pollster::block_on(f.session.accept_in_session(&req));
        assert_eq!(result.from, result.to);
    }
    assert_eq!(f.session.edit_receipts.len(), MAX_EDIT_RECEIPTS);
    assert_eq!(f.session.edit_receipt_order.len(), MAX_EDIT_RECEIPTS);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&first)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(
        f.session
            .accepted_edit_ids
            .contains(&first.command.command_id)
    );
    assert_eq!(f.session.edit_cursor().seq, 0);
    assert_eq!(f.session.history_state().undo_len, 0);
}

#[test]
fn durable_verified_noop_is_validated_and_caches_command_identity_without_publication() {
    let (mut f, noop) = fixture();
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    let result = pollster::block_on(f.session.execute(&req.command));
    assert_eq!(
        result.status,
        ProjectCommandStatus::Validated,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(result.command_id, req.command.command_id);
    assert!(result.diff.changes.is_empty());
    before.unchanged(&f);
    let hooks = noop.hooks.load(Ordering::Relaxed);
    assert_eq!(pollster::block_on(f.session.execute(&req.command)), result);
    assert_eq!(noop.hooks.load(Ordering::Relaxed), hooks);
    let mut changed = req.command.clone();
    changed.label.push_str(" different");
    assert_eq!(
        pollster::block_on(f.session.execute(&changed)).status,
        ProjectCommandStatus::Rejected
    );
    before.unchanged(&f);
    // A cached durable observation also prevents replay through the accepted lane.
    let accepted = pollster::block_on(f.session.accept_in_session(&req));
    before.accepted(&f, &req, &accepted);
    let mut changed = req.clone();
    changed.command.label.push_str(" different");
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&changed)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert_eq!(noop.hooks.load(Ordering::Relaxed), hooks);
    before.unchanged(&f);
}
#[test]
fn durable_prepared_noop_keeps_original_head_permissions_and_body_fence() {
    let (mut f, noop) = fixture();
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    let plan = pollster::block_on(f.session.prepare_command(&req.command)).unwrap();
    before.unchanged(&f);
    let hooks = noop.hooks.load(Ordering::Relaxed);
    let prepares = noop.prepares.load(Ordering::Relaxed);
    let result = pollster::block_on(f.session.apply_prepared(plan));
    assert_eq!(
        result.status,
        ProjectCommandStatus::Validated,
        "{:?}",
        result.diagnostics
    );
    before.unchanged(&f);
    assert_eq!(noop.hooks.load(Ordering::Relaxed), hooks);
    assert_eq!(noop.prepares.load(Ordering::Relaxed), prepares);
    let (mut f, noop) = fixture();
    let req = request(&mut f, "test.noop", 0);
    let plan = pollster::block_on(f.session.prepare_command(&req.command)).unwrap();
    let change = request(&mut f, "test.noop", 7);
    assert_eq!(
        pollster::block_on(f.session.execute(&change.command)).status,
        ProjectCommandStatus::Applied
    );
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.apply_prepared(plan)).status,
        ProjectCommandStatus::Conflict
    );
    before.unchanged(&f);
    assert!(noop.hooks.load(Ordering::Relaxed) >= 1);
    let mut old = Fixture::new();
    let req = request(&mut old, "test.noop", 0);
    let opens = old.checks.opens.load(Ordering::Relaxed);
    assert_eq!(
        pollster::block_on(old.session.execute(&req.command)).status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        old.checks.opens.load(Ordering::Relaxed),
        opens,
        "legacy durable domain has no additional typed open"
    );
}
#[test]
fn source_authorization_precedes_noop_proof_in_both_lanes() {
    let (mut f, noop) = fixture_with_references(true);
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "asset.view".parse().unwrap(),
            db::asset_scope(&f.session.state.catalog, f.other).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let req = request(&mut f, "test.noop", 0);
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&req)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&req)).is_err());
    assert_eq!(
        pollster::block_on(f.session.execute(&req.command)).status,
        ProjectCommandStatus::Rejected
    );
    assert_eq!(noop.hooks.load(Ordering::Relaxed), 0);
    before.unchanged(&f);
}

#[test]
fn saved_only_noop_retains_absence_across_direct_review_and_exhausted_sequence() {
    for reviewed in [false, true] {
        let (mut f, noop) = fixture();
        let save = f.request(ProjectCommand::SaveAll);
        assert_eq!(
            pollster::block_on(f.session.execute(&save)).status,
            ProjectCommandStatus::Applied
        );
        // Build a legal cold Session image from the actual saved catalog and
        // its exact Blob bytes, without any author copy. Session::create owns
        // initial publication; the action then resolves the actual saved Blob.
        let mut saved = f.session.state.clone();
        saved.working_copies.clear();
        let storage = MemoryStorage::new(Default::default());
        {
            use cell_storage::Storage as _;
            for revision in saved.catalog.revisions.values() {
                for blob in &revision.blobs {
                    let hex = blob.blob.hex();
                    let path = cell_storage::VirtualPath::new(
                        cell_storage::StorageScheme::Project,
                        format!(".cell/objects/{}/{hex}", &hex[..2]),
                    )
                    .unwrap();
                    let context = cell_storage::OperationContext::default();
                    let bytes = f.session.storage.read(&path, &context).unwrap();
                    assert_eq!(db::BlobId::for_bytes(&bytes), blob.blob);
                    storage.write_atomic(&path, &bytes, &context).unwrap();
                }
            }
        }
        f.session = pollster::block_on(Session::create(
            storage,
            saved,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(88_000_000),
            HistoryLimits::default(),
        ))
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(NoopAdapter {
                checks: f.checks.clone(),
                noop: noop.clone(),
            }))
            .unwrap();
        assert!(
            f.session.state.catalog.assets[&f.target]
                .current_revision
                .is_some()
        );
        assert!(!f.session.state.working_copies.contains_key(&f.target));
        f.session.edit_seq = u64::MAX;
        let req = request(&mut f, "test.noop", 0);
        let state = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let epoch = f.session.state_epoch;
        let encodes = f.checks.encodes.load(Ordering::Relaxed);
        let result = if reviewed {
            let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
            assert_eq!(f.session.state, state);
            pollster::block_on(f.session.apply_prepared_session_edit(plan))
        } else {
            pollster::block_on(f.session.accept_in_session(&req))
        };
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert!(result.changes.is_empty());
        assert_eq!(result.from, cursor);
        assert_eq!(result.to, cursor);
        assert_eq!(f.session.state, state);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.state_epoch, epoch);
        assert_eq!(f.checks.encodes.load(Ordering::Relaxed), encodes);
        assert!(f.session.recovery_pending.is_empty());
        assert!(!f.session.has_unpublished_edits());
        let replay = pollster::block_on(f.session.accept_in_session(&req));
        assert_eq!(replay, result);
    }
}

// Unlike NoopAdapter above, this adapter deliberately has no typed working-state
// schema/open hook. These cases must exercise the ordinary full-byte reducer,
// validation and dependency path before Project proves the action is a no-op.
#[derive(Default)]
struct ByteNoopChecks {
    applies: AtomicUsize,
    validations: AtomicUsize,
    relations: AtomicUsize,
    reject_validation: AtomicBool,
}
struct ByteNoopAdapter {
    checks: Arc<Checks>,
    byte: Arc<ByteNoopChecks>,
    opt_in: bool,
    forward_diff: bool,
    reverse_diff: bool,
    references: Vec<ProjectDomainAssetReference>,
}
impl ProjectDomainAdapter for ByteNoopAdapter {
    fn supports_byte_noop_action(&self, request: &SemanticActionRequest) -> bool {
        self.opt_in && request.operation.as_str() == "test.byte_noop"
    }
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Adapter(self.checks.clone()).create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.byte.validations.fetch_add(1, Ordering::Relaxed);
        if self.byte.reject_validation.load(Ordering::Relaxed) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "full-byte validation rejected",
            ));
        }
        Adapter(self.checks.clone()).validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.byte.applies.fetch_add(1, Ordering::Relaxed);
        if request.target != SemanticRef::persistent(DOMAIN.parse().unwrap(), *asset.as_raw())
            || request.expected_revision != Some(revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "byte action identity",
            ));
        }
        let old: u64 = std::str::from_utf8(bytes).unwrap().parse().unwrap();
        let mut result = ProjectDomainApplyResult {
            bytes: value(request).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        };
        let change = cell_semantics::SemanticChange::PropertyChanged {
            target: request.target.clone(),
            property: "test.value".parse().unwrap(),
            before: Some(SemanticValue::Integer(old as i64)),
            after: Some(SemanticValue::Integer(value(request) as i64)),
        };
        if self.forward_diff {
            result.diff.changes.push(change.clone());
        }
        if self.reverse_diff {
            result.reverse_diff.changes.push(change);
        }
        Ok(result)
    }
    fn referenced_assets(
        &self,
        _: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(self.references.clone())
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.byte.relations.fetch_add(1, Ordering::Relaxed);
        Adapter(self.checks.clone()).validate_relations(asset, bytes, descriptors)
    }
}
fn byte_fixture(
    opt_in: bool,
    forward_diff: bool,
    reverse_diff: bool,
    references: bool,
    existing_dependency: bool,
) -> (Fixture, Arc<ByteNoopChecks>) {
    let mut f = Fixture::new();
    let byte = Arc::new(ByteNoopChecks::default());
    // Controlled fixture registration, before any author operation or proof.
    f.session.domain_adapters.clear();
    f.session
        .register_domain_adapter(Arc::new(ByteNoopAdapter {
            checks: f.checks.clone(),
            byte: byte.clone(),
            opt_in,
            forward_diff,
            reverse_diff,
            references: if references {
                vec![ProjectDomainAssetReference {
                    asset: f.other,
                    expected_kind: Some(AssetKind::Binary),
                    pinned_revision: None,
                }]
            } else {
                vec![]
            },
        }))
        .unwrap();
    if existing_dependency {
        assert!(references);
        f.session
            .state
            .catalog
            .dependencies
            .push(db::DependencyEdge {
                source: f.target,
                target: f.other,
                pinned_revision: None,
                role: format!("domain:{DOMAIN}"),
            });
    }
    (f, byte)
}

#[test]
fn full_byte_verified_noop_keeps_clean_dirty_redo_and_exhausted_revisions_in_both_lanes() {
    for reviewed in [false, true] {
        for state in ["clean", "dirty", "redo", "exhausted"] {
            let (mut f, byte) = byte_fixture(true, false, false, false, false);
            let n = match state {
                "clean" => {
                    let save = f.request(ProjectCommand::SaveAll);
                    assert_eq!(
                        pollster::block_on(f.session.execute(&save)).status,
                        ProjectCommandStatus::Applied
                    );
                    0
                }
                "dirty" => {
                    f.edit(f.target, 1, false);
                    1
                }
                "redo" => {
                    f.edit(f.target, 1, false);
                    f.accept(ProjectCommand::Undo);
                    0
                }
                "exhausted" => {
                    f.session.edit_seq = u64::MAX;
                    f.session
                        .state
                        .working_copies
                        .get_mut(&f.target)
                        .unwrap()
                        .revision = u64::MAX;
                    0
                }
                _ => unreachable!(),
            };
            let req = request(&mut f, "test.byte_noop", n);
            let before = Before::read(&f);
            let full_state = f.session.state.clone();
            let applies = byte.applies.load(Ordering::Relaxed);
            let result = if reviewed {
                let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
                before.unchanged(&f);
                assert!(plan.preview().changes.is_empty());
                let reduced = byte.applies.load(Ordering::Relaxed);
                assert_eq!(
                    reduced,
                    applies + 1,
                    "full-byte proof must execute the reducer"
                );
                let result = pollster::block_on(f.session.apply_prepared_session_edit(plan));
                assert_eq!(
                    byte.applies.load(Ordering::Relaxed),
                    reduced,
                    "apply must consume the reviewed proof without reducing again"
                );
                result
            } else {
                pollster::block_on(f.session.accept_in_session(&req))
            };
            before.accepted(&f, &req, &result);
            assert_eq!(f.session.state, full_state, "{state} author image changed");
            assert_eq!(byte.applies.load(Ordering::Relaxed), applies + 1);
            assert!(byte.validations.load(Ordering::Relaxed) > 0);
            assert!(byte.relations.load(Ordering::Relaxed) > 0);
            assert_eq!(
                f.checks.opens.load(Ordering::Relaxed),
                0,
                "no typed working-state path is available"
            );
            let reduced = byte.applies.load(Ordering::Relaxed);
            assert_eq!(
                pollster::block_on(f.session.accept_in_session(&req)),
                result
            );
            assert_eq!(
                byte.applies.load(Ordering::Relaxed),
                reduced,
                "original command identity must remain cached"
            );
            if state == "redo" {
                assert!(f.session.history_state().can_redo);
                f.accept(ProjectCommand::Redo);
                f.image(f.target, b"1", 1, true);
            }
        }
    }
}

#[test]
fn full_byte_equal_images_are_not_noops_without_optin_empty_diffs_and_no_merge_or_conversion() {
    for (opt_in, forward, reverse, n, merge, imported) in [
        (false, false, false, 0, false, false),
        (true, true, false, 0, false, false),
        (true, false, true, 0, false, false),
        (true, false, false, 9, false, false),
        (true, false, false, 0, true, false),
        (true, false, false, 0, false, true),
    ] {
        let (mut f, byte) = byte_fixture(opt_in, forward, reverse, false, false);
        if imported {
            f.session
                .state
                .working_copies
                .get_mut(&f.target)
                .unwrap()
                .domain = "cell.import".into();
        }
        let mut req = request(&mut f, "test.byte_noop", n);
        if merge {
            req.command.merge_key = Some("explicit-discrete-merge".into());
        }
        let before = f.session.edit_cursor();
        let unchanged = Before::read(&f);
        let state = f.session.state.clone();
        let result = pollster::block_on(f.session.accept_in_session(&req));
        if merge {
            // Session recovery deliberately rejects merged confirmed edits.
            // Equal bytes must not turn that original rejection into an
            // AcceptedInSession no-op or waive admission before the reducer.
            assert_eq!(result.status, ProjectSessionEditStatus::Unsupported);
            assert!(result.diagnostics.iter().any(|diagnostic| diagnostic.code
                == ProjectErrorCode::Unsupported
                && diagnostic.message
                    == "session recovery requires one unmerged command per confirmed edit"));
            assert_eq!(result.from, before);
            assert_eq!(result.to, before);
            assert!(result.changes.is_empty());
            unchanged.unchanged(&f);
            assert_eq!(f.session.state, state);
            assert_eq!(byte.applies.load(Ordering::Relaxed), 0);
            continue;
        }
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.from, before);
        assert_eq!(result.to.seq, before.seq + 1);
        assert!(!result.changes.is_empty());
        assert_eq!(byte.applies.load(Ordering::Relaxed), 1);
        f.image(f.target, n.to_string().as_bytes(), 1, true);
    }
    // The original adapter does not implement the new hook at all. Equal byte
    // output with empty diffs must retain legacy ordinary author semantics.
    let mut f = Fixture::new();
    let req = request(&mut f, "test.bytes", 0);
    let before = f.session.edit_cursor();
    let result = pollster::block_on(f.session.accept_in_session(&req));
    assert_eq!(result.to.seq, before.seq + 1);
    assert!(!result.changes.is_empty());
}

#[test]
fn full_byte_reference_dependency_change_is_an_edit_but_existing_source_can_prove_noop() {
    for existing in [false, true] {
        let (mut f, _) = byte_fixture(true, false, false, true, existing);
        let req = request(&mut f, "test.byte_noop", 0);
        let before = Before::read(&f);
        let result = pollster::block_on(f.session.accept_in_session(&req));
        if existing {
            before.accepted(&f, &req, &result);
        } else {
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(result.to.seq, before.cursor.seq + 1);
            assert!(!result.changes.is_empty());
        }
        assert!(
            f.session
                .state
                .catalog
                .dependencies
                .iter()
                .any(|edge| edge.source == f.target
                    && edge.target == f.other
                    && edge.role == format!("domain:{DOMAIN}"))
        );
    }
}

#[test]
fn full_byte_noop_proof_never_skips_document_relations_permissions_or_stale_cursor() {
    let (mut f, byte) = byte_fixture(true, false, false, false, false);
    byte.reject_validation.store(true, Ordering::Relaxed);
    let req = request(&mut f, "test.byte_noop", 0);
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&req)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&req)).is_err());
    before.unchanged(&f);
    let (mut f, _) = byte_fixture(true, false, false, false, false);
    f.checks.invalid_relations.store(true, Ordering::Relaxed);
    let req = request(&mut f, "test.byte_noop", 0);
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&req)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&req)).is_err());
    before.unchanged(&f);
    let (mut f, _) = byte_fixture(true, false, false, false, false);
    let mut stale = request(&mut f, "test.byte_noop", 0);
    stale.expected.seq += 1;
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&stale)).status,
        ProjectSessionEditStatus::Conflict
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&stale)).is_err());
    before.unchanged(&f);
    let mut denied = request(&mut f, "test.byte_noop", 0);
    denied.command.principal = cell_permission::PrincipalContext::new(f.ids.generate());
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&denied)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&denied)).is_err());
    before.unchanged(&f);
    let (mut f, _) = byte_fixture(true, false, false, true, true);
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "asset.view".parse().unwrap(),
            db::asset_scope(&f.session.state.catalog, f.other).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let req = request(&mut f, "test.byte_noop", 0);
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.accept_in_session(&req)).status,
        ProjectSessionEditStatus::Rejected
    );
    assert!(pollster::block_on(f.session.prepare_session_edit(&req)).is_err());
    before.unchanged(&f);
}

#[test]
fn full_byte_reviewed_noop_rechecks_source_view_and_target_edit_grants_without_rereducing() {
    for source in [false, true] {
        let (mut f, byte) = byte_fixture(true, false, false, true, true);
        let req = request(&mut f, "test.byte_noop", 0);
        let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
        assert!(plan.preview().changes.is_empty());
        let applies = byte.applies.load(Ordering::Relaxed);
        let scope = if source {
            db::asset_scope(&f.session.state.catalog, f.other).unwrap()
        } else {
            db::asset_scope(&f.session.state.catalog, f.target).unwrap()
        };
        f.session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                if source {
                    "asset.view"
                } else {
                    "project.domain.edit"
                }
                .parse()
                .unwrap(),
                scope,
                Effect::Deny,
            ))
            .unwrap();
        let before = Before::read(&f);
        let result = pollster::block_on(f.session.apply_prepared_session_edit(plan));
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::Rejected,
            "{:?}",
            result.diagnostics
        );
        before.unchanged(&f);
        assert_eq!(byte.applies.load(Ordering::Relaxed), applies);
    }
    let (mut f, _) = byte_fixture(true, false, false, false, false);
    let req = request(&mut f, "test.byte_noop", 0);
    let plan = pollster::block_on(f.session.prepare_session_edit(&req)).unwrap();
    f.edit(f.other, 1, false);
    let before = Before::read(&f);
    assert_eq!(
        pollster::block_on(f.session.apply_prepared_session_edit(plan)).status,
        ProjectSessionEditStatus::Conflict
    );
    before.unchanged(&f);
}

#[test]
fn full_byte_durable_noop_is_validated_without_publication_or_second_reducer_at_apply() {
    for reviewed in [false, true] {
        let (mut f, byte) = byte_fixture(true, false, false, false, false);
        let req = request(&mut f, "test.byte_noop", 0);
        let before = Before::read(&f);
        let state = f.session.state.clone();
        let result = if reviewed {
            let plan = pollster::block_on(f.session.prepare_command(&req.command)).unwrap();
            before.unchanged(&f);
            let applies = byte.applies.load(Ordering::Relaxed);
            let result = pollster::block_on(f.session.apply_prepared(plan));
            assert_eq!(byte.applies.load(Ordering::Relaxed), applies);
            result
        } else {
            pollster::block_on(f.session.execute(&req.command))
        };
        assert_eq!(
            result.status,
            ProjectCommandStatus::Validated,
            "{:?}",
            result.diagnostics
        );
        assert!(result.diff.changes.is_empty());
        before.unchanged(&f);
        assert_eq!(f.session.state, state);
        assert_eq!(byte.applies.load(Ordering::Relaxed), 1);
        assert_eq!(pollster::block_on(f.session.execute(&req.command)), result);
        assert_eq!(byte.applies.load(Ordering::Relaxed), 1);
    }
}
