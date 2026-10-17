//! Synchronous declared errors stay on the original VM without a task ticket.
use super::*;
use blueprint_definition::{LibraryErrorMode, library_error_port_id};

fn sync_call(mode: LibraryErrorMode) -> Arc<CompiledLibraryCall> {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let rejected_code = format!("{}.rejected", library.id);
    let spec = &mut library.functions[0];
    spec.inputs.truncate(1);
    spec.errors.push(CallableErrorSpec {
        code: rejected_code,
        name: "Rejected".into(),
        description: "The frozen Number input was rejected".into(),
        retryable: false,
    });
    let digest = format!("sha256:{}", "a".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "b".repeat(64)),
            module_digest: format!("sha256:{}", "c".repeat(64)),
            abi_version: 1,
            profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
            entry_key: 0,
        },
    };
    Arc::new(
        CompiledLibraryCall::new(reference, &library, &digest, Default::default())
            .unwrap()
            .with_error_mode(mode)
            .unwrap(),
    )
}
fn declared_error(call: &CompiledLibraryCall) -> LibraryCallError {
    let error = &call.spec().errors[0];
    LibraryCallError::new(
        LibraryCallErrorKind::Business,
        &error.code,
        &error.description,
    )
}
fn fixture() -> (CompiledProgram, EntryKey, PortId, Arc<CompiledLibraryCall>) {
    let call = sync_call(LibraryErrorMode::CaptureBusiness);
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "call",
        NodeKind::LibraryFunction { call: call.clone() },
    ));
    constant(&mut graph, "input", Value::Float(3.0));
    graph
        .connect("input", "out", "call", &port(&call, "a"))
        .unwrap();
    let output: PortId = cell_id::SystemIdGenerator.generate();
    for id in ["success", "failure"] {
        graph.add_node(Node::new(
            id,
            NodeKind::Return {
                outputs: BTreeMap::from([(output.to_string(), ValueType::Float)]),
            },
        ));
    }
    constant(&mut graph, "fallback", Value::Float(-1.0));
    graph
        .connect(
            "call",
            &port(&call, "result"),
            "success",
            &output.to_string(),
        )
        .unwrap();
    graph
        .connect("fallback", "out", "failure", &output.to_string())
        .unwrap();
    graph.connect_execution("start", "then", "call").unwrap();
    graph.connect_execution("call", "then", "success").unwrap();
    graph
        .connect_execution("call", "failed", "failure")
        .unwrap();
    let (mut program, key) = program(
        graph,
        "start",
        vec![EntryPort {
            id: output,
            name: "result".into(),
            ty: ValueType::Float,
        }],
    );
    program.required_library_calls.push(call.clone());
    (program, key, output, call)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_capture_is_explicit_control_without_write_or_suspension() {
    for mode in [
        LibraryErrorMode::Propagate,
        LibraryErrorMode::CaptureBusiness,
    ] {
        let call = sync_call(mode);
        let node = Node::new("call", NodeKind::LibraryFunction { call: call.clone() });
        let capture = mode == LibraryErrorMode::CaptureBusiness;
        assert!(call.is_sync_number_wasm());
        assert!(!call.is_task());
        assert!(!node.kind.can_suspend());
        assert!(!node.kind.has_external_effect());
        assert_eq!(node.kind.has_execution_input(), capture);
        assert_eq!(node.kind.has_execution_output("then"), capture);
        assert_eq!(node.kind.has_execution_output("failed"), capture);
        assert_eq!(call.error_output_types().len(), if capture { 3 } else { 0 });
        assert_eq!(call.outputs().len(), 1);
        assert!(call.sync_error_capture_bytes() > 8);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_success_and_declared_failure_finish_without_task_or_terminal_library_error() {
    let (program, key, output, call) = fixture();
    for (failure, expected) in [(false, 7.0), (true, -1.0)] {
        let mut invocation = vm(program.clone(), key);
        let mut host = LibraryHost {
            sync_error: failure.then(|| declared_error(&call)),
            ..Default::default()
        };
        assert_eq!(
            complete(&mut invocation, &mut host, 1000),
            InvocationState::Completed(BTreeMap::from([(output, Value::Float(expected))]))
        );
        assert_eq!(host.calls, 1);
        assert_eq!(host.tasks, 0);
        assert_eq!(host.cancelled, 0);
        assert!(invocation.library_error().is_none());
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_system_unknown_and_forged_catalogue_errors_propagate() {
    let (program, key, _, call) = fixture();
    for kind in [
        LibraryCallErrorKind::Trap,
        LibraryCallErrorKind::Budget,
        LibraryCallErrorKind::Permission,
        LibraryCallErrorKind::Cancelled,
        LibraryCallErrorKind::Timeout,
        LibraryCallErrorKind::Protocol,
    ] {
        let mut invocation = vm(program.clone(), key);
        let mut error = declared_error(&call);
        error.kind = kind;
        let mut host = LibraryHost {
            sync_error: Some(error),
            ..Default::default()
        };
        assert!(matches!(
            complete(&mut invocation, &mut host, 1000),
            InvocationState::Faulted(_)
        ));
        assert_eq!(invocation.library_error().unwrap().kind, kind);
        assert_eq!(host.tasks, 0);
    }
    for mutate in 0..3 {
        let mut error = declared_error(&call);
        match mutate {
            0 => error.code = "undeclared.code".into(),
            1 => error.field = Some("a".into()),
            _ => error.message = "unfrozen message".into(),
        }
        let mut invocation = vm(program.clone(), key);
        let mut host = LibraryHost {
            sync_error: Some(error),
            ..Default::default()
        };
        assert!(matches!(
            complete(&mut invocation, &mut host, 1000),
            InvocationState::Faulted(_)
        ));
        assert_eq!(
            invocation.library_error().unwrap().kind,
            LibraryCallErrorKind::Protocol
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_business_signal_cannot_mask_missing_meter_or_first_technical_failure() {
    let (program, key, _, call) = fixture();
    for missing_meter in [false, true] {
        let mut invocation = vm(program.clone(), key);
        let mut host = LibraryHost {
            sync_error: Some(declared_error(&call)),
            sync_unmetered: missing_meter,
            sync_mask_meter_failure: !missing_meter,
            ..Default::default()
        };
        assert!(matches!(
            complete(&mut invocation, &mut host, 1000),
            InvocationState::Faulted(_)
        ));
        let error = invocation.library_error().unwrap();
        assert_eq!(error.kind, LibraryCallErrorKind::Protocol);
        assert_eq!(error.code, "cell.library.sync_meter");
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_branches_reject_cross_reads_and_pure_function_capture() {
    let (mut program, key, output, call) = fixture();
    let graph_id = program.entries[&key].graph;
    let graph = Arc::make_mut(program.graphs.get_mut(&graph_id).unwrap());
    graph
        .nodes
        .get_mut("failure")
        .unwrap()
        .inputs
        .insert(output.to_string(), ("call".into(), port(&call, "result")));
    assert!(
        program
            .validate_library_error_branches()
            .unwrap_err()
            .contains("dominate")
    );
    let (mut program, key, _, _) = fixture();
    let entry = program.entries.remove(&key).unwrap();
    let export = cell_id::SystemIdGenerator.generate();
    program.entries.insert(EntryKey::Function(export), entry);
    program
        .function_purities
        .insert(export, blueprint_definition::FunctionPurity::Pure);
    assert!(program.validate().unwrap_err().contains("pure function"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_new_visits_replace_success_and_error_results_without_replaying_guest() {
    let (mut program, key, _, call) = fixture();
    let graph_id = program.entries[&key].graph;
    program.entries.get_mut(&key).unwrap().outputs.clear();
    let graph = Arc::make_mut(program.graphs.get_mut(&graph_id).unwrap());
    for id in ["success", "failure"] {
        graph
            .nodes
            .insert(id.into(), Node::new(id, NodeKind::Yield));
        graph.connect_execution(id, "then", "call").unwrap();
    }
    for node in graph.nodes.values() {
        program.sources.nodes.insert(
            (graph_id, node.id.clone()),
            SourceLocation {
                owner: program.owner,
                graph: graph_id,
                node: Some(cell_id::SystemIdGenerator.generate()),
                pin: None,
                port: None,
            },
        );
        program.sources.debug_sources.insert(
            (graph_id, node.id.clone()),
            crate::DebugSourceKind::Authored,
        );
    }
    let mut invocation = vm(program, key);
    invocation
        .set_debug_policy(crate::DebugPolicy {
            stop_on_entry: true,
            ..Default::default()
        })
        .unwrap();
    let mut host = LibraryHost::default();
    let InvocationState::DebugPaused(mut pause) = complete(&mut invocation, &mut host, 1000) else {
        panic!()
    };
    for (attempt, failure) in [false, true, false].into_iter().enumerate() {
        host.sync_error = failure.then(|| declared_error(&call));
        for _ in 0..10 {
            invocation
                .debug_resume(pause.generation, crate::DebugCommand::StepOver)
                .unwrap();
            let InvocationState::DebugPaused(next) = complete(&mut invocation, &mut host, 1000)
            else {
                panic!("expected original VM debug pause")
            };
            pause = next;
            if host.calls == attempt + 1
                && pause.cursor.runtime_node == "call"
                && pause.cursor.phase == crate::DebugPhase::AfterEffect
            {
                break;
            }
        }
        assert_eq!(host.calls, attempt + 1);
        let frame = invocation.frames.last().unwrap();
        let values = &frame.effects["call"].values;
        if failure {
            assert_eq!(values.len(), 3);
            assert_eq!(
                values[&library_error_port_id("field").unwrap().to_string()],
                Value::Str(String::new())
            );
            assert!(
                values
                    .keys()
                    .all(|port| call.error_output_types().contains_key(port))
            );
            assert_eq!(frame.next.as_deref(), Some("failure"));
        } else {
            assert_eq!(values.len(), 1);
            assert!(
                values
                    .keys()
                    .all(|port| call.output_types().contains_key(port))
            );
            assert_eq!(frame.next.as_deref(), Some("success"));
        }
        assert!(invocation.library_error().is_none());
        assert_eq!(host.tasks, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_frozen_diagnostic_credit_is_prepaid_before_entering_sync_host() {
    let (program, key, _, call) = fixture();
    let baseline = vm(program.clone(), key).retained_bytes();
    let credit = call.sync_error_capture_bytes();
    let mut invocation = ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        Default::default(),
        ExecutionLimits {
            retained_bytes: baseline + credit - 1,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host = LibraryHost {
        sync_error: Some(declared_error(&call)),
        ..Default::default()
    };
    assert!(matches!(
        complete(&mut invocation, &mut host, 1000),
        InvocationState::Faulted(_)
    ));
    assert_eq!(
        host.calls, 0,
        "diagnostic reservation must precede Host/guest entry"
    );
    assert_eq!(
        invocation.library_error().unwrap().kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(
        invocation.library_error().unwrap().code,
        "cell.library.capture_budget"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_propagate_preserves_pure_data_evaluation_and_business_fault() {
    let (mut program, key, output, captured) = fixture();
    let call = Arc::new(
        (*captured)
            .clone()
            .with_error_mode(LibraryErrorMode::Propagate)
            .unwrap(),
    );
    program.required_library_calls = vec![call.clone()];
    let graph = Arc::make_mut(
        program
            .graphs
            .get_mut(&program.entries[&key].graph)
            .unwrap(),
    );
    let input = graph.nodes["call"].inputs.clone();
    let mut node = Node::new("call", NodeKind::LibraryFunction { call: call.clone() });
    node.inputs = input;
    graph.nodes.insert("call".into(), node);
    graph
        .nodes
        .get_mut("start")
        .unwrap()
        .execution_outputs
        .insert("then".into(), "success".into());
    for case in 0..4 {
        let mut invocation = vm(program.clone(), key);
        let sync_error = (case != 0).then(|| {
            let mut error = declared_error(&call);
            match case {
                2 => error.message = "forged unfrozen description".into(),
                3 => error.field = Some("a".into()),
                _ => {}
            }
            error
        });
        let mut host = LibraryHost {
            sync_error,
            ..Default::default()
        };
        let state = complete(&mut invocation, &mut host, 1000);
        if case != 0 {
            assert!(matches!(state, InvocationState::Faulted(_)));
            let error = invocation.library_error().unwrap();
            assert_eq!(
                error.kind,
                if case == 1 {
                    LibraryCallErrorKind::Business
                } else {
                    LibraryCallErrorKind::Protocol
                }
            );
            if case != 1 {
                assert_eq!(error.code, "cell.library.sync_error_catalog");
            }
            assert_eq!(error.reference.as_ref(), Some(call.reference()));
        } else {
            assert_eq!(
                state,
                InvocationState::Completed(BTreeMap::from([(output, Value::Float(7.0))]))
            );
        }
        assert_eq!(host.calls, 1);
        assert_eq!(host.tasks, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_runtime_package_source_is_exact_and_part_of_compiled_call_identity() {
    let call = sync_call(LibraryErrorMode::Propagate);
    assert_eq!(call.package_source(), None);
    let source = blueprint_definition::LibraryPackageSource {
        project: cell_id::SystemIdGenerator.next_raw(),
        asset: cell_id::SystemIdGenerator.next_raw(),
        revision: cell_id::SystemIdGenerator.next_raw(),
    };
    let first = (*call).clone().with_package_source(Some(source)).unwrap();
    assert_eq!(first.package_source(), Some(source));
    assert_eq!(first.reference(), call.reference());
    assert_eq!(first.spec(), call.spec());
    for field in ["project", "asset", "revision"] {
        let mut other = source;
        match field {
            "project" => other.project = cell_id::SystemIdGenerator.next_raw(),
            "asset" => other.asset = cell_id::SystemIdGenerator.next_raw(),
            _ => other.revision = cell_id::SystemIdGenerator.next_raw(),
        }
        let second = (*call).clone().with_package_source(Some(other)).unwrap();
        assert_eq!(second.package_source(), Some(other));
        assert_ne!(first, second);
    }
    assert!(
        (*binding(CallableEffect::Compute, CallableKind::Function))
            .clone()
            .with_package_source(Some(source))
            .is_err()
    );
}
