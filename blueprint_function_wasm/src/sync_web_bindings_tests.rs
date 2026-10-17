//! Real browser regressions for ownership of the one unbound preparation seed.
use super::*;
use crate::sync_execution::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
#[path = "../tests/support/sync_business_fixture.rs"]
mod business;
#[path = "../tests/support/sync_pool_fixture.rs"]
mod plain;
wasm_bindgen_test_configure!(run_in_browser);

struct Marker(Arc<AtomicUsize>);
impl Drop for Marker {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}
fn hook(calls: Arc<AtomicUsize>, dropped: Arc<AtomicUsize>) -> ChargeHook {
    let marker = Marker(dropped);
    Arc::new(move |charge| {
        let _ = &marker;
        if matches!(charge, SyncCharge::Execution(_)) {
            calls.fetch_add(1, Ordering::AcqRel);
        }
        true
    })
}
fn has_seed(prepared: &PreparedSyncCode) -> bool {
    prepared.unbound_host_bindings.borrow().is_some()
}
fn success(
    runtime: &mut WebSyncRuntime,
    id: &CallIdentity,
    input: f64,
    ledger: &mut Ledger,
) -> SyncOutput {
    runtime
        .invoke(
            CallAdmission::begin(),
            id,
            input,
            CallBudget::default(),
            ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap()
}

#[wasm_bindgen_test(async)]
async fn shared_prepared_bindings_move_once_and_keep_scopes_and_meters_independent() {
    let plain = plain::release(plain::Program::Identity);
    let errors = business::fixture(business::Mode::SdkGuard, false);
    for (cert, expected_a, expected_b) in [(plain.certificate, 3.0, 7.0), (errors.cert, 7.0, 15.0)]
    {
        for mode in [ReuseMode::Fresh, ReuseMode::QualifiedOneSlot] {
            let prepared = Arc::new(PreparedSyncCode::compile(&cert).await.unwrap());
            assert!(has_seed(&prepared));
            prepared
                .unbound_host_bindings
                .borrow()
                .as_ref()
                .unwrap()
                .validate_unbound()
                .unwrap();
            let a_id = plain::identity(&cert);
            let b_id = CallIdentity::new(&cert, [9; 96], [8; 48], 2).unwrap();
            let mut a =
                WebSyncRuntime::from_prepared(prepared.clone(), a_id.clone(), mode).unwrap();
            let mut b =
                WebSyncRuntime::from_prepared(prepared.clone(), b_id.clone(), mode).unwrap();
            assert_eq!(
                a.statistics().instances_created + b.statistics().instances_created,
                0
            );
            assert!(
                has_seed(&prepared),
                "binding a scope cannot consume imports or create a guest"
            );
            let mut a_ledger = plain::ledger(&cert);
            let mut b_ledger = plain::ledger(&cert);
            let before_rejection = (
                a_ledger.initialization_remaining(),
                a_ledger.gas_remaining(),
                a_ledger.output_remaining_bytes(),
            );
            let foreign = a
                .invoke(
                    CallAdmission::begin(),
                    &b_id,
                    3.0,
                    CallBudget::default(),
                    &mut a_ledger,
                    Cancellation::default(),
                    Arc::new(|_| true),
                    |_, _| Ok(()),
                    Box::new(()),
                    Box::new(()),
                )
                .unwrap_err();
            assert_eq!(foreign.kind, FailureKind::Identity);
            assert!(has_seed(&prepared));
            assert_eq!(a.statistics().instances_created, 0);
            assert_eq!(
                (
                    a_ledger.initialization_remaining(),
                    a_ledger.gas_remaining(),
                    a_ledger.output_remaining_bytes()
                ),
                before_rejection
            );
            let a_calls = Arc::new(AtomicUsize::new(0));
            let a_drop = Arc::new(AtomicUsize::new(0));
            let b_calls = Arc::new(AtomicUsize::new(0));
            let b_drop = Arc::new(AtomicUsize::new(0));
            let first = a
                .invoke(
                    CallAdmission::begin(),
                    &a_id,
                    3.0,
                    CallBudget::default(),
                    &mut a_ledger,
                    Cancellation::default(),
                    hook(a_calls.clone(), a_drop.clone()),
                    |id, stage| {
                        assert_eq!(id, &a_id);
                        assert_eq!(
                            has_seed(&prepared),
                            stage == AuthorizationStage::BeforeExecution
                        );
                        Ok(())
                    },
                    Box::new(()),
                    Box::new(()),
                )
                .unwrap();
            assert_eq!(first.value(), expected_a);
            assert_eq!(
                a_ledger.initialization_remaining(),
                before_rejection.0 - u64::from(cert.initialization_units())
            );
            assert_eq!(a_ledger.output_remaining_bytes(), before_rejection.2 - 8);
            assert_eq!(
                a_ledger.gas_remaining(),
                before_rejection.1 - first.metrics.gas_used
            );
            assert!(!has_seed(&prepared));
            assert!(a_calls.load(Ordering::Acquire) > 0);
            assert_eq!(
                a_drop.load(Ordering::Acquire),
                1,
                "Prepared/idle must not own the first meter"
            );
            let previous_a_calls = a_calls.load(Ordering::Acquire);
            let second = b
                .invoke(
                    CallAdmission::begin(),
                    &b_id,
                    7.0,
                    CallBudget::default(),
                    &mut b_ledger,
                    Cancellation::default(),
                    hook(b_calls.clone(), b_drop.clone()),
                    |id, _| {
                        assert_eq!(id, &b_id);
                        assert!(
                            !has_seed(&prepared),
                            "normal None takes a separate inside-call factory"
                        );
                        Ok(())
                    },
                    Box::new(()),
                    Box::new(()),
                )
                .unwrap();
            assert_eq!(second.value(), expected_b);
            assert!(b_calls.load(Ordering::Acquire) > 0);
            assert_eq!(b_drop.load(Ordering::Acquire), 1);
            assert_eq!(a_calls.load(Ordering::Acquire), previous_a_calls);
            let next = success(&mut a, &a_id, 3.0, &mut a_ledger);
            assert_eq!(next.value(), expected_a);
            assert_eq!(next.metrics.reused, mode == ReuseMode::QualifiedOneSlot);
            assert_eq!(
                a.statistics().instances_created,
                if mode == ReuseMode::Fresh { 2 } else { 1 }
            );
            assert_eq!(
                a_calls.load(Ordering::Acquire),
                previous_a_calls,
                "later frame cannot call old meter"
            );
            let wrong = b
                .invoke(
                    CallAdmission::begin(),
                    &a_id,
                    3.0,
                    CallBudget::default(),
                    &mut b_ledger,
                    Cancellation::default(),
                    Arc::new(|_| true),
                    |_, _| Ok(()),
                    Box::new(()),
                    Box::new(()),
                )
                .unwrap_err();
            assert_eq!(wrong.kind, FailureKind::Identity);
            assert_eq!(b.statistics().idle_instances, 0);
        }
    }
}

#[wasm_bindgen_test(async)]
async fn rejected_calls_keep_seed_and_poisoned_seed_fails_once_without_fallback() {
    let plain = plain::release(plain::Program::ConditionalTrap);
    let errors = business::fixture(business::Mode::SdkGuard, false);
    for (cert, expected, terminal) in [
        (plain.certificate, 3.0, FailureKind::Trap),
        (errors.cert, 7.0, FailureKind::Business),
    ] {
        let prepared = Arc::new(PreparedSyncCode::compile(&cert).await.unwrap());
        let id = plain::identity(&cert);
        let mut runtime = WebSyncRuntime::from_prepared(
            prepared.clone(),
            id.clone(),
            ReuseMode::QualifiedOneSlot,
        )
        .unwrap();
        let mut ledger = plain::ledger(&cert);
        let permission = runtime
            .invoke(
                CallAdmission::begin(),
                &id,
                3.0,
                CallBudget::default(),
                &mut ledger,
                Cancellation::default(),
                Arc::new(|_| true),
                |_, _| Err(()),
                Box::new(()),
                Box::new(()),
            )
            .unwrap_err();
        assert_eq!(permission.kind, FailureKind::Permission);
        assert!(has_seed(&prepared));
        let cancel = Cancellation::default();
        let trigger = cancel.clone();
        let entered = Arc::new(AtomicUsize::new(0));
        let observed = entered.clone();
        let cancelled = runtime
            .invoke(
                CallAdmission::begin(),
                &id,
                3.0,
                CallBudget::default(),
                &mut ledger,
                cancel,
                Arc::new(move |charge| {
                    if matches!(charge, SyncCharge::Output(_)) {
                        trigger.cancel();
                    }
                    if matches!(charge, SyncCharge::Execution(_)) {
                        observed.fetch_add(1, Ordering::AcqRel);
                    }
                    true
                }),
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            )
            .unwrap_err();
        assert_eq!(cancelled.kind, FailureKind::Cancelled);
        assert_eq!(entered.load(Ordering::Acquire), 0);
        assert!(
            has_seed(&prepared),
            "original post-output cancellation gate runs before seed take"
        );
        assert_eq!(runtime.statistics().instances_created, 0);
        {
            let seed = prepared.unbound_host_bindings.borrow();
            let imports = seed.as_ref().unwrap().imports();
            let namespace = js_sys::Reflect::get(imports, &"cell_sync".into()).unwrap();
            let charge = js_sys::Reflect::get(&namespace, &"charge".into())
                .unwrap()
                .dyn_into::<js_sys::Function>()
                .unwrap();
            assert!(
                charge.call0(&wasm_bindgen::JsValue::UNDEFINED).is_err(),
                "actual empty-frame callback poisons seed"
            );
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let poisoned = runtime
            .invoke(
                CallAdmission::begin(),
                &id,
                3.0,
                CallBudget::default(),
                &mut ledger,
                Cancellation::default(),
                hook(calls.clone(), dropped.clone()),
                |_, _| Ok(()),
                Box::new(Marker(execution.clone())),
                Box::new(Marker(output.clone())),
            )
            .unwrap_err();
        assert_eq!(poisoned.kind, FailureKind::Protocol);
        assert!(
            !has_seed(&prepared),
            "failed taken seed is permanently gone, no same-call fallback"
        );
        assert_eq!(calls.load(Ordering::Acquire), 0);
        assert_eq!(runtime.statistics().instances_created, 0);
        for count in [&dropped, &execution, &output] {
            assert_eq!(count.load(Ordering::Acquire), 1);
        }
        assert_eq!(
            success(&mut runtime, &id, 3.0, &mut ledger).value(),
            expected
        );
        assert_eq!(runtime.statistics().instances_created, 1);
        let failed = runtime
            .invoke(
                CallAdmission::begin(),
                &id,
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
        assert_eq!(failed.kind, terminal);
        if terminal == FailureKind::Business {
            assert_eq!(failed.business_index, Some(1));
        }
        assert_eq!(
            runtime.statistics().idle_instances,
            0,
            "original trap/business retirement is unchanged"
        );
        assert!(!has_seed(&prepared));
        assert_eq!(
            success(&mut runtime, &id, 3.0, &mut ledger).value(),
            expected
        );
        assert_eq!(runtime.statistics().instances_created, 2);
        assert_eq!(
            calls.load(Ordering::Acquire),
            0,
            "factory fallback never calls the poisoned call's meter"
        );
    }
}

#[wasm_bindgen_test(async)]
async fn failure_timing_reports_each_caller_hook_without_changing_typed_budget() {
    let release = plain::release(plain::Program::Identity);
    let cert = &release.certificate;
    let prepared = Arc::new(PreparedSyncCode::compile(cert).await.unwrap());
    for (rejected, phase) in [
        (0, "caller_initialize"),
        (1, "caller_output"),
        (2, "guest_frame_failure"),
    ] {
        let identity = plain::identity(cert);
        let mut runtime =
            WebSyncRuntime::from_prepared(prepared.clone(), identity.clone(), ReuseMode::Fresh)
                .unwrap();
        let charges = Arc::new(AtomicUsize::new(0));
        let recorded = charges.clone();
        let mut ledger = Ledger::new(1_000_000, 1_000_000, 8192).unwrap();
        let error = runtime
            .invoke(
                CallAdmission::begin(),
                &identity,
                3.0,
                CallBudget::default(),
                &mut ledger,
                Cancellation::default(),
                Arc::new(move |charge| {
                    recorded.fetch_add(1, Ordering::AcqRel);
                    !matches!(
                        (rejected, charge),
                        (0, SyncCharge::Initialize(_))
                            | (1, SyncCharge::Output(_))
                            | (2, SyncCharge::Execution(_))
                    )
                }),
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            )
            .unwrap_err();
        assert_eq!(error.kind, FailureKind::Budget);
        assert!(
            error
                .message
                .contains(&format!("host_timing={{stage:{phase},"))
        );
        assert!(error.message.contains("admission_elapsed_us:"));
        assert_eq!(charges.load(Ordering::Acquire), rejected + 1);
        assert_eq!(
            runtime.statistics().instances_created,
            u64::from(rejected == 2)
        );
        assert_eq!(runtime.statistics().calls_completed, 0);
        assert_eq!(runtime.statistics().idle_instances, 0);
        if rejected != 2 {
            assert!(has_seed(&prepared));
            assert!(error.message.contains("instance_us:null,guest_us:null"));
        } else {
            assert!(!has_seed(&prepared));
        }
    }
}
