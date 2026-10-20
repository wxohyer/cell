#![cfg(all(unix, not(target_arch = "wasm32"), feature = "process-fault-peer"))]
mod common;
use cell_blueprint_function_wasm::{ValidatedModule, process::*, process_protocol as wire};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

struct Credit(Arc<AtomicUsize>);
impl Drop for Credit {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
fn plan(mode: &str) -> HelperPlan {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_cell-function-fault-peer"));
    let digest = Sha256::digest(std::fs::read(&path).unwrap()).into();
    HelperPlan::new(path, digest, vec![mode.into()]).unwrap()
}
fn module(typed: bool, padded: bool) -> Arc<ValidatedModule> {
    let bytes = common::module(Default::default());
    let mut section = common::section();
    if typed {
        section.profile = "cell.typed.v1".into();
    }
    let mut out = wasm_encoder::Module::new();
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        let payload = payload.unwrap();
        if let Some((id, range)) = payload.as_section() {
            if matches!(&payload, wasmparser::Payload::CustomSection(c) if c.name() == "cell.blueprint.functions.v1")
            {
                if padded {
                    out.section(&wasm_encoder::CustomSection {
                        name: "test-padding".into(),
                        data: vec![0; 512 * 1024].into(),
                    });
                }
                out.section(&wasm_encoder::CustomSection {
                    name: "cell.blueprint.functions.v1".into(),
                    data: section.canonical_bytes().unwrap().into(),
                });
            } else {
                let start = usize::try_from(range.start).unwrap();
                let end = usize::try_from(range.end).unwrap();
                out.section(&wasm_encoder::RawSection {
                    id,
                    data: &bytes[start..end],
                });
            }
        }
    }
    Arc::new(ValidatedModule::validate(out.finish().into()).unwrap())
}
fn request(typed: bool, padded: bool) -> Request {
    let req = Request::new(
        [9; 16],
        module(typed, padded),
        0,
        [3; 32],
        [4; 48],
        if typed {
            vec![]
        } else {
            b"untrusted mock bytes".to_vec()
        },
    )
    .unwrap();
    if typed {
        req.with_payload_slots(BTreeMap::from([(1, vec![7; 1024 * 1024])]), 1024 * 1024, 1)
            .unwrap()
    } else {
        req
    }
}
fn wait(task: &ProcessTask) -> Result<ProcessOutput, ProcessError> {
    let at = Instant::now();
    loop {
        if let Some(result) = task.try_recv() {
            assert!(task.try_recv().is_none(), "one receipt only");
            return result;
        }
        assert!(
            at.elapsed() < Duration::from_secs(16),
            "phase {:?}, pid {:?}",
            task.phase(),
            task.pid()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn wait_phase(task: &ProcessTask, wanted: Phase) {
    let at = Instant::now();
    while task.phase() != wanted {
        assert!(
            at.elapsed() < Duration::from_secs(3),
            "phase {:?} expected {:?}",
            task.phase(),
            wanted
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn reaped(pid: u32) {
    let mut status = 0;
    assert_eq!(
        unsafe { libc::waitpid(pid as i32, &mut status, libc::WNOHANG) },
        -1
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD),
        "supervisor already waited its exact child"
    );
}
#[test]
fn candidate_is_untrusted_and_actual_reap_precedes_receipt_and_credit_refund() {
    for typed in [false, true] {
        let supervisor = Supervisor::new(plan("echo"));
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let task = supervisor
            .launch(
                Admission::begin(),
                request(typed, false),
                Box::new(Credit(execution.clone())),
                Box::new(Credit(output.clone())),
            )
            .unwrap();
        let result = wait(&task).unwrap();
        reaped(result.pid());
        assert_eq!(execution.load(Ordering::SeqCst), 1);
        assert_eq!(supervisor.active_jobs(), 0);
        assert_eq!(supervisor.drain_state().owned_credits, 1);
        assert!(
            !supervisor.drain_state().is_settled(),
            "the original candidate still owns its output guard"
        );
        assert_eq!(result.status(), 0);
        assert_eq!(output.load(Ordering::SeqCst), 0);
        if typed {
            assert!(result.control().is_empty());
            assert_eq!(result.payloads()[&1], vec![7; 1024 * 1024]);
        } else {
            assert_eq!(result.control(), b"untrusted mock bytes");
        }
        // Retain the same candidate for caller FIFO retry; no second execution.
        assert_eq!(output.load(Ordering::SeqCst), 0);
        drop(result);
        assert_eq!(output.load(Ordering::SeqCst), 1);
        assert!(supervisor.drain_state().is_settled());
    }
}
#[test]
fn full_status1_wire_is_preserved_without_granting_business_authority() {
    let supervisor = Supervisor::new(plan("status1"));
    let task = supervisor
        .launch(
            Admission::begin(),
            request(false, false),
            Box::new(()),
            Box::new(()),
        )
        .unwrap();
    let output = wait(&task).unwrap();
    assert_eq!(output.status(), 1);
    assert_eq!(output.control(), vec![1; wire::MAX_CONTROL]);
    reaped(output.pid());
}
#[test]
fn malformed_identity_order_partial_and_double_terminal_are_system_failures() {
    for mode in [
        "partial-header",
        "partial-body",
        "oversized",
        "unknown-kind",
        "bad-version",
        "zero-nonce",
        "early-candidate",
        "wrong-policy",
        "wrong-digest",
        "wrong-nonce",
        "wrong-profile",
        "double-terminal",
        "partial-result",
        "output-over-budget",
        "eof",
        "crash",
        "child-failure",
        "stderr-flood",
    ] {
        let supervisor = Supervisor::new(plan(mode));
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let task = supervisor
            .launch(
                Admission::begin(),
                request(false, false),
                Box::new(Credit(execution.clone())),
                Box::new(Credit(output.clone())),
            )
            .unwrap();
        let err = wait(&task).err().expect(mode);
        assert!(
            matches!(
                err.kind,
                ErrorKind::Protocol
                    | ErrorKind::Crash
                    | ErrorKind::Io
                    | ErrorKind::Trap
                    | ErrorKind::Budget
            ),
            "{mode}: {err:?}"
        );
        if let Some(pid) = task.pid() {
            reaped(pid);
        }
        assert_eq!(execution.load(Ordering::SeqCst), 1, "{mode}");
        assert_eq!(output.load(Ordering::SeqCst), 1, "{mode}");
        assert_eq!(supervisor.active_jobs(), 0, "{mode}");
    }
}
#[test]
fn independent_parent_wall_covers_prepare_execution_read_write_and_fake_success() {
    for mode in [
        "no-hello",
        "blocked-send",
        "hang-prepare",
        "hang-execute",
        "hang-read",
        "fake-success",
    ] {
        let supervisor = Supervisor::new(plan(mode));
        let at = Instant::now();
        let task = supervisor
            .launch(
                Admission::begin(),
                request(false, mode == "blocked-send"),
                Box::new(()),
                Box::new(()),
            )
            .unwrap();
        let err = wait(&task).err().expect(mode);
        assert_eq!(err.kind, ErrorKind::Timeout, "{mode}: {err:?}");
        assert!(at.elapsed() < Duration::from_secs(15), "{mode}");
        reaped(task.pid().unwrap());
        assert_eq!(supervisor.active_jobs(), 0);
    }
}
#[test]
fn cancellation_and_drop_keep_credits_until_actual_child_exit() {
    for (mode, phase) in [
        ("late-ready", Phase::Starting),
        ("hang-prepare", Phase::Preparing),
        ("hang-execute", Phase::Executing),
        ("fake-success", Phase::Receiving),
    ] {
        let supervisor = Supervisor::new(plan(mode));
        let execution = Arc::new(AtomicUsize::new(0));
        let output = Arc::new(AtomicUsize::new(0));
        let task = supervisor
            .launch(
                Admission::begin(),
                request(false, false),
                Box::new(Credit(execution.clone())),
                Box::new(Credit(output.clone())),
            )
            .unwrap();
        wait_phase(&task, phase);
        assert_eq!(execution.load(Ordering::SeqCst), 0);
        task.cancel();
        let err = wait(&task).err().expect(mode);
        assert_eq!(err.kind, ErrorKind::Cancelled, "{mode}");
        if let Some(pid) = task.pid() {
            reaped(pid);
        }
        assert_eq!(execution.load(Ordering::SeqCst), 1);
        assert_eq!(output.load(Ordering::SeqCst), 1);
        assert!(supervisor.drain_state().is_settled());
    }
    let supervisor = Supervisor::new(plan("no-hello"));
    let execution = Arc::new(AtomicUsize::new(0));
    let task = supervisor
        .launch(
            Admission::begin(),
            request(false, false),
            Box::new(Credit(execution.clone())),
            Box::new(()),
        )
        .unwrap();
    drop(task);
    let at = Instant::now();
    while !supervisor.drain_state().is_settled() {
        assert!(at.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(execution.load(Ordering::SeqCst), 1);
}

#[test]
fn drain_observation_retains_original_supervisor_after_task_drop_until_actual_reap() {
    let supervisor = Supervisor::new(plan("hang-execute"));
    let original = supervisor.clone();
    let execution = Arc::new(AtomicUsize::new(0));
    let output = Arc::new(AtomicUsize::new(0));
    let task = supervisor
        .launch(
            Admission::begin(),
            request(false, false),
            Box::new(Credit(execution.clone())),
            Box::new(Credit(output.clone())),
        )
        .unwrap();
    wait_phase(&task, Phase::Executing);
    let pid = task.pid().unwrap();
    assert_eq!(original.drain_state().active_jobs, 1);
    assert_eq!(original.drain_state().owned_credits, 2);
    drop(task); // request cancellation; keep observing the same original owner
    let end = Instant::now() + Duration::from_secs(4);
    while !original.drain_state().is_settled() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(2));
    }
    reaped(pid);
    assert_eq!(execution.load(Ordering::Acquire), 1);
    assert_eq!(output.load(Ordering::Acquire), 1);
    assert_eq!(original.drain_state(), supervisor.drain_state());
}
#[test]
fn helper_plan_rejects_missing_relative_and_mismatched_hash_without_cargo_lookup() {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_cell-function-fault-peer"));
    assert!(HelperPlan::new(path, [0; 32], vec![]).is_err());
    assert!(HelperPlan::new(PathBuf::from("cell-function-fault-peer"), [0; 32], vec![]).is_err());
    assert!(
        HelperPlan::new(
            PathBuf::from("/Volumes/App/codex/no-such-controlled-helper"),
            [0; 32],
            vec![]
        )
        .is_err()
    );
}
