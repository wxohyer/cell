//! Identical production API regressions on Native and a real wasm browser runner.
use crate::*;
use blueprint::*;
use blueprint_definition::{function_library::*, *};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
use std::{sync::Arc, time::Duration};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[derive(Default)]
struct TestHost {
    tickets: Vec<HostTaskHandle>,
    calls: usize,
    cancelled: usize,
}
impl HostDispatcher for TestHost {
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.tickets.push(ticket);
        Ok(ticket)
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
}
fn binding(second: bool) -> Arc<CompiledLibraryCall> {
    let field = |key: &str| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Bytes,
        default: None,
        constraints: ScalarConstraints::Bytes {
            max_bytes: MAX_FUNCTION_BYTES,
        },
    };
    let library = LibrarySpec {
        types: vec![],
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
        id: "test.runtime_bytes".into(),
        namespace: SystemIdGenerator.next_raw(),
        version: "1.0.0".into(),
        name: "Bytes runtime regression".into(),
        description: String::new(),
        functions: vec![CallableSpec {
            id: "buffer".into(),
            version: "1.0.0".into(),
            name: "buffer".into(),
            category: "test".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![field("input")],
            parameters: vec![],
            outputs: if second {
                vec![field("first"), field("second")]
            } else {
                vec![field("first")]
            },
            capabilities: vec![],
            errors: vec![],
        }],
    };
    let digest = cell_blueprint_function::contract_digest(&library, "buffer").unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: LibraryIdentity {
                id: library.id.clone(),
                namespace: library.namespace,
                version: library.version.clone(),
            },
            function_id: "buffer".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "test-bytes-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    Arc::new(CompiledLibraryCall::new(reference, &library, &digest, Default::default()).unwrap())
}
fn port(call: &CompiledLibraryCall, key: &str, output: bool) -> PortId {
    let ports = if output {
        call.outputs()
    } else {
        call.inputs()
    };
    *ports.iter().find(|(_, p)| p.key == key).unwrap().0
}
struct Fixture {
    session: RunSession,
    host: TestHost,
    instance: InstanceHandle,
    call: Arc<CompiledLibraryCall>,
    input: BytesLease,
    result: PortId,
    entry: EntryKey,
    input_port: PortId,
    idle_entry: EntryKey,
}
fn fixture(second: bool, chained: bool, input_size: usize) -> Fixture {
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let input = session.bytes_input(owner, &vec![17; input_size]).unwrap();
    let mut ids = SequenceIdGenerator::new(92_000_000);
    let mut program = CompiledProgram::new(SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    });
    let call = binding(second);
    let result: PortId = ids.generate();
    let input_port: PortId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: input_port.to_string(),
            ty: ValueType::Bytes,
        },
    ));
    graph.add_node(Node::new(
        "task",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    graph
        .connect(
            "input",
            "out",
            "task",
            &port(&call, "input", false).to_string(),
        )
        .unwrap();
    graph.connect_execution("start", "then", "task").unwrap();
    let last = if chained {
        graph.add_node(Node::new(
            "next",
            NodeKind::LibraryTask { call: call.clone() },
        ));
        graph
            .connect(
                "task",
                &port(&call, "first", true).to_string(),
                "next",
                &port(&call, "input", false).to_string(),
            )
            .unwrap();
        graph
            .connect_execution("task", "completed", "next")
            .unwrap();
        "next"
    } else {
        "task"
    };
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: [(result.to_string(), ValueType::Bytes)].into(),
        },
    ));
    graph
        .connect(
            last,
            &port(&call, "first", true).to_string(),
            "return",
            &result.to_string(),
        )
        .unwrap();
    graph
        .connect_execution(last, "completed", "return")
        .unwrap();
    let graph_id = ids.generate();
    let entry = EntryKey::Task(ids.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "start".into(),
            inputs: vec![EntryPort {
                id: input_port,
                name: "input".into(),
                ty: ValueType::Bytes,
            }],
            outputs: vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Bytes,
            }],
        },
    );
    let mut idle_graph = Graph::new();
    idle_graph.add_node(Node::new("idle", NodeKind::BeginPlay));
    let idle_graph_id = ids.generate();
    let idle_entry = EntryKey::Task(ids.generate());
    program.graphs.insert(idle_graph_id, Arc::new(idle_graph));
    program.entries.insert(
        idle_entry,
        CompiledEntry {
            graph: idle_graph_id,
            node: "idle".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    program.required_library_calls.push(call.clone());
    let mut host = TestHost::default();
    let instance = session
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session
        .start(
            instance,
            entry,
            [(input_port, Value::Bytes(input.clone()))].into(),
        )
        .unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(
        host.calls,
        1,
        "diagnostics: {:?}",
        session.observe().diagnostics
    );
    Fixture {
        session,
        host,
        instance,
        call,
        input,
        result,
        entry,
        input_port,
        idle_entry,
    }
}
fn staged(f: &mut Fixture, second: bool, data: &[u8]) -> LibraryTaskBytesPermit {
    let mut permit = f
        .session
        .prepare_library_task_bytes(*f.host.tickets.last().unwrap())
        .unwrap();
    assert_eq!(
        permit.inputs()[&port(&f.call, "input", false)]
            .as_slice()
            .len(),
        if f.host.calls == 1 {
            f.input.len()
        } else {
            data.len()
        }
    );
    for key in if second {
        vec!["first", "second"]
    } else {
        vec!["first"]
    } {
        let port = port(&f.call, key, true);
        f.session
            .reserve_library_task_output(&mut permit, port, data.len())
            .unwrap();
        permit.write_output(port, data).unwrap();
        permit.seal_output(port).unwrap();
    }
    f.session
        .seal_library_task_outputs(&mut permit, Default::default())
        .unwrap();
    permit
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_foreign_authority_and_every_receiving_owner_reject() {
    let mut f = fixture(false, false, 32);
    let other = f.session.create_owner(OwnerKind::Ui, None).unwrap();
    let foreign = BytesIssuer::new(f.session.run_id(), Default::default()).unwrap();
    foreign.register_owner(f.instance.owner).unwrap();
    let forged = foreign.input(f.instance.owner, &[1, 2, 3]).unwrap();
    assert!(f.session.pin_bytes(f.instance.owner, &forged).is_err());
    assert!(
        f.session
            .validate_value_for_owner(f.instance.owner, &Value::Bytes(forged))
            .is_err()
    );
    assert!(f.session.pin_bytes(other, &f.input).is_err());
    let stale = OwnerHandle {
        generation: f.instance.owner.generation + 1,
        ..f.instance.owner
    };
    assert!(f.session.pin_bytes(stale, &f.input).is_err());
    assert!(
        f.session
            .public_value(&Value::Bytes(f.input.clone()))
            .is_err()
    );
    assert!(
        f.session
            .validate_value_references(&Value::Bytes(f.input.clone()))
            .is_err()
    );
    let bad = f.session.bytes_input(other, &[2]).unwrap();
    assert!(
        f.session
            .start(
                f.instance,
                f.entry,
                [(f.input_port, Value::Bytes(bad))].into()
            )
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_staged_two_outputs_second_invalid_is_atomic() {
    let mut f = fixture(true, false, 32);
    let baseline = f.session.bytes_observation();
    let mut permit = f
        .session
        .prepare_library_task_bytes(f.host.tickets[0])
        .unwrap();
    let first = port(&f.call, "first", true);
    f.session
        .reserve_library_task_output(&mut permit, first, 32)
        .unwrap();
    permit.write_output(first, &[4; 32]).unwrap();
    permit.seal_output(first).unwrap();
    let second = port(&f.call, "second", true);
    assert!(
        f.session
            .seal_library_task_outputs(&mut permit, [(second, Value::Int(5))].into())
            .is_err()
    );
    assert_eq!(
        f.session.bytes_observation().resident_bytes,
        baseline.resident_bytes
    );
    assert_eq!(f.session.bytes_observation().staging_bytes, 0);
    assert_eq!(f.session.bytes_observation().objects, baseline.objects);
    assert!(
        f.session
            .scheduler
            .host_tickets
            .contains_key(&f.host.tickets[0])
    );
    assert_eq!(f.session.scheduler.ready_count(), 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_queue_full_retry_keeps_one_candidate_and_never_reexecutes() {
    let mut f = fixture(false, false, 64);
    let mut permit = staged(&mut f, false, &[4; 64]);
    let original_limit = f.session.limits.ready_items;
    f.session.limits.ready_items = 1;
    f.session
        .start(f.instance, f.idle_entry, Default::default())
        .unwrap();
    let before = f.session.bytes_observation();
    assert_eq!(
        f.session.complete_staged_library_task(&mut permit).unwrap(),
        LibraryTaskBytesCompletion::RetryableNotAccepted
    );
    assert_eq!(f.session.bytes_observation(), before);
    assert_eq!(f.host.calls, 1);
    assert!(
        permit
            .write_output(port(&f.call, "first", true), &[9])
            .is_err()
    );
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert_eq!(f.host.calls, 1);
    assert_eq!(f.session.take_completed().len(), 1); // actual idle invocation released the only FIFO slot
    f.session.limits.ready_items = original_limit;
    assert_eq!(
        f.session.complete_staged_library_task(&mut permit).unwrap(),
        LibraryTaskBytesCompletion::Accepted
    );
    assert_eq!(f.session.bytes_observation().staging_bytes, 0);
    assert!(f.session.complete_staged_library_task(&mut permit).is_err());
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    let completed = f.session.take_completed();
    assert_eq!(completed.len(), 1);
    let Value::Bytes(output) = &completed[0].values[&f.result] else {
        panic!("Bytes result")
    };
    assert_eq!(
        f.session
            .pin_bytes(f.instance.owner, output)
            .unwrap()
            .as_slice(),
        &[4; 64]
    );
    assert_eq!(f.host.calls, 1);
    assert!(f.session.scheduler.tasks.is_empty());
    f.session
        .start(
            f.instance,
            f.entry,
            [(f.input_port, Value::Bytes(output.clone()))].into(),
        )
        .unwrap();
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert_eq!(f.host.calls, 2);
    let next = f
        .session
        .prepare_library_task_bytes(f.host.tickets[1])
        .unwrap();
    assert_eq!(
        next.inputs()[&port(&f.call, "input", false)].as_slice(),
        &[4; 64]
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_task_output_feeds_next_task_and_clone_last_drop_reclaims() {
    let mut f = fixture(false, true, 48);
    let mut first = staged(&mut f, false, &[7; 48]);
    f.session.complete_staged_library_task(&mut first).unwrap();
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert_eq!(f.host.calls, 2);
    let mut next = f
        .session
        .prepare_library_task_bytes(f.host.tickets[1])
        .unwrap();
    assert_eq!(
        next.inputs()[&port(&f.call, "input", false)].as_slice(),
        &[7; 48]
    );
    drop(first);
    let output = f.session.bytes_input(f.instance.owner, &[8; 48]).unwrap();
    f.session
        .seal_library_task_outputs(
            &mut next,
            [(port(&f.call, "first", true), Value::Bytes(output.clone()))].into(),
        )
        .unwrap();
    f.session.complete_staged_library_task(&mut next).unwrap();
    drop(next);
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    let completed = f.session.take_completed();
    assert_eq!(completed.len(), 1);
    let value = completed[0].values[&f.result].clone();
    drop(completed);
    drop(output);
    assert_eq!(f.session.bytes_observation().resident_bytes, 96); // original external input + final output
    drop(value);
    assert_eq!(f.session.bytes_observation().resident_bytes, 48);
    drop(f.input);
    assert_eq!(f.session.bytes_observation().resident_bytes, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_pause_then_stop_revokes_while_actual_execution_pin_keeps_physical_bytes() {
    let mut f = fixture(false, false, 80);
    let mut permit = staged(&mut f, false, &[6; 80]);
    f.session.pause().unwrap();
    f.session.complete_staged_library_task(&mut permit).unwrap();
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert!(f.session.scheduler.completed.is_empty());
    f.session.stop(&mut f.host);
    assert!(f.session.pin_bytes(f.instance.owner, &f.input).is_err());
    assert!(f.session.scheduler.ready.is_empty());
    assert!(f.session.scheduler.completed.is_empty());
    assert_eq!(
        permit.inputs()[&port(&f.call, "input", false)].as_slice(),
        &[17; 80]
    );
    drop(f.input);
    assert_eq!(f.session.bytes_observation().resident_bytes, 80);
    drop(permit);
    assert_eq!(f.session.bytes_observation().resident_bytes, 0);
    assert_eq!(f.session.bytes_observation().pins, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_cancellation_discards_unpublished_stage_on_late_delivery() {
    let mut f = fixture(false, false, 96);
    let mut permit = staged(&mut f, false, &[2; 96]);
    f.session
        .close_owner(f.instance.owner, &mut f.host)
        .unwrap();
    assert!(f.session.complete_staged_library_task(&mut permit).is_err());
    assert_eq!(f.session.bytes_observation().staging_bytes, 0);
    assert_eq!(f.session.bytes_observation().pins, 1);
    drop(permit);
    assert_eq!(f.session.bytes_observation().pins, 0);
    assert_eq!(f.session.bytes_observation().resident_bytes, 96); // external lease still physically retained, logically revoked
    assert!(f.session.pin_bytes(f.instance.owner, &f.input).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_eight_mib_works_without_relaxing_scalar_control_budget() {
    let mut f = fixture(false, false, 8 * 1024 * 1024);
    let mut permit = f
        .session
        .prepare_library_task_bytes(f.host.tickets[0])
        .unwrap();
    f.session
        .seal_library_task_outputs(
            &mut permit,
            [(port(&f.call, "first", true), Value::Bytes(f.input.clone()))].into(),
        )
        .unwrap();
    f.session.complete_staged_library_task(&mut permit).unwrap();
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert_eq!(f.session.take_completed().len(), 1);
    assert_eq!(f.session.execution_limits.value_bytes, 1024 * 1024);
    assert_eq!(f.session.limits.event_bytes, 1024 * 1024);
    assert!(
        f.session
            .validate_value_for_owner(f.instance.owner, &Value::Str("x".repeat(1024 * 1024 + 1)))
            .is_err()
    );
    assert!(
        f.session
            .bytes_input(f.instance.owner, &vec![1; 8 * 1024 * 1024 + 1])
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_variable_event_local_nested_and_resume_boundaries_validate_receiver() {
    let mut ids = SequenceIdGenerator::new(93_000_000);
    let resource = FrozenResourceRef {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        kind: ResourceKind::BlueprintLibrary,
        version: ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    };
    let source = DefinitionSourceKey {
        resource,
        definition: ids.generate(),
    };
    let array = TypeKey {
        source: source.into(),
        id: ids.generate(),
    };
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![resource]).unwrap();
    let a = session.create_owner(OwnerKind::Ui, None).unwrap();
    let b = session.create_owner(OwnerKind::Ui, None).unwrap();
    let variable: VariableId = ids.generate();
    let event: EventId = ids.generate();
    let input: PortId = ids.generate();
    let mut program = CompiledProgram::new(SourceOwner {
        project: resource.project,
        resource: resource.resource,
        definition: source.definition,
    });
    program.definition_source = Some(source);
    program
        .variables
        .insert(variable, (ValueType::Bytes, Value::None));
    program.types.insert(
        array.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Bytes,
            max_items: 4,
        },
    );
    program.event_schemas.insert(
        event,
        vec![EntryPort {
            id: input,
            name: "input".into(),
            ty: ValueType::Bytes,
        }],
    );
    let mut host = NullHost;
    let instance = session
        .register_instance(a, Arc::new(program), Default::default(), &host)
        .unwrap();
    session.mount_owner(a, &mut host).unwrap();
    session.mount_owner(b, &mut host).unwrap();
    assert!(session.variable(instance, variable).is_err());
    let owned = session.bytes_input(a, &[1, 2]).unwrap();
    let foreign = session.bytes_input(b, &[4, 5]).unwrap();
    session
        .set_variable(instance, variable, Value::Bytes(owned.clone()))
        .unwrap();
    assert!(
        session
            .set_variable(instance, variable, Value::Bytes(foreign.clone()))
            .is_err()
    );
    assert_eq!(
        session.variable(instance, variable).unwrap(),
        Value::Bytes(owned.clone())
    );
    assert!(
        session
            .emit(
                instance,
                event,
                [(input, Value::Bytes(foreign.clone()))].into()
            )
            .is_err()
    );
    session
        .emit(
            instance,
            event,
            [(input, Value::Bytes(owned.clone()))].into(),
        )
        .unwrap();
    let scope = InvocationScope {
        run: session.run_id(),
        owner: a,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let table = session.instances[&instance.instance].program.types.clone();
    let nested = |lease: BytesLease| {
        Value::Array(
            TypedArrayValue::new(&table, array.clone(), vec![Value::Bytes(lease)]).unwrap(),
        )
    };
    let own_nested = nested(owned.clone());
    let bad_nested = nested(foreign.clone());
    session.validate_value_for_owner(a, &own_nested).unwrap();
    assert!(session.validate_value_for_owner(a, &bad_nested).is_err());
    assert!(session.public_value(&own_nested).is_err());
    let mut bridge = crate::bridge::RuntimeHost {
        session: &mut session,
        dispatcher: &mut host,
    };
    bridge.validate_local_value(&scope, &own_nested).unwrap();
    assert!(bridge.validate_local_value(&scope, &bad_nested).is_err());
    let payload = ResumePayload::Event {
        event,
        target: instance,
        values: [(input, Value::Bytes(foreign))].into(),
    };
    assert!(
        session
            .validate_resume_references(instance, &payload)
            .is_err()
    );
    session.close_owner(a, &mut host).unwrap();
    assert!(session.validate_value_for_owner(a, &own_nested).is_err());
    assert!(session.events.events.is_empty());
    assert!(!session.instances.contains_key(&instance.instance));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_runtime_limits_and_transient_copy_peak_do_not_borrow_scalar_budget() {
    let bad = BytesLimits {
        block_bytes: 8 * 1024 * 1024 + 1,
        ..Default::default()
    };
    assert!(
        RunSession::new_with_bytes_limits(Default::default(), Default::default(), bad).is_err()
    );
    let mut run = RunSession::new_with_bytes_limits(
        Default::default(),
        Default::default(),
        BytesLimits {
            block_bytes: 128,
            resident_bytes: 256,
            staging_bytes: 256,
            peak_bytes: 4096,
            objects: 4,
            pins: 1,
        },
    )
    .unwrap();
    let owner = run.create_owner(OwnerKind::Ui, None).unwrap();
    let data = run.bytes_input(owner, &[0; 128]).unwrap();
    let pin = run.pin_bytes(owner, &data).unwrap();
    assert!(run.pin_bytes(owner, &data).is_err());
    let guard = run.reserve_bytes_copy(owner, 2048).unwrap();
    assert!(run.reserve_bytes_copy(owner, 2048).is_err());
    drop(guard);
    drop(pin);
    let before = run.bytes_observation();
    run.limits.live_bytes = run.live_bytes() + 128 + 128; // resident alone fits; input-copy peak does not
    assert!(run.bytes_input(owner, &[1; 128]).is_err());
    assert_eq!(run.bytes_observation(), before);
    run.limits.live_bytes = 64 * 1024 * 1024;
    let more = run.bytes_input(owner, &[2; 128]).unwrap();
    assert!(run.bytes_input(owner, &[3]).is_err());
    drop(more);
    drop(data);
    assert_eq!(run.bytes_observation().resident_bytes, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_completed_values_retire_only_the_closed_owner() {
    let mut f = fixture(false, false, 32);
    let mut permit = staged(&mut f, false, &[7; 32]);
    f.session.complete_staged_library_task(&mut permit).unwrap();
    drop(permit);
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert_eq!(f.session.scheduler.completed.len(), 1);
    let other = f.session.create_owner(OwnerKind::Ui, None).unwrap();
    f.session.mount_owner(other, &mut f.host).unwrap();
    f.session.close_owner(other, &mut f.host).unwrap();
    assert_eq!(f.session.scheduler.completed.len(), 1);
    f.session
        .close_owner(f.instance.owner, &mut f.host)
        .unwrap();
    assert_eq!(f.session.scheduler.completed.len(), 0);
    assert_eq!(f.session.bytes_observation().resident_bytes, 32);
    drop(f.input);
    assert_eq!(f.session.bytes_observation().resident_bytes, 0);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_staged_batch_resident_limit_rejects_without_publishing_first_buffer() {
    let mut f = fixture(true, false, 32);
    let mut fillers = Vec::new();
    for size in [8, 8, 8, 7] {
        fillers.push(
            f.session
                .bytes_input(f.instance.owner, &vec![1; size * 1024 * 1024])
                .unwrap(),
        );
    }
    let baseline = f.session.bytes_observation();
    let mut permit = f
        .session
        .prepare_library_task_bytes(f.host.tickets[0])
        .unwrap();
    for key in ["first", "second"] {
        let id = port(&f.call, key, true);
        f.session
            .reserve_library_task_output(&mut permit, id, 1024 * 1024)
            .unwrap();
        permit.write_output(id, &[4]).unwrap();
        permit.seal_output(id).unwrap();
    }
    // Reserved capacities, rather than one-byte lengths, are the physical bill.
    assert!(
        f.session
            .seal_library_task_outputs(&mut permit, Default::default())
            .is_err()
    );
    assert_eq!(
        f.session.bytes_observation().resident_bytes,
        baseline.resident_bytes
    );
    assert_eq!(f.session.bytes_observation().staging_bytes, 0);
    assert_eq!(f.session.bytes_observation().objects, baseline.objects);
    assert_eq!(f.session.scheduler.ready_count(), 0);
    assert!(
        f.session
            .scheduler
            .host_tickets
            .contains_key(&f.host.tickets[0])
    );
    drop(permit);
    drop(fillers);
    assert_eq!(f.session.bytes_observation().resident_bytes, 32);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bytes_reservation_accounts_for_the_vm_temporarily_outside_scheduler() {
    let mut f = fixture(false, false, 32);
    let id = *f
        .session
        .scheduler
        .host_tickets
        .get(&f.host.tickets[0])
        .unwrap();
    let task = f.session.scheduler.tasks.remove(&id).unwrap();
    f.session.inflight_allocation = Some((task.scope, task.vm.retained_bytes()));
    f.session.limits.live_bytes = f.session.live_bytes() + 128;
    let baseline = f.session.bytes_observation();
    assert!(f.session.reserve_bytes_copy(f.instance.owner, 32).is_err());
    assert_eq!(f.session.bytes_observation(), baseline);
    f.session.inflight_allocation = None;
    f.session.scheduler.tasks.insert(id, task);
}
