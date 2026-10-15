//! Controlled completion receipts through the actual Runtime ticket/FIFO.
//! These tests do not stand in for the App's real guest execution tests.
use super::*;
use blueprint::*;
use blueprint_definition::function_library::*;
use blueprint_definition::{LibraryErrorMode, PortId, library_error_port_id};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[derive(Default)]
struct CaptureHost {
    tickets: Vec<HostTaskHandle>,
    cancelled: usize,
}
impl HostDispatcher for CaptureHost {
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        self.tickets.push(ticket);
        Ok(ticket)
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
}

struct Fixture {
    session: RunSession,
    host: CaptureHost,
    instance: InstanceHandle,
    key: EntryKey,
    call: Arc<CompiledLibraryCall>,
    result: PortId,
}
impl Fixture {
    fn start(&mut self) -> HostTaskHandle {
        let before = self.host.tickets.len();
        self.session
            .start(self.instance, self.key, Default::default())
            .unwrap();
        for _ in 0..20 {
            self.session.tick(Duration::ZERO, &mut self.host).unwrap();
            if self.host.tickets.len() > before {
                return self.host.tickets[before];
            }
        }
        panic!("actual Runtime did not suspend on the library task");
    }
    fn drain(&mut self) {
        for _ in 0..100 {
            self.session.tick(Duration::ZERO, &mut self.host).unwrap();
            if self.session.observe().tasks == 0 {
                return;
            }
        }
        panic!("Runtime task did not finish");
    }
    fn success(&self) -> HostValues {
        BTreeMap::from([(
            self.call.outputs().keys().next().unwrap().to_string(),
            Value::Str("success".into()),
        )])
    }
}

fn fixture(capture: bool, ready_items: usize) -> Fixture {
    fixture_with_execution(capture, ready_items, ExecutionLimits::default())
}

fn fixture_with_execution(
    capture: bool,
    ready_items: usize,
    execution: ExecutionLimits,
) -> Fixture {
    let mut ids = SequenceIdGenerator::new(206_100_000);
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.capture".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "Capture Runtime".into(),
        description: String::new(),
        types: vec![],
        functions: vec![CallableSpec {
            id: "compute".into(),
            version: "1.0.0".into(),
            name: "Compute".into(),
            category: "Test".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            inputs: vec![],
            parameters: vec![],
            outputs: vec![CallablePortSpec {
                key: "value".into(),
                name: "Value".into(),
                value_type: ScalarType::String,
                default: None,
                constraints: ScalarConstraints::None,
            }],
            capabilities: vec![],
            errors: vec![CallableErrorSpec {
                code: "test.capture.rejected".into(),
                name: "Rejected".into(),
                description: String::new(),
                retryable: false,
            }],
        }],
    };
    let digest = format!("sha256:{}", "a".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "compute".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "runtime-test-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let call = Arc::new(
        CompiledLibraryCall::new(reference, &library, &digest, Default::default())
            .unwrap()
            .with_error_mode(if capture {
                LibraryErrorMode::CaptureBusiness
            } else {
                LibraryErrorMode::Propagate
            })
            .unwrap(),
    );
    let source = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    };
    let mut program = CompiledProgram::new(source);
    let result: PortId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "call",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    graph.connect_execution("start", "then", "call").unwrap();
    graph.add_node(Node::new(
        "ok",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Str)]),
        },
    ));
    graph.connect_execution("call", "completed", "ok").unwrap();
    graph
        .connect(
            "call",
            &call.outputs().keys().next().unwrap().to_string(),
            "ok",
            &result.to_string(),
        )
        .unwrap();
    if capture {
        graph.add_node(Node::new(
            "failed",
            NodeKind::Return {
                outputs: BTreeMap::from([(result.to_string(), ValueType::Str)]),
            },
        ));
        graph.connect_execution("call", "failed", "failed").unwrap();
        graph
            .connect(
                "call",
                &library_error_port_id("code").unwrap().to_string(),
                "failed",
                &result.to_string(),
            )
            .unwrap();
    }
    let graph_id = ids.generate();
    let key = EntryKey::Task(ids.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "start".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Str,
            }],
        },
    );
    program.required_library_calls.push(call.clone());
    let mut host = CaptureHost::default();
    let mut session = RunSession::new(
        RunLimits {
            ready_items,
            ..Default::default()
        },
        execution,
    )
    .unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, Arc::new(program), Default::default(), &mut host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    Fixture {
        session,
        host,
        instance,
        key,
        call,
        result,
    }
}

fn business() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Business,
        "test.capture.rejected",
        "中文业务错误",
    )
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_paused_business_resumes_once_without_fault_or_retry() {
    let mut f = fixture(true, 8);
    let ticket = f.start();
    f.session.pause().unwrap();
    f.session
        .complete_library_task(ticket, Err(business()))
        .unwrap();
    assert!(
        f.session
            .complete_library_task(ticket, Err(business()))
            .is_err()
    );
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert!(f.session.scheduler.completed.is_empty());
    assert_eq!(f.host.tickets.len(), 1);
    f.session.resume().unwrap();
    f.drain();
    assert_eq!(
        f.session.scheduler.completed.back().unwrap().values[&f.result],
        Value::Str("test.capture.rejected".into())
    );
    assert!(f.session.observe().diagnostics.is_empty());
    assert_eq!(
        f.host.tickets.len(),
        1,
        "a captured business failure must not replay an algorithm"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_full_fifo_preserves_exact_ticket_until_capacity_returns() {
    let mut f = fixture(true, 1);
    let first = f.start();
    let second = f.start();
    f.session.pause().unwrap();
    f.session
        .complete_library_task(first, Ok(f.success()))
        .unwrap();
    let error = f
        .session
        .complete_library_task(second, Err(business()))
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert!(f.session.scheduler.host_tickets.contains_key(&second));
    assert!(!f.session.scheduler.host_tickets.contains_key(&first));
    f.session.resume().unwrap();
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    f.session
        .complete_library_task(second, Err(business()))
        .unwrap();
    f.drain();
    assert_eq!(f.session.scheduler.completed.len(), 2);
    assert_eq!(f.host.tickets.len(), 2);
    assert!(f.session.observe().diagnostics.is_empty());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_stop_and_owner_retirement_reject_late_error() {
    for stop in [true, false] {
        let mut f = fixture(true, 8);
        let ticket = f.start();
        if stop {
            f.session.stop(&mut f.host);
        } else {
            f.session
                .destroy_owner(f.instance.owner, &mut f.host)
                .unwrap();
        }
        assert_eq!(f.host.cancelled, 1);
        assert!(
            f.session
                .complete_library_task(ticket, Err(business()))
                .is_err()
        );
        assert_eq!(f.session.observe().tasks, 0);
        assert!(f.session.scheduler.completed.is_empty());
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_stop_discards_already_queued_business_receipt() {
    let mut f = fixture(true, 8);
    let ticket = f.start();
    f.session.pause().unwrap();
    f.session
        .complete_library_task(ticket, Err(business()))
        .unwrap();
    f.session.stop(&mut f.host);
    assert!(f.session.scheduler.completed.is_empty());
    assert_eq!(f.session.observe().tasks, 0);
    assert!(
        f.session
            .complete_library_task(ticket, Err(business()))
            .is_err()
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_system_and_undeclared_errors_still_fault() {
    let mut errors = vec![
        LibraryCallError::new(LibraryCallErrorKind::Permission, "test.denied", "denied"),
        LibraryCallError::new(LibraryCallErrorKind::Trap, "test.trap", "trap"),
        LibraryCallError::new(LibraryCallErrorKind::Budget, "test.budget", "budget"),
        LibraryCallError::new(LibraryCallErrorKind::Timeout, "test.timeout", "timeout"),
        LibraryCallError::new(LibraryCallErrorKind::Cancelled, "test.cancel", "cancel"),
        LibraryCallError::new(LibraryCallErrorKind::Output, "test.output", "output"),
        LibraryCallError::new(
            LibraryCallErrorKind::Business,
            "test.not_declared",
            "unknown",
        ),
    ];
    let mut bad_field = business();
    bad_field.field = Some("not_declared".into());
    errors.push(bad_field);
    for error in errors {
        let expected = if error.kind == LibraryCallErrorKind::Business {
            LibraryCallErrorKind::Protocol
        } else {
            error.kind
        };
        let mut f = fixture(true, 8);
        let ticket = f.start();
        f.session.complete_library_task(ticket, Err(error)).unwrap();
        f.drain();
        assert!(f.session.scheduler.completed.is_empty());
        assert_eq!(
            f.session
                .observe()
                .diagnostics
                .last()
                .unwrap()
                .library_error
                .as_ref()
                .unwrap()
                .kind,
            expected
        );
        assert_eq!(f.host.tickets.len(), 1);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_propagate_mode_preserves_existing_business_failure() {
    let mut f = fixture(false, 8);
    let ticket = f.start();
    f.session
        .complete_library_task(ticket, Err(business()))
        .unwrap();
    f.drain();
    assert!(f.session.scheduler.completed.is_empty());
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Business
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_error_value_budget_keeps_structured_budget_classification() {
    let mut f = fixture_with_execution(
        true,
        8,
        ExecutionLimits {
            value_bytes: 1024,
            ..Default::default()
        },
    );
    let ticket = f.start();
    let mut error = business();
    error.message = "x".repeat(2048);
    f.session.complete_library_task(ticket, Err(error)).unwrap();
    f.drain();
    assert!(f.session.scheduler.completed.is_empty());
    let observation = f.session.observe();
    let failure = observation.diagnostics.last().unwrap();
    let error = failure
        .library_error
        .as_ref()
        .expect("capture budget is a structured library error");
    assert_eq!(error.kind, LibraryCallErrorKind::Budget);
    assert_eq!(error.reference.as_ref(), Some(f.call.reference()));
    assert_eq!(f.host.tickets.len(), 1);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_runtime_preparation_budget_mapping_accepts_only_exact_internal_errors() {
    for message in [
        "library capture validation exceeds structure budget",
        "library capture validation exceeds work budget",
        "library capture validation exceeds graph depth",
        "library capture validation scratch overflow",
        "library capture validation exceeds scratch/graph budget",
    ] {
        assert_eq!(
            crate::instance::prepared_program_error(message.into()).kind,
            RuntimeErrorKind::Budget
        );
        assert_eq!(
            crate::instance::prepared_program_error(format!("guest says: {message}")).kind,
            RuntimeErrorKind::Protocol
        );
    }
    assert_eq!(
        crate::instance::prepared_program_error(
            "library capture branch does not dominate data consumer x".into()
        )
        .kind,
        RuntimeErrorKind::Protocol
    );
}
