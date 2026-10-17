#![cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
mod common;
use cell_blueprint_function::{
    ScalarValue,
    buffer::{BufferLimits, CallArguments, HostCall},
};
use cell_blueprint_function_wasm::{
    ValidatedModule,
    native::{NativeBackend, NativeErrorKind},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
#[path = "support/buffer_faults.rs"]
mod buffer_faults;
use buffer_faults::{RESPONSE, module as build_module};

fn host(module: &ValidatedModule) -> HostCall {
    HostCall::prepare(
        &module.section().library.functions[0],
        CallArguments::default(),
        BufferLimits::default(),
    )
    .unwrap()
}
fn wait(
    task: &cell_blueprint_function_wasm::native::NativeBufferTask,
) -> Result<
    cell_blueprint_function_wasm::native::NativeBufferOutput,
    cell_blueprint_function_wasm::native::NativeError,
> {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(r) = task.try_recv() {
            return r;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn buffer_native_import_faults_status_and_memory_grow() {
    let backend = NativeBackend::new().unwrap();
    for mode in ["ok", "grow"] {
        let module = build_module(mode);
        let task = backend
            .submit_buffer(module.clone(), 0, host(&module), Box::new(()), Box::new(()))
            .unwrap();
        let result = wait(&task).unwrap();
        assert_eq!(result.outputs().scalars["result"], ScalarValue::Number(0.5));
        assert_eq!(result.module_digest, module.digest());
        assert_eq!(result.control(), RESPONSE.as_bytes());
    }
    for (mode, kind) in [
        ("double", NativeErrorKind::Abi),
        ("status", NativeErrorKind::Abi),
        ("missing", NativeErrorKind::Abi),
        ("input", NativeErrorKind::Wire),
        ("negative", NativeErrorKind::Abi),
        ("overflow", NativeErrorKind::Abi),
        ("calls", NativeErrorKind::Budget),
        ("fuel", NativeErrorKind::Fuel),
    ] {
        let module = build_module(mode);
        let task = backend
            .submit_buffer(module.clone(), 0, host(&module), Box::new(()), Box::new(()))
            .unwrap();
        let e = wait(&task).unwrap_err();
        assert_eq!(e.kind, kind, "{mode}: {e}");
        assert!(!task.is_running());
    }
}
struct Guard(Arc<AtomicUsize>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
#[test]
fn buffer_receipt_waits_actual_exit_and_output_guard_survives_until_data_drop() {
    let backend = NativeBackend::new().unwrap();
    let executed = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let module = build_module("ok");
    let task = backend
        .submit_buffer(
            module.clone(),
            0,
            host(&module),
            Box::new(Guard(executed.clone())),
            Box::new(Guard(output.clone())),
        )
        .unwrap();
    let result = wait(&task).unwrap();
    assert_eq!(executed.load(Ordering::SeqCst), 1);
    assert_eq!(output.load(Ordering::SeqCst), 0);
    drop(result);
    assert_eq!(output.load(Ordering::SeqCst), 1);
    let module = build_module("fuel");
    let exit = Arc::new(AtomicUsize::new(0));
    let task = backend
        .submit_buffer(
            module.clone(),
            0,
            host(&module),
            Box::new(Guard(exit.clone())),
            Box::new(()),
        )
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !task.is_running() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
    task.cancel();
    let error = wait(&task).unwrap_err();
    assert_eq!(error.kind, NativeErrorKind::Cancelled);
    assert_eq!(exit.load(Ordering::SeqCst), 1);
    assert!(!task.is_running());
}

#[test]
fn bytes_owned_sealed_tuple_and_aggregate_transport_budgets() {
    use cell_blueprint_function::buffer::InputValue;
    let backend = NativeBackend::new().unwrap();
    let prepare = |module: &ValidatedModule| {
        let mut args = CallArguments::default();
        args.inputs
            .insert("input".into(), InputValue::Bytes(vec![1, 2, 3]));
        HostCall::prepare(
            &module.section().library.functions[0],
            args,
            BufferLimits::default(),
        )
        .unwrap()
    };
    let module = build_module("bytes_ok");
    let task = backend
        .submit_buffer(
            module.clone(),
            0,
            prepare(&module),
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    let output = wait(&task).unwrap();
    assert_eq!(output.outputs().buffers["result"], b"abc");
    assert_eq!(output.stats.output_capacity_bytes, 3);
    assert_eq!(backend.buffer_transport_stats().input_bytes, 0);
    assert!(backend.buffer_transport_stats().output_bytes > 0);
    drop(output);
    assert_eq!(backend.buffer_transport_stats().output_bytes, 0);
    for mode in [
        "bytes_input",
        "bytes_unsealed",
        "bytes_duplicate",
        "bytes_bomb",
    ] {
        let module = build_module(mode);
        let task = backend
            .submit_buffer(
                module.clone(),
                0,
                prepare(&module),
                Box::new(()),
                Box::new(()),
            )
            .unwrap();
        assert!(wait(&task).is_err(), "{mode}");
        assert_eq!(backend.buffer_transport_stats().input_bytes, 0);
        assert_eq!(backend.buffer_transport_stats().output_bytes, 0);
    }
    let module = build_module("bytes_capacity");
    let mut retained = Vec::new();
    for _ in 0..3 {
        let task = backend
            .submit_buffer(
                module.clone(),
                0,
                prepare(&module),
                Box::new(()),
                Box::new(()),
            )
            .unwrap();
        retained.push(wait(&task).unwrap());
    }
    let task = backend
        .submit_buffer(
            module.clone(),
            0,
            prepare(&module),
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    assert_eq!(wait(&task).unwrap_err().kind, NativeErrorKind::Budget);
    drop(retained);
    assert_eq!(backend.buffer_transport_stats().output_bytes, 0);
    let task = backend
        .submit_buffer(
            module.clone(),
            0,
            prepare(&module),
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    drop(wait(&task).unwrap());
    assert_eq!(backend.buffer_transport_stats().output_bytes, 0);
}

#[test]
fn observed_host_budget_keeps_sdk_kind_and_code() {
    let backend = NativeBackend::new().unwrap();
    let module = build_module("host_capacity");
    let task = backend
        .submit_buffer(module.clone(), 0, host(&module), Box::new(()), Box::new(()))
        .unwrap();
    let error = wait(&task).unwrap_err();
    assert_eq!(error.kind, NativeErrorKind::Budget);
    let sdk = error.node_error.unwrap();
    assert_eq!(
        sdk.kind(),
        cell_blueprint_function::NodeErrorKind::BudgetExceeded
    );
    assert!(sdk.code().starts_with("cell.sdk."));
    assert_eq!(backend.buffer_transport_stats().output_bytes, 0);
}

#[test]
fn call_capacity_refuses_second_eight_mib_allocation_before_reserving_it() {
    use cell_blueprint_function::buffer::InputValue;
    let module = build_module("bytes_twocap");
    let mut arguments = CallArguments::default();
    arguments
        .inputs
        .insert("input".into(), InputValue::Bytes(vec![1, 2, 3]));
    let limits = BufferLimits {
        output_bytes: 8 * 1024 * 1024,
        ..Default::default()
    };
    let mut host =
        HostCall::prepare(&module.section().library.functions[0], arguments, limits).unwrap();
    assert_eq!(host.create_output(8 * 1024 * 1024).unwrap(), 1);
    assert_eq!(host.observation().2, 8 * 1024 * 1024);
    assert_eq!(
        host.create_output(8 * 1024 * 1024).unwrap_err().kind(),
        cell_blueprint_function::NodeErrorKind::BudgetExceeded
    );
    assert_eq!(host.observation().2, 8 * 1024 * 1024);
    drop(host);
    let mut arguments = CallArguments::default();
    arguments
        .inputs
        .insert("input".into(), InputValue::Bytes(vec![1, 2, 3]));
    let host =
        HostCall::prepare(&module.section().library.functions[0], arguments, limits).unwrap();
    let backend = NativeBackend::new().unwrap();
    let task = backend
        .submit_buffer(module, 0, host, Box::new(()), Box::new(()))
        .unwrap();
    let error = wait(&task).unwrap_err();
    assert_eq!(error.kind, NativeErrorKind::Budget);
    assert_eq!(
        error.node_error.unwrap().kind(),
        cell_blueprint_function::NodeErrorKind::BudgetExceeded
    );
    assert_eq!(backend.buffer_transport_stats().input_bytes, 0);
    assert_eq!(backend.buffer_transport_stats().output_bytes, 0);
}

#[test]
fn buffer_completion_wake_follows_execution_credit_and_late_registration() {
    use std::sync::mpsc;
    for late_registration in [false, true] {
        let backend = NativeBackend::new().unwrap();
        let module = build_module("ok");
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let task = Arc::new(
            backend
                .submit_buffer(
                    module.clone(),
                    0,
                    host(&module),
                    Box::new(Guard(execution.clone())),
                    Box::new(Guard(output.clone())),
                )
                .unwrap(),
        );
        if late_registration {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !task.is_finished() {
                assert!(Instant::now() < deadline);
                thread::yield_now();
            }
        }
        let (send, receive) = mpsc::channel();
        let weak = Arc::downgrade(&task);
        let execution_seen = execution.clone();
        let output_seen = output.clone();
        task.set_completion_waker(Some(Arc::new(move || {
            let task = weak.upgrade().unwrap();
            task.set_completion_waker(None);
            send.send((
                task.is_finished(),
                task.is_running(),
                execution_seen.load(Ordering::SeqCst),
                output_seen.load(Ordering::SeqCst),
            ))
            .unwrap();
        })));
        assert_eq!(
            receive.recv_timeout(Duration::from_secs(15)).unwrap(),
            (true, false, 1, 0)
        );
        let result = task
            .try_recv()
            .expect("notified buffer receipt must be takeable")
            .unwrap();
        assert!(task.try_recv().is_none());
        assert_eq!(output.load(Ordering::SeqCst), 0);
        drop(result);
        assert_eq!(output.load(Ordering::SeqCst), 1);
        assert!(receive.try_recv().is_err());
    }
}
