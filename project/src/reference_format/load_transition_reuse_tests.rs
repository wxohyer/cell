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

struct Adapter;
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
        let mut ids = SequenceIdGenerator::new(0x0d317a);
        let project = ids.generate();
        let owner = ids.generate();
        let before = ids.generate();
        let after = ids.generate();
        let calls = Arc::new(AtomicUsize::new(0));
        let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter);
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
        reusable(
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
            &mut Budget::cold(),
        )
        .unwrap()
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
        reusable(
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
            &mut b,
        )
        .unwrap()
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
            !reusable(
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
                &mut Budget::cold(),
            )
            .unwrap()
        );
    }
}

#[test]
fn default_adapter_and_different_adapter_do_not_inherit_transition_authority() {
    let f = Fixture::new();
    let default: Arc<dyn ProjectDomainAdapter> = Arc::new(MutableAdapter);
    assert!(!default.supports_same_job_delta_transition_reuse());
    let other: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter);
    for adapter in [default.clone(), other] {
        assert!(
            !reusable(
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
                &mut Budget::cold(),
            )
            .unwrap()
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
            qualified: self.qualified.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.inner.encode()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

fn selective_fixture() -> (Fixture, Arc<AtomicBool>) {
    let mut f = Fixture::new();
    let qualified = Arc::new(AtomicBool::new(true));
    let source: Arc<dyn ProjectDomainWorkingState> = Arc::new(SelectiveRoot {
        inner: Root {
            value: 0,
            calls: f.calls.clone(),
        },
        qualified: qualified.clone(),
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
        &mut Budget::cold(),
    )
    .unwrap();
    f.source.body = ProjectDocumentBytes::from_working_state(source);
    f.result.body = ProjectDocumentBytes::from_working_state(result);
    (f, qualified)
}

#[test]
fn selective_delta_qualification_reuses_the_original_payload_and_rechecks_revocation() {
    let (f, qualified) = selective_fixture();
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    assert!(f.matches(&f.source, &f.result));
    assert_eq!(
        f.calls.load(Ordering::SeqCst),
        1,
        "a match cannot rerun the reducer"
    );
    qualified.store(false, Ordering::SeqCst);
    assert!(
        !f.matches(&f.source, &f.result),
        "the exact same roots must recheck current qualification"
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    qualified.store(true, Ordering::SeqCst);
    let mut wrong = f.delta.clone();
    wrong.digest = BlobId::for_bytes(b"changed actual delta");
    assert!(
        !reusable(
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
            &mut Budget::cold()
        )
        .unwrap()
    );
}

#[test]
fn unselected_variant_has_no_proof_or_charge_and_selective_payload_storage_is_prepaid() {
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
            &mut b
        )
        .unwrap()
        .is_none()
    );
    assert!(scope.is_none());
    assert_eq!(b.remaining_allowance(), before);
    let native =
        crate::history::reference_domain_full::temporary_delta_allocation(&f.payload, true)
            .unwrap();
    let proof = VerifiedDeltaTransition::capture(
        &mut scope,
        true,
        &f.adapter,
        &f.result.record,
        source,
        result,
        &f.payload,
        &mut b,
    )
    .unwrap()
    .unwrap();
    assert_eq!(proof.payload, f.payload);
    assert!(before.resident - b.remaining_allowance().resident >= native.bytes);
    assert!(before.stage - b.remaining_allowance().stage >= native.bytes);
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
            &mut exhausted
        )
        .is_err()
    );
    assert!(failed_scope.is_none());
}
