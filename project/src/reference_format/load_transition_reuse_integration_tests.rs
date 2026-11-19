//! Real cold entry recovery over the parent's formal lifecycle/command fixture.
//! Only the test adapter's opt-in changes between the two identical disk opens.
use super::*;
use crate::reference_format as refs;
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct Calls {
    transitions: AtomicUsize,
    validations: AtomicUsize,
    causes: AtomicUsize,
    revoked: AtomicBool,
    native_requests: AtomicBool,
    source_requests: AtomicBool,
    legacy_delta: AtomicBool,
    no_retained_validator: AtomicBool,
    no_typed_upper: AtomicBool,
    full_supported: AtomicBool,
    changed_upper: AtomicBool,
    forward_enabled: AtomicBool,
    frozen_enabled: AtomicBool,
    checkpoint_enabled: AtomicBool,
    count_forward_owner: std::sync::OnceLock<AssetId>,
    verified_pairs: AtomicUsize,
    first_owner_transition: AtomicUsize,
    reject_forward_revision: std::sync::OnceLock<u64>,
    forward_selections: AtomicUsize,
    declined_forward_result: std::sync::OnceLock<u64>,
}
struct CountedBody {
    body: Body,
    calls: Arc<Calls>,
}
impl ProjectDomainWorkingState for CountedBody {
    fn schema(&self) -> &str {
        self.body.schema()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.body.encoded_size_upper_bound()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        self.body.referenced_assets()
    }
    fn encode(&self) -> Vec<u8> {
        self.body.encode()
    }
    fn requires_transition_budget(&self) -> bool {
        false
    }
    fn requires_transition_budget_for(&self, value: &serde_json::Value) -> bool {
        !self.calls.legacy_delta.load(Ordering::SeqCst)
            && value.get("schema").and_then(serde_json::Value::as_str) == Some(WORKING)
    }
    fn supports_native_typed_cause_settlement_for(&self, request: &SemanticActionRequest) -> bool {
        self.calls.native_requests.load(Ordering::SeqCst) && request.operation.as_str() == OP
    }
    fn supports_native_typed_source_validation_for(&self, request: &SemanticActionRequest) -> bool {
        self.calls.source_requests.load(Ordering::SeqCst) && request.operation.as_str() == OP
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        // Closed scalar Body: two bounded strings, this root and shared counters.
        Some(4 * MAX)
    }
    fn transition_upper_bound(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> std::result::Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        // Test-only conservative allowance covers the original small reducer,
        // its validator and the encode/decode needed to retain this wrapper.
        Ok(Some(ProjectDomainTypedActionUpperBound {
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.calls.causes.fetch_add(1, Ordering::SeqCst);
        self.body.prepare_action(owner, revision, request)
    }
    fn is_noop_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> std::result::Result<bool, ProjectCommandError> {
        self.body.is_noop_action(owner, revision, request, prepared)
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> std::result::Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        // Delegate the existing strict reducer; count completed derivations,
        // so the read fault below cannot mistake a failed call for a valid root.
        let bytes = self.body.transition(value, reverse)?.encode();
        let body = Body::checked(&bytes)?;
        if !reverse
            && self.body.value == 0
            && body.value == 1
            && self.calls.count_forward_owner.get() == Some(&body.owner)
        {
            self.calls
                .first_owner_transition
                .fetch_add(1, Ordering::SeqCst);
        }
        self.calls.transitions.fetch_add(1, Ordering::SeqCst);
        Ok(Arc::new(Self {
            body,
            calls: self.calls.clone(),
        }))
    }
}
struct CountedAdapter {
    reuse: bool,
    calls: Arc<Calls>,
}
impl ProjectDomainAdapter for CountedAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        Adapter.supports(kind)
    }
    fn create_document(&self, owner: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.create_document(owner)
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(MAX as usize)
    }
    fn validate_document(&self, bytes: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Adapter.validate_document(bytes)
    }
    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        Adapter.supports_noop_action(request)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Adapter.working_state_schema()
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Adapter.persistence_descriptor()
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Adapter.canonical_image_bytes(owner, bytes)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(CountedBody {
            body,
            calls: self.calls.clone(),
        })))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        Adapter.apply_action(owner, bytes, revision, request)
    }
    fn supports_same_job_delta_transition_reuse(&self) -> bool {
        self.reuse
    }
    fn supports_same_job_frozen_save_reuse(&self) -> bool {
        self.calls.frozen_enabled.load(Ordering::SeqCst)
    }
    fn supports_same_job_checkpoint_save_reuse(&self) -> bool {
        self.calls.checkpoint_enabled.load(Ordering::SeqCst)
    }
    fn supports_ready_cold_material_reuse(&self) -> bool {
        self.calls.forward_enabled.load(Ordering::SeqCst)
    }
    fn cold_ready_rules_epoch(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.supports_ready_cold_material_reuse()
            .then(|| self.calls.clone() as Arc<dyn std::any::Any + Send + Sync>)
    }
    fn supports_verified_forward_cause_for(&self, request: &SemanticActionRequest) -> bool {
        self.calls.forward_enabled.load(Ordering::SeqCst) && request.operation.as_str() == OP
    }
    fn supports_verified_forward_cause_for_result(
        &self,
        _: &SemanticActionRequest,
        source: &dyn ProjectDomainWorkingState,
        result: &dyn ProjectDomainWorkingState,
    ) -> bool {
        self.calls.forward_selections.fetch_add(1, Ordering::SeqCst);
        let Some(declined) = self.calls.declined_forward_result.get() else {
            return true;
        };
        let (Some(source), Some(result)) = (
            source
                .as_any()
                .and_then(|root| root.downcast_ref::<CountedBody>()),
            result
                .as_any()
                .and_then(|root| root.downcast_ref::<CountedBody>()),
        ) else {
            return false;
        };
        source.body.owner == result.body.owner
            && source.body.value.checked_add(1) == Some(result.body.value)
            && result.body.value != *declined
    }
    fn verified_forward_cause_upper_bound(
        &self,
        _: &ProjectDomainVerifiedForwardCause<'_>,
        _: &mut dyn ProjectDomainPreparationBudget,
    ) -> std::result::Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        Ok(ProjectDomainTypedActionUpperBound {
            work_units: 4096,
            staged_bytes: 4096,
            resident_bytes: 4096,
        })
    }
    fn verify_forward_cause(
        &self,
        cause: &ProjectDomainVerifiedForwardCause<'_>,
    ) -> std::result::Result<ProjectDomainVerifiedForwardDiffs, ProjectCommandError> {
        let get = |state: &dyn ProjectDomainWorkingState| {
            state
                .as_any()
                .and_then(|root| root.downcast_ref::<CountedBody>())
                .map(|root| (root.body.owner, root.body.value))
        };
        let owner = cause.context.asset();
        let (Some((source_owner, before)), Some((result_owner, after))) =
            (get(cause.source), get(cause.result))
        else {
            return Err(bad());
        };
        let actual = delta(owner, cause.delta)?;
        if source_owner != owner
            || result_owner != owner
            || actual.before != before
            || actual.after != after
            || before == after
            || cause.request.target != target(owner)
            || cause.request.operation.as_str() != OP
            || cause.request.expected_revision != Some(cause.before_revision)
            || cause.request.dry_run
            || cause.request.arguments.len() != 2
            || cause.request.arguments.get("scalar.before")
                != Some(&SemanticValue::Integer(before as i64))
            || cause.request.arguments.get("scalar.after")
                != Some(&SemanticValue::Integer(after as i64))
        {
            return Err(bad());
        }
        if self.calls.count_forward_owner.get() == Some(&owner) {
            self.calls.verified_pairs.fetch_add(1, Ordering::SeqCst);
            if self.calls.reject_forward_revision.get() == Some(&cause.before_revision) {
                return Err(refs::invalid("checkpoint forward cause sentinel"));
            }
        }
        Ok(ProjectDomainVerifiedForwardDiffs {
            forward: diff(owner, before, after),
            reverse: diff(owner, after, before),
        })
    }
    fn supports_retained_cause_validation(&self) -> bool {
        !self.calls.no_retained_validator.load(Ordering::SeqCst)
    }
    fn supports_full_action(&self, request: &SemanticActionRequest) -> bool {
        self.calls.full_supported.load(Ordering::SeqCst) && request.operation.as_str() == OP
    }
    fn typed_action_upper_bound(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &SemanticActionRequest,
        _: u64,
    ) -> std::result::Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        if self.calls.no_typed_upper.load(Ordering::SeqCst) {
            return Ok(None);
        }
        Ok(Some(ProjectDomainTypedActionUpperBound {
            work_units: (1 << 20) + u64::from(self.calls.changed_upper.load(Ordering::SeqCst)),
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn validate_persistent_action(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &SemanticActionRequest,
    ) -> std::result::Result<(), ProjectCommandError> {
        if self.calls.revoked.load(Ordering::SeqCst) {
            Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "current native source rules revoked",
            ))
        } else {
            Ok(())
        }
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> std::result::Result<(), ProjectCommandError> {
        self.calls.validations.fetch_add(1, Ordering::SeqCst);
        Adapter.validate_persisted_delta(owner, schema, value)
    }
}

#[path = "native_typed_source_integration_tests.rs"]
mod native_typed_source_tests;

// Intercept only a selected real CAS read; all IO still uses the existing
// formal fixture's Fs backend. No production probe or disk rewrite is needed.
#[derive(Clone)]
struct ReadFaultFs {
    inner: FaultFs,
    target: VirtualPath,
    on_read: usize,
    reads: Arc<AtomicUsize>,
    fired: Arc<AtomicBool>,
    calls: Arc<Calls>,
    arm_on_state: Option<(VirtualPath, Arc<AtomicBool>)>,
}
impl Storage for ReadFaultFs {
    fn capabilities(
        &self,
        s: StorageScheme,
    ) -> std::result::Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(s)
    }
    fn read(
        &self,
        p: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        let mut bytes = self.inner.read(p, c)?;
        let active = self.arm_on_state.as_ref().is_none_or(|(state, armed)| {
            if p == state {
                armed.store(true, Ordering::SeqCst);
            }
            armed.load(Ordering::SeqCst)
        });
        if active
            && p == &self.target
            && self.reads.fetch_add(1, Ordering::SeqCst) + 1 == self.on_read
        {
            if self.arm_on_state.is_none() {
                assert_eq!(
                    self.calls.transitions.load(Ordering::SeqCst),
                    3,
                    "all current Image delta roots must already have been successfully derived"
                );
                assert_eq!(self.calls.validations.load(Ordering::SeqCst), 3);
            }
            assert!(!bytes.is_empty());
            bytes[0] ^= 1; // Same length, different original-byte identity.
            self.fired.store(true, Ordering::SeqCst);
        }
        Ok(bytes)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> std::result::Result<Vec<u8>, StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> std::result::Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> std::result::Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> std::result::Result<(), StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> std::result::Result<(), StorageError> {
        self.inner.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> std::result::Result<(), StorageError> {
        self.inner.flush_parent(p)
    }
}

async fn checkpoint_fixture() -> Fixture {
    let mut f = Fixture::new().await;
    for value in 1..=3 {
        let request = f.request(f.a, value).await;
        f.accept(&request).await;
    }
    f.session.flush_recovery().await.unwrap();
    // A real coverage checkpoint puts the original Delta history in the first
    // cold state, without reanchoring images or fabricating a private cache.
    f.session.request_reference_maintenance().unwrap();
    let checkpoint = f
        .session
        .freeze_recovery_batch()
        .unwrap()
        .unwrap()
        .prepare()
        .unwrap();
    checkpoint.persist(&f.session.storage).await.unwrap();
    f.session.ack_recovery_batch(checkpoint).unwrap();
    let runtime = f.session.reference.as_ref().unwrap();
    assert_eq!(
        runtime.head.head.root_view.covered_sequence,
        runtime.sequence
    );
    assert!(runtime.latest_frame.is_none());
    assert_eq!(f.session.history.undo_len(), 3);
    assert_eq!(f.session.history.redo_len(), 0);
    f
}
fn identities<S: AsyncStorage>(
    session: &ProjectResourceSession<S, SystemIdGenerator>,
) -> Vec<(db::ChangeSetId, refs::ObjectRef)> {
    session
        .history
        .iter_undo()
        .chain(session.history.iter_redo())
        .map(|entry| (entry.id, entry.reference_entry().unwrap().reference.clone()))
        .collect()
}

#[test]
fn cold_transition_reuse_preserves_recovery_and_halves_duplicate_derivations() {
    pollster::block_on(async {
        let f = checkpoint_fixture().await;
        let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        let head = std::fs::read(&head_path).unwrap();
        for reuse in [false, true] {
            let calls = Arc::new(Calls::default());
            let opened = ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(CountedAdapter {
                    reuse,
                    calls: calls.clone(),
                })],
                None,
            )
            .await
            .unwrap();
            let expected = if reuse { 3 } else { 6 };
            assert_eq!(
                calls.transitions.load(Ordering::SeqCst),
                expected,
                "reuse={reuse}"
            );
            assert_eq!(
                calls.validations.load(Ordering::SeqCst),
                expected,
                "reuse={reuse}"
            );
            assert_eq!(
                calls.causes.load(Ordering::SeqCst),
                3,
                "every original cause still runs"
            );
            assert_eq!(identities(&opened), identities(&f.session));
            assert_eq!(opened.history_state(), f.session.history_state());
            assert_eq!(opened.edit_cursor(), f.session.edit_cursor());
            assert_eq!(opened.revision(), f.session.revision());
            assert_eq!(
                serde_json::to_value(&opened.state).unwrap(),
                serde_json::to_value(&f.session.state).unwrap()
            );
            for owner in [f.a, f.b] {
                let actual = opened
                    .read_domain_document(&f.principal, owner)
                    .await
                    .unwrap();
                let expected = f.author(owner).await;
                assert_eq!(actual.revision, expected.revision);
                assert_eq!(actual.dirty, expected.dirty);
                assert_eq!(
                    actual.bytes.materialize(MAX as usize).unwrap(),
                    expected.bytes.materialize(MAX as usize).unwrap()
                );
            }
            assert_eq!(std::fs::read(&head_path).unwrap(), head);
        }
    });
}

#[test]
fn verified_forward_result_selector_keeps_exact_transition_during_typed_fallback() {
    pollster::block_on(async {
        let f = checkpoint_fixture().await;
        for declined in [None, Some(2)] {
            let calls = Arc::new(Calls::default());
            calls.forward_enabled.store(true, Ordering::SeqCst);
            calls.count_forward_owner.set(f.a).unwrap();
            if let Some(value) = declined {
                calls.declined_forward_result.set(value).unwrap();
            }
            let opened = ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(CountedAdapter {
                    reuse: true,
                    calls: calls.clone(),
                })],
                None,
            )
            .await
            .unwrap();
            let typed_causes = usize::from(declined.is_some());
            assert_eq!(calls.forward_selections.load(Ordering::SeqCst), 3);
            assert_eq!(calls.transitions.load(Ordering::SeqCst), 3);
            assert_eq!(calls.validations.load(Ordering::SeqCst), 3);
            assert_eq!(calls.causes.load(Ordering::SeqCst), typed_causes);
            assert_eq!(
                calls.verified_pairs.load(Ordering::SeqCst),
                3 - typed_causes
            );
            assert_eq!(identities(&opened), identities(&f.session));
            assert_eq!(opened.edit_cursor(), f.session.edit_cursor());
            assert_eq!(opened.state, f.session.state);
        }
    });
}

#[test]
fn checkpoint_save_proof_checks_a_trimmed_original_cause_with_its_exact_transition() {
    pollster::block_on(async {
        let limits = db::HistoryLimits::new(4, db::HistoryLimits::default().max_bytes()).unwrap();
        let mut f = Fixture::new_with_limits(None, limits).await;
        let first = f.request(f.a, 1).await;
        f.accept(&first).await;
        let trimmed = identities(&f.session).pop().unwrap();
        for value in 2..=4 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
        }
        let save = ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "checkpoint forward proof fixture".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::SaveAll,
        };
        let prepared = f
            .session
            .prepare_session_save_with_history(
                &save,
                f.session.edit_cursor(),
                ProjectSessionSaveHistory::Preserve,
            )
            .await
            .unwrap();
        let saved = f.session.apply_prepared_session_save(prepared).await;
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);

        let advance = f.request(f.a, 5).await;
        f.accept(&advance).await;
        assert!(!identities(&f.session).contains(&trimmed));
        f.session.request_reference_maintenance().unwrap();
        let checkpoint = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        checkpoint.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(checkpoint).unwrap();

        // A real uncovered frame enables Ready's exact same-job rule fence.
        let tail = f.request(f.b, 1).await;
        f.accept(&tail).await;
        f.session.flush_recovery().await.unwrap();
        let root = &f.session.reference.as_ref().unwrap().head.head.root_view;
        assert_eq!(root.last_sequence, root.covered_sequence + 1);

        let open = |reject_trimmed| {
            let calls = Arc::new(Calls::default());
            calls.forward_enabled.store(true, Ordering::SeqCst);
            calls.checkpoint_enabled.store(true, Ordering::SeqCst);
            calls.count_forward_owner.set(f.a).unwrap();
            if reject_trimmed {
                calls.reject_forward_revision.set(0).unwrap();
            }
            let opening = ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                limits,
                vec![Arc::new(CountedAdapter {
                    reuse: true,
                    calls: calls.clone(),
                })],
                None,
            );
            (calls, opening)
        };
        let (_, healthy) = open(false);
        let healthy = healthy.await.unwrap();
        assert_eq!(identities(&healthy), identities(&f.session));
        assert_eq!(healthy.state, f.session.state);
        let (calls, rejected) = open(true);
        let error = rejected
            .await
            .err()
            .expect("trimmed original cause must still be checked");
        let message = format!("{error:?}");
        assert!(
            message.contains("cold checkpoint Save proof state"),
            "{message}"
        );
        assert!(
            message.contains("checkpoint forward cause sentinel"),
            "{message}"
        );
        assert_eq!(calls.first_owner_transition.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn cold_transition_reuse_still_authenticates_fresh_delta_cause_and_both_diffs() {
    pollster::block_on(async {
        let f = checkpoint_fixture().await;
        let stored = f
            .session
            .history
            .iter_undo()
            .find_map(|entry| {
                let stored = entry.reference_entry()?;
                match &stored.effect {
                    refs::Effect::Domain {
                        before_revision: 0, ..
                    } => Some(stored.clone()),
                    _ => None,
                }
            })
            .expect("the original first scalar entry");
        let refs::Effect::Domain {
            delta,
            forward_diff,
            reverse_diff,
            ..
        } = &stored.effect
        else {
            panic!("formal scalar entry must remain Delta history");
        };
        let head_path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        let head = std::fs::read(&head_path).unwrap();
        for (reference, on_read, causes) in [
            (delta, 2, 0),
            (&stored.request, 1, 0),
            (forward_diff, 1, 1),
            (reverse_diff, 1, 1),
        ] {
            let calls = Arc::new(Calls::default());
            let fs = ReadFaultFs {
                inner: FaultFs::new(&f.root),
                target: crate::publication::resource_object_path(reference.digest).unwrap(),
                on_read,
                reads: Arc::new(AtomicUsize::new(0)),
                fired: Arc::new(AtomicBool::new(false)),
                calls: calls.clone(),
                arm_on_state: None,
            };
            let original = fs
                .inner
                .read(&fs.target, &OperationContext::default())
                .unwrap();
            let result = ProjectResourceSession::open_with_domains(
                fs.clone(),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(CountedAdapter {
                    reuse: true,
                    calls: calls.clone(),
                })],
                None,
            )
            .await;
            assert!(
                fs.fired.load(Ordering::SeqCst),
                "real {:?} read fault must fire",
                reference.role
            );
            assert_eq!(fs.reads.load(Ordering::SeqCst), on_read);
            let error = result
                .err()
                .expect("proof cannot bypass fresh material authentication");
            assert!(
                format!("{error:?}").contains("CAS original byte identity"),
                "{error:?}"
            );
            assert_eq!(calls.causes.load(Ordering::SeqCst), causes);
            assert_eq!(
                fs.inner
                    .read(&fs.target, &OperationContext::default())
                    .unwrap(),
                original
            );
            assert_eq!(std::fs::read(&head_path).unwrap(), head);
        }
    });
}
