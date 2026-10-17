#![cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
use cell_blueprint_function::{CallArguments, host_task};
use cell_blueprint_function_wasm::{
    ValidatedModule, controlled_host::*, process::*, real_profiles::*,
};
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
#[path = "support/host_faults.rs"]
mod faults;
use faults::module;
struct Credit(Arc<AtomicUsize>);
impl Drop for Credit {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}
fn backend() -> ProcessBackend {
    let path = std::path::PathBuf::from(env!("CARGO_BIN_EXE_cell-function-runner"));
    let hash = Sha256::digest(std::fs::read(&path).unwrap()).into();
    ProcessBackend::new(Supervisor::new(
        HelperPlan::new(path, hash, vec![]).unwrap(),
    ))
}
fn submit(
    module: Arc<ValidatedModule>,
    request: Vec<u8>,
) -> (ProcessCall, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let call = backend()
        .submit_host(
            Admission::begin(),
            [7; 16],
            module,
            0,
            [8; 32],
            [9; 48],
            request,
            Box::new(Credit(execution.clone())),
            Box::new(Credit(output.clone())),
            Context::new([4; 32]).unwrap(),
        )
        .unwrap();
    (call, execution, output)
}
fn request(module: &ValidatedModule) -> Vec<u8> {
    host_task::encode_request(
        &module.section().library.functions[0],
        &CallArguments::default(),
        Default::default(),
    )
    .unwrap()
}
fn until(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(18);
    while !f() {
        assert!(
            Instant::now() < end,
            "actual helper failed to complete/reap"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn actual_helper_yield_ack_resumes_once_and_credits_follow_reap_and_output() {
    let module = module("ok");
    let (call, exec, out) = submit(module.clone(), request(&module));
    let wakes = Arc::new(AtomicUsize::new(0));
    let changed = wakes.clone();
    call.set_completion_waker(Some(Arc::new(move || {
        changed.fetch_add(1, Ordering::AcqRel);
    })));
    let mut pending = None;
    until(|| {
        pending = call.try_host_request();
        if pending.is_none() {
            if let Some(result) = call.try_recv() {
                let failure = result
                    .err()
                    .expect("helper completed before its first Host request");
                panic!("helper failed before its first Host request: {failure:?}");
            }
        }
        pending.is_some()
    });
    let pending = pending.unwrap();
    assert_eq!(pending.guest().unwrap().completed, 1);
    assert!(call.try_host_request().is_none());
    assert!(call.try_recv().is_none());
    assert_eq!(exec.load(Ordering::Acquire), 0);
    assert_eq!(out.load(Ordering::Acquire), 0);
    let reply = pending.response(true).unwrap();
    call.reply_host(pending, reply).unwrap();
    assert!(call.reply_host(pending, reply).is_err());
    let mut output = None;
    until(|| {
        output = call.try_recv();
        output.is_some()
    });
    let output = output.unwrap().unwrap();
    assert!(matches!(output.outcome(), CheckedOutcome::Scalar(_)));
    assert_eq!(exec.load(Ordering::Acquire), 1);
    assert_eq!(out.load(Ordering::Acquire), 0);
    until(|| wakes.load(Ordering::Acquire) == 2);
    drop(output);
    assert_eq!(out.load(Ordering::Acquire), 1);
    assert!(call.try_recv().is_none());
}
#[test]
fn actual_helper_rejects_bad_requests_repeat_denial_cancel_and_missing_reply() {
    for mode in [
        "sequence",
        "operation",
        "counter",
        "repeat",
        "deny",
        "cancel",
        "no_reply",
        "trap_after_ack",
    ] {
        let module = module(mode);
        let (call, exec, out) = submit(module.clone(), request(&module));
        let mut terminal = None;
        until(|| {
            if let Some(request) = call.try_host_request() {
                match mode {
                    "cancel" => call.cancel(),
                    "no_reply" => {}
                    _ => call
                        .reply_host(request, request.response(mode != "deny").unwrap())
                        .unwrap(),
                }
            }
            terminal = call.try_recv();
            terminal.is_some()
        });
        assert!(terminal.unwrap().is_err(), "{mode} must not accept output");
        assert_eq!(exec.load(Ordering::Acquire), 1, "{mode}");
        assert_eq!(out.load(Ordering::Acquire), 1, "{mode}");
        assert!(call.try_host_request().is_none());
    }
}
#[test]
#[ignore = "requires actual sealed CELL_HOST_TASK_MODULE and CELL_HOST_TASK_VECTORS built from SDK examples"]
fn actual_sdk_guest_matches_direct_rust_vectors_after_real_parent_replies() {
    let bytes = std::fs::read(std::env::var("CELL_HOST_TASK_MODULE").unwrap()).unwrap();
    let module = Arc::new(ValidatedModule::validate(bytes.into()).unwrap());
    let vectors: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::env::var("CELL_HOST_TASK_VECTORS").unwrap()).unwrap(),
    )
    .unwrap();
    for vector in vectors["vectors"].as_array().unwrap() {
        let decode = |value: &serde_json::Value| {
            let text = value.as_str().unwrap();
            (0..text.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
                .collect::<Vec<_>>()
        };
        let request = decode(&vector["request_hex"]);
        let (call, execution, output) = submit(module.clone(), request);
        let mut progress = 0;
        let mut terminal = None;
        until(|| {
            if let Some(request) = call.try_host_request() {
                progress += 1;
                let actual = request.guest().unwrap();
                assert_eq!(actual.total, vector["iterations"].as_u64().unwrap());
                call.reply_host(request, request.response(true).unwrap())
                    .unwrap();
            }
            terminal = call.try_recv();
            terminal.is_some()
        });
        let terminal = terminal.unwrap().unwrap();
        assert_eq!(terminal.control(), decode(&vector["expected_response_hex"]));
        assert!(progress > 0);
        assert!(progress <= 32);
        assert_eq!(execution.load(Ordering::Acquire), 1);
        assert_eq!(output.load(Ordering::Acquire), 0);
        drop(terminal);
        assert_eq!(output.load(Ordering::Acquire), 1);
    }
}
