#![cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
#[path = "support/native_faults.rs"]
mod faults;
use cell_blueprint_function::{CallArguments, ScalarValue, wire};
use cell_blueprint_function_wasm::{ModuleEntry, ModuleSection, ValidatedModule, native::*};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
fn make_module(fault: faults::Fault) -> Arc<ValidatedModule> {
    Arc::new(ValidatedModule::validate(faults::build(fault).into()).unwrap())
}
fn request(module: &ValidatedModule) -> Vec<u8> {
    wire::encode_request(
        &module.section().library.functions[0],
        &CallArguments::default(),
        Default::default(),
    )
    .unwrap()
}
fn wait(task: &NativeTask) -> Result<NativeOutput, NativeError> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(result) = task.try_recv() {
            assert!(task.try_recv().is_none(), "exactly one terminal result");
            return result;
        }
        assert!(Instant::now() < deadline, "native task did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn native_reuses_compiled_raw_digest_but_never_guest_state_and_refreshes_after_growth() {
    let backend = NativeBackend::new().unwrap();
    let module = make_module(faults::Fault::FreshState);
    for index in 0..3 {
        let output = wait(&backend.submit(module.clone(), 0, request(&module)).unwrap()).unwrap();
        assert_eq!(output.outputs.values()["result"], ScalarValue::Number(1.));
        assert_eq!(output.module_digest, module.digest());
        assert_eq!(output.timings.cache_hit, index != 0);
        assert!(output.timings.fuel_consumed > 0);
    }
    let grown = make_module(faults::Fault::Grow);
    let output = wait(&backend.submit(grown.clone(), 0, request(&grown)).unwrap()).unwrap();
    assert_eq!(output.outputs.values()["result"], ScalarValue::Number(12.5));
}
#[test]
fn native_real_wasm_abi_wire_and_budget_faults_publish_no_partial_output() {
    use faults::Fault::*;
    let backend = NativeBackend::new().unwrap();
    for (fault, expected) in [
        (BadVersion, NativeErrorKind::Abi),
        (ZeroAllocation, NativeErrorKind::Abi),
        (Overlap, NativeErrorKind::Abi),
        (Overflow, NativeErrorKind::Abi),
        (OutOfBounds, NativeErrorKind::Abi),
        (ResponseOverlap, NativeErrorKind::Abi),
        (MetadataAlias, NativeErrorKind::Abi),
        (ResponseOverflow, NativeErrorKind::Abi),
        (ResponseOutOfBounds, NativeErrorKind::Abi),
        (Business, NativeErrorKind::Business),
        (UndeclaredError, NativeErrorKind::Wire),
        (StatusMismatch, NativeErrorKind::Wire),
        (ResponseTooLarge, NativeErrorKind::Budget),
        (InvalidUtf8, NativeErrorKind::Wire),
        (DuplicateKey, NativeErrorKind::Wire),
        (ExtraOutput, NativeErrorKind::Wire),
        (PartialTuple, NativeErrorKind::Wire),
        (WrongStatus, NativeErrorKind::Abi),
        (ExhaustMemory, NativeErrorKind::Trap),
        (DeepRecursion, NativeErrorKind::Trap),
    ] {
        let module = make_module(fault);
        let task = backend.submit(module.clone(), 0, request(&module)).unwrap();
        assert_eq!(wait(&task).unwrap_err().kind, expected, "{fault:?}");
    }
}
#[test]
fn native_fuel_covers_version_allocator_and_invocation_without_refilling() {
    let backend = NativeBackend::new().unwrap();
    for fault in [
        faults::Fault::VersionLoop,
        faults::Fault::AllocationLoop,
        faults::Fault::InvokeLoop,
    ] {
        let module = make_module(fault);
        let result = wait(&backend.submit(module.clone(), 0, request(&module)).unwrap());
        assert_eq!(result.unwrap_err().kind, NativeErrorKind::Fuel, "{fault:?}");
    }
}
#[test]
fn native_cancellation_and_drop_have_one_terminal_and_backend_release_is_nonblocking() {
    let backend = NativeBackend::new().unwrap();
    let module = make_module(faults::Fault::InvokeLoop);
    let prep = backend.prepare(module.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(result) = prep.try_recv() {
            result.unwrap();
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let task = backend.submit(module.clone(), 0, request(&module)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(1);
    while !task.is_running() && !task.is_finished() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    // A fuel trap can win before cancellation on a heavily loaded test machine.
    task.cancel();
    let result = wait(&task).unwrap_err();
    assert!(matches!(
        result.kind,
        NativeErrorKind::Cancelled | NativeErrorKind::Fuel
    ));
    let exit_deadline = Instant::now() + Duration::from_millis(500);
    while task.is_running() {
        assert!(
            Instant::now() < exit_deadline,
            "cancellation must release the Store"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let next = backend.submit(module.clone(), 0, request(&module)).unwrap();
    let started = Instant::now();
    drop(backend);
    assert!(started.elapsed() < Duration::from_millis(100));
    assert_eq!(wait(&next).unwrap_err().kind, NativeErrorKind::Cancelled);
}
#[test]
fn native_rejects_wrong_entry_and_nonexpanded_input_before_queueing() {
    let backend = NativeBackend::new().unwrap();
    let module = make_module(faults::Fault::None);
    assert!(
        matches!(backend.submit(module.clone(),9,request(&module)),Err(error) if error.kind==NativeErrorKind::Abi)
    );
    assert!(
        matches!(backend.submit(module,0,br#"{"wire_version":1,"inputs":{},"parameters":{}}"#.to_vec()),Err(error) if error.kind==NativeErrorKind::Wire)
    );
}
#[test]
fn native_task_admission_is_bounded_and_queued_cancellation_is_immediate() {
    let backend = NativeBackend::new().unwrap();
    let module = make_module(faults::Fault::InvokeLoop);
    let mut tasks = Vec::new();
    let mut full = false;
    for _ in 0..100 {
        match backend.submit(module.clone(), 0, request(&module)) {
            Ok(task) => tasks.push(task),
            Err(error) => {
                assert_eq!(error.kind, NativeErrorKind::QueueFull);
                full = true;
                break;
            }
        }
    }
    assert!(full, "CPU-bound guests must backpressure admission");
    let queued = tasks.last().unwrap();
    queued.cancel();
    assert_eq!(wait(queued).unwrap_err().kind, NativeErrorKind::Cancelled);
    for task in tasks {
        task.cancel();
    }
}
#[test]
fn native_compiled_module_cache_evicts_the_least_recent_raw_digest() {
    let backend = NativeBackend::new().unwrap();
    let first = make_module(faults::Fault::None);
    assert!(
        !wait(&backend.submit(first.clone(), 0, request(&first)).unwrap())
            .unwrap()
            .timings
            .cache_hit
    );
    for fault in [
        faults::Fault::BadVersion,
        faults::Fault::ZeroAllocation,
        faults::Fault::Overlap,
        faults::Fault::Overflow,
        faults::Fault::OutOfBounds,
        faults::Fault::ResponseOverlap,
        faults::Fault::WrongStatus,
        faults::Fault::Grow,
    ] {
        let module = make_module(fault);
        let _ = wait(&backend.submit(module.clone(), 0, request(&module)).unwrap());
    }
    assert!(
        !wait(&backend.submit(first.clone(), 0, request(&first)).unwrap())
            .unwrap()
            .timings
            .cache_hit
    );
}
#[test]
fn native_bulk_memory_work_is_charged_against_the_fixed_fuel_limit() {
    let backend = NativeBackend::new().unwrap();
    let module = make_module(faults::Fault::BulkLoop);
    let started = Instant::now();
    let result = wait(&backend.submit(module.clone(), 0, request(&module)).unwrap());
    assert_eq!(result.unwrap_err().kind, NativeErrorKind::Fuel);
    assert!(started.elapsed() < Duration::from_secs(5));
}
