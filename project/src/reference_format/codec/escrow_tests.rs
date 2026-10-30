//! Independent numeric conservation checks for one job's five-axis escrow.
//! The same cases execute as Native unit tests and wasm-bindgen tests.
use super::{Budget, BudgetAllowance, VisitPhase};

fn allowance(v: u64, io: u64, w: u64, s: u64, r: u64) -> BudgetAllowance {
    BudgetAllowance {
        visits: v,
        logical_io: io,
        work: w,
        stage: s,
        resident: r,
    }
}

fn owner() -> Budget {
    Budget::cold().take_allowance(10, 10, 10, 10, 10).unwrap()
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn every_insufficient_axis_is_atomic_and_never_calls_the_callback() {
    let upper = [
        allowance(11, 2, 3, 4, 5),
        allowance(2, 11, 3, 4, 5),
        allowance(2, 3, 11, 4, 5),
        allowance(2, 3, 4, 11, 5),
        allowance(2, 3, 4, 5, 11),
    ];
    for need in upper {
        let mut budget = owner();
        budget.phase(VisitPhase::Domain);
        budget.visit().unwrap();
        let before = budget.remaining_allowance();
        let attempts = budget.visit_attempts;
        let charged = budget.visit_charged;
        let exhausted = budget.visit_exhausted();
        let mut called = false;
        let result = budget.with_escrow(need, |_| {
            called = true;
            Ok(())
        });
        assert!(result.is_err());
        let diagnostic = result.err().unwrap().message;
        assert!(diagnostic.contains("synchronous domain escrow: job phase escrow unavailable"));
        assert!(diagnostic.contains("phase=Domain"));
        assert!(diagnostic.contains(&format!(
            "requested[visits,logical_io,work,stage,resident]={:?}",
            [
                need.visits,
                need.logical_io,
                need.work,
                need.stage,
                need.resident
            ],
        )));
        assert!(diagnostic.contains(&format!(
            "remaining[visits,logical_io,work,stage,resident]={:?}",
            [
                before.visits,
                before.logical_io,
                before.work,
                before.stage,
                before.resident
            ],
        )));
        assert!(!called);
        assert_eq!(budget.remaining_allowance(), before);
        assert_eq!(budget.visit_attempts, attempts);
        assert_eq!(budget.visit_charged, charged);
        assert_eq!(budget.visit_exhausted(), exhausted);
        assert!(matches!(budget.phase, VisitPhase::Domain));
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn callback_error_keeps_spent_units_and_merges_visit_diagnostics() {
    let mut budget = owner();
    budget.phase(VisitPhase::Domain);
    budget.visit().unwrap();
    let result = budget.with_escrow(allowance(2, 8, 8, 8, 8), |scope| {
        scope.visit()?;
        scope.visit()?;
        scope.io(2)?;
        scope.work(3)?;
        scope.stage(4)?;
        scope.resident(5)?;
        // This third attempt fails; it must still contribute to diagnostics.
        scope.visit()?;
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(budget.remaining_allowance(), allowance(7, 8, 7, 6, 5));
    assert_eq!(budget.visit_charged, 3);
    assert_eq!(budget.visit_attempts, [0, 4, 0, 0, 0, 0, 0, 0]);
    assert!(budget.visit_exhausted());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn nested_and_repeated_scopes_share_one_balance() {
    let mut budget = owner();
    budget
        .with_escrow(allowance(8, 8, 8, 8, 8), |outer| {
            outer.visit()?;
            outer.io(1)?;
            outer.work(1)?;
            outer.stage(1)?;
            outer.resident(1)?;
            outer.with_escrow(allowance(5, 5, 5, 5, 5), |inner| {
                inner.visit()?;
                inner.visit()?;
                inner.io(3)?;
                inner.work(4)?;
                inner.stage(2)?;
                inner.resident(1)?;
                Ok(())
            })?;
            let before = outer.remaining_allowance();
            let mut called = false;
            assert!(
                outer
                    .with_escrow(allowance(0, 0, 4, 0, 0), |_| {
                        called = true;
                        Ok(())
                    })
                    .is_err()
            );
            assert!(!called);
            assert_eq!(outer.remaining_allowance(), before);
            Ok(())
        })
        .unwrap();
    assert_eq!(budget.remaining_allowance(), allowance(7, 6, 5, 7, 8));
    assert_eq!(budget.visit_charged, 3);
    assert_eq!(budget.visit_attempts, [3, 0, 0, 0, 0, 0, 0, 0]);
    budget
        .with_escrow(allowance(4, 4, 4, 4, 4), |scope| {
            scope.visit()?;
            scope.io(2)?;
            scope.work(1)?;
            scope.stage(1)?;
            scope.resident(2)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(budget.remaining_allowance(), allowance(6, 4, 4, 6, 6));
    assert_eq!(budget.visit_charged, 4);
    assert_eq!(budget.visit_attempts, [4, 0, 0, 0, 0, 0, 0, 0]);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn exact_exhaustion_and_checked_allowance_overflow_do_not_recreate_budget() {
    let mut budget = Budget::cold().take_allowance(2, 3, 4, 5, 6).unwrap();
    budget
        .with_escrow(allowance(2, 3, 4, 5, 6), |scope| {
            scope.visit()?;
            scope.visit()?;
            scope.io(3)?;
            scope.work(4)?;
            scope.stage(5)?;
            scope.resident(6)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(budget.remaining_allowance(), allowance(0, 0, 0, 0, 0));
    assert_eq!(budget.visit_charged, 2);
    let mut called = false;
    assert!(
        budget
            .with_escrow(allowance(1, 0, 0, 0, 0), |_| {
                called = true;
                Ok(())
            })
            .is_err()
    );
    assert!(!called);
    assert_eq!(budget.remaining_allowance(), allowance(0, 0, 0, 0, 0));
    let max = allowance(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    for one in [
        allowance(1, 0, 0, 0, 0),
        allowance(0, 1, 0, 0, 0),
        allowance(0, 0, 1, 0, 0),
        allowance(0, 0, 0, 1, 0),
        allowance(0, 0, 0, 0, 1),
    ] {
        assert!(max.checked_add(one).is_err());
    }
    assert_eq!(budget.remaining_allowance(), allowance(0, 0, 0, 0, 0));
}
