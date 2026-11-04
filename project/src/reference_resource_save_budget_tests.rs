//! Actual canonical helper calls with independent input/output ownership bounds.
//! Temporary native workspace remains on the original Work and Stage axes.
use super::canonical_typed_body;
use crate::reference_format::Budget;
use crate::{
    ProjectCommandError, ProjectDocumentBytes, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainAssetReference, ProjectDomainDeltaResult, ProjectDomainPersistenceDescriptor,
    ProjectDomainWorkingState, ProjectErrorCode,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticActionRequest, SemanticName};
use db::{AssetId, AssetKind};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const BOUND: usize = 64;
const CAPACITY: usize = 2 * BOUND + 128;
const RESIDENT: u64 = (BOUND + CAPACITY) as u64;
const WORKSPACE: u64 = 16 * BOUND as u64 + 65536;
const SCHEMA: &str = "qa.canonical.working";

#[derive(Default)]
struct Calls {
    encode: AtomicUsize,
    validate: AtomicUsize,
    canonical: AtomicUsize,
}

struct Root {
    output_len: usize,
    calls: Arc<Calls>,
}
impl ProjectDomainWorkingState for Root {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn encoded_size_upper_bound(&self) -> usize {
        BOUND
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        panic!("canonical helper must not prepare an edit")
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        panic!("canonical helper must not apply an edit")
    }
    fn encode(&self) -> Vec<u8> {
        self.calls.encode.fetch_add(1, Ordering::SeqCst);
        vec![b'x'; self.output_len]
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
}

struct Adapter {
    capacity: usize,
    calls: Arc<Calls>,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> SemanticName {
        "qa.canonical".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        panic!("canonical helper must not create an asset")
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        panic!("canonical helper must not dispatch an edit")
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: "qa.canonical",
            canonical_version: 1,
            working_schema: SCHEMA,
            delta_version: 1,
            operations: &[],
            max_body_bytes: 4096,
            max_delta_bytes: 4096,
            max_paired_diff_bytes: 4096,
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.calls.validate.fetch_add(1, Ordering::SeqCst);
        assert!(!bytes.is_empty() && bytes.iter().all(|byte| *byte == b'x'));
        Ok(())
    }
    fn canonical_image_bytes(
        &self,
        _: AssetId,
        source: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.calls.canonical.fetch_add(1, Ordering::SeqCst);
        let mut result = Vec::with_capacity(self.capacity);
        result.extend_from_slice(source);
        assert_eq!(result.capacity(), self.capacity);
        Ok(result)
    }
}

fn fixture(
    output_len: usize,
    capacity: usize,
) -> (AssetId, ProjectDocumentBytes, Adapter, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    let body = ProjectDocumentBytes::from_working_state(Arc::new(Root {
        output_len,
        calls: calls.clone(),
    }));
    let adapter = Adapter {
        capacity,
        calls: calls.clone(),
    };
    let owner = SequenceIdGenerator::new(0x52ca92).generate();
    (owner, body, adapter, calls)
}

#[test]
fn canonical_typed_resident_bound_preserves_work_stage_and_actual_charges() {
    let (owner, body, adapter, calls) = fixture(BOUND, CAPACITY);
    let total_resident = (BOUND + 2 * CAPACITY) as u64;
    let mut budget = Budget::cold()
        .take_allowance(7, 11, WORKSPACE * 6, WORKSPACE * 2, total_resident)
        .unwrap();
    let before = budget.remaining_allowance();
    assert!(
        before.resident < WORKSPACE,
        "the old conflated escrow must fail"
    );
    for round in 0..2 {
        let previous = budget.remaining_allowance();
        let actual = canonical_typed_body(&adapter, owner, &body, &mut budget).unwrap();
        assert_eq!(actual, vec![b'x'; BOUND]);
        assert_eq!(actual.capacity(), CAPACITY);
        assert_eq!(
            previous.resident - budget.remaining_allowance().resident,
            if round == 0 {
                RESIDENT
            } else {
                CAPACITY as u64
            }
        );
    }
    assert_eq!(calls.encode.load(Ordering::SeqCst), 1);
    assert_eq!(calls.canonical.load(Ordering::SeqCst), 2);
    assert_eq!(calls.validate.load(Ordering::SeqCst), 4);
    let after = budget.remaining_allowance();
    assert_eq!(before.work - after.work, (8 * BOUND) as u64);
    assert_eq!(
        before.stage - after.stage,
        (2 * BOUND + 4 * CAPACITY) as u64
    );
    assert_eq!(before.resident - after.resident, total_resident);
    assert_eq!((after.visits, after.logical_io, after.resident), (7, 11, 0));
    let error = canonical_typed_body(&adapter, owner, &body, &mut budget).unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
    assert_eq!(calls.canonical.load(Ordering::SeqCst), 2);
    assert_eq!(
        budget.remaining_allowance(),
        after,
        "no reset or partial admission"
    );
}

#[test]
fn canonical_typed_borrowed_input_keeps_output_budget_and_new_roots_pay_input() {
    let (owner, body, adapter, calls) = fixture(BOUND, CAPACITY);
    body.materialize(BOUND).unwrap();
    let borrowed = body.clone();
    assert!(body.ptr_eq(&borrowed));
    let mut output_only = Budget::cold()
        .take_allowance(7, 11, WORKSPACE * 3, WORKSPACE, CAPACITY as u64)
        .unwrap();
    let actual = canonical_typed_body(&adapter, owner, &borrowed, &mut output_only).unwrap();
    assert_eq!(actual, vec![b'x'; BOUND]);
    assert_eq!(actual.capacity(), CAPACITY);
    assert_eq!(output_only.remaining_allowance().resident, 0);
    assert_eq!(calls.encode.load(Ordering::SeqCst), 1);
    assert_eq!(calls.canonical.load(Ordering::SeqCst), 1);
    assert_eq!(calls.validate.load(Ordering::SeqCst), 2);

    // The same typed root and bytes do not share another Body's OnceLock.
    let fresh = ProjectDocumentBytes::from_working_state(body.working_state().unwrap().clone());
    assert!(!fresh.ptr_eq(&body));
    assert!(!fresh.is_materialized());
    for (source, resident) in [(&borrowed, CAPACITY as u64 - 1), (&fresh, CAPACITY as u64)] {
        let mut budget = Budget::cold()
            .take_allowance(7, 11, WORKSPACE * 3, WORKSPACE, resident)
            .unwrap();
        let before = budget.remaining_allowance();
        let error = canonical_typed_body(&adapter, owner, source, &mut budget).unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        assert!(error.message.contains("synchronous domain escrow"));
        assert_eq!(budget.remaining_allowance(), before);
        assert_eq!(calls.encode.load(Ordering::SeqCst), 1);
        assert_eq!(calls.canonical.load(Ordering::SeqCst), 1);
        assert_eq!(calls.validate.load(Ordering::SeqCst), 2);
    }
    assert!(!fresh.is_materialized());
    let mut fresh_budget = Budget::cold()
        .take_allowance(7, 11, WORKSPACE * 3, WORKSPACE, RESIDENT)
        .unwrap();
    let actual = canonical_typed_body(&adapter, owner, &fresh, &mut fresh_budget).unwrap();
    assert_eq!(actual, vec![b'x'; BOUND]);
    assert_eq!(actual.capacity(), CAPACITY);
    assert_eq!(fresh_budget.remaining_allowance().resident, 0);
    assert_eq!(calls.encode.load(Ordering::SeqCst), 2);
    assert_eq!(calls.canonical.load(Ordering::SeqCst), 2);
    assert_eq!(calls.validate.load(Ordering::SeqCst), 4);
}

#[test]
fn canonical_typed_each_insufficient_axis_rejects_before_encoding() {
    for axis in 0..3 {
        let (owner, body, adapter, calls) = fixture(BOUND, CAPACITY);
        let mut available = [WORKSPACE * 3, WORKSPACE, RESIDENT];
        available[axis] -= 1;
        let mut budget = Budget::cold()
            .take_allowance(7, 11, available[0], available[1], available[2])
            .unwrap();
        let before = budget.remaining_allowance();
        let error = canonical_typed_body(&adapter, owner, &body, &mut budget).unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded, "axis {axis}");
        assert!(error.message.contains("synchronous domain escrow"));
        assert_eq!(calls.encode.load(Ordering::SeqCst), 0);
        assert_eq!(calls.canonical.load(Ordering::SeqCst), 0);
        assert_eq!(calls.validate.load(Ordering::SeqCst), 0);
        assert!(!body.is_materialized());
        assert_eq!(budget.remaining_allowance(), before);
    }
}

#[test]
fn canonical_typed_rejects_source_encoder_exceeding_its_own_bound() {
    let (owner, body, adapter, calls) = fixture(BOUND + 1, CAPACITY);
    let mut budget = Budget::cold()
        .take_allowance(7, 11, WORKSPACE * 3, WORKSPACE, RESIDENT)
        .unwrap();
    let error = canonical_typed_body(&adapter, owner, &body, &mut budget).unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
    assert!(
        error
            .message
            .contains("document encoder exceeded its declared byte bound")
    );
    assert_eq!(calls.encode.load(Ordering::SeqCst), 1);
    assert_eq!(calls.canonical.load(Ordering::SeqCst), 0);
    assert_eq!(calls.validate.load(Ordering::SeqCst), 0);
}

#[test]
fn canonical_typed_rejects_output_capacity_without_refunding_spent_input() {
    let (owner, body, adapter, calls) = fixture(BOUND, CAPACITY + 1);
    let mut budget = Budget::cold()
        .take_allowance(7, 11, WORKSPACE * 3, WORKSPACE, RESIDENT)
        .unwrap();
    let before = budget.remaining_allowance();
    let error = canonical_typed_body(&adapter, owner, &body, &mut budget).unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
    assert!(
        error
            .message
            .contains("canonical result violates actual typed length/capacity bound")
    );
    assert_eq!(calls.canonical.load(Ordering::SeqCst), 1);
    assert_eq!(calls.validate.load(Ordering::SeqCst), 2);
    let after = budget.remaining_allowance();
    assert_eq!(before.work - after.work, (3 * BOUND) as u64);
    assert_eq!(before.stage - after.stage, BOUND as u64);
    assert_eq!(before.resident - after.resident, BOUND as u64);
}
