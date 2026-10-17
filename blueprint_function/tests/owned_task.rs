#![cfg(feature = "macros")]
use cell_blueprint_function::*;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use std::collections::BTreeSet;

#[blueprint_function(
    id = "sum",
    version = "1.0.0",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.diagnostic.log", "cell.diagnostic.progress"),
    inputs(rounds(id = "rounds", default = 1000, min = 1, max = 1000000)),
    outputs(value(id = "value"))
)]
fn sum(ctx: OwnedTaskContext, rounds: i64) -> BlueprintTask<i64> {
    let _ = ctx.log("started");
    let end = ctx.clone();
    ctx.finite_fold(
        rounds as u64,
        0,
        |_, sum, i| {
            *sum += i as i64;
            Ok(())
        },
        move |sum| {
            let _ = end.log("finished");
            sum
        },
    )
    .with_progress("iterations")
}
#[blueprint_function(
    id = "fatal",
    version = "1.0.0",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.diagnostic.log"),
    outputs(value(id = "value"))
)]
fn fatal(ctx: OwnedTaskContext) -> BlueprintTask<i64> {
    ctx.finite_fold(
        2,
        0,
        |ctx, _, _| {
            let _ = ctx.log(&"x".repeat(4097));
            Ok(())
        },
        |_| 123,
    )
}
#[blueprint_function(
    id = "flood",
    version = "1.0.0",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.diagnostic.log"),
    outputs(value(id = "value"))
)]
fn flood(ctx: OwnedTaskContext) -> BlueprintTask<i64> {
    ctx.finite_fold(
        100,
        0,
        |ctx, _, _| {
            let _ = ctx.clone().log("x");
            Ok(())
        },
        |_| 123,
    )
}
#[blueprint_function(
    id = "factory_fatal",
    version = "1.0.0",
    pure,
    call = "task",
    observations = true,
    capabilities("cell.diagnostic.log"),
    outputs(value(id = "value"))
)]
fn factory_fatal(ctx: OwnedTaskContext) -> BlueprintTask<i64> {
    let _ = ctx.log(&"x".repeat(4097));
    ctx.finite_fold(1, 0, |_, _, _| Ok(()), |_| 123)
}
#[blueprint_function(
    id = "business",
    version = "1.0.0",
    pure,
    call = "task",
    observations = true,
    errors(invalid(id = "invalid", name = "Invalid", description = "declared failure")),
    outputs(value(id = "value"))
)]
fn business(ctx: OwnedTaskContext) -> BlueprintTask<NodeResult<i64>> {
    ctx.finite_fold(
        1,
        0,
        |_, _, _| Ok(()),
        |_| {
            Err(NodeError::business(
                "org.example.tasks.invalid",
                "bad input",
            ))
        },
    )
}
blueprint_library! {id:"org.example.tasks",namespace:"cd0b1033-67c2-4a0a-9aa3-38bb6ea4a091",version:"1.0.0",functions:[sum,fatal,flood,factory_fatal,business]}
fn grants() -> BTreeSet<String> {
    [task::LOG_CAPABILITY, task::PROGRESS_CAPABILITY]
        .into_iter()
        .map(str::to_owned)
        .collect()
}
fn start(id: &str, limits: TaskLimits, cancel: TaskCancellation) -> NativeTask {
    let lib =
        blueprint_library("tasks-1", vec![LibraryTarget::Native, LibraryTarget::Web]).unwrap();
    lib.start_task_exact(
        &lib.exact_ref(id).unwrap(),
        CallArguments::default(),
        &grants(),
        limits,
        cancel,
    )
    .unwrap()
}
fn ready_error(poll: NativeTaskPoll) -> NodeError {
    match poll {
        NativeTaskPoll::Ready { result: Err(e), .. } => e,
        _ => panic!("expected terminal failure"),
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn finite_real_steps_multiple_slices_progress_and_one_ready() {
    let mut t = start("sum", TaskLimits::default(), TaskCancellation::new());
    assert!(matches!(
        t.poll(0),
        NativeTaskPoll::Pending { work_units: 0 }
    ));
    let mut observations = t.drain_observations();
    assert_eq!(observations.len(), 2); // start and initial zero
    let mut total = 0;
    let mut slices = 0;
    loop {
        slices += 1;
        match t.poll(31) {
            NativeTaskPoll::Pending { work_units } => {
                assert_eq!(work_units, 31);
                total += work_units;
            }
            NativeTaskPoll::Ready { work_units, result } => {
                total += work_units;
                assert_eq!(
                    result.unwrap().values()["value"],
                    ScalarValue::Integer(999 * 1000 / 2)
                );
                break;
            }
            NativeTaskPoll::Consumed => panic!(),
        }
        observations.extend(t.drain_observations());
    }
    observations.extend(t.drain_observations());
    assert!(slices > 30);
    assert_eq!(total, 1000);
    assert!(matches!(t.poll(256), NativeTaskPoll::Consumed));
    assert!(t.drain_observations().is_empty());
    for (i, event) in observations.iter().enumerate() {
        assert_eq!(event.sequence(), i as u64 + 1);
    }
    let progress: Vec<_> = observations
        .iter()
        .filter_map(|e| match e.kind() {
            TaskObservationKind::Progress {
                completed, total, ..
            } => Some((*completed, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(progress.len(), 33);
    assert_eq!(progress[0], (0, 1000));
    assert_eq!(progress[32], (1000, 1000));
    assert!(progress.windows(2).all(|p| p[0].0 < p[1].0));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sdk_caps_each_poll_and_cancellation_is_terminal_once() {
    let cancel = TaskCancellation::new();
    let mut t = start("sum", Default::default(), cancel.clone());
    assert!(matches!(
        t.poll(usize::MAX),
        NativeTaskPoll::Pending { work_units: 256 }
    ));
    cancel.cancel();
    assert_eq!(ready_error(t.poll(256)).kind(), NodeErrorKind::Cancelled);
    assert!(matches!(t.poll(256), NativeTaskPoll::Consumed));
    let lib =
        blueprint_library("tasks-1", vec![LibraryTarget::Native, LibraryTarget::Web]).unwrap();
    assert_eq!(
        lib.start_task_exact(
            &lib.exact_ref("sum").unwrap(),
            Default::default(),
            &grants(),
            Default::default(),
            cancel
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::Cancelled
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn caught_system_failure_cannot_turn_step_or_factory_into_success() {
    let mut t = start("fatal", Default::default(), TaskCancellation::new());
    assert_eq!(
        ready_error(t.poll(256)).kind(),
        NodeErrorKind::BudgetExceeded
    );
    let lib =
        blueprint_library("tasks-1", vec![LibraryTarget::Native, LibraryTarget::Web]).unwrap();
    assert_eq!(
        lib.start_task_exact(
            &lib.exact_ref("factory_fatal").unwrap(),
            Default::default(),
            &grants(),
            Default::default(),
            TaskCancellation::new()
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::BudgetExceeded
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn draining_and_cloning_do_not_refund_cumulative_observation_budget() {
    let limits = TaskLimits {
        max_observations: 2,
        ..Default::default()
    };
    let mut t = start("flood", limits, TaskCancellation::new());
    for _ in 0..2 {
        assert!(matches!(
            t.poll(1),
            NativeTaskPoll::Pending { work_units: 1 }
        ));
        assert_eq!(t.drain_observations().len(), 1);
    }
    assert_eq!(ready_error(t.poll(1)).kind(), NodeErrorKind::BudgetExceeded);
    assert!(t.drain_observations().is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn host_calls_and_payload_bytes_are_shared_with_task_invocation() {
    let mut limits = TaskLimits::default();
    limits.invocation.host_calls = 1;
    // Factory start log consumes call1; automatic initial progress cannot bypass it.
    let lib =
        blueprint_library("tasks-1", vec![LibraryTarget::Native, LibraryTarget::Web]).unwrap();
    assert_eq!(
        lib.start_task_exact(
            &lib.exact_ref("sum").unwrap(),
            Default::default(),
            &grants(),
            limits,
            TaskCancellation::new()
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::BudgetExceeded
    );
    let mut limits = TaskLimits::default();
    limits.invocation.total_bytes = 1;
    let mut t = start("flood", limits, TaskCancellation::new());
    assert!(matches!(
        t.poll(1),
        NativeTaskPoll::Pending { work_units: 1 }
    ));
    t.drain_observations();
    assert_eq!(ready_error(t.poll(1)).kind(), NodeErrorKind::BudgetExceeded);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn task_still_validates_declared_business_errors() {
    let mut t = start("business", Default::default(), TaskCancellation::new());
    let e = ready_error(t.poll(256));
    assert_eq!(e.kind(), NodeErrorKind::Business);
    assert_eq!(e.code(), "org.example.tasks.invalid");
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exact_reference_grants_and_sync_guest_entrypoints_remain_closed() {
    let lib =
        blueprint_library("tasks-1", vec![LibraryTarget::Native, LibraryTarget::Web]).unwrap();
    let r = lib.exact_ref("sum").unwrap();
    assert_eq!(
        lib.start_task_exact(
            &r,
            Default::default(),
            &BTreeSet::new(),
            Default::default(),
            TaskCancellation::new()
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::PermissionDenied
    );
    let mut wrong = r.clone();
    wrong.identity.contract_digest = format!("sha256:{}", "0".repeat(64));
    assert_eq!(
        lib.start_task_exact(
            &wrong,
            Default::default(),
            &grants(),
            Default::default(),
            TaskCancellation::new()
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::IdentityMismatch
    );
    assert_eq!(
        lib.invoke_exact(
            &r,
            Default::default(),
            NativeCallContext::None,
            Default::default()
        )
        .unwrap_err()
        .kind(),
        NodeErrorKind::UnsupportedCall
    );
    assert!(
        guest::GuestLibrary::new(
            lib.spec().identity(),
            "Tasks".into(),
            "".into(),
            vec![__cell_blueprint_sum("org.example.tasks", "")]
        )
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn task_target_and_raised_limits_are_rejected() {
    let target = if cfg!(target_arch = "wasm32") {
        LibraryTarget::Native
    } else {
        LibraryTarget::Web
    };
    let lib = blueprint_library("tasks-1", vec![target]).unwrap();
    assert_eq!(
        lib.start_task_exact(
            &lib.exact_ref("sum").unwrap(),
            Default::default(),
            &grants(),
            Default::default(),
            TaskCancellation::new()
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::UnsupportedCall
    );
    let lib =
        blueprint_library("tasks-1", vec![LibraryTarget::Native, LibraryTarget::Web]).unwrap();
    assert_eq!(
        lib.start_task_exact(
            &lib.exact_ref("sum").unwrap(),
            Default::default(),
            &grants(),
            TaskLimits {
                max_units_per_poll: 257,
                ..Default::default()
            },
            TaskCancellation::new()
        )
        .err()
        .unwrap()
        .kind(),
        NodeErrorKind::InvalidContract
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn final_output_shares_input_and_observation_value_budget() {
    let mut limits = TaskLimits::default();
    // Input: rounds(6)+i64(8), start7, initial(label10+16)=26,
    // 32 progress events=832, finish8, output key5+i64(8)=13 =>900.
    limits.invocation.total_bytes = 899;
    let mut task = start("sum", limits, TaskCancellation::new());
    loop {
        match task.poll(256) {
            NativeTaskPoll::Pending { .. } => {
                task.drain_observations();
            }
            ready => {
                assert_eq!(ready_error(ready).kind(), NodeErrorKind::BudgetExceeded);
                break;
            }
        }
    }
}
