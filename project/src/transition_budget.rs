//! Optional accounting for a single immutable domain reducer invocation.
//! Root totals are admission facts; only newly allocated paths consume resident.
use std::sync::Arc;

use crate::reference_format::{Budget, BudgetAllowance, budget, invalid};
use crate::{ProjectCommandError, ProjectDomainTransitionUpperBound, ProjectDomainWorkingState};

// This is an explicit additional admission contract for opted-in typed roots.
// Reusing the original Cold total does not issue any allowance or promise that
// a complete cold replay closure fits in its remaining cumulative budget.
pub(crate) const TYPED_ROOT_RETAINED_MAX_BYTES: u64 = Budget::COLD_RESIDENT_BYTES;

/// A receipt for one prepaid invocation, never a second reducer or a budget pool.
#[cfg(test)]
pub(crate) struct TransitionReservation {
    _prepaid: (),
}

fn validate_root(root: &dyn ProjectDomainWorkingState) -> Result<(), ProjectCommandError> {
    let retained = root
        .retained_root_upper_bound()
        .ok_or_else(|| invalid("bounded transition retained root upper missing"))?;
    if retained > TYPED_ROOT_RETAINED_MAX_BYTES {
        return Err(budget(
            "bounded transition retained root upper exceeds typed root limit",
        ));
    }
    Ok(())
}

#[cfg(test)]
impl TransitionReservation {
    /// Call before installing the candidate produced by the already prepaid
    /// invocation. A rejected candidate does not restore any consumed allowance.
    pub(crate) fn validate_candidate(
        self,
        candidate: &dyn ProjectDomainWorkingState,
    ) -> Result<(), ProjectCommandError> {
        validate_root(candidate)
    }
}

fn preflight_transition(
    body: &dyn ProjectDomainWorkingState,
    delta: &serde_json::Value,
    reverse: bool,
    encoded_delta_bytes: u64,
    b: &mut Budget,
) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
    if !body.requires_transition_budget_for(delta) {
        return Ok(None);
    }
    // Quote-only Work always covers the input and any additional source reads.
    // Failure or a missing required quote cannot refund the accepted charge.
    let work = body.transition_quote_work_upper(delta, reverse, encoded_delta_bytes)?;
    let scratch = body.transition_quote_scratch_upper(delta, reverse, encoded_delta_bytes)?;
    let upper = super::with_quote(b, work.max(encoded_delta_bytes), scratch, || {
        body.transition_budget_upper_bound(delta, reverse, encoded_delta_bytes)?
            .ok_or_else(|| invalid("required transition upper missing"))
    })??;
    let peak = upper.peak;
    if peak.work_units > Budget::HOT_WORK_UNITS
        || peak.staged_bytes > Budget::HOT_STAGED_BYTES
        || peak.resident_bytes > Budget::HOT_RESIDENT_BYTES
    {
        return Err(budget("bounded transition exceeds original Hot profile"));
    }
    if upper
        .retained_resident_bytes
        .is_some_and(|retained| retained > peak.resident_bytes)
    {
        return Err(invalid(
            "bounded transition retained allocation exceeds peak",
        ));
    }
    validate_root(body)?;
    Ok(Some(upper))
}

#[cfg(test)]
pub(crate) fn reserve_transition(
    body: &dyn ProjectDomainWorkingState,
    delta: &serde_json::Value,
    reverse: bool,
    encoded_delta_bytes: u64,
    b: &mut Budget,
) -> Result<Option<TransitionReservation>, ProjectCommandError> {
    let Some(upper) = preflight_transition(body, delta, reverse, encoded_delta_bytes, b)? else {
        return Ok(None);
    };
    let peak = upper.peak;
    // The split reservation has no synchronous reducer scope to settle.
    super::charge(b, peak.work_units, peak.staged_bytes, peak.resident_bytes)?;
    Ok(Some(TransitionReservation { _prepaid: () }))
}

/// Forward alone needs its paid object encoding to discover the exact wire
/// length. Preserve decoder-before-encoding for legacy roots; required roots
/// encode, prepay, then run that same decoder before the original operation.
#[cfg(test)]
pub(crate) fn prepare_forward_transition<T>(
    body: &dyn ProjectDomainWorkingState,
    delta: &serde_json::Value,
    b: &mut Budget,
    encode: impl FnOnce(&mut Budget) -> Result<(T, u64), ProjectCommandError>,
    validate: impl FnOnce() -> Result<(), ProjectCommandError>,
) -> Result<(T, Option<TransitionReservation>), ProjectCommandError> {
    if !body.requires_transition_budget_for(delta) {
        validate()?;
        return encode(b).map(|(value, _)| (value, None));
    }
    let (value, length) = encode(b)?;
    let reservation = reserve_transition(body, delta, false, length, b)?;
    validate()?;
    Ok((value, reservation))
}

#[cfg(test)]
fn transition_with_budget(
    body: &dyn ProjectDomainWorkingState,
    delta: &serde_json::Value,
    reverse: bool,
    encoded_delta_bytes: u64,
    b: &mut Budget,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    transition_with_budget_and_validation(body, delta, reverse, encoded_delta_bytes, b, || Ok(()))
}

/// The persistent decoder may clone and validate a local payload. Its original
/// checks run after prepayment and before the one reducer invocation, including
/// when the working state keeps the legacy None accounting path.
pub(crate) fn transition_with_budget_and_validation(
    body: &dyn ProjectDomainWorkingState,
    delta: &serde_json::Value,
    reverse: bool,
    encoded_delta_bytes: u64,
    b: &mut Budget,
    validate: impl FnOnce() -> Result<(), ProjectCommandError>,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    let upper = preflight_transition(body, delta, reverse, encoded_delta_bytes, b)?;
    let run = || {
        validate()?;
        let candidate = body.transition(delta, reverse)?;
        if upper.is_some() {
            validate_root(candidate.as_ref())?;
        }
        Ok(candidate)
    };
    if let Some(upper) = upper {
        let peak = upper.peak;
        if let Some(retained) = upper.retained_resident_bytes {
            return super::escrow(
                b,
                BudgetAllowance {
                    work: peak.work_units,
                    stage: peak.staged_bytes,
                    resident: peak.resident_bytes,
                    visits: 0,
                    logical_io: 0,
                },
                |scope| {
                    let candidate = run()?;
                    super::charge(scope, peak.work_units, peak.staged_bytes, retained)?;
                    Ok(candidate)
                },
            );
        }
        super::charge(b, peak.work_units, peak.staged_bytes, peak.resident_bytes)?;
    }
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ProjectDomainAssetReference, ProjectDomainDeltaResult, ProjectDomainTypedActionUpperBound,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Root {
        required: bool,
        upper: Option<ProjectDomainTypedActionUpperBound>,
        retained: Option<u64>,
        candidate_retained: Option<u64>,
        retained_allocation: Option<u64>,
        fail: bool,
        upper_fail: bool,
        upper_calls: Arc<AtomicUsize>,
        transitions: Arc<AtomicUsize>,
    }
    impl Root {
        fn bounded() -> Self {
            Self {
                required: true,
                upper: Some(ProjectDomainTypedActionUpperBound {
                    work_units: 13,
                    staged_bytes: 17,
                    resident_bytes: 19,
                }),
                retained: Some(1024),
                candidate_retained: Some(2048),
                retained_allocation: None,
                fail: false,
                upper_fail: false,
                upper_calls: Arc::new(AtomicUsize::new(0)),
                transitions: Arc::new(AtomicUsize::new(0)),
            }
        }
    }
    impl ProjectDomainWorkingState for Root {
        fn schema(&self) -> &str {
            "qa.transition.v1"
        }
        fn encoded_size_upper_bound(&self) -> usize {
            1
        }
        fn prepare_action(
            &self,
            _: db::AssetId,
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
            Ok(None)
        }
        fn transition_upper_bound(
            &self,
            _: &serde_json::Value,
            _: bool,
            _: u64,
        ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
            assert!(self.required, "legacy root must not run upper hook");
            self.upper_calls.fetch_add(1, Ordering::SeqCst);
            if self.upper_fail {
                return Err(invalid("fixture upper failure"));
            }
            Ok(self.upper)
        }
        fn requires_transition_budget(&self) -> bool {
            self.required
        }
        fn transition_budget_upper_bound(
            &self,
            delta: &serde_json::Value,
            reverse: bool,
            bytes: u64,
        ) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
            Ok(self
                .transition_upper_bound(delta, reverse, bytes)?
                .map(|peak| ProjectDomainTransitionUpperBound {
                    peak,
                    retained_resident_bytes: self.retained_allocation,
                }))
        }
        fn retained_root_upper_bound(&self) -> Option<u64> {
            self.retained
        }
        fn transition(
            &self,
            _: &serde_json::Value,
            _: bool,
        ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
            self.transitions.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err(invalid("fixture transition failure"));
            }
            Ok(Arc::new(Self {
                retained: self.candidate_retained,
                ..Self::bounded()
            }))
        }
        fn encode(&self) -> Vec<u8> {
            panic!("transition accounting must not encode")
        }
        fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
            &[]
        }
    }

    struct SelectiveRoot(Root);
    impl ProjectDomainWorkingState for SelectiveRoot {
        fn schema(&self) -> &str {
            "qa.selective-transition.v1"
        }
        fn encoded_size_upper_bound(&self) -> usize {
            1
        }
        fn prepare_action(
            &self,
            _: db::AssetId,
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
            Ok(None)
        }
        fn requires_transition_budget_for(&self, delta: &serde_json::Value) -> bool {
            delta.get("kind").and_then(serde_json::Value::as_str) == Some("bounded")
        }
        fn requires_prepare_input_budget_for(
            &self,
            request: &cell_semantics::SemanticActionRequest,
        ) -> bool {
            request.operation.as_str() == "qa.scan"
        }
        fn transition_budget_upper_bound(
            &self,
            delta: &serde_json::Value,
            reverse: bool,
            bytes: u64,
        ) -> Result<Option<ProjectDomainTransitionUpperBound>, ProjectCommandError> {
            self.0.transition_budget_upper_bound(delta, reverse, bytes)
        }
        fn retained_root_upper_bound(&self) -> Option<u64> {
            self.0.retained_root_upper_bound()
        }
        fn transition(
            &self,
            delta: &serde_json::Value,
            reverse: bool,
        ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
            self.0.transition(delta, reverse)
        }
        fn encode(&self) -> Vec<u8> {
            panic!("selective accounting must not encode the author body")
        }
        fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
            &[]
        }
    }

    #[test]
    fn selective_delta_preserves_other_variants_and_prepays_every_bounded_axis() {
        let root = SelectiveRoot(Root::bounded());
        assert!(!root.requires_transition_budget());
        let mut unchanged = Budget::hot();
        let before = unchanged.remaining_allowance();
        transition_with_budget(
            &root,
            &serde_json::json!({"kind":"ordinary"}),
            false,
            7,
            &mut unchanged,
        )
        .unwrap();
        assert_eq!(unchanged.remaining_allowance(), before);
        assert_eq!(root.0.upper_calls.load(Ordering::SeqCst), 0);

        for axis in 0..3 {
            let root = SelectiveRoot(Root::bounded());
            let mut b = Budget::hot();
            let left = b.remaining_allowance();
            match axis {
                0 => b.work(left.work - 19).unwrap(),
                1 => b.stage(left.stage - 16).unwrap(),
                _ => b.resident(left.resident - 18).unwrap(),
            }
            let validations = AtomicUsize::new(0);
            let error = transition_with_budget_and_validation(
                &root,
                &serde_json::json!({"kind":"bounded"}),
                false,
                7,
                &mut b,
                || {
                    validations.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .err()
            .unwrap();
            assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            assert_eq!(validations.load(Ordering::SeqCst), 0);
            assert_eq!(root.0.transitions.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn selective_forward_validation_follows_input_and_peak_reservation() {
        let root = SelectiveRoot(Root::bounded());
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let (_, reservation) = prepare_forward_transition(
            &root,
            &serde_json::json!({"kind":"bounded"}),
            &mut b,
            |_| Ok(((), 7)),
            || {
                assert_eq!(root.0.upper_calls.load(Ordering::SeqCst), 1);
                assert_eq!(root.0.transitions.load(Ordering::SeqCst), 0);
                Ok(())
            },
        )
        .unwrap();
        assert!(reservation.is_some());
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 20);
        assert_eq!(before.stage - after.stage, 17);
        assert_eq!(before.resident - after.resident, 19);
    }

    #[test]
    fn absent_upper_keeps_existing_transition_and_all_allowances() {
        let mut root = Root::bounded();
        root.required = false;
        root.upper = None;
        root.retained = None;
        root.candidate_retained = None;
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        transition_with_budget(&root, &serde_json::Value::Null, false, u64::MAX, &mut b).unwrap();
        assert_eq!(b.remaining_allowance(), before);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn each_insufficient_axis_rejects_before_transition() {
        for axis in 0..3 {
            let root = Root::bounded();
            let mut b = Budget::hot();
            let left = b.remaining_allowance();
            match axis {
                0 => b.work(left.work - 5).unwrap(),
                1 => b.stage(left.stage - 16).unwrap(),
                _ => b.resident(left.resident - 18).unwrap(),
            }
            let error = transition_with_budget(&root, &serde_json::Value::Null, false, 7, &mut b)
                .err()
                .unwrap();
            assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn failed_reducer_does_not_refund_prepaid_paths() {
        let mut root = Root::bounded();
        root.fail = true;
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        assert!(transition_with_budget(&root, &serde_json::Value::Null, true, 7, &mut b).is_err());
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 20);
        assert_eq!(before.stage - after.stage, 17);
        assert_eq!(before.resident - after.resident, 19);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn synchronous_success_settles_only_retained_resident_after_peak_admission() {
        let mut root = Root::bounded();
        root.retained_allocation = Some(4);
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        for _ in 0..2 {
            transition_with_budget(&root, &serde_json::Value::Null, false, 7, &mut b).unwrap();
        }
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 40);
        assert_eq!(before.stage - after.stage, 34);
        assert_eq!(before.resident - after.resident, 8);
        assert_eq!(root.upper_calls.load(Ordering::SeqCst), 2);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 2);

        b.resident(after.resident - 18).unwrap();
        let error = transition_with_budget_and_validation(
            &root,
            &serde_json::Value::Null,
            false,
            7,
            &mut b,
            || panic!("retained capacity alone must not admit the decoder"),
        )
        .err()
        .unwrap();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(b.remaining_allowance().resident, 18);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn synchronous_decoder_reducer_and_candidate_errors_burn_the_entire_peak() {
        for failure in 0..3 {
            let mut root = Root::bounded();
            root.retained_allocation = Some(4);
            root.fail = failure == 1;
            if failure == 2 {
                root.candidate_retained = None;
            }
            let mut b = Budget::cold();
            let before = b.remaining_allowance();
            assert!(
                transition_with_budget_and_validation(
                    &root,
                    &serde_json::Value::Null,
                    false,
                    7,
                    &mut b,
                    || if failure == 0 {
                        Err(invalid("decoder failure"))
                    } else {
                        Ok(())
                    },
                )
                .is_err()
            );
            let after = b.remaining_allowance();
            assert_eq!(before.work - after.work, 20);
            assert_eq!(before.stage - after.stage, 17);
            assert_eq!(before.resident - after.resident, 19);
            assert_eq!(
                root.transitions.load(Ordering::SeqCst),
                usize::from(failure != 0)
            );
        }
    }

    #[test]
    fn split_reservation_consumes_peak_and_invalid_retained_bound_never_runs() {
        let mut root = Root::bounded();
        root.retained_allocation = Some(4);
        let mut b = Budget::cold();
        let before = b.remaining_allowance();
        assert!(
            reserve_transition(&root, &serde_json::Value::Null, false, 7, &mut b)
                .unwrap()
                .is_some()
        );
        assert_eq!(before.resident - b.remaining_allowance().resident, 19);
        root.retained_allocation = Some(20);
        let before = b.remaining_allowance();
        let error = transition_with_budget_and_validation(
            &root,
            &serde_json::Value::Null,
            false,
            7,
            &mut b,
            || panic!("invalid retained bound must not run the decoder"),
        )
        .err()
        .unwrap();
        assert_eq!(
            error.message,
            "bounded transition retained allocation exceeds peak"
        );
        assert_eq!(before.work - b.remaining_allowance().work, 7);
        assert_eq!(before.resident, b.remaining_allowance().resident);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn missing_or_excessive_candidate_root_is_not_returned() {
        for retained in [None, Some(TYPED_ROOT_RETAINED_MAX_BYTES + 1)] {
            let mut root = Root::bounded();
            root.candidate_retained = retained;
            let mut b = Budget::hot();
            let before = b.remaining_allowance();
            assert!(
                transition_with_budget(&root, &serde_json::Value::Null, false, 7, &mut b).is_err()
            );
            assert_eq!(before.resident - b.remaining_allowance().resident, 19);
            assert_eq!(root.transitions.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn reservation_executes_nothing_and_charges_only_new_paths() {
        let root = Root::bounded();
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let receipt = reserve_transition(&root, &serde_json::Value::Null, false, 7, &mut b)
            .unwrap()
            .unwrap();
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        // Mirrors forward preparation: the operation owns the single reducer
        // invocation; the prepaid receipt only validates its returned candidate.
        let candidate = root.transition(&serde_json::Value::Null, false).unwrap();
        receipt.validate_candidate(candidate.as_ref()).unwrap();
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 20);
        assert_eq!(before.stage - after.stage, 17);
        assert_eq!(before.resident - after.resident, 19);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn root_above_hot_limit_is_admitted_without_charging_shared_root_again() {
        let mut root = Root::bounded();
        root.retained = Some(Budget::HOT_RESIDENT_BYTES + 1);
        root.candidate_retained = Some(TYPED_ROOT_RETAINED_MAX_BYTES);
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        transition_with_budget(&root, &serde_json::Value::Null, false, 7, &mut b).unwrap();
        assert_eq!(before.resident - b.remaining_allowance().resident, 19);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn missing_or_excessive_current_root_rejects_before_transition() {
        for retained in [None, Some(TYPED_ROOT_RETAINED_MAX_BYTES + 1)] {
            let mut root = Root::bounded();
            root.retained = retained;
            let mut b = Budget::hot();
            assert!(
                transition_with_budget(&root, &serde_json::Value::Null, false, 7, &mut b).is_err()
            );
            assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn cold_pool_does_not_expand_single_transition_hot_profile() {
        for axis in 0..3 {
            let mut root = Root::bounded();
            let upper = root.upper.as_mut().unwrap();
            match axis {
                0 => upper.work_units = Budget::HOT_WORK_UNITS + 1,
                1 => upper.staged_bytes = Budget::HOT_STAGED_BYTES + 1,
                _ => upper.resident_bytes = Budget::HOT_RESIDENT_BYTES + 1,
            }
            let mut b = Budget::cold();
            let error = transition_with_budget(&root, &serde_json::Value::Null, false, 7, &mut b)
                .err()
                .unwrap();
            assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn decoder_failure_is_after_prepayment_and_before_transition() {
        let root = Root::bounded();
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let error = transition_with_budget_and_validation(
            &root,
            &serde_json::Value::Null,
            false,
            7,
            &mut b,
            || Err(invalid("original decoder failure")),
        )
        .err()
        .unwrap();
        assert_eq!(error.message, "original decoder failure");
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 20);
        assert_eq!(before.stage - after.stage, 17);
        assert_eq!(before.resident - after.resident, 19);
    }

    #[test]
    fn unbounded_decoder_keeps_its_error_and_original_allowance() {
        let mut root = Root::bounded();
        root.required = false;
        root.upper = None;
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let error = transition_with_budget_and_validation(
            &root,
            &serde_json::Value::Null,
            false,
            u64::MAX,
            &mut b,
            || Err(invalid("original decoder failure")),
        )
        .err()
        .unwrap();
        assert_eq!(error.message, "original decoder failure");
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        assert_eq!(b.remaining_allowance(), before);
    }

    #[test]
    fn insufficient_preflight_does_not_run_decoder() {
        let root = Root::bounded();
        let mut b = Budget::hot();
        b.resident(b.remaining_allowance().resident - 18).unwrap();
        assert!(
            transition_with_budget_and_validation(
                &root,
                &serde_json::Value::Null,
                false,
                7,
                &mut b,
                || panic!("decoder must run only after prepayment"),
            )
            .is_err()
        );
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn required_transition_missing_upper_cannot_fall_back() {
        let mut root = Root::bounded();
        root.upper = None;
        let mut b = Budget::hot();
        let error = transition_with_budget_and_validation(
            &root,
            &serde_json::Value::Null,
            false,
            7,
            &mut b,
            || panic!("missing required upper must reject before decoder"),
        )
        .err()
        .unwrap();
        assert_eq!(error.message, "required transition upper missing");
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn legacy_invalid_forward_runs_original_decoder_without_put() {
        let mut root = Root::bounded();
        root.required = false;
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let error = prepare_forward_transition::<()>(
            &root,
            &serde_json::Value::Null,
            &mut b,
            |_| panic!("legacy invalid delta must not encode or put"),
            || Err(invalid("original decoder failure")),
        )
        .err()
        .unwrap();
        assert_eq!(error.message, "original decoder failure");
        assert_eq!(b.remaining_allowance(), before);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn required_forward_missing_upper_rejects_after_paid_put_before_decoder() {
        let mut root = Root::bounded();
        root.upper = None;
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let error = prepare_forward_transition(
            &root,
            &serde_json::Value::Null,
            &mut b,
            |b| {
                b.work(3)?;
                Ok(((), 7))
            },
            || panic!("missing upper must not run decoder"),
        )
        .err()
        .unwrap();
        assert_eq!(error.message, "required transition upper missing");
        assert_eq!(before.work - b.remaining_allowance().work, 10);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn required_forward_insufficient_preflight_rejects_before_decoder_or_transition() {
        let root = Root::bounded();
        let mut b = Budget::hot();
        b.resident(b.remaining_allowance().resident - 18).unwrap();
        let result = prepare_forward_transition(
            &root,
            &serde_json::Value::Null,
            &mut b,
            |b| {
                b.work(3)?;
                Ok(((), 7))
            },
            || panic!("insufficient preflight must not run decoder"),
        );
        assert!(result.is_err());
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn input_scan_unaffordable_does_not_call_upper() {
        let root = Root::bounded();
        let mut b = Budget::hot();
        b.work(b.remaining_allowance().work - 6).unwrap();
        let error = reserve_transition(&root, &serde_json::Value::Null, false, 7, &mut b)
            .err()
            .unwrap();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(root.upper_calls.load(Ordering::SeqCst), 0);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn failed_upper_does_not_refund_input_scan() {
        let mut root = Root::bounded();
        root.upper_fail = true;
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let error = reserve_transition(&root, &serde_json::Value::Null, false, 7, &mut b)
            .err()
            .unwrap();
        assert_eq!(error.message, "fixture upper failure");
        assert_eq!(root.upper_calls.load(Ordering::SeqCst), 1);
        assert_eq!(root.transitions.load(Ordering::SeqCst), 0);
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 7);
        assert_eq!(before.stage, after.stage);
        assert_eq!(before.resident, after.resident);
    }

    struct PrepareAdapter(AtomicUsize);
    impl crate::ProjectDomainAdapter for PrepareAdapter {
        fn domain(&self) -> cell_semantics::SemanticName {
            "qa.scan".parse().unwrap()
        }
        fn supports(&self, _: &db::AssetKind) -> bool {
            true
        }
        fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            unreachable!("input scan fixture")
        }
        fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
            unreachable!("input scan fixture")
        }
        fn apply_action(
            &self,
            _: db::AssetId,
            _: &[u8],
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
            unreachable!("input scan fixture")
        }
        fn typed_action_upper_bound(
            &self,
            _: db::AssetId,
            _: &dyn ProjectDomainWorkingState,
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
            _: u64,
        ) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(invalid("fixture prepare upper failure"))
        }
    }

    #[test]
    fn prepare_input_scan_is_paid_before_upper_and_failure_is_not_refunded() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(0x3dc901);
        let asset: db::AssetId = ids.generate();
        let request = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "qa.scan".parse().unwrap(),
                *asset.as_raw(),
            ),
            operation: "qa.scan".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(0),
            dry_run: false,
        };
        for (required, input_left, expected_calls, expected_charge) in
            [(true, 6, 0, 0), (true, 70, 1, 7), (false, 0, 1, 0)]
        {
            let mut root = Root::bounded();
            root.required = required;
            let adapter = PrepareAdapter(AtomicUsize::new(0));
            let mut b = Budget::hot();
            b.work(b.remaining_allowance().work - input_left).unwrap();
            let before = b.remaining_allowance();
            let error = crate::history::reference_domain_full::reserve_typed_try(
                &adapter, asset, &root, 0, &request, 7, &mut b,
            )
            .err()
            .unwrap();
            assert_eq!(adapter.0.load(Ordering::SeqCst), expected_calls);
            if expected_calls == 0 {
                assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            } else {
                assert_eq!(error.message, "fixture prepare upper failure");
            }
            let after = b.remaining_allowance();
            assert_eq!(before.work - after.work, expected_charge);
            assert_eq!(before.stage, after.stage);
            assert_eq!(before.resident, after.resident);
        }
        // A root can opt in for a new request family while preserving the
        // root-wide false contract used by its other reducers and reuse gates.
        for (input_left, expected_calls, expected_charge) in [(6, 0, 0), (70, 1, 7)] {
            let root = SelectiveRoot(Root::bounded());
            assert!(!root.requires_transition_budget());
            let adapter = PrepareAdapter(AtomicUsize::new(0));
            let mut b = Budget::hot();
            b.work(b.remaining_allowance().work - input_left).unwrap();
            let before = b.remaining_allowance();
            let error = crate::history::reference_domain_full::reserve_typed_try(
                &adapter, asset, &root, 0, &request, 7, &mut b,
            )
            .err()
            .unwrap();
            assert_eq!(adapter.0.load(Ordering::SeqCst), expected_calls);
            if expected_calls == 0 {
                assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            }
            assert_eq!(before.work - b.remaining_allowance().work, expected_charge);
            assert_eq!(before.stage, b.remaining_allowance().stage);
            assert_eq!(before.resident, b.remaining_allowance().resident);
        }
    }
}
