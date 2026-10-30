//! Native DEBUG有限费用诊断；默认关闭，显式env或测试Guard才启用。
//! 只记录静态源码位置与计数，无额度、作者、存储或运行状态影响。
use super::{Role, VisitPhase};
use std::{cell::RefCell, collections::BTreeMap, panic::Location};
#[derive(Default)]
struct Charge {
    calls: u64,
    requested: u128,
    admitted: u128,
    maximum: u64,
}
type Charges = BTreeMap<(&'static str, u32), Charge>;
type Decodes = BTreeMap<(Role, &'static str), Charge>;
struct Slot {
    checked_env: bool,
    #[cfg(test)]
    guarded: bool,
    charges: Option<Charges>,
    stages: Option<Charges>,
    decodes: Option<Decodes>,
}
thread_local! {
    static TRACE: RefCell<Slot> = const { RefCell::new(Slot { checked_env: false, #[cfg(test)] guarded: false, charges: None, stages: None, decodes: None }) };
}
fn enable(slot: &mut Slot) {
    if !slot.checked_env {
        slot.checked_env = true;
        #[cfg(debug_assertions)]
        if std::env::var_os("CELL_REFERENCE_BUDGET_TRACE").as_deref()
            == Some(std::ffi::OsStr::new("1"))
        {
            slot.charges = Some(BTreeMap::new());
            slot.stages = Some(BTreeMap::new());
            slot.decodes = Some(BTreeMap::new());
        }
    }
}
#[cfg(test)]
pub(crate) struct Guard;
#[cfg(test)]
pub(crate) fn begin() -> Guard {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        assert!(!trace.guarded, "resident diagnostic must not nest");
        trace.checked_env = true;
        trace.guarded = true;
        trace.charges = Some(BTreeMap::new());
        trace.stages = Some(BTreeMap::new());
        trace.decodes = Some(BTreeMap::new());
    });
    Guard
}
#[cfg(test)]
impl Drop for Guard {
    fn drop(&mut self) {
        TRACE.with(|trace| {
            let mut trace = trace.borrow_mut();
            trace.charges = None;
            trace.stages = None;
            trace.decodes = None;
            trace.guarded = false;
        });
    }
}
/// 只记录编译期类型名、固定Role与数值，不保留任何JSON、项目或请求正文。
pub(crate) fn record_decode(label: &'static str, role: Role, requested: u64, remaining: u64) {
    TRACE.with(|trace| {
        let mut slot = trace.borrow_mut();
        enable(&mut slot);
        let Some(decodes) = slot.decodes.as_mut() else { return };
        let mut key = (role, label);
        if !decodes.contains_key(&key) && decodes.len() >= 127 {
            key = (Role::RawBody, "other-decode-types");
        }
        let charge = decodes.entry(key).or_default();
        charge.calls = charge.calls.saturating_add(1);
        charge.requested = charge.requested.saturating_add(u128::from(requested));
        if requested <= remaining {
            charge.admitted = charge.admitted.saturating_add(u128::from(requested));
        }
        charge.maximum = charge.maximum.max(requested);
        if requested > remaining {
            let mut rows = decodes.iter().collect::<Vec<_>>();
            rows.sort_unstable_by_key(|(_, charge)| std::cmp::Reverse(charge.admitted));
            for ((role, label), charge) in rows.into_iter().take(24) {
                eprintln!(
                    "DECODE_TYPE_CHARGE role={role:?} type={label} calls={} requested={} admitted={} max={}",
                    charge.calls, charge.requested, charge.admitted, charge.maximum
                );
            }
        }
    });
}
pub(crate) fn record(requested: u64, remaining: u64, caller: &'static Location<'static>) {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        enable(&mut trace);
        let Some(trace) = trace.charges.as_mut() else {
            return;
        };
        record_into(trace, requested, remaining, (caller.file(), caller.line()));
        if requested > remaining {
            eprintln!(
                "RESIDENT_FAIL caller={}:{} requested={requested} remaining={remaining}",
                caller.file(),
                caller.line()
            );
            report(trace);
        }
    });
}
fn record_into(trace: &mut Charges, requested: u64, remaining: u64, mut key: (&'static str, u32)) {
    if !trace.contains_key(&key) && trace.len() >= 127 {
        key = ("other-call-sites", 0);
    }
    let charge = trace.entry(key).or_default();
    charge.calls = charge.calls.saturating_add(1);
    charge.requested = charge.requested.saturating_add(u128::from(requested));
    if requested <= remaining {
        charge.admitted = charge.admitted.saturating_add(u128::from(requested));
    }
    charge.maximum = charge.maximum.max(requested);
}
pub(crate) fn record_stage(requested: u64, remaining: u64, caller: &'static Location<'static>) {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        enable(&mut trace);
        let Some(stages) = trace.stages.as_mut() else {
            return;
        };
        record_into(stages, requested, remaining, (caller.file(), caller.line()));
        if requested > remaining {
            eprintln!(
                "STAGE_FAIL caller={}:{} requested={requested} remaining={remaining}",
                caller.file(),
                caller.line()
            );
            report_stage(stages);
        }
    });
}
pub(crate) fn escrow_failure(
    phase: VisitPhase,
    requested: [u64; 5],
    remaining: [u64; 5],
    caller: &'static Location<'static>,
) {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        enable(&mut trace);
        if trace.charges.is_none() {
            return;
        }
        // escrow只是峰值预留，不将requested误记为任一轴已消费金额。
        let shortage: [bool; 5] = std::array::from_fn(|i| requested[i] > remaining[i]);
        let label = match (shortage[3], shortage[4]) {
            (true, false) => "STAGE_ESCROW_FAIL",
            (false, true) => "RESIDENT_ESCROW_FAIL",
            _ => "BUDGET_ESCROW_FAIL",
        };
        eprintln!("{label} caller={}:{} phase={phase:?} axes=[visits,logical_io,work,stage,resident] shortage={shortage:?} requested={requested:?} remaining={remaining:?}", caller.file(), caller.line());
        if shortage[3] {
            if let Some(stages) = &trace.stages {
                report_stage(stages);
            }
        }
        if shortage[4] {
            if let Some(charges) = &trace.charges {
                report(charges);
            }
        }
    });
}
fn stage_totals(trace: &Charges) -> (u64, u128, u128) {
    trace.values().fold(
        (0u64, 0u128, 0u128),
        |(calls, requested, admitted), value| {
            (
                calls.saturating_add(value.calls),
                requested.saturating_add(value.requested),
                admitted.saturating_add(value.admitted),
            )
        },
    )
}
fn report_stage(trace: &Charges) {
    let (calls, requested, admitted) = stage_totals(trace);
    eprintln!(
        "STAGE_TOP12 sites={} calls_sum={calls} requested_sum={requested} admitted_sum={admitted}",
        trace.len()
    );
    let mut rows = trace.iter().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, value)| std::cmp::Reverse(value.admitted));
    for ((file, line), value) in rows.into_iter().take(12) {
        eprintln!(
            "STAGE_CHARGE caller={file}:{line} calls={} requested={} admitted={} max={}",
            value.calls, value.requested, value.admitted, value.maximum
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference_format::{Budget, BudgetAllowance};
    #[test]
    fn stage_observation_counts_spent_units_without_counting_escrow_reservations() {
        let _guard = begin();
        let mut b = Budget::cold().take_allowance(0, 0, 100, 1000, 100).unwrap();
        assert_eq!(
            TRACE.with(|t| stage_totals(t.borrow().stages.as_ref().unwrap())),
            (0, 0, 0)
        );
        b.stage(10).unwrap();
        b.with_escrow(
            BudgetAllowance {
                visits: 0,
                logical_io: 0,
                work: 0,
                stage: 200,
                resident: 0,
            },
            |scope| scope.stage(20),
        )
        .unwrap();
        assert_eq!(
            TRACE.with(|t| stage_totals(t.borrow().stages.as_ref().unwrap())),
            (2, 30, 30)
        );
        let before = b.remaining_allowance();
        assert!(b.take_allowance(0, 0, 0, 1000, 0).is_err());
        assert_eq!(b.remaining_allowance(), before);
        assert_eq!(
            TRACE.with(|t| stage_totals(t.borrow().stages.as_ref().unwrap())),
            (2, 30, 30)
        );
        assert!(b.stage(1000).is_err());
        assert_eq!(b.remaining_allowance(), before);
        assert_eq!(
            TRACE.with(|t| stage_totals(t.borrow().stages.as_ref().unwrap())),
            (3, 1030, 30)
        );
    }
    #[test]
    fn stage_callsite_overflow_stays_bounded_and_preserves_the_complete_sum() {
        let mut stages = BTreeMap::new();
        for line in 0..512 {
            record_into(&mut stages, 3, 3, ("static-test-site", line));
        }
        assert_eq!(stages.len(), 128);
        assert_eq!(stage_totals(&stages), (512, 1536, 1536));
        assert_eq!(stages[&("other-call-sites", 0)].calls, 385);
    }
}
fn report(trace: &Charges) {
    let mut rows = trace.iter().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, value)| std::cmp::Reverse(value.admitted));
    for ((file, line), value) in rows.into_iter().take(12) {
        eprintln!(
            "RESIDENT_CHARGE caller={file}:{line} calls={} requested={} admitted={} max={}",
            value.calls, value.requested, value.admitted, value.maximum
        );
    }
}
