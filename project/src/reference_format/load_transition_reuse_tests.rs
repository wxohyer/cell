//! Private-proof authority, lifetime and prepayment boundaries. The production
//! formal cold-open harness separately exercises original causes and full diffs.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};

const SCHEMA: &str = "test.delta-reuse.working";

struct Root {
    value: u64,
    calls: Arc<AtomicUsize>,
}
impl ProjectDomainWorkingState for Root {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn encoded_size_upper_bound(&self) -> usize {
        16
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>> {
        Err(invalid("proof fixture is not an author-command fixture"))
    }
    fn requires_transition_budget(&self) -> bool {
        true
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        Some(1024)
    }
    fn transition_upper_bound(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>> {
        Ok(Some(crate::ProjectDomainTypedActionUpperBound {
            work_units: 512,
            staged_bytes: 1024,
            resident_bytes: 1024,
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        require(!reverse, "fixture only has a forward reducer")?;
        require(
            delta["before"].as_u64() == Some(self.value),
            "exact old value",
        )?;
        let value = delta["after"]
            .as_u64()
            .ok_or_else(|| invalid("fixture next value"))?;
        Ok(Arc::new(Self {
            value,
            calls: self.calls.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

const VERIFY_ALLOWANCE: u64 = 4096;
#[derive(Default)]
struct Adapter {
    rules: Option<Arc<()>>,
    pairing_calls: AtomicUsize,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.delta_reuse".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Err(invalid("proof fixture"))
    }
    fn validate_document(&self, _: &[u8]) -> Result<()> {
        Err(invalid("proof fixture"))
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        Err(invalid("proof fixture"))
    }
    fn supports_same_job_delta_transition_reuse(&self) -> bool {
        true
    }
    fn cold_ready_rules_epoch(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.rules.clone().map(|rules| rules as _)
    }
    fn supports_verified_forward_cause_for(
        &self,
        request: &cell_semantics::SemanticActionRequest,
    ) -> bool {
        request.operation.as_str() == "test.pair"
    }
    fn typed_action_upper_bound(
        &self,
        _: AssetId,
        _: &dyn ProjectDomainWorkingState,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
        _: u64,
    ) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>> {
        Ok(Some(crate::ProjectDomainTypedActionUpperBound {
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn verified_forward_cause_upper_bound(
        &self,
        _: &crate::ProjectDomainVerifiedForwardCause<'_>,
        budget: &mut dyn crate::ProjectDomainPreparationBudget,
    ) -> Result<crate::ProjectDomainTypedActionUpperBound> {
        budget.reserve(8, 16, 32)?;
        Ok(crate::ProjectDomainTypedActionUpperBound {
            work_units: VERIFY_ALLOWANCE,
            staged_bytes: VERIFY_ALLOWANCE,
            resident_bytes: VERIFY_ALLOWANCE,
        })
    }
    fn verify_forward_cause(
        &self,
        cause: &crate::ProjectDomainVerifiedForwardCause<'_>,
    ) -> Result<crate::ProjectDomainVerifiedForwardDiffs> {
        use cell_semantics::{SemanticChange, SemanticDiff, SemanticValue};
        self.pairing_calls.fetch_add(1, Ordering::SeqCst);
        require(
            cause.request.expected_revision == Some(cause.before_revision),
            "pairing fixture original revision mismatch",
        )?;
        let diff = |before, after| SemanticDiff {
            changes: vec![SemanticChange::PropertyChanged {
                target: cause.request.target.clone(),
                property: "test.value".parse().unwrap(),
                before: Some(SemanticValue::Integer(before)),
                after: Some(SemanticValue::Integer(after)),
            }],
        };
        Ok(crate::ProjectDomainVerifiedForwardDiffs {
            forward: diff(0, 1),
            reverse: if cause.request.dry_run {
                SemanticDiff::default()
            } else {
                diff(1, 0)
            },
        })
    }
    fn validate_persisted_delta(
        &self,
        _: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<()> {
        require(schema == SCHEMA, "fixture schema")?;
        require(
            delta["before"].is_u64() && delta["after"].is_u64(),
            "fixture complete delta",
        )?;
        Ok(())
    }
}

// Deliberately keeps the default opt-out. Its validation rule may change at any
// time; a matching adapter Arc must not manufacture immutable-rule authority.
struct MutableAdapter;
impl ProjectDomainAdapter for MutableAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.delta_reuse".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        Err(invalid("proof fixture"))
    }
    fn validate_document(&self, _: &[u8]) -> Result<()> {
        Err(invalid("mutable rule rejected"))
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult> {
        Err(invalid("mutable rule rejected"))
    }
    fn validate_persisted_delta(&self, _: AssetId, _: &str, _: &serde_json::Value) -> Result<()> {
        Err(invalid("mutable rule rejected"))
    }
}

struct Fixture {
    scope: Option<Arc<TransitionScope>>,
    adapter: Arc<dyn ProjectDomainAdapter>,
    source: ResolvedImage,
    result: ResolvedImage,
    delta: ObjectRef,
    payload: serde_json::Value,
    calls: Arc<AtomicUsize>,
}
impl Fixture {
    fn new() -> Self {
        Self::with_adapter(Arc::new(Adapter::default()))
    }
    fn with_adapter(adapter: Arc<dyn ProjectDomainAdapter>) -> Self {
        let mut ids = SequenceIdGenerator::new(0x0d317a);
        let project = ids.generate();
        let owner = ids.generate();
        let before = ids.generate();
        let after = ids.generate();
        let calls = Arc::new(AtomicUsize::new(0));
        let source_root: Arc<dyn ProjectDomainWorkingState> = Arc::new(Root {
            value: 0,
            calls: calls.clone(),
        });
        let value = serde_json::json!({"before": 0, "after": 1});
        let bytes = serde_json::to_vec(&value).unwrap();
        let delta = ObjectRef {
            role: Role::Delta,
            version: VERSION,
            project,
            digest: BlobId::for_bytes(&bytes),
            length: bytes.len() as u64,
        };
        let codec = CodecIdentity {
            domain: "test.delta_reuse".into(),
            canonical_codec: "test.delta-reuse.codec".into(),
            canonical_version: 1,
            working_schema: SCHEMA.into(),
            delta_version: 1,
        };
        let mut b = Budget::cold();
        let cause_rules = sample_cause_rules(adapter.as_ref(), &mut b).unwrap();
        let result_root =
            crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                source_root.as_ref(),
                &value,
                false,
                delta.length,
                &mut b,
                || {
                    adapter
                        .validate_persisted_delta(owner, SCHEMA, &value)
                        .map(|_| ())
                },
            )
            .unwrap();
        let source = ResolvedImage {
            record: image_record::retain(
                Image {
                    pinned_content: Vec::new(),
                    auxiliary: Vec::new(),
                    id: before,
                    owner,
                    author_revision: 0,
                    codec: codec.clone(),
                    representation: Representation::Full {
                        body: ObjectRef {
                            role: Role::RawBody,
                            version: VERSION,
                            project,
                            digest: BlobId::for_bytes(b"0"),
                            length: 1,
                        },
                        semantic_digest: BlobId::for_bytes(b"0"),
                    },
                },
                &mut b,
            )
            .unwrap(),
            body: ProjectDocumentBytes::from_working_state(source_root.clone()),
            canonical_len: Some(1),
            opened_by: None,
            transition_proof: None,
        };
        let record = Image {
            pinned_content: Vec::new(),
            auxiliary: Vec::new(),
            id: after,
            owner,
            author_revision: 1,
            codec,
            representation: Representation::Delta {
                base: before,
                delta: delta.clone(),
                reverse: false,
            },
        };
        let mut scope = None;
        let proof = VerifiedDeltaTransition::capture(
            &mut scope,
            true,
            &adapter,
            &record,
            &source_root,
            &result_root,
            &value,
            cause_rules,
            &mut b,
        )
        .unwrap();
        let result = ResolvedImage {
            record: image_record::retain(record, &mut b).unwrap(),
            body: ProjectDocumentBytes::from_working_state(result_root),
            canonical_len: None,
            opened_by: None,
            transition_proof: proof,
        };
        Self {
            scope,
            adapter,
            source,
            result,
            delta,
            payload: value,
            calls,
        }
    }
    fn matches(&self, source: &ResolvedImage, result: &ResolvedImage) -> bool {
        exact_local_proof(
            self.scope.as_ref(),
            true,
            &self.adapter,
            source,
            result,
            self.source.record.owner,
            0,
            1,
            &self.source.record.codec,
            &self.delta,
            &self.payload,
            &mut Budget::cold(),
        )
        .unwrap()
        .is_some()
    }
}

#[test]
fn exact_completed_transition_reuses_only_its_immutable_successor() {
    let f = Fixture::new();
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    assert!(f.matches(&f.source, &f.result));
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(
        exact_local_proof(
            f.scope.as_ref(),
            true,
            &f.adapter,
            &f.source,
            &f.result,
            f.source.record.owner,
            0,
            1,
            &f.source.record.codec,
            &f.delta,
            &f.payload,
            &mut b,
        )
        .unwrap()
        .is_some()
    );
    let after = b.remaining_allowance();
    assert!(before.work > after.work);
    assert_eq!(
        before.resident, after.resident,
        "borrowed comparison retains no new root"
    );
    assert_eq!(before.stage, after.stage);
}

#[test]
fn forward_cause_requires_the_exact_reducer_rules_epoch() {
    let mut f = Fixture::with_adapter(Arc::new(Adapter {
        rules: Some(Arc::new(())),
        ..Adapter::default()
    }));
    let proof = Arc::get_mut(f.result.transition_proof.as_mut().unwrap()).unwrap();
    assert!(proof.require_cause_rules(&mut Budget::cold()).is_ok());
    proof.cause_rules = Some(Arc::new(()));
    assert!(proof.require_cause_rules(&mut Budget::cold()).is_err());
    proof.cause_rules = None;
    assert!(proof.require_cause_rules(&mut Budget::cold()).is_err());
}

#[test]
fn forward_cause_only_reserves_its_actual_phase_and_burns_a_failed_pair() {
    use crate::history::reference_domain_full::replay_verified_forward_cause;
    let adapter = Arc::new(Adapter {
        rules: Some(Arc::new(())),
        ..Adapter::default()
    });
    let f = Fixture::with_adapter(adapter.clone());
    let owner = f.source.record.owner;
    let mut ids = SequenceIdGenerator::new(0x0d417c);
    let context = crate::ProjectDomainPrepareContext::new(
        f.delta.project,
        owner,
        ids.generate(),
        crate::ProjectEditCursor {
            session: ids.generate(),
            seq: 3,
        },
    );
    let mut request = cell_semantics::SemanticActionRequest {
        request_id: ids.generate(),
        target: cell_semantics::SemanticRef::persistent(
            "test.asset".parse().unwrap(),
            *owner.as_raw(),
        ),
        operation: "test.pair".parse().unwrap(),
        arguments: Default::default(),
        expected_revision: Some(0),
        dry_run: false,
    };
    assert!(adapter.supports_verified_forward_cause_for(&request));
    for (stage, success) in [
        (VERIFY_ALLOWANCE - 1, false),
        (VERIFY_ALLOWANCE, true),
        (VERIFY_ALLOWANCE, false),
        (VERIFY_ALLOWANCE, false),
    ] {
        let calls = adapter.pairing_calls.load(Ordering::SeqCst);
        let cause = crate::ProjectDomainVerifiedForwardCause {
            request: &request,
            context,
            before_revision: 0,
            after_revision: 1,
            source: f.source.body.working_state().unwrap().as_ref(),
            result: f.result.body.working_state().unwrap().as_ref(),
            delta: &f.payload,
            request_bytes: 128,
            delta_bytes: f.delta.length,
        };
        let mut b = Budget::cold();
        b.stage(b.remaining_allowance().stage - stage - 16).unwrap();
        let before = b.remaining_allowance();
        assert_eq!(
            replay_verified_forward_cause(adapter.as_ref(), &cause, &mut b).is_ok(),
            success
        );
        let after = b.remaining_allowance();
        if stage < VERIFY_ALLOWANCE {
            assert_eq!(adapter.pairing_calls.load(Ordering::SeqCst), calls);
            assert_eq!(before.work - after.work, 128 + 8);
            assert_eq!(before.stage - after.stage, 16);
            assert_eq!(before.resident, after.resident);
            continue;
        }
        assert_eq!(adapter.pairing_calls.load(Ordering::SeqCst), calls + 1);
        assert_eq!(before.work - after.work, 128 + 8 + VERIFY_ALLOWANCE);
        assert_eq!(before.stage - after.stage, 16 + VERIFY_ALLOWANCE);
        if success {
            assert!(before.resident - after.resident < VERIFY_ALLOWANCE);
            request.dry_run = true;
        } else {
            assert_eq!(before.resident - after.resident, VERIFY_ALLOWANCE);
            request.expected_revision = Some(10);
        }
    }
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn changed_root_owner_image_revision_codec_or_direction_cannot_use_proof() {
    let f = Fixture::new();
    for field in 0..10 {
        let mut source = f.source.clone();
        let mut result = f.result.clone();
        // SequenceIdGenerator starts at this value; a neighbouring seed can
        // reproduce an ID already emitted by Fixture::new.
        let mut ids = SequenceIdGenerator::new(0x0d417a);
        match field {
            0 => {
                source.body = ProjectDocumentBytes::from_working_state(Arc::new(Root {
                    value: 0,
                    calls: f.calls.clone(),
                }))
            }
            1 => {
                result.body = ProjectDocumentBytes::from_working_state(Arc::new(Root {
                    value: 1,
                    calls: f.calls.clone(),
                }))
            }
            2 => {
                let changed = ids.generate();
                assert_ne!(changed, source.record.owner);
                Arc::make_mut(&mut source.record).owner = changed;
            }
            3 => {
                let changed = ids.generate();
                assert_ne!(changed, result.record.owner);
                Arc::make_mut(&mut result.record).owner = changed;
            }
            4 => {
                let changed = ids.generate();
                assert_ne!(changed, source.record.id);
                Arc::make_mut(&mut source.record).id = changed;
            }
            5 => {
                let changed = ids.generate();
                assert_ne!(changed, result.record.id);
                Arc::make_mut(&mut result.record).id = changed;
            }
            6 => Arc::make_mut(&mut source.record).author_revision += 1,
            7 => Arc::make_mut(&mut result.record).author_revision += 1,
            8 => Arc::make_mut(&mut result.record).codec.delta_version += 1,
            _ => match &mut Arc::make_mut(&mut result.record).representation {
                Representation::Delta { reverse, .. } => *reverse = true,
                _ => unreachable!(),
            },
        }
        assert!(!f.matches(&source, &result), "changed field {field}");
    }
}

#[test]
fn complete_delta_reference_and_full_endpoint_remain_independent() {
    let f = Fixture::new();
    for field in 0..6 {
        let mut result = f.result.clone();
        let Representation::Delta { base, delta, .. } =
            &mut Arc::make_mut(&mut result.record).representation
        else {
            unreachable!()
        };
        let mut ids = SequenceIdGenerator::new(0x0d417b);
        match field {
            0 => delta.digest = BlobId::for_bytes(b"same length different bytes"),
            1 => delta.length += 1,
            2 => delta.role = Role::Diff,
            3 => delta.version += 1,
            4 => {
                let changed = ids.generate();
                assert_ne!(changed, delta.project);
                delta.project = changed;
            }
            _ => {
                let changed = ids.generate();
                assert_ne!(changed, *base);
                *base = changed;
            }
        }
        assert!(
            !f.matches(&f.source, &result),
            "changed reference field {field}"
        );
    }
    let mut result = f.result.clone();
    Arc::make_mut(&mut result.record).representation = f.source.record.representation.clone();
    assert!(
        !f.matches(&f.source, &result),
        "Full must keep independent canonical validation"
    );
}

#[test]
fn another_resolver_cannot_consume_proof_even_with_identical_shared_roots() {
    let f = Fixture::new();
    let mut other_scope = None;
    let other_proof = VerifiedDeltaTransition::capture(
        &mut other_scope,
        true,
        &f.adapter,
        &f.result.record,
        f.source.body.working_state().unwrap(),
        f.result.body.working_state().unwrap(),
        &f.payload,
        None,
        &mut Budget::cold(),
    )
    .unwrap();
    assert!(other_proof.is_some());
    let mut other = f.result.clone();
    assert!(Arc::ptr_eq(&other.record, &f.result.record));
    other.transition_proof = other_proof;
    assert!(!f.matches(&f.source, &other));
    assert!(f.matches(&f.source, &f.result));
    for (scope, local) in [
        (None, true),
        (other_scope.as_ref(), true),
        (f.scope.as_ref(), false),
    ] {
        assert!(
            exact_local_proof(
                scope,
                local,
                &f.adapter,
                &f.source,
                &f.result,
                f.source.record.owner,
                0,
                1,
                &f.source.record.codec,
                &f.delta,
                &f.payload,
                &mut Budget::cold(),
            )
            .unwrap()
            .is_none()
        );
    }
}

#[test]
fn default_adapter_and_different_adapter_do_not_inherit_transition_authority() {
    let f = Fixture::new();
    let default: Arc<dyn ProjectDomainAdapter> = Arc::new(MutableAdapter);
    assert!(!default.supports_same_job_delta_transition_reuse());
    let other: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter::default());
    for adapter in [default.clone(), other] {
        assert!(
            exact_local_proof(
                f.scope.as_ref(),
                true,
                &adapter,
                &f.source,
                &f.result,
                f.source.record.owner,
                0,
                1,
                &f.source.record.codec,
                &f.delta,
                &f.payload,
                &mut Budget::cold(),
            )
            .unwrap()
            .is_none()
        );
    }
    let mut scope = None;
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(
        VerifiedDeltaTransition::capture(
            &mut scope,
            true,
            &default,
            &f.result.record,
            f.source.body.working_state().unwrap(),
            f.result.body.working_state().unwrap(),
            &f.payload,
            None,
            &mut b,
        )
        .unwrap()
        .is_none()
    );
    assert!(scope.is_none());
    assert_eq!(before, b.remaining_allowance());
    assert!(
        default
            .validate_persisted_delta(f.source.record.owner, SCHEMA, &serde_json::Value::Null)
            .is_err()
    );
}

#[test]
fn proof_and_scope_metadata_are_prepaid_before_any_new_cache_is_installed() {
    let f = Fixture::new();
    let mut scope = None;
    let mut b = Budget::cold();
    b.resident(b.remaining_allowance().resident).unwrap();
    assert!(
        VerifiedDeltaTransition::capture(
            &mut scope,
            true,
            &f.adapter,
            &f.result.record,
            f.source.body.working_state().unwrap(),
            f.result.body.working_state().unwrap(),
            &f.payload,
            None,
            &mut b,
        )
        .is_err()
    );
    assert!(
        scope.is_none(),
        "failed reservation cannot install even the scope"
    );
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    let proof = VerifiedDeltaTransition::capture(
        &mut scope,
        true,
        &f.adapter,
        &f.result.record,
        f.source.body.working_state().unwrap(),
        f.result.body.working_state().unwrap(),
        &f.payload,
        None,
        &mut b,
    )
    .unwrap();
    assert!(proof.is_some());
    assert!(before.resident > b.remaining_allowance().resident);
    assert!(before.stage > b.remaining_allowance().stage);
}

struct SelectiveRoot {
    inner: Root,
    qualified: Arc<AtomicBool>,
    successor_qualified: Arc<AtomicBool>,
}
impl ProjectDomainWorkingState for SelectiveRoot {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn encoded_size_upper_bound(&self) -> usize {
        16
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>> {
        Err(invalid("selective proof fixture"))
    }
    fn requires_transition_budget_for(&self, value: &serde_json::Value) -> bool {
        self.qualified.load(Ordering::SeqCst)
            && value.get("kind").and_then(serde_json::Value::as_str) == Some("bounded")
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        Some(1024)
    }
    fn transition_upper_bound(
        &self,
        value: &serde_json::Value,
        reverse: bool,
        bytes: u64,
    ) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>> {
        self.inner.transition_upper_bound(value, reverse, bytes)
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        self.inner.transition(value, reverse)?;
        Ok(Arc::new(Self {
            inner: Root {
                value: value["after"].as_u64().unwrap(),
                calls: self.inner.calls.clone(),
            },
            qualified: self.successor_qualified.clone(),
            successor_qualified: self.successor_qualified.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.inner.encode()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

fn selective_fixture() -> (Fixture, [Arc<AtomicBool>; 2]) {
    let mut f = Fixture::new();
    let qualified = Arc::new(AtomicBool::new(true));
    let successor_qualified = Arc::new(AtomicBool::new(true));
    let source: Arc<dyn ProjectDomainWorkingState> = Arc::new(SelectiveRoot {
        inner: Root {
            value: 0,
            calls: f.calls.clone(),
        },
        qualified: qualified.clone(),
        successor_qualified: successor_qualified.clone(),
    });
    f.calls.store(0, Ordering::SeqCst);
    f.payload["kind"] = serde_json::json!("bounded");
    let bytes = serde_json::to_vec(&f.payload).unwrap();
    f.delta.digest = BlobId::for_bytes(&bytes);
    f.delta.length = bytes.len() as u64;
    let Representation::Delta { delta, .. } =
        &mut Arc::make_mut(&mut f.result.record).representation
    else {
        panic!("delta fixture")
    };
    *delta = f.delta.clone();
    let result =
        crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
            source.as_ref(),
            &f.payload,
            false,
            f.delta.length,
            &mut Budget::cold(),
            || {
                f.adapter
                    .validate_persisted_delta(f.source.record.owner, SCHEMA, &f.payload)
            },
        )
        .unwrap();
    assert!(!source.requires_transition_budget());
    assert!(!result.requires_transition_budget());
    f.scope = None;
    f.result.transition_proof = VerifiedDeltaTransition::capture(
        &mut f.scope,
        true,
        &f.adapter,
        &f.result.record,
        &source,
        &result,
        &f.payload,
        None,
        &mut Budget::cold(),
    )
    .unwrap();
    f.source.body = ProjectDocumentBytes::from_working_state(source);
    f.result.body = ProjectDocumentBytes::from_working_state(result);
    (f, [qualified, successor_qualified])
}

#[test]
fn selective_delta_qualification_borrows_the_current_payload_and_rechecks_both_flags() {
    let (f, qualified) = selective_fixture();
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    assert!(f.matches(&f.source, &f.result));
    assert_eq!(
        f.calls.load(Ordering::SeqCst),
        1,
        "a match cannot rerun the reducer"
    );
    for flag in qualified {
        flag.store(false, Ordering::SeqCst);
        assert!(
            !f.matches(&f.source, &f.result),
            "both exact roots must recheck current qualification"
        );
        assert_eq!(f.calls.load(Ordering::SeqCst), 1);
        flag.store(true, Ordering::SeqCst);
    }
    let mut wrong = f.delta.clone();
    wrong.digest = BlobId::for_bytes(b"changed actual delta");
    assert!(
        exact_local_proof(
            f.scope.as_ref(),
            true,
            &f.adapter,
            &f.source,
            &f.result,
            f.source.record.owner,
            0,
            1,
            &f.source.record.codec,
            &wrong,
            &f.payload,
            &mut Budget::cold()
        )
        .unwrap()
        .is_none()
    );
}

#[test]
fn transition_capture_prepays_only_fixed_metadata_and_borrows_any_payload_width() {
    let (f, _) = selective_fixture();
    let source = f.source.body.working_state().unwrap();
    let result = f.result.body.working_state().unwrap();
    let mut unselected = f.payload.clone();
    unselected["kind"] = serde_json::json!("ordinary");
    let mut scope = None;
    let mut b = Budget::cold();
    let before = b.remaining_allowance();
    assert!(
        VerifiedDeltaTransition::capture(
            &mut scope,
            true,
            &f.adapter,
            &f.result.record,
            source,
            result,
            &unselected,
            None,
            &mut b
        )
        .unwrap()
        .is_none()
    );
    assert!(scope.is_none());
    assert_eq!(b.remaining_allowance(), before);
    let mut large_payload = f.payload.clone();
    large_payload["content"] = serde_json::json!("x".repeat(64 * 1024));
    let mut large_image = f.result.record.as_ref().clone();
    let Representation::Delta { delta, .. } = &mut large_image.representation else {
        panic!("delta fixture")
    };
    let wire = serde_json::to_vec(&large_payload).unwrap();
    delta.length = wire.len() as u64;
    delta.digest = BlobId::for_bytes(&wire);
    let large_ref = delta.clone();
    let metadata = (size_of::<VerifiedDeltaTransition>()
        + 2 * size_of::<usize>()
        + size_of::<Option<Arc<VerifiedDeltaTransition>>>()
        + size_of::<TransitionScope>()
        + 2 * size_of::<usize>()) as u64
        + codec_width(&large_image.codec).unwrap();
    b.stage(before.stage - metadata).unwrap();
    b.resident(before.resident - metadata).unwrap();
    let proof = VerifiedDeltaTransition::capture(
        &mut scope,
        true,
        &f.adapter,
        &large_image,
        source,
        result,
        &large_payload,
        None,
        &mut b,
    )
    .unwrap()
    .unwrap();
    assert!(proof.exact_selectors(&large_ref, &large_payload));
    assert_eq!(b.remaining_allowance().resident, 0);
    assert_eq!(b.remaining_allowance().stage, 0);
    assert_eq!(before.work - b.remaining_allowance().work, metadata);
    let mut exhausted = Budget::cold();
    exhausted
        .resident(exhausted.remaining_allowance().resident)
        .unwrap();
    let mut failed_scope = None;
    assert!(
        VerifiedDeltaTransition::capture(
            &mut failed_scope,
            true,
            &f.adapter,
            &f.result.record,
            source,
            result,
            &f.payload,
            None,
            &mut exhausted
        )
        .is_err()
    );
    assert!(failed_scope.is_none());
}
