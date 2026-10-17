#![cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
use cell_blueprint_function::{CallArguments, OwnedOutputs, ScalarValue, animator_host as sdk};
use cell_blueprint_function_wasm::{
    ValidatedModule, controlled_host::Context, process::*, real_profiles::*,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
#[path = "support/animator_faults.rs"]
mod faults;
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
    entry: u32,
    wire: Vec<u8>,
) -> (ProcessCall, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let call = backend()
        .submit_animator(
            Admission::begin(),
            [5; 16],
            module,
            entry,
            [6; 32],
            [7; 48],
            wire,
            Box::new(Credit(execution.clone())),
            Box::new(Credit(output.clone())),
            Context::new([8; 32]).unwrap(),
        )
        .unwrap();
    (call, execution, output)
}
fn input(module: &ValidatedModule, entry: u32) -> Vec<u8> {
    let binding = module
        .section()
        .entries
        .iter()
        .find(|e| e.entry_key == entry)
        .unwrap();
    let spec = module
        .section()
        .library
        .functions
        .iter()
        .find(|f| f.id == binding.function_id)
        .unwrap();
    let inputs = if spec.inputs.is_empty() {
        BTreeMap::new()
    } else {
        BTreeMap::from([("seconds".into(), ScalarValue::Number(0.75))])
    };
    sdk::encode_request(
        spec,
        &CallArguments {
            inputs,
            parameters: Default::default(),
        },
        Default::default(),
    )
    .unwrap()
}
fn until(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(18);
    while !f() {
        assert!(
            Instant::now() < end,
            "actual Animator helper did not retire"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn one_animator_request_real_reply_and_actual_reap_keep_original_guards() {
    for mode in ["read", "seek"] {
        let module = faults::module(mode);
        let (call, exec, out) = submit(module.clone(), 0, input(&module, 0));
        let mut pending = None;
        until(|| {
            pending = call.try_animator_request();
            pending.is_some()
        });
        assert!(call.try_host_request().is_none());
        assert!(call.try_number_request().is_none());
        let pending = pending.unwrap();
        let request = pending.guest().unwrap();
        assert_eq!(request.op, if mode == "read" { 4 } else { 5 });
        assert_eq!(exec.load(Ordering::Acquire), 0);
        assert!(call.try_recv().is_none());
        let reply = pending
            .response(0, if mode == "read" { 0.5 } else { 0.0 })
            .unwrap();
        call.reply_animator(pending, reply).unwrap();
        assert!(call.reply_animator(pending, reply).is_err());
        let mut result = None;
        until(|| {
            result = call.try_recv();
            result.is_some()
        });
        let result = result.unwrap().unwrap();
        assert!(matches!(result.outcome(), CheckedOutcome::Scalar(_)));
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 0);
        drop(result);
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}
#[test]
fn parent_typed_failure_survives_malicious_guest_success_after_ack() {
    for (status, kind) in [
        (1, ErrorKind::Permission),
        (2, ErrorKind::Budget),
        (3, ErrorKind::Cancelled),
        (4, ErrorKind::Unavailable),
        (5, ErrorKind::InvalidInput),
        (6, ErrorKind::Protocol),
    ] {
        let module = faults::module("read");
        let (call, exec, out) = submit(module.clone(), 0, input(&module, 0));
        let mut result = None;
        let mut calls = 0;
        until(|| {
            if let Some(request) = call.try_animator_request() {
                calls += 1;
                call.reply_animator(request, request.response(status, 0.0).unwrap())
                    .unwrap();
            }
            result = call.try_recv();
            result.is_some()
        });
        assert_eq!(calls, 1);
        assert_eq!(result.unwrap().err().unwrap().kind, kind);
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}
#[test]
fn forbidden_operation_nan_reserved_repeat_and_postwrite_trap_never_write_twice() {
    for mode in [
        "read_wrong_op",
        "seek_wrong_op",
        "seek_nan",
        "seek_negative_zero",
        "read_reserved",
        "seek_sequence",
        "seek_repeat",
        "seek_trap_after_ack",
    ] {
        let module = faults::module(mode);
        let (call, exec, out) = submit(module.clone(), 0, input(&module, 0));
        let mut writes = 0;
        let mut result = None;
        until(|| {
            if let Some(request) = call.try_animator_request() {
                writes += 1;
                assert_eq!(request.guest().unwrap().op, sdk::SEEK_OP);
                call.reply_animator(request, request.response(0, 0.0).unwrap())
                    .unwrap();
            }
            result = call.try_recv();
            result.is_some()
        });
        assert!(result.unwrap().is_err(), "{mode}");
        assert_eq!(
            writes,
            if mode.ends_with("repeat") || mode.ends_with("trap_after_ack") {
                1
            } else {
                0
            },
            "{mode}"
        );
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}
#[test]
fn animator_cancelled_or_missing_parent_reply_remains_once_only() {
    for cancel in [true, false] {
        let module = faults::module("seek");
        let (call, exec, out) = submit(module.clone(), 0, input(&module, 0));
        let mut pending = None;
        until(|| {
            pending = call.try_animator_request();
            pending.is_some()
        });
        let request = pending.unwrap();
        assert_eq!(exec.load(Ordering::Acquire), 0);
        if cancel {
            call.cancel();
        }
        let mut result = None;
        until(|| {
            result = call.try_recv();
            result.is_some()
        });
        assert_eq!(
            result.unwrap().err().unwrap().kind,
            if cancel {
                ErrorKind::Cancelled
            } else {
                ErrorKind::Timeout
            }
        );
        assert!(
            call.reply_animator(request, request.response(0, 0.0).unwrap())
                .is_err()
        );
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}
#[test]
#[ignore = "requires actual sealed CELL_ANIMATOR_MODULE from SDK animator_guest"]
fn actual_sdk_animator_tasks_resume_from_typed_parent_receipts() {
    let module = Arc::new(
        ValidatedModule::validate(
            std::fs::read(std::env::var("CELL_ANIMATOR_MODULE").unwrap())
                .unwrap()
                .into(),
        )
        .unwrap(),
    );
    for binding in &module.section().entries {
        let spec = module
            .section()
            .library
            .functions
            .iter()
            .find(|f| f.id == binding.function_id)
            .unwrap();
        let read = spec.inputs.is_empty();
        let (call, exec, out) = submit(
            module.clone(),
            binding.entry_key,
            input(&module, binding.entry_key),
        );
        let mut requests = 0;
        let mut result = None;
        until(|| {
            if let Some(request) = call.try_animator_request() {
                requests += 1;
                let guest = request.guest().unwrap();
                assert_eq!(guest.op, if read { sdk::READ_OP } else { sdk::SEEK_OP });
                assert_eq!(guest.value, if read { 0.0 } else { 0.75 });
                call.reply_animator(
                    request,
                    request.response(0, if read { 42.25 } else { 0.0 }).unwrap(),
                )
                .unwrap();
            }
            result = call.try_recv();
            result.is_some()
        });
        assert_eq!(requests, 1);
        let result = result.unwrap().unwrap();
        let expected = if read {
            OwnedOutputs::from_return(42.25, &["seconds"]).unwrap()
        } else {
            OwnedOutputs::from_return((), &[]).unwrap()
        };
        let (_, wire) = sdk::encode_response(spec, Ok(expected), Default::default()).unwrap();
        assert_eq!(result.control(), wire);
        assert_eq!(exec.load(Ordering::Acquire), 1);
        assert_eq!(out.load(Ordering::Acquire), 0);
        drop(result);
        assert_eq!(out.load(Ordering::Acquire), 1);
    }
}

#[test]
#[ignore = "requires CELL_ANIMATOR_MODULE and direct Rust CELL_ANIMATOR_VECTORS"]
fn actual_sdk_animator_envelopes_match_independent_parent_oracle() {
    let module = Arc::new(
        ValidatedModule::validate(
            std::fs::read(std::env::var("CELL_ANIMATOR_MODULE").unwrap())
                .unwrap()
                .into(),
        )
        .unwrap(),
    );
    assert_eq!(module.section().library.id, "org.cell.probe.animator_host");
    let vectors: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::env::var("CELL_ANIMATOR_VECTORS").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        vectors["profile"],
        cell_blueprint_function_wasm::section::ANIMATOR_TASK_PROFILE
    );
    let decode = |value: &serde_json::Value| {
        let text = value.as_str().unwrap();
        assert!(text.len() <= 2 * 65536 && text.len() % 2 == 0);
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>()
    };
    for vector in vectors["vectors"].as_array().unwrap() {
        let entry = vector["entry_key"].as_u64().unwrap() as u32;
        let (call, execution, output) =
            submit(module.clone(), entry, decode(&vector["request_hex"]));
        let mut calls = 0;
        let mut receipt = None;
        until(|| {
            if let Some(request) = call.try_animator_request() {
                calls += 1;
                let actual = request.guest().unwrap();
                assert_eq!(
                    actual.encode().as_slice(),
                    decode(&vector["host_request_hex"])
                );
                let original =
                    sdk::HostAnimatorReply::decode(&decode(&vector["host_reply_hex"])).unwrap();
                sdk::validate_reply(&actual, &original).unwrap();
                let response = request.response(original.status, original.value).unwrap();
                assert_eq!(
                    response.guest_bytes().as_slice(),
                    decode(&vector["host_reply_hex"])
                );
                call.reply_animator(request, response).unwrap();
            }
            receipt = call.try_recv();
            receipt.is_some()
        });
        assert_eq!(calls, 1);
        let receipt = receipt.unwrap().unwrap();
        assert_eq!(receipt.control(), decode(&vector["expected_response_hex"]));
        assert!(matches!(receipt.outcome(), CheckedOutcome::Scalar(_)));
        assert_eq!(execution.load(Ordering::Acquire), 1);
        assert_eq!(output.load(Ordering::Acquire), 0);
        drop(receipt);
        assert_eq!(output.load(Ordering::Acquire), 1);
    }
}

#[test]
fn seek_range_is_decided_by_parent_and_never_applies_on_typed_refusal() {
    let module = faults::module("seek_range");
    let (call, execution, output) = submit(module.clone(), 0, input(&module, 0));
    let mut requests = 0;
    let mut receipt = None;
    until(|| {
        if let Some(request) = call.try_animator_request() {
            requests += 1;
            let actual = request.guest().unwrap();
            assert_eq!(actual.op, sdk::SEEK_OP);
            assert_eq!(actual.value, -1.0);
            // This platform reference provider rejects outside [0,1]; actual SceneHost
            // owns its real clip duration and is verified in the separate App gate.
            assert!(actual.value < 0.0);
            call.reply_animator(request, request.response(5, 0.0).unwrap())
                .unwrap();
        }
        receipt = call.try_recv();
        receipt.is_some()
    });
    assert_eq!(requests, 1);
    assert_eq!(
        receipt.unwrap().err().unwrap().kind,
        ErrorKind::InvalidInput
    );
    assert_eq!(execution.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 1);
}
