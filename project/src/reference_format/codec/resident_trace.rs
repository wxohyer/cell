//! Native有限费用诊断；Debug/Release均默认关闭，显式env或测试Guard才启用。
//! 只记录静态源码位置、类型与计数，不改变额度、作者或存储。
//! 每线程累计可跨多个Budget/作业，不是单作业账本或RSS；观测自身有有限开销。
//! 成功冷开的余额快照只来自当次Budget，不使用上述线程累计。
use super::{Role, VisitPhase};
use std::{cell::RefCell, collections::BTreeMap, io::Write, panic::Location};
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
        if std::env::var_os("CELL_REFERENCE_BUDGET_TRACE").as_deref()
            == Some(std::ffi::OsStr::new("1"))
        {
            slot.charges = Some(BTreeMap::new());
            slot.stages = Some(BTreeMap::new());
            slot.decodes = Some(BTreeMap::new());
        }
    }
}
impl super::Budget {
    /// Native-only成功收据：不预留、消费或归还任何额度，不增加累计计费记录。
    pub(in crate::reference_format) fn report_cold_open_success(&self) {
        let enabled = TRACE.with(|trace| {
            let mut slot = trace.borrow_mut();
            enable(&mut slot);
            slot.charges.is_some()
        });
        if !enabled {
            return;
        }
        let remaining = self.remaining_allowance();
        // 诊断输出失败不能改变已成功的open结果。
        let _ = writeln!(
            std::io::stderr().lock(),
            "COLD_OPEN_BUDGET_OK axes=[visits,logical_io,work,stage,resident] remaining={:?}",
            [
                remaining.visits,
                remaining.logical_io,
                remaining.work,
                remaining.stage,
                remaining.resident,
            ]
        );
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
        let Some(decodes) = slot.decodes.as_mut() else {
            return;
        };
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
            report_decode(decodes);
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
            if let Some(decodes) = &trace.decodes {
                report_decode(decodes);
            }
        }
    });
}
fn charge_totals<K: Ord>(trace: &BTreeMap<K, Charge>) -> (u64, u128, u128) {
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
    let (calls, requested, admitted) = charge_totals(trace);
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
            TRACE.with(|t| charge_totals(t.borrow().stages.as_ref().unwrap())),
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
            TRACE.with(|t| charge_totals(t.borrow().stages.as_ref().unwrap())),
            (2, 30, 30)
        );
        let before = b.remaining_allowance();
        assert!(b.take_allowance(0, 0, 0, 1000, 0).is_err());
        assert_eq!(b.remaining_allowance(), before);
        assert_eq!(
            TRACE.with(|t| charge_totals(t.borrow().stages.as_ref().unwrap())),
            (2, 30, 30)
        );
        assert!(b.stage(1000).is_err());
        assert_eq!(b.remaining_allowance(), before);
        assert_eq!(
            TRACE.with(|t| charge_totals(t.borrow().stages.as_ref().unwrap())),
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
        assert_eq!(charge_totals(&stages), (512, 1536, 1536));
        assert_eq!(stages[&("other-call-sites", 0)].calls, 385);
    }

    #[test]
    fn native_env_opt_in_is_exact_and_budget_neutral_in_fresh_processes() {
        const CHILD: &str = "CELL_REFERENCE_TRACE_TEST_CHILD";
        const TEST: &str = "reference_format::codec::resident_trace::tests::native_env_opt_in_is_exact_and_budget_neutral_in_fresh_processes";
        if let Some(mode) = std::env::var_os(CHILD) {
            let mode = mode.to_str().expect("static probe mode");
            assert!(matches!(mode, "unset" | "zero" | "one" | "word"));
            let enabled = mode == "one";
            let mut b = Budget::cold()
                .take_allowance(7, 11, 100, 1000, 200)
                .unwrap();
            let initial = b.remaining_allowance();
            b.report_cold_open_success();
            assert_eq!(b.remaining_allowance(), initial);
            b.work(3).unwrap();
            b.stage(10).unwrap();
            b.resident(20).unwrap();
            b.with_escrow(
                BudgetAllowance {
                    stage: 100,
                    resident: 100,
                    ..BudgetAllowance::default()
                },
                |scope| {
                    scope.stage(30)?;
                    scope.resident(40)
                },
            )
            .unwrap();
            b.note_decode::<u64>(Role::Settings, 5);
            let before = b.remaining_allowance();
            assert_eq!(
                before,
                BudgetAllowance {
                    visits: 7,
                    logical_io: 11,
                    work: 97,
                    stage: 960,
                    resident: 140,
                }
            );
            b.report_cold_open_success();
            assert_eq!(b.remaining_allowance(), before);
            let error = b
                .with_escrow::<()>(
                    BudgetAllowance {
                        resident: 141,
                        ..BudgetAllowance::default()
                    },
                    |_| panic!("insufficient escrow must reject before callback"),
                )
                .unwrap_err();
            assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
            assert_eq!(
                b.resident(141).unwrap_err().code,
                crate::ProjectErrorCode::BudgetExceeded
            );
            assert_eq!(
                b.stage(961).unwrap_err().code,
                crate::ProjectErrorCode::BudgetExceeded
            );
            assert_eq!(b.remaining_allowance(), before);
            TRACE.with(|trace| {
                let slot = trace.borrow();
                assert!(slot.checked_env);
                assert_eq!(slot.charges.is_some(), enabled);
                assert_eq!(slot.stages.is_some(), enabled);
                assert_eq!(slot.decodes.is_some(), enabled);
                if enabled {
                    assert_eq!(charge_totals(slot.charges.as_ref().unwrap()), (3, 201, 60));
                    assert_eq!(charge_totals(slot.stages.as_ref().unwrap()), (3, 1001, 40));
                    assert_eq!(charge_totals(slot.decodes.as_ref().unwrap()), (1, 5, 5));
                }
            });
            println!("TRACE_ENV_PROBE_OK mode={mode} enabled={enabled}");
            return;
        }

        // Each process has fresh TLS and an immutable inherited environment;
        // no unsafe set_var or process-wide mutation races with parallel tests.
        for (mode, setting) in [
            ("unset", None),
            ("zero", Some("0")),
            ("one", Some("1")),
            ("word", Some("true")),
        ] {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
                .env(CHILD, mode)
                .env_remove("CELL_REFERENCE_BUDGET_TRACE");
            if let Some(setting) = setting {
                command.env("CELL_REFERENCE_BUDGET_TRACE", setting);
            }
            let output = command.output().unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "probe {mode}: {stdout}\n{stderr}");
            assert!(stdout.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"));
            let marker = format!("TRACE_ENV_PROBE_OK mode={mode} enabled={}", mode == "one");
            assert_eq!(stdout.matches(marker.as_str()).count(), 1);
            if mode == "one" {
                let success_rows: Vec<_> = stderr
                    .lines()
                    .filter(|line| line.starts_with("COLD_OPEN_BUDGET_OK "))
                    .collect();
                assert_eq!(
                    success_rows,
                    [
                        "COLD_OPEN_BUDGET_OK axes=[visits,logical_io,work,stage,resident] remaining=[7, 11, 100, 1000, 200]",
                        "COLD_OPEN_BUDGET_OK axes=[visits,logical_io,work,stage,resident] remaining=[7, 11, 97, 960, 140]",
                    ],
                );
                let caller = format!("RESIDENT_ESCROW_FAIL caller={}:", file!());
                assert!(stderr.contains(caller.as_str()));
                let escrow = stderr.split("RESIDENT_FAIL caller=").next().unwrap();
                assert!(escrow.contains(
                    "RESIDENT_TOP12 sites=2 calls_sum=2 requested_sum=60 admitted_sum=60"
                ));
                assert!(escrow.contains(
                    "DECODE_TYPE_TOP24 sites=1 calls_sum=1 requested_sum=5 admitted_sum=5"
                ));
                assert!(escrow.contains(
                    "DECODE_TYPE_CHARGE role=Settings type=u64 calls=1 requested=5 admitted=5 max=5"
                ));
                assert!(stderr.contains(
                    "RESIDENT_TOP12 sites=3 calls_sum=3 requested_sum=201 admitted_sum=60"
                ));
                assert!(stderr.contains(
                    "STAGE_TOP12 sites=3 calls_sum=3 requested_sum=1001 admitted_sum=40"
                ));
            } else {
                for prefix in ["RESIDENT_", "STAGE_", "DECODE_TYPE_", "COLD_OPEN_BUDGET_OK"] {
                    assert!(!stderr.contains(prefix), "disabled probe emitted {prefix}");
                }
            }
        }
    }

    #[test]
    fn decode_type_overflow_stays_bounded_and_preserves_complete_sum() {
        let _guard = begin();
        let labels = ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];
        for role in super::super::BATCH_ROLES {
            for label in labels {
                record_decode(label, role, 3, 3);
            }
        }
        let calls = (super::super::BATCH_ROLES.len() * labels.len()) as u64;
        assert!(calls > 128);
        TRACE.with(|trace| {
            let slot = trace.borrow();
            let decodes = slot.decodes.as_ref().unwrap();
            assert_eq!(decodes.len(), 128);
            assert_eq!(
                charge_totals(decodes),
                (calls, u128::from(calls) * 3, u128::from(calls) * 3)
            );
            assert_eq!(
                decodes[&(Role::RawBody, "other-decode-types")].calls,
                calls - 127
            );
        });
    }
}
fn report(trace: &Charges) {
    let (calls, requested, admitted) = charge_totals(trace);
    eprintln!(
        "RESIDENT_TOP12 sites={} calls_sum={calls} requested_sum={requested} admitted_sum={admitted}",
        trace.len()
    );
    let mut rows = trace.iter().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, value)| std::cmp::Reverse(value.admitted));
    for ((file, line), value) in rows.into_iter().take(12) {
        eprintln!(
            "RESIDENT_CHARGE caller={file}:{line} calls={} requested={} admitted={} max={}",
            value.calls, value.requested, value.admitted, value.maximum
        );
    }
}

fn report_decode(decodes: &Decodes) {
    let (calls, requested, admitted) = charge_totals(decodes);
    eprintln!(
        "DECODE_TYPE_TOP24 sites={} calls_sum={calls} requested_sum={requested} admitted_sum={admitted}",
        decodes.len()
    );
    let mut rows = decodes.iter().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, charge)| std::cmp::Reverse(charge.admitted));
    for ((role, label), charge) in rows.into_iter().take(24) {
        eprintln!(
            "DECODE_TYPE_CHARGE role={role:?} type={label} calls={} requested={} admitted={} max={}",
            charge.calls, charge.requested, charge.admitted, charge.maximum
        );
    }
}
