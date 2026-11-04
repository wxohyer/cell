use super::*;
use crate::{ProjectDomainApplyResult, ProjectDomainDeltaResult, ProjectDomainWorkingState};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticActionRequest, SemanticName};
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicUsize, Ordering},
};

const SCHEMA: &str = "qa.shared-original";

struct BytesState {
    bytes: Arc<Vec<u8>>,
    schema: &'static str,
    encoded: Arc<AtomicUsize>,
}
impl ProjectDomainWorkingState for BytesState {
    fn schema(&self) -> &str {
        self.schema
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>> {
        Ok(None)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        unreachable!("read-only fixture")
    }
    fn encode(&self) -> Vec<u8> {
        self.encoded.fetch_add(1, Ordering::SeqCst);
        self.bytes.as_ref().clone()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

#[derive(Clone, Copy)]
enum Outcome {
    Ready,
    Missing,
    ForeignSchema,
    Error,
}

struct Legacy {
    calls: AtomicUsize,
    encoded: Arc<AtomicUsize>,
    outcome: Outcome,
}
impl Legacy {
    fn new(outcome: Outcome) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            encoded: Arc::new(AtomicUsize::new(0)),
            outcome,
        }
    }
    fn root(&self, bytes: Arc<Vec<u8>>) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>> {
        match self.outcome {
            Outcome::Missing => Ok(None),
            Outcome::Error => Err(invalid("original domain failure")),
            Outcome::Ready | Outcome::ForeignSchema => Ok(Some(Arc::new(BytesState {
                bytes,
                schema: if matches!(self.outcome, Outcome::Ready) {
                    SCHEMA
                } else {
                    "qa.foreign"
                },
                encoded: self.encoded.clone(),
            }))),
        }
    }
}
impl ProjectDomainAdapter for Legacy {
    fn domain(&self) -> SemanticName {
        SCHEMA.parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
        unreachable!("opening fixture")
    }
    fn validate_document(&self, _: &[u8]) -> Result<()> {
        unreachable!("already validated fixture")
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult> {
        unreachable!("opening fixture")
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.root(Arc::new(bytes.to_vec()))
    }
    // Deliberately use the production default shared opener.
}

struct Shared {
    legacy: Legacy,
    calls: AtomicUsize,
    source: Mutex<Option<Weak<Vec<u8>>>>,
}
impl Shared {
    fn new(outcome: Outcome) -> Self {
        Self {
            legacy: Legacy::new(outcome),
            calls: AtomicUsize::new(0),
            source: Mutex::new(None),
        }
    }
}
impl ProjectDomainAdapter for Shared {
    fn domain(&self) -> SemanticName {
        self.legacy.domain()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        self.legacy.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>> {
        self.legacy.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<()> {
        self.legacy.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult> {
        self.legacy.apply_action(asset, bytes, revision, request)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>> {
        self.legacy.open_working_state(asset, bytes)
    }
    fn open_working_state_shared(
        &self,
        _: AssetId,
        bytes: Arc<Vec<u8>>,
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.source.lock().unwrap() = Some(Arc::downgrade(&bytes));
        self.legacy.root(bytes)
    }
}
fn asset() -> AssetId {
    SequenceIdGenerator::new(0x5a4e_d000).generate()
}
fn bytes(spare: bool) -> Vec<u8> {
    let source = b" { original bytes retained exactly } \n";
    let mut result = Vec::with_capacity(source.len() + if spare { 4096 } else { 0 });
    result.extend_from_slice(source);
    result
}
fn state(body: &ProjectDocumentBytes) -> &BytesState {
    body.working_state()
        .unwrap()
        .as_any()
        .unwrap()
        .downcast_ref()
        .unwrap()
}

#[test]
fn shared_baseline_keeps_one_buffer_and_releases_last_owner() {
    let adapter = Shared::new(Outcome::Ready);
    let input = bytes(false);
    assert_eq!(input.capacity(), input.len());
    let pointer = input.as_ptr();
    let expected = input.clone();
    let (body, _) = open_verified_baseline(&adapter, asset(), input, SCHEMA).unwrap();
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.legacy.calls.load(Ordering::SeqCst), 0);
    assert!(body.is_materialized());
    assert_eq!(body.as_ptr(), pointer);
    assert_eq!(state(&body).bytes.as_ptr(), pointer);
    let weak = adapter.source.lock().unwrap().as_ref().unwrap().clone();
    assert!(Arc::ptr_eq(&state(&body).bytes, &weak.upgrade().unwrap()));
    assert_eq!(body.materialize(expected.len()).unwrap(), expected);
    assert!(body.materialize(expected.len() - 1).is_err());
    assert_eq!(
        serde_json::to_vec(&body).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );
    assert_eq!(adapter.legacy.encoded.load(Ordering::SeqCst), 0);
    let independent = ProjectDocumentBytes::with_shared_baseline(
        body.working_state().unwrap().clone(),
        state(&body).bytes.clone(),
    );
    assert!(!body.ptr_eq(&independent));
    assert_ne!(body.root_identity(), independent.root_identity());
    assert_eq!(body.as_ptr(), independent.as_ptr());
    drop(independent);
    let mut encoded = state(&body).encode();
    encoded[0] ^= 1;
    assert_eq!(body.as_slice(), expected);
    let cloned = body.clone();
    assert!(body.ptr_eq(&cloned));
    assert_eq!(body.root_identity(), cloned.root_identity());
    drop(body);
    assert!(weak.upgrade().is_some());
    drop(cloned);
    assert!(weak.upgrade().is_none());
}

#[test]
fn default_shared_opener_delegates_original_borrowed_entry() {
    let adapter = Legacy::new(Outcome::Ready);
    let input = bytes(false);
    let pointer = input.as_ptr();
    let expected = input.clone();
    let (body, _) = open_verified_baseline(&adapter, asset(), input, SCHEMA).unwrap();
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    assert_eq!(body.as_ptr(), pointer);
    assert_ne!(state(&body).bytes.as_ptr(), pointer);
    assert_eq!(body.as_slice(), expected);
    assert_eq!(adapter.encoded.load(Ordering::SeqCst), 0);
}

#[test]
fn spare_capacity_preserves_original_entry_and_owned_baseline() {
    let adapter = Shared::new(Outcome::Ready);
    let input = bytes(true);
    let pointer = input.as_ptr();
    let capacity = input.capacity();
    assert!(capacity > input.len());
    let expected = input.clone();
    let (body, _) = open_verified_baseline(&adapter, asset(), input, SCHEMA).unwrap();
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    assert_eq!(adapter.legacy.calls.load(Ordering::SeqCst), 1);
    assert!(adapter.source.lock().unwrap().is_none());
    assert_eq!(body.as_ptr(), pointer);
    assert_eq!(body.capacity(), capacity);
    assert_eq!(body.as_slice(), expected);
}

#[test]
fn shared_open_preserves_missing_schema_and_domain_errors() {
    for outcome in [Outcome::Missing, Outcome::ForeignSchema, Outcome::Error] {
        for spare in [false, true] {
            let adapter = Shared::new(outcome);
            let error =
                open_verified_baseline(&adapter, asset(), bytes(spare), SCHEMA).unwrap_err();
            let expected = match outcome {
                Outcome::Missing => "persistent domain reducer missing",
                Outcome::ForeignSchema => "unsupported typed source topology",
                Outcome::Error => "original domain failure",
                Outcome::Ready => unreachable!(),
            };
            assert_eq!(error.message, expected);
            assert_eq!(adapter.calls.load(Ordering::SeqCst), usize::from(!spare));
            assert_eq!(
                adapter.legacy.calls.load(Ordering::SeqCst),
                usize::from(spare)
            );
        }
    }
}

#[test]
fn shared_metadata_is_prepaid_on_original_budget_before_open() {
    let input = bytes(false);
    let metadata = ProjectDocumentBytes::shared_baseline_allocation_upper();
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    reserve_shared_baseline(&input, &mut budget).unwrap();
    let after = budget.remaining_allowance();
    assert_eq!(before.work - after.work, metadata);
    assert_eq!(before.stage - after.stage, metadata);
    assert_eq!(before.resident - after.resident, metadata);
    assert_eq!(before.logical_io, after.logical_io);
    assert_eq!(before.visits, after.visits);
    let spare = bytes(true);
    reserve_shared_baseline(&spare, &mut budget).unwrap();
    let unchanged = budget.remaining_allowance();
    assert_eq!(after.work, unchanged.work);
    assert_eq!(after.stage, unchanged.stage);
    assert_eq!(after.resident, unchanged.resident);
    for axis in 0..3 {
        let adapter = Shared::new(Outcome::Ready);
        let mut budget = Budget::cold();
        let allowance = budget.remaining_allowance();
        match axis {
            0 => budget.work(allowance.work - metadata + 1).unwrap(),
            1 => budget.stage(allowance.stage - metadata + 1).unwrap(),
            _ => budget.resident(allowance.resident - metadata + 1).unwrap(),
        }
        let input = bytes(false);
        let error = reserve_shared_baseline(&input, &mut budget)
            .and_then(|()| open_verified_baseline(&adapter, asset(), input, SCHEMA))
            .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
        assert_eq!(adapter.legacy.calls.load(Ordering::SeqCst), 0);
    }
}
