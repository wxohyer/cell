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
    observations_allowed: bool,
    reject_observation_delivery: bool,
    observations: Vec<(EffectCallId, SourceLocation, LibraryObservation)>,
    calls: Vec<EffectCallId>,
}
impl HostDispatcher for CaptureHost {
    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if binding.spec().capabilities.is_empty() || self.observations_allowed {
            Ok(())
        } else {
            Err(crate::library_observations::observation_permission())
        }
    }
    fn authorize_library_observations(
        &self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if self.observations_allowed {
            Ok(())
        } else {
            Err(crate::library_observations::observation_permission())
        }
    }
    fn publish_library_observation(
        &mut self,
        _: &InvocationScope,
        call: &EffectCallId,
        source: &SourceLocation,
        observation: LibraryObservation,
    ) -> Result<(), LibraryCallError> {
        if self.reject_observation_delivery {
            return Err(crate::library_observations::observation_permission());
        }
        self.observations
            .push((call.clone(), source.clone(), observation));
        Ok(())
    }

    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        self.calls.push(call.clone());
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
    fixture_with_capabilities(capture, ready_items, execution, vec![])
}
fn fixture_with_capabilities(
    capture: bool,
    ready_items: usize,
    execution: ExecutionLimits,
    capabilities: Vec<String>,
) -> Fixture {
    fixture_with_observation_implementation(capture, ready_items, execution, capabilities, None)
}
fn fixture_with_observation_implementation(
    capture: bool,
    ready_items: usize,
    execution: ExecutionLimits,
    capabilities: Vec<String>,
    profile: Option<&str>,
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
            host_context: None,
            inputs: vec![],
            parameters: vec![],
            outputs: vec![CallablePortSpec {
                key: "value".into(),
                name: "Value".into(),
                value_type: ScalarType::String,
                default: None,
                constraints: ScalarConstraints::None,
            }],
            capabilities,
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
        implementation: profile.map_or_else(
            || ImplementationRef::Builtin {
                implementation_release: "runtime-test-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
            |profile| ImplementationRef::Wasm {
                package_digest: digest.clone(),
                module_digest: digest.clone(),
                entry_key: 0,
                abi_version: 1,
                profile: profile.into(),
            },
        ),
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
    if !call.spec().capabilities.is_empty() {
        for (from, to) in [("call", "second"), ("second", "third")] {
            graph.add_node(Node::new(to, NodeKind::LibraryTask { call: call.clone() }));
            graph.connect_execution(from, "completed", to).unwrap();
        }
        graph.connect_execution("third", "completed", "ok").unwrap();
    } else {
        graph.connect_execution("call", "completed", "ok").unwrap();
    }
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
    if !call.spec().capabilities.is_empty() {
        for node in ["call", "second", "third"] {
            program.sources.nodes.insert(
                (graph_id, node.into()),
                SourceLocation {
                    owner: source,
                    graph: graph_id,
                    node: Some(ids.generate()),
                    pin: None,
                    port: None,
                },
            );
        }
    }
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
    let mut host = CaptureHost {
        observations_allowed: true,
        ..Default::default()
    };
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

fn observation_fixture(ready_items: usize) -> Fixture {
    fixture_with_capabilities(
        false,
        ready_items,
        ExecutionLimits::default(),
        vec![
            LIBRARY_LOG_CAPABILITY.into(),
            LIBRARY_PROGRESS_CAPABILITY.into(),
        ],
    )
}
fn observation_log(sequence: u64) -> LibraryObservation {
    LibraryObservation {
        sequence,
        kind: LibraryObservationKind::Log {
            message: "bounded log".into(),
        },
    }
}
#[test]
fn library_observation_real_suspension_source_ordinal_and_current_authorization() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    assert_eq!(permit.scope().instance, f.instance);
    assert_eq!(permit.ticket(), ticket);
    f.session
        .accept_library_observation(&permit, observation_log(1), &mut f.host)
        .unwrap();
    assert_eq!(f.host.observations[0].0, f.host.calls[0]);
    assert_eq!(
        f.host.observations[0].1,
        f.session.scheduler.tasks[&permit.scope().task]
            .vm
            .source_location()
            .unwrap()
    );
    assert!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .is_err()
    );
    f.host.observations_allowed = false;
    assert_eq!(
        f.session
            .accept_library_observation(&permit, observation_log(2), &mut f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Permission
    );
    assert_eq!(
        f.session
            .prepare_library_observation_permit(ticket, &f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Permission
    );
    assert_eq!(f.host.observations.len(), 1);
    assert!(
        f.session
            .prepare_library_observation_permit(ticket, &NullHost)
            .is_err()
    );
}
#[test]
fn library_observation_paused_existing_permit_stop_and_completion_lifetime() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    f.session.pause().unwrap();
    assert!(
        f.session
            .prepare_library_observation_permit(ticket, &f.host)
            .is_err()
    );
    f.session
        .accept_library_observation(&permit, observation_log(1), &mut f.host)
        .unwrap();
    assert_eq!(
        f.session.scheduler.host_tickets.get(&ticket),
        Some(&permit.scope().task)
    );
    f.session
        .complete_library_task(ticket, Ok(f.success()))
        .unwrap();
    assert!(
        f.session
            .accept_library_observation(&permit, observation_log(2), &mut f.host)
            .is_err()
    );
    let mut second = observation_fixture(128);
    let ticket = second.start();
    let permit = second
        .session
        .prepare_library_observation_permit(ticket, &second.host)
        .unwrap();
    second.session.stop(&mut second.host);
    assert!(
        second
            .session
            .accept_library_observation(&permit, observation_log(1), &mut second.host)
            .is_err()
    );
    assert_eq!(second.session.library_observations.bytes(), 0);
}
#[test]
fn library_observation_call_budget_and_payload_progress_validation_are_typed() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    assert_eq!(
        f.session
            .accept_library_observation(
                &permit,
                LibraryObservation {
                    sequence: 1,
                    kind: LibraryObservationKind::Log {
                        message: "x".repeat(4097)
                    }
                },
                &mut f.host
            )
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    f.session
        .accept_library_observation(
            &permit,
            LibraryObservation {
                sequence: 1,
                kind: LibraryObservationKind::Progress {
                    completed: 1,
                    total: 8,
                    label: "work".into(),
                },
            },
            &mut f.host,
        )
        .unwrap();
    assert!(
        f.session
            .accept_library_observation(
                &permit,
                LibraryObservation {
                    sequence: 2,
                    kind: LibraryObservationKind::Progress {
                        completed: 0,
                        total: 8,
                        label: "work".into()
                    }
                },
                &mut f.host
            )
            .is_err()
    );
    for sequence in 2..=64 {
        f.session
            .accept_library_observation(&permit, observation_log(sequence), &mut f.host)
            .unwrap();
    }
    assert_eq!(
        f.session
            .accept_library_observation(&permit, observation_log(65), &mut f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(f.host.observations.len(), 64);
}

fn observation_next_call(f: &mut Fixture, ticket: HostTaskHandle) -> HostTaskHandle {
    let before = f.host.tickets.len();
    f.session
        .complete_library_task(ticket, Ok(f.success()))
        .unwrap();
    for _ in 0..20 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if f.host.tickets.len() > before {
            return f.host.tickets[before];
        }
    }
    panic!("next real VM LibraryCall did not suspend");
}
#[test]
fn library_observation_invocation_budget_survives_next_library_node() {
    let mut f = observation_fixture(128);
    let mut ticket = f.start();
    for _ in 0..2 {
        let permit = f
            .session
            .prepare_library_observation_permit(ticket, &f.host)
            .unwrap();
        for sequence in 1..=64 {
            f.session
                .accept_library_observation(&permit, observation_log(sequence), &mut f.host)
                .unwrap();
        }
        ticket = observation_next_call(&mut f, ticket);
    }
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    assert_eq!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(f.host.observations.len(), 128);
}
#[test]
fn library_observation_owner_and_run_cumulative_budgets_survive_completed_invocations() {
    let mut f = observation_fixture(128);
    for owner_index in 0..4 {
        if owner_index > 0 {
            let program = f.session.instance(f.instance).unwrap().program.clone();
            let owner = f.session.create_owner(OwnerKind::Ui, None).unwrap();
            f.instance = f
                .session
                .register_instance(owner, program, Default::default(), &mut f.host)
                .unwrap();
            f.session.mount_owner(owner, &mut f.host).unwrap();
        }
        for _ in 0..8 {
            let mut ticket = f.start();
            for _ in 0..2 {
                let permit = f
                    .session
                    .prepare_library_observation_permit(ticket, &f.host)
                    .unwrap();
                for sequence in 1..=64 {
                    f.session
                        .accept_library_observation(&permit, observation_log(sequence), &mut f.host)
                        .unwrap();
                }
                ticket = observation_next_call(&mut f, ticket);
            }
            f.session
                .complete_library_task(ticket, Ok(f.success()))
                .unwrap();
            f.drain();
        }
        let ticket = f.start();
        let permit = f
            .session
            .prepare_library_observation_permit(ticket, &f.host)
            .unwrap();
        assert_eq!(
            f.session
                .accept_library_observation(&permit, observation_log(1), &mut f.host)
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Budget
        );
        f.session
            .cancel_runtime_task(permit.scope().task, &mut f.host);
    }
    let program = f.session.instance(f.instance).unwrap().program.clone();
    let owner = f.session.create_owner(OwnerKind::Ui, None).unwrap();
    f.instance = f
        .session
        .register_instance(owner, program, Default::default(), &mut f.host)
        .unwrap();
    f.session.mount_owner(owner, &mut f.host).unwrap();
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    assert_eq!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(f.host.observations.len(), 4096);
}
#[test]
fn library_observation_full_completion_fifo_preserves_permit_without_duplicate_delivery() {
    let mut f = observation_fixture(1);
    let first = f.start();
    let second = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(second, &f.host)
        .unwrap();
    f.session
        .accept_library_observation(&permit, observation_log(1), &mut f.host)
        .unwrap();
    f.session.pause().unwrap();
    f.session
        .complete_library_task(first, Ok(f.success()))
        .unwrap();
    assert_eq!(
        f.session
            .complete_library_task(second, Ok(f.success()))
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .is_err()
    );
    f.session
        .accept_library_observation(&permit, observation_log(2), &mut f.host)
        .unwrap();
    assert_eq!(f.host.observations.len(), 2);
    assert_eq!(
        f.session.scheduler.host_tickets.get(&second),
        Some(&permit.scope().task)
    );
}
#[test]
fn library_observation_owner_retirement_and_foreign_ticket_reject_candidates() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    let mut foreign = ticket;
    foreign.generation += 1;
    assert!(
        f.session
            .prepare_library_observation_permit(foreign, &f.host)
            .is_err()
    );
    f.session
        .destroy_owner(f.instance.owner, &mut f.host)
        .unwrap();
    assert!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .is_err()
    );
    assert_eq!(f.session.library_observations.bytes(), 0);
}

#[test]
fn library_observation_delivery_failure_is_charged_and_cannot_replay_sequence() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    f.host.reject_observation_delivery = true;
    assert!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .is_err()
    );
    f.host.reject_observation_delivery = false;
    assert!(
        f.session
            .accept_library_observation(&permit, observation_log(1), &mut f.host)
            .is_err()
    );
    for sequence in 2..=64 {
        f.session
            .accept_library_observation(&permit, observation_log(sequence), &mut f.host)
            .unwrap();
    }
    assert_eq!(
        f.session
            .accept_library_observation(&permit, observation_log(65), &mut f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(f.host.observations.len(), 63);
}

#[test]
fn library_observation_byte_budget_and_foreign_run_do_not_reset_call_authority() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    let mut accepted = 0;
    for sequence in 1..=64 {
        let candidate = LibraryObservation {
            sequence,
            kind: LibraryObservationKind::Log {
                message: "x".repeat(4096),
            },
        };
        match f
            .session
            .accept_library_observation(&permit, candidate, &mut f.host)
        {
            Ok(()) => accepted += 1,
            Err(error) => {
                assert_eq!(error.kind, LibraryCallErrorKind::Budget);
                break;
            }
        }
    }
    assert!(
        accepted > 0 && accepted < 64,
        "byte ceiling must precede event ceiling"
    );
    assert_eq!(f.host.observations.len(), accepted);
    let mut foreign = observation_fixture(128);
    foreign.start();
    assert!(
        foreign
            .session
            .accept_library_observation(
                &permit,
                observation_log(accepted as u64 + 1),
                &mut foreign.host
            )
            .is_err()
    );
    assert!(foreign.host.observations.is_empty());
}

#[test]
fn library_completion_outcome_reports_actual_runtime_value_budget_failure() {
    let mut f = fixture_with_execution(
        false,
        8,
        ExecutionLimits {
            value_bytes: 1,
            ..Default::default()
        },
    );
    let ticket = f.start();
    // The backend result is Ok, but the actual receiver's budget rejects it.
    let outcome = f
        .session
        .complete_library_task_with_outcome(ticket, Ok(f.success()))
        .unwrap();
    assert_eq!(outcome.error_kind, Some(LibraryCallErrorKind::Budget));
    assert!(!f.session.scheduler.host_tickets.contains_key(&ticket));
    assert!(
        matches!(f.session.scheduler.ready.values().flat_map(|queue|queue.iter()).next().unwrap().resume.as_ref(),Some(ResumePayload::LibraryTask {result:Err(error),..}) if error.kind==LibraryCallErrorKind::Budget)
    );
    f.drain();
    let error = f
        .session
        .observe()
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .clone()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Budget);
    assert!(f.session.scheduler.completed.is_empty());
}
#[test]
fn library_completion_outcome_is_returned_only_after_original_fifo_admits_result() {
    let mut f = fixture(false, 1);
    let first = f.start();
    let second = f.start();
    f.session.pause().unwrap();
    assert_eq!(
        f.session
            .complete_library_task_with_outcome(first, Ok(f.success()))
            .unwrap()
            .error_kind,
        None
    );
    let malformed = BTreeMap::from([(
        f.call.outputs().keys().next().unwrap().to_string(),
        Value::Int(1),
    )]);
    assert_eq!(
        f.session
            .complete_library_task_with_outcome(second, Ok(malformed.clone()))
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert!(f.session.scheduler.host_tickets.contains_key(&second));
    assert_eq!(f.host.tickets.len(), 2);
    f.session.resume().unwrap();
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    let outcome = f
        .session
        .complete_library_task_with_outcome(second, Ok(malformed))
        .unwrap();
    assert_eq!(outcome.error_kind, Some(LibraryCallErrorKind::Output));
    assert!(!f.session.scheduler.host_tickets.contains_key(&second));
    assert!(
        f.session
            .complete_library_task_with_outcome(second, Ok(f.success()))
            .is_err()
    );
    f.drain();
    assert_eq!(f.host.tickets.len(), 2);
}
#[test]
fn library_observation_poll_revalidation_checks_pause_revocation_and_consumed_ticket() {
    let mut f = observation_fixture(128);
    let ticket = f.start();
    let permit = f
        .session
        .prepare_library_observation_permit(ticket, &f.host)
        .unwrap();
    f.session
        .revalidate_library_observation_permit(&permit, &f.host)
        .unwrap();
    f.session.pause().unwrap();
    assert!(
        f.session
            .revalidate_library_observation_permit(&permit, &f.host)
            .is_err()
    );
    f.session
        .accept_library_observation(&permit, observation_log(1), &mut f.host)
        .unwrap();
    f.session.resume().unwrap();
    f.session
        .revalidate_library_observation_permit(&permit, &f.host)
        .unwrap();
    f.host.observations_allowed = false;
    assert_eq!(
        f.session
            .revalidate_library_observation_permit(&permit, &f.host)
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Permission
    );
    f.host.observations_allowed = true;
    f.session
        .complete_library_task(ticket, Ok(f.success()))
        .unwrap();
    // VM has not resumed yet, but original ticket has already been consumed.
    assert!(
        f.session.scheduler.tasks[&permit.scope().task]
            .vm
            .suspended_library_call()
            .is_some()
    );
    assert!(
        f.session
            .revalidate_library_observation_permit(&permit, &f.host)
            .is_err()
    );
}

#[test]
fn external_host_progress_uses_original_opaque_permit_and_exact_profile() {
    // A Builtin with only the new external capability has a real suspended
    // ticket, but Runtime must never mint an observation permit for it.
    let mut unobserved = fixture_with_observation_implementation(
        false,
        128,
        Default::default(),
        vec![HOST_PROGRESS_CAPABILITY.into()],
        None,
    );
    let ticket = unobserved.start();
    assert!(
        unobserved
            .session
            .scheduler
            .host_tickets
            .contains_key(&ticket)
    );
    let task = unobserved
        .session
        .scheduler
        .host_tickets
        .get(&ticket)
        .unwrap();
    assert!(
        unobserved.session.scheduler.tasks[task]
            .vm
            .suspended_library_call()
            .is_some()
    );
    let error = unobserved
        .session
        .prepare_library_observation_permit(ticket, &unobserved.host)
        .unwrap_err();
    assert_eq!(error.kind, LibraryCallErrorKind::Protocol);
    assert_eq!(error.code, "cell.library.observation_protocol");
    assert!(unobserved.host.observations.is_empty());

    for external in [false, true] {
        let mut capabilities = vec![HOST_PROGRESS_CAPABILITY.into()];
        if !external {
            // Mint a legitimate opaque permit through the old log capability.
            // It must still deny external progress on this Builtin identity.
            capabilities.push(LIBRARY_LOG_CAPABILITY.into());
        }
        let mut f = fixture_with_observation_implementation(
            false,
            128,
            Default::default(),
            capabilities,
            external.then_some(HOST_TASK_WASM_PROFILE),
        );
        let ticket = f.start();
        let permit = f
            .session
            .prepare_library_observation_permit(ticket, &f.host)
            .unwrap();
        let progress = |sequence, completed| LibraryObservation {
            sequence,
            kind: LibraryObservationKind::Progress {
                completed,
                total: 10,
                label: "external".into(),
            },
        };
        let accepted = f
            .session
            .accept_library_observation(&permit, progress(1, 0), &mut f.host);
        if !external {
            assert_eq!(accepted.unwrap_err().kind, LibraryCallErrorKind::Permission);
            assert!(f.host.observations.is_empty());
            continue;
        }
        accepted.unwrap();
        assert!(
            f.session
                .accept_library_observation(&permit, progress(1, 0), &mut f.host)
                .is_err()
        );
        assert!(
            f.session
                .accept_library_observation(&permit, observation_log(2), &mut f.host)
                .is_err()
        );
        f.host.observations_allowed = false;
        assert_eq!(
            f.session
                .accept_library_observation(&permit, progress(2, 1), &mut f.host)
                .unwrap_err()
                .kind,
            LibraryCallErrorKind::Permission
        );
        assert_eq!(f.host.observations.len(), 1);
        f.host.observations_allowed = true;
        f.session.stop(&mut f.host);
        assert!(
            f.session
                .accept_library_observation(&permit, progress(2, 1), &mut f.host)
                .is_err()
        );
    }
}

#[test]
fn external_host_progress_has_32_events_without_changing_builtin_64_event_limit() {
    for external in [true, false] {
        let cap = if external {
            HOST_PROGRESS_CAPABILITY
        } else {
            LIBRARY_PROGRESS_CAPABILITY
        };
        let mut f = fixture_with_observation_implementation(
            false,
            128,
            Default::default(),
            vec![cap.into()],
            external.then_some(HOST_TASK_WASM_PROFILE),
        );
        let ticket = f.start();
        let permit = f
            .session
            .prepare_library_observation_permit(ticket, &f.host)
            .unwrap();
        let limit = if external { 32 } else { 64 };
        for sequence in 1..=limit {
            f.session
                .accept_library_observation(
                    &permit,
                    LibraryObservation {
                        sequence,
                        kind: LibraryObservationKind::Progress {
                            completed: sequence,
                            total: 100,
                            label: "bounded".into(),
                        },
                    },
                    &mut f.host,
                )
                .unwrap();
        }
        let error = f
            .session
            .accept_library_observation(
                &permit,
                LibraryObservation {
                    sequence: limit + 1,
                    kind: LibraryObservationKind::Progress {
                        completed: limit + 1,
                        total: 100,
                        label: "bounded".into(),
                    },
                },
                &mut f.host,
            )
            .unwrap_err();
        assert_eq!(error.kind, LibraryCallErrorKind::Budget);
        assert_eq!(f.host.observations.len(), limit as usize);
    }
}
