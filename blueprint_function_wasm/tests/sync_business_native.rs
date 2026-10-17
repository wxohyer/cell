#![cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
//! Actual Wasmtime terminal signals over the same release/oracle as browser tests.
#[path = "support/sync_business_fixture.rs"]
mod fixture;
use cell_blueprint_function_wasm::sync_reuse::*;
use fixture::{Mode, fixture, identity, ledger};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
fn runtime(f: &fixture::Fixture) -> NativeSyncRuntime {
    NativeSyncRuntime::compile(&f.cert, identity(&f.cert), ReuseMode::QualifiedOneSlot).unwrap()
}
fn call(
    rt: &mut NativeSyncRuntime,
    f: &fixture::Fixture,
    input: f64,
    ledger: &mut Ledger,
) -> Result<SyncOutput, SyncError> {
    rt.invoke(
        CallAdmission::begin(),
        &identity(&f.cert),
        input,
        CallBudget::default(),
        ledger,
        Cancellation::default(),
        Arc::new(|_| true),
        |_, _| Ok(()),
        Box::new(()),
        Box::new(()),
    )
}
struct Credit(Arc<AtomicUsize>);
impl Drop for Credit {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

#[test]
fn sdk_success_declared_signal_and_immediate_termination_use_sorted_catalog() {
    let f = fixture(Mode::SdkGuard, false);
    let mut rt = runtime(&f);
    let mut ledger = ledger(&f.cert);
    let mut last = 0;
    for input in [0.0, -0.0, 1.25, 7.0] {
        let output = call(&mut rt, &f, input, &mut ledger).unwrap();
        assert_eq!(
            output.value().to_bits(),
            f.oracle
                .evaluate(&f.section.library, "lerp", input)
                .unwrap()
                .to_bits()
        );
        last = output.metrics.instance_id;
    }
    let failure = call(&mut rt, &f, -1.0, &mut ledger).unwrap_err();
    fixture::assert_business(&f, &failure, -1.0);
    assert!(failure.gas_used > 0);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_ne!(
        call(&mut rt, &f, 2.0, &mut ledger)
            .unwrap()
            .metrics
            .instance_id,
        last
    );
    let f = fixture(Mode::SignalThenTrap, false);
    let mut rt = runtime(&f);
    let mut ledger = fixture::ledger(&f.cert);
    fixture::assert_business(&f, &call(&mut rt, &f, -1.0, &mut ledger).unwrap_err(), -1.0);
    assert_eq!(
        rt.statistics().idle_instances,
        0,
        "fail must stop before the following unreachable"
    );
}

#[test]
fn bad_indices_plain_trap_and_nan_are_system_failures_and_retire() {
    for (mode, kind, input) in [
        (Mode::UnknownNegative, FailureKind::Protocol, -1.0),
        (Mode::UnknownHigh, FailureKind::Protocol, -1.0),
        (Mode::OrdinaryTrap, FailureKind::Trap, -1.0),
        (Mode::NanOutput, FailureKind::Protocol, 0.0),
    ] {
        let f = fixture(mode, false);
        let mut rt = runtime(&f);
        let mut ledger = ledger(&f.cert);
        let first = call(&mut rt, &f, 1.0, &mut ledger).unwrap();
        let failure = call(&mut rt, &f, input, &mut ledger).unwrap_err();
        assert_eq!(failure.kind, kind);
        assert_eq!(failure.business_index, None);
        assert_eq!(rt.statistics().idle_instances, 0);
        assert_ne!(
            call(&mut rt, &f, 2.0, &mut ledger)
                .unwrap()
                .metrics
                .instance_id,
            first.metrics.instance_id
        );
    }
}

#[test]
fn charge_budget_cancel_and_acceptance_permission_win_over_business() {
    let f = fixture(Mode::SdkGuard, false);
    let id = identity(&f.cert);
    let mut rt = runtime(&f);
    let mut ledger = ledger(&f.cert);
    let full = call(&mut rt, &f, -1.0, &mut ledger).unwrap_err();
    fixture::assert_business(&f, &full, -1.0);
    assert!(full.gas_used > 1);
    let fuel = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget {
                engine_fuel: 1,
                ..Default::default()
            },
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(fuel.kind, FailureKind::Fuel);
    assert_eq!(fuel.business_index, None);
    let budget = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget {
                gas: full.gas_used - 1,
                ..Default::default()
            },
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(budget.kind, FailureKind::Budget);
    assert_eq!(budget.business_index, None);
    let count = AtomicUsize::new(0);
    let cap = full.gas_used as usize - 1;
    let budget = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(move |charge| {
                !matches!(charge, SyncCharge::Execution(_))
                    || count.fetch_add(1, Ordering::AcqRel) < cap
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(budget.kind, FailureKind::Budget);
    assert_eq!(budget.business_index, None);
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let count = AtomicUsize::new(0);
    let cancelled = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(move |charge| {
                if matches!(charge, SyncCharge::Execution(_))
                    && count.fetch_add(1, Ordering::AcqRel) == cap
                {
                    trigger.cancel();
                }
                true
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(cancelled.kind, FailureKind::Cancelled);
    assert_eq!(cancelled.business_index, None);
    let denied = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, stage| {
                if stage == AuthorizationStage::BeforeAcceptance {
                    Err(())
                } else {
                    Ok(())
                }
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(denied.kind, FailureKind::Permission);
    assert_eq!(denied.business_index, None);
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let cancelled = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(|_| true),
            move |_, stage| {
                if stage == AuthorizationStage::BeforeAcceptance {
                    trigger.cancel();
                }
                Ok(())
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(cancelled.kind, FailureKind::Cancelled);
    assert_eq!(cancelled.business_index, None);
    assert_eq!(rt.statistics().idle_instances, 0);
}

#[test]
fn declaration_reorder_keeps_semantics_but_cannot_rebind_an_existing_pool() {
    let first = fixture(Mode::SdkGuard, false);
    let reordered = fixture(Mode::SdkGuard, true);
    assert_eq!(
        first.cert.contract_digest(),
        reordered.cert.contract_digest()
    );
    assert_eq!(
        first.cert.business_errors(),
        reordered.cert.business_errors()
    );
    assert_eq!(first.cert.derived_bytes(), reordered.cert.derived_bytes());
    assert_ne!(first.package.digest(), reordered.package.digest());
    assert_ne!(first.cert.binding_digest(), reordered.cert.binding_digest());
    let mut rt = runtime(&first);
    let mut ledger = ledger(&first.cert);
    call(&mut rt, &first, 1.0, &mut ledger).unwrap();
    let error = rt
        .invoke(
            CallAdmission::begin(),
            &identity(&reordered.cert),
            -1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::Identity);
    assert_eq!(error.business_index, None);
    assert_eq!(rt.statistics().idle_instances, 0);
    let mut rt = runtime(&reordered);
    let mut ledger = fixture::ledger(&reordered.cert);
    fixture::assert_business(
        &reordered,
        &call(&mut rt, &reordered, -1.0, &mut ledger).unwrap_err(),
        -1.0,
    );
}

#[test]
fn business_drops_execution_output_and_meter_without_corrupting_an_old_scalar_output() {
    let f = fixture(Mode::SdkGuard, false);
    let mut rt = runtime(&f);
    let id = identity(&f.cert);
    let mut ledger = ledger(&f.cert);
    let retained = Arc::new(AtomicUsize::new(0));
    let old = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(Credit(retained.clone())),
        )
        .unwrap();
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let marker = Credit(dropped.clone());
    let init = ledger.initialization_remaining();
    let out = ledger.output_remaining_bytes();
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            -1.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(move |_| {
                let _ = &marker;
                true
            }),
            |_, _| Ok(()),
            Box::new(Credit(execution.clone())),
            Box::new(Credit(output.clone())),
        )
        .unwrap_err();
    fixture::assert_business(&f, &failure, -1.0);
    assert_eq!(execution.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 1);
    assert_eq!(dropped.load(Ordering::Acquire), 1);
    assert_eq!(retained.load(Ordering::Acquire), 0);
    assert_eq!(old.value(), 3.0);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_eq!(
        ledger.initialization_remaining(),
        init - u64::from(f.cert.initialization_units())
    );
    assert_eq!(ledger.output_remaining_bytes(), out - 8);
    let next = call(&mut rt, &f, 2.0, &mut ledger).unwrap();
    assert_ne!(old.metrics.instance_id, next.metrics.instance_id);
    drop(old);
    assert_eq!(retained.load(Ordering::Acquire), 1);
}
