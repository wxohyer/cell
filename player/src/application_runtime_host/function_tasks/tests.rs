//! Actual Core WASM plus the real RunSession continuation, with no GUI or disk fixture.
use super::*;
use crate::functions::PreparedFunctionImplementation;
use blueprint_compiler::PortId;
use cell_blueprint_function::{CallableIdentity, ExactCallableRef};
use cell_blueprint_function_wasm::{ModuleEntry, ModuleSection, ValidatedModule};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_runtime::{OwnerKind, RunLimits};
use std::time::{Duration, Instant};
// Reuse the sealed ABI vectors used by both M2 platform backends. Test-only.
#[allow(dead_code)]
#[path = "../../../../blueprint_function_wasm/tests/support/native_faults.rs"]
mod faults;

use super::test_host::Host;

// These fixtures share the process-wide scalar ledger. One exercises its full
// capacity and must not race another fixture between observing zero and submit.
// Keep production reservation limits and concurrent calls within a run intact.
pub(super) fn scalar_fixture_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn fixture(
    fault: faults::Fault,
    limits: RunLimits,
) -> (RunSession, Host, InstanceHandle, EntryKey, PortId) {
    let module = Arc::new(ValidatedModule::validate(faults::build(fault).into()).unwrap());
    fixture_module(
        module,
        limits,
        blueprint_compiler::LibraryErrorMode::Propagate,
    )
}
fn prepared_module_fixture(
    module: Arc<ValidatedModule>,
    mode: blueprint_compiler::LibraryErrorMode,
) -> (Arc<CompiledLibraryCall>, Arc<PreparedFunctionLibraries>) {
    let library = Arc::new(module.section().library.clone());
    let entry = &module.section().entries[0];
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: entry.function_id.clone(),
            contract_version: entry.contract_version.clone(),
            contract_digest: entry.contract_digest.clone(),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "1".repeat(64)),
            module_digest: module.digest().into(),
            entry_key: 0,
            abi_version: 1,
            profile: "cell.scalar.v1".into(),
        },
    };
    let package_source = blueprint_compiler::LibraryPackageSource {
        project: cell_id::CellId::from_bytes([1; 16]).unwrap(),
        asset: cell_id::CellId::from_bytes([2; 16]).unwrap(),
        revision: cell_id::CellId::from_bytes([3; 16]).unwrap(),
    };
    let binding = Arc::new(
        CompiledLibraryCall::new(
            reference.clone(),
            &library,
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap()
        .with_error_mode(mode)
        .unwrap()
        .with_package_source(Some(package_source))
        .unwrap(),
    );
    let libraries = Arc::new(PreparedFunctionLibraries {
        implementations: vec![PreparedFunctionImplementation {
            entry: blueprint_compiler::LibraryCatalogEntry {
                library,
                reference,
                package_source: Some(package_source),
            },
            module,
            grant: FunctionExecutionGrant::approved(),
        }],
    });
    (binding, libraries)
}
fn fixture_module(
    module: Arc<ValidatedModule>,
    limits: RunLimits,
    mode: blueprint_compiler::LibraryErrorMode,
) -> (RunSession, Host, InstanceHandle, EntryKey, PortId) {
    let (binding, libraries) = prepared_module_fixture(module, mode);
    let mut host = Host {
        tasks: crate::application_runtime_host::fixture::task_host(libraries),
        calls: 0,
    };
    host.tasks.synchronize_gate(RunState::Running);
    let mut ids = SequenceIdGenerator::new(2_300_000);
    let source = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    };
    let mut program = CompiledProgram::new(source);
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "external",
        NodeKind::LibraryTask {
            call: binding.clone(),
        },
    ));
    for (id, port) in binding.inputs() {
        graph.add_node(Node::new(
            &port.key,
            NodeKind::Const {
                value: value_from_scalar(
                    cell_blueprint_function::ScalarValue::try_from(port.default.as_ref().unwrap())
                        .unwrap(),
                ),
            },
        ));
        graph
            .connect(&port.key, "out", "external", &id.to_string())
            .unwrap();
    }
    graph
        .connect_execution("begin", "then", "external")
        .unwrap();
    let result = ids.generate::<PortId>();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Float)]),
        },
    ));
    let output = binding
        .outputs()
        .iter()
        .find(|(_, port)| port.key == "result")
        .unwrap()
        .0;
    graph
        .connect(
            "external",
            &output.to_string(),
            "return",
            &result.to_string(),
        )
        .unwrap();
    graph
        .connect_execution("external", "completed", "return")
        .unwrap();
    if mode == blueprint_compiler::LibraryErrorMode::CaptureBusiness {
        graph.add_node(Node::new(
            "unexpected_capture",
            NodeKind::Return {
                outputs: BTreeMap::from([(result.to_string(), ValueType::Float)]),
            },
        ));
        graph.add_node(Node::new(
            "capture_sentinel",
            NodeKind::Const {
                value: Value::Float(-999.),
            },
        ));
        graph
            .connect(
                "capture_sentinel",
                "out",
                "unexpected_capture",
                &result.to_string(),
            )
            .unwrap();
        graph
            .connect_execution("external", "failed", "unexpected_capture")
            .unwrap();
    }
    let graph_id = ids.generate();
    let key = EntryKey::Task(ids.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Float,
            }],
        },
    );
    program.required_library_calls.push(binding);
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, Arc::new(program), Default::default(), &mut host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session.start(instance, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    assert_eq!(
        host.tasks.len(),
        1,
        "fixture admission after initial tick: observe={:?}; calls={}; retained={}; pending_keys={:?}",
        session.observe(),
        host.calls,
        host.tasks.retained,
        host.tasks.pending.keys().collect::<Vec<_>>()
    );
    (session, host, instance, key, result)
}
fn until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !predicate() {
        assert!(Instant::now() < deadline, "bounded native receipt timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn paused_real_wasm_receipt_queues_once_without_advancing_vm_or_active_clock() {
    let _ledger = scalar_fixture_guard();
    let (mut session, mut host, _, _, output) = fixture(faults::Fault::None, Default::default());
    let ticket = *host.tasks.pending.keys().next().unwrap();
    session.pause().unwrap();
    host.tasks.synchronize_gate(RunState::Paused);
    let paused_time = session.observe().active_time;
    assert_eq!(session.observe().ready_items, 0);
    until(|| {
        host.tasks.drain(&mut session).unwrap();
        host.tasks.len() == 0
    });
    assert_eq!(host.tasks.retained, 0);
    assert_eq!(session.observe().state, RunState::Paused);
    assert_eq!(
        session.observe().ready_items,
        1,
        "one accepted FIFO receipt"
    );
    assert_eq!(
        session.observe().tasks,
        1,
        "the original VM remains suspended"
    );
    for _ in 0..3 {
        host.tasks.drain(&mut session).unwrap();
        session.tick(Duration::from_secs(5), &mut host).unwrap();
        assert_eq!(session.observe().active_time, paused_time);
        assert_eq!(session.observe().ready_items, 1);
        assert!(session.take_completed().is_empty());
    }
    assert_eq!(
        session
            .complete_library_task(ticket, Ok(Default::default()))
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidHandle
    );
    session.resume().unwrap();
    host.tasks.synchronize_gate(RunState::Running);
    session.tick(Duration::ZERO, &mut host).unwrap();
    let completed = session.take_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].values[&output], Value::Float(12.5));
    for _ in 0..3 {
        host.tasks.drain(&mut session).unwrap();
        session.tick(Duration::ZERO, &mut host).unwrap();
        assert!(session.take_completed().is_empty());
    }
    assert_eq!(host.calls, 1);
    assert_eq!(session.observe().tasks, 0);
}
#[test]
fn rejected_tuple_and_business_failure_publish_no_partial_values() {
    let _ledger = scalar_fixture_guard();
    for (fault, kind) in [
        (faults::Fault::PartialTuple, LibraryCallErrorKind::Output),
        (faults::Fault::Business, LibraryCallErrorKind::Business),
    ] {
        let (mut session, mut host, _, _, _) = fixture(fault, Default::default());
        until(|| {
            host.tasks.drain(&mut session).unwrap();
            host.tasks.len() == 0
        });
        session.tick(Duration::ZERO, &mut host).unwrap();
        assert!(session.take_completed().is_empty());
        let observation = session.observe();
        let error = observation
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap();
        assert_eq!(error.kind, kind);
        if kind == LibraryCallErrorKind::Business {
            assert_eq!(error.field.as_deref(), Some("a"));
        }
        assert_eq!(host.tasks.retained, 0);
    }
}
#[test]
fn full_runtime_queue_retains_exact_result_without_resubmitting_guest() {
    let _ledger = scalar_fixture_guard();
    let (mut session, mut host, instance, key, output) = fixture(
        faults::Fault::None,
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
    );
    session.start(instance, key, Default::default()).unwrap();
    until(|| {
        host.tasks.drain(&mut session).unwrap();
        host.tasks.pending.values().any(|p| p.completed.is_some())
    });
    assert_eq!(host.tasks.len(), 1);
    assert_eq!(host.calls, 1);
    for _ in 0..4 {
        host.tasks.drain(&mut session).unwrap();
    }
    assert_eq!(host.calls, 1);
    session.tick(Duration::ZERO, &mut host).unwrap();
    until(|| {
        host.tasks.drain(&mut session).unwrap();
        session.tick(Duration::ZERO, &mut host).unwrap();
        host.tasks.len() == 0
    });
    let completed = session.take_completed();
    assert_eq!(completed.len(), 2);
    assert!(
        completed
            .iter()
            .all(|result| result.values[&output] == Value::Float(12.5))
    );
    assert_eq!(host.calls, 2);
}
#[test]
fn slot_reservation_cancel_scope_and_owner_retirement_are_bounded() {
    let _ledger = scalar_fixture_guard();
    // Cancelled work in other Runs can still own physical credits until reap.
    // Observe the existing ledger; never reset it or retry a failed invocation.
    #[cfg(unix)]
    let scalar_baseline = {
        until(|| super::native::scalar_retention_slots_for_test() == 0);
        super::native::scalar_retention_slots_for_test()
    };
    let (mut session, mut host, instance, _, _) = fixture(faults::Fault::None, Default::default());
    let (ticket, pending) = host.tasks.pending.iter().next().unwrap();
    let ticket = *ticket;
    let scope = pending.scope;
    let call = pending.call.clone();
    let binding = pending.binding.clone();
    let arguments = binding
        .inputs()
        .iter()
        .map(|(id, p)| {
            (
                *id,
                value_from_scalar(
                    cell_blueprint_function::ScalarValue::try_from(p.default.as_ref().unwrap())
                        .unwrap(),
                ),
            )
        })
        .collect::<NamedValues>();
    for ordinal in 1..TASK_LIMIT {
        let mut next_call = call.clone();
        next_call.ordinal += ordinal as u64;
        host.tasks
            .begin(&scope, &next_call, &binding, arguments.clone())
            .unwrap();
    }
    let mut extra = call.clone();
    extra.ordinal += 100;
    assert_eq!(
        host.tasks
            .begin(&scope, &extra, &binding, arguments)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(host.tasks.retained, RETAINED_LIMIT);
    let mut foreign = scope;
    foreign.invocation = SystemIdGenerator.generate();
    host.tasks
        .cancel(&foreign, ticket, CancelDisposition::CancelWork);
    assert_eq!(host.tasks.len(), TASK_LIMIT);
    host.tasks
        .cancel(&scope, ticket, CancelDisposition::DetachReceipt);
    assert_eq!(host.tasks.len(), TASK_LIMIT);
    #[cfg(unix)]
    let reaped = {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let observed = Arc::new(AtomicUsize::new(0));
        for pending in host.tasks.pending.values_mut() {
            let observed = observed.clone();
            pending
                .task
                .as_mut()
                .unwrap()
                .set_completion_waker(Some(Arc::new(move || {
                    observed.fetch_add(1, Ordering::Release);
                })));
        }
        observed
    };
    session.destroy_owner(instance.owner, &mut host).unwrap();
    assert_eq!(host.tasks.len(), 0);
    assert_eq!(host.tasks.retained, 0);
    // A terminal wake follows actual reap and Supervisor job-slot refund.
    // The original ledger separately proves all output/execution credits left.
    #[cfg(unix)]
    until(|| {
        reaped.load(std::sync::atomic::Ordering::Acquire) == TASK_LIMIT
            && super::native::scalar_retention_slots_for_test() == scalar_baseline
    });
}
#[test]
fn revoked_grant_becomes_permission_failure_and_tiny_queue_never_retries_forever() {
    let _ledger = scalar_fixture_guard();
    let (mut session, mut host, _, _, _) = fixture(faults::Fault::None, Default::default());
    host.tasks.pending.values().next().unwrap().grant.revoke();
    host.tasks.drain(&mut session).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(session.take_completed().is_empty());
    assert_eq!(
        session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Permission
    );
    let (mut session, mut host, _, _, _) = fixture(
        faults::Fault::None,
        RunLimits {
            event_bytes: 1,
            ..Default::default()
        },
    );
    until(|| host.tasks.drain(&mut session).is_err());
    assert_eq!(host.tasks.len(), 0);
    assert_eq!(host.tasks.retained, 0);
}

#[test]
fn grant_revocation_replaces_a_successful_backpressured_receipt_without_reexecuting_guest() {
    let _ledger = scalar_fixture_guard();
    let (mut session, mut host, instance, key, _) = fixture(
        faults::Fault::None,
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
    );
    let ticket = *host.tasks.pending.keys().next().unwrap();
    // Keep the real Runtime FIFO full while the first guest actually finishes.
    session.start(instance, key, Default::default()).unwrap();
    until(|| {
        host.tasks.drain(&mut session).unwrap();
        host.tasks
            .pending
            .get(&ticket)
            .is_some_and(|pending| pending.completed.as_ref().is_some_and(Result::is_ok))
    });
    let pending = host.tasks.pending.get(&ticket).unwrap();
    assert!(
        pending.output.is_some(),
        "successful NativeOutput still owns staging"
    );
    let old_result = pending.completed.as_ref().unwrap().clone();
    pending.grant.revoke();
    host.tasks.drain(&mut session).unwrap();
    let pending = host.tasks.pending.get(&ticket).unwrap();
    assert!(
        pending.output.is_none(),
        "revocation releases successful NativeOutput"
    );
    assert_eq!(
        pending
            .completed
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Permission
    );
    assert_eq!(host.tasks.retained, RESULT_RESERVATION);
    assert_eq!(host.calls, 1);
    // The queued second VM must fail authorization before any second guest starts.
    session.tick(Duration::ZERO, &mut host).unwrap();
    host.tasks.drain(&mut session).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    assert_eq!(host.tasks.len(), 0);
    assert_eq!(host.tasks.retained, 0);
    assert!(session.take_completed().is_empty());
    assert_eq!(session.observe().tasks, 0);
    let observation = session.observe();
    let denials = observation
        .diagnostics
        .iter()
        .filter_map(|error| error.library_error.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(
        denials.len(),
        2,
        "both real VM invocations fail through typed authorization"
    );
    assert!(
        denials
            .iter()
            .all(|error| error.kind == LibraryCallErrorKind::Permission)
    );
    assert_eq!(
        session
            .complete_library_task(ticket, old_result)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidHandle,
        "the old successful result cannot replace the accepted denial"
    );
}

#[test]
fn real_native_result_cannot_revive_a_stopped_run_or_retired_owner_or_enter_a_new_run() {
    let _ledger = scalar_fixture_guard();
    for stop_run in [false, true] {
        let (mut session, mut host, instance, _, _) =
            fixture(faults::Fault::None, Default::default());
        let ticket = *host.tasks.pending.keys().next().unwrap();
        let binding = host.tasks.pending[&ticket].binding.clone();
        // Hold an actual terminal platform receipt outside the admission pump to
        // reproduce a late-delivery race without inventing scalar output values.
        let mut receipt = None;
        until(|| {
            receipt = host
                .tasks
                .pending
                .get_mut(&ticket)
                .unwrap()
                .task
                .as_mut()
                .unwrap()
                .poll();
            receipt.is_some()
        });
        let receipt = receipt.unwrap().unwrap();
        let values = outputs(&binding, receipt.values(&binding).unwrap()).unwrap();
        let original_run = session.observe().run;
        if stop_run {
            session.stop(&mut host);
        } else {
            session.destroy_owner(instance.owner, &mut host).unwrap();
        }
        host.tasks.drain(&mut session).unwrap();
        assert_eq!(host.tasks.len(), 0);
        assert_eq!(host.tasks.retained, 0);
        assert_eq!(session.observe().tasks, 0);
        assert!(session.take_completed().is_empty());
        assert_eq!(
            session
                .complete_library_task(ticket, Ok(values.clone()))
                .unwrap_err()
                .kind,
            RuntimeErrorKind::InvalidHandle
        );
        let (mut next, mut next_host, _, _, output) =
            fixture(faults::Fault::None, Default::default());
        assert_ne!(next.observe().run, original_run);
        assert_eq!(
            next.complete_library_task(ticket, Ok(values))
                .unwrap_err()
                .kind,
            RuntimeErrorKind::InvalidHandle
        );
        until(|| {
            next_host.tasks.drain(&mut next).unwrap();
            next_host.tasks.len() == 0
        });
        next.tick(Duration::ZERO, &mut next_host).unwrap();
        let completed = next.take_completed();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].values[&output], Value::Float(12.5));
        assert_eq!(host.calls, 1);
        assert_eq!(next_host.calls, 1);
        drop(receipt); // Original NativeOutput permit remains owned until here.
    }
}

#[test]
fn revoking_grant_after_paused_fifo_admission_preserves_the_already_accepted_result() {
    let _ledger = scalar_fixture_guard();
    let (mut session, mut host, instance, key, output) =
        fixture(faults::Fault::None, Default::default());
    let grant = host.tasks.pending.values().next().unwrap().grant.clone();
    session.pause().unwrap();
    host.tasks.synchronize_gate(RunState::Paused);
    until(|| {
        host.tasks.drain(&mut session).unwrap();
        host.tasks.len() == 0
    });
    assert_eq!(session.observe().ready_items, 1);
    grant.revoke();
    host.tasks.drain(&mut session).unwrap();
    assert_eq!(
        session.observe().ready_items,
        1,
        "App cannot rewrite an accepted Runtime receipt"
    );
    session.resume().unwrap();
    host.tasks.synchronize_gate(RunState::Running);
    session.tick(Duration::ZERO, &mut host).unwrap();
    let completed = session.take_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].values[&output], Value::Float(12.5));
    // Subsequent invocations do reauthorize and cannot reuse that accepted result.
    session.start(instance, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    assert!(session.take_completed().is_empty());
    assert_eq!(
        session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Permission
    );
}

#[test]
fn stop_and_owner_retirement_clear_already_accepted_paused_fifo_receipts() {
    let _ledger = scalar_fixture_guard();
    for stop_run in [false, true] {
        let (mut session, mut host, instance, _, _) =
            fixture(faults::Fault::None, Default::default());
        let ticket = *host.tasks.pending.keys().next().unwrap();
        session.pause().unwrap();
        host.tasks.synchronize_gate(RunState::Paused);
        until(|| {
            host.tasks.drain(&mut session).unwrap();
            host.tasks.len() == 0
        });
        assert_eq!(session.observe().ready_items, 1);
        if stop_run {
            session.stop(&mut host);
        } else {
            session.destroy_owner(instance.owner, &mut host).unwrap();
        }
        assert_eq!(session.observe().ready_items, 0);
        assert_eq!(session.observe().tasks, 0);
        assert!(session.take_completed().is_empty());
        host.tasks.drain(&mut session).unwrap();
        assert_eq!(
            session
                .complete_library_task(ticket, Ok(Default::default()))
                .unwrap_err()
                .kind,
            RuntimeErrorKind::InvalidHandle
        );
        assert_eq!(host.tasks.len(), 0);
        assert_eq!(host.tasks.retained, 0);
        assert_eq!(host.calls, 1);
        if stop_run {
            assert!(session.resume().is_err());
        } else {
            session.resume().unwrap();
            session.tick(Duration::ZERO, &mut host).unwrap();
            assert!(session.take_completed().is_empty());
        }
    }
}

#[test]
fn m6a_actual_app_capture_keeps_undeclared_and_malformed_guest_errors_as_faults() {
    let _ledger = scalar_fixture_guard();
    // Keep the real Business vector declaration/ABI and mutate only its emitted
    // response bytes, with identical length so WASM data offsets remain exact.
    let original = faults::build(faults::Fault::Business);
    let marker = br#"{"wire_version":1,"error":{"code":"org.example.math.invalid_input""#;
    let positions: Vec<_> = original
        .windows(marker.len())
        .enumerate()
        .filter_map(|(offset, bytes)| (bytes == marker).then_some(offset))
        .collect();
    assert_eq!(
        positions.len(),
        1,
        "match guest response, not contract declaration"
    );
    for malformed_utf8 in [false, true] {
        let mut bytes = original.clone();
        let start = positions[0];
        if malformed_utf8 {
            bytes[start] = 0xff;
        } else {
            let declared = b"org.example.math.invalid_input";
            let undeclared = b"org.example.math.unknown_input";
            assert_eq!(declared.len(), undeclared.len());
            let offset = marker
                .windows(declared.len())
                .position(|v| v == declared)
                .unwrap();
            bytes[start + offset..start + offset + declared.len()].copy_from_slice(undeclared);
        }
        let module = Arc::new(ValidatedModule::validate(bytes.into()).unwrap());
        let (mut session, mut host, _, _, _) = fixture_module(
            module,
            Default::default(),
            blueprint_compiler::LibraryErrorMode::CaptureBusiness,
        );
        until(|| {
            host.tasks.drain(&mut session).unwrap();
            host.tasks.len() == 0
        });
        session.tick(Duration::ZERO, &mut host).unwrap();
        assert!(session.take_completed().is_empty());
        let observation = session.observe();
        let error = observation
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap();
        let (kind, code) = if malformed_utf8 {
            (LibraryCallErrorKind::Output, "cell.sdk.invalid_output")
        } else {
            (LibraryCallErrorKind::Protocol, "cell.sdk.undeclared_error")
        };
        assert_eq!(
            error.kind, kind,
            "malformed_utf8={malformed_utf8}: system errors must not branch as Business"
        );
        assert_eq!(error.code, code);
        assert_eq!(host.calls, 1);
        assert_eq!(host.tasks.retained, 0);
    }
}

#[cfg(unix)]
#[test]
fn real_process_idle_completion_wakes_host_once_and_paused_receipt_never_steps_vm() {
    let _ledger = scalar_fixture_guard();
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (mut session, mut host, _, _, _) = fixture(faults::Fault::None, Default::default());
    session.pause().unwrap();
    host.tasks.synchronize_gate(RunState::Paused);
    let clock = session.observe().active_time;
    let count = Arc::new(AtomicUsize::new(0));
    let changed = count.clone();
    host.tasks
        .pending
        .values_mut()
        .next()
        .unwrap()
        .task
        .as_mut()
        .unwrap()
        .set_completion_waker(Some(Arc::new(move || {
            changed.fetch_add(1, Ordering::AcqRel);
        })));
    // No drain/tick while the UI is idle. Actual helper reap must wake it.
    until(|| count.load(Ordering::Acquire) > 0);
    assert!(host.tasks.scalar_receipt_ready_for_test());
    assert_eq!(count.load(Ordering::Acquire), 1);
    assert_eq!(session.observe().ready_items, 0);
    host.tasks.drain(&mut session).unwrap();
    assert_eq!(host.calls, 1);
    assert_eq!(session.observe().ready_items, 1);
    assert_eq!(session.observe().state, RunState::Paused);
    assert_eq!(session.observe().active_time, clock);
    assert!(session.take_completed().is_empty());
}

#[test]
fn scalar_manual_fixture_keeps_exact_package_source_and_rejects_missing_or_foreign_source() {
    let module =
        Arc::new(ValidatedModule::validate(faults::build(faults::Fault::None).into()).unwrap());
    let (binding, libraries) =
        prepared_module_fixture(module, blueprint_compiler::LibraryErrorMode::Propagate);
    let source = binding
        .package_source()
        .expect("fixture preserves its prepared catalog source");
    assert_eq!(
        libraries.resolve(&binding).unwrap().entry.package_source,
        Some(source)
    );
    let missing = (*binding).clone().with_package_source(None).unwrap();
    let missing_error = libraries.resolve(&missing).err().unwrap();
    assert_eq!(missing_error.kind, LibraryCallErrorKind::Protocol);
    assert_eq!(missing_error.code, "cell.library.package_source");
    for field in ["project", "asset", "revision"] {
        let mut foreign = source;
        match field {
            "project" => foreign.project = cell_id::CellId::from_bytes([4; 16]).unwrap(),
            "asset" => foreign.asset = cell_id::CellId::from_bytes([4; 16]).unwrap(),
            _ => foreign.revision = cell_id::CellId::from_bytes([4; 16]).unwrap(),
        }
        let wrong = (*binding)
            .clone()
            .with_package_source(Some(foreign))
            .unwrap();
        let error = libraries.resolve(&wrong).err().unwrap();
        assert_eq!(
            error.kind,
            LibraryCallErrorKind::Unavailable,
            "foreign {field} must not select a same-digest package"
        );
    }
}
