#![cfg(all(target_arch = "wasm32", feature = "web-backend"))]
//! Real Chrome harness. Native and browser share exact sealed bytes and independent f64 oracle.
use cell_blueprint_function_wasm::{
    sync_execution::*, sync_web::PreparedSyncCode, sync_web_pool::WebSyncRuntime,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;
#[path = "support/sync_pool_fixture.rs"]
mod fixture;
wasm_bindgen_test_configure!(run_in_browser);

fn invoke(
    runtime: &mut WebSyncRuntime,
    identity: &CallIdentity,
    input: f64,
    ledger: &mut Ledger,
) -> Result<SyncOutput, SyncError> {
    runtime.invoke(
        CallAdmission::begin(),
        identity,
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

#[wasm_bindgen_test(async)]
async fn actual_web_instance_reuse_has_no_prior_meter_or_output_ownership() {
    let release = fixture::release(fixture::Program::Identity);
    let id = fixture::identity(&release.certificate);
    let mut ledger = fixture::ledger(&release.certificate);
    let prepared = Arc::new(
        PreparedSyncCode::compile(&release.certificate)
            .await
            .unwrap(),
    );
    let mut rt =
        WebSyncRuntime::from_prepared(prepared, id.clone(), ReuseMode::QualifiedOneSlot).unwrap();
    assert_eq!(rt.statistics().instances_created, 0);
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let marker = Credit(dropped.clone());
    let hook: ChargeHook = Arc::new(move |_| {
        let _ = &marker;
        true
    });
    let first = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            3.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            hook,
            |_, _| Ok(()),
            Box::new(Credit(execution.clone())),
            Box::new(Credit(output.clone())),
        )
        .unwrap();
    assert_eq!(execution.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 0);
    assert_eq!(
        dropped.load(Ordering::Acquire),
        1,
        "idle Instance must not retain original meter frame"
    );
    let second = invoke(&mut rt, &id, 7.0, &mut ledger).unwrap();
    assert_eq!(first.value(), 3.0);
    assert_eq!(second.value(), 7.0);
    assert!(second.metrics.reused);
    assert_eq!(first.metrics.instance_id, second.metrics.instance_id);
    assert_eq!(rt.statistics().instances_created, 1);
    drop(first);
    assert_eq!(output.load(Ordering::Acquire), 1);
    rt.set_reuse_mode(ReuseMode::Fresh);
    assert_eq!(rt.statistics().idle_instances, 0);
    let third = invoke(&mut rt, &id, 8.0, &mut ledger).unwrap();
    let fourth = invoke(&mut rt, &id, 9.0, &mut ledger).unwrap();
    assert_ne!(third.metrics.instance_id, fourth.metrics.instance_id);
    assert!(!third.metrics.reused && !fourth.metrics.reused);
}

#[wasm_bindgen_test(async)]
async fn browser_trap_protocol_cancel_and_meter_failure_retire_actual_instance() {
    for program in [
        fixture::Program::ConditionalTrap,
        fixture::Program::DivideSelf,
        fixture::Program::ConditionalLoop,
    ] {
        let release = fixture::release(program);
        let id = fixture::identity(&release.certificate);
        let mut ledger = fixture::ledger(&release.certificate);
        let prepared = Arc::new(
            PreparedSyncCode::compile(&release.certificate)
                .await
                .unwrap(),
        );
        let mut rt =
            WebSyncRuntime::from_prepared(prepared, id.clone(), ReuseMode::QualifiedOneSlot)
                .unwrap();
        let first = invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
        let error = match program {
            fixture::Program::ConditionalTrap => {
                invoke(&mut rt, &id, -1.0, &mut ledger).unwrap_err()
            }
            fixture::Program::DivideSelf => invoke(&mut rt, &id, 0.0, &mut ledger).unwrap_err(),
            _ => {
                let cancel = Cancellation::default();
                let trigger = cancel.clone();
                let count = AtomicUsize::new(0);
                rt.invoke(
                    CallAdmission::begin(),
                    &id,
                    -1.0,
                    CallBudget::default(),
                    &mut ledger,
                    cancel,
                    Arc::new(move |charge| {
                        if matches!(charge, SyncCharge::Execution(_))
                            && count.fetch_add(1, Ordering::AcqRel) == 12
                        {
                            trigger.cancel();
                        }
                        true
                    }),
                    |_, _| Ok(()),
                    Box::new(()),
                    Box::new(()),
                )
                .unwrap_err()
            }
        };
        assert_eq!(
            error.kind,
            match program {
                fixture::Program::ConditionalTrap => FailureKind::Trap,
                fixture::Program::DivideSelf => FailureKind::Protocol,
                _ => FailureKind::Cancelled,
            }
        );
        assert_eq!(rt.statistics().idle_instances, 0);
        let next = invoke(&mut rt, &id, 2.0, &mut ledger).unwrap();
        assert_ne!(first.metrics.instance_id, next.metrics.instance_id);
        let count = AtomicUsize::new(0);
        let denied = rt
            .invoke(
                CallAdmission::begin(),
                &id,
                1.0,
                CallBudget::default(),
                &mut ledger,
                Cancellation::default(),
                Arc::new(move |charge| {
                    !matches!(charge, SyncCharge::Execution(_))
                        || count.fetch_add(1, Ordering::AcqRel) < 1
                }),
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            )
            .unwrap_err();
        assert_eq!(denied.kind, FailureKind::Budget);
        assert_eq!(rt.statistics().idle_instances, 0);
    }
}

#[wasm_bindgen_test(async)]
async fn web_pool_rechecks_current_identity_grant_and_cancel_at_acceptance() {
    let release = fixture::release(fixture::Program::Identity);
    let id = fixture::identity(&release.certificate);
    let prepared = Arc::new(
        PreparedSyncCode::compile(&release.certificate)
            .await
            .unwrap(),
    );
    for wrong in [
        CallIdentity::new(&release.certificate, [3; 96], [2; 48], 1).unwrap(),
        CallIdentity::new(&release.certificate, [1; 96], [3; 48], 1).unwrap(),
        CallIdentity::new(&release.certificate, [1; 96], [2; 48], 2).unwrap(),
    ] {
        let mut rt = WebSyncRuntime::from_prepared(
            prepared.clone(),
            id.clone(),
            ReuseMode::QualifiedOneSlot,
        )
        .unwrap();
        let mut ledger = fixture::ledger(&release.certificate);
        invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
        let gas = ledger.gas_remaining();
        assert_eq!(
            invoke(&mut rt, &wrong, 1.0, &mut ledger).unwrap_err().kind,
            FailureKind::Identity
        );
        assert_eq!(ledger.gas_remaining(), gas);
        assert_eq!(rt.statistics().idle_instances, 0);
    }
    let mut rt =
        WebSyncRuntime::from_prepared(prepared, id.clone(), ReuseMode::QualifiedOneSlot).unwrap();
    let mut ledger = fixture::ledger(&release.certificate);
    let first = invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let mut owner = *id.owner();
    owner[64..80].fill(4);
    owner[80..96].fill(5);
    let current = CallIdentity::new(&release.certificate, owner, [2; 48], 1).unwrap();
    let mut stages = 0;
    let next = rt
        .invoke(
            CallAdmission::begin(),
            &current,
            2.0,
            CallBudget::default(),
            &mut ledger,
            Cancellation::default(),
            Arc::new(|_| true),
            |full, _| {
                assert_eq!(full, &current);
                stages += 1;
                Ok(())
            },
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    assert_eq!(stages, 2);
    assert_eq!(first.metrics.instance_id, next.metrics.instance_id);
    let revoked = rt
        .invoke(
            CallAdmission::begin(),
            &current,
            3.0,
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
    assert_eq!(revoked.kind, FailureKind::Permission);
    assert_eq!(rt.statistics().idle_instances, 0);
    invoke(&mut rt, &id, 1.0, &mut ledger).unwrap();
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let stopped = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            cancel.clone(),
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
    assert_eq!(stopped.kind, FailureKind::Cancelled);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_eq!(
        rt.invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(|_| true),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(())
        )
        .unwrap_err()
        .kind,
        FailureKind::Protocol
    );
}

#[wasm_bindgen_test(async)]
async fn browser_same_release_fresh_reuse_raw_baseline() {
    let release = fixture::release(fixture::Program::Identity);
    let id = fixture::identity(&release.certificate);
    let at = CallAdmission::begin();
    let prepared = Arc::new(
        PreparedSyncCode::compile(&release.certificate)
            .await
            .unwrap(),
    );
    let compile_ms = at.elapsed().as_secs_f64() * 1000.0;
    let mut fresh =
        WebSyncRuntime::from_prepared(prepared.clone(), id.clone(), ReuseMode::Fresh).unwrap();
    let mut reuse =
        WebSyncRuntime::from_prepared(prepared, id.clone(), ReuseMode::QualifiedOneSlot).unwrap();
    let mut fresh_ledger = fixture::ledger(&release.certificate);
    let mut reuse_ledger = fixture::ledger(&release.certificate);
    let mut rows = Vec::new();
    for index in 0..6 {
        let input = index as f64 + 0.125;
        for mode in if index % 2 == 0 {
            ["fresh", "reuse"]
        } else {
            ["reuse", "fresh"]
        } {
            let (runtime, ledger) = if mode == "fresh" {
                (&mut fresh, &mut fresh_ledger)
            } else {
                (&mut reuse, &mut reuse_ledger)
            };
            let result = runtime.invoke(
                CallAdmission::begin(),
                &id,
                input,
                CallBudget::default(),
                ledger,
                Cancellation::default(),
                Arc::new(|_| true),
                |_, _| Ok(()),
                Box::new(()),
                Box::new(()),
            );
            rows.push(fixture::sample(index, mode, input, result));
        }
    }
    let passed = rows.iter().all(|r| r["passed"] == true)
        && fresh.statistics().instances_created == 6
        && reuse.statistics().instances_created == 1
        && reuse.statistics().instances_reused == 5;
    let global = js_sys::global();
    let navigator = js_sys::Reflect::get(&global, &JsValue::from_str("navigator"))
        .unwrap_or(JsValue::UNDEFINED);
    let user_agent = js_sys::Reflect::get(&navigator, &JsValue::from_str("userAgent"))
        .ok()
        .and_then(|v| v.as_string());
    let report = serde_json::json!({"schema_version":1,"stage":"M6E3-candidate-not-qualified","platform":"Browser","passed":passed,"user_agent":user_agent,
        "identity":fixture::release_identity(&release),"compile_ms":compile_ms,"warmup":1,"samples_per_mode":5,"rows":rows,
        "summary":{"fresh_total":fixture::summary(&rows,"fresh","total_ms"),"reuse_total":fixture::summary(&rows,"reuse","total_ms"),"fresh_instantiate":fixture::summary(&rows,"fresh","instantiate_ms"),"reuse_execution":fixture::summary(&rows,"reuse","execution_ms")},
        "instances":{"fresh_created":fresh.statistics().instances_created,"reuse_created":reuse.statistics().instances_created,"reuse_calls":reuse.statistics().instances_reused},"memory_hard_cap":null,"rss_bytes":null,
        "scope":"actual WebAssembly.Instance backend numeric call; no Worker/Promise evaluation; not App/VM performance; zero/coarse samples retained"});
    let json = serde_json::to_string(&report).unwrap();
    js_sys::Reflect::set(
        &global,
        &JsValue::from_str("m6e3InstancePoolReport"),
        &JsValue::from_str(&json),
    )
    .unwrap();
    console_log!("M6E3_BROWSER_REPORT={}", json);
    assert!(passed);
}

#[wasm_bindgen_test(async)]
async fn output_admission_cancel_stops_before_browser_instance_or_guest_entry() {
    let release = fixture::release(fixture::Program::Identity);
    let id = fixture::identity(&release.certificate);
    let mut ledger = fixture::ledger(&release.certificate);
    let prepared = Arc::new(
        PreparedSyncCode::compile(&release.certificate)
            .await
            .unwrap(),
    );
    let mut rt =
        WebSyncRuntime::from_prepared(prepared, id.clone(), ReuseMode::QualifiedOneSlot).unwrap();
    let cancel = Cancellation::default();
    let trigger = cancel.clone();
    let entered = Arc::new(AtomicUsize::new(0));
    let calls = entered.clone();
    let dropped = Arc::new(AtomicUsize::new(0));
    let marker = Credit(dropped.clone());
    let initial = ledger.initialization_remaining();
    let output = ledger.output_remaining_bytes();
    let failure = rt
        .invoke(
            CallAdmission::begin(),
            &id,
            1.0,
            CallBudget::default(),
            &mut ledger,
            cancel,
            Arc::new(move |charge| {
                let _ = &marker;
                match charge {
                    SyncCharge::Output(_) => trigger.cancel(),
                    SyncCharge::Execution(_) => {
                        calls.fetch_add(1, Ordering::AcqRel);
                    }
                    _ => {}
                }
                true
            }),
            |_, _| Ok(()),
            Box::new(()),
            Box::new(()),
        )
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::Cancelled);
    assert_eq!(failure.gas_used, 0);
    assert_eq!(entered.load(Ordering::Acquire), 0);
    assert_eq!(rt.statistics().instances_created, 0);
    assert_eq!(rt.statistics().idle_instances, 0);
    assert_eq!(dropped.load(Ordering::Acquire), 1);
    assert_eq!(
        ledger.initialization_remaining(),
        initial - u64::from(release.certificate.initialization_units())
    );
    assert_eq!(ledger.output_remaining_bytes(), output - 8);
}
