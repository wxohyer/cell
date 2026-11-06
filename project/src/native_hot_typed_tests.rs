//! Independent native allocation accounting oracle; no persistent/cold proof is implied.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
const PEAK: u64 = 1 << 20;

#[derive(Clone, Copy)]
enum Output {
    Some,
    None,
    Empty,
    Error,
    HugeCapacity,
}
struct Root {
    references: Vec<crate::ProjectDomainAssetReference>,
    proven: bool,
    output: Output,
    calls: AtomicUsize,
}
fn diff(asset: db::AssetId, empty: bool) -> cell_semantics::SemanticDiff {
    cell_semantics::SemanticDiff {
        changes: if empty {
            vec![]
        } else {
            vec![cell_semantics::SemanticChange::PropertyChanged {
                target: cell_semantics::SemanticRef::persistent(
                    "qa.hot".parse().unwrap(),
                    *asset.as_raw(),
                ),
                property: "qa.value".parse().unwrap(),
                before: Some(cell_semantics::SemanticValue::Bool(false)),
                after: Some(cell_semantics::SemanticValue::Bool(true)),
            }]
        },
    }
}
impl crate::ProjectDomainWorkingState for Root {
    fn schema(&self) -> &str {
        "qa.hot"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        1
    }
    fn supports_native_hot_typed_settlement_for(
        &self,
        _: &cell_semantics::SemanticActionRequest,
    ) -> bool {
        self.proven
    }
    fn prepare_action(
        &self,
        asset: db::AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.output {
            Output::None => Ok(None),
            Output::Error => Err(ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "fixture producer failed",
            )),
            output => {
                let delta = if matches!(output, Output::HugeCapacity) {
                    serde_json::Value::String(String::with_capacity((PEAK + 1) as usize))
                } else {
                    serde_json::json!({"value":true})
                };
                Ok(Some(crate::ProjectDomainDeltaResult {
                    delta,
                    diff: diff(asset, matches!(output, Output::Empty)),
                    reverse_diff: diff(asset, matches!(output, Output::Empty)),
                }))
            }
        }
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        panic!("hot prepare must not transition")
    }
    fn encode(&self) -> Vec<u8> {
        panic!("hot prepare must not encode")
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &self.references
    }
}
struct Adapter {
    incremental: bool,
    reject: bool,
    validations: AtomicUsize,
}
impl crate::ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "qa.hot".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        unreachable!()
    }
    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        unreachable!()
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        panic!("no Full fallback")
    }
    fn supports_incremental_action(&self, _: &cell_semantics::SemanticActionRequest) -> bool {
        self.incremental
    }
    fn validate_persistent_action(
        &self,
        _: db::AssetId,
        _: &dyn crate::ProjectDomainWorkingState,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        self.validations.fetch_add(1, Ordering::SeqCst);
        if self.reject {
            Err(ProjectCommandError::new(
                crate::ProjectErrorCode::PermissionDenied,
                "fixture revocation",
            ))
        } else {
            Ok(())
        }
    }
}
fn fixture(
    output: Output,
    proven: bool,
) -> (
    Adapter,
    Root,
    db::AssetId,
    cell_semantics::SemanticActionRequest,
    crate::ProjectDomainPrepareContext,
) {
    let mut ids = SequenceIdGenerator::new(0x3dc907);
    let asset: db::AssetId = ids.generate();
    let action = cell_semantics::SemanticActionRequest {
        request_id: ids.generate(),
        target: cell_semantics::SemanticRef::persistent("qa.hot".parse().unwrap(), *asset.as_raw()),
        operation: "qa.hot".parse().unwrap(),
        arguments: Default::default(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let context = crate::ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        crate::ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    (
        Adapter {
            incremental: true,
            reject: false,
            validations: AtomicUsize::new(0),
        },
        Root {
            references: Vec::new(),
            proven,
            output,
            calls: AtomicUsize::new(0),
        },
        asset,
        action,
        context,
    )
}
fn upper() -> Option<crate::ProjectDomainTypedActionUpperBound> {
    Some(crate::ProjectDomainTypedActionUpperBound {
        work_units: PEAK,
        staged_bytes: PEAK,
        resident_bytes: PEAK,
    })
}
#[test]
fn hot_typed_success_settles_actual_retained_capacity_but_burns_work_and_stage() {
    let (a, r, id, q, c) = fixture(Output::Some, true);
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    let (result, qualified) = prepare_hot_typed(&a, id, &r, 0, &q, &c, upper(), &mut b).unwrap();
    assert!(qualified);
    let value = result.unwrap();
    let retained = size_of::<crate::ProjectDomainDeltaResult>() as u64
        + result_allocation::delta(&value.delta).unwrap().bytes
        + result_allocation::semantic_diff(&value.diff).unwrap().bytes
        + result_allocation::semantic_diff(&value.reverse_diff)
            .unwrap()
            .bytes;
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, PEAK);
    assert_eq!(before.stage - after.stage, PEAK);
    assert_eq!(before.resident - after.resident, retained);
    assert!(retained < PEAK);
    assert_eq!(r.calls.load(Ordering::SeqCst), 1);
    assert_eq!(a.validations.load(Ordering::SeqCst), 1);
}
#[test]
fn hot_typed_none_empty_and_unproven_results_keep_original_resident_burn() {
    for (output, proven) in [
        (Output::None, true),
        (Output::Empty, true),
        (Output::Some, false),
    ] {
        let (a, r, id, q, c) = fixture(output, proven);
        let mut b = refs::Budget::cold();
        let before = b.remaining_allowance();
        let (_, qualified) = prepare_hot_typed(&a, id, &r, 0, &q, &c, upper(), &mut b).unwrap();
        assert!(!qualified);
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, PEAK);
        assert_eq!(before.stage - after.stage, PEAK);
        assert_eq!(before.resident - after.resident, PEAK);
    }
}
#[test]
fn hot_typed_error_revocation_and_oversized_capacity_burn_original_peak() {
    for (output, reject) in [
        (Output::Error, false),
        (Output::Some, true),
        (Output::HugeCapacity, false),
    ] {
        let (mut a, r, id, q, c) = fixture(output, true);
        a.reject = reject;
        let mut b = refs::Budget::cold();
        let before = b.remaining_allowance();
        assert!(prepare_hot_typed(&a, id, &r, 0, &q, &c, upper(), &mut b).is_err());
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, PEAK);
        assert_eq!(before.stage - after.stage, PEAK);
        assert_eq!(before.resident - after.resident, PEAK);
        assert_eq!(r.calls.load(Ordering::SeqCst), usize::from(!reject));
    }
}
#[test]
fn hot_typed_original_peak_is_required_on_each_axis_before_validator_or_producer() {
    for axis in 0..3 {
        let (a, r, id, q, c) = fixture(Output::Some, true);
        let mut b = refs::Budget::cold();
        let left = b.remaining_allowance();
        match axis {
            0 => b.work(left.work - (PEAK - 1)).unwrap(),
            1 => b.stage(left.stage - (PEAK - 1)).unwrap(),
            _ => b.resident(left.resident - (PEAK - 1)).unwrap(),
        };
        assert!(prepare_hot_typed(&a, id, &r, 0, &q, &c, upper(), &mut b).is_err());
        assert_eq!(a.validations.load(Ordering::SeqCst), 0);
        assert_eq!(r.calls.load(Ordering::SeqCst), 0);
    }
}
#[test]
fn hot_typed_no_paid_a_and_unsupported_incremental_never_gain_settlement() {
    let (mut a, r, id, q, c) = fixture(Output::Some, true);
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    let (value, qualified) = prepare_hot_typed(&a, id, &r, 0, &q, &c, None, &mut b).unwrap();
    assert!(value.is_some());
    assert!(!qualified);
    assert_eq!(before, b.remaining_allowance());
    a.incremental = false;
    let before = b.remaining_allowance();
    let (value, qualified) = prepare_hot_typed(&a, id, &r, 0, &q, &c, upper(), &mut b).unwrap();
    assert!(value.is_none());
    assert!(!qualified);
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, PEAK);
    assert_eq!(before.stage - after.stage, PEAK);
    assert_eq!(before.resident - after.resident, PEAK);
    assert_eq!(r.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn hot_typed_core_wrapper_independently_pays_forward_capacity_label_and_references() {
    fn measured(
        forward_capacity: usize,
        label_len: usize,
        reference_count: usize,
    ) -> refs::BudgetAllowance {
        let (_, mut root, asset, action, context) = fixture(Output::Some, true);
        let mut ids = SequenceIdGenerator::new(0x3dc909);
        root.references = (0..reference_count)
            .map(|_| crate::ProjectDomainAssetReference {
                asset: ids.generate(),
                expected_kind: None,
                pinned_revision: None,
            })
            .collect();
        let mut changes = Vec::with_capacity(forward_capacity);
        changes.extend(diff(asset, false).changes);
        let applied = crate::ProjectDomainDeltaResult {
            delta: serde_json::json!({"value":true}),
            diff: cell_semantics::SemanticDiff { changes },
            reverse_diff: diff(asset, false),
        };
        let request = crate::ProjectSessionEditRequest {
            expected: context.source_cursor(),
            command: crate::ProjectCommandRequest {
                command_id: context.command_id(),
                expected_revision: crate::ProjectRevision::INITIAL,
                principal: cell_permission::PrincipalContext::new(ids.generate()),
                label: "x".repeat(label_len),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset,
                    request: action,
                },
            },
        };
        let profile = crate::ProjectDomainPersistenceDescriptor {
            canonical_codec: "qa.hot",
            canonical_version: 1,
            working_schema: "qa.hot",
            delta_version: 1,
            operations: &["qa.hot"],
            max_body_bytes: PEAK,
            max_delta_bytes: PEAK,
            max_paired_diff_bytes: PEAK,
        };
        let request_bytes = serde_json::to_vec(&request).unwrap().len() as u64;
        let mut b = refs::Budget::cold();
        let before = b.remaining_allowance();
        hot_typed_ownership::reserve(
            &applied,
            &request,
            &root,
            "qa.hot",
            profile,
            request_bytes,
            None,
            &mut b,
        )
        .unwrap();
        let after = b.remaining_allowance();
        refs::BudgetAllowance {
            work: before.work - after.work,
            stage: before.stage - after.stage,
            resident: before.resident - after.resident,
            ..Default::default()
        }
    }
    let base = measured(1, 8, 0);
    // The logical Delta and Diff member count are unchanged in each independent
    // comparison. Spare capacity, a long command label, and actual referenced
    // assets each enlarge a different Core-owned delivery/history allocation.
    for extra in [
        measured(128, 8, 0),
        measured(1, 16_384, 0),
        measured(1, 8, 128),
    ] {
        assert!(extra.work > base.work);
        assert!(extra.stage > base.stage);
        assert!(extra.resident > base.resident);
    }
}

struct QuoteRoot {
    scratch: u64,
    inner: Root,
    work: u64,
    upper_calls: AtomicUsize,
    transition_outcome: u8,
}
impl crate::ProjectDomainWorkingState for QuoteRoot {
    fn prepare_quote_scratch_upper(
        &self,
        _: &cell_semantics::SemanticActionRequest,
        _: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(self.scratch)
    }
    fn transition_quote_scratch_upper(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(self.scratch)
    }

    fn schema(&self) -> &str {
        "qa.quote"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        1
    }
    fn requires_prepare_input_budget_for(&self, _: &cell_semantics::SemanticActionRequest) -> bool {
        true
    }
    fn prepare_quote_work_upper(
        &self,
        _: &cell_semantics::SemanticActionRequest,
        _: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(self.work)
    }
    fn requires_transition_budget(&self) -> bool {
        true
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        Some(1024)
    }
    fn transition_quote_work_upper(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> Result<u64, ProjectCommandError> {
        Ok(self.work)
    }
    fn transition_budget_upper_bound(
        &self,
        _: &serde_json::Value,
        _: bool,
        _: u64,
    ) -> Result<Option<crate::ProjectDomainTransitionUpperBound>, ProjectCommandError> {
        self.upper_calls.fetch_add(1, Ordering::SeqCst);
        match self.transition_outcome {
            1 => Ok(None),
            2 => Err(ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "quote fixture rejection",
            )),
            _ => Ok(Some(crate::ProjectDomainTransitionUpperBound {
                peak: crate::ProjectDomainTypedActionUpperBound {
                    work_units: 11,
                    staged_bytes: 13,
                    resident_bytes: 17,
                },
                retained_resident_bytes: None,
            })),
        }
    }
    fn prepare_action(
        &self,
        a: db::AssetId,
        r: u64,
        q: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        self.inner.prepare_action(a, r, q)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        panic!("quote preflight must not run reducer")
    }
    fn encode(&self) -> Vec<u8> {
        panic!("quote must not encode")
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
struct QuoteAdapter {
    inner: Adapter,
    calls: AtomicUsize,
    outcome: u8,
}
impl crate::ProjectDomainAdapter for QuoteAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "qa.quote".parse().unwrap()
    }
    fn supports(&self, _: &db::AssetKind) -> bool {
        true
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        unreachable!()
    }
    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        panic!("quote must precede validator")
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        panic!("quote must precede producer")
    }
    fn supports_incremental_action(&self, _: &cell_semantics::SemanticActionRequest) -> bool {
        true
    }
    fn typed_action_upper_bound(
        &self,
        _: db::AssetId,
        _: &dyn crate::ProjectDomainWorkingState,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
        _: u64,
    ) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.outcome {
            1 => Ok(None),
            2 => Err(ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "A quote rejected",
            )),
            _ => Ok(upper()),
        }
    }
    fn validate_persistent_action(
        &self,
        a: db::AssetId,
        b: &dyn crate::ProjectDomainWorkingState,
        r: u64,
        q: &cell_semantics::SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        self.inner.validate_persistent_action(a, b, r, q)
    }
}
#[test]
fn hot_quote_source_work_is_prepaid_once_before_a_and_not_refunded_for_none_or_error() {
    for outcome in 0..3 {
        let (inner, root, id, q, _) = fixture(Output::Some, true);
        let a = QuoteAdapter {
            inner,
            calls: AtomicUsize::new(0),
            outcome,
        };
        let root = QuoteRoot {
            scratch: 0,
            inner: root,
            work: 4096,
            upper_calls: AtomicUsize::new(0),
            transition_outcome: 0,
        };
        let mut denied = refs::Budget::cold();
        denied
            .work(denied.remaining_allowance().work - 4095)
            .unwrap();
        assert!(typed_try_upper(&a, id, &root, 0, &q, 512, &mut denied).is_err());
        assert_eq!(a.calls.load(Ordering::SeqCst), 0);
        assert_eq!(a.inner.validations.load(Ordering::SeqCst), 0);
        assert_eq!(root.inner.calls.load(Ordering::SeqCst), 0);
        let mut b = refs::Budget::cold();
        let before = b.remaining_allowance();
        let result = typed_try_upper(&a, id, &root, 0, &q, 512, &mut b);
        assert_eq!(result.is_err(), outcome == 2);
        assert_eq!(a.calls.load(Ordering::SeqCst), 1);
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 4096);
        assert_eq!(before.stage, after.stage);
        assert_eq!(before.resident, after.resident);
    }
}
#[test]
fn transition_quote_source_work_is_prepaid_before_upper_and_not_refunded_on_none_or_error() {
    for outcome in 0..3 {
        for reverse in [false, true] {
            let (_, inner, _, _, _) = fixture(Output::Some, true);
            let root = QuoteRoot {
                scratch: 0,
                inner,
                work: 4096,
                upper_calls: AtomicUsize::new(0),
                transition_outcome: outcome,
            };
            let mut denied = refs::Budget::cold();
            denied
                .work(denied.remaining_allowance().work - 4095)
                .unwrap();
            assert!(
                crate::domain_preparation::transition_budget::reserve_transition(
                    &root,
                    &serde_json::json!({"value":true}),
                    reverse,
                    512,
                    &mut denied
                )
                .is_err()
            );
            assert_eq!(root.upper_calls.load(Ordering::SeqCst), 0);
            assert_eq!(root.inner.calls.load(Ordering::SeqCst), 0);
            let mut b = refs::Budget::cold();
            let before = b.remaining_allowance();
            let result = crate::domain_preparation::transition_budget::reserve_transition(
                &root,
                &serde_json::json!({"value":true}),
                reverse,
                512,
                &mut b,
            );
            assert_eq!(result.is_err(), outcome != 0);
            let after = b.remaining_allowance();
            assert_eq!(
                before.work - after.work,
                4096 + if outcome == 0 { 11 } else { 0 }
            );
            assert_eq!(
                before.stage - after.stage,
                if outcome == 0 { 13 } else { 0 }
            );
            assert_eq!(
                before.resident - after.resident,
                if outcome == 0 { 17 } else { 0 }
            );
            assert_eq!(root.upper_calls.load(Ordering::SeqCst), 1);
        }
    }
}
#[test]
fn default_legacy_source_quotes_preserve_original_no_prepare_or_transition_charge() {
    let (inner, root, id, q, _) = fixture(Output::Some, false);
    let a = QuoteAdapter {
        inner,
        calls: AtomicUsize::new(0),
        outcome: 0,
    };
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    assert!(
        typed_try_upper(&a, id, &root, 0, &q, 512, &mut b)
            .unwrap()
            .is_some()
    );
    assert_eq!(before, b.remaining_allowance());
    assert!(
        crate::domain_preparation::transition_budget::reserve_transition(
            &root,
            &serde_json::Value::Null,
            false,
            512,
            &mut b
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(before, b.remaining_allowance());
}

#[test]
fn a_quote_scratch_stage_and_temporary_resident_admit_before_visitor_and_settle_only_success() {
    for outcome in 0..3 {
        let (inner, root, id, q, _) = fixture(Output::Some, true);
        let a = QuoteAdapter {
            inner,
            calls: AtomicUsize::new(0),
            outcome,
        };
        let root = QuoteRoot {
            scratch: 1024,
            inner: root,
            work: 4096,
            upper_calls: AtomicUsize::new(0),
            transition_outcome: 0,
        };
        for axis in 0..2 {
            let mut b = refs::Budget::cold();
            let left = b.remaining_allowance();
            if axis == 0 {
                b.stage(left.stage - 1023).unwrap();
            } else {
                b.resident(left.resident - 1023).unwrap();
            }
            assert!(typed_try_upper(&a, id, &root, 0, &q, 512, &mut b).is_err());
            assert_eq!(a.calls.load(Ordering::SeqCst), 0);
            assert_eq!(a.inner.validations.load(Ordering::SeqCst), 0);
            assert_eq!(root.inner.calls.load(Ordering::SeqCst), 0);
        }
        let mut b = refs::Budget::cold();
        let before = b.remaining_allowance();
        let result = typed_try_upper(&a, id, &root, 0, &q, 512, &mut b);
        assert_eq!(result.is_err(), outcome == 2);
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 4096);
        assert_eq!(before.stage - after.stage, 1024);
        assert_eq!(
            before.resident - after.resident,
            if outcome == 2 { 1024 } else { 0 }
        );
        assert_eq!(a.calls.load(Ordering::SeqCst), 1);
    }
}
#[test]
fn transition_quote_scratch_is_required_before_both_directions_and_missing_upper_burns_scratch() {
    for outcome in 0..3 {
        for reverse in [false, true] {
            let (_, inner, _, _, _) = fixture(Output::Some, true);
            let root = QuoteRoot {
                scratch: 1024,
                inner,
                work: 4096,
                upper_calls: AtomicUsize::new(0),
                transition_outcome: outcome,
            };
            for axis in 0..2 {
                let mut b = refs::Budget::cold();
                let left = b.remaining_allowance();
                if axis == 0 {
                    b.stage(left.stage - 1023).unwrap();
                } else {
                    b.resident(left.resident - 1023).unwrap();
                }
                assert!(
                    crate::domain_preparation::transition_budget::reserve_transition(
                        &root,
                        &serde_json::Value::Null,
                        reverse,
                        512,
                        &mut b
                    )
                    .is_err()
                );
                assert_eq!(root.upper_calls.load(Ordering::SeqCst), 0);
            }
            let mut b = refs::Budget::cold();
            let before = b.remaining_allowance();
            let result = crate::domain_preparation::transition_budget::reserve_transition(
                &root,
                &serde_json::Value::Null,
                reverse,
                512,
                &mut b,
            );
            assert_eq!(result.is_err(), outcome != 0);
            let after = b.remaining_allowance();
            assert_eq!(
                before.work - after.work,
                4096 + if outcome == 0 { 11 } else { 0 }
            );
            assert_eq!(
                before.stage - after.stage,
                1024 + if outcome == 0 { 13 } else { 0 }
            );
            assert_eq!(
                before.resident - after.resident,
                if outcome == 0 { 17 } else { 1024 }
            );
            assert_eq!(root.upper_calls.load(Ordering::SeqCst), 1);
        }
    }
}
#[test]
fn optional_quote_can_decline_paid_domain_error_but_cannot_swallow_scratch_admission_error() {
    let (_, inner, _, q, _) = fixture(Output::Some, true);
    let root = QuoteRoot {
        scratch: 1024,
        inner,
        work: 4096,
        upper_calls: AtomicUsize::new(0),
        transition_outcome: 0,
    };
    let mut denied = refs::Budget::cold();
    denied
        .stage(denied.remaining_allowance().stage - 1023)
        .unwrap();
    assert!(
        scoped_typed_quote(
            &root,
            &q,
            512,
            &mut denied,
            || -> Result<(), ProjectCommandError> {
                panic!("admission must precede optional domain visitor")
            }
        )
        .is_err()
    );
    let mut b = refs::Budget::cold();
    let before = b.remaining_allowance();
    let outcome = scoped_typed_quote(
        &root,
        &q,
        512,
        &mut b,
        || -> Result<(), ProjectCommandError> {
            Err(ProjectCommandError::new(
                crate::ProjectErrorCode::Unsupported,
                "legitimate optional quote miss",
            ))
        },
    );
    assert!(
        outcome.unwrap().is_err(),
        "domain error is distinct from admission failure"
    );
    let after = b.remaining_allowance();
    assert_eq!(before.work - after.work, 4096);
    assert_eq!(before.stage - after.stage, 1024);
    assert_eq!(before.resident - after.resident, 1024);
}
